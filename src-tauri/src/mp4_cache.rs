//! 普通直连 MP4/WebM 等渐进式媒体的磁盘缓存（非 HLS）。
//!
//! 策略：缓存 mpv 顺序读取到的连续前缀。播放退出/切集时保留已落盘前缀，
//! 下次播放同一媒体时先由本地前缀瞬时提供数据，再向上游续拉剩余部分并继续追加，
//! 避免从 0 重新缓冲。缓存目录跨重启保留，受播放缓存保留策略（大小/天数）管理。
//!
//! 缓存身份会忽略签名地址里的临时查询参数（如 `auth_key` / `rk` 等），
//! 因此源站重新签发播放地址后仍能复用之前已经缓冲或下载过的字节。

use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tiny_http::{Header, Request, Response, StatusCode};

const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
                  (KHTML, like Gecko) Chrome/122.0.0.0 Safari/537.36";
const META_FILE: &str = "meta.json";
const DATA_FILE: &str = "media.bin";
/// 每写入 1MB 更新一次 meta，进程异常退出时最多损失 1MB 已缓存前缀。
const SAVE_INTERVAL_BYTES: u64 = 1024 * 1024;
const PERIODIC_PRUNE_INTERVAL: Duration = Duration::from_secs(60);
/// 会随签名/防盗链刷新的查询参数；同一个媒体重新签发地址时会变化。
const EPHEMERAL_QUERY_KEYS: &[&str] = &[
    "auth_key",
    "authkey",
    "auth",
    "token",
    "access_token",
    "sign",
    "signature",
    "sig",
    "expires",
    "expire",
    "exp",
    "deadline",
    "wssecret",
    "wstime",
    "txsecret",
    "txtime",
    "rk",
    "nonce",
    "timestamp",
    "ts",
    "t",
];

#[derive(Clone)]
struct Source {
    url: String,
    headers: Vec<(String, String)>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct Mp4Meta {
    url: String,
    total: Option<u64>,
    content_type: String,
    cached_prefix: u64,
    updated_at: u64,
}

/// 普通直连媒体缓存（桌面端全局唯一，由 Tauri 管理）。
pub struct Mp4Cache {
    root: Mutex<PathBuf>,
    base_url: Mutex<String>,
    /// key（URL 哈希）-> 当前进程登记的上游地址与请求头。
    sources: Mutex<HashMap<String, Source>>,
    /// 正在被请求使用的缓存条目目录及引用计数（清理/淘汰时保护）。
    active: Mutex<HashMap<PathBuf, usize>>,
    /// 正在追加写入的条目目录（同一缓存文件只允许一个上游写流）。
    writers: Mutex<HashSet<PathBuf>>,
    /// 下载目录切换后退役的旧缓存根目录；等没有活动请求后再删除。
    retired_roots: Mutex<HashSet<PathBuf>>,
    prefs: Arc<crate::playback_cache::PlaybackCacheStore>,
    last_prune: Mutex<Instant>,
}

struct ActiveGuard {
    cache: Arc<Mp4Cache>,
    dir: PathBuf,
    writer: bool,
}

impl Drop for ActiveGuard {
    fn drop(&mut self) {
        if self.writer {
            self.cache
                .writers
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&self.dir);
        }
        {
            let mut active = self.cache.active.lock().unwrap_or_else(|e| e.into_inner());
            let remove = match active.get_mut(&self.dir) {
                Some(count) => {
                    *count = count.saturating_sub(1);
                    *count == 0
                }
                None => false,
            };
            if remove {
                active.remove(&self.dir);
            }
        }
        self.cache.try_cleanup_retired();
    }
}

/// 本地已缓存的直连媒体进度快照（供下载复用）。
#[derive(Debug, Clone, Copy)]
pub struct CachedMediaState {
    pub total: Option<u64>,
    pub cached_prefix: u64,
}

fn is_ephemeral_query_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    EPHEMERAL_QUERY_KEYS
        .iter()
        .any(|candidate| *candidate == lower)
}

/// 规范化缓存身份：去掉会随签名刷新的临时查询参数，并对剩余参数排序，
/// 使同一媒体重新签发地址后仍命中同一缓存条目。
fn canonical_cache_url(url: &str) -> String {
    let trimmed = url.trim();
    let Ok(mut parsed) = url::Url::parse(trimmed) else {
        return trimmed.to_string();
    };
    parsed.set_fragment(None);
    let mut pairs: Vec<(String, String)> = parsed
        .query_pairs()
        .filter(|(key, _)| !is_ephemeral_query_key(key))
        .map(|(key, value)| (key.into_owned(), value.into_owned()))
        .collect();
    pairs.sort();
    parsed.set_query(None);
    if !pairs.is_empty() {
        let mut query = parsed.query_pairs_mut();
        for (key, value) in pairs {
            query.append_pair(&key, &value);
        }
    }
    parsed.to_string()
}

pub fn cache_key(url: &str) -> String {
    let canonical = canonical_cache_url(url);
    let mut hasher = Sha256::new();
    hasher.update(canonical.as_bytes());
    let digest = hasher.finalize();
    digest[..16]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn is_cacheable_url(url: &str) -> bool {
    let trimmed = url.trim();
    let lower = trimmed.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return false;
    }
    // 本地回环地址（本地 /file 或其它本地服务）不再二次代理缓存。
    if vbox_core::net::is_local_url(trimmed) {
        return false;
    }
    let path = lower.split(['?', '#']).next().unwrap_or("");
    [".mp4", ".m4v", ".mov", ".webm"]
        .iter()
        .any(|ext| path.ends_with(ext))
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

impl Mp4Cache {
    /// 创建缓存；启动时按保留策略清理一次（跨重启保留）。
    pub fn new(root: PathBuf, prefs: Arc<crate::playback_cache::PlaybackCacheStore>) -> Self {
        let _ = fs::create_dir_all(&root);
        migrate_legacy_entries(&root);
        let cache = Self {
            root: Mutex::new(root),
            base_url: Mutex::new(String::new()),
            sources: Mutex::new(HashMap::new()),
            active: Mutex::new(HashMap::new()),
            writers: Mutex::new(HashSet::new()),
            retired_roots: Mutex::new(HashSet::new()),
            prefs,
            last_prune: Mutex::new(Instant::now()),
        };
        cache.prune_now();
        cache
    }

    pub fn cache_root(&self) -> PathBuf {
        self.root
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// 下载目录变更时切换缓存根目录：旧目录在最后一个活动请求结束后删除。
    pub fn set_cache_root(&self, root: PathBuf) {
        let _ = fs::create_dir_all(&root);
        migrate_legacy_entries(&root);
        let old = {
            let mut guard = self.root.lock().unwrap_or_else(|e| e.into_inner());
            std::mem::replace(&mut *guard, root.clone())
        };
        if let Ok(mut retired) = self.retired_roots.lock() {
            retired.remove(&root);
        }
        if old != root {
            crate::logs::push(
                "info",
                format!(
                    "直连媒体缓存目录已切换：{} -> {}",
                    old.display(),
                    root.display()
                ),
            );
            if let Ok(mut retired) = self.retired_roots.lock() {
                retired.insert(old);
            }
            self.try_cleanup_retired();
        }
        self.prune_now();
    }

    fn active_dirs(&self) -> HashSet<PathBuf> {
        self.active
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .keys()
            .cloned()
            .collect()
    }

    fn try_cleanup_retired(&self) {
        let retired: Vec<PathBuf> = self
            .retired_roots
            .lock()
            .map(|roots| roots.iter().cloned().collect())
            .unwrap_or_default();
        if retired.is_empty() {
            return;
        }
        let active = self.active_dirs();
        for old in retired {
            if active.iter().any(|path| path.starts_with(&old)) {
                continue;
            }
            match fs::remove_dir_all(&old) {
                Ok(()) => {}
                Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                Err(err) => {
                    crate::logs::push(
                        "warn",
                        format!("清理旧直连媒体缓存目录失败({}): {err}", old.display()),
                    );
                    continue;
                }
            }
            if let Ok(mut roots) = self.retired_roots.lock() {
                roots.remove(&old);
            }
        }
    }

    pub fn prune_now(&self) -> crate::playback_cache::PruneReport {
        let root = self.cache_root();
        let protected = self.active_dirs();
        let report = crate::playback_cache::prune_cache_protected(
            &root,
            &self.prefs.load(),
            &protected,
        );
        if let Ok(mut last) = self.last_prune.lock() {
            *last = Instant::now();
        }
        if report.removed_files > 0 {
            crate::logs::push(
                "info",
                format!(
                    "直连媒体缓存已按策略清理：{} 个文件 / {:.1} MB",
                    report.removed_files,
                    report.removed_bytes as f64 / (1024.0 * 1024.0)
                ),
            );
        }
        report
    }

    fn maybe_prune_periodic(&self) {
        {
            let Ok(mut last) = self.last_prune.lock() else {
                return;
            };
            if last.elapsed() < PERIODIC_PRUNE_INTERVAL {
                return;
            }
            *last = Instant::now();
        }
        let root = self.cache_root();
        let protected = self.active_dirs();
        let prefs = self.prefs.load();
        let _ = std::thread::Builder::new()
            .name("vbox-mp4-cache-periodic".into())
            .spawn(move || {
                let report =
                    crate::playback_cache::prune_cache_protected(&root, &prefs, &protected);
                if report.removed_files > 0 {
                    crate::logs::push(
                        "info",
                        format!(
                            "直连媒体缓存已按策略清理：{} 个文件 / {:.1} MB",
                            report.removed_files,
                            report.removed_bytes as f64 / (1024.0 * 1024.0)
                        ),
                    );
                }
            });
    }

    pub fn clear_cache_preserving_active(&self) -> Result<(), String> {
        let root = self.cache_root();
        let protected = self.active_dirs();
        crate::playback_cache::clear_cache_except(&root, &protected)
    }

    pub fn set_base_url(&self, base: String) {
        if let Ok(mut guard) = self.base_url.lock() {
            *guard = base.trim_end_matches('/').to_string();
        }
    }

    /// 下载复用：把本地已缓存前缀复制到 `dest`（仅在缓存前缀比 `dest` 已有内容更长时）。
    ///
    /// 返回缓存快照，调用方可据此判断是否已完整缓存、能否完全跳过网络下载。
    /// 缓存目录不可读、没有该 URL 的缓存或复制失败时返回 None（调用方回退正常下载）。
    pub fn restore_cached_prefix(
        self: &Arc<Self>,
        url: &str,
        dest: &Path,
        existing_len: u64,
    ) -> Option<CachedMediaState> {
        let normalized = url.trim();
        if normalized.is_empty() {
            return None;
        }
        let root = self.cache_root();
        let dir = root.join(cache_key(normalized));
        if !dir.is_dir() {
            return None;
        }
        let _guard = self.activate_reader(&dir);
        let meta = load_meta(&dir, normalized)?;
        let data_path = dir.join(DATA_FILE);
        let file_len = fs::metadata(&data_path).map(|meta| meta.len()).unwrap_or(0);
        let total = meta.total;
        // 数据文件按连续前缀顺序写入；文件长度比周期性保存的 meta 更及时，
        // 进程异常退出时也不会丢掉已落盘的末尾一段。
        let cached = file_len.min(total.unwrap_or(u64::MAX));
        if cached == 0 {
            return None;
        }
        if cached > existing_len {
            copy_prefix_to(&data_path, cached, dest).ok()?;
        }
        Some(CachedMediaState {
            total,
            cached_prefix: cached,
        })
    }

    /// 登记一个直连媒体源；返回本地 `/mp4/<key>` 地址。
    /// 非 http(s)、本地回环地址或非渐进式视频扩展名返回 None（调用方回退直连）。
    pub fn register(&self, url: &str, headers: &[(String, String)]) -> Option<String> {
        if !is_cacheable_url(url) {
            return None;
        }
        self.register_url(url, headers)
    }

    fn register_url(&self, url: &str, headers: &[(String, String)]) -> Option<String> {
        let base = self.base_url.lock().ok()?.clone();
        if base.is_empty() {
            return None;
        }
        let key = cache_key(url);
        self.sources
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(
                key.clone(),
                Source {
                    url: url.trim().to_string(),
                    headers: headers.to_vec(),
                },
            );
        self.maybe_prune_periodic();
        Some(format!("{base}/mp4/{key}"))
    }

    fn activate_reader(self: &Arc<Self>, dir: &Path) -> ActiveGuard {
        *self
            .active
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(dir.to_path_buf())
            .or_insert(0) += 1;
        ActiveGuard {
            cache: Arc::clone(self),
            dir: dir.to_path_buf(),
            writer: false,
        }
    }

    fn try_activate_writer(self: &Arc<Self>, dir: &Path) -> Option<ActiveGuard> {
        {
            let mut writers = self.writers.lock().unwrap_or_else(|e| e.into_inner());
            if !writers.insert(dir.to_path_buf()) {
                return None;
            }
        }
        *self
            .active
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(dir.to_path_buf())
            .or_insert(0) += 1;
        Some(ActiveGuard {
            cache: Arc::clone(self),
            dir: dir.to_path_buf(),
            writer: true,
        })
    }

    fn build_client(&self, headers: &[(String, String)]) -> Result<reqwest::blocking::Client, String> {
        let mut default_headers = reqwest::header::HeaderMap::new();
        for (name, value) in headers {
            if let (Ok(name), Ok(value)) = (
                reqwest::header::HeaderName::from_bytes(name.as_bytes()),
                reqwest::header::HeaderValue::from_str(value),
            ) {
                default_headers.insert(name, value);
            }
        }
        let builder = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(300))
            .danger_accept_invalid_certs(true)
            .user_agent(UA)
            .default_headers(default_headers);
        vbox_core::net::apply_network(builder)
            .build()
            .map_err(|e| format!("create mp4 cache client failed: {e}"))
    }

    /// 处理本地 `/mp4/<key>` 请求：本地前缀命中直接返回，未命中/不足部分向源站续拉并边写边缓存。
    pub fn handle(self: &Arc<Self>, request: Request, key: &str) -> Result<(), String> {
        let key = key.trim();
        if !valid_key(key) {
            return respond_text(
                request,
                404,
                "mp4 cache entry not found",
                "text/plain; charset=utf-8",
            );
        }
        let source = {
            let sources = self.sources.lock().unwrap_or_else(|e| e.into_inner());
            match sources.get(key) {
                Some(source) => source.clone(),
                None => {
                    return respond_text(
                        request,
                        404,
                        "mp4 cache source not found",
                        "text/plain; charset=utf-8",
                    )
                }
            }
        };

        let root = self.cache_root();
        let dir = root.join(key);
        let mut meta = load_meta(&dir, &source.url).unwrap_or_else(|| Mp4Meta {
            url: source.url.clone(),
            ..Default::default()
        });
        // 命中旧签名地址的缓存后，把 meta 里的上游地址更新为本次最新签名地址。
        meta.url = source.url.clone();
        if meta.content_type.trim().is_empty() {
            meta.content_type = "video/mp4".to_string();
        }
        let data_path = dir.join(DATA_FILE);
        let file_len = fs::metadata(&data_path).map(|m| m.len()).unwrap_or(0);
        let total = meta.total;
        // 数据文件按连续前缀顺序写入；文件长度比周期性保存的 meta 更及时。
        let cached = file_len.min(total.unwrap_or(u64::MAX));
        let content_type = if meta.content_type.trim().is_empty() {
            "video/mp4".to_string()
        } else {
            meta.content_type.clone()
        };

        let range_header = request
            .headers()
            .iter()
            .find(|h| h.field.equiv("Range"))
            .map(|h| h.value.as_str().to_string());
        let requested = match parse_range_request(range_header.as_deref(), total) {
            Ok(range) => range,
            Err(()) => return respond_range_not_satisfiable(request, total),
        };
        let has_range = requested.is_some();
        let (want_start, want_end) = match requested {
            Some((start, end)) => (start, end),
            None => (0, total.map(|value| value.saturating_sub(1))),
        };
        if let Some(value) = total {
            if value == 0 || want_start >= value {
                return respond_range_not_satisfiable(request, Some(value));
            }
        }
        let end = match (want_end, total) {
            (Some(value), Some(value_total)) => {
                Some(value.min(value_total.saturating_sub(1)))
            }
            (Some(value), None) => Some(value),
            (None, Some(value_total)) => Some(value_total.saturating_sub(1)),
            (None, None) => None,
        };
        if let Some(value) = end {
            if value < want_start {
                return respond_range_not_satisfiable(request, total);
            }
        }

        // 已知完整长度：命中缓存前缀时，本地返回或本地前缀 + 上游续拉。
        if let (Some(total), Some(end)) = (total, end) {
            if cached > 0 && want_start <= cached {
                if cached > end {
                    let guard = self.activate_reader(&dir);
                    return respond_local_file(
                        request,
                        &data_path,
                        want_start,
                        end - want_start + 1,
                        total,
                        has_range,
                        &content_type,
                        guard,
                    );
                }
                let client = self.build_client(&source.headers)?;
                let Some(active) = self.try_activate_writer(&dir) else {
                    return passthrough(request, &client, &source, range_header.as_deref());
                };
                let upstream_range = format!("bytes={cached}-{end}");
                let upstream = match client
                    .get(&source.url)
                    .header(reqwest::header::RANGE, upstream_range)
                    .send()
                {
                    Ok(response) => response,
                    Err(err) => {
                        drop(active);
                        return respond_text(
                            request,
                            502,
                            format!("mp4 cache upstream failed: {err}"),
                            "text/plain; charset=utf-8",
                        );
                    }
                };
                let status = upstream.status().as_u16();
                if status != 200 && status != 206 {
                    drop(active);
                    return passthrough(request, &client, &source, range_header.as_deref());
                }
                let skip = if status == 200 { cached } else { 0 };
                let mut tee_meta = meta.clone();
                tee_meta.total = Some(total);
                tee_meta.content_type = content_type.clone();
                tee_meta.cached_prefix = cached;
                let tee = TeeReader::new(
                    Box::new(upstream),
                    dir.clone(),
                    active,
                    tee_meta,
                    cached,
                    skip,
                );
                let local_len = cached - want_start;
                let body: Box<dyn Read + Send> = if local_len > 0 {
                    let mut file = match File::open(&data_path) {
                        Ok(file) => file,
                        Err(err) => {
                            return respond_text(
                                request,
                                502,
                                format!("open mp4 cache file failed: {err}"),
                                "text/plain; charset=utf-8",
                            );
                        }
                    };
                    if let Err(err) = file.seek(SeekFrom::Start(want_start)) {
                        return respond_text(
                            request,
                            502,
                            format!("seek mp4 cache file failed: {err}"),
                            "text/plain; charset=utf-8",
                        );
                    }
                    let guard = self.activate_reader(&dir);
                    Box::new(ChainReader {
                        first: GuardedReader {
                            inner: file.take(local_len),
                            _guard: guard,
                        },
                        second: Box::new(tee),
                        done: false,
                    })
                } else {
                    Box::new(tee)
                };
                let len = end - want_start + 1;
                let mut headers = vec![
                    Header::from_bytes(&b"Content-Type"[..], content_type.as_bytes())
                        .map_err(|_| "invalid content-type".to_string())?,
                    Header::from_bytes(&b"Accept-Ranges"[..], b"bytes")
                        .map_err(|_| "invalid accept-ranges".to_string())?,
                ];
                if has_range {
                    let content_range =
                        format!("bytes {}-{}/{}", want_start, end, total);
                    headers.push(
                        Header::from_bytes(&b"Content-Range"[..], content_range.as_bytes())
                            .map_err(|_| "invalid content-range".to_string())?,
                    );
                }
                let status = if has_range { 206 } else { 200 };
                return request
                    .respond(
                        Response::new(
                            StatusCode(status),
                            headers,
                            body,
                            Some(len as usize),
                            None,
                        )
                        .with_chunked_threshold(usize::MAX),
                    )
                    .map_err(|e| e.to_string());
            }
        }

        let client = self.build_client(&source.headers)?;

        // 全新请求（从 0 开始）：边拉上游边写缓存。
        if cached == 0 && want_start == 0 {
            let Some(active) = self.try_activate_writer(&dir) else {
                return passthrough(request, &client, &source, range_header.as_deref());
            };
            let mut req = client.get(&source.url);
            if let Some(raw) = range_header.as_deref() {
                req = req.header(reqwest::header::RANGE, raw);
            }
            let upstream = match req.send() {
                Ok(response) => response,
                Err(err) => {
                    drop(active);
                    return respond_text(
                        request,
                        502,
                        format!("mp4 cache upstream failed: {err}"),
                        "text/plain; charset=utf-8",
                    );
                }
            };
            let status = upstream.status().as_u16();
            if status != 200 && status != 206 {
                drop(active);
                return passthrough(request, &client, &source, range_header.as_deref());
            }
            let upstream_type = upstream
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|value| value.to_str().ok())
                .filter(|value| !value.trim().is_empty())
                .map(str::to_string);
            let content_range = upstream
                .headers()
                .get(reqwest::header::CONTENT_RANGE)
                .and_then(|value| value.to_str().ok())
                .map(str::to_string);
            let content_length = upstream
                .headers()
                .get(reqwest::header::CONTENT_LENGTH)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.parse::<u64>().ok());
            let upstream_total = content_range
                .as_deref()
                .and_then(parse_total_from_content_range)
                .or_else(|| {
                    if status == 200 {
                        content_length
                    } else {
                        None
                    }
                });
            let response_type = upstream_type.unwrap_or_else(|| content_type.clone());
            meta.url = source.url.clone();
            meta.total = upstream_total;
            meta.content_type = response_type.clone();
            meta.cached_prefix = 0;
            meta.updated_at = now_millis();
            let tee = TeeReader::new(Box::new(upstream), dir.clone(), active, meta, 0, 0);
            let mut headers = vec![
                Header::from_bytes(&b"Content-Type"[..], response_type.as_bytes())
                    .map_err(|_| "invalid content-type".to_string())?,
                Header::from_bytes(&b"Accept-Ranges"[..], b"bytes")
                    .map_err(|_| "invalid accept-ranges".to_string())?,
            ];
            if let Some(content_range) = content_range.as_deref() {
                headers.push(
                    Header::from_bytes(&b"Content-Range"[..], content_range.as_bytes())
                        .map_err(|_| "invalid content-range".to_string())?,
                );
            }
            return request
                .respond(
                    Response::new(
                        StatusCode(status),
                        headers,
                        tee,
                        content_length.map(|value| value as usize),
                        None,
                    )
                    .with_chunked_threshold(usize::MAX),
                )
                .map_err(|e| e.to_string());
        }

        passthrough(request, &client, &source, range_header.as_deref())
    }
}

fn valid_key(key: &str) -> bool {
    !key.is_empty() && key.len() <= 64 && key.chars().all(|ch| ch.is_ascii_hexdigit())
}

fn load_meta(dir: &Path, source_url: &str) -> Option<Mp4Meta> {
    let bytes = fs::read(dir.join(META_FILE)).ok()?;
    let meta = serde_json::from_slice::<Mp4Meta>(&bytes).ok()?;
    let stored_url = meta.url.trim();
    if stored_url.is_empty() {
        return None;
    }
    if canonical_cache_url(stored_url) == canonical_cache_url(source_url) {
        Some(meta)
    } else {
        None
    }
}

fn cached_prefix_len(dir: &Path, meta: &Mp4Meta) -> u64 {
    let file_len = fs::metadata(dir.join(DATA_FILE))
        .map(|value| value.len())
        .unwrap_or(0);
    file_len.min(meta.total.unwrap_or(u64::MAX))
}

/// 旧版本直接用完整签名 URL 计算目录名，重新签发地址后会留下多份重复缓存。
/// 启动时按最长已缓存前缀合并到规范化目录，保住已有的完整缓存。
fn migrate_legacy_entries(root: &Path) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    let mut groups: HashMap<String, Vec<(u64, bool, PathBuf)>> = HashMap::new();
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if !file_type.is_dir() {
            continue;
        }
        let dir = entry.path();
        let Ok(bytes) = fs::read(dir.join(META_FILE)) else {
            continue;
        };
        let Ok(meta) = serde_json::from_slice::<Mp4Meta>(&bytes) else {
            continue;
        };
        if meta.url.trim().is_empty() {
            continue;
        }
        let prefix = cached_prefix_len(&dir, &meta);
        if prefix == 0 {
            continue;
        }
        let key = cache_key(&meta.url);
        let is_canonical = entry.file_name().to_string_lossy() == key;
        groups.entry(key).or_default().push((prefix, is_canonical, dir));
    }
    for (key, mut candidates) in groups {
        if candidates.len() == 1 && candidates[0].1 {
            continue;
        }
        // 优先保留已缓存字节最多的目录；同样多时保留已是规范目录名的那份。
        candidates.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
        let (_, best_is_canonical, best_dir) = candidates.remove(0);
        let target_dir = root.join(&key);
        if !best_is_canonical {
            if target_dir.exists() && fs::remove_dir_all(&target_dir).is_err() {
                continue;
            }
            if fs::rename(&best_dir, &target_dir).is_err() {
                continue;
            }
        }
        for (_, _, dir) in candidates {
            if dir != target_dir {
                let _ = fs::remove_dir_all(&dir);
            }
        }
    }
}

fn save_meta(dir: &Path, meta: &Mp4Meta) {
    if fs::create_dir_all(dir).is_err() {
        return;
    }
    let Ok(bytes) = serde_json::to_vec(meta) else {
        return;
    };
    let path = dir.join(META_FILE);
    let tmp = dir.join("meta.json.tmp");
    if fs::write(&tmp, &bytes).is_err() {
        return;
    }
    if fs::rename(&tmp, &path).is_ok() {
        return;
    }
    let _ = fs::remove_file(&path);
    if fs::rename(&tmp, &path).is_err() {
        let _ = fs::remove_file(&tmp);
    }
}

/// 把 `source` 的前 `len` 字节复制到 `dest`：先写同目录临时文件再替换，避免留下半截 `.part`。
fn copy_prefix_to(source: &Path, len: u64, dest: &Path) -> io::Result<()> {
    let mut tmp_os = dest.as_os_str().to_os_string();
    tmp_os.push(".cachecopy.tmp");
    let tmp = PathBuf::from(tmp_os);
    let _ = fs::remove_file(&tmp);
    let result = (|| -> io::Result<()> {
        let src = File::open(source)?;
        let mut limited = src.take(len);
        let mut out = File::create(&tmp)?;
        let copied = io::copy(&mut limited, &mut out)?;
        out.flush()?;
        if copied != len {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "cached prefix shorter than expected",
            ));
        }
        drop(out);
        if dest.exists() {
            fs::remove_file(dest)?;
        }
        fs::rename(&tmp, dest)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

fn parse_total_from_content_range(value: &str) -> Option<u64> {
    value.rsplit('/').next()?.trim().parse::<u64>().ok()
}

/// 解析单段 Range；返回值 end=None 表示到文件末尾（总长未知时）。
fn parse_range_request(
    header: Option<&str>,
    total: Option<u64>,
) -> Result<Option<(u64, Option<u64>)>, ()> {
    let Some(raw) = header else {
        return Ok(None);
    };
    let raw = raw.trim();
    let Some(spec) = raw.strip_prefix("bytes=") else {
        return Err(());
    };
    if spec.contains(',') {
        return Err(());
    }
    let (start_raw, end_raw) = spec.split_once('-').ok_or(())?;
    let start_raw = start_raw.trim();
    let end_raw = end_raw.trim();
    if start_raw.is_empty() {
        let suffix = end_raw.parse::<u64>().map_err(|_| ())?;
        if suffix == 0 {
            return Err(());
        }
        let Some(total) = total.filter(|value| *value > 0) else {
            return Err(());
        };
        let start = total.saturating_sub(suffix);
        return Ok(Some((start, Some(total - 1))));
    }
    let start = start_raw.parse::<u64>().map_err(|_| ())?;
    if let Some(total) = total {
        if total == 0 || start >= total {
            return Err(());
        }
    }
    let end = if end_raw.is_empty() {
        total.map(|value| value.saturating_sub(1))
    } else {
        Some(end_raw.parse::<u64>().map_err(|_| ())?)
    };
    if let Some(end) = end {
        if end < start {
            return Err(());
        }
    }
    Ok(Some((start, end)))
}

fn respond_range_not_satisfiable(request: Request, total: Option<u64>) -> Result<(), String> {
    let mut headers = vec![Header::from_bytes(
        &b"Content-Type"[..],
        b"text/plain; charset=utf-8",
    )
    .map_err(|_| "invalid content-type".to_string())?];
    if let Some(total) = total {
        headers.push(
            Header::from_bytes(&b"Content-Range"[..], format!("bytes */{total}").as_bytes())
                .map_err(|_| "invalid content-range".to_string())?,
        );
    }
    let response = Response::new(StatusCode(416), headers, io::empty(), Some(0), None);
    request.respond(response).map_err(|e| e.to_string())
}

fn respond_text(
    request: Request,
    status: u16,
    body: impl Into<String>,
    content_type: &str,
) -> Result<(), String> {
    let body = body.into();
    request
        .respond(
            Response::from_string(body)
                .with_status_code(StatusCode(status))
                .with_header(
                    Header::from_bytes(&b"Content-Type"[..], content_type.as_bytes())
                        .map_err(|_| "invalid content-type".to_string())?,
                ),
        )
        .map_err(|e| e.to_string())
}

fn respond_local_file(
    request: Request,
    path: &Path,
    start: u64,
    len: u64,
    total: u64,
    has_range: bool,
    content_type: &str,
    guard: ActiveGuard,
) -> Result<(), String> {
    let mut file = File::open(path).map_err(|e| format!("open mp4 cache file failed: {e}"))?;
    if len > 0 {
        file.seek(SeekFrom::Start(start))
            .map_err(|e| format!("seek mp4 cache file failed: {e}"))?;
    }
    let reader = GuardedReader {
        inner: file.take(len),
        _guard: guard,
    };
    let mut headers = vec![
        Header::from_bytes(&b"Content-Type"[..], content_type.as_bytes())
            .map_err(|_| "invalid content-type".to_string())?,
        Header::from_bytes(&b"Accept-Ranges"[..], b"bytes")
            .map_err(|_| "invalid accept-ranges".to_string())?,
    ];
    if has_range {
        let end = start.saturating_add(len.saturating_sub(1));
        let content_range = format!("bytes {start}-{end}/{total}");
        headers.push(
            Header::from_bytes(&b"Content-Range"[..], content_range.as_bytes())
                .map_err(|_| "invalid content-range".to_string())?,
        );
    }
    let status = if has_range { 206 } else { 200 };
    request
        .respond(
            Response::new(
                StatusCode(status),
                headers,
                reader,
                Some(len as usize),
                None,
            )
            .with_chunked_threshold(usize::MAX),
        )
        .map_err(|e| e.to_string())
}

fn passthrough(
    request: Request,
    client: &reqwest::blocking::Client,
    source: &Source,
    range_header: Option<&str>,
) -> Result<(), String> {
    let mut req = client.get(&source.url);
    if let Some(raw) = range_header {
        req = req.header(reqwest::header::RANGE, raw);
    }
    let upstream = match req.send() {
        Ok(response) => response,
        Err(err) => {
            return respond_text(
                request,
                502,
                format!("stream fetch failed: {err}"),
                "text/plain; charset=utf-8",
            );
        }
    };
    let status = upstream.status().as_u16();
    let content_type = upstream
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("application/octet-stream")
        .to_string();
    let content_range = upstream
        .headers()
        .get(reqwest::header::CONTENT_RANGE)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let content_length = upstream
        .headers()
        .get(reqwest::header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<usize>().ok());
    let mut headers = vec![
        Header::from_bytes(&b"Content-Type"[..], content_type.as_bytes())
            .map_err(|_| "invalid content-type".to_string())?,
        Header::from_bytes(&b"Accept-Ranges"[..], b"bytes")
            .map_err(|_| "invalid accept-ranges".to_string())?,
    ];
    if let Some(content_range) = content_range.as_deref() {
        headers.push(
            Header::from_bytes(&b"Content-Range"[..], content_range.as_bytes())
                .map_err(|_| "invalid content-range".to_string())?,
        );
    }
    request
        .respond(
            Response::new(
                StatusCode(status),
                headers,
                upstream,
                content_length,
                None,
            )
            .with_chunked_threshold(usize::MAX),
        )
        .map_err(|e| e.to_string())
}

struct GuardedReader<R> {
    inner: R,
    _guard: ActiveGuard,
}

impl<R: Read> Read for GuardedReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.inner.read(buf)
    }
}

struct ChainReader<R> {
    first: R,
    second: Box<dyn Read + Send>,
    done: bool,
}

impl<R: Read> Read for ChainReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if !self.done {
            let read = self.first.read(buf)?;
            if read > 0 {
                return Ok(read);
            }
            self.done = true;
        }
        self.second.read(buf)
    }
}

struct TeeReader {
    inner: Box<dyn Read + Send>,
    dir: PathBuf,
    _active: ActiveGuard,
    meta: Mp4Meta,
    file: Option<File>,
    base: u64,
    written: u64,
    skip: u64,
    since_save: u64,
    finished: bool,
}

impl TeeReader {
    fn new(
        inner: Box<dyn Read + Send>,
        dir: PathBuf,
        active: ActiveGuard,
        mut meta: Mp4Meta,
        base: u64,
        skip: u64,
    ) -> Self {
        let _ = fs::create_dir_all(&dir);
        let path = dir.join(DATA_FILE);
        let file = if base == 0 {
            OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .open(&path)
                .ok()
        } else {
            match OpenOptions::new().create(true).read(true).write(true).open(&path) {
                Ok(mut existing) => {
                    let long_enough = existing
                        .metadata()
                        .map(|meta| meta.len() >= base)
                        .unwrap_or(false);
                    if long_enough && existing.seek(SeekFrom::Start(base)).is_ok() {
                        Some(existing)
                    } else {
                        None
                    }
                }
                Err(_) => None,
            }
        };
        meta.cached_prefix = base;
        meta.updated_at = now_millis();
        save_meta(&dir, &meta);
        Self {
            inner,
            dir,
            _active: active,
            meta,
            file,
            base,
            written: 0,
            skip,
            since_save: 0,
            finished: false,
        }
    }

    fn persist_meta(&mut self, flush: bool) {
        if let Some(file) = self.file.as_mut() {
            if flush {
                let _ = file.flush();
            }
        }
        let mut prefix = self.base.saturating_add(self.written);
        if let Some(total) = self.meta.total {
            prefix = prefix.min(total);
        }
        self.meta.cached_prefix = prefix;
        self.meta.updated_at = now_millis();
        save_meta(&self.dir, &self.meta);
    }

    fn persist(&mut self) {
        if self.finished {
            return;
        }
        self.finished = true;
        self.persist_meta(true);
    }
}

impl Read for TeeReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if self.skip > 0 {
            let mut scratch = [0u8; 16384];
            while self.skip > 0 {
                let want = (self.skip as usize).min(scratch.len());
                let read = self.inner.read(&mut scratch[..want])?;
                if read == 0 {
                    self.persist();
                    return Ok(0);
                }
                self.skip -= read as u64;
            }
        }
        let read = self.inner.read(buf)?;
        if read == 0 {
            self.persist();
            return Ok(0);
        }
        let mut failed = false;
        let mut save_due = false;
        if let Some(file) = self.file.as_mut() {
            if file.write_all(&buf[..read]).is_err() {
                failed = true;
            } else {
                self.written += read as u64;
                self.since_save += read as u64;
                if self.since_save >= SAVE_INTERVAL_BYTES {
                    self.since_save = 0;
                    save_due = true;
                }
            }
        }
        if failed {
            self.file = None;
        }
        if save_due {
            self.persist_meta(true);
        }
        Ok(read)
    }
}

impl Drop for TeeReader {
    fn drop(&mut self) {
        self.persist();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_key_is_stable_and_cacheable_extensions() {
        assert_eq!(
            cache_key("https://cdn.example.com/a.mp4?x=1"),
            cache_key("https://cdn.example.com/a.mp4?x=1")
        );
        assert_eq!(
            cache_key("https://cdn.example.com/a.mp4?x=1&y=2"),
            cache_key("https://cdn.example.com/a.mp4?y=2&x=1")
        );
        assert_eq!(
            cache_key(
                "https://cdn.example.com/a.mp4?auth_key=111-old&clientType=web_pc&rk=aaa&seasonId=58311"
            ),
            cache_key(
                "https://cdn.example.com/a.mp4?seasonId=58311&rk=bbb&clientType=web_pc&auth_key=222-new"
            )
        );
        assert_ne!(
            cache_key("https://cdn.example.com/a.mp4?id=1"),
            cache_key("https://cdn.example.com/a.mp4?id=2")
        );
        assert_ne!(
            cache_key("https://cdn.example.com/a.mp4"),
            cache_key("https://cdn.example.com/b.mp4")
        );
        assert!(is_cacheable_url("https://cdn.example.com/a.mp4?token=1"));
        assert!(is_cacheable_url("https://cdn.example.com/a.MP4"));
        assert!(is_cacheable_url("https://cdn.example.com/a.webm"));
        assert!(!is_cacheable_url("https://cdn.example.com/a.m3u8"));
        assert!(!is_cacheable_url("file:///tmp/a.mp4"));
        assert!(!is_cacheable_url("http://127.0.0.1:8080/file/a.mp4"));
        assert!(!is_cacheable_url("http://localhost/a.mp4"));
        assert!(!is_cacheable_url("https://cdn.example.com/play?file=a.mp4"));
    }

    #[test]
    fn parse_range_variants() {
        assert_eq!(parse_range_request(None, Some(100)).unwrap(), None);
        assert_eq!(
            parse_range_request(Some("bytes=0-"), Some(100)).unwrap(),
            Some((0, Some(99)))
        );
        assert_eq!(
            parse_range_request(Some("bytes=10-20"), Some(100)).unwrap(),
            Some((10, Some(20)))
        );
        assert_eq!(
            parse_range_request(Some("bytes=10-"), None).unwrap(),
            Some((10, None))
        );
        assert_eq!(
            parse_range_request(Some("bytes=-10"), Some(100)).unwrap(),
            Some((90, Some(99)))
        );
        assert!(parse_range_request(Some("bytes=0-1,2-3"), None).is_err());
        assert!(parse_range_request(Some("bytes=100-"), Some(100)).is_err());
        assert!(parse_range_request(Some("bytes=20-10"), Some(100)).is_err());
        assert!(parse_range_request(Some("bytes=-0"), Some(100)).is_err());
    }

    #[test]
    fn total_from_content_range() {
        assert_eq!(
            parse_total_from_content_range("bytes 0-99/1000"),
            Some(1000)
        );
        assert_eq!(parse_total_from_content_range("bytes */1000"), Some(1000));
    }

    #[test]
    fn meta_roundtrip_and_url_validation() {
        let dir = std::env::temp_dir().join(format!(
            "vbox-mp4-cache-meta-test-{}-{}",
            std::process::id(),
            now_millis()
        ));
        let meta = Mp4Meta {
            url: "https://cdn.example.com/a.mp4?auth_key=old&rk=old".to_string(),
            total: Some(1024),
            content_type: "video/mp4".to_string(),
            cached_prefix: 512,
            updated_at: 1,
        };
        save_meta(&dir, &meta);
        let loaded = load_meta(&dir, "https://cdn.example.com/a.mp4?auth_key=new&rk=new").unwrap();
        assert_eq!(loaded.total, Some(1024));
        assert_eq!(loaded.cached_prefix, 512);
        assert!(load_meta(&dir, "https://cdn.example.com/other.mp4").is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn migrates_legacy_full_url_cache_to_canonical_entry() {
        let temp_dir = std::env::temp_dir().join(format!(
            "vbox-mp4-cache-migrate-test-{}-{}",
            std::process::id(),
            now_millis()
        ));
        let cache_root = temp_dir.join("mp4");
        let legacy_url =
            "https://cdn.example.com/video.mp4?auth_key=old&rk=old&seasonId=58311";
        let refreshed_url =
            "https://cdn.example.com/video.mp4?seasonId=58311&rk=new&auth_key=new";
        let mut hasher = Sha256::new();
        hasher.update(legacy_url.as_bytes());
        let legacy_key: String = hasher.finalize()[..16]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let legacy_dir = cache_root.join(&legacy_key);
        let data: Vec<u8> = (0..65536).map(|i| (i % 251) as u8).collect();
        fs::create_dir_all(&legacy_dir).unwrap();
        fs::write(legacy_dir.join(DATA_FILE), &data).unwrap();
        save_meta(
            &legacy_dir,
            &Mp4Meta {
                url: legacy_url.to_string(),
                total: Some(data.len() as u64),
                content_type: "video/mp4".to_string(),
                cached_prefix: data.len() as u64,
                updated_at: 1,
            },
        );

        let prefs = Arc::new(crate::playback_cache::PlaybackCacheStore::new(&temp_dir));
        let cache = Arc::new(Mp4Cache::new(cache_root.clone(), prefs));
        let canonical_dir = cache_root.join(cache_key(refreshed_url));
        assert!(canonical_dir.is_dir());
        assert!(!legacy_dir.exists());

        let dest = temp_dir.join("migrated.part");
        let state = cache
            .restore_cached_prefix(refreshed_url, &dest, 0)
            .expect("restore migrated full cache");
        assert_eq!(state.total, Some(data.len() as u64));
        assert_eq!(state.cached_prefix, data.len() as u64);
        assert_eq!(fs::read(&dest).unwrap(), data);
        let _ = fs::remove_dir_all(&temp_dir);
    }

    struct LocalServer {
        base_url: String,
        stop: Arc<std::sync::atomic::AtomicBool>,
        handle: Option<std::thread::JoinHandle<()>>,
    }

    impl Drop for LocalServer {
        fn drop(&mut self) {
            self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
            if let Some(handle) = self.handle.take() {
                let _ = handle.join();
            }
        }
    }

    fn spawn_server<F>(handler: F) -> LocalServer
    where
        F: Fn(tiny_http::Request) + Send + Sync + 'static,
    {
        let server = tiny_http::Server::http(("127.0.0.1", 0)).expect("bind test server");
        let port = server
            .server_addr()
            .to_ip()
            .map(|addr| addr.port())
            .expect("server port");
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let handler = Arc::new(handler);
        let handle = std::thread::spawn(move || {
            while !thread_stop.load(std::sync::atomic::Ordering::SeqCst) {
                match server.recv_timeout(Duration::from_millis(50)) {
                    Ok(Some(request)) => handler(request),
                    Ok(None) => {}
                    Err(_) => break,
                }
            }
        });
        LocalServer {
            base_url: format!("http://127.0.0.1:{port}"),
            stop,
            handle: Some(handle),
        }
    }

    #[test]
    fn caches_prefix_extends_and_reuses_across_instances() {
        use std::io::Cursor;
        use std::sync::atomic::{AtomicUsize, Ordering};

        let data: Arc<Vec<u8>> = Arc::new((0..65536).map(|i| (i % 251) as u8).collect());
        let upstream_requests = Arc::new(AtomicUsize::new(0));
        let upstream_data = Arc::clone(&data);
        let upstream_counter = Arc::clone(&upstream_requests);
        let upstream = spawn_server(move |request: tiny_http::Request| {
            upstream_counter.fetch_add(1, Ordering::SeqCst);
            let total = upstream_data.len() as u64;
            let range_header = request
                .headers()
                .iter()
                .find(|header| header.field.equiv("Range"))
                .map(|header| header.value.as_str().to_string());
            let (start, end, status) = match parse_range_request(range_header.as_deref(), Some(total)).unwrap_or(None) {
                Some((start, end)) => {
                    let end = end.unwrap_or(total - 1).min(total - 1);
                    (start, end, 206)
                }
                None => (0, total - 1, 200),
            };
            let body = upstream_data[start as usize..=end as usize].to_vec();
            let len = body.len() as usize;
            let mut headers = vec![
                Header::from_bytes(&b"Content-Type"[..], b"video/mp4").unwrap(),
                Header::from_bytes(&b"Accept-Ranges"[..], b"bytes").unwrap(),
            ];
            if status == 206 {
                headers.push(
                    Header::from_bytes(
                        &b"Content-Range"[..],
                        format!("bytes {start}-{end}/{total}").as_bytes(),
                    )
                    .unwrap(),
                );
            }
            let response = Response::new(
                StatusCode(status),
                headers,
                Cursor::new(body),
                Some(len),
                None,
            )
            .with_chunked_threshold(usize::MAX);
            let _ = request.respond(response);
        });

        let temp_dir = std::env::temp_dir().join(format!(
            "vbox-mp4-cache-http-test-{}-{}",
            std::process::id(),
            now_millis()
        ));
        let prefs = Arc::new(crate::playback_cache::PlaybackCacheStore::new(&temp_dir));
        let cache_root = temp_dir.join("mp4");
        let cache = Arc::new(Mp4Cache::new(cache_root.clone(), Arc::clone(&prefs)));

        let local_holder: Arc<Mutex<Option<Arc<Mp4Cache>>>> = Arc::new(Mutex::new(Some(Arc::clone(&cache))));
        let local_handler_holder = Arc::clone(&local_holder);
        let local = spawn_server(move |request: tiny_http::Request| {
            let path = request.url().to_string();
            let key = path
                .strip_prefix("/mp4/")
                .unwrap_or("")
                .split('?')
                .next()
                .unwrap_or("")
                .to_string();
            let cache = local_handler_holder
                .lock()
                .unwrap()
                .clone()
                .expect("cache alive");
            let _ = cache.handle(request, &key);
        });
        cache.set_base_url(local.base_url.clone());

        let source_url = format!(
            "{}/video.mp4?auth_key=old&rk=old&seasonId=58311",
            upstream.base_url
        );
        let local_url = cache.register_url(&source_url, &[]).expect("register cache url");
        let client = reqwest::blocking::Client::new();

        // 1. 首次只请求 8KB：建立缓存前缀。
        let response = client
            .get(&local_url)
            .header(reqwest::header::RANGE, "bytes=0-8191")
            .send()
            .unwrap();
        assert_eq!(response.status().as_u16(), 206);
        assert_eq!(
            response.headers().get("content-range").unwrap().to_str().unwrap(),
            "bytes 0-8191/65536"
        );
        assert_eq!(response.bytes().unwrap().as_ref(), &data[..8192]);
        assert_eq!(upstream_requests.load(Ordering::SeqCst), 1);

        // 2. 紧接上一段继续请求：直接从缓存后缀 + 上游续拉，不需要重新拉 0..8192。
        let response = client
            .get(&local_url)
            .header(reqwest::header::RANGE, "bytes=8192-16383")
            .send()
            .unwrap();
        assert_eq!(response.status().as_u16(), 206);
        assert_eq!(response.bytes().unwrap().as_ref(), &data[8192..16384]);
        assert_eq!(upstream_requests.load(Ordering::SeqCst), 2);

        // 3. 已缓存区间完全命中：不再访问上游。
        let response = client
            .get(&local_url)
            .header(reqwest::header::RANGE, "bytes=0-16383")
            .send()
            .unwrap();
        assert_eq!(response.status().as_u16(), 206);
        assert_eq!(
            response.headers().get("content-range").unwrap().to_str().unwrap(),
            "bytes 0-16383/65536"
        );
        assert_eq!(response.bytes().unwrap().as_ref(), &data[..16384]);
        assert_eq!(upstream_requests.load(Ordering::SeqCst), 2);

        // 3.5 下载复用：当前只缓存了 16KB 前缀，复制到下载 .part 应从 16KB 继续续传。
        let partial_dest = temp_dir.join("partial-download.part");
        let state = cache
            .restore_cached_prefix(&source_url, &partial_dest, 0)
            .expect("restore partial");
        assert_eq!(state.total, Some(65536));
        assert_eq!(state.cached_prefix, 16384);
        assert_eq!(fs::read(&partial_dest).unwrap().as_slice(), &data[..16384]);
        assert!(
            cache
                .restore_cached_prefix(&source_url, &partial_dest, 20000)
                .is_some()
        );
        assert_eq!(fs::read(&partial_dest).unwrap().len(), 16384);

        // 4. 无 Range 请求：缓存前缀 + 上游余下部分，继续补全缓存。
        let response = client.get(&local_url).send().unwrap();
        assert_eq!(response.status().as_u16(), 200);
        assert_eq!(response.bytes().unwrap().as_ref(), &data[..]);
        assert_eq!(upstream_requests.load(Ordering::SeqCst), 3);

        // 4.5 缓存完整后下载：直接复制成品，不需要任何网络请求。
        let full_dest = temp_dir.join("full-download.part");
        let state = cache
            .restore_cached_prefix(&source_url, &full_dest, 0)
            .expect("restore complete");
        assert_eq!(state.total, Some(65536));
        assert_eq!(state.cached_prefix, 65536);
        assert_eq!(fs::read(&full_dest).unwrap().as_slice(), &data[..]);

        // 4.8 源站重新签发地址（auth_key / rk 变化）：仍命中同一完整缓存，不重新走网络。
        let rotated_url = format!(
            "{}/video.mp4?seasonId=58311&rk=new&auth_key=new",
            upstream.base_url
        );
        let rotated_local_url = cache
            .register_url(&rotated_url, &[])
            .expect("register rotated url");
        let response = client
            .get(&rotated_local_url)
            .header(reqwest::header::RANGE, "bytes=0-1023")
            .send()
            .unwrap();
        assert_eq!(response.status().as_u16(), 206);
        assert_eq!(response.bytes().unwrap().as_ref(), &data[..1024]);
        assert_eq!(upstream_requests.load(Ordering::SeqCst), 3);
        let rotated_dest = temp_dir.join("rotated-download.part");
        let state = cache
            .restore_cached_prefix(&rotated_url, &rotated_dest, 0)
            .expect("restore rotated complete");
        assert_eq!(state.cached_prefix, 65536);
        assert_eq!(fs::read(&rotated_dest).unwrap().as_slice(), &data[..]);

        // 5. 模拟宿主重启：新实例从磁盘 meta 命中完整缓存，不再访问上游。
        let restarted = Arc::new(Mp4Cache::new(cache_root, Arc::clone(&prefs)));
        let restarted_holder: Arc<Mutex<Option<Arc<Mp4Cache>>>> =
            Arc::new(Mutex::new(Some(Arc::clone(&restarted))));
        let handler_holder = Arc::clone(&restarted_holder);
        let local2 = spawn_server(move |request: tiny_http::Request| {
            let path = request.url().to_string();
            let key = path
                .strip_prefix("/mp4/")
                .unwrap_or("")
                .split('?')
                .next()
                .unwrap_or("")
                .to_string();
            let cache = handler_holder.lock().unwrap().clone().expect("cache alive");
            let _ = cache.handle(request, &key);
        });
        restarted.set_base_url(local2.base_url.clone());
        let restarted_source_url = format!(
            "{}/video.mp4?rk=restart&auth_key=restart&seasonId=58311",
            upstream.base_url
        );
        let restarted_url = restarted
            .register_url(&restarted_source_url, &[])
            .expect("register restarted");
        let response = client
            .get(&restarted_url)
            .header(reqwest::header::RANGE, "bytes=1000-1999")
            .send()
            .unwrap();
        assert_eq!(response.status().as_u16(), 206);
        assert_eq!(response.bytes().unwrap().as_ref(), &data[1000..2000]);
        assert_eq!(upstream_requests.load(Ordering::SeqCst), 3);

        drop(local_holder);
        drop(local);
        drop(local2);
        drop(upstream);
        let _ = fs::remove_dir_all(&temp_dir);
    }
}
