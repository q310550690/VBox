//! Windows 实现：直接包一层已有的 HWND。
//!
//! mpv 用 `wid = HWND` 把视频渲染进主窗口；"挖洞"通过
//! `video-margin-ratio-*` 告诉 mpv 中间/某一块区域才是视频可见区，
//! 所以这里只记录 hole，由上层换算成比例（见 [`crate::rect::margins_for`]）。

use std::ffi::c_void;
use std::sync::Mutex;

use crate::lock;
use crate::rect::{clamp_rect, RectPx};
use crate::surface::{HostKind, NativeHandle, Surface, SurfaceError};

/// `ShowWindow` 的 `SW_HIDE`。
const SW_HIDE: i32 = 0;
/// `ShowWindow` 的 `SW_SHOWNOACTIVATE`：显示但不抢焦点。
const SW_SHOWNOACTIVATE: i32 = 4;

#[link(name = "user32")]
extern "system" {
    fn ShowWindow(hwnd: *mut c_void, cmd: i32) -> i32;
}

/// Windows 宿主表面。
#[derive(Debug)]
pub(crate) struct Win32Surface {
    kind: HostKind,
    hwnd: usize,
    size: Mutex<(u32, u32)>,
    hole: Mutex<RectPx>,
    needs_margins: bool,
}

impl Win32Surface {
    fn new(kind: HostKind, hwnd: usize, size: (u32, u32)) -> Self {
        let size = (size.0.max(1), size.1.max(1));
        Self {
            kind,
            hwnd,
            size: Mutex::new(size),
            hole: Mutex::new(RectPx::from_size(size.0, size.1)),
            needs_margins: true,
        }
    }

    /// 只做状态测试用的构造器：不创建窗口，`hwnd = 0`。
    #[cfg(test)]
    pub(crate) fn for_test(kind: HostKind, size: (u32, u32)) -> Self {
        Self::new(kind, 0, size)
    }

    fn window_size(&self) -> (u32, u32) {
        *lock(&self.size)
    }
}

impl Surface for Win32Surface {
    fn kind(&self) -> HostKind {
        self.kind
    }

    fn handle(&self) -> usize {
        self.hwnd
    }

    fn size(&self) -> (u32, u32) {
        self.window_size()
    }

    fn set_size(&self, w: u32, h: u32) {
        let size = (w.max(1), h.max(1));
        *lock(&self.size) = size;
        // 窗口变小后 hole 可能越界，重新裁剪一次。
        let mut hole = lock(&self.hole);
        *hole = clamp_rect(*hole, size.0, size.1);
    }

    fn set_hole(&self, rect: RectPx) {
        let (w, h) = self.window_size();
        *lock(&self.hole) = clamp_rect(rect, w, h);
    }

    fn hole(&self) -> RectPx {
        *lock(&self.hole)
    }

    fn clear_hole(&self) {
        let (w, h) = self.window_size();
        *lock(&self.hole) = RectPx::from_size(w, h);
    }

    fn set_visible(&self, visible: bool) {
        if self.hwnd == 0 {
            // 测试构造器（或尚未绑定 HWND）时不碰 Win32 API。
            return;
        }
        let cmd = if visible { SW_SHOWNOACTIVATE } else { SW_HIDE };
        // SAFETY: hwnd 由上层提供，是有效的顶层窗口句柄；
        // ShowWindow 对已销毁的句柄返回 0，不会造成内存安全问题。
        unsafe {
            let _ = ShowWindow(self.hwnd as *mut c_void, cmd);
        }
    }

    fn needs_margins(&self) -> bool {
        self.needs_margins
    }
}

/// 包一层已有 HWND。
pub(crate) fn open(
    native: NativeHandle,
    size: (u32, u32),
) -> Result<Box<dyn Surface>, SurfaceError> {
    Ok(Box::new(Win32Surface::new(native.kind, native.window, size)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hole_state_roundtrip() {
        let s = Win32Surface::for_test(HostKind::Main, (1000, 500));

        // 初始 hole = 整窗。
        assert_eq!(s.hole(), RectPx::new(0, 0, 1000, 500));
        assert_eq!(s.size(), (1000, 500));
        assert_eq!(s.handle(), 0);
        assert_eq!(s.kind(), HostKind::Main);
        assert!(s.needs_margins());

        // 设置 hole 后被裁剪进窗口。
        s.set_hole(RectPx::new(100, 50, 200, 100));
        assert_eq!(s.hole(), RectPx::new(100, 50, 200, 100));

        s.set_hole(RectPx::new(-10, -10, 100, 100));
        assert_eq!(s.hole(), RectPx::new(0, 0, 90, 90));

        s.set_hole(RectPx::new(950, 480, 500, 500));
        assert_eq!(s.hole(), RectPx::new(950, 480, 50, 20));

        // clear_hole 回到整窗。
        s.clear_hole();
        assert_eq!(s.hole(), RectPx::new(0, 0, 1000, 500));
    }

    #[test]
    fn set_size_reclamps_hole() {
        let s = Win32Surface::for_test(HostKind::Stage, (1000, 500));
        assert_eq!(s.kind(), HostKind::Stage);

        s.set_hole(RectPx::new(800, 400, 200, 100));
        assert_eq!(s.hole(), RectPx::new(800, 400, 200, 100));

        s.set_size(500, 300);
        assert_eq!(s.size(), (500, 300));
        assert_eq!(s.hole(), RectPx::new(500 - 1, 300 - 1, 1, 1));

        // 尺寸至少为 1。
        s.set_size(0, 0);
        assert_eq!(s.size(), (1, 1));
        assert_eq!(s.hole(), RectPx::new(0, 0, 1, 1));
    }

    #[test]
    fn set_visible_with_null_hwnd_is_noop() {
        let s = Win32Surface::for_test(HostKind::Main, (640, 360));
        s.set_visible(false);
        s.set_visible(true);
        // 只要不 panic、状态不变即可。
        assert_eq!(s.hole(), RectPx::new(0, 0, 640, 360));
    }
}
