//! vbox_player：VBox 播放内核
//!
//! 对系统 libmpv 的薄封装，提供跨平台的播放控制（open/play/pause/seek/音量/字幕/音轨）。
//! Windows 走 `wid` + d3d11；macOS 走 `gpu-next` + `macvk` 自建窗口（宿主收养），
//! 运行时按片源 gamma 切换 `target-colorspace-hint` 以直通 HDR。

pub mod event; // 播放事件模型
pub mod ffi; // libmpv 动态加载的 C API 子集
pub mod mpv; // 播放器实例与命令
pub mod ready; // 事件驱动的就绪信号（交接等待首帧）
pub mod render; // 渲染目标抽象

// 顶层再导出常用类型，方便上层直接 `use vbox_player::Player;`
pub use event::{EventCallback, PlayerEvent};
pub use mpv::{
    Player, PlayerError, PlayerOptions, PlayerSnapshot, PlayerState, PlayerTrack, StateCallback,
    STATUS_BUFFERING, STATUS_ENDED, STATUS_ERROR, STATUS_IDLE, STATUS_OPENING, STATUS_PAUSED,
    STATUS_PLAYING,
};
pub use ready::ReadyOutcome;
pub use render::RenderTarget;
