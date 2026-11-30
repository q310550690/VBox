//! 播放就绪信号：由 mpv 事件驱动的等待原语（禁止轮询）。
//!
//! 交接（handoff）需要「目标会话第一帧已经出来」这一时刻作为唯一切换点。
//! 本模块把这个时刻建模成 **媒体代际 + 条件变量**：
//!
//! - 每次 `open` / `stop` 推进一代，上一代迟到的事件不会点亮新一代；
//! - `PLAYBACK_RESTART` 表示起播 / seek 完成（首帧已输出），`FILE_LOADED` 表示
//!   解复用器已就绪；
//! - 等待方在条件变量上睡眠，超时 / 错误 / EOF / 关闭都会立即唤醒。
//!
//! 为什么不用轮询：轮询要么把交接延迟拉长（1 帧的切换点被拉成 50–200ms），
//! 要么在错误/EOF 上白等到超时；条件变量能把「事件到达」原样传给等待方。

use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

/// `wait_ready` / `wait_loaded` 的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadyOutcome {
    /// 已达到等待的信号（`wait_ready` = PLAYBACK_RESTART，`wait_loaded` = FILE_LOADED）。
    Ready,
    /// 超时：调用方应回滚/重试，不得假设目标会话已就绪。
    Timeout,
    /// 本次加载或播放失败（`MPV_EVENT_END_FILE` reason=error）。
    Error(String),
    /// 媒体已播完（EOF）。
    Ended,
    /// 播放器已关闭（事件线程退出）。
    Shutdown,
    /// 等待期间又发起了新的加载 / 停止，旧代际已作废。
    Superseded,
}

/// 一代媒体的就绪进度（只在 [`ReadyGate`] 的互斥锁内读写）。
#[derive(Debug, Default)]
struct Readiness {
    /// 最近一次 `begin_load` / `stop` 推进的代际。
    epoch: u64,
    /// 已观察到 `START_FILE` 的代际（0 = 新代际还没真正开始加载）。
    active: u64,
    /// 已观察到 `FILE_LOADED` 的代际。
    loaded: u64,
    /// 已观察到 `PLAYBACK_RESTART` 的代际。
    restarted: u64,
    /// 当前代际的失败原因。
    error: Option<String>,
    /// 当前代际是否已播完。
    ended: bool,
    /// 事件线程是否已退出。
    shutdown: bool,
}

impl Readiness {
    /// 开始一代新加载：清空所有上一代的信号。
    fn begin(&mut self) -> u64 {
        self.epoch = self.epoch.wrapping_add(1);
        self.active = 0;
        self.loaded = 0;
        self.restarted = 0;
        self.error = None;
        self.ended = false;
        self.epoch
    }

    /// 只有「当前代际已经 START_FILE」之后的事件才算数，
    /// 避免上一部片的 FILE_LOADED / PLAYBACK_RESTART 把新片误判为就绪。
    fn on_start_file(&mut self) {
        self.active = self.epoch;
        self.loaded = 0;
        self.restarted = 0;
        self.error = None;
        self.ended = false;
    }

    fn on_file_loaded(&mut self) {
        if self.active == self.epoch {
            self.loaded = self.epoch;
        }
    }

    fn on_playback_restart(&mut self) {
        if self.active == self.epoch {
            self.restarted = self.epoch;
        }
    }

    fn on_error(&mut self, message: String) {
        if self.active == self.epoch {
            self.error = Some(message);
        }
    }

    fn on_ended(&mut self) {
        if self.active == self.epoch {
            self.ended = true;
        }
    }

    /// 给定代际，判断是否已经有结论（`None` = 还需继续等）。
    fn outcome(&self, epoch: u64, need_restart: bool) -> Option<ReadyOutcome> {
        if self.shutdown {
            return Some(ReadyOutcome::Shutdown);
        }
        if self.epoch != epoch {
            return Some(ReadyOutcome::Superseded);
        }
        if let Some(message) = &self.error {
            return Some(ReadyOutcome::Error(message.clone()));
        }
        if self.ended {
            return Some(ReadyOutcome::Ended);
        }
        let signal = if need_restart {
            self.restarted
        } else {
            // 没有 PLAYBACK_RESTART 的媒体（极少见）也接受 FILE_LOADED。
            self.loaded.max(self.restarted)
        };
        (epoch > 0 && signal >= epoch).then_some(ReadyOutcome::Ready)
    }
}

/// 事件线程与等待方共享的就绪门闩。
pub(crate) struct ReadyGate {
    state: Mutex<Readiness>,
    changed: Condvar,
}

impl ReadyGate {
    pub(crate) fn new() -> Self {
        Self {
            state: Mutex::new(Readiness::default()),
            changed: Condvar::new(),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Readiness> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// 当前代际（`open` 之后用它来等待）。
    pub(crate) fn epoch(&self) -> u64 {
        self.lock().epoch
    }

    /// 开始一次新加载，返回新代际。旧代际的等待方会立刻醒来并得到 `Superseded`。
    pub(crate) fn begin_load(&self) -> u64 {
        let epoch = self.lock().begin();
        self.changed.notify_all();
        epoch
    }

    /// 停止播放：推进代际，让仍在等待的旧请求退出。
    pub(crate) fn stop(&self) {
        self.lock().begin();
        self.changed.notify_all();
    }

    pub(crate) fn start_file(&self) {
        self.lock().on_start_file();
        self.changed.notify_all();
    }

    pub(crate) fn file_loaded(&self) {
        self.lock().on_file_loaded();
        self.changed.notify_all();
    }

    pub(crate) fn playback_restart(&self) {
        self.lock().on_playback_restart();
        self.changed.notify_all();
    }

    pub(crate) fn fail(&self, message: impl Into<String>) {
        self.lock().on_error(message.into());
        self.changed.notify_all();
    }

    pub(crate) fn ended(&self) {
        self.lock().on_ended();
        self.changed.notify_all();
    }

    /// 事件线程退出 / 播放器销毁：唤醒所有等待方。
    pub(crate) fn shutdown(&self) {
        self.lock().shutdown = true;
        self.changed.notify_all();
    }

    /// 等 `PLAYBACK_RESTART`（首帧就绪）：跨窗口交接的唯一切换信号。
    pub(crate) fn wait_ready(&self, epoch: u64, timeout: Duration) -> ReadyOutcome {
        self.wait(epoch, timeout, true)
    }

    /// 等 `FILE_LOADED`（解复用器就绪；不保证已出帧）。
    pub(crate) fn wait_loaded(&self, epoch: u64, timeout: Duration) -> ReadyOutcome {
        self.wait(epoch, timeout, false)
    }

    /// 等事件线程退出（`SHUTDOWN` / 播放器销毁）。返回是否在超时前退出。
    pub(crate) fn wait_shutdown(&self, timeout: Duration) -> bool {
        let deadline = deadline_after(timeout);
        let mut state = self.lock();
        loop {
            if state.shutdown {
                return true;
            }
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            let remaining = deadline.saturating_duration_since(now);
            state = self
                .changed
                .wait_timeout(state, remaining)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }

    fn wait(&self, epoch: u64, timeout: Duration, need_restart: bool) -> ReadyOutcome {
        let deadline = deadline_after(timeout);
        let mut state = self.lock();
        loop {
            if let Some(outcome) = state.outcome(epoch, need_restart) {
                return outcome;
            }
            let now = Instant::now();
            if now >= deadline {
                return ReadyOutcome::Timeout;
            }
            let remaining = deadline.saturating_duration_since(now);
            state = self
                .changed
                .wait_timeout(state, remaining)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }
}

/// `Instant + timeout`，溢出时退化为「几乎永远」（而不是 panic）。
fn deadline_after(timeout: Duration) -> Instant {
    let now = Instant::now();
    now.checked_add(timeout).unwrap_or(now)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn wait_without_load_times_out() {
        let gate = ReadyGate::new();
        assert_eq!(gate.epoch(), 0);
        assert_eq!(
            gate.wait_ready(0, Duration::from_millis(20)),
            ReadyOutcome::Timeout
        );
    }

    #[test]
    fn restart_only_counts_for_active_epoch() {
        let gate = ReadyGate::new();
        // 还没 START_FILE 的 PLAYBACK_RESTART（上一部片的迟到事件）不算数。
        gate.playback_restart();
        let epoch = gate.begin_load();
        gate.playback_restart();
        assert_eq!(
            gate.wait_ready(epoch, Duration::from_millis(20)),
            ReadyOutcome::Timeout
        );

        gate.start_file();
        gate.playback_restart();
        assert_eq!(
            gate.wait_ready(epoch, Duration::from_millis(20)),
            ReadyOutcome::Ready
        );
    }

    #[test]
    fn file_loaded_satisfies_wait_loaded_but_not_ready() {
        let gate = ReadyGate::new();
        let epoch = gate.begin_load();
        gate.start_file();
        gate.file_loaded();

        assert_eq!(
            gate.wait_loaded(epoch, Duration::from_millis(20)),
            ReadyOutcome::Ready
        );
        // `wait_ready` 只认 PLAYBACK_RESTART（首帧已输出）；仅有 FILE_LOADED 不能切换。
        assert_eq!(
            gate.wait_ready(epoch, Duration::from_millis(20)),
            ReadyOutcome::Timeout
        );

        gate.playback_restart();
        assert_eq!(
            gate.wait_ready(epoch, Duration::from_millis(20)),
            ReadyOutcome::Ready
        );
    }

    #[test]
    fn start_file_clears_previous_signals() {
        let gate = ReadyGate::new();
        let first = gate.begin_load();
        gate.start_file();
        gate.playback_restart();
        assert_eq!(
            gate.wait_ready(first, Duration::from_millis(20)),
            ReadyOutcome::Ready
        );

        let second = gate.begin_load();
        // begin_load 已经清空；这里再次 START_FILE 也不应把 first 的信号带过来。
        gate.start_file();
        assert_eq!(
            gate.wait_ready(second, Duration::from_millis(20)),
            ReadyOutcome::Timeout
        );
    }

    #[test]
    fn error_wakes_and_is_reported() {
        let gate = ReadyGate::new();
        let epoch = gate.begin_load();
        gate.start_file();
        gate.fail("播放失败: 404");

        assert_eq!(
            gate.wait_ready(epoch, Duration::from_secs(1)),
            ReadyOutcome::Error("播放失败: 404".to_string())
        );
        // 错误后即使再收到 restart 也不应改判为就绪。
        gate.playback_restart();
        assert!(matches!(
            gate.wait_ready(epoch, Duration::from_millis(20)),
            ReadyOutcome::Error(_)
        ));
    }

    #[test]
    fn eof_wakes_and_is_reported() {
        let gate = ReadyGate::new();
        let epoch = gate.begin_load();
        gate.start_file();
        gate.ended();
        assert_eq!(
            gate.wait_ready(epoch, Duration::from_secs(1)),
            ReadyOutcome::Ended
        );
    }

    #[test]
    fn newer_load_supersedes_old_waiter() {
        let gate = ReadyGate::new();
        let old = gate.begin_load();
        let new = gate.begin_load();
        assert_eq!(new, old + 1);
        assert_eq!(
            gate.wait_ready(old, Duration::from_secs(1)),
            ReadyOutcome::Superseded
        );
    }

    #[test]
    fn shutdown_wakes_waiter() {
        let gate = ReadyGate::new();
        let epoch = gate.begin_load();
        gate.shutdown();
        assert_eq!(
            gate.wait_ready(epoch, Duration::from_secs(1)),
            ReadyOutcome::Shutdown
        );
    }

    #[test]
    fn signal_from_event_thread_wakes_blocked_waiter() {
        let gate = Arc::new(ReadyGate::new());
        let epoch = gate.begin_load();
        gate.start_file();

        let waiter = {
            let gate = Arc::clone(&gate);
            std::thread::spawn(move || gate.wait_ready(epoch, Duration::from_secs(5)))
        };
        // 给等待线程一点时间真正进入条件变量；即使没进入，信号也已落地。
        std::thread::sleep(Duration::from_millis(50));
        gate.playback_restart();

        assert_eq!(waiter.join().expect("等待线程 panic"), ReadyOutcome::Ready);
    }
}
