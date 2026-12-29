//! macOS HDR 出画：libmpv 用 `vo=gpu-next` + `macvk` 自己建窗口。
//!
//! Homebrew mpv 0.36 起删掉了 cocoa `wid`，OpenGL render API 又进不了 libplacebo
//! 的 HDR 链。这里不把 NSView 塞给 `wid`，而是等 mpv 建好 `NSWindow` 后把它收成
//! 主窗口的无边框子窗口，贴在详情页播放洞上。透明 WebView 仍用 clip-path 挖洞，
//! 控制条盖在上面。
//!
//! HDR（PQ / HLG）才由播放器打开 `target-colorspace-hint`。MoltenVK 在没有
//! runloop 的 VO 线程上改 `CAMetalLayer`，同样的值再写一次窗口服务器不当回事。
//! 所以要等它把 EDR 标上之后，在主线程用两次 `CATransaction` 把开关关掉再打开。
//! 透明 WebView 盖在图层上时，headroom 也会停在 1.2x，HDR 时把画面中间从
//! WebView 图层里挖掉，顶部信息条和底部控制条留着。
//!
//! AppKit 只在主线程用。

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use block2::RcBlock;
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2::{ClassType, MainThreadMarker, msg_send};
use objc2_app_kit::{
    NSEvent, NSEventMask, NSEventModifierFlags, NSEventType, NSScreen, NSView, NSWindow,
    NSWindowCollectionBehavior, NSWindowOrderingMode, NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use tauri::{AppHandle, Manager};

unsafe extern "C" {
    static _dispatch_main_q: u8;
    fn dispatch_sync_f(
        queue: *mut c_void,
        context: *mut c_void,
        work: unsafe extern "C" fn(*mut c_void),
    );
}

fn main_queue() -> *mut c_void {
    std::ptr::addr_of!(_dispatch_main_q) as *mut c_void
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGPathCreateMutable() -> *mut c_void;
    fn CGPathAddRect(path: *mut c_void, transform: *const c_void, rect: NSRect);
    fn CGPathRelease(path: *mut c_void);
    fn CGColorSpaceCopyName(space: *mut c_void) -> *mut c_void;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFStringGetCString(
        string: *mut c_void,
        buffer: *mut i8,
        buffer_size: isize,
        encoding: u32,
    ) -> u8;
    fn CFRelease(value: *mut c_void);
}

/// 顶部信息条和底部控制条留在 WebView 里（这块仍是 SDR）。
/// 中间挖开，让 CAMetalLayer 直接对着窗口服务器，EDR headroom 才会抬起来。
const HOLE_TOP: f64 = 52.0;
const HOLE_BOTTOM: f64 = 112.0;

struct Host {
    /// 我们额外 retain 的 mpv `NSWindow`。0 = 还没收到 `window-id`。
    window: usize,
    visible: bool,
    fill: bool,
    has_rect: bool,
    rect: (i32, i32, i32, i32),
    hdr: bool,
    edr_applied: bool,
    /// MoltenVK 上次被我们提交过的图层状态。变了才重新开关 EDR。
    edr_sig: String,
    edr_gen: u64,
    edr_watch: bool,
    /// 已经挖在 WebView 上的洞。全 0 表示没挖。
    mask_key: (i32, i32, i32, i32),
    /// 控制条弹层打开时先把洞补上，否则菜单画进洞里会被裁掉。
    chrome_overlay: bool,
    nudged: bool,
    logged_show: bool,
    logged_missing_layer: bool,
    logged_layer: bool,
    last_headroom: f64,
    /// 上次真正下发到 AppKit 的子窗口几何与显隐（状态回调 5Hz，未变化不重复操作窗口）。
    applied_frame: Option<(f64, f64, f64, f64)>,
    applied_shown: bool,
}

impl Host {
    fn new() -> Self {
        Self {
            window: 0,
            visible: false,
            fill: false,
            has_rect: false,
            rect: (0, 0, 1, 1),
            hdr: false,
            edr_applied: false,
            edr_sig: String::new(),
            edr_gen: 0,
            edr_watch: false,
            mask_key: (0, 0, 0, 0),
            chrome_overlay: false,
            nudged: true,
            logged_show: false,
            logged_missing_layer: false,
            logged_layer: false,
            last_headroom: -1.0,
            applied_frame: None,
            applied_shown: false,
        }
    }
}

/// 当前应用是否在前台。失活/切到别的 App 期间不要强行把子窗口 `orderFront`
/// 回来（`setHidesOnDeactivate` 已让 AppKit 隐藏它），交给系统在回到前台时恢复。
fn app_is_active() -> bool {
    let Some(cls) = AnyClass::get(c"NSApplication") else {
        return true;
    };
    let app: *mut AnyObject = unsafe { msg_send![cls, sharedApplication] };
    if app.is_null() {
        return true;
    }
    let active: Bool = unsafe { msg_send![app, isActive] };
    active.as_bool()
}

static HOSTS: Mutex<Option<HashMap<String, Host>>> = Mutex::new(None);

fn hosts() -> std::sync::MutexGuard<'static, Option<HashMap<String, Host>>> {
    HOSTS.lock().unwrap_or_else(|err| err.into_inner())
}

/// 这次按下已经交给窗口服务器在拖了。下一次 mouseDown 才清掉。
static WINDOW_DRAGGING: AtomicBool = AtomicBool::new(false);
/// `performWindowDragWithEvent` 可能重入事件监听，这段时间不要改拖动状态。
static IN_DRAG_CALL: AtomicBool = AtomicBool::new(false);
/// 按下点落在小窗画面上，移动超过一点再开始拖。
static DRAG_ARMED: AtomicBool = AtomicBool::new(false);
static DRAG_ORIGIN_X: AtomicU64 = AtomicU64::new(0);
static DRAG_ORIGIN_Y: AtomicU64 = AtomicU64::new(0);

fn store_f64(slot: &AtomicU64, value: f64) {
    slot.store(value.to_bits(), Ordering::SeqCst);
}

fn load_f64(slot: &AtomicU64) -> f64 {
    f64::from_bits(slot.load(Ordering::SeqCst))
}

fn left_button_down() -> bool {
    NSEvent::pressedMouseButtons() & 1 != 0
}

fn chrome_overlay_open(label: &str) -> bool {
    hosts()
        .as_ref()
        .and_then(|map| map.get(label))
        .is_some_and(|slot| slot.chrome_overlay)
}

/// 光标是否在小窗被挖开的画面上。控制条留在洞外，按钮和进度条仍走 WebView。
fn point_in_video_hole(parent: &NSWindow, screen: NSPoint) -> bool {
    let Some(content) = parent.contentView() else {
        return false;
    };
    let local = parent.convertPointFromScreen(screen);
    let point = content.convertPoint_fromView(local, None);
    let bounds = content.bounds();
    let bottom = bounds.origin.y + HOLE_BOTTOM;
    let top = bounds.origin.y + bounds.size.height - HOLE_TOP;
    point.x >= bounds.origin.x
        && point.x <= bounds.origin.x + bounds.size.width
        && point.y >= bottom
        && point.y <= top
}

fn perform_drag(parent: &NSWindow) -> bool {
    if IN_DRAG_CALL.swap(true, Ordering::SeqCst) {
        return false;
    }
    let ok = perform_drag_now(parent);
    IN_DRAG_CALL.store(false, Ordering::SeqCst);
    ok
}

fn perform_drag_now(parent: &NSWindow) -> bool {
    let screen = NSEvent::mouseLocation();
    let local = parent.convertPointFromScreen(screen);
    let Some(event) = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
        NSEventType::LeftMouseDown,
        local,
        NSEventModifierFlags::empty(),
        0.0,
        parent.windowNumber(),
        None,
        0,
        1,
        1.0,
    ) else {
        return false;
    };
    parent.performWindowDragWithEvent(&event);
    true
}

/// 前端在小窗非按钮区域松开前调用。画面区域若已被原生监听接走，这里直接返回。
pub fn drag_window(app: &AppHandle, label: &str) {
    let label = label.to_string();
    on_main(app, move |app| {
        if WINDOW_DRAGGING.load(Ordering::SeqCst) || !left_button_down() {
            return;
        }
        let Ok(parent) = parent_window(app, &label) else {
            return;
        };
        WINDOW_DRAGGING.store(true, Ordering::SeqCst);
        if !perform_drag(&parent) {
            WINDOW_DRAGGING.store(false, Ordering::SeqCst);
        }
    });
}

fn arm_video_drag(app: &AppHandle) -> bool {
    if crate::player_host::current_mode() != Some(crate::player_host::StageMode::Pip) {
        return false;
    }
    if chrome_overlay_open(crate::player_host::PLAYER_WINDOW_LABEL) {
        return false;
    }
    let Ok(parent) = parent_window(app, crate::player_host::PLAYER_WINDOW_LABEL) else {
        return false;
    };
    point_in_video_hole(&parent, NSEvent::mouseLocation())
}

fn on_pip_drag_event(app: &AppHandle, event: &NSEvent) {
    match event.r#type() {
        NSEventType::LeftMouseDown => {
            if IN_DRAG_CALL.load(Ordering::SeqCst) {
                return;
            }
            WINDOW_DRAGGING.store(false, Ordering::SeqCst);
            if arm_video_drag(app) {
                let origin = NSEvent::mouseLocation();
                store_f64(&DRAG_ORIGIN_X, origin.x);
                store_f64(&DRAG_ORIGIN_Y, origin.y);
                DRAG_ARMED.store(true, Ordering::SeqCst);
            } else {
                DRAG_ARMED.store(false, Ordering::SeqCst);
            }
        }
        NSEventType::LeftMouseDragged => {
            if !DRAG_ARMED.load(Ordering::SeqCst) || WINDOW_DRAGGING.load(Ordering::SeqCst) {
                return;
            }
            let now = NSEvent::mouseLocation();
            let dx = now.x - load_f64(&DRAG_ORIGIN_X);
            let dy = now.y - load_f64(&DRAG_ORIGIN_Y);
            if dx * dx + dy * dy < 16.0 {
                return;
            }
            let Ok(parent) = parent_window(app, crate::player_host::PLAYER_WINDOW_LABEL) else {
                DRAG_ARMED.store(false, Ordering::SeqCst);
                return;
            };
            DRAG_ARMED.store(false, Ordering::SeqCst);
            WINDOW_DRAGGING.store(true, Ordering::SeqCst);
            if !perform_drag(&parent) {
                WINDOW_DRAGGING.store(false, Ordering::SeqCst);
            }
        }
        NSEventType::LeftMouseUp => {
            DRAG_ARMED.store(false, Ordering::SeqCst);
        }
        _ => {}
    }
}

/// HDR 挖洞之后，画面上的点击到不了 WebView。这里在主线程盯着鼠标，
/// 小窗画面上按住移动就拖整个窗口；控制条留给页面。
fn ensure_pip_drag(app: &AppHandle) {
    static INSTALLED: OnceLock<()> = OnceLock::new();
    if INSTALLED.get().is_some() {
        return;
    }
    let app = app.clone();
    on_main(&app, move |app| {
        if INSTALLED.get().is_some() {
            return;
        }
        let watched = app.clone();
        let block = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
            on_pip_drag_event(&watched, unsafe { event.as_ref() });
            event.as_ptr()
        });
        let mask =
            NSEventMask::LeftMouseDown | NSEventMask::LeftMouseDragged | NSEventMask::LeftMouseUp;
        let monitor =
            unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &block) };
        if monitor.is_some() {
            std::mem::forget(monitor);
            let _ = INSTALLED.set(());
        }
    });
}

fn on_main(app: &AppHandle, work: impl FnOnce(&AppHandle) + Send + 'static) {
    if MainThreadMarker::new().is_some() {
        work(app);
        return;
    }
    let queued = app.clone();
    let _ = app.run_on_main_thread(move || work(&queued));
}

/// 播放器上报了 mpv 窗口和当前片源是不是 HDR。可以在任意线程调用。
pub fn note_playback(app: &AppHandle, label: &str, window_id: usize, hdr: bool) {
    ensure_pip_drag(app);
    if window_id < 0x1_0000 {
        return;
    }
    let label = label.to_string();
    on_main(app, move |app| {
        sync_slot(app, &label, Some(window_id), None, None, None, Some(hdr));
    });
}

/// 详情页窗格位置（物理像素，原点在窗口左上）。
pub fn place_main_view(app: &AppHandle, rect: (i32, i32, i32, i32)) {
    on_main(app, move |app| {
        sync_slot(app, "main", None, Some(rect), Some(false), None, None);
    });
}

/// 独立播放窗口：视频铺满该窗口。
pub fn place_fill_window(app: &AppHandle, label: &str) {
    let label = label.to_string();
    on_main(app, move |app| {
        sync_slot(app, &label, None, None, Some(true), Some(true), None);
    });
}

/// 控制条上的菜单打开时补上 WebView 的洞，关掉后再挖开。
/// 洞是图层蒙版，弹层画在画面上会被直接裁掉。
pub fn set_chrome_overlay(app: &AppHandle, open: bool) {
    on_main(app, move |app| {
        let labels: Vec<String> = hosts()
            .as_ref()
            .map(|map| map.keys().cloned().collect())
            .unwrap_or_default();
        for label in labels {
            let snapshot = {
                let mut guard = hosts();
                let Some(slot) = guard.get_or_insert_with(HashMap::new).get_mut(&label) else {
                    continue;
                };
                if slot.chrome_overlay == open {
                    continue;
                }
                slot.chrome_overlay = open;
                // 强制下一轮按新状态重画蒙版。
                slot.mask_key = (-1, -1, -1, -1);
                let showing = slot.visible && (slot.fill || slot.has_rect);
                Some((slot.fill, slot.rect, slot.hdr && showing && !open))
            };
            if let Some((fill, rect, punch)) = snapshot {
                sync_webview_hole(app, &label, fill, rect, punch);
            }
        }
    });
}

/// 详情页是否要露出画面。离开页面时藏起子窗口，避免一块黑底盖住界面。
pub fn set_main_visible(app: &AppHandle, visible: bool) {
    on_main(app, move |app| {
        sync_slot(app, "main", None, None, None, Some(visible), None);
    });
}

/// 播放器销毁前卸掉子窗口。必须在 `terminate_destroy` 之前调用。
pub fn release_host(label: &str) {
    let label = label.to_string();
    on_main_sync(move || {
        let window = hosts()
            .get_or_insert_with(HashMap::new)
            .get_mut(&label)
            .map(|slot| {
                let window = slot.window;
                slot.window = 0;
                slot.nudged = true;
                slot.edr_applied = false;
                slot.edr_sig.clear();
                slot.edr_gen = slot.edr_gen.wrapping_add(1);
                slot.edr_watch = false;
                slot.mask_key = (0, 0, 0, 0);
                slot.applied_frame = None;
                slot.applied_shown = false;
                window
            })
            .unwrap_or(0);
        release_window(&label, window);
    });
}

fn sync_slot(
    app: &AppHandle,
    label: &str,
    window_id: Option<usize>,
    rect: Option<(i32, i32, i32, i32)>,
    fill: Option<bool>,
    visible: Option<bool>,
    hdr: Option<bool>,
) {
    let _mtm = MainThreadMarker::new();
    let mut guard = hosts();
    let map = guard.get_or_insert_with(HashMap::new);
    let slot = map.entry(label.to_string()).or_insert_with(Host::new);
    let mut replaced = None;
    if let Some(id) = window_id {
        if id >= 0x1_0000 && id != slot.window {
            replaced = Some(slot.window);
            slot.window = 0;
            slot.nudged = true;
            slot.edr_applied = false;
            slot.edr_sig.clear();
            slot.logged_show = false;
            slot.logged_missing_layer = false;
            slot.logged_layer = false;
            slot.mask_key = (0, 0, 0, 0);
            slot.applied_frame = None;
            slot.applied_shown = false;
        }
    }
    drop(guard);
    if let Some(previous) = replaced {
        let Some(id) = window_id else {
            return;
        };
        release_window(label, previous);
        if let Err(err) = adopt_window(app, label, id) {
            crate::logs::push("error", format!("收编 mpv 窗口失败（{label}）：{err}"));
            return;
        }
        let mut guard = hosts();
        if let Some(slot) = guard.get_or_insert_with(HashMap::new).get_mut(label) {
            slot.window = id;
            // 新窗口还没为当前 HDR 状态抖过尺寸。
            slot.nudged = !slot.hdr;
            slot.edr_sig.clear();
            slot.mask_key = (0, 0, 0, 0);
            slot.applied_frame = None;
            slot.applied_shown = false;
        }
    }
    let mut guard = hosts();
    let Some(slot) = guard.get_or_insert_with(HashMap::new).get_mut(label) else {
        return;
    };
    if let Some(rect) = rect {
        slot.rect = rect;
        slot.has_rect = rect.2 > 1 && rect.3 > 1;
        slot.fill = false;
    }
    if let Some(fill) = fill {
        slot.fill = fill;
        if fill {
            slot.has_rect = true;
        }
    }
    if let Some(visible) = visible {
        slot.visible = visible;
    }
    let mut start_watch = false;
    let mut watch_gen = 0u64;
    if let Some(hdr) = hdr {
        if hdr != slot.hdr {
            slot.hdr = hdr;
            slot.nudged = !hdr;
            slot.edr_applied = false;
            slot.edr_sig.clear();
            slot.edr_gen = slot.edr_gen.wrapping_add(1);
            slot.edr_watch = false;
        }
    }
    if slot.hdr && slot.window != 0 && !slot.edr_watch {
        slot.edr_watch = true;
        slot.edr_gen = slot.edr_gen.wrapping_add(1);
        start_watch = true;
        watch_gen = slot.edr_gen;
    }
    let window = slot.window;
    let showing = slot.visible && (slot.fill || slot.has_rect);
    let fill = slot.fill;
    let rect = slot.rect;
    let hdr = slot.hdr;
    let nudge = hdr && showing && !slot.nudged;
    let commit = showing && slot.edr_applied != hdr;
    if nudge {
        slot.nudged = true;
    }
    if commit {
        slot.edr_applied = hdr;
    }
    drop(guard);
    if start_watch {
        watch_edr(app.clone(), label.to_string(), watch_gen);
    }
    if window == 0 {
        return;
    }
    apply_frame(app, label, window, showing, fill, rect, hdr, nudge, commit);
}

fn adopt_window(app: &AppHandle, label: &str, window_id: usize) -> Result<(), String> {
    let child = window_from_id(window_id)?;
    let parent = parent_window(app, label)?;
    child.setStyleMask(NSWindowStyleMask::Borderless);
    child.setOpaque(true);
    child.setHasShadow(false);
    child.setMovable(false);
    child.setMovableByWindowBackground(false);
    child.setHidesOnDeactivate(true);
    child.setExcludedFromWindowsMenu(true);
    child.setIgnoresMouseEvents(true);
    child.setCollectionBehavior(
        NSWindowCollectionBehavior::Transient
            | NSWindowCollectionBehavior::IgnoresCycle
            | NSWindowCollectionBehavior::FullScreenAuxiliary,
    );
    child.setLevel(parent.level());
    child.setAlphaValue(0.0);
    if child.parentWindow().as_deref() != Some(parent.as_ref()) {
        if let Some(old) = child.parentWindow() {
            old.removeChildWindow(&child);
        }
        unsafe {
            parent.addChildWindow_ordered(&child, NSWindowOrderingMode::Below);
        }
    }
    if child.isKeyWindow() {
        parent.makeKeyAndOrderFront(None);
    }
    // addChildWindow 已经 retain。再留一份，避免 mpv 先松手时指针悬空；
    // release_host 会还回去。
    let kept = child.clone();
    std::mem::forget(kept);
    crate::logs::push(
        "info",
        format!("mpv macvk 窗口已贴到「{label}」（NSWindow=0x{window_id:x}，gpu-next）"),
    );
    Ok(())
}

thread_local! {
    // NSWindow 只能在主线程访问。子窗口可能先脱离再释放，用弱引用记住原父窗。
    static SHADOWS_TO_RESTORE: RefCell<HashMap<String, Weak<NSWindow>>> = RefCell::new(HashMap::new());
}

/// macOS 会沿透明父窗口内部的低 alpha 等值线绘制窗口阴影。视频上的渐变
/// 遮罩（如红果信息流）因此会出现细线，单独关闭 mpv 子窗口的阴影无效。
fn suppress_parent_shadow(label: &str, parent: &NSWindow) {
    if parent.hasShadow() {
        SHADOWS_TO_RESTORE.with_borrow_mut(|map| map.insert(label.to_owned(), Weak::new(parent)));
        parent.setHasShadow(false);
    }
}

fn restore_parent_shadow(label: &str) {
    let saved = SHADOWS_TO_RESTORE.with_borrow_mut(|map| map.remove(label));
    if let Some(parent) = saved.and_then(|window| window.load()) {
        parent.setHasShadow(true);
    }
}

fn apply_frame(
    app: &AppHandle,
    label: &str,
    window_id: usize,
    showing: bool,
    fill: bool,
    rect: (i32, i32, i32, i32),
    hdr: bool,
    nudge: bool,
    commit: bool,
) {
    let Ok(child) = window_from_id(window_id) else {
        return;
    };
    let Ok(parent) = parent_window(app, label) else {
        return;
    };
    let (prev_shown, prev_frame) = hosts()
        .as_ref()
        .and_then(|map| map.get(label))
        .map(|slot| (slot.applied_shown, slot.applied_frame))
        .unwrap_or((false, None));
    if !showing {
        if !prev_shown {
            return;
        }
        child.setAlphaValue(0.0);
        child.orderOut(None);
        restore_parent_shadow(label);
        if let Some(slot) = hosts()
            .as_mut()
            .and_then(|map| map.get_mut(label))
        {
            slot.applied_shown = false;
            slot.applied_frame = None;
        }
        return;
    }
    let Some(frame) = screen_frame(&parent, fill, rect) else {
        return;
    };
    let key = (
        frame.origin.x,
        frame.origin.y,
        frame.size.width,
        frame.size.height,
    );
    let active = app_is_active();
    let attached = child.parentWindow().as_deref() == Some(parent.as_ref());
    let visible = child.isVisible();
    // 几何/显隐都没变、子窗口仍贴着父窗口且可见（或应用失活由系统隐藏）时，不再重复操作 AppKit。
    if !nudge && !commit && attached && prev_shown && prev_frame == Some(key) && (visible || !active) {
        return;
    }
    child.setLevel(parent.level());
    child.setStyleMask(NSWindowStyleMask::Borderless);
    if child.isKeyWindow() {
        parent.makeKeyAndOrderFront(None);
    }
    if !attached {
        unsafe {
            parent.addChildWindow_ordered(&child, NSWindowOrderingMode::Below);
        }
    }
    suppress_parent_shadow(label, &parent);
    let placed = if nudge {
        let mut bumped = frame;
        bumped.size.height += 1.0;
        child.setFrame_display(bumped, true);
        child.setFrame_display(frame, true);
        true
    } else {
        child.setFrame_display(frame, true);
        false
    };
    child.setAlphaValue(1.0);
    if active && !visible {
        child.orderFront(None);
    }
    if let Some(slot) = hosts()
        .as_mut()
        .and_then(|map| map.get_mut(label))
    {
        slot.applied_frame = Some(key);
        slot.applied_shown = true;
    }
    let overlay = hosts()
        .as_ref()
        .and_then(|map| map.get(label))
        .is_some_and(|slot| slot.chrome_overlay);
    sync_webview_hole(app, label, fill, rect, hdr && showing && !overlay);
    if commit || placed {
        refresh_edr(label, None);
    }
    log_show_once(label, window_id, frame);
}

fn content_video_rect(parent: &NSWindow, fill: bool, rect: (i32, i32, i32, i32)) -> Option<NSRect> {
    let content = parent.contentView()?;
    let bounds = content.bounds();
    Some(if fill {
        bounds
    } else {
        let scale = parent.backingScaleFactor().max(1.0);
        let width = rect.2.max(1) as f64 / scale;
        let height = rect.3.max(1) as f64 / scale;
        let x = rect.0 as f64 / scale;
        let y = bounds.size.height - rect.1 as f64 / scale - height;
        NSRect {
            origin: NSPoint::new(x, y),
            size: NSSize::new(width, height),
        }
    })
}

fn screen_frame(parent: &NSWindow, fill: bool, rect: (i32, i32, i32, i32)) -> Option<NSRect> {
    let content = parent.contentView()?;
    let local = content_video_rect(parent, fill, rect)?;
    let in_window = content.convertRect_toView(local, None);
    Some(parent.convertRectToScreen(in_window))
}

fn webview_of(app: &AppHandle, label: &str) -> Option<Retained<NSView>> {
    let window = app.get_webview_window(label)?;
    let view_ptr = window.ns_view().ok()?;
    if view_ptr.is_null() {
        return None;
    }
    unsafe { Retained::retain(view_ptr as *mut NSView) }
}

fn watch_edr(app: AppHandle, label: String, generation: u64) {
    std::thread::spawn(move || {
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(200));
            let app = app.clone();
            let label = label.clone();
            on_main(&app, move |_| {
                let current = hosts()
                    .as_ref()
                    .and_then(|map| map.get(&label))
                    .is_some_and(|slot| slot.edr_gen == generation && slot.hdr && slot.window != 0);
                if current {
                    refresh_edr(&label, Some(generation));
                }
            });
        }
    });
}

/// MoltenVK 已经把 EDR 标上、且颜色空间或元数据变了，才在主线程开关一次。
/// 同样的值再写、或者只 flush 一次，窗口服务器都不抬 headroom。
fn refresh_edr(label: &str, generation: Option<u64>) {
    let (window_id, hdr, expected) = {
        let guard = hosts();
        let Some(slot) = guard.as_ref().and_then(|map| map.get(label)) else {
            return;
        };
        if generation.is_some_and(|generation| slot.edr_gen != generation) {
            return;
        }
        (slot.window, slot.hdr, slot.edr_sig.clone())
    };
    if window_id == 0 {
        return;
    }
    let Ok(window) = window_from_id(window_id) else {
        return;
    };
    let Some(content) = window.contentView() else {
        return;
    };
    let Some(layer) = find_metal_layer(&content) else {
        let mut guard = hosts();
        let Some(slot) = guard.get_or_insert_with(HashMap::new).get_mut(label) else {
            return;
        };
        if !slot.logged_missing_layer {
            slot.logged_missing_layer = true;
            crate::logs::push(
                "warn",
                format!("mpv 窗口里没有 CAMetalLayer，EDR 无法提交（{label}）"),
            );
        }
        return;
    };
    let (wants, sig) = layer_edr_sig(layer);
    log_layer_once(label, window_id, &sig);
    if hdr && wants && sig != expected {
        toggle_edr(layer);
        eprintln!("[vbox] EDR 提交 {sig}");
        if let Some(slot) = hosts().get_or_insert_with(HashMap::new).get_mut(label) {
            if slot.window == window_id {
                slot.edr_sig = sig;
            }
        }
    }
    let Some(screen) = window.screen() else {
        return;
    };
    log_headroom(label, window_id, hdr, &screen);
}

fn layer_edr_sig(layer: *mut AnyObject) -> (bool, String) {
    let wants: Bool = unsafe { msg_send![layer, wantsExtendedDynamicRangeContent] };
    let space: *mut AnyObject = unsafe { msg_send![layer, colorspace] };
    let meta_sel = objc2::sel!(edrMetadata);
    let responds: Bool = unsafe { msg_send![layer, respondsToSelector: meta_sel] };
    let meta: *mut AnyObject = if responds.as_bool() {
        unsafe { msg_send![layer, edrMetadata] }
    } else {
        std::ptr::null_mut()
    };
    let sig = format!(
        "{}:{:p}:{:p}:{}",
        wants.as_bool() as u8,
        space,
        meta,
        colorspace_name(space)
    );
    (wants.as_bool(), sig)
}

fn colorspace_name(space: *mut AnyObject) -> String {
    if space.is_null() {
        return "none".to_string();
    }
    let name = unsafe { CGColorSpaceCopyName(space.cast::<c_void>()) };
    if name.is_null() {
        return "unnamed".to_string();
    }
    let mut buffer = [0u8; 160];
    let ok = unsafe {
        CFStringGetCString(
            name,
            buffer.as_mut_ptr().cast(),
            buffer.len() as isize,
            0x0800_0100,
        )
    };
    unsafe { CFRelease(name) };
    if ok == 0 {
        return "unreadable".to_string();
    }
    let end = buffer
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(buffer.len());
    String::from_utf8_lossy(&buffer[..end]).into_owned()
}

fn toggle_edr(layer: *mut AnyObject) {
    let Some(transaction) = AnyClass::get(c"CATransaction") else {
        return;
    };
    unsafe {
        let _: () = msg_send![transaction, begin];
        let _: () = msg_send![layer, setWantsExtendedDynamicRangeContent: Bool::NO];
        let _: () = msg_send![transaction, commit];
        let _: () = msg_send![transaction, begin];
        let _: () = msg_send![layer, setWantsExtendedDynamicRangeContent: Bool::YES];
        let _: () = msg_send![transaction, commit];
    }
}

fn log_layer_once(label: &str, window_id: usize, sig: &str) {
    let mut guard = hosts();
    let Some(slot) = guard.get_or_insert_with(HashMap::new).get_mut(label) else {
        return;
    };
    if slot.window != window_id || slot.logged_layer {
        return;
    }
    slot.logged_layer = true;
    let line = format!("macOS CAMetalLayer {sig}（窗口 0x{window_id:x}）");
    crate::logs::push("info", line.clone());
    eprintln!("[vbox] {line}");
}

fn sync_webview_hole(
    app: &AppHandle,
    label: &str,
    fill: bool,
    rect: (i32, i32, i32, i32),
    open: bool,
) {
    let key = if open { rect } else { (0, 0, 0, 0) };
    {
        let guard = hosts();
        if guard
            .as_ref()
            .and_then(|map| map.get(label))
            .is_some_and(|slot| slot.mask_key == key)
        {
            return;
        }
    }
    let Some(view) = webview_of(app, label) else {
        return;
    };
    let layer: *mut AnyObject = unsafe { msg_send![&*view, layer] };
    if layer.is_null() {
        return;
    }
    if !open {
        unsafe {
            let _: () = msg_send![layer, setMask: std::ptr::null::<AnyObject>()];
        }
        if let Some(slot) = hosts().get_or_insert_with(HashMap::new).get_mut(label) {
            slot.mask_key = key;
        }
        return;
    }
    let Ok(parent) = parent_window(app, label) else {
        return;
    };
    parent.setOpaque(false);
    if let Some(nscolor) = AnyClass::get(c"NSColor") {
        let clear: *mut AnyObject = unsafe { msg_send![nscolor, clearColor] };
        if !clear.is_null() {
            unsafe {
                let _: () = msg_send![&*parent, setBackgroundColor: clear];
            }
        }
    }
    let Some(content) = parent.contentView() else {
        return;
    };
    let Some(video) = content_video_rect(&parent, fill, rect) else {
        return;
    };
    let mut hole = video;
    hole.origin.y += HOLE_BOTTOM;
    hole.size.height -= HOLE_TOP + HOLE_BOTTOM;
    if hole.size.width < 8.0 || hole.size.height < 8.0 {
        return;
    }
    let in_window = content.convertRect_toView(hole, None);
    let in_view = view.convertRect_fromView(in_window, None);
    let path = unsafe { CGPathCreateMutable() };
    if path.is_null() {
        return;
    }
    unsafe {
        CGPathAddRect(path, std::ptr::null(), view.bounds());
        CGPathAddRect(path, std::ptr::null(), in_view);
    }
    let Some(shape) = AnyClass::get(c"CAShapeLayer") else {
        unsafe { CGPathRelease(path) };
        return;
    };
    let mask: *mut AnyObject = unsafe { msg_send![shape, layer] };
    if mask.is_null() {
        unsafe { CGPathRelease(path) };
        return;
    }
    let rule = NSString::from_str("even-odd");
    unsafe {
        let _: () = msg_send![mask, setFillRule: &*rule];
        let _: () = msg_send![mask, setPath: path];
        CGPathRelease(path);
        let _: () = msg_send![layer, setMask: mask];
    }
    if let Some(slot) = hosts().get_or_insert_with(HashMap::new).get_mut(label) {
        slot.mask_key = key;
    }
    crate::logs::push(
        "info",
        format!(
            "HDR 画面已从 WebView 挖开 {:.0}x{:.0} @({:.0},{:.0})",
            in_view.size.width, in_view.size.height, in_view.origin.x, in_view.origin.y
        ),
    );
}

fn log_headroom(label: &str, window_id: usize, hdr: bool, screen: &NSScreen) {
    let now = screen.maximumExtendedDynamicRangeColorComponentValue();
    let potential = screen.maximumPotentialExtendedDynamicRangeColorComponentValue();
    let mut guard = hosts();
    let Some(slot) = guard.get_or_insert_with(HashMap::new).get_mut(label) else {
        return;
    };
    if slot.window != window_id {
        return;
    }
    if (slot.last_headroom - now).abs() < 0.05 && slot.last_headroom >= 0.0 {
        return;
    }
    slot.last_headroom = now;
    let line = format!(
        "macOS EDR headroom {now:.2}x / {potential:.2}x（HDR 提示={}，窗口 0x{window_id:x}）",
        if hdr { "yes" } else { "no" }
    );
    crate::logs::push("info", line.clone());
    eprintln!("[vbox] {line}");
}

fn log_show_once(label: &str, window_id: usize, frame: NSRect) {
    let mut guard = hosts();
    let Some(slot) = guard.get_or_insert_with(HashMap::new).get_mut(label) else {
        return;
    };
    if slot.window != window_id || slot.logged_show {
        return;
    }
    slot.logged_show = true;
    crate::logs::push(
        "info",
        format!(
            "详情页 macvk 画面已显示 {:.0}x{:.0} @({:.0},{:.0})",
            frame.size.width, frame.size.height, frame.origin.x, frame.origin.y
        ),
    );
}

fn find_metal_layer(view: &NSView) -> Option<*mut AnyObject> {
    let layer: *mut AnyObject = unsafe { msg_send![view, layer] };
    if let Some(found) = find_metal_in_layer(layer) {
        return Some(found);
    }
    let subs = view.subviews();
    for index in 0..subs.count() {
        let sub = subs.objectAtIndex(index);
        if let Some(found) = find_metal_layer(&sub) {
            return Some(found);
        }
    }
    None
}

fn find_metal_in_layer(layer: *mut AnyObject) -> Option<*mut AnyObject> {
    if layer.is_null() {
        return None;
    }
    let Some(metal) = AnyClass::get(c"CAMetalLayer") else {
        return None;
    };
    let is_metal: Bool = unsafe { msg_send![layer, isKindOfClass: metal] };
    if is_metal.as_bool() {
        return Some(layer);
    }
    let children: *mut AnyObject = unsafe { msg_send![layer, sublayers] };
    if children.is_null() {
        return None;
    }
    let count: usize = unsafe { msg_send![children, count] };
    for index in 0..count {
        let child: *mut AnyObject = unsafe { msg_send![children, objectAtIndex: index] };
        if let Some(found) = find_metal_in_layer(child) {
            return Some(found);
        }
    }
    None
}

fn window_from_id(window_id: usize) -> Result<Retained<NSWindow>, String> {
    if window_id < 0x1_0000 {
        return Err(format!("window-id 不是窗口指针: {window_id}"));
    }
    let object = window_id as *mut AnyObject;
    let is_window: Bool = unsafe { msg_send![object, isKindOfClass: NSWindow::class()] };
    if !is_window.as_bool() {
        return Err(format!("window-id 0x{window_id:x} 不是 NSWindow"));
    }
    unsafe { Retained::retain(object as *mut NSWindow) }
        .ok_or_else(|| "retain NSWindow 失败".to_string())
}

fn parent_window(app: &AppHandle, label: &str) -> Result<Retained<NSWindow>, String> {
    let window = app
        .get_webview_window(label)
        .ok_or_else(|| format!("窗口不存在: {label}"))?;
    let view_ptr = window
        .ns_view()
        .map_err(|err| format!("读取窗口 NSView 失败（{label}）: {err}"))?;
    if view_ptr.is_null() {
        return Err(format!("窗口 NSView 为空: {label}"));
    }
    let view = unsafe { &*(view_ptr as *const NSView) };
    view.window()
        .ok_or_else(|| format!("NSView 没有所属窗口: {label}"))
}

fn release_window(label: &str, window_id: usize) {
    restore_parent_shadow(label);
    if window_id < 0x1_0000 {
        return;
    }
    let object = window_id as *mut AnyObject;
    let is_window: Bool = unsafe { msg_send![object, isKindOfClass: NSWindow::class()] };
    if !is_window.as_bool() {
        return;
    }
    // 还掉 adopt 时多留的那一份，不能再 retain 一次。
    let Some(window) = (unsafe { Retained::from_raw(object as *mut NSWindow) }) else {
        return;
    };
    if let Some(parent) = window.parentWindow() {
        parent.removeChildWindow(&window);
    }
    window.orderOut(None);
}

fn on_main_sync(work: impl FnOnce() + Send + 'static) {
    if MainThreadMarker::new().is_some() {
        work();
        return;
    }
    // `Box<dyn FnOnce>` 是胖指针，包一层才能当成一个 `c_void` 传给 dispatch。
    let boxed: Box<dyn FnOnce() + Send> = Box::new(work);
    let raw = Box::into_raw(Box::new(boxed));
    unsafe {
        dispatch_sync_f(main_queue(), raw as *mut c_void, run_boxed);
    }
}

unsafe extern "C" fn run_boxed(context: *mut c_void) {
    let work = unsafe { Box::from_raw(context as *mut Box<dyn FnOnce() + Send>) };
    work();
}
