//! 跨宿主交接协议（预滚 → 等首帧 → 一帧内切换 → 失败回滚）。
//!
//! 与 [`crate::Orchestrator`] 的分工：
//! - `Orchestrator` 决定「是否需要交接、目标是谁、token 如何合并」；
//! - 本模块只负责**一次已经开始的交接**怎么执行，所有会话操作都通过
//!   [`HandoffSessions`] 注入，因此可以完全不依赖 mpv / Tauri 做单测。
//!
//! 关键不变量（与方案 §4.4 对齐）：
//! - 预滚中的目标会话音量恒为 0，不会与源会话同时出声；
//! - 只有收到 `PLAYBACK_RESTART`（首帧就绪）才允许切换；
//! - 任何一步失败都回滚到源会话，且回滚幂等（重复调用无副作用）；
//! - 同一时刻只执行一次交接（单飞由调用方 / `Orchestrator` 保证）。

use std::time::Duration;

use crate::host::SlotId;

/// 预滚默认超时：与方案 §4.5 的 1200ms 一致。
pub const DEFAULT_TIMEOUT: Duration = Duration::from_millis(1200);

/// 一次交接的输入。
#[derive(Clone, Debug, PartialEq)]
pub struct HandoffPlan {
    /// 媒体标识（用于判断目标会话是否已经加载同一部片；不参与播放控制）。
    pub media: String,
    /// 从源会话接管的播放位置（秒）。
    pub position: f64,
    /// 用户期望的音量（0–130）；预滚阶段固定为 0。
    pub volume: f64,
    /// 等首帧的超时。
    pub timeout: Duration,
}

impl HandoffPlan {
    /// 用默认超时构造。
    pub fn new(media: impl Into<String>, position: f64, volume: f64) -> Self {
        Self {
            media: media.into(),
            position: position.max(0.0),
            volume: volume.clamp(0.0, 130.0),
            timeout: DEFAULT_TIMEOUT,
        }
    }

    /// 指定超时（测试 / 直播源等场景）。
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }
}

/// 目标会话 `wait_ready` 的结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WaitOutcome {
    /// 首帧已输出（`PLAYBACK_RESTART`），可以切换。
    Ready,
    /// 超时，必须回滚。
    Timeout,
    /// 目标会话加载 / 播放失败。
    Error(String),
    /// 媒体已播完。
    Ended,
    /// 等待期间目标会话又被新的加载替换。
    Superseded,
}

/// 交接失败原因。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HandoffError {
    /// 目标会话创建 / loadfile 失败。
    Load(String),
    /// 等首帧超时。
    Timeout,
    /// 目标会话报错。
    Target(String),
    /// 目标媒体在就绪前已结束。
    Ended,
    /// 目标会话被新的加载请求替换。
    Superseded,
}

impl HandoffError {
    /// 稳定的错误文案（可直接写入 `playback:error`）。
    pub fn message(&self) -> String {
        match self {
            HandoffError::Load(err) => format!("目标播放器加载失败：{err}"),
            HandoffError::Timeout => "切换超时（首帧未就绪），已回到原画面".to_string(),
            HandoffError::Target(err) => format!("目标播放器播放失败：{err}"),
            HandoffError::Ended => "目标媒体已结束，已回到原画面".to_string(),
            HandoffError::Superseded => "切换被新的请求取代，已回到原画面".to_string(),
        }
    }
}

/// 一次交接的结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HandoffOutcome {
    /// 已切到目标会话（源会话已暂停 / 隐藏）。
    Committed,
    /// 失败并已回滚到源会话。
    RolledBack(HandoffError),
}

/// 交接需要的最小会话能力（由 src-tauri 用真实 `Player` 实现，测试用 Fake）。
pub trait HandoffSessions {
    /// 该槽位当前是否有可用会话。
    fn has(&mut self, slot: SlotId) -> bool;

    /// 加载媒体并以 `volume` 起播（预滚传 0）。
    ///
    /// 实现可以复用已加载同一媒体的会话（seek 而不是重新 loadfile）。
    fn load(
        &mut self,
        slot: SlotId,
        media: &str,
        position: f64,
        volume: f64,
    ) -> Result<(), String>;

    /// 等目标会话首帧就绪（事件驱动，不轮询）。
    fn wait_ready(&mut self, slot: SlotId, timeout: Duration) -> WaitOutcome;

    /// 暂停会话（实现应同时静音，保证不会在切换间隙出声）。
    fn pause(&mut self, slot: SlotId);

    /// 恢复播放并设置目标音量。
    fn play(&mut self, slot: SlotId, volume: f64);

    /// 显示 / 隐藏会话的原生画面。
    fn set_visible(&mut self, slot: SlotId, visible: bool);
}

/// 执行一次交接。
///
/// - `from`：当前正在播放的槽位；
/// - `to`：目标槽位；
/// - 源槽位不存在时按「冷启动」处理：只加载并显示目标，不回滚源。
pub fn run_handoff<S: HandoffSessions>(
    sessions: &mut S,
    from: SlotId,
    to: SlotId,
    plan: &HandoffPlan,
) -> HandoffOutcome {
    if from == to {
        return HandoffOutcome::Committed;
    }

    let has_source = sessions.has(from);

    // 1) 预滚：目标会话静音起播（volume=0），保证解码器真正跑起来。
    if let Err(err) = sessions.load(to, &plan.media, plan.position, 0.0) {
        if has_source {
            rollback(sessions, from, to, plan.volume);
        } else {
            sessions.pause(to);
            sessions.set_visible(to, false);
        }
        return HandoffOutcome::RolledBack(HandoffError::Load(err));
    }

    // 2) 等首帧：只认 PLAYBACK_RESTART，禁止轮询。
    let error = match sessions.wait_ready(to, plan.timeout) {
        WaitOutcome::Ready => None,
        WaitOutcome::Timeout => Some(HandoffError::Timeout),
        WaitOutcome::Error(err) => Some(HandoffError::Target(err)),
        WaitOutcome::Ended => Some(HandoffError::Ended),
        WaitOutcome::Superseded => Some(HandoffError::Superseded),
    };
    if let Some(error) = error {
        if has_source {
            rollback(sessions, from, to, plan.volume);
        } else {
            sessions.pause(to);
            sessions.set_visible(to, false);
        }
        return HandoffOutcome::RolledBack(error);
    }

    // 3) 一帧内完成音频与可见性切换：先停源（含静音）再开目标。
    if has_source {
        sessions.pause(from);
        sessions.set_visible(from, false);
    }
    sessions.play(to, plan.volume);
    sessions.set_visible(to, true);

    HandoffOutcome::Committed
}

/// 回滚：目标停用并隐藏，源恢复音量与可见性。幂等。
fn rollback<S: HandoffSessions>(sessions: &mut S, from: SlotId, to: SlotId, volume: f64) {
    sessions.pause(to);
    sessions.set_visible(to, false);
    sessions.play(from, volume);
    sessions.set_visible(from, true);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 记录调用顺序的假会话。
    struct Fake {
        present: [bool; 2],
        ready: WaitOutcome,
        load_error: Option<String>,
        calls: Vec<String>,
    }

    impl Fake {
        fn new() -> Self {
            Self {
                present: [true, true],
                ready: WaitOutcome::Ready,
                load_error: None,
                calls: Vec::new(),
            }
        }

        fn without_source() -> Self {
            let mut fake = Self::new();
            fake.present[0] = false;
            fake
        }

        fn calls(&self) -> Vec<&str> {
            self.calls.iter().map(String::as_str).collect()
        }
    }

    fn ix(slot: SlotId) -> usize {
        match slot {
            SlotId::Inline => 0,
            SlotId::Stage => 1,
        }
    }

    fn name(slot: SlotId) -> &'static str {
        match slot {
            SlotId::Inline => "inline",
            SlotId::Stage => "stage",
        }
    }

    impl HandoffSessions for Fake {
        fn has(&mut self, slot: SlotId) -> bool {
            self.present[ix(slot)]
        }

        fn load(
            &mut self,
            slot: SlotId,
            media: &str,
            position: f64,
            volume: f64,
        ) -> Result<(), String> {
            self.calls.push(format!(
                "load:{}:{media}:{position:.1}:{volume:.0}",
                name(slot)
            ));
            if let Some(err) = &self.load_error {
                return Err(err.clone());
            }
            self.present[ix(slot)] = true;
            Ok(())
        }

        fn wait_ready(&mut self, slot: SlotId, timeout: Duration) -> WaitOutcome {
            self.calls
                .push(format!("wait:{}:{}", name(slot), timeout.as_millis()));
            self.ready.clone()
        }

        fn pause(&mut self, slot: SlotId) {
            self.calls.push(format!("pause:{}", name(slot)));
        }

        fn play(&mut self, slot: SlotId, volume: f64) {
            self.calls.push(format!("play:{}:{volume:.0}", name(slot)));
        }

        fn set_visible(&mut self, slot: SlotId, visible: bool) {
            self.calls.push(format!(
                "visible:{}:{}",
                name(slot),
                if visible { "on" } else { "off" }
            ));
        }
    }

    #[test]
    fn success_preloads_muted_then_swaps_in_one_frame() {
        let mut fake = Fake::new();
        let plan = HandoffPlan::new("ep1", 42.5, 80.0);

        assert_eq!(
            run_handoff(&mut fake, SlotId::Inline, SlotId::Stage, &plan),
            HandoffOutcome::Committed
        );
        assert_eq!(
            fake.calls(),
            vec![
                "load:stage:ep1:42.5:0",
                "wait:stage:1200",
                "pause:inline",
                "visible:inline:off",
                "play:stage:80",
                "visible:stage:on",
            ]
        );
    }

    #[test]
    fn timeout_rolls_back_to_source() {
        let mut fake = Fake::new();
        fake.ready = WaitOutcome::Timeout;
        let plan = HandoffPlan::new("ep2", 10.0, 65.0);

        assert_eq!(
            run_handoff(&mut fake, SlotId::Stage, SlotId::Inline, &plan),
            HandoffOutcome::RolledBack(HandoffError::Timeout)
        );
        assert_eq!(
            fake.calls(),
            vec![
                "load:inline:ep2:10.0:0",
                "wait:inline:1200",
                "pause:inline",
                "visible:inline:off",
                "play:stage:65",
                "visible:stage:on",
            ]
        );
    }

    #[test]
    fn load_failure_rolls_back_without_waiting() {
        let mut fake = Fake::new();
        fake.load_error = Some("404".to_string());
        let plan = HandoffPlan::new("ep3", 0.0, 70.0);

        assert_eq!(
            run_handoff(&mut fake, SlotId::Inline, SlotId::Stage, &plan),
            HandoffOutcome::RolledBack(HandoffError::Load("404".to_string()))
        );
        assert_eq!(
            fake.calls(),
            vec![
                "load:stage:ep3:0.0:0",
                "pause:stage",
                "visible:stage:off",
                "play:inline:70",
                "visible:inline:on",
            ]
        );
    }

    #[test]
    fn target_error_and_ended_roll_back() {
        for (ready, expected) in [
            (
                WaitOutcome::Error("解码失败".to_string()),
                HandoffError::Target("解码失败".to_string()),
            ),
            (WaitOutcome::Ended, HandoffError::Ended),
            (WaitOutcome::Superseded, HandoffError::Superseded),
        ] {
            let mut fake = Fake::new();
            fake.ready = ready;
            let plan = HandoffPlan::new("ep", 1.0, 55.0);
            assert_eq!(
                run_handoff(&mut fake, SlotId::Inline, SlotId::Stage, &plan),
                HandoffOutcome::RolledBack(expected)
            );
            assert_eq!(fake.calls()[2], "pause:stage");
            assert_eq!(fake.calls()[3], "visible:stage:off");
            assert_eq!(fake.calls()[4], "play:inline:55");
            assert_eq!(fake.calls()[5], "visible:inline:on");
        }
    }

    #[test]
    fn cold_start_without_source_only_touches_target() {
        let mut fake = Fake::without_source();
        let plan = HandoffPlan::new("ep4", 0.0, 90.0);

        assert_eq!(
            run_handoff(&mut fake, SlotId::Inline, SlotId::Stage, &plan),
            HandoffOutcome::Committed
        );
        assert_eq!(
            fake.calls(),
            vec!["load:stage:ep4:0.0:0", "wait:stage:1200", "play:stage:90", "visible:stage:on"]
        );

        // 冷启动失败：只停用目标，不去「恢复」一个不存在的源。
        let mut fake = Fake::without_source();
        fake.ready = WaitOutcome::Timeout;
        assert_eq!(
            run_handoff(&mut fake, SlotId::Inline, SlotId::Stage, &plan),
            HandoffOutcome::RolledBack(HandoffError::Timeout)
        );
        assert_eq!(
            fake.calls(),
            vec![
                "load:stage:ep4:0.0:0",
                "wait:stage:1200",
                "pause:stage",
                "visible:stage:off",
            ]
        );
    }

    #[test]
    fn same_slot_is_a_noop() {
        let mut fake = Fake::new();
        let plan = HandoffPlan::new("ep", 0.0, 50.0);
        assert_eq!(
            run_handoff(&mut fake, SlotId::Inline, SlotId::Inline, &plan),
            HandoffOutcome::Committed
        );
        assert!(fake.calls().is_empty());
    }

    #[test]
    fn rollback_is_idempotent() {
        let mut fake = Fake::new();
        fake.ready = WaitOutcome::Timeout;
        let plan = HandoffPlan::new("ep", 0.0, 40.0);
        let _ = run_handoff(&mut fake, SlotId::Inline, SlotId::Stage, &plan);
        let first = fake.calls().len();
        let _ = run_handoff(&mut fake, SlotId::Inline, SlotId::Stage, &plan);
        // 第二次仍然执行完整的预滚 + 回滚，不依赖第一次残留的状态。
        assert_eq!(fake.calls().len(), first * 2);
    }

    #[test]
    fn plan_clamps_and_defaults() {
        let plan = HandoffPlan::new("x", -3.0, 400.0);
        assert_eq!(plan.position, 0.0);
        assert_eq!(plan.volume, 130.0);
        assert_eq!(plan.timeout, DEFAULT_TIMEOUT);
        assert_eq!(
            HandoffPlan::new("x", 1.0, 1.0)
                .with_timeout(Duration::from_millis(50))
                .timeout,
            Duration::from_millis(50)
        );
    }

    #[test]
    fn error_messages_are_user_readable() {
        assert!(HandoffError::Timeout.message().contains("切换超时"));
        assert!(HandoffError::Load("404".into()).message().contains("404"));
    }
}
