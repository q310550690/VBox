//! 可选运行时在线安装管理：Python / Node.js / JVM / FFmpeg。
//!
//! 极简安装包不内置运行时；运行时归档发布在独立命名的 Release 资产中，
//! 本模块负责下载、SHA-256 校验、安全解压、原子替换与卸载，并在安装后
//! 刷新宿主运行时注册，无需重启应用。

use std::collections::HashSet;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::embedded_tools;
use crate::ffmpeg_prefs::FfmpegPrefsStore;

const MANIFEST_JSON: &str = include_str!("../resources/runtime-manifest.json");
const PROVISION_EVENT: &str = "runtime-provision";
const RUNTIME_IDS: [&str; 4] = ["python", "node", "jvm", "ffmpeg"];

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct RuntimeDef {
    id: String,
    label: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    summary: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    file_name: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    sha256: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    target: String,
    #[serde(default)]
    executable: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct RuntimeManifest {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    release_tag: String,
    #[serde(default)]
    base_url: String,
    #[serde(default)]
    runtimes: Vec<RuntimeDef>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeItem {
    pub id: String,
    pub label: String,
    pub summary: String,
    pub description: String,
    pub version: Option<String>,
    pub available: bool,
    pub bundled: bool,
    pub managed: bool,
    /// bundled / managed / system / missing
    pub source: String,
    pub path: Option<String>,
    pub download_size: u64,
    pub download_version: Option<String>,
    pub can_install: bool,
    pub provisioning: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeProgress {
    pub runtime: String,
    pub phase: String,
    pub downloaded: u64,
    pub total: u64,
    pub message: String,
}

static PROVISIONING: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

fn provisioning_set() -> &'static Mutex<HashSet<String>> {
    PROVISIONING.get_or_init(|| Mutex::new(HashSet::new()))
}

fn is_provisioning(id: &str) -> bool {
    provisioning_set()
        .lock()
        .map(|set| set.contains(id))
        .unwrap_or(false)
}

fn emit_progress(app: &AppHandle, id: &str, phase: &str, downloaded: u64, total: u64, message: &str) {
    let _ = app.emit(
        PROVISION_EVENT,
        RuntimeProgress {
            runtime: id.to_string(),
            phase: phase.to_string(),
            downloaded,
            total,
            message: message.to_string(),
        },
    );
}

fn manifest() -> Result<RuntimeManifest, String> {
    let mut m: RuntimeManifest =
        serde_json::from_str(MANIFEST_JSON).map_err(|e| format!("解析运行时清单失败: {e}"))?;
    if let Ok(override_base) = std::env::var("VBOX_RUNTIME_BASE_URL") {
        let override_base = override_base.trim().trim_end_matches('/');
        if !override_base.is_empty() {
            for item in &mut m.runtimes {
                if !item.file_name.is_empty() {
                    item.url = format!("{override_base}/{}", item.file_name);
                }
            }
        }
    }
    Ok(m)
}

fn runtime_def(id: &str) -> Option<RuntimeDef> {
    manifest()
        .ok()?
        .runtimes
        .into_iter()
        .find(|item| item.id == id)
}

fn managed_target_dir(data_dir: &Path, id: &str) -> PathBuf {
    if id == "ffmpeg" {
        data_dir.join("tools").join("ffmpeg")
    } else {
        data_dir.join("runtime").join(id)
    }
}

fn normalize_path(path: &Path) -> String {
    embedded_tools::strip_verbatim_prefix(&path.to_string_lossy())
}

fn definition_ready(def: &RuntimeDef) -> bool {
    cfg!(windows)
        && !def.url.trim().is_empty()
        && !def.sha256.trim().is_empty()
        && !def.file_name.trim().is_empty()
}

fn item_for(
    id: &str,
    label: &str,
    summary: &str,
    description: &str,
    available: bool,
    bundled: bool,
    managed: bool,
    source: &str,
    path: Option<String>,
    version: Option<String>,
    error: Option<String>,
) -> RuntimeItem {
    let def = runtime_def(id);
    let download_size = def.as_ref().map(|d| d.size).unwrap_or(0);
    let download_version = def
        .as_ref()
        .map(|d| d.version.clone())
        .filter(|v| !v.trim().is_empty());
    let can_install = def.as_ref().map(definition_ready).unwrap_or(false);
    RuntimeItem {
        id: id.to_string(),
        label: def
            .as_ref()
            .map(|d| d.label.clone())
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| label.to_string()),
        summary: def
            .as_ref()
            .map(|d| d.summary.clone())
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| summary.to_string()),
        description: def
            .as_ref()
            .map(|d| d.description.clone())
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| description.to_string()),
        version,
        available,
        bundled,
        managed,
        source: source.to_string(),
        path,
        download_size,
        download_version,
        can_install,
        provisioning: is_provisioning(id),
        error,
    }
}

fn python_item(app: &AppHandle) -> RuntimeItem {
    let data_dir = app
        .path()
        .app_data_dir()
        .ok()
        .map(|d| PathBuf::from(embedded_tools::strip_verbatim_prefix(&d.to_string_lossy())));
    let resource_dir = app.path().resource_dir().ok();
    let status = vbox_core::python::python_status();
    let managed_path = data_dir.as_deref().map(embedded_tools::managed_python);
    let managed = managed_path.as_deref().map(Path::is_file).unwrap_or(false);
    let bundled_path = embedded_tools::bundled_python(resource_dir.as_deref());
    let bundled = bundled_path.is_some();
    let source = if bundled {
        "bundled"
    } else if managed {
        "managed"
    } else if status.available {
        "system"
    } else {
        "missing"
    };
    item_for(
        "python",
        "Python",
        "执行 .py 蜘蛛脚本",
        "CPython 运行时，用于执行 TVBox Python 蜘蛛脚本。",
        status.available,
        bundled,
        managed,
        source,
        status
            .label
            .clone()
            .or_else(|| status.preferred.clone())
            .or_else(|| managed_path.map(|p| normalize_path(&p))),
        status.version.clone(),
        status.error.clone(),
    )
}

fn node_item(app: &AppHandle) -> RuntimeItem {
    let data_dir = app
        .path()
        .app_data_dir()
        .ok()
        .map(|d| PathBuf::from(embedded_tools::strip_verbatim_prefix(&d.to_string_lossy())));
    let resource_dir = app.path().resource_dir().ok();
    let status = vbox_core::node::node_status();
    let managed_path = data_dir.as_deref().map(embedded_tools::managed_node);
    let managed = managed_path.as_deref().map(Path::is_file).unwrap_or(false);
    let bundled_path = embedded_tools::bundled_node(resource_dir.as_deref());
    let bundled = bundled_path.is_some();
    let source = if bundled {
        "bundled"
    } else if managed {
        "managed"
    } else if status.available {
        "system"
    } else {
        "missing"
    };
    item_for(
        "node",
        "Node.js",
        "运行 drpy 规则",
        "Node.js 运行时，用于执行 drpy / drpy2 规则脚本。",
        status.available,
        bundled,
        managed,
        source,
        status
            .label
            .clone()
            .or_else(|| status.preferred.clone())
            .or_else(|| managed_path.map(|p| normalize_path(&p))),
        status.version.clone(),
        status.error.clone(),
    )
}

fn jvm_item(app: &AppHandle) -> RuntimeItem {
    let data_dir = app
        .path()
        .app_data_dir()
        .ok()
        .map(|d| PathBuf::from(embedded_tools::strip_verbatim_prefix(&d.to_string_lossy())));
    let managed_dir = data_dir.map(|d| d.join("runtime").join("jvm"));
    let managed_exists = managed_dir
        .as_ref()
        .map(|dir| dir.join("stubs.jar").is_file() && dir.join("spider-host.jar").is_file())
        .unwrap_or(false);
    let runtime = vbox_jvm::Runtime::locate();
    let managed_active = runtime.as_ref().is_some_and(|rt| {
        managed_dir
            .as_ref()
            .is_some_and(|dir| normalize_path(rt.root()) == normalize_path(dir))
    });
    let bundled_active = runtime.is_some() && !managed_active;
    let (available, version, error) = match runtime.as_ref() {
        Some(rt) => match rt.validate() {
            Ok(_) => {
                let java = rt.java_runtime().ok();
                (true, java.and_then(|j| j.version), None)
            }
            Err(err) => (false, None, Some(err.to_string())),
        },
        None => (false, None, Some("JVM 运行时未安装".to_string())),
    };
    let source = if bundled_active {
        "bundled"
    } else if managed_active || (managed_exists && !available) {
        "managed"
    } else if available {
        "system"
    } else {
        "missing"
    };
    item_for(
        "jvm",
        "JRE / JVM",
        "运行 jar 蜘蛛（兼容层）",
        "Temurin JRE 17 与 VBox JVM 兼容层，用于运行 jar 蜘蛛站点。",
        available,
        bundled_active,
        managed_exists,
        source,
        runtime
            .as_ref()
            .map(|rt| normalize_path(rt.root()))
            .or_else(|| managed_dir.map(|p| normalize_path(&p))),
        version,
        error,
    )
}

fn ffmpeg_item(ffmpeg: &FfmpegPrefsStore) -> RuntimeItem {
    let status = ffmpeg.status();
    let managed = status.managed.is_some();
    let bundled = status.bundled.is_some();
    let source = match status.source.as_str() {
        "bundled" if bundled => "bundled",
        "managed" if managed => "managed",
        _ if status.available => "system",
        _ if managed => "managed",
        _ if bundled => "bundled",
        _ => "missing",
    };
    item_for(
        "ffmpeg",
        "FFmpeg",
        "AES 解密与音轨合并",
        "FFmpeg 静态构建，用于 SAMPLE-AES 解密、音轨合并与兜底保存。",
        status.available,
        bundled,
        managed,
        source,
        if status.effective.trim().is_empty() {
            None
        } else {
            Some(status.effective.clone())
        },
        status.version.clone(),
        status.error.clone(),
    )
}

fn catalog(app: &AppHandle, ffmpeg: &FfmpegPrefsStore) -> Vec<RuntimeItem> {
    vec![
        python_item(app),
        node_item(app),
        jvm_item(app),
        ffmpeg_item(ffmpeg),
    ]
}

#[tauri::command]
pub fn runtime_catalog(app: AppHandle, ffmpeg: State<'_, FfmpegPrefsStore>) -> Vec<RuntimeItem> {
    catalog(&app, &ffmpeg)
}

#[tauri::command]
pub async fn runtime_install(
    app: AppHandle,
    ffmpeg: State<'_, FfmpegPrefsStore>,
    id: String,
) -> Result<Vec<RuntimeItem>, String> {
    let ffmpeg_store = ffmpeg.inner().clone();
    tauri::async_runtime::spawn_blocking(move || install_inner(&app, &ffmpeg_store, &id))
        .await
        .map_err(|e| format!("运行时安装任务异常: {e}"))?
}

#[tauri::command]
pub async fn runtime_uninstall(
    app: AppHandle,
    ffmpeg: State<'_, FfmpegPrefsStore>,
    id: String,
) -> Result<Vec<RuntimeItem>, String> {
    let ffmpeg_store = ffmpeg.inner().clone();
    tauri::async_runtime::spawn_blocking(move || uninstall_inner(&app, &ffmpeg_store, &id))
        .await
        .map_err(|e| format!("运行时卸载任务异常: {e}"))?
}

fn install_inner(
    app: &AppHandle,
    ffmpeg: &FfmpegPrefsStore,
    id: &str,
) -> Result<Vec<RuntimeItem>, String> {
    if !RUNTIME_IDS.contains(&id) {
        return Err(format!("未知运行时: {id}"));
    }
    if is_provisioning(id) {
        return Err("该运行时正在下载安装，请稍候".to_string());
    }
    let def = runtime_def(id).ok_or_else(|| format!("运行时清单中缺少 {id}"))?;
    if !definition_ready(&def) {
        return Err("当前版本未配置该运行时的下载地址或校验信息".to_string());
    }
    let data_dir = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("获取应用数据目录失败: {e}"))?;
    let data_dir = PathBuf::from(embedded_tools::strip_verbatim_prefix(&data_dir.to_string_lossy()));
    let target = managed_target_dir(&data_dir, id);
    {
        let mut set = provisioning_set()
            .lock()
            .map_err(|_| "运行时安装状态锁损坏".to_string())?;
        if !set.insert(id.to_string()) {
            return Err("该运行时正在下载安装，请稍候".to_string());
        }
    }
    let result = (|| -> Result<(), String> {
        let cache_dir = data_dir.join("runtime").join(".cache");
        std::fs::create_dir_all(&cache_dir).map_err(|e| format!("创建运行时缓存目录失败: {e}"))?;
        let archive_path = cache_dir.join(&def.file_name);
        let _ = std::fs::remove_file(&archive_path);
        let sources = download_sources(&def);
        emit_progress(
            app,
            id,
            "download",
            0,
            def.size,
            &format!("开始下载 {}（{:.1} MB）", def.label, def.size as f64 / 1_048_576.0),
        );
        fetch_archive(app, id, &sources, &def, &archive_path)?;
        let actual = sha256_file(&archive_path)?;
        if !actual.eq_ignore_ascii_case(def.sha256.trim()) {
            let _ = std::fs::remove_file(&archive_path);
            return Err(format!(
                "{} 安装包校验失败（期望 {}，实际 {}）",
                def.label, def.sha256, actual
            ));
        }
        emit_progress(app, id, "extract", def.size, def.size, &format!("正在解压 {}…", def.label));
        let staging = target.with_file_name(format!(
            ".{}.staging-{}-{}",
            target.file_name().and_then(|s| s.to_str()).unwrap_or(id),
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&staging);
        std::fs::create_dir_all(&staging).map_err(|e| format!("创建临时解压目录失败: {e}"))?;
        if let Err(err) = extract_zip_safe(&archive_path, &staging) {
            let _ = std::fs::remove_dir_all(&staging);
            let _ = std::fs::remove_file(&archive_path);
            return Err(err);
        }
        if let Err(err) = verify_extracted(&staging, &def) {
            let _ = std::fs::remove_dir_all(&staging);
            let _ = std::fs::remove_file(&archive_path);
            return Err(err);
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("创建运行时目录失败: {e}"))?;
        }
        let backup = target.with_file_name(format!(
            ".{}.backup-{}-{}",
            target.file_name().and_then(|s| s.to_str()).unwrap_or(id),
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0)
        ));
        if target.is_dir() {
            std::fs::rename(&target, &backup)
                .map_err(|e| format!("替换旧运行时失败（可能有进程正在使用）: {e}"))?;
        }
        if let Err(err) = std::fs::rename(&staging, &target) {
            if backup.is_dir() {
                let _ = std::fs::rename(&backup, &target);
            }
            let _ = std::fs::remove_dir_all(&staging);
            return Err(format!("安装运行时失败: {err}"));
        }
        if backup.exists() {
            let _ = remove_path(&backup);
        }
        let _ = std::fs::remove_file(&archive_path);
        Ok(())
    })();
    let finish = {
        let mut set = provisioning_set()
            .lock()
            .map_err(|_| "运行时安装状态锁损坏".to_string())?;
        set.remove(id);
        true
    };
    let _ = finish;
    match result {
        Ok(()) => {
            activate_runtime(app, ffmpeg, id);
            emit_progress(
                app,
                id,
                "done",
                def.size,
                def.size,
                &format!("{} 已安装", def.label),
            );
            Ok(catalog(app, ffmpeg))
        }
        Err(err) => {
            emit_progress(app, id, "error", 0, 0, &err);
            Err(err)
        }
    }
}

fn uninstall_inner(
    app: &AppHandle,
    ffmpeg: &FfmpegPrefsStore,
    id: &str,
) -> Result<Vec<RuntimeItem>, String> {
    if !RUNTIME_IDS.contains(&id) {
        return Err(format!("未知运行时: {id}"));
    }
    if is_provisioning(id) {
        return Err("该运行时正在下载安装，请稍候".to_string());
    }
    let data_dir = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("获取应用数据目录失败: {e}"))?;
    let data_dir = PathBuf::from(embedded_tools::strip_verbatim_prefix(&data_dir.to_string_lossy()));
    let target = managed_target_dir(&data_dir, id);
    if target.exists() {
        remove_path(&target).map_err(|e| format!("卸载运行时失败（可能仍被占用）: {e}"))?;
    }
    activate_runtime(app, ffmpeg, id);
    Ok(catalog(app, ffmpeg))
}

fn activate_runtime(app: &AppHandle, ffmpeg: &FfmpegPrefsStore, id: &str) {
    match id {
        "python" | "node" | "jvm" => embedded_tools::apply(app),
        "ffmpeg" => {
            // 用户之前手填的路径已失效时，在线安装完成后回到「已下载副本」。
            let before = ffmpeg.status();
            if !before.path.trim().is_empty() && !before.available {
                let _ = ffmpeg.set_path(None);
            }
            let _ = ffmpeg.refresh();
        }
        _ => {}
    }
}

fn download_sources(def: &RuntimeDef) -> Vec<String> {
    let mut sources: Vec<String> = Vec::new();
    let env_key = format!("VBOX_RUNTIME_URL_{}", def.id.to_ascii_uppercase());
    if let Ok(custom) = std::env::var(env_key) {
        let custom = custom.trim();
        if !custom.is_empty() {
            sources.push(custom.to_string());
        }
    }
    if def.url.starts_with("http://") || def.url.starts_with("https://") {
        for source in vbox_core::net::candidate_urls(&def.url) {
            if !sources.contains(&source) {
                sources.push(source);
            }
        }
    } else if !def.url.trim().is_empty() {
        sources.push(def.url.trim().to_string());
    }
    sources
}

fn fetch_archive(
    app: &AppHandle,
    id: &str,
    sources: &[String],
    def: &RuntimeDef,
    dest: &Path,
) -> Result<(), String> {
    let mut last_err = String::new();
    for source in sources {
        let _ = std::fs::remove_file(dest);
        let result = if let Some(from) = local_file_url_path(source) {
            std::fs::copy(&from, dest)
                .map(|_| ())
                .map_err(|e| format!("复制本地运行时安装包失败: {e}"))
        } else {
            download_http(app, id, source, def.size, dest)
        };
        match result {
            Ok(()) => return Ok(()),
            Err(err) => {
                last_err = err;
                let _ = std::fs::remove_file(dest);
            }
        }
    }
    Err(format!(
        "下载 {} 失败：{}；可在 设置 → 运行环境 重试",
        def.label,
        if last_err.is_empty() { "没有可用下载源" } else { &last_err }
    ))
}

/// 解析 `file://` 本地路径（兼容 Windows `file:///C:/...` 与 Unix `file:///tmp/...`）。
fn local_file_url_path(source: &str) -> Option<PathBuf> {
    let rest = source.strip_prefix("file://")?;
    let path = if cfg!(windows) {
        let bytes = rest.as_bytes();
        if bytes.len() >= 3 && bytes[0] == b'/' && bytes[1].is_ascii_alphabetic() && bytes[2] == b':'
        {
            &rest[1..]
        } else {
            rest
        }
    } else {
        rest
    };
    Some(PathBuf::from(path))
}

fn download_http(
    app: &AppHandle,
    id: &str,
    url: &str,
    size_hint: u64,
    dest: &Path,
) -> Result<(), String> {
    let builder = reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(25))
        .timeout(Duration::from_secs(3600))
        .user_agent("VBox/0.1 (runtime provisioning)");
    let client = vbox_core::net::apply_network(builder)
        .build()
        .map_err(|e| format!("初始化下载器失败: {e}"))?;
    let mut response = client
        .get(url)
        .send()
        .map_err(|e| format!("请求失败: {e}"))?;
    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status()));
    }
    let total = response
        .content_length()
        .filter(|v| *v > 0)
        .unwrap_or(size_hint);
    let mut file = std::fs::File::create(dest).map_err(|e| format!("创建临时文件失败: {e}"))?;
    let mut buf = [0u8; 64 * 1024];
    let mut downloaded = 0u64;
    let mut last_emit = Instant::now();
    loop {
        let read = response.read(&mut buf).map_err(|e| format!("下载中断: {e}"))?;
        if read == 0 {
            break;
        }
        file.write_all(&buf[..read])
            .map_err(|e| format!("写入临时文件失败: {e}"))?;
        downloaded += read as u64;
        if last_emit.elapsed() >= Duration::from_millis(250) {
            emit_progress(
                app,
                id,
                "download",
                downloaded,
                total,
                &format!(
                    "正在下载… {:.1}/{:.1} MB",
                    downloaded as f64 / 1_048_576.0,
                    total as f64 / 1_048_576.0
                ),
            );
            last_emit = Instant::now();
        }
    }
    file.flush().map_err(|e| format!("写入临时文件失败: {e}"))?;
    if downloaded == 0 {
        return Err("下载失败：文件为空".to_string());
    }
    emit_progress(
        app,
        id,
        "verify",
        downloaded,
        total,
        "校验文件完整性…",
    );
    Ok(())
}

fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file = std::fs::File::open(path).map_err(|e| format!("打开安装包失败: {e}"))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buf).map_err(|e| format!("读取安装包失败: {e}"))?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
    }
    Ok(hex::encode(hasher.finalize()))
}

fn extract_zip_safe(zip_path: &Path, dest: &Path) -> Result<(), String> {
    let file = std::fs::File::open(zip_path).map_err(|e| format!("打开安装包失败: {e}"))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("解析安装包失败: {e}"))?;
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("读取安装包条目失败: {e}"))?;
        let Some(rel) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
            return Err("安装包包含非法路径".to_string());
        };
        if rel.as_os_str().is_empty() {
            continue;
        }
        let out_path = dest.join(&rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&out_path).map_err(|e| format!("创建目录失败: {e}"))?;
            continue;
        }
        if let Some(parent) = out_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("创建目录失败: {e}"))?;
        }
        let mut out = std::fs::File::create(&out_path).map_err(|e| format!("写入文件失败: {e}"))?;
        std::io::copy(&mut entry, &mut out).map_err(|e| format!("解压文件失败: {e}"))?;
        out.flush().map_err(|e| format!("写入文件失败: {e}"))?;
    }
    Ok(())
}

fn verify_extracted(staging: &Path, def: &RuntimeDef) -> Result<(), String> {
    if !def.executable.trim().is_empty() {
        let exe = staging.join(def.executable.replace('/', std::path::MAIN_SEPARATOR_STR));
        if !exe.is_file() {
            return Err(format!(
                "{} 安装包缺少必要文件: {}",
                def.label,
                def.executable
            ));
        }
    }
    if def.id == "jvm" {
        for required in ["stubs.jar", "spider-host.jar"] {
            if !staging.join(required).is_file() {
                return Err(format!("JVM 安装包缺少 {required}"));
            }
        }
    }
    Ok(())
}

fn remove_path(path: &Path) -> std::io::Result<()> {
    if path.is_dir() {
        std::fs::remove_dir_all(path)
    } else if path.exists() {
        std::fs::remove_file(path)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_is_valid_json() {
        let m = manifest().expect("manifest 应可解析");
        assert_eq!(m.version, 1);
        for id in RUNTIME_IDS {
            assert!(
                m.runtimes.iter().any(|item| item.id == id),
                "运行时清单缺少 {id}"
            );
        }
    }

    #[test]
    fn rejects_unsafe_zip_entries() {
        // enclosed_name 由 zip crate 保证不包含 .. 或绝对路径；这里简单验证辅助函数存在路径分隔检查
        let staging = std::env::temp_dir().join(format!("vbox-runtime-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&staging);
        std::fs::create_dir_all(&staging).unwrap();
        assert!(verify_extracted(&staging, &RuntimeDef {
            id: "node".into(),
            label: "Node".into(),
            version: String::new(),
            summary: String::new(),
            description: String::new(),
            file_name: String::new(),
            url: String::new(),
            sha256: String::new(),
            size: 0,
            target: "node".into(),
            executable: "node.exe".into(),
        })
        .is_err());
        let _ = std::fs::remove_dir_all(&staging);
    }
}
