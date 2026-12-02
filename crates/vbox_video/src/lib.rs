//! VBox 播放器几何工具。
//!
//! 只做「播放洞 → mpv `video-margin-ratio-*`」的裁剪与比例换算，不持有任何原生窗口：
//!
//! - Windows：`src-tauri` 直接把主窗口 HWND 作为 mpv 的 `wid`，洞由比例限幅实现；
//! - macOS：mpv 用 `gpu-context=macvk` 自建窗口，宿主收养后直接设 frame，不需要换算；
//! - Linux：当前不支持内嵌，见 `src-tauri/src/player.rs::render_handle_for`。
//!
//! 旧的 `Surface` 抽象（win32 / linux 子窗口）从未在运行时使用，已删除；
//! 如果将来做 Linux X11 内嵌，再按实际需要重建，而不是保留占位实现。

pub mod rect;
