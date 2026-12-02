//! 应用更新：检测 → 后台下载 → 本地缓存 → 跨启动提示安装。
//!
//! 与直接使用前端 `@tauri-apps/plugin-updater` 的 `downloadAndInstall` 不同：
//! - 下载完成后把**已验签**的安装包落到 `<app_local_data_dir>/updates/`，记录版本/说明；
//! - 下次启动时即使不重新下载，也能提示并安装；
//! - 只有服务端出现更高版本（或同版本重新签名）时，旧缓存才会被替换；
//! - 安装前会重新 check 并用当前 latest.json 的签名再校验一次，避免缓存被篡改。

use std::fs;
#[cfg(windows)]
use std::path::Path;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::UpdaterExt;

/// 同一时间只允许一个下载任务（启动自动下载 + 设置页手动检查可能并发）。
static DOWNLOADING: AtomicBool = AtomicBool::new(false);

struct DownloadGuard;

impl Drop for DownloadGuard {
    fn drop(&mut self) {
        DOWNLOADING.store(false, Ordering::SeqCst);
    }
}

/// 已下载到本地的更新包（持久化在 updates/pending.json）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CachedUpdate {
    pub version: String,
    pub notes: String,
    pub date: String,
    /// updates/ 下的文件名
    pub file: String,
    pub size: u64,
    pub downloaded_at: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateBrief {
    pub version: String,
    pub notes: String,
    pub date: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStatus {
    pub current_version: String,
    pub available: Option<UpdateBrief>,
    pub cached: Option<CachedUpdate>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateProgress {
    version: String,
    downloaded: usize,
    total: Option<u64>,
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn is_newer(candidate: &str, current: &str) -> bool {
    match (
        semver::Version::parse(candidate),
        semver::Version::parse(current),
    ) {
        (Ok(a), Ok(b)) => a > b,
        _ => candidate != current,
    }
}

fn updates_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_local_data_dir()
        .map_err(|e| format!("定位应用本地数据目录失败：{e}"))?
        .join("updates");
    fs::create_dir_all(&dir).map_err(|e| format!("创建更新缓存目录失败：{e}"))?;
    Ok(dir)
}

fn sanitize_version(version: &str) -> String {
    version
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn read_cached(app: &AppHandle) -> Option<CachedUpdate> {
    let dir = updates_dir(app).ok()?;
    let raw = fs::read(dir.join("pending.json")).ok()?;
    let meta: CachedUpdate = serde_json::from_slice(&raw).ok()?;
    if dir.join(&meta.file).is_file() {
        Some(meta)
    } else {
        None
    }
}

fn clear_cache(app: &AppHandle) {
    if let Ok(dir) = updates_dir(app) {
        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file() {
                    let _ = fs::remove_file(path);
                }
            }
        }
    }
}

fn package_ext(url: &str) -> &'static str {
    let path = url.to_ascii_lowercase();
    if path.ends_with(".tar.gz") {
        "tar.gz"
    } else if path.ends_with(".exe") {
        "exe"
    } else if path.ends_with(".msi") {
        "msi"
    } else {
        "pkg"
    }
}

fn write_cache(
    app: &AppHandle,
    version: &str,
    notes: &str,
    date: &str,
    bytes: &[u8],
    ext: &str,
) -> Result<CachedUpdate, String> {
    let dir = updates_dir(app)?;
    let file = format!("VBox-{}.{}", sanitize_version(version), ext);
    let path = dir.join(&file);
    let tmp = dir.join(format!("{file}.part"));
    fs::write(&tmp, bytes).map_err(|e| format!("写入更新缓存失败：{e}"))?;
    if path.exists() {
        let _ = fs::remove_file(&path);
    }
    fs::rename(&tmp, &path).map_err(|e| format!("保存更新包失败：{e}"))?;

    let meta = CachedUpdate {
        version: version.to_string(),
        notes: notes.to_string(),
        date: date.to_string(),
        file,
        size: bytes.len() as u64,
        downloaded_at: now_secs(),
    };
    let json =
        serde_json::to_vec_pretty(&meta).map_err(|e| format!("序列化更新元数据失败：{e}"))?;
    let meta_path = dir.join("pending.json");
    let meta_tmp = dir.join("pending.json.part");
    fs::write(&meta_tmp, json).map_err(|e| format!("写入更新元数据失败：{e}"))?;
    if meta_path.exists() {
        let _ = fs::remove_file(&meta_path);
    }
    fs::rename(&meta_tmp, &meta_path).map_err(|e| format!("保存更新元数据失败：{e}"))?;

    // 只保留当前更新包和 pending.json，清掉旧版本残留。
    if let Ok(entries) = fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p != path && p != meta_path {
                let _ = fs::remove_file(p);
            }
        }
    }
    Ok(meta)
}

/// 读取本地已下载（且仍比当前版本新）的更新，不发网络请求。
#[tauri::command]
pub fn update_cached(app: AppHandle) -> Option<CachedUpdate> {
    let current = app.package_info().version.to_string();
    let meta = read_cached(&app)?;
    if is_newer(&meta.version, &current) {
        Some(meta)
    } else {
        clear_cache(&app);
        None
    }
}

/// 检查更新，并把本地缓存与线上版本对齐：
/// - 缓存版本已安装/过期 → 清理；
/// - 线上版本与缓存版本不同 → 清理（由前端重新下载）；
/// - 线上已无更新 → 清理。
#[tauri::command]
pub async fn update_check(app: AppHandle) -> Result<UpdateStatus, String> {
    let current = app.package_info().version.to_string();
    let updater = app
        .updater()
        .map_err(|e| format!("初始化更新器失败：{e}"))?;
    let update = updater
        .check()
        .await
        .map_err(|e| format!("检查更新失败：{e}"))?;

    let mut cached = read_cached(&app);
    if let Some(meta) = &cached {
        if !is_newer(&meta.version, &current) {
            clear_cache(&app);
            cached = None;
        }
    }
    match (&cached, &update) {
        (Some(meta), Some(update)) if meta.version != update.version => {
            clear_cache(&app);
            cached = None;
        }
        (_, None) => {
            // 线上已没有更新（例如版本回滚）：本地缓存也不再使用
            clear_cache(&app);
            cached = None;
        }
        _ => {}
    }

    let available = update.as_ref().map(|u| UpdateBrief {
        version: u.version.clone(),
        notes: u.body.clone().unwrap_or_default(),
        date: u.date.as_ref().map(|d| d.to_string()).unwrap_or_default(),
    });
    Ok(UpdateStatus {
        current_version: current,
        available,
        cached,
    })
}

/// 下载当前可用更新到本地缓存；已缓存且签名校验通过时直接复用，不重复下载。
#[tauri::command]
pub async fn update_download(app: AppHandle) -> Result<CachedUpdate, String> {
    if DOWNLOADING.swap(true, Ordering::SeqCst) {
        return Err("正在下载更新，请稍候".into());
    }
    let _guard = DownloadGuard;

    let current = app.package_info().version.to_string();
    let updater = app
        .updater()
        .map_err(|e| format!("初始化更新器失败：{e}"))?;
    let update = updater
        .check()
        .await
        .map_err(|e| format!("检查更新失败：{e}"))?
        .ok_or_else(|| "当前已是最新版本".to_string())?;
    if !is_newer(&update.version, &current) {
        return Err("当前已是最新版本".into());
    }

    // 已有同版本缓存：用本次 latest.json 的签名再验一次，通过就直接复用。
    if let Some(meta) = read_cached(&app) {
        if meta.version == update.version {
            if let Ok(bytes) = fs::read(updates_dir(&app)?.join(&meta.file)) {
                if update.verify(&bytes).is_ok() {
                    return Ok(meta);
                }
            }
            clear_cache(&app);
        }
    }

    let version = update.version.clone();
    let emitter = app.clone();
    let mut downloaded = 0usize;
    let mut total: Option<u64> = None;
    let bytes = update
        .download(
            move |chunk, content_length| {
                downloaded += chunk;
                if content_length.is_some() {
                    total = content_length;
                }
                let _ = emitter.emit(
                    "update-progress",
                    UpdateProgress {
                        version: version.clone(),
                        downloaded,
                        total,
                    },
                );
            },
            || {},
        )
        .await
        .map_err(|e| format!("下载更新失败：{e}"))?;

    let notes = update.body.clone().unwrap_or_default();
    let date = update
        .date
        .as_ref()
        .map(|d| d.to_string())
        .unwrap_or_default();
    let ext = package_ext(update.download_url.path());
    let meta = write_cache(&app, &update.version, &notes, &date, &bytes, ext)?;
    let _ = app.emit("update-ready", &meta);
    Ok(meta)
}

/// 安装本地缓存的更新。
///
/// 在线时用最新的 latest.json 签名再校验；离线时（仅 Windows）直接运行下载时已验签的安装包。
#[tauri::command]
pub async fn update_install(app: AppHandle) -> Result<(), String> {
    let meta = read_cached(&app).ok_or_else(|| "没有已下载的更新".to_string())?;
    let bytes = fs::read(updates_dir(&app)?.join(&meta.file))
        .map_err(|e| format!("读取更新包失败：{e}"))?;

    let updater = app
        .updater()
        .map_err(|e| format!("初始化更新器失败：{e}"))?;
    match updater.check().await {
        Ok(Some(update)) => {
            if update.version != meta.version {
                clear_cache(&app);
                return Err("下载的更新版本已过期，请重新下载".into());
            }
            if let Err(err) = update.verify(&bytes) {
                // 同版本重新签名 / 缓存损坏：删掉缓存，让前端重新下载
                clear_cache(&app);
                return Err(format!("更新包校验失败，请重新下载：{err}"));
            }
            update
                .install(&bytes)
                .map_err(|e| format!("安装更新失败：{e}"))?;
            // Windows 的 install 会在启动安装器后退出进程；macOS 需要重启应用。
            #[cfg(not(windows))]
            app.restart();
        }
        Ok(None) => {
            clear_cache(&app);
            return Err("当前已是最新版本".into());
        }
        Err(err) => {
            #[cfg(windows)]
            {
                // 缓存包在下载时已经通过签名校验；离线时允许直接运行，
                // 避免「已经下载好、下次启动却因为断网无法安装」。
                eprintln!("[update] 联网校验失败，直接运行已缓存的安装包：{err}");
                launch_cached_installer(&updates_dir(&app)?.join(&meta.file))?;
                std::process::exit(0);
            }
            #[cfg(not(windows))]
            return Err(format!("安装前需要联网校验更新签名：{err}"));
        }
    }
    Ok(())
}

#[cfg(windows)]
fn launch_cached_installer(path: &Path) -> Result<(), String> {
    // 安装器是 GUI 程序，保留它的进度窗口（不要加 CREATE_NO_WINDOW）。
    std::process::Command::new(path)
        .args(["/P", "/UPDATE", "/R"])
        .spawn()
        .map_err(|e| format!("启动安装程序失败：{e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_comparison() {
        assert!(is_newer("0.1.4", "0.1.3"));
        assert!(is_newer("1.0.0", "0.9.9"));
        assert!(!is_newer("0.1.3", "0.1.3"));
        assert!(!is_newer("0.1.2", "0.1.3"));
    }

    #[test]
    fn package_extension_from_url() {
        assert_eq!(package_ext("/VBox_0.1.4_x64-setup.exe"), "exe");
        assert_eq!(package_ext("/VBox.app.tar.gz"), "tar.gz");
        assert_eq!(package_ext("/VBox_0.1.4_x64.msi"), "msi");
        assert_eq!(package_ext("/download"), "pkg");
    }

    #[test]
    fn version_is_sanitized_for_file_name() {
        assert_eq!(sanitize_version("0.1.4"), "0.1.4");
        assert_eq!(sanitize_version("0.1.4-beta+1"), "0.1.4-beta_1");
        assert_eq!(sanitize_version("../evil"), ".._evil");
    }
}
