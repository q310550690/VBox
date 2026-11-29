//! VBox 视频表面抽象。
//!
//! 本 crate 只负责"给 mpv 一块原生窗口"这件事，不链接 mpv 本身：
//!
//! - Windows：包一层已有 HWND，挖洞交给 mpv 的 `video-margin-ratio-*`；
//! - macOS：包一层已有 `NSView*`（NSView 由 src-tauri 的 objc2 创建）；
//! - Linux：X11 下创建无边框子窗口；纯 Wayland 暂不支持。
//!
//! 不依赖任何外部 crate，平台 API 全部手写 `extern` 声明。

pub mod rect;
pub mod surface;

#[cfg(windows)]
mod win32;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "linux")]
mod linux;

use surface::{NativeHandle, Surface, SurfaceError};

/// 内部用：拿锁并在中毒时继续使用内部值（表面状态是纯数据，不存在一致性破坏）。
pub(crate) fn lock<T>(m: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    match m.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

/// 创建平台表面。
///
/// - `native.window`：Windows = HWND，macOS = NSView*，X11 = 父窗口 id；
/// - `size`：初始客户区尺寸（像素），0 会被提升为 1。
///
/// macOS 只包一层已有 NSView 指针（NSView 由 src-tauri 创建）。
pub fn open(
    native: NativeHandle,
    size: (u32, u32),
) -> Result<Box<dyn Surface>, SurfaceError> {
    #[cfg(windows)]
    {
        win32::open(native, size)
    }

    #[cfg(target_os = "macos")]
    {
        macos::open(native, size)
    }

    #[cfg(target_os = "linux")]
    {
        linux::open(native, size)
    }

    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        let _ = (native, size);
        Err(SurfaceError::Unsupported(format!(
            "当前平台（{}）还没有实现视频表面",
            std::env::consts::OS
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rect::RectPx;

    /// 上面三个平台模块各自有纯状态测试；这里确认 trait 对象能正常装箱使用。
    #[cfg(windows)]
    #[test]
    fn win32_surface_boxed_as_trait_object() {
        let s = win32::Win32Surface::for_test(surface::HostKind::Main, (800, 600));
        let boxed: Box<dyn Surface> = Box::new(s);

        assert_eq!(boxed.kind(), surface::HostKind::Main);
        assert_eq!(boxed.size(), (800, 600));
        assert!(boxed.needs_margins());

        boxed.set_hole(RectPx::new(100, 100, 200, 100));
        assert_eq!(boxed.hole(), RectPx::new(100, 100, 200, 100));

        let m = rect::margins_for(boxed.hole(), boxed.size().0, boxed.size().1);
        assert!((m.left - 0.125).abs() < 1e-9);
        assert!((m.top - (100.0 / 600.0)).abs() < 1e-9);

        boxed.clear_hole();
        assert_eq!(boxed.hole(), RectPx::new(0, 0, 800, 600));
    }

    #[test]
    fn surface_error_display_and_error_trait() {
        let e = surface::SurfaceError::Unsupported("wayland inline 暂不支持".to_string());
        let msg = e.to_string();
        assert!(msg.contains("wayland inline 暂不支持"));

        let e: Box<dyn std::error::Error> = Box::new(surface::SurfaceError::Platform(
            "XCreateSimpleWindow 失败".to_string(),
        ));
        assert!(e.to_string().contains("XCreateSimpleWindow"));
    }
}
