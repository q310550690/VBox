// 后端调用封装：通过 Tauri 的 invoke 调用 Rust 命令
// 命令名 / 参数一一对应 src-tauri/src/commands.rs 中的 #[tauri::command]
// 契约（2026-10 二期）：LoadedConfig 含 sourceUrl（合集入口）；set_enabled 支持 sourceUrl/lineUrl；
//                      restore_enabled 恢复上次线路；直播 = live_sources / live_groups / live_epg
import { invoke } from '@tauri-apps/api/core'
import type {
  AddResult,
  AppPluginOverview,
  AppPluginPreview,
  AppPluginRepoOverview,
  ExtCacheEntry,
  ExtCacheSetOptions,
  ExtDevSessionInfo,
  ExtFilePickOptions,
  ExtNetResponse,
  ExtPickedFile,
  ExtSessionInfo,
  ExtStorageResult,
  CachePlay,
  CachedEpisode,
  Category,
  ConfigInspection,
  DownloadAction,
  DanmakuRawItem,
  DownloadCleanupResult,
  DownloadFileInfo,
  DownloadSettings,
  DownloadStorageStatus,
  ImportResult,
  SourceHealth,
  SubscriptionPrefs,
  WindowBackdropMode,
  DownloadStartPayload,
  DownloadTask,
  DoubanHome,
  EpgProgramRaw,
  FavoriteItem,
  FfmpegStatus,
  HistoryItem,
  HistorySettings,
  LiveGroup,
  LiveSource,
  LoadedConfig,
  LogEntry,
  GithubProxyTestResult,
  NetworkEvent,
  NetworkMode,
  NetworkPrefs,
  NodeStatus,
  OnlineSubtitle,
  Parser,
  PlaybackCachePrefs,
  PlaybackCacheStatus,
  PlaybackPrefs,
  PlayResult,
  PlayerState,
  PluginOverview,
  PluginWindowInfo,
  PythonStatus,
  RuntimeCatalogItem,
  RuntimeId,
  JvmConvertSnapshot,
  JvmPrepareReport,
  JvmPrepareSnapshot,
  JvmStatus,
  TelemetryStatus,
  SearchHit,
  SearchPageResult,
  SearchPrefs,
  SearchScope,
  SubtitleSource,
  Subscription,
  VideoDetail,
  VideoItem,
} from '@/types'

/* ---------------- 命令参数 ---------------- */

/** resolve：站点 + 线路 flag + 剧集 url/id + 指定解析器 */
export interface ResolveParams {
  site: string
  /** 播放线路组名（EpisodeGroup.group，即 vod_play_from 的一条） */
  flag?: string
  /** 剧集原始地址 */
  url?: string
  /** 剧集 id（url 缺省时后端会用 id 兜底） */
  id?: string
  /** 指定解析器名称；缺省用后端默认解析器 */
  parseName?: string
  /**
   * 本次解析的请求 id（前端生成）。
   * 后端按此 id 推送 `parse-progress` 事件，也用它匹配 `cancel_parse`。
   */
  requestId?: string
}

/** search：scope=current 时用 site，scope=all 时忽略 site */
export interface SearchParams {
  site?: string
  keyword: string
  scope?: SearchScope
}

/** sniff：WebView 抓包 */
export interface SniffParams {
  url: string
  headers?: Record<string, string>
  /** 嗅探自动点击脚本：`包含子串;JS` */
  click?: string
  timeoutMs?: number
  /** 与 resolve 同一次解析的请求 id（后端据此继续推送 parse-progress） */
  requestId?: string
}

/* ---------------- 订阅管理 ---------------- */

// 读取当前订阅列表
export function getSubscriptions() {
  return invoke<Subscription[]>('get_subscriptions')
}
// 读取当前启用的线路 url（未启用为 null）
export function getEnabled() {
  return invoke<string | null>('get_enabled')
}
// 读取当前已加载的配置（后端首次启动时可能为 null）
export function getLoaded() {
  return invoke<LoadedConfig | null>('get_loaded')
}
// 新增订阅（名称+链接均为必填）。首个订阅会自动启用并返回 loaded。
export function addSubscription(name: string, url: string) {
  return invoke<AddResult>('add_subscription', { name, url })
}
// 删除订阅，返回新列表
export function removeSubscription(url: string) {
  return invoke<Subscription[]>('remove_subscription', { url })
}
// 展开订阅：返回单仓/多仓（线路合集）与线路列表
export function getAddresses(name: string, url: string) {
  return invoke<ConfigInspection>('get_addresses', { name, url })
}
// 启用某个地址/线路。
// - 单配置：sourceUrl 省略，url 即配置地址
// - 线路合集：sourceUrl=合集入口，url=要激活的线路（lineUrl 可显式指定）
export function setEnabled(
  url: string,
  forceRefresh = false,
  sourceUrl?: string,
  lineUrl?: string,
) {
  return invoke<LoadedConfig>('set_enabled', { url, forceRefresh, sourceUrl, lineUrl })
}
// 恢复上次启用的线路（重启后保持多仓上下文）
export function restoreEnabled(forceRefresh = false) {
  return invoke<LoadedConfig>('restore_enabled', { forceRefresh })
}
// 重新加载当前启用线路（后端走 restore_enabled）
export function reloadEnabled(forceRefresh = false) {
  return invoke<LoadedConfig>('reload_enabled', { forceRefresh })
}

/* ---------------- 读取型命令（从当前 loaded 配置读） ---------------- */

// 列出某站点分类（force=true 跳过后端缓存，强制联网）
export function listCategories(site: string, force = false) {
  return invoke<Category[]>('list_categories', { site, force })
}
// 分类标签磁盘缓存（只读、不联网）：启动先用它渲染，再后台刷新
export function listCategoriesCached(site: string) {
  return invoke<Category[] | null>('list_categories_cached', { site })
}
// 列出某分类下的视频（分页）
export function listVideos(site: string, category: string, page: number) {
  return invoke<VideoItem[]>('list_videos', { site, category, page })
}
// 执行列表「按钮」条目的动作（TVBox action 语义，仅 type3 / jar 蜘蛛源）
// 返回 spider 回执的原始 JSON 文本（可能为 null），前端解析 msg 后刷新列表
export function runAction(siteKey: string, action: string) {
  return invoke<string | null>('run_action', { siteKey, action })
}
// 获取影视详情（含多线路选集）
export function getDetail(site: string, id: string) {
  return invoke<VideoDetail>('get_detail', { site, id })
}
// 豆瓣首页：热播电影 / 剧集 / 综艺 / 动漫等集合 + 10 条轮播（含简介）
// force=true 跳过后端 10 分钟缓存（刷新按钮）
export function doubanHome(force = false) {
  return invoke<DoubanHome>('douban_home', { force })
}
// 豆瓣首页磁盘缓存（只读、不联网）：启动先用它渲染，再后台增量刷新
export function doubanHomeCached() {
  return invoke<DoubanHome | null>('douban_home_cached')
}
// 搜索：scope=current 单站 / scope=all 全部站点并发（后端 60 条上限、8s 超时）
export function search(params: SearchParams) {
  return invoke<SearchHit[]>('search', {
    site: params.site,
    keyword: params.keyword,
    scope: params.scope ?? 'current',
  })
}
// 分页搜索：首次检索结果在 Rust 侧缓存 5 分钟，翻页只切片，不再重复打站点
export function searchPage(params: SearchParams & { page?: number; pageSize?: number }) {
  return invoke<SearchPageResult>('search_page', {
    site: params.site,
    keyword: params.keyword,
    scope: params.scope ?? 'current',
    page: params.page,
    pageSize: params.pageSize,
  })
}
// 取消正在进行的跨源搜索：离开搜索页/进入详情时调用，停止派发剩余站点。
export function cancelSearch() {
  return invoke<void>('cancel_search')
}

// 预热 JVM 宿主：把 10–15s 的宿主冷启动藏到 App 启动阶段，第一次搜索直接走热路径。
// 返回预热成功的站点 key 列表（按配置顺序，最多 VBOX_JVM_PREWARM_HOSTS 个）。
export function jvmPrewarm() {
  return invoke<string[]>('jvm_prewarm')
}
// 订阅准备：下载/转换 jar、安装加固壳载荷、把宿主拉进池（与配置加载后的自动任务同一流程）。
export function jvmPrepare() {
  return invoke<JvmPrepareReport>('jvm_prepare')
}
// 订阅准备进度（设置页在准备期间轮询；没有任务时返回上次结果）。
export function jvmPrepareProgress() {
  return invoke<JvmPrepareSnapshot>('jvm_prepare_progress')
}
// 搜索设置（跨源搜索线程数）
export function searchPrefs() {
  return invoke<SearchPrefs>('search_prefs')
}
// 保存搜索设置，返回生效后的值
export function searchSetPrefs(prefs: SearchPrefs) {
  return invoke<SearchPrefs>('search_set_prefs', { prefs })
}

/* ---------------- 网络代理 ---------------- */

// 读取网络代理设置（含系统代理探测结果）
export function networkPrefs() {
  return invoke<NetworkPrefs>('network_prefs')
}
// 保存网络代理设置并立即应用；返回生效后的完整视图
export function networkSetPrefs(
  mode: NetworkMode,
  customProxy: string,
  githubProxy: boolean,
  githubMirror: string,
) {
  return invoke<NetworkPrefs>('network_set_prefs', {
    mode,
    customProxy,
    githubProxy,
    githubMirror,
  })
}
// 测试全部内置 GitHub 国内代理线路（延迟与下载速度）
export function githubProxyTest() {
  return invoke<GithubProxyTestResult[]>('github_proxy_test')
}
// 播放解析：站点 + flag + 剧集 url/id + 指定解析器 → PlayResult
export function resolve(params: ResolveParams) {
  return invoke<PlayResult>('resolve', {
    site: params.site,
    flag: params.flag,
    url: params.url,
    id: params.id,
    parseName: params.parseName,
    // 进度事件（parse-progress）与取消（cancel_parse）都按这个 id 关联
    requestId: params.requestId,
  })
}

/* ---------------- 解析器 ---------------- */

// 当前配置里的解析器列表
export function listParses() {
  return invoke<Parser[]>('list_parses')
}
// 设置后端默认解析器（resolve 未显式传 parseName 时使用）
export function setDefaultParse(name: string) {
  return invoke<void>('set_default_parse', { name })
}

/* ---------------- 抓包 / 调试 ---------------- */

// 媒体地址嗅探（桌面端隐藏 WebView 抓包）
export function sniff(params: SniffParams) {
  return invoke<PlayResult>('sniff', {
    url: params.url,
    headers: params.headers,
    click: params.click,
    timeoutMs: params.timeoutMs,
    requestId: params.requestId,
  })
}
// 取消本次解析/抓包（尽力而为：后端可能已拿到结果，返回值表示是否受理了取消）
export function cancelParse(requestId: string) {
  return invoke<boolean>('cancel_parse', { requestId })
}
// VBox 自身 HTTP 请求日志
export function networkLog(limit?: number) {
  return invoke<NetworkEvent[]>('network_log', { limit })
}
export function networkClear() {
  return invoke<void>('network_clear')
}

/* ---------------- 运行日志 ---------------- */

// 最近的运行日志（旧 → 新，最多 500 条）
export function logsRecent(limit?: number) {
  return invoke<LogEntry[]>('logs_recent', { limit })
}
export function logsClear() {
  return invoke<void>('logs_clear')
}
// 导出日志到文本文件；用户取消返回 null
export function logsExport(limit?: number) {
  return invoke<string | null>('logs_export', { limit })
}
// 打开独立的「运行日志」窗口（已打开则聚焦）
export function openLogWindow() {
  return invoke<void>('open_log_window')
}
// 打开独立的「插件开发文档」窗口（已打开则聚焦）
export function openPluginDocsWindow() {
  return invoke<void>('open_plugin_docs_window')
}

/* ---------------- 直播 ---------------- */

// 当前配置里的直播源列表
export function liveSources() {
  return invoke<LiveSource[]>('live_sources')
}
// 加载某个 lives 组的频道（type0 文本订阅 / type3 js）
export function liveGroups(index: number) {
  return invoke<LiveGroup[]>('live_groups', { index })
}
// 拉取并解析某个频道的 EPG（XMLTV；URL 模板由后端渲染）
export function liveEpg(params: { epgUrl: string; channel: string; date: string }) {
  return invoke<EpgProgramRaw[]>('live_epg', {
    epgUrl: params.epgUrl,
    channel: params.channel,
    date: params.date,
  })
}

/* ---------------- 播放器（libmpv 原生子窗口） ---------------- */

/** player_open：直链 + 请求头 + 起播位置（秒） */
export interface PlayerOpenParams {
  url: string
  headers?: Record<string, string>
  startSec?: number
  /** 剧集元信息：HLS 会话会写入播放缓存 manifest（缓存页/离线播放/历史命中） */
  mediaInfo?: DownloadFileInfo
  /** true = 不创建 HLS 代理（离线 m3u8 直接由本地服务提供） */
  forceDirect?: boolean
  /**
   * 按源解密密钥（base64）。供具备解密能力的插件/未来本地解密代理使用；
   * 宿主 mpv 不保证直接消费该字段，仅随播放源保留。
   */
  decryptKey?: string
}

// 把发起播放的窗口绑定为当前 Inline 渲染目标（主窗口 / 插件独立窗口）
export function playerBindWindow() {
  return invoke<void>('player_bind_window')
}

// 打开直链（后端会替换当前媒体）
export function playerOpen(params: PlayerOpenParams) {
  return invoke<void>('player_open', {
    url: params.url,
    headers: params.headers,
    startSec: params.startSec,
    mediaInfo: params.mediaInfo,
    forceDirect: params.forceDirect,
    decryptKey: params.decryptKey,
  })
}
// 关闭并释放播放器
export function playerClose() {
  return invoke<void>('player_close')
}
// 继续播放
export function playerPlay() {
  return invoke<void>('player_play')
}
// 重播当前媒体（EOF 后重新 loadfile；普通播放中也可用）
export function playerReplay() {
  return invoke<void>('player_replay')
}
// 暂停
export function playerPause() {
  return invoke<void>('player_pause')
}
// 切换播放/暂停，返回切换后是否 paused
export function playerTogglePause() {
  return invoke<boolean>('player_toggle_pause')
}
// 跳转到指定秒
export function playerSeek(sec: number) {
  return invoke<void>('player_seek', { sec })
}
// 音量 0-100
export function playerSetVolume(volume: number) {
  return invoke<void>('player_set_volume', { volume })
}
// 静音开关
export function playerSetMute(muted: boolean) {
  return invoke<void>('player_set_mute', { muted })
}
// 播放倍速
export function playerSetRate(rate: number) {
  return invoke<void>('player_set_rate', { rate })
}
// 画质增强（Anime4K 超分）：off / lite / standard / strong，返回实际生效值
export function playerSetEnhance(mode: string) {
  return invoke<string>('player_set_enhance', { mode })
}

/* ---------------- 插件（GLSL 着色器 / lavfi 滤镜） ---------------- */

/** 插件列表 + 持久化状态（不触发磁盘重扫） */
export function pluginOverview() {
  return invoke<PluginOverview>('plugin_overview')
}

/** 重新扫描插件目录（新增/删除/改 manifest 后调用） */
export function pluginRescan() {
  return invoke<PluginOverview>('plugin_rescan')
}

/** 启用/禁用插件；返回最新总览（顺序、错误状态一并刷新） */
export function pluginSetEnabled(id: string, enabled: boolean) {
  return invoke<PluginOverview>('plugin_set_enabled', { id, enabled })
}

/** 按给定顺序应用启用列表（不在列表里的启用插件排到末尾） */
export function pluginSetOrder(order: string[]) {
  return invoke<PluginOverview>('plugin_set_order', { order })
}

/** 选择多预设插件（多着色器包）的当前预设 */
export function pluginSetPreset(pluginId: string, preset: string) {
  return invoke<PluginOverview>('plugin_set_preset', { id: pluginId, preset })
}

/** 设置插件会话附加的滤镜包（不影响 VBox 全局滤镜配置） */
export function pluginSetSessionFilters(ids: string[], presets?: Record<string, string>) {
  return invoke<void>('plugin_set_session_filters', { ids, presets: presets ?? {} })
}

/** 清空插件会话附加的滤镜包 */
export function pluginClearSessionFilters() {
  return invoke<void>('plugin_clear_session_filters')
}

/** 在系统文件管理器里打开插件目录 */
export function pluginOpenDir() {
  return invoke<void>('plugin_open_dir')
}
// 在系统浏览器打开插件主页（后端只允许 http/https）
export function pluginOpenUrl(url: string) {
  return invoke<void>('plugin_open_url', { url })
}

/* ---------------- 应用型插件（HTML 应用） ---------------- */

/** 已安装应用插件列表（含启用状态与清单详情） */
export function extOverview() {
  return invoke<AppPluginOverview>('ext_overview')
}

/** 弹出文件选择框并校验本地 `.vboxpkg`，取消返回 null */
export function extPickPackage() {
  return invoke<AppPluginPreview | null>('ext_pick_package')
}

/** 从 HTTPS 直链下载插件包并校验（sha256 可选） */
export function extDownload(url: string, sha256?: string) {
  return invoke<AppPluginPreview>('ext_download', { url, sha256: sha256 || null })
}

/** 确认安装预览中的插件包 */
export function extCommit(token: string) {
  return invoke<AppPluginOverview>('ext_commit', { token })
}

/** 读取官方与自定义插件仓库索引，并合并已安装版本与可更新状态 */
export function extRepoRefresh() {
  return invoke<AppPluginRepoOverview>('ext_repo_refresh')
}

/** 添加自定义插件仓库（HTTPS 索引地址或 GitHub 仓库地址） */
export function extRepoAdd(url: string) {
  return invoke<void>('ext_repo_add', { url })
}

/** 移除自定义插件仓库 */
export function extRepoRemove(url: string) {
  return invoke<void>('ext_repo_remove', { url })
}

/** 取消预览并清理临时文件 */
export function extCancel(token: string) {
  return invoke<void>('ext_cancel', { token })
}

/** 启用 / 停用应用插件（停用保留数据） */
export function extSetEnabled(id: string, enabled: boolean) {
  return invoke<AppPluginOverview>('ext_set_enabled', { id, enabled })
}

/** 保存单个应用插件的独立设置（代理覆盖 + 权限启用状态） */
export function extSetPluginSettings(
  id: string,
  proxyMode: string,
  customProxy: string,
  disabledPermissions: string[],
) {
  return invoke<AppPluginOverview>('ext_set_plugin_settings', {
    id,
    proxyMode,
    customProxy,
    disabledPermissions,
  })
}

/** 保存单个开发插件的独立设置 */
export function extDevSetPluginSettings(
  key: string,
  proxyMode: string,
  customProxy: string,
  disabledPermissions: string[],
) {
  return invoke<ExtDevSessionInfo>('ext_dev_set_plugin_settings', {
    key,
    proxyMode,
    customProxy,
    disabledPermissions,
  })
}

/** 卸载应用插件（删除插件程序与数据） */
export function extUninstall(id: string) {
  return invoke<AppPluginOverview>('ext_uninstall', { id })
}

/** 在系统文件管理器里打开应用插件目录 */
export function extOpenDir() {
  return invoke<void>('ext_open_dir')
}

/** 打开插件运行时会话（分配本地服务令牌） */
export function extSessionOpen(key: string) {
  return invoke<ExtSessionInfo>('ext_session_open', { key })
}

/** 关闭插件运行时会话并释放其资源 */
export function extSessionClose(sid: string) {
  return invoke<void>('ext_session_close', { sid })
}

/** 在独立 Tauri 窗口中打开插件（已存在则聚焦） */
export function pluginWindowOpen(key: string, page: string, title: string) {
  return invoke<void>('plugin_window_open', { key, page, title })
}

/** 恢复主窗口并导航到该插件页面（由插件独立窗口标题栏“缩回”调用） */
export function pluginWindowRetract(key: string, page: string) {
  return invoke<void>('plugin_window_retract', { key, page })
}

/** 列出当前已打开的插件独立窗口 */
export function pluginWindowList() {
  return invoke<PluginWindowInfo[]>('plugin_window_list')
}

/** 关闭对应插件独立窗口（主窗口占位页「缩回弹窗」） */
export function pluginWindowClose(key: string, page: string) {
  return invoke<void>('plugin_window_close', { key, page })
}

/** 当前登记的开发插件列表 */
export function extDevOverview() {
  return invoke<ExtDevSessionInfo[]>('ext_dev_overview')
}

/** 选择本地目录（仅返回路径）；取消返回 null */
export function extDevPickDir() {
  return invoke<string | null>('ext_dev_pick_dir')
}

/** 选择本地目录（可多选），返回路径列表；取消返回空数组 */
export function extDevPickDirs() {
  return invoke<string[]>('ext_dev_pick_dirs')
}

/** 按路径登记或更新开发插件（目录内需要有 plugin.json；devServer 可覆盖清单 dev.url） */
export function extDevOpen(path: string, devServer?: string | null) {
  return invoke<ExtDevSessionInfo>('ext_dev_open', { path, devServer: devServer ?? null })
}

/** 修改指定开发插件的 dev server 地址（传空则回退清单 dev.url / 目录模式） */
export function extDevSetServer(key: string, devServer?: string | null) {
  return invoke<ExtDevSessionInfo>('ext_dev_set_server', {
    key,
    devServer: devServer ?? null,
  })
}

/** 启用 / 停用开发插件 */
export function extDevSetEnabled(key: string, enabled: boolean) {
  return invoke<ExtDevSessionInfo>('ext_dev_set_enabled', { key, enabled })
}

/** 重新读取开发插件目录中的清单与静态资源 */
export function extDevRefresh(key: string) {
  return invoke<ExtDevSessionInfo>('ext_dev_refresh', { key })
}

/** 移除开发插件登记（不删除磁盘文件） */
export function extDevClose(key: string) {
  return invoke<void>('ext_dev_close', { key })
}

/** 由宿主按插件 net 白名单代发 HTTP 请求 */
export function extNetRequest(sid: string, request: Record<string, unknown>) {
  return invoke<ExtNetResponse>('ext_net_request', { sid, request })
}

/** 读取插件私有存储 */
export function extStorageGet(sid: string, key: string) {
  return invoke<ExtStorageResult>('ext_storage_get', { sid, key })
}

/** 写入插件私有存储 */
export function extStorageSet(sid: string, key: string, value: unknown) {
  return invoke<void>('ext_storage_set', { sid, key, value })
}

/** 删除插件私有存储中的一个键 */
export function extStorageRemove(sid: string, key: string) {
  return invoke<void>('ext_storage_remove', { sid, key })
}

/** 清空插件私有存储 */
export function extStorageClear(sid: string) {
  return invoke<void>('ext_storage_clear', { sid })
}

/** 列出插件私有存储的全部键 */
export function extStorageKeys(sid: string) {
  return invoke<string[]>('ext_storage_keys', { sid })
}

/** 读取插件播放缓存（不存在或已过期返回 null） */
export function extCacheGet(sid: string, key: string) {
  return invoke<ExtCacheEntry | null>('ext_cache_get', { sid, key })
}

/** 写入插件播放缓存 */
export function extCacheSet(
  sid: string,
  key: string,
  value: unknown,
  options?: ExtCacheSetOptions,
) {
  return invoke<void>('ext_cache_set', {
    sid,
    key,
    value,
    ttlSec: options?.ttlSec ?? null,
    expiresAt: options?.expiresAt ?? null,
  })
}

/** 删除插件播放缓存中的一个键 */
export function extCacheRemove(sid: string, key: string) {
  return invoke<void>('ext_cache_remove', { sid, key })
}

/** 清空插件播放缓存 */
export function extCacheClear(sid: string) {
  return invoke<void>('ext_cache_clear', { sid })
}

/** 列出插件播放缓存中尚未过期的键 */
export function extCacheKeys(sid: string) {
  return invoke<string[]>('ext_cache_keys', { sid })
}

export interface ExtMediaStream {
  url: string
  sessionId: string
  expiresAt: number
}

/** 为插件签发带登录态的流代理地址 */
export function extMediaStream(sid: string, source: Record<string, unknown>) {
  return invoke<ExtMediaStream>('ext_media_stream', { sid, source })
}

/** 释放插件流令牌并关闭对应会话 */
export function extMediaStreamRelease(sid: string, token: string) {
  return invoke<void>('ext_media_stream_release', { sid, token })
}

// 打开原生文件选择框（插件统一文件选择）；取消返回空数组
export function extPickFiles(options?: ExtFilePickOptions) {
  return invoke<ExtPickedFile[]>('ext_pick_files', { options: options ?? {} })
}

/** 查询插件登录态（仅返回是否登录） */
export function extAuthStatus(sid: string) {
  return invoke<{ loggedIn: boolean }>('ext_auth_status', { sid })
}

/** 读取 openLogin 捕获的登录令牌（token 体系登录）；没有时返回 null */
export function extAuthGetToken(sid: string) {
  return invoke<string | null>('ext_auth_get_token', { sid })
}

/** 退出插件登录态（清空该插件的 Cookie 容器与登录令牌） */
export function extAuthLogout(sid: string) {
  return invoke<void>('ext_auth_logout', { sid })
}

/** 打开登录窗口，成功后把 Cookie / 令牌写入该插件容器；返回是否登录成功及可选令牌 */
export function extAuthOpenLogin(sid: string, options: Record<string, unknown>) {
  return invoke<{ success: boolean; token?: string }>('ext_auth_open_login', { sid, options })
}
// 上报视频区域矩形（物理像素，相对窗口客户区）
export function playerSetRect(rect: { x: number; y: number; width: number; height: number }) {
  return invoke<void>('player_set_rect', {
    x: rect.x,
    y: rect.y,
    width: rect.width,
    height: rect.height,
  })
}
// 预加载 CENC 加密播放源：后台下载到共享缓存，不打断当前播放
export function playerPrefetch(url: string, headers?: Record<string, string>, decryptKey?: string) {
  return invoke<boolean>('player_prefetch_media', { url, headers, decryptKey })
}
// 设置原生画面填充方式：contain（完整显示）/ cover（铺满并裁切）
export function playerSetFit(fit: 'contain' | 'cover') {
  return invoke<void>('player_set_fit', { fit })
}
// 显示/隐藏原生视频窗口
export function playerSetVisible(visible: boolean) {
  return invoke<void>('player_set_visible', { visible })
}
// 控制条弹层打开时补上 HDR 挖洞，避免菜单被裁切
export function playerSetChromeOverlay(open: boolean) {
  return invoke<void>('player_set_chrome_overlay', { open })
}
// 按住小窗任意位置拖动窗口
export function playerDragWindow() {
  return invoke<void>('player_drag_window')
}
// 读取当前播放器状态
export function playerState() {
  return invoke<PlayerState>('player_state')
}
// 切换音轨（id 为 mpv track id 字符串，'no' 表示关闭）
export function playerSetAudioTrack(id: string) {
  return invoke<void>('player_set_audio_track', { id })
}
// 切换字幕轨（id 为 mpv track id 字符串，'no' 表示关闭）
export function playerSetSubtitleTrack(id: string) {
  return invoke<void>('player_set_subtitle_track', { id })
}
// 加载外挂字幕（本地文件路径；后端会校验文件存在并自动选中新轨）
export function playerAddSubtitle(path: string) {
  return invoke<void>('player_add_subtitle', { path })
}
// 拉取弹幕（B 站）返回原始弹幕列表，由宿主弹幕叠加层用 danmaku 库渲染；无弹幕返回 null
export function danmakuFetch(url: string, title?: string) {
  return invoke<DanmakuRawItem[] | null>('danmaku_fetch', { url, title: title ?? null })
}
// 原生「选择字幕文件」对话框；取消返回 null
export function playerPickSubtitle() {
  return invoke<string | null>('player_pick_subtitle')
}
// 保存当前 HLS 代理会话为本地文件（边看边存），返回保存路径
// info 与后端 SavedFileInfo 对齐：站点 / 线路 / 影片 / 集，后端据此计算四级目录
export function playerSaveCurrent(info: DownloadFileInfo) {
  return invoke<string>('player_save_current', { info })
}
// 暂停 / 继续当前「保存本集」任务（返回状态是否切换成功）
export function playerSavePause() {
  return invoke<boolean>('player_save_pause')
}
export function playerSaveResume() {
  return invoke<boolean>('player_save_resume')
}
// FFmpeg 状态（路径解析 + -version 探测）
export function ffmpegStatus() {
  return invoke<FfmpegStatus>('ffmpeg_status')
}
// 保存 FFmpeg 路径（null/空串 = 自动），返回最新状态
export function ffmpegSetPath(path: string | null) {
  return invoke<FfmpegStatus>('ffmpeg_set_path', { path })
}
// 下载并集成 FFmpeg（后台执行；进度见 `ffmpeg-provision` 事件），返回最新状态
export function ffmpegProvision() {
  return invoke<FfmpegStatus>('ffmpeg_provision')
}
// 原生「选择 ffmpeg 可执行文件」对话框；取消返回 null
export function ffmpegPick() {
  return invoke<string | null>('ffmpeg_pick')
}
// 打开 ffmpeg 官方下载页
export function ffmpegOpenDownload() {
  return invoke<void>('ffmpeg_open_download')
}

/* ---------------- 可选运行时在线安装 ---------------- */

export function runtimeCatalog() {
  return invoke<RuntimeCatalogItem[]>('runtime_catalog')
}
export function runtimeInstall(id: RuntimeId) {
  return invoke<RuntimeCatalogItem[]>('runtime_install', { id })
}
export function runtimeUninstall(id: RuntimeId) {
  return invoke<RuntimeCatalogItem[]>('runtime_uninstall', { id })
}
// 「播放时自动保存」：把本集登记为 HLS 代理导出目标；返回 false 表示当前无 HLS 会话（应回退下载队列）
export function playerArmAutoSave(info: {
  siteKey: string
  siteName?: string
  line?: string
  vodId?: string
  epIndex?: number
  name: string
  epTitle?: string
  cover?: string
}) {
  return invoke<boolean>('player_arm_autosave', { info })
}
// 可用在线字幕源
export function subtitleSources() {
  return invoke<SubtitleSource[]>('subtitle_sources')
}
// 在线字幕搜索（page 从 1 开始）
export function subtitleSearch(source: string, query: string, page = 1) {
  return invoke<OnlineSubtitle[]>('subtitle_search', { source, query, page })
}
// 下载在线字幕到本地缓存，返回本地文件路径
export function subtitleDownload(source: string, id: string, name?: string) {
  return invoke<string>('subtitle_download', { source, id, name })
}
// 读取播放设置（硬解 / 默认倍速；volume 是上次退出时记住的音量）
export function playerPrefs() {
  return invoke<PlaybackPrefs>('player_prefs')
}
// 保存播放设置，返回生效后的值
export function playerSetPrefs(prefs: PlaybackPrefs) {
  return invoke<PlaybackPrefs>('player_set_prefs', { prefs })
}
// 播放缓存保留策略（大小上限 / 保留天数，0 = 不限制）
export function playbackCachePrefs() {
  return invoke<PlaybackCachePrefs>('playback_cache_prefs')
}
// 保存播放缓存策略（后端保存后立即按新策略清理一次），返回生效值
export function playbackCacheSetPrefs(prefs: PlaybackCachePrefs) {
  return invoke<PlaybackCachePrefs>('playback_cache_set_prefs', { prefs })
}
// 播放缓存当前占用 + 生效策略
export function playbackCacheStatus() {
  return invoke<PlaybackCacheStatus>('playback_cache_status')
}
// 清空播放缓存，返回清理后的状态
export function playbackCacheClear() {
  return invoke<PlaybackCacheStatus>('playback_cache_clear')
}
// 下载页「缓存」列表
export function playbackCacheList() {
  return invoke<CachedEpisode[]>('playback_cache_list')
}
// 播放缓存条目（完整缓存 -> 离线 m3u8；否则回退 source）
export function playbackCachePlay(id: string) {
  return invoke<CachePlay>('playback_cache_play', { id })
}
// 按剧集信息查缓存并返回播放信息（历史记录优先命中）
export function playbackCacheLookup(info: DownloadFileInfo) {
  return invoke<CachePlay | null>('playback_cache_lookup', { info })
}
// 从缓存离线导出/下载
export function playbackCacheDownload(id: string) {
  return invoke<DownloadTask>('playback_cache_download', { id })
}
// 删除缓存条目
export function playbackCacheRemove(id: string) {
  return invoke<void>('playback_cache_remove', { id })
}

/* ---------------- 收藏（SQLite） ---------------- */

// 读取全部收藏（createdAt 倒序）
export function favoriteList() {
  return invoke<FavoriteItem[]>('favorite_list')
}
// 新增/更新一条收藏，返回更新后的完整列表
export function favoriteAdd(item: FavoriteItem) {
  return invoke<FavoriteItem[]>('favorite_add', { item })
}
// 取消收藏（按站点 + 影片），返回更新后的完整列表
export function favoriteRemove(siteKey: string, vodId: string) {
  return invoke<FavoriteItem[]>('favorite_remove', { siteKey, vodId })
}
// 单条收藏状态
export function favoriteCheck(siteKey: string, vodId: string) {
  return invoke<boolean>('favorite_check', { siteKey, vodId })
}

/* ---------------- 观看历史（SQLite） ---------------- */
// 后端语义：每个「站点 + 影片」只保留一行（新集覆盖旧行），list / upsert / set_settings 后自动裁剪

// 读取全部历史（按 updatedAt 倒序；读取前后端按保留策略裁剪一次）
export function historyList() {
  return invoke<HistoryItem[]>('history_list')
}
// 写入/更新一条观看记录（按 siteKey + id 合并），返回更新后的完整列表
export function historyUpsert(item: HistoryItem) {
  return invoke<HistoryItem[]>('history_upsert', { item })
}
// 删除某条记录（按站点 + 影片，epIndex 不参与），返回更新后的完整列表
export function historyRemove(siteKey: string, id: string) {
  return invoke<HistoryItem[]>('history_remove', { siteKey, id })
}
// 清空历史（可选按来源清空），返回剩余列表
export function historyClear(source?: string) {
  return invoke<HistoryItem[]>('history_clear', { source: source || null })
}
// 读取保留策略：retentionDays=0 永久，maxItems=0 不限
export function historySettings() {
  return invoke<HistorySettings>('history_settings')
}
// 保存保留策略（保存后立即裁剪），返回生效后的策略
export function historySetSettings(retentionDays: number, maxItems: number) {
  return invoke<HistorySettings>('history_set_settings', { retentionDays, maxItems })
}

/* ---------------- 下载（Rust 下载引擎；事件 download-progress 载荷 = 单个 DownloadTask） ---------------- */

// 读取全部下载任务（createdAt 倒序）
export function downloadList() {
  return invoke<DownloadTask[]>('download_list')
}
// 新建下载任务：前端先解析出直链，再交给后端下载引擎
export function downloadStart(params: DownloadStartPayload) {
  return invoke<DownloadTask>('download_start', { params })
}
// 查询该集是否已有可用本地成品（completed 且文件仍存在）：详情 / 历史起播优先本地播放
export function downloadLocalFile(info: DownloadFileInfo) {
  return invoke<DownloadTask | null>('download_local_file', { info })
}
// 任务控制：pause / resume / cancel / retry，返回覆盖后的完整列表
export function downloadControl(id: string, action: DownloadAction) {
  return invoke<DownloadTask[]>('download_control', { id, action })
}
// 删除任务记录（removeFile=false 时保留已下载文件），返回覆盖后的完整列表
export function downloadRemove(id: string, removeFile = false) {
  return invoke<DownloadTask[]>('download_remove', { id, removeFile })
}
// 下载/缓存目录设置：dir 当前目录，defaultDir 系统默认（文档/VBox）
export function downloadSettings() {
  return invoke<DownloadSettings>('download_settings')
}
// 修改下载目录（后端会做可写性校验），返回生效后的设置
export function downloadSetDir(dir: string) {
  return invoke<DownloadSettings>('download_set_dir', { dir })
}
// 播放时自动保存开关；返回生效后的设置
export function downloadSetAutoSave(enabled: boolean) {
  return invoke<DownloadSettings>('download_set_auto_save', { enabled })
}
// 下载并发数 / 全局限速（KB/s，0=不限）；返回生效后的设置
export function downloadSetNetwork(concurrency: number, speedLimitKbps: number) {
  return invoke<DownloadSettings>('download_set_network', { concurrency, speedLimitKbps })
}
// 编辑订阅名称/链接（同步更新启用引用），返回最新订阅列表
export function updateSubscription(oldUrl: string, name: string, url: string) {
  return invoke<Subscription[]>('update_subscription', { oldUrl, name, url })
}
// 导出订阅到 JSON 文件；取消返回 null
export function exportSubscriptions() {
  return invoke<string | null>('export_subscriptions')
}
// 从 JSON 文件导入订阅；取消返回 null
export function importSubscriptions() {
  return invoke<ImportResult | null>('import_subscriptions')
}
// 订阅设置（定时刷新间隔）
export function subscriptionPrefs() {
  return invoke<SubscriptionPrefs>('subscription_prefs')
}
// 保存定时刷新间隔（分钟，0=关闭）
export function setSubscriptionRefresh(minutes: number) {
  return invoke<SubscriptionPrefs>('set_subscription_refresh', { minutes })
}
// 源健康度：列出站点/线路的连续失败记录
export function sourceHealthList() {
  return invoke<SourceHealth[]>('source_health_list')
}
// 源健康度：记录一次结果（前端记录解析/搜索等失败）
export function sourceHealthRecord(
  kind: string,
  key: string,
  label: string,
  ok: boolean,
  error?: string,
) {
  return invoke<SourceHealth>('source_health_record', { kind, key, label, ok, error })
}
// 源健康度：重置单个源（清零连续失败）
export function sourceHealthReset(kind: string, key: string) {
  return invoke<void>('source_health_reset', { kind, key })
}
// 源健康度：全部重置
export function sourceHealthResetAll() {
  return invoke<void>('source_health_reset_all')
}

// 源健康度：按 catvod 稳定码聚合失败（错误码分布）
export function sourceHealthCodeStats() {
  return invoke<import('@/types').ErrorCodeStat[]>('source_health_code_stats')
}
// 最近失败事件（倒序）
export function sourceHealthRecentEvents(limit = 20) {
  return invoke<import('@/types').ErrorEvent[]>('source_health_recent_events', { limit })
}
// 最近 N 天成败趋势
export function sourceHealthDaily(days = 7) {
  return invoke<import('@/types').DailyStat[]>('source_health_daily', { days })
}
// 自动保存任务策略：低优先级让路 / 单独限速；返回生效后的设置
export function downloadSetAutoSavePolicy(lowPriority: boolean, autoSaveLimitKbps: number) {
  return invoke<DownloadSettings>('download_set_auto_save_policy', { lowPriority, autoSaveLimitKbps })
}
// 原生「选择文件夹」对话框；用户取消返回 null
export function downloadPickDir() {
  return invoke<string | null>('download_pick_dir')
}
// 打开当前下载目录（资源管理器 / Finder）
export function downloadOpenDir() {
  return invoke<void>('download_open_dir')
}
// 打开某个任务文件所在位置（资源管理器 / Finder 中选中该文件）
export function downloadOpenFileLocation(id: string) {
  return invoke<void>('download_open_file_location', { id })
}
// 下载目录/缓存空间总览 + 磁盘余量
export function downloadStorageStatus() {
  return invoke<DownloadStorageStatus>('download_storage_status')
}
// 清理 .part 残留
export function downloadCleanupParts() {
  return invoke<DownloadCleanupResult>('download_cleanup_parts')
}
// 清理已完成下载（删除文件 + 记录）
export function downloadCleanupCompleted() {
  return invoke<DownloadCleanupResult>('download_cleanup_completed')
}

/* ---------------- Python 运行时 ---------------- */

// 当前 Python 解释器 + 常用依赖状态
export function pythonStatus() {
  return invoke<PythonStatus>('python_status')
}
// 保存解释器路径（空字符串=自动探测）并立即重新检测
export function setPythonPath(path?: string | null) {
  return invoke<PythonStatus>('set_python_path', { path: path || null })
}
// 清空探测缓存并重新检测（不修改已保存路径）
export function refreshPythonStatus() {
  return invoke<PythonStatus>('refresh_python_status')
}

/* ---------------- JVM（jar 蜘蛛）---------------- */

// 运行时状态 + 宿主池 + 覆盖口径
export function jvmStatus() {
  return invoke<JvmStatus>('jvm_status')
}
// 清理 dex 转换缓存（不含加固壳载荷），返回释放字节数
/** 正在进行的 dex→jar 转换进度（设置页轮询）。 */
export function jvmConvertProgress() {
  return invoke<JvmConvertSnapshot>('jvm_convert_progress')
}

export function jvmClearCache() {
  return invoke<number>('jvm_clear_cache')
}

/** 打开 JVM 宿主日志目录（logs/host-*.log 整份 stderr）。 */
export function jvmOpenLogs() {
  return invoke<string>('jvm_open_logs')
}

/* ---------------- 兼容性遥测（L1，本机 spool，默认不上传）---------------- */

export function telemetryStatus() {
  return invoke<TelemetryStatus>('telemetry_status')
}
// 导出诊断包（单 JSON），返回文件绝对路径
export function telemetryExport() {
  return invoke<string>('telemetry_export')
}
// 生成预填内容的 GitHub Issue 链接（浏览器打开即可反馈）
export function telemetryIssueUrl() {
  return invoke<string>('telemetry_issue_url')
}
// 清空本机 spool，返回释放字节数
export function telemetryClear() {
  return invoke<number>('telemetry_clear')
}

/* ---------------- Node / drpy 运行时 ---------------- */

// 当前 Node.js 解释器状态
export function nodeStatus() {
  return invoke<NodeStatus>('node_status')
}
// 保存 Node 路径（空字符串=自动探测）并立即重新检测
export function setNodePath(path?: string | null) {
  return invoke<NodeStatus>('set_node_path', { path: path || null })
}
// 清空 Node 探测缓存并重新检测（不修改已保存路径）
export function refreshNodeStatus() {
  return invoke<NodeStatus>('refresh_node_status')
}

/* ---------------- 窗口外观 ---------------- */

// 窗口是否已应用原生背景材质（Acrylic / Mica / Mica Art）
export function windowBackdrop() {
  return invoke<boolean>('window_backdrop')
}

// 当前持久化的窗口背景模式
export function windowBackdropMode() {
  return invoke<WindowBackdropMode>('window_backdrop_mode')
}

// 保存窗口背景偏好（不立即应用，重启后由后端 setup 统一应用）
export function windowSaveBackdrop(mode: WindowBackdropMode, dark?: boolean | null) {
  return invoke<boolean>('window_save_backdrop', { mode, dark: dark ?? null })
}

// 运行时应用窗口背景模式并持久化（启动后同步旧偏好 / 迁移兼容）
export function windowSetBackdrop(mode: WindowBackdropMode, dark?: boolean | null) {
  return invoke<boolean>('window_set_backdrop', { mode, dark: dark ?? null })
}

// 同步主题明暗到 Mica / Mica Art 的 DWM 深色属性
export function windowSetBackdropDark(dark: boolean) {
  return invoke<boolean>('window_set_backdrop_dark', { dark })
}

// 重启应用（切换原生窗口背景材质后重新创建窗口）
export function windowRestartApp() {
  return invoke<void>('window_restart_app')
}

/* ---------------- 本地媒体 ---------------- */

// 本地媒体 HTTP 地址（支持 Range，供 mpv 按需读取）
export function localMediaUrl(path: string) {
  return invoke<string>('local_media_url', { path })
}
// 本机 HTTP 服务基址（封面代理 / 文件读取等 URL 拼接用；未启动时为 null）
export function localBase() {
  return invoke<string | null>('local_base')
}

/* ---------------- 独立播放器窗口 ---------------- */

/** 独立播放器窗口的播放请求（Rust 建窗后由窗口页面取走） */
export interface PlayerWindowRequest {
  url: string
  headers?: Record<string, string>
  startSec?: number
  title?: string
  /** 剧名（顶部信息条 + 选集面板标题） */
  seriesName?: string
  /** 当前集文案（如「第 3 集」） */
  episodeLabel?: string
  /** 当前线路全部选集（窗口内选集面板直接使用） */
  episodes?: { title: string; url: string }[]
  /** 当前集序号（与 episodes 对应，-1 = 未选中） */
  activeEpisode?: number
  /** 封面地址（idle 态背景） */
  cover?: string
  /** 单片「播放时自动保存」开关当前状态 */
  autoSave?: boolean
  /** 剧集元信息（写播放缓存 manifest） */
  mediaInfo?: DownloadFileInfo
  /** true = 本地离线 m3u8，不再走 HLS 代理 */
  forceDirect?: boolean
  /** 冷启动入场矩形（屏幕物理像素）：窗口先出现在内嵌孔位，首帧就绪后再动画到目标形态 */
  originRect?: { x: number; y: number; width: number; height: number }
  /** 打开后落到哪个形态：window / pip / fullscreen；详情页「小窗播放」直接传 pip */
  stageMode?: 'window' | 'pip' | 'fullscreen'
}

/** 在独立窗口打开视频（窗口由 Rust 创建；窗口页面负责取请求并调用 player_open） */
export function playerWindowOpen(request: PlayerWindowRequest) {
  return invoke<void>('player_window_open', { request })
}

/** 独立播放器窗口的形态：普通 / PiP 小窗 / 全屏（同一个窗口，只改几何） */
export type StageMode = 'window' | 'pip' | 'fullscreen'

export interface StageState {
  mode: StageMode
  /** 收回后的保留策略（来自 player.json）：releaseOnHide / keep5m / always */
  retention: string
  hasWindow: boolean
}

/** 切换独立窗口形态（window / pip / fullscreen） */
export function playerWindowSetMode(mode: StageMode) {
  return invoke<StageMode>('player_window_set_mode', { mode })
}

/** 首帧就绪：结束「从内嵌孔位长出来」的入场动画，落到目标形态 */
export function playerWindowSettle() {
  return invoke<void>('player_window_settle')
}

/** 当前舞台窗口形态 + 保留策略 */
export function playerStageState() {
  return invoke<StageState>('player_stage_state')
}

/** 页面已完成卸载（撤下原生视频、停掉 rect 同步），后端可以安全销毁窗口 */
export function playerStageReleaseAck() {
  return invoke<void>('player_stage_release_ack')
}

/** 取走待播请求（播放器窗口页面加载后调用；取一次即清空） */
export function playerWindowTake() {
  return invoke<PlayerWindowRequest | null>('player_window_take')
}

/** 关闭独立播放器窗口并把渲染目标切回主窗口 */
export function playerWindowClose() {
  return invoke<void>('player_window_close')
}

/* ---------------- 豆瓣条目扩展（主创 / 剧照 / 影视信息） ---------------- */

export function doubanDetail(title: string, year?: string | null) {
  return invoke<import('@/types').DoubanSubjectDetail>('douban_detail', {
    title,
    year: year ?? null,
  })
}
