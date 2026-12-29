//! 插件独立窗口：从侧栏把插件弹出为独立 Tauri 窗口，并可“缩回”主窗口。
//!
//! - 每个 `(key, page)` 对应唯一窗口 label（`plugin-window-<hash>`），重复点击只聚焦已有窗口；
//! - 窗口使用无边框透明窗口，前端 `views/plugin-window/index.vue` 绘制标题栏、背景与视频洞；
//! - 创建/聚焦时通知主窗口停掉本地插件播放，避免两个窗口争用同一个 mpv 实例；
//! - 窗口销毁时由 `player::release_window_player` 释放绑定到该窗口的 mpv 实例。

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};

/// 独立插件窗口 `(key, page)` 信息：返回给主窗口用于显示「已在独立窗口显示」占位。
#[derive(Clone, serde::Serialize)]
pub struct PluginWindowInfo {
    pub key: String,
    pub page: String,
}

fn open_windows() -> &'static Mutex<HashMap<String, PluginWindowInfo>> {
    static OPEN_WINDOWS: OnceLock<Mutex<HashMap<String, PluginWindowInfo>>> = OnceLock::new();
    OPEN_WINDOWS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn remember_window(label: &str, key: &str, page: &str) {
    let mut guard = open_windows().lock().unwrap_or_else(|e| e.into_inner());
    guard.insert(
        label.to_string(),
        PluginWindowInfo {
            key: key.to_string(),
            page: page.to_string(),
        },
    );
}

fn forget_window(label: &str) -> Option<PluginWindowInfo> {
    let mut guard = open_windows().lock().unwrap_or_else(|e| e.into_inner());
    guard.remove(label)
}

/// 由 (key, page) 生成稳定的窗口 label：只含 `[a-z0-9-]`，并带前缀供 capability 通配。
fn plugin_window_label(key: &str, page: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in key
        .as_bytes()
        .iter()
        .copied()
        .chain(std::iter::once(0u8))
        .chain(page.as_bytes().iter().copied())
    {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("plugin-window-{hash:016x}")
}

fn encode_segment(value: &str) -> String {
    let mut out = String::new();
    for &byte in value.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn sanitize_title(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "VBox 插件".to_string();
    }
    trimmed.chars().take(80).collect()
}

/// 打开（或聚焦已有）独立的插件开发文档窗口。
#[tauri::command]
pub async fn open_plugin_docs_window(app: AppHandle) -> Result<(), String> {
    let label = "vbox-plugin-docs";
    if let Some(window) = app.get_webview_window(label) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        return Ok(());
    }
    let window = WebviewWindowBuilder::new(
        &app,
        label,
        WebviewUrl::App("index.html#/plugin-docs-window".into()),
    )
    .title("VBox 插件开发文档")
    .inner_size(1080.0, 760.0)
    .min_inner_size(640.0, 480.0)
    .center()
    .build()
    .map_err(|err| format!("创建插件开发文档窗口失败: {err}"))?;
    let _ = window.set_focus();
    crate::logs::push("info", "打开插件开发文档窗口");
    Ok(())
}

/// 打开（或聚焦已有）插件独立窗口。
/// 注意必须是 async 命令：同步命令在主线程执行，直接 build 新 WebView2 窗口会卡死主线程。
#[tauri::command]
pub async fn plugin_window_open(
    app: AppHandle,
    key: String,
    page: String,
    title: String,
) -> Result<(), String> {
    let key = key.trim();
    if key.is_empty() {
        return Err("缺少插件标识".to_string());
    }
    let page = page.trim().to_string();
    let label = plugin_window_label(key, &page);
    if let Some(window) = app.get_webview_window(&label) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        remember_window(&label, key, &page);
        // 对已存在的窗口再次点击侧栏弹窗按钮时也通知主窗让出播放器。
        let _ = app.emit_to(
            "main",
            "plugin-window-opened",
            serde_json::json!({ "key": key, "page": page }),
        );
        return Ok(());
    }

    let path = if page.is_empty() {
        format!("index.html#/plugin-window/{}", encode_segment(key))
    } else {
        format!(
            "index.html#/plugin-window/{}/{}",
            encode_segment(key),
            encode_segment(&page)
        )
    };
    let route_path = path.clone();
    let window_title = sanitize_title(&title);
    let window = WebviewWindowBuilder::new(&app, &label, WebviewUrl::App(path.into()))
        .title(&window_title)
        .inner_size(1120.0, 760.0)
        .min_inner_size(560.0, 420.0)
        .decorations(false)
        .transparent(true)
        .shadow(true)
        .center()
        .build()
        .map_err(|err| format!("创建插件独立窗口失败: {err}"))?;
    let _ = window.set_focus();
    remember_window(&label, &key, &page);

    crate::logs::push(
        "info",
        format!("打开插件独立窗口: {label} ({route_path})"),
    );
    let handle = app.clone();
    let label_for_event = label.clone();
    window.on_window_event(move |event| match event {
        tauri::WindowEvent::CloseRequested { .. } => {
            crate::logs::push(
                "info",
                format!("插件独立窗口收到关闭请求: {label_for_event}"),
            );
        }
        tauri::WindowEvent::Destroyed => {
            crate::logs::push(
                "info",
                format!("插件独立窗口已销毁: {label_for_event}"),
            );
            crate::player::release_window_player(&handle, &label_for_event);
            if let Some(store) = handle.try_state::<crate::app_plugins::ExtStore>() {
                store.close_window_sessions(&label_for_event);
            }
            if let Some(info) = forget_window(&label_for_event) {
                let _ = handle.emit_to("main", "plugin-window-closed", info);
            }
        }
        _ => {}
    });

    // 通知主窗口：新插件窗口已打开，主窗内正在播放的同一/其它插件应停下。
    let _ = app.emit_to(
        "main",
        "plugin-window-opened",
        serde_json::json!({ "key": key, "page": page }),
    );
    Ok(())
}

/// 列出当前已打开的插件独立窗口（主窗口初始化时同步占位状态）。
#[tauri::command]
pub fn plugin_window_list() -> Vec<PluginWindowInfo> {
    let guard = open_windows().lock().unwrap_or_else(|e| e.into_inner());
    let mut list: Vec<PluginWindowInfo> = guard.values().cloned().collect();
    list.sort_by(|a, b| a.key.cmp(&b.key).then_with(|| a.page.cmp(&b.page)));
    list
}

/// 从主窗口关闭对应插件独立窗口（占位页「缩回弹窗」按钮），关闭后由 Destroyed 事件恢复主窗内容。
#[tauri::command]
pub fn plugin_window_close(app: AppHandle, key: String, page: String) -> Result<(), String> {
    let key = key.trim();
    if key.is_empty() {
        return Err("缺少插件标识".to_string());
    }
    let label = plugin_window_label(key, page.trim());
    if let Some(window) = app.get_webview_window(&label) {
        window
            .close()
            .map_err(|err| format!("关闭插件独立窗口失败: {err}"))?;
    }
    Ok(())
}

/// 缩回主窗口：恢复并聚焦主窗口，通知主窗跳转到对应插件页面；
/// 调用方随后关闭插件窗口自身。
#[tauri::command]
pub fn plugin_window_retract(app: AppHandle, key: String, page: String) -> Result<(), String> {
    if let Some(main) = app.get_webview_window("main") {
        let _ = main.unminimize();
        let _ = main.show();
        let _ = main.set_focus();
        let _ = app.emit_to(
            "main",
            "plugin-window-retract",
            serde_json::json!({ "key": key, "page": page }),
        );
    }
    Ok(())
}
