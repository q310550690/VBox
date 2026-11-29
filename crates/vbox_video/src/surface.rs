//! 宿主表面抽象：谁提供一块原生窗口给 mpv 渲染。

use std::fmt;

use crate::rect::RectPx;

/// 表面所属的宿主窗口种类。
///
/// - `Main`：主窗口里挖一个洞；
/// - `Stage`：独立的整窗（全屏/投屏/悬浮层）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostKind {
    Main,
    Stage,
}

/// 上层（src-tauri）交给本 crate 的原生句柄。
#[derive(Clone, Copy, Debug)]
pub struct NativeHandle {
    pub kind: HostKind,
    /// Windows: HWND；macOS: NSView*；X11: 父窗口 Window id
    pub window: usize,
    /// X11 / Wayland 需要 Display
    pub display: Option<usize>,
}

/// 创建/操作表面时的错误。
#[derive(Debug)]
pub enum SurfaceError {
    /// 当前环境不支持该表面（例如纯 Wayland 会话）。
    Unsupported(String),
    /// 平台 API 调用失败。
    Platform(String),
}

impl fmt::Display for SurfaceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SurfaceError::Unsupported(msg) => write!(f, "不支持的视频表面：{msg}"),
            SurfaceError::Platform(msg) => write!(f, "视频表面平台错误：{msg}"),
        }
    }
}

impl std::error::Error for SurfaceError {}

/// 一块可以交给 mpv 的原生渲染表面。
pub trait Surface: Send + Sync {
    fn kind(&self) -> HostKind;

    /// 交给 mpv 的 wid（Windows=HWND / X11=子窗口 id / macOS=NSView*）。
    fn handle(&self) -> usize;

    /// 当前表面尺寸（像素）。
    fn size(&self) -> (u32, u32);

    /// 调整表面尺寸（像素）。实现应同时把 `hole` 重新裁剪进新尺寸。
    fn set_size(&self, w: u32, h: u32);

    /// 设置视频可见区域（Windows 只记录，由上层用 `rect::margins_for` 写 mpv 属性）。
    fn set_hole(&self, rect: RectPx);

    /// 当前视频可见区域。
    fn hole(&self) -> RectPx;

    /// 整窗可见（stage 用）。
    fn clear_hole(&self);

    /// 显示/隐藏表面。
    fn set_visible(&self, visible: bool);

    /// Windows = true（需要上层把 hole 换算成 mpv `video-margin-ratio-*`）；
    /// macOS/X11 = false（表面自己按 hole 摆放）。
    fn needs_margins(&self) -> bool;
}
