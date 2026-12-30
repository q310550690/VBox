//! 网络代理配置（全局出网模式）与 GitHub 国内镜像重写。
//!
//! 出网模式（三选一）：
//! - `system`：跟随系统 / 环境变量代理（Windows 读取 `Internet Settings`）；
//! - `direct`：全部直连，忽略系统 / 环境变量代理；
//! - `custom`：全部走用户指定的 HTTP(S) 代理。
//!
//! 另有一个**独立开关** `github_proxy`：开启后 GitHub 相关请求改写为国内加速镜像
//! （gh-proxy / ghproxy 等）并直连镜像（镜像域名加入代理绕过列表），其余请求仍按
//! 上面的出网模式；关闭后 GitHub 请求跟随出网模式，不做改写。
//!
//! 桌面端启动时由 `network.json` 注入配置（[`set_config`]），之后每一个 reqwest
//! 客户端构建器统一调用 [`apply_network`] 即可生效；修改设置时重新注入即可，
//! 运行中的客户端在下次重建时使用新配置。

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// 一个内置 GitHub 国内加速线路。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GithubMirrorInfo {
    /// 稳定 id（持久化到 network.json / 前端选项值）
    pub id: &'static str,
    /// 展示名（通常是域名）
    pub name: &'static str,
    /// 前缀（原始 GitHub URL 直接拼在后面）
    pub prefix: &'static str,
    /// 简短说明
    pub note: &'static str,
}

/// 内置 GitHub 国内加速线路（按默认顺序；用户可在设置页测速后选择其中一条）。
pub const GITHUB_MIRRORS: &[GithubMirrorInfo] = &[
    GithubMirrorInfo {
        id: "gh-proxy",
        name: "gh-proxy.com",
        prefix: "https://gh-proxy.com/",
        note: "常用主站",
    },
    GithubMirrorInfo {
        id: "ghfast",
        name: "ghfast.top",
        prefix: "https://ghfast.top/",
        note: "常用线路",
    },
    GithubMirrorInfo {
        id: "ghproxy-net",
        name: "ghproxy.net",
        prefix: "https://ghproxy.net/",
        note: "备用线路",
    },
    GithubMirrorInfo {
        id: "gh-proxy-org",
        name: "gh-proxy.org",
        prefix: "https://gh-proxy.org/",
        note: "备用线路",
    },
    GithubMirrorInfo {
        id: "fastgit",
        name: "fastgit.cc",
        prefix: "https://fastgit.cc/",
        note: "备用线路",
    },
    GithubMirrorInfo {
        id: "ghproxy-imciel",
        name: "ghproxy.imciel.com",
        prefix: "https://ghproxy.imciel.com/",
        note: "备用线路",
    },
];

/// 默认 GitHub 线路 id（第一条）。
pub const DEFAULT_GITHUB_MIRROR_ID: &str = "gh-proxy";

/// 按 id 查内置 GitHub 线路。
pub fn find_github_mirror(id: &str) -> Option<&'static GithubMirrorInfo> {
    let id = id.trim();
    GITHUB_MIRRORS.iter().find(|mirror| mirror.id == id)
}

/// 归一化 GitHub 线路 id：未知 / 空值回退默认线路。
pub fn normalize_github_mirror_id(id: &str) -> String {
    find_github_mirror(id)
        .map(|mirror| mirror.id)
        .unwrap_or(DEFAULT_GITHUB_MIRROR_ID)
        .to_string()
}

/// 某条 GitHub 线路的前缀；未知 id 回退默认线路。
pub fn github_mirror_prefix(id: &str) -> &'static str {
    find_github_mirror(id)
        .or_else(|| find_github_mirror(DEFAULT_GITHUB_MIRROR_ID))
        .map(|mirror| mirror.prefix)
        .unwrap_or("https://gh-proxy.com/")
}

/// 当前选中 GitHub 线路的前缀。
pub fn selected_github_mirror_prefix() -> &'static str {
    github_mirror_prefix(&config().github_mirror)
}

/// 本机回环地址永远不走代理（本地 HLS / 图片 / 文件服务）。
const LOOPBACK_NO_PROXY: &str = "localhost,127.0.0.1,::1";

/// 网络代理模式（与前端 / `network.json` 的字符串值对齐）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum NetworkMode {
    /// 跟随系统 / 环境变量代理
    System,
    /// 直连（默认：保持旧版行为，避免未配置代理时被系统代理拖慢）
    #[default]
    Direct,
    /// 自定义 HTTP(S) 代理
    Custom,
}

impl NetworkMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Direct => "direct",
            Self::Custom => "custom",
        }
    }
}

fn default_github_proxy() -> bool {
    true
}

fn default_github_mirror() -> String {
    DEFAULT_GITHUB_MIRROR_ID.to_string()
}

/// 全局网络配置。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkConfig {
    #[serde(default)]
    pub mode: NetworkMode,
    /// 自定义代理地址（保留用户输入，实际使用时再做归一化）
    #[serde(default)]
    pub custom_proxy: String,
    /// 独立开关：GitHub 国内代理（与出网模式无关，可同时开启）
    #[serde(default = "default_github_proxy")]
    pub github_proxy: bool,
    /// 选中的 GitHub 国内线路 id（见 [`GITHUB_MIRRORS`]）
    #[serde(default = "default_github_mirror")]
    pub github_mirror: String,
}

impl Default for NetworkConfig {
    fn default() -> Self {
        Self {
            mode: NetworkMode::default(),
            custom_proxy: String::new(),
            github_proxy: default_github_proxy(),
            github_mirror: default_github_mirror(),
        }
    }
}

impl NetworkConfig {
    /// 归一化：去除首尾空白；合法地址归一化为 `http(s)://host[:port]` 形式。
    pub fn normalized(self) -> Self {
        let raw = self.custom_proxy.trim();
        let custom_proxy = if raw.is_empty() {
            String::new()
        } else {
            normalize_proxy_url(raw).unwrap_or_else(|| raw.to_string())
        };
        Self {
            mode: self.mode,
            custom_proxy,
            github_proxy: self.github_proxy,
            github_mirror: normalize_github_mirror_id(&self.github_mirror),
        }
    }
}

static NETWORK_CONFIG: OnceLock<RwLock<NetworkConfig>> = OnceLock::new();
static SYSTEM_PROXY: OnceLock<RwLock<Option<Option<String>>>> = OnceLock::new();
/// 传给 vbox_jvm 宿主子进程的专用环境变量（仅内部使用，不污染用户环境约定）。
const JVM_PROXY_ENV: &str = "VBOX_JVM_PROXY_URL";

fn config_lock() -> &'static RwLock<NetworkConfig> {
    NETWORK_CONFIG.get_or_init(|| RwLock::new(NetworkConfig::default()))
}

/// 当前全局网络配置。
pub fn config() -> NetworkConfig {
    config_lock()
        .read()
        .map(|guard| guard.clone())
        .unwrap_or_default()
}

/// 更新全局网络配置（后续新建的 HTTP 客户端 / 子进程 / 播放器生效）。
pub fn set_config(config: NetworkConfig) {
    if let Ok(mut guard) = config_lock().write() {
        *guard = config.normalized();
    }
    sync_jvm_proxy_env();
}

/// 把当前生效代理同步给 vbox_jvm（JVM 宿主启动时读取并转成 -D 代理属性）。
fn sync_jvm_proxy_env() {
    match active_proxy_url() {
        Some(url) => std::env::set_var(JVM_PROXY_ENV, url),
        None => std::env::remove_var(JVM_PROXY_ENV),
    }
}

/// 当前出网模式。
pub fn mode() -> NetworkMode {
    config().mode
}

/// 生成用于客户端连接池缓存的配置指纹：配置切换后缓存可据此重建客户端。
pub fn config_key() -> String {
    let cfg = config();
    let gh = if cfg.github_proxy {
        format!("gh1:{}", normalize_github_mirror_id(&cfg.github_mirror))
    } else {
        "gh0".to_string()
    };
    match cfg.mode {
        NetworkMode::System => format!(
            "system:{}:{gh}",
            system_proxy_url().unwrap_or_else(|| "direct".to_string())
        ),
        NetworkMode::Direct => format!("direct:{gh}"),
        NetworkMode::Custom => format!(
            "custom:{}:{gh}",
            normalize_proxy_url(&cfg.custom_proxy).unwrap_or_else(|| "invalid".to_string())
        ),
    }
}

/// GitHub 国内代理独立开关是否开启。
pub fn github_proxy_enabled() -> bool {
    config().github_proxy
}

/* ---------------- 系统代理探测 ---------------- */

fn system_proxy_cell() -> &'static RwLock<Option<Option<String>>> {
    SYSTEM_PROXY.get_or_init(|| RwLock::new(None))
}

/// 返回形如 `http://127.0.0.1:7897` 的系统代理地址；没有系统代理时返回 `None`。
pub fn system_proxy_url() -> Option<String> {
    if let Ok(guard) = system_proxy_cell().read() {
        if let Some(cached) = guard.as_ref() {
            return cached.clone();
        }
    }
    refresh_system_proxy()
}

/// 重新探测系统 / 环境变量代理并刷新缓存（设置页刷新 / 保存后调用）。
pub fn refresh_system_proxy() -> Option<String> {
    let detected = detect_proxy();
    if let Ok(mut guard) = system_proxy_cell().write() {
        *guard = Some(detected.clone());
    }
    sync_jvm_proxy_env();
    detected
}

fn detect_proxy() -> Option<String> {
    env_proxy().or_else(windows_registry_proxy)
}

/// 从环境变量读取代理（`HTTPS_PROXY` 优先于 `HTTP_PROXY`）。
pub fn env_proxy() -> Option<String> {
    const KEYS: [&str; 6] = [
        "HTTPS_PROXY",
        "https_proxy",
        "ALL_PROXY",
        "all_proxy",
        "HTTP_PROXY",
        "http_proxy",
    ];
    for key in KEYS {
        let Ok(raw) = std::env::var(key) else {
            continue;
        };
        if let Some(url) = normalize_proxy_url(&raw) {
            return Some(url);
        }
    }
    None
}

/// 解析 Windows 系统代理设置里的 `ProxyServer` 值。
///
/// 支持三种常见写法：
/// - `127.0.0.1:7897`
/// - `http=127.0.0.1:7897;https=127.0.0.1:7897`
/// - `http://127.0.0.1:7897`
///
/// 优先使用 `https=` 条目（VBox 的出网请求绝大多数是 HTTPS）；只有 socks 条目
/// 时返回 `None`（reqwest 未启用 socks feature）。
pub fn parse_proxy_server(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let mut http: Option<String> = None;
    let mut https: Option<String> = None;
    let mut bare: Option<String> = None;
    for part in raw.split(';') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        match part.split_once('=') {
            Some((scheme, addr)) => match scheme.trim().to_ascii_lowercase().as_str() {
                "https" => https = normalize_proxy_url(addr),
                "http" => http = normalize_proxy_url(addr),
                // socks / ftp 等：reqwest 不能直接用，跳过
                _ => {}
            },
            None if bare.is_none() => bare = normalize_proxy_url(part),
            None => {}
        }
    }
    https.or(http).or(bare)
}

/// 归一化代理地址：补 `http://` 前缀，只接受 http/https，去掉末尾 `/`。
pub fn normalize_proxy_url(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let candidate = if raw.contains("://") {
        raw.to_string()
    } else {
        format!("http://{raw}")
    };
    let url = url::Url::parse(&candidate).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    if url.host_str().unwrap_or_default().is_empty() {
        return None;
    }
    Some(candidate.trim_end_matches('/').to_string())
}

/// 当前出网模式实际生效的 HTTP(S) 代理地址（直连返回 `None`）。
///
/// 用于 mpv 的 `http-proxy`、curl 的 `--proxy` 等非 reqwest 出网路径。
pub fn active_proxy_url() -> Option<String> {
    let cfg = config();
    match cfg.mode {
        NetworkMode::System => system_proxy_url(),
        NetworkMode::Custom => normalize_proxy_url(&cfg.custom_proxy),
        NetworkMode::Direct => None,
    }
}

/// 不走代理的主机列表：本机回环 + GitHub 镜像域名（镜像服务的国内直连）+ 系统模式下
/// 用户 `NO_PROXY` / `no_proxy` 环境变量。
fn no_proxy_list(include_env: bool) -> String {
    let mut hosts = LOOPBACK_NO_PROXY.to_string();
    for mirror in GITHUB_MIRRORS {
        if let Ok(url) = url::Url::parse(mirror.prefix) {
            if let Some(host) = url.host_str() {
                hosts.push(',');
                hosts.push_str(host);
            }
        }
    }
    if !include_env {
        return hosts;
    }
    match std::env::var("NO_PROXY").or_else(|_| std::env::var("no_proxy")) {
        Ok(extra) if !extra.trim().is_empty() => format!("{},{hosts}", extra.trim()),
        _ => hosts,
    }
}

/// 给 reqwest 客户端构建器套用当前出网模式。
///
/// - `direct`：显式 `no_proxy()`（忽略系统 / 环境变量代理）；
/// - `system`：使用探测到的系统代理，没有则直连；
/// - `custom`：使用自定义代理，没有有效地址时回退直连。
///
/// GitHub 国内代理是独立开关（见 [`candidate_urls`]）：镜像域名已包含在 no_proxy
/// 列表中，因此改写后的镜像请求始终直连，不受系统 / 自定义代理影响。
pub fn apply_network(
    builder: reqwest::blocking::ClientBuilder,
) -> reqwest::blocking::ClientBuilder {
    let cfg = config();
    match cfg.mode {
        NetworkMode::Direct => builder.no_proxy(),
        NetworkMode::System => match system_proxy_url() {
            Some(url) => apply_proxy_url(builder, &url, true),
            None => builder.no_proxy(),
        },
        NetworkMode::Custom => match normalize_proxy_url(&cfg.custom_proxy) {
            Some(url) => apply_proxy_url(builder, &url, false),
            None => builder.no_proxy(),
        },
    }
}

/* ---------------- 插件级代理覆盖 ---------------- */

/// 插件级代理覆盖模式：跟随全局 / 直连 / 系统代理 / 自定义代理。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ProxyOverrideMode {
    #[default]
    Global,
    Direct,
    System,
    Custom,
}

impl ProxyOverrideMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Global => "global",
            Self::Direct => "direct",
            Self::System => "system",
            Self::Custom => "custom",
        }
    }
}

/// 单个插件的代理配置；`Global` 时完全复用全局出网配置。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ProxyOverride {
    #[serde(default)]
    pub mode: ProxyOverrideMode,
    #[serde(default)]
    pub custom_proxy: String,
}

impl ProxyOverride {
    /// 生成用于客户端连接池缓存的配置指纹（包含全局配置与覆盖设置）。
    pub fn cache_key(&self) -> String {
        match self.mode {
            ProxyOverrideMode::Global => format!("global:{}", config_key()),
            ProxyOverrideMode::Direct => "direct".to_string(),
            ProxyOverrideMode::System => format!(
                "system:{}",
                system_proxy_url().unwrap_or_else(|| "direct".to_string())
            ),
            ProxyOverrideMode::Custom => format!(
                "custom:{}",
                normalize_proxy_url(&self.custom_proxy).unwrap_or_else(|| "invalid".to_string())
            ),
        }
    }

    /// 当前覆盖实际生效的代理地址（直连或未配置时返回 `None`）。
    pub fn active_proxy_url(&self) -> Option<String> {
        match self.mode {
            ProxyOverrideMode::Global => active_proxy_url(),
            ProxyOverrideMode::Direct => None,
            ProxyOverrideMode::System => system_proxy_url(),
            ProxyOverrideMode::Custom => normalize_proxy_url(&self.custom_proxy),
        }
    }
}

/// 按插件级代理覆盖套用客户端构建器；`Global` 等价于 [`apply_network`]。
pub fn apply_network_override(
    builder: reqwest::blocking::ClientBuilder,
    proxy: &ProxyOverride,
) -> reqwest::blocking::ClientBuilder {
    match proxy.mode {
        ProxyOverrideMode::Global => apply_network(builder),
        ProxyOverrideMode::Direct => builder.no_proxy(),
        ProxyOverrideMode::System => match system_proxy_url() {
            Some(url) => apply_proxy_url(builder, &url, true),
            None => builder.no_proxy(),
        },
        ProxyOverrideMode::Custom => match normalize_proxy_url(&proxy.custom_proxy) {
            Some(url) => apply_proxy_url(builder, &url, false),
            None => builder.no_proxy(),
        },
    }
}

fn apply_proxy_url(
    builder: reqwest::blocking::ClientBuilder,
    url: &str,
    include_env_no_proxy: bool,
) -> reqwest::blocking::ClientBuilder {
    match reqwest::Proxy::all(url) {
        Ok(proxy) => {
            builder.proxy(proxy.no_proxy(reqwest::NoProxy::from_string(&no_proxy_list(
                include_env_no_proxy,
            ))))
        }
        Err(err) => {
            tracing::warn!(%url, %err, "代理地址无效，已忽略");
            builder.no_proxy()
        }
    }
}

/// 媒体地址的默认 Referer（origin 形式：`scheme://host[:port]/`）。
///
/// 部分 HLS 源 / 分片会 302 到要求 Referer 的第三方 CDN；缺少时会被 CDN
/// 以 403 拒绝。调用方在未显式提供 Referer 时可用播放源 origin 兜底
///（与浏览器跨站请求发送 origin 的行为一致）；实际请求建议走
/// [`media_get_with_redirects`]，按目标 host 自动探测是否需要 Referer。
pub fn media_referer(source_url: &str) -> Option<String> {
    let url = url::Url::parse(source_url.trim()).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let origin = url.origin();
    if !origin.is_tuple() {
        return None;
    }
    Some(format!("{}/", origin.ascii_serialization()))
}

/// 媒体重定向目标的 Referer 策略缓存：host → 是否需要 Referer。
///
/// 同一 CDN 的每个分片都会走同一跳转规则，缓存后只需首个请求探测一次，
/// 避免每个分片都多一次 403 重试。内部用 `Arc<Mutex<..>>`，可跨线程共享。
#[derive(Debug, Clone, Default)]
pub struct MediaRefererCache {
    hosts: Arc<Mutex<HashMap<String, bool>>>,
}

impl MediaRefererCache {
    pub fn new() -> Self {
        Self::default()
    }

    fn get(&self, host: &str) -> Option<bool> {
        self.hosts
            .lock()
            .ok()
            .and_then(|map| map.get(host).copied())
    }

    fn set(&self, host: &str, needs_referer: bool) {
        if let Ok(mut map) = self.hosts.lock() {
            map.insert(host.to_string(), needs_referer);
        }
    }
}

const MAX_MEDIA_REDIRECTS: usize = 10;

fn is_media_redirect(status: reqwest::StatusCode) -> bool {
    matches!(status.as_u16(), 301 | 302 | 303 | 307 | 308)
}

/// 手动跟随重定向的媒体 GET 请求（调用方 client 必须设置 `redirect::Policy::none()`）。
///
/// 背景：部分源站分片会 302 到第三方 CDN，但节点策略互相冲突：有的要求
/// Referer（如 koyoo，缺了返回 403），有的带任何 Referer 都 403（如 nxin）。
/// reqwest 默认重定向在同一协议会自动覆盖 Referer，在 HTTPS→HTTP 降级又会丢掉
/// Referer，两边都不对。这里改为手动跟随：
/// - 初始请求不放 Referer（除非调用方 headers 显式指定）；
/// - 目标 host 首次访问时先按首选方式请求，若 403 则切换（带上一跳 URL 作为
///   Referer / 去掉 Referer）重试一次，并按 host 记住结果；
/// - 已缓存的 host 直接按结论请求，不再重复试错。
pub fn media_get_with_redirects(
    client: &reqwest::blocking::Client,
    url: &str,
    headers: &[(String, String)],
    range: Option<&str>,
    timeout: Option<Duration>,
    referer_cache: &MediaRefererCache,
) -> Result<reqwest::blocking::Response, String> {
    let explicit_referer = headers
        .iter()
        .find(|(key, value)| {
            key.trim().eq_ignore_ascii_case("referer") && !value.trim().is_empty()
        })
        .map(|(_, value)| value.trim().to_string());

    let mut current = url::Url::parse(url.trim()).map_err(|e| format!("无效的 URL: {e}"))?;
    if !matches!(current.scheme(), "http" | "https") {
        return Err(format!("不支持的 URL 协议: {}", current.scheme()));
    }
    let mut previous: Option<String> = None;

    for _ in 0..=MAX_MEDIA_REDIRECTS {
        let current_text = current.to_string();
        let host = current.host_str().unwrap_or_default().to_ascii_lowercase();
        // 跳转目标的候选 Referer：显式请求头 > 上一跳 URL > 当前 URL origin。
        let candidate = explicit_referer.clone().or_else(|| previous.clone()).or_else(|| {
            media_referer(&current_text)
        });

        // 未缓存时：有显式 Referer 先带着试；否则先不带，403 再补。
        let mut used_referer = match referer_cache.get(&host) {
            Some(value) => value,
            None => explicit_referer.is_some(),
        };
        let first_referer = if used_referer {
            candidate.clone()
        } else {
            None
        };
        let mut response =
            send_media_hop(client, &current_text, headers, range, timeout, first_referer.as_deref())?;

        if response.status().as_u16() == 403 {
            // 切换另一种 Referer 策略重试一次：带→不带，或 不带→带候选 Referer。
            let alternate = if used_referer {
                Some(None)
            } else {
                candidate.as_deref().map(Some)
            };
            if let Some(alt) = alternate {
                let alt_used = alt.is_some();
                let second =
                    send_media_hop(client, &current_text, headers, range, timeout, alt)?;
                if second.status().as_u16() != 403 || used_referer {
                    response = second;
                    used_referer = alt_used;
                }
            }
        }

        if !is_media_redirect(response.status()) {
            referer_cache.set(&host, used_referer);
            return Ok(response);
        }

        let location = response
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|value| value.to_str().ok())
            .map(str::to_string);
        let Some(location) = location else {
            return Ok(response);
        };
        let next = current
            .join(location.trim())
            .map_err(|e| format!("重定向地址无效({location}): {e}"))?;
        if !matches!(next.scheme(), "http" | "https") {
            return Err(format!("不支持的重定向协议: {}", next.scheme()));
        }
        previous = Some(current_text);
        current = next;
    }

    Err(format!("重定向次数过多: {url}"))
}

fn send_media_hop(
    client: &reqwest::blocking::Client,
    url: &str,
    headers: &[(String, String)],
    range: Option<&str>,
    timeout: Option<Duration>,
    referer: Option<&str>,
) -> Result<reqwest::blocking::Response, String> {
    let mut request = client.get(url);
    if let Some(timeout) = timeout {
        request = request.timeout(timeout);
    }
    for (key, value) in headers {
        let key = key.trim();
        let value = value.trim();
        if key.is_empty() || value.is_empty() || key.eq_ignore_ascii_case("referer") {
            continue;
        }
        request = request.header(key, value);
    }
    if let Some(referer) = referer.filter(|value| !value.trim().is_empty()) {
        request = request.header(reqwest::header::REFERER, referer.trim());
    }
    if let Some(range) = range.filter(|value| !value.trim().is_empty()) {
        request = request.header(reqwest::header::RANGE, range.trim());
    }
    request.send().map_err(|e| format!("{url}: {e}"))
}

/// 兼容旧调用：等同 [`apply_network`]。
pub fn apply_system_proxy(
    builder: reqwest::blocking::ClientBuilder,
) -> reqwest::blocking::ClientBuilder {
    apply_network(builder)
}

/* ---------------- GitHub 国内镜像 ---------------- */

/// 是否 GitHub 域名（github.com 及其子域、githubusercontent.com 及其子域）。
pub fn is_github_url(raw: &str) -> bool {
    let Ok(url) = url::Url::parse(raw.trim()) else {
        return false;
    };
    if !matches!(url.scheme(), "http" | "https") {
        return false;
    }
    let Some(host) = url.host_str() else {
        return false;
    };
    let host = host.to_ascii_lowercase();
    host == "github.com"
        || host.ends_with(".github.com")
        || host == "githubusercontent.com"
        || host.ends_with(".githubusercontent.com")
}

fn github_candidates(url: &str) -> Vec<String> {
    if !is_github_url(url) {
        return vec![url.to_string()];
    }
    let prefix = selected_github_mirror_prefix();
    // 选中线路优先；失败后回退 GitHub 直连（下载仍由 SHA-256 / 签名保证内容正确）。
    vec![format!("{prefix}{url}"), url.to_string()]
}

/// 按当前设置返回请求候选地址。
///
/// 开启 GitHub 国内代理（独立开关）且目标为 GitHub 域名时展开为
/// 「镜像 1 → 镜像 2 → 直连」；关闭或非 GitHub 地址只返回原地址。
pub fn candidate_urls(url: &str) -> Vec<String> {
    let trimmed = url.trim();
    if config().github_proxy {
        github_candidates(trimmed)
    } else {
        vec![trimmed.to_string()]
    }
}

/// 当前设置下首个应请求的地址（开启 GitHub 国内代理且为 GitHub 地址时返回第一个镜像，
/// 其余原样返回）。
pub fn rewrite_github_url(url: &str) -> String {
    let trimmed = url.trim();
    candidate_urls(trimmed)
        .into_iter()
        .next()
        .unwrap_or_else(|| trimmed.to_string())
}

/// 是否指向某个内置 GitHub 国内镜像域名（用于 curl 等需要显式绕过代理的场景）。
pub fn is_github_mirror_url(raw: &str) -> bool {
    let Ok(url) = url::Url::parse(raw.trim()) else {
        return false;
    };
    let Some(host) = url.host_str() else {
        return false;
    };
    GITHUB_MIRRORS.iter().any(|mirror| {
        url::Url::parse(mirror.prefix)
            .ok()
            .and_then(|parsed| parsed.host_str().map(str::to_string))
            .map(|mirror_host| mirror_host.eq_ignore_ascii_case(host))
            .unwrap_or(false)
    })
}

/// 判断地址是否指向本机（本地文件 / 回环 HTTP），这类地址不应套用代理。
pub fn is_local_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with("file://") {
        return true;
    }
    let Ok(url) = url::Url::parse(trimmed) else {
        // 本地路径（Windows 盘符 / Unix 路径）视为本地
        return true;
    };
    if !matches!(url.scheme(), "http" | "https") {
        return true;
    }
    let Some(host) = url.host_str() else {
        return true;
    };
    let host = host
        .trim_matches(|c| c == '[' || c == ']')
        .to_ascii_lowercase();
    if host == "localhost"
        || host.ends_with(".localhost")
        || host == "0.0.0.0"
        || host == "::1"
    {
        return true;
    }
    host.parse::<std::net::Ipv4Addr>()
        .map(|ip| ip.is_loopback())
        .unwrap_or(false)
}

/* ---------------- GitHub 线路测速 ---------------- */

/// 测速目标：官方仓库里约 76KB 的文本（raw.githubusercontent.com 可被各镜像代理）。
const SPEED_TEST_TARGET: &str =
    "https://raw.githubusercontent.com/q310550690/VBox/main/Cargo.lock";
const SPEED_TEST_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const SPEED_TEST_TIMEOUT: Duration = Duration::from_secs(12);

/// 一条 GitHub 国内线路的测速结果。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GithubProxyTestResult {
    pub id: String,
    pub name: String,
    pub prefix: String,
    pub ok: bool,
    /// 首字节耗时（毫秒）
    pub latency_ms: u64,
    /// 总耗时（毫秒）
    pub total_ms: u64,
    /// 下载阶段估算速度（KB/s）
    pub speed_kbps: f64,
    /// 下载字节数
    pub size_bytes: u64,
    pub error: Option<String>,
}

fn failed_result(mirror: GithubMirrorInfo, started: Instant, error: String) -> GithubProxyTestResult {
    GithubProxyTestResult {
        id: mirror.id.to_string(),
        name: mirror.name.to_string(),
        prefix: mirror.prefix.to_string(),
        ok: false,
        latency_ms: 0,
        total_ms: started.elapsed().as_millis() as u64,
        speed_kbps: 0.0,
        size_bytes: 0,
        error: Some(error),
    }
}

fn test_one_mirror(mirror: GithubMirrorInfo, test_url: &str) -> GithubProxyTestResult {
    let started = Instant::now();
    let builder = reqwest::blocking::Client::builder()
        // 镜像本身在国内直连，测速不应被系统 / 自定义代理影响。
        .no_proxy()
        .connect_timeout(SPEED_TEST_CONNECT_TIMEOUT)
        .timeout(SPEED_TEST_TIMEOUT)
        .user_agent(concat!("VBox/", env!("CARGO_PKG_VERSION"), " github-proxy-test"));
    let client = match builder.build() {
        Ok(client) => client,
        Err(err) => {
            return failed_result(mirror, started, format!("创建测速客户端失败: {err}"));
        }
    };
    let url = format!("{}{test_url}", mirror.prefix);
    let response = match client.get(&url).send() {
        Ok(response) => response,
        Err(err) if err.is_timeout() => {
            return failed_result(mirror, started, "请求超时".to_string());
        }
        Err(err) if err.is_connect() => {
            return failed_result(mirror, started, "连接失败或超时".to_string());
        }
        Err(_) => return failed_result(mirror, started, "请求失败".to_string()),
    };
    let latency_ms = started.elapsed().as_millis() as u64;
    let status = response.status();
    if !status.is_success() {
        return failed_result(mirror, started, format!("HTTP {}", status.as_u16()));
    }
    let bytes = match response.bytes() {
        Ok(bytes) => bytes,
        Err(err) if err.is_timeout() => {
            return failed_result(mirror, started, "读取响应超时".to_string());
        }
        Err(err) => return failed_result(mirror, started, format!("读取响应失败: {err}")),
    };
    let total_ms = (started.elapsed().as_millis() as u64).max(1);
    if bytes.len() < 1024 || !String::from_utf8_lossy(&bytes).contains("vbox_core") {
        return GithubProxyTestResult {
            id: mirror.id.to_string(),
            name: mirror.name.to_string(),
            prefix: mirror.prefix.to_string(),
            ok: false,
            latency_ms,
            total_ms,
            speed_kbps: 0.0,
            size_bytes: bytes.len() as u64,
            error: Some("返回内容不是目标文件（线路可能返回了错误页）".to_string()),
        };
    }
    // 用总耗时估算整体吞吐（小文件下载阶段只有几毫秒，单算下载阶段会严重虚高）。
    let speed_kbps = ((bytes.len() as f64 / 1024.0) / (total_ms as f64 / 1000.0) * 100.0).round() / 100.0;
    GithubProxyTestResult {
        id: mirror.id.to_string(),
        name: mirror.name.to_string(),
        prefix: mirror.prefix.to_string(),
        ok: true,
        latency_ms,
        total_ms,
        speed_kbps,
        size_bytes: bytes.len() as u64,
        error: None,
    }
}

/// 并发测试全部内置 GitHub 国内线路：返回顺序与 [`GITHUB_MIRRORS`] 一致。
pub fn test_github_mirrors() -> Vec<GithubProxyTestResult> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let test_url = format!("{SPEED_TEST_TARGET}?vbox_speed_test={stamp}");
    std::thread::scope(|scope| {
        let handles: Vec<_> = GITHUB_MIRRORS
            .iter()
            .map(|mirror| {
                let mirror = *mirror;
                let test_url = test_url.clone();
                scope.spawn(move || (mirror, test_one_mirror(mirror, &test_url)))
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| match handle.join() {
                Ok((_, result)) => result,
                Err(_) => GithubProxyTestResult {
                    id: String::new(),
                    name: String::new(),
                    prefix: String::new(),
                    ok: false,
                    latency_ms: 0,
                    total_ms: 0,
                    speed_kbps: 0.0,
                    size_bytes: 0,
                    error: Some("测速线程异常".to_string()),
                },
            })
            .collect()
    })
}

/* ---------------- 子进程代理环境变量 ---------------- */

const PROXY_ENV_KEYS: [&str; 8] = [
    "HTTP_PROXY",
    "http_proxy",
    "HTTPS_PROXY",
    "https_proxy",
    "ALL_PROXY",
    "all_proxy",
    "NO_PROXY",
    "no_proxy",
];

/// 为子进程设置与当前网络模式一致的代理环境变量。
///
/// 直连 / GitHub 模式会移除继承的代理环境变量，避免 Node / Python / curl 等继续走旧代理。
pub fn apply_process_env(command: &mut std::process::Command) {
    for key in PROXY_ENV_KEYS {
        command.env_remove(key);
    }
    let Some(proxy) = active_proxy_url() else {
        return;
    };
    for key in [
        "HTTP_PROXY",
        "http_proxy",
        "HTTPS_PROXY",
        "https_proxy",
        "ALL_PROXY",
        "all_proxy",
    ] {
        command.env(key, &proxy);
    }
    command.env("NO_PROXY", LOOPBACK_NO_PROXY);
    command.env("no_proxy", LOOPBACK_NO_PROXY);
}

#[cfg(windows)]
fn windows_registry_proxy() -> Option<String> {
    let enabled = reg_value("ProxyEnable")?;
    let enabled = enabled.trim();
    // REG_DWORD 输出 `0x1`；部分系统输出 `1`
    if enabled != "0x1" && enabled != "1" {
        return None;
    }
    let server = reg_value("ProxyServer")?;
    parse_proxy_server(&server)
}

#[cfg(not(windows))]
fn windows_registry_proxy() -> Option<String> {
    None
}

/// 读取 `HKCU\...\Internet Settings` 下某个值（通过 `reg query`，只在探测系统代理时执行）。
#[cfg(windows)]
fn reg_value(name: &str) -> Option<String> {
    use std::process::Command;
    let mut command = Command::new("reg");
    crate::hide_console(&mut command);
    let output = command
        .args([
            "query",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings",
            "/v",
            name,
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    for line in text.lines() {
        let line = line.trim();
        let Some(rest) = line.strip_prefix(name) else {
            continue;
        };
        let rest = rest.trim_start();
        let mut parts = rest.splitn(2, char::is_whitespace);
        let _kind = parts.next()?;
        let value = parts.next()?.trim();
        if !value.is_empty() {
            return Some(value.to_string());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_proxy_url_accepts_host_port_and_http() {
        assert_eq!(
            normalize_proxy_url("127.0.0.1:7897").as_deref(),
            Some("http://127.0.0.1:7897")
        );
        assert_eq!(
            normalize_proxy_url("http://127.0.0.1:7897/").as_deref(),
            Some("http://127.0.0.1:7897")
        );
        assert_eq!(
            normalize_proxy_url("https://proxy.example:8443").as_deref(),
            Some("https://proxy.example:8443")
        );
    }

    #[test]
    fn media_referer_uses_source_origin() {
        assert_eq!(
            media_referer("https://jimaoys96.com/public/playback/x/smart.m3u8").as_deref(),
            Some("https://jimaoys96.com/")
        );
        assert_eq!(
            media_referer("http://cdn.example:8080/a/b.ts?x=1").as_deref(),
            Some("http://cdn.example:8080/")
        );
        assert_eq!(
            media_referer("https://cdn.example/seg.ts?hash=1").as_deref(),
            Some("https://cdn.example/")
        );
        assert_eq!(media_referer("not a url"), None);
        assert_eq!(media_referer("ftp://example.com/a.ts"), None);
    }

    #[test]
    fn media_get_adapts_referer_across_redirects() {
        use std::io::Read as _;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tiny_http::{Header, Response, Server, StatusCode};

        let client = reqwest::blocking::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        let headers: Vec<(String, String)> = Vec::new();

        // 1) 目标 host 要求 Referer：首个分片 403 后带上一跳 URL 重试成功并缓存策略；
        //    第二个分片直接带 Referer，不再产生 403。
        let server = Server::http("127.0.0.1:0").unwrap();
        let addr = server.server_addr().to_ip().unwrap();
        let forbidden = Arc::new(AtomicUsize::new(0));
        let forbidden_thread = Arc::clone(&forbidden);
        let handle = std::thread::spawn(move || {
            for req in server.incoming_requests().take(5) {
                let has_referer = req
                    .headers()
                    .iter()
                    .any(|header| header.field.equiv("Referer"));
                let response = if req.url().starts_with("/seg") {
                    let location = format!("http://{addr}/target.ts");
                    Response::from_string("")
                        .with_status_code(StatusCode(302))
                        .with_header(
                            Header::from_bytes(&b"Location"[..], location.as_bytes()).unwrap(),
                        )
                } else if has_referer {
                    Response::from_string("ok")
                } else {
                    forbidden_thread.fetch_add(1, Ordering::SeqCst);
                    Response::from_string("forbidden").with_status_code(StatusCode(403))
                };
                let _ = req.respond(response);
            }
        });
        let cache = MediaRefererCache::new();
        for index in 0..2 {
            let url = format!("http://{addr}/seg{index}.ts");
            let mut response = media_get_with_redirects(
                &client, &url, &headers, None, None, &cache,
            )
            .expect("需要 Referer 的重定向应成功");
            let mut body = String::new();
            response.read_to_string(&mut body).unwrap();
            assert_eq!(body, "ok");
        }
        handle.join().unwrap();
        assert_eq!(forbidden.load(Ordering::SeqCst), 1);

        // 2) 目标 host 拒绝任何 Referer：直接不带 Referer 成功，且缓存该策略。
        let server = Server::http("127.0.0.1:0").unwrap();
        let addr = server.server_addr().to_ip().unwrap();
        let handle = std::thread::spawn(move || {
            for req in server.incoming_requests().take(4) {
                let has_referer = req
                    .headers()
                    .iter()
                    .any(|header| header.field.equiv("Referer"));
                let response = if req.url().starts_with("/seg") {
                    let location = format!("http://{addr}/target.ts");
                    Response::from_string("")
                        .with_status_code(StatusCode(302))
                        .with_header(
                            Header::from_bytes(&b"Location"[..], location.as_bytes()).unwrap(),
                        )
                } else if has_referer {
                    Response::from_string("forbidden").with_status_code(StatusCode(403))
                } else {
                    Response::from_string("ok")
                };
                let _ = req.respond(response);
            }
        });
        let cache = MediaRefererCache::new();
        for index in 0..2 {
            let url = format!("http://{addr}/seg{index}.ts");
            let mut response = media_get_with_redirects(
                &client, &url, &headers, None, None, &cache,
            )
            .expect("拒绝 Referer 的重定向应成功");
            let mut body = String::new();
            response.read_to_string(&mut body).unwrap();
            assert_eq!(body, "ok");
        }
        handle.join().unwrap();
    }

    #[test]
    fn normalize_proxy_url_rejects_socks_and_empty() {
        assert_eq!(normalize_proxy_url(""), None);
        assert_eq!(normalize_proxy_url("   "), None);
        assert_eq!(normalize_proxy_url("socks5://127.0.0.1:1080"), None);
        assert_eq!(normalize_proxy_url("socks=127.0.0.1:1080"), None);
    }

    #[test]
    fn parse_proxy_server_prefers_https_entry() {
        assert_eq!(
            parse_proxy_server("http=127.0.0.1:8080;https=127.0.0.1:7897").as_deref(),
            Some("http://127.0.0.1:7897")
        );
        assert_eq!(
            parse_proxy_server("127.0.0.1:7897").as_deref(),
            Some("http://127.0.0.1:7897")
        );
        assert_eq!(
            parse_proxy_server("http://127.0.0.1:7897").as_deref(),
            Some("http://127.0.0.1:7897")
        );
    }

    #[test]
    fn parse_proxy_server_skips_socks_only() {
        assert_eq!(parse_proxy_server("socks=127.0.0.1:1080"), None);
        assert_eq!(
            parse_proxy_server("socks5=127.0.0.1:1080;ftp=1.2.3.4:21"),
            None
        );
    }

    #[test]
    fn github_url_detection_covers_core_domains_only() {
        assert!(is_github_url("https://github.com/q310550690/VBox"));
        assert!(is_github_url(
            "https://raw.githubusercontent.com/q310550690/VBox-plugins/main/catalog/index.json"
        ));
        assert!(is_github_url("https://api.github.com/repos/a/b"));
        assert!(is_github_url(
            "https://objects.githubusercontent.com/github-production-release-asset/x"
        ));
        assert!(!is_github_url("https://github.com.evil.example/a"));
        assert!(!is_github_url("https://notgithub.com/a"));
        assert!(!is_github_url("https://example.com/github.com/a"));
        assert!(!is_github_url("ftp://github.com/a"));
    }

    #[test]
    fn github_candidates_rewrite_to_selected_mirror_and_keep_direct_fallback() {
        assert_eq!(github_mirror_prefix("gh-proxy"), "https://gh-proxy.com/");
        assert_eq!(github_mirror_prefix("fastgit"), "https://fastgit.cc/");
        assert_eq!(github_mirror_prefix("unknown"), "https://gh-proxy.com/");

        let url = "https://github.com/q310550690/VBox/releases/latest/download/latest.json";
        let items = github_candidates(url);
        let prefix = selected_github_mirror_prefix();
        assert_eq!(items, vec![format!("{prefix}{url}"), url.to_string()]);

        let raw = "https://raw.githubusercontent.com/q310550690/VBox-plugins/main/catalog/index.json";
        let first = github_candidates(raw).into_iter().next().unwrap();
        assert_eq!(first, format!("{prefix}{raw}"));

        let other = "https://example.com/a.zip";
        assert_eq!(github_candidates(other), vec![other.to_string()]);
    }

    #[test]
    fn local_url_detection() {
        assert!(is_local_url(""));
        assert!(is_local_url("file:///tmp/a.mp4"));
        assert!(is_local_url("http://127.0.0.1:9978/hls/1/playlist.m3u8"));
        assert!(is_local_url("http://localhost:1420/"));
        assert!(is_local_url("http://[::1]:9978/x"));
        assert!(is_local_url(r"C:\Users\me\video.mp4"));
        assert!(!is_local_url("https://example.com/video.mp4"));
        assert!(!is_local_url("http://192.168.1.10/video.mp4"));
    }

    #[test]
    fn config_normalize_trims_and_normalizes_custom_proxy() {
        let cfg = NetworkConfig {
            mode: NetworkMode::Custom,
            custom_proxy: "  127.0.0.1:7890/ ".to_string(),
            github_proxy: false,
            github_mirror: "unknown".to_string(),
        }
        .normalized();
        assert_eq!(cfg.custom_proxy, "http://127.0.0.1:7890");
        assert!(!cfg.github_proxy);
        assert_eq!(cfg.github_mirror, DEFAULT_GITHUB_MIRROR_ID);
        let encoded = serde_json::to_string(&cfg).unwrap();
        assert!(encoded.contains("\"mode\":\"custom\""));
        assert!(encoded.contains("\"customProxy\":\"http://127.0.0.1:7890\""));
        assert!(encoded.contains("\"githubProxy\":false"));
        assert!(encoded.contains("\"githubMirror\":\"gh-proxy\""));
    }

    #[test]
    fn network_mode_has_only_three_global_modes() {
        assert_eq!(
            serde_json::from_str::<NetworkMode>("\"system\"").unwrap(),
            NetworkMode::System
        );
        assert_eq!(
            serde_json::from_str::<NetworkMode>("\"direct\"").unwrap(),
            NetworkMode::Direct
        );
        assert_eq!(
            serde_json::from_str::<NetworkMode>("\"custom\"").unwrap(),
            NetworkMode::Custom
        );
        assert!(serde_json::from_str::<NetworkMode>("\"github\"").is_err());
    }

    #[test]
    #[ignore = "live: 需要访问 GitHub 镜像"]
    fn live_github_mirror_speed_test() {
        let results = test_github_mirrors();
        for result in &results {
            eprintln!(
                "{} ok={} total={}ms latency={}ms speed={:.2}KB/s error={:?}",
                result.name,
                result.ok,
                result.total_ms,
                result.latency_ms,
                result.speed_kbps,
                result.error
            );
        }
        assert_eq!(results.len(), GITHUB_MIRRORS.len());
        assert!(results.iter().any(|result| result.ok), "至少应有一条线路可用");
    }

    #[test]
    fn mirror_host_bypass_and_detection() {
        assert!(is_github_mirror_url(
            "https://gh-proxy.com/https://github.com/a/b"
        ));
        assert!(is_github_mirror_url(
            "https://ghproxy.net/https://raw.githubusercontent.com/a/b/main/x.json"
        ));
        assert!(!is_github_mirror_url("https://github.com/a/b"));
        let bypass = no_proxy_list(false);
        for mirror in GITHUB_MIRRORS {
            let host = url::Url::parse(mirror.prefix).unwrap().host_str().unwrap().to_string();
            assert!(bypass.contains(&host), "缺镜像绕过: {host}");
        }
        assert!(bypass.contains("127.0.0.1"));
        assert!(GITHUB_MIRRORS.len() >= 4, "应内置多家国内代理");
    }
}
