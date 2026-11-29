//! 播放宿主状态机与跨窗口交接（handoff）状态机。
//!
//! 设计要点：
//! - 只有跨 [`SlotId`]（Inline ↔ Stage）才需要交接；
//! - 同一个 slot 内部的形态切换（例如 Stage 的 Window/Pip/Fullscreen）是瞬时完成的，
//!   由 [`Orchestrator::request`] 直接提交，不产生过渡、不占 token；
//! - 过渡期间只保留「最后一个」目标，避免请求排队导致画面来回搬运。

use std::time::{Duration, Instant};

/// 播放宿主所在的 slot：内嵌在详情页，或独立 stage 窗口。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SlotId {
    Inline,
    Stage,
}

/// stage 窗口的三种形态。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StageMode {
    Window,
    Pip,
    Fullscreen,
}

/// 用户可以看到的宿主形态，也是所有状态机请求的输入。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostTarget {
    Inline,
    InlineFullscreen,
    StageWindow,
    StagePip,
    StageFullscreen,
}

impl HostTarget {
    /// 该目标属于哪个 slot。
    pub fn slot(self) -> SlotId {
        match self {
            HostTarget::Inline | HostTarget::InlineFullscreen => SlotId::Inline,
            HostTarget::StageWindow | HostTarget::StagePip | HostTarget::StageFullscreen => {
                SlotId::Stage
            }
        }
    }

    /// 若是 stage 目标，返回对应形态。
    pub fn stage_mode(self) -> Option<StageMode> {
        match self {
            HostTarget::StageWindow => Some(StageMode::Window),
            HostTarget::StagePip => Some(StageMode::Pip),
            HostTarget::StageFullscreen => Some(StageMode::Fullscreen),
            HostTarget::Inline | HostTarget::InlineFullscreen => None,
        }
    }

    /// 目标是否位于 stage slot。
    pub fn is_stage(self) -> bool {
        self.stage_mode().is_some()
    }

    /// 目标对应的稳定宿主状态。
    fn state(self) -> HostState {
        match self {
            HostTarget::Inline => HostState::Inline,
            HostTarget::InlineFullscreen => HostState::InlineFullscreen,
            HostTarget::StageWindow => HostState::Stage(StageMode::Window),
            HostTarget::StagePip => HostState::Stage(StageMode::Pip),
            HostTarget::StageFullscreen => HostState::Stage(StageMode::Fullscreen),
        }
    }
}

/// 当前宿主状态。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostState {
    Inline,
    InlineFullscreen,
    Stage(StageMode),
}

impl HostState {
    fn slot(self) -> SlotId {
        match self {
            HostState::Inline | HostState::InlineFullscreen => SlotId::Inline,
            HostState::Stage(_) => SlotId::Stage,
        }
    }
}

/// `request` 的结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    /// 需要做一次跨会话交接。
    Start { from: SlotId, to: SlotId, token: u64 },
    /// 不需要交接：同一 slot（stage 内部三态切换，或重复设置同一目标）。
    Instant,
    /// 正在交接，本次请求已合并为「过渡结束后的目标」。
    Coalesced { token: u64 },
}

/// 一次进行中的交接。
#[derive(Clone, Copy, Debug)]
struct Transition {
    token: u64,
    from: SlotId,
    to: SlotId,
    target: HostTarget,
}

/// 宿主状态机 + 交接状态机。
pub struct Orchestrator {
    state: HostState,
    transition: Option<Transition>,
    pending: Option<HostTarget>,
    next_token: u64,
}

impl Orchestrator {
    /// 创建状态机，初始为 [`HostState::Inline`]。
    pub fn new() -> Self {
        Self {
            state: HostState::Inline,
            transition: None,
            pending: None,
            next_token: 1,
        }
    }

    /// 当前已提交的稳定状态。
    pub fn state(&self) -> HostState {
        self.state
    }

    /// 是否有交接正在进行。
    pub fn in_transition(&self) -> bool {
        self.transition.is_some()
    }

    /// 过渡结束后要应用的目标（仅过渡期间有意义）。
    pub fn pending(&self) -> Option<HostTarget> {
        self.pending
    }

    /// 用户请求切到某个宿主形态。
    pub fn request(&mut self, target: HostTarget) -> Decision {
        if let Some(transition) = self.transition {
            // 过渡期间不排队多个目标，只保留最后一个。
            self.pending = Some(target);
            return Decision::Coalesced {
                token: transition.token,
            };
        }
        self.begin(target)
    }

    /// 真正驱动状态：必要时开启新交接，否则瞬时提交。
    fn begin(&mut self, target: HostTarget) -> Decision {
        let target_state = target.state();
        if target_state == self.state {
            return Decision::Instant;
        }
        if self.state.slot() == target.slot() {
            // 同一 slot 内部形态切换：不交接、不 seek、不动 mpv。
            self.state = target_state;
            return Decision::Instant;
        }

        let token = self.next_token;
        self.next_token += 1;
        let transition = Transition {
            token,
            from: self.state.slot(),
            to: target.slot(),
            target,
        };
        self.transition = Some(transition);
        Decision::Start {
            from: transition.from,
            to: transition.to,
            token,
        }
    }

    /// 交接成功：提交状态；如果有 pending 目标则应用它。
    pub fn complete(&mut self, token: u64) -> Result<Next, Error> {
        let expected = match &self.transition {
            Some(transition) => transition.token,
            None => return Err(Error::NoTransition),
        };
        if token != expected {
            return Err(Error::TokenMismatch {
                expected,
                actual: token,
            });
        }

        let transition = self
            .transition
            .take()
            .expect("transition checked above");
        self.state = transition.target.state();

        if let Some(pending) = self.pending.take() {
            if pending.state() != self.state {
                let decision = self.begin(pending);
                return Ok(Next::Start(decision));
            }
        }

        Ok(Next::Settled(self.state))
    }

    /// 交接失败：回到 Inline（按约定简化），清 pending。
    pub fn fail(&mut self, token: u64) -> Result<HostState, Error> {
        let expected = match &self.transition {
            Some(transition) => transition.token,
            None => return Err(Error::NoTransition),
        };
        if token != expected {
            return Err(Error::TokenMismatch {
                expected,
                actual: token,
            });
        }

        // 按 API 约定统一回退到 Inline（简化处理，不恢复进入 stage 前的形态）。
        self.transition = None;
        self.pending = None;
        self.state = HostState::Inline;
        Ok(self.state)
    }

    /// 过渡超时判定：`ended_at` 之后经过的时间是否已达到 `timeout`。
    pub fn is_expired(&self, ended_at: Instant, timeout: Duration) -> bool {
        Instant::now()
            .checked_duration_since(ended_at)
            .map(|elapsed| elapsed >= timeout)
            .unwrap_or(false)
    }
}

impl Default for Orchestrator {
    fn default() -> Self {
        Self::new()
    }
}

/// `complete` 之后的走向。
#[derive(Debug, PartialEq, Eq)]
pub enum Next {
    /// 所有目标都已提交，状态稳定。
    Settled(HostState),
    /// 还有 pending 目标，已按它返回下一次决策。
    Start(Decision),
}

/// 状态机错误。
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// 当前没有进行中的交接。
    NoTransition,
    /// 调用方持有的 token 与当前过渡不一致。
    TokenMismatch { expected: u64, actual: u64 },
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start_token(decision: Decision) -> u64 {
        match decision {
            Decision::Start { token, .. } => token,
            other => panic!("expected Start, got {other:?}"),
        }
    }

    #[test]
    fn initial_state_and_equivalent_request_are_instant() {
        let mut orchestrator = Orchestrator::new();
        assert_eq!(orchestrator.state(), HostState::Inline);
        assert!(!orchestrator.in_transition());
        assert_eq!(orchestrator.pending(), None);

        assert_eq!(orchestrator.request(HostTarget::Inline), Decision::Instant);
        assert_eq!(orchestrator.state(), HostState::Inline);
        assert!(!orchestrator.in_transition());
    }

    #[test]
    fn inline_to_stage_window_starts_handoff() {
        let mut orchestrator = Orchestrator::new();
        assert_eq!(
            orchestrator.request(HostTarget::StageWindow),
            Decision::Start {
                from: SlotId::Inline,
                to: SlotId::Stage,
                token: 1,
            }
        );
        assert!(orchestrator.in_transition());
        // 过渡期间稳定状态尚未变化。
        assert_eq!(orchestrator.state(), HostState::Inline);
    }

    #[test]
    fn stage_mode_switches_are_instant_and_commit_state() {
        let mut orchestrator = Orchestrator::new();
        let token = start_token(orchestrator.request(HostTarget::StageWindow));
        assert_eq!(
            orchestrator.complete(token),
            Ok(Next::Settled(HostState::Stage(StageMode::Window)))
        );
        assert_eq!(orchestrator.state(), HostState::Stage(StageMode::Window));

        assert_eq!(orchestrator.request(HostTarget::StagePip), Decision::Instant);
        assert_eq!(orchestrator.state(), HostState::Stage(StageMode::Pip));
        assert!(!orchestrator.in_transition());

        assert_eq!(
            orchestrator.request(HostTarget::StageFullscreen),
            Decision::Instant
        );
        assert_eq!(
            orchestrator.state(),
            HostState::Stage(StageMode::Fullscreen)
        );

        // 重复设置同一目标也是 Instant。
        assert_eq!(
            orchestrator.request(HostTarget::StageFullscreen),
            Decision::Instant
        );
        assert_eq!(
            orchestrator.state(),
            HostState::Stage(StageMode::Fullscreen)
        );
    }

    #[test]
    fn stage_to_inline_starts_handoff() {
        let mut orchestrator = Orchestrator::new();
        let token = start_token(orchestrator.request(HostTarget::StagePip));
        assert_eq!(
            orchestrator.complete(token),
            Ok(Next::Settled(HostState::Stage(StageMode::Pip)))
        );
        assert_eq!(
            orchestrator.request(HostTarget::Inline),
            Decision::Start {
                from: SlotId::Stage,
                to: SlotId::Inline,
                token: 2,
            }
        );
        assert!(orchestrator.in_transition());
    }

    #[test]
    fn inline_fullscreen_stays_inline_and_is_instant() {
        let mut orchestrator = Orchestrator::new();
        assert_eq!(
            orchestrator.request(HostTarget::InlineFullscreen),
            Decision::Instant
        );
        assert_eq!(orchestrator.state(), HostState::InlineFullscreen);

        // inline 内部 fullscreen -> 普通 inline 也是 Instant。
        assert_eq!(orchestrator.request(HostTarget::Inline), Decision::Instant);
        assert_eq!(orchestrator.state(), HostState::Inline);

        // 从 inline fullscreen 去 stage 仍然需要交接，from 是 Inline。
        orchestrator.request(HostTarget::InlineFullscreen);
        assert_eq!(
            orchestrator.request(HostTarget::StageFullscreen),
            Decision::Start {
                from: SlotId::Inline,
                to: SlotId::Stage,
                token: 1,
            }
        );
        assert_eq!(
            orchestrator.complete(1),
            Ok(Next::Settled(HostState::Stage(StageMode::Fullscreen)))
        );

        // stage -> inline fullscreen：跨 slot，交接。
        assert_eq!(
            orchestrator.request(HostTarget::InlineFullscreen),
            Decision::Start {
                from: SlotId::Stage,
                to: SlotId::Inline,
                token: 2,
            }
        );
        assert_eq!(orchestrator.complete(2), Ok(Next::Settled(HostState::InlineFullscreen)));
    }

    #[test]
    fn coalesces_to_last_target_only() {
        let mut orchestrator = Orchestrator::new();
        let token = start_token(orchestrator.request(HostTarget::StageWindow));

        assert_eq!(
            orchestrator.request(HostTarget::StagePip),
            Decision::Coalesced { token }
        );
        assert_eq!(orchestrator.pending(), Some(HostTarget::StagePip));

        assert_eq!(
            orchestrator.request(HostTarget::StageFullscreen),
            Decision::Coalesced { token }
        );
        assert_eq!(orchestrator.pending(), Some(HostTarget::StageFullscreen));

        assert_eq!(
            orchestrator.request(HostTarget::Inline),
            Decision::Coalesced { token }
        );
        // 只保留最后一个目标。
        assert_eq!(orchestrator.pending(), Some(HostTarget::Inline));
        // token 没有变化，仍然是当前过渡的 token。
        assert_eq!(orchestrator.pending(), Some(HostTarget::Inline));

        assert_eq!(
            orchestrator.complete(token),
            Ok(Next::Start(Decision::Start {
                from: SlotId::Stage,
                to: SlotId::Inline,
                token: token + 1,
            }))
        );
        assert_eq!(orchestrator.pending(), None);
        assert_eq!(orchestrator.state(), HostState::Stage(StageMode::Window));
        assert!(orchestrator.in_transition());
    }

    #[test]
    fn complete_with_different_pending_starts_next_handoff() {
        let mut orchestrator = Orchestrator::new();
        let token = start_token(orchestrator.request(HostTarget::StageWindow));
        orchestrator.request(HostTarget::Inline);

        let next = orchestrator.complete(token).expect("complete");
        assert_eq!(
            next,
            Next::Start(Decision::Start {
                from: SlotId::Stage,
                to: SlotId::Inline,
                token: 2,
            })
        );
        assert_eq!(orchestrator.pending(), None);
        assert_eq!(orchestrator.state(), HostState::Stage(StageMode::Window));
        assert!(orchestrator.in_transition());
    }

    #[test]
    fn complete_with_same_pending_settles_and_clears() {
        let mut orchestrator = Orchestrator::new();
        let token = start_token(orchestrator.request(HostTarget::StageWindow));
        orchestrator.request(HostTarget::StageWindow);

        assert_eq!(
            orchestrator.complete(token),
            Ok(Next::Settled(HostState::Stage(StageMode::Window)))
        );
        assert_eq!(orchestrator.pending(), None);
        assert!(!orchestrator.in_transition());
        assert_eq!(orchestrator.state(), HostState::Stage(StageMode::Window));
    }

    #[test]
    fn complete_with_same_slot_pending_applies_instantly() {
        let mut orchestrator = Orchestrator::new();
        let token = start_token(orchestrator.request(HostTarget::StageWindow));
        orchestrator.request(HostTarget::StagePip);

        // pending 与提交后的状态不同，但没有跨 slot：返回 Start(Instant)，
        // 状态已经瞬时提交，不再产生过渡。
        assert_eq!(
            orchestrator.complete(token),
            Ok(Next::Start(Decision::Instant))
        );
        assert_eq!(orchestrator.state(), HostState::Stage(StageMode::Pip));
        assert!(!orchestrator.in_transition());
        assert_eq!(orchestrator.pending(), None);
    }

    #[test]
    fn token_mismatch_keeps_state_and_transition() {
        let mut orchestrator = Orchestrator::new();
        let token = start_token(orchestrator.request(HostTarget::StageWindow));

        assert_eq!(
            orchestrator.complete(token + 100),
            Err(Error::TokenMismatch {
                expected: token,
                actual: token + 100,
            })
        );
        assert_eq!(orchestrator.state(), HostState::Inline);
        assert!(orchestrator.in_transition());

        // 正确的 token 仍然可以完成。
        assert_eq!(
            orchestrator.complete(token),
            Ok(Next::Settled(HostState::Stage(StageMode::Window)))
        );
    }

    #[test]
    fn complete_without_transition_errors() {
        let mut orchestrator = Orchestrator::new();
        assert_eq!(orchestrator.complete(1), Err(Error::NoTransition));
        assert_eq!(orchestrator.state(), HostState::Inline);
    }

    #[test]
    fn fail_returns_to_inline_and_clears_pending() {
        let mut orchestrator = Orchestrator::new();
        let token = start_token(orchestrator.request(HostTarget::StageFullscreen));
        orchestrator.request(HostTarget::Inline);

        assert_eq!(orchestrator.fail(token), Ok(HostState::Inline));
        assert_eq!(orchestrator.state(), HostState::Inline);
        assert!(!orchestrator.in_transition());
        assert_eq!(orchestrator.pending(), None);
    }

    #[test]
    fn fail_token_errors() {
        let mut orchestrator = Orchestrator::new();
        assert_eq!(orchestrator.fail(1), Err(Error::NoTransition));

        let token = start_token(orchestrator.request(HostTarget::StageWindow));
        assert_eq!(
            orchestrator.fail(token + 1),
            Err(Error::TokenMismatch {
                expected: token,
                actual: token + 1,
            })
        );
        assert!(orchestrator.in_transition());
        assert_eq!(orchestrator.fail(token), Ok(HostState::Inline));
    }

    #[test]
    fn tokens_are_monotonic_and_never_reused() {
        let mut orchestrator = Orchestrator::new();

        assert_eq!(
            orchestrator.request(HostTarget::StageWindow),
            Decision::Start {
                from: SlotId::Inline,
                to: SlotId::Stage,
                token: 1,
            }
        );
        assert_eq!(
            orchestrator.complete(1),
            Ok(Next::Settled(HostState::Stage(StageMode::Window)))
        );

        assert_eq!(
            orchestrator.request(HostTarget::Inline),
            Decision::Start {
                from: SlotId::Stage,
                to: SlotId::Inline,
                token: 2,
            }
        );
        assert_eq!(orchestrator.fail(2), Ok(HostState::Inline));

        // 失败也不复用 token。
        assert_eq!(
            orchestrator.request(HostTarget::StagePip),
            Decision::Start {
                from: SlotId::Inline,
                to: SlotId::Stage,
                token: 3,
            }
        );
        assert_eq!(
            orchestrator.complete(3),
            Ok(Next::Settled(HostState::Stage(StageMode::Pip)))
        );
    }

    #[test]
    fn is_expired_boundaries() {
        let orchestrator = Orchestrator::new();
        let now = Instant::now();

        assert!(!orchestrator.is_expired(now, Duration::from_secs(60)));
        assert!(orchestrator.is_expired(now, Duration::ZERO));

        let past = now.checked_sub(Duration::from_secs(60)).expect("past");
        assert!(orchestrator.is_expired(past, Duration::from_secs(60)));
        assert!(orchestrator.is_expired(past, Duration::from_secs(30)));
        assert!(!orchestrator.is_expired(past, Duration::from_secs(600)));

        let future = now.checked_add(Duration::from_secs(60)).expect("future");
        assert!(!orchestrator.is_expired(future, Duration::ZERO));
    }

    #[test]
    fn host_target_mapping() {
        assert_eq!(HostTarget::Inline.slot(), SlotId::Inline);
        assert_eq!(HostTarget::Inline.stage_mode(), None);
        assert!(!HostTarget::Inline.is_stage());

        assert_eq!(HostTarget::InlineFullscreen.slot(), SlotId::Inline);
        assert_eq!(HostTarget::InlineFullscreen.stage_mode(), None);
        assert!(!HostTarget::InlineFullscreen.is_stage());

        assert_eq!(HostTarget::StageWindow.slot(), SlotId::Stage);
        assert_eq!(
            HostTarget::StageWindow.stage_mode(),
            Some(StageMode::Window)
        );
        assert!(HostTarget::StageWindow.is_stage());

        assert_eq!(HostTarget::StagePip.slot(), SlotId::Stage);
        assert_eq!(HostTarget::StagePip.stage_mode(), Some(StageMode::Pip));
        assert!(HostTarget::StagePip.is_stage());

        assert_eq!(HostTarget::StageFullscreen.slot(), SlotId::Stage);
        assert_eq!(
            HostTarget::StageFullscreen.stage_mode(),
            Some(StageMode::Fullscreen)
        );
        assert!(HostTarget::StageFullscreen.is_stage());
    }
}
