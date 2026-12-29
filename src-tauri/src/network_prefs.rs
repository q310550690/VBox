//! 网络代理设置持久化（JSON）：`<app_data_dir>/network.json`。
//!
//! 两件互相独立的事：
//! - 出网模式（三选一）：`system` 系统代理 / `direct` 直连 / `custom` 自定义 HTTP(S) 代理；
//! - GitHub 国内代理开关 + 线路：`githubProxy`（独立开关）与 `githubMirror`（内置线路 id），
//!   开启后 GitHub 请求走所选国内镜像（直连镜像），其余请求仍按出网模式走。
//!
//! 读取/保存时同步注入 `vbox_core::net` 全局配置，并刷新已有播放器的 mpv 代理。

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};
use vbox_core::net::{
    self, DEFAULT_GITHUB_MIRROR_ID, GITHUB_MIRRORS, GithubMirrorInfo, GithubProxyTestResult,
    NetworkConfig, NetworkMode,
};

const FILE_NAME: &str = "network.json";

fn default_github_proxy() -> bool {
    true
}

fn default_github_mirror() -> String {
    DEFAULT_GITHUB_MIRROR_ID.to_string()
}

/// 持久化内容（字段 camelCase 与前端契约一致）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkPrefs {
    #[serde(default)]
    pub mode: NetworkMode,
    #[serde(default)]
    pub custom_proxy: String,
    /// 独立开关：GitHub 国内代理（可和任意出网模式同时开启）
    #[serde(default = "default_github_proxy")]
    pub github_proxy: bool,
    /// 选中的 GitHub 国内线路 id
    #[serde(default = "default_github_mirror")]
    pub github_mirror: String,
}

impl Default for NetworkPrefs {
    fn default() -> Self {
        Self {
            mode: NetworkMode::Direct,
            custom_proxy: String::new(),
            github_proxy: default_github_proxy(),
            github_mirror: default_github_mirror(),
        }
    }
}

/// 返回给设置页的完整视图（含只读探测结果与内置线路列表）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkPrefsView {
    pub mode: NetworkMode,
    pub custom_proxy: String,
    pub github_proxy: bool,
    pub github_mirror: String,
    /// 当前系统 / 环境变量探测到的代理地址（没有则 null）。
    pub system_proxy: Option<String>,
    /// 当前出网模式实际生效的 HTTP(S) 代理地址（直连为 null）。
    pub active_proxy: Option<String>,
    /// 内置 GitHub 国内代理线路（按展示顺序）。
    pub github_mirrors: Vec<GithubMirrorInfo>,
}

/// 校验并归一化设置。
///
/// - `custom` 模式必须有合法的 HTTP(S) 代理地址（补全 `http://` 并去掉末尾 `/`）；
/// - 其它模式允许保留未填写/草稿状态的自定义地址，方便用户先切走再回来改；
/// - 未知 GitHub 线路 id 回退默认线路。
fn normalize_prefs(prefs: &NetworkPrefs) -> Result<NetworkPrefs, String> {
    let github_mirror = net::normalize_github_mirror_id(&prefs.github_mirror);
    let raw = prefs.custom_proxy.trim().to_string();
    if prefs.mode == NetworkMode::Custom {
        let Some(proxy) = net::normalize_proxy_url(&raw) else {
            return Err(
                "自定义代理地址无效：请填写 http:// 或 https:// 代理（例如 http://127.0.0.1:7890）"
                    .to_string(),
            );
        };
        return Ok(NetworkPrefs {
            mode: prefs.mode,
            custom_proxy: proxy,
            github_proxy: prefs.github_proxy,
            github_mirror,
        });
    }
    let custom_proxy = if raw.is_empty() {
        raw
    } else {
        net::normalize_proxy_url(&raw).unwrap_or(raw)
    };
    Ok(NetworkPrefs {
        mode: prefs.mode,
        custom_proxy,
        github_proxy: prefs.github_proxy,
        github_mirror,
    })
}

/// 把已保存设置注入 `vbox_core::net` 全局配置。
pub fn apply_to_core(prefs: &NetworkPrefs) {
    net::set_config(NetworkConfig {
        mode: prefs.mode,
        custom_proxy: prefs.custom_proxy.clone(),
        github_proxy: prefs.github_proxy,
        github_mirror: prefs.github_mirror.clone(),
    });
}

fn view_of(prefs: &NetworkPrefs) -> NetworkPrefsView {
    NetworkPrefsView {
        mode: prefs.mode,
        custom_proxy: prefs.custom_proxy.clone(),
        github_proxy: prefs.github_proxy,
        github_mirror: prefs.github_mirror.clone(),
        system_proxy: net::system_proxy_url(),
        active_proxy: net::active_proxy_url(),
        github_mirrors: GITHUB_MIRRORS.to_vec(),
    }
}

fn mode_label(mode: NetworkMode) -> &'static str {
    match mode {
        NetworkMode::System => "系统代理",
        NetworkMode::Direct => "直连",
        NetworkMode::Custom => "自定义代理",
    }
}

/// 网络代理设置存储（Tauri managed state）。
pub struct NetworkPrefsStore {
    path: PathBuf,
    /// 串行化读改写，避免并发保存互相覆盖
    lock: Mutex<()>,
}

impl NetworkPrefsStore {
    pub fn new(dir: &Path) -> Self {
        let _ = std::fs::create_dir_all(dir);
        Self {
            path: dir.join(FILE_NAME),
            lock: Mutex::new(()),
        }
    }

    /// 文件路径（测试 / 排障用）。
    #[cfg(test)]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 读取设置：缺失或损坏时回退默认值（系统代理 + GitHub 国内代理开启）。
    pub fn load(&self) -> NetworkPrefs {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        match read_prefs(&self.path) {
            Ok(prefs) => match normalize_prefs(&prefs) {
                Ok(normalized) => normalized,
                Err(err) => {
                    eprintln!(
                        "[vbox] 网络代理设置无效({}): {err}，使用默认值",
                        self.path.display()
                    );
                    NetworkPrefs::default()
                }
            },
            Err(err) => {
                if self.path.exists() {
                    eprintln!(
                        "[vbox] 网络代理设置读取失败({}): {err}，使用默认值",
                        self.path.display()
                    );
                }
                NetworkPrefs::default()
            }
        }
    }

    /// 校验、归一化并原子写入；返回真正生效的设置。
    pub fn save(&self, prefs: &NetworkPrefs) -> Result<NetworkPrefs, String> {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let normalized = normalize_prefs(prefs)?;
        let text = serde_json::to_string_pretty(&normalized)
            .map_err(|err| format!("序列化网络代理设置失败: {err}"))?;
        write_atomic(&self.path, &text)?;
        Ok(normalized)
    }
}

fn read_prefs(path: &Path) -> Result<NetworkPrefs, String> {
    let text = std::fs::read_to_string(path).map_err(|err| format!("读取失败: {err}"))?;
    let mut value: serde_json::Value =
        serde_json::from_str(&text).map_err(|err| format!("解析失败: {err}"))?;
    let Some(object) = value.as_object_mut() else {
        return Err("解析失败: 顶层必须是 JSON 对象".to_string());
    };
    // 兼容开发期旧写法：mode=github 表示独立开关开启，出网模式回退系统代理。
    if object.get("mode").and_then(|mode| mode.as_str()) == Some("github") {
        object.insert(
            "mode".to_string(),
            serde_json::Value::String("system".to_string()),
        );
        object
            .entry("githubProxy".to_string())
            .or_insert(serde_json::Value::Bool(true));
    }
    serde_json::from_value::<NetworkPrefs>(value).map_err(|err| format!("解析失败: {err}"))
}

/// 原子写：写临时文件 → rename 覆盖；Windows 上 rename 失败时删目标重试一次。
fn write_atomic(path: &Path, contents: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|err| format!("创建设置目录失败({}): {err}", parent.display()))?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, contents)
        .map_err(|err| format!("写入临时设置文件失败({}): {err}", tmp.display()))?;
    match std::fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(first) => {
            if std::fs::remove_file(path).is_ok() && std::fs::rename(&tmp, path).is_ok() {
                return Ok(());
            }
            let _ = std::fs::remove_file(&tmp);
            Err(format!("保存网络代理设置失败({}): {first}", path.display()))
        }
    }
}

/* ---------------- Tauri 命令 ---------------- */

/// 读取网络代理设置（同时刷新系统代理探测结果）。
#[tauri::command]
pub fn network_prefs(store: State<'_, NetworkPrefsStore>) -> NetworkPrefsView {
    let prefs = store.load();
    let _ = net::refresh_system_proxy();
    view_of(&prefs)
}

/// 保存网络代理设置并立即应用：更新全局出网配置、已有播放器的 mpv 代理。
///
/// 未传的字段沿用已保存值，便于设置页只切换某一个开关时不必回传整份设置。
#[tauri::command]
pub async fn network_set_prefs(
    app: AppHandle,
    mode: NetworkMode,
    custom_proxy: Option<String>,
    github_proxy: Option<bool>,
    github_mirror: Option<String>,
    store: State<'_, NetworkPrefsStore>,
) -> Result<NetworkPrefsView, String> {
    let saved = {
        let current = store.load();
        store.save(&NetworkPrefs {
            mode,
            custom_proxy: custom_proxy.unwrap_or(current.custom_proxy),
            github_proxy: github_proxy.unwrap_or(current.github_proxy),
            github_mirror: github_mirror.unwrap_or(current.github_mirror),
        })?
    };
    let suffix = match saved.mode {
        NetworkMode::Custom => format!("（{}）", saved.custom_proxy),
        _ => String::new(),
    };
    let label = mode_label(saved.mode);
    let github = format!(
        "{}（{}）",
        if saved.github_proxy { "开启" } else { "关闭" },
        net::github_mirror_prefix(&saved.github_mirror)
    );
    let app_task = app.clone();
    let saved_task = saved.clone();
    tauri::async_runtime::spawn_blocking(move || {
        // 系统代理可能在应用运行期间被修改：保存前重新探测一次。
        let _ = net::refresh_system_proxy();
        apply_to_core(&saved_task);
        // JVM 宿主是常驻进程池：代理属性在启动时固化，切换设置后关闭旧池，下次请求按新设置重建。
        vbox_core::spider::catvod::jvm::shutdown_all();
        // 同步已有播放器的 mpv 代理：会同步调用 libmpv，必须在后台线程。
        crate::player::apply_network_proxy_to_players(&app_task);
    })
    .await
    .map_err(|err| format!("应用网络代理设置任务失败: {err}"))?;
    crate::logs::push(
        "info",
        format!("网络代理已更新：{}{suffix}；GitHub 国内代理={github}", label),
    );
    Ok(view_of(&saved))
}

/// 并发测试内置 GitHub 国内代理线路的可用性、延迟与下载速度。
#[tauri::command]
pub async fn github_proxy_test() -> Vec<GithubProxyTestResult> {
    tauri::async_runtime::spawn_blocking(net::test_github_mirrors)
        .await
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static TEMP_SEQ: AtomicUsize = AtomicUsize::new(0);

    fn temp_dir(tag: &str) -> PathBuf {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir()
            .join(format!(
                "vbox-network-prefs-test-{}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis())
                    .unwrap_or(0),
                seq
            ))
            .join(tag);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn defaults_to_direct_and_github_proxy_on_when_missing() {
        let dir = temp_dir("missing");
        let store = NetworkPrefsStore::new(&dir);
        let prefs = store.load();
        assert_eq!(prefs, NetworkPrefs::default());
        assert_eq!(prefs.mode, NetworkMode::Direct);
        assert!(prefs.github_proxy);
        assert_eq!(prefs.github_mirror, DEFAULT_GITHUB_MIRROR_ID);
        assert!(!store.path().exists());
    }

    #[test]
    fn saves_and_reloads_custom_proxy_with_independent_github_proxy() {
        let dir = temp_dir("roundtrip");
        let store = NetworkPrefsStore::new(&dir);
        let saved = store
            .save(&NetworkPrefs {
                mode: NetworkMode::Custom,
                custom_proxy: " 127.0.0.1:7890/ ".to_string(),
                github_proxy: true,
                github_mirror: "fastgit".to_string(),
            })
            .unwrap();
        assert_eq!(saved.custom_proxy, "http://127.0.0.1:7890");
        assert!(saved.github_proxy);
        assert_eq!(saved.github_mirror, "fastgit");
        assert_eq!(store.load(), saved);
        let text = std::fs::read_to_string(store.path()).unwrap();
        assert!(text.contains("\"mode\": \"custom\""));
        assert!(text.contains("\"customProxy\": \"http://127.0.0.1:7890\""));
        assert!(text.contains("\"githubProxy\": true"));
        assert!(text.contains("\"githubMirror\": \"fastgit\""));
        assert!(!store.path().with_extension("json.tmp").exists());
    }

    #[test]
    fn rejects_invalid_custom_proxy_in_custom_mode() {
        let dir = temp_dir("invalid");
        let store = NetworkPrefsStore::new(&dir);
        for raw in ["", "   ", "socks5://127.0.0.1:1080", "not a url"] {
            let err = store
                .save(&NetworkPrefs {
                    mode: NetworkMode::Custom,
                    custom_proxy: raw.to_string(),
                    github_proxy: false,
                    github_mirror: DEFAULT_GITHUB_MIRROR_ID.to_string(),
                })
                .expect_err("invalid custom proxy must be rejected");
            assert!(err.contains("自定义代理地址无效"), "{err}");
        }
        assert!(!store.path().exists());
    }

    #[test]
    fn direct_mode_keeps_draft_and_unknown_mirror_falls_back() {
        let dir = temp_dir("draft");
        let store = NetworkPrefsStore::new(&dir);
        let saved = store
            .save(&NetworkPrefs {
                mode: NetworkMode::Direct,
                custom_proxy: "not a url".to_string(),
                github_proxy: false,
                github_mirror: "no-such-mirror".to_string(),
            })
            .unwrap();
        assert_eq!(saved.mode, NetworkMode::Direct);
        assert!(!saved.github_proxy);
        assert_eq!(saved.github_mirror, DEFAULT_GITHUB_MIRROR_ID);
        assert_eq!(store.load(), saved);
        let text = std::fs::read_to_string(store.path()).unwrap();
        assert!(text.contains("\"mode\": \"direct\""), "{text}");
    }

    #[test]
    fn legacy_github_mode_migrates_to_system_plus_switch() {
        let dir = temp_dir("legacy");
        let store = NetworkPrefsStore::new(&dir);
        std::fs::write(
            store.path(),
            r#"{"mode":"github","customProxy":"http://127.0.0.1:7890"}"#,
        )
        .unwrap();
        let loaded = store.load();
        assert_eq!(loaded.mode, NetworkMode::System);
        assert!(loaded.github_proxy);
        assert_eq!(loaded.custom_proxy, "http://127.0.0.1:7890");
    }

    #[test]
    fn corrupt_file_falls_back_to_default() {
        let dir = temp_dir("corrupt");
        let store = NetworkPrefsStore::new(&dir);
        std::fs::write(store.path(), "{ not json").unwrap();
        assert_eq!(store.load(), NetworkPrefs::default());
        std::fs::write(store.path(), r#"{"mode":"bogus"}"#).unwrap();
        assert_eq!(store.load(), NetworkPrefs::default());
    }
}
