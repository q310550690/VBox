//! Linux 实现：X11 下在父窗口里创建一个无边框子窗口交给 mpv。
//!
//! - `handle()` 返回子窗口 id，`wid` 直接给 mpv；
//! - `set_hole` 直接 `XMoveResizeWindow`，所以 [`Surface::needs_margins`] 为 `false`；
//! - 纯 Wayland 会话暂不支持，返回 [`SurfaceError::Unsupported`]，不 panic。

use std::os::raw::{c_char, c_int, c_uint, c_ulong};
use std::sync::Mutex;

use crate::lock;
use crate::rect::{clamp_rect, RectPx};
use crate::surface::{HostKind, NativeHandle, Surface, SurfaceError};

/// Xlib 的 `Display`（不透明）。
#[repr(C)]
struct Display {
    _private: [u8; 0],
}

/// Xlib 的 `Window` / `XID`。
type Window = c_ulong;

#[link(name = "X11")]
#[allow(dead_code)] // XReparentWindow 等为将来重建/换父窗口保留。
extern "C" {
    fn XOpenDisplay(name: *const c_char) -> *mut Display;
    fn XCloseDisplay(dpy: *mut Display) -> c_int;
    fn XDefaultScreen(dpy: *mut Display) -> c_int;
    fn XRootWindow(dpy: *mut Display, screen: c_int) -> Window;
    fn XCreateSimpleWindow(
        dpy: *mut Display,
        parent: Window,
        x: c_int,
        y: c_int,
        width: c_uint,
        height: c_uint,
        border_width: c_uint,
        border: c_ulong,
        background: c_ulong,
    ) -> Window;
    fn XMapWindow(dpy: *mut Display, w: Window) -> c_int;
    fn XUnmapWindow(dpy: *mut Display, w: Window) -> c_int;
    fn XMoveResizeWindow(
        dpy: *mut Display,
        w: Window,
        x: c_int,
        y: c_int,
        width: c_uint,
        height: c_uint,
    ) -> c_int;
    fn XDestroyWindow(dpy: *mut Display, w: Window) -> c_int;
    fn XFlush(dpy: *mut Display) -> c_int;
    fn XReparentWindow(dpy: *mut Display, w: Window, parent: Window, x: c_int, y: c_int) -> c_int;
}

/// X11 子窗口表面。
///
/// `display` 以 `usize` 存放（`Display*`），这样结构体自动 `Send + Sync`。
pub(crate) struct X11Surface {
    kind: HostKind,
    /// `Display*`
    display: usize,
    /// 子窗口 id（给 mpv 的 wid）。
    window: Window,
    /// 父窗口 id（保留给上层调试/将来换父窗口用）。
    #[allow(dead_code)]
    parent: Window,
    /// `true` 表示 Display 由本结构打开，Drop 时要关闭。
    owns_display: bool,
    size: Mutex<(u32, u32)>,
    hole: Mutex<RectPx>,
}

impl X11Surface {
    fn dpy(&self) -> *mut Display {
        self.display as *mut Display
    }

    fn window_size(&self) -> (u32, u32) {
        *lock(&self.size)
    }

    /// 把子窗口摆到 `rect`（已裁剪）。
    fn apply_hole(&self, rect: RectPx) {
        if self.window == 0 {
            return;
        }
        // SAFETY: display/window 由 XCreateSimpleWindow 创建且在此前校验过非空；
        // XMoveResizeWindow 只是发送异步请求，不涉及内存安全。
        unsafe {
            XMoveResizeWindow(
                self.dpy(),
                self.window,
                rect.x as c_int,
                rect.y as c_int,
                rect.w as c_uint,
                rect.h as c_uint,
            );
            XFlush(self.dpy());
        }
    }
}

impl Surface for X11Surface {
    fn kind(&self) -> HostKind {
        self.kind
    }

    fn handle(&self) -> usize {
        self.window as usize
    }

    fn size(&self) -> (u32, u32) {
        self.window_size()
    }

    fn set_size(&self, w: u32, h: u32) {
        let size = (w.max(1), h.max(1));
        *lock(&self.size) = size;
        let mut hole = lock(&self.hole);
        *hole = clamp_rect(*hole, size.0, size.1);
        let rect = *hole;
        drop(hole);
        self.apply_hole(rect);
    }

    fn set_hole(&self, rect: RectPx) {
        let (w, h) = self.window_size();
        let rect = clamp_rect(rect, w, h);
        *lock(&self.hole) = rect;
        self.apply_hole(rect);
    }

    fn hole(&self) -> RectPx {
        *lock(&self.hole)
    }

    fn clear_hole(&self) {
        let (w, h) = self.window_size();
        self.set_hole(RectPx::from_size(w, h));
    }

    fn set_visible(&self, visible: bool) {
        if self.window == 0 {
            return;
        }
        // SAFETY: 同 apply_hole，window/display 有效。
        unsafe {
            if visible {
                XMapWindow(self.dpy(), self.window);
            } else {
                XUnmapWindow(self.dpy(), self.window);
            }
            XFlush(self.dpy());
        }
    }

    fn needs_margins(&self) -> bool {
        false
    }
}

impl Drop for X11Surface {
    fn drop(&mut self) {
        // SAFETY: window/display 在本结构存活期间有效。
        unsafe {
            if self.window != 0 {
                XDestroyWindow(self.dpy(), self.window);
                XFlush(self.dpy());
            }
            if self.owns_display {
                XCloseDisplay(self.dpy());
            }
        }
        self.window = 0;
    }
}

/// 当前会话是否是纯 Wayland（无法用 X11 子窗口）。
fn is_wayland_only() -> bool {
    let has_wayland_display = std::env::var_os("WAYLAND_DISPLAY").is_some();
    let has_x11_display = std::env::var_os("DISPLAY").is_some();
    if has_wayland_display && !has_x11_display {
        return true;
    }
    match std::env::var("XDG_SESSION_TYPE") {
        Ok(v) => v.trim().eq_ignore_ascii_case("wayland"),
        Err(_) => false,
    }
}

/// 在父窗口里创建一个无边框子窗口。
pub(crate) fn open(
    native: NativeHandle,
    size: (u32, u32),
) -> Result<Box<dyn Surface>, SurfaceError> {
    if is_wayland_only() {
        return Err(SurfaceError::Unsupported(
            "wayland inline 暂不支持".to_string(),
        ));
    }

    let (display, owns_display) = match native.display {
        Some(d) if d != 0 => (d, false),
        _ => {
            // SAFETY: 传 NULL 表示使用 $DISPLAY。
            let d = unsafe { XOpenDisplay(std::ptr::null()) };
            if d.is_null() {
                return Err(SurfaceError::Platform(
                    "XOpenDisplay 失败：无法连接 X11（$DISPLAY 是否有效？）".to_string(),
                ));
            }
            (d as usize, true)
        }
    };
    let dpy = display as *mut Display;

    let parent = native.window as Window;
    // SAFETY: dpy 非空；XDefaultScreen/XRootWindow 只读 display 信息。
    let parent = if parent != 0 {
        parent
    } else {
        unsafe { XRootWindow(dpy, XDefaultScreen(dpy)) }
    };

    let (w, h) = (size.0.max(1), size.1.max(1));
    // SAFETY: dpy/parent 有效；创建失败时返回 0，下面会检查。
    let window = unsafe {
        XCreateSimpleWindow(
            dpy,
            parent,
            0,
            0,
            w as c_uint,
            h as c_uint,
            0, // 无边框
            0, // border pixel（无边框时无效）
            0, // background = 黑
        )
    };
    if window == 0 {
        // SAFETY: display 由本函数打开或由上层提供，关闭自己打开的即可。
        unsafe {
            if owns_display {
                XCloseDisplay(dpy);
            }
        }
        return Err(SurfaceError::Platform(
            "XCreateSimpleWindow 失败：无法创建 X11 子窗口".to_string(),
        ));
    }

    // SAFETY: window 刚创建且有效。
    unsafe {
        XMapWindow(dpy, window);
        XFlush(dpy);
    }

    Ok(Box::new(X11Surface {
        kind: native.kind,
        display,
        window,
        parent,
        owns_display,
        size: Mutex::new((w, h)),
        hole: Mutex::new(RectPx::from_size(w, h)),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 纯状态测试：window = 0 时不触发任何 Xlib 调用。
    fn surface(size: (u32, u32)) -> X11Surface {
        X11Surface {
            kind: HostKind::Main,
            display: 0,
            window: 0,
            parent: 0,
            owns_display: false,
            size: Mutex::new(size),
            hole: Mutex::new(RectPx::from_size(size.0, size.1)),
        }
    }

    #[test]
    fn hole_state_roundtrip() {
        let s = surface((1000, 500));
        assert_eq!(s.hole(), RectPx::new(0, 0, 1000, 500));
        assert!(!s.needs_margins());

        s.set_hole(RectPx::new(100, 50, 200, 100));
        assert_eq!(s.hole(), RectPx::new(100, 50, 200, 100));

        s.set_hole(RectPx::new(900, 450, 500, 500));
        assert_eq!(s.hole(), RectPx::new(900, 450, 100, 50));

        s.clear_hole();
        assert_eq!(s.hole(), RectPx::new(0, 0, 1000, 500));

        s.set_size(640, 360);
        assert_eq!(s.size(), (640, 360));
        assert_eq!(s.hole(), RectPx::new(0, 0, 640, 360));
    }

    #[test]
    fn drop_with_null_window_is_safe() {
        let s = surface((10, 10));
        drop(s);
    }
}
