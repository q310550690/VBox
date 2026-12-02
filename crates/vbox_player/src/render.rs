//! 渲染目标抽象
//!
//! - Windows / Linux X11：`handle` 直接作为 libmpv 的 `wid`。
//! - macOS：`handle` 非 0 只表示「要内嵌」；mpv 用 `gpu-context=macvk` 自建窗口，
//!   宿主再把它收成子窗口，因此不会把这个指针当 `wid` 用。
//! - `handle = 0`：由 mpv 自建独立窗口（降级方案）。

/// 跨平台渲染目标
#[derive(Debug, Clone)]
pub struct RenderTarget {
    /// 系统窗口句柄（Windows=HWND, macOS=NSView*, Linux=X11 Window id）
    /// 用 usize 承载，跨平台统一；0 表示“降级为独立 mpv 窗口”
    pub handle: usize,
    /// 宽度（像素），用于初始尺寸
    pub width: u32,
    /// 高度（像素）
    pub height: u32,
}

impl RenderTarget {
    /// 绑定到指定窗口句柄
    pub fn from_handle(handle: usize, width: u32, height: u32) -> Self {
        Self {
            handle,
            width,
            height,
        }
    }

    /// 降级：不绑定父窗口，由 mpv 自建独立窗口
    pub fn standalone(width: u32, height: u32) -> Self {
        Self {
            handle: 0,
            width,
            height,
        }
    }
}
