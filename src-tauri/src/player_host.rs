//! 独立播放器窗口（stage）的形态与几何管理。
//!
//! 设计目标（见 docs/功能设计/播放器-窗口与表面架构-最终方案.md）：
//! - 「普通窗口 / PiP 小窗 / 全屏」是**同一个窗口**的三种形态，切换只改几何与窗口样式，
//!   不触碰 mpv、不重新 loadfile、不阻塞 UI；
//! - 冷启动时窗口先出现在内嵌孔位的屏幕矩形上，等前端报告「首帧就绪」后再动画到目标形态，
//!   把创建窗口 + 建会话的 300–800ms 藏在「窗口长出来」的动画里；
//! - 所有窗口操作都在 Tauri 的主线程队列里执行，本模块只做几何计算与状态记录。

use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize};

use crate::player_prefs::PlaybackPrefs;

pub const PLAYER_WINDOW_LABEL: &str = "player-window";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StageMode {
    Window,
    Pip,
    Fullscreen,
}

impl StageMode {
    pub fn as_str(self) -> &'static str {
        match self {
            StageMode::Window => "window",
            StageMode::Pip => "pip",
            StageMode::Fullscreen => "fullscreen",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "window" | "normal" | "stage" => Some(StageMode::Window),
            "pip" | "mini" | "picture-in-picture" => Some(StageMode::Pip),
            "fullscreen" | "full" => Some(StageMode::Fullscreen),
            _ => None,
        }
    }
}

/// 一个窗口矩形（屏幕物理像素）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

impl Frame {
    fn lerp(from: Frame, to: Frame, t: f64) -> Frame {
        let t = t.clamp(0.0, 1.0);
        let mix = |a: i32, b: i32| a + ((b - a) as f64 * t).round() as i32;
        let mixu =
            |a: u32, b: u32| (a as f64 + ((b as f64) - (a as f64)) * t).round().max(1.0) as u32;
        Frame {
            x: mix(from.x, to.x),
            y: mix(from.y, to.y),
            w: mixu(from.w, to.w),
            h: mixu(from.h, to.h),
        }
    }
}

#[derive(Default)]
struct Inner {
    mode: Option<StageMode>,
    /// Window 形态的记忆几何（从 PiP / 全屏回来时恢复）。
    window_frame: Option<Frame>,
    /// 进入 PiP 前的几何快照（退出 PiP 用）。
    pip_backup: Option<Frame>,
    /// 冷启动时窗口出现的位置（内嵌孔位的屏幕矩形）；`settle` 后清空。
    origin: Option<Frame>,
    /// 本次打开期望落到哪个形态（window / pip / fullscreen），`settle` 时消费。
    pending_mode: Option<StageMode>,
}

fn state() -> &'static Mutex<Inner> {
    static STATE: OnceLock<Mutex<Inner>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(Inner::default()))
}

fn lock_state() -> std::sync::MutexGuard<'static, Inner> {
    state().lock().unwrap_or_else(|e| e.into_inner())
}

/// 窗口创建时记录「从内嵌孔位长出来」的起点。传 None 表示不做入场动画。
pub fn remember_origin(frame: Option<Frame>) {
    lock_state().origin = frame;
}

/// 记录本次打开期望落到的形态（由 `player_window_open` 传入）。
pub fn remember_pending_mode(mode: Option<StageMode>) {
    lock_state().pending_mode = mode;
}

fn take_pending_mode() -> Option<StageMode> {
    lock_state().pending_mode.take()
}

/// 按形态设置窗口样式（边框 / 置顶 / 任务栏 / 缩放）。
fn apply_style(window: &tauri::WebviewWindow, mode: StageMode) {
    match mode {
        StageMode::Pip => {
            let _ = window.set_resizable(false);
            let _ = window.set_decorations(false);
            let _ = window.set_always_on_top(true);
            let _ = window.set_skip_taskbar(true);
        }
        StageMode::Window | StageMode::Fullscreen => {
            let _ = window.set_resizable(true);
            let _ = window.set_decorations(true);
            let _ = window.set_always_on_top(false);
            let _ = window.set_skip_taskbar(false);
        }
    }
}

/// 当前 stage 形态；窗口尚未创建时返回 None。
pub fn current_mode() -> Option<StageMode> {
    lock_state().mode
}

/// 窗口销毁 / 重建时复位形态。
pub fn reset_mode() {
    let mut inner = lock_state();
    inner.mode = None;
    inner.origin = None;
    inner.pending_mode = None;
}

/// 供 player.rs 在创建窗口前查询：是否需要从某个矩形入场。
pub fn take_origin() -> Option<Frame> {
    lock_state().origin.take()
}

fn monitor_work_area(_app: &AppHandle, window: &tauri::WebviewWindow) -> Option<Frame> {
    let monitor = window
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| window.primary_monitor().ok().flatten())?;
    let area = monitor.work_area();
    Some(Frame {
        x: area.position.x,
        y: area.position.y,
        w: area.size.width,
        h: area.size.height,
    })
}

fn current_frame(window: &tauri::WebviewWindow) -> Option<Frame> {
    let pos = window.outer_position().ok()?;
    let size = window.inner_size().ok()?;
    Some(Frame {
        x: pos.x,
        y: pos.y,
        w: size.width.max(1),
        h: size.height.max(1),
    })
}

fn apply_frame(window: &tauri::WebviewWindow, frame: Frame) {
    let _ = window.set_size(PhysicalSize::new(frame.w.max(1), frame.h.max(1)));
    let _ = window.set_position(PhysicalPosition::new(frame.x, frame.y));
}

/// 视频宽高比（无有效视频信息时回退 16:9）。
fn video_aspect(app: &AppHandle) -> f64 {
    let snapshot = crate::player::player_state(app.clone());
    if snapshot.width > 0 && snapshot.height > 0 {
        (snapshot.width as f64 / snapshot.height as f64).clamp(0.2, 5.0)
    } else {
        16.0 / 9.0
    }
}

/// PiP 的目标几何：工作区宽度的 28%（320–720），按视频比例定高，放在右下角。
fn pip_frame(app: &AppHandle, window: &tauri::WebviewWindow) -> Option<Frame> {
    let area = monitor_work_area(app, window)?;
    let aspect = video_aspect(app);
    let margin = (24.0 * window.scale_factor().unwrap_or(1.0)).round() as i32;

    let preferred = (area.w as f64 * 0.28).round();
    let mut width = preferred.clamp(320.0, 720.0).min(area.w as f64);
    if width <= 0.0 {
        return None;
    }
    let mut height = (width / aspect).round();
    let max_height = area.h as f64 * 0.45;
    if height > max_height {
        height = max_height.max(1.0);
        width = (height * aspect).round().max(1.0);
    }
    let w = width.round().max(1.0) as u32;
    let h = height.round().max(1.0) as u32;
    Some(Frame {
        x: area.x + area.w as i32 - w as i32 - margin,
        y: area.y + area.h as i32 - h as i32 - margin,
        w,
        h,
    })
}

fn default_window_frame(app: &AppHandle, window: &tauri::WebviewWindow) -> Frame {
    let area = monitor_work_area(app, window);
    let scale = window.scale_factor().unwrap_or(1.0);
    let w = (1280.0 * scale).round().max(640.0) as u32;
    let h = (720.0 * scale).round().max(360.0) as u32;
    match area {
        Some(a) => Frame {
            x: a.x + ((a.w as i32 - w as i32) / 2).max(0),
            y: a.y + ((a.h as i32 - h as i32) / 2).max(0),
            w: w.min(a.w.max(1)),
            h: h.min(a.h.max(1)),
        },
        None => Frame {
            x: 120,
            y: 90,
            w,
            h,
        },
    }
}

/// 设置 stage 形态。返回最终生效的形态字符串。
pub fn set_mode(app: &AppHandle, mode: StageMode) -> Result<StageMode, String> {
    let window = app
        .get_webview_window(PLAYER_WINDOW_LABEL)
        .ok_or_else(|| "独立播放器窗口尚未创建".to_string())?;

    let mut inner = lock_state();
    let previous = inner.mode;

    match mode {
        StageMode::Window => {
            if previous == Some(StageMode::Fullscreen) {
                let _ = window.set_fullscreen(false);
            }
            if previous == Some(StageMode::Pip) {
                let backup = inner.pip_backup.take();
                let frame = backup.or(inner.window_frame);
                let _ = window.set_resizable(true);
                let _ = window.set_decorations(true);
                let _ = window.set_always_on_top(false);
                let _ = window.set_skip_taskbar(false);
                if let Some(frame) = frame {
                    apply_frame(&window, frame);
                }
            } else {
                let _ = window.set_resizable(true);
                let _ = window.set_decorations(true);
                let _ = window.set_always_on_top(false);
                let _ = window.set_skip_taskbar(false);
                let target = inner
                    .window_frame
                    .unwrap_or_else(|| default_window_frame(app, &window));
                apply_frame(&window, target);
            }
            let _ = window.set_focus();
            inner.mode = Some(StageMode::Window);
        }
        StageMode::Pip => {
            if previous == Some(StageMode::Fullscreen) {
                let _ = window.set_fullscreen(false);
            }
            if previous != Some(StageMode::Pip) {
                inner.pip_backup = current_frame(&window);
            }
            let Some(frame) = pip_frame(app, &window) else {
                return Err("无法计算小窗位置（未找到显示器）".to_string());
            };
            let _ = window.set_resizable(false);
            let _ = window.set_decorations(false);
            let _ = window.set_always_on_top(true);
            let _ = window.set_skip_taskbar(true);
            apply_frame(&window, frame);
            let _ = window.set_focus();
            inner.mode = Some(StageMode::Pip);
        }
        StageMode::Fullscreen => {
            if previous == Some(StageMode::Pip) {
                // 从 PiP 进全屏：先恢复可缩放/可装饰，再走原生全屏。
                let _ = window.set_always_on_top(false);
                let _ = window.set_skip_taskbar(false);
                let _ = window.set_resizable(true);
                let _ = window.set_decorations(true);
            }
            let _ = window.set_fullscreen(true);
            let _ = window.set_focus();
            inner.mode = Some(StageMode::Fullscreen);
        }
    }

    Ok(mode)
}

/// 首帧就绪后把窗口从「内嵌孔位」动画到目标形态。
///
/// 目标形态来自 `player_window_open` 的 `stageMode`（默认 window）：
/// 从内嵌点「小窗播放」时直接落到右下角 PiP，不再先放大再缩小。
pub fn settle(app: &AppHandle) {
    let origin = take_origin();
    let Some(window) = app.get_webview_window(PLAYER_WINDOW_LABEL) else {
        return;
    };
    // pending=None 表示「保持当前形态」（切集 / 重复弹出），不要强行拉回普通窗口。
    let mode = take_pending_mode()
        .or_else(current_mode)
        .unwrap_or(StageMode::Window);
    if mode == StageMode::Fullscreen {
        let _ = set_mode(app, StageMode::Fullscreen);
        crate::player::note_stage_mode(app, StageMode::Fullscreen);
        return;
    }
    // 先应用形态样式（边框/置顶/任务栏/缩放），再算目标几何。
    apply_style(&window, mode);
    let target = {
        let mut inner = lock_state();
        let target = match mode {
            StageMode::Pip => pip_frame(app, &window),
            _ => Some(
                inner
                    .window_frame
                    .unwrap_or_else(|| default_window_frame(app, &window)),
            ),
        };
        if let Some(target) = target {
            if mode != StageMode::Pip {
                inner.window_frame = Some(target);
            }
            inner.mode = Some(mode);
        }
        target
    };
    let Some(target) = target else {
        return;
    };
    crate::player::note_stage_mode(app, mode);
    let Some(origin) = origin else {
        apply_frame(&window, target);
        return;
    };
    if origin == target {
        return;
    }

    // 动画期间如果用户又切了形态（例如小窗进全屏），停在新形态上，不再把窗口拉回这次的目标。
    let expected = mode;
    let handle = app.clone();
    std::thread::spawn(move || {
        const STEPS: i32 = 12;
        for step in 1..=STEPS {
            if lock_state().mode != Some(expected) {
                return;
            }
            let Some(window) = handle.get_webview_window(PLAYER_WINDOW_LABEL) else {
                return;
            };
            let t = step as f64 / STEPS as f64;
            // ease-out cubic，入场更轻快
            let eased = 1.0 - (1.0 - t).powi(3);
            apply_frame(&window, Frame::lerp(origin, target, eased));
            std::thread::sleep(Duration::from_millis(16));
        }
    });
}

/* ---------------- 释放握手：先让页面卸载，再销毁窗口 ---------------- */

/// 页面 ack 的一次性通道（同一时刻只会有一次释放）。
static RELEASE_ACK: OnceLock<Mutex<Option<std::sync::mpsc::Sender<()>>>> = OnceLock::new();

fn ack_slot() -> &'static Mutex<Option<std::sync::mpsc::Sender<()>>> {
    RELEASE_ACK.get_or_init(|| Mutex::new(None))
}

/// 通知独立窗口页面「即将释放」并等待它卸载完成（≤400ms）。
///
/// 页面已卡死 / 未加载时返回 false，调用方直接继续销毁。
/// 注意：本函数会阻塞调用线程，必须从后台线程调用，不能放在 Tauri 主线程里。
pub fn request_stage_unload(app: &AppHandle) -> bool {
    let (tx, rx) = std::sync::mpsc::channel();
    if let Ok(mut guard) = ack_slot().lock() {
        *guard = Some(tx);
    }
    let _ = app.emit("stage-prepare-release", serde_json::json!({}));
    let acked = rx.recv_timeout(Duration::from_millis(400)).is_ok();
    if let Ok(mut guard) = ack_slot().lock() {
        *guard = None;
    }
    acked
}

/// 页面卸载完成后的确认（由 player-window 页面在 `prepareRelease` 之后调用）。
#[tauri::command]
pub fn player_stage_release_ack() {
    if let Ok(mut guard) = ack_slot().lock() {
        if let Some(tx) = guard.take() {
            let _ = tx.send(());
        }
    }
}

/// 读取当前保留策略（来自 player.json）。
pub fn retention(app: &AppHandle) -> String {
    app.try_state::<crate::player_prefs::PlayerPrefsStore>()
        .map(|store| store.load())
        .unwrap_or_else(PlaybackPrefs::default)
        .normalized()
        .stage_retention
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StageStateInfo {
    pub mode: String,
    pub retention: String,
    pub has_window: bool,
}

#[tauri::command]
pub fn player_stage_state(app: AppHandle) -> StageStateInfo {
    StageStateInfo {
        mode: current_mode()
            .unwrap_or(StageMode::Window)
            .as_str()
            .to_string(),
        retention: retention(&app),
        has_window: app.get_webview_window(PLAYER_WINDOW_LABEL).is_some(),
    }
}

/// 切换「普通窗口 / PiP / 全屏」。
#[tauri::command]
pub fn player_window_set_mode(app: AppHandle, mode: String) -> Result<String, String> {
    let parsed = StageMode::parse(&mode)
        .ok_or_else(|| format!("未知的窗口形态：{mode}（可用 window / pip / fullscreen）"))?;
    let applied = set_mode(&app, parsed)?;
    crate::player::note_stage_mode(&app, applied);
    Ok(applied.as_str().to_string())
}

/// 首帧就绪：结束「从内嵌孔位长出来」的入场，落到目标形态。
#[tauri::command]
pub fn player_window_settle(app: AppHandle) {
    settle(&app);
}
