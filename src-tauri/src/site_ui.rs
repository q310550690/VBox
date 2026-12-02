// 站点配置中心（UI 桥）：把 JVM 车道里 jar 蜘蛛的 Android 弹窗搬到桌面渲染。
//
// 背景：type=3 的 jar 蜘蛛跑在常驻 Java 宿主里（crates/vbox_jvm 的 HostProcess）。
// 蜘蛛的 AlertDialog / EditText / 列表在 Android 上靠 listener 回调拿结果；桌面宿主
// 把它记录成 UI 事件（jvm/upstream/winbox/stubs-src/android/app/UiEvents.java）。
// 本模块负责：
// 1. 按站点复用同一个宿主会话（宿主启动 9~14s，绝不能每次操作都新建）；
// 2. 把 action / __ui__ / __uiClick__ / __uiFill__ / __uiInput__ 转发给宿主；
// 3. 把事件 JSON 解析成前端友好的结构（字段缺省、viewTree 为 null 时容错）。
//
// 所有宿主调用都是阻塞的：命令一律走 tauri::async_runtime::spawn_blocking，
// 别在 async runtime 线程上等 java 子进程（会卡住整个 Tauri 事件循环）。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::de::Error as DeError;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::{Manager, State};
use vbox_core::model::{Rules, Site, TvConfig};
use vbox_core::spider::catvod::jvm::UiHost;
use vbox_jvm::{Call, HostOptions, HostProcess, Reply};

/* ---------------- 超时与轮询参数 ---------------- */

/// action 超时：网盘登录会同步拉网盘列表 / 二维码，给足。
const ACTION_TIMEOUT: Duration = Duration::from_secs(90);
/// UI 桥单次调用基础超时（`__ui__` 里宿主等弹窗的时间也包含在内）。
const UI_TIMEOUT: Duration = Duration::from_secs(30);
/// 点击节点后等「新弹窗」的上限（蜘蛛常把列表加载丢到线程池里异步 show）。
const CLICK_WAIT_MS: u64 = 800;
/// 执行 action 后等弹窗的上限（登录可能先网络请求再 show）。
const ACTION_WAIT_MS: u64 = 1500;
/// 提交后等后续弹窗的上限。
const SUBMIT_WAIT_MS: u64 = 2000;
/// 关闭宿主时给 java 进程的退出宽限。
const SHUTDOWN_GRACE: Duration = Duration::from_secs(5);

/* ---------------- UI 事件结构（与 UiEvents.jsonOf 对齐） ---------------- */

/// 一条待处理的 UI 事件：蜘蛛弹出的对话框（或 Toast 提示）。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct UiEvent {
    #[serde(default)]
    pub id: u32,
    /// 事件类型：`dialog` / `toast`
    #[serde(default, rename = "type")]
    pub kind: String,
    #[serde(default, deserialize_with = "opt_text")]
    pub title: Option<String>,
    #[serde(default, deserialize_with = "opt_text")]
    pub message: Option<String>,
    /// 第一个 EditText 的 hint
    #[serde(default, deserialize_with = "opt_text")]
    pub hint: Option<String>,
    /// 第一个 EditText 的当前文本
    #[serde(default, deserialize_with = "opt_text")]
    pub text: Option<String>,
    /// 列表项（`setItems` 的文案；元素可能为 null，统一转成空串）
    #[serde(default, deserialize_with = "text_list")]
    pub items: Vec<String>,
    #[serde(default)]
    pub checked: i32,
    #[serde(default)]
    pub multi: bool,
    #[serde(default, deserialize_with = "opt_text")]
    pub positive: Option<String>,
    #[serde(default, deserialize_with = "opt_text")]
    pub negative: Option<String>,
    #[serde(default, deserialize_with = "opt_text")]
    pub neutral: Option<String>,
    /// 创建弹窗的类（自绘 Dialog 子类时用于定位）
    #[serde(default, deserialize_with = "opt_text")]
    pub view_class: Option<String>,
    /// 整棵视图树的文本摘要（换行分隔），前端先用它展示内容
    #[serde(default, deserialize_with = "opt_text")]
    pub view_text: Option<String>,
    /// 视图树节点数
    #[serde(default)]
    pub nodes: u32,
    /// 视图树快照（节点下标用于 __uiClick__ / __uiFill__）
    #[serde(default, deserialize_with = "view_tree")]
    pub view_tree: Vec<UiNode>,
    /// 弹窗 Window 背景色（ARGB；0/None = 未设置）
    #[serde(default)]
    pub window_bg: Option<i64>,
    /// 是否已经通过 __uiInput__ 回填过
    #[serde(default)]
    pub submitted: bool,
}

/// 视图树里的一个节点。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct UiNode {
    /// 节点下标（点击 / 填值要传的 index）
    #[serde(default)]
    pub i: u32,
    /// 深度（0 = 弹窗根节点），前端据此重建嵌套结构
    #[serde(default)]
    pub depth: u32,
    /// 完整类名（android.widget.Button 等）
    #[serde(default)]
    pub cls: String,
    #[serde(default, deserialize_with = "opt_text")]
    pub text: Option<String>,
    #[serde(default, deserialize_with = "opt_text")]
    pub hint: Option<String>,
    /// 子树文本摘要（可点击行自身没有 text 时用它展示，如「夸夸网盘 未登录」）
    #[serde(default, deserialize_with = "opt_text")]
    pub label: Option<String>,
    /// 是否 EditText（可填值）
    #[serde(default)]
    pub editable: bool,
    /// 是否带点击监听 / isClickable
    #[serde(default)]
    pub clickable: bool,
    /// 是否注册了 OnTouchListener（自绘按钮可能只监听 touch）
    #[serde(default)]
    pub touchable: bool,
    /// 点击监听器类名（诊断用）
    #[serde(default, deserialize_with = "opt_text")]
    pub listener: Option<String>,
    /// View.VISIBLE(0) / INVISIBLE(4) / GONE(8)
    #[serde(default)]
    pub visibility: i32,
    /// 内边距 [left, top, right, bottom]
    #[serde(default)]
    pub padding: Vec<i32>,
    /// TextView 字号（sp）
    #[serde(default)]
    pub text_size: Option<f32>,
    /// TextView 文字颜色（ARGB int）
    #[serde(default)]
    pub text_color: Option<i64>,
    /// TextView / LinearLayout 的 gravity
    #[serde(default)]
    pub gravity: Option<i32>,
    /// 是否粗体
    #[serde(default)]
    pub bold: Option<bool>,
    /// 最多行数（1 = 单行不换行）
    #[serde(default)]
    pub max_lines: Option<i32>,
    /// Switch / CheckBox 的选中状态
    #[serde(default)]
    pub checked: Option<bool>,
    /// ProgressBar / SeekBar 的当前进度
    #[serde(default)]
    pub progress: Option<i32>,
    /// ProgressBar / SeekBar 的最大值
    #[serde(default)]
    pub progress_max: Option<i32>,
    /// LinearLayout 方向：0=HORIZONTAL 1=VERTICAL
    #[serde(default)]
    pub orientation: Option<i32>,
    /// 背景色（ARGB int）
    #[serde(default)]
    pub bg: Option<i64>,
    /// 圆角半径（px）
    #[serde(default)]
    pub corner: Option<f64>,
    /// 描边 [width, color]
    #[serde(default)]
    pub stroke: Option<Vec<i64>>,
    /// 布局参数
    #[serde(default)]
    pub lp: Option<UiLayoutParams>,
    /// measure/layout 后的最终位置 [x, y, w, h]（相对父容器）
    #[serde(default)]
    pub bounds: Vec<i32>,
    /// 是否 ScrollView（前端负责滚动）
    #[serde(default)]
    pub scroll: bool,
    /// ImageView 的 scaleType
    #[serde(default, deserialize_with = "opt_text")]
    pub scale: Option<String>,
    /// ImageView 位图（data URL）
    #[serde(default, deserialize_with = "opt_text")]
    pub image: Option<String>,
}

/// 视图节点的布局参数（宽高 -1=match_parent / -2=wrap_content）。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct UiLayoutParams {
    #[serde(default)]
    pub w: Option<i32>,
    #[serde(default)]
    pub h: Option<i32>,
    #[serde(default)]
    pub ml: Option<i32>,
    #[serde(default)]
    pub mt: Option<i32>,
    #[serde(default)]
    pub mr: Option<i32>,
    #[serde(default)]
    pub mb: Option<i32>,
    #[serde(default)]
    pub weight: Option<f32>,
    #[serde(default)]
    pub gravity: Option<i32>,
}

/// 容错读取「字符串或 null」字段：蜘蛛侧偶尔会把数字塞进文本字段。
fn opt_text<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Option::<Value>::deserialize(deserializer)?;
    Ok(match value {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text),
        Some(other) => Some(other.to_string()),
    })
}

/// 容错读取 `items`：允许 null 自身与 null 元素。
fn text_list<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Option::<Vec<Value>>::deserialize(deserializer)?;
    Ok(value
        .unwrap_or_default()
        .into_iter()
        .map(|item| match item {
            Value::Null => String::new(),
            Value::String(text) => text,
            other => other.to_string(),
        })
        .collect())
}

/// 容错读取 `viewTree`：正常是数组；也兼容 null / 空串 / 被序列化成字符串的数组。
fn view_tree<'de, D>(deserializer: D) -> Result<Vec<UiNode>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Option::<Value>::deserialize(deserializer)?;
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    match value {
        Value::Null => Ok(Vec::new()),
        Value::Array(_) => serde_json::from_value::<Vec<UiNode>>(value).map_err(DeError::custom),
        Value::String(text) if text.trim().is_empty() => Ok(Vec::new()),
        Value::String(text) => serde_json::from_str::<Vec<UiNode>>(&text).map_err(DeError::custom),
        _ => Ok(Vec::new()),
    }
}

/* ---------------- 命令返回结构 ---------------- */

/// `site_ui_open` 的返回：会话标识 + 解析出的蜘蛛信息。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteUiOpen {
    pub session_id: String,
    pub site_key: String,
    pub site_name: String,
    /// 蜘蛛入口类（`com.github.catvod.spider.Xxx`）
    pub class_name: String,
    /// 站点 ext（原样返回，便于前端/日志排查）
    pub ext: String,
    /// 宿主启动耗时（毫秒）；复用已有会话时为 0
    pub startup_ms: u64,
}

/// 点击 / 填值 / 提交的返回：宿主原始结果 + 最新全量事件。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteUiOpResult {
    pub result: Value,
    pub events: Vec<UiEvent>,
}

/* ---------------- 会话 ---------------- */

/// 会话使用的宿主。
///
/// 优先复用浏览车道已经存在的池宿主（`(jar, ext)` 相同，通常已是热的）；
/// 池不可用时才退回「为配置中心单独拉一个宿主」的旧行为。
enum SessionHost {
    Pooled(UiHost),
    Owned(HostProcess),
}

impl SessionHost {
    fn is_dead(&self) -> bool {
        match self {
            SessionHost::Pooled(host) => host.is_dead(),
            SessionHost::Owned(host) => host.is_dead(),
        }
    }

    /// 关闭会话：池宿主只归还租约（进程留给浏览复用），自建宿主才真正退出。
    fn quit(&mut self, grace: Duration) {
        if let SessionHost::Owned(host) = self {
            host.quit(grace);
        }
    }
}

/// 一个站点配置中心会话：一个宿主 + 解析出的类名 / ext。
struct SiteUiSession {
    host: SessionHost,
    class: String,
    ext: String,
    site_key: String,
    site_name: String,
    /// 最近一次返回给前端的事件最大 id：用于等「比它更新」的弹窗
    last_event_id: u32,
}

/// 会话表（Tauri managed state）：sessionId → 会话。
#[derive(Default)]
pub struct SiteUiState {
    sessions: Mutex<HashMap<String, Arc<Mutex<SiteUiSession>>>>,
    seq: AtomicU64,
}

impl SiteUiSession {
    /// 调宿主的一个方法：参数自动补 ext（宿主约定 args[0] 永远是 ext）。
    fn call(
        &mut self,
        method: &str,
        extra: Vec<String>,
        timeout: Duration,
    ) -> Result<Reply, String> {
        let result = match &mut self.host {
            SessionHost::Pooled(host) => host.call(method, extra, timeout),
            SessionHost::Owned(host) => {
                let mut args = Vec::with_capacity(extra.len() + 1);
                args.push(self.ext.clone());
                args.extend(extra);
                let call = Call::new(self.class.clone(), method, args);
                host.call(&call, timeout)
            }
        };
        result.map_err(|e| format!("JVM 调用 {method} 失败：{e}"))
    }

    /// 取全量 UI 事件。
    ///
    /// `wait_after` + `wait_ms`：先等「id 比基线更新」的弹窗。宿主支持 `__uiWait__`
    /// （`UiEvents.waitJsonAfter`，点击后弹窗是原地改树、id 不变，所以它也可能等满超时）；
    /// 没有这个方法就退化成一次 `__ui__`。最后统一拉全量快照——click/fill 会原地
    /// 修改 viewTree，不能拿等待的返回值。
    fn events(&mut self, wait_after: u32, wait_ms: u64) -> Result<Vec<UiEvent>, String> {
        if wait_ms > 0 {
            let waited = if wait_after > 0 {
                self.call(
                    "__uiWait__",
                    vec![wait_ms.to_string(), wait_after.to_string()],
                    UI_TIMEOUT,
                )
            } else {
                // 还没有任何事件：让宿主等到 PENDING 非空（蜘蛛 show 可能在线程池里）。
                self.call("__ui__", vec![wait_ms.to_string()], UI_TIMEOUT)
            };
            // 等待本身失败不影响后面取快照（比如旧宿主不认 __uiWait__）。
            let _ = waited;
        }
        let reply = self.call("__ui__", Vec::new(), UI_TIMEOUT)?;
        let events = parse_events(&reply)?;
        if let Some(max) = events.iter().map(|event| event.id).max() {
            if max > self.last_event_id {
                self.last_event_id = max;
            }
        }
        Ok(events)
    }
}

/* ---------------- 会话查找 ---------------- */

fn lookup_session(
    state: &SiteUiState,
    session_id: &str,
) -> Result<Arc<Mutex<SiteUiSession>>, String> {
    let guard = state
        .sessions
        .lock()
        .map_err(|_| "站点 UI 会话表损坏".to_string())?;
    guard
        .get(session_id)
        .cloned()
        .ok_or_else(|| "站点配置中心会话已关闭，请重新打开".to_string())
}

fn lock_session(
    session: &Arc<Mutex<SiteUiSession>>,
) -> Result<MutexGuard<'_, SiteUiSession>, String> {
    session.lock().map_err(|_| "站点 UI 会话锁损坏".to_string())
}

/// 宿主返回的 `{"ok":false,"err":"..."}` 也代表操作失败，转成 Err 让前端直接展示。
fn op_result(reply: Reply) -> Result<Value, String> {
    let value = reply.data_json().map_err(|e| format!("UI 操作失败：{e}"))?;
    if value.get("ok").and_then(Value::as_bool) == Some(false) {
        let reason = value
            .get("err")
            .and_then(Value::as_str)
            .unwrap_or("未知原因");
        return Err(format!("UI 操作失败：{reason}"));
    }
    Ok(value)
}

/* ---------------- 事件解析 ---------------- */

fn parse_events(reply: &Reply) -> Result<Vec<UiEvent>, String> {
    let value = reply
        .data_json()
        .map_err(|e| format!("读取 UI 事件失败：{e}"))?;
    parse_events_value(value)
}

fn parse_events_value(value: Value) -> Result<Vec<UiEvent>, String> {
    match value {
        Value::Null => Ok(Vec::new()),
        Value::Array(items) => items.into_iter().map(parse_event_value).collect(),
        Value::String(text) if text.trim().is_empty() => Ok(Vec::new()),
        // 个别宿主版本可能把数组再包一层字符串
        Value::String(text) => {
            let value: Value =
                serde_json::from_str(&text).map_err(|e| format!("UI 事件 JSON 解析失败：{e}"))?;
            parse_events_value(value)
        }
        other => Ok(vec![parse_event_value(other)?]),
    }
}

fn parse_event_value(value: Value) -> Result<UiEvent, String> {
    serde_json::from_value(value).map_err(|e| format!("UI 事件字段解析失败：{e}"))
}

/* ---------------- 站点解析 / 宿主启动 ---------------- */

/// 从当前已加载配置里找站点，并带出整份配置（池宿主复用 / jar 下载都要用）。
fn loaded_site(app: &tauri::AppHandle, site_key: &str) -> Result<(Site, TvConfig), String> {
    let state = app.state::<crate::commands::AppState>();
    let guard = state
        .loaded
        .lock()
        .map_err(|_| "配置状态锁损坏".to_string())?;
    let loaded = guard
        .as_ref()
        .ok_or_else(|| "尚未启用任何订阅地址，请先在设置页选择一个地址".to_string())?;
    let site = loaded
        .config
        .sites
        .iter()
        .find(|site| site.key == site_key)
        .cloned()
        .ok_or_else(|| format!("当前配置里没有站点「{site_key}」，可能已切换线路或配置已刷新"))?;
    Ok((site, loaded.config.clone()))
}

/// 站点入口类：按 TVBox 约定 `csp_Foo` → `com.github.catvod.spider.Foo`。
fn spider_class(site: &Site) -> Result<String, String> {
    if site.kind != 3 {
        return Err(format!(
            "站点「{}」不是 type=3 蜘蛛，配置中心只对 jar 蜘蛛可用",
            site.name
        ));
    }
    if site.jar.trim().is_empty() {
        return Err(format!("站点「{}」没有 jar，无法走 JVM 车道", site.name));
    }
    let api = site.api.trim();
    let suffix = api.strip_prefix("csp_").ok_or_else(|| {
        format!(
            "站点「{}」的 api「{api}」不是 csp_Xxx 形式，无法解析蜘蛛类名",
            site.name
        )
    })?;
    if suffix.is_empty()
        || !suffix
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return Err(format!(
            "站点「{}」的 api「{api}」无法解析成合法类名（只允许字母/数字/下划线）",
            site.name
        ));
    }
    Ok(format!("com.github.catvod.spider.{suffix}"))
}

/// 加载站点 jar（本地缓存命中则直接复用；否则按站点里的地址下载）。
fn load_jar(rules: &Rules, site: &Site) -> Result<PathBuf, String> {
    let store = vbox_core::spider::catvod::JarStore::new(
        vbox_core::spider::catvod::jvm::default_jar_root().join("jars"),
    );
    let client =
        vbox_core::http::client_for(rules).map_err(|e| format!("构建 jar 下载客户端失败：{e}"))?;
    let loaded = store
        .load(&site.jar, site, &client)
        .map_err(|e| format!("站点「{}」的 jar 加载失败：{e}", site.name))?;
    Ok(loaded.path)
}

/// 加固壳载荷：按 jar 的 sha256 在 `<dex 缓存>/payloads/<sha>/` 里找 shim。
///
/// 与 vbox_core 的 JVM 车道保持一致（见 crates/vbox_core/src/spider/catvod/jvm.rs）：
/// 载荷含 native 库时不能挂 classpath，否则会绕过原生桥报 UnsatisfiedLinkError。
fn payload_shims(jar: &Path, class: &str) -> Vec<PathBuf> {
    let cache = vbox_jvm::DexOptions::default_cache();
    let Ok(sha) = vbox_jvm::sha256_file(jar) else {
        return Vec::new();
    };
    let Some(payload) = vbox_jvm::resolve_payload(&cache, &sha, Some(class)) else {
        return Vec::new();
    };
    if payload
        .paths
        .iter()
        .any(|path| vbox_jvm::shell::payload_needs_native(path))
    {
        return Vec::new();
    }
    payload.paths
}

/// 拉起常驻宿主并预热目标类；参数与 vbox_core 的 JVM 车道完全一致。
fn spawn_host(jar: &Path, class: &str, ext: &str) -> Result<HostProcess, String> {
    let runtime = vbox_jvm::Runtime::locate().ok_or_else(|| {
        "未找到 JVM 运行时（缺 resources/jvm：请先构建/获取 JRE 与兼容层）".to_string()
    })?;
    let mut opts = HostOptions::new(vec![jar.to_path_buf()]);
    // 诊断/调优逃生门：与 vbox_core 的 JVM 车道共用同一组环境变量。
    if let Ok(value) = std::env::var("VBOX_JVM_HEAP_MB") {
        if let Ok(mb) = value.trim().parse::<u32>() {
            if (128..=2048).contains(&mb) {
                opts.heap_mb = mb;
            }
        }
    }
    if let Ok(value) = std::env::var("VBOX_JVM_ARGS") {
        opts.extra_jvm_args
            .extend(value.split_whitespace().map(str::to_string));
    }
    let shims = payload_shims(jar, class);
    if !shims.is_empty() {
        opts = opts.with_shims(shims);
    }
    // 宿主启动要解壳 / 装 native，9~14s 很常见：spawn 内部的握手也放宽到 30s。
    opts.start_timeout = Duration::from_secs(30);
    let mut host =
        HostProcess::spawn(&runtime, &opts).map_err(|e| format!("拉起 JVM 宿主失败：{e}"))?;
    host.handshake(Duration::from_secs(20))
        .map_err(|e| format!("JVM 宿主握手失败：{e}"))?;
    host.warm(class, ext, Duration::from_secs(30)).map_err(|e| {
        format!(
            "蜘蛛 {class} 初始化失败：{e}（若为加固壳，会在 JVM 车道统一报 catvod.host.shell_unsupported）"
        )
    })?;
    Ok(host)
}

/// 启动一个会话：解析类名 / ext → 绑定池宿主（或兜底自建）→ 记录事件基线。
fn start_session(site: &Site, cfg: &TvConfig) -> Result<(SiteUiSession, u64), String> {
    let started = Instant::now();
    let class = spider_class(site)?;
    let ext = site.ext_string();
    // 优先复用浏览车道的池宿主：列表/搜索刚用过它，通常无需再等 9~14s。
    let host = match vbox_core::spider::catvod::jvm::open_ui_host(cfg, site) {
        Ok(host) => SessionHost::Pooled(host),
        Err(err) => {
            eprintln!(
                "[site-ui] 配置中心复用池宿主失败（{}），回退为专用宿主",
                err.message()
            );
            let jar = load_jar(&cfg.http, site)?;
            SessionHost::Owned(spawn_host(&jar, &class, &ext)?)
        }
    };
    let pooled = matches!(host, SessionHost::Pooled(_));
    let mut session = SiteUiSession {
        host,
        class,
        ext,
        site_key: site.key.clone(),
        site_name: site.name.clone(),
        last_event_id: 0,
    };
    // 池宿主是同一 `(jar, ext)` 的多个站点共享的：先清掉历史弹窗，
    // 避免把别的站点/上一次动作留下的弹窗当成这次的结果。
    if pooled {
        let _ = session.call("__uiClear__", Vec::new(), UI_TIMEOUT);
    }
    // 记一次基线：蜘蛛 init 若已经弹过窗，不能把它当成「本次动作的新弹窗」。
    if let Ok(events) = session.events(0, 0) {
        session.last_event_id = events.iter().map(|event| event.id).max().unwrap_or(0);
    }
    Ok((session, started.elapsed().as_millis() as u64))
}

/* ---------------- Tauri 命令 ---------------- */

/// 打开站点配置中心：按站点复用存活会话，否则启动一个新宿主。
#[tauri::command]
pub async fn site_ui_open(
    app: tauri::AppHandle,
    state: State<'_, SiteUiState>,
    site_key: String,
) -> Result<SiteUiOpen, String> {
    let site_key = site_key.trim().to_string();
    if site_key.is_empty() {
        return Err("站点 key 不能为空".to_string());
    }
    let (site, cfg) = loaded_site(&app, &site_key)?;

    // 同一站点已有存活会话就直接复用（宿主启动很贵，页面重开不该再等一次）。
    let existing = {
        let guard = state
            .sessions
            .lock()
            .map_err(|_| "站点 UI 会话表损坏".to_string())?;
        guard.iter().find_map(|(id, session)| {
            let session = session.lock().ok()?;
            if session.site_key == site.key && !session.host.is_dead() {
                Some((
                    id.clone(),
                    session.site_name.clone(),
                    session.class.clone(),
                    session.ext.clone(),
                ))
            } else {
                None
            }
        })
    };
    if let Some((session_id, site_name, class_name, ext)) = existing {
        return Ok(SiteUiOpen {
            session_id,
            site_key: site.key,
            site_name,
            class_name,
            ext,
            startup_ms: 0,
        });
    }

    let session_id = format!("siteui-{}", state.seq.fetch_add(1, Ordering::Relaxed));
    let (session, startup_ms) =
        tauri::async_runtime::spawn_blocking(move || start_session(&site, &cfg))
            .await
            .map_err(|e| format!("站点配置中心启动线程失败：{e}"))??;
    let info = SiteUiOpen {
        session_id: session_id.clone(),
        site_key: session.site_key.clone(),
        site_name: session.site_name.clone(),
        class_name: session.class.clone(),
        ext: session.ext.clone(),
        startup_ms,
    };
    let mut guard = state
        .sessions
        .lock()
        .map_err(|_| "站点 UI 会话表损坏".to_string())?;
    guard.insert(session_id, Arc::new(Mutex::new(session)));
    Ok(info)
}

/// action 的执行结果：蜘蛛回执 + 动作后的事件。
///
/// `result` 是蜘蛛 `action()` 的原始回执（宿主按 JSON 字符串返回，可能是 `"login"`、
/// `{"msg":"..."}` 或空串）：列表页的按钮条目靠它提示；`events` 是动作过程中
/// 蜘蛛弹出的 Android 弹窗 / Toast，交给前端渲染成 VBox 弹窗。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteUiActionResult {
    pub result: Option<String>,
    pub events: Vec<UiEvent>,
}

/// 执行蜘蛛的 action（如 login / switch / thread / backup），返回回执与动作后的事件。
#[tauri::command]
pub async fn site_ui_action(
    state: State<'_, SiteUiState>,
    session_id: String,
    action: String,
) -> Result<SiteUiActionResult, String> {
    let action = action.trim().to_string();
    if action.is_empty() {
        return Err("动作名不能为空".to_string());
    }
    let session = lookup_session(&state, &session_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let mut session = lock_session(&session)?;
        // 动作执行前拍快照；执行后每 40ms 探测，弹窗一出现就返回（多数动作是同步 show）
        let before_text = serde_json::to_string(&session.events(0, 0)?).unwrap_or_default();
        let reply = session.call("action", vec![action], ACTION_TIMEOUT)?;
        if !reply.ok {
            return Err(format!("蜘蛛执行动作失败：{}", reply.data.trim()));
        }
        let text = reply.data.trim().to_string();
        let result = if text.is_empty() { None } else { Some(text) };

        let deadline = Instant::now() + Duration::from_millis(ACTION_WAIT_MS);
        loop {
            let snapshot = session.events(0, 0)?;
            let snapshot_text = serde_json::to_string(&snapshot).unwrap_or_default();
            if snapshot_text != before_text {
                dump_events(&snapshot);
                return Ok(SiteUiActionResult {
                    result,
                    events: snapshot,
                });
            }
            if Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        Ok(SiteUiActionResult {
            result,
            events: Vec::new(),
        })
    })
    .await
    .map_err(|e| format!("执行动作线程失败：{e}"))?
}

/// 开发期诊断：把最新 UI 事件 JSON 落到临时目录，便于逐像素核对 bounds。
fn dump_events(events: &[UiEvent]) {
    if !cfg!(debug_assertions) {
        return;
    }
    if let Ok(text) = serde_json::to_string(events) {
        let path = std::env::temp_dir().join("vbox-siteui-last.json");
        let _ = std::fs::write(path, text);
    }
}

/// 只拉事件；`wait_ms > 0` 时最多等这么久的新弹窗（0 = 立即返回快照）。
#[tauri::command]
pub async fn site_ui_events(
    state: State<'_, SiteUiState>,
    session_id: String,
    wait_ms: u64,
) -> Result<Vec<UiEvent>, String> {
    let session = lookup_session(&state, &session_id)?;
    let wait_ms = wait_ms.min(20_000);
    tauri::async_runtime::spawn_blocking(move || {
        let mut session = lock_session(&session)?;
        let after = session.last_event_id;
        let events = session.events(after, wait_ms)?;
        dump_events(&events);
        Ok(events)
    })
    .await
    .map_err(|e| format!("读取 UI 事件线程失败：{e}"))?
}

/// 点击某条事件视图树的第 index 个节点，然后返回最新事件。
#[tauri::command]
pub async fn site_ui_click(
    state: State<'_, SiteUiState>,
    session_id: String,
    id: u32,
    index: u32,
    label: Option<String>,
) -> Result<SiteUiOpResult, String> {
    let session = lookup_session(&state, &session_id)?;
    let label = label.unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || {
        let mut session = lock_session(&session)?;
        // 先拍快照；点击后用 40ms 间隔探测，弹窗一变化立刻返回（含同一 id 的原地更新），
        // 不再固定等 1.5s，也不会等到下一次 2s 轮询才切换。
        let before_events = session.events(0, 0)?;
        let before_text = serde_json::to_string(&before_events).unwrap_or_default();
        let reply = session.call(
            "__uiClick__",
            vec![id.to_string(), index.to_string(), label],
            UI_TIMEOUT,
        )?;
        let result = op_result(reply)?;

        let deadline = Instant::now() + Duration::from_millis(CLICK_WAIT_MS);
        loop {
            let snapshot = session.events(0, 0)?;
            let text = serde_json::to_string(&snapshot).unwrap_or_default();
            if text != before_text {
                dump_events(&snapshot);
                return Ok(SiteUiOpResult {
                    result,
                    events: snapshot,
                });
            }
            if Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        Ok(SiteUiOpResult {
            result,
            events: Vec::new(),
        })
    })
    .await
    .map_err(|e| format!("点击节点线程失败：{e}"))?
}

/// 给某条事件视图树的第 index 个可编辑节点填文本（不提交）。
#[tauri::command]
pub async fn site_ui_fill(
    state: State<'_, SiteUiState>,
    session_id: String,
    id: u32,
    index: u32,
    text: String,
) -> Result<SiteUiOpResult, String> {
    let session = lookup_session(&state, &session_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let mut session = lock_session(&session)?;
        let reply = session.call(
            "__uiFill__",
            vec![id.to_string(), index.to_string(), text],
            UI_TIMEOUT,
        )?;
        let result = op_result(reply)?;
        let after = session.last_event_id;
        let events = session.events(after, 0)?;
        Ok(SiteUiOpResult { result, events })
    })
    .await
    .map_err(|e| format!("填值线程失败：{e}"))?
}

/// 旧式回填（兜底）：`which` -1 确定 / -2 取消 / -3 其他 / >=0 列表项。
#[tauri::command]
pub async fn site_ui_submit(
    state: State<'_, SiteUiState>,
    session_id: String,
    id: u32,
    text: String,
    which: i32,
) -> Result<SiteUiOpResult, String> {
    let session = lookup_session(&state, &session_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let mut session = lock_session(&session)?;
        let after = session.last_event_id;
        let reply = session.call(
            "__uiInput__",
            vec![id.to_string(), text, which.to_string()],
            UI_TIMEOUT,
        )?;
        let result = op_result(reply)?;
        let events = session.events(after, SUBMIT_WAIT_MS)?;
        Ok(SiteUiOpResult { result, events })
    })
    .await
    .map_err(|e| format!("提交回填线程失败：{e}"))?
}

/// 关闭指定 id 的弹窗（点遮罩层时只关最上层，不穿透到底层/整个会话）。
#[tauri::command]
pub async fn site_ui_dismiss(
    state: State<'_, SiteUiState>,
    session_id: String,
    id: u32,
) -> Result<(), String> {
    let session = lookup_session(&state, &session_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let mut session = lock_session(&session)?;
        let reply = session.call("__uiDismiss__", vec![id.to_string()], UI_TIMEOUT)?;
        op_result(reply)?;
        Ok(())
    })
    .await
    .map_err(|e| format!("关闭弹窗线程失败：{e}"))?
}

/// 关闭会话：shutdown 宿主并从会话表移除（幂等）。
#[tauri::command]
pub async fn site_ui_close(
    state: State<'_, SiteUiState>,
    session_id: String,
) -> Result<(), String> {
    let session = {
        let mut guard = state
            .sessions
            .lock()
            .map_err(|_| "站点 UI 会话表损坏".to_string())?;
        guard.remove(&session_id)
    };
    let Some(session) = session else {
        return Ok(());
    };
    tauri::async_runtime::spawn_blocking(move || {
        if let Ok(mut session) = session.lock() {
            session.host.quit(SHUTDOWN_GRACE);
        }
    })
    .await
    .map_err(|e| format!("关闭站点 UI 会话失败：{e}"))?;
    Ok(())
}

/// 应用退出时关掉所有 UI 会话（java 子进程不关会残留）。
pub fn shutdown_all(app: &tauri::AppHandle) {
    let Some(state) = app.try_state::<SiteUiState>() else {
        return;
    };
    let sessions = match state.sessions.lock() {
        Ok(mut guard) => std::mem::take(&mut *guard),
        Err(_) => return,
    };
    for (_, session) in sessions {
        if let Ok(mut session) = session.lock() {
            session.host.quit(SHUTDOWN_GRACE);
        }
    }
}
