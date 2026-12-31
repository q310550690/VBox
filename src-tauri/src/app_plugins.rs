// 应用型插件：包校验、本地/网络导入、启停、卸载与总览。
//
// 与原有滤镜资源包（plugins.rs）相互独立：
// - 包目录：<app_data_dir>/extensions/<id>/
// - 数据目录：<app_data_dir>/extensions-data/<id>/
// - 状态文件：<app_data_dir>/extensions.json
//
// 规范见 docs/plugins/spec.md。本模块只负责“安装与管理”，插件页面的 iframe/SDK
// 运行时在后续阶段接入。

use base64::Engine as _;
use cookie_store::CookieStore as CookieStoreImpl;
use semver::{Version, VersionReq};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};
use url::Url;
use vbox_core::net::{ProxyOverride, ProxyOverrideMode};

pub const SDK_VERSION: &str = "1.14.0";

const ROOT_NAME: &str = "extensions";
const DATA_ROOT_NAME: &str = "extensions-data";
const DEV_DATA_ROOT_NAME: &str = "extensions-dev-data";
const STATE_NAME: &str = "extensions.json";
const STATE_VERSION: u32 = 1;

const MAX_PACKAGE_BYTES: u64 = 50 * 1024 * 1024;
const MAX_TOTAL_BYTES: u64 = 200 * 1024 * 1024;
const MAX_ENTRIES: usize = 5000;
const MAX_FILE_BYTES: u64 = 50 * 1024 * 1024;
const MAX_MANIFEST_BYTES: u64 = 128 * 1024;
const MAX_ICON_BYTES: u64 = 1024 * 1024;
const MAX_NAV_ITEMS: usize = 8;
const MAX_NET_HOSTS: usize = 100;
const MAX_COOKIE_BRIDGES: usize = 8;
const MAX_COOKIE_BRIDGE_HOSTS: usize = 16;
const MAX_COOKIE_BRIDGE_NAMES: usize = 32;

/// 官方插件仓库索引：来自 VBox-plugins 仓库 main 分支的 `catalog/index.json`。
pub const OFFICIAL_PLUGIN_REPO_URL: &str =
    "https://raw.githubusercontent.com/q310550690/VBox-plugins/main/catalog/index.json";
const MAX_REPO_INDEX_BYTES: usize = 1024 * 1024;
const MAX_REPO_PLUGINS: usize = 200;
const MAX_REPO_VERSIONS: usize = 50;
const MAX_CUSTOM_REPOS: usize = 5;
const REPO_CONNECT_TIMEOUT_SECS: u64 = 10;
const REPO_TIMEOUT_SECS: u64 = 20;
const MAX_REPO_SUMMARY_CHARS: usize = 300;
const MAX_REPO_CATEGORIES: usize = 6;
const MAX_REPO_CATEGORY_CHARS: usize = 24;
const MAX_REPO_URL_CHARS: usize = 2048;

const PERMISSIONS: &[&str] = &["net", "media", "player", "download", "filters", "storage", "auth", "files", "library"];

/// 全年龄分级（默认，不需要声明）。
const RATING_G: &str = "G";
/// 仅显式声明 R18 的插件需要「显示 R18 插件」开关放行。
const RATING_R18: &str = "R18";

/// 明确不允许出现在插件包里的可执行文件 / 原生库 / 安装脚本后缀。
const BLOCKED_EXTENSIONS: &[&str] = &[
    "exe", "dll", "so", "dylib", "node", "msi", "msp", "com", "scr", "cpl", "msc", "bat", "cmd",
    "ps1", "psm1", "psd1", "sh", "bash", "zsh", "fish", "vbs", "vbe", "jse", "ws", "wsf", "wsh",
    "hta", "lnk", "reg", "jar", "class", "app", "dmg", "pkg", "deb", "rpm", "apk", "ipa", "bin",
    "elf", "sys", "drv",
];

/* ---------------- 清单与输出结构 ---------------- */

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ExtManifest {
    #[serde(default)]
    manifest_version: u32,
    #[serde(default)]
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    sdk: String,
    #[serde(default)]
    entry: String,
    #[serde(default)]
    icon: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    author: Option<ExtAuthor>,
    #[serde(default)]
    homepage: Option<String>,
    #[serde(default)]
    license: Option<String>,
    /// 插件分级：G（全年龄，默认）/ R18。
    #[serde(default = "default_rating")]
    rating: String,
    #[serde(default)]
    permissions: Vec<String>,
    #[serde(default)]
    net: Vec<String>,
    #[serde(default)]
    contributes: ExtContributes,
    /// 登录态 Cookie 的宿主受控桥接规则（需同时声明 `auth` 权限）。
    #[serde(default)]
    auth: Option<ExtAuthConfig>,
    /// 仅开发模式使用：本地 Vite 等开发服务器地址。可被 VBox 中登记的地址覆盖。
    #[serde(default)]
    dev: Option<ExtDevConfig>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ExtAuthConfig {
    #[serde(default)]
    cookie_bridge: Vec<ExtCookieBridge>,
}

/// 把 `from` 域下由 `auth.openLogin` 写入宿主隔离容器的 Cookie，
/// 仅转发给命中 `to` 白名单的目标主机；`names` 为空表示该来源域的全部 Cookie。
/// 出口始终由宿主注入，插件 JS 无法读取或伪造 Cookie。
#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ExtCookieBridge {
    #[serde(default)]
    from: String,
    #[serde(default)]
    to: Vec<String>,
    #[serde(default)]
    names: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ExtDevConfig {
    #[serde(default)]
    url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ExtAuthor {
    #[serde(default)]
    name: String,
    #[serde(default)]
    url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ExtContributes {
    #[serde(default)]
    nav: Vec<ExtNav>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExtNav {
    #[serde(default)]
    id: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    icon: Option<String>,
    #[serde(default)]
    page: String,
    #[serde(default = "default_nav_order")]
    order: i64,
}

fn default_nav_order() -> i64 {
    100
}

fn default_rating() -> String {
    RATING_G.to_string()
}

impl Default for ExtNav {
    fn default() -> Self {
        Self {
            id: String::new(),
            title: String::new(),
            icon: None,
            page: String::new(),
            order: default_nav_order(),
        }
    }
}

impl ExtManifest {
    fn cookie_bridge(&self) -> &[ExtCookieBridge] {
        self.auth
            .as_ref()
            .map(|auth| auth.cookie_bridge.as_slice())
            .unwrap_or(&[])
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ExtDetails {
    id: String,
    name: String,
    version: String,
    sdk: String,
    entry: String,
    /// 图标已转成 data URL（data:image/png;base64,...）。
    icon: Option<String>,
    description: String,
    author: String,
    author_url: String,
    homepage: String,
    license: String,
    rating: String,
    permissions: Vec<String>,
    net: Vec<String>,
    nav: Vec<ExtNav>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtPluginInfo {
    #[serde(flatten)]
    details: ExtDetails,
    enabled: bool,
    installed_at: u64,
    /// "local" 或安装来源 URL。
    source: String,
    /// 插件级代理模式：global / direct / system / custom。
    proxy_mode: ProxyOverrideMode,
    custom_proxy: String,
    /// 用户手动禁用的权限（清单声明但当前不生效）。
    disabled_permissions: Vec<String>,
    /// 当前实际生效的权限（= permissions - disabledPermissions）。
    effective_permissions: Vec<String>,
    /// 当前分级开关是否允许该插件（G 恒为 true）。
    rating_allowed: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtPreview {
    /// 提交 / 取消这次导入时使用的临时令牌。
    token: String,
    #[serde(flatten)]
    details: ExtDetails,
    size: u64,
    is_update: bool,
    is_downgrade: bool,
    old_version: Option<String>,
    /// 相对已安装版本的“新增”权限（全新安装时为空，页面应展示全部 permissions）。
    added_permissions: Vec<String>,
    /// 相对已安装版本的新增主机白名单（全新安装时为空）。
    added_net: Vec<String>,
    source: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtPickedFile {
    path: String,
    name: String,
    size: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtFileFilter {
    #[serde(default)]
    name: String,
    #[serde(default)]
    extensions: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ExtFilePickOptions {
    title: Option<String>,
    filters: Option<Vec<ExtFileFilter>>,
    multiple: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtOverview {
    root: String,
    data_root: String,
    sdk_version: String,
    /// 启动时设置了 VBOX_DISABLE_APP_PLUGINS=1（安全模式）。
    disabled: bool,
    last_error: String,
    /// 当前是否显示 R18 插件（关闭时隐藏 R18 插件）。
    /// 旧版本字段 `allowedRatings` 反序列化时会被忽略，默认关闭。
    show_r18: bool,
    plugins: Vec<ExtPluginInfo>,
}

/* ---------------- 插件仓库索引 ---------------- */

/// 插件仓库索引中的一个版本（已校验、规范化）。字段仅用于列表预览，安装仍以包内 plugin.json 为准。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtRepoVersionInfo {
    version: String,
    sdk: String,
    download: String,
    sha256: String,
    size: Option<u64>,
    published_at: Option<String>,
    rating: String,
    permissions: Vec<String>,
    net: Vec<String>,
}

/// 插件仓库列表里的插件条目（已与当前宿主 SDK 与已安装版本合并）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtRepoPluginInfo {
    id: String,
    name: String,
    summary: String,
    icon: Option<String>,
    homepage: Option<String>,
    /// 索引声明的全部版本，按版本号降序。
    versions: Vec<ExtRepoVersionInfo>,
    /// 当前宿主 SDK 兼容的最新版本；没有兼容版本时为 None。
    latest: Option<ExtRepoVersionInfo>,
    installed_version: Option<String>,
    update_available: bool,
    /// 仓库索引声明为隐藏条目：不在插件市场列表展示，但仍参与更新检测与下载安装。
    hidden: bool,
    /// 插件分类标签（用于插件中心分类筛选，可省略）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    categories: Vec<String>,
    /// 所属仓库索引地址。
    source: String,
    official: bool,
}

/// 一个插件仓库索引的读取结果；失败时 plugins 为空，error 给出原因。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtRepoEntry {
    url: String,
    official: bool,
    error: Option<String>,
    plugins: Vec<ExtRepoPluginInfo>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtRepoOverview {
    repos: Vec<ExtRepoEntry>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct RepoIndexRaw {
    #[serde(default)]
    schema_version: u32,
    #[serde(default)]
    plugins: Vec<RepoPluginRaw>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct RepoPluginRaw {
    #[serde(default)]
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    summary: String,
    #[serde(default)]
    categories: Vec<String>,
    #[serde(default)]
    icon: Option<String>,
    #[serde(default)]
    order: Option<i64>,
    #[serde(default)]
    homepage: Option<String>,
    /// 可选隐藏标记：true 时不在插件市场列表展示（例如仅供开发者模式安装的能力演示）。
    #[serde(default)]
    hidden: bool,
    #[serde(default)]
    versions: Vec<RepoVersionRaw>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct RepoVersionRaw {
    #[serde(default)]
    version: String,
    #[serde(default)]
    sdk: String,
    #[serde(default)]
    download: String,
    #[serde(default)]
    sha256: String,
    #[serde(default)]
    size: Option<u64>,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    rating: Option<String>,
    #[serde(default)]
    permissions: Vec<String>,
    #[serde(default)]
    net: Vec<String>,
}

struct RepoVersionCatalog {
    info: ExtRepoVersionInfo,
    parsed: Version,
    sdk: VersionReq,
}

struct RepoPluginCatalog {
    id: String,
    name: String,
    summary: String,
    categories: Vec<String>,
    icon: Option<String>,
    order: i64,
    homepage: Option<String>,
    hidden: bool,
    versions: Vec<RepoVersionCatalog>,
}

/* ---------------- 持久化状态 ---------------- */

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExtState {
    #[serde(default = "state_version")]
    version: u32,
    #[serde(default)]
    plugins: HashMap<String, ExtStateEntry>,
    /// 开发者模式登记的本地目录（跨重启保留）。
    #[serde(default)]
    dev: Vec<ExtDevStateEntry>,
    /// 用户添加的自定义插件仓库索引地址（官方仓库内置，不在此列表）。
    #[serde(default)]
    repos: Vec<String>,
    /// 是否显示 R18 插件（默认关闭）。
    #[serde(default)]
    show_r18: bool,
}

/// 单个插件的独立设置（持久化在 `extensions.json` 的插件条目里）。
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct ExtPluginSettings {
    #[serde(default)]
    proxy_mode: ProxyOverrideMode,
    #[serde(default)]
    custom_proxy: String,
    #[serde(default)]
    disabled_permissions: Vec<String>,
}

impl ExtPluginSettings {
    fn proxy_override(&self) -> ProxyOverride {
        ProxyOverride {
            mode: self.proxy_mode,
            custom_proxy: self.custom_proxy.clone(),
        }
    }

    fn effective_permissions(&self, declared: &[String]) -> Vec<String> {
        declared
            .iter()
            .filter(|permission| !self.disabled_permissions.iter().any(|item| item == *permission))
            .cloned()
            .collect()
    }

    fn is_permission_disabled(&self, permission: &str) -> bool {
        self.disabled_permissions
            .iter()
            .any(|item| item == permission)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExtStateEntry {
    #[serde(default = "default_true")]
    enabled: bool,
    #[serde(default)]
    installed_at: u64,
    #[serde(default)]
    source: String,
    #[serde(flatten)]
    settings: ExtPluginSettings,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExtDevStateEntry {
    #[serde(default)]
    path: String,
    #[serde(default = "default_true")]
    enabled: bool,
    /// 用户在 VBox 中显式填写的 dev server 地址；为空时回退清单里的 `dev.url`。
    #[serde(default)]
    dev_server: Option<String>,
    #[serde(flatten)]
    settings: ExtPluginSettings,
}

fn state_version() -> u32 {
    STATE_VERSION
}

fn default_true() -> bool {
    true
}

impl Default for ExtState {
    fn default() -> Self {
        Self {
            version: STATE_VERSION,
            plugins: HashMap::new(),
            dev: Vec::new(),
            repos: Vec::new(),
            show_r18: false,
        }
    }
}

impl ExtState {
    fn load(path: &Path) -> Self {
        let Ok(text) = fs::read_to_string(path) else {
            return Self::default();
        };
        let mut state: Self = serde_json::from_str(&text).unwrap_or_default();
        if state.version != STATE_VERSION {
            state = Self::default();
        }
        state
    }

    fn save(&self, path: &Path) -> Result<(), String> {
        let data = serde_json::to_string_pretty(self)
            .map_err(|err| format!("序列化应用插件状态失败: {err}"))?;
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, data)
            .map_err(|err| format!("写入应用插件状态失败({}): {err}", tmp.display()))?;
        match fs::rename(&tmp, path) {
            Ok(()) => Ok(()),
            Err(first) => {
                if fs::remove_file(path).is_ok() && fs::rename(&tmp, path).is_ok() {
                    return Ok(());
                }
                let _ = fs::remove_file(&tmp);
                Err(format!("保存应用插件状态失败: {first}"))
            }
        }
    }
}

/* ---------------- 存储 ---------------- */

pub struct ExtStore {
    root: PathBuf,
    data_root: PathBuf,
    dev_data_root: PathBuf,
    state_path: PathBuf,
    state: Mutex<ExtState>,
    /// 导入令牌 -> 来源（本地 / URL）。确认安装时写入状态。
    sources: Mutex<HashMap<String, String>>,
    runtime: Arc<ExtRuntime>,
}

impl ExtStore {
    pub fn new(data_dir: &Path) -> Self {
        let root = data_dir.join(ROOT_NAME);
        let data_root = data_dir.join(DATA_ROOT_NAME);
        let dev_data_root = data_dir.join(DEV_DATA_ROOT_NAME);
        let _ = fs::create_dir_all(&root);
        let _ = fs::create_dir_all(&data_root);
        let _ = fs::create_dir_all(&dev_data_root);
        let state_path = data_dir.join(STATE_NAME);
        let state = ExtState::load(&state_path);
        let runtime = Arc::new(ExtRuntime::new());
        runtime.set_cookie_roots(data_root.clone(), dev_data_root.clone());
        runtime.set_media_cache_root(data_dir.join("plugin-media-cache"));
        for entry in &state.dev {
            if entry.path.trim().is_empty() {
                continue;
            }
            let key = dev_key_for_path(&entry.path);
            let plugin = load_dev_plugin(
                key,
                PathBuf::from(&entry.path),
                entry.dev_server.clone(),
                entry.enabled,
                entry.settings.clone(),
            );
            runtime.upsert_dev(plugin);
        }
        let store = Self {
            root,
            data_root,
            dev_data_root,
            state_path,
            state: Mutex::new(state),
            sources: Mutex::new(HashMap::new()),
            runtime,
        };
        store.cleanup_staging();
        store
    }

    /// 本地 HTTP 服务与运行时命令共享的会话表。
    pub fn runtime(&self) -> Arc<ExtRuntime> {
        Arc::clone(&self.runtime)
    }

    /// 让 Vite dev server 会话从隔离的本地文档源加载（避免给主本地服务开放同源权限）。
    pub fn set_dev_host_base(&self, base: String) {
        self.runtime.set_dev_host_base(base);
    }

    fn safe_mode() -> bool {
        std::env::var("VBOX_DISABLE_APP_PLUGINS")
            .map(|value| value == "1")
            .unwrap_or(false)
    }

    /// 启动时清理上次异常退出遗留的临时目录/文件，以及卸载残留的回收站目录。
    fn cleanup_staging(&self) {
        for dir in [&self.root, &self.data_root, &self.dev_data_root] {
            let Ok(entries) = fs::read_dir(dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let name = entry.file_name();
                let Some(name) = name.to_str() else {
                    continue;
                };
                if name.starts_with(".staging-")
                    || name.starts_with(".download-")
                    || name.starts_with(".backup-")
                    || name.starts_with(".trash-")
                {
                    let _ = remove_path(&entry.path());
                }
            }
        }
    }

    pub fn overview(&self) -> ExtOverview {
        let safe = Self::safe_mode();
        let state = lock(&self.state).clone();
        let show_r18 = state.show_r18;
        let (plugins, errors) = self.scan_plugins(&state, safe);
        ExtOverview {
            root: self.root.to_string_lossy().into_owned(),
            data_root: self.data_root.to_string_lossy().into_owned(),
            sdk_version: SDK_VERSION.to_string(),
            disabled: safe,
            last_error: errors.join("；"),
            show_r18,
            plugins,
        }
    }

    fn scan_plugins(
        &self,
        state: &ExtState,
        safe_mode: bool,
    ) -> (Vec<ExtPluginInfo>, Vec<String>) {
        let mut plugins = Vec::new();
        let mut errors = Vec::new();
        let show_r18 = state.show_r18;
        let entries = match fs::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(err) => {
                errors.push(format!("读取应用插件目录失败: {err}"));
                return (plugins, errors);
            }
        };
        for entry in entries.flatten() {
            let dir_name = entry.file_name().to_string_lossy().to_string();
            if dir_name.starts_with('.') {
                continue;
            }
            let dir = entry.path();
            // 不跟随目录符号链接，避免把外部目录当成已安装插件。
            match fs::symlink_metadata(&dir) {
                Ok(meta) if meta.is_dir() => {}
                _ => continue,
            }
            match self.read_installed(&dir) {
                Ok((manifest, details)) => {
                    if manifest.id != dir_name {
                        errors.push(format!(
                            "插件目录 {dir_name} 与插件 id {} 不一致",
                            manifest.id
                        ));
                        continue;
                    }
                    let saved = state.plugins.get(&manifest.id);
                    let rating_allowed = !is_r18(&details.rating) || show_r18;
                    let enabled = saved.map(|entry| entry.enabled).unwrap_or(true)
                        && !safe_mode
                        && rating_allowed;
                    let settings = saved.map(|entry| entry.settings.clone()).unwrap_or_default();
                    let effective_permissions = settings.effective_permissions(&details.permissions);
                    plugins.push(ExtPluginInfo {
                        details,
                        enabled,
                        rating_allowed,
                        installed_at: saved.map(|entry| entry.installed_at).unwrap_or(0),
                        source: saved
                            .map(|entry| entry.source.clone())
                            .filter(|source| !source.is_empty())
                            .unwrap_or_else(|| "local".to_string()),
                        proxy_mode: settings.proxy_mode,
                        custom_proxy: settings.custom_proxy.clone(),
                        disabled_permissions: settings.disabled_permissions.clone(),
                        effective_permissions,
                    });
                }
                Err(err) => errors.push(format!("{dir_name}: {err}")),
            }
        }
        plugins.sort_by(|a, b| a.details.id.cmp(&b.details.id));
        (plugins, errors)
    }

    fn read_installed(&self, dir: &Path) -> Result<(ExtManifest, ExtDetails), String> {
        let manifest = read_manifest_from_dir(dir)?;
        let manifest = validate_and_normalize(manifest, Some(dir))?;
        let details = details_from_manifest(&manifest, dir)?;
        Ok((manifest, details))
    }

    fn staging_path(&self, token: &str) -> Result<PathBuf, String> {
        if token.is_empty()
            || token.len() > 64
            || !token
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        {
            return Err("无效的导入令牌".to_string());
        }
        Ok(self.root.join(format!(".staging-{token}")))
    }

    /// 校验并解压本地 `.vboxpkg`，返回待确认的安装信息（不写入最终目录）。
    pub fn import_local_package(&self, path: &Path) -> Result<ExtPreview, String> {
        let is_pkg = path
            .extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| ext.eq_ignore_ascii_case("vboxpkg"))
            .unwrap_or(false);
        if !is_pkg {
            return Err("请选择 .vboxpkg 插件包".to_string());
        }
        self.stage_from_file(path, "local".to_string())
    }

    fn stage_from_file(&self, package_path: &Path, source: String) -> Result<ExtPreview, String> {
        let meta = fs::metadata(package_path)
            .map_err(|err| format!("读取插件包失败: {err}"))?;
        if !meta.is_file() {
            return Err("插件包不是文件".to_string());
        }
        if meta.len() > MAX_PACKAGE_BYTES {
            return Err("插件包不能超过 50 MB".to_string());
        }
        let token = next_token();
        let staging = self.root.join(format!(".staging-{token}"));
        fs::create_dir_all(&staging).map_err(|err| format!("创建导入临时目录失败: {err}"))?;

        let result = (|| -> Result<ExtPreview, String> {
            let manifest = extract_package(package_path, &staging)?;
            let details = details_from_manifest(&manifest, &staging)?;
            self.build_preview(&manifest, details, meta.len(), token.clone(), source.clone())
        })();

        match result {
            Ok(preview) => {
                lock(&self.sources).insert(token, source);
                Ok(preview)
            }
            Err(err) => {
                let _ = remove_path(&staging);
                Err(err)
            }
        }
    }

    fn build_preview(
        &self,
        manifest: &ExtManifest,
        details: ExtDetails,
        size: u64,
        token: String,
        source: String,
    ) -> Result<ExtPreview, String> {
        let target = self.root.join(&manifest.id);
        let is_update = target.is_dir();
        let old = if is_update {
            read_manifest_from_dir(&target).ok()
        } else {
            None
        };
        let old_version = old.as_ref().map(|old| old.version.clone());
        let is_downgrade = match &old {
            Some(old) => match (Version::parse(&manifest.version), Version::parse(&old.version)) {
                (Ok(new), Ok(old)) => new < old,
                _ => false,
            },
            None => false,
        };
        let added_permissions = match &old {
            Some(old) => manifest
                .permissions
                .iter()
                .filter(|permission| !old.permissions.contains(permission))
                .cloned()
                .collect(),
            None => Vec::new(),
        };
        let added_net = match &old {
            Some(old) => {
                let known: HashSet<String> = old
                    .net
                    .iter()
                    .map(|host| host.to_ascii_lowercase())
                    .collect();
                manifest
                    .net
                    .iter()
                    .filter(|host| !known.contains(&host.to_ascii_lowercase()))
                    .cloned()
                    .collect()
            }
            None => Vec::new(),
        };
        Ok(ExtPreview {
            token,
            details,
            size,
            is_update,
            is_downgrade,
            old_version,
            added_permissions,
            added_net,
            source,
        })
    }

    fn cancel_staging(&self, token: &str) -> Result<(), String> {
        let staging = self.staging_path(token)?;
        if staging.exists() {
            remove_path(&staging).map_err(|err| format!("清理导入会话失败: {err}"))?;
        }
        lock(&self.sources).remove(token);
        Ok(())
    }

    fn commit_staging(&self, token: &str) -> Result<(), String> {
        let staging = self.staging_path(token)?;
        if !staging.is_dir() {
            return Err("导入会话已失效，请重新选择插件包".to_string());
        }
        let manifest = match read_manifest_from_dir(&staging)
            .and_then(|manifest| validate_and_normalize(manifest, Some(&staging)))
        {
            Ok(manifest) => manifest,
            Err(err) => {
                let _ = remove_path(&staging);
                lock(&self.sources).remove(token);
                return Err(err);
            }
        };

        let target = self.root.join(&manifest.id);
        let backup = self
            .root
            .join(format!(".backup-{}-{}", manifest.id, next_token()));
        let had_existing = target.exists();
        if had_existing {
            if let Err(err) = fs::rename(&target, &backup) {
                let _ = remove_path(&staging);
                lock(&self.sources).remove(token);
                return Err(format!("备份旧版本失败: {err}"));
            }
        }
        if let Err(err) = fs::rename(&staging, &target) {
            if had_existing {
                let _ = fs::rename(&backup, &target);
            }
            let _ = remove_path(&staging);
            lock(&self.sources).remove(token);
            return Err(format!("安装插件失败: {err}"));
        }

        let installed_at = now_secs();
        let source = lock(&self.sources)
            .remove(token)
            .unwrap_or_else(|| "local".to_string());
        let save_result = {
            let mut state = lock(&self.state);
            let old_state = state.clone();
            state.version = STATE_VERSION;
            state.plugins.insert(
                manifest.id.clone(),
                ExtStateEntry {
                    enabled: true,
                    installed_at,
                    source,
                    settings: ExtPluginSettings::default(),
                },
            );
            match state.save(&self.state_path) {
                Ok(()) => Ok(()),
                Err(err) => {
                    *state = old_state;
                    Err(err)
                }
            }
        };
        if let Err(err) = save_result {
            let _ = remove_path(&target);
            if had_existing {
                let _ = fs::rename(&backup, &target);
            }
            return Err(err);
        }
        if had_existing {
            let _ = remove_path(&backup);
        }
        self.runtime.revoke_installed(&manifest.id);
        Ok(())
    }

    fn set_enabled(&self, id: &str, enabled: bool) -> Result<ExtOverview, String> {
        validate_id(id)?;
        let dir = self.root.join(id);
        match fs::symlink_metadata(&dir) {
            Ok(meta) if meta.is_dir() => {}
            _ => return Err(format!("应用插件不存在: {id}")),
        }
        let manifest = read_manifest_from_dir(&dir)
            .and_then(|manifest| validate_and_normalize(manifest, Some(&dir)))?;
        if manifest.id != id {
            return Err("插件目录与清单 id 不一致".to_string());
        }
        if enabled && !self.rating_allowed(&manifest.rating) {
            return Err(Self::rating_blocked_error(&manifest.rating, "启用"));
        }
        if enabled && Self::safe_mode() {
            return Err(
                "已开启应用插件安全模式（VBOX_DISABLE_APP_PLUGINS=1），本次启动不能启用插件"
                    .to_string(),
            );
        }
        {
            let mut state = lock(&self.state);
            let old_state = state.clone();
            let entry = state
                .plugins
                .entry(id.to_string())
                .or_insert_with(|| ExtStateEntry {
                    enabled: true,
                    installed_at: 0,
                    source: "local".to_string(),
                    settings: ExtPluginSettings::default(),
                });
            entry.enabled = enabled;
            if let Err(err) = state.save(&self.state_path) {
                *state = old_state;
                return Err(err);
            }
        }
        if !enabled {
            self.runtime.revoke_installed(id);
        }
        Ok(self.overview())
    }

    /// 开启/关闭「显示 R18 插件」；关闭时立即断开已打开的 R18 插件会话。
    pub fn set_show_r18(&self, show: bool) -> Result<ExtOverview, String> {
        {
            let mut state = lock(&self.state);
            let old_state = state.clone();
            state.show_r18 = show;
            if let Err(err) = state.save(&self.state_path) {
                *state = old_state;
                return Err(err);
            }
        }
        if !show {
            self.runtime.revoke_disallowed_ratings(false);
        }
        Ok(self.overview())
    }

    fn rating_allowed(&self, rating: &str) -> bool {
        !is_r18(rating) || lock(&self.state).show_r18
    }

    fn rating_blocked_error(_rating: &str, action: &str) -> String {
        format!("R18 插件已隐藏，请先在插件中心开启「显示 R18 插件」后再{action}")
    }

    fn decorate_dev_info(&self, mut info: ExtDevSessionInfo) -> ExtDevSessionInfo {
        let rating_allowed = self.rating_allowed(&info.rating);
        info.rating_allowed = rating_allowed;
        info.enabled = info.enabled && rating_allowed;
        info
    }

    fn dev_rating(&self, key: &str) -> Option<String> {
        let devs = lock(&self.runtime.dev);
        devs.get(key)
            .and_then(|dev| dev.manifest.as_ref())
            .map(|manifest| manifest.rating.clone())
    }

    /// 保存单个已安装插件的独立设置（代理覆盖 + 逐权限启用/禁用）。
    pub fn set_plugin_settings(
        &self,
        id: &str,
        proxy_mode: String,
        custom_proxy: Option<String>,
        disabled_permissions: Vec<String>,
    ) -> Result<ExtOverview, String> {
        validate_id(id)?;
        let dir = self.root.join(id);
        match fs::symlink_metadata(&dir) {
            Ok(meta) if meta.is_dir() => {}
            _ => return Err(format!("应用插件不存在: {id}")),
        }
        let manifest = read_manifest_from_dir(&dir)
            .and_then(|manifest| validate_and_normalize(manifest, Some(&dir)))?;
        if manifest.id != id {
            return Err("插件目录与清单 id 不一致".to_string());
        }
        let existing = lock(&self.state)
            .plugins
            .get(id)
            .map(|entry| entry.settings.clone())
            .unwrap_or_default();
        let next = normalize_plugin_settings(
            &manifest.permissions,
            &proxy_mode,
            custom_proxy.as_deref(),
            &disabled_permissions,
            &existing,
        )?;
        {
            let mut state = lock(&self.state);
            let old_state = state.clone();
            let entry = state.plugins.entry(id.to_string()).or_insert_with(|| ExtStateEntry {
                enabled: true,
                installed_at: 0,
                source: "local".to_string(),
                settings: ExtPluginSettings::default(),
            });
            entry.settings = next.clone();
            if let Err(err) = state.save(&self.state_path) {
                *state = old_state;
                return Err(err);
            }
        }
        self.runtime.update_plugin_settings(id, next);
        Ok(self.overview())
    }

    /// 保存单个开发插件的独立设置。
    pub fn dev_set_plugin_settings(
        &self,
        key: &str,
        proxy_mode: String,
        custom_proxy: Option<String>,
        disabled_permissions: Vec<String>,
    ) -> Result<ExtDevSessionInfo, String> {
        let (declared, existing) = {
            let devs = lock(&self.runtime.dev);
            let dev = devs
                .get(key)
                .ok_or_else(|| "开发插件不存在".to_string())?;
            (
                dev.manifest.as_ref().map(|m| m.permissions.clone()).unwrap_or_default(),
                dev.settings.clone(),
            )
        };
        let next = normalize_plugin_settings(
            &declared,
            &proxy_mode,
            custom_proxy.as_deref(),
            &disabled_permissions,
            &existing,
        )?;
        {
            let mut state = lock(&self.state);
            let old_state = state.clone();
            let entry = state
                .dev
                .iter_mut()
                .find(|entry| dev_key_for_path(&entry.path) == key)
                .ok_or_else(|| "开发插件不存在".to_string())?;
            entry.settings = next.clone();
            if let Err(err) = state.save(&self.state_path) {
                *state = old_state;
                return Err(err);
            }
        }
        self.runtime.update_plugin_settings(key, next);
        let info = lock(&self.runtime.dev)
            .get(key)
            .map(DevPlugin::info)
            .ok_or_else(|| "开发插件不存在".to_string())?;
        Ok(self.decorate_dev_info(info))
    }

    fn uninstall(&self, id: &str) -> Result<ExtOverview, String> {
        validate_id(id)?;
        let target = self.root.join(id);
        let data = self.data_root.join(id);
        let has_target = target.exists();
        let has_data = data.exists();
        let in_state = lock(&self.state).plugins.contains_key(id);
        if !has_target && !has_data && !in_state {
            return Err(format!("应用插件不存在: {id}"));
        }

        let trash_token = next_token();
        let target_trash = self.root.join(format!(".trash-{id}-{trash_token}"));
        let data_trash = self.data_root.join(format!(".trash-{id}-{trash_token}"));
        let mut moved_target = false;
        let mut moved_data = false;
        if has_target {
            fs::rename(&target, &target_trash)
                .map_err(|err| format!("移除插件目录失败: {err}"))?;
            moved_target = true;
        }
        if has_data {
            if let Err(err) = fs::rename(&data, &data_trash) {
                if moved_target {
                    let _ = fs::rename(&target_trash, &target);
                }
                return Err(format!("移除插件数据失败: {err}"));
            }
            moved_data = true;
        }

        let save_result = {
            let mut state = lock(&self.state);
            let old_state = state.clone();
            state.plugins.remove(id);
            let result = state.save(&self.state_path);
            if result.is_err() {
                *state = old_state;
            }
            result
        };
        if let Err(err) = save_result {
            if moved_data {
                let _ = fs::rename(&data_trash, &data);
            }
            if moved_target {
                let _ = fs::rename(&target_trash, &target);
            }
            return Err(err);
        }
        if moved_target {
            let _ = remove_path(&target_trash);
        }
        if moved_data {
            let _ = remove_path(&data_trash);
        }
        self.runtime.revoke_installed(id);
        Ok(self.overview())
    }

    fn download_and_stage(&self, url: &str, sha256: Option<&str>) -> Result<ExtPreview, String> {
        let token = next_token();
        let tmp = self.root.join(format!(".download-{token}.vboxpkg"));
        let result = (|| -> Result<ExtPreview, String> {
            download_to_file(url, sha256, &tmp)?;
            self.stage_from_file(&tmp, url.to_string())
        })();
        let _ = fs::remove_file(&tmp);
        result
    }

    /* ---------------- 插件仓库配置与读取 ---------------- */

    fn add_repo(&self, raw_url: &str) -> Result<(), String> {
        let url = normalize_repo_url(raw_url)?;
        if url == OFFICIAL_PLUGIN_REPO_URL {
            return Err("官方插件库已内置，无需重复添加".to_string());
        }
        let mut state = lock(&self.state);
        if state.repos.iter().any(|known| known == &url) {
            return Err("该插件仓库已经添加".to_string());
        }
        if state.repos.len() >= MAX_CUSTOM_REPOS {
            return Err(format!("自定义插件仓库最多 {MAX_CUSTOM_REPOS} 个"));
        }
        let old_state = state.clone();
        state.repos.push(url);
        if let Err(err) = state.save(&self.state_path) {
            *state = old_state;
            return Err(err);
        }
        Ok(())
    }

    fn remove_repo(&self, raw_url: &str) -> Result<(), String> {
        let url = normalize_repo_url(raw_url)?;
        if url == OFFICIAL_PLUGIN_REPO_URL {
            return Err("官方插件库不能移除".to_string());
        }
        let mut state = lock(&self.state);
        let Some(index) = state.repos.iter().position(|known| known == &url) else {
            return Err("未找到该插件仓库".to_string());
        };
        let old_state = state.clone();
        state.repos.remove(index);
        if let Err(err) = state.save(&self.state_path) {
            *state = old_state;
            return Err(err);
        }
        Ok(())
    }

    fn repo_overview(&self) -> ExtRepoOverview {
        let installed: HashMap<String, String> = self
            .overview()
            .plugins
            .into_iter()
            .map(|plugin| (plugin.details.id.clone(), plugin.details.version.clone()))
            .collect();
        let custom = lock(&self.state).repos.clone();
        let mut sources = Vec::with_capacity(custom.len() + 1);
        sources.push((OFFICIAL_PLUGIN_REPO_URL.to_string(), true));
        for url in custom {
            sources.push((url, false));
        }
        let repos = sources
            .into_iter()
            .map(|(url, official)| {
                let (plugins, error) = match fetch_repo_index_text(&url)
                    .and_then(|text| parse_repo_index_json(&text))
                {
                    Ok(catalog) => {
                        let plugins = catalog
                            .into_iter()
                            .map(|plugin| {
                                let installed_version =
                                    installed.get(&plugin.id).map(String::as_str);
                                repo_plugin_info(plugin, installed_version, &url, official)
                            })
                            .collect();
                        (plugins, None)
                    }
                    Err(err) => (Vec::new(), Some(err)),
                };
                ExtRepoEntry {
                    url,
                    official,
                    error,
                    plugins,
                }
            })
            .collect();
        ExtRepoOverview { repos }
    }
}

/* ---------------- 运行时：会话、静态资源与能力桥 ---------------- */

const DEV_KEY_PREFIX: &str = "dev-";
const MAX_STORAGE_BYTES: usize = 1024 * 1024;
const MAX_STORAGE_KEYS: usize = 200;
const MAX_STORAGE_KEY_CHARS: usize = 128;
const CACHE_FILE_NAME: &str = "playback-cache.json";
const CACHE_FILE_VERSION: u32 = 1;
const MAX_CACHE_ENTRY_BYTES: usize = 1024 * 1024;
const MAX_CACHE_TOTAL_BYTES: usize = 8 * 1024 * 1024;
const MAX_CACHE_ENTRIES: usize = 256;
const MAX_CACHE_KEY_CHARS: usize = 128;
const DEFAULT_CACHE_TTL_SEC: f64 = 86_400.0;
const MIN_CACHE_TTL_SEC: f64 = 60.0;
const MAX_CACHE_TTL_SEC: f64 = 604_800.0;
const MAX_NET_BODY_BYTES: usize = 10 * 1024 * 1024;
const MAX_NET_REDIRECTS: usize = 5;
const SDK_SOURCE: &str = include_str!("plugin_sdk.js");
const CRYPTO_SOURCE: &str = include_str!("plugin_crypto.js");
// 与 Host 前端共用同一份样式源（src/main.ts 直接 import），避免原生与插件两套 UI 漂移。
// 新增的 .vbox-text-tabs* / .vbox-back-top / 空态撑满工具类与视频黑底垫层随这份 UI Kit 注入插件 iframe（视频舞台保持透明以透出 libmpv 挖空画面）。
const UI_KIT_SOURCE: &str = include_str!("../../src/styles/vbox-ui-kit.css");

fn coded_error(code: &str, message: impl Into<String>) -> String {
    format!("{code}: {}", message.into())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtSessionInfo {
    session_id: String,
    key: String,
    plugin_id: String,
    name: String,
    version: String,
    entry: String,
    is_dev: bool,
    /// Vite dev server 会话使用的隔离文档源；目录开发插件为 null。
    dev_base: Option<String>,
    permissions: Vec<String>,
    net: Vec<String>,
    contributes: ExtContributes,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtDevSessionInfo {
    key: String,
    root: String,
    plugin_id: String,
    name: String,
    version: String,
    entry: String,
    /// 清单图标（若目录内图标文件存在）转成 data URL，供设置页展示。
    icon: Option<String>,
    dev_server: Option<String>,
    enabled: bool,
    available: bool,
    error: Option<String>,
    permissions: Vec<String>,
    net: Vec<String>,
    contributes: ExtContributes,
    rating: String,
    rating_allowed: bool,
    proxy_mode: ProxyOverrideMode,
    custom_proxy: String,
    disabled_permissions: Vec<String>,
    effective_permissions: Vec<String>,
}

/* ---------------- 插件 Cookie 容器 ---------------- */

/// 按插件隔离的 Cookie 容器。
///
/// - `net.request` 通过 `cookie_provider` 挂到 reqwest Client 上，响应里的
///   `Set-Cookie` 由 reqwest 自动回调 `set_cookies` 存入，后续请求自动带上
///   `Cookie` 头；插件 JS 无法直接读到明文 Cookie。
/// - 落盘用 `cookie_store` 的 JSON 序列化，并刻意使用
///   `save_incl_expired_and_nonpersistent` + `load_all`，把不带 Expires 的会话
///   Cookie（抖音 sessionid 等）也持久化——否则退出应用就得重新扫码。
/// - 文件权限与网盘凭据一致：Unix 下收紧到 0o600。
#[derive(Debug)]
struct PluginCookieJar {
    store: Mutex<CookieStoreImpl>,
    path: PathBuf,
    dirty: AtomicBool,
}

/// 判断序列化后的单条 Cookie 是否可被 `cookie_store` 解析：
/// 上游偶发返回空 Cookie 名（如 `Set-Cookie: =douyin.com; ...`），保存后会导致
/// 整个 cookies.json 解析失败并清空登录态，加载时需过滤掉这类条目。
fn is_valid_cookie_entry(entry: &Value) -> bool {
    let Some(raw) = entry.get("raw_cookie").and_then(Value::as_str) else {
        return false;
    };
    let Some(first) = raw.split(';').next() else {
        return false;
    };
    let Some((name, _)) = first.split_once('=') else {
        return false;
    };
    let name = name.trim();
    !name.is_empty() && !name.chars().any(|c| c.is_control() || c == ' ' || c == '\t')
}

/// 过滤 cookies.json 数组里的无效 Cookie 条目；没有变化时返回 None。
fn sanitize_cookie_store_json(text: &str) -> Option<String> {
    let mut value: Value = serde_json::from_str(text).ok()?;
    let entries = value.as_array_mut()?;
    let before = entries.len();
    entries.retain(is_valid_cookie_entry);
    if entries.len() == before {
        return None;
    }
    serde_json::to_string(&value).ok()
}

impl PluginCookieJar {
    fn load(path: PathBuf) -> Self {
        let mut rewrite = false;
        let store = match File::open(&path) {
            Ok(mut file) => {
                let mut text = String::new();
                if let Err(err) = file.read_to_string(&mut text) {
                    eprintln!(
                        "[vbox] 插件 Cookie 文件读取失败（{}）: {err}，使用空容器",
                        path.display()
                    );
                    CookieStoreImpl::default()
                } else {
                    match cookie_store::serde::json::load_all(Cursor::new(text.as_bytes())) {
                        Ok(store) => store,
                        Err(err) => match sanitize_cookie_store_json(&text) {
                            Some(clean) => {
                                match cookie_store::serde::json::load_all(
                                    Cursor::new(clean.into_bytes()),
                                ) {
                                    Ok(store) => {
                                        eprintln!(
                                            "[vbox] 插件 Cookie 文件包含无效条目，已忽略（{}）: {err}",
                                            path.display()
                                        );
                                        rewrite = true;
                                        store
                                    }
                                    Err(retry_err) => {
                                        eprintln!(
                                            "[vbox] 插件 Cookie 文件解析失败（{}）: {err}；过滤后仍失败: {retry_err}，使用空容器",
                                            path.display()
                                        );
                                        CookieStoreImpl::default()
                                    }
                                }
                            }
                            None => {
                                eprintln!(
                                    "[vbox] 插件 Cookie 文件解析失败（{}）: {err}，使用空容器",
                                    path.display()
                                );
                                CookieStoreImpl::default()
                            }
                        },
                    }
                }
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => CookieStoreImpl::default(),
            Err(err) => {
                eprintln!(
                    "[vbox] 插件 Cookie 文件读取失败（{}）: {err}，使用空容器",
                    path.display()
                );
                CookieStoreImpl::default()
            }
        };
        let jar = Self {
            store: Mutex::new(store),
            path,
            dirty: AtomicBool::new(rewrite),
        };
        if rewrite {
            jar.flush();
        }
        jar
    }

    /// 把内存容器刷到磁盘。原子替换（写临时文件再 rename），避免中途崩溃写坏。
    fn flush(&self) {
        if !self.dirty.swap(false, Ordering::AcqRel) {
            return;
        }
        if let Some(parent) = self.path.parent() {
            if let Err(err) = fs::create_dir_all(parent) {
                eprintln!("[vbox] 创建插件 Cookie 目录失败: {err}");
                self.dirty.store(true, Ordering::Release);
                return;
            }
        }
        let tmp = self.path.with_extension("cookies.tmp");
        let result = (|| -> io::Result<()> {
            let file = File::create(&tmp)?;
            let mut writer = io::BufWriter::new(file);
            cookie_store::serde::json::save_incl_expired_and_nonpersistent(
                &lock(&self.store),
                &mut writer,
            )
            .map_err(|err| io::Error::other(format!("Cookie 序列化失败: {err}")))?;
            writer.flush()?;
            fs::rename(&tmp, &self.path)
        })();
        if let Err(err) = result {
            eprintln!("[vbox] 保存插件 Cookie 失败: {err}");
            let _ = fs::remove_file(&tmp);
            self.dirty.store(true, Ordering::Release);
        } else {
            restrict_permissions(&self.path);
        }
    }

    /// 取某个 URL 会携带的 Cookie 头（宿主代理请求 / 登录态探测用，不返回插件 JS）。
    fn header_for(&self, url: &Url) -> Option<String> {
        let store = lock(&self.store);
        let text = store
            .get_request_values(url)
            .map(|(name, value)| format!("{name}={value}"))
            .collect::<Vec<_>>()
            .join("; ");
        if text.is_empty() {
            None
        } else {
            Some(text)
        }
    }

    /// 按清单 `auth.cookieBridge` 把来源域容器中的 Cookie 转发给命中白名单的目标主机。
    /// Cookie 只在宿主侧读取并写入请求头，绝不经 JS 暴露。
    fn bridged_header_for(&self, url: &Url, bridges: &[ExtCookieBridge]) -> Option<String> {
        if bridges.is_empty() {
            return None;
        }
        let mut parts: Vec<String> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        for rule in bridges {
            if !net_host_allowed(&rule.to, url) {
                continue;
            }
            let Ok(source) = Url::parse(&format!("https://{}/", rule.from)) else {
                continue;
            };
            let store = lock(&self.store);
            for (name, value) in store.get_request_values(&source) {
                let name_text = name.to_string();
                if !rule.names.is_empty() && !rule.names.iter().any(|n| n == &name_text) {
                    continue;
                }
                if seen.insert(name_text) {
                    parts.push(format!("{name}={value}"));
                }
            }
        }
        if parts.is_empty() {
            None
        } else {
            Some(parts.join("; "))
        }
    }

    /// 组合目标主机自身 Cookie 与受控桥接 Cookie（目标域自身 Cookie 优先）。
    fn request_header(&self, url: &Url, bridges: &[ExtCookieBridge]) -> Option<String> {
        let own = self.header_for(url);
        let bridged = self.bridged_header_for(url, bridges);
        match (own, bridged) {
            (None, None) => None,
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (Some(a), Some(b)) => {
                let own_names: HashSet<&str> = a
                    .split(';')
                    .filter_map(|part| part.trim().split_once('=').map(|(name, _)| name.trim()))
                    .collect();
                let mut merged: Vec<&str> = a
                    .split(';')
                    .map(str::trim)
                    .filter(|part| !part.is_empty())
                    .collect();
                for part in b.split(';').map(str::trim).filter(|part| !part.is_empty()) {
                    if let Some((name, _)) = part.split_once('=') {
                        if !own_names.contains(name.trim()) {
                            merged.push(part);
                        }
                    }
                }
                Some(merged.join("; "))
            }
        }
    }

    /// 是否有任何 Cookie（用于判断插件是否已登录）。
    fn is_empty(&self) -> bool {
        lock(&self.store).iter_unexpired().next().is_none()
    }

    /// 从登录 WebView 导入一批 Cookie（domain/path 已随 Cookie 携带）。
    fn import_cookies(&self, cookies: Vec<cookie::Cookie<'static>>, url: &Url) {
        let cookies: Vec<_> = cookies
            .into_iter()
            .filter(|cookie| !cookie.name().is_empty())
            .collect();
        if cookies.is_empty() {
            return;
        }
        lock(&self.store).store_response_cookies(cookies.into_iter(), url);
        self.dirty.store(true, Ordering::Release);
        self.flush();
    }

    /// 清空登录态。
    fn clear(&self) {
        *lock(&self.store) = CookieStoreImpl::default();
        self.dirty.store(true, Ordering::Release);
        if let Err(err) = fs::remove_file(&self.path) {
            if err.kind() != io::ErrorKind::NotFound {
                eprintln!("[vbox] 清除插件 Cookie 失败: {err}");
            }
        }
        self.dirty.store(false, Ordering::Release);
    }
}

/// token 体系站点的登录令牌存储（如人人视频的 `localStorage.token`）。
///
/// 与 Cookie 容器同目录、同样按插件隔离；文件仅含 `{ token, savedAt }`，
/// 不写入日志。插件只能通过 `openLogin` 返回值或 `vbox.auth.getToken()` 拿到令牌，
/// 由插件自己附加到业务请求头（例如 `token`）。
#[derive(Debug)]
struct PluginTokenStore {
    token: Mutex<Option<String>>,
    path: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct StoredAuthToken {
    #[serde(default)]
    token: String,
    #[serde(default)]
    saved_at: u64,
}

fn parse_stored_token_file(text: &str) -> Option<String> {
    let record: StoredAuthToken = serde_json::from_str(text).ok()?;
    let token = record.token.trim();
    if token.is_empty() {
        None
    } else {
        Some(token.to_string())
    }
}

impl PluginTokenStore {
    fn load(path: PathBuf) -> Self {
        let token = match fs::read_to_string(&path) {
            Ok(text) => parse_stored_token_file(&text),
            Err(err) if err.kind() == io::ErrorKind::NotFound => None,
            Err(err) => {
                eprintln!(
                    "[vbox] 插件登录令牌文件读取失败（{}）：{err}",
                    path.display()
                );
                None
            }
        };
        Self {
            token: Mutex::new(token),
            path,
        }
    }

    fn get(&self) -> Option<String> {
        lock(&self.token).clone()
    }

    fn is_empty(&self) -> bool {
        lock(&self.token).is_none()
    }

    fn set(&self, token: &str) -> Result<(), String> {
        let trimmed = token.trim();
        if trimmed.is_empty() {
            return Err(coded_error("E_INVALID_ARGUMENT", "登录令牌为空"));
        }
        if let Some(parent) = self.path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).map_err(|err| {
                    coded_error("E_INTERNAL", format!("创建插件认证目录失败: {err}"))
                })?;
            }
        }
        let record = StoredAuthToken {
            token: trimmed.to_string(),
            saved_at: now_millis(),
        };
        let text = serde_json::to_string(&record)
            .map_err(|err| coded_error("E_INTERNAL", format!("序列化登录令牌失败: {err}")))?;
        let tmp = self.path.with_file_name("auth-token.tmp");
        let write_result = (|| -> io::Result<()> {
            let mut file = OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .open(&tmp)?;
            file.write_all(text.as_bytes())?;
            file.sync_all().ok();
            fs::rename(&tmp, &self.path)
        })();
        if let Err(err) = write_result {
            let _ = fs::remove_file(&tmp);
            return Err(coded_error(
                "E_INTERNAL",
                format!("保存插件登录令牌失败: {err}"),
            ));
        }
        restrict_permissions(&self.path);
        *lock(&self.token) = Some(trimmed.to_string());
        Ok(())
    }

    fn clear(&self) {
        *lock(&self.token) = None;
        if let Err(err) = fs::remove_file(&self.path) {
            if err.kind() != io::ErrorKind::NotFound {
                eprintln!("[vbox] 清除插件登录令牌失败: {err}");
            }
        }
    }
}

impl reqwest::cookie::CookieStore for PluginCookieJar {
    fn set_cookies(
        &self,
        cookie_headers: &mut dyn Iterator<Item = &reqwest::header::HeaderValue>,
        url: &Url,
    ) {
        let cookies = cookie_headers.filter_map(|header| {
            let text = header.to_str().ok()?;
            cookie::Cookie::parse(text).ok().map(|cookie| cookie.into_owned())
        }).filter(|cookie| !cookie.name().is_empty());
        lock(&self.store).store_response_cookies(cookies, url);
        self.dirty.store(true, Ordering::Release);
        self.flush();
    }

    fn cookies(&self, url: &Url) -> Option<reqwest::header::HeaderValue> {
        self.header_for(url)
            .and_then(|text| reqwest::header::HeaderValue::from_str(&text).ok())
    }
}

/// Unix 下把敏感文件权限收紧到仅当前用户可读写。
fn restrict_permissions(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
}

#[derive(Debug, Clone)]
struct RuntimeSession {
    session_id: String,
    key: String,
    root: PathBuf,
    manifest: ExtManifest,
    is_dev: bool,
    dev_server: Option<String>,
    dev_base: Option<String>,
    /// 该插件会话隔离的 Cookie 容器（与 net / 宿主代理共享）。
    cookie_jar: Arc<PluginCookieJar>,
    /// token 体系登录（`auth.openLogin` 的 `readyTokenKey`）捕获并持久化的令牌。
    auth_token: Arc<PluginTokenStore>,
    /// 插件独立设置快照；设置变更时由 ExtRuntime 同步更新到所有已有会话。
    settings: ExtPluginSettings,
}

impl RuntimeSession {
    fn info(&self) -> ExtSessionInfo {
        ExtSessionInfo {
            session_id: self.session_id.clone(),
            key: self.key.clone(),
            plugin_id: self.manifest.id.clone(),
            name: self.manifest.name.clone(),
            version: self.manifest.version.clone(),
            entry: self.manifest.entry.clone(),
            is_dev: self.is_dev,
            dev_base: self.dev_base.clone(),
            permissions: self.effective_permissions(),
            net: self.manifest.net.clone(),
            contributes: self.manifest.contributes.clone(),
        }
    }


    fn effective_permissions(&self) -> Vec<String> {
        self.settings.effective_permissions(&self.manifest.permissions)
    }

    fn has_permission(&self, permission: &str) -> bool {
        self.manifest
            .permissions
            .iter()
            .any(|item| item == permission)
            && !self.settings.is_permission_disabled(permission)
    }

    fn proxy_override(&self) -> ProxyOverride {
        self.settings.proxy_override()
    }
}

#[derive(Debug, Clone)]
struct DevPlugin {
    key: String,
    /// 登记时的规范路径（启动加载时即使目录消失也保留该字符串用于生成稳定 key）。
    root: PathBuf,
    /// 用户在 VBox 里显式填写的 dev server 地址（持久化）。
    override_server: Option<String>,
    /// 生效中的 dev server 地址（显式地址优先，其次清单 `dev.url`）。
    dev_server: Option<String>,
    enabled: bool,
    manifest: Option<ExtManifest>,
    error: Option<String>,
    settings: ExtPluginSettings,
}

impl DevPlugin {
    fn info(&self) -> ExtDevSessionInfo {
        let manifest = self.manifest.as_ref();
        let declared = manifest.map(|m| m.permissions.clone()).unwrap_or_default();
        ExtDevSessionInfo {
            key: self.key.clone(),
            root: self.root.to_string_lossy().into_owned(),
            plugin_id: manifest.map(|m| m.id.clone()).unwrap_or_default(),
            name: manifest.map(|m| m.name.clone()).unwrap_or_default(),
            version: manifest.map(|m| m.version.clone()).unwrap_or_default(),
            entry: manifest.map(|m| m.entry.clone()).unwrap_or_default(),
            icon: manifest.and_then(|m| dev_icon_data_url(m, &self.root)),
            dev_server: self.dev_server.clone(),
            enabled: self.enabled,
            available: manifest.is_some(),
            error: self.error.clone(),
            effective_permissions: self.settings.effective_permissions(&declared),
            permissions: declared,
            net: manifest.map(|m| m.net.clone()).unwrap_or_default(),
            contributes: manifest
                .map(|m| m.contributes.clone())
                .unwrap_or_default(),
            rating: manifest
                .map(|m| m.rating.clone())
                .unwrap_or_else(default_rating),
            rating_allowed: false,
            proxy_mode: self.settings.proxy_mode,
            custom_proxy: self.settings.custom_proxy.clone(),
            disabled_permissions: self.settings.disabled_permissions.clone(),
        }
    }
}

#[derive(Debug, Clone)]
struct DevSnapshot {
    key: String,
    root: PathBuf,
    override_server: Option<String>,
    dev_server: Option<String>,
    entry: Option<String>,
    available: bool,
}

/// `media.stream` 签发的流令牌。
///
/// - HLS 源：key 是 HlsProxy 会话 id，`url` 是本地 `/hls/...` 地址；流数据由 HlsProxy 承载。
/// - 直链源：key 是随机 token，`url` 是原始远程地址，`headers` 含宿主注入的 Cookie；
///   流数据由 local_server 的 `/stream` 路由按 token 代理转发（透传 Range）。
#[derive(Debug, Clone)]
struct StreamToken {
    sid: String,
    expires_at_ms: u128,
    url: String,
    /// 直链代理需要的请求头（含 Cookie）；HLS 会话令牌为空。
    headers: Vec<(String, String)>,
    /// true = 走本地 HLS 代理（无需 /stream 转发）；false = 直链需 /stream 转发。
    local_hls: bool,
    /// CENC 解密后的本地缓存文件；为 Some 时 `/stream` 直接从磁盘按 Range 返回。
    local_file: Option<PathBuf>,
    /// 签发该流令牌的插件当前生效的代理覆盖。
    proxy: ProxyOverride,
}

/// `/stream/<token>` 的上游来源。
pub enum DirectStreamSource {
    Remote {
        url: String,
        headers: Vec<(String, String)>,
        proxy: ProxyOverride,
    },
    LocalFile {
        path: PathBuf,
    },
}

pub struct ExtRuntime {
    sessions: Mutex<HashMap<String, RuntimeSession>>,
    /// 会话 id -> 创建该会话的窗口 label（主窗口 / 插件独立窗口），窗口销毁时按此清理。
    session_owners: Mutex<HashMap<String, String>>,
    dev: Mutex<HashMap<String, DevPlugin>>,
    dev_host_base: Mutex<Option<String>>,
    storage_lock: Mutex<()>,
    playback_cache_lock: Mutex<()>,
    /// Cookie 容器根目录（正式 / 开发），由 ExtStore 在创建时注入。
    cookie_root: Mutex<Option<PathBuf>>,
    dev_cookie_root: Mutex<Option<PathBuf>>,
    /// CENC 解密缓存根目录，由 ExtStore 在创建时注入。
    media_cache_root: Mutex<Option<PathBuf>>,
    /// media.stream 令牌表：hls session id -> 归属 sid + 过期时间。
    stream_tokens: Mutex<HashMap<String, StreamToken>>,
}

impl ExtRuntime {
    pub fn new() -> Self {
        Self {
            sessions: Mutex::new(HashMap::new()),
            session_owners: Mutex::new(HashMap::new()),
            dev: Mutex::new(HashMap::new()),
            dev_host_base: Mutex::new(None),
            storage_lock: Mutex::new(()),
            playback_cache_lock: Mutex::new(()),
            cookie_root: Mutex::new(None),
            dev_cookie_root: Mutex::new(None),
            media_cache_root: Mutex::new(None),
            stream_tokens: Mutex::new(HashMap::new()),
        }
    }

    pub fn set_media_cache_root(&self, root: PathBuf) {
        *lock(&self.media_cache_root) = Some(root);
    }

    /// 图片代理的磁盘缓存目录：`<plugin-media-cache>/images`。
    pub fn image_cache_dir(&self) -> Option<PathBuf> {
        lock(&self.media_cache_root)
            .as_ref()
            .map(|root| root.join("images"))
    }

    pub fn set_dev_host_base(&self, base: String) {
        *lock(&self.dev_host_base) = Some(base.trim_end_matches('/').to_string());
    }

    /// 注入 Cookie 持久化根目录；路径规则与 storage 一致，按插件 id / dev key 隔离。
    pub fn set_cookie_roots(&self, data_root: PathBuf, dev_data_root: PathBuf) {
        *lock(&self.cookie_root) = Some(data_root);
        *lock(&self.dev_cookie_root) = Some(dev_data_root);
    }

    fn cookie_path(&self, key: &str, plugin_id: &str, is_dev: bool) -> PathBuf {
        let root = if is_dev {
            lock(&self.dev_cookie_root).clone()
        } else {
            lock(&self.cookie_root).clone()
        };
        let scope = if is_dev { key } else { plugin_id };
        match root {
            Some(root) => root.join(scope).join("cookies.json"),
            // 独立空 runtime（dev host）不会走 net 请求，给个占位路径即可。
            None => PathBuf::from("cookies.json"),
        }
    }

    fn create_session(
        &self,
        key: String,
        root: PathBuf,
        manifest: ExtManifest,
        is_dev: bool,
        dev_server: Option<String>,
        settings: ExtPluginSettings,
    ) -> Result<ExtSessionInfo, String> {
        let root = root
            .canonicalize()
            .map_err(|err| format!("无法解析插件目录 {}: {err}", root.display()))?;
        if !root.is_dir() {
            return Err("插件目录不存在".to_string());
        }
        let dev_base = if dev_server.is_some() {
            Some(
                lock(&self.dev_host_base)
                    .clone()
                    .ok_or_else(|| "开发文档服务尚未启动，无法加载开发服务器会话".to_string())?,
            )
        } else {
            None
        };
        let session_id = next_token();
        let cookie_path = self.cookie_path(&key, &manifest.id, is_dev);
        let auth_token_path = cookie_path.with_file_name("auth-token.json");
        let session = RuntimeSession {
            session_id: session_id.clone(),
            key: key.clone(),
            root,
            manifest,
            is_dev,
            dev_server,
            dev_base,
            cookie_jar: Arc::new(PluginCookieJar::load(cookie_path)),
            auth_token: Arc::new(PluginTokenStore::load(auth_token_path)),
            settings,
        };
        let info = session.info();
        {
            // 同一插件可同时在主窗口与独立插件窗口运行：每个页面各自持有独立会话，
            // 关闭页面时由 ext_session_close 清理，不再用新会话顶掉旧会话。
            let mut sessions = lock(&self.sessions);
            sessions.insert(session_id, session);
        }
        Ok(info)
    }

    fn session(&self, session_id: &str) -> Result<RuntimeSession, String> {
        lock(&self.sessions)
            .get(session_id)
            .cloned()
            .ok_or_else(|| coded_error("E_NOT_FOUND", "插件会话不存在或已关闭"))
    }

    /// 宿主图片代理专用：校验图片 URL 命中该插件 net 白名单，并取出该会话
    /// Cookie 容器对应该 URL 的 Cookie 头。只供 local_server 的 `/img` 使用，
    /// 绝不把 Cookie 明文返回给插件 JS。
    ///
    /// - 会话不存在 → Err（代理应回 403，避免冒充其它插件）
    /// - 域名不在白名单 → Err（与 net.request 同一套白名单规则）
    /// - 校验通过 → Ok( Option<Cookie 头> )，没有匹配 Cookie 时为 None
    pub fn image_cookie_header(
        &self,
        session_id: &str,
        url: &str,
    ) -> Result<Option<String>, String> {
        self.image_request_context(session_id, url)
            .map(|(cookie, _)| cookie)
    }

    /// 与 [`Self::image_cookie_header`] 相同，但额外返回该插件当前生效的代理覆盖，
    /// 供 local_server 下载图片时使用（插件关闭 media 权限后同样拒绝）。
    pub fn image_request_context(
        &self,
        session_id: &str,
        url: &str,
    ) -> Result<(Option<String>, ProxyOverride), String> {
        let session = self.session(session_id)?;
        if !session.has_permission("media") {
            return Err(coded_error("E_PERMISSION_DENIED", "插件未启用 media 权限"));
        }
        let parsed = Url::parse(url)
            .map_err(|err| coded_error("E_INVALID_ARGUMENT", format!("图片 URL 无效: {err}")))?;
        if parsed.scheme() != "http" && parsed.scheme() != "https" {
            return Err(coded_error(
                "E_PERMISSION_DENIED",
                "仅允许 http(s) 图片地址",
            ));
        }
        if !net_host_allowed(&session.manifest.net, &parsed) {
            return Err(coded_error(
                "E_PERMISSION_DENIED",
                "图片域名不在插件 net 白名单内",
            ));
        }
        let cookie = session
            .cookie_jar
            .request_header(&parsed, session.manifest.cookie_bridge());
        Ok((cookie, session.proxy_override()))
    }

    pub fn set_session_owner(&self, session_id: &str, owner: &str) {
        lock(&self.session_owners).insert(session_id.to_string(), owner.to_string());
    }

    /// 窗口销毁时清理该窗口创建的全部插件会话（独立插件窗口关闭 / 缩回）。
    pub fn close_window_sessions(&self, owner: &str) {
        let ids: Vec<String> = {
            let mut owners = lock(&self.session_owners);
            let ids = owners
                .iter()
                .filter(|(_, value)| value.as_str() == owner)
                .map(|(id, _)| id.clone())
                .collect();
            owners.retain(|_, value| value.as_str() != owner);
            ids
        };
        for id in ids {
            self.close_session(&id);
        }
    }

    pub fn close_session(&self, session_id: &str) {
        lock(&self.session_owners).remove(session_id);
        lock(&self.sessions).remove(session_id);
        // 会话关闭时把它签发的流令牌一并清理，避免残留令牌被复用；
        // 对应 HlsProxy 会话的关闭在 ExtStore::stream_release / 命令层处理。
        lock(&self.stream_tokens).retain(|_, token| token.sid != session_id);
    }

    /// 登记一个流令牌。HLS 令牌的 url 是本地 `/hls/...`、headers 为空、local_hls=true。
    pub fn put_stream_token(
        &self,
        id: String,
        sid: String,
        expires_at_ms: u128,
        url: String,
        headers: Vec<(String, String)>,
        local_hls: bool,
        local_file: Option<PathBuf>,
    ) {
        self.put_stream_token_with_proxy(
            id,
            sid,
            expires_at_ms,
            url,
            headers,
            local_hls,
            local_file,
            ProxyOverride::default(),
        );
    }

    pub fn put_stream_token_with_proxy(
        &self,
        id: String,
        sid: String,
        expires_at_ms: u128,
        url: String,
        headers: Vec<(String, String)>,
        local_hls: bool,
        local_file: Option<PathBuf>,
        proxy: ProxyOverride,
    ) {
        lock(&self.stream_tokens).insert(
            id,
            StreamToken {
                sid,
                expires_at_ms,
                url,
                headers,
                local_hls,
                local_file,
                proxy,
            },
        );
    }

    /// 校验令牌归属与过期；通过后移除并返回令牌，供 release 判断是否为 HLS 会话。
    /// 归属错误或未过期校验失败时不得消费令牌。
    pub fn take_stream_token(&self, id: &str, sid: &str) -> Result<StreamToken, String> {
        let mut tokens = lock(&self.stream_tokens);
        let token = tokens.get(id).cloned().ok_or_else(|| {
            coded_error("E_NOT_FOUND", "流令牌不存在或已释放")
        })?;
        if token.sid != sid {
            return Err(coded_error(
                "E_PERMISSION_DENIED",
                "流令牌不属于当前插件会话",
            ));
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        if now > token.expires_at_ms {
            tokens.remove(id);
            return Err(coded_error("E_NOT_FOUND", "流令牌已过期"));
        }
        tokens.remove(id);
        Ok(token)
    }

    /// local_server `/stream` 专用：取出直链令牌的远程地址与请求头，
    /// 或 CENC 解密后的本地缓存文件。HLS 令牌（local_hls=true）不通过此路由。
    pub fn direct_stream_info(&self, id: &str) -> Option<DirectStreamSource> {
        let tokens = lock(&self.stream_tokens);
        let token = tokens.get(id)?;
        if token.local_hls {
            return None;
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        if now > token.expires_at_ms {
            return None;
        }
        if let Some(path) = &token.local_file {
            return Some(DirectStreamSource::LocalFile { path: path.clone() });
        }
        Some(DirectStreamSource::Remote {
            url: token.url.clone(),
            headers: token.headers.clone(),
            proxy: token.proxy.clone(),
        })
    }

    /// 设置变更后同步到该插件的所有活动会话（已打开页面无需重开即可生效）以及开发插件快照。
    pub fn update_plugin_settings(&self, key: &str, settings: ExtPluginSettings) {
        {
            let mut sessions = lock(&self.sessions);
            for session in sessions.values_mut() {
                if session.key == key {
                    session.settings = settings.clone();
                }
            }
        }
        if let Some(dev) = lock(&self.dev).get_mut(key) {
            dev.settings = settings;
        }
    }

    fn remove_key(&self, key: &str) {
        lock(&self.sessions).retain(|_, session| session.key != key);
    }

    /// 停用、卸载或更新已安装插件时，让它已经打开的页面立即失效。
    pub fn revoke_installed(&self, plugin_id: &str) {
        lock(&self.sessions)
            .retain(|_, session| session.is_dev || session.manifest.id != plugin_id);
    }

    /// 关闭「显示 R18 插件」后，让 R18 插件已打开的会话立即失效。
    pub fn revoke_disallowed_ratings(&self, show_r18: bool) {
        lock(&self.sessions)
            .retain(|_, session| !is_r18(&session.manifest.rating) || show_r18);
    }

    pub fn open_dev_session(&self, key: &str) -> Result<ExtSessionInfo, String> {
        let dev = lock(&self.dev)
            .get(key)
            .cloned()
            .ok_or_else(|| coded_error("E_NOT_FOUND", "开发插件不存在或已移除"))?;
        if !dev.enabled {
            return Err("开发插件已停用，请先在开发者模式中启用".to_string());
        }
        let Some(manifest) = dev.manifest.clone() else {
            return Err(dev
                .error
                .clone()
                .unwrap_or_else(|| "开发插件不可用，请检查 plugin.json 与目录".to_string()));
        };
        if let Some(server) = dev.dev_server.as_deref() {
            fetch_dev_entry_html(server, &manifest.entry).map_err(|err| {
                format!("无法连接开发服务器 {server}：{err}。请确认 Vite dev server 已启动后重试")
            })?;
        }
        self.create_session(
            key.to_string(),
            dev.root,
            manifest,
            true,
            dev.dev_server.clone(),
            dev.settings.clone(),
        )
    }

    pub fn upsert_dev(&self, plugin: DevPlugin) {
        let key = plugin.key.clone();
        self.remove_key(&key);
        lock(&self.dev).insert(key, plugin);
    }

    pub fn remove_dev_entry(&self, key: &str) -> Result<(), String> {
        let removed = lock(&self.dev).remove(key).is_some();
        if !removed {
            return Err("开发插件不存在".to_string());
        }
        self.remove_key(key);
        Ok(())
    }

    pub fn set_dev_enabled(&self, key: &str, enabled: bool) -> Result<ExtDevSessionInfo, String> {
        let info = {
            let mut devs = lock(&self.dev);
            let entry = devs
                .get_mut(key)
                .ok_or_else(|| "开发插件不存在".to_string())?;
            entry.enabled = enabled;
            entry.info()
        };
        if !enabled {
            self.remove_key(key);
        }
        Ok(info)
    }

    pub fn dev_overview(&self) -> Vec<ExtDevSessionInfo> {
        let mut list: Vec<ExtDevSessionInfo> =
            lock(&self.dev).values().map(DevPlugin::info).collect();
        list.sort_by(|a, b| {
            a.name
                .cmp(&b.name)
                .then_with(|| a.root.cmp(&b.root))
        });
        list
    }

    pub fn dev_snapshot(&self) -> Vec<DevSnapshot> {
        lock(&self.dev)
            .values()
            .map(|dev| DevSnapshot {
                key: dev.key.clone(),
                root: dev.root.clone(),
                override_server: dev.override_server.clone(),
                dev_server: dev.dev_server.clone(),
                entry: dev.manifest.as_ref().map(|m| m.entry.clone()),
                available: dev.manifest.is_some(),
            })
            .collect()
    }

    /// 重新读取清单并更新运行时登记（不修改持久化状态）。失败时保留条目并记录错误。
    pub fn reload_dev(&self, key: &str) -> Result<ExtDevSessionInfo, String> {
        let (root, override_server, enabled, settings) = {
            let devs = lock(&self.dev);
            let dev = devs
                .get(key)
                .ok_or_else(|| "开发插件不存在".to_string())?;
            (
                dev.root.clone(),
                dev.override_server.clone(),
                dev.enabled,
                dev.settings.clone(),
            )
        };
        let rebuilt = load_dev_plugin(key.to_string(), root, override_server, enabled, settings);
        let info = rebuilt.info();
        let error = rebuilt.error.clone();
        self.remove_key(key);
        lock(&self.dev).insert(key.to_string(), rebuilt);
        match error {
            Some(err) => Err(err),
            None => Ok(info),
        }
    }

    /// 读取插件包内的静态文件；HTML 入口会注入 boot 数据与 SDK。
    pub fn serve(&self, session_id: &str, rel: &str) -> Result<(Vec<u8>, &'static str), String> {
        let session = self.session(session_id)?;
        if session.dev_server.is_some() {
            return self.serve_dev_document_with_session(&session, rel);
        }
        let rel = if rel.is_empty() {
            session.manifest.entry.clone()
        } else {
            rel.to_string()
        };
        validate_rel_path(&rel, "path")?;
        let canonical = session
            .root
            .join(&rel)
            .canonicalize()
            .map_err(|_| "资源不存在".to_string())?;
        if !canonical.starts_with(&session.root) {
            return Err("禁止访问插件目录外的文件".to_string());
        }
        let meta = fs::metadata(&canonical).map_err(|_| "资源不存在".to_string())?;
        if !meta.is_file() {
            return Err("资源不存在".to_string());
        }
        if meta.len() > MAX_FILE_BYTES {
            return Err("插件资源超过大小上限".to_string());
        }
        let bytes = fs::read(&canonical).map_err(|err| format!("读取插件资源失败: {err}"))?;
        let mime = plugin_asset_mime(&rel);
        let lower_rel = rel.to_ascii_lowercase();
        if lower_rel.ends_with(".html") || lower_rel.ends_with(".htm") {
            let text = String::from_utf8_lossy(&bytes).into_owned();
            let injected = inject_plugin_head(&text, &plugin_boot_injection(&session), None);
            return Ok((injected.into_bytes(), mime));
        }
        Ok((bytes, mime))
    }

    /// 仅供隔离的 dev host 调用：只提供 dev server 会话的入口 HTML。
    pub fn serve_dev_document(
        &self,
        session_id: &str,
        rel: &str,
    ) -> Result<(Vec<u8>, &'static str), String> {
        let session = self.session(session_id)?;
        self.serve_dev_document_with_session(&session, rel)
    }

    fn serve_dev_document_with_session(
        &self,
        session: &RuntimeSession,
        rel: &str,
    ) -> Result<(Vec<u8>, &'static str), String> {
        if !session.is_dev {
            return Err("仅开发插件可访问开发服务器".to_string());
        }
        let Some(server) = session.dev_server.as_deref() else {
            return Err("该会话未配置开发服务器".to_string());
        };
        let requested = if rel.is_empty() {
            session.manifest.entry.as_str()
        } else {
            rel
        };
        if requested != session.manifest.entry.as_str() {
            return Err("资源不存在".to_string());
        }
        let html = fetch_dev_entry_html(server, &session.manifest.entry)?;
        let injected = inject_plugin_head(
            &html,
            &plugin_boot_injection(session),
            Some(&format!("{}/", server.trim_end_matches('/'))),
        );
        Ok((
            injected.into_bytes(),
            "text/html; charset=utf-8",
        ))
    }

    pub fn net_request(&self, session_id: &str, request: &Value) -> Result<Value, String> {
        let session = self.session(session_id)?;
        if !session.has_permission("net") {
            return Err(coded_error("E_PERMISSION_DENIED", "插件未声明 net 权限"));
        }
        let raw_url = request
            .get("url")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        if raw_url.is_empty() {
            return Err(coded_error("E_INVALID_ARGUMENT", "缺少请求地址"));
        }
        let url = Url::parse(raw_url)
            .map_err(|err| coded_error("E_INVALID_ARGUMENT", format!("请求地址无效: {err}")))?;
        if url.scheme() != "http" && url.scheme() != "https" {
            return Err(coded_error("E_NOT_ALLOWED", "只允许 http/https 请求"));
        }
        if !url.username().is_empty() || url.password().is_some() {
            return Err(coded_error("E_NOT_ALLOWED", "请求地址不能包含用户名或密码"));
        }
        let method_text = request
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or("GET")
            .trim()
            .to_ascii_uppercase();
        let method = match method_text.as_str() {
            "GET" => reqwest::Method::GET,
            "POST" => reqwest::Method::POST,
            "PUT" => reqwest::Method::PUT,
            "PATCH" => reqwest::Method::PATCH,
            "DELETE" => reqwest::Method::DELETE,
            "HEAD" => reqwest::Method::HEAD,
            _ => {
                return Err(coded_error(
                    "E_INVALID_ARGUMENT",
                    format!("不支持的请求方法: {method_text}"),
                ))
            }
        };
        let timeout_ms = request
            .get("timeoutMs")
            .and_then(Value::as_u64)
            .unwrap_or(15_000)
            .clamp(100, 60_000);
        let manual_redirect = request
            .get("redirect")
            .and_then(Value::as_str)
            .map(|mode| mode.eq_ignore_ascii_case("manual"))
            .unwrap_or(false);
        let body_encoding = request
            .get("bodyEncoding")
            .and_then(Value::as_str)
            .unwrap_or("utf8");
        let body = match request.get("body") {
            None | Some(Value::Null) => None,
            Some(Value::String(text)) => {
                if body_encoding == "base64" {
                    Some(
                        base64::engine::general_purpose::STANDARD
                            .decode(text)
                            .map_err(|_| {
                                coded_error("E_INVALID_ARGUMENT", "请求体不是合法 base64")
                            })?,
                    )
                } else {
                    Some(text.as_bytes().to_vec())
                }
            }
            Some(_) => {
                return Err(coded_error(
                    "E_INVALID_ARGUMENT",
                    "请求体必须是字符串或空",
                ))
            }
        };
        let mut headers = reqwest::header::HeaderMap::new();
        if let Some(map) = request.get("headers").and_then(Value::as_object) {
            for (name, value) in map {
                let lower = name.to_ascii_lowercase();
                if matches!(
                    lower.as_str(),
                    "host"
                        | "content-length"
                        | "connection"
                        | "transfer-encoding"
                        | "upgrade"
                        | "expect"
                        | "proxy-connection"
                        // Cookie 由宿主容器统一管理，禁止插件直接注入（防止绕过隔离）。
                        | "cookie"
                ) {
                    continue;
                }
                let Some(value) = value.as_str() else {
                    return Err(coded_error(
                        "E_INVALID_ARGUMENT",
                        format!("请求头 {name} 的值必须是字符串"),
                    ));
                };
                let header_name =
                    reqwest::header::HeaderName::from_bytes(name.as_bytes()).map_err(|_| {
                        coded_error("E_INVALID_ARGUMENT", format!("非法请求头名: {name}"))
                    })?;
                let header_value =
                    reqwest::header::HeaderValue::from_str(value).map_err(|_| {
                        coded_error("E_INVALID_ARGUMENT", format!("非法请求头值: {name}"))
                    })?;
                headers.insert(header_name, header_value);
            }
        }
        let builder = reqwest::blocking::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_millis(timeout_ms))
            // 挂上该插件会话隔离的 Cookie 容器：请求自动带 Cookie，响应 Set-Cookie 自动入库并落盘。
            .cookie_provider(session.cookie_jar.clone());
        let client = vbox_core::net::apply_network_override(builder, &session.proxy_override())
            .build()
            .map_err(|err| coded_error("E_INTERNAL", format!("创建 HTTP 客户端失败: {err}")))?;
        let mut current_url = url;
        let mut current_method = method;
        let mut current_body = body;
        let mut redirects = 0usize;
        loop {
            if !net_host_allowed(&session.manifest.net, &current_url) {
                return Err(coded_error(
                    "E_NOT_ALLOWED",
                    format!(
                        "请求主机不在 net 白名单内: {}",
                        current_url.host_str().unwrap_or("?")
                    ),
                ));
            }
            let mut hop_headers = headers.clone();
            if let Some(cookie) =
                session
                    .cookie_jar
                    .request_header(&current_url, session.manifest.cookie_bridge())
            {
                if let Ok(value) = reqwest::header::HeaderValue::from_str(&cookie) {
                    hop_headers.insert(reqwest::header::COOKIE, value);
                }
            }
            let mut builder = client
                .request(current_method.clone(), current_url.clone())
                .headers(hop_headers);
            if method_allows_body(&current_method) {
                if let Some(bytes) = &current_body {
                    builder = builder.body(bytes.clone());
                }
            }
            let response = builder.send().map_err(|err| {
                let code = if err.is_timeout() {
                    "E_TIMEOUT"
                } else {
                    "E_NETWORK"
                };
                coded_error(code, format!("网络请求失败: {err}"))
            })?;
            let status = response.status();
            if status.is_redirection() {
                // manual 模式：不跟随重定向，把 3xx 状态与 Location 头原样交给插件。
                // 响应头收集在下方统一处理，这里只需跳过跟随逻辑。
                if manual_redirect {
                    let mut response_headers = serde_json::Map::new();
                    for (name, value) in response.headers() {
                        if name.as_str().eq_ignore_ascii_case("set-cookie") {
                            continue;
                        }
                        if let Ok(text) = value.to_str() {
                            response_headers.insert(name.as_str().to_string(), Value::String(text.to_string()));
                        }
                    }
                    return Ok(json!({
                        "status": status.as_u16(),
                        "statusText": status.canonical_reason().unwrap_or(""),
                        "headers": response_headers,
                        "bodyBase64": "",
                        "url": current_url.to_string(),
                    }));
                }
                if redirects >= MAX_NET_REDIRECTS {
                    return Err(coded_error("E_NETWORK", "重定向次数过多"));
                }
                let Some(location) = response
                    .headers()
                    .get(reqwest::header::LOCATION)
                    .and_then(|value| value.to_str().ok())
                else {
                    return Err(coded_error("E_NETWORK", "重定向响应缺少 Location"));
                };
                let next = current_url
                    .join(location)
                    .map_err(|_| coded_error("E_NETWORK", "重定向地址无效"))?;
                if next.scheme() != "http" && next.scheme() != "https" {
                    return Err(coded_error(
                        "E_NOT_ALLOWED",
                        "重定向目标只允许 http/https",
                    ));
                }
                let code = status.as_u16();
                if code == 303
                    || ((code == 301 || code == 302) && method_allows_body(&current_method))
                {
                    current_method = reqwest::Method::GET;
                    current_body = None;
                }
                redirects += 1;
                current_url = next;
                continue;
            }
            let mut response_headers = serde_json::Map::new();
            for (name, value) in response.headers() {
                if name.as_str().eq_ignore_ascii_case("set-cookie") {
                    continue;
                }
                if let Ok(text) = value.to_str() {
                    response_headers.insert(name.as_str().to_string(), Value::String(text.to_string()));
                }
            }
            if response
                .content_length()
                .map(|len| len as usize > MAX_NET_BODY_BYTES)
                .unwrap_or(false)
            {
                return Err(coded_error("E_NETWORK", "响应体超过 10 MB 上限"));
            }
            let bytes = response.bytes().map_err(|err| {
                let code = if err.is_timeout() {
                    "E_TIMEOUT"
                } else {
                    "E_NETWORK"
                };
                coded_error(code, format!("读取响应失败: {err}"))
            })?;
            if bytes.len() > MAX_NET_BODY_BYTES {
                return Err(coded_error("E_NETWORK", "响应体超过 10 MB 上限"));
            }
            return Ok(json!({
                "status": status.as_u16(),
                "statusText": status.canonical_reason().unwrap_or(""),
                "headers": response_headers,
                "bodyBase64": base64::engine::general_purpose::STANDARD.encode(&bytes),
                "url": current_url.to_string(),
            }));
        }
    }
}

fn method_allows_body(method: &reqwest::Method) -> bool {
    *method != reqwest::Method::GET && *method != reqwest::Method::HEAD
}

fn net_host_allowed(patterns: &[String], url: &Url) -> bool {
    let Some(host) = url.host_str() else {
        return false;
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() {
        return false;
    }
    patterns.iter().any(|pattern| {
        if pattern == &host {
            return true;
        }
        match pattern.strip_prefix('*') {
            Some(suffix) => host.len() > suffix.len() && host.ends_with(suffix),
            None => false,
        }
    })
}

fn plugin_asset_mime(rel: &str) -> &'static str {
    let ext = rel
        .rsplit('.')
        .next()
        .map(|value| value.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "wasm" => "application/wasm",
        "txt" | "log" => "text/plain; charset=utf-8",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "wav" => "audio/wav",
        _ => "application/octet-stream",
    }
}

/* ---------------- 开发者模式：dev server / 自动监听 ---------------- */

fn dev_key_for_path(path: &str) -> String {
    let digest = Sha256::digest(path.as_bytes());
    format!("{DEV_KEY_PREFIX}{}", hex::encode(&digest[..8]))
}

fn normalize_dev_server_input(raw: Option<&str>) -> Result<Option<String>, String> {
    match raw.map(str::trim) {
        None | Some("") => Ok(None),
        Some(text) => normalize_dev_server(Some(text)),
    }
}

/// 规范化本地开发服务器地址：仅允许 http://localhost 或 http://127.0.0.1，禁止路径/查询。
fn normalize_dev_server(raw: Option<&str>) -> Result<Option<String>, String> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    let text = raw.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let with_scheme = if text.contains("://") {
        text.to_string()
    } else {
        format!("http://{text}")
    };
    let parsed = Url::parse(&with_scheme)
        .map_err(|err| format!("dev server 地址无效: {err}"))?;
    if parsed.scheme() != "http" {
        return Err("dev server 只支持 http:// 本机地址".to_string());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("dev server 地址不能包含账号或密码".to_string());
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err("dev server 地址不能包含查询参数或片段".to_string());
    }
    let host = parsed
        .host_str()
        .unwrap_or("")
        .trim_matches(|c| c == '[' || c == ']')
        .to_ascii_lowercase();
    if host != "localhost" && host != "127.0.0.1" {
        return Err("dev server 只允许 localhost 或 127.0.0.1".to_string());
    }
    let path = parsed.path();
    if !path.is_empty() && path != "/" {
        return Err("dev server 地址暂不支持子路径".to_string());
    }
    let port = parsed
        .port()
        .map(|port| format!(":{port}"))
        .unwrap_or_default();
    Ok(Some(format!("http://{host}{port}")))
}

fn dev_entry_path(entry: &str) -> Result<String, String> {
    let rel = entry.strip_prefix("dist/").unwrap_or(entry);
    let rel = if rel.trim().is_empty() {
        "index.html"
    } else {
        rel
    };
    validate_rel_path(rel, "entry")?;
    Ok(rel.to_string())
}

fn load_dev_plugin(
    key: String,
    root: PathBuf,
    override_server: Option<String>,
    enabled: bool,
    settings: ExtPluginSettings,
) -> DevPlugin {
    let raw_override = override_server.and_then(|text| {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    });
    let normalized_override = match normalize_dev_server(raw_override.as_deref()) {
        Ok(value) => value,
        Err(err) => {
            return DevPlugin {
                key,
                root,
                override_server: raw_override,
                dev_server: None,
                enabled,
                manifest: None,
                error: Some(err),
                settings,
            };
        }
    };
    let canonical_root = match root.canonicalize() {
        Ok(path) if path.is_dir() => path,
        Ok(_) => {
            return DevPlugin {
                key,
                root,
                override_server: normalized_override.clone(),
                dev_server: normalized_override,
                enabled,
                manifest: None,
                error: Some("开发插件路径不是目录".to_string()),
                settings,
            };
        }
        Err(err) => {
            return DevPlugin {
                key,
                root: root.clone(),
                override_server: normalized_override.clone(),
                dev_server: normalized_override,
                enabled,
                manifest: None,
                error: Some(format!("开发目录不存在或无法读取: {err}")),
                settings,
            };
        }
    };
    let loaded = (|| -> Result<(ExtManifest, Option<String>), String> {
        let raw = read_manifest_from_dir(&canonical_root)?;
        let manifest_server = match raw.dev.as_ref().and_then(|dev| dev.url.as_deref()) {
            Some(url) => normalize_dev_server(Some(url))?,
            None => None,
        };
        let effective_server = normalized_override.clone().or(manifest_server);
        // 开发插件是「活的源码目录」，允许先登记再配置 dev server / 构建产物：
        // 入口(entry)与图标(icon)的物理文件校验对正式安装包必须严格，但对开发目录
        // 应跳过——否则像 vbox-hongguo 这种尚未 build 出 dist 的插件无法添加，
        // 即使走 Vite dev server 也不需要 dist。因此 dev 模式统一传 None。
        let manifest = validate_and_normalize(raw, None)?;
        Ok((manifest, effective_server))
    })();
    match loaded {
        Ok((manifest, effective_server)) => DevPlugin {
            key,
            root: canonical_root,
            override_server: normalized_override.clone(),
            dev_server: effective_server,
            enabled,
            manifest: Some(manifest),
            error: None,
            settings,
        },
        Err(err) => DevPlugin {
            key,
            root: canonical_root,
            override_server: normalized_override.clone(),
            dev_server: normalized_override,
            enabled,
            manifest: None,
            error: Some(err),
            settings,
        },
    }
}

fn dev_http_client() -> Result<reqwest::blocking::Client, String> {
    static CLIENT: OnceLock<Result<reqwest::blocking::Client, String>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::blocking::Client::builder()
                .no_proxy()
                .timeout(Duration::from_secs(8))
                .build()
                .map_err(|err| format!("创建开发服务器请求客户端失败: {err}"))
        })
        .clone()
}

fn fetch_dev_entry_html(server: &str, entry: &str) -> Result<String, String> {
    let rel = dev_entry_path(entry)?;
    let base = Url::parse(&format!("{}/", server.trim_end_matches('/')))
        .map_err(|err| format!("dev server 地址无效: {err}"))?;
    let url = base
        .join(&rel)
        .map_err(|err| format!("拼接开发入口地址失败: {err}"))?;
    let client = dev_http_client()?;
    let response = client
        .get(url.clone())
        .send()
        .map_err(|err| format!("请求 {url} 失败: {err}"))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("{url} 返回 HTTP {}", status.as_u16()));
    }
    if response
        .content_length()
        .map(|len| len > MAX_FILE_BYTES)
        .unwrap_or(false)
    {
        return Err("开发服务器入口 HTML 超过大小上限".to_string());
    }
    let bytes = response
        .bytes()
        .map_err(|err| format!("读取 {url} 响应失败: {err}"))?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err("开发服务器入口 HTML 超过大小上限".to_string());
    }
    String::from_utf8(bytes.to_vec())
        .map_err(|_| "开发服务器入口 HTML 不是 UTF-8 编码".to_string())
}

fn plugin_boot_injection(session: &RuntimeSession) -> String {
    let boot = json!({
        "sessionId": session.session_id.clone(),
        "key": session.key.clone(),
        "pluginId": session.manifest.id.clone(),
        "name": session.manifest.name.clone(),
        "version": session.manifest.version.clone(),
        "sdkVersion": SDK_VERSION,
        "hostVersion": env!("CARGO_PKG_VERSION"),
        "isDev": session.is_dev,
        "permissions": session.effective_permissions(),
    });
    let boot_text = boot
        .to_string()
        .replace('<', "\\u003c")
        .replace('>', "\\u003e");
    let crypto_source = CRYPTO_SOURCE;
    let sdk_source = SDK_SOURCE;
    let ui_kit_source = UI_KIT_SOURCE;
    format!(
        "<style id=\"vbox-plugin-base\">html,body{{background:transparent !important;}}</style><style id=\"vbox-ui-kit\">{ui_kit_source}</style><script>window.__VBOX_BOOT__={boot_text};</script><script>{crypto_source}</script><script>{sdk_source}</script>"
    )
}

fn find_tag_end(lower: &str, tag: &str) -> Option<usize> {
    let start = lower.find(tag)?;
    let rest = &lower[start..];
    let end = rest.find('>')?;
    Some(start + end + 1)
}

fn inject_plugin_head(text: &str, injection: &str, base_href: Option<&str>) -> String {
    let mut snippet = String::new();
    if let Some(href) = base_href {
        let escaped = href.replace('&', "&amp;").replace('"', "&quot;");
        snippet.push_str(&format!("<base href=\"{escaped}\">"));
    }
    snippet.push_str(injection);
    let lower = text.to_ascii_lowercase();
    if let Some(pos) = find_tag_end(&lower, "<head") {
        format!("{}{}{}", &text[..pos], snippet, &text[pos..])
    } else if let Some(pos) = find_tag_end(&lower, "<html") {
        format!("{}{}{}", &text[..pos], snippet, &text[pos..])
    } else {
        format!("{snippet}{text}")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FileStamp {
    exists: bool,
    len: u64,
    modified: Option<u128>,
}

impl FileStamp {
    fn missing() -> Self {
        Self {
            exists: false,
            len: 0,
            modified: None,
        }
    }
}

fn file_stamp(path: &Path) -> FileStamp {
    match fs::metadata(path) {
        Ok(meta) => FileStamp {
            exists: true,
            len: meta.len(),
            modified: meta
                .modified()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map(|duration| duration.as_nanos()),
        },
        Err(_) => FileStamp::missing(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DevWatchStamp {
    override_server: Option<String>,
    dev_server: Option<String>,
    available: bool,
    manifest: FileStamp,
    entry: FileStamp,
}

fn dev_watch_stamp(dev: &DevSnapshot) -> DevWatchStamp {
    let manifest = file_stamp(&dev.root.join("plugin.json"));
    let entry = if dev.available && dev.dev_server.is_none() {
        dev.entry
            .as_deref()
            .map(|rel| file_stamp(&dev.root.join(rel)))
            .unwrap_or_else(FileStamp::missing)
    } else {
        FileStamp::missing()
    };
    DevWatchStamp {
        override_server: dev.override_server.clone(),
        dev_server: dev.dev_server.clone(),
        available: dev.available,
        manifest,
        entry,
    }
}

/// 轮询已登记开发插件的 plugin.json / 目录入口变化，自动刷新清单并通知前端重载。
pub fn start_dev_watcher(app: AppHandle) {
    std::thread::spawn(move || {
        let mut last: HashMap<String, DevWatchStamp> = HashMap::new();
        let mut seeded = false;
        loop {
            std::thread::sleep(Duration::from_millis(650));
            if !seeded {
                let store = app.state::<ExtStore>();
                let snapshot = store.runtime().dev_snapshot();
                last.clear();
                for dev in snapshot {
                    last.insert(dev.key.clone(), dev_watch_stamp(&dev));
                }
                seeded = true;
                continue;
            }
            let store = app.state::<ExtStore>();
            let snapshot = store.runtime().dev_snapshot();
            let mut current_keys = HashSet::new();
            for dev in snapshot {
                let key = dev.key.clone();
                current_keys.insert(key.clone());
                let stamp = dev_watch_stamp(&dev);
                let Some(prev) = last.get(&key).cloned() else {
                    last.insert(key, stamp);
                    continue;
                };
                if prev == stamp {
                    continue;
                }
                let manifest_changed = prev.manifest != stamp.manifest
                    || prev.override_server != stamp.override_server
                    || prev.dev_server != stamp.dev_server
                    || prev.available != stamp.available;
                if manifest_changed {
                    let result = store.dev_refresh(&key);
                    let after = store
                        .runtime()
                        .dev_snapshot()
                        .into_iter()
                        .find(|item| item.key == key);
                    if let Some(after) = after {
                        last.insert(key.clone(), dev_watch_stamp(&after));
                    } else {
                        last.remove(&key);
                    }
                    let payload = match result {
                        Ok(info) => json!({
                            "key": key,
                            "manifestChanged": true,
                            "entryChanged": false,
                            "available": true,
                            "error": Value::Null,
                            "devServer": info.dev_server,
                        }),
                        Err(err) => json!({
                            "key": key,
                            "manifestChanged": true,
                            "entryChanged": false,
                            "available": false,
                            "error": err,
                            "devServer": Value::Null,
                        }),
                    };
                    let _ = app.emit("ext:dev-changed", payload);
                } else if prev.entry != stamp.entry {
                    last.insert(key.clone(), stamp);
                    let payload = json!({
                        "key": key,
                        "manifestChanged": false,
                        "entryChanged": true,
                        "available": true,
                        "error": Value::Null,
                    });
                    let _ = app.emit("ext:dev-changed", payload);
                } else {
                    last.insert(key, stamp);
                }
            }
            last.retain(|key, _| current_keys.contains(key));
        }
    });
}

/// 校验并规范化插件独立设置输入；禁用列表只保留清单声明的权限。
fn normalize_plugin_settings(
    declared: &[String],
    proxy_mode: &str,
    custom_proxy: Option<&str>,
    disabled_permissions: &[String],
    existing: &ExtPluginSettings,
) -> Result<ExtPluginSettings, String> {
    let mode = match proxy_mode.trim() {
        "global" => ProxyOverrideMode::Global,
        "direct" => ProxyOverrideMode::Direct,
        "system" => ProxyOverrideMode::System,
        "custom" => ProxyOverrideMode::Custom,
        other => {
            return Err(coded_error(
                "E_INVALID_ARGUMENT",
                format!("未知的代理模式: {other}"),
            ))
        }
    };
    let custom = match mode {
        ProxyOverrideMode::Custom => {
            let raw = custom_proxy.unwrap_or("").trim();
            if raw.is_empty() {
                return Err(coded_error("E_INVALID_ARGUMENT", "请填写自定义代理地址"));
            }
            vbox_core::net::normalize_proxy_url(raw).ok_or_else(|| {
                coded_error(
                    "E_INVALID_ARGUMENT",
                    "自定义代理地址无效（仅支持 http/https，可省略 http://）",
                )
            })?
        }
        _ => custom_proxy
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| existing.custom_proxy.clone()),
    };
    let mut disabled = Vec::new();
    for permission in disabled_permissions {
        if declared.iter().any(|item| item == permission) && !disabled.contains(permission) {
            disabled.push(permission.clone());
        }
    }
    Ok(ExtPluginSettings {
        proxy_mode: mode,
        custom_proxy: custom,
        disabled_permissions: disabled,
    })
}

fn validate_storage_key(key: &str) -> Result<(), String> {
    if key.is_empty() {
        return Err(coded_error("E_INVALID_ARGUMENT", "存储键不能为空"));
    }
    if key.chars().count() > MAX_STORAGE_KEY_CHARS {
        return Err(coded_error(
            "E_INVALID_ARGUMENT",
            format!("存储键最多 {MAX_STORAGE_KEY_CHARS} 个字符"),
        ));
    }
    if key.chars().any(|c| c.is_control()) {
        return Err(coded_error("E_INVALID_ARGUMENT", "存储键不能包含控制字符"));
    }
    Ok(())
}

fn read_storage_file(path: &Path) -> Result<HashMap<String, Value>, String> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(HashMap::new()),
        Err(err) => return Err(coded_error("E_INTERNAL", format!("读取插件存储失败: {err}"))),
    };
    if bytes.len() > MAX_STORAGE_BYTES {
        return Err(coded_error("E_STORAGE_QUOTA", "插件存储超过 1 MB 上限"));
    }
    serde_json::from_slice::<HashMap<String, Value>>(&bytes)
        .map_err(|err| coded_error("E_INTERNAL", format!("插件存储数据损坏: {err}")))
}

fn write_storage_file(path: &Path, data: &HashMap<String, Value>) -> Result<(), String> {
    let text = serde_json::to_string(data)
        .map_err(|err| coded_error("E_INTERNAL", format!("序列化插件存储失败: {err}")))?;
    if text.len() > MAX_STORAGE_BYTES {
        return Err(coded_error("E_STORAGE_QUOTA", "插件存储超过 1 MB 上限"));
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| coded_error("E_INTERNAL", format!("创建插件数据目录失败: {err}")))?;
    }
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, text)
        .map_err(|err| coded_error("E_INTERNAL", format!("写入插件存储失败: {err}")))?;
    match fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(first) => {
            if fs::remove_file(path).is_ok() && fs::rename(&tmp, path).is_ok() {
                return Ok(());
            }
            let _ = fs::remove_file(&tmp);
            Err(coded_error(
                "E_INTERNAL",
                format!("保存插件存储失败: {first}"),
            ))
        }
    }
}

/* ---------------- 插件播放缓存（player.cache） ---------------- */

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExtCacheEntry {
    value: Value,
    saved_at: u64,
    expires_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ExtCacheFile {
    version: u32,
    entries: HashMap<String, ExtCacheEntry>,
}

impl Default for ExtCacheFile {
    fn default() -> Self {
        Self {
            version: CACHE_FILE_VERSION,
            entries: HashMap::new(),
        }
    }
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis().min(u64::MAX as u128) as u64)
        .unwrap_or(0)
}

fn validate_cache_key(key: &str) -> Result<(), String> {
    if key.is_empty() {
        return Err(coded_error("E_INVALID_ARGUMENT", "缓存键不能为空"));
    }
    if key.chars().count() > MAX_CACHE_KEY_CHARS {
        return Err(coded_error(
            "E_INVALID_ARGUMENT",
            format!("缓存键最多 {MAX_CACHE_KEY_CHARS} 个字符"),
        ));
    }
    if key.chars().any(|c| c.is_control()) {
        return Err(coded_error("E_INVALID_ARGUMENT", "缓存键不能包含控制字符"));
    }
    Ok(())
}

fn read_cache_file(path: &Path) -> ExtCacheFile {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return ExtCacheFile::default(),
        Err(_) => return ExtCacheFile::default(),
    };
    if bytes.len() > MAX_CACHE_TOTAL_BYTES {
        return ExtCacheFile::default();
    }
    match serde_json::from_slice::<ExtCacheFile>(&bytes) {
        Ok(mut file) if file.version == CACHE_FILE_VERSION => {
            file.entries.retain(|key, entry| {
                validate_cache_key(key).is_ok()
                    && entry.saved_at > 0
                    && entry.expires_at > entry.saved_at
            });
            file
        }
        _ => ExtCacheFile::default(),
    }
}

fn write_cache_file(path: &Path, file: &ExtCacheFile) -> Result<(), String> {
    let text = serde_json::to_string(file)
        .map_err(|err| coded_error("E_INTERNAL", format!("序列化播放缓存失败: {err}")))?;
    if text.len() > MAX_CACHE_TOTAL_BYTES {
        return Err(coded_error("E_STORAGE_QUOTA", "播放缓存超过 8 MB 上限"));
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| coded_error("E_INTERNAL", format!("创建插件数据目录失败: {err}")))?;
    }
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, text)
        .map_err(|err| coded_error("E_INTERNAL", format!("写入播放缓存失败: {err}")))?;
    match fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(first) => {
            if fs::remove_file(path).is_ok() && fs::rename(&tmp, path).is_ok() {
                return Ok(());
            }
            let _ = fs::remove_file(&tmp);
            Err(coded_error(
                "E_INTERNAL",
                format!("保存播放缓存失败: {first}"),
            ))
        }
    }
}

fn remove_oldest_cache_entry(file: &mut ExtCacheFile) -> bool {
    let oldest = file
        .entries
        .iter()
        .min_by(|(left_key, left), (right_key, right)| {
            left.saved_at
                .cmp(&right.saved_at)
                .then_with(|| left_key.cmp(right_key))
        })
        .map(|(key, _)| key.clone());
    match oldest {
        Some(key) => file.entries.remove(&key).is_some(),
        None => false,
    }
}

fn cache_entry_wire_bytes(key: &str, entry: &ExtCacheEntry) -> usize {
    let key_len = serde_json::to_vec(key)
        .map(|bytes| bytes.len())
        .unwrap_or(usize::MAX / 4);
    let entry_len = serde_json::to_vec(entry)
        .map(|bytes| bytes.len())
        .unwrap_or(usize::MAX / 4);
    key_len.saturating_add(entry_len).saturating_add(2)
}

fn cache_file_estimated_bytes(file: &ExtCacheFile) -> usize {
    let mut total = 32usize;
    for (key, entry) in &file.entries {
        total = total.saturating_add(cache_entry_wire_bytes(key, entry));
    }
    total
}

fn trim_cache_to_limits(file: &mut ExtCacheFile) {
    while file.entries.len() > MAX_CACHE_ENTRIES {
        if !remove_oldest_cache_entry(file) {
            break;
        }
    }
    while !file.entries.is_empty() && cache_file_estimated_bytes(file) > MAX_CACHE_TOTAL_BYTES {
        if !remove_oldest_cache_entry(file) {
            break;
        }
    }
    // 估算包含少量包装开销误差，落盘前再做一次精确校验。
    while !file.entries.is_empty() {
        let bytes = serde_json::to_vec(file)
            .map(|value| value.len())
            .unwrap_or(usize::MAX);
        if bytes <= MAX_CACHE_TOTAL_BYTES {
            break;
        }
        if !remove_oldest_cache_entry(file) {
            break;
        }
    }
}

fn prune_expired_cache(file: &mut ExtCacheFile, now: u64) -> bool {
    let before = file.entries.len();
    file.entries.retain(|_, entry| entry.expires_at > now);
    before != file.entries.len()
}

impl ExtStore {
    pub fn dev_overview(&self) -> Vec<ExtDevSessionInfo> {
        self.runtime
            .dev_overview()
            .into_iter()
            .map(|info| self.decorate_dev_info(info))
            .collect()
    }

    pub fn dev_add_or_update(
        &self,
        dir: &Path,
        dev_server: Option<&str>,
    ) -> Result<ExtDevSessionInfo, String> {
        let override_server = normalize_dev_server_input(dev_server)?;
        let root = dir
            .canonicalize()
            .map_err(|err| format!("无法读取插件目录 {}: {err}", dir.display()))?;
        if !root.is_dir() {
            return Err("选择的路径不是目录".to_string());
        }
        let path = root.to_string_lossy().into_owned();
        let key = dev_key_for_path(&path);
        let mut plugin = load_dev_plugin(
            key.clone(),
            root,
            override_server.clone(),
            true,
            ExtPluginSettings::default(),
        );
        let Some(manifest) = plugin.manifest.as_ref() else {
            return Err(plugin
                .error
                .clone()
                .unwrap_or_else(|| "开发插件清单无效".to_string()));
        };
        if manifest.id.trim().is_empty() {
            return Err("开发插件清单缺少 id".to_string());
        }
        {
            let mut state = lock(&self.state);
            let old_state = state.clone();
            if let Some(entry) = state
                .dev
                .iter_mut()
                .find(|entry| dev_key_for_path(&entry.path) == key)
            {
                plugin.enabled = entry.enabled;
                plugin.settings = entry.settings.clone();
                entry.path = path;
                entry.dev_server = override_server;
            } else {
                state.dev.push(ExtDevStateEntry {
                    path,
                    enabled: true,
                    dev_server: override_server,
                    settings: ExtPluginSettings::default(),
                });
            }
            if let Err(err) = state.save(&self.state_path) {
                *state = old_state;
                return Err(err);
            }
        }
        let info = self.decorate_dev_info(plugin.info());
        self.runtime.upsert_dev(plugin);
        Ok(info)
    }

    pub fn dev_set_server(
        &self,
        key: &str,
        dev_server: Option<&str>,
    ) -> Result<ExtDevSessionInfo, String> {
        let override_server = normalize_dev_server_input(dev_server)?;
        let (path, enabled, settings) = {
            let state = lock(&self.state);
            let entry = state
                .dev
                .iter()
                .find(|entry| dev_key_for_path(&entry.path) == key)
                .ok_or_else(|| "开发插件不存在".to_string())?;
            (entry.path.clone(), entry.enabled, entry.settings.clone())
        };
        let plugin = load_dev_plugin(
            key.to_string(),
            PathBuf::from(&path),
            override_server.clone(),
            enabled,
            settings,
        );
        if plugin.manifest.is_none() {
            return Err(plugin
                .error
                .clone()
                .unwrap_or_else(|| "开发插件清单无效".to_string()));
        }
        {
            let mut state = lock(&self.state);
            let old_state = state.clone();
            let entry = state
                .dev
                .iter_mut()
                .find(|entry| dev_key_for_path(&entry.path) == key)
                .ok_or_else(|| "开发插件不存在".to_string())?;
            entry.dev_server = override_server;
            if let Err(err) = state.save(&self.state_path) {
                *state = old_state;
                return Err(err);
            }
        }
        let info = self.decorate_dev_info(plugin.info());
        self.runtime.upsert_dev(plugin);
        Ok(info)
    }

    pub fn dev_set_enabled(
        &self,
        key: &str,
        enabled: bool,
    ) -> Result<ExtDevSessionInfo, String> {
        if enabled {
            if let Some(rating) = self.dev_rating(key) {
                if !self.rating_allowed(&rating) {
                    return Err(Self::rating_blocked_error(&rating, "启用"));
                }
            }
        }
        let info = self.runtime.set_dev_enabled(key, enabled)?;
        let save_result = {
            let mut state = lock(&self.state);
            let old_state = state.clone();
            let result = match state
                .dev
                .iter_mut()
                .find(|entry| dev_key_for_path(&entry.path) == key)
            {
                Some(entry) => {
                    entry.enabled = enabled;
                    state.save(&self.state_path)
                }
                None => Err("开发插件不存在".to_string()),
            };
            if result.is_err() {
                *state = old_state;
            }
            result
        };
        if let Err(err) = save_result {
            let _ = self.runtime.set_dev_enabled(key, !enabled);
            return Err(err);
        }
        Ok(self.decorate_dev_info(info))
    }

    pub fn dev_refresh(&self, key: &str) -> Result<ExtDevSessionInfo, String> {
        let info = self.runtime.reload_dev(key)?;
        Ok(self.decorate_dev_info(info))
    }

    pub fn dev_remove(&self, key: &str) -> Result<(), String> {
        let exists_state = lock(&self.state)
            .dev
            .iter()
            .any(|entry| dev_key_for_path(&entry.path) == key);
        if !exists_state {
            return Err("开发插件不存在".to_string());
        }
        {
            let mut state = lock(&self.state);
            let old_state = state.clone();
            state
                .dev
                .retain(|entry| dev_key_for_path(&entry.path) != key);
            if let Err(err) = state.save(&self.state_path) {
                *state = old_state;
                return Err(err);
            }
        }
        let _ = self.runtime.remove_dev_entry(key);
        Ok(())
    }

    pub fn open_session_for_window(
        &self,
        key: &str,
        owner: &str,
    ) -> Result<ExtSessionInfo, String> {
        let info = self.open_session(key)?;
        self.runtime.set_session_owner(&info.session_id, owner);
        Ok(info)
    }

    pub fn close_window_sessions(&self, owner: &str) {
        self.runtime.close_window_sessions(owner);
    }

    pub fn open_session(&self, key: &str) -> Result<ExtSessionInfo, String> {
        if Self::safe_mode() {
            return Err(
                "已开启应用插件安全模式（VBOX_DISABLE_APP_PLUGINS=1），不能打开插件页面"
                    .to_string(),
            );
        }
        if key.starts_with(DEV_KEY_PREFIX) {
            if let Some(rating) = self.dev_rating(key) {
                if !self.rating_allowed(&rating) {
                    return Err(Self::rating_blocked_error(&rating, "打开"));
                }
            }
            return self.runtime.open_dev_session(key);
        }
        validate_id(key)?;
        let dir = self.root.join(key);
        match fs::symlink_metadata(&dir) {
            Ok(meta) if meta.is_dir() => {}
            _ => return Err(format!("应用插件不存在: {key}")),
        }
        let manifest = read_manifest_from_dir(&dir)
            .and_then(|manifest| validate_and_normalize(manifest, Some(&dir)))?;
        if manifest.id != key {
            return Err("插件目录与清单 id 不一致".to_string());
        }
        if !self.rating_allowed(&manifest.rating) {
            return Err(Self::rating_blocked_error(&manifest.rating, "打开"));
        }
        let (enabled, settings) = lock(&self.state)
            .plugins
            .get(key)
            .map(|entry| (entry.enabled, entry.settings.clone()))
            .unwrap_or((true, ExtPluginSettings::default()));
        if !enabled {
            return Err("插件已停用，请先在设置中启用".to_string());
        }
        self.runtime
            .create_session(key.to_string(), dir, manifest, false, None, settings)
    }

    fn runtime_session_with_permission(
        &self,
        session_id: &str,
        permission: &str,
    ) -> Result<RuntimeSession, String> {
        let session = self.runtime.session(session_id)?;
        if !session.has_permission(permission) {
            return Err(coded_error(
                "E_PERMISSION_DENIED",
                format!("插件未启用 {permission} 权限（未声明或已被用户禁用）"),
            ));
        }
        Ok(session)
    }

    fn storage_path(&self, session: &RuntimeSession) -> PathBuf {
        if session.is_dev {
            // 开发插件按稳定 dev key 隔离数据，避免与同 id 的正式安装插件互相污染。
            self.dev_data_root
                .join(&session.key)
                .join("storage.json")
        } else {
            self.data_root
                .join(&session.manifest.id)
                .join("storage.json")
        }
    }

    pub fn storage_get(&self, session_id: &str, key: &str) -> Result<Value, String> {
        let session = self.runtime_session_with_permission(session_id, "storage")?;
        validate_storage_key(key)?;
        let _guard = lock(&self.runtime.storage_lock);
        let data = read_storage_file(&self.storage_path(&session))?;
        Ok(match data.get(key) {
            Some(value) => json!({ "found": true, "value": value }),
            None => json!({ "found": false }),
        })
    }

    pub fn storage_set(&self, session_id: &str, key: &str, value: Value) -> Result<(), String> {
        let session = self.runtime_session_with_permission(session_id, "storage")?;
        validate_storage_key(key)?;
        let _guard = lock(&self.runtime.storage_lock);
        let path = self.storage_path(&session);
        let mut data = read_storage_file(&path)?;
        if !data.contains_key(key) && data.len() >= MAX_STORAGE_KEYS {
            return Err(coded_error(
                "E_STORAGE_QUOTA",
                format!("存储键数量不能超过 {MAX_STORAGE_KEYS} 个"),
            ));
        }
        data.insert(key.to_string(), value);
        write_storage_file(&path, &data)
    }

    pub fn storage_remove(&self, session_id: &str, key: &str) -> Result<(), String> {
        let session = self.runtime_session_with_permission(session_id, "storage")?;
        validate_storage_key(key)?;
        let _guard = lock(&self.runtime.storage_lock);
        let path = self.storage_path(&session);
        let mut data = read_storage_file(&path)?;
        if data.remove(key).is_some() {
            write_storage_file(&path, &data)?;
        }
        Ok(())
    }

    pub fn storage_clear(&self, session_id: &str) -> Result<(), String> {
        let session = self.runtime_session_with_permission(session_id, "storage")?;
        let _guard = lock(&self.runtime.storage_lock);
        let path = self.storage_path(&session);
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(coded_error(
                "E_INTERNAL",
                format!("清空插件存储失败: {err}"),
            )),
        }
    }

    pub fn storage_keys(&self, session_id: &str) -> Result<Vec<String>, String> {
        let session = self.runtime_session_with_permission(session_id, "storage")?;
        let _guard = lock(&self.runtime.storage_lock);
        let data = read_storage_file(&self.storage_path(&session))?;
        let mut keys: Vec<String> = data.into_keys().collect();
        keys.sort();
        Ok(keys)
    }

    /* ---------------- 播放缓存（player.cache，独立文件，不占 storage 配额） ---------------- */

    fn cache_path(&self, session: &RuntimeSession) -> PathBuf {
        if session.is_dev {
            self.dev_data_root
                .join(&session.key)
                .join(CACHE_FILE_NAME)
        } else {
            self.data_root
                .join(&session.manifest.id)
                .join(CACHE_FILE_NAME)
        }
    }

    pub fn cache_get(&self, session_id: &str, key: &str) -> Result<Option<Value>, String> {
        let session = self.runtime_session_with_permission(session_id, "player")?;
        validate_cache_key(key)?;
        let _guard = lock(&self.runtime.playback_cache_lock);
        let path = self.cache_path(&session);
        let mut data = read_cache_file(&path);
        let now = now_millis();
        let Some(entry) = data.entries.get(key).cloned() else {
            return Ok(None);
        };
        if entry.expires_at <= now {
            data.entries.remove(key);
            let _ = write_cache_file(&path, &data);
            return Ok(None);
        }
        let value = serde_json::to_value(entry)
            .map_err(|err| coded_error("E_INTERNAL", format!("序列化播放缓存失败: {err}")))?;
        Ok(Some(value))
    }

    pub fn cache_set(
        &self,
        session_id: &str,
        key: &str,
        value: Value,
        ttl_sec: Option<f64>,
        expires_at: Option<f64>,
    ) -> Result<(), String> {
        let session = self.runtime_session_with_permission(session_id, "player")?;
        validate_cache_key(key)?;
        let value_bytes = serde_json::to_vec(&value)
            .map_err(|err| coded_error("E_INTERNAL", format!("序列化缓存值失败: {err}")))?;
        if value_bytes.len() > MAX_CACHE_ENTRY_BYTES {
            return Err(coded_error(
                "E_STORAGE_QUOTA",
                "播放缓存单条值不能超过 1 MB",
            ));
        }
        let ttl = match ttl_sec {
            Some(raw) => {
                if !raw.is_finite() {
                    return Err(coded_error("E_INVALID_ARGUMENT", "缓存 ttlSec 必须是有限数字"));
                }
                raw.clamp(MIN_CACHE_TTL_SEC, MAX_CACHE_TTL_SEC)
            }
            None => DEFAULT_CACHE_TTL_SEC,
        };
        let explicit_expires = match expires_at {
            Some(raw) => {
                if !raw.is_finite() || raw <= 0.0 {
                    return Err(coded_error(
                        "E_INVALID_ARGUMENT",
                        "缓存 expiresAt 必须是正数毫秒时间戳",
                    ));
                }
                Some(raw.round().min(u64::MAX as f64) as u64)
            }
            None => None,
        };
        let now = now_millis();
        let ttl_ms = (ttl * 1000.0).round().clamp(0.0, u64::MAX as f64) as u64;
        let mut effective_expires = now.saturating_add(ttl_ms);
        if let Some(explicit) = explicit_expires {
            effective_expires = effective_expires.min(explicit);
        }

        let _guard = lock(&self.runtime.playback_cache_lock);
        let path = self.cache_path(&session);
        let mut data = read_cache_file(&path);
        prune_expired_cache(&mut data, now);
        if effective_expires <= now {
            if data.entries.remove(key).is_some() {
                write_cache_file(&path, &data)?;
            }
            return Ok(());
        }
        data.entries.insert(
            key.to_string(),
            ExtCacheEntry {
                value,
                saved_at: now,
                expires_at: effective_expires,
            },
        );
        trim_cache_to_limits(&mut data);
        write_cache_file(&path, &data)
    }

    pub fn cache_remove(&self, session_id: &str, key: &str) -> Result<(), String> {
        let session = self.runtime_session_with_permission(session_id, "player")?;
        validate_cache_key(key)?;
        let _guard = lock(&self.runtime.playback_cache_lock);
        let path = self.cache_path(&session);
        let mut data = read_cache_file(&path);
        if data.entries.remove(key).is_some() {
            write_cache_file(&path, &data)?;
        }
        Ok(())
    }

    pub fn cache_clear(&self, session_id: &str) -> Result<(), String> {
        let session = self.runtime_session_with_permission(session_id, "player")?;
        let _guard = lock(&self.runtime.playback_cache_lock);
        let path = self.cache_path(&session);
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(coded_error(
                "E_INTERNAL",
                format!("清空播放缓存失败: {err}"),
            )),
        }
    }

    pub fn cache_keys(&self, session_id: &str) -> Result<Vec<String>, String> {
        let session = self.runtime_session_with_permission(session_id, "player")?;
        let _guard = lock(&self.runtime.playback_cache_lock);
        let path = self.cache_path(&session);
        let now = now_millis();
        let data = read_cache_file(&path);
        let mut keys: Vec<String> = data
            .entries
            .into_iter()
            .filter(|(_, entry)| entry.expires_at > now)
            .map(|(key, _)| key)
            .collect();
        keys.sort();
        Ok(keys)
    }

    /* ---------------- 账号与 Cookie ---------------- */

    fn auth_session(&self, session_id: &str) -> Result<RuntimeSession, String> {
        self.runtime_session_with_permission(session_id, "auth")
    }

    /// 是否有登录态（Cookie 容器或 token 存储任一非空，不含明文）。
    pub fn auth_status(&self, session_id: &str) -> Result<Value, String> {
        let session = self.auth_session(session_id)?;
        Ok(json!({
            "loggedIn": !session.cookie_jar.is_empty() || !session.auth_token.is_empty()
        }))
    }

    /// 读取 `openLogin` 捕获并持久化的登录令牌（仅 token 体系登录存在）。
    pub fn auth_get_token(&self, session_id: &str) -> Result<Option<String>, String> {
        let session = self.auth_session(session_id)?;
        Ok(session.auth_token.get())
    }

    /// 退出登录：清空该插件的 Cookie 容器与登录令牌。
    pub fn auth_logout(&self, session_id: &str) -> Result<(), String> {
        let session = self.auth_session(session_id)?;
        session.cookie_jar.clear();
        session.auth_token.clear();
        Ok(())
    }

    /// 读取登录页地址并校验：必须是 http/https、命中该插件 net 白名单。
    fn validate_login_url(&self, session: &RuntimeSession, raw: &str) -> Result<Url, String> {
        let url = Url::parse(raw)
            .map_err(|err| coded_error("E_INVALID_ARGUMENT", format!("登录地址无效: {err}")))?;
        if url.scheme() != "http" && url.scheme() != "https" {
            return Err(coded_error("E_NOT_ALLOWED", "登录地址只允许 http/https"));
        }
        if !net_host_allowed(&session.manifest.net, &url) {
            return Err(coded_error(
                "E_NOT_ALLOWED",
                format!(
                    "登录地址不在 net 白名单内: {}",
                    url.host_str().unwrap_or("?")
                ),
            ));
        }
        Ok(url)
    }

    /// 流令牌有效期：1 小时（过期后插件需重新签发）。
    const STREAM_TOKEN_TTL_MS: u128 = 3_600_000;

    /// 下载 CENC 加密源并解密到共享缓存，返回可直接交给 `/stream/<token>` 的本地明文文件。
    ///
    /// 请求头已由宿主合并并注入容器 Cookie；白名单已在调用方校验。
    fn open_cenc_cache_file(
        &self,
        raw_url: &str,
        headers: &[(String, String)],
        raw_key: &str,
        proxy: &ProxyOverride,
    ) -> Result<PathBuf, String> {
        crate::media_crypto::parse_decrypt_key(raw_key)
            .map_err(|err| coded_error("E_INVALID_ARGUMENT", err))?;
        let cache_dir = lock(&self.runtime.media_cache_root)
            .clone()
            .ok_or_else(|| coded_error("E_INTERNAL", "媒体缓存目录尚未初始化"))?;
        crate::media_crypto::fetch_and_decrypt_to_cache_with_proxy(
            &cache_dir, raw_url, headers, raw_key, proxy,
        )
            .map_err(|err| {
                if err.contains("下载") || err.contains("HTTP") || err.contains("读取") || err.contains("过大") || err.contains("为空") {
                    coded_error("E_NETWORK", err)
                } else {
                    coded_error("E_DECODE", format!("媒体解密失败: {err}"))
                }
            })
    }

    /// 为应用插件签发一个带登录态的流代理地址（复用 HlsProxy 边下边播会话）。
    ///
    /// - 校验 `media` 权限与源地址 net 白名单；
    /// - 合并插件自定义请求头，禁止插件伪造 Cookie/Host 等宿主控制头；
    /// - 注入该插件隔离 Cookie 容器里匹配源地址的登录态；
    /// - 返回本地 `/hls/<id>/playlist.m3u8` 令牌地址、会话 id 与过期时间。
    pub fn stream_open(
        &self,
        session_id: &str,
        source: &Value,
        hls: &Arc<crate::hls_proxy::HlsProxy>,
    ) -> Result<Value, String> {
        let session = self.runtime_session_with_permission(session_id, "media")?;
        let raw_url = source
            .get("url")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        if raw_url.is_empty() {
            return Err(coded_error("E_INVALID_ARGUMENT", "media.stream 需要有效的 URL"));
        }
        let url = Url::parse(raw_url)
            .map_err(|err| coded_error("E_INVALID_ARGUMENT", format!("流地址无效: {err}")))?;
        if url.scheme() != "http" && url.scheme() != "https" {
            return Err(coded_error(
                "E_PERMISSION_DENIED",
                "media.stream 仅允许 http(s) 地址",
            ));
        }
        if !net_host_allowed(&session.manifest.net, &url) {
            return Err(coded_error(
                "E_PERMISSION_DENIED",
                format!(
                    "流地址不在 net 白名单内: {}",
                    url.host_str().unwrap_or("?")
                ),
            ));
        }

        // 合并请求头：插件自定义头（过滤宿主控制头）+ 会话 Cookie 容器。
        let mut headers: Vec<(String, String)> = Vec::new();
        if let Some(map) = source.get("headers").and_then(Value::as_object) {
            for (name, value) in map {
                let lower = name.to_ascii_lowercase();
                if matches!(
                    lower.as_str(),
                    "host"
                        | "cookie"
                        | "content-length"
                        | "connection"
                        | "transfer-encoding"
                        | "upgrade"
                        | "expect"
                        | "proxy-connection"
                ) {
                    continue;
                }
                let Some(value) = value.as_str() else {
                    return Err(coded_error(
                        "E_INVALID_ARGUMENT",
                        format!("请求头 {name} 的值必须是字符串"),
                    ));
                };
                headers.push((name.clone(), value.to_string()));
            }
        }
        if let Some(referer) = source.get("referer").and_then(Value::as_str) {
            if !referer.trim().is_empty() {
                headers.push(("Referer".to_string(), referer.trim().to_string()));
            }
        }
        if let Some(ua) = source.get("userAgent").and_then(Value::as_str) {
            if !ua.trim().is_empty() {
                headers.push(("User-Agent".to_string(), ua.trim().to_string()));
            }
        }
        // 登录态由宿主容器注入（含受控 cookieBridge），覆盖插件可能伪造的 Cookie。
        if let Some(cookie) = session
            .cookie_jar
            .request_header(&url, session.manifest.cookie_bridge())
        {
            headers.retain(|(name, _)| name.to_ascii_lowercase() != "cookie");
            headers.push(("Cookie".to_string(), cookie));
        }

        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let expires_at = now + Self::STREAM_TOKEN_TTL_MS;

        // CENC 加密直链：解密到本地缓存后经 /stream 按 Range 返回明文 MP4。
        let decrypt_key = source
            .get("decryptKey")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty());
        let is_hls = crate::hls_proxy::is_hls_url(raw_url);
        let proxy_override = session.proxy_override();
        if let (Some(raw_key), false) = (decrypt_key, is_hls) {
            let local_path = self.open_cenc_cache_file(raw_url, &headers, raw_key, &proxy_override)?;
            let id = next_token();
            let base = vbox_core::proxy::local_base()
                .ok_or_else(|| coded_error("E_INTERNAL", "本地服务尚未就绪"))?;
            let proxy_url = format!("{}/stream/{id}", base.trim_end_matches('/'));
            self.runtime.put_stream_token_with_proxy(
                id.clone(),
                session_id.to_string(),
                expires_at,
                String::new(),
                Vec::new(),
                false,
                Some(local_path),
                proxy_override.clone(),
            );
            return Ok(json!({
                "url": proxy_url,
                "sessionId": id,
                "expiresAt": expires_at,
            }));
        }

        // HLS 源交给 HlsProxy（清单/分片重写 + 缓存 + Range）；普通直链走 /stream 流式转发。
        let (token_id, proxy_url, local_file) = if is_hls {
            let created = hls
                .create_session_with_meta_proxy(raw_url, &headers, None, &proxy_override)
                .map_err(|err| coded_error("E_INTERNAL", format!("创建流代理失败: {err}")))?;
            (created.id.clone(), created.url, None)
        } else {
            let id = next_token();
            let base = vbox_core::proxy::local_base()
                .ok_or_else(|| coded_error("E_INTERNAL", "本地服务尚未就绪"))?;
            let url = format!("{}/stream/{id}", base.trim_end_matches('/'));
            (id, url, None)
        };
        self.runtime.put_stream_token_with_proxy(
            token_id.clone(),
            session_id.to_string(),
            expires_at,
            if is_hls { proxy_url.clone() } else { raw_url.to_string() },
            if is_hls { Vec::new() } else { headers },
            is_hls,
            local_file,
            proxy_override,
        );

        Ok(json!({
            "url": proxy_url,
            "sessionId": token_id,
            "expiresAt": expires_at,
        }))
    }

    /// 释放流令牌。HLS 令牌同时关闭对应 HlsProxy 会话；直链令牌只失效令牌。
    /// 只能释放本插件会话签发的令牌。
    pub fn stream_release(
        &self,
        session_id: &str,
        token_id: &str,
        hls: &Arc<crate::hls_proxy::HlsProxy>,
    ) -> Result<(), String> {
        // 先校验归属并取出令牌（失败时不关闭任何会话）。
        let token = self.runtime.take_stream_token(token_id, session_id)?;
        if token.local_hls {
            hls.close_session(token_id);
        }
        Ok(())
    }
}

/* ---------------- Tauri 命令 ---------------- */

#[tauri::command]
pub fn ext_overview(store: State<'_, ExtStore>) -> ExtOverview {
    store.overview()
}

#[tauri::command]
pub fn ext_cancel(store: State<'_, ExtStore>, token: String) -> Result<(), String> {
    store.cancel_staging(&token)
}

/// 打开原生文件选择框并校验插件包（取消返回 None）。
#[tauri::command]
pub async fn ext_pick_package(app: AppHandle) -> Result<Option<ExtPreview>, String> {
    tauri::async_runtime::spawn_blocking(move || -> Result<Option<ExtPreview>, String> {
        let picked = rfd::FileDialog::new()
            .set_title("导入 VBox 插件包")
            .add_filter("VBox 插件包", &["vboxpkg"])
            .pick_file();
        let Some(path) = picked else {
            return Ok(None);
        };
        let store = app.state::<ExtStore>();
        store.import_local_package(&path).map(Some)
    })
    .await
    .map_err(|err| format!("导入任务失败: {err}"))?
}

/// 通过路径导入（供拖拽 / 调试使用；前端仍应只把用户选择的文件传进来）。
#[tauri::command]
pub async fn ext_inspect_archive(app: AppHandle, path: String) -> Result<ExtPreview, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let store = app.state::<ExtStore>();
        store.import_local_package(Path::new(&path))
    })
    .await
    .map_err(|err| format!("导入任务失败: {err}"))?
}

/// 从 HTTPS 直链下载插件包并校验（可选 sha256），返回待确认信息。
#[tauri::command]
pub async fn ext_download(
    app: AppHandle,
    url: String,
    sha256: Option<String>,
) -> Result<ExtPreview, String> {
    let url = url.trim().to_string();
    let expected = normalize_sha256(sha256)?;
    tauri::async_runtime::spawn_blocking(move || {
        let store = app.state::<ExtStore>();
        store.download_and_stage(&url, expected.as_deref())
    })
    .await
    .map_err(|err| format!("下载任务失败: {err}"))?
}

#[tauri::command]
pub fn ext_commit(store: State<'_, ExtStore>, token: String) -> Result<ExtOverview, String> {
    store.commit_staging(&token)?;
    Ok(store.overview())
}

/* ---------------- 插件仓库命令 ---------------- */

/// 读取官方插件库与已添加的自定义仓库索引，并合并已安装版本与可更新状态。
#[tauri::command]
pub async fn ext_repo_refresh(app: AppHandle) -> Result<ExtRepoOverview, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let store = app.state::<ExtStore>();
        store.repo_overview()
    })
    .await
    .map_err(|err| format!("读取插件仓库任务失败: {err}"))
}

#[tauri::command]
pub fn ext_repo_add(store: State<'_, ExtStore>, url: String) -> Result<(), String> {
    store.add_repo(&url)
}

#[tauri::command]
pub fn ext_repo_remove(store: State<'_, ExtStore>, url: String) -> Result<(), String> {
    store.remove_repo(&url)
}

#[tauri::command]
pub fn ext_set_enabled(
    store: State<'_, ExtStore>,
    id: String,
    enabled: bool,
) -> Result<ExtOverview, String> {
    store.set_enabled(&id, enabled)
}

/// 开启/关闭「显示 R18 插件」。
#[tauri::command]
pub fn ext_set_show_r18(
    store: State<'_, ExtStore>,
    show: bool,
) -> Result<ExtOverview, String> {
    store.set_show_r18(show)
}

/// 保存单个应用插件的独立设置：代理覆盖（global / direct / system / custom）与权限启用状态。
#[tauri::command]
pub fn ext_set_plugin_settings(
    store: State<'_, ExtStore>,
    id: String,
    proxy_mode: String,
    custom_proxy: Option<String>,
    disabled_permissions: Vec<String>,
) -> Result<ExtOverview, String> {
    store.set_plugin_settings(&id, proxy_mode, custom_proxy, disabled_permissions)
}

/// 保存单个开发插件的独立设置。
#[tauri::command]
pub fn ext_dev_set_plugin_settings(
    store: State<'_, ExtStore>,
    key: String,
    proxy_mode: String,
    custom_proxy: Option<String>,
    disabled_permissions: Vec<String>,
) -> Result<ExtDevSessionInfo, String> {
    store.dev_set_plugin_settings(&key, proxy_mode, custom_proxy, disabled_permissions)
}

#[tauri::command]
pub fn ext_uninstall(store: State<'_, ExtStore>, id: String) -> Result<ExtOverview, String> {
    store.uninstall(&id)
}

#[tauri::command]
pub fn ext_open_dir(app: AppHandle, store: State<'_, ExtStore>) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    fs::create_dir_all(&store.root).map_err(|err| format!("创建应用插件目录失败: {err}"))?;
    app.opener()
        .open_path(store.root.to_string_lossy().into_owned(), None::<&str>)
        .map_err(|err| format!("打开应用插件目录失败: {err}"))
}

/* ---------------- 运行时命令 ---------------- */

#[tauri::command]
pub fn ext_session_open(
    store: State<'_, ExtStore>,
    window: tauri::WebviewWindow,
    key: String,
) -> Result<ExtSessionInfo, String> {
    store.open_session_for_window(&key, window.label())
}

#[tauri::command]
pub fn ext_session_close(store: State<'_, ExtStore>, sid: String) -> Result<(), String> {
    store.runtime().close_session(&sid);
    Ok(())
}

#[tauri::command]
pub fn ext_dev_overview(store: State<'_, ExtStore>) -> Vec<ExtDevSessionInfo> {
    store.dev_overview()
}

/// 打开原生文件选择框（插件统一文件选择能力）。
///
/// 只把用户明确选择的普通文件路径/大小返回给宿主桥接层；
/// 插件实际能否使用某文件仍由对应能力（如 subtitle 只能加载本会话选过的路径）校验。
#[tauri::command]
pub async fn ext_pick_files(
    options: Option<ExtFilePickOptions>,
) -> Result<Vec<ExtPickedFile>, String> {
    let opts = normalize_file_pick_options(options)?;
    tauri::async_runtime::spawn_blocking(move || -> Result<Vec<ExtPickedFile>, String> {
        let mut dialog = rfd::FileDialog::new();
        if let Some(title) = opts
            .title
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            dialog = dialog.set_title(title);
        }
        for filter in opts.filters.unwrap_or_default() {
            let name = if filter.name.trim().is_empty() {
                "文件"
            } else {
                filter.name.trim()
            };
            let exts: Vec<&str> = filter.extensions.iter().map(String::as_str).collect();
            if !exts.is_empty() {
                dialog = dialog.add_filter(name, &exts);
            }
        }
        let paths: Vec<PathBuf> = if opts.multiple.unwrap_or(false) {
            dialog.pick_files().unwrap_or_default()
        } else {
            dialog.pick_file().into_iter().collect()
        };
        let mut files = Vec::new();
        for path in paths {
            let Ok(meta) = fs::metadata(&path) else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            files.push(ExtPickedFile {
                path: path.to_string_lossy().into_owned(),
                name,
                size: meta.len(),
            });
        }
        Ok(files)
    })
    .await
    .map_err(|err| format!("文件选择任务失败: {err}"))?
}

fn normalize_file_pick_options(
    options: Option<ExtFilePickOptions>,
) -> Result<ExtFilePickOptions, String> {
    let mut options = options.unwrap_or_default();
    let title = options.title.take().unwrap_or_default();
    let title = title.trim();
    if title.chars().count() > 80 || title.chars().any(|c| c.is_control()) {
        return Err("文件选择框标题必须为不超过 80 个字符的单行文本".to_string());
    }
    let raw_filters = options.filters.take().unwrap_or_default();
    if raw_filters.len() > 8 {
        return Err("文件类型过滤器最多 8 项".to_string());
    }
    let mut filters = Vec::new();
    for filter in raw_filters {
        let name = filter.name.trim();
        if name.chars().count() > 40 || name.chars().any(|c| c.is_control()) {
            return Err("文件类型过滤器名称不合法".to_string());
        }
        if filter.extensions.len() > 16 {
            return Err("单个文件类型过滤器的扩展名最多 16 项".to_string());
        }
        let mut extensions: Vec<String> = Vec::new();
        for raw in filter.extensions {
            let ext = raw.trim().trim_start_matches('.').to_ascii_lowercase();
            if ext.is_empty() || ext.len() > 16 || !ext.bytes().all(|b| b.is_ascii_alphanumeric()) {
                return Err(format!("文件扩展名不合法: {raw}"));
            }
            if !extensions.iter().any(|known| known == &ext) {
                extensions.push(ext);
            }
        }
        if extensions.is_empty() {
            continue;
        }
        filters.push(ExtFileFilter {
            name: if name.is_empty() {
                "文件".to_string()
            } else {
                name.to_string()
            },
            extensions,
        });
    }
    let filtered = !filters.is_empty();
    options.title = if title.is_empty() {
        None
    } else {
        Some(title.to_string())
    };
    options.filters = if filtered { Some(filters) } else { None };
    options.multiple = Some(options.multiple.unwrap_or(false));
    Ok(options)
}

/// 打开原生目录选择框，只返回所选目录路径（取消返回 None）。
#[tauri::command]
pub async fn ext_dev_pick_dir() -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let picked = rfd::FileDialog::new()
            .set_title("选择应用插件开发目录")
            .pick_folder();
        Ok(picked.map(|path| path.to_string_lossy().into_owned()))
    })
    .await
    .map_err(|err| format!("选择插件目录失败: {err}"))?
}

/// 打开原生目录选择框（可多选），返回所选目录路径列表（取消返回空列表）。
#[tauri::command]
pub async fn ext_dev_pick_dirs() -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let picked = rfd::FileDialog::new()
            .set_title("选择应用插件开发目录（可多选）")
            .pick_folders();
        Ok(picked
            .map(|paths| {
                paths
                    .into_iter()
                    .map(|path| path.to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default())
    })
    .await
    .map_err(|err| format!("选择插件目录失败: {err}"))?
}

/// 登记或更新本地开发插件目录；dev_server 可覆盖清单中的 `dev.url`。
#[tauri::command]
pub async fn ext_dev_open(
    app: AppHandle,
    path: String,
    dev_server: Option<String>,
) -> Result<ExtDevSessionInfo, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let store = app.state::<ExtStore>();
        store.dev_add_or_update(Path::new(&path), dev_server.as_deref())
    })
    .await
    .map_err(|err| format!("打开开发插件失败: {err}"))?
}

#[tauri::command]
pub fn ext_dev_set_server(
    store: State<'_, ExtStore>,
    key: String,
    dev_server: Option<String>,
) -> Result<ExtDevSessionInfo, String> {
    store.dev_set_server(&key, dev_server.as_deref())
}

#[tauri::command]
pub fn ext_dev_set_enabled(
    store: State<'_, ExtStore>,
    key: String,
    enabled: bool,
) -> Result<ExtDevSessionInfo, String> {
    store.dev_set_enabled(&key, enabled)
}

/// 重新读取 manifest 并让旧页面会话失效，下次打开时拿到新清单。
#[tauri::command]
pub fn ext_dev_refresh(
    store: State<'_, ExtStore>,
    key: String,
) -> Result<ExtDevSessionInfo, String> {
    store.dev_refresh(&key)
}

#[tauri::command]
pub fn ext_dev_close(store: State<'_, ExtStore>, key: String) -> Result<(), String> {
    store.dev_remove(&key)
}

#[tauri::command]
pub async fn ext_net_request(
    app: AppHandle,
    sid: String,
    request: Value,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let store = app.state::<ExtStore>();
        store.runtime().net_request(&sid, &request)
    })
    .await
    .map_err(|err| format!("网络请求任务失败: {err}"))?
}

#[tauri::command]
pub fn ext_storage_get(
    store: State<'_, ExtStore>,
    sid: String,
    key: String,
) -> Result<Value, String> {
    store.storage_get(&sid, &key)
}

#[tauri::command]
pub fn ext_storage_set(
    store: State<'_, ExtStore>,
    sid: String,
    key: String,
    value: Value,
) -> Result<(), String> {
    store.storage_set(&sid, &key, value)
}

#[tauri::command]
pub fn ext_storage_remove(
    store: State<'_, ExtStore>,
    sid: String,
    key: String,
) -> Result<(), String> {
    store.storage_remove(&sid, &key)
}

#[tauri::command]
pub fn ext_storage_clear(store: State<'_, ExtStore>, sid: String) -> Result<(), String> {
    store.storage_clear(&sid)
}

#[tauri::command]
pub fn ext_storage_keys(store: State<'_, ExtStore>, sid: String) -> Result<Vec<String>, String> {
    store.storage_keys(&sid)
}

#[tauri::command]
pub fn ext_cache_get(
    store: State<'_, ExtStore>,
    sid: String,
    key: String,
) -> Result<Option<Value>, String> {
    store.cache_get(&sid, &key)
}

#[tauri::command]
pub fn ext_cache_set(
    store: State<'_, ExtStore>,
    sid: String,
    key: String,
    value: Value,
    ttl_sec: Option<f64>,
    expires_at: Option<f64>,
) -> Result<(), String> {
    store.cache_set(&sid, &key, value, ttl_sec, expires_at)
}

#[tauri::command]
pub fn ext_cache_remove(store: State<'_, ExtStore>, sid: String, key: String) -> Result<(), String> {
    store.cache_remove(&sid, &key)
}

#[tauri::command]
pub fn ext_cache_clear(store: State<'_, ExtStore>, sid: String) -> Result<(), String> {
    store.cache_clear(&sid)
}

#[tauri::command]
pub fn ext_cache_keys(store: State<'_, ExtStore>, sid: String) -> Result<Vec<String>, String> {
    store.cache_keys(&sid)
}

/// 为应用插件签发带登录态的流代理地址（复用 HlsProxy 边下边播会话）。
#[tauri::command]
pub async fn ext_media_stream(
    app: AppHandle,
    sid: String,
    source: Value,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let store = app.state::<ExtStore>();
        let hls = app
            .state::<Arc<crate::hls_proxy::HlsProxy>>()
            .inner()
            .clone();
        store.stream_open(&sid, &source, &hls)
    })
    .await
    .map_err(|err| format!("流代理任务失败: {err}"))?
}

/// 释放流令牌并关闭对应 HlsProxy 会话（仅本插件会话签发的令牌可释放）。
#[tauri::command]
pub fn ext_media_stream_release(
    store: State<'_, ExtStore>,
    hls: State<'_, Arc<crate::hls_proxy::HlsProxy>>,
    sid: String,
    token: String,
) -> Result<(), String> {
    store.stream_release(&sid, &token, &hls)
}

/// 查询插件登录态（只返回是否登录，不含 Cookie 明文）。
#[tauri::command]
pub fn ext_auth_status(store: State<'_, ExtStore>, sid: String) -> Result<Value, String> {
    store.auth_status(&sid)
}

/// 读取 `openLogin` 为 token 体系站点捕获并持久化的登录令牌；没有时返回 null。
#[tauri::command]
pub fn ext_auth_get_token(
    store: State<'_, ExtStore>,
    sid: String,
) -> Result<Option<String>, String> {
    store.auth_get_token(&sid)
}

/// 退出插件登录态：清空该插件隔离的 Cookie 容器与登录令牌。
#[tauri::command]
pub fn ext_auth_logout(store: State<'_, ExtStore>, sid: String) -> Result<(), String> {
    store.auth_logout(&sid)
}

const MAX_AUTH_TOKEN_CHARS: usize = 8192;
const MAX_AUTH_TOKEN_KEY_CHARS: usize = 128;
const MAX_AUTH_TOKEN_PATH_CHARS: usize = 128;

fn value_to_token_string(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        }
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

/// 解析登录窗口 storage 里的原始字符串，按 `tokenPath`（如 `value` / `data.token`）
/// 或常见字段（`value` / `token` / `accessToken` / `access_token` / `tokenValue`）
/// 提取令牌；普通非 JSON 字符串按原值处理。
fn parse_auth_token_value(raw: &str, token_path: Option<&str>) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parsed = serde_json::from_str::<Value>(trimmed).ok();
    let path = token_path.map(str::trim).filter(|p| !p.is_empty());
    let candidate = if let Some(path) = path {
        let mut current = parsed.as_ref()?;
        for segment in path.split('.').map(str::trim).filter(|s| !s.is_empty()) {
            match current {
                Value::Object(map) => current = map.get(segment)?,
                Value::Array(list) => {
                    let index: usize = segment.parse().ok()?;
                    current = list.get(index)?;
                }
                _ => return None,
            }
        }
        value_to_token_string(current)?
    } else {
        match parsed.as_ref() {
            Some(Value::String(text)) => {
                if text.trim().is_empty() {
                    return None;
                }
                text.trim().to_string()
            }
            Some(Value::Object(map)) => ["value", "token", "accessToken", "access_token", "tokenValue"]
                .iter()
                .find_map(|key| map.get(*key).and_then(value_to_token_string))?,
            Some(Value::Number(number)) => number.to_string(),
            Some(_) => return None,
            None => trimmed.to_string(),
        }
    };
    let token = candidate.trim();
    if token.is_empty()
        || token.chars().count() > MAX_AUTH_TOKEN_CHARS
        || token.chars().any(|c| c.is_control())
    {
        return None;
    }
    Some(token.to_string())
}

/// 生成读取登录窗口 localStorage / sessionStorage 某键的脚本。
/// 返回 `JSON.stringify({ raw })`，由 `parse_storage_callback_result` 解包。
fn build_storage_read_script(key: &str, area: &str) -> String {
    let store = if area == "session" {
        "sessionStorage"
    } else {
        "localStorage"
    };
    let key_json = serde_json::to_string(key).unwrap_or_else(|_| "\"\"".to_string());
    format!(
        "(function(){{try{{var s=window.{store};var v=s?s.getItem({key_json}):null;return JSON.stringify({{raw:(v===null||v===undefined)?null:String(v)}});}}catch(e){{return JSON.stringify({{raw:null}});}}}})()"
    )
}

/// 解包 Tauri `eval_with_callback` 返回的（可能多层 JSON 编码的）结果。
fn parse_storage_callback_result(raw: &str) -> Option<String> {
    let mut value: Value = serde_json::from_str(raw).ok()?;
    for _ in 0..4 {
        match value {
            Value::String(text) => {
                let trimmed = text.trim();
                if trimmed.starts_with('{') || trimmed.starts_with('"') {
                    if let Ok(next) = serde_json::from_str::<Value>(trimmed) {
                        value = next;
                        continue;
                    }
                }
                return Some(text);
            }
            Value::Object(map) => {
                return map.get("raw").and_then(Value::as_str).map(str::to_string);
            }
            _ => return None,
        }
    }
    None
}

fn read_login_storage_raw(
    window: &tauri::WebviewWindow,
    key: &str,
    area: &str,
) -> Option<String> {
    let script = build_storage_read_script(key, area);
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    if window
        .eval_with_callback(script, move |result| {
            let _ = tx.send(result);
        })
        .is_err()
    {
        return None;
    }
    rx.recv_timeout(Duration::from_millis(1_200))
        .ok()
        .and_then(|raw| parse_storage_callback_result(&raw))
}

/// 打开独立登录 WebView，等待登录成功后把 Cookie / 令牌写入该插件的隔离存储。
///
/// `options` 可含：
/// - `url`：登录页地址（必须命中该插件 net 白名单）；
/// - `readyCookie`：判定登录成功的 Cookie 名，默认 `sessionid`（未设置 `readyTokenKey` 时生效）；
/// - `readyTokenKey`：判定登录成功的 Web Storage 键（设置后进入 token 模式，忽略 `readyCookie`）；
/// - `tokenStorage`：`local`（默认）或 `session`，读取令牌的 Web Storage 区域；
/// - `tokenPath`：键值为 JSON 时提取令牌的点路径（如 `value` / `data.token`）；
/// - `timeoutSecs`：等待秒数，默认 180，范围 30–900。
///
/// 返回 `{ success: boolean, token?: string }`；token 仅在 token 模式登录成功时返回。
#[tauri::command]
pub async fn ext_auth_open_login(
    app: AppHandle,
    store: State<'_, ExtStore>,
    sid: String,
    options: Value,
) -> Result<Value, String> {
    let session = store.auth_session(&sid)?;
    let raw_url = options
        .get("url")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if raw_url.is_empty() {
        return Err(coded_error("E_INVALID_ARGUMENT", "缺少登录地址 url"));
    }
    let url = store.validate_login_url(&session, raw_url)?;
    let ready_token_key = options
        .get("readyTokenKey")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|key| !key.is_empty())
        .map(str::to_string);
    if let Some(key) = ready_token_key.as_deref() {
        if key.chars().count() > MAX_AUTH_TOKEN_KEY_CHARS {
            return Err(coded_error("E_INVALID_ARGUMENT", "readyTokenKey 过长"));
        }
    }
    let token_storage = match options
        .get("tokenStorage")
        .and_then(Value::as_str)
        .map(str::trim)
    {
        None | Some("") | Some("local") => "local",
        Some("session") => "session",
        Some(other) => {
            return Err(coded_error(
                "E_INVALID_ARGUMENT",
                format!("tokenStorage 只支持 local 或 session: {other}"),
            ));
        }
    };
    let token_path = options
        .get("tokenPath")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .map(str::to_string);
    if let Some(path) = token_path.as_deref() {
        if path.chars().count() > MAX_AUTH_TOKEN_PATH_CHARS {
            return Err(coded_error("E_INVALID_ARGUMENT", "tokenPath 过长"));
        }
    }
    let ready_cookie = options
        .get("readyCookie")
        .and_then(Value::as_str)
        .filter(|name| !name.trim().is_empty())
        .unwrap_or("sessionid")
        .trim()
        .to_ascii_lowercase();
    let timeout_secs = options
        .get("timeoutSecs")
        .and_then(Value::as_u64)
        .unwrap_or(180)
        .clamp(30, 900);

    let window_width = options
        .get("windowWidth")
        .and_then(Value::as_u64)
        .unwrap_or(520)
        .clamp(360, 1920) as f64;
    let window_height = options
        .get("windowHeight")
        .and_then(Value::as_u64)
        .unwrap_or(720)
        .clamp(480, 1200) as f64;
    let auto_click_text = options
        .get("autoClickText")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);

    let label = format!("ext-login-{}", next_token());
    let mut builder = WebviewWindowBuilder::new(&app, &label, WebviewUrl::External(url.clone()))
        .title("账号登录")
        .inner_size(window_width, window_height);
    if let Some(key) = ready_token_key.as_deref() {
        // 每次打开登录窗先清掉该站点上次残留在 Web Storage 的旧令牌（仅首次页面加载，
        // 用 sessionStorage 标记避免登录后站内跳转把刚写入的新令牌清掉）。
        let store_name = if token_storage == "session" {
            "sessionStorage"
        } else {
            "localStorage"
        };
        let key_json = serde_json::to_string(key).unwrap_or_else(|_| "\"\"".to_string());
        let clear_script = format!(
            r#"(function() {{
  try {{
    var flag = '__vbox_login_token_cleared__';
    if (window.sessionStorage && window.sessionStorage.getItem(flag) === '1') return;
    if (window.sessionStorage) window.sessionStorage.setItem(flag, '1');
    var s = window.{store_name};
    if (s) s.removeItem({key_json});
  }} catch (e) {{}}
}})();"#,
            store_name = store_name,
            key_json = key_json
        );
        builder = builder.initialization_script(&clear_script);
    }
    if let Some(text) = auto_click_text {
        let target = serde_json::to_string(&text).unwrap_or_else(|_| "\"登录\"".to_string());
        let script = format!(
            r#"(function() {{
  var target = {target};
  var attempts = 0;
  function modalOpen() {{
    return !!document.querySelector('.web-login-container, [class*="login-dialog"], input[placeholder="请输入手机号"]');
  }}
  function tick() {{
    attempts += 1;
    if (modalOpen() || attempts > 80) {{
      window.clearInterval(timer);
      return;
    }}
    if (document.readyState === 'loading') return;
    var nodes = document.querySelectorAll('button, a, [role="button"]');
    for (var i = 0; i < nodes.length; i += 1) {{
      var el = nodes[i];
      if ((el.textContent || '').trim() !== target) continue;
      var rect = el.getBoundingClientRect();
      if (rect.width <= 0 || rect.height <= 0) continue;
      el.click();
      return;
    }}
  }}
  var timer = window.setInterval(tick, 300);
}})();"#,
            target = target
        );
        builder = builder.initialization_script(&script);
    }
    let window = builder
        .build()
        .map_err(|err| format!("打开登录窗口失败: {err}"))?;

    let window_handle = window.clone();
    let jar = session.cookie_jar.clone();
    let token_store = session.auth_token.clone();
    let poll = tauri::async_runtime::spawn_blocking(move || -> Result<Value, String> {
        let deadline = std::time::Instant::now() + Duration::from_secs(timeout_secs);
        loop {
            std::thread::sleep(Duration::from_millis(800));
            // 用户关闭窗口 → 取消。
            let cookies = match window_handle.cookies() {
                Ok(cookies) => cookies,
                Err(_) => return Ok(json!({ "success": false })),
            };
            if let Some(key) = ready_token_key.as_deref() {
                let raw = read_login_storage_raw(&window_handle, key, token_storage);
                if let Some(token) = raw
                    .as_deref()
                    .and_then(|value| parse_auth_token_value(value, token_path.as_deref()))
                {
                    if !cookies.is_empty() {
                        jar.import_cookies(cookies, &url);
                    }
                    token_store.set(&token)?;
                    return Ok(json!({ "success": true, "token": token }));
                }
            } else if cookies
                .iter()
                .any(|cookie| cookie.name().eq_ignore_ascii_case(&ready_cookie))
            {
                jar.import_cookies(cookies, &url);
                return Ok(json!({ "success": true }));
            }
            if std::time::Instant::now() >= deadline {
                return Err(format!("等待登录超时（{timeout_secs} 秒）"));
            }
        }
    })
    .await
    .map_err(|err| format!("登录任务失败: {err}"))?;

    let _ = window.close();
    poll
}

/* ---------------- 校验 ---------------- */

fn normalize_rating(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    let value = trimmed.to_ascii_uppercase();
    if value == RATING_G || value == "ALL" || trimmed == "全年龄" {
        return Ok(RATING_G.to_string());
    }
    if value == RATING_R18 {
        return Ok(RATING_R18.to_string());
    }
    Err(format!(
        "rating 只支持 G（全年龄）/ R18，收到: {raw}"
    ))
}

fn is_r18(rating: &str) -> bool {
    rating == RATING_R18
}

fn validate_and_normalize(
    mut manifest: ExtManifest,
    dir: Option<&Path>,
) -> Result<ExtManifest, String> {
    if manifest.manifest_version != 1 {
        return Err("manifestVersion 必须为 1".to_string());
    }
    validate_id(&manifest.id)?;

    if manifest.name.trim().is_empty()
        || manifest.name.chars().count() > 24
        || manifest.name.chars().any(|c| c.is_control())
    {
        return Err("name 必须为 1–24 个字符且不能包含控制字符".to_string());
    }
    manifest.name = manifest.name.trim().to_string();

    let version = manifest.version.trim().to_string();
    Version::parse(&version).map_err(|err| format!("version 不是合法语义化版本: {err}"))?;
    manifest.version = version;

    let sdk_req = VersionReq::parse(manifest.sdk.trim())
        .map_err(|err| format!("sdk 不是合法语义化范围: {err}"))?;
    let host_sdk = Version::parse(SDK_VERSION).expect("SDK_VERSION 必须合法");
    if !sdk_req.matches(&host_sdk) {
        return Err(format!(
            "插件要求 SDK {}，当前宿主 SDK 为 {SDK_VERSION}",
            manifest.sdk.trim()
        ));
    }
    manifest.sdk = manifest.sdk.trim().to_string();

    validate_rel_path(&manifest.entry, "entry")?;
    if !manifest.entry.to_ascii_lowercase().ends_with(".html") {
        return Err("entry 必须是 .html 文件".to_string());
    }
    if let Some(dir) = dir {
        if !dir.join(&manifest.entry).is_file() {
            return Err(format!("入口文件不存在: {}", manifest.entry));
        }
    }

    if let Some(icon) = manifest.icon.clone() {
        validate_rel_path(&icon, "icon")?;
        if icon_mime(&icon).is_none() {
            return Err("icon 只支持 PNG / WebP / JPG".to_string());
        }
        if let Some(dir) = dir {
            let meta = fs::metadata(dir.join(&icon))
                .map_err(|_| format!("图标文件不存在: {icon}"))?;
            if !meta.is_file() {
                return Err(format!("图标路径不是文件: {icon}"));
            }
            if meta.len() > MAX_ICON_BYTES {
                return Err("图标文件不能超过 1 MB".to_string());
            }
        }
        manifest.icon = Some(icon);
    }

    if let Some(description) = &manifest.description {
        if description.chars().count() > 200 {
            return Err("description 不能超过 200 个字符".to_string());
        }
        if description.chars().any(|c| c.is_control()) {
            return Err("description 不能包含控制字符".to_string());
        }
        manifest.description = Some(description.trim().to_string());
    }

    if let Some(author) = &manifest.author {
        let name = author.name.trim();
        if name.is_empty() || name.chars().count() > 60 {
            return Err("author.name 必须为 1–60 个字符".to_string());
        }
        if name.chars().any(|c| c.is_control()) {
            return Err("author.name 不能包含控制字符".to_string());
        }
        if let Some(url) = &author.url {
            validate_https_url(url.trim(), "author.url")?;
        }
        let mut normalized = author.clone();
        normalized.name = name.to_string();
        normalized.url = author.url.as_ref().map(|url| url.trim().to_string());
        manifest.author = Some(normalized);
    }

    if let Some(homepage) = &manifest.homepage {
        validate_https_url(homepage.trim(), "homepage")?;
        manifest.homepage = Some(homepage.trim().to_string());
    }

    if let Some(license) = &manifest.license {
        if license.chars().count() > 64 {
            return Err("license 不能超过 64 个字符".to_string());
        }
        if license.chars().any(|c| c.is_control()) {
            return Err("license 不能包含控制字符".to_string());
        }
        manifest.license = Some(license.trim().to_string());
    }

    manifest.rating = normalize_rating(&manifest.rating)?;

    let mut permissions: Vec<String> = Vec::new();
    for permission in &manifest.permissions {
        let permission = permission.trim();
        if !PERMISSIONS.contains(&permission) {
            return Err(format!("未知权限: {permission}"));
        }
        if !permissions.iter().any(|known| known == permission) {
            permissions.push(permission.to_string());
        }
    }
    manifest.permissions = permissions;

    if manifest.net.len() > MAX_NET_HOSTS {
        return Err(format!("net 主机白名单最多 {MAX_NET_HOSTS} 项"));
    }
    let mut net: Vec<String> = Vec::new();
    for raw in &manifest.net {
        let host = normalize_net_host(raw)?;
        if !net.iter().any(|known| known == &host) {
            net.push(host);
        }
    }
    manifest.net = net;

    if let Some(auth) = manifest.auth.clone() {
        if auth.cookie_bridge.len() > MAX_COOKIE_BRIDGES {
            return Err(format!(
                "auth.cookieBridge 最多 {MAX_COOKIE_BRIDGES} 条"
            ));
        }
        let mut bridges: Vec<ExtCookieBridge> = Vec::new();
        for rule in &auth.cookie_bridge {
            let from = normalize_net_host(&rule.from)?;
            if from.starts_with("*.") {
                return Err(format!(
                    "auth.cookieBridge.from 必须是精确主机，不支持通配符: {}",
                    rule.from
                ));
            }
            if rule.to.is_empty() || rule.to.len() > MAX_COOKIE_BRIDGE_HOSTS {
                return Err(format!(
                    "auth.cookieBridge[{from}].to 必须为 1–{MAX_COOKIE_BRIDGE_HOSTS} 个主机"
                ));
            }
            let mut to: Vec<String> = Vec::new();
            for raw in &rule.to {
                let host = normalize_net_host(raw)?;
                if !to.iter().any(|known| known == &host) {
                    to.push(host);
                }
            }
            if rule.names.len() > MAX_COOKIE_BRIDGE_NAMES {
                return Err(format!(
                    "auth.cookieBridge[{from}].names 最多 {MAX_COOKIE_BRIDGE_NAMES} 项"
                ));
            }
            let mut names: Vec<String> = Vec::new();
            for raw in &rule.names {
                let name = raw.trim();
                if name.is_empty()
                    || name.len() > 64
                    || !name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
                {
                    return Err(format!("auth.cookieBridge[{from}] 的 Cookie 名不合法: {raw}"));
                }
                if !names.iter().any(|known| known == name) {
                    names.push(name.to_string());
                }
            }
            bridges.push(ExtCookieBridge { from, to, names });
        }
        if !bridges.is_empty() && !manifest.permissions.iter().any(|p| p == "auth") {
            return Err("auth.cookieBridge 需要同时声明 auth 权限".to_string());
        }
        manifest.auth = if bridges.is_empty() {
            None
        } else {
            Some(ExtAuthConfig {
                cookie_bridge: bridges,
            })
        };
    }

    if manifest.contributes.nav.len() > MAX_NAV_ITEMS {
        return Err(format!("contributes.nav 最多 {MAX_NAV_ITEMS} 项"));
    }
    let mut seen_nav_ids: HashSet<String> = HashSet::new();
    let mut nav: Vec<ExtNav> = Vec::new();
    for item in &manifest.contributes.nav {
        if !is_nav_ident(&item.id) {
            return Err(format!(
                "导航项 id 不合法（需为 [a-z0-9][a-z0-9-]{{0,31}}）: {}",
                item.id
            ));
        }
        if !seen_nav_ids.insert(item.id.clone()) {
            return Err(format!("导航项 id 重复: {}", item.id));
        }
        if !is_nav_ident(&item.page) {
            return Err(format!(
                "导航项 page 不合法（需为 [a-z0-9][a-z0-9-]{{0,31}}）: {}",
                item.page
            ));
        }
        let title = item.title.trim();
        if title.is_empty()
            || title.chars().count() > 12
            || title.chars().any(|c| c.is_control())
        {
            return Err(format!(
                "导航项 {} 的 title 必须为 1–12 个字符",
                item.id
            ));
        }
        let icon = match item.icon.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(icon) => {
                if icon.chars().count() > 32 || icon.chars().any(|c| c.is_control()) {
                    return Err(format!("导航项 {} 的 icon 不合法", item.id));
                }
                Some(icon.to_string())
            }
        };
        let mut normalized = item.clone();
        normalized.title = title.to_string();
        normalized.icon = icon;
        nav.push(normalized);
    }
    manifest.contributes.nav = nav;

    if let Some(dev) = manifest.dev.clone() {
        let mut normalized = dev;
        normalized.url = match normalized.url.as_deref() {
            Some(url) => normalize_dev_server(Some(url))?,
            None => None,
        };
        manifest.dev = Some(normalized);
    }

    Ok(manifest)
}

fn validate_id(id: &str) -> Result<(), String> {
    if !(3..=64).contains(&id.len()) {
        return Err("插件 id 长度必须为 3–64 个字符".to_string());
    }
    if !id.is_ascii() {
        return Err("插件 id 只能使用小写字母、数字、连字符和点".to_string());
    }
    let parts: Vec<&str> = id.split('.').collect();
    if parts.len() < 2 {
        return Err("插件 id 至少需要两段，例如 com.example.douyin".to_string());
    }
    for part in parts {
        if part.is_empty() {
            return Err("插件 id 的每一段不能为空".to_string());
        }
        let edge_ok = part
            .chars()
            .next()
            .map(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
            .unwrap_or(false)
            && part
                .chars()
                .last()
                .map(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
                .unwrap_or(false);
        if !edge_ok {
            return Err("插件 id 的每一段必须以小写字母或数字开头和结尾".to_string());
        }
        if !part
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        {
            return Err("插件 id 只能使用小写字母、数字、连字符和点".to_string());
        }
    }
    Ok(())
}

fn is_nav_ident(value: &str) -> bool {
    if value.is_empty() || value.len() > 32 {
        return false;
    }
    let mut chars = value.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_lowercase() || first.is_ascii_digit()) {
        return false;
    }
    chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn validate_https_url(raw: &str, field: &str) -> Result<(), String> {
    let parsed = Url::parse(raw).map_err(|err| format!("{field} 不是合法 URL: {err}"))?;
    if parsed.scheme() != "https" {
        return Err(format!("{field} 必须使用 https://"));
    }
    if parsed.host_str().is_none() {
        return Err(format!("{field} 缺少主机名"));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(format!("{field} 不能包含用户名或密码"));
    }
    Ok(())
}

fn validate_rel_path(raw: &str, field: &str) -> Result<(), String> {
    if raw.is_empty() || raw.len() > 512 {
        return Err(format!("{field} 路径不合法"));
    }
    if raw.starts_with('/') || raw.contains('\\') || raw.contains('\0') {
        return Err(format!("{field} 必须是包内相对路径（使用 / 分隔）"));
    }
    for part in raw.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            return Err(format!("{field} 路径包含非法片段"));
        }
        if part.contains(':') || part.chars().any(|c| c.is_control()) {
            return Err(format!("{field} 路径包含非法字符"));
        }
        if part.starts_with(' ') || part.ends_with(' ') || part.ends_with('.') {
            return Err(format!("{field} 路径包含非法空白或以点结尾"));
        }
        if part.len() > 255 {
            return Err(format!("{field} 路径过长"));
        }
    }
    Ok(())
}

fn icon_mime(path: &str) -> Option<&'static str> {
    let ext = path.rsplit('.').next()?.to_ascii_lowercase();
    match ext.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

/// net 白名单：精确主机、`*.子域`（不匹配裸域）或 localhost。统一小写。
fn normalize_net_host(raw: &str) -> Result<String, String> {
    let host = raw.trim();
    if host.is_empty() {
        return Err("net 主机不能为空".to_string());
    }
    if host.len() > 253 {
        return Err(format!("net 主机过长: {raw}"));
    }
    if !host.is_ascii() {
        return Err(format!(
            "net 主机必须是 ASCII（国际化域名请使用 Punycode）: {raw}"
        ));
    }
    let host = host.to_ascii_lowercase();
    if host.contains("://")
        || host.contains('/')
        || host.contains('?')
        || host.contains('#')
        || host.contains('@')
        || host.contains(':')
        || host.contains('\\')
        || host.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(format!("net 主机不能包含协议、端口或路径: {raw}"));
    }
    let (wildcard, base) = match host.strip_prefix("*.") {
        Some(rest) => (true, rest),
        None => (false, host.as_str()),
    };
    if base.is_empty()
        || base.starts_with('.')
        || base.ends_with('.')
        || base.contains("..")
        || base.contains('*')
    {
        return Err(format!("net 主机格式不合法: {raw}"));
    }
    let labels: Vec<&str> = base.split('.').collect();
    for label in &labels {
        if label.is_empty() || label.len() > 63 {
            return Err(format!("net 主机格式不合法: {raw}"));
        }
        if !label
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
            || label.starts_with('-')
            || label.ends_with('-')
        {
            return Err(format!("net 主机格式不合法: {raw}"));
        }
    }
    if wildcard {
        if labels.len() < 2 || base.parse::<std::net::IpAddr>().is_ok() {
            return Err(format!("通配主机必须指向可匹配的子域: {raw}"));
        }
        return Ok(format!("*.{base}"));
    }
    if labels.len() < 2 && base != "localhost" {
        return Err(format!("net 主机必须是完整域名或 localhost: {raw}"));
    }
    Ok(base.to_string())
}

/* ---------------- ZIP / 文件 ---------------- */

fn read_manifest_from_dir(dir: &Path) -> Result<ExtManifest, String> {
    let path = dir.join("plugin.json");
    let meta = match fs::metadata(&path) {
        Ok(meta) => meta,
        Err(_) => return Err("缺少 plugin.json".to_string()),
    };
    if !meta.is_file() {
        return Err("plugin.json 不是文件".to_string());
    }
    if meta.len() > MAX_MANIFEST_BYTES {
        return Err("plugin.json 不能超过 128 KB".to_string());
    }
    let bytes = fs::read(&path).map_err(|err| format!("读取 plugin.json 失败: {err}"))?;
    serde_json::from_slice::<ExtManifest>(&bytes)
        .map_err(|err| format!("plugin.json 解析失败: {err}"))
}

/// 开发插件目录的图标读取：图标文件缺失或超限时静默回退默认图标，不阻断开发目录加载。
fn dev_icon_data_url(manifest: &ExtManifest, root: &Path) -> Option<String> {
    let rel = manifest.icon.as_deref()?;
    let mime = icon_mime(rel)?;
    // 开发目录通常没有构建过 dist/，Vite 直接从 public/ 提供静态资源；
    // manifest.icon 指向 dist/icon.png 时回退读取 public/icon.png。
    let mut candidates = vec![root.join(rel)];
    if let Some(rest) = rel.strip_prefix("dist/") {
        candidates.push(root.join("public").join(rest));
    }
    for path in candidates {
        let meta = match fs::metadata(&path) {
            Ok(meta) => meta,
            Err(_) => continue,
        };
        if !meta.is_file() || meta.len() > MAX_ICON_BYTES {
            continue;
        }
        let bytes = fs::read(&path).ok()?;
        let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
        return Some(format!("data:{mime};base64,{encoded}"));
    }
    None
}

fn details_from_manifest(manifest: &ExtManifest, dir: &Path) -> Result<ExtDetails, String> {
    let icon = match manifest.icon.as_deref() {
        Some(rel) => {
            let mime = icon_mime(rel).ok_or_else(|| "icon 只支持 PNG / WebP / JPG".to_string())?;
            let path = dir.join(rel);
            let meta = fs::metadata(&path).map_err(|_| format!("图标文件不存在: {rel}"))?;
            if meta.len() > MAX_ICON_BYTES {
                return Err("图标文件不能超过 1 MB".to_string());
            }
            let bytes = fs::read(&path).map_err(|err| format!("读取图标失败: {err}"))?;
            let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
            Some(format!("data:{mime};base64,{encoded}"))
        }
        None => None,
    };
    Ok(ExtDetails {
        id: manifest.id.clone(),
        name: manifest.name.clone(),
        version: manifest.version.clone(),
        sdk: manifest.sdk.clone(),
        entry: manifest.entry.clone(),
        icon,
        description: manifest.description.clone().unwrap_or_default(),
        author: manifest
            .author
            .as_ref()
            .map(|author| author.name.clone())
            .unwrap_or_default(),
        author_url: manifest
            .author
            .as_ref()
            .and_then(|author| author.url.clone())
            .unwrap_or_default(),
        homepage: manifest.homepage.clone().unwrap_or_default(),
        license: manifest.license.clone().unwrap_or_default(),
        rating: manifest.rating.clone(),
        permissions: manifest.permissions.clone(),
        net: manifest.net.clone(),
        nav: manifest.contributes.nav.clone(),
    })
}

/// 从 `.vboxpkg` 解压出临时目录，校验后返回规范化清单。
fn extract_package(package_path: &Path, staging: &Path) -> Result<ExtManifest, String> {
    let file = File::open(package_path).map_err(|err| format!("打开插件包失败: {err}"))?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|err| format!("插件包不是有效的 ZIP: {err}"))?;
    if archive.len() > MAX_ENTRIES {
        return Err(format!("插件包文件数不能超过 {MAX_ENTRIES}"));
    }
    let mut seen: HashSet<String> = HashSet::new();
    let mut total: u64 = 0;
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|err| format!("读取插件包条目失败: {err}"))?;
        let raw_name = entry.name().to_string();
        if entry.encrypted() {
            return Err(format!("插件包不能包含加密条目: {raw_name}"));
        }
        if entry.is_symlink() {
            return Err(format!("插件包不能包含符号链接: {raw_name}"));
        }
        let is_dir = entry.is_dir();
        let rel = safe_zip_path(&raw_name, is_dir)?;
        let dedupe_key = if cfg!(windows) {
            rel.to_ascii_lowercase()
        } else {
            rel.clone()
        };
        if !seen.insert(dedupe_key) {
            return Err(format!("插件包不能包含重复条目: {raw_name}"));
        }
        if is_dir {
            continue;
        }
        let declared = entry.size();
        if declared > MAX_FILE_BYTES {
            return Err(format!("插件包内文件过大（上限 50 MB）: {raw_name}"));
        }
        if rel == "plugin.json" && declared > MAX_MANIFEST_BYTES {
            return Err("plugin.json 不能超过 128 KB".to_string());
        }
        if is_blocked_file(&rel) {
            return Err(format!("插件包包含不允许的文件类型: {raw_name}"));
        }
        let dest = staging.join(&rel);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)
                .map_err(|err| format!("创建解压目录失败({raw_name}): {err}"))?;
        }
        let mut out = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&dest)
            .map_err(|err| format!("解压文件失败({raw_name}): {err}"))?;
        let mut limited = (&mut entry).take(MAX_FILE_BYTES + 1);
        let written = io::copy(&mut limited, &mut out)
            .map_err(|err| format!("解压文件失败({raw_name}): {err}"))?;
        if written > MAX_FILE_BYTES {
            return Err(format!("插件包内文件过大（上限 50 MB）: {raw_name}"));
        }
        total = total
            .checked_add(written)
            .ok_or_else(|| "插件包解压后总大小溢出".to_string())?;
        if total > MAX_TOTAL_BYTES {
            return Err(format!("插件包解压后总大小不能超过 200 MB（{}）", raw_name));
        }
    }
    if !staging.join("plugin.json").is_file() {
        return Err("插件包根目录缺少 plugin.json".to_string());
    }
    let manifest = read_manifest_from_dir(staging)?;
    validate_and_normalize(manifest, Some(staging))
}

fn safe_zip_path(raw_name: &str, is_dir: bool) -> Result<String, String> {
    if raw_name.is_empty() || raw_name.len() > 1024 {
        return Err("插件包包含非法文件路径".to_string());
    }
    if raw_name.contains('\\') || raw_name.contains('\0') || raw_name.starts_with('/') {
        return Err(format!("插件包包含非法文件路径: {raw_name}"));
    }
    if raw_name.contains(':') {
        return Err(format!("插件包包含非法文件路径: {raw_name}"));
    }
    let trimmed = if is_dir {
        let trimmed = raw_name.trim_end_matches('/');
        if trimmed.is_empty() {
            return Err(format!("插件包包含非法文件路径: {raw_name}"));
        }
        trimmed
    } else {
        if raw_name.ends_with('/') {
            return Err(format!("插件包包含非法文件路径: {raw_name}"));
        }
        raw_name
    };
    let mut parts = Vec::new();
    for part in trimmed.split('/') {
        if part.is_empty()
            || part == "."
            || part == ".."
            || part.chars().any(|c| c.is_control())
            || part.starts_with(' ')
            || part.ends_with(' ')
            || part.ends_with('.')
        {
            return Err(format!("插件包包含非法文件路径: {raw_name}"));
        }
        if part.len() > 255 {
            return Err(format!("插件包包含过长路径: {raw_name}"));
        }
        parts.push(part);
    }
    Ok(parts.join("/"))
}

fn is_blocked_file(rel: &str) -> bool {
    let file_name = rel.rsplit('/').next().unwrap_or(rel);
    let Some((_, ext)) = file_name.rsplit_once('.') else {
        return false;
    };
    let ext = ext.to_ascii_lowercase();
    BLOCKED_EXTENSIONS.contains(&ext.as_str())
}

/* ---------------- 网络下载 ---------------- */

fn normalize_sha256(value: Option<String>) -> Result<Option<String>, String> {
    let Some(raw) = value else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.len() != 64 || !trimmed.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("sha256 必须是 64 位十六进制字符串".to_string());
    }
    Ok(Some(trimmed.to_ascii_lowercase()))
}

fn download_to_file(
    url: &str,
    expected_sha256: Option<&str>,
    dest: &Path,
) -> Result<(), String> {
    // GitHub 国内代理模式按「镜像 → 镜像 → 直连」逐个尝试；内容由 SHA-256 校验兜底。
    let mut last_error = String::new();
    for candidate in vbox_core::net::candidate_urls(url) {
        let _ = fs::remove_file(dest);
        match download_to_file_once(&candidate, expected_sha256, dest) {
            Ok(()) => return Ok(()),
            Err(err) => {
                let _ = fs::remove_file(dest);
                last_error = err;
            }
        }
    }
    Err(last_error)
}

fn download_to_file_once(
    url: &str,
    expected_sha256: Option<&str>,
    dest: &Path,
) -> Result<(), String> {
    let parsed = Url::parse(url).map_err(|err| format!("下载地址不合法: {err}"))?;
    if parsed.scheme() != "https" {
        return Err("下载地址必须使用 https://".to_string());
    }
    if parsed.host_str().is_none() {
        return Err("下载地址缺少主机名".to_string());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("下载地址不能包含用户名或密码".to_string());
    }
    let builder = reqwest::blocking::Client::builder()
        .user_agent(format!("VBox/{}", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(180))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 10 {
                return attempt.error("重定向次数过多");
            }
            if attempt.url().scheme() != "https" {
                return attempt.error("重定向只能指向 HTTPS 地址");
            }
            attempt.follow()
        }));
    let client = vbox_core::net::apply_network(builder)
        .build()
        .map_err(|err| format!("创建网络客户端失败: {err}"))?;
    let mut response = client
        .get(url)
        .send()
        .map_err(|err| format!("下载插件包失败: {err}"))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("下载插件包失败: HTTP {status}"));
    }
    if let Some(length) = response.content_length() {
        if length > MAX_PACKAGE_BYTES {
            return Err("插件包不能超过 50 MB".to_string());
        }
    }
    let mut file = File::create(dest).map_err(|err| format!("创建临时文件失败: {err}"))?;
    let mut buffer = [0u8; 64 * 1024];
    let mut total: u64 = 0;
    loop {
        let read = response
            .read(&mut buffer)
            .map_err(|err| format!("下载插件包失败: {err}"))?;
        if read == 0 {
            break;
        }
        total += read as u64;
        if total > MAX_PACKAGE_BYTES {
            return Err("插件包不能超过 50 MB".to_string());
        }
        file.write_all(&buffer[..read])
            .map_err(|err| format!("写入插件包失败: {err}"))?;
    }
    file.flush()
        .map_err(|err| format!("写入插件包失败: {err}"))?;
    drop(file);
    if total == 0 {
        return Err("下载到的插件包为空".to_string());
    }
    if let Some(expected) = expected_sha256 {
        verify_sha256(dest, expected)?;
    }
    Ok(())
}

fn verify_sha256(path: &Path, expected: &str) -> Result<(), String> {
    let mut file = File::open(path).map_err(|err| format!("读取插件包失败: {err}"))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|err| format!("读取插件包失败: {err}"))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let actual = hex::encode(hasher.finalize());
    if actual != expected {
        return Err(format!(
            "插件包 SHA-256 校验失败（期望 {expected}，实际 {actual}）"
        ));
    }
    Ok(())
}

/* ---------------- 插件仓库索引 ---------------- */

/// 规范化用户输入的仓库地址：
/// - 直接填写 HTTPS 索引 JSON 地址时原样保留；
/// - `https://github.com/<owner>/<repo>[/]` 便捷写法转为该仓库 main 分支的 `catalog/index.json`。
fn normalize_repo_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("请输入插件仓库地址".to_string());
    }
    if trimmed.chars().count() > MAX_REPO_URL_CHARS {
        return Err("插件仓库地址过长".to_string());
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("插件仓库地址不能包含空白或控制字符".to_string());
    }
    let parsed = Url::parse(trimmed).map_err(|err| format!("插件仓库地址不合法: {err}"))?;
    if parsed.scheme() != "https" {
        return Err("插件仓库地址必须使用 https://".to_string());
    }
    let Some(host) = parsed.host_str() else {
        return Err("插件仓库地址缺少主机名".to_string());
    };
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("插件仓库地址不能包含用户名或密码".to_string());
    }
    let host_lower = host.to_ascii_lowercase();
    if (host_lower == "github.com" || host_lower == "www.github.com")
        && parsed.query().is_none()
        && parsed.fragment().is_none()
    {
        let segments: Vec<&str> = parsed
            .path()
            .trim_matches('/')
            .split('/')
            .filter(|segment| !segment.is_empty())
            .collect();
        if segments.len() == 2 {
            let owner = segments[0];
            let repo = segments[1].strip_suffix(".git").unwrap_or(segments[1]);
            let valid_part = |value: &str| {
                !value.is_empty()
                    && value
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
            };
            if valid_part(owner) && valid_part(repo) {
                return Ok(format!(
                    "https://raw.githubusercontent.com/{owner}/{repo}/main/catalog/index.json"
                ));
            }
        }
    }
    Ok(parsed.to_string())
}

fn fetch_repo_index_text(url: &str) -> Result<String, String> {
    // GitHub 国内代理模式按「镜像 → 镜像 → 直连」逐个尝试；其余模式只有一个候选地址。
    let mut last_error = String::new();
    for candidate in vbox_core::net::candidate_urls(url) {
        match fetch_repo_index_text_once(&candidate) {
            Ok(text) => return Ok(text),
            Err(err) => last_error = err,
        }
    }
    Err(last_error)
}

fn fetch_repo_index_text_once(url: &str) -> Result<String, String> {
    let parsed = Url::parse(url).map_err(|err| format!("插件仓库地址不合法: {err}"))?;
    if parsed.scheme() != "https" {
        return Err("插件仓库地址必须使用 https://".to_string());
    }
    if parsed.host_str().is_none() {
        return Err("插件仓库地址缺少主机名".to_string());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("插件仓库地址不能包含用户名或密码".to_string());
    }
    let builder = reqwest::blocking::Client::builder()
        .user_agent(format!("VBox/{}", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(REPO_CONNECT_TIMEOUT_SECS))
        .timeout(Duration::from_secs(REPO_TIMEOUT_SECS))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 5 {
                return attempt.error("重定向次数过多");
            }
            if attempt.url().scheme() != "https" {
                return attempt.error("重定向只能指向 HTTPS 地址");
            }
            attempt.follow()
        }));
    let client = vbox_core::net::apply_network(builder)
        .build()
        .map_err(|err| format!("创建插件仓库网络客户端失败: {err}"))?;
    let response = client
        .get(url)
        .send()
        .map_err(|err| format!("获取插件仓库索引失败: {err}"))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("获取插件仓库索引失败: HTTP {status}"));
    }
    if let Some(length) = response.content_length() {
        if length > MAX_REPO_INDEX_BYTES as u64 {
            return Err(format!(
                "插件仓库索引不能超过 {} KB",
                MAX_REPO_INDEX_BYTES / 1024
            ));
        }
    }
    let mut limited = response.take((MAX_REPO_INDEX_BYTES + 1) as u64);
    let mut bytes = Vec::new();
    limited
        .read_to_end(&mut bytes)
        .map_err(|err| format!("读取插件仓库索引失败: {err}"))?;
    if bytes.len() > MAX_REPO_INDEX_BYTES {
        return Err(format!(
            "插件仓库索引不能超过 {} KB",
            MAX_REPO_INDEX_BYTES / 1024
        ));
    }
    String::from_utf8(bytes).map_err(|_| "插件仓库索引不是有效的 UTF-8 文本".to_string())
}

fn normalize_optional_repo_url(
    value: Option<&str>,
    field: &str,
) -> Result<Option<String>, String> {
    let Some(raw) = value else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > MAX_REPO_URL_CHARS {
        return Err(format!("{field} 过长"));
    }
    validate_https_url(trimmed, field)?;
    Ok(Some(trimmed.to_string()))
}

fn parse_repo_index_json(text: &str) -> Result<Vec<RepoPluginCatalog>, String> {
    let raw: RepoIndexRaw =
        serde_json::from_str(text).map_err(|err| format!("解析插件仓库索引失败: {err}"))?;
    if raw.schema_version != 1 {
        return Err(format!(
            "不支持的插件仓库索引版本: {}（仅支持 schemaVersion 1）",
            raw.schema_version
        ));
    }
    if raw.plugins.len() > MAX_REPO_PLUGINS {
        return Err(format!(
            "插件仓库索引的插件数量不能超过 {MAX_REPO_PLUGINS}"
        ));
    }
    let mut seen_ids: HashSet<String> = HashSet::new();
    let mut plugins = Vec::with_capacity(raw.plugins.len());
    for raw_plugin in raw.plugins {
        let id = raw_plugin.id.trim().to_string();
        validate_id(&id)
            .map_err(|err| format!("插件仓库索引条目 id {id:?} 不合法: {err}"))?;
        if !seen_ids.insert(id.clone()) {
            return Err(format!("插件仓库索引中插件 id 重复: {id}"));
        }
        let name = raw_plugin.name.trim();
        if name.is_empty() || name.chars().count() > 60 || name.chars().any(|c| c.is_control()) {
            return Err(format!(
                "插件仓库索引 {id} 的 name 必须为 1–60 个字符且不含控制字符"
            ));
        }
        let summary = raw_plugin.summary.trim();
        if summary.chars().count() > MAX_REPO_SUMMARY_CHARS
            || summary.chars().any(|c| c.is_control())
        {
            return Err(format!(
                "插件仓库索引 {id} 的 summary 不能超过 {MAX_REPO_SUMMARY_CHARS} 个字符或包含控制字符"
            ));
        }
        let mut categories: Vec<String> = Vec::new();
        for raw_category in &raw_plugin.categories {
            let category = raw_category.trim();
            if category.is_empty()
                || category.chars().count() > MAX_REPO_CATEGORY_CHARS
                || category.chars().any(|c| c.is_control())
            {
                return Err(format!(
                    "插件仓库索引 {id} 的 categories 必须为 1–{MAX_REPO_CATEGORY_CHARS} 个字符且不含控制字符"
                ));
            }
            if !categories.iter().any(|known| known == category) {
                categories.push(category.to_string());
            }
        }
        if categories.len() > MAX_REPO_CATEGORIES {
            return Err(format!(
                "插件仓库索引 {id} 的 categories 最多 {MAX_REPO_CATEGORIES} 项"
            ));
        }
        let icon = normalize_optional_repo_url(raw_plugin.icon.as_deref(), &format!("{id}.icon"))?;
        let order = raw_plugin.order.unwrap_or(100);
        let homepage = normalize_optional_repo_url(
            raw_plugin.homepage.as_deref(),
            &format!("{id}.homepage"),
        )?;
        if raw_plugin.versions.is_empty() {
            return Err(format!("插件仓库索引 {id} 缺少 versions"));
        }
        if raw_plugin.versions.len() > MAX_REPO_VERSIONS {
            return Err(format!(
                "插件仓库索引 {id} 的版本数量不能超过 {MAX_REPO_VERSIONS}"
            ));
        }
        let mut seen_versions: HashSet<String> = HashSet::new();
        let mut versions: Vec<RepoVersionCatalog> =
            Vec::with_capacity(raw_plugin.versions.len());
        for raw_version in raw_plugin.versions {
            let version_raw = raw_version.version.trim();
            let parsed = Version::parse(version_raw).map_err(|err| {
                format!("插件仓库索引 {id} 的版本号不合法（{version_raw}）: {err}")
            })?;
            let normalized_version = parsed.to_string();
            if !seen_versions.insert(normalized_version.clone()) {
                return Err(format!(
                    "插件仓库索引 {id} 的版本 {normalized_version} 重复"
                ));
            }
            let sdk_raw = raw_version.sdk.trim();
            let sdk = VersionReq::parse(sdk_raw).map_err(|err| {
                format!(
                    "插件仓库索引 {id} 的版本 {normalized_version} 的 sdk 范围不合法: {err}"
                )
            })?;
            let download = raw_version.download.trim();
            if download.chars().count() > MAX_REPO_URL_CHARS {
                return Err(format!(
                    "插件仓库索引 {id} 的版本 {normalized_version} 的 download 过长"
                ));
            }
            validate_https_url(download, &format!("{id}[{normalized_version}].download"))?;
            let sha256 = normalize_sha256(Some(raw_version.sha256))
                .map_err(|err| {
                    format!("插件仓库索引 {id} 的版本 {normalized_version}: {err}")
                })?
                .ok_or_else(|| {
                    format!("插件仓库索引 {id} 的版本 {normalized_version} 缺少 sha256")
                })?;
            if let Some(size) = raw_version.size {
                if size == 0 || size > MAX_PACKAGE_BYTES {
                    return Err(format!(
                        "插件仓库索引 {id} 的版本 {normalized_version} 的 size 必须在 1–{MAX_PACKAGE_BYTES} 字节之间"
                    ));
                }
            }
            let published_at = match raw_version.published_at.as_deref().map(str::trim) {
                None | Some("") => None,
                Some(value) => {
                    if value.chars().count() > 64 || value.chars().any(|c| c.is_control()) {
                        return Err(format!(
                            "插件仓库索引 {id} 的版本 {normalized_version} 的 publishedAt 不合法"
                        ));
                    }
                    Some(value.to_string())
                }
            };
            let rating = match raw_version.rating.as_deref() {
                Some(raw) => normalize_rating(raw).map_err(|err| {
                    format!("插件仓库索引 {id} 的版本 {normalized_version} 的 {err}")
                })?,
                None => default_rating(),
            };
            let mut permissions: Vec<String> = Vec::new();
            for raw_permission in &raw_version.permissions {
                let permission = raw_permission.trim();
                if !PERMISSIONS.contains(&permission) {
                    return Err(format!(
                        "插件仓库索引 {id} 的版本 {normalized_version} 包含未知权限: {raw_permission}"
                    ));
                }
                if !permissions.iter().any(|known| known == permission) {
                    permissions.push(permission.to_string());
                }
            }
            let mut net: Vec<String> = Vec::new();
            for raw_host in &raw_version.net {
                let host = normalize_net_host(raw_host).map_err(|err| {
                    format!("插件仓库索引 {id} 的版本 {normalized_version}: {err}")
                })?;
                if !net.iter().any(|known| known == &host) {
                    net.push(host);
                }
            }
            if net.len() > MAX_NET_HOSTS {
                return Err(format!(
                    "插件仓库索引 {id} 的版本 {normalized_version} 的 net 最多 {MAX_NET_HOSTS} 项"
                ));
            }
            versions.push(RepoVersionCatalog {
                info: ExtRepoVersionInfo {
                    version: normalized_version,
                    sdk: sdk_raw.to_string(),
                    download: download.to_string(),
                    sha256,
                    size: raw_version.size,
                    published_at,
                    rating,
                    permissions,
                    net,
                },
                parsed,
                sdk,
            });
        }
        versions.sort_by(|a, b| b.parsed.cmp(&a.parsed));
        plugins.push(RepoPluginCatalog {
            id,
            name: name.to_string(),
            summary: summary.to_string(),
            categories,
            icon,
            order,
            homepage,
            hidden: raw_plugin.hidden,
            versions,
        });
    }
    // order 升序；未声明时默认 100，同值保持索引文件中的顺序（稳定排序）。
    plugins.sort_by_key(|plugin| plugin.order);
    Ok(plugins)
}

fn is_newer_version(candidate: &str, installed: &str) -> bool {
    match (Version::parse(candidate), Version::parse(installed)) {
        (Ok(candidate), Ok(installed)) => candidate > installed,
        _ => false,
    }
}

fn repo_plugin_info(
    plugin: RepoPluginCatalog,
    installed_version: Option<&str>,
    source: &str,
    official: bool,
) -> ExtRepoPluginInfo {
    let host_sdk = Version::parse(SDK_VERSION).ok();
    let latest = host_sdk.as_ref().and_then(|host| {
        plugin
            .versions
            .iter()
            .find(|version| version.sdk.matches(host))
            .map(|version| version.info.clone())
    });
    let update_available = match (latest.as_ref(), installed_version) {
        (Some(latest), Some(installed)) => is_newer_version(&latest.version, installed),
        _ => false,
    };
    let versions = plugin.versions.into_iter().map(|item| item.info).collect();
    ExtRepoPluginInfo {
        id: plugin.id,
        name: plugin.name,
        summary: plugin.summary,
        categories: plugin.categories,
        icon: plugin.icon,
        homepage: plugin.homepage,
        versions,
        latest,
        installed_version: installed_version.map(str::to_string),
        update_available,
        hidden: plugin.hidden,
        source: source.to_string(),
        official,
    }
}

/* ---------------- 工具 ---------------- */

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn remove_path(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn next_token() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let count = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    format!("{nanos:x}-{count:x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn temp_dir(tag: &str) -> TempDir {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let base = std::env::temp_dir().join(format!(
            "vbox-app-plugins-test-{tag}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        TempDir(base)
    }

    #[test]
    fn dev_icon_falls_back_to_public_asset() {
        let dir = temp_dir("dev-icon-public");
        let public = dir.0.join("public");
        fs::create_dir_all(&public).unwrap();
        fs::write(public.join("icon.png"), b"fake-png-bytes").unwrap();
        let manifest: ExtManifest =
            serde_json::from_value(serde_json::json!({ "icon": "dist/icon.png" })).unwrap();
        let data = dev_icon_data_url(&manifest, &dir.0).expect("icon fallback");
        assert!(data.starts_with("data:image/png;base64,"));
        let encoded = data.strip_prefix("data:image/png;base64,").unwrap();
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .unwrap();
        assert_eq!(decoded, b"fake-png-bytes");
    }

    #[test]
    fn file_pick_options_validate_and_normalize_filters() {
        let opts: ExtFilePickOptions = serde_json::from_value(serde_json::json!({
            "title": " 选择字幕 ",
            "filters": [{ "name": " 字幕 ", "extensions": [".SRT", "ass", "srt"] }],
            "multiple": true
        }))
        .unwrap();
        let normalized = normalize_file_pick_options(Some(opts)).unwrap();
        assert_eq!(normalized.title.as_deref(), Some("选择字幕"));
        let filters = normalized.filters.expect("filters");
        assert_eq!(filters.len(), 1);
        assert_eq!(filters[0].name, "字幕");
        assert_eq!(filters[0].extensions, vec!["srt", "ass"]);
        assert_eq!(normalized.multiple, Some(true));

        let bad: ExtFilePickOptions = serde_json::from_value(serde_json::json!({
            "filters": [{ "name": "bad", "extensions": ["exe/../x"] }]
        }))
        .unwrap();
        assert!(normalize_file_pick_options(Some(bad)).is_err());
    }

    #[test]
    fn sdk_version_is_bumped_with_capabilities() {
        assert_eq!(SDK_VERSION, "1.14.0");
        assert!(SDK_SOURCE.contains("'player.cache'"));
        assert!(SDK_SOURCE.contains("playerCache"));
        assert!(SDK_SOURCE.contains("'auth.token'"));
        assert!(SDK_SOURCE.contains("getToken"));
        assert!(SDK_SOURCE.contains("readyTokenKey"));
        assert!(SDK_SOURCE.contains("copyDownloadRequest"));
        assert!(PERMISSIONS.contains(&"files"));
        assert!(PERMISSIONS.contains(&"library"));
        assert!(UI_KIT_SOURCE.contains(".vbox-poster-card"));
        assert!(UI_KIT_SOURCE.contains(".vbox-video-comment-replies"));
        assert!(UI_KIT_SOURCE.contains(".vbox-video-shelf__track"));
        assert!(SDK_SOURCE.contains("posterCard"));
        assert!(SDK_SOURCE.contains("setRate"));
        assert!(SDK_SOURCE.contains("hmacSha256"));
        assert!(SDK_SOURCE.contains("aesEcbDecryptNoPad"));
        assert!(SDK_SOURCE.contains("aesEcbEncryptNoPad"));
        assert!(SDK_SOURCE.contains("kitVersion: '1.3.0'"));
        assert!(SDK_SOURCE.contains("episodesExternal"));
        assert!(SDK_SOURCE.contains("danmakuInput"));
        assert!(SDK_SOURCE.contains("prevDisabled"));
        assert!(SDK_SOURCE.contains("system.clock"));
        assert!(SDK_SOURCE.contains("ui.kit"));
        assert!(SDK_SOURCE.contains("windowKind"));
        assert!(SDK_SOURCE.contains("onVisibility"));
        assert!(SDK_SOURCE.contains("data-vbox-controls-hover"));
        assert!(SDK_SOURCE.contains("hasOwnKey(src, 'preview')"));
    }

    #[test]
    fn auth_token_value_parses_plain_json_and_paths() {
        assert_eq!(parse_auth_token_value("tok", None).as_deref(), Some("tok"));
        assert_eq!(
            parse_auth_token_value("\"quoted-token\"", None).as_deref(),
            Some("quoted-token")
        );
        assert_eq!(
            parse_auth_token_value(r#"{"value":"abc","exp":123}"#, Some("value")).as_deref(),
            Some("abc")
        );
        assert_eq!(
            parse_auth_token_value(r#"{"value":"abc"}"#, None).as_deref(),
            Some("abc")
        );
        assert_eq!(
            parse_auth_token_value(r#"{"token":"t2"}"#, None).as_deref(),
            Some("t2")
        );
        assert_eq!(
            parse_auth_token_value(r#"{"data":{"token":"deep"}}"#, Some("data.token")).as_deref(),
            Some("deep")
        );
        assert_eq!(
            parse_auth_token_value(r#"{"list":["a","b"]}"#, Some("list.1")).as_deref(),
            Some("b")
        );
        assert_eq!(parse_auth_token_value(r#"{"value":""}"#, Some("value")), None);
        assert_eq!(parse_auth_token_value(r#"{"value":"abc"}"#, Some("missing")), None);
        assert_eq!(parse_auth_token_value("   ", None), None);
        assert_eq!(parse_auth_token_value(&"x".repeat(9000), None), None);
    }

    #[test]
    fn auth_storage_callback_unwraps_eval_results() {
        assert_eq!(
            parse_storage_callback_result(r#"{"raw":"{\"value\":\"abc\"}"}"#).as_deref(),
            Some(r#"{"value":"abc"}"#)
        );
        assert_eq!(
            parse_storage_callback_result(r#""{\"raw\":\"tok\"}""#).as_deref(),
            Some("tok")
        );
        assert_eq!(parse_storage_callback_result(r#"{"raw":null}"#), None);
        assert_eq!(
            build_storage_read_script("a\"b", "local").contains("a\\\"b"),
            true
        );
    }

    #[test]
    fn auth_token_store_persists_and_clears_per_plugin() {
        let dir = temp_dir("auth-token-store");
        let path = dir.0.join("com.example.renren/auth-token.json");
        let store = PluginTokenStore::load(path.clone());
        assert!(store.is_empty());
        assert_eq!(store.get(), None);
        store.set("tok-123").unwrap();
        assert_eq!(store.get().as_deref(), Some("tok-123"));
        assert_eq!(
            PluginTokenStore::load(path.clone()).get().as_deref(),
            Some("tok-123")
        );
        let other = PluginTokenStore::load(dir.0.join("com.example.other/auth-token.json"));
        assert!(other.is_empty());
        store.clear();
        assert!(store.is_empty());
        assert_eq!(PluginTokenStore::load(path).get(), None);
    }

    #[test]
    fn cookie_jar_matches_domain_and_persists_session_cookies() {
        use reqwest::cookie::CookieStore as _;

        let dir = temp_dir("cookies");
        let path = dir.0.join("cookies.json");
        let douyin = Url::parse("https://www.douyin.com/aweme/v1/web/me/").unwrap();
        let other = Url::parse("https://example.com/").unwrap();

        let jar = PluginCookieJar::load(path.clone());
        assert!(jar.is_empty());

        // 不带 Expires 的会话 Cookie 必须也能持久化（抖音 sessionid 就是这种）。
        let set_cookie = reqwest::header::HeaderValue::from_static(
            "sessionid=abc123; Domain=.douyin.com; Path=/; HttpOnly",
        );
        jar.set_cookies(&mut [&set_cookie].into_iter(), &douyin);
        assert!(!jar.is_empty());
        assert_eq!(
            jar.header_for(&douyin).as_deref(),
            Some("sessionid=abc123")
        );
        assert_eq!(jar.header_for(&other), None);

        // 跨实例重新加载：会话 Cookie 仍在。
        let reloaded = PluginCookieJar::load(path);
        assert_eq!(
            reloaded.header_for(&douyin).as_deref(),
            Some("sessionid=abc123")
        );

        reloaded.clear();
        assert!(PluginCookieJar::load(dir.0.join("cookies.json")).is_empty());
    }

    #[test]
    fn image_cookie_header_checks_whitelist_and_returns_session_cookie() {
        use reqwest::cookie::CookieStore as _;

        let dir = temp_dir("img-cookie-auth");
        let runtime = ExtRuntime::new();
        runtime.set_cookie_roots(dir.0.join("data"), dir.0.join("dev"));
        let manifest: ExtManifest = serde_json::from_str(&manifest_json(
            "com.example.douyin",
            "1.0.0",
            &["media"],
            &["*.douyincdn.com"],
        ))
        .unwrap();
        let info = runtime
            .create_session(
                "img-auth-key".to_string(),
                dir.0.clone(),
                manifest,
                false,
                None,
                ExtPluginSettings::default(),
            )
            .unwrap();
        let sid = info.session_id;
        let img = "https://p3.douyincdn.com/view/obj/abc.jpg";

        // 空容器：白名单内但无 Cookie → Ok(None)
        assert_eq!(runtime.image_cookie_header(&sid, img).unwrap(), None);

        // 往会话 Cookie 容器塞一个仅对该 CDN 生效的会话 Cookie。
        let session = runtime.session(&sid).unwrap();
        let set_cookie = reqwest::header::HeaderValue::from_static(
            "sessionid=xyz; Domain=.douyincdn.com; Path=/; HttpOnly",
        );
        session
            .cookie_jar
            .set_cookies(&mut [&set_cookie].into_iter(), &Url::parse(img).unwrap());

        // 白名单内 → 返回会话 Cookie（宿主代理会用，不返回插件 JS）。
        assert_eq!(
            runtime.image_cookie_header(&sid, img).unwrap().as_deref(),
            Some("sessionid=xyz")
        );

        // 白名单外 → Err（宿主代理回 403）。
        assert!(runtime
            .image_cookie_header(&sid, "https://evil.example.com/a.jpg")
            .is_err());

        // 未知会话 → Err。
        assert!(runtime
            .image_cookie_header("missing-sid", img)
            .is_err());
    }

    #[test]
    fn cookie_roots_are_isolated_per_plugin() {
        let dir = temp_dir("cookie-roots");
        let runtime = ExtRuntime::new();
        runtime.set_cookie_roots(dir.0.join("data"), dir.0.join("dev"));
        let stable = runtime.cookie_path("plugin-key", "com.example.douyin", false);
        let dev = runtime.cookie_path("dev-key", "com.example.douyin", true);
        assert!(stable.ends_with("data/com.example.douyin/cookies.json"));
        assert!(dev.ends_with("dev/dev-key/cookies.json"));
        assert_ne!(stable, dev);
    }

    #[test]
    fn stream_tokens_are_scoped_and_expire() {
        let runtime = ExtRuntime::new();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis();
        let put = |id: &str, sid: &str, exp: u128| {
            runtime.put_stream_token(
                id.into(),
                sid.into(),
                exp,
                "https://cdn.example.com/v.mp4".into(),
                Vec::new(),
                false,
                None,
            );
        };

        put("tok-a", "sid-a", now + 60_000);
        // 归属正确、未过期 → 校验通过并消费。
        let token = runtime.take_stream_token("tok-a", "sid-a").unwrap();
        assert!(!token.local_hls);
        // 重复释放 → 不存在。
        assert!(runtime.take_stream_token("tok-a", "sid-a").is_err());

        put("tok-b", "sid-b", now + 60_000);
        // 其它会话不能释放别人的令牌。
        assert!(runtime.take_stream_token("tok-b", "attacker").is_err());
        // 校验失败不应消费令牌；归属正确仍可释放。
        assert!(runtime.take_stream_token("tok-b", "sid-b").is_ok());

        // 过期令牌视为不存在。
        put("tok-old", "sid-c", now - 1);
        assert!(runtime.take_stream_token("tok-old", "sid-c").is_err());

        // 直链令牌可被 /stream 读取；HLS 令牌不可。
        put("tok-direct", "sid-d", now + 60_000);
        let info = runtime.direct_stream_info("tok-direct").unwrap();
        match info {
            DirectStreamSource::Remote { url, .. } => {
                assert_eq!(url, "https://cdn.example.com/v.mp4");
            }
            _ => panic!("expected remote direct token"),
        }
        assert!(runtime.direct_stream_info("missing").is_none());

        // 关闭会话会清理该 sid 的全部令牌，且不误伤其它会话。
        put("tok-e", "sid-e", now + 60_000);
        put("tok-f", "sid-e", now + 60_000);
        runtime.close_session("sid-e");
        assert!(runtime.take_stream_token("tok-e", "sid-e").is_err());
        assert!(runtime.take_stream_token("tok-f", "sid-e").is_err());
    }

    fn manifest_json(
        id: &str,
        version: &str,
        permissions: &[&str],
        net: &[&str],
    ) -> String {
        serde_json::json!({
            "manifestVersion": 1,
            "id": id,
            "name": "测试插件",
            "version": version,
            "sdk": "^1.0.0",
            "entry": "dist/index.html",
            "permissions": permissions,
            "net": net,
            "contributes": { "nav": [{ "id": "home", "title": "首页", "page": "home" }] }
        })
        .to_string()
    }

    fn write_package(path: &Path, manifest: &str, extra: &[(&str, &[u8])]) {
        let file = File::create(path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        writer.start_file("plugin.json", options).unwrap();
        writer.write_all(manifest.as_bytes()).unwrap();
        for (name, data) in extra {
            writer.start_file(*name, options).unwrap();
            writer.write_all(data).unwrap();
        }
        writer.finish().unwrap();
    }

    fn valid_package(dir: &Path, name: &str, manifest: &str) -> PathBuf {
        let path = dir.join(name);
        write_package(&path, manifest, &[("dist/index.html", b"<!doctype html><html></html>")]);
        path
    }

    #[test]
    fn install_list_enable_and_uninstall() {
        let tmp = temp_dir("lifecycle");
        let store = ExtStore::new(&tmp.0);
        let manifest = manifest_json(
            "com.example.demo",
            "1.0.0",
            &["net", "storage"],
            &["api.example.com"],
        );
        let package = valid_package(&tmp.0, "demo.vboxpkg", &manifest);
        let preview = store.import_local_package(&package).unwrap();
        assert_eq!(preview.details.id, "com.example.demo");
        assert!(!preview.is_update);
        assert_eq!(preview.details.permissions, vec!["net", "storage"]);
        assert_eq!(preview.details.rating, "G");
        assert_eq!(preview.details.nav[0].page, "home");

        store.commit_staging(&preview.token).unwrap();
        let overview = store.overview();
        assert_eq!(overview.plugins.len(), 1);
        assert!(overview.plugins[0].enabled);
        assert!(store.root.join("com.example.demo/dist/index.html").is_file());

        let overview = store.set_enabled("com.example.demo", false).unwrap();
        assert!(!overview.plugins[0].enabled);
        let overview = store.set_enabled("com.example.demo", true).unwrap();
        assert!(overview.plugins[0].enabled);

        fs::create_dir_all(store.data_root.join("com.example.demo")).unwrap();
        fs::write(
            store.data_root.join("com.example.demo/settings.json"),
            b"{}",
        )
        .unwrap();
        let overview = store.uninstall("com.example.demo").unwrap();
        assert!(overview.plugins.is_empty());
        assert!(!store.root.join("com.example.demo").exists());
        assert!(!store.data_root.join("com.example.demo").exists());
    }

    #[test]
    fn rating_switch_gates_enable_open_and_revokes_session() {
        let tmp = temp_dir("rating");
        let store = ExtStore::new(&tmp.0);
        let mut manifest: Value = serde_json::from_str(&manifest_json(
            "com.example.demo",
            "1.0.0",
            &["net"],
            &["api.example.com"],
        ))
        .unwrap();
        manifest["rating"] = serde_json::json!(" r18 ");
        let package = valid_package(&tmp.0, "rating.vboxpkg", &manifest.to_string());
        let preview = store.import_local_package(&package).unwrap();
        assert_eq!(preview.details.rating, "R18");
        store.commit_staging(&preview.token).unwrap();

        let overview = store.overview();
        assert!(!overview.show_r18);
        assert_eq!(overview.plugins[0].details.rating, "R18");
        assert!(!overview.plugins[0].rating_allowed);
        assert!(!overview.plugins[0].enabled);
        let err = store.open_session("com.example.demo").unwrap_err();
        assert!(err.contains("R18"), "{err}");
        let err = store.set_enabled("com.example.demo", true).unwrap_err();
        assert!(err.contains("R18"), "{err}");

        let enabled = store.set_show_r18(true).unwrap();
        assert!(enabled.show_r18);
        assert!(enabled.plugins[0].rating_allowed);
        assert!(enabled.plugins[0].enabled);
        let session = store.open_session("com.example.demo").unwrap();
        assert_eq!(session.plugin_id, "com.example.demo");

        let disabled = store.set_show_r18(false).unwrap();
        assert!(!disabled.show_r18);
        assert!(!disabled.plugins[0].rating_allowed);
        assert!(!disabled.plugins[0].enabled);
        assert!(store.open_session("com.example.demo").unwrap_err().contains("R18"));
        assert!(lock(&store.runtime.sessions).get(&session.session_id).is_none());

        assert!(normalize_rating("r18").unwrap() == "R18");
        assert!(normalize_rating("all").unwrap() == "G");
        assert!(normalize_rating("全年龄").unwrap() == "G");
        assert!(normalize_rating("R16").is_err());
        assert!(normalize_rating("R19").is_err());
    }

    #[test]
    fn repo_index_reads_rating_and_rejects_invalid() {
        let mut raw = repo_index_json();
        raw["plugins"][0]["versions"][0]["rating"] = serde_json::json!(" r18 ");
        let catalog = parse_repo_index_json(&raw.to_string()).unwrap();
        let version = catalog[0]
            .versions
            .iter()
            .find(|item| item.info.version == "1.2.0")
            .unwrap();
        assert_eq!(version.info.rating, "R18");
        // 未声明 rating 的旧索引条目按默认 G（全年龄）处理。
        let catalog = parse_repo_index_json(&repo_index_json().to_string()).unwrap();
        assert!(catalog[0]
            .versions
            .iter()
            .all(|item| item.info.rating == "G"));

        let mut bad = repo_index_json();
        bad["plugins"][0]["versions"][0]["rating"] = serde_json::json!("R99");
        assert!(parse_repo_index_json(&bad.to_string()).is_err());
        let mut r16 = repo_index_json();
        r16["plugins"][0]["versions"][0]["rating"] = serde_json::json!("R16");
        assert!(parse_repo_index_json(&r16.to_string()).is_err());
    }

    #[test]
    fn update_reports_new_permissions_and_downgrade() {
        let tmp = temp_dir("update");
        let store = ExtStore::new(&tmp.0);
        let first = manifest_json("com.example.demo", "1.2.0", &["net"], &["api.example.com"]);
        let package = valid_package(&tmp.0, "v1.vboxpkg", &first);
        let preview = store.import_local_package(&package).unwrap();
        store.commit_staging(&preview.token).unwrap();

        let second = manifest_json(
            "com.example.demo",
            "1.3.0",
            &["net", "storage"],
            &["api.example.com", "*.example.org"],
        );
        let package = valid_package(&tmp.0, "v2.vboxpkg", &second);
        let preview = store.import_local_package(&package).unwrap();
        assert!(preview.is_update);
        assert!(!preview.is_downgrade);
        assert_eq!(preview.old_version.as_deref(), Some("1.2.0"));
        assert_eq!(preview.added_permissions, vec!["storage"]);
        assert_eq!(preview.added_net, vec!["*.example.org"]);
        store.commit_staging(&preview.token).unwrap();

        let downgrade = manifest_json("com.example.demo", "1.0.0", &["net"], &["api.example.com"]);
        let package = valid_package(&tmp.0, "v0.vboxpkg", &downgrade);
        let preview = store.import_local_package(&package).unwrap();
        assert!(preview.is_update);
        assert!(preview.is_downgrade);
        assert_eq!(preview.old_version.as_deref(), Some("1.3.0"));
        store.cancel_staging(&preview.token).unwrap();
        assert_eq!(store.overview().plugins[0].details.version, "1.3.0");
        assert!(!store.root.join(".staging").exists());
    }

    #[test]
    fn rejects_traversal_duplicates_bad_manifest_and_wrong_sdk() {
        let tmp = temp_dir("reject");
        let store = ExtStore::new(&tmp.0);
        let manifest = manifest_json("com.example.demo", "1.0.0", &["net"], &["api.example.com"]);

        let traversal = tmp.0.join("traversal.vboxpkg");
        write_package(
            &traversal,
            &manifest,
            &[("dist/index.html", b"x"), ("../escape.txt", b"x")],
        );
        let err = store.import_local_package(&traversal).unwrap_err();
        assert!(err.contains("非法") || err.contains("路径"), "{err}");
        assert!(!tmp.0.join("escape.txt").exists());

        let duplicate = tmp.0.join("duplicate.vboxpkg");
        write_package(
            &duplicate,
            &manifest,
            &[
                ("dist/index.html", b"x"),
                ("dist/index.html", b"y"),
            ],
        );
        let err = store.import_local_package(&duplicate).unwrap_err();
        assert!(err.contains("重复"), "{err}");

        let bad_sdk = manifest_json("com.example.demo", "1.0.0", &["net"], &["api.example.com"])
            .replace("^1.0.0", "^2.0.0");
        let package = valid_package(&tmp.0, "sdk.vboxpkg", &bad_sdk);
        let err = store.import_local_package(&package).unwrap_err();
        assert!(err.contains("SDK"), "{err}");

        let bad_permission =
            manifest_json("com.example.demo", "1.0.0", &["root"], &["api.example.com"]);
        let package = valid_package(&tmp.0, "permission.vboxpkg", &bad_permission);
        let err = store.import_local_package(&package).unwrap_err();
        assert!(err.contains("未知权限"), "{err}");

        let blocked = tmp.0.join("blocked.vboxpkg");
        write_package(
            &blocked,
            &manifest,
            &[("dist/index.html", b"x"), ("dist/tool.exe", b"MZ")],
        );
        let err = store.import_local_package(&blocked).unwrap_err();
        assert!(err.contains("文件类型"), "{err}");

        let wrong_ext = tmp.0.join("demo.zip");
        write_package(
            &wrong_ext,
            &manifest,
            &[("dist/index.html", b"x")],
        );
        let err = store.import_local_package(&wrong_ext).unwrap_err();
        assert!(err.contains("vboxpkg"), "{err}");

        // 失败的导入不会留下临时目录。
        let names: Vec<String> = fs::read_dir(&store.root)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .collect();
        assert!(
            names.iter().all(|name| !name.starts_with(".staging-")),
            "{names:?}"
        );
    }

    #[test]
    fn failed_commit_keeps_installed_version() {
        let tmp = temp_dir("keep-old");
        let store = ExtStore::new(&tmp.0);
        let first = manifest_json("com.example.demo", "1.0.0", &["net"], &["api.example.com"]);
        let package = valid_package(&tmp.0, "v1.vboxpkg", &first);
        let preview = store.import_local_package(&package).unwrap();
        store.commit_staging(&preview.token).unwrap();

        // 直接把坏清单塞进 staging，模拟确认前的二次校验失败。
        let staging = store.root.join(".staging-broken");
        fs::create_dir_all(&staging).unwrap();
        fs::write(
            staging.join("plugin.json"),
            manifest_json("com.example.demo", "2.0.0", &["net"], &["api.example.com"]),
        )
        .unwrap();
        let err = store.commit_staging("broken").unwrap_err();
        assert!(err.contains("入口"), "{err}");
        let overview = store.overview();
        assert_eq!(overview.plugins.len(), 1);
        assert_eq!(overview.plugins[0].details.version, "1.0.0");
        assert!(store.root.join("com.example.demo/plugin.json").is_file());
    }

    #[test]
    fn net_and_nav_rules() {
        assert!(normalize_net_host("*.example.com").is_ok());
        assert!(normalize_net_host("API.Example.COM").unwrap() == "api.example.com");
        assert!(normalize_net_host("localhost").is_ok());
        for bad in [
            "https://example.com",
            "example.com/path",
            "example.com:443",
            "*",
            "*.*.example.com",
            "*.com",
            "a..b",
            "",
        ] {
            assert!(normalize_net_host(bad).is_err(), "{bad}");
        }

        let manifest = serde_json::json!({
            "manifestVersion": 1,
            "id": "com.example.demo",
            "name": "测试插件",
            "version": "1.0.0",
            "sdk": "^1.0.0",
            "entry": "dist/index.html",
            "contributes": { "nav": [
                { "id": "home", "title": "首页", "page": "home" },
                { "id": "home", "title": "重复", "page": "other" }
            ] }
        });
        let parsed: ExtManifest = serde_json::from_value(manifest).unwrap();
        let err = validate_and_normalize(parsed, None).unwrap_err();
        assert!(err.contains("导航项 id 重复"), "{err}");

        let bad_title = serde_json::json!({
            "manifestVersion": 1,
            "id": "com.example.demo",
            "name": "测试插件",
            "version": "1.0.0",
            "sdk": "^1.0.0",
            "entry": "dist/index.html",
            "contributes": { "nav": [
                { "id": "home", "title": "标题明显超过了十二个字符的上限", "page": "home" }
            ] }
        });
        let parsed: ExtManifest = serde_json::from_value(bad_title).unwrap();
        let err = validate_and_normalize(parsed, None).unwrap_err();
        assert!(err.contains("title"), "{err}");
    }

    fn write_dev_project(dir: &Path, manifest: &str, with_dist: bool) {
        fs::create_dir_all(dir).unwrap();
        fs::write(dir.join("plugin.json"), manifest).unwrap();
        if with_dist {
            fs::create_dir_all(dir.join("dist")).unwrap();
            fs::write(dir.join("dist/index.html"), b"<!doctype html><html></html>").unwrap();
        }
    }

    #[test]
    fn dev_plugins_persist_and_keep_isolated_storage() {
        let tmp = temp_dir("dev-persist");
        let data = tmp.0.join("data");
        let project = tmp.0.join("demo-plugin");
        let manifest = manifest_json("com.example.demo", "1.0.0", &["storage"], &[]);
        write_dev_project(&project, &manifest, true);

        let key = {
            let store = ExtStore::new(&data);
            let info = store.dev_add_or_update(&project, None).unwrap();
            assert!(info.available);
            assert!(info.enabled);
            assert_eq!(info.dev_server, None);
            let session = store.open_session(&info.key).unwrap();
            store
                .storage_set(&session.session_id, "token", json!({"v": 1}))
                .unwrap();
            assert!(data
                .join("extensions-dev-data")
                .join(&info.key)
                .join("storage.json")
                .is_file());
            assert!(!data
                .join("extensions-data")
                .join("com.example.demo")
                .join("storage.json")
                .exists());
            info.key
        };

        // 模拟重启：dev 登记从 extensions.json 恢复，key 稳定。
        let store = ExtStore::new(&data);
        let overview = store.dev_overview();
        assert_eq!(overview.len(), 1);
        assert_eq!(overview[0].key, key);
        assert!(overview[0].available);
        assert!(overview[0].enabled);
        let session = store.open_session(&key).unwrap();
        assert!(session.is_dev);
        assert_eq!(
            store.storage_get(&session.session_id, "token").unwrap()["value"]["v"].as_i64(),
            Some(1)
        );
        store.dev_remove(&key).unwrap();
        assert!(ExtStore::new(&data).dev_overview().is_empty());
    }

    #[test]
    fn player_cache_roundtrip_ttl_permissions_and_corruption() {
        let tmp = temp_dir("player-cache");
        let data = tmp.0.join("data");
        let project = tmp.0.join("cache-plugin");
        let manifest = manifest_json("com.example.cache", "1.0.0", &["player", "storage"], &[]);
        write_dev_project(&project, &manifest, true);

        let store = ExtStore::new(&data);
        let info = store.dev_add_or_update(&project, None).unwrap();
        let session = store.open_session(&info.key).unwrap();
        let sid = session.session_id.clone();

        assert!(store.cache_get(&sid, "detail:1").unwrap().is_none());
        assert!(store.cache_keys(&sid).unwrap().is_empty());

        let now = now_millis();
        let value = json!({"url": "https://cdn.example.com/a.mp4", "n": 1});
        store
            .cache_set(
                &sid,
                "play:1|sid|HD",
                value.clone(),
                Some(604_800.0),
                Some((now + 10_000) as f64),
            )
            .unwrap();
        let entry = store
            .cache_get(&sid, "play:1|sid|HD")
            .unwrap()
            .expect("cache entry");
        assert_eq!(entry["value"], value);
        assert!(entry["savedAt"].as_u64().unwrap() > 0);
        let expires = entry["expiresAt"].as_u64().unwrap();
        assert!(expires > now && expires <= now + 10_100, "{expires}");
        assert_eq!(
            store.cache_keys(&sid).unwrap(),
            vec!["play:1|sid|HD".to_string()]
        );

        // 独立缓存文件，不进入 storage.json，也不污染正式插件数据目录。
        let cache_file = data
            .join("extensions-dev-data")
            .join(&info.key)
            .join("playback-cache.json");
        assert!(cache_file.is_file());
        let raw: Value = serde_json::from_str(&fs::read_to_string(&cache_file).unwrap()).unwrap();
        assert_eq!(raw["version"], 1);
        assert!(!data
            .join("extensions-dev-data")
            .join(&info.key)
            .join("storage.json")
            .exists());
        assert!(!data
            .join("extensions-data")
            .join("com.example.cache")
            .join("playback-cache.json")
            .exists());

        // expiresAt 已过期：不写入，并移除同键旧值。
        store
            .cache_set(&sid, "play:1|sid|HD", json!(1), None, Some(1.0))
            .unwrap();
        assert!(store.cache_get(&sid, "play:1|sid|HD").unwrap().is_none());

        // 显式到期时间生效。
        store
            .cache_set(
                &sid,
                "short",
                json!(1),
                None,
                Some((now_millis() + 20) as f64),
            )
            .unwrap();
        std::thread::sleep(Duration::from_millis(60));
        assert!(store.cache_get(&sid, "short").unwrap().is_none());

        // 默认 TTL 1 天；过小/过大的 ttlSec 夹到 60 秒 / 7 天。
        let before = now_millis();
        store
            .cache_set(&sid, "default-ttl", json!(1), None, None)
            .unwrap();
        let expires = store
            .cache_get(&sid, "default-ttl")
            .unwrap()
            .unwrap()["expiresAt"]
            .as_u64()
            .unwrap();
        assert!(expires >= before + 86_400_000 - 100);
        assert!(expires <= now_millis() + 86_400_000 + 100);
        store
            .cache_set(&sid, "min-ttl", json!(1), Some(1.0), None)
            .unwrap();
        let expires = store
            .cache_get(&sid, "min-ttl")
            .unwrap()
            .unwrap()["expiresAt"]
            .as_u64()
            .unwrap();
        assert!(expires >= before + 60_000 - 100);
        assert!(expires <= now_millis() + 60_000 + 100);

        // 参数与配额校验。
        for bad_key in [String::new(), "k".repeat(MAX_CACHE_KEY_CHARS + 1), "a\nb".to_string()] {
            let err = store
                .cache_set(&sid, &bad_key, json!(1), None, None)
                .unwrap_err();
            assert!(err.contains("E_INVALID_ARGUMENT"), "{err}");
        }
        assert!(store
            .cache_set(&sid, "bad-ttl", json!(1), Some(f64::NAN), None)
            .unwrap_err()
            .contains("E_INVALID_ARGUMENT"));
        assert!(store
            .cache_set(&sid, "bad-exp", json!(1), None, Some(0.0))
            .unwrap_err()
            .contains("E_INVALID_ARGUMENT"));
        let huge = json!("x".repeat(MAX_CACHE_ENTRY_BYTES + 1));
        assert!(store
            .cache_set(&sid, "huge", huge, None, None)
            .unwrap_err()
            .contains("E_STORAGE_QUOTA"));

        // remove / clear。
        store.cache_remove(&sid, "min-ttl").unwrap();
        assert!(store.cache_get(&sid, "min-ttl").unwrap().is_none());

        // 损坏文件按空缓存处理，下次写入覆盖重建。
        fs::write(&cache_file, b"not json").unwrap();
        assert!(store.cache_get(&sid, "default-ttl").unwrap().is_none());
        assert!(store.cache_keys(&sid).unwrap().is_empty());
        store
            .cache_set(&sid, "after-corrupt", json!({"ok": true}), None, None)
            .unwrap();
        assert!(store.cache_get(&sid, "after-corrupt").unwrap().is_some());
        store.cache_clear(&sid).unwrap();
        assert!(store.cache_keys(&sid).unwrap().is_empty());
        assert!(!cache_file.exists());

        // 缺少 player 权限时全部缓存 API 拒绝。
        let denied_project = tmp.0.join("denied-plugin");
        let denied_manifest = manifest_json("com.example.denied", "1.0.0", &["storage"], &[]);
        write_dev_project(&denied_project, &denied_manifest, true);
        let denied = store.dev_add_or_update(&denied_project, None).unwrap();
        let denied_session = store.open_session(&denied.key).unwrap();
        let denied_sid = denied_session.session_id;
        assert!(store
            .cache_get(&denied_sid, "k")
            .unwrap_err()
            .contains("E_PERMISSION_DENIED"));
        assert!(store
            .cache_set(&denied_sid, "k", json!(1), None, None)
            .unwrap_err()
            .contains("E_PERMISSION_DENIED"));
        assert!(store
            .cache_remove(&denied_sid, "k")
            .unwrap_err()
            .contains("E_PERMISSION_DENIED"));
        assert!(store
            .cache_clear(&denied_sid)
            .unwrap_err()
            .contains("E_PERMISSION_DENIED"));
        assert!(store
            .cache_keys(&denied_sid)
            .unwrap_err()
            .contains("E_PERMISSION_DENIED"));
    }

    #[test]
    fn player_cache_evicts_oldest_and_enforces_total_size() {
        // 纯逻辑：总容量超过 8 MB 时按 savedAt 淘汰最旧条目。
        let value = json!("x".repeat(MAX_CACHE_ENTRY_BYTES - 1024));
        let mut file = ExtCacheFile::default();
        for index in 0..10u64 {
            file.entries.insert(
                format!("k{index}"),
                ExtCacheEntry {
                    value: value.clone(),
                    saved_at: index + 1,
                    expires_at: 10_000,
                },
            );
        }
        assert!(serde_json::to_vec(&file).unwrap().len() > MAX_CACHE_TOTAL_BYTES);
        trim_cache_to_limits(&mut file);
        assert!(serde_json::to_vec(&file).unwrap().len() <= MAX_CACHE_TOTAL_BYTES);
        assert!(file.entries.len() < 10);
        assert!(!file.entries.contains_key("k0"));
        assert!(file.entries.contains_key("k9"));

        // 实际落盘：条目数超过 256 时淘汰最旧键。
        let tmp = temp_dir("player-cache-count");
        let data = tmp.0.join("data");
        let project = tmp.0.join("count-plugin");
        let manifest = manifest_json("com.example.count", "1.0.0", &["player"], &[]);
        write_dev_project(&project, &manifest, true);
        let store = ExtStore::new(&data);
        let info = store.dev_add_or_update(&project, None).unwrap();
        let session = store.open_session(&info.key).unwrap();
        let sid = session.session_id;
        for index in 0..=MAX_CACHE_ENTRIES {
            store
                .cache_set(&sid, &format!("k-{index:03}"), json!(index), None, None)
                .unwrap();
        }
        let keys = store.cache_keys(&sid).unwrap();
        assert_eq!(keys.len(), MAX_CACHE_ENTRIES);
        assert!(!keys.iter().any(|key| key == "k-000"));
        assert!(keys.iter().any(|key| key == &format!("k-{MAX_CACHE_ENTRIES:03}")));
    }

    #[test]
    fn dev_server_url_validates_and_skips_dist_entry_check() {
        let tmp = temp_dir("dev-server");
        let data = tmp.0.join("data");
        let project = tmp.0.join("vite-plugin");
        let manifest = manifest_json("com.example.demo", "1.0.0", &[], &[]).replace(
            "\"entry\":\"dist/index.html\"",
            "\"entry\":\"dist/index.html\",\"dev\":{\"url\":\"localhost:5173\"}",
        );
        assert!(manifest.contains("\"dev\""));
        // 只有源码，没有 dist 产物。
        write_dev_project(&project, &manifest, false);

        let store = ExtStore::new(&data);
        let info = store.dev_add_or_update(&project, None).unwrap();
        assert!(info.available, "{:?}", info.error);
        assert_eq!(info.dev_server.as_deref(), Some("http://localhost:5173"));

        let updated = store
            .dev_set_server(&info.key, Some("http://127.0.0.1:5174/"))
            .unwrap();
        assert_eq!(updated.dev_server.as_deref(), Some("http://127.0.0.1:5174"));

        assert!(store
            .dev_set_server(&info.key, Some("http://example.com:5173"))
            .is_err());
        assert!(store
            .dev_set_server(&info.key, Some("http://localhost:5173/sub"))
            .is_err());

        // 目录消失后保留登记并标记不可用，而不是丢掉。
        fs::remove_dir_all(&project).unwrap();
        let overview = ExtStore::new(&data).dev_overview();
        assert_eq!(overview.len(), 1);
        assert!(!overview[0].available);
        assert!(overview[0].error.is_some());
    }

    #[test]
    fn cookie_bridge_forwards_only_configured_source_cookies() {
        use reqwest::cookie::CookieStore as _;

        let dir = temp_dir("cookie-bridge");
        let jar = PluginCookieJar::load(dir.0.join("cookies.json"));
        let source = Url::parse("https://hongguoduanju.com/").unwrap();
        let target = Url::parse("https://api5-normal-sinfonlinea.fqnovel.com/reading/user/info/v1/").unwrap();
        let other = Url::parse("https://example.com/").unwrap();
        let set_cookie_1 = reqwest::header::HeaderValue::from_static(
            "sessionid=abc123; Domain=hongguoduanju.com; Path=/; Secure; HttpOnly",
        );
        let set_cookie_2 = reqwest::header::HeaderValue::from_static(
            "passport_csrf_token=csrf456; Domain=hongguoduanju.com; Path=/; Secure",
        );
        jar.set_cookies(&mut [&set_cookie_1, &set_cookie_2].into_iter(), &source);
        let target_own = reqwest::header::HeaderValue::from_static("ttreq=own; Path=/");
        jar.set_cookies(&mut [&target_own].into_iter(), &target);

        let rules = vec![ExtCookieBridge {
            from: "hongguoduanju.com".to_string(),
            to: vec!["api5-normal-sinfonlinea.fqnovel.com".to_string()],
            names: Vec::new(),
        }];
        let header = jar.request_header(&target, &rules).unwrap();
        assert!(header.contains("sessionid=abc123"), "{header}");
        assert!(header.contains("passport_csrf_token=csrf456"), "{header}");
        assert!(header.contains("ttreq=own"), "{header}");
        // 未配置映射的目标域不携带来源站 Cookie。
        assert!(jar.request_header(&other, &rules).is_none());
        // 同名 Cookie 以目标域自身为准。
        let same = reqwest::header::HeaderValue::from_static("sessionid=own-target; Path=/");
        jar.set_cookies(&mut [&same].into_iter(), &target);
        let header = jar.request_header(&target, &rules).unwrap();
        assert!(header.contains("sessionid=own-target"), "{header}");
        assert!(!header.contains("sessionid=abc123"), "{header}");
        assert!(header.contains("passport_csrf_token=csrf456"), "{header}");

        // names 白名单只转发指定 Cookie。
        let filtered = vec![ExtCookieBridge {
            from: "hongguoduanju.com".to_string(),
            to: vec!["*.fqnovel.com".to_string()],
            names: vec!["passport_csrf_token".to_string()],
        }];
        let header = jar.request_header(&target, &filtered).unwrap();
        assert!(header.contains("passport_csrf_token=csrf456"), "{header}");
        assert!(!header.contains("sessionid=abc123"), "{header}");
    }

    #[test]
    fn manifest_cookie_bridge_requires_auth_permission_and_valid_hosts() {
        let base = serde_json::json!({
            "manifestVersion": 1,
            "id": "com.example.hongguo",
            "name": "红果短剧",
            "version": "1.0.0",
            "sdk": "^1.0.0",
            "entry": "dist/index.html",
            "permissions": ["net", "auth"],
            "net": ["hongguoduanju.com", "api5-normal-sinfonlinea.fqnovel.com"],
            "auth": {
                "cookieBridge": [{
                    "from": "hongguoduanju.com",
                    "to": ["api5-normal-sinfonlinea.fqnovel.com"],
                    "names": ["sessionid", "sessionid_ss", "passport_csrf_token"]
                }]
            }
        });
        let parsed: ExtManifest = serde_json::from_value(base.clone()).unwrap();
        let normalized = validate_and_normalize(parsed, None).unwrap();
        let bridge = normalized.cookie_bridge();
        assert_eq!(bridge.len(), 1);
        assert_eq!(bridge[0].from, "hongguoduanju.com");
        assert_eq!(bridge[0].to, vec!["api5-normal-sinfonlinea.fqnovel.com"]);
        assert_eq!(bridge[0].names.len(), 3);

        let mut without_auth = base.clone();
        without_auth["permissions"] = serde_json::json!(["net"]);
        let parsed: ExtManifest = serde_json::from_value(without_auth).unwrap();
        let err = validate_and_normalize(parsed, None).unwrap_err();
        assert!(err.contains("auth"), "{err}");

        let mut wildcard_from = base.clone();
        wildcard_from["auth"]["cookieBridge"][0]["from"] = serde_json::json!("*.hongguoduanju.com");
        let parsed: ExtManifest = serde_json::from_value(wildcard_from).unwrap();
        assert!(validate_and_normalize(parsed, None).is_err());

        let mut bad_name = base;
        bad_name["auth"]["cookieBridge"][0]["names"] = serde_json::json!(["bad name;=x"]);
        let parsed: ExtManifest = serde_json::from_value(bad_name).unwrap();
        assert!(validate_and_normalize(parsed, None).is_err());
    }

    #[test]
    fn repo_url_normalization_accepts_https_and_github_shorthand() {
        assert_eq!(
            normalize_repo_url("https://raw.githubusercontent.com/q310550690/VBox-plugins/main/catalog/index.json")
                .unwrap(),
            "https://raw.githubusercontent.com/q310550690/VBox-plugins/main/catalog/index.json"
        );
        for raw in [
            "https://github.com/q310550690/VBox-plugins",
            "  https://github.com/q310550690/VBox-plugins/  ",
            "https://github.com/q310550690/VBox-plugins.git",
        ] {
            assert_eq!(
                normalize_repo_url(raw).unwrap(),
                OFFICIAL_PLUGIN_REPO_URL
            );
        }
        assert!(normalize_repo_url("http://github.com/a/b").is_err());
        assert!(normalize_repo_url("https://user:pass@example.com/index.json").is_err());
        assert!(normalize_repo_url("").is_err());
        assert!(normalize_repo_url("https://example.com/index.json").is_ok());
    }

    fn repo_index_json() -> serde_json::Value {
        serde_json::json!({
            "schemaVersion": 1,
            "plugins": [{
                "id": "com.example.demo",
                "name": "演示插件",
                "summary": "演示仓库条目",
                "homepage": "https://github.com/example/demo",
                "versions": [
                    {
                        "version": "1.2.0",
                        "sdk": "^1.1.0",
                        "download": "https://github.com/example/demo/releases/download/v1.2.0/demo-1.2.0.vboxpkg",
                        "sha256": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
                        "size": 12345,
                        "permissions": ["net", "storage", "net"],
                        "net": ["API.Example.com", "*.cdn.example.com"]
                    },
                    {
                        "version": "2.0.0",
                        "sdk": "^2.0.0",
                        "download": "https://github.com/example/demo/releases/download/v2.0.0/demo-2.0.0.vboxpkg",
                        "sha256": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
                    },
                    {
                        "version": "1.0.0",
                        "sdk": "^1.0.0",
                        "download": "https://github.com/example/demo/releases/download/v1.0.0/demo-1.0.0.vboxpkg",
                        "sha256": "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc"
                    }
                ]
            }]
        })
    }

    #[test]
    fn repo_index_selects_latest_compatible_and_detects_updates() {
        let text = repo_index_json().to_string();
        let catalog = parse_repo_index_json(&text).unwrap();
        assert_eq!(catalog.len(), 1);
        let plugin = catalog.into_iter().next().unwrap();
        let info = repo_plugin_info(plugin, Some("1.0.0"), OFFICIAL_PLUGIN_REPO_URL, true);
        assert_eq!(
            info.versions.iter().map(|v| v.version.as_str()).collect::<Vec<_>>(),
            vec!["2.0.0", "1.2.0", "1.0.0"]
        );
        let latest = info.latest.expect("latest compatible");
        assert_eq!(latest.version, "1.2.0");
        assert_eq!(latest.sha256, "a".repeat(64));
        assert_eq!(latest.permissions, vec!["net", "storage"]);
        assert_eq!(latest.net, vec!["api.example.com", "*.cdn.example.com"]);
        assert_eq!(info.installed_version.as_deref(), Some("1.0.0"));
        assert!(info.update_available);

        let plugin = parse_repo_index_json(&text).unwrap().remove(0);
        let up_to_date = repo_plugin_info(plugin, Some("1.2.0"), "custom", false);
        assert!(!up_to_date.update_available);
        assert_eq!(up_to_date.latest.expect("latest").version, "1.2.0");

        let plugin = parse_repo_index_json(&text).unwrap().remove(0);
        let fresh = repo_plugin_info(plugin, None, "custom", false);
        assert_eq!(fresh.installed_version, None);
        assert!(!fresh.update_available);
        assert!(!fresh.hidden);
    }

    #[test]
    fn repo_index_reads_hidden_flag_and_defaults_false() {
        let mut raw = repo_index_json();
        raw["plugins"][0]["hidden"] = serde_json::json!(true);
        let catalog = parse_repo_index_json(&raw.to_string()).unwrap();
        let hidden = repo_plugin_info(catalog.into_iter().next().unwrap(), None, "custom", true);
        assert!(hidden.hidden);
        assert_eq!(
            serde_json::to_value(&hidden).unwrap()["hidden"],
            serde_json::json!(true)
        );

        let catalog = parse_repo_index_json(&repo_index_json().to_string()).unwrap();
        let normal = repo_plugin_info(catalog.into_iter().next().unwrap(), None, "custom", true);
        assert!(!normal.hidden);
        assert_eq!(
            serde_json::to_value(&normal).unwrap()["hidden"],
            serde_json::json!(false)
        );
    }

    #[test]
    fn repo_index_reads_categories_and_rejects_invalid() {
        let mut raw = repo_index_json();
        raw["plugins"][0]["categories"] =
            serde_json::json!([" 影音娱乐 ", "工具", "影音娱乐", ""]);
        assert!(parse_repo_index_json(&raw.to_string()).is_err());

        raw["plugins"][0]["categories"] = serde_json::json!([" 影音娱乐 ", "工具", "影音娱乐"]);
        let catalog = parse_repo_index_json(&raw.to_string()).unwrap();
        let info = repo_plugin_info(catalog.into_iter().next().unwrap(), None, "custom", false);
        assert_eq!(info.categories, vec!["影音娱乐", "工具"]);
        assert_eq!(
            serde_json::to_value(&info).unwrap()["categories"],
            serde_json::json!(["影音娱乐", "工具"])
        );

        let catalog = parse_repo_index_json(&repo_index_json().to_string()).unwrap();
        let normal = repo_plugin_info(catalog.into_iter().next().unwrap(), None, "custom", false);
        assert!(normal.categories.is_empty());
        assert!(serde_json::to_value(&normal).unwrap().get("categories").is_none());
    }

    #[test]
    fn repo_index_sorts_plugins_by_order_with_stable_ties() {
        let base = repo_index_json();
        let template = base["plugins"][0].clone();
        let mut default = template.clone();
        default["id"] = serde_json::json!("com.example.default");
        let mut first = template.clone();
        first["id"] = serde_json::json!("com.example.first");
        first["order"] = serde_json::json!(20);
        let mut second = template.clone();
        second["id"] = serde_json::json!("com.example.second");
        second["order"] = serde_json::json!(10);
        let mut third = template;
        third["id"] = serde_json::json!("com.example.third");
        third["order"] = serde_json::json!(10);
        let mut index = base;
        index["plugins"] = serde_json::json!([first, default, second, third]);
        let ids: Vec<String> = parse_repo_index_json(&index.to_string())
            .unwrap()
            .into_iter()
            .map(|plugin| plugin.id)
            .collect();
        assert_eq!(
            ids,
            vec![
                "com.example.second".to_string(),
                "com.example.third".to_string(),
                "com.example.first".to_string(),
                "com.example.default".to_string(),
            ]
        );
    }

    #[test]
    fn repo_index_rejects_invalid_and_unknown_versions() {
        let mut bad_version = repo_index_json();
        bad_version["schemaVersion"] = serde_json::json!(2);
        assert!(parse_repo_index_json(&bad_version.to_string()).is_err());

        let mut bad_download = repo_index_json();
        bad_download["plugins"][0]["versions"][0]["download"] =
            serde_json::json!("http://example.com/demo.vboxpkg");
        assert!(parse_repo_index_json(&bad_download.to_string()).is_err());

        let mut bad_sha = repo_index_json();
        bad_sha["plugins"][0]["versions"][0]["sha256"] = serde_json::json!("1234");
        assert!(parse_repo_index_json(&bad_sha.to_string()).is_err());

        let mut bad_permission = repo_index_json();
        bad_permission["plugins"][0]["versions"][0]["permissions"] =
            serde_json::json!(["root"]);
        assert!(parse_repo_index_json(&bad_permission.to_string()).is_err());

        let mut duplicate = repo_index_json();
        duplicate["plugins"][0]["versions"][2]["version"] = serde_json::json!("1.2.0");
        assert!(parse_repo_index_json(&duplicate.to_string()).is_err());

        let mut duplicate_id = repo_index_json();
        let second = duplicate_id["plugins"][0].clone();
        duplicate_id["plugins"].as_array_mut().unwrap().push(second);
        assert!(parse_repo_index_json(&duplicate_id.to_string()).is_err());

        let mut empty_versions = repo_index_json();
        empty_versions["plugins"][0]["versions"] = serde_json::json!([]);
        assert!(parse_repo_index_json(&empty_versions.to_string()).is_err());
    }

    #[test]
    fn repo_config_persists_custom_sources() {
        let dir = temp_dir("repo-state");
        let store = ExtStore::new(&dir.0);
        assert!(store
            .add_repo("https://github.com/example/extensions")
            .is_ok());
        assert!(store
            .add_repo("https://github.com/example/extensions")
            .is_err());
        assert!(store.add_repo(OFFICIAL_PLUGIN_REPO_URL).is_err());

        let reloaded = ExtStore::new(&dir.0);
        let repos = lock(&reloaded.state).repos.clone();
        assert_eq!(
            repos,
            vec!["https://raw.githubusercontent.com/example/extensions/main/catalog/index.json"]
        );
        assert!(reloaded
            .remove_repo("https://raw.githubusercontent.com/example/extensions/main/catalog/index.json")
            .is_ok());
        assert!(lock(&reloaded.state).repos.is_empty());
        assert!(reloaded.remove_repo(OFFICIAL_PLUGIN_REPO_URL).is_err());
    }
}
