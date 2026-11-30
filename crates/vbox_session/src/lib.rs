//! VBox 播放会话与交接状态机。
//!
//! - [`Orchestrator`]：宿主形态（Inline / InlineFullscreen / Stage）与跨窗口交接；
//! - [`RetentionPolicy`]：窗口隐藏后 stage 会话/窗口的释放策略。
//!
//! 本 crate 为纯逻辑，无 IO、不依赖 Tauri / 平台 API，可直接用 `cargo test -p vbox_session` 验证。

#![forbid(unsafe_code)]

pub mod handoff;
pub mod host;
pub mod retention;

pub use handoff::{
    run_handoff, HandoffError, HandoffOutcome, HandoffPlan, HandoffSessions, WaitOutcome,
    DEFAULT_TIMEOUT,
};
pub use host::{
    Decision, Error, HostState, HostTarget, Next, Orchestrator, SlotId, StageMode,
};
pub use retention::RetentionPolicy;
