// VBox 桌面端 Tauri 应用主体
mod app_update;
mod app_plugins;
mod capture;
mod commands;
mod commands_cloud;
mod commands_pan;
mod danmaku;
mod download;
mod embedded_tools;
mod enhance;
mod favorites;
mod ffmpeg_prefs;
mod history;
mod hls_proxy;
mod hls_util;
mod local_server;
mod logs;
mod media_crypto;
mod mp4_cache;
#[cfg(target_os = "macos")]
mod macos_video;
mod menu;
mod network_prefs;
mod pan_credentials;
mod playback_cache;
mod player;
mod plugin_window;
mod player_host;
mod player_prefs;
mod plugins;
mod progress;
mod runtime_manager;
mod search_prefs;
mod site_ui;
mod source_health;
mod subtitle_online;
mod vod_cache;
mod window_effect;

use tauri::Manager;

/// Windows GUI 进程启动控制台程序（docker / ffmpeg / curl 等）时隐藏新控制台窗口。
#[cfg(windows)]
pub(crate) fn hide_console(cmd: &mut std::process::Command) {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
}

#[cfg(not(windows))]
pub(crate) fn hide_console(_cmd: &mut std::process::Command) {}

/// 调试构建下的无界面抓包自检：`VBOX_SNIFF_PROBE=<播放页 URL>` 启动后，
/// 创建一个隐藏 WebView 跑完整的抓包链路，把结果打到 stderr 然后退出。
///
/// 用途：在没有 UI 交互的环境（CI/远程/锁屏）验证嗅探链路，例如：
/// `VBOX_SNIFF_PROBE=https://play.hhuus.com/play/xxx target/debug/vbox-desktop.exe`
///
/// 仅 `debug_assertions` 生效，发布构建里不存在这段逻辑。
#[cfg(debug_assertions)]
fn maybe_run_sniff_probe(app: tauri::AppHandle) {
    let Ok(url) = std::env::var("VBOX_SNIFF_PROBE") else {
        return;
    };
    let timeout_ms = std::env::var("VBOX_SNIFF_PROBE_TIMEOUT_MS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(25_000);
    eprintln!("[probe] start sniff: {url} (timeout {timeout_ms}ms)");
    tauri::async_runtime::spawn(async move {
        let sink = vbox_core::progress::ProgressSink::new(std::sync::Arc::new(
            |event: vbox_core::progress::ProgressEvent| {
                eprintln!("[probe] {} {} {}", event.phase, event.status, event.title);
            },
        ));
        let result =
            capture::sniff_async(&app, &url, Default::default(), None, timeout_ms, &sink).await;
        match result {
            Ok(play) => {
                eprintln!("[probe] OK url={}", play.url);
                eprintln!("[probe] headers={:?}", play.headers);
                eprintln!("[probe] trace={:#?}", play.trace);
            }
            Err(err) => eprintln!("[probe] FAIL {err}"),
        }
        app.exit(0);
    });
}

/// `VBOX_TEST_VIDEO=/absolute/path.mp4`：打开最近一条观看历史对应的详情页，
/// 再用内嵌播放器播这个文件。macOS 上是贴在播放洞里的 macvk 子窗口。
///
/// 文件不要放在 `target/` 根目录：`scripts/clean-artifacts.mjs` 会在每次 `tauri dev`
/// 启动时把那里的杂项删掉。环境变量指向的文件不存在时，改用 `/tmp/vbox-test-playback.mp4`。
#[cfg(debug_assertions)]
fn schedule_test_video(app: tauri::AppHandle) {
    let Ok(requested) = std::env::var("VBOX_TEST_VIDEO") else {
        return;
    };
    let requested = requested.trim().to_string();
    if requested.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(1200));
        let path = if std::path::Path::new(&requested).is_file() {
            requested
        } else {
            let fallback = "/tmp/vbox-test-playback.mp4".to_string();
            if std::path::Path::new(&fallback).is_file() {
                eprintln!("[vbox] 测试视频不在 {requested}，改用 {fallback}");
                fallback
            } else {
                eprintln!("[vbox] 测试视频不存在: {requested}");
                return;
            }
        };
        eprintln!("[vbox] 测试视频: {path}");
        open_last_detail(&app);
        // 详情页会自己起播上次的片子。等窗格挂上之后再换成测试文件，并在被盖掉时重试。
        std::thread::sleep(std::time::Duration::from_millis(4000));
        for attempt in 1..=8 {
            if test_video_holding(&app, &path) {
                std::thread::sleep(std::time::Duration::from_millis(3000));
                if test_video_holding(&app, &path) {
                    if let Some(state) = test_snapshot(&app) {
                        let player = app.state::<player::PlayerHub>().player();
                        let hint = player
                            .as_ref()
                            .and_then(|player| player.property_string("target-colorspace-hint"))
                            .unwrap_or_default();
                        let context = player
                            .as_ref()
                            .and_then(|player| player.property_string("current-gpu-context"))
                            .filter(|value| !value.is_empty())
                            .or_else(|| {
                                player
                                    .as_ref()
                                    .and_then(|player| player.property_string("gpu-context"))
                            })
                            .unwrap_or_default();
                        eprintln!(
                            "[vbox] 测试视频已在详情页内嵌播放 status={} size={}x{} dur={:.1}s ready={} hwdec={} gamma={} primaries={} peak={:.2} hint={} context={}",
                            state.status,
                            state.width,
                            state.height,
                            state.duration_sec,
                            state.video_ready,
                            if state.hwdec_current.is_empty() {
                                "未知"
                            } else {
                                state.hwdec_current.as_str()
                            },
                            if state.video_gamma.is_empty() {
                                "未知"
                            } else {
                                state.video_gamma.as_str()
                            },
                            if state.video_primaries.is_empty() {
                                "未知"
                            } else {
                                state.video_primaries.as_str()
                            },
                            state.video_sig_peak,
                            if hint.is_empty() {
                                "未知"
                            } else {
                                hint.as_str()
                            },
                            if context.is_empty() {
                                "未知"
                            } else {
                                context.as_str()
                            },
                        );
                    }
                    return;
                }
            }
            let result = tauri::async_runtime::block_on(player::player_open_main(
                app.clone(),
                path.clone(),
                None,
                Some(0.0),
                None,
                Some(true),
                None,
            ));
            if let Err(err) = result {
                eprintln!("[vbox] 测试视频第 {attempt} 次打开失败: {err}");
            } else if let Some(player) = app.state::<player::PlayerHub>().player() {
                if let Err(err) = player.set_loop_file(true) {
                    eprintln!("[vbox] 测试视频循环播放设置失败: {err}");
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(2000));
        }
        if let Some(state) = test_snapshot(&app) {
            eprintln!(
                "[vbox] 测试视频没有留在详情页 status={} size={}x{} url={} error={}",
                state.status, state.width, state.height, state.url, state.error
            );
        } else {
            eprintln!("[vbox] 测试视频没有在详情页内嵌播放器里出画");
        }
    });
}

#[cfg(debug_assertions)]
fn test_snapshot(app: &tauri::AppHandle) -> Option<vbox_player::PlayerSnapshot> {
    app.state::<player::PlayerHub>()
        .player()
        .map(|player| player.snapshot())
}

#[cfg(debug_assertions)]
fn test_video_holding(app: &tauri::AppHandle, path: &str) -> bool {
    let Some(state) = test_snapshot(app) else {
        return false;
    };
    let file_name = std::path::Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(path);
    matches!(state.status.as_str(), "playing" | "paused" | "buffering")
        && state.width > 0
        && state.video_ready
        && state.error.is_empty()
        && state.url.contains(file_name)
}

/// 切到最近一条观看历史的详情页，让测试画面落在详情页播放器窗格里。
#[cfg(debug_assertions)]
fn open_last_detail(app: &tauri::AppHandle) {
    let item = app
        .try_state::<history::HistoryStore>()
        .and_then(|store| store.list().ok())
        .and_then(|items| items.into_iter().next());
    let Some(item) = item else {
        eprintln!("[vbox] 没有观看历史，测试视频仍在主窗口内嵌播放，但详情页窗格可能还没挂上");
        return;
    };
    if item.site_key.is_empty() || item.id.is_empty() {
        return;
    }
    let site = serde_json::to_string(&item.site_key).unwrap_or_else(|_| "\"\"".to_string());
    let id = serde_json::to_string(&item.id).unwrap_or_else(|_| "\"\"".to_string());
    let script = format!(
        "window.location.hash = '#/history/detail/' + encodeURIComponent({site}) + '/' + encodeURIComponent({id})"
    );
    let Some(window) = app.get_webview_window("main") else {
        eprintln!("[vbox] 主窗口还没创建，无法打开详情页");
        return;
    };
    match window.eval(&script) {
        Ok(()) => eprintln!(
            "[vbox] 已打开详情页: {}（{} / {}）",
            item.name, item.site_key, item.id
        ),
        Err(err) => eprintln!("[vbox] 打开详情页失败: {err}"),
    }
}

pub fn run() {
    let player_hub = player::PlayerHub::default();

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .manage(player_hub)
        // 站点配置中心（JVM UI 桥）会话表：站点 → 常驻宿主会话
        .manage(site_ui::SiteUiState::default())
        .setup(|app| {
            let data_dir = app
                .path()
                .app_data_dir()
                .unwrap_or_else(|_| std::path::PathBuf::from("."));
            let _ = std::fs::create_dir_all(&data_dir);
            // JVM 在线安装目录：极简包安装后无需重启即可在 locate() 中找到
            vbox_jvm::set_managed_root(Some(data_dir.join("runtime").join("jvm")));
            // drpy 运行缓存落在应用数据目录：沙箱 / 只读 HOME 下系统临时目录不可写。
            vbox_core::node::set_drpy_root(Some(data_dir.join("drpy")));

            // 网络代理设置最先加载并注入 vbox_core 全局配置：后续 AppState（云盘搜索）、
            // 下载 worker、HLS 代理等新建的 HTTP 客户端都会按该模式出网。
            let network_store = network_prefs::NetworkPrefsStore::new(&data_dir);
            let network_prefs = network_store.load();
            network_prefs::apply_to_core(&network_prefs);
            app.manage(network_store);

            let state = commands::AppState::new(data_dir.clone());

            // 下载库先建：HLS 边下边播的缓存目录挂在下载缓存下（<下载目录>/cache/hls），
            // 这样用户清理下载缓存时能一并清掉。
            let document_dir = app.path().document_dir().ok();
            let download_store = download::DownloadStore::new(&data_dir, document_dir);

            // 播放缓存保留策略：<app_data_dir>/playback-cache.json（大小上限 / 保留天数，
            // 0 = 不限制）。缓存跨重启保留，启动/会话结束/设置变更时按策略清理。
            let playback_cache =
                std::sync::Arc::new(playback_cache::PlaybackCacheStore::new(&data_dir));

            // HLS 本地代理：真正边下边播（mpv 播 127.0.0.1，按需拉段 + 落盘复用）；
            // 缓存目录跨重启保留，由保留策略控制清理。
            let hls_proxy = std::sync::Arc::new(hls_proxy::HlsProxy::new(
                download_store.cache_dir().join("hls"),
                playback_cache.clone(),
            ));
            // 普通直连 MP4 等渐进式媒体的磁盘缓存：同样挂在下载缓存目录下，
            // 复用播放缓存保留策略（<下载目录>/cache/mp4，跨重启保留）。
            let mp4_cache = std::sync::Arc::new(mp4_cache::Mp4Cache::new(
                download_store.cache_dir().join("mp4"),
                playback_cache.clone(),
            ));
            // 应用型插件：<app_data_dir>/extensions/<id>/（静态 HTML 站点 + plugin.json），
            // 数据目录 extensions-data/，启用状态与安装来源 extensions.json。
            // 先创建 store 并把它会话表句柄交给本地服务，之后再将 store 托管进 Tauri。
            let ext_store = app_plugins::ExtStore::new(&data_dir);
            let ext_runtime = ext_store.runtime();

            // 本地 /file、/proxy、/hls 服务（等价 TVBox 9978 的最小集合 + HLS 代理）
            match local_server::start_with_plugins(
                data_dir.join("clan"),
                hls_proxy.clone(),
                mp4_cache.clone(),
                ext_runtime,
            ) {
                Ok(server) => {
                    if let Some(dev_base) = &server.dev_base_url {
                        ext_store.set_dev_host_base(dev_base.clone());
                    }
                    if let Ok(mut slot) = state.local_base.lock() {
                        *slot = Some(server.base_url.clone());
                    }
                    // 注入 core 侧：getProxy()/js2Proxy()/proxy:// 生成回环代理地址
                    vbox_core::proxy::set_local_base(Some(server.base_url.clone()));
                    eprintln!(
                        "[vbox] local server: {} (clan root: {})",
                        server.base_url,
                        data_dir.join("clan").display()
                    );
                    app.manage(server);
                }
                Err(err) => {
                    eprintln!("[vbox] local server 启动失败（clan:// 与 HLS 代理将不可用）: {err}");
                }
            }

            app.manage(state);
            app.manage(hls_proxy);
            app.manage(mp4_cache);
            app.manage(playback_cache);

            // 观看历史：SQLite 库落在 <app_data_dir>/history.db。
            // 打开失败时 HistoryStore 内部降级为「不可用」，相关命令返回错误而不是 panic。
            app.manage(history::HistoryStore::new(&data_dir));

            // 收藏：SQLite 库落在 <app_data_dir>/favorites.db（按 site_key + vod_id 唯一）。
            app.manage(favorites::FavoriteStore::new(&data_dir));

            // 播放设置：<app_data_dir>/player.json（硬解 / 上次音量 / 默认倍速），
            // 缺失或损坏时回退默认值，不影响播放。
            app.manage(player_prefs::PlayerPrefsStore::new(&data_dir));

            // 插件：<app_data_dir>/plugins/<id>/plugin.json（GLSL 着色器 / lavfi 滤镜），
            // 启用状态与顺序存在 <app_data_dir>/plugins.json；目录缺失时自动创建。
            app.manage(plugins::PluginStore::new(&data_dir));

            // 随包内置插件（Anime4K / ArtCNN / FSRCNNX / CAS / 滤镜等）都以普通插件形式分发：
            // 启动时安装/校正到插件目录，之后和用户插件一样扫描、校验、启用、选预设。
            let _ = plugins::install_bundled_plugin(app.handle());

            app.manage(ext_store);
            app_plugins::start_dev_watcher(app.handle().clone());

            // 搜索设置：<app_data_dir>/search.json（跨源搜索线程数），
            // 缺失或损坏时回退默认值（12 线程）。
            app.manage(search_prefs::SearchPrefsStore::new(&data_dir));

            // 源健康度：<app_data_dir>/source_health.db（站点/线路连续失败计数，
            // 供前端变灰、禁用与自动切源）。
            app.manage(source_health::SourceHealthStore::new(&data_dir));

            // 点播分类标签缓存：<app_data_dir>/vod-cache.json（按线路+站点分区，
            // 30 分钟内命中时跳过网络，首屏直接渲染旧分类）。
            app.manage(vod_cache::VodCacheStore::new(&data_dir));

            // 外部工具 ffmpeg：<app_data_dir>/ffmpeg.json（路径），启动时应用到全局解析。
            // 解析顺序：用户指定 → 已下载集成 → 随安装包集成 → VBOX_FFMPEG → PATH，
            // 所以发布包/一键集成后用户不需要自己安装 ffmpeg。
            let resource_dir = app.path().resource_dir().ok();
            app.manage(ffmpeg_prefs::FfmpegPrefsStore::new(&data_dir, resource_dir));

            // 随包 Python / Node 运行时（打包时可选内置）：注册给 vbox_core，
            // 让 .py spider / drpy 在「用户没装 Python/Node」时也能直接跑。
            embedded_tools::init(app.handle());

            // 下载：SQLite 库落在 <app_data_dir>/downloads.db；默认下载目录
            // = <系统文档目录>/VBox（没有文档目录时回退 <app_data_dir>/downloads）。
            // 后台工作线程在 setup 里就启动：重启后 queue 中未完成的任务会自动续传。
            app.manage(download_store.clone());
            download_store.start_worker(app.handle().clone());

            #[cfg(debug_assertions)]
            maybe_run_sniff_probe(app.handle().clone());

            // 调试用：VBOX_TEST_VIDEO=/path/to.mp4 时打开最近的详情页并内嵌播放该文件。
            #[cfg(debug_assertions)]
            schedule_test_video(app.handle().clone());

            // 调试用：启动即打开独立日志窗口（VBOX_LOG_WINDOW_PROBE=1）
            #[cfg(debug_assertions)]
            if std::env::var_os("VBOX_LOG_WINDOW_PROBE").is_some() {
                if let Err(err) = logs::open_log_window(app.handle().clone()) {
                    eprintln!("[probe] open log window failed: {err}");
                }
            }
            // 窗口背景材质（仅 Windows）：读取持久化偏好，在窗口首次显示前只应用一次，
            // 避免运行中重复 clear/apply 导致 DWM 不刷新（亚克力偶发失效的根因）。
            // 失败（旧系统 / 远程桌面）时静默回退为不透明外壳。
            let window_backdrop = window_effect::WindowBackdrop::load(&data_dir);
            let backdrop_applied = app
                .get_webview_window("main")
                .map(|window| {
                    window_effect::apply(&window, window_backdrop.mode(), window_backdrop.dark())
                })
                .unwrap_or(false);
            window_backdrop.set_applied(backdrop_applied);
            app.manage(window_backdrop);

            // 兜底：窗口以 `visible: false` 创建，首屏绘制后由前端 `show()`；
            // 若前端始终加载失败，8 秒后强制显示，避免只有进程没有窗口。
            if let Some(window) = app.get_webview_window("main") {
                let fallback = window.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_secs(8));
                    if !fallback.is_visible().unwrap_or(true) {
                        let _ = fallback.show();
                    }
                });
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            window_effect::window_backdrop,
            window_effect::window_backdrop_mode,
            window_effect::window_save_backdrop,
            window_effect::window_set_backdrop,
            window_effect::window_set_backdrop_dark,
            window_effect::window_restart_app,
            // 应用更新：检查 / 后台下载 / 跨启动安装
            app_update::update_cached,
            app_update::update_check,
            app_update::update_download,
            app_update::update_install,
            commands::get_subscriptions,
            commands::get_enabled,
            commands::update_subscription,
            commands::export_subscriptions,
            commands::import_subscriptions,
            commands::subscription_prefs,
            commands::set_subscription_refresh,
            commands::get_loaded,
            commands::add_subscription,
            commands::remove_subscription,
            commands::get_addresses,
            commands::set_enabled,
            commands::restore_enabled,
            commands::reload_enabled,
            commands::load_config,
            commands::list_categories,
            commands::list_categories_cached,
            commands::list_videos,
            commands::get_detail,
            // 列表按钮条目的动作执行（TVBox action 语义，仅 type3 / jar 蜘蛛源）
            commands::run_action,
            commands::search,
            commands::search_page,
            commands::cancel_search,
            commands::jvm_prewarm,
            commands::jvm_prepare,
            commands::local_media_url,
            commands::local_base,
            commands::resolve,
            commands::list_parses,
            commands::set_default_parse,
            commands::cancel_parse,
            commands::jvm_status,
            commands::jvm_clear_cache,
            commands::jvm_convert_progress,
            commands::jvm_prepare_progress,
            commands::telemetry_status,
            commands::telemetry_export,
            commands::telemetry_issue_url,
            commands::telemetry_clear,
            commands::python_status,
            commands::set_python_path,
            commands::refresh_python_status,
            commands::node_status,
            commands::set_node_path,
            commands::refresh_node_status,
            commands::network_log,
            commands::network_clear,
            network_prefs::network_prefs,
            network_prefs::network_set_prefs,
            network_prefs::github_proxy_test,
            logs::logs_recent,
            logs::logs_clear,
            logs::logs_export,
            logs::open_log_window,
            commands::douban_home,
            commands::douban_home_cached,
            commands::douban_detail,
            commands::sniff,
            commands::live_sources,
            commands::live_groups,
            commands::live_epg,
            commands::play,
            commands::player_control,
            history::history_list,
            history::history_upsert,
            history::history_remove,
            history::history_clear,
            history::history_settings,
            history::history_set_settings,
            favorites::favorite_list,
            favorites::favorite_add,
            favorites::favorite_remove,
            favorites::favorite_check,
            download::download_list,
            download::download_start,
            download::download_control,
            download::download_remove,
            download::download_settings,
            download::download_set_dir,
            download::download_set_auto_save,
            download::download_set_network,
            download::download_set_auto_save_policy,
            download::download_pick_dir,
            download::download_open_dir,
            download::download_open_file_location,
            download::download_local_file,
            download::download_storage_status,
            download::download_cleanup_parts,
            download::download_cleanup_completed,
            player::player_open,
            player::player_window_open,
            player::player_window_take,
            player::player_window_close,
            player::player_close,
            player::player_save_current,
            player::player_save_pause,
            player::player_save_resume,
            player::player_arm_autosave,
            player::player_play,
            player::player_replay,
            player::player_pause,
            player::player_toggle_pause,
            player::player_seek,
            player::player_seek_relative,
            player::player_set_volume,
            player::player_set_mute,
            player::player_set_rate,
            player::player_set_enhance,
            plugins::plugin_overview,
            plugins::plugin_rescan,
            plugins::plugin_set_enabled,
            plugins::plugin_set_order,
            plugins::plugin_set_preset,
            plugins::plugin_set_session_filters,
            plugins::plugin_clear_session_filters,
            plugins::plugin_open_dir,
            plugins::plugin_open_url,
            app_plugins::ext_overview,
            app_plugins::ext_cancel,
            app_plugins::ext_pick_package,
            app_plugins::ext_inspect_archive,
            app_plugins::ext_download,
            app_plugins::ext_commit,
            app_plugins::ext_repo_refresh,
            app_plugins::ext_repo_add,
            app_plugins::ext_repo_remove,
            app_plugins::ext_set_enabled,
            app_plugins::ext_set_show_r18,
            app_plugins::ext_set_plugin_settings,
            app_plugins::ext_dev_set_plugin_settings,
            app_plugins::ext_uninstall,
            app_plugins::ext_open_dir,
            app_plugins::ext_session_open,
            app_plugins::ext_session_close,
            plugin_window::open_plugin_docs_window,
            plugin_window::plugin_window_open,
            plugin_window::plugin_window_retract,
            plugin_window::plugin_window_list,
            plugin_window::plugin_window_close,
            player::player_bind_window,
            app_plugins::ext_dev_overview,
            app_plugins::ext_dev_pick_dir,
            app_plugins::ext_pick_files,
            app_plugins::ext_dev_pick_dirs,
            app_plugins::ext_dev_open,
            app_plugins::ext_dev_set_server,
            app_plugins::ext_dev_set_enabled,
            app_plugins::ext_dev_refresh,
            app_plugins::ext_dev_close,
            app_plugins::ext_net_request,
            app_plugins::ext_storage_get,
            app_plugins::ext_storage_set,
            app_plugins::ext_storage_remove,
            app_plugins::ext_storage_clear,
            app_plugins::ext_storage_keys,
            app_plugins::ext_cache_get,
            app_plugins::ext_cache_set,
            app_plugins::ext_cache_remove,
            app_plugins::ext_cache_clear,
            app_plugins::ext_cache_keys,
            app_plugins::ext_media_stream,
            app_plugins::ext_media_stream_release,
            app_plugins::ext_auth_status,
            app_plugins::ext_auth_logout,
            app_plugins::ext_auth_get_token,
            app_plugins::ext_auth_open_login,
            player::player_set_audio_track,
            player::player_set_subtitle_track,
            player::player_add_subtitle,
            player::player_pick_subtitle,
            danmaku::danmaku_fetch,
            subtitle_online::subtitle_sources,
            subtitle_online::subtitle_search,
            subtitle_online::subtitle_download,
            player::player_set_rect,
            player::player_set_fit,
            player::player_prefetch_media,
            player::player_set_visible,
            player::player_set_chrome_overlay,
            player::player_drag_window,
            player::player_state,
            player_host::player_stage_state,
            player_host::player_window_set_mode,
            player_host::player_window_settle,
            player_host::player_stage_release_ack,
            player_prefs::player_prefs,
            player_prefs::player_set_prefs,
            playback_cache::playback_cache_prefs,
            playback_cache::playback_cache_set_prefs,
            playback_cache::playback_cache_status,
            playback_cache::playback_cache_clear,
            playback_cache::playback_cache_list,
            playback_cache::playback_cache_play,
            playback_cache::playback_cache_lookup,
            playback_cache::playback_cache_remove,
            playback_cache::playback_cache_download,
            search_prefs::search_prefs,
            search_prefs::search_set_prefs,
            source_health::source_health_list,
            source_health::source_health_record,
            source_health::source_health_reset,
            source_health::source_health_reset_all,
            source_health::source_health_code_stats,
            source_health::source_health_recent_events,
            source_health::source_health_daily,
            ffmpeg_prefs::ffmpeg_status,
            ffmpeg_prefs::ffmpeg_set_path,
            ffmpeg_prefs::ffmpeg_provision,
            ffmpeg_prefs::ffmpeg_pick,
            ffmpeg_prefs::ffmpeg_open_download,
            runtime_manager::runtime_catalog,
            runtime_manager::runtime_install,
            runtime_manager::runtime_uninstall,
            // W13：网盘账号登录（协议登录 + 网页兜底 + 账号管理）
            commands_cloud::cloud_search,
            commands_cloud::cloud_check_links,
            commands_cloud::cloud_hot_searches,
            commands_cloud::cloud_source_status,
            commands_cloud::cloud_source_set,
            commands_cloud::cloud_source_test,
            commands_cloud::cloud_sources_priority,
            commands_cloud::cloud_sources_priority_set,
            commands_cloud::cloud_pansou_env,
            commands_cloud::cloud_sources_config_set,
            commands_cloud::cloud_sources_update,
            commands_cloud::drive_list,
            commands_cloud::drive_download,
            commands_cloud::cloud_resolve_play,
            commands_pan::login_start,
            commands_pan::login_poll,
            commands_pan::login_cancel,
            commands_pan::login_manual,
            commands_pan::accounts_list,
            commands_pan::credentials_list,
            commands_pan::account_remove,
            commands_pan::credentials_clear,
            commands_pan::credentials_verify,
            commands_pan::login_providers,
            commands_pan::open_web_login,
            // 站点配置中心（JVM UI 桥）：把 jar 蜘蛛的 Android 弹窗搬到桌面
            site_ui::site_ui_open,
            site_ui::site_ui_action,
            site_ui::site_ui_events,
            site_ui::site_ui_click,
            site_ui::site_ui_fill,
            site_ui::site_ui_submit,
            site_ui::site_ui_close,
            site_ui::site_ui_dismiss,
        ])
        .build(tauri::generate_context!())
        .expect("启动 VBox 失败")
        .run(|app, event| {
            // 退出应用前记住用户最后一次调节的音量（下次启动恢复）。
            // 关闭播放页时 player_close 已经写回一次，这里覆盖「播放中直接退出应用」的情况。
            if matches!(event, tauri::RunEvent::Exit) {
                player::remember_volume(app);
                // 退出前把 JVM 宿主池全部关掉，否则池里被 Arc 持有的 java 子进程会残留。
                vbox_core::spider::catvod::jvm::shutdown_all();
                // 站点配置中心的会话宿主也要一起关。
                site_ui::shutdown_all(app);
            }
        });
}
