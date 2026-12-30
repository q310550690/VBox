//! 播放缓存（HLS 边下边播的分片缓存）保留策略、统计与清理。
//!
//! 背景：播放缓存目录曾是「进程内临时目录」——应用启动时清空、停止播放时删除。
//! 现在改为**跨重启保留**，并把清理交给用户可配置的策略：
//! - `max_bytes`：缓存总大小上限，0 = 不限制；
//! - `retention_days`：保留天数，0 = 不限制（按会话目录里最新文件时间判断）。
//!
//! 设置文件：`<app_data_dir>/playback-cache.json`；缺失/损坏时回退「都不限制」。
//! 每次启动代理、每次播放会话结束、以及设置变更时都会按策略清理一次。
//!
//! 缓存目录：`<下载目录>/cache/hls/`（与下载共用下载目录，见 `download::DownloadStore`）。
//! 这里只负责策略与清理，目录归属仍是 `hls_proxy`。

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use tauri::{Manager, State};

/// 设置文件名（位于 app_data_dir 下）
const FILE_NAME: &str = "playback-cache.json";
/// 保留天数上限（0 = 不限制；上限防误填导致溢出）
const MAX_RETENTION_DAYS: u32 = 3650;
/// 大小上限上限：100 GB（0 = 不限制）
const MAX_BYTES_LIMIT: u64 = 100 * 1024 * 1024 * 1024;

/// 播放缓存保留策略（持久化到 `<app_data_dir>/playback-cache.json`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackCachePrefs {
    /// 缓存总大小上限（字节）；0 = 不限制
    #[serde(default)]
    pub max_bytes: u64,
    /// 保留天数；0 = 不限制
    #[serde(default)]
    pub retention_days: u32,
}

impl Default for PlaybackCachePrefs {
    fn default() -> Self {
        Self {
            max_bytes: 0,
            retention_days: 0,
        }
    }
}

impl PlaybackCachePrefs {
    /// 归一化：两个上限都夹到安全范围；0 表示不限制（保留语义）。
    pub fn normalized(self) -> Self {
        Self {
            max_bytes: self.max_bytes.min(MAX_BYTES_LIMIT),
            retention_days: self.retention_days.min(MAX_RETENTION_DAYS),
        }
    }
}

/// 播放缓存当前占用与生效策略（返回给设置页）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackCacheStatus {
    /// 缓存根目录（展示用）
    pub dir: String,
    /// 当前占用字节数
    pub bytes: u64,
    /// 当前文件数
    pub files: u64,
    /// 生效的大小上限（0 = 不限制）
    pub max_bytes: u64,
    /// 生效的保留天数（0 = 不限制）
    pub retention_days: u32,
}

/// 一次清理的结果（用于日志）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PruneReport {
    pub removed_files: u64,
    pub removed_bytes: u64,
}

/// 播放缓存设置存储（Tauri managed state）。
pub struct PlaybackCacheStore {
    path: PathBuf,
    /// 串行化读改写，避免并发保存互相覆盖
    lock: Mutex<()>,
}

impl PlaybackCacheStore {
    /// 绑定到 `<dir>/playback-cache.json`。
    pub fn new(dir: &Path) -> Self {
        let _ = std::fs::create_dir_all(dir);
        Self {
            path: dir.join(FILE_NAME),
            lock: Mutex::new(()),
        }
    }

    /// 设置文件路径（仅测试/排障使用）。
    #[cfg(test)]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 读取设置：文件缺失/损坏时回退默认（都不限制），并归一化。
    pub fn load(&self) -> PlaybackCachePrefs {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        match read_prefs(&self.path) {
            Ok(prefs) => prefs.normalized(),
            Err(err) => {
                if self.path.exists() {
                    eprintln!(
                        "[vbox] 播放缓存设置读取失败({}): {err}，使用默认值（不限制）",
                        self.path.display()
                    );
                }
                PlaybackCachePrefs::default()
            }
        }
    }

    /// 归一化后原子写入，返回真正生效的设置。
    pub fn save(&self, prefs: &PlaybackCachePrefs) -> Result<PlaybackCachePrefs, String> {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let normalized = prefs.clone().normalized();
        let text = serde_json::to_string_pretty(&normalized)
            .map_err(|err| format!("序列化播放缓存设置失败: {err}"))?;
        write_atomic(&self.path, &text)?;
        Ok(normalized)
    }
}

/* ---------------- 目录统计 / 清理 ---------------- */

/// 统计缓存目录占用（递归；目录不存在时返回 0）。
pub fn cache_status(root: &Path, prefs: &PlaybackCachePrefs) -> PlaybackCacheStatus {
    let (files, bytes) = dir_stats(root);
    PlaybackCacheStatus {
        dir: root.to_string_lossy().to_string(),
        bytes,
        files,
        max_bytes: prefs.max_bytes,
        retention_days: prefs.retention_days,
    }
}

/// 按策略清理缓存：
/// 1. 保留天数 > 0：整目录判断——会话目录里最新文件时间早于 cutoff 就整目录删除
///    （避免只删一半分片留下无法复用的残缺缓存）；
/// 2. 大小上限 > 0：剩余文件按 mtime 从旧到新删到总量不超过上限；
/// 3. 顺手清掉空目录（异常退出/手动删除留下的空壳）。
///
/// 不保护任何目录，适合启动/无播放会话时调用。
#[allow(dead_code)] // 生产路径统一走 protected 版本；保留给测试与外部调用
pub fn prune_cache(root: &Path, prefs: &PlaybackCachePrefs) -> PruneReport {
    prune_cache_protected(root, prefs, &HashSet::new())
}

/// 与 [`prune_cache`] 相同，但跳过 `protected` 里的会话目录。
///
/// 播放中的分片目录不能按保留策略删：否则边下边播会突然需要重新拉流、拖动卡顿。
/// 这些目录等会话结束（不再受保护）后，会在下一次清理时按策略处理。
pub fn prune_cache_protected(
    root: &Path,
    prefs: &PlaybackCachePrefs,
    protected: &HashSet<PathBuf>,
) -> PruneReport {
    let mut report = PruneReport::default();
    if !root.is_dir() {
        return report;
    }
    let prefs = prefs.clone().normalized();
    let now = SystemTime::now();

    if prefs.retention_days > 0 {
        let cutoff = now
            .checked_sub(Duration::from_secs(
                prefs.retention_days as u64 * 24 * 60 * 60,
            ))
            .unwrap_or(SystemTime::UNIX_EPOCH);
        for dir in immediate_dirs(root) {
            if protected.contains(&dir) {
                continue;
            }
            let newest = newest_mtime(&dir);
            let expired = newest.map(|mtime| mtime < cutoff).unwrap_or(true);
            if expired {
                let (files, bytes) = dir_stats(&dir);
                if std::fs::remove_dir_all(&dir).is_ok() {
                    report.removed_files += files;
                    report.removed_bytes += bytes;
                }
            }
        }
    }

    if prefs.max_bytes > 0 {
        let mut entries = collect_files(root);
        let mut total: u64 = entries.iter().map(|(_, size, _)| *size).sum();
        if total > prefs.max_bytes {
            entries.sort_by_key(|(_, _, mtime)| *mtime);
            for (path, size, _) in entries {
                if total <= prefs.max_bytes {
                    break;
                }
                if protected.iter().any(|dir| path.starts_with(dir)) {
                    continue;
                }
                if std::fs::remove_file(&path).is_ok() {
                    total = total.saturating_sub(size);
                    report.removed_files += 1;
                    report.removed_bytes += size;
                }
            }
        }
    }

    remove_empty_dirs(root);
    report
}

/// 清空播放缓存（保留缓存根目录本身），返回清理后的状态。
#[allow(dead_code)] // 生产路径统一走 clear_cache_except；保留给测试与外部调用
pub fn clear_cache(root: &Path) -> Result<(), String> {
    clear_cache_except(root, &HashSet::new())
}

/// 清空播放缓存，但保留 `protected` 里的目录（正在播放的会话）。
pub fn clear_cache_except(root: &Path, protected: &HashSet<PathBuf>) -> Result<(), String> {
    if !root.is_dir() {
        std::fs::create_dir_all(root)
            .map_err(|err| format!("创建播放缓存目录失败({}): {err}", root.display()))?;
        return Ok(());
    }
    let entries = std::fs::read_dir(root)
        .map_err(|err| format!("读取播放缓存目录失败({}): {err}", root.display()))?;
    for entry in entries.flatten() {
        let path = entry.path();
        if protected.contains(&path) {
            continue;
        }
        let result = if path.is_dir() {
            std::fs::remove_dir_all(&path)
        } else {
            std::fs::remove_file(&path)
        };
        if let Err(err) = result {
            return Err(format!("清理播放缓存失败({}): {err}", path.display()));
        }
    }
    Ok(())
}

/// 读取并反序列化设置文件。
fn read_prefs(path: &Path) -> Result<PlaybackCachePrefs, String> {
    let text = std::fs::read_to_string(path).map_err(|err| format!("读取失败: {err}"))?;
    serde_json::from_str::<PlaybackCachePrefs>(&text).map_err(|err| format!("解析失败: {err}"))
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
            Err(format!("保存播放缓存设置失败({}): {first}", path.display()))
        }
    }
}

/* ---------------- 目录遍历辅助 ---------------- */

/// 直接子目录（不存在/读取失败返回空）。
fn immediate_dirs(root: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| entry.file_type().map(|t| t.is_dir()).unwrap_or(false))
        .map(|entry| entry.path())
        .collect()
}

/// 递归收集 `(路径, 大小, mtime)`；`mtime` 读取失败按最旧处理（更容易被清理）。
fn collect_files(root: &Path) -> Vec<(PathBuf, u64, SystemTime)> {
    let mut out = Vec::new();
    collect_files_inner(root, &mut out);
    out
}

fn collect_files_inner(dir: &Path, out: &mut Vec<(PathBuf, u64, SystemTime)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_dir() {
            collect_files_inner(&path, out);
        } else if meta.is_file() {
            let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            out.push((path, meta.len(), mtime));
        }
    }
}

/// 递归统计 `(文件数, 总字节)`。
fn dir_stats(root: &Path) -> (u64, u64) {
    let mut files = 0u64;
    let mut bytes = 0u64;
    for (_, size, _) in collect_files(root) {
        files += 1;
        bytes = bytes.saturating_add(size);
    }
    (files, bytes)
}

/// 目录内所有文件里最新的 mtime（目录为空/不可读时返回 None）。
fn newest_mtime(dir: &Path) -> Option<SystemTime> {
    collect_files(dir)
        .into_iter()
        .map(|(_, _, mtime)| mtime)
        .max()
}

/// 删除空目录（递归，保留 `root` 本身）。
fn remove_empty_dirs(root: &Path) {
    fn is_empty_dir(path: &Path) -> bool {
        std::fs::read_dir(path)
            .map(|mut entries| entries.next().is_none())
            .unwrap_or(false)
    }
    fn walk(dir: &Path) {
        for sub in immediate_dirs(dir) {
            walk(&sub);
            if is_empty_dir(&sub) {
                let _ = std::fs::remove_dir(&sub);
            }
        }
    }
    walk(root);
}

/* ---------------- Tauri 命令 ---------------- */

/// 读取播放缓存保留策略。
#[tauri::command]
pub fn playback_cache_prefs(
    store: tauri::State<'_, std::sync::Arc<PlaybackCacheStore>>,
) -> PlaybackCachePrefs {
    store.load()
}

/// 保存策略并立即按新策略清理一次，返回生效值。
#[tauri::command]
pub fn playback_cache_set_prefs(
    prefs: PlaybackCachePrefs,
    hls: tauri::State<'_, std::sync::Arc<crate::hls_proxy::HlsProxy>>,
    mp4: tauri::State<'_, std::sync::Arc<crate::mp4_cache::Mp4Cache>>,
    store: tauri::State<'_, std::sync::Arc<PlaybackCacheStore>>,
) -> Result<PlaybackCachePrefs, String> {
    let saved = store.save(&prefs)?;
    // 走代理的清理入口：正在播放的会话/直连缓存条目会被保护，不会因为改设置而删掉正在用的缓存。
    // prune_now 内部会记录清理日志，这里不重复打。
    let _ = hls.prune_now();
    let _ = mp4.prune_now();
    Ok(saved)
}

/// 合并统计 HLS 分片缓存与直连 MP4 缓存的占用与生效策略。
fn combined_cache_status(
    hls: &crate::hls_proxy::HlsProxy,
    mp4: &crate::mp4_cache::Mp4Cache,
    prefs: &PlaybackCachePrefs,
) -> PlaybackCacheStatus {
    let hls_root = hls.cache_root();
    let mp4_root = mp4.cache_root();
    let hls_status = cache_status(&hls_root, prefs);
    let mp4_status = cache_status(&mp4_root, prefs);
    let dir = hls_root
        .parent()
        .map(|parent| parent.to_string_lossy().to_string())
        .unwrap_or(hls_status.dir);
    PlaybackCacheStatus {
        dir,
        bytes: hls_status.bytes.saturating_add(mp4_status.bytes),
        files: hls_status.files.saturating_add(mp4_status.files),
        max_bytes: prefs.max_bytes,
        retention_days: prefs.retention_days,
    }
}

/// 当前缓存占用 + 生效策略。
#[tauri::command]
pub fn playback_cache_status(
    hls: tauri::State<'_, std::sync::Arc<crate::hls_proxy::HlsProxy>>,
    mp4: tauri::State<'_, std::sync::Arc<crate::mp4_cache::Mp4Cache>>,
    store: tauri::State<'_, std::sync::Arc<PlaybackCacheStore>>,
) -> PlaybackCacheStatus {
    let prefs = store.load();
    combined_cache_status(&hls, &mp4, &prefs)
}

/// 清空播放缓存（保留目录与正在播放的会话），返回清理后的状态。
#[tauri::command]
pub fn playback_cache_clear(
    hls: tauri::State<'_, std::sync::Arc<crate::hls_proxy::HlsProxy>>,
    mp4: tauri::State<'_, std::sync::Arc<crate::mp4_cache::Mp4Cache>>,
    store: tauri::State<'_, std::sync::Arc<PlaybackCacheStore>>,
) -> Result<PlaybackCacheStatus, String> {
    hls.clear_cache_preserving_active()?;
    mp4.clear_cache_preserving_active()?;
    let status = combined_cache_status(&hls, &mp4, &store.load());
    crate::logs::push(
        "info",
        format!(
            "播放缓存已清空：释放 {} MB",
            status.bytes as f64 / (1024.0 * 1024.0)
        ),
    );
    Ok(status)
}

/// 下载页「缓存」列表：按最近使用时间倒序。
#[tauri::command]
pub fn playback_cache_list(
    hls: State<'_, Arc<crate::hls_proxy::HlsProxy>>,
) -> Vec<crate::hls_proxy::CachedEpisode> {
    hls.list_cached()
}

/// 播放一个缓存条目：完整缓存返回本地离线 m3u8；否则回退原始 source。
#[tauri::command]
pub fn playback_cache_play(
    hls: State<'_, Arc<crate::hls_proxy::HlsProxy>>,
    id: String,
) -> Result<crate::hls_proxy::CachePlay, String> {
    hls.play_cached(&id)
}

/// 历史记录 / 详情页按集查缓存：命中后返回可直接打开的播放信息。
#[tauri::command]
pub fn playback_cache_lookup(
    hls: State<'_, Arc<crate::hls_proxy::HlsProxy>>,
    info: crate::download::SavedFileInfo,
) -> Option<crate::hls_proxy::CachePlay> {
    let entry = hls.lookup_cached(&info)?;
    hls.play_cached(&entry.id).ok()
}

/// 删除一个缓存条目（正在被 HLS 会话使用时拒绝）。
#[tauri::command]
pub fn playback_cache_remove(
    hls: State<'_, Arc<crate::hls_proxy::HlsProxy>>,
    id: String,
) -> Result<(), String> {
    hls.remove_cached(&id)
}

/// 从缓存导出成品：
/// - 完整缓存 → 后台离线导出，登记到下载页；
/// - 不完整但有 source → 走普通缓存优先下载任务（缺什么补什么）。
#[tauri::command]
pub fn playback_cache_download(
    app: tauri::AppHandle,
    hls: State<'_, Arc<crate::hls_proxy::HlsProxy>>,
    store: State<'_, crate::download::DownloadStore>,
    id: String,
) -> Result<crate::download::DownloadTask, String> {
    let (_dir, manifest, complete) = hls.cached_manifest(&id)?;
    let info = crate::hls_proxy::cache_saved_info(&manifest);
    if let Some(active) = store.find_active_task_for(&info) {
        return Ok(active);
    }
    if !complete {
        if manifest.source.trim().is_empty() {
            return Err("缓存不完整，且没有可用的原始播放地址".to_string());
        }
        let task = store.create_task(crate::download::DownloadStart {
            site_key: info.site_key.clone(),
            site_name: info.site_name.clone(),
            line: info.line.clone(),
            vod_id: info.vod_id.clone(),
            ep_index: Some(info.ep_index),
            name: info.name.clone(),
            ep_title: info.ep_title.clone(),
            cover: info.cover.clone(),
            url: manifest.source.clone(),
            headers: Some(manifest.headers.iter().cloned().collect()),
            priority: Some(0),
            decrypt_key: None,
            danmaku: None,
        })?;
        store.start_worker(app);
        return Ok(task);
    }

    // 已有成品时直接返回，避免同一集从缓存再导出一份（缓存页仍保留，可手动删除）。
    // 裸缓存没有站点/集信息，无法可靠匹配成品，交给导出流程生成新文件。
    if !info.site_key.trim().is_empty() {
        if let Some(existing) = store.find_completed_file_for(&info) {
            return Ok(existing);
        }
    }
    let export_task = store.begin_local_export(&info)?;
    let task_id = export_task.id.clone();
    let hls = Arc::clone(hls.inner());
    let store = store.inner().clone();
    let media_dir = store.media_dir();
    let dest_dir = crate::download::episode_dir_for_info(&media_dir, &info);
    let stem = crate::download::episode_stem_for_info(&media_dir, &info);
    let cache_id = id.clone();
    let app_for_cleanup = app.clone();
    std::thread::Builder::new()
        .name("vbox-cache-offline-export".into())
        .spawn(move || {
            let control = crate::hls_proxy::ExportControl::new();
            let _monitor = crate::player::ExportProgressMonitor::start(
                store.clone(),
                task_id.clone(),
                control.clone(),
            );
            match hls.export_cached(&cache_id, &dest_dir, &stem, Some(&control)) {
                Ok(path) => match store.complete_local_export(&task_id, &path) {
                    Ok(_) => {
                        crate::logs::push("info", format!("缓存离线导出完成: {}", path.display()));
                        // 导出成功后清理该集播放缓存，避免成品 + 缓存占两份磁盘；
                        // 若当前正用这份离线缓存播放（本地播放器 / 独立窗口），暂保留。
                        let in_use = app_for_cleanup
                            .try_state::<crate::player::PlayerHub>()
                            .map(|hub| {
                                let snap = hub.snapshot();
                                let active = matches!(
                                    snap.status.as_str(),
                                    "opening" | "playing" | "paused" | "buffering" | "ended"
                                );
                                active && snap.url.contains(&cache_id)
                            })
                            .unwrap_or(false);
                        if in_use {
                            crate::logs::push(
                                "info",
                                format!("缓存导出完成，缓存正在播放中，暂保留：{cache_id}"),
                            );
                        } else {
                            match hls.remove_cached(&cache_id) {
                                Ok(()) => crate::logs::push(
                                    "info",
                                    format!("缓存导出完成，已清理播放缓存：{cache_id}"),
                                ),
                                Err(err) => crate::logs::push(
                                    "info",
                                    format!("缓存导出完成，保留播放缓存：{err}"),
                                ),
                            }
                        }
                    }
                    Err(err) => {
                        crate::logs::push("warn", format!("缓存离线导出完成但登记失败: {err}"))
                    }
                },
                Err(err) => {
                    let _ = store.fail_local_export(&task_id, &err);
                    crate::logs::push("error", format!("缓存离线导出失败: {err}"));
                }
            }
        })
        .map_err(|err| format!("启动缓存导出线程失败: {err}"))?;
    Ok(export_task)
}

/* ---------------- 单元测试 ---------------- */

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static TEMP_SEQ: AtomicUsize = AtomicUsize::new(0);

    fn temp_dir(tag: &str) -> PathBuf {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir()
            .join(format!(
                "vbox-playback-cache-test-{}-{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(SystemTime::UNIX_EPOCH)
                    .map(|d| d.as_millis())
                    .unwrap_or(0),
                seq
            ))
            .join(tag);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_file(path: &Path, size: usize, mtime: SystemTime) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, vec![0u8; size]).unwrap();
        let file = std::fs::OpenOptions::new().write(true).open(path).unwrap();
        file.set_modified(mtime).unwrap();
    }

    fn now() -> SystemTime {
        SystemTime::now()
    }

    fn days_ago(days: u64) -> SystemTime {
        now() - Duration::from_secs(days * 24 * 60 * 60)
    }

    /// 默认值：两项都不限制；归一化夹到安全范围。
    #[test]
    fn prefs_default_and_normalize() {
        assert_eq!(
            PlaybackCachePrefs::default(),
            PlaybackCachePrefs {
                max_bytes: 0,
                retention_days: 0
            }
        );
        let normalized = PlaybackCachePrefs {
            max_bytes: u64::MAX,
            retention_days: u32::MAX,
        }
        .normalized();
        assert_eq!(normalized.max_bytes, MAX_BYTES_LIMIT);
        assert_eq!(normalized.retention_days, MAX_RETENTION_DAYS);
    }

    /// 保存后可读回，字段为 camelCase；损坏文件回退默认。
    #[test]
    fn prefs_save_and_reload() {
        let dir = temp_dir("roundtrip");
        let store = PlaybackCacheStore::new(&dir);
        let saved = store
            .save(&PlaybackCachePrefs {
                max_bytes: 2 * 1024 * 1024 * 1024,
                retention_days: 7,
            })
            .unwrap();
        assert_eq!(saved.max_bytes, 2 * 1024 * 1024 * 1024);
        assert_eq!(store.load(), saved);
        let text = std::fs::read_to_string(store.path()).unwrap();
        assert!(text.contains("\"maxBytes\""));
        assert!(text.contains("\"retentionDays\""));
        assert!(!store.path().with_extension("json.tmp").exists());

        std::fs::write(store.path(), "{ not json").unwrap();
        assert_eq!(store.load(), PlaybackCachePrefs::default());
    }

    /// 两项都不限制：什么都不删。
    #[test]
    fn prune_unlimited_keeps_everything() {
        let root = temp_dir("unlimited").join("hls");
        write_file(&root.join("s1").join("seg1"), 100, days_ago(365));
        write_file(&root.join("s1").join("seg2"), 200, now());
        let report = prune_cache(&root, &PlaybackCachePrefs::default());
        assert_eq!(report.removed_files, 0);
        assert_eq!(dir_stats(&root).0, 2);
        let _ = std::fs::remove_dir_all(root.parent().unwrap());
    }

    /// 保留天数：过期的会话目录整体删除，新目录保留。
    #[test]
    fn prune_by_retention_days() {
        let root = temp_dir("age").join("hls");
        write_file(&root.join("old").join("seg1"), 100, days_ago(10));
        write_file(&root.join("new").join("seg1"), 100, now());
        let prefs = PlaybackCachePrefs {
            max_bytes: 0,
            retention_days: 3,
        };
        let report = prune_cache(&root, &prefs);
        assert_eq!(report.removed_files, 1);
        assert!(!root.join("old").exists());
        assert!(root.join("new").exists());
        let _ = std::fs::remove_dir_all(root.parent().unwrap());
    }

    /// 大小上限：按 mtime 从旧到新删到不超过上限。
    #[test]
    fn prune_by_max_bytes_keeps_newest() {
        let root = temp_dir("size").join("hls");
        write_file(&root.join("s1").join("a"), 100, days_ago(3));
        write_file(&root.join("s1").join("b"), 100, days_ago(2));
        write_file(&root.join("s1").join("c"), 100, days_ago(1));
        let prefs = PlaybackCachePrefs {
            max_bytes: 250,
            retention_days: 0,
        };
        let report = prune_cache(&root, &prefs);
        assert_eq!(report.removed_files, 1);
        let (_, bytes) = dir_stats(&root);
        assert!(bytes <= 250, "清理后应不超过上限，实际 {bytes}");
        assert!(root.join("s1").join("c").exists(), "最新的文件应保留");
        let _ = std::fs::remove_dir_all(root.parent().unwrap());
    }

    /// 清空缓存：文件和目录都删掉，但缓存根保留；统计归零。
    #[test]
    fn clear_cache_removes_all_but_root() {
        let root = temp_dir("clear").join("hls");
        write_file(&root.join("s1").join("seg"), 128, now());
        std::fs::create_dir_all(root.join("empty")).unwrap();
        clear_cache(&root).unwrap();
        assert!(root.is_dir());
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
        let status = cache_status(&root, &PlaybackCachePrefs::default());
        assert_eq!(status.files, 0);
        assert_eq!(status.bytes, 0);
        let _ = std::fs::remove_dir_all(root.parent().unwrap());
    }
}
