//! 弹幕：按播放地址 / 标题拉取 B 站弹幕并生成 ASS 字幕，交给 mpv 作为外挂字幕加载。
//!
//! 前端在播放开始 / 切集（且弹幕开关为开）时调用 `danmaku_fetch`，拿到本地 ASS 路径后
//! 复用 `player_add_subtitle` 进入 mpv。缓存目录与在线字幕同根（`<cache>/danmaku`），
//! 便于统一清理。

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use tauri::{AppHandle, Manager};

/// ASS 缓存有效期：同一集 7 天内直接复用，不发网络请求。
const DANMAKU_TTL: Duration = Duration::from_secs(7 * 24 * 3600);
/// 负缓存（没找到 / 拉取失败）有效期：避免每次切窗口都重试并弹同样的错误。
const DANMAKU_MISS_TTL: Duration = Duration::from_secs(10 * 60);

/// 拉取弹幕并生成 ASS，返回本地文件路径（None = 当前视频没有找到弹幕）。
#[tauri::command]
pub async fn danmaku_fetch(
    app: AppHandle,
    url: Option<String>,
    title: Option<String>,
) -> Result<Option<String>, String> {
    let dir = danmaku_cache_dir(&app);
    let page_url = url.unwrap_or_default();
    let title = title.unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || -> Result<Option<String>, String> {
        let key = cache_key(&page_url, &title);
        let ass_path = dir.join(format!("danmaku-{key}.ass"));
        let miss_path = dir.join(format!("danmaku-{key}.miss"));

        // 1) 命中缓存：独立窗口 / 收回内嵌 / 切集回来都不再重复拉取。
        if is_fresh(&ass_path, DANMAKU_TTL) {
            return Ok(Some(ass_path.to_string_lossy().to_string()));
        }
        if is_fresh(&miss_path, DANMAKU_MISS_TTL) {
            return Ok(None);
        }

        let fetched = vbox_core::danmaku::fetch_bilibili(&page_url);
        let mut items = match fetched {
            Ok(items) => items,
            Err(err) => {
                // 网络/风控失败：写负缓存，短时间内部不再重试、不再重复弹错误。
                mark_miss(&miss_path);
                return Err(err.to_string());
            }
        };
        if items.is_empty() && !title.trim().is_empty() {
            match vbox_core::danmaku::fetch_by_title(&title) {
                Ok(found) => items = found,
                Err(err) => {
                    mark_miss(&miss_path);
                    return Err(err.to_string());
                }
            }
        }
        if items.is_empty() {
            mark_miss(&miss_path);
            return Ok(None);
        }
        let ass = vbox_core::danmaku::to_ass(&items, 1920, 1080);
        std::fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
        std::fs::write(&ass_path, ass).map_err(|err| err.to_string())?;
        let _ = std::fs::remove_file(&miss_path);
        Ok(Some(ass_path.to_string_lossy().to_string()))
    })
    .await
    .map_err(|err| format!("弹幕任务失败: {err}"))?
}

/// 缓存文件是否在有效期内（不存在 / 读取失败都视为未命中）。
fn is_fresh(path: &std::path::Path, ttl: Duration) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    let Ok(modified) = meta.modified() else {
        return false;
    };
    SystemTime::now()
        .duration_since(modified)
        .map(|age| age <= ttl)
        .unwrap_or(false)
}

/// 写负缓存标记（失败忽略：不影响本次返回）。
fn mark_miss(path: &std::path::Path) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, b"");
}

/// 弹幕缓存目录：`<下载目录>/cache/danmaku`（与在线字幕同根）。
fn danmaku_cache_dir(app: &AppHandle) -> PathBuf {
    if let Some(store) = app.try_state::<crate::download::DownloadStore>() {
        return store.cache_dir().join("danmaku");
    }
    app.path()
        .app_cache_dir()
        .map(|dir| dir.join("danmaku"))
        .unwrap_or_else(|_| std::env::temp_dir().join("vbox-danmaku"))
}

/// 用「标题」生成稳定的缓存文件名。
///
/// 不能带播放地址：HLS 走本地代理后地址每次会话都不同，用它做键会导致
/// 每次弹窗 / 小窗 / 收回内嵌都重新拉一遍弹幕（还会重复弹出同一错误）。
fn cache_key(url: &str, title: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    let trimmed = title.trim();
    if trimmed.is_empty() {
        url.hash(&mut hasher);
    } else {
        "title:".hash(&mut hasher);
        trimmed.hash(&mut hasher);
    }
    format!("{:016x}", hasher.finish())
}
