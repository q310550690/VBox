// ============================================================
// API 门面（frontend-design.md §8.3）
// 页面 / store 只 import 本文件：
//   - 订阅、点播、搜索、解析、抓包、直播、历史、下载：Tauri 桌面端真实调用 commands.rs / history / download 命令
//   - 浏览器预览（demoMode）：订阅/点播/搜索/直播走演示数据，历史/下载走 mock + localStorage
// 后端就绪后只需改本文件，页面零改动。
// ============================================================
import * as core from './core'
import { translateCatvodError } from '@/utils/catvodErrors'
import { matchesLibrarySource } from '@/utils/librarySource'
import type {
  AddResult,
  AppPluginInfo,
  AppPluginOverview,
  AppPluginPreview,
  AppPluginRepoOverview,
  ExtDevSessionInfo,
  ExtFilePickOptions,
  ExtNetResponse,
  ExtPickedFile,
  ExtSessionInfo,
  ExtCacheEntry,
  ExtCacheSetOptions,
  ExtStorageResult,
  CachePlay,
  CachedEpisode,
  Category,
  ConfigInspection,
  ConfigLine,
  DownloadAction,
  DanmakuRawItem,
  DownloadCleanupResult,
  DownloadFileInfo,
  DownloadSettings,
  DownloadStorageStatus,
  ImportResult,
  DailyStat,
  ErrorCodeStat,
  ErrorEvent,
  SourceHealth,
  SubscriptionPrefs,
  WindowBackdropMode,
  DownloadStartPayload,
  DownloadTask,
  DoubanHome,
  EpgProgram,
  EpgProgramRaw,
  FavoriteItem,
  HistoryItem,
  HistorySettings,
  FfmpegProvisionProgress,
  FfmpegStatus,
  JvmPrepareReport,
  LiveGroup,
  LiveSource,
  LoadedConfig,
  LogEntry,
  GithubMirrorInfo,
  GithubProxyTestResult,
  NetworkEvent,
  NetworkMode,
  NetworkPrefs,
  OnlineSubtitle,
  Parser,
  PlaybackCachePrefs,
  PlaybackCacheStatus,
  PlaybackPrefs,
  PlayResult,
  PlayerState,
  PluginOverview,
  PluginWindowInfo,
  RuntimeCatalogItem,
  RuntimeId,
  RuntimeProvisionProgress,
  SearchHit,
  SearchPageResult,
  SearchPrefs,
  SearchScope,
  SubtitleSource,
  Subscription,
  VideoDetail,
  VideoItem,
} from '@/types'
import {
  DEMO_CATEGORIES,
  DEMO_CONFIG,
  DEMO_ENABLED,
  DEMO_SITES,
  DEMO_SUBSCRIPTIONS,
  mockAddSubscription,
  mockAddressGroup,
  mockGetDetail,
  mockListCategories,
  mockListVideos,
  mockRemoveSubscription,
  mockResolve,
} from '@/mock/sites'
import { mockEpg, mockLiveChannels, mockLiveGroups } from '@/mock/live'
import { mockDoubanHome, mockDoubanDetail } from '@/mock/douban'
import {
  clearHistory,
  loadHistory,
  loadHistorySettings,
  removeHistory,
  saveHistory,
  saveHistorySettings,
  upsertHistory,
} from '@/mock/history'
import {
  loadDownloads,
  mockDownloadControl,
  mockDownloadRemove,
  mockDownloadStart,
  saveDownloads,
} from '@/mock/downloads'
import {
  addFavorite,
  isFavorite,
  loadFavorites,
  removeFavorite,
} from '@/mock/favorites'

/** 是否运行在 Tauri 窗口内（浏览器预览为 false） */
export const isTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window

/**
 * 桌面端是否显式要求 mock：
 * - `VITE_DEMO=1 pnpm tauri dev` / `pnpm tauri:mock`（推荐，启动时注入）
 * - 或 localhost 调试窗口里 `localStorage.setItem('vbox.demo', '1')` 后刷新
 */
function demoRequested(): boolean {
  if (typeof window === 'undefined') return false
  try {
    if (import.meta.env.VITE_DEMO === '1') return true
    return window.localStorage.getItem('vbox.demo') === '1'
  } catch {
    return false
  }
}

/** 演示模式：浏览器预览恒开启；Tauri 桌面端需显式开启（VITE_DEMO / localStorage） */
export const demoMode = !isTauri || demoRequested()

/** Tauri 窗口内的演示模式（桌面端 mock） */
export const demoInApp = demoMode && isTauri

/** 尚未由后端提供、当前只能 mock 的能力（页面据此显示「待接入 · 演示数据」） */
export const MOCK_CAPABILITIES = {
  search: false,
  live: false,
  history: false,
  downloads: false,
}

/** 统一把后端返回的字符串错误 / JS Error 转成可读文案 */
export function formatError(e: unknown): string {
  let raw: string
  if (typeof e === 'string') raw = e
  else if (e instanceof Error) raw = e.message
  else if (e && typeof e === 'object' && 'message' in e) {
    const msg = (e as { message?: unknown }).message
    raw = typeof msg === 'string' ? msg : String(e)
  } else raw = String(e)
  // 家族/源层抛出的稳定码 → 面向用户的标题/建议动作；无码时保留原文
  return translateCatvodError(raw) ?? raw
}

/* ---------------- 演示数据适配（只在本文件内使用） ---------------- */

/** 旧 mock 的地址组 → 新契约 ConfigInspection */
function demoInspection(url: string): ConfigInspection {
  const group = mockAddressGroup(url)
  return {
    kind: group.kind,
    lines: group.addresses.map((a): ConfigLine => ({ name: a.name, url: a.url })),
    cacheHit: false,
  }
}

/** 构造演示模式的 LoadedConfig（模拟后端单仓/多仓加载结果） */
function demoLoaded(url: string, sourceUrl?: string): LoadedConfig {
  const input = sourceUrl || DEMO_SUBSCRIPTIONS[0]?.url || url
  const inspection = demoInspection(input)
  const active = inspection.lines.find((line) => line.url === url) ?? inspection.lines[0]
  return {
    input,
    sourceUrl: input,
    requestUrl: input,
    activeLine: active?.url ?? url,
    kind: inspection.kind,
    lines: inspection.lines.map((line) => ({ ...line })),
    config: DEMO_CONFIG,
    format: 'plain',
    cacheHit: false,
  }
}

/** 演示搜索：按站点/全部站点过滤 mock 片单（不伪造真实跨站检索） */
function demoSearch(keyword: string, scope: SearchScope, site?: string): SearchHit[] {
  const kw = keyword.trim().toLowerCase()
  if (!kw) return []
  const targets =
    scope === 'all' ? DEMO_SITES : DEMO_SITES.filter((s) => s.key === site)
  const hits: SearchHit[] = []
  for (const target of targets) {
    for (const category of DEMO_CATEGORIES.map((c) => c.type_id)) {
      for (let page = 1; page <= 6; page += 1) {
        for (const item of mockListVideos(target.key, category, page)) {
          if (item.name.toLowerCase().includes(kw)) {
            hits.push({ ...item, siteKey: target.key, siteName: target.name })
          }
        }
      }
    }
  }
  return hits.slice(0, 120)
}

/* ---------------- 订阅管理 ---------------- */

export async function getSubscriptions(): Promise<Subscription[]> {
  if (demoMode) return DEMO_SUBSCRIPTIONS.map((s) => ({ ...s }))
  return core.getSubscriptions()
}

export async function getEnabled(): Promise<string | null> {
  if (demoMode) return DEMO_ENABLED
  return core.getEnabled()
}

export async function getLoaded(): Promise<LoadedConfig | null> {
  if (demoMode) return demoLoaded(DEMO_ENABLED)
  return core.getLoaded()
}

export async function addSubscription(name: string, url: string): Promise<AddResult> {
  if (!demoMode) return core.addSubscription(name, url)
  const res = mockAddSubscription(name, url)
  const active = res.enabled ?? ''
  return {
    subscriptions: res.subscriptions,
    enabled: res.enabled,
    loaded: active ? demoLoaded(active) : null,
    config: res.config,
  }
}

export async function removeSubscription(url: string): Promise<Subscription[]> {
  if (demoMode) return mockRemoveSubscription(url)
  return core.removeSubscription(url)
}

export async function getAddresses(name: string, url: string): Promise<ConfigInspection> {
  if (!demoMode) return core.getAddresses(name, url)
  const inspection = demoInspection(url)
  // 单仓时用订阅名作为地址名（与后端 get_addresses 行为一致）
  if (inspection.kind === 'single') {
    inspection.lines = inspection.lines.map((line) => ({ ...line, name: name || line.name }))
  }
  return inspection
}

export async function setEnabled(
  url: string,
  forceRefresh = false,
  sourceUrl?: string,
  lineUrl?: string,
): Promise<LoadedConfig> {
  if (demoMode) return demoLoaded(url, sourceUrl)
  return core.setEnabled(url, forceRefresh, sourceUrl, lineUrl)
}

/** 恢复上次启用的线路（重启后保持多仓 sourceUrl/activeLine） */
export async function restoreEnabled(forceRefresh = false): Promise<LoadedConfig> {
  if (demoMode) return demoLoaded(DEMO_ENABLED)
  return core.restoreEnabled(forceRefresh)
}

export async function reloadEnabled(forceRefresh = false): Promise<LoadedConfig> {
  if (demoMode) return demoLoaded(DEMO_ENABLED)
  return core.reloadEnabled(forceRefresh)
}

/* ---------------- 点播内容 ---------------- */

export async function listCategories(site: string, force = false): Promise<Category[]> {
  if (demoMode) return mockListCategories(site)
  return core.listCategories(site, force)
}

/** 分类标签磁盘缓存（只读、不联网）：启动先渲染，再后台刷新；演示模式无缓存返回 null */
export async function listCategoriesCached(site: string): Promise<Category[] | null> {
  if (demoMode) return null
  return core.listCategoriesCached(site)
}

export async function listVideos(site: string, category: string, page: number): Promise<VideoItem[]> {
  if (demoMode) return mockListVideos(site, category, page)
  return core.listVideos(site, category, page)
}

/** 执行列表「按钮」条目的动作（TVBox action 语义，仅 type3 / jar 蜘蛛源）。
 *  返回 spider 回执的原始 JSON 文本（可能为 null）；演示模式无宿主，直接返回空回执。 */
export async function runAction(siteKey: string, action: string): Promise<string | null> {
  if (demoMode) return null
  return core.runAction(siteKey, action)
}

export async function getDetail(site: string, id: string): Promise<VideoDetail> {
  if (demoMode) return mockGetDetail(site, id)
  return core.getDetail(site, id)
}

/* ---------------- 豆瓣首页（点播首页信息源） ---------------- */

/** 豆瓣首页数据：热门电影 / 热门剧集 / 热门综艺 / 热门动漫 / TOP250 等 + 10 条轮播。
 *  桌面端走 Rust `douban_home`（带 10 分钟缓存与图片代理）；浏览器预览用演示数据。 */
export async function doubanHome(force = false): Promise<DoubanHome> {
  if (demoMode) return mockDoubanHome(force)
  return core.doubanHome(force)
}

/** 豆瓣首页磁盘缓存（只读、不联网）：启动先渲染，再后台增量刷新；演示模式返回 null */
export async function doubanHomeCached(): Promise<DoubanHome | null> {
  if (demoMode) return null
  return core.doubanHomeCached()
}

/* ---------------- 搜索（Tauri 真实调用；demo 走 mock） ---------------- */

export async function searchVideos(
  keyword: string,
  opts: { site?: string; scope?: SearchScope } = {},
): Promise<SearchHit[]> {
  const kw = keyword.trim()
  if (!kw) return []
  const scope = opts.scope ?? 'current'
  if (demoMode) return demoSearch(kw, scope, opts.site)
  return core.search({ site: opts.site, keyword: kw, scope })
}

/** 分页搜索（后端 `search_page`）：首次检索缓存 5 分钟，翻页只切片 */
export async function searchPageVideos(
  keyword: string,
  opts: { site?: string; scope?: SearchScope; page?: number; pageSize?: number } = {},
): Promise<SearchPageResult> {
  const kw = keyword.trim()
  const page = Math.max(1, opts.page ?? 1)
  const pageSize = Math.min(200, Math.max(1, opts.pageSize ?? 60))
  if (!kw) return { items: [], total: 0, page, pageSize, hasMore: false }
  if (demoMode) {
    const all = demoSearch(kw, opts.scope ?? 'current', opts.site)
    const start = (page - 1) * pageSize
    return {
      items: all.slice(start, start + pageSize),
      total: all.length,
      page,
      pageSize,
      hasMore: start + pageSize < all.length,
    }
  }
  return core.searchPage({
    site: opts.site,
    keyword: kw,
    scope: opts.scope,
    page,
    pageSize,
  })
}

/** 取消跨源搜索的剩余站点（离开搜索页/进入详情时调用；demo/浏览器忽略） */
export function cancelSearch(): void {
  if (demoMode || !isTauri) return
  void core.cancelSearch().catch(() => {})
}

/** 预热 JVM 宿主：隐藏 10–15s 冷启动，让第一次搜索直接走热路径（幂等、失败静默） */
export async function jvmPrewarm(): Promise<string[]> {
  if (!isTauri) return []
  try {
    return await core.jvmPrewarm()
  } catch {
    return []
  }
}

/** 浏览器预览的搜索设置占位（真实值由桌面端 search.json 提供） */
const DEMO_SEARCH_PREFS_KEY = 'vbox.search.prefs'
const DEMO_DEFAULT_SEARCH_PREFS: SearchPrefs = { threads: 12 }

/** 读取搜索设置（跨源搜索线程数） */
export async function searchPrefs(): Promise<SearchPrefs> {
  if (!demoMode) return core.searchPrefs()
  try {
    const raw = localStorage.getItem(DEMO_SEARCH_PREFS_KEY)
    if (!raw) return { ...DEMO_DEFAULT_SEARCH_PREFS }
    const data = JSON.parse(raw) as Partial<SearchPrefs>
    return { ...DEMO_DEFAULT_SEARCH_PREFS, ...data }
  } catch {
    return { ...DEMO_DEFAULT_SEARCH_PREFS }
  }
}

/** 保存搜索设置，返回生效后的值（线程数归一化到 1-32） */
export async function searchSetPrefs(prefs: SearchPrefs): Promise<SearchPrefs> {
  const threads = Math.min(32, Math.max(1, Math.round(prefs.threads)))
  const next: SearchPrefs = { threads }
  if (demoMode) {
    try {
      localStorage.setItem(DEMO_SEARCH_PREFS_KEY, JSON.stringify(next))
    } catch {
      /* 忽略 */
    }
    return next
  }
  return core.searchSetPrefs(next)
}

/* ---------------- 网络代理 ---------------- */

const DEMO_NETWORK_PREFS_KEY = 'vbox.network.prefs'
const DEMO_GITHUB_MIRRORS: GithubMirrorInfo[] = [
  { id: 'gh-proxy', name: 'gh-proxy.com', prefix: 'https://gh-proxy.com/', note: '常用主站' },
  { id: 'ghfast', name: 'ghfast.top', prefix: 'https://ghfast.top/', note: '常用线路' },
  { id: 'ghproxy-net', name: 'ghproxy.net', prefix: 'https://ghproxy.net/', note: '备用线路' },
  { id: 'gh-proxy-org', name: 'gh-proxy.org', prefix: 'https://gh-proxy.org/', note: '备用线路' },
  { id: 'fastgit', name: 'fastgit.cc', prefix: 'https://fastgit.cc/', note: '备用线路' },
  {
    id: 'ghproxy-imciel',
    name: 'ghproxy.imciel.com',
    prefix: 'https://ghproxy.imciel.com/',
    note: '备用线路',
  },
]
const DEMO_NETWORK_MODES: NetworkMode[] = ['system', 'direct', 'custom']
const DEMO_DEFAULT_MIRROR = DEMO_GITHUB_MIRRORS[0].id

interface DemoNetworkState {
  mode: NetworkMode
  customProxy: string
  githubProxy: boolean
  githubMirror: string
}

/** 浏览器预览的代理地址归一化（与桌面端 http(s) 校验保持同口径） */
function normalizeDemoProxy(raw: string): string | null {
  const text = raw.trim()
  if (!text) return null
  const candidate = text.includes('://') ? text : `http://${text}`
  try {
    const url = new URL(candidate)
    if (url.protocol !== 'http:' && url.protocol !== 'https:') return null
    if (!url.hostname) return null
    return candidate.replace(/\/+$/, '')
  } catch {
    return null
  }
}

function demoMirrorId(id: unknown): string {
  return typeof id === 'string' && DEMO_GITHUB_MIRRORS.some((item) => item.id === id)
    ? id
    : DEMO_DEFAULT_MIRROR
}

function readDemoNetworkState(): DemoNetworkState {
  try {
    const raw = localStorage.getItem(DEMO_NETWORK_PREFS_KEY)
    if (!raw) return { mode: 'direct', customProxy: '', githubProxy: true, githubMirror: DEMO_DEFAULT_MIRROR }
    const data = JSON.parse(raw) as {
      mode?: string
      customProxy?: string
      githubProxy?: boolean
      githubMirror?: string
    }
    // 兼容旧版演示数据：mode=github → 系统代理 + 独立 GitHub 开关开启
    if (data.mode === 'github') {
      return {
        mode: 'system',
        customProxy: typeof data.customProxy === 'string' ? data.customProxy : '',
        githubProxy: data.githubProxy ?? true,
        githubMirror: demoMirrorId(data.githubMirror),
      }
    }
    const mode = DEMO_NETWORK_MODES.includes(data.mode as NetworkMode)
      ? (data.mode as NetworkMode)
      : 'direct'
    return {
      mode,
      customProxy: typeof data.customProxy === 'string' ? data.customProxy : '',
      githubProxy: typeof data.githubProxy === 'boolean' ? data.githubProxy : true,
      githubMirror: demoMirrorId(data.githubMirror),
    }
  } catch {
    return { mode: 'direct', customProxy: '', githubProxy: true, githubMirror: DEMO_DEFAULT_MIRROR }
  }
}

function demoNetworkPrefsView(state: DemoNetworkState): NetworkPrefs {
  return {
    mode: state.mode,
    customProxy: state.customProxy,
    githubProxy: state.githubProxy,
    githubMirror: state.githubMirror,
    systemProxy: null,
    activeProxy: state.mode === 'custom' ? state.customProxy : null,
    githubMirrors: DEMO_GITHUB_MIRRORS.map((item) => ({ ...item })),
  }
}

/** 读取网络代理设置（浏览器预览仅存 localStorage，仅用于展示设置项） */
export async function networkPrefs(): Promise<NetworkPrefs> {
  if (!demoMode) return core.networkPrefs()
  return demoNetworkPrefsView(readDemoNetworkState())
}

/** 保存网络代理设置并返回生效后的视图 */
export async function networkSetPrefs(input: {
  mode: NetworkMode
  customProxy: string
  githubProxy: boolean
  githubMirror: string
}): Promise<NetworkPrefs> {
  if (!demoMode) {
    return core.networkSetPrefs(
      input.mode,
      input.customProxy,
      input.githubProxy,
      input.githubMirror,
    )
  }
  const normalized = input.mode === 'custom' ? normalizeDemoProxy(input.customProxy) : null
  if (input.mode === 'custom' && !normalized) {
    throw new Error('自定义代理地址无效：请填写 http:// 或 https:// 代理（例如 http://127.0.0.1:7890）')
  }
  const saved: DemoNetworkState = {
    mode: input.mode,
    customProxy:
      normalized ??
      (input.customProxy.trim()
        ? (normalizeDemoProxy(input.customProxy) ?? input.customProxy.trim())
        : ''),
    githubProxy: input.githubProxy,
    githubMirror: demoMirrorId(input.githubMirror),
  }
  try {
    localStorage.setItem(DEMO_NETWORK_PREFS_KEY, JSON.stringify(saved))
  } catch {
    /* 忽略 */
  }
  return demoNetworkPrefsView(saved)
}

/** GitHub 国内代理测速（浏览器预览返回演示数据，桌面端真实测速） */
export async function githubProxyTest(): Promise<GithubProxyTestResult[]> {
  if (!demoMode) return core.githubProxyTest()
  await new Promise((resolve) => window.setTimeout(resolve, 900))
  return DEMO_GITHUB_MIRRORS.map((mirror, index) => ({
    id: mirror.id,
    name: mirror.name,
    prefix: mirror.prefix,
    ok: index !== 1,
    latencyMs: 260 + index * 180,
    totalMs: 520 + index * 240,
    speedKbps: Math.max(80, 2600 - index * 380),
    sizeBytes: 77563,
    error: index === 1 ? '请求超时' : null,
  }))
}

/* ---------------- 解析 / 抓包 ---------------- */

export interface ResolveRequest {
  site: string
  /** 当前播放线路组名（EpisodeGroup.group） */
  flag?: string
  url?: string
  id?: string
  parseName?: string
  /** 本次解析的请求 id：后端按此 id 推送 parse-progress，并用于 cancelParse */
  requestId?: string
}

export interface SniffRequest {
  url: string
  headers?: Record<string, string>
  click?: string
  timeoutMs?: number
  /** 与 resolve 同一次解析的请求 id（进度事件续传） */
  requestId?: string
}

/** 播放解析：直链 / 解析接口 / 超解析；sniff=true 时还需调用 sniff() */
export async function resolveSource(req: ResolveRequest): Promise<PlayResult> {
  if (demoMode) {
    const res = mockResolve(req.url || req.id || '')
    return {
      ...res,
      sniff: res.sniff ?? false,
      parseName: res.parseName ?? null,
      trace: res.trace ?? ['演示数据：直链判定'],
    }
  }
  return core.resolve({
    site: req.site,
    flag: req.flag,
    url: req.url,
    id: req.id,
    parseName: req.parseName,
    requestId: req.requestId,
  })
}

/** WebView 抓包（浏览器演示模式不可用） */
export async function sniff(req: SniffRequest): Promise<PlayResult> {
  if (demoMode) {
    throw new Error('浏览器演示模式无法抓包（需桌面端 WebView）')
  }
  return core.sniff({
    url: req.url,
    headers: req.headers,
    click: req.click,
    timeoutMs: req.timeoutMs,
    requestId: req.requestId,
  })
}

/**
 * 取消本次解析/抓包（尽力而为）。
 * 后端可能已经完成并返回结果，页面仍应以 resolve/sniff 的最终返回为准。
 */
export async function cancelParse(requestId: string): Promise<boolean> {
  if (demoMode || !requestId) return false
  return core.cancelParse(requestId)
}

/* ---------------- 解析器 ---------------- */

export async function listParses(): Promise<Parser[]> {
  if (demoMode) return (DEMO_CONFIG.parses ?? []).map((p) => ({ ...p }))
  return core.listParses()
}

export async function setDefaultParse(name: string): Promise<void> {
  if (demoMode) return
  return core.setDefaultParse(name)
}

/* ---------------- 抓包日志 ---------------- */

export async function networkLog(limit?: number): Promise<NetworkEvent[]> {
  if (demoMode) return []
  return core.networkLog(limit)
}

export async function networkClear(): Promise<void> {
  if (demoMode) return
  return core.networkClear()
}

/* ---------------- 运行日志 ---------------- */

/** 最近运行日志（浏览器预览返回空数组，不伪造日志） */
export async function logsRecent(limit?: number): Promise<LogEntry[]> {
  if (demoMode) return []
  return core.logsRecent(limit)
}

export async function logsClear(): Promise<void> {
  if (demoMode) return
  return core.logsClear()
}

/** 导出日志；用户取消返回 null */
export async function logsExport(limit?: number): Promise<string | null> {
  if (demoMode) return null
  return core.logsExport(limit)
}

/** 打开独立的运行日志窗口（桌面端；演示模式忽略） */
export async function openLogWindow(): Promise<void> {
  if (demoMode) return
  return core.openLogWindow()
}

/** 打开独立的插件开发文档窗口（桌面端；演示模式忽略） */
export async function openPluginDocsWindow(): Promise<void> {
  if (demoMode) return
  return core.openPluginDocsWindow()
}

/* ---------------- 直播（Tauri 真实调用；demo 仍用 mock） ---------------- */

/** 配置里的直播源列表 */
export async function liveSources(): Promise<LiveSource[]> {
  if (demoMode) return (DEMO_CONFIG.lives ?? []).map((live) => ({ ...live }))
  return core.liveSources()
}

/** 加载某个 lives 组的频道；demo 用 mock 分组 + mock 频道拼装（补上演示多源地址以便体验换源） */
export async function liveGroups(index: number): Promise<LiveGroup[]> {
  if (!demoMode) return core.liveGroups(index)
  return mockLiveGroups().map((group) => ({
    ...group,
    channels: mockLiveChannels(group.key).map((channel, i) => ({
      ...channel,
      header: {},
      urls: [
        { url: `http://demo.local/live/${group.key}/${i + 1}.m3u8`, name: '演示源 A' },
        { url: `http://demo.local/live/${group.key}/${i + 1}-alt.m3u8`, name: '演示源 B' },
      ],
    })),
  }))
}

/** 解析 XMLTV 时间串（`20261028120000 +0800`）→ Unix 毫秒；失败返回 null */
function parseXmltvTime(value: string): number | null {
  const text = value.trim()
  if (!text) return null
  const m = /^(\d{4})(\d{2})(\d{2})(\d{2})(\d{2})(\d{2})?\s*([+-]\d{4})?$/.exec(text)
  if (!m) return null
  const [, year, month, day, hour, minute, second, zone] = m
  const tz = zone ? `${zone.slice(0, 3)}:${zone.slice(3)}` : ''
  const ts = Date.parse(
    `${year}-${month}-${day}T${hour}:${minute}:${second ?? '00'}${tz}`,
  )
  return Number.isFinite(ts) ? ts : null
}

/** EPG：后端返回 XMLTV 原始串，这里转成 UI 用的毫秒时间 */
export async function liveEpg(params: {
  epgUrl: string
  channel: string
  date: string
}): Promise<EpgProgram[]> {
  if (demoMode) return mockEpg(params.channel)
  const raw: EpgProgramRaw[] = await core.liveEpg(params)
  return raw.map((program) => ({
    channel: program.channel,
    title: program.title,
    start: parseXmltvTime(program.start),
    end: parseXmltvTime(program.end),
  }))
}

/* ---------------- 播放器（libmpv 原生子窗口；demo 下全部安全降级） ---------------- */

/**
 * 浏览器预览用的「空闲」播放器状态。
 * 演示模式没有原生窗口，所有 player_* 命令都返回该默认值 / no-op，绝不抛错。
 */
export const PLAYER_IDLE_STATE: Readonly<PlayerState> = Object.freeze({
  status: 'idle',
  url: '',
  positionSec: 0,
  durationSec: 0,
  paused: false,
  buffering: false,
  volume: 100,
  muted: false,
  rate: 1,
  width: 0,
  height: 0,
  cacheSec: 0,
  bufferedRanges: [],
  bufferSpeedBps: 0,
  videoReady: false,
  containerFps: 0,
  estimatedFps: 0,
  hwdecCurrent: '',
  displayFps: 0,
  frameDrops: 0,
  decoderFrameDrops: 0,
  videoPrimaries: '',
  videoGamma: '',
  videoSigPeak: 0,
  videoOutPrimaries: '',
  videoOutGamma: '',
  videoOutSigPeak: 0,
  audioTracks: [],
  subtitleTracks: [],
  activeAudioId: 'no',
  activeSubtitleId: 'no',
  error: '',
})

/** 返回一份可变副本（避免页面误改冻结对象） */
export function playerIdleState(): PlayerState {
  return { ...PLAYER_IDLE_STATE }
}

/** 打开直链并起播（headers 用于防盗链；后端未就绪时抛错，由调用方降级为 error 态） */
export async function playerOpen(
  url: string,
  headers?: Record<string, string>,
  startSec?: number,
  mediaInfo?: DownloadFileInfo,
  forceDirect?: boolean,
  decryptKey?: string,
): Promise<void> {
  if (!isTauri) return
  await core.playerBindWindow().catch(() => {})
  await core.playerOpen({ url, headers, startSec, mediaInfo, forceDirect, decryptKey })
}

export async function playerPrefetch(
  url: string,
  headers?: Record<string, string>,
  decryptKey?: string,
): Promise<boolean> {
  if (!isTauri) return false
  return core.playerPrefetch(url, headers, decryptKey).catch(() => false)
}

export async function playerClose(): Promise<void> {
  if (!isTauri) return
  await core.playerClose()
}

export async function playerPlay(): Promise<void> {
  if (!isTauri) return
  await core.playerPlay()
}

/** 重播当前媒体：EOF 后重新 loadfile（保留当前音量/倍速）。 */
export async function playerReplay(): Promise<void> {
  if (!isTauri) return
  await core.playerReplay()
}

export async function playerPause(): Promise<void> {
  if (!isTauri) return
  await core.playerPause()
}

/** 切换播放/暂停；demo 返回 false（未暂停） */
export async function playerTogglePause(): Promise<boolean> {
  if (!isTauri) return false
  return core.playerTogglePause()
}

export async function playerSeek(sec: number): Promise<void> {
  if (!isTauri) return
  await core.playerSeek(sec)
}

/** 音量 0-100 */
export async function playerSetVolume(volume: number): Promise<void> {
  if (!isTauri) return
  await core.playerSetVolume(volume)
}

export async function playerSetMute(muted: boolean): Promise<void> {
  if (!isTauri) return
  await core.playerSetMute(muted)
}

export async function playerSetRate(rate: number): Promise<void> {
  if (!isTauri) return
  await core.playerSetRate(rate)
}

/** 切换音轨（mpv track id 字符串，'no' 关闭）；demo 无轨道，no-op */
export async function playerSetAudioTrack(id: string): Promise<void> {
  if (demoMode) return
  await core.playerSetAudioTrack(id)
}

/** 切换字幕轨（mpv track id 字符串，'no' 关闭）；demo 无轨道，no-op */
export async function playerSetSubtitleTrack(id: string): Promise<void> {
  if (demoMode) return
  await core.playerSetSubtitleTrack(id)
}

/** 加载外挂字幕（本地文件路径，后端校验存在并自动选中）；demo 无播放器，no-op */
export async function playerAddSubtitle(path: string): Promise<void> {
  if (demoMode) return
  await core.playerAddSubtitle(path)
}

/** 原生「选择字幕文件」对话框；取消 / 演示模式返回 null */
export async function danmakuFetch(url: string, title?: string): Promise<DanmakuRawItem[] | null> {
  if (demoMode) return null
  return core.danmakuFetch(url, title)
}

export async function playerPickSubtitle(): Promise<string | null> {
  if (demoMode) return null
  return core.playerPickSubtitle()
}

/* ---------------- 外部工具 FFmpeg（桌面端；浏览器预览仅占位） ---------------- */

const DEMO_FFMPEG_STATUS: FfmpegStatus = {
  path: '',
  effective: 'ffmpeg',
  source: 'path',
  available: false,
  version: null,
  error: '浏览器预览无法检测 FFmpeg（需桌面端）',
  bundled: null,
  managed: null,
  provisioning: false,
  canProvision: false,
}

/** 当前 FFmpeg 可用性（路径 / 版本 / 错误原因） */
export async function ffmpegStatus(): Promise<FfmpegStatus> {
  if (demoMode) return { ...DEMO_FFMPEG_STATUS }
  return core.ffmpegStatus()
}

/** 保存 FFmpeg 路径（null = 自动：VBOX_FFMPEG → 随包集成 → 在线安装副本 → PATH） */
export async function ffmpegSetPath(path: string | null): Promise<FfmpegStatus> {
  if (demoMode) throw new Error('浏览器预览无法修改 FFmpeg 路径（需桌面端）')
  return core.ffmpegSetPath(path)
}

/** 一键下载并集成 FFmpeg 到本机（约 105 MB，内置 SHA-256 校验）；返回最新状态 */
export async function ffmpegProvision(): Promise<FfmpegStatus> {
  if (demoMode) throw new Error('浏览器预览无法下载 FFmpeg（需桌面端）')
  return core.ffmpegProvision()
}

/** 订阅 FFmpeg 集成进度；返回取消订阅函数（演示模式为空实现） */
export async function onFfmpegProvision(
  callback: (progress: FfmpegProvisionProgress) => void,
): Promise<() => void> {
  if (demoMode) return () => {}
  const { listen } = await import('@tauri-apps/api/event')
  return listen<FfmpegProvisionProgress>('ffmpeg-provision', (event) => callback(event.payload))
}

/** 原生选择 ffmpeg 可执行文件；取消 / 演示模式返回 null */
export async function ffmpegPick(): Promise<string | null> {
  if (demoMode) return null
  return core.ffmpegPick()
}

/** 打开 ffmpeg 官方下载页；演示模式忽略 */
export async function ffmpegOpenDownload(): Promise<void> {
  if (demoMode) return
  await core.ffmpegOpenDownload()
}

/* ---------------- 可选运行时在线安装 ---------------- */

export async function runtimeCatalog(): Promise<RuntimeCatalogItem[]> {
  if (demoMode) return []
  try {
    return await core.runtimeCatalog()
  } catch {
    return []
  }
}

export async function runtimeInstall(id: RuntimeId): Promise<RuntimeCatalogItem[]> {
  if (demoMode) throw new Error('浏览器预览无法下载运行时（需桌面端）')
  return core.runtimeInstall(id)
}

export async function runtimeUninstall(id: RuntimeId): Promise<RuntimeCatalogItem[]> {
  if (demoMode) throw new Error('浏览器预览无法卸载运行时（需桌面端）')
  return core.runtimeUninstall(id)
}

export async function onRuntimeProvision(
  callback: (progress: RuntimeProvisionProgress) => void,
): Promise<() => void> {
  if (demoMode) return () => {}
  const { listen } = await import('@tauri-apps/api/event')
  return listen<RuntimeProvisionProgress>('runtime-provision', (event) => callback(event.payload))
}

/**
 * 保存当前 HLS 播放会话到下载目录（边看边存）：
 * 已缓存分片复用，未看部分补下后合并为 .ts / .mp4，并登记为一条已完成下载记录。
 */
export async function playerSaveCurrent(info: DownloadFileInfo): Promise<string> {
  if (demoMode) throw new Error('浏览器预览无法保存播放缓存（需桌面端）')
  return core.playerSaveCurrent(info)
}

/** 暂停当前「保存本集」任务；返回是否成功进入暂停态 */
export async function playerSavePause(): Promise<boolean> {
  if (demoMode) return false
  return core.playerSavePause()
}

/** 继续当前「保存本集」任务；返回是否成功恢复 */
export async function playerSaveResume(): Promise<boolean> {
  if (demoMode) return false
  return core.playerSaveResume()
}

/**
 * 「播放时自动保存」改用 HLS 代理：只登记导出目标，不再另起下载任务（单份流量）。
 * 返回 false 表示当前没有 HLS 代理会话（mp4 直链 / 代理降级），调用方应回退下载队列。
 */
export async function playerArmAutoSave(payload: {
  siteKey: string
  siteName?: string
  line?: string
  vodId?: string
  epIndex?: number
  name: string
  epTitle?: string
  cover?: string
}): Promise<boolean> {
  if (demoMode) return false
  return core.playerArmAutoSave(payload)
}

/* ---------------- 在线字幕（桌面端 Rust；浏览器预览不可用） ---------------- */

/** 可用在线字幕源；demo 无网络能力，返回空数组 */
export async function subtitleSources(): Promise<SubtitleSource[]> {
  if (demoMode) return []
  return core.subtitleSources()
}

/** 在线字幕搜索（按关键词，page 从 1 开始） */
export async function subtitleSearch(
  source: string,
  query: string,
  page = 1,
): Promise<OnlineSubtitle[]> {
  if (demoMode) return []
  return core.subtitleSearch(source, query, page)
}

/** 下载在线字幕并返回本地文件路径（可直接交给 playerAddSubtitle） */
export async function subtitleDownload(
  source: string,
  id: string,
  name?: string,
): Promise<string> {
  if (demoMode) throw new Error('浏览器预览无法下载在线字幕（需桌面端）')
  return core.subtitleDownload(source, id, name)
}

/** 浏览器预览的播放设置占位（真实值由桌面端 player.json 提供） */
const DEMO_PREFS_KEY = 'vbox.playback.prefs'
const DEMO_DEFAULT_PREFS: PlaybackPrefs = { hwdec: 'auto-safe', volume: 100, rate: 1, enhance: 'off' }

/** 读取播放设置（硬解 / 默认倍速；volume 为上次退出时记住的音量，仅供内部回传） */
export async function playerPrefs(): Promise<PlaybackPrefs> {
  if (!demoMode) return core.playerPrefs()
  try {
    const raw = localStorage.getItem(DEMO_PREFS_KEY)
    if (!raw) return { ...DEMO_DEFAULT_PREFS }
    const data = JSON.parse(raw) as Partial<PlaybackPrefs>
    return { ...DEMO_DEFAULT_PREFS, ...data }
  } catch {
    return { ...DEMO_DEFAULT_PREFS }
  }
}

/** 保存播放设置，返回生效后的值 */
export async function playerSetPrefs(prefs: PlaybackPrefs): Promise<PlaybackPrefs> {
  if (!demoMode) return core.playerSetPrefs(prefs)
  try {
    localStorage.setItem(DEMO_PREFS_KEY, JSON.stringify(prefs))
  } catch {
    /* 忽略 */
  }
  return { ...prefs }
}

/** 画质增强模式（播放器页面「画质」开关）：off / lite / standard / strong，返回实际生效值 */
export async function playerSetEnhance(mode: string): Promise<string> {
  const normalized = ['off', 'lite', 'standard', 'strong'].includes(mode) ? mode : 'off'
  if (!demoMode) return core.playerSetEnhance(normalized)
  // 浏览器预览：只保存选择，没有任何真实渲染效果
  try {
    const prefs = await playerPrefs()
    localStorage.setItem(DEMO_PREFS_KEY, JSON.stringify({ ...prefs, enhance: normalized }))
  } catch {
    /* 忽略 */
  }
  return normalized
}

/* ---------------- 插件（GLSL 着色器 / lavfi 滤镜） ---------------- */

const DEMO_PLUGIN_OVERVIEW: PluginOverview = {
  root: '',
  disabled: false,
  lastError: '',
  plugins: [],
}

/** 插件列表（浏览器预览为空列表） */
export function pluginOverview(): Promise<PluginOverview> {
  return demoMode ? Promise.resolve({ ...DEMO_PLUGIN_OVERVIEW }) : core.pluginOverview()
}

function emitPluginsChanged(): void {
  if (typeof window === 'undefined') return
  window.dispatchEvent(new CustomEvent('vbox:plugins-changed'))
}

export function pluginRescan(): Promise<PluginOverview> {
  if (demoMode) return Promise.resolve({ ...DEMO_PLUGIN_OVERVIEW })
  return core.pluginRescan().then((overview) => {
    emitPluginsChanged()
    return overview
  })
}

export function pluginSetEnabled(id: string, enabled: boolean): Promise<PluginOverview> {
  if (demoMode) return Promise.resolve({ ...DEMO_PLUGIN_OVERVIEW })
  return core.pluginSetEnabled(id, enabled).then((overview) => {
    emitPluginsChanged()
    return overview
  })
}

export function pluginSetOrder(order: string[]): Promise<PluginOverview> {
  if (demoMode) return Promise.resolve({ ...DEMO_PLUGIN_OVERVIEW })
  return core.pluginSetOrder(order).then((overview) => {
    emitPluginsChanged()
    return overview
  })
}

export function pluginSetPreset(pluginId: string, preset: string): Promise<PluginOverview> {
  if (demoMode) return Promise.resolve({ ...DEMO_PLUGIN_OVERVIEW })
  return core.pluginSetPreset(pluginId, preset).then((overview) => {
    emitPluginsChanged()
    return overview
  })
}

export function pluginSetSessionFilters(
  ids: string[],
  presets?: Record<string, string>,
): Promise<void> {
  return demoMode ? Promise.resolve() : core.pluginSetSessionFilters(ids, presets)
}

export function pluginClearSessionFilters(): Promise<void> {
  return demoMode ? Promise.resolve() : core.pluginClearSessionFilters()
}

export function pluginOpenDir(): Promise<void> {
  return demoMode ? Promise.resolve() : core.pluginOpenDir()
}

export function pluginOpenUrl(url: string): Promise<void> {
  return demoMode ? Promise.resolve() : core.pluginOpenUrl(url)
}

/* ---------------- 应用型插件（HTML 应用） ---------------- */

const DEMO_APP_PLUGIN: AppPluginInfo = {
  id: 'com.vbox.demo.hello',
  name: 'Hello 插件',
  version: '1.0.0',
  sdk: '^1.1.0',
  entry: 'index.html',
  icon: null,
  description: '演示模式下的示例插件，用于预览插件管理界面。',
  author: 'VBox',
  authorUrl: '',
  homepage: '',
  license: 'MIT',
  permissions: ['net', 'storage'],
  net: ['api.example.com'],
  nav: [{ id: 'home', title: 'Hello', icon: 'box', page: 'index.html', order: 100 }],
  enabled: true,
  installedAt: 0,
  source: 'local',
  proxyMode: 'global',
  customProxy: '',
  disabledPermissions: [],
  effectivePermissions: ['net', 'storage'],
}

let demoAppPluginInstalled = true
let demoAppPluginEnabled = true
let demoAppPluginProxyMode: AppPluginInfo['proxyMode'] = 'global'
let demoAppPluginCustomProxy = ''
let demoAppPluginDisabledPermissions: string[] = []
let demoPreviewSeq = 0

function demoAppPluginEntry(): AppPluginInfo {
  const disabled = demoAppPluginDisabledPermissions.filter((item) =>
    DEMO_APP_PLUGIN.permissions.includes(item),
  )
  return {
    ...DEMO_APP_PLUGIN,
    enabled: demoAppPluginEnabled,
    proxyMode: demoAppPluginProxyMode,
    customProxy: demoAppPluginCustomProxy,
    disabledPermissions: disabled,
    effectivePermissions: DEMO_APP_PLUGIN.permissions.filter((item) => !disabled.includes(item)),
  }
}

function demoAppPluginPreview(url: string): AppPluginPreview {
  demoPreviewSeq += 1
  return {
    ...DEMO_APP_PLUGIN,
    token: `demo-preview-${demoPreviewSeq}`,
    size: 24800,
    isUpdate: false,
    isDowngrade: false,
    oldVersion: null,
    addedPermissions: [],
    addedNet: [],
    source: url,
  }
}

function demoAppPluginOverview(): AppPluginOverview {
  const plugins = demoAppPluginInstalled ? [demoAppPluginEntry()] : []
  return {
    root: '',
    dataRoot: '',
    sdkVersion: '1.14.0',
    disabled: false,
    lastError: '',
    plugins,
  }
}

/** 应用插件总览（浏览器预览为示例数据） */
export function appPluginOverview(): Promise<AppPluginOverview> {
  return demoMode ? Promise.resolve(demoAppPluginOverview()) : core.extOverview()
}

/** 宿主统一文件选择器；浏览器预览没有原生文件对话框，返回空数组（视为取消） */
export async function appPluginPickFiles(options?: ExtFilePickOptions): Promise<ExtPickedFile[]> {
  if (demoMode) return []
  return core.extPickFiles(options)
}

/** 本地安装：浏览器预览没有原生文件选择框 */
export function appPluginPickPackage(): Promise<AppPluginPreview | null> {
  return demoMode ? Promise.resolve(null) : core.extPickPackage()
}

export function appPluginDownload(url: string, sha256?: string): Promise<AppPluginPreview> {
  if (demoMode) {
    if (!/^https:\/\//i.test(url.trim())) {
      return Promise.reject(new Error('插件包地址必须使用 HTTPS'))
    }
    void sha256
    return Promise.resolve(demoAppPluginPreview(url.trim()))
  }
  return core.extDownload(url, sha256)
}

export function appPluginCommit(token: string): Promise<AppPluginOverview> {
  if (!demoMode) return core.extCommit(token)
  // 浏览器预览：提交后模拟安装成功并默认启用，便于验证「安装 → 打开」与侧栏添加。
  demoAppPluginInstalled = true
  demoAppPluginEnabled = true
  return Promise.resolve(demoAppPluginOverview())
}

export function appPluginCancel(token: string): Promise<void> {
  return demoMode ? Promise.resolve() : core.extCancel(token)
}

export function appPluginSetEnabled(id: string, enabled: boolean): Promise<AppPluginOverview> {
  if (!demoMode) return core.extSetEnabled(id, enabled)
  if (id === DEMO_APP_PLUGIN.id) demoAppPluginEnabled = enabled
  return Promise.resolve(demoAppPluginOverview())
}

/** 保存单个插件的独立设置（代理 + 权限开关） */
export function appPluginSetSettings(
  id: string,
  proxyMode: string,
  customProxy: string,
  disabledPermissions: string[],
): Promise<AppPluginOverview> {
  if (!demoMode) return core.extSetPluginSettings(id, proxyMode, customProxy, disabledPermissions)
  if (id === DEMO_APP_PLUGIN.id) {
    if (proxyMode === 'global' || proxyMode === 'direct' || proxyMode === 'system' || proxyMode === 'custom') {
      demoAppPluginProxyMode = proxyMode
    }
    demoAppPluginCustomProxy = customProxy.trim()
    demoAppPluginDisabledPermissions = [...disabledPermissions]
  }
  return Promise.resolve(demoAppPluginOverview())
}

export function appPluginDevSetSettings(
  key: string,
  proxyMode: string,
  customProxy: string,
  disabledPermissions: string[],
): Promise<ExtDevSessionInfo> {
  if (demoMode) return pluginRuntimeUnavailable()
  return core.extDevSetPluginSettings(key, proxyMode, customProxy, disabledPermissions)
}

export function appPluginUninstall(id: string): Promise<AppPluginOverview> {
  if (!demoMode) return core.extUninstall(id)
  if (id === DEMO_APP_PLUGIN.id) demoAppPluginInstalled = false
  return Promise.resolve(demoAppPluginOverview())
}

export function appPluginOpenDir(): Promise<void> {
  return demoMode ? Promise.resolve() : core.extOpenDir()
}

/* ---------------- 插件仓库（列表与更新） ---------------- */

function demoAppPluginRepoOverview(): AppPluginRepoOverview {
  const installed = demoAppPluginOverview().plugins[0]
  const latest = {
    version: '1.0.0',
    sdk: '^1.1.0',
    download: 'https://example.com/demo/vbox-hello-1.0.0.vboxpkg',
    sha256: '0'.repeat(64),
    size: 24800,
    publishedAt: null,
    permissions: [...DEMO_APP_PLUGIN.permissions],
    net: [...DEMO_APP_PLUGIN.net],
  }
  return {
    repos: [
      {
        url: 'https://raw.githubusercontent.com/q310550690/VBox-plugins/main/catalog/index.json',
        official: true,
        error: null,
        plugins: [
          {
            id: DEMO_APP_PLUGIN.id,
            name: DEMO_APP_PLUGIN.name,
            summary: DEMO_APP_PLUGIN.description,
            categories: ['开发工具'],
            icon: null,
            homepage: null,
            versions: [latest],
            latest,
            installedVersion: installed?.version ?? null,
            updateAvailable: false,
            hidden: false,
            source: 'https://raw.githubusercontent.com/q310550690/VBox-plugins/main/catalog/index.json',
            official: true,
          },
        ],
      },
    ],
  }
}

/** 读取官方与自定义插件仓库索引（浏览器预览为示例数据） */
export function appPluginRepoRefresh(): Promise<AppPluginRepoOverview> {
  return demoMode ? Promise.resolve(demoAppPluginRepoOverview()) : core.extRepoRefresh()
}

/** 添加自定义插件仓库索引地址（HTTPS 或 GitHub 仓库地址） */
export function appPluginRepoAdd(url: string): Promise<void> {
  if (demoMode) return Promise.resolve()
  return core.extRepoAdd(url)
}

/** 移除自定义插件仓库 */
export function appPluginRepoRemove(url: string): Promise<void> {
  if (demoMode) return Promise.resolve()
  return core.extRepoRemove(url)
}

/* ---------------- 应用插件运行时 / 开发模式 ---------------- */

function pluginRuntimeUnavailable(): Promise<never> {
  return Promise.reject(new Error('浏览器预览尚未接入插件运行时，请在 VBox 桌面端体验'))
}

export function appPluginSessionOpen(key: string): Promise<ExtSessionInfo> {
  if (demoMode) return pluginRuntimeUnavailable()
  return core.extSessionOpen(key)
}

export function appPluginSessionClose(sid: string): Promise<void> {
  if (demoMode) return Promise.resolve()
  return core.extSessionClose(sid)
}

export function pluginWindowOpen(key: string, page: string, title: string): Promise<void> {
  if (demoMode) return Promise.reject(new Error('浏览器预览不支持独立插件窗口'))
  return core.pluginWindowOpen(key, page, title)
}

export function pluginWindowRetract(key: string, page: string): Promise<void> {
  if (demoMode) return Promise.resolve()
  return core.pluginWindowRetract(key, page)
}

export function pluginWindowList(): Promise<PluginWindowInfo[]> {
  if (!isTauri) return Promise.resolve([])
  return core.pluginWindowList()
}

export function pluginWindowClose(key: string, page: string): Promise<void> {
  if (!isTauri) return Promise.resolve()
  return core.pluginWindowClose(key, page)
}

export function appPluginDevOverview(): Promise<ExtDevSessionInfo[]> {
  if (demoMode) return Promise.resolve([])
  return core.extDevOverview()
}

export function appPluginDevPickDir(): Promise<string | null> {
  if (demoMode) return pluginRuntimeUnavailable()
  return core.extDevPickDir()
}

export function appPluginDevPickDirs(): Promise<string[]> {
  if (demoMode) return pluginRuntimeUnavailable()
  return core.extDevPickDirs()
}

export function appPluginDevOpen(
  path: string,
  devServer?: string | null,
): Promise<ExtDevSessionInfo> {
  if (demoMode) return pluginRuntimeUnavailable()
  return core.extDevOpen(path, devServer)
}

export function appPluginDevSetServer(
  key: string,
  devServer?: string | null,
): Promise<ExtDevSessionInfo> {
  if (demoMode) return pluginRuntimeUnavailable()
  return core.extDevSetServer(key, devServer)
}

export function appPluginDevSetEnabled(
  key: string,
  enabled: boolean,
): Promise<ExtDevSessionInfo> {
  if (demoMode) return pluginRuntimeUnavailable()
  return core.extDevSetEnabled(key, enabled)
}

export function appPluginDevRefresh(key: string): Promise<ExtDevSessionInfo> {
  if (demoMode) return pluginRuntimeUnavailable()
  return core.extDevRefresh(key)
}

export function appPluginDevClose(key: string): Promise<void> {
  if (demoMode) return Promise.resolve()
  return core.extDevClose(key)
}

export function appPluginNetRequest(
  sid: string,
  request: Record<string, unknown>,
): Promise<ExtNetResponse> {
  if (demoMode) return pluginRuntimeUnavailable()
  return core.extNetRequest(sid, request)
}

export function appPluginStorageGet(sid: string, key: string): Promise<ExtStorageResult> {
  if (demoMode) return pluginRuntimeUnavailable()
  return core.extStorageGet(sid, key)
}

export function appPluginStorageSet(sid: string, key: string, value: unknown): Promise<void> {
  if (demoMode) return pluginRuntimeUnavailable()
  return core.extStorageSet(sid, key, value)
}

export function appPluginStorageRemove(sid: string, key: string): Promise<void> {
  if (demoMode) return pluginRuntimeUnavailable()
  return core.extStorageRemove(sid, key)
}

export function appPluginStorageClear(sid: string): Promise<void> {
  if (demoMode) return pluginRuntimeUnavailable()
  return core.extStorageClear(sid)
}

export function appPluginStorageKeys(sid: string): Promise<string[]> {
  if (demoMode) return pluginRuntimeUnavailable()
  return core.extStorageKeys(sid)
}

export function appPluginCacheGet(sid: string, key: string): Promise<ExtCacheEntry | null> {
  if (demoMode) return pluginRuntimeUnavailable()
  return core.extCacheGet(sid, key)
}

export function appPluginCacheSet(
  sid: string,
  key: string,
  value: unknown,
  options?: ExtCacheSetOptions,
): Promise<void> {
  if (demoMode) return pluginRuntimeUnavailable()
  return core.extCacheSet(sid, key, value, options)
}

export function appPluginCacheRemove(sid: string, key: string): Promise<void> {
  if (demoMode) return pluginRuntimeUnavailable()
  return core.extCacheRemove(sid, key)
}

export function appPluginCacheClear(sid: string): Promise<void> {
  if (demoMode) return pluginRuntimeUnavailable()
  return core.extCacheClear(sid)
}

export function appPluginCacheKeys(sid: string): Promise<string[]> {
  if (demoMode) return pluginRuntimeUnavailable()
  return core.extCacheKeys(sid)
}

export interface AppPluginMediaStream {
  url: string
  sessionId: string
  expiresAt: number
}

export function appPluginMediaStream(
  sid: string,
  source: Record<string, unknown>,
): Promise<AppPluginMediaStream> {
  if (demoMode) return pluginRuntimeUnavailable()
  return core.extMediaStream(sid, source)
}

export function appPluginMediaStreamRelease(sid: string, token: string): Promise<void> {
  if (demoMode) return pluginRuntimeUnavailable()
  return core.extMediaStreamRelease(sid, token)
}

export function appPluginAuthStatus(sid: string): Promise<{ loggedIn: boolean }> {
  if (demoMode) return pluginRuntimeUnavailable()
  return core.extAuthStatus(sid)
}

export function appPluginAuthGetToken(sid: string): Promise<string | null> {
  if (demoMode) return pluginRuntimeUnavailable()
  return core.extAuthGetToken(sid)
}

export function appPluginAuthLogout(sid: string): Promise<void> {
  if (demoMode) return pluginRuntimeUnavailable()
  return core.extAuthLogout(sid)
}

export function appPluginAuthOpenLogin(
  sid: string,
  options: Record<string, unknown>,
): Promise<{ success: boolean; token?: string }> {
  if (demoMode) return pluginRuntimeUnavailable()
  return core.extAuthOpenLogin(sid, options)
}

/* ---------------- 播放缓存保留策略 ---------------- */

/** 浏览器预览的播放缓存占位（真实缓存只在桌面端存在） */
const DEMO_CACHE_PREFS_KEY = 'vbox.playback.cache.prefs'
const DEMO_DEFAULT_CACHE_PREFS: PlaybackCachePrefs = { maxBytes: 0, retentionDays: 0 }

/** 读取播放缓存保留策略（大小上限 / 保留天数，0 = 不限制） */
export async function playbackCachePrefs(): Promise<PlaybackCachePrefs> {
  if (!demoMode) return core.playbackCachePrefs()
  try {
    const raw = localStorage.getItem(DEMO_CACHE_PREFS_KEY)
    if (!raw) return { ...DEMO_DEFAULT_CACHE_PREFS }
    return { ...DEMO_DEFAULT_CACHE_PREFS, ...(JSON.parse(raw) as Partial<PlaybackCachePrefs>) }
  } catch {
    return { ...DEMO_DEFAULT_CACHE_PREFS }
  }
}

/** 保存播放缓存保留策略，返回生效值 */
export async function playbackCacheSetPrefs(
  prefs: PlaybackCachePrefs,
): Promise<PlaybackCachePrefs> {
  if (!demoMode) return core.playbackCacheSetPrefs(prefs)
  try {
    localStorage.setItem(DEMO_CACHE_PREFS_KEY, JSON.stringify(prefs))
  } catch {
    /* 忽略 */
  }
  return { ...prefs }
}

/** 播放缓存当前占用 + 生效策略（浏览器预览无本地缓存） */
export async function playbackCacheStatus(): Promise<PlaybackCacheStatus> {
  if (!demoMode) return core.playbackCacheStatus()
  const prefs = await playbackCachePrefs()
  return {
    dir: '（浏览器预览无本地播放缓存）',
    bytes: 0,
    files: 0,
    maxBytes: prefs.maxBytes,
    retentionDays: prefs.retentionDays,
  }
}

/** 清空播放缓存，返回清理后的状态 */
export async function playbackCacheClear(): Promise<PlaybackCacheStatus> {
  if (!demoMode) return core.playbackCacheClear()
  return playbackCacheStatus()
}

/** 下载页「缓存」列表 */
export async function playbackCacheList(): Promise<CachedEpisode[]> {
  if (!demoMode) return core.playbackCacheList()
  return []
}

/** 播放缓存条目（完整缓存 -> 离线 m3u8；否则回退 source） */
export async function playbackCachePlay(id: string): Promise<CachePlay> {
  if (demoMode) throw new Error('浏览器预览模式不支持播放缓存')
  return core.playbackCachePlay(id)
}

/** 历史记录优先命中缓存：命中返回可直接打开的播放信息 */
export async function playbackCacheLookup(info: DownloadFileInfo): Promise<CachePlay | null> {
  if (demoMode) return null
  return core.playbackCacheLookup(info)
}

/** 从缓存离线导出/下载 */
export async function playbackCacheDownload(id: string): Promise<DownloadTask> {
  if (demoMode) throw new Error('浏览器预览模式不支持缓存下载')
  return core.playbackCacheDownload(id)
}

/** 删除缓存条目 */
export async function playbackCacheRemove(id: string): Promise<void> {
  if (!demoMode) await core.playbackCacheRemove(id)
}

/** 上报视频区域矩形（物理像素，相对窗口客户区） */
export async function playerSetRect(rect: {
  x: number
  y: number
  width: number
  height: number
}): Promise<void> {
  if (demoMode) return
  await core.playerSetRect(rect)
}

/** 设置原生画面填充方式（插件 surface 使用；停止表面后恢复 contain） */
export async function playerSetFit(fit: 'contain' | 'cover'): Promise<void> {
  if (demoMode) return
  await core.playerSetFit(fit)
}

export async function playerSetVisible(visible: boolean): Promise<void> {
  if (demoMode) return
  await core.playerSetVisible(visible)
}

export async function playerSetChromeOverlay(open: boolean): Promise<void> {
  if (demoMode || !isTauri) return
  try {
    await core.playerSetChromeOverlay(open)
  } catch {
    /* 旧后端没有这条命令时菜单仍可用，只是 HDR 洞可能裁切 */
  }
}

export async function playerDragWindow(): Promise<void> {
  if (demoMode || !isTauri) return
  try {
    await core.playerDragWindow()
  } catch {
    /* 旧后端没有这条命令时忽略 */
  }
}

/** 读取播放器状态；demo / 后端未就绪时返回空闲状态 */
export async function playerState(): Promise<PlayerState> {
  if (!isTauri) return playerIdleState()
  try {
    return await core.playerState()
  } catch {
    return playerIdleState()
  }
}

/* ---------------- 收藏（桌面端 SQLite；浏览器预览 mock + localStorage） ---------------- */

export async function favoriteList(): Promise<FavoriteItem[]> {
  if (demoMode) return loadFavorites()
  return core.favoriteList()
}

export async function favoriteAdd(item: FavoriteItem): Promise<FavoriteItem[]> {
  if (demoMode) return addFavorite(item)
  return core.favoriteAdd(item)
}

export async function favoriteRemove(siteKey: string, vodId: string): Promise<FavoriteItem[]> {
  if (demoMode) return removeFavorite(siteKey, vodId)
  return core.favoriteRemove(siteKey, vodId)
}

export async function favoriteCheck(siteKey: string, vodId: string): Promise<boolean> {
  if (demoMode) return isFavorite(siteKey, vodId)
  return core.favoriteCheck(siteKey, vodId)
}

/* ---------------- 历史记录（桌面端 SQLite；浏览器预览 mock + localStorage） ---------------- */

export async function historyList(): Promise<HistoryItem[]> {
  if (demoMode) return loadHistory()
  return core.historyList()
}

export async function historyUpsert(item: HistoryItem): Promise<HistoryItem[]> {
  if (demoMode) return upsertHistory(item)
  return core.historyUpsert(item)
}

export async function historyRemove(siteKey: string, id: string): Promise<HistoryItem[]> {
  if (demoMode) return removeHistory(siteKey, id)
  return core.historyRemove(siteKey, id)
}

export async function historyClear(sourceKey?: string): Promise<HistoryItem[]> {
  const clearAll = !sourceKey || sourceKey === 'all'
  if (demoMode) {
    if (clearAll) return clearHistory()
    const remaining = loadHistory().filter(
      (item) => !matchesLibrarySource(item.siteKey, sourceKey),
    )
    saveHistory(remaining)
    return remaining
  }
  return core.historyClear(clearAll ? undefined : sourceKey)
}

/** 保留策略：retentionDays=0 永久，maxItems=0 不限 */
export async function historySettings(): Promise<HistorySettings> {
  if (demoMode) return loadHistorySettings()
  return core.historySettings()
}

/** 保存保留策略（后端保存后立即裁剪；mock 同样即时裁剪） */
export async function historySetSettings(
  retentionDays: number,
  maxItems: number,
): Promise<HistorySettings> {
  if (demoMode) return saveHistorySettings({ retentionDays, maxItems })
  return core.historySetSettings(retentionDays, maxItems)
}

/* ---------------- 下载（桌面端 Rust 下载引擎；浏览器预览 mock + localStorage） ---------------- */

/** 浏览器预览的下载目录占位（真实目录由桌面端后端提供） */
const DEMO_DOWNLOAD_SETTINGS: DownloadSettings = {
  dir: '浏览器预览（仅演示）',
  defaultDir: '浏览器预览（仅演示）',
  autoSave: false,
  concurrency: 1,
  speedLimitKbps: 0,
  autoSaveLowPriority: true,
  autoSaveLimitKbps: 0,
}

export async function downloadList(): Promise<DownloadTask[]> {
  if (demoMode) return loadDownloads()
  return core.downloadList()
}

/** 新建下载任务（payload 中的 url 必须是已解析直链；demo 下生成模拟任务） */
export async function downloadStart(params: DownloadStartPayload): Promise<DownloadTask> {
  if (demoMode) return mockDownloadStart(params)
  return core.downloadStart(params)
}

/** 查询该集是否已有可用本地成品（completed 且文件仍存在）；演示模式没有本地文件返回 null */
export async function downloadLocalFile(info: DownloadFileInfo): Promise<DownloadTask | null> {
  if (demoMode) return null
  return core.downloadLocalFile(info)
}

/** 任务控制：pause / resume / cancel / retry，返回覆盖后的完整列表 */
export async function downloadControl(
  id: string,
  action: DownloadAction,
): Promise<DownloadTask[]> {
  if (demoMode) return mockDownloadControl(id, action)
  return core.downloadControl(id, action)
}

/** 删除任务记录；removeFile=false 时保留已下载文件 */
export async function downloadRemove(
  id: string,
  removeFile = false,
): Promise<DownloadTask[]> {
  if (demoMode) return mockDownloadRemove(id)
  return core.downloadRemove(id, removeFile)
}

/** 下载/缓存目录设置 */
export async function downloadSettings(): Promise<DownloadSettings> {
  if (demoMode) return { ...DEMO_DOWNLOAD_SETTINGS }
  return core.downloadSettings()
}

/** 修改下载目录；demo 返回原设置（不可修改） */
export async function downloadSetDir(dir: string): Promise<DownloadSettings> {
  if (demoMode) return { ...DEMO_DOWNLOAD_SETTINGS }
  return core.downloadSetDir(dir)
}

/** 播放时自动保存开关；demo 只更新内存返回值（浏览器预览不会真实下载） */
export async function downloadSetAutoSave(enabled: boolean): Promise<DownloadSettings> {
  if (demoMode) return { ...DEMO_DOWNLOAD_SETTINGS, autoSave: enabled }
  return core.downloadSetAutoSave(enabled)
}

/** 下载并发数 / 全局限速；demo 只更新内存返回值 */
export async function downloadSetNetwork(
  concurrency: number,
  speedLimitKbps: number,
): Promise<DownloadSettings> {
  if (demoMode) return { ...DEMO_DOWNLOAD_SETTINGS, concurrency, speedLimitKbps }
  return core.downloadSetNetwork(concurrency, speedLimitKbps)
}

/** 编辑订阅名称/链接；demo 直接返回原订阅列表 */
export async function updateSubscription(
  oldUrl: string,
  name: string,
  url: string,
): Promise<Subscription[]> {
  if (demoMode) return []
  return core.updateSubscription(oldUrl, name, url)
}

/** 导出订阅到 JSON；demo 不支持 */
export async function exportSubscriptions(): Promise<string | null> {
  if (demoMode) throw new Error('浏览器预览模式不支持导出订阅')
  return core.exportSubscriptions()
}

/** 从 JSON 导入订阅；demo 返回 null */
export async function importSubscriptions(): Promise<ImportResult | null> {
  if (demoMode) return null
  return core.importSubscriptions()
}

/** 订阅设置（定时刷新间隔） */
export async function subscriptionPrefs(): Promise<SubscriptionPrefs> {
  if (demoMode) return { refreshMinutes: 0 }
  return core.subscriptionPrefs()
}

/** 保存定时刷新间隔（分钟，0=关闭） */
export async function setSubscriptionRefresh(minutes: number): Promise<SubscriptionPrefs> {
  if (demoMode) return { refreshMinutes: minutes }
  return core.setSubscriptionRefresh(minutes)
}

/** 源健康度记录列表；demo 返回空 */
export async function sourceHealthList(): Promise<SourceHealth[]> {
  if (demoMode) return []
  return core.sourceHealthList()
}

/** 记录一次源请求结果（前端记录解析/搜索等失败） */
export async function sourceHealthRecord(
  kind: string,
  key: string,
  label: string,
  ok: boolean,
  error?: string,
): Promise<void> {
  if (demoMode) return
  try {
    await core.sourceHealthRecord(kind, key, label, ok, error)
  } catch {
    // 源健康记录失败不阻断业务
  }
}

/** 重置单个源健康记录（清零连续失败） */
export async function sourceHealthReset(kind: string, key: string): Promise<void> {
  if (demoMode) return
  await core.sourceHealthReset(kind, key)
}

/** 重置全部源健康记录 */
export async function sourceHealthResetAll(): Promise<void> {
  if (demoMode) return
  await core.sourceHealthResetAll()
}

/** 按 catvod 稳定码聚合的失败分布（demo 下为空） */
export async function sourceHealthCodeStats(): Promise<ErrorCodeStat[]> {
  if (demoMode) return []
  return core.sourceHealthCodeStats()
}

/** 最近失败事件（倒序，demo 下为空） */
export async function sourceHealthRecentEvents(limit = 20): Promise<ErrorEvent[]> {
  if (demoMode) return []
  return core.sourceHealthRecentEvents(limit)
}

/** 最近 N 天成败趋势（demo 下为空） */
export async function sourceHealthDaily(days = 7): Promise<DailyStat[]> {
  if (demoMode) return []
  return core.sourceHealthDaily(days)
}

/** 自动保存任务策略（低优先级 / 单独限速）；demo 只更新内存返回值 */
export async function downloadSetAutoSavePolicy(
  lowPriority: boolean,
  autoSaveLimitKbps: number,
): Promise<DownloadSettings> {
  if (demoMode) return { ...DEMO_DOWNLOAD_SETTINGS, autoSaveLowPriority: lowPriority, autoSaveLimitKbps }
  return core.downloadSetAutoSavePolicy(lowPriority, autoSaveLimitKbps)
}

/** 原生选择文件夹；demo 不支持，返回 null（调用方提示） */
export async function downloadPickDir(): Promise<string | null> {
  if (demoMode) return null
  return core.downloadPickDir()
}

/** 打开当前下载目录；demo 无本地目录，no-op */
export async function downloadOpenDir(): Promise<void> {
  if (demoMode) return
  await core.downloadOpenDir()
}

/** 打开某个任务文件所在位置；demo 无本地文件，抛错让页面提示 */
export async function downloadOpenFileLocation(id: string): Promise<void> {
  if (demoMode) throw new Error('浏览器预览模式不支持打开本地文件')
  await core.downloadOpenFileLocation(id)
}

/** 下载空间总览；demo 返回空统计 */
export async function downloadStorageStatus(): Promise<DownloadStorageStatus> {
  if (demoMode) {
    return {
      dir: DEMO_DOWNLOAD_SETTINGS.dir,
      diskTotalBytes: 0,
      diskFreeBytes: 0,
      usedBytes: 0,
      cacheBytes: 0,
      partBytes: 0,
      completedBytes: 0,
      partCount: 0,
      completedCount: 0,
    }
  }
  return core.downloadStorageStatus()
}

/** 清理 .part 残留；demo 无文件，返回 0 */
export async function downloadCleanupParts(): Promise<DownloadCleanupResult> {
  if (demoMode) return { removedFiles: 0, freedBytes: 0 }
  return core.downloadCleanupParts()
}

/** 清理已完成下载（文件 + 记录）；demo 返回 0 */
export async function downloadCleanupCompleted(): Promise<DownloadCleanupResult> {
  if (demoMode) return { removedFiles: 0, freedBytes: 0 }
  return core.downloadCleanupCompleted()
}

/** 仅演示模式使用：把 ticker 推进后的任务写回 localStorage */
export async function downloadSave(tasks: DownloadTask[]): Promise<DownloadTask[]> {
  return saveDownloads(tasks)
}

/* ---------------- Python 运行时 ---------------- */

export const pythonStatus = core.pythonStatus
export const setPythonPath = core.setPythonPath
export const refreshPythonStatus = core.refreshPythonStatus

/* ---------------- JVM（jar 蜘蛛）---------------- */

export const jvmStatus = core.jvmStatus
export const jvmClearCache = core.jvmClearCache
export const jvmOpenLogs = core.jvmOpenLogs
export const jvmConvertProgress = core.jvmConvertProgress

/** 订阅准备进度（准备期间轮询；没有任务时返回上次结果） */
export const jvmPrepareProgress = core.jvmPrepareProgress

/**
 * 手动触发「订阅准备」：下载/转换 jar、安装加固壳载荷、把宿主拉进池。
 *
 * 与配置加载/切换线路后的后台任务是同一个流程（核心侧幂等）；失败返回 null（不打扰用户）。
 */
export async function jvmPrepare(): Promise<JvmPrepareReport | null> {
  if (!isTauri) return null
  try {
    return await core.jvmPrepare()
  } catch {
    return null
  }
}

export const telemetryStatus = core.telemetryStatus
export const telemetryExport = core.telemetryExport
export const telemetryIssueUrl = core.telemetryIssueUrl
export const telemetryClear = core.telemetryClear

/* ---------------- Node / drpy 运行时 ---------------- */

export const nodeStatus = core.nodeStatus
export const setNodePath = core.setNodePath
export const refreshNodeStatus = core.refreshNodeStatus

/* ---------------- 窗口外观 ---------------- */

/** 窗口是否已应用原生背景材质（Windows Acrylic / Mica / Mica Art）；浏览器预览恒为 false */
export async function windowBackdrop(): Promise<boolean> {
  if (!isTauri) return false
  try {
    return await core.windowBackdrop()
  } catch {
    return false
  }
}

/** 当前持久化的窗口背景模式；浏览器预览恒为 off */
export async function windowBackdropMode(): Promise<WindowBackdropMode> {
  if (!isTauri) return 'off'
  try {
    return await core.windowBackdropMode()
  } catch {
    return 'off'
  }
}

/** 保存窗口背景偏好（不立即应用，重启后生效）；浏览器预览返回 false */
export async function windowSaveBackdrop(
  mode: WindowBackdropMode,
  dark?: boolean | null,
): Promise<boolean> {
  if (!isTauri) return false
  try {
    return await core.windowSaveBackdrop(mode, dark)
  } catch {
    return false
  }
}

/** 运行时应用窗口背景模式并持久化；非 Tauri 返回 false */
export async function windowSetBackdrop(
  mode: WindowBackdropMode,
  dark?: boolean | null,
): Promise<boolean> {
  if (!isTauri) return false
  try {
    return await core.windowSetBackdrop(mode, dark)
  } catch {
    return false
  }
}

/** 同步主题明暗到 Mica / Mica Art 的 DWM 深色属性；非 Tauri 返回 false */
export async function windowSetBackdropDark(dark: boolean): Promise<boolean> {
  if (!isTauri) return false
  try {
    return await core.windowSetBackdropDark(dark)
  } catch {
    return false
  }
}

/** 重启应用以应用原生窗口背景材质 */
export async function windowRestartApp(): Promise<void> {
  if (!isTauri) return
  await core.windowRestartApp()
}

/** 设置当前 WebView 缩放比例（1 = 100%）；非 Tauri 返回 false */
export async function windowSetZoom(scale: number): Promise<boolean> {
  if (!isTauri) return false
  try {
    const { getCurrentWebview } = await import('@tauri-apps/api/webview')
    await getCurrentWebview().setZoom(scale)
    return true
  } catch {
    return false
  }
}

/** 本地媒体 HTTP 地址（Range 流式）；失败时调用方回退到绝对路径 */
export function localMediaUrl(path: string): Promise<string> {
  return core.localMediaUrl(path)
}

/** 本机 HTTP 服务基址（未启动时为 null）；供封面代理等拼接使用 */
export function localBase(): Promise<string | null> {
  return core.localBase()
}

/* ---------------- 网盘账号登录（W13） ---------------- */

// 只在 Tauri 下可用；浏览器演示模式请调用方先判 `demoMode` 再决定是否调用。
export * from './pan'

/* ---------------- 云盘聚合搜索（W14） ---------------- */

export * from './cloud'
export * from './drive'

/* ---------------- 独立播放器窗口 ---------------- */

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
  /** 冷启动入场矩形（屏幕物理像素） */
  originRect?: { x: number; y: number; width: number; height: number }
  /** 打开后落到哪个形态：window / pip / fullscreen */
  stageMode?: 'window' | 'pip' | 'fullscreen'
}

/** 在独立窗口播放视频（Rust 负责建窗/切换渲染目标；浏览器预览 no-op） */
export async function playerWindowOpen(request: PlayerWindowRequest): Promise<void> {
  if (!isTauri) return
  await core.playerWindowOpen(request)
}

/** 独立窗口形态：普通 / PiP / 全屏（同一个窗口，只改几何，不重建播放器） */
export type StageMode = core.StageMode

export interface StageState {
  mode: StageMode
  retention: string
  hasWindow: boolean
}

export async function playerWindowSetMode(mode: StageMode): Promise<StageMode | null> {
  if (!isTauri) return null
  return core.playerWindowSetMode(mode)
}

export async function playerWindowSettle(): Promise<void> {
  if (!isTauri) return
  await core.playerWindowSettle()
}

export async function playerStageState(): Promise<StageState | null> {
  if (!isTauri) return null
  return core.playerStageState()
}

/** 页面完成卸载后的确认（后端据此才销毁独立窗口） */
export async function playerStageReleaseAck(): Promise<void> {
  if (!isTauri) return
  await core.playerStageReleaseAck()
}

/** 独立播放器窗口页面加载后取走待播请求 */
export async function playerWindowTake(): Promise<PlayerWindowRequest | null> {
  if (!isTauri) return null
  return core.playerWindowTake()
}

/** 关闭独立播放器窗口 */
export async function playerWindowClose(): Promise<void> {
  if (!isTauri) return
  await core.playerWindowClose()
}

/* ---------------- 豆瓣条目扩展（主创 / 剧照 / 影视信息） ---------------- */

export async function doubanDetail(
  title: string,
  year?: string | null,
): Promise<import('@/types').DoubanSubjectDetail> {
  if (demoMode) return mockDoubanDetail(title, year)
  return core.doubanDetail(title, year)
}

/* ---------------- 站点配置中心（JVM UI 桥） ---------------- */

// 只在 Tauri 下可用；浏览器演示模式请调用方先判 `demoMode` 再决定是否调用。
export * from './siteUi'
