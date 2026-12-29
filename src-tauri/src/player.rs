//! 播放器状态与 Tauri 命令
//!
//! 渲染架构：
//! - Windows：libmpv 以主窗口 HWND 作为 `--wid`，把视频画在窗口本体上。
//! - macOS：新版 mpv 没有 cocoa `wid`。`vo=gpu-next` + `gpu-context=macvk` 由 mpv 自建
//!   `NSWindow`，`macos_video` 把它收成主窗口的无边框子窗口贴到播放洞；HDR 时按片源
//!   gamma 打开 `target-colorspace-hint`，并把 WebView 图层中间挖开以取得 EDR headroom。
//! - WebView 背景透明（窗口 `transparent: true`），前端在播放器窗格处用 clip-path 挖洞，
//!   洞内不绘制 HTML → 露出下层的视频；控制条/浮层是 webview 层，盖在视频上方；
//! - 前端把窗格 rect 上报给 Rust。Windows 用 `video-margin-ratio-*` 把画面限制在窗格内；
//!   macOS 直接给 macvk 子窗口设 frame。
//! - Windows 不用原生子窗口：WebView2 的 DirectComposition 会盖住普通子窗口，
//!   而窗口本体的渲染在 DComp 之下，透明 webview 正好能把它露出来。
//!
//! macOS 注意：需要 `tauri` 的 `macos-private-api` feature + `app.macOSPrivateApi: true`
//! 才能有透明窗口；libmpv 从 `libmpv.2.dylib` / `libmpv.dylib` 动态加载（见 vbox_player::ffi）。
//!
//! 线程模型：
//! - 创建 libmpv（加载动态库 + 初始化）放在 `spawn_blocking`；
//! - 播放命令（pause/seek/volume…）直接调 libmpv，非阻塞；
//! - 事件线程 5Hz 轮询属性 → `player-state` 事件。

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use base64::Engine as _;

use tauri::{AppHandle, Emitter, Manager};
use vbox_player::{Player, PlayerOptions, PlayerSnapshot, RenderTarget, StateCallback};
use vbox_session::{
    Decision, HandoffOutcome, HandoffPlan, HandoffSessions, HostTarget, Orchestrator, SlotId,
    WaitOutcome, run_handoff,
};

/// 「保存本集」任务是否在跑 / 是否被用户暂停
static SAVE_ACTIVE: AtomicBool = AtomicBool::new(false);
/// 播放结束时自动保存（后台导出）正在跑的数量：关闭会话前也要等它们结束。
static AUTOSAVE_ACTIVE: AtomicUsize = AtomicUsize::new(0);
/// 独立播放器窗口隐藏代际号：每次弹出 +1，用于取消「保留 5 分钟后释放」计时器。
static STAGE_HIDE_GEN: AtomicU64 = AtomicU64::new(0);
static SAVE_CONTROL: std::sync::OnceLock<crate::hls_proxy::ExportControl> =
    std::sync::OnceLock::new();

fn save_control() -> &'static crate::hls_proxy::ExportControl {
    SAVE_CONTROL.get_or_init(crate::hls_proxy::ExportControl::new)
}

/// 保存任务结束时自动复位暂停/运行标记（含各种提前 return）。
struct SaveGuard;

impl Drop for SaveGuard {
    fn drop(&mut self) {
        SAVE_ACTIVE.store(false, Ordering::SeqCst);
        save_control().resume();
    }
}

/// 自动保存导出结束时复位运行标记（含提前 return / 失败）。
struct AutosaveGuard;

impl Drop for AutosaveGuard {
    fn drop(&mut self) {
        AUTOSAVE_ACTIVE.fetch_sub(1, Ordering::SeqCst);
    }
}

/// 等待手动「保存本集」/ 自动保存导出结束（最多 30 分钟，与导出超时一致）。
///
/// 关闭/切换会话时如果导出还在进行，立即 `close_session` 会删掉它正在用的缓存分片；
/// 等导出结束后再按「是否已落盘」决定清理缓存还是保留。
fn wait_save_idle() {
    let mut waited_ms = 0u32;
    while (SAVE_ACTIVE.load(Ordering::SeqCst) || AUTOSAVE_ACTIVE.load(Ordering::SeqCst) > 0)
        && waited_ms < 30 * 60 * 1000
    {
        std::thread::sleep(std::time::Duration::from_millis(100));
        waited_ms += 100;
    }
}

/// 当前播放源（原始直链 + 请求头），供「收回内嵌」反向交接时重新建会话。
///
/// 不能直接用 `Player::snapshot().url`：HLS 播放时那是本地代理地址，代理会话
/// 每次交接都会换一个；反向交接必须拿原始地址重新建（或复用）代理。
#[derive(Clone, Debug, Default)]
pub(crate) struct SourceInfo {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub position: f64,
    /// 本地离线 m3u8：交接/重播时也不能再交给 HLS 代理
    pub force_direct: bool,
    /// 剧集元信息：重播/交接重新建 HLS 会话时继续写 manifest
    pub media_info: Option<crate::download::SavedFileInfo>,
    /// 按源解密密钥（base64）。随播放源保留，供具备解密能力的插件/本地解密代理使用；
    /// 宿主 mpv 不保证直接消费。
    pub decrypt_key: Option<String>,
}

/// 槽位对应的渲染目标标签。
/// Stage 固定为独立播放器窗口；Inline 跟随最近发起播放的主窗口或插件独立窗口。
fn slot_label(hub: &PlayerHub, slot: SlotId) -> String {
    match slot {
        SlotId::Inline => hub.inline_label(),
        SlotId::Stage => PLAYER_WINDOW_LABEL.to_string(),
    }
}

/// 槽位的短名（日志 / `playback:host` 事件）。
fn slot_name(slot: SlotId) -> &'static str {
    match slot {
        SlotId::Inline => "inline",
        SlotId::Stage => "stage",
    }
}

/// 槽位对应的宿主状态机目标（stage 内部形态取自窗口模块）。
fn host_target_for(slot: SlotId) -> HostTarget {
    match slot {
        SlotId::Inline => HostTarget::Inline,
        SlotId::Stage => match crate::player_host::current_mode() {
            Some(crate::player_host::StageMode::Pip) => HostTarget::StagePip,
            Some(crate::player_host::StageMode::Fullscreen) => HostTarget::StageFullscreen,
            _ => HostTarget::StageWindow,
        },
    }
}

#[derive(Clone, Copy, Default)]
struct PluginWindowSetup {
    rect: Option<(i32, i32, i32, i32)>,
    fit: Option<vbox_video::rect::FitMode>,
    window_size: Option<(u32, u32)>,
}

/// 插件独立窗口各自持有的 libmpv 会话（与主窗口 / 播放器窗口互不抢占）。
struct PluginWindowPlayer {
    label: String,
    player: Arc<Player>,
    state: Arc<Mutex<PlayerSnapshot>>,
    alive: Arc<AtomicBool>,
    rect: Mutex<(i32, i32, i32, i32)>,
    fit: Mutex<vbox_video::rect::FitMode>,
    window_size: Mutex<(u32, u32)>,
    visible: AtomicBool,
    hls_session: Mutex<Option<String>>,
    source: Mutex<Option<SourceInfo>>,
}

/// 播放器托管状态。
pub struct PlayerHub {
    /// 最近一次状态快照（`player_state` 命令直接返回，避免每次读 mpv）
    state: Arc<Mutex<PlayerSnapshot>>,
    /// libmpv 实例（懒创建；换集复用同一个实例，loadfile replace）
    player: Mutex<Option<Arc<Player>>>,
    /// 前端上报的播放器窗格 rect（物理像素，相对窗口客户区）
    rect: Mutex<(i32, i32, i32, i32)>,
    /// 当前画面填充方式（插件 surface 可切 cover；默认 contain）
    fit: Mutex<vbox_video::rect::FitMode>,
    /// 最近一次已知的主窗口客户区尺寸（物理像素）；视频宽高比就绪后在事件线程重排用
    window_size: Mutex<(u32, u32)>,
    /// 前端是否允许显示视频（滚出视口 / 离开页面时置 false）
    visible_allowed: Arc<std::sync::atomic::AtomicBool>,
    /// 当前 HLS 代理会话 id（非 HLS 播放时为 None）；关闭播放/换集时清理
    hls_session: Mutex<Option<String>>,
    /// 「播放时自动保存」目标：本集播放结束时把 HLS 缓存导出成本地文件
    autosave: Mutex<Option<crate::download::SavedFileInfo>>,
    /// 手动「保存本集」已成功落盘的 HLS 会话 id：会话关闭时连同播放缓存一起清理，
    /// 避免成品文件与缓存各占一份磁盘（播放中立刻删缓存会让回拖重新拉流，所以延后到关闭时）。
    saved_hls_sessions: Mutex<std::collections::HashSet<String>>,
    /// 当前渲染目标窗口："main"（主窗口挖洞）或 "player-window"（独立播放器窗口）
    target: Mutex<String>,
    inline_label: Mutex<String>,
    /// 当前 mpv 实例创建时绑定的渲染目标窗口；切换窗口时需要重建实例
    created_target: Mutex<Option<String>>,
    /// 独立播放器窗口的待播请求（窗口前端加载后取走）
    window_pending: Mutex<Option<PlayerWindowRequest>>,
    /// 播放器窗口创建互斥：`get_webview_window` 检查与 OS 窗口创建完成之间存在竞态窗口
    /// （tauri 的重复 label 检查也发生在创建之前），并发打开会绕过检查、建出多个同
    /// label 的孤儿窗口——地图里只留最后一个，其余永远停在加载/出错态。
    window_build_lock: Mutex<()>,
    /// 挂起的 mpv 实例及其渲染目标：切换渲染目标时旧实例的目标窗口仍存活，
    /// `terminate_destroy` 会一直等该窗口释放 VO（实测「切集命令永不返回」），
    /// 只能停用挂起、切回该窗口时复用，绝不能同步销毁（会卡死调用方/事件循环）。
    /// 按目标窗口分别挂起（主窗内嵌 / 独立播放器窗各一份），两边来回切时都能直接复用。
    parked: Mutex<HashMap<String, Arc<Player>>>,
    /// 交付状态机：单飞 / 目标合并 / token 校验（跨宿主切换的唯一入口）。
    orchestrator: Mutex<Orchestrator>,
    /// 当前播放源（原始地址），反向交接时使用。
    source: Mutex<Option<SourceInfo>>,
    /// 交接串行锁：async 命令跨 await 持有，保证同一时刻只有一个宿主切换。
    handoff_lock: tauri::async_runtime::Mutex<()>,
    /// 插件独立窗口各自独立的 libmpv 会话（支持多个弹窗同时播放）。
    plugin_players: Mutex<HashMap<String, Arc<PluginWindowPlayer>>>,
    /// 插件独立窗口在播放器创建前先到达的 rect / fit / 窗口尺寸。
    plugin_setup: Mutex<HashMap<String, PluginWindowSetup>>,
    /// 串行化插件独立窗口的建/开播放器操作。
    plugin_open_lock: tauri::async_runtime::Mutex<()>,
}

impl Default for PlayerHub {
    fn default() -> Self {
        Self {
            state: Arc::new(Mutex::new(PlayerSnapshot::default())),
            player: Mutex::new(None),
            rect: Mutex::new((0, 0, 960, 540)),
            fit: Mutex::new(vbox_video::rect::FitMode::Contain),
            window_size: Mutex::new((1280, 720)),
            visible_allowed: Arc::new(std::sync::atomic::AtomicBool::new(true)),
            hls_session: Mutex::new(None),
            autosave: Mutex::new(None),
            saved_hls_sessions: Mutex::new(std::collections::HashSet::new()),
            target: Mutex::new("main".to_string()),
            inline_label: Mutex::new("main".to_string()),
            created_target: Mutex::new(None),
            window_pending: Mutex::new(None),
            window_build_lock: Mutex::new(()),
            parked: Mutex::new(HashMap::new()),
            orchestrator: Mutex::new(Orchestrator::new()),
            source: Mutex::new(None),
            handoff_lock: tauri::async_runtime::Mutex::new(()),
            plugin_players: Mutex::new(HashMap::new()),
            plugin_setup: Mutex::new(HashMap::new()),
            plugin_open_lock: tauri::async_runtime::Mutex::new(()),
        }
    }
}

impl PlayerHub {
    /// 最近一次状态快照（只读；供同进程的缓存清理等逻辑判断是否仍在播放）
    pub(crate) fn snapshot(&self) -> PlayerSnapshot {
        self.state.lock().map(|s| s.clone()).unwrap_or_default()
    }

    fn current_rect(&self) -> (i32, i32, i32, i32) {
        *self.rect.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn set_rect(&self, rect: (i32, i32, i32, i32)) {
        *self.rect.lock().unwrap_or_else(|e| e.into_inner()) = rect;
    }

    fn fit(&self) -> vbox_video::rect::FitMode {
        *self.fit.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn set_fit(&self, fit: vbox_video::rect::FitMode) {
        *self.fit.lock().unwrap_or_else(|e| e.into_inner()) = fit;
    }

    fn window_size(&self) -> (u32, u32) {
        *self
            .window_size
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    fn set_window_size(&self, width: u32, height: u32) {
        *self
            .window_size
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = (width.max(1), height.max(1));
    }

    pub(crate) fn player(&self) -> Option<Arc<Player>> {
        self.player
            .lock()
            .ok()
            .and_then(|guard| guard.as_ref().map(Arc::clone))
    }

    /// 是否已有播放器实例；只查不克隆 Arc，可在主线程安全使用
    /// （克隆出的最后一个 Arc 若在主线程释放，会触发 `terminate_destroy` 阻塞主线程）。
    pub(crate) fn has_player(&self) -> bool {
        self.player
            .lock()
            .map(|guard| guard.is_some())
            .unwrap_or(false)
    }

    fn set_player(&self, player: Arc<Player>) {
        // 先取出旧值、锁外再释放：`Player::drop`（terminate_destroy）在目标窗口
        // 仍存活时会一直阻塞，绝不能发生在 `player` 互斥锁内（会连累 CloseRequested
        // 等锁，把整个事件循环冻住）。
        let evicted = self
            .player
            .lock()
            .ok()
            .and_then(|mut guard| guard.replace(player));
        if let Ok(mut guard) = self.created_target.lock() {
            *guard = Some(self.target_label());
        }
        drop(evicted);
    }

    /// 当前渲染目标窗口标签。
    fn target_label(&self) -> String {
        self.target
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// 切换渲染目标窗口标签（切换前应丢弃旧 mpv 实例）。
    fn set_target_label(&self, label: &str) {
        if let Ok(mut guard) = self.target.lock() {
            *guard = label.to_string();
        }
    }

    fn inline_label(&self) -> String {
        self.inline_label
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn set_inline_label(&self, label: &str) {
        if let Ok(mut guard) = self.inline_label.lock() {
            *guard = label.to_string();
        }
    }

    /// 把某个窗口绑定为当前的 Inline 宿主（主窗口或插件独立窗口）。
    fn bind_inline_window(&self, label: &str) {
        if label == PLAYER_WINDOW_LABEL {
            return;
        }
        self.set_inline_label(label);
        if self.target_label() != PLAYER_WINDOW_LABEL {
            self.set_target_label(label);
        }
    }

    /// 当前 mpv 实例绑定的渲染目标（None = 尚未创建）。
    fn created_target(&self) -> Option<String> {
        self.created_target
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// 取出当前 mpv 实例（清槽但不销毁）：返回值由调用方决定去向
    /// （挂起复用 / 后台线程销毁）。绝不在锁内触发 `Player::drop`——
    /// `terminate_destroy` 在目标窗口仍存活时会一直阻塞，若发生在 `player`
    /// 互斥锁内，CloseRequested 等锁会把整个事件循环冻住（应用整体卡死）。
    fn take_player(&self) -> Option<Arc<Player>> {
        let old = self.player.lock().ok().and_then(|mut guard| guard.take());
        if let Ok(mut guard) = self.created_target.lock() {
            *guard = None;
        }
        old
    }

    /// 挂起实例（停用不销毁）：其渲染目标窗口仍存活时 `terminate_destroy` 会卡死，
    /// 只能等回到该窗口时复用。同一目标已有挂起实例时返回 Err(该实例) 由调用方处置。
    fn park_player(&self, player: Arc<Player>, target: String) -> Result<(), Arc<Player>> {
        let mut guard = self.parked.lock().unwrap_or_else(|e| e.into_inner());
        if guard.contains_key(&target) {
            Err(player)
        } else {
            guard.insert(target, player);
            Ok(())
        }
    }

    /// 取出与指定渲染目标匹配的挂起实例（不匹配则保留原样）。
    fn take_parked(&self, target: &str) -> Option<Arc<Player>> {
        self.parked
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(target)
    }

    /// 读取挂起实例（不取出）。
    fn peek_parked(&self, target: &str) -> Option<Arc<Player>> {
        self.parked
            .lock()
            .ok()
            .and_then(|guard| guard.get(target).map(Arc::clone))
    }

    /// 某个宿主槽位当前是否有会话（active 或挂起）。
    fn slot_player(&self, slot: SlotId) -> Option<Arc<Player>> {
        let label = slot_label(self, slot);
        if self.created_target().as_deref() == Some(label.as_str()) {
            self.player()
        } else {
            self.peek_parked(&label)
        }
    }

    /// 网络代理设置变更后同步已有 mpv 实例（只更新当前在播远程地址的实例）。
    fn apply_network_proxy(&self, proxy: Option<&str>) {
        fn update(player: &Player, proxy: Option<&str>) {
            let url = player.snapshot().url;
            let next = if url.is_empty() || vbox_core::net::is_local_url(&url) {
                None
            } else {
                proxy
            };
            if let Err(err) = player.set_http_proxy(next) {
                crate::logs::push("warn", format!("更新播放器代理失败: {err}"));
            }
        }
        if let Some(player) = self.player() {
            update(&player, proxy);
        }
        if let Ok(guard) = self.parked.lock() {
            for player in guard.values() {
                update(player, proxy);
            }
        }
        if let Ok(guard) = self.plugin_players.lock() {
            for session in guard.values() {
                update(&session.player, proxy);
            }
        }
    }

    /// 把当前 active 会话暂停移出并挂起（按它创建时绑定的目标窗口）。
    ///
    /// 调用方负责在此之前 pause + mute；这里只做槽位搬迁，不触发 mpv 销毁。
    fn park_active(&self) -> Option<Arc<Player>> {
        let target = self.created_target()?;
        let player = self.take_player()?;
        if let Err(doomed) = self.park_player(Arc::clone(&player), target) {
            release_player_async(doomed);
        }
        Some(player)
    }

    /// 激活指定槽位：先把当前 active 挂起，再从挂起位取回目标实例。
    ///
    /// 返回 None 表示该槽位没有可用会话（调用方应先 `ensure_slot_player`）。
    fn activate_slot(&self, slot: SlotId) -> Option<Arc<Player>> {
        let label = slot_label(self, slot);
        if self.created_target().as_deref() == Some(label.as_str()) {
            return self.player();
        }
        let player = self.take_parked(&label)?;
        if let Some(active) = self.player() {
            let _ = active.pause();
            let _ = active.set_mute(true);
        }
        self.park_active();
        self.set_target_label(&label);
        let _ = player.set_mute(false);
        self.set_player(Arc::clone(&player));
        Some(player)
    }

    /// 当前交接状态机。
    fn orchestrator(&self) -> std::sync::MutexGuard<'_, Orchestrator> {
        self.orchestrator.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn set_source(&self, info: SourceInfo) {
        if let Ok(mut guard) = self.source.lock() {
            *guard = Some(info);
        }
    }

    fn source(&self) -> Option<SourceInfo> {
        self.source.lock().ok().and_then(|guard| guard.clone())
    }

    /// 设置 / 清空当前 HLS 代理会话（None = 当前不是 HLS）。
    fn set_hls_session_opt(&self, id: Option<String>) {
        if let Ok(mut guard) = self.hls_session.lock() {
            *guard = id;
        }
    }

    /// 记录当前 HLS 代理会话（供 player_close / 换集时清理）。
    #[cfg(test)]
    fn set_hls_session(&self, id: String) {
        self.set_hls_session_opt(Some(id));
    }

    /// 取出并清空 HLS 会话 id。
    fn take_hls_session(&self) -> Option<String> {
        self.hls_session
            .lock()
            .ok()
            .and_then(|mut guard| guard.take())
    }

    /// 当前全部存活的 libmpv 实例（主播放器 + 各插件独立窗口）。
    pub(crate) fn all_players(&self) -> Vec<Arc<Player>> {
        let mut players = Vec::new();
        if let Some(player) = self.player() {
            players.push(player);
        }
        if let Ok(guard) = self.plugin_players.lock() {
            for session in guard.values() {
                players.push(Arc::clone(&session.player));
            }
        }
        players
    }

    fn plugin_player(&self, label: &str) -> Option<Arc<PluginWindowPlayer>> {
        self.plugin_players
            .lock()
            .ok()
            .and_then(|guard| guard.get(label).map(Arc::clone))
    }

    fn set_plugin_player(&self, label: String, session: Arc<PluginWindowPlayer>) -> Option<Arc<PluginWindowPlayer>> {
        if let Ok(mut guard) = self.plugin_players.lock() {
            guard.insert(label, session)
        } else {
            None
        }
    }

    fn take_plugin_player(&self, label: &str) -> Option<Arc<PluginWindowPlayer>> {
        self.plugin_players
            .lock()
            .ok()
            .and_then(|mut guard| guard.remove(label))
    }

    fn update_plugin_setup(&self, label: &str, update: impl FnOnce(&mut PluginWindowSetup)) {
        if let Ok(mut guard) = self.plugin_setup.lock() {
            let entry = guard.entry(label.to_string()).or_default();
            update(entry);
        }
    }

    fn take_plugin_setup(&self, label: &str) -> Option<PluginWindowSetup> {
        self.plugin_setup
            .lock()
            .ok()
            .and_then(|mut guard| guard.remove(label))
    }

    /// 读取当前 HLS 会话 id（不清理，供「保存到本地」使用）。
    fn hls_session_id(&self) -> Option<String> {
        self.hls_session.lock().ok().and_then(|guard| guard.clone())
    }

    /// 标记「手动保存本集」已成功落盘：会话关闭时连同播放缓存一起清理。
    fn mark_hls_session_saved(&self, id: &str) {
        if let Ok(mut guard) = self.saved_hls_sessions.lock() {
            guard.insert(id.to_string());
        }
    }

    /// 取出「该会话已手动保存过」标记（会话关闭时消费一次）。
    fn take_hls_session_saved(&self, id: &str) -> bool {
        self.saved_hls_sessions
            .lock()
            .ok()
            .map(|mut guard| guard.remove(id))
            .unwrap_or(false)
    }

    /// 记录「播放时自动保存」目标（本集结束时导出）。
    fn arm_autosave(&self, info: crate::download::SavedFileInfo) {
        if let Ok(mut guard) = self.autosave.lock() {
            *guard = Some(info);
        }
    }

    /// 取出并清空自动保存目标。
    fn take_autosave(&self) -> Option<crate::download::SavedFileInfo> {
        self.autosave.lock().ok().and_then(|mut guard| guard.take())
    }

    /// 把状态同步到 UI（事件 + 缓存）。
    fn apply_state(&self, app: &AppHandle, state: PlayerSnapshot) {
        if let Ok(mut slot) = self.state.lock() {
            *slot = state.clone();
        }
        let _ = app.emit("player-state", state);
    }

    /// 构造 libmpv 状态回调（事件线程调用）。
    ///
    /// `label` 是该实例创建时绑定的渲染目标：两个会话同时存在时，只有 active
    /// 槽位的事件能更新全局状态，避免被挂起会话的 5Hz 快照覆盖。
    fn state_callback(&self, app: AppHandle, label: String) -> StateCallback {
        let slot = Arc::clone(&self.state);
        Arc::new(move |state: PlayerSnapshot| {
            if app.state::<PlayerHub>().created_target().as_deref() != Some(label.as_str()) {
                return;
            }
            let previous = slot
                .lock()
                .map(|guard| guard.status.clone())
                .unwrap_or_default();
            let prev_geometry = slot
                .lock()
                .map(|guard| (guard.video_ready, guard.width, guard.height))
                .unwrap_or((false, 0, 0));
            if let Ok(mut guard) = slot.lock() {
                *guard = state.clone();
            }
            // 视频宽高比 / 首帧就绪后重排一次视频布局：首帧前还不知道 aspect，
            // 只能用 margin 兜底；拿到真实 aspect 后才用 zoom/pan 保持洞尺寸不缩放。
            #[cfg(not(target_os = "macos"))]
            if label != PLAYER_WINDOW_LABEL
                && state.video_ready
                && state.width > 0
                && state.height > 0
                && prev_geometry != (state.video_ready, state.width, state.height)
            {
                let hub = app.state::<PlayerHub>();
                if let Some(player) = hub.player() {
                    let rect = hub.current_rect();
                    let (ww, wh) = hub.window_size();
                    let fit = hub.fit();
                    apply_video_rect_with_size(&player, rect, ww, wh, fit);
                }
            }
            // 本集自然播放结束：HLS 自动保存不再等用户切集/关窗。
            // 导出期间会话保持打开（不影响重播），成功后标记 saved，关闭时再清理缓存。
            if previous != state.status && state.status == "ended" {
                let hub = app.state::<PlayerHub>();
                if let Some(id) = hub.hls_session_id() {
                    if let Some(info) = hub.take_autosave() {
                        export_hls_autosave(&app, id, info, false);
                    }
                }
            }
            if previous != state.status {
                // hwdec-current 为空 ≠ 软解：#9 的关键。
                // - 解码器还没建立（idle/opening/换源缓冲）或属性暂不可用时为空 → 「等待硬解（未知）」；
                // - 已经有真实视频帧（video_ready）仍为空，才判定为真正回退软解。
                let hwdec_label = if !state.hwdec_current.is_empty() {
                    state.hwdec_current.clone()
                } else {
                    // 空值 = 未知（解码器未建立/属性暂不可用），把 requested 一并写出来，
                    // 避免日志里只看到「软解」而不知道实际请求的是什么硬解模式。
                    let requested = requested_hwdec(&app);
                    if !state.video_ready
                        || matches!(state.status.as_str(), "idle" | "opening" | "ended")
                    {
                        format!("等待硬解（解码器未建立/未知，requested={requested}）")
                    } else {
                        format!("软解（硬解未生效，requested={requested}）")
                    }
                };
                // 输出色彩：区分「片源是 HDR」和「屏幕真的在 HDR 输出」的唯一日志依据。
                let out_color = if state.video_out_gamma.is_empty() {
                    "n/a".to_string()
                } else {
                    format!("{}/sigpeak={:.2}", state.video_out_gamma, state.video_out_sig_peak)
                };
                crate::logs::push(
                    "info",
                    format!(
                        "播放器状态={} pos={:.1}s dur={:.1}s size={}x{} fps={:.2} hwdec={} out={} drops={}/{} ready={}{}",
                        state.status,
                        state.position_sec,
                        state.duration_sec,
                        state.width,
                        state.height,
                        state.container_fps,
                        hwdec_label,
                        out_color,
                        state.frame_drops,
                        state.decoder_frame_drops,
                        state.video_ready,
                        if state.error.is_empty() {
                            String::new()
                        } else {
                            format!(" error={}", state.error)
                        }
                    ),
                );
                // 已有真实画面却没有硬件解码器：给一次限频原因说明，避免用户以为「一直都是软解」
                if state.status == "playing" && state.video_ready && state.hwdec_current.is_empty()
                {
                    log_hwdec_fallback(&app);
                }
            }
            #[cfg(target_os = "macos")]
            sync_macos_host(&app, &label, &state);
            let _ = app.emit("player-state", state);
        })
    }
}

/// PQ / HLG 才走 EDR。空 gamma 在还没出画时不当成 SDR 去改提示。
#[cfg(target_os = "macos")]
fn gamma_wants_hdr(gamma: &str) -> bool {
    matches!(gamma, "pq" | "hlg" | "smpte2084" | "arib-std-b67")
}

/// 把 macvk 窗口贴到当前槽位，并按片源开关 HDR 提示。事件线程调用。
#[cfg(target_os = "macos")]
fn sync_macos_host(app: &AppHandle, label: &str, state: &PlayerSnapshot) {
    let hub = app.state::<PlayerHub>();
    let Some(player) = hub.player() else {
        return;
    };
    if !player.wants_hosted_window() {
        return;
    }
    if state.video_ready || !state.video_gamma.is_empty() {
        let hdr = gamma_wants_hdr(&state.video_gamma);
        if player.set_colorspace_hint(hdr) {
            crate::logs::push(
                "info",
                format!(
                    "macOS 色彩提示={}（gamma={} primaries={} peak={:.2}）",
                    if hdr { "yes" } else { "no" },
                    if state.video_gamma.is_empty() {
                        "未知"
                    } else {
                        state.video_gamma.as_str()
                    },
                    if state.video_primaries.is_empty() {
                        "未知"
                    } else {
                        state.video_primaries.as_str()
                    },
                    state.video_sig_peak,
                ),
            );
        }
    }
    let window_id = player.property_i64("window-id").unwrap_or(0);
    if state.video_ready && window_id < 0x1_0000 {
        crate::logs::push_throttled(
            "macos-window-id",
            "warn",
            "画面已出但还没有 macvk 窗口 id，子窗口还贴不上去".to_string(),
            std::time::Duration::from_secs(5),
        );
    }
    crate::macos_video::note_playback(
        app,
        label,
        window_id.max(0) as usize,
        gamma_wants_hdr(&state.video_gamma),
    );
}

/// 当前请求的硬解模式：优先读 mpv 实际生效的 `hwdec` 选项，读不到时回退到已保存的播放设置。
fn requested_hwdec(app: &AppHandle) -> String {
    if let Some(value) = app
        .state::<PlayerHub>()
        .player()
        .and_then(|player| player.property_string("hwdec"))
        .filter(|value| !value.trim().is_empty())
    {
        return value;
    }
    app.try_state::<crate::player_prefs::PlayerPrefsStore>()
        .map(|store| store.load().hwdec)
        .unwrap_or_else(|| "auto-safe".to_string())
}

/// 记录「硬解未生效、已回退软解」的排障原因（限频，避免刷屏）。
///
/// 只有在真实播放（有视频帧）且 `hwdec-current` 为空时调用；`hwdec=no` 是用户主动关硬解，
/// 不告警。读取的 `hwdec` 是 mpv 当前生效的配置值，`video-codec` / `pixelformat` 用来解释
/// 为什么某些流只能软解（10bit / 4:2:2 / 显卡驱动不支持等）。
fn log_hwdec_fallback(app: &AppHandle) {
    let hub = app.state::<PlayerHub>();
    let Some(player) = hub.player() else {
        return;
    };
    let requested = requested_hwdec(app);
    if requested.eq_ignore_ascii_case("no") {
        return;
    }
    let codec = player
        .property_string("video-codec")
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "未知".to_string());
    let pixel_format = player
        .property_string("video-params/pixelformat")
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "未知".to_string());
    crate::logs::push_throttled(
        "player-hwdec-soft-fallback",
        "warn",
        format!(
            "硬解未生效：requested={requested}，当前为软解（codec={codec}，pixfmt={pixel_format}）。\
             mpv 已自动回退软件解码，常见原因是该流编码/位深（如 10bit HEVC、4:2:2）或显卡驱动\
             不支持所选硬解；可在设置页改用「D3D11VA 硬解」或恢复「自动」后重试。"
        ),
        std::time::Duration::from_secs(30),
    );
}

/// 播放渲染句柄（作为 mpv 的 `wid`）。
///
/// - Windows：HWND（`"main"` 为主窗口；`"player-window"` 为独立播放器窗口）
/// - macOS：非 0 只表示「要内嵌」。不会把这个指针当作 `wid`。mpv 用 macvk
///   自己建窗口，`macos_video` 再把它收成子窗口贴到播放洞上。
/// - 其它平台不支持内嵌/原生窗口播放
#[cfg(windows)]
fn render_handle_for(app: &AppHandle, label: &str) -> Result<usize, String> {
    let window = app
        .get_webview_window(label)
        .ok_or_else(|| format!("窗口不存在: {label}"))?;
    let hwnd = window
        .hwnd()
        .map_err(|e| format!("读取窗口句柄失败（{label}）: {e}"))?;
    Ok(hwnd.0 as usize)
}

#[cfg(target_os = "macos")]
fn render_handle_for(app: &AppHandle, label: &str) -> Result<usize, String> {
    let window = app
        .get_webview_window(label)
        .ok_or_else(|| format!("窗口不存在: {label}"))?;
    let view = window
        .ns_view()
        .map_err(|e| format!("读取窗口 NSView 失败（{label}）: {e}"))?;
    Ok(view as usize)
}

#[cfg(not(any(windows, target_os = "macos")))]
fn render_handle_for(_app: &AppHandle, _label: &str) -> Result<usize, String> {
    Err("当前平台暂不支持内嵌播放（仅 Windows / macOS）".to_string())
}

/// 把播放器窗格 rect 换算成 mpv 的 `video-margin-ratio-*`，让视频只画在窗格里。
fn apply_margins(app: &AppHandle, hub: &PlayerHub) {
    // macOS 内嵌不靠 margin 留边：只同步子窗口几何，且不碰 libmpv。
    // 同样不要在主线程克隆 Player 的 Arc（最后一个引用释放会触发阻塞的 terminate_destroy）。
    #[cfg(target_os = "macos")]
    {
        if !hub.has_player() {
            return;
        }
        let label = hub.target_label();
        if label == "main" {
            crate::macos_video::place_main_view(app, hub.current_rect());
        } else {
            crate::macos_video::place_fill_window(app, &label);
        }
        return;
    }
    #[cfg(not(target_os = "macos"))]
    {
        let Some(player) = hub.player() else {
            return;
        };
        apply_margins_for(
            app,
            &player,
            &hub.target_label(),
            hub.current_rect(),
            hub.fit(),
        );
    }
}

/// 给指定实例应用视频区域（不要求它是 active 会话）。
fn apply_margins_for(
    app: &AppHandle,
    player: &Player,
    label: &str,
    rect: (i32, i32, i32, i32),
    fit: vbox_video::rect::FitMode,
) {
    // macOS 内嵌不靠 margin 留边：macvk 子窗口本身就是详情页窗格。
    #[cfg(target_os = "macos")]
    {
        // 主线程不能调 libmpv：mpv 改窗口时会同步等主线程，两边会互相卡住。
        let _ = (player, fit);
        if label == "main" {
            crate::macos_video::place_main_view(app, rect);
        } else {
            crate::macos_video::place_fill_window(app, label);
        }
        return;
    }
    #[cfg(not(target_os = "macos"))]
    apply_margins_by_ratio(app, player, label, rect, fit);
}

/// Windows / Linux：把完整洞矩形交给播放层，由 mpv 自己按窗口裁切（洞滚出可视区不缩放）。
#[cfg(not(target_os = "macos"))]
fn apply_margins_by_ratio(
    app: &AppHandle,
    player: &Player,
    label: &str,
    rect: (i32, i32, i32, i32),
    fit: vbox_video::rect::FitMode,
) {
    // 独立播放器窗口：视频铺满整个窗口，不需要挖洞留边。
    // 主窗口 / 插件独立窗口：按各自窗口尺寸 + 洞矩形裁切。
    if label == PLAYER_WINDOW_LABEL {
        player.reset_video_layout();
        return;
    }
    let Some(window) = app.get_webview_window(label) else {
        return;
    };
    let Ok(size) = window.inner_size() else {
        return;
    };
    let width = size.width.max(1);
    let height = size.height.max(1);
    if let Some(hub) = app.try_state::<PlayerHub>() {
        hub.set_window_size(width, height);
    }
    apply_video_rect_with_size(player, rect, width, height, fit);
}

/// 按已缓存的窗口尺寸下发视频布局（事件线程重排时不需要再访问窗口）。
#[cfg(not(target_os = "macos"))]
fn apply_video_rect_with_size(
    player: &Player,
    rect: (i32, i32, i32, i32),
    width: u32,
    height: u32,
    fit: vbox_video::rect::FitMode,
) {
    let (x, y, w, h) = rect;
    player.set_video_rect_with_fit(
        vbox_video::rect::RectPx {
            x,
            y,
            w: w.max(1) as u32,
            h: h.max(1) as u32,
        },
        width,
        height,
        fit,
    );
}

/// 后台释放实例：先尝试优雅关闭（stop → quit → 等 SHUTDOWN），再 drop。
///
/// `terminate_destroy` 在窗口仍持有 VO 时会阻塞，所以永远不在调用线程上销毁。
fn release_player_async(player: Arc<Player>) {
    std::thread::spawn(move || {
        let _ = player.close_gracefully(std::time::Duration::from_secs(1));
        drop(player);
    });
}

/// 目标媒体（HLS 已经换成代理地址）。
struct ReadyMedia {
    url: String,
    headers: Vec<(String, String)>,
    /// 新代理会话 id（非 HLS 为 None）。交接成功后才登记为当前会话。
    hls_id: Option<String>,
}

/// CENC 解密缓存目录（沿用下载目录下的 cache/cenc）。
fn cenc_cache_dir(app: &AppHandle) -> std::path::PathBuf {
    if let Some(store) = app.try_state::<crate::download::DownloadStore>() {
        return store.cache_dir().join("cenc");
    }
    std::env::temp_dir().join("vbox-cenc-cache")
}

/// 同一 CENC 地址的预加载与真实播放共用一把锁：预加载未完成时切集播放会等它下载完，
/// 然后直接命中解密缓存，而不是并发重复下载两份。
fn cenc_prepare_lock(key: &str) -> std::sync::Arc<std::sync::Mutex<()>> {
    static LOCKS: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<String, std::sync::Weak<std::sync::Mutex<()>>>>,
    > = std::sync::OnceLock::new();
    let map = LOCKS.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()));
    let mut guard = map.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(existing) = guard.get(key).and_then(std::sync::Weak::upgrade) {
        return existing;
    }
    if guard.len() > 512 {
        guard.retain(|_, weak| weak.strong_count() > 0);
    }
    let lock = std::sync::Arc::new(std::sync::Mutex::new(()));
    guard.insert(key.to_string(), std::sync::Arc::downgrade(&lock));
    lock
}

/// 下载 CENC 加密的播放源并解密为本地明文 MP4（带缓存）。
fn prepare_cenc_media(
    app: &AppHandle,
    url: &str,
    headers: &[(String, String)],
    raw_key: &str,
) -> Result<std::path::PathBuf, String> {
    let cache_dir = cenc_cache_dir(app);
    let key = format!("{}\n{}", url, raw_key);
    let lock = cenc_prepare_lock(&key);
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    crate::media_crypto::fetch_and_decrypt_to_cache(&cache_dir, url, headers, raw_key)
}

/// 为播放地址准备可直接交给 mpv 的 URL：CENC 加密源先解密到本地缓存；
/// HLS 优先走本地代理，失败回退直连。
async fn build_media(
    app: &AppHandle,
    url: &str,
    headers: &[(String, String)],
    media_info: Option<crate::download::SavedFileInfo>,
    force_direct: bool,
    decrypt_key: Option<&str>,
) -> Result<ReadyMedia, String> {
    let direct = ReadyMedia {
        url: url.to_string(),
        headers: headers.to_vec(),
        hls_id: None,
    };
    let is_hls = crate::hls_proxy::is_hls_url(url);
    if !is_hls {
        if let Some(raw_key) = decrypt_key.map(str::trim).filter(|value| !value.is_empty()) {
            let app_clone = app.clone();
            let url_owned = url.to_string();
            let headers_owned = headers.to_vec();
            let key_owned = raw_key.to_string();
            let path = tauri::async_runtime::spawn_blocking(move || {
                prepare_cenc_media(&app_clone, &url_owned, &headers_owned, &key_owned)
            })
            .await
            .map_err(|e| format!("媒体解密任务失败: {e}"))??;
            crate::logs::push("info", format!("CENC 媒体已解密: {}", path.display()));
            return Ok(ReadyMedia {
                url: path.to_string_lossy().into_owned(),
                headers: Vec::new(),
                hls_id: None,
            });
        }
    }
    if force_direct || !is_hls {
        return Ok(direct);
    }
    let Some(proxy) = app.try_state::<std::sync::Arc<crate::hls_proxy::HlsProxy>>() else {
        return Ok(direct);
    };
    // create_session 内部用 reqwest::blocking（自带 tokio runtime），
    // 若在 async worker 上创建/销毁会 panic，必须放到阻塞线程池。
    let proxy = std::sync::Arc::clone(proxy.inner());
    let source = url.to_string();
    let header_list = headers.to_vec();
    let created = tauri::async_runtime::spawn_blocking(move || {
        proxy.create_session_with_meta(&source, &header_list, media_info)
    })
    .await;
    match created {
        Ok(Ok(session)) => {
            crate::logs::push(
                "info",
                format!("HLS 会话已建立: {} -> {}", session.id, session.url),
            );
            Ok(ReadyMedia {
                url: session.url,
                // 请求头已经由代理带上，mpv 直连本地服务不需要再带
                headers: Vec::new(),
                hls_id: Some(session.id),
            })
        }
        Ok(Err(err)) => {
            crate::logs::push("warn", format!("HLS 代理会话创建失败，回退直连: {err}"));
            Ok(direct)
        }
        Err(err) => {
            crate::logs::push("error", format!("HLS 代理会话任务失败，回退直连: {err}"));
            Ok(direct)
        }
    }
}

/// 按当前网络模式为 mpv 设置 HTTP 代理：本机地址（本地 HLS / 文件）不走代理，
/// 远程地址套用系统 / 自定义代理（直连与 GitHub 镜像模式为 None）。
fn apply_mpv_proxy_for_url(player: &Player, url: &str) {
    let proxy = if vbox_core::net::is_local_url(url) {
        None
    } else {
        vbox_core::net::active_proxy_url()
    };
    // 代理属性只是播放增强：个别 libmpv 构建不支持时记录日志，不阻断起播。
    if let Err(err) = player.set_http_proxy(proxy.as_deref()) {
        crate::logs::push(
            "warn",
            format!("设置播放器代理失败（已继续直连尝试）: {err}"),
        );
    }
}

/// 网络代理设置保存后，把新代理同步到已有播放器实例。
pub(crate) fn apply_network_proxy_to_players(app: &AppHandle) {
    let proxy = vbox_core::net::active_proxy_url();
    let hub = app.state::<PlayerHub>();
    hub.apply_network_proxy(proxy.as_deref());
}

/// 新建实例后按播放设置做一次统一配置（缓存目录 / 硬解 / 视频区域）。
fn configure_player(
    app: &AppHandle,
    player: &Player,
    label: &str,
    prefs: &crate::player_prefs::PlaybackPrefs,
) {
    let hub = app.state::<PlayerHub>();
    let rect = hub.current_rect();
    let fit = hub.fit();
    apply_margins_for(app, player, label, rect, fit);
    if let Some(store) = app.try_state::<crate::download::DownloadStore>() {
        let cache_dir = store.cache_dir();
        if std::fs::create_dir_all(&cache_dir).is_ok() {
            player.set_cache_dir(&cache_dir);
        }
    }
    if let Err(err) = player.set_hwdec(&prefs.hwdec) {
        crate::logs::push(
            "warn",
            format!("应用硬解设置失败（hwdec={}）：{err}", prefs.hwdec),
        );
    }
    // 预滚/复用时恢复默认缓存上限（隐藏时会被压低）。
    player.set_cache_limits(256);
}

/// 确保某个槽位有可用实例；没有则创建并登记（目标槽位可能是挂起位）。
async fn ensure_slot_player(app: &AppHandle, slot: SlotId) -> Result<Arc<Player>, String> {
    let hub = app.state::<PlayerHub>();
    if let Some(player) = hub.slot_player(slot) {
        return Ok(player);
    }
    let label = slot_label(&hub, slot);
    let hwnd = render_handle_for(app, &label)?;
    let prefs = app
        .try_state::<crate::player_prefs::PlayerPrefsStore>()
        .map(|store| store.load())
        .unwrap_or_default();
    let callback = hub.state_callback(app.clone(), label.clone());
    let init_options = PlayerOptions {
        hwdec: prefs.hwdec.clone(),
        volume: prefs.volume,
        rate: prefs.rate,
    };
    let created = tauri::async_runtime::spawn_blocking(move || {
        Player::new_with_options(
            RenderTarget::from_handle(hwnd, 1280, 720),
            Some(callback),
            &init_options,
        )
    })
    .await
    .map_err(|e| format!("创建播放器任务失败: {e}"))?
    .map_err(|e| e.to_string())?;
    let player = Arc::new(created);
    configure_player(app, &player, &label, &prefs);
    #[cfg(target_os = "macos")]
    if player.wants_hosted_window() {
        let label_for_drop = label.clone();
        player.set_embedded_cleanup(move || {
            crate::macos_video::release_host(&label_for_drop);
        });
    }
    crate::logs::push(
        "info",
        format!(
            "播放器已初始化（{}）：hwdec={} volume={:.0} rate={:.2}",
            label, prefs.hwdec, prefs.volume, prefs.rate
        ),
    );

    let hub = app.state::<PlayerHub>();
    if hub.slot_player(slot).is_some() {
        // 并发创建：另一个任务已经登记，丢弃新实例。
        return Ok(hub.slot_player(slot).expect("checked above"));
    }
    if hub.created_target().is_none() && hub.player().is_none() {
        hub.set_target_label(&label);
        hub.set_player(Arc::clone(&player));
    } else if hub.created_target().as_deref() == Some(label.as_str()) {
        hub.set_player(Arc::clone(&player));
    } else {
        hub.park_player(Arc::clone(&player), label.clone())
            .map_err(|_| "目标槽位已存在会话".to_string())?;
    }
    Ok(player)
}

/* ---------------- 插件独立窗口的多实例播放 ---------------- */

fn is_plugin_window_label(label: &str) -> bool {
    label.starts_with("plugin-window-")
}

fn plugin_window_snapshot(session: &PluginWindowPlayer) -> PlayerSnapshot {
    session
        .state
        .lock()
        .map(|guard| guard.clone())
        .unwrap_or_default()
}

fn publish_plugin_window_state(
    app: &AppHandle,
    session: &PluginWindowPlayer,
    state: PlayerSnapshot,
) {
    if !session.alive.load(Ordering::SeqCst) {
        return;
    }
    if let Ok(mut slot) = session.state.lock() {
        *slot = state.clone();
    }
    let _ = app.emit_to(
        session.label.as_str(),
        "plugin-window-player-state",
        state,
    );
}

fn apply_plugin_window_layout(app: &AppHandle, session: &PluginWindowPlayer) {
    let rect = *session.rect.lock().unwrap_or_else(|e| e.into_inner());
    let fit = *session.fit.lock().unwrap_or_else(|e| e.into_inner());
    #[cfg(target_os = "macos")]
    {
        let _ = (rect, fit);
        crate::macos_video::place_fill_window(app, &session.label);
    }
    #[cfg(not(target_os = "macos"))]
    {
        let (width, height) = *session.window_size.lock().unwrap_or_else(|e| e.into_inner());
        apply_video_rect_with_size(&session.player, rect, width, height, fit);
    }
}

fn configure_plugin_window_player(
    app: &AppHandle,
    session: &PluginWindowPlayer,
    prefs: &crate::player_prefs::PlaybackPrefs,
) {
    apply_plugin_window_layout(app, session);
    if let Some(store) = app.try_state::<crate::download::DownloadStore>() {
        let cache_dir = store.cache_dir();
        if std::fs::create_dir_all(&cache_dir).is_ok() {
            session.player.set_cache_dir(&cache_dir);
        }
    }
    if let Err(err) = session.player.set_hwdec(&prefs.hwdec) {
        crate::logs::push(
            "warn",
            format!("应用硬解设置失败（hwdec={}）：{err}", prefs.hwdec),
        );
    }
    session.player.set_cache_limits(256);
}

fn plugin_window_state_callback(
    app: AppHandle,
    label: String,
    state: Arc<Mutex<PlayerSnapshot>>,
    alive: Arc<AtomicBool>,
) -> StateCallback {
    Arc::new(move |snapshot: PlayerSnapshot| {
        if !alive.load(Ordering::SeqCst) {
            return;
        }
        let prev_geometry = state
            .lock()
            .map(|guard| (guard.video_ready, guard.width, guard.height))
            .unwrap_or((false, 0, 0));
        if let Ok(mut slot) = state.lock() {
            *slot = snapshot.clone();
        }
        if snapshot.video_ready
            && snapshot.width > 0
            && snapshot.height > 0
            && prev_geometry != (snapshot.video_ready, snapshot.width, snapshot.height)
        {
            let hub = app.state::<PlayerHub>();
            if let Some(session) = hub.plugin_player(&label) {
                apply_plugin_window_layout(&app, &session);
            }
        }
        let _ = app.emit_to(label.as_str(), "plugin-window-player-state", snapshot);
    })
}

async fn ensure_plugin_window_player(
    app: &AppHandle,
    label: &str,
) -> Result<Arc<PluginWindowPlayer>, String> {
    let hub = app.state::<PlayerHub>();
    if let Some(existing) = hub.plugin_player(label) {
        return Ok(existing);
    }
    let hwnd = render_handle_for(app, label)?;
    let prefs = app
        .try_state::<crate::player_prefs::PlayerPrefsStore>()
        .map(|store| store.load())
        .unwrap_or_default();
    let state = Arc::new(Mutex::new(PlayerSnapshot::default()));
    let alive = Arc::new(AtomicBool::new(true));
    let callback = plugin_window_state_callback(
        app.clone(),
        label.to_string(),
        Arc::clone(&state),
        Arc::clone(&alive),
    );
    let init_options = PlayerOptions {
        hwdec: prefs.hwdec.clone(),
        volume: prefs.volume,
        rate: prefs.rate,
    };
    let created = tauri::async_runtime::spawn_blocking(move || {
        Player::new_with_options(
            RenderTarget::from_handle(hwnd, 1280, 720),
            Some(callback),
            &init_options,
        )
    })
    .await
    .map_err(|e| format!("创建插件窗口播放器任务失败: {e}"))?
    .map_err(|e| e.to_string())?;
    let player = Arc::new(created);
    #[cfg(target_os = "macos")]
    if player.wants_hosted_window() {
        let label_for_drop = label.to_string();
        player.set_embedded_cleanup(move || {
            crate::macos_video::release_host(&label_for_drop);
        });
    }
    let window_size = app
        .get_webview_window(label)
        .and_then(|window| window.inner_size().ok())
        .map(|size| (size.width.max(1), size.height.max(1)))
        .unwrap_or((1120, 760));
    let setup = hub.take_plugin_setup(label).unwrap_or_default();
    let rect = setup
        .rect
        .unwrap_or((0, 0, window_size.0 as i32, window_size.1 as i32));
    let fit = setup.fit.unwrap_or(vbox_video::rect::FitMode::Contain);
    let size = setup.window_size.unwrap_or(window_size);
    let session = Arc::new(PluginWindowPlayer {
        label: label.to_string(),
        player,
        state,
        alive,
        rect: Mutex::new(rect),
        fit: Mutex::new(fit),
        window_size: Mutex::new(size),
        visible: AtomicBool::new(true),
        hls_session: Mutex::new(None),
        source: Mutex::new(None),
    });
    let hub = app.state::<PlayerHub>();
    if let Some(existing) = hub.plugin_player(label) {
        session.alive.store(false, Ordering::SeqCst);
        release_player_async(session.player.clone());
        return Ok(existing);
    }
    hub.set_plugin_player(label.to_string(), Arc::clone(&session));
    configure_plugin_window_player(app, &session, &prefs);
    crate::logs::push(
        "info",
        format!(
            "插件窗口播放器已初始化（{label}）：hwdec={} volume={:.0} rate={:.2}",
            prefs.hwdec, prefs.volume, prefs.rate
        ),
    );
    Ok(session)
}

fn require_plugin_window_player(
    app: &AppHandle,
    label: &str,
) -> Result<Arc<PluginWindowPlayer>, String> {
    app.state::<PlayerHub>()
        .plugin_player(label)
        .ok_or_else(|| "插件窗口播放器尚未初始化".to_string())
}

fn with_plugin_window_player<F>(app: &AppHandle, label: &str, action: F) -> Result<(), String>
where
    F: FnOnce(&Player) -> Result<(), vbox_player::PlayerError>,
{
    let session = require_plugin_window_player(app, label)?;
    action(&session.player).map_err(|e| e.to_string())?;
    let snapshot = session.player.snapshot();
    publish_plugin_window_state(app, &session, snapshot);
    Ok(())
}

async fn open_plugin_window_media(
    app: &AppHandle,
    label: &str,
    url: String,
    headers: Option<HashMap<String, String>>,
    start_sec: Option<f64>,
    media_info: Option<crate::download::SavedFileInfo>,
    force_direct: Option<bool>,
    decrypt_key: Option<String>,
) -> Result<(), String> {
    if url.trim().is_empty() {
        return Err("播放地址为空".to_string());
    }
    let body = async {
        let hub = app.state::<PlayerHub>();
        let _open_guard = hub.plugin_open_lock.lock().await;
        let prefs = app
            .try_state::<crate::player_prefs::PlayerPrefsStore>()
            .map(|store| store.load())
            .unwrap_or_default();
        let header_list: Vec<(String, String)> = headers
            .unwrap_or_default()
            .into_iter()
            .filter(|(k, v)| !k.trim().is_empty() && !v.trim().is_empty())
            .collect();
        let start = start_sec.filter(|sec| sec.is_finite() && *sec > 0.0);
        let media = build_media(
            app,
            &url,
            &header_list,
            media_info.clone(),
            force_direct.unwrap_or(false),
            decrypt_key.as_deref(),
        )
        .await?;
        let session = match ensure_plugin_window_player(app, label).await {
            Ok(session) => session,
            Err(err) => {
                if let Some(id) = media.hls_id {
                    finalize_hls_session(app, id);
                }
                return Err(err);
            }
        };
        let old_hls = session
            .hls_session
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        *session.hls_session.lock().unwrap_or_else(|e| e.into_inner()) = media.hls_id.clone();
        if let Some(old) = old_hls {
            if Some(old.as_str()) != media.hls_id.as_deref() {
                finalize_hls_session(app, old);
            }
        }
        if let Ok(mut guard) = session.source.lock() {
            *guard = Some(SourceInfo {
                url: url.clone(),
                headers: header_list,
                position: start.unwrap_or(0.0),
                force_direct: force_direct.unwrap_or(false),
                media_info,
                decrypt_key,
            });
        }
        configure_plugin_window_player(app, &session, &prefs);
        if let Err(err) =
            load_and_play(&session.player, &media, start, prefs.volume, prefs.rate).await
        {
            let mut guard = session.hls_session.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(id) = media.hls_id {
                if guard.as_deref() == Some(id.as_str()) {
                    *guard = None;
                    drop(guard);
                    finalize_hls_session(app, id);
                }
            }
            return Err(err);
        }
        crate::plugins::migrate_bundled_enhance(app, &prefs.enhance);
        if let Err(err) = crate::plugins::apply_render(app) {
            crate::logs::push(
                "warn",
                format!("应用画质增强/插件失败（{}）：{err}", prefs.enhance),
            );
        }
        let snapshot = session.player.snapshot();
        publish_plugin_window_state(app, &session, snapshot);
        Ok(())
    };
    body.await
}

fn release_plugin_window_player(app: &AppHandle, label: &str) {
    let hub = app.state::<PlayerHub>();
    if let Some(session) = hub.take_plugin_player(label) {
        session.alive.store(false, Ordering::SeqCst);
        if let Some(id) = session
            .hls_session
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            finalize_hls_session(app, id);
        }
        release_player_async(session.player.clone());
    }
    if let Ok(mut guard) = hub.plugin_setup.lock() {
        guard.remove(label);
    }
}

/// `HandoffSessions` 的真实实现：所有操作都落到具体 `Player` 上。
struct LiveSessions<'a> {
    app: &'a AppHandle,
    hub: &'a PlayerHub,
    headers: Vec<(String, String)>,
}

impl HandoffSessions for LiveSessions<'_> {
    fn has(&mut self, slot: SlotId) -> bool {
        self.hub.slot_player(slot).is_some()
    }

    fn load(
        &mut self,
        slot: SlotId,
        media: &str,
        position: f64,
        volume: f64,
    ) -> Result<(), String> {
        let player = self
            .hub
            .slot_player(slot)
            .ok_or_else(|| format!("{} 会话不存在", slot_label(self.hub, slot)))?;
        apply_mpv_proxy_for_url(&player, media);
        // 同一媒体只 seek，避免 HLS 重新 loadfile 多等 1–2 秒。
        let same = !media.is_empty() && player.snapshot().url == media;
        if same {
            if position > 0.0 {
                player.seek(position).map_err(|e| e.to_string())?;
            }
        } else {
            player
                .open(media, &self.headers, Some(position.max(0.0)))
                .map_err(|e| e.to_string())?;
        }
        // 预滚用「手动音量 0」而不是 mute：保证解码器 / 音频输出真正跑起来。
        let _ = player.set_mute(false);
        player.set_volume(volume).map_err(|e| e.to_string())?;
        player.play().map_err(|e| e.to_string())?;
        Ok(())
    }

    fn wait_ready(&mut self, slot: SlotId, timeout: std::time::Duration) -> WaitOutcome {
        let Some(player) = self.hub.slot_player(slot) else {
            return WaitOutcome::Error("目标会话不存在".to_string());
        };
        match player.wait_ready(timeout) {
            vbox_player::ReadyOutcome::Ready => WaitOutcome::Ready,
            vbox_player::ReadyOutcome::Timeout => WaitOutcome::Timeout,
            vbox_player::ReadyOutcome::Error(err) => WaitOutcome::Error(err),
            vbox_player::ReadyOutcome::Ended => WaitOutcome::Ended,
            vbox_player::ReadyOutcome::Shutdown => WaitOutcome::Error("播放器已关闭".to_string()),
            vbox_player::ReadyOutcome::Superseded => WaitOutcome::Superseded,
        }
    }

    fn pause(&mut self, slot: SlotId) {
        if let Some(player) = self.hub.slot_player(slot) {
            let _ = player.pause();
            let _ = player.set_mute(true);
        }
    }

    fn play(&mut self, slot: SlotId, volume: f64) {
        if let Some(player) = self.hub.slot_player(slot) {
            let _ = player.set_mute(false);
            let _ = player.set_volume(volume);
            let _ = player.play();
        }
    }

    fn set_visible(&mut self, slot: SlotId, visible: bool) {
        if slot != SlotId::Inline {
            // stage 的显隐由窗口模块控制（隐藏/销毁窗口），这里不碰窗口，
            // 避免回滚时把仍在播放的源窗口误隐藏。
            return;
        }
        self.hub
            .visible_allowed
            .store(visible, std::sync::atomic::Ordering::SeqCst);
        #[cfg(target_os = "macos")]
        crate::macos_video::set_main_visible(self.app, visible);
        if let Some(player) = self.hub.slot_player(slot) {
            // 重新下发 margins：回到内嵌时视频要落回详情页窗格。
            let fit = self.hub.fit();
            apply_margins_for(self.app, &player, "main", self.hub.current_rect(), fit);
        }
    }
}

/// 当前 active 槽位。
fn active_slot(hub: &PlayerHub) -> SlotId {
    if hub.created_target().as_deref() == Some(PLAYER_WINDOW_LABEL) {
        SlotId::Stage
    } else {
        SlotId::Inline
    }
}

/// 广播宿主状态（`playback:host`），前端可据此做投影；过渡态为 null 表示稳定。
fn emit_host(app: &AppHandle, hub: &PlayerHub, transition: Option<(&str, &str, &str)>) {
    let active = match active_slot(hub) {
        SlotId::Inline => "inline",
        SlotId::Stage => "stage",
    };
    let mode = crate::player_host::current_mode()
        .map(|mode| mode.as_str())
        .unwrap_or("window");
    let _ = app.emit(
        "playback:host",
        serde_json::json!({
            "active": active,
            "stageMode": mode,
            "transition": transition.map(|(from, to, phase)| serde_json::json!({
                "from": from,
                "to": to,
                "phase": phase,
            })),
        }),
    );
}

/// stage 形态变化（窗口内 PiP / 全屏按钮）：同步状态机并广播宿主事件。
pub(crate) fn note_stage_mode(app: &AppHandle, mode: crate::player_host::StageMode) {
    let hub = app.state::<PlayerHub>();
    if hub.slot_player(SlotId::Stage).is_none() {
        return;
    }
    let target = match mode {
        crate::player_host::StageMode::Pip => HostTarget::StagePip,
        crate::player_host::StageMode::Fullscreen => HostTarget::StageFullscreen,
        crate::player_host::StageMode::Window => HostTarget::StageWindow,
    };
    let _ = hub.orchestrator().request(target);
    emit_host(app, &hub, None);
}

/// 当前槽位实例的首选音量（拿不到时回退到已保存设置）。
fn desired_volume(app: &AppHandle, hub: &PlayerHub, slot: SlotId) -> f64 {
    hub.slot_player(slot)
        .and_then(|player| player.property_f64("volume"))
        .filter(|volume| volume.is_finite())
        .unwrap_or_else(|| {
            app.try_state::<crate::player_prefs::PlayerPrefsStore>()
                .map(|store| store.load().volume)
                .unwrap_or(80.0)
        })
}

/* ---------------- Tauri 命令 ---------------- */

/// 打开媒体并开始播放（m3u8/mp4 直链）。
/// 插件独立窗口使用各自独立的 libmpv 会话；其它窗口仍走主播放器 Hub。
#[tauri::command]
pub async fn player_open(
    app: AppHandle,
    window: tauri::WebviewWindow,
    url: String,
    headers: Option<HashMap<String, String>>,
    start_sec: Option<f64>,
    media_info: Option<crate::download::SavedFileInfo>,
    force_direct: Option<bool>,
    decrypt_key: Option<String>,
) -> Result<(), String> {
    let label = window.label();
    if is_plugin_window_label(label) {
        return open_plugin_window_media(
            &app,
            label,
            url,
            headers,
            start_sec,
            media_info,
            force_direct,
            decrypt_key,
        )
        .await;
    }
    player_open_main(
        app,
        url,
        headers,
        start_sec,
        media_info,
        force_direct,
        decrypt_key,
    )
    .await
}

pub(crate) async fn player_open_main(
    app: AppHandle,
    url: String,
    headers: Option<HashMap<String, String>>,
    start_sec: Option<f64>,
    media_info: Option<crate::download::SavedFileInfo>,
    force_direct: Option<bool>,
    decrypt_key: Option<String>,
) -> Result<(), String> {
    if url.trim().is_empty() {
        return Err("播放地址为空".to_string());
    }
    let hub = app.state::<PlayerHub>();
    // 串行化宿主切换 / 建会话：并发点集时后一个请求等前一个交接结束，
    // 避免两个预滚同时改同一个 Player 的媒体（表现为画面来回跳）。
    let _handoff_guard = hub.handoff_lock.lock().await;

    let target_label = hub.target_label();
    let target_slot = if target_label == PLAYER_WINDOW_LABEL {
        SlotId::Stage
    } else {
        SlotId::Inline
    };
    // 播放设置（硬解 / 上次音量 / 默认倍速）：来自 <app_data_dir>/player.json。
    let prefs = app
        .try_state::<crate::player_prefs::PlayerPrefsStore>()
        .map(|store| store.load())
        .unwrap_or_default();
    let header_list: Vec<(String, String)> = headers
        .unwrap_or_default()
        .into_iter()
        .filter(|(k, v)| !k.trim().is_empty() && !v.trim().is_empty())
        .collect();
    let start = start_sec.filter(|sec| sec.is_finite() && *sec > 0.0);

    // 当前播放源：反向交接（收回内嵌）时用它重新建代理 / 会话。
    hub.set_source(SourceInfo {
        url: url.clone(),
        headers: header_list.clone(),
        position: start.unwrap_or(0.0),
        force_direct: force_direct.unwrap_or(false),
        media_info: media_info.clone(),
        decrypt_key: decrypt_key.clone(),
    });

    // HLS 走本地代理。注意：这里只建新会话，不先收尾旧会话——
    // 交接失败时源会话还要继续播，旧代理必须保持可用。
    let media = build_media(
        &app,
        &url,
        &header_list,
        media_info,
        force_direct.unwrap_or(false),
        decrypt_key.as_deref(),
    )
    .await?;
    let old_hls = hub.hls_session_id();
    let target = host_target_for(target_slot);
    let decision = hub.orchestrator().request(target);

    match decision {
        Decision::Coalesced { .. } => {
            // 已有交接在进行：本次请求不抢占（调用方多为连续点集，前一次落下后
            // 页面会再发一次）；关掉为本次新建的代理，避免泄漏。
            if let Some(id) = media.hls_id {
                finalize_hls_session(&app, id);
            }
            return Ok(());
        }
        Decision::Instant => {
            // 同一宿主内换集 / 重新打开：直接 loadfile，不涉及双会话。
            let player = match ensure_slot_player(&app, target_slot).await {
                Ok(player) => player,
                Err(err) => {
                    if let Some(id) = media.hls_id {
                        finalize_hls_session(&app, id);
                    }
                    return Err(err);
                }
            };
            hub.activate_slot(target_slot);
            configure_player(&app, &player, &slot_label(&hub, target_slot), &prefs);
            crate::plugins::migrate_bundled_enhance(&app, &prefs.enhance);
            if let Err(err) = load_and_play(&player, &media, start, prefs.volume, prefs.rate).await
            {
                if let Some(id) = media.hls_id {
                    finalize_hls_session(&app, id);
                }
                return Err(err);
            }
            if let Err(err) = crate::plugins::apply_render(&app) {
                crate::logs::push(
                    "warn",
                    format!("应用画质增强/插件失败（{}）：{err}", prefs.enhance),
                );
            }
            apply_margins(&app, &hub);
            adopt_media(&app, &hub, &media, old_hls);
            hub.apply_state(&app, player.snapshot());
            emit_host(&app, &hub, None);
        }
        Decision::Start { from, to, token } => {
            // 目标会话先就绪（桥接页面在独立窗口内调用本命令时，窗口已创建）。
            let target_player = match ensure_slot_player(&app, to).await {
                Ok(player) => player,
                Err(err) => {
                    let _ = hub.orchestrator().fail(token);
                    if let Some(id) = media.hls_id {
                        finalize_hls_session(&app, id);
                    }
                    if to == SlotId::Stage {
                        abort_stage_open(&app, &hub, &err);
                    }
                    return Err(err);
                }
            };
            let has_source = hub.slot_player(from).is_some();

            if !has_source {
                // 冷启动：没有可预滚的源会话，直接打开目标。
                hub.activate_slot(to);
                configure_player(&app, &target_player, &slot_label(&hub, to), &prefs);
                crate::plugins::migrate_bundled_enhance(&app, &prefs.enhance);
                if let Err(err) =
                    load_and_play(&target_player, &media, start, prefs.volume, prefs.rate).await
                {
                    let _ = hub.orchestrator().fail(token);
                    if let Some(id) = media.hls_id {
                        finalize_hls_session(&app, id);
                    }
                    if to == SlotId::Stage {
                        abort_stage_open(&app, &hub, &err);
                    }
                    return Err(err);
                }
                if let Err(err) = crate::plugins::apply_render(&app) {
                    crate::logs::push(
                        "warn",
                        format!("应用画质增强/插件失败（{}）：{err}", prefs.enhance),
                    );
                }
                apply_margins(&app, &hub);
                adopt_media(&app, &hub, &media, old_hls);
                hub.apply_state(&app, target_player.snapshot());
                let _ = hub.orchestrator().complete(token);
                emit_host(&app, &hub, None);
                return Ok(());
            }

            // 双会话预滚：目标 volume=0 起播 → 等首帧 → 一帧内换音频/可见性。
            let plan = HandoffPlan::new(
                media.url.clone(),
                start.unwrap_or(0.0),
                desired_volume(&app, &hub, from),
            );
            let mut sessions = LiveSessions {
                app: &app,
                hub: &hub,
                headers: media.headers.clone(),
            };
            emit_host(
                &app,
                &hub,
                Some((slot_name(from), slot_name(to), "preloading")),
            );
            let outcome = run_handoff(&mut sessions, from, to, &plan);
            match outcome {
                HandoffOutcome::Committed => {
                    hub.activate_slot(to);
                    configure_player(&app, &target_player, &slot_label(&hub, to), &prefs);
                    let _ = target_player.set_rate(prefs.rate);
                    // 交接时源会话音量优先（用户刚调过），再回落到设置值。
                    let volume = plan.volume;
                    let _ = target_player.set_volume(volume);
                    let _ = target_player.play();
                    if let Err(err) = crate::plugins::apply_render(&app) {
                        crate::logs::push(
                            "warn",
                            format!("应用画质增强/插件失败（{}）：{err}", prefs.enhance),
                        );
                    }
                    apply_margins(&app, &hub);
                    adopt_media(&app, &hub, &media, old_hls);
                    hub.apply_state(&app, target_player.snapshot());
                    let _ = hub.orchestrator().complete(token);
                    emit_host(
                        &app,
                        &hub,
                        Some((slot_name(from), slot_name(to), "committed")),
                    );
                }
                HandoffOutcome::RolledBack(err) => {
                    let _ = hub.orchestrator().fail(token);
                    if let Some(id) = media.hls_id {
                        finalize_hls_session(&app, id);
                    }
                    let message = err.message();
                    crate::logs::push("warn", format!("交接失败：{message}"));
                    let _ = app.emit(
                        "playback:error",
                        serde_json::json!({
                            "scope": "handoff",
                            "message": message,
                            "recoverable": true,
                        }),
                    );
                    if to == SlotId::Stage {
                        // 弹窗打开失败：拆掉这次新建的 stage 会话与窗口，主窗继续播。
                        abort_stage_open(&app, &hub, &message);
                    }
                    emit_host(
                        &app,
                        &hub,
                        Some((slot_name(from), slot_name(to), "rolledBack")),
                    );
                    return Err(message);
                }
            }
        }
    }
    Ok(())
}

/// 一次普通打开：loadfile → 解除暂停 → 恢复音量 / 倍速。
async fn load_and_play(
    player: &Arc<Player>,
    media: &ReadyMedia,
    start: Option<f64>,
    volume: f64,
    rate: f64,
) -> Result<(), String> {
    let runner = Arc::clone(player);
    let url = media.url.clone();
    let headers = media.headers.clone();
    apply_mpv_proxy_for_url(player, &url);
    tauri::async_runtime::spawn_blocking(move || runner.open(&url, &headers, start))
        .await
        .map_err(|e| format!("打开媒体任务失败: {e}"))?
        .map_err(|e| e.to_string())?;
    // 复用实例的 pause 属性可能仍是上一轮的 true，loadfile 不会自动解除暂停。
    player.play().map_err(|e| e.to_string())?;
    player.set_volume(volume).map_err(|e| e.to_string())?;
    player.set_rate(rate).map_err(|e| e.to_string())?;
    player.refresh();
    Ok(())
}

/// 交接成功后登记新媒体：先切当前代理会话，再收尾旧会话（导出自动保存等）。
fn adopt_media(app: &AppHandle, hub: &PlayerHub, media: &ReadyMedia, old_hls: Option<String>) {
    hub.set_hls_session_opt(media.hls_id.clone());
    if let Some(old) = old_hls {
        if Some(old.as_str()) != media.hls_id.as_deref() {
            finalize_hls_session(app, old);
        }
    }
}

/// 重播当前媒体：用原始播放源重新 loadfile 到 0 秒。
///
/// 为什么不能只 `seek(0) + play()`：`keep-open=no` 在 EOF 会卸载媒体，
/// 此时 seek/play 对已卸载的文件无效（表现为一直停在 ended）。
/// 本命令复用 `player_open` 的完整链路（HLS 代理 / 选项 / 插件），
/// 并保留用户当前的音量与倍速，避免重播把音量重置成 player.json 里的旧值。
#[tauri::command]
pub async fn player_replay(app: AppHandle, window: tauri::WebviewWindow) -> Result<(), String> {
    let label = window.label();
    if is_plugin_window_label(label) {
        let hub = app.state::<PlayerHub>();
        let session = require_plugin_window_player(&app, label)?;
        let source = session
            .source
            .lock()
            .ok()
            .and_then(|guard| guard.clone())
            .ok_or_else(|| "当前没有可重播的播放源".to_string())?;
        if source.url.trim().is_empty() {
            return Err("当前播放源为空，无法重播".to_string());
        }
        let before = session.player.property_f64("volume").and_then(|volume| {
            let rate = session.player.property_f64("speed")?;
            Some((volume, rate))
        });
        let headers: HashMap<String, String> = source.headers.into_iter().collect();
        let result = open_plugin_window_media(
            &app,
            label,
            source.url,
            Some(headers),
            Some(0.0),
            source.media_info,
            Some(source.force_direct),
            source.decrypt_key,
        )
        .await;
        if let Some((volume, rate)) = before {
            if let Some(session) = hub.plugin_player(label) {
                let _ = session.player.set_volume(volume);
                let _ = session.player.set_rate(rate);
                let snapshot = session.player.snapshot();
                publish_plugin_window_state(&app, &session, snapshot);
            }
        }
        return result;
    }
    let (source, before) = {
        let hub = app.state::<PlayerHub>();
        let source = hub
            .source()
            .ok_or_else(|| "当前没有可重播的播放源".to_string())?;
        if source.url.trim().is_empty() {
            return Err("当前播放源为空，无法重播".to_string());
        }
        let before = hub.player().and_then(|player| {
            let volume = player.property_f64("volume")?;
            let rate = player.property_f64("speed")?;
            Some((volume, rate))
        });
        (source, before)
    };

    let headers: HashMap<String, String> = source.headers.into_iter().collect();
    let force_direct = source.force_direct;
    let media_info = source.media_info;
    let decrypt_key = source.decrypt_key;
    let result = player_open_main(
        app.clone(),
        source.url,
        Some(headers),
        Some(0.0),
        media_info,
        Some(force_direct),
        decrypt_key,
    )
    .await;

    // 重播沿用用户此刻的音量/倍速（player_open 会先按 player.json 的旧值设置）。
    if let Some((volume, rate)) = before {
        if let Some(player) = app.state::<PlayerHub>().player() {
            let _ = player.set_volume(volume);
            let _ = player.set_rate(rate);
        }
    }
    result
}

/* ---------------- 独立播放器窗口 ---------------- */

/// 独立播放器窗口标签。
const PLAYER_WINDOW_LABEL: &str = "player-window";

/// 独立播放器窗口里的选集条目（窗口内「选集」面板直接使用，不再回主窗查询）。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PlayerWindowEpisode {
    pub title: String,
    pub url: String,
}

/// 独立播放器窗口的播放请求（由详情页发起，窗口前端取走并调用 player_open）。
///
/// 除播放地址外还带完整播放上下文：剧名 / 当前集 / 全部选集 / 封面 / 自动保存状态，
/// 这样播放器窗口可以独享完整 UI（无需每次切集都回主窗查询）。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PlayerWindowRequest {
    pub url: String,
    pub headers: Option<HashMap<String, String>>,
    pub start_sec: Option<f64>,
    pub title: Option<String>,
    /// 剧名（顶部信息条 + 选集面板标题）
    pub series_name: Option<String>,
    /// 当前集文案（「第 N 集」）
    pub episode_label: Option<String>,
    /// 当前线路全部选集
    pub episodes: Option<Vec<PlayerWindowEpisode>>,
    /// 当前集序号（与 episodes 对应，-1 = 未选中）
    pub active_episode: Option<i64>,
    /// 封面地址（idle 态背景）
    pub cover: Option<String>,
    /// 单片「播放时自动保存」开关当前状态
    pub auto_save: Option<bool>,
    /// 剧集元信息（写播放缓存 manifest / 缓存页 / 历史命中）
    pub media_info: Option<crate::download::SavedFileInfo>,
    /// true = 本地离线 m3u8，不再走 HLS 代理
    pub force_direct: Option<bool>,
    /// 冷启动入场矩形（屏幕物理像素）：由详情页按内嵌孔位计算。
    /// 有值时窗口先出现在这个位置，前端首帧就绪后调用 `player_window_settle` 动画到目标形态，
    /// 把建窗 + 建会话的 300–800ms 藏在「窗口从视频位置长出来」的过程里。
    pub origin_rect: Option<StageOrigin>,
    /// 打开后落到哪个形态：window（默认）/ pip / fullscreen。
    /// 详情页的「小窗播放」直接传 pip，窗口不再先放大再缩小。
    pub stage_mode: Option<String>,
}

/// stage 窗口入场矩形（屏幕物理像素）。
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StageOrigin {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// 在独立窗口里打开视频：创建/复用播放器窗口，并把 mpv 渲染目标切到该窗口。
#[tauri::command]
pub async fn player_window_open(
    app: AppHandle,
    request: PlayerWindowRequest,
) -> Result<(), String> {
    if request.url.trim().is_empty() {
        return Err("播放地址为空".to_string());
    }
    let hub = app.state::<PlayerHub>();
    // 每次弹出都推进代际号：取消「保留 5 分钟」计时器与延迟销毁，避免误伤新窗口。
    STAGE_HIDE_GEN.fetch_add(1, Ordering::SeqCst);
    // 期望形态：详情页的「小窗播放」直接 pip；缺省时首次打开用普通窗口，
    // 之后切集 / 重新请求保持当前形态（pending=None）。
    let requested = request
        .stage_mode
        .as_deref()
        .and_then(crate::player_host::StageMode::parse);
    let window_exists = app.get_webview_window(PLAYER_WINDOW_LABEL).is_some();
    crate::player_host::remember_pending_mode(match requested {
        Some(mode) => Some(mode),
        None if !window_exists => Some(crate::player_host::StageMode::Window),
        None => None,
    });
    // 注意：这里不再无条件 stop + drop 旧 mpv 实例。
    // 旧实现会在「窗口已存在（切集）」路径上销毁 Player，而 mpv 的 terminate_destroy 在
    // 该窗口仍持有 VO 时可能阻塞，导致整个命令永远不返回（表现为切集没反应、IPC 卡死）。
    // 现在把实例生命周期交给 player_open：它发现 created_target 与目标窗口一致时会复用实例，
    // 只用 loadfile 换集；真正需要重建时才在那边销毁。
    hub.set_target_label(PLAYER_WINDOW_LABEL);
    hub.set_inline_label("main");
    // 串行化「检查窗口是否存在 → 创建 OS 窗口」整段：并发调用时前一个还在创建，
    // 后一个的 get_webview_window 仍返回 None，会绕过重复 label 检查再建一个同
    // label 窗口（成孤儿窗）。锁覆盖到本函数结束，后到者进入时窗口已存在。
    let _build_guard = hub
        .window_build_lock
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if let Ok(mut guard) = hub.window_pending.lock() {
        *guard = Some(request.clone());
    }
    if app.get_webview_window(PLAYER_WINDOW_LABEL).is_none() {
        // 冷启动：优先从详情页上报的内嵌孔位「长出来」，避免先闪一个居中的空窗口。
        let scale = app
            .get_webview_window("main")
            .and_then(|window| window.scale_factor().ok())
            .unwrap_or(1.0);
        let mut builder = tauri::WebviewWindowBuilder::new(
            &app,
            PLAYER_WINDOW_LABEL,
            tauri::WebviewUrl::App("index.html#/player-window".into()),
        )
        .title("VBox 播放器")
        // 透明是给窗口 UI 的圆角/浮层用的。HDR 直通若因 DWM 合感受损（Windows），
        // 先在这里关闭 transparent 复测；macOS 的 HDR 走 macos_video 挖洞（见该模块注释）。
        .transparent(true)
        .min_inner_size(320.0, 180.0);
        match request.origin_rect {
            Some(rect) if rect.width > 0 && rect.height > 0 => {
                crate::player_host::remember_origin(Some(crate::player_host::Frame {
                    x: rect.x,
                    y: rect.y,
                    w: rect.width,
                    h: rect.height,
                }));
                builder = builder
                    .inner_size(
                        (rect.width as f64 / scale).max(160.0),
                        (rect.height as f64 / scale).max(90.0),
                    )
                    .position(rect.x as f64 / scale, rect.y as f64 / scale);
            }
            _ => {
                crate::player_host::remember_origin(None);
                builder = builder.inner_size(1280.0, 720.0).center();
            }
        }
        // 小窗：创建时就不要标题栏/置顶/隐藏任务栏，避免先闪一下带边框的大窗再缩。
        if requested == Some(crate::player_host::StageMode::Pip) {
            builder = builder
                .decorations(false)
                .resizable(false)
                .always_on_top(true)
                .skip_taskbar(true);
        }
        let window = match builder.build() {
            Ok(window) => window,
            Err(e) => {
                // 建窗失败：目标标签与待播请求都必须回滚，否则后续内嵌播放会误发到 stage。
                hub.set_target_label("main");
                if let Ok(mut guard) = hub.window_pending.lock() {
                    *guard = None;
                }
                return Err(format!("创建播放器窗口失败: {e}"));
            }
        };
        let _ = window.set_focus();
        let handle = app.clone();
        window.on_window_event(move |event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                // 不销毁窗口：先走后端反向交接（预滚内嵌 → 首帧就绪 → 隐藏 stage），
                // 交接期间窗口仍显示画面，失败则保持独立窗口继续播放。
                api.prevent_close();
                let handle = handle.clone();
                tauri::async_runtime::spawn(async move {
                    if let Err(err) = player_window_close(handle.clone()).await {
                        crate::logs::push("warn", format!("关闭独立窗口时收回内嵌失败：{err}"));
                        let _ = handle.emit(
                            "playback:error",
                            serde_json::json!({
                                "scope": "handoff",
                                "message": err,
                                "recoverable": true,
                            }),
                        );
                    }
                });
            }
        });
    } else {
        // 窗口已存在（例如切集 / 从隐藏状态重新弹出）：请求走事件广播。
        // 同时清掉首次挂载用的 pending，避免隐藏窗口被 HMR/重载后重放旧请求。
        if let Ok(mut guard) = hub.window_pending.lock() {
            *guard = None;
        }
        // 重新弹出：取消可能的「保留 5 分钟后释放」计时（代际号已在函数入口推进）。
        crate::player_host::remember_origin(request.origin_rect.map(|rect| {
            crate::player_host::Frame {
                x: rect.x,
                y: rect.y,
                w: rect.width,
                h: rect.height,
            }
        }));
        // 先把可能被最小化/遮挡的窗口拉回前台，再把新请求广播给播放器窗口页面。
        if let Some(window) = app.get_webview_window(PLAYER_WINDOW_LABEL) {
            let _ = window.unminimize();
            let _ = window.show();
            let _ = window.set_focus();
        }
        let _ = app.emit("player-window-play", request);
    }
    Ok(())
}

/// 播放器窗口页面加载后取走待播请求（取一次即清空）。
#[tauri::command]
pub fn player_window_take(app: AppHandle) -> Option<PlayerWindowRequest> {
    app.state::<PlayerHub>()
        .window_pending
        .lock()
        .ok()
        .and_then(|mut guard| guard.take())
}

/// 收起独立播放器窗口并把渲染目标切回主窗口。
///
/// 反向交接：先把主窗挂起的会话静音预滚（同一原始地址 + 当前进度），首帧就绪后
/// 一帧内切回主窗，再按保留策略隐藏/释放 stage。失败则保持独立窗口继续播放。
#[tauri::command]
pub async fn player_window_close(app: AppHandle) -> Result<(), String> {
    remember_volume(&app);
    let hub = app.state::<PlayerHub>();
    let _guard = hub.handoff_lock.lock().await;
    hub.set_inline_label("main");
    let position = hub.snapshot().position_sec;
    let decision = hub.orchestrator().request(HostTarget::Inline);

    let hide_without_resume = |app: &AppHandle, hub: &PlayerHub| {
        let retiring = if hub.created_target().as_deref() == Some(PLAYER_WINDOW_LABEL) {
            hub.take_player()
        } else {
            None
        };
        hub.set_target_label("main");
        let _ = hub.take_autosave();
        finish_stage_hide(app, hub, retiring, position, true, true, false);
    };

    match decision {
        Decision::Coalesced { .. } => Ok(()),
        Decision::Instant => {
            hide_without_resume(&app, &hub);
            Ok(())
        }
        Decision::Start { from, to, token } => {
            let Some(source) = hub.source() else {
                let _ = hub.orchestrator().fail(token);
                hide_without_resume(&app, &hub);
                return Ok(());
            };
            if hub.slot_player(from).is_none() {
                let _ = hub.orchestrator().fail(token);
                hide_without_resume(&app, &hub);
                return Ok(());
            }

            // 为内嵌会话重新准备媒体（HLS 会新建代理；CENC 会命中本地解密缓存）。
            let decrypt_key = source.decrypt_key.clone();
            let media = match build_media(
                &app,
                &source.url,
                &source.headers,
                source.media_info.clone(),
                source.force_direct,
                decrypt_key.as_deref(),
            )
            .await
            {
                Ok(media) => media,
                Err(err) => {
                    let _ = hub.orchestrator().fail(token);
                    crate::logs::push("warn", format!("准备内嵌播放媒体失败：{err}"));
                    return Err(err);
                }
            };
            let inline = match ensure_slot_player(&app, to).await {
                Ok(player) => player,
                Err(err) => {
                    let _ = hub.orchestrator().fail(token);
                    if let Some(id) = media.hls_id {
                        finalize_hls_session(&app, id);
                    }
                    return Err(err);
                }
            };
            let plan = HandoffPlan::new(
                media.url.clone(),
                if position > 0.0 {
                    position
                } else {
                    source.position
                },
                desired_volume(&app, &hub, from),
            );
            let mut sessions = LiveSessions {
                app: &app,
                hub: &hub,
                headers: media.headers.clone(),
            };
            emit_host(
                &app,
                &hub,
                Some((slot_name(from), slot_name(to), "preloading")),
            );

            match run_handoff(&mut sessions, from, to, &plan) {
                HandoffOutcome::Committed => {
                    let stage_hls = hub.hls_session_id();
                    hub.set_target_label("main");
                    hub.activate_slot(to);
                    apply_margins(&app, &hub);
                    if let Err(err) = crate::plugins::apply_render(&app) {
                        crate::logs::push("warn", format!("应用画质增强/插件失败：{err}"));
                    }
                    // 收起独立窗口等价于「离开这一集的弹窗」：与旧行为一致，取消本集自动保存。
                    let _ = hub.take_autosave();
                    // 目标代理登记为当前会话；旧 stage 代理在提交后收尾。
                    adopt_media(&app, &hub, &media, stage_hls);
                    hub.apply_state(&app, inline.snapshot());
                    let _ = hub.orchestrator().complete(token);
                    // 保留策略：releaseOnHide 释放 stage，keep5m/always 只隐藏；
                    // 状态与 HLS 已由上面的交接处理，这里不再重复重置。
                    finish_stage_hide(&app, &hub, None, position, false, false, true);
                    emit_host(
                        &app,
                        &hub,
                        Some((slot_name(from), slot_name(to), "committed")),
                    );
                    Ok(())
                }
                HandoffOutcome::RolledBack(err) => {
                    let _ = hub.orchestrator().fail(token);
                    if let Some(id) = media.hls_id {
                        finalize_hls_session(&app, id);
                    }
                    let message = err.message();
                    crate::logs::push("warn", format!("收回内嵌失败：{message}"));
                    let _ = app.emit(
                        "playback:error",
                        serde_json::json!({
                            "scope": "handoff",
                            "message": message,
                            "recoverable": true,
                        }),
                    );
                    emit_host(
                        &app,
                        &hub,
                        Some((slot_name(from), slot_name(to), "rolledBack")),
                    );
                    Err(message)
                }
            }
        }
    }
}

/// 独立窗口收起后的统一收尾：按设置里的保留策略决定「立即释放」还是「隐藏 + 挂起」。
///
/// 释放路径必须先把窗口销毁、再销毁 mpv：`terminate_destroy` 在该窗口仍持有 VO 时会阻塞，
/// 所以 mpv 的 drop 一律丢到后台线程，UI 线程永不等待。
///
/// `finalize_hls` / `reset_state` / `resumed` 供「交接成功」路径关闭副作用：
/// 代理与播放状态已切到内嵌会话，不能再把刚恢复的状态重置成 idle。
fn finish_stage_hide(
    app: &AppHandle,
    hub: &PlayerHub,
    retiring: Option<Arc<Player>>,
    position: f64,
    finalize_hls: bool,
    reset_state: bool,
    resumed: bool,
) {
    let policy = crate::player_host::retention(app);
    let retention = vbox_session::RetentionPolicy::parse(&policy)
        .unwrap_or(vbox_session::RetentionPolicy::ReleaseOnHide);
    let released = retention == vbox_session::RetentionPolicy::ReleaseOnHide;

    if finalize_hls {
        if let Some(id) = hub.take_hls_session() {
            finalize_hls_session(app, id);
        }
    }

    if released {
        if let Some(player) = retiring {
            release_player_async(player);
        }
        if let Some(player) = hub.take_parked(PLAYER_WINDOW_LABEL) {
            release_player_async(player);
        }
        // 不在这里 hide：先让页面收到卸载事件并 ack，否则隐藏后的 WebView 可能挂起事件循环。
        destroy_stage_window_async(app);
    } else {
        let cache_mb = app
            .try_state::<crate::player_prefs::PlayerPrefsStore>()
            .map(|store| store.load())
            .unwrap_or_default()
            .normalized()
            .stage_hidden_cache_mb;
        if let Some(player) = retiring {
            let _ = player.pause();
            let _ = player.set_mute(true);
            player.set_cache_limits(cache_mb);
            if let Err(doomed) = hub.park_player(player, PLAYER_WINDOW_LABEL.to_string()) {
                release_player_async(doomed);
            }
        }
        if let Some(player) = hub.peek_parked(PLAYER_WINDOW_LABEL) {
            player.set_cache_limits(cache_mb);
        }
        if let Some(window) = app.get_webview_window(PLAYER_WINDOW_LABEL) {
            let _ = window.hide();
        }
        schedule_stage_release(app, &policy);
    }

    if let Ok(mut guard) = hub.window_pending.lock() {
        *guard = None;
    }
    if reset_state {
        hub.apply_state(app, PlayerSnapshot::default());
    }
    // 通知主窗：独立窗口已收起；`resumed=true` 表示内嵌会话已由后端接续，
    // 详情页不要再 loadfile 一次（否则会多等一个首帧）。
    let _ = app.emit(
        "player-window-closed",
        serde_json::json!({
            "positionSec": position,
            "released": released,
            "resumed": resumed,
        }),
    );
}

/// 后台销毁 stage 窗口（先让页面卸载并 ack，再拆 WebView2，避免 PostMessage 告警）。
fn destroy_stage_window_async(app: &AppHandle) {
    let teardown = app.clone();
    let generation = STAGE_HIDE_GEN.load(Ordering::SeqCst);
    std::thread::spawn(move || {
        let acked = crate::player_host::request_stage_unload(&teardown);
        crate::logs::push("info", format!("[stage] 释放前页面卸载确认：acked={acked}"));
        // 页面已收到卸载事件（或 400ms 超时）：立刻隐藏，避免最后一帧继续悬在内嵌画面上。
        if STAGE_HIDE_GEN.load(Ordering::SeqCst) != generation {
            return;
        }
        if let Some(window) = teardown.get_webview_window(PLAYER_WINDOW_LABEL) {
            let _ = window.hide();
        }
        // 让 WebView2 把剩余 IPC 排空；实测 120ms 仍有零星 PostMessage 告警，
        // 这里统一放宽到 600ms（窗口在 ack/超时后已经隐藏，不影响观感）。
        std::thread::sleep(std::time::Duration::from_millis(600));
        // 期间又被重新弹出（窗口已重建）：放弃销毁，避免误杀新窗口。
        if STAGE_HIDE_GEN.load(Ordering::SeqCst) != generation {
            return;
        }
        if let Some(window) = teardown.get_webview_window(PLAYER_WINDOW_LABEL) {
            let _ = window.destroy();
        }
        crate::player_host::reset_mode();
    });
}

/// 弹窗交接失败：撤掉这次新建的 stage 会话与窗口，主窗保持原样。
fn abort_stage_open(app: &AppHandle, hub: &PlayerHub, message: &str) {
    hub.set_target_label("main");
    if hub.created_target().as_deref() == Some(PLAYER_WINDOW_LABEL) {
        if let Some(player) = hub.take_player() {
            release_player_async(player);
        }
    }
    if let Some(player) = hub.take_parked(PLAYER_WINDOW_LABEL) {
        release_player_async(player);
    }
    // window 仍保持可见，等页面 ack 完再隐藏 + destroy，避免 WebView2 在隐藏后不再处理事件。
    destroy_stage_window_async(app);
    let _ = app.emit(
        "player-window-handoff-failed",
        serde_json::json!({ "message": message }),
    );
}

/// 「保留 5 分钟」：隐藏后启动一次性计时器；期间重新弹出会通过代际号取消本次释放。
fn schedule_stage_release(app: &AppHandle, policy: &str) {
    if policy != "keep5m" {
        return;
    }
    let generation = STAGE_HIDE_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let handle = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(5 * 60));
        if STAGE_HIDE_GEN.load(Ordering::SeqCst) != generation {
            return;
        }
        let callback_handle = handle.clone();
        let _ = handle.run_on_main_thread(move || {
            if STAGE_HIDE_GEN.load(Ordering::SeqCst) != generation {
                return;
            }
            release_stage_after_idle(&callback_handle);
        });
    });
}

/// 空闲到期：释放挂起的 stage 会话与窗口（回到单会话基线）。
fn release_stage_after_idle(app: &AppHandle) {
    let hub = app.state::<PlayerHub>();
    if let Some(player) = hub.take_parked(PLAYER_WINDOW_LABEL) {
        release_player_async(player);
    }
    // 先让页面卸载并 ack，再隐藏 + 拆窗口（与「立即释放」同一条路径）。
    destroy_stage_window_async(app);
    let _ = app.emit(
        "player-window-released",
        serde_json::json!({ "reason": "idle" }),
    );
}

/// 关闭当前播放：停止、状态回到 idle（保留 mpv 实例，便于下次快速起播）。
#[tauri::command]
pub async fn player_close(app: AppHandle, window: tauri::WebviewWindow) -> Result<(), String> {
    let label = window.label();
    if is_plugin_window_label(label) {
        let hub = app.state::<PlayerHub>();
        if let Some(session) = hub.plugin_player(label) {
            let _ = session.player.stop();
            if let Some(id) = session
                .hls_session
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take()
            {
                finalize_hls_session(&app, id);
            }
            let snapshot = session.player.snapshot();
            publish_plugin_window_state(&app, &session, snapshot);
        }
        return Ok(());
    }
    // 先把当前音量写回 player.json：下次启动仍是用户上次调节的值（支持 0 / 100）。
    remember_volume(&app);
    let hub = app.state::<PlayerHub>();
    // 与交接命令串行：离开页面时不能和「收回内嵌」的预滚同时改会话。
    let _guard = hub.handoff_lock.lock().await;

    if hub.created_target().as_deref() == Some(PLAYER_WINDOW_LABEL) {
        // 详情页离开：不需要再做反向预滚，直接按保留策略收尾 stage，
        // 再停掉挂起的内嵌实例（页面已经不在，继续解码只会占内存）。
        let position = hub.snapshot().position_sec;
        hub.set_target_label("main");
        let retiring = hub.take_player();
        finish_stage_hide(&app, &hub, retiring, position, true, true, false);
        if let Some(player) = hub.take_parked("main") {
            release_player_async(player);
        }
        return Ok(());
    }

    if let Some(player) = hub.player() {
        let _ = player.stop();
    }
    // 关闭 HLS 代理会话：若本集被标记为「自动保存」，先后台导出再清理
    if let Some(id) = hub.take_hls_session() {
        finalize_hls_session(&app, id);
    }
    // 没有会话也要清掉可能残留的自动保存目标
    let _ = hub.take_autosave();
    // 隐藏但保留的 stage 也要释放：离开详情页后不应继续占着解码器。
    if let Some(player) = hub.take_parked(PLAYER_WINDOW_LABEL) {
        release_player_async(player);
    }
    hub.apply_state(&app, PlayerSnapshot::default());
    Ok(())
}

/// 「播放时自动保存」：为本集 HLS 会话登记导出目标。
///
/// 返回 false 表示当前没有 HLS 代理会话（例如 mp4 直链或代理被降级），
/// 前端应回退到原来的「下载队列」路径。
#[tauri::command]
pub fn player_arm_autosave(
    app: AppHandle,
    info: crate::download::SavedFileInfo,
) -> Result<bool, String> {
    let hub = app.state::<PlayerHub>();
    if hub.hls_session_id().is_none() {
        return Ok(false);
    }
    hub.arm_autosave(info);
    Ok(true)
}

/// 收尾一个 HLS 会话：有自动保存目标就后台导出 + 登记下载记录，然后删缓存目录。
///
/// 导出可能还要补下未看的分片，不能阻塞 UI（player_close / 换集都是即时返回）。
fn finalize_hls_session(app: &AppHandle, id: String) {
    let target = app.state::<PlayerHub>().take_autosave();
    let Some(proxy) = app
        .try_state::<std::sync::Arc<crate::hls_proxy::HlsProxy>>()
        .map(|state| state.inner().clone())
    else {
        return;
    };
    let Some(info) = target else {
        // 手动保存 / 播放结束自动保存已成功落盘：关闭会话时连播放缓存一起删，
        // 避免成品与缓存各占一份磁盘；否则保留缓存供下次播放/重启复用。
        // 导出可能还在进行（手动保存或播放结束自动保存）：等它结束再决定清理/保留，
        // 否则删缓存会打断导出（close_session 会销毁 reqwest::blocking 客户端，
        // 从 async 上下文直接调用会 panic，统一丢给阻塞线程池）。
        let app = app.clone();
        let proxy = std::sync::Arc::clone(&proxy);
        tauri::async_runtime::spawn_blocking(move || {
            wait_save_idle();
            let was_saved = app.state::<PlayerHub>().take_hls_session_saved(&id);
            if was_saved {
                proxy.close_session_and_clean_cache(&id)
            } else {
                proxy.close_session(&id)
            }
        });
        return;
    };
    export_hls_autosave(app, id, info, true);
}

/// 后台执行一集 HLS 自动保存。
///
/// - `close_after = true`：会话关闭/切集触发，导出后按结果关闭会话（无成品时保留缓存）；
/// - `close_after = false`：本集自然播放结束触发，导出后**保留会话**（不影响重播），
///   成功后标记 saved，等真正关闭时再清理缓存。
///
/// 去重规则：
/// - 已有可用成品 → 不再导出；播放中先保留缓存，关闭时再清；
/// - 已有排队/下载中/暂停的下载任务 → 不再导出，且**不清理缓存**，留给缓存优先下载复用。
fn export_hls_autosave(
    app: &AppHandle,
    id: String,
    info: crate::download::SavedFileInfo,
    close_after: bool,
) {
    let Some(proxy) = app
        .try_state::<std::sync::Arc<crate::hls_proxy::HlsProxy>>()
        .map(|state| state.inner().clone())
    else {
        return;
    };
    let store = app
        .try_state::<crate::download::DownloadStore>()
        .map(|state| state.inner().clone());
    let label = save_label(&info.name, Some(&info.ep_title));
    // 同步去重：能明确判断时不必再起导出线程。
    if let Some(store) = &store {
        if store.has_completed_file_for(&info) {
            crate::logs::push(
                "info",
                format!("自动保存跳过：{label} 已有可用成品（避免重复导出）"),
            );
            if close_after {
                proxy.close_session_and_clean_cache(&id);
            } else {
                // 播放中不删缓存；标记 saved，关闭会话时再清理。
                app.state::<PlayerHub>().mark_hls_session_saved(&id);
            }
            return;
        }
        if store.has_active_task_for(&info) {
            crate::logs::push(
                "info",
                format!(
                    "自动保存跳过：{label} 已有下载任务；保留播放缓存供下载复用，避免缓存被提前清掉"
                ),
            );
            // 关键：不能在这里删缓存——排队的下载任务可能还没开始复用缓存。
            if close_after {
                proxy.close_session(&id);
            }
            return;
        }
    }

    AUTOSAVE_ACTIVE.fetch_add(1, Ordering::SeqCst);
    let app = app.clone();
    let proxy_thread = std::sync::Arc::clone(&proxy);
    let id_thread = id.clone();
    let spawned = std::thread::Builder::new()
        .name("vbox-hls-autosave".into())
        .spawn(move || {
            let _autosave_guard = AutosaveGuard;
            let media_dir = store
                .as_ref()
                .map(|store| store.media_dir())
                .unwrap_or_else(|| std::env::temp_dir().join("VBox"));
            let dir = crate::download::episode_dir_for_info(&media_dir, &info);
            let stem = crate::download::episode_stem_for_info(&media_dir, &info);
            // 与手动「保存本集」串行化：手动保存可能正在进行（或刚完成）。
            // 拿到导出锁后再查一次成品，避免同一集导出第二份 / 争抢同名文件。
            let _export_guard = proxy_thread.export_guard();
            if let Some(store) = &store {
                if store.has_completed_file_for(&info) {
                    crate::logs::push(
                        "info",
                        format!("自动保存跳过：{label} 已有可用成品（避免重复导出）"),
                    );
                    if close_after {
                        proxy_thread.close_session_and_clean_cache(&id_thread);
                    } else {
                        app.state::<PlayerHub>().mark_hls_session_saved(&id_thread);
                    }
                    return;
                }
                if store.has_active_task_for(&info) {
                    crate::logs::push(
                        "info",
                        format!("自动保存跳过：{label} 已有下载任务，保留缓存供复用"),
                    );
                    if close_after {
                        proxy_thread.close_session(&id_thread);
                    }
                    return;
                }
            }
            crate::logs::push("info", format!("开始自动保存: {label}"));
            match proxy_thread.export_with_locked(&id_thread, &dir, &stem, None) {
                Ok(path) => {
                    crate::logs::push("info", format!("自动保存完成: {}", path.display()));
                    if let Some(store) = &store {
                        match store.add_completed_local_file(&info, &path) {
                            Ok(task) => crate::logs::push(
                                "info",
                                format!("自动保存已登记下载记录 {}", task.id),
                            ),
                            Err(err) => crate::logs::push(
                                "warn",
                                format!("自动保存已导出但登记下载记录失败: {err}"),
                            ),
                        }
                    }
                    if close_after {
                        // 成品已落盘：清理该集播放缓存，避免同一集同时留「成品 + 缓存」两份
                        proxy_thread.close_session_and_clean_cache(&id_thread);
                    } else {
                        // 本集还在播放（或停在片尾可重播）：先保留会话与缓存，
                        // 标记 saved，真正关闭时统一清理。
                        app.state::<PlayerHub>().mark_hls_session_saved(&id_thread);
                    }
                }
                Err(err) => {
                    crate::logs::push("error", format!("自动保存失败: {err}"));
                    // 导出失败保留缓存，方便重试/继续观看
                    if close_after {
                        proxy_thread.close_session(&id_thread);
                    }
                }
            }
        });
    if spawned.is_err() {
        AUTOSAVE_ACTIVE.fetch_sub(1, Ordering::SeqCst);
        crate::logs::push("error", "启动自动保存线程失败");
        if close_after {
            proxy.close_session(&id);
        }
    }
}

/// 把当前播放内容保存到下载目录（能播就能存）。
///
/// - HLS 代理会话：复用已缓存分片，未看部分按序补下，支持 AES-128 / SAMPLE-AES / 分离音轨 / BYTERANGE；
/// - 非 HLS（mp4 直链 / DASH / 无 `.m3u8` 后缀的流）：用 ffmpeg 直接读播放地址重封装；
/// - 保存成功后登记为一条 `completed` 下载记录（下载页可见、可播放/删除）。
///
/// 命令这一层只负责「开始 / 结束 / 失败」三条运行日志，实际逻辑在 `save_current_inner`。
#[tauri::command]
pub async fn player_save_current(
    app: AppHandle,
    info: crate::download::SavedFileInfo,
) -> Result<String, String> {
    // 同一时刻只允许一个手动保存：并发导出同一集会争抢同名文件（曾出现「保存完成」后
    // 另一个导出 rename 报 os error 2）。前端按钮虽有三态，但页面重载 / HMR 后状态会丢。
    if SAVE_ACTIVE
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err("已有保存任务进行中，请等待完成或先暂停".to_string());
    }
    let label = save_label(&info.name, Some(&info.ep_title));
    crate::logs::push("info", format!("开始保存本集: {label}"));
    let result = save_current_inner(app, info).await;
    match &result {
        Ok(path) => crate::logs::push("info", format!("保存本集完成: {path}")),
        Err(err) => crate::logs::push("error", format!("保存本集失败: {label} - {err}")),
    }
    result
}

/// 剧集标签：「剧名 第N集」；任意一侧为空时退化，避免出现多余空格。
fn save_label(name: &str, episode: Option<&str>) -> String {
    let series = name.trim();
    let ep = episode.unwrap_or_default().trim();
    if series.is_empty() {
        ep.to_string()
    } else if ep.is_empty() {
        series.to_string()
    } else {
        format!("{series} {ep}")
    }
}

/// 「保存本集」进度上报线程：把 HLS 导出的分片进度写进下载记录并推送到下载页。
/// Drop 时停止线程（成功 / 失败 / 提前 return 都会触发）。
pub(crate) struct ExportProgressMonitor {
    stop: std::sync::Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl ExportProgressMonitor {
    pub(crate) fn start(
        store: crate::download::DownloadStore,
        task_id: String,
        control: crate::hls_proxy::ExportControl,
    ) -> Self {
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let monitor_stop = std::sync::Arc::clone(&stop);
        let handle = std::thread::Builder::new()
            .name("vbox-save-progress".to_string())
            .spawn(move || {
                let mut last_bytes = 0u64;
                let mut last_at = std::time::Instant::now();
                loop {
                    if monitor_stop.load(Ordering::SeqCst) {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(600));
                    if monitor_stop.load(Ordering::SeqCst) {
                        break;
                    }
                    let (done, total, bytes) = control.progress();
                    let progress = if total > 0 {
                        (done as f64 / total as f64) * 100.0
                    } else {
                        0.0
                    };
                    let dt = last_at.elapsed().as_secs_f64().max(0.001);
                    let speed = bytes.saturating_sub(last_bytes) as f64 / dt;
                    last_bytes = bytes;
                    last_at = std::time::Instant::now();
                    let status = if control.is_paused() {
                        "paused"
                    } else {
                        "downloading"
                    };
                    let _ =
                        store.update_local_export(&task_id, status, bytes as i64, progress, speed);
                }
            })
            .ok();
        Self { stop, handle }
    }
}

impl Drop for ExportProgressMonitor {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// 非 HLS（或没有代理会话）兜底：交给 ffmpeg 把播放地址重封装成 ts/mp4。
/// 与 HLS 导出共用同一个「保存任务」记录（进度按未知处理，完成/失败由调用方落库）。
async fn remux_current_url(
    dir: std::path::PathBuf,
    stem: String,
    url: String,
    control: crate::hls_proxy::ExportControl,
) -> Result<std::path::PathBuf, String> {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err("当前播放没有可保存的网络地址".to_string());
    }
    let ext = if url
        .split('?')
        .next()
        .unwrap_or(&url)
        .to_ascii_lowercase()
        .ends_with(".mp4")
    {
        "mp4"
    } else {
        "ts"
    };
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建保存目录失败: {e}"))?;
    let safe_stem = crate::hls_proxy::sanitize_file_name(&stem);
    let dest = crate::hls_proxy::unique_output_path(&dir, &safe_stem, ext);
    let part = crate::hls_proxy::unique_part_path(&dest);
    let part_clone = part.clone();
    let input = url.clone();
    tauri::async_runtime::spawn_blocking(move || {
        crate::hls_util::run_ffmpeg_remux(&input, &part_clone, std::time::Duration::from_secs(1800))
    })
    .await
    .map_err(|err| format!("保存任务失败: {err}"))??;
    // ffmpeg 无法中途暂停：处于暂停态时先挂起再落盘
    let pause_control = control.clone();
    tauri::async_runtime::spawn_blocking(move || {
        while pause_control.is_paused() {
            std::thread::sleep(std::time::Duration::from_millis(120));
        }
    })
    .await
    .map_err(|err| format!("保存任务失败: {err}"))?;
    crate::hls_proxy::commit_output(&part, &dest)
}

async fn save_current_inner(
    app: AppHandle,
    info: crate::download::SavedFileInfo,
) -> Result<String, String> {
    let hub = app.state::<PlayerHub>();
    let session_id = hub.hls_session_id();
    // 会话 id 副本：保存成功后标记；会话关闭时据此清理播放缓存（成品与缓存不重复占盘）
    let saved_session_id = session_id.clone();
    let current_url = hub.snapshot().url;

    // 下载页可见性：保存开始就先登记一条 downloading 记录，导出过程中更新进度，
    // 完成 / 失败再落到对应状态。旧实现只在导出结束后才登记，导出期间下载页
    // 什么都没有，用户会误以为「点了保存没反应」（整集补下可能要几分钟）。
    let store = app
        .try_state::<crate::download::DownloadStore>()
        .map(|state| state.inner().clone());
    let media_dir = store
        .as_ref()
        .map(|store| store.media_dir())
        .unwrap_or_else(|| std::env::temp_dir().join("VBox"));
    let dir = crate::download::episode_dir_for_info(&media_dir, &info);
    let stem = crate::download::episode_stem_for_info(&media_dir, &info);

    let export_task_id = match &store {
        Some(store) => match store.begin_local_export(&info) {
            Ok(task) => Some(task.id),
            Err(err) => {
                crate::logs::push(
                    "warn",
                    format!("登记保存任务失败（继续保存，完成后仍会登记）: {err}"),
                );
                None
            }
        },
        None => None,
    };

    // 保存任务开始：清掉上次暂停状态（SAVE_ACTIVE 已由 player_save_current 置位，
    // 这里由 SaveGuard 在结束时复位，含各种提前 return）。
    let control = save_control().clone();
    control.resume();
    let _save_guard = SaveGuard;

    // 进度上报线程：提前 return 时由 Drop 停止
    let _progress_monitor = match (&store, &export_task_id) {
        (Some(store), Some(task_id)) => Some(ExportProgressMonitor::start(
            store.clone(),
            task_id.clone(),
            control.clone(),
        )),
        _ => None,
    };

    let export_result: Result<std::path::PathBuf, String> = match session_id {
        Some(id) => {
            let Some(proxy) = app
                .try_state::<std::sync::Arc<crate::hls_proxy::HlsProxy>>()
                .map(|state| state.inner().clone())
            else {
                return Err("HLS 代理未启用".to_string());
            };
            let task_control = control.clone();
            tauri::async_runtime::spawn_blocking(move || {
                proxy.export_with(&id, &dir, &stem, Some(&task_control))
            })
            .await
            .map_err(|err| format!("保存任务失败: {err}"))
            .and_then(|result| result)
        }
        None => remux_current_url(dir, stem, current_url.trim().to_string(), control.clone()).await,
    };

    let path = match export_result {
        Ok(path) => path,
        Err(err) => {
            // 导出失败：把下载页那条「保存中」记录改成 failed（不再静默消失）
            if let (Some(store), Some(task_id)) = (&store, &export_task_id) {
                let _ = store.fail_local_export(task_id, &err);
            }
            return Err(err);
        }
    };

    // 完成登记：优先把开始时的「保存中」记录改成 completed；
    // 下载库不可用 / 登记失败时退回原路径（直接登记一条 completed 记录）。
    match (&store, &export_task_id) {
        (Some(store), Some(task_id)) => match store.complete_local_export(task_id, &path) {
            Ok(_) => crate::logs::push(
                "info",
                format!("保存本集已登记下载记录 {task_id} -> {}", path.display()),
            ),
            Err(err) => crate::logs::push(
                "warn",
                format!("保存本集已导出但更新下载记录失败（文件仍在）: {err}"),
            ),
        },
        _ => {
            if let Some(store) = &store {
                match store.add_completed_local_file(&info, &path) {
                    Ok(task) => crate::logs::push(
                        "info",
                        format!("保存本集已登记下载记录 {} -> {}", task.id, path.display()),
                    ),
                    Err(err) => crate::logs::push(
                        "warn",
                        format!("保存本集已导出但登记下载记录失败（文件仍在）: {err}"),
                    ),
                }
            }
        }
    }
    // 手动保存已落盘：标记会话，等播放器关闭时连同播放缓存一起清理
    // （播放中立刻删缓存会让回拖重新拉流，所以延后到会话关闭）。
    if let Some(id) = saved_session_id.as_deref() {
        hub.mark_hls_session_saved(id);
    }
    // 清掉自动保存目标，避免关闭时再导出一份
    let _ = hub.take_autosave();

    Ok(path.to_string_lossy().to_string())
}

/// 暂停当前「保存本集」任务（返回 true 表示状态已变为暂停）。
#[tauri::command]
pub fn player_save_pause() -> bool {
    if !SAVE_ACTIVE.load(Ordering::SeqCst) {
        return false;
    }
    if save_control().is_paused() {
        return false;
    }
    save_control().pause();
    crate::logs::push("info", "保存本集已暂停（已下的分片保留，可点「继续」恢复）");
    true
}

/// 继续当前「保存本集」任务（返回 true 表示状态已恢复为进行中）。
#[tauri::command]
pub fn player_save_resume() -> bool {
    if !SAVE_ACTIVE.load(Ordering::SeqCst) {
        return false;
    }
    if !save_control().is_paused() {
        return false;
    }
    save_control().resume();
    crate::logs::push("info", "保存本集继续");
    true
}

/// 在后台阻塞线程池执行 libmpv 操作。
///
/// macOS 上 libmpv 的 macvk 窗口在应用激活/失活（Cmd+Tab）时会向主线程派发操作；
/// 主线程如果正同步阻塞在 libmpv 调用里（同步 Tauri 命令），两边会互相等待卡死。
/// 所有碰 libmpv 的命令都必须 async + 本函数，绝不占用主线程。
async fn spawn_player_task<T, F>(task: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(task)
        .await
        .map_err(|err| format!("播放器任务执行失败: {err}"))
}

// 以发起命令的窗口为准，独立插件窗口只更新自己的播放会话。
async fn run_window_player_action<F>(app: AppHandle, label: String, action: F) -> Result<(), String>
where
    F: FnOnce(&Player) -> Result<(), vbox_player::PlayerError> + Send + 'static,
{
    spawn_player_task(move || {
        if is_plugin_window_label(&label) {
            with_plugin_window_player(&app, &label, action)
        } else {
            with_player(&app, action)
        }
    })
    .await?
}

#[tauri::command]
pub async fn player_play(app: AppHandle, window: tauri::WebviewWindow) -> Result<(), String> {
    run_window_player_action(app, window.label().to_owned(), move |player| player.play()).await
}

#[tauri::command]
pub async fn player_pause(app: AppHandle, window: tauri::WebviewWindow) -> Result<(), String> {
    run_window_player_action(app, window.label().to_owned(), move |player| player.pause()).await
}

/// 切换播放/暂停，返回切换后是否暂停。
#[tauri::command]
pub async fn player_toggle_pause(
    app: AppHandle,
    window: tauri::WebviewWindow,
) -> Result<bool, String> {
    spawn_player_task(move || {
        let label = window.label();
        if is_plugin_window_label(label) {
            let session = require_plugin_window_player(&app, label)?;
            let paused = session.player.toggle_pause().map_err(|e| e.to_string())?;
            let snapshot = session.player.snapshot();
            publish_plugin_window_state(&app, &session, snapshot);
            return Ok(paused);
        }
        let player = require_player(&app)?;
        let paused = player.toggle_pause().map_err(|e| e.to_string())?;
        let snapshot = player.snapshot();
        app.state::<PlayerHub>().apply_state(&app, snapshot);
        Ok(paused)
    })
    .await?
}

#[tauri::command]
pub async fn player_seek(
    app: AppHandle,
    window: tauri::WebviewWindow,
    sec: f64,
) -> Result<(), String> {
    run_window_player_action(app, window.label().to_owned(), move |player| {
        player.seek(sec)
    })
    .await
}

#[tauri::command]
pub async fn player_seek_relative(
    app: AppHandle,
    window: tauri::WebviewWindow,
    delta: f64,
) -> Result<(), String> {
    run_window_player_action(app, window.label().to_owned(), move |player| {
        player.seek_relative(delta)
    })
    .await
}

#[tauri::command]
pub async fn player_set_volume(
    app: AppHandle,
    window: tauri::WebviewWindow,
    volume: f64,
) -> Result<(), String> {
    run_window_player_action(app, window.label().to_owned(), move |player| {
        player.set_volume(volume)
    })
    .await
}

/// 把当前音量写回 `player.json`（关闭播放 / 退出应用时调用）。
///
/// 只读内存里的最新快照，不调 libmpv：`RunEvent::Exit` 在主线程执行，
/// 退出时再从 libmpv 读属性同样可能把主线程卡死。
/// 设置页已不再提供「默认音量」：音量由用户在播放时调节，这里记住最后一次的值，
/// 下次创建播放器时作为初始音量恢复（音量 0 / 100 也会被记住）。
pub fn remember_volume(app: &AppHandle) {
    let hub = app.state::<PlayerHub>();
    if !hub.has_player() {
        return;
    }
    let volume = hub.snapshot().volume;
    if !volume.is_finite() {
        return;
    }
    let Some(store) = app.try_state::<crate::player_prefs::PlayerPrefsStore>() else {
        return;
    };
    let current = store.load();
    if (current.volume - volume).abs() < 0.05 {
        return;
    }
    let mut next = current;
    next.volume = volume;
    if let Err(err) = store.save(&next) {
        eprintln!("[vbox] 保存上次音量失败: {err}");
    }
}

#[tauri::command]
pub async fn player_set_mute(
    app: AppHandle,
    window: tauri::WebviewWindow,
    muted: bool,
) -> Result<(), String> {
    run_window_player_action(app, window.label().to_owned(), move |player| {
        player.set_mute(muted)
    })
    .await
}

#[tauri::command]
pub async fn player_set_rate(
    app: AppHandle,
    window: tauri::WebviewWindow,
    rate: f64,
) -> Result<(), String> {
    if !rate.is_finite() {
        return Err("倍速不是有效数字".to_string());
    }
    let value = rate.clamp(0.25, 4.0);
    let label = window.label();
    run_window_player_action(app.clone(), label.to_owned(), move |player| {
        player.set_rate(value)?;
        player.refresh();
        Ok(())
    })
    .await?;
    if is_plugin_window_label(label) {
        return Ok(());
    }
    if let Some(store) = app.try_state::<crate::player_prefs::PlayerPrefsStore>() {
        let mut prefs = store.load();
        if (prefs.rate - value).abs() > 0.001 {
            prefs.rate = value;
            if let Err(err) = store.save(&prefs) {
                crate::logs::push("warn", format!("保存播放倍速失败：{err}"));
            }
        }
    }
    Ok(())
}

/// 播放器页面「画质」开关：驱动默认超分插件 Anime4K（启用 + 预设），并把选择写回
/// `player.json`（兼容旧版/其它读取方）。
///
/// - 模式：`off` / `lite` / `standard` / `strong`（非法值按 off 处理）；
/// - 播放器还没创建时也会更新插件状态，下一次 `player_open` 会按插件状态应用；
/// - 返回实际生效的模式（便于前端把 UI 回正）。
#[tauri::command]
pub async fn player_set_enhance(app: AppHandle, mode: String) -> Result<String, String> {
    let normalized = crate::player_prefs::normalize_enhance(&mode);
    if let Some(store) = app.try_state::<crate::player_prefs::PlayerPrefsStore>() {
        let mut prefs = store.load();
        prefs.enhance = normalized.clone();
        if let Err(err) = store.save(&prefs) {
            crate::logs::push("warn", format!("保存画质增强设置失败：{err}"));
        }
    }
    let app_task = app.clone();
    let mode_task = normalized.clone();
    spawn_player_task(move || crate::plugins::set_bundled_enhance(&app_task, &mode_task)).await??;
    Ok(normalized)
}

/// 切换音轨（id 为 mpv track id 字符串；"no" / 空串表示关闭）。
///
/// 设置后立即重建一次快照并广播 `player-state`，让 UI 马上高亮新选中轨道，
/// 不用等事件线程的下一拍。
#[tauri::command]
pub async fn player_set_audio_track(
    app: AppHandle,
    window: tauri::WebviewWindow,
    id: String,
) -> Result<(), String> {
    spawn_player_task(move || {
        let label = window.label();
        if is_plugin_window_label(label) {
            return with_plugin_window_player(&app, label, |player| {
                player.set_audio_track(&id)?;
                player.refresh();
                Ok(())
            });
        }
        let player = require_player(&app)?;
        player.set_audio_track(&id).map_err(|e| e.to_string())?;
        player.refresh();
        Ok(())
    })
    .await?
}

/// 切换字幕轨（id 为 mpv track id 字符串；"no" / 空串表示关闭）。
#[tauri::command]
pub async fn player_set_subtitle_track(
    app: AppHandle,
    window: tauri::WebviewWindow,
    id: String,
) -> Result<(), String> {
    spawn_player_task(move || {
        let label = window.label();
        if is_plugin_window_label(label) {
            return with_plugin_window_player(&app, label, |player| {
                player.set_subtitle_track(&id)?;
                player.refresh();
                Ok(())
            });
        }
        let player = require_player(&app)?;
        player.set_subtitle_track(&id).map_err(|e| e.to_string())?;
        player.refresh();
        Ok(())
    })
    .await?
}

/// 加载外挂字幕（本地文件路径）；成功后自动选中新字幕轨并广播状态。
#[tauri::command]
pub async fn player_add_subtitle(
    app: AppHandle,
    window: tauri::WebviewWindow,
    path: String,
) -> Result<(), String> {
    spawn_player_task(move || {
        let label = window.label();
        if is_plugin_window_label(label) {
            let session = require_plugin_window_player(&app, label)?;
            session
                .player
                .add_subtitle(&path)
                .map_err(|e| e.to_string())?;
            let snapshot = session.player.snapshot();
            publish_plugin_window_state(&app, &session, snapshot);
            return Ok(());
        }
        let player = require_player(&app)?;
        player.add_subtitle(&path).map_err(|e| e.to_string())?;
        // `add_subtitle` 内部已 refresh（会回调一次），这里再同步一次缓存，保证
        // `player_state` 命令和事件与 UI 看到的一致。
        app.state::<PlayerHub>()
            .apply_state(&app, player.snapshot());
        Ok(())
    })
    .await?
}

/// 原生「选择字幕文件」对话框（后台线程执行，避免阻塞主线程；取消返回 null）。
#[tauri::command]
pub async fn player_pick_subtitle() -> Option<String> {
    tauri::async_runtime::spawn_blocking(|| {
        rfd::FileDialog::new()
            .set_title("选择字幕文件")
            .add_filter(
                "字幕文件",
                &[
                    "srt", "ass", "ssa", "vtt", "sub", "sup", "smi", "lrc", "ttml", "dfxp",
                ],
            )
            .pick_file()
    })
    .await
    .ok()
    .flatten()
    .map(|path| path.to_string_lossy().to_string())
}

static PREFETCH_INFLIGHT: std::sync::OnceLock<
    std::sync::Mutex<std::collections::HashSet<String>>,
> = std::sync::OnceLock::new();
/// 全局串行化预加载下载：最多一路后台预热在跑，避免多集并发抢带宽拖慢当前集打开。
static PREFETCH_GATE: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();

/// 预加载一集 CENC 加密媒体：后台下载并解密到共享缓存。
/// 下次真实播放同一地址 + 解密密钥时直接命中缓存，不再重新下载。
#[tauri::command]
pub async fn player_prefetch_media(
    app: AppHandle,
    url: String,
    headers: Option<std::collections::HashMap<String, String>>,
    decrypt_key: Option<String>,
) -> Result<bool, String> {
    let url = url.trim().to_string();
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return Err("需要有效的 http(s) 视频 URL".to_string());
    }
    let Some(raw_key) = decrypt_key
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        return Ok(false);
    };
    if crate::hls_proxy::is_hls_url(&url) {
        return Ok(false);
    }
    let key = format!("{}\n{}", url, raw_key);
    let inflight = PREFETCH_INFLIGHT.get_or_init(|| std::sync::Mutex::new(std::collections::HashSet::new()));
    {
        let mut set = inflight.lock().unwrap_or_else(|e| e.into_inner());
        if !set.insert(key.clone()) {
            return Ok(false);
        }
    }
    let headers_vec: Vec<(String, String)> = headers
        .unwrap_or_default()
        .into_iter()
        .collect();
    let app_task = app.clone();
    let url_task = url.clone();
    let key_task = raw_key.to_string();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let gate = PREFETCH_GATE.get_or_init(|| std::sync::Mutex::new(()));
        let _gate = gate.lock().unwrap_or_else(|e| e.into_inner());
        prepare_cenc_media(&app_task, &url_task, &headers_vec, &key_task)
    })
    .await;
    if let Some(lock) = PREFETCH_INFLIGHT.get() {
        if let Ok(mut set) = lock.lock() {
            set.remove(&key);
        }
    }
    match result {
        Ok(Ok(path)) => {
            crate::logs::push("info", format!("预加载媒体已就绪: {}", path.display()));
            Ok(true)
        }
        Ok(Err(err)) => {
            crate::logs::push("warn", format!("预加载媒体失败: {err}"));
            Err(err)
        }
        Err(err) => {
            let message = format!("预加载媒体任务失败: {err}");
            crate::logs::push("warn", message.clone());
            Err(message)
        }
    }
}

/// 把发起播放命令的调用窗口绑定为当前 Inline 渲染目标。
/// 主窗口 → `main`；插件独立窗口 → 该插件的 `plugin-window-*`；播放器窗口不参与。
#[tauri::command]
pub fn player_bind_window(app: AppHandle, window: tauri::WebviewWindow) {
    let label = window.label().to_string();
    // 插件独立窗口各自拥有独立的 libmpv 会话，不参与主窗口/播放器窗口的 Inline 绑定。
    if is_plugin_window_label(&label) {
        return;
    }
    let hub = app.state::<PlayerHub>();
    hub.bind_inline_window(&label);
}

/// 插件独立窗口销毁时释放绑定到该窗口的播放器 / 挂起实例并重置目标。
pub(crate) fn release_window_player(app: &AppHandle, label: &str) {
    if is_plugin_window_label(label) {
        release_plugin_window_player(app, label);
        return;
    }
    if label == "main" || label == PLAYER_WINDOW_LABEL {
        return;
    }
    let hub = app.state::<PlayerHub>();
    let mut was_active = false;
    if hub.created_target().as_deref() == Some(label) {
        if let Some(player) = hub.take_player() {
            release_player_async(player);
        }
        was_active = true;
    }
    if let Some(player) = hub.take_parked(label) {
        release_player_async(player);
    }
    if hub.inline_label() == label {
        hub.set_inline_label("main");
    }
    if hub.target_label() == label {
        hub.set_target_label("main");
    }
    if was_active {
        if let Some(id) = hub.take_hls_session() {
            finalize_hls_session(app, id);
        }
        let _ = hub.take_autosave();
        hub.apply_state(app, PlayerSnapshot::default());
    }
}

/// 上报播放器窗格位置（物理像素，相对窗口客户区）；同时把视频区域限制到该 rect。
#[tauri::command]
pub fn player_set_rect(
    app: AppHandle,
    window: tauri::WebviewWindow,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
) -> Result<(), String> {
    let label = window.label();
    let rect = (x, y, width.max(1), height.max(1));
    let window_size = window
        .inner_size()
        .ok()
        .map(|size| (size.width.max(1), size.height.max(1)));
    let hub = app.state::<PlayerHub>();
    if is_plugin_window_label(label) {
        if let Some(session) = hub.plugin_player(label) {
            *session.rect.lock().unwrap_or_else(|e| e.into_inner()) = rect;
            if let Some(size) = window_size {
                *session.window_size.lock().unwrap_or_else(|e| e.into_inner()) = size;
            }
            apply_plugin_window_layout(&app, &session);
        } else {
            hub.update_plugin_setup(label, |setup| {
                setup.rect = Some(rect);
                if let Some(size) = window_size {
                    setup.window_size = Some(size);
                }
            });
        }
        return Ok(());
    }
    hub.set_rect(rect);
    apply_margins(&app, &hub);
    Ok(())
}

/// 设置画面填充方式（contain / cover）；插件表面 API 使用，停止后恢复 contain。
#[tauri::command]
pub fn player_set_fit(
    app: AppHandle,
    window: tauri::WebviewWindow,
    fit: String,
) -> Result<(), String> {
    let mode = vbox_video::rect::FitMode::parse(&fit)
        .ok_or_else(|| format!("不支持的画面填充方式: {fit}"))?;
    let label = window.label();
    let hub = app.state::<PlayerHub>();
    if is_plugin_window_label(label) {
        if let Some(session) = hub.plugin_player(label) {
            *session.fit.lock().unwrap_or_else(|e| e.into_inner()) = mode;
            apply_plugin_window_layout(&app, &session);
        } else {
            hub.update_plugin_setup(label, |setup| setup.fit = Some(mode));
        }
        return Ok(());
    }
    hub.set_fit(mode);
    apply_margins(&app, &hub);
    Ok(())
}

/// 小窗按住拖动。macOS 的 `startDragging` 依赖当前鼠标事件仍是 mouseDown，
/// 从前端 pointermove 调过来时已经不是了，所以这里按光标位置重做一次。
#[tauri::command]
pub fn player_drag_window(app: AppHandle) {
    #[cfg(target_os = "macos")]
    crate::macos_video::drag_window(&app, crate::player_host::PLAYER_WINDOW_LABEL);
    #[cfg(not(target_os = "macos"))]
    if let Some(window) = app.get_webview_window(crate::player_host::PLAYER_WINDOW_LABEL) {
        let _ = window.start_dragging();
    }
}

/// 控制条弹层打开时补上 macOS HDR 挖洞，避免菜单被蒙版裁掉。
#[tauri::command]
pub fn player_set_chrome_overlay(app: AppHandle, open: bool) {
    #[cfg(target_os = "macos")]
    crate::macos_video::set_chrome_overlay(&app, open);
    #[cfg(not(target_os = "macos"))]
    let _ = (app, open);
}

/// 手动显隐（滚出视口/离开页面时前端置 false；是否绘制由前端洞决定）。
#[tauri::command]
pub fn player_set_visible(
    app: AppHandle,
    window: tauri::WebviewWindow,
    visible: bool,
) -> Result<(), String> {
    let label = window.label();
    if is_plugin_window_label(label) {
        if let Some(session) = app.state::<PlayerHub>().plugin_player(label) {
            session.visible.store(visible, Ordering::SeqCst);
        }
        return Ok(());
    }
    let hub = app.state::<PlayerHub>();
    hub.visible_allowed
        .store(visible, std::sync::atomic::Ordering::SeqCst);
    #[cfg(target_os = "macos")]
    crate::macos_video::set_main_visible(&app, visible);
    Ok(())
}

/// 当前状态快照。
#[tauri::command]
pub fn player_state(app: AppHandle, window: tauri::WebviewWindow) -> PlayerSnapshot {
    let label = window.label();
    if is_plugin_window_label(label) {
        return app
            .state::<PlayerHub>()
            .plugin_player(label)
            .map(|session| plugin_window_snapshot(&session))
            .unwrap_or_default();
    }
    app.state::<PlayerHub>().snapshot()
}

/// 截取当前视频帧并返回 data URL。用于插件内嵌播放滚动期间用静态帧覆盖视频区。
#[tauri::command]
pub async fn player_capture_frame(
    app: AppHandle,
    window: tauri::WebviewWindow,
) -> Result<serde_json::Value, String> {
    static FRAME_SEQ: AtomicU64 = AtomicU64::new(0);
    let label = window.label();
    let player = if is_plugin_window_label(label) {
        require_plugin_window_player(&app, label)?.player.clone()
    } else {
        require_player(&app)?
    };
    let snapshot = player.snapshot();
    if snapshot.url.is_empty()
        || matches!(snapshot.status.as_str(), "idle" | "opening" | "error")
    {
        return Err("当前没有可截取的视频画面".to_string());
    }
    let path = std::env::temp_dir().join(format!(
        "vbox-frame-{}-{}.jpg",
        std::process::id(),
        FRAME_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let path_text = path.to_string_lossy().into_owned();
    let _ = std::fs::remove_file(&path);
    let path_for_task = path.clone();
    let frame = tauri::async_runtime::spawn_blocking(move || -> Result<(Vec<u8>, u32, u32), String> {
        player
            .screenshot_to_file(&path_text)
            .map_err(|e| format!("截取视频画面失败: {e}"))?;
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(2000);
        let bytes = loop {
            if let Ok(bytes) = std::fs::read(&path_for_task) {
                // JPEG 以 FF D8 开头、FF D9 结尾；只有读到完整结束标记才算写完。
                if bytes.len() >= 4
                    && bytes[0] == 0xFF
                    && bytes[1] == 0xD8
                    && bytes[bytes.len() - 2] == 0xFF
                    && bytes[bytes.len() - 1] == 0xD9
                {
                    break bytes;
                }
            }
            if std::time::Instant::now() >= deadline {
                let _ = std::fs::remove_file(&path_for_task);
                return Err("截取视频画面超时".to_string());
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        };
        let _ = std::fs::remove_file(&path_for_task);
        let (width, height) = jpeg_dimensions(&bytes).unwrap_or((0, 0));
        Ok((bytes, width, height))
    })
    .await
    .map_err(|e| format!("截取视频画面失败: {e}"))??;
    let (bytes, width, height) = frame;
    let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
    Ok(serde_json::json!({
        "dataUrl": format!("data:image/jpeg;base64,{encoded}"),
        "width": width,
        "height": height,
    }))
}

/// 从 JPEG 头里解析宽高（SOF0/1/2… 段），失败返回 None。
fn jpeg_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut i = 2usize;
    while i + 9 < bytes.len() {
        if bytes[i] != 0xFF {
            i += 1;
            continue;
        }
        let marker = bytes[i + 1];
        if marker == 0xD8 || marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            i += 2;
            continue;
        }
        if marker == 0xD9 || marker == 0xDA {
            break;
        }
        let len = u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]) as usize;
        if len < 2 || i + 2 + len > bytes.len() {
            break;
        }
        if matches!(
            marker,
            0xC0 | 0xC1 | 0xC2 | 0xC3 | 0xC5 | 0xC6 | 0xC7 | 0xC9 | 0xCA | 0xCB | 0xCD | 0xCE | 0xCF
        ) {
            let height = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as u32;
            let width = u16::from_be_bytes([bytes[i + 7], bytes[i + 8]]) as u32;
            return Some((width, height));
        }
        i += 2 + len;
    }
    None
}

/* ---------------- 内部工具 ---------------- */

fn require_player(app: &AppHandle) -> Result<Arc<Player>, String> {
    app.state::<PlayerHub>()
        .player()
        .ok_or_else(|| "播放器尚未初始化（请先选择剧集）".to_string())
}

fn with_player<F>(app: &AppHandle, action: F) -> Result<(), String>
where
    F: FnOnce(&Player) -> Result<(), vbox_player::PlayerError>,
{
    let player = require_player(app)?;
    action(&player).map_err(|e| e.to_string())?;
    let snapshot = player.snapshot();
    app.state::<PlayerHub>().apply_state(app, snapshot);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::download::SavedFileInfo;

    /// 自动保存目标：登记后可取出，取出后清空（不会在关闭时重复导出）。
    #[test]
    fn autosave_target_roundtrip() {
        let hub = PlayerHub::default();
        assert!(hub.take_autosave().is_none(), "默认不应有自动保存目标");
        hub.arm_autosave(SavedFileInfo {
            site_key: "site-a".to_string(),
            vod_id: Some("vod-1".to_string()),
            ep_index: 3,
            name: "测试剧集".to_string(),
            ep_title: "第3集".to_string(),
            ..Default::default()
        });
        let info = hub.take_autosave().expect("应能取到自动保存目标");
        assert_eq!(info.name, "测试剧集");
        assert_eq!(info.ep_title, "第3集");
        assert_eq!(info.ep_index, 3);
        assert!(hub.take_autosave().is_none(), "取出后应清空");
    }

    /// HLS 会话 id：读取不清空，take 才清空。
    #[test]
    fn hls_session_id_read_does_not_clear() {
        let hub = PlayerHub::default();
        assert!(hub.hls_session_id().is_none());
        hub.set_hls_session("abc-123".to_string());
        assert_eq!(hub.hls_session_id().as_deref(), Some("abc-123"));
        assert_eq!(hub.hls_session_id().as_deref(), Some("abc-123"));
        assert_eq!(hub.take_hls_session().as_deref(), Some("abc-123"));
        assert!(hub.hls_session_id().is_none());
    }
}
