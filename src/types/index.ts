// 前端共享类型定义：字段与后端 serde 序列化键严格对齐（原 .aspirecode/sdd/v0.1.0/data-model.md 已归档，见 docs/归档/归档摘要-aspirecode-workbuddy-2026-11-06.md）
// 注意：Site 的源类型字段 JSON 键是 `type`（Rust 字段名是 kind）；Category 的键是 snake_case。

/* ---------------- 订阅 / 站点配置 ---------------- */

export interface Category {
  type_id: string
  type_name: string
}

export interface Site {
  key: string
  name: string
  /** 0=XML、1=苹果CMS、3=Spider/drpy、4=HTTP 远程接口；其它值暂未适配 */
  type: number
  api: string
  /** 是否允许搜索（后端缺省 true） */
  searchable?: boolean
  /** 是否允许快速搜索（后端缺省 true） */
  quickSearch?: boolean
  /** 是否允许切换线路（后端缺省 true） */
  changeable?: boolean
  /** 是否允许筛选（jun 中为死字段，保留兼容） */
  filterable?: boolean
  /** type0/1 的播放页前缀（playUrl） */
  playerUrl?: string
  /** 站点扩展参数（JSON 对象 / 数组 / 字符串均可） */
  ext?: unknown
  /** 站点级 spider jar（http / assets:// / file:// / clan://） */
  jar?: string
  /** 1=IJK、2=Exo、10=外部播放器、-1=跟随全局 */
  playerType?: number
  /** 站点级播放信息超时（秒），0=默认 15 */
  timeout?: number
  /** 嗅探自动点击脚本 `host;js` */
  click?: string
  /** 首页展示风格 */
  style?: string
  categories?: Category[]
  /** @deprecated 仅旧 mock 数据使用；后端不返回该字段（用 supported 判断见 store） */
  playable?: boolean
}

export interface WarehouseUrl {
  url: string
  name?: string | null
}

export interface Parser {
  name: string
  /** 0=嗅探、1=解析接口、4=超解析（后端 Serde 的 kind 序列化为 type） */
  type: number
  url: string
  /** ext：flag 白名单 / header 等（对象 / 数组 / 字符串） */
  ext?: unknown
}

export interface LiveSource {
  name?: string
  /** 0=订阅文本（txt/m3u）、3=spider（.js/.py/jar） */
  type?: number
  /** type0 的订阅地址 */
  url?: string
  /** type3 的 spider api */
  api?: string
  ext?: unknown
  jar?: string
  epg?: string | null
  ua?: string
  header?: Record<string, string> | null
  playerType?: number
  timeout?: number
  logo?: string
}

/** jun 的 rules[]：嗅探 / 广告 / 点击脚本 */
export interface TvRule {
  host?: string | null
  hosts?: string[]
  rule?: string[]
  filter?: string[]
  regex?: string[]
  script?: string[]
}

/** 上游 HTTP/SOCKS 代理规则 */
export interface ProxyRule {
  name?: string
  hosts?: string[]
  urls?: string[]
}

/** 自定义 DNS（`host=ip`） */
export interface Doh {
  name?: string
  url?: string
}

export interface TvConfig {
  sites?: Site[]
  lives?: LiveSource[]
  parses?: Parser[]
  /** VIP 解析白名单 flag */
  flags?: string[]
  /** 自定义 DNS 映射：["host=ip", ...] */
  hosts?: string[]
  proxy?: ProxyRule[]
  rules?: TvRule[]
  doh?: Doh[]
  /** 追加广告域名 */
  ads?: string[]
  /** 顶层 spider jar（可带 `;md5;hash` / `img+` 包装） */
  spider?: string | null
  /** 是否缓存 spider jar，缺省 true */
  jarCache?: boolean
  wallpaper?: string
  danmaku?: string
  urls?: WarehouseUrl[]
}

export interface Subscription {
  name: string
  url: string
}

/** 线路（get_addresses 的 lines 项） */
export interface ConfigLine {
  name?: string | null
  url: string
}

/** 订阅形态：单配置 / 线路合集（多仓） */
export type ConfigKind = 'single' | 'multi'

/** get_addresses 返回：订阅形态 + 线路列表 + 是否命中缓存 */
export interface ConfigInspection {
  kind: ConfigKind
  lines: ConfigLine[]
  cacheHit: boolean
}

/** 当前激活线路的完整加载结果（get_loaded / set_enabled / reload_enabled / restore_enabled） */
export interface LoadedConfig {
  /** 用户原始输入（合集入口时是合集 URL；单配置时是自身） */
  input: string
  /** 当前激活线路所属的订阅/合集入口 URL；单配置时等于 input */
  sourceUrl: string
  /** 实际请求地址（已去除 ;pk;） */
  requestUrl: string
  /** 当前激活线路 URL；单配置时等于 input */
  activeLine: string
  kind: ConfigKind
  /** 线路列表；单配置时只有一项 */
  lines: ConfigLine[]
  /** 当前线路解析出的真实配置 */
  config: TvConfig
  /** 解包格式：plain / base64-marker / aes-cbc-2423 / aes-ecb-pk */
  format: string
  cacheHit: boolean
}

/** @deprecated 旧演示数据/旧接口的地址形态；真实命令返回 ConfigInspection.lines */
export interface Address {
  name: string
  url: string
}

/** @deprecated 仅 mock/旧调用方使用；新代码用 ConfigInspection */
export interface AddressGroup {
  kind: ConfigKind
  addresses: Address[]
}

export interface AddResult {
  subscriptions: Subscription[]
  enabled: string | null
  /** 首个订阅/自动启用时返回的新加载结果 */
  loaded?: LoadedConfig | null
  /** 首个订阅自动启用失败时的错误（订阅已保存，可手动启用） */
  error?: string | null
  /** @deprecated 仅演示 mock 兼容字段（真实命令返回 loaded） */
  config?: TvConfig | null
}

/** 顶部栏「仓库」下拉的可选项（多仓时才有） */
export interface WarehouseOption {
  name: string
  url: string
  active: boolean
}

/* ---------------- 点播内容 ---------------- */

export interface VideoItem {
  id: string
  name: string
  cover?: string | null
  remark?: string | null
  /** 来源站点名：搜索页多站点聚合时用于卡片上标注该条来自哪个站点（其它列表为空） */
  siteName?: string
  /** 按钮条目：非空时点击执行该动作（交给 spider.action），不进入详情 */
  action?: string | null
  /** 特殊条目：folder / cover 表示子分类导航，点击用 id 重新拉分类列表 */
  tag?: string | null
}

export interface Episode {
  title: string
  url: string
}

export interface EpisodeGroup {
  group: string
  items: Episode[]
}

export interface VideoDetail {
  id: string
  name: string
  cover?: string | null
  desc?: string | null
  year?: string | null
  area?: string | null
  director?: string | null
  actor?: string | null
  episodes: EpisodeGroup[]
}

export interface Subtitle {
  lang: string
  url: string
}

export interface PlayResult {
  /** 最终直链，或需要 WebView 嗅探的播放页 URL（sniff=true） */
  url: string
  headers: Record<string, string>
  subtitles: Subtitle[]
  /** 当前地址是否还需要 WebView 抓包才能得到真实直链（后端总是返回；mock 可缺省） */
  sniff?: boolean
  /** 命中的解析器名称 */
  parseName?: string | null
  /** 解析来源（超解析竞速时用于提示） */
  jxFrom?: string | null
  /** 解析过程（抓包/排障面板展示） */
  trace?: string[]
}

/* ---------------- 豆瓣首页（点播首页信息源） ---------------- */

/** 豆瓣条目（首页轮播 / 分类卡片共用；字段由后端 normalize） */
export interface DoubanItem {
  id: string
  title: string
  cover?: string | null
  /** 评分；缺省 / null 表示暂无评分 */
  rating?: number | null
  year?: string | null
  /** 一句话信息：地区 / 类型 / 导演 / 主演 */
  info?: string | null
  /** 剧情简介（轮播项才有） */
  intro?: string | null
  /** 豆瓣条目类型：movie / tv / show 等 */
  subtype?: string | null
}

/** 豆瓣首页的一个分类（热门电影 / 热门剧集 / ...） */
export interface DoubanCollection {
  key: string
  name: string
  items: DoubanItem[]
}

/** 豆瓣首页数据（后端 douban_home 命令 / 浏览器演示 mock） */
export interface DoubanHome {
  carousel: DoubanItem[]
  collections: DoubanCollection[]
  /** 数据抓取时间（毫秒时间戳） */
  fetchedAt: number
  /** 是否命中后端缓存（10 分钟） */
  cacheHit?: boolean
  /**
   * 图片代理前缀（形如 `http://127.0.0.1:1234/img?url=`）。
   * 豆瓣封面直连需要 Referer，WebView 里会被 418，必须经本机代理加载。
   */
  imageProxy?: string | null
}

/* ---------------- 播放器（libmpv 原生子窗口） ---------------- */

/**
 * 播放器状态机（后端 `player_state` / `player-state` 事件）。
 * 视频画面由后端原生子窗口渲染（位于 WebView2 下层），前端只负责上报位置与浮层 UI。
 */
export type PlayerStatus =
  | 'idle'
  | 'opening'
  | 'playing'
  | 'paused'
  | 'buffering'
  | 'ended'
  | 'error'

/** 后端 `player_state` 返回 / `player-state` 事件载荷（camelCase） */
/** 真实已缓冲且可寻址的区间（秒，来自 mpv `demuxer-cache-state/seekable-ranges`） */
export interface PlayerBufferRange {
  startSec: number
  endSec: number
}

/** 播放器进度条上的章节（秒；endSec 缺省时延续到下一章或视频结尾） */
export interface PlayerChapter {
  startSec: number
  endSec?: number
  title?: string
  /** 章节封面图（可选；无帧预览时用于进度条悬停预览） */
  image?: string
}

/** 高能进度条采样点（timeSec 秒；value 为 0-1 相对强度） */
export interface PlayerHighlightPoint {
  timeSec: number
  value: number
}

/** 进度条悬停画面预览的雪碧图（按 cols × rows 排布的连续帧） */
export interface PlayerPreviewSheet {
  url: string
  cols: number
  rows: number
  /** 单帧像素宽 */
  cellWidth: number
  /** 单帧像素高 */
  cellHeight: number
  /** 该拼图首帧对应的时间（秒）；缺省时按前序拼图的帧数顺延 */
  startSec?: number
  /** 该拼图有效帧数；缺省为 cols × rows */
  frameCount?: number
}

/** 进度条悬停画面预览（时间轴拼图，供 PlayerProgressBar 渲染缩略帧） */
export interface PlayerPreview {
  /** 相邻帧时间间隔（秒） */
  intervalSec: number
  sheets: PlayerPreviewSheet[]
}

export interface PlayerState {
  status: PlayerStatus
  /** 当前打开的媒体地址（idle 时为空串） */
  url: string
  /** 当前播放进度（秒） */
  positionSec: number
  /** 总时长（秒）；0 表示未知 */
  durationSec: number
  paused: boolean
  buffering: boolean
  /** 音量 0-100 */
  volume: number
  muted: boolean
  /** 播放倍速 */
  rate: number
  /** 视频原始宽高（像素，0 表示未知） */
  width: number
  height: number
  /** 当前播放位置之后可继续播放的缓存时间（秒，`demuxer-cache-time - time-pos`，下限 0）；0 表示未知或无缓存 */
  cacheSec: number
  /** 真实已缓冲/可寻址区间列表（来自 mpv `demuxer-cache-state/seekable-ranges`），按时间升序，可能不连续 */
  bufferedRanges: PlayerBufferRange[]
  /** 当前网络缓冲/下载速度（字节/秒）；0 表示未知 */
  bufferSpeedBps: number
  /** 是否已有真实视频帧输出（false 时前端不挖洞，避免缓冲期看到透明窗口） */
  videoReady: boolean
  /** 片源帧率（0 表示未知） */
  containerFps: number
  /** 估算视频帧率（0 表示未知） */
  estimatedFps: number
  /** 当前硬件解码器（空串 / 'no' 表示软解） */
  hwdecCurrent: string
  /** 显示器刷新率（0 表示未知） */
  displayFps: number
  /** 累计丢帧数（排障参考） */
  frameDrops: number
  /** 解码器丢帧数（排障参考） */
  decoderFrameDrops: number
  /** 视频色彩原色（mpv video-params/primaries，如 bt.709 / bt.2020；空串 = 未知） */
  videoPrimaries: string
  /** 视频传输函数（mpv video-params/gamma，如 bt.1886 / pq / hlg；空串 = 未知） */
  videoGamma: string
  /** HDR 信号峰值（mpv video-params/sig-peak，SDR 约 1.0；0 = 未知） */
  videoSigPeak: number
  /** 输出侧目标原色（mpv video-target-params/primaries，回退 video-out-params；空串 = 未知） */
  videoOutPrimaries: string
  /** 输出侧传输函数（pq / hlg = 正在 HDR 输出；bt.1886 / bt.709 = SDR 输出） */
  videoOutGamma: string
  /** 输出侧峰值亮度（mpv video-target-params/sig-peak；0 = 未知） */
  videoOutSigPeak: number
  /** 可选音轨（来自 mpv track-list） */
  audioTracks: PlayerTrack[]
  /** 可选字幕轨（来自 mpv track-list） */
  subtitleTracks: PlayerTrack[]
  /** 当前音轨 id（'no' = 关闭） */
  activeAudioId: string
  /** 当前字幕轨 id（'no' = 关闭） */
  activeSubtitleId: string
  /** 失败原因（status=error 时） */
  error: string
}

/** 播放器可选轨道（字幕 / 音轨）：由后端 mpv `track-list` 枚举 */
export interface PlayerTrack {
  /** 轨道标识（选择时回传，与后端 mpv track id 对应） */
  id: string
  /** 展示名，如「简体中文」「English」「音轨 2」 */
  label: string
  /** 语言标记（可选，展示在名称右侧） */
  lang?: string
  /** 编码格式（可选，如 aac / subrip） */
  codec?: string
  /** 是否外挂字幕/音轨 */
  external?: boolean
}

/** 播放设置（持久化到 <app_data_dir>/player.json） */
export interface PlaybackPrefs {
  /** 硬件解码：auto-safe / d3d11va / auto / no */
  hwdec: string
  /** 上次退出时的音量 0-100（由播放器在关闭播放 / 退出应用时写回，设置页不再编辑） */
  volume: number
  /** 默认倍速 0.25-4 */
  rate: number
  /** 画质增强（Anime4K 超分）：off / lite / standard / strong（播放器页面开关） */
  enhance?: string
  /** 独立播放器窗口收回后的保留策略：releaseOnHide（省内存）/ keep5m / always */
  stageRetention?: string
  /** 隐藏但仍保留的会话的 mpv 解缓存上限（MB） */
  stageHiddenCacheMb?: number
  /** 设置文件版本（后端迁移旧版「默认音量」用，前端无需关心） */
  version?: number
}

/* ---------------- 播放缓存（HLS 边下边播） ---------------- */

/** 播放缓存保留策略（持久化到 <app_data_dir>/playback-cache.json） */
export interface PlaybackCachePrefs {
  /** 缓存总大小上限（字节）；0 = 不限制 */
  maxBytes: number
  /** 保留天数；0 = 不限制 */
  retentionDays: number
}

/** 播放缓存当前占用 + 生效策略（设置页展示） */
export interface PlaybackCacheStatus {
  /** 缓存根目录 */
  dir: string
  /** 当前占用字节数 */
  bytes: number
  /** 当前文件数 */
  files: number
  /** 生效的大小上限（0 = 不限制） */
  maxBytes: number
  /** 生效的保留天数（0 = 不限制） */
  retentionDays: number
}

/** 下载页「缓存」列表的一集（后端 CacheManifest + 磁盘统计聚合） */
export interface CachedEpisode {
  /** 缓存目录名（内容指纹），后续播放/下载/删除使用 */
  id: string
  /** 缓存目录绝对路径 */
  dir: string
  siteKey: string
  siteName?: string
  line: string
  vodId?: string
  epIndex: number
  name: string
  epTitle: string
  cover?: string
  bytes: number
  files: number
  segmentTotal: number
  segmentCached: number
  /** 视频/音频分片、init、密钥全部在本地 */
  complete: boolean
  /** 是否有原始 source（不完整时可以在线补流/下载） */
  hasSource: boolean
  lastUsedAt: number
  updatedAt: number
}

/** 缓存播放信息：完整缓存给离线 m3u8；否则回退 source */
export interface CachePlay {
  id: string
  url: string
  headers: Record<string, string>
  /** true = 本地 m3u8，不要再交给 HLS 代理 */
  forceDirect: boolean
  offline: boolean
  title: string
  info?: DownloadFileInfo
}

/* ---------------- 运行日志 ---------------- */

/** 一条运行日志（后端 logs_recent） */
export interface LogEntry {
  /** Unix 毫秒时间戳 */
  at: number
  /** info / warn / error */
  level: string
  text: string
}

/* ---------------- 解析进度（parse-progress 全局事件） ---------------- */

/** 解析/抓包阶段：准备 → 解析器 / 解析接口 / 超解析 → 抓包 → 完成 / 失败
 *  （`done` 目前为前端保留态，后端暂不 emit；整次成功/失败以 invoke 结果为准） */
export type ParsePhase = 'prepare' | 'parser' | 'request' | 'super' | 'sniff' | 'done' | 'error'

/** 单条进度的状态：开始 / 成功 / 失败 / 补充信息 */
export type ParseProgressStatus = 'start' | 'ok' | 'fail' | 'info'

/**
 * 后端 `parse-progress` 全局事件载荷（camelCase）。
 * 事件顺序不保证、也不保证全部出现，前端必须容错（只做追加展示，不依赖严格时序）。
 */
export interface ParseProgressEvent {
  /** 前端生成的请求 id：用于过滤「本次解析」的事件（多集/重试时不串台） */
  requestId: string
  /** 阶段 */
  phase: ParsePhase
  /** 状态 */
  status: ParseProgressStatus
  /** 中文短句，如「尝试解析器 量子」「捕获到媒体地址」 */
  title: string
  /** 可选补充：URL、错误、候选数等（可能很长，UI 需截断/折行） */
  detail?: string | null
  /** 后端视角：自本次解析开始的毫秒数（前端用它对齐本地计时） */
  elapsedMs: number
  /** 事件产生的绝对时间戳（毫秒）；当前 UI 未使用，保留给日志/排障 */
  atMs?: number
}

/* ---------------- 搜索 ---------------- */

export type SearchScope = 'current' | 'all'

/** 搜索命中：带上来源站点，前端据此跳转详情 */
export interface SearchHit extends VideoItem {
  siteKey: string
  siteName: string
}

/** 后端分页搜索结果（`search_page`）：首次检索会缓存 5 分钟，翻页不再重复请求站点 */
export interface SearchPageResult {
  items: SearchHit[]
  /** 本次检索的总命中数 */
  total: number
  /** 1-based 页码 */
  page: number
  pageSize: number
  hasMore: boolean
}

export interface SearchState {
  keyword: string
  scope: SearchScope
  loading: boolean
  error: string
  results: SearchHit[]
  searched: boolean
}

/** 搜索设置（<app_data_dir>/search.json）：跨源搜索线程数 */
export interface SearchPrefs {
  /** 并发请求的站点数（1-32） */
  threads: number
}

/** 出网代理模式（三选一，<app_data_dir>/network.json） */
export type NetworkMode = 'system' | 'direct' | 'custom'

/** 内置 GitHub 国内代理线路 */
export interface GithubMirrorInfo {
  id: string
  /** 展示名（通常是域名） */
  name: string
  /** 前缀（原始 GitHub URL 直接拼在后面） */
  prefix: string
  note: string
}

/** 一条 GitHub 国内线路的测速结果 */
export interface GithubProxyTestResult {
  id: string
  name: string
  prefix: string
  ok: boolean
  /** 首字节耗时（毫秒） */
  latencyMs: number
  /** 总耗时（毫秒） */
  totalMs: number
  /** 下载阶段估算速度（KB/s） */
  speedKbps: number
  sizeBytes: number
  error: string | null
}

/** 网络代理设置（后端返回含只读探测结果；GitHub 国内代理是独立开关） */
export interface NetworkPrefs {
  mode: NetworkMode
  /** 自定义 HTTP(S) 代理地址（如 http://127.0.0.1:7890） */
  customProxy: string
  /** 独立开关：GitHub 请求走国内代理线路（可和任意出网模式同时开启） */
  githubProxy: boolean
  /** 选中的 GitHub 国内线路 id */
  githubMirror: string
  /** 系统 / 环境变量探测到的代理地址（无则 null） */
  systemProxy: string | null
  /** 当前出网模式实际生效的代理地址（直连为 null） */
  activeProxy: string | null
  /** 可选 GitHub 国内代理线路 */
  githubMirrors: GithubMirrorInfo[]
}

/* ---------------- 抓包 / 调试 ---------------- */

/** VBox 自身 HTTP 请求日志（network_log；不是系统级抓包） */
export interface NetworkEvent {
  id: number
  atMs: number
  /** config / source / parse / spider / image / other */
  kind: string
  method: string
  url: string
  status?: number | null
  durationMs?: number | null
  size?: number | null
  error?: string | null
}

/* ---------------- 直播 ---------------- */

/** 频道的单个播放源（后端 LiveUrl） */
export interface LiveUrl {
  url: string
  /** 源名；文本里 `url$源名` 的 `$` 之后部分 */
  name?: string
}

/** 一个直播分组（后端 LiveGroup） */
export interface LiveGroup {
  key: string
  name: string
  /** 密码分组的密码；空串/缺省表示公开分组 */
  password?: string
  /** 组级 EPG 地址（m3u 头 x-tvg-url） */
  epg?: string
  channels?: LiveChannel[]
}

/** 单个直播频道（后端 LiveChannel；字段均为 camelCase） */
export interface LiveChannel {
  name: string
  logo?: string | null
  /** 频道级 EPG 标识：m3u 的 tvg-url，缺省回退 tvg-id */
  epg?: string
  /** 所属组 key（= LiveGroup.key） */
  groupKey?: string
  /** 多源地址（url + 源名），换源时按序取用 */
  urls?: LiveUrl[]
  ua?: string
  header?: Record<string, string>
  format?: string
  referer?: string
  origin?: string
  click?: string
  /** 频道级解析开关（预留） */
  parse?: number
  catchup?: unknown
  /** @deprecated 仅旧 mock 使用；真实频道请用 groupKey + name */
  id?: string
  /** @deprecated 仅旧 mock 使用 */
  nowPlaying?: string | null
  /** @deprecated 仅旧 mock 使用 */
  nextPlaying?: string | null
}

/** UI 用节目（live 页把 XMLTV 时间字符串规范化为毫秒） */
export interface EpgProgram {
  /** XMLTV channel 属性（台标 id / 频道标识，用于前端按频道过滤） */
  channel?: string
  title: string
  start?: number | null
  end?: number | null
}

/** live_epg 命令返回的 XMLTV 原始节目（start/end 为原串，如 `20261028120000 +0800`） */
export interface EpgProgramRaw {
  channel: string
  title: string
  start: string
  end: string
}

/* ---------------- 历史记录 ---------------- */

export interface HistoryItem {
  siteKey: string
  siteName: string
  id: string
  name: string
  cover?: string
  epIndex: number
  epTitle: string
  positionSec: number
  durationSec: number
  updatedAt: number
}

/** 历史记录保留策略：retentionDays=0 永久；maxItems=0 不限条数 */
export interface HistorySettings {
  retentionDays: number
  maxItems: number
}

export type HistoryFilter = 'all' | 'week' | 'earlier'

/* ---------------- 下载 ---------------- */

export type DownloadStatus = 'queued' | 'downloading' | 'paused' | 'completed' | 'failed'

export interface DownloadTask {
  id: string
  name: string
  epTitle: string
  siteKey: string
  /** 站点展示名（后端下载任务保存） */
  siteName?: string
  /** 线路 tab 名（如 hhyun / 夸克网盘；旧数据为空） */
  line?: string
  /** 影片 id（站点内唯一，用于播放/去重） */
  vodId?: string
  /** 全局集序号（0 起始） */
  epIndex?: number
  cover?: string
  status: DownloadStatus
  /** 0 - 100 */
  progress: number
  speedBps?: number
  /** 总字节数（未知时为空） */
  sizeBytes?: number
  /** 已下载字节数 */
  downloadedBytes?: number
  /** 完成后本地文件路径（HLS 为本地 playlist.m3u8） */
  filePath?: string
  /** 资源类型：file=直链文件，hls=m3u8 分片 */
  kind?: 'file' | 'hls'
  /** 0=普通下载；1=低优先级（播放时自动保存） */
  priority?: number
  error?: string
  createdAt: number
  updatedAt?: number
}

export type DownloadAction = 'pause' | 'resume' | 'cancel' | 'retry'

/** 下载时随视频保存的弹幕条目（时间 + 文本，可选模式 / 颜色） */
export interface DownloadDanmakuItem {
  /** 出现时间（毫秒） */
  timeMs: number
  text: string
  mode?: 'rtl' | 'ltr' | 'top' | 'bottom' | number
  color?: number | string
}

/** 新建下载任务参数（前端先解析直链，再交给后端下载） */
export interface DownloadStartPayload {
  siteKey: string
  siteName?: string
  /** 线路 tab 名（如 hhyun / 夸克网盘） */
  line?: string
  vodId?: string
  epIndex?: number
  /** 影片名 */
  name: string
  /** 单集标题 */
  epTitle: string
  cover?: string
  /** 已解析的直链（mp4 / m3u8 等） */
  url: string
  headers?: Record<string, string>
  /** 0=普通下载；1=低优先级（播放时自动保存） */
  priority?: number
  /** 按源解密密钥（base64/hex/spade_a）；提供时宿主在下载完成后解密为明文 MP4 */
  decryptKey?: string
  /** 随视频一起保存的弹幕；完成后落到 `<集名>.danmaku.json` */
  danmaku?: DownloadDanmakuItem[]
}

/**
 * 「查找该集已下载的本地成品」元信息（与后端 SavedFileInfo 对齐）。
 * 优先按 siteKey + vodId + epIndex 精确匹配；缺 siteKey/vodId 时退化为 name + epTitle。
 */
export interface DownloadFileInfo {
  siteKey: string
  siteName?: string
  /** 线路 tab 名（如 hhyun / 夸克网盘） */
  line?: string
  vodId?: string
  /** 全局集序号（0 起始） */
  epIndex?: number
  /** 影片名 */
  name: string
  epTitle?: string
  cover?: string
}

/** 下载/缓存目录设置：dir 当前目录，defaultDir 系统默认（文档/VBox），autoSave=播放时自动保存 */
export interface DownloadSettings {
  dir: string
  defaultDir: string
  autoSave: boolean
  /** 同时下载任务数（1-8，默认 1） */
  concurrency: number
  /** 全局下载限速 KB/s（0 = 不限速） */
  speedLimitKbps: number
  /** 自动保存任务低优先级（普通下载进行时让路） */
  autoSaveLowPriority: boolean
  /** 自动保存任务单独限速 KB/s（0 = 不额外限制） */
  autoSaveLimitKbps: number
}

/** 下载目录/缓存空间总览（设置页「空间管理」） */
export interface DownloadStorageStatus {
  dir: string
  /** 所在磁盘总容量（0=未知） */
  diskTotalBytes: number
  /** 所在磁盘剩余空间（0=未知） */
  diskFreeBytes: number
  /** 下载目录总占用 */
  usedBytes: number
  /** 播放缓存目录占用（下载目录/cache） */
  cacheBytes: number
  /** .part 残留占用 */
  partBytes: number
  /** 已完成文件总大小（仅统计仍存在的文件） */
  completedBytes: number
  partCount: number
  completedCount: number
}

/** 清理结果 */
export interface DownloadCleanupResult {
  removedFiles: number
  freedBytes: number
}

/* ---------------- 收藏 ---------------- */

/** 收藏的影片（按 siteKey + vodId 唯一） */
export interface FavoriteItem {
  siteKey: string
  /** 站点展示名（收藏时快照，站点移除后仍可展示） */
  siteName?: string
  vodId: string
  name: string
  cover?: string
  year?: string
  area?: string
  remark?: string
  createdAt: number
}

/** 收藏筛选：全部 / 本周收藏 / 更早 */
export type FavoriteFilter = 'all' | 'week' | 'earlier'

/* ---------------- 订阅设置 ---------------- */

/** 订阅相关设置（定时刷新间隔，0 = 关闭） */
export interface SubscriptionPrefs {
  refreshMinutes: number
}

/** 订阅导入结果 */
export interface ImportResult {
  imported: number
  skipped: number
  subscriptions: Subscription[]
}

/* ---------------- 源健康度 ---------------- */

/** 站点/线路的连续失败记录（后端 source_health.db） */
export interface SourceHealth {
  kind: 'site' | 'line'
  /** site key 或 线路 URL */
  key: string
  /** 最近一次记录时的展示名 */
  label: string
  /** 连续失败次数（成功一次清零） */
  failures: number
  /** 累计失败次数 */
  totalFailures: number
  lastError?: string
  /** 最近一次失败识别出的 catvod 稳定码（如 catvod.net.timeout） */
  lastCode?: string | null
  updatedAt: number
  /** 连续失败 >= 3，前端视为禁用 */
  disabled: boolean
}

/* ---------------- 主题 / UI ---------------- */

export type ThemeMode = 'system' | 'light' | 'dark'

/** 一套「配色」在亮/暗两种模式下的主题 class 名（与 styles/theme.scss 对应） */
export interface ThemeHue {
  key: string
  label: string
  light: string
  dark: string
  /** 用于设置页色块展示：主色 / 浅色 / 页面底色 / 深色 */
  colors: string[]
}

export type ToastLevel = 'info' | 'success' | 'warning' | 'error'

export interface ToastMessage {
  id: number
  text: string
  level: ToastLevel
  /** 点击后常显（暂停自动关闭），需用户手动点关闭 */
  pinned?: boolean
}

/** 窗口原生背景材质（互斥）：关闭 / 亚克力 / Mica / Mica Art（Mica Alt） */
export type WindowBackdropMode = 'off' | 'acrylic' | 'mica' | 'mica-art'

export interface UiPersist {
  mode: ThemeMode
  hue: string
  sidebarCollapsed?: boolean
  /** 窗口背景材质（Windows 桌面端默认 acrylic） */
  backdrop?: WindowBackdropMode
  /** 界面透明度（0=不透明，100=高透明；仅背景材质/背景图开启时生效） */
  backdropTransparency?: number
  /** 仅侧边栏与标题栏应用原生背景材质，内容区保持不透明 */
  backdropShellOnly?: boolean
  /** 自定义背景图（压缩后的 data URL） */
  backgroundImage?: string
  /** 背景图模糊半径（px） */
  backgroundBlur?: number
  /** 背景图遮罩浓度（0–100，越大越不透出背景图，保证文字可读） */
  backgroundMask?: number
  /** 界面缩放百分比（100–150，步进 5） */
  zoom?: number
  /** 旧版持久化字段：仅用于迁移到 backdrop */
  acrylic?: boolean
}

/* ---------------- 源 tab ---------------- */

/** 源的本机支持级别：local=本机可加载（含 JVM 兼容层）；python=Python 运行时未就绪；unsupported=其它 */
export type SiteSupportLevel = 'local' | 'python' | 'unsupported'

/** 一条线路 / 一个站点集合的源能力统计（设置页展示“本机可用 / 未适配”） */
export interface SiteStats {
  total: number
  local: number
  python: number
  unsupported: number
}

export interface SourceTabItem {
  key: string
  name: string
  type: number
  /** 本机是否可加载（Python 未就绪等为 false） */
  supported: boolean
  /** 本机不可用时的原因文案（统一“暂未适配”措辞） */
  reason?: string
  /** 支持但需要提示的能力范围（例：type3 仅 js spider 子集） */
  note?: string
  /** 该源的支持级别 */
  level?: SiteSupportLevel
}

/* ---------------- Python 运行时 ---------------- */

export interface PythonDependency {
  name: string
  module: string
  available: boolean
}

export interface PythonStatus {
  available: boolean
  label?: string | null
  version?: string | null
  preferred?: string | null
  /** 随应用集成的解释器路径（发布包内置时存在） */
  bundled?: string | null
  error?: string | null
  dependencies: PythonDependency[]
}

export interface JvmPoolStats {
  hosts: number
  maxHosts: number
  spawns: number
  hits: number
  reaped: number
  evicted: number
  calls: number
  failures: number
  sessions: number
}

  /** jar 蜘蛛（JRE 车道）的运行时状态。 */
export interface JvmStatus {
  available: boolean
  mode: 'primary' | 'fallback' | 'off'
  root?: string | null
  java?: string | null
  cacheDir: string
  pool: JvmPoolStats
  /** 运行期累计的缺类（ClassNotFoundException），按命中次数排序 */
  missingClasses: JvmMissingClass[]
  /** 运行期累计的缺失原语（类 / 方法 / 字段 / native），按命中次数排序 */
  missingPrimitives: JvmMissingPrimitive[]
  /** 兼容摘要：各类原语命中数 + 降级 jar 数 */
  compat?: {
    counts: Record<string, number>
    degradedJars: number
  }
  /** 兼容层缺口 jar（stubs-gap.jar）是否已生成 */
  gapStubs?: { path: string; present: boolean } | null
  /** 实际使用的 java 来自哪里：bundled / VBOX_JVM_JRE_ZIP / VBOX_JAVA_HOME / JAVA_HOME / PATH */
  javaSource?: string | null
  /** 实际使用的 java 版本（`java -version` 首行） */
  javaVersion?: string | null
  /** 正在进行的 dex→jar 转换数量 */
  activeConversions?: number
}

/** 兼容性遥测（L1）本机 spool 状态；默认不上传。 */
export interface TelemetryStatus {
  dir: string
  installId: string
  pendingJars: number
  pendingFailures: number
  endpoint: string | null
  uploadEnabled: boolean
}

/** 单个 dex→jar 转换的进度（后端 `convert_progress`）。 */
export interface JvmConvertProgress {
  key: string
  jar: string
  bytes: number
  totalClasses: number
  classesDone: number
  startedMs: number
  elapsedMs: number
  done: boolean
  ok: boolean
  error?: string | null
}

/** 转换进度快照：进行中的数量 + 最近若干条。 */
export interface JvmConvertSnapshot {
  active: number
  items: JvmConvertProgress[]
}

/** 单个 jar 的「订阅准备」结果（后端 `prepare`）。 */
export interface JvmPrepareJar {
  /** 配置里的 jar 字段（已去掉查询参数） */
  jar: string
  /** 这只 jar 覆盖多少个配置站点 */
  sites: number
  /** 转换产物是否直接命中缓存 */
  cached: boolean
  /** 转换后的 class jar 或原 jar */
  product: string
  /** 已安装的加固壳载荷（payloads/<sha>/inner.jar） */
  payload?: string | null
  ok: boolean
  elapsedMs: number
  error?: string | null
}

/** 一次「订阅准备」的汇总。 */
export interface JvmPrepareReport {
  jars: JvmPrepareJar[]
  elapsedMs: number
  /** 已有准备任务在跑（本次跳过） */
  skipped: boolean
  error?: string | null
}

/** 单个 jar 的准备阶段（设置页轮询用）。 */
export interface JvmPrepareProgress {
  jar: string
  /** 这只 jar 覆盖多少个配置站点 */
  sites: number
  /** 转换产物是否直接命中缓存 */
  cached: boolean
  /** pending / download / convert / convert-cached / warm / payload / done / error */
  stage: string
  done: boolean
  ok: boolean
  elapsedMs: number
  error?: string | null
}

/** 一次准备的整体进度快照。 */
export interface JvmPrepareSnapshot {
  running: boolean
  /** 不同的 jar 数量 */
  total: number
  /** 这些 jar 一共覆盖多少个站点 */
  sites: number
  finished: number
  /** 本次真正做了 dex→jar 转换的 jar 数 */
  converted: number
  /** 转换产物直接命中缓存的 jar 数 */
  reused: number
  elapsedMs: number
  jars: JvmPrepareProgress[]
  error?: string | null
}

/** 兼容层缺失的 Android/TVBox 类（诊断用） */
export interface JvmMissingClass {
  class: string
  hits: number
}

/** 缺失原语：类 / 方法 / 字段 / native（诊断与补兼容层的工作队列） */
export interface JvmMissingPrimitive {
  kind: 'class' | 'method' | 'field' | 'native'
  key: string
  hits: number
  /** 首次出现的上下文（后端已脱敏、截断） */
  sample?: string
}

export interface NodeStatus {
  available: boolean
  label?: string | null
  version?: string | null
  preferred?: string | null
  /** 随应用集成的 Node 路径（发布包内置时存在） */
  bundled?: string | null
  error?: string | null
}

/* ---------------- 外部工具 FFmpeg ---------------- */

/** FFmpeg 探测结果（后端 `ffmpeg_status`） */
export interface FfmpegStatus {
  /** 用户配置的路径（空串 = 自动） */
  path: string
  /** 实际解析到的可执行文件（配置 / 已下载 / 随包 / 环境变量 / PATH） */
  effective: string
  /** 来源：configured / managed / bundled / env / path */
  source: string
  /** `ffmpeg -version` 是否成功 */
  available: boolean
  /** 版本首行（可用时） */
  version?: string | null
  /** 失败原因（不可用时） */
  error?: string | null
  /** 随安装包集成的副本路径（存在时；发布包一般都有） */
  bundled?: string | null
  /** 已下载集成到本机的副本路径（存在时） */
  managed?: string | null
  /** 是否正在下载集成中 */
  provisioning: boolean
  /** 当前平台是否支持一键下载集成（目前仅 Windows x64） */
  canProvision: boolean
}

/** FFmpeg 一键集成下载进度（后端事件 `ffmpeg-provision`） */
export interface FfmpegProvisionProgress {
  /** download / verify / extract / done / error */
  phase: string
  /** 已下载字节 */
  downloaded: number
  /** 总字节（0 = 未知） */
  total: number
  /** 给用户看的一句话 */
  message: string
}

/* ---------------- 可选运行时在线安装 ---------------- */

export type RuntimeId = 'python' | 'node' | 'jvm' | 'ffmpeg'

/** 统一运行时状态（`runtime_catalog`） */
export interface RuntimeCatalogItem {
  id: RuntimeId
  label: string
  summary: string
  description: string
  version?: string | null
  available: boolean
  bundled: boolean
  managed: boolean
  /** bundled / managed / system / missing */
  source: string
  path?: string | null
  downloadSize: number
  downloadVersion?: string | null
  canInstall: boolean
  provisioning: boolean
  error?: string | null
}

/** 运行时下载安装进度（事件 `runtime-provision`） */
export interface RuntimeProvisionProgress {
  runtime: RuntimeId
  /** download / verify / extract / done / error */
  phase: string
  downloaded: number
  total: number
  message: string
}

/* ---------------- 在线字幕（弹窗搜索） ---------------- */

/** 在线字幕源（后端 `subtitle_sources`） */
export interface SubtitleSource {
  /** 源 id（搜索/下载时回传，如 "subhd"） */
  id: string
  /** 展示名，如 "SubHD" */
  name: string
  /** 一句话说明 */
  hint: string
}

/** 一条在线字幕搜索结果（后端 `subtitle_search`） */
export interface OnlineSubtitle {
  /** 站内 id（下载时回传） */
  id: string
  /** 源 id */
  source: string
  /** 片名 / 剧名 */
  title: string
  /** 字幕版本名（片源版本、语言、特效说明） */
  name: string
  /** 格式：ASS / SRT / SUP / SSA … */
  format: string
  /** 语言标签：双语 / 简体 / 繁体 / 英语 … */
  languages: string[]
  /** 来源徽标：官方字幕 / 其他来源 / 精选推荐 */
  origin: string
  /** 字幕组（可空） */
  group: string
  /** 文件大小（站点原样，如 "180k"） */
  size: string
  /** 下载次数（站点原样） */
  downloads: string
  /** 发布时间（站点原样） */
  date: string
  /** 发布人 */
  uploader: string
  /** 详情页地址 */
  pageUrl: string
}

/* ---------------- 插件（GLSL 着色器 / lavfi 滤镜） ---------------- */

/** 插件里的一个着色器条目（`contributes.shaders[]`） */
export interface PluginShaderInfo {
  id: string
  name: string
  /** 相对插件目录的 .glsl/.hook 文件 */
  files: string[]
  /** 低 / 中 / 高 */
  gpuLoad: string
  /** 是否允许与默认超分链叠加；false 表示替换默认超分算法（如 ArtCNN / FSRCNNX） */
  stackWithBuiltin: boolean
  /** 用途：upscale / hdr / sharpen / repair / style（可为空） */
  category: string
}

/** 插件里的一个 lavfi 滤镜条目（`contributes.videoFilters[]` / `audioFilters[]`） */
export interface PluginFilterInfo {
  id: string
  name: string
  /** 必须是 `lavfi=[...]` 形式 */
  graph: string
  gpuLoad: string
  /** 用途：upscale / hdr / sharpen / repair / style（可为空） */
  category: string
}

/** 插件列表里的一项（后端 `plugin_overview`） */
export interface PluginInfo {
  id: string
  name: string
  version: string
  /** shader / filter / bundle / 空 */
  type: string
  author: string
  description: string
  /** 插件主页（http/https，空串表示未提供） */
  homepage: string
  /** 随包内置插件（启动时自动安装/修复） */
  bundled: boolean
  minAppVersion: string
  enabled: boolean
  /** 控件面板内部字段：插件已由设置页启用，允许在控制栏里作为可选滤镜显示（与当前会话是否激活分开） */
  available?: boolean
  /** 启用顺序（小的先应用） */
  order: number
  /** enabled / disabled / error / invalid */
  status: string
  error: string
  shaders: PluginShaderInfo[]
  videoFilters: PluginFilterInfo[]
  audioFilters: PluginFilterInfo[]
  /** 当前选中的着色器预设 id（多预设插件） */
  preset: string
}

/** 插件总览（后端 `plugin_overview` / `plugin_rescan`） */
export interface PluginOverview {
  /** `<app_data_dir>/plugins` 绝对路径 */
  root: string
  /** 安全模式：`VBOX_DISABLE_PLUGINS=1` 时为 true */
  disabled: boolean
  /** 最近一次合成/应用失败的原因（空串表示正常） */
  lastError: string
  plugins: PluginInfo[]
}

/** 宿主弹幕接口 / 弹幕叠加层条目 */
export interface DanmakuRawItem {
  /** 出现时间（毫秒） */
  timeMs: number
  /** B 站弹幕模式：1-3 滚动、4 底部、5 顶部 */
  mode: number
  /** RGB 颜色（0xRRGGBB） */
  color: number
  text: string
}

export type DanmakuFontFamily = 'default' | 'sans' | 'serif' | 'kai' | 'round'

export interface DanmakuOverlayItem {
  id?: string
  timeMs: number
  text: string
  mode: 'rtl' | 'ltr' | 'top' | 'bottom'
  color?: string
  fontSize?: number
}

/** 宿主弹幕叠加层配置（原生播放器 / 插件 SDK 共用） */
export interface PluginDanmakuConfig {
  items: DanmakuOverlayItem[]
  enabled: boolean
  speed: number
  fontSize: number
  opacity: number
  area: 'quarter' | 'half' | 'threeQuarter' | 'full'
  fontFamily: DanmakuFontFamily
  fontWeight: number
  color: string
  epoch: number
}

/** 应用型插件宿主控制条：可选按钮/选集/分辨率等声明式配置 */
export interface PluginPlayerControlQuality {
  id: string
  label: string
  detail?: string
  badge?: string
}

export interface PluginPlayerControlEpisode {
  title: string
}

export interface PluginPlayerControlsConfig {
  buttons?: string[]
  episodes?: PluginPlayerControlEpisode[]
  /** 「选集」按钮不打开宿主内置选集浮层，点击时改为向插件派发 episodes 动作 */
  episodesExternal?: boolean
  activeEpisode?: number
  /** 覆盖上一集/上一项按钮禁用态；省略时按 episodes + activeEpisode 推导 */
  prevDisabled?: boolean
  nextDisabled?: boolean
  /** 控制条按钮行中渲染弹幕输入框；提交时派发 send-danmaku 动作 */
  danmakuInput?: boolean
  danmakuInputPlaceholder?: string
  qualities?: PluginPlayerControlQuality[]
  activeQuality?: string
  loop?: boolean
  danmaku?: boolean
  /** 兼容保留：控制栏弹幕按钮始终悬停展开宿主原版弹幕设置弹层，点击切换开关 */
  danmakuSettings?: boolean
  danmakuOpacity?: number
  danmakuSpeed?: number
  danmakuFontSize?: number
  danmakuArea?: 'quarter' | 'half' | 'threeQuarter' | 'full'
  danmakuFontFamily?: DanmakuFontFamily
  danmakuFontWeight?: number
  danmakuColor?: string
  /** 当前集下载状态：downloading 下载/排队中（图标播放动画）；paused 已暂停 */
  downloadState?: 'idle' | 'downloading' | 'paused'
  miniProgress?: boolean
  introSec?: number | null
  outroSec?: number | null
  /** 章节进度条：章节起点/终点、标题与可选章节封面（按时间升序渲染章节刻度与悬停章节名） */
  chapters?: PlayerChapter[]
  /** 高能进度条：按时间分布的 0-1 热度采样点，渲染为进度条上方曲线 */
  highlightPoints?: PlayerHighlightPoint[]
  /** 进度条悬停画面预览（时间轴雪碧图）；null 表示清除 */
  preview?: PlayerPreview | null
  hidden?: boolean
  /** 插件侧加载/切集阶段：保持控制条显示，不自动隐藏 */
  loading?: boolean
  /** 鼠标悬停在插件自绘 UI 区域（顶栏/信息区/互动栏）时保持控制条显示 */
  hovering?: boolean
}

/** 应用型插件宿主控制条：转发给插件或原生执行的动作 */
export interface PluginPlayerControlsAction {
  controlsId: string
  type: string
  index?: number
  qualityId?: string
  area?: 'quarter' | 'half' | 'threeQuarter' | 'full'
  fontFamily?: DanmakuFontFamily
  fontWeight?: number
  color?: string
  value?: number
  muted?: boolean
  /** send-danmaku 动作附带的弹幕文本 */
  text?: string
}

/** 应用型插件在左侧导航里新增的入口 */
export interface AppPluginNav {
  id: string
  title: string
  icon: string | null
  page: string
  order: number
}

/** 应用型插件清单（后端 `ext_*` 返回的扁平化详情） */
export interface AppPluginDetails {
  id: string
  name: string
  version: string
  /** 兼容的宿主 SDK 范围 */
  sdk: string
  /** 入口 HTML（相对插件目录） */
  entry: string
  /** data URL（png/webp/jpg），null 表示未提供 */
  icon: string | null
  description: string
  author: string
  authorUrl: string
  homepage: string
  license: string
  permissions: string[]
  net: string[]
  nav: AppPluginNav[]
}

/** 已安装的应用型插件 */
/** 单个插件的代理模式：跟随全局 / 直连 / 系统代理 / 自定义代理 */
export type PluginProxyMode = 'global' | 'direct' | 'system' | 'custom'

export interface AppPluginSettings {
  /** 代理模式 */
  proxyMode: PluginProxyMode
  /** 自定义代理地址（仅 proxyMode=custom 时生效） */
  customProxy: string
  /** 用户手动禁用、当前不生效的权限（清单声明的子集） */
  disabledPermissions: string[]
  /** 当前实际生效的权限（= permissions - disabledPermissions） */
  effectivePermissions: string[]
}

export interface AppPluginInfo extends AppPluginDetails, AppPluginSettings {
  enabled: boolean
  installedAt: number
  /** `local` 或安装来源 URL */
  source: string
}

/** 待确认的插件包预览（安装前） */
export interface AppPluginPreview extends AppPluginDetails {
  /** 提交 / 取消本次导入的临时令牌 */
  token: string
  size: number
  isUpdate: boolean
  isDowngrade: boolean
  oldVersion: string | null
  /** 相对已安装版本的新增权限；全新安装时为空（应展示全部 permissions） */
  addedPermissions: string[]
  /** 相对已安装版本的新增主机白名单；全新安装时为空 */
  addedNet: string[]
  source: string
}

/** 应用型插件总览（后端 `ext_overview`） */
export interface AppPluginOverview {
  /** `<app_data_dir>/extensions` 绝对路径 */
  root: string
  /** `<app_data_dir>/extensions-data` 绝对路径 */
  dataRoot: string
  /** 宿主提供的插件 SDK 版本 */
  sdkVersion: string
  /** 安全模式：`VBOX_DISABLE_APP_PLUGINS=1` 时为 true */
  disabled: boolean
  lastError: string
  plugins: AppPluginInfo[]
}

/** 插件仓库索引中的一个版本（仅用于列表预览，安装以包内 plugin.json 为准） */
export interface AppPluginRepoVersion {
  version: string
  sdk: string
  download: string
  sha256: string
  size: number | null
  publishedAt: string | null
  permissions: string[]
  net: string[]
}

/** 插件仓库列表中的插件条目（已合并当前宿主兼容版本与已安装状态） */
export interface AppPluginRepoPlugin {
  id: string
  name: string
  summary: string
  /** 索引声明的插件分类（可省略；前端会按名称/简介回退分类） */
  categories?: string[]
  icon: string | null
  homepage: string | null
  /** 索引声明的全部版本，按版本号降序 */
  versions: AppPluginRepoVersion[]
  /** 当前宿主 SDK 兼容的最新版本；无兼容版本时为 null */
  latest: AppPluginRepoVersion | null
  installedVersion: string | null
  updateAvailable: boolean
  /** 仓库索引声明为隐藏条目：不在插件市场列表展示，仍参与更新检测与安装 */
  hidden: boolean
  /** 所属仓库索引地址 */
  source: string
  official: boolean
}

/** 一个插件仓库的读取结果；失败时 plugins 为空，error 给出原因 */
export interface AppPluginRepoEntry {
  url: string
  official: boolean
  error: string | null
  plugins: AppPluginRepoPlugin[]
}

/** 插件仓库总览（后端 `ext_repo_refresh`） */
export interface AppPluginRepoOverview {
  repos: AppPluginRepoEntry[]
}

/** 已打开的插件独立窗口（Tauri `plugin-window-*` 命令 / 事件） */
export interface PluginWindowInfo {
  key: string
  page: string
}

/** 插件文件选择器返回的本地文件（仅由宿主原生文件对话框产生） */
export interface ExtPickedFile {
  path: string
  name: string
  size: number
}

export interface ExtFileFilter {
  name: string
  extensions: string[]
}

export interface ExtFilePickOptions {
  title?: string
  filters?: ExtFileFilter[]
  multiple?: boolean
}

/** 运行时打开的插件会话（已安装插件或开发插件） */
export interface ExtSessionInfo {
  sessionId: string
  /** 安装插件为插件 ID；开发插件为按目录生成的稳定 dev- key */
  key: string
  pluginId: string
  name: string
  version: string
  entry: string
  isDev: boolean
  /** Vite dev server 会话使用的隔离文档源；目录开发插件为 null */
  devBase: string | null
  permissions: string[]
  net: string[]
  contributes: {
    nav: AppPluginNav[]
  }
}

/** 已登记的开发插件（本地目录，不复制、不安装；跨重启持久化） */
export interface ExtDevSessionInfo {
  key: string
  root: string
  pluginId: string
  name: string
  version: string
  entry: string
  /** 清单声明图标的 data URL；未声明确认或文件缺失时为 null */
  icon: string | null
  /** 生效中的 Vite/dev server 地址；为空表示加载目录中的 dist 静态文件 */
  devServer: string | null
  enabled: boolean
  available: boolean
  /** 清单或目录不可用时的错误说明 */
  error: string | null
  permissions: string[]
  net: string[]
  contributes: {
    nav: AppPluginNav[]
  }
  proxyMode: PluginProxyMode
  customProxy: string
  disabledPermissions: string[]
  effectivePermissions: string[]
}

/** 经宿主代理完成的 HTTP 响应（body 为 base64） */
export interface ExtNetResponse {
  status: number
  statusText: string
  headers: Record<string, string>
  bodyBase64: string
  url: string
}

/** 插件存储读取结果 */
export interface ExtStorageResult {
  found: boolean
  value?: unknown
}

/** 插件播放缓存条目（player.cache） */
export interface ExtCacheEntry {
  value: unknown
  savedAt: number
  expiresAt: number
}

/** 插件播放缓存写入选项 */
export interface ExtCacheSetOptions {
  /** 相对 TTL 秒数（宿主夹到 60–604800，默认 86400） */
  ttlSec?: number
  /** 绝对过期时间戳（Unix 毫秒）；与 ttlSec 计算值取较早者 */
  expiresAt?: number
}

/** 按 catvod 稳定码聚合的失败统计（设置页「错误码分布」） */
export interface ErrorCodeStat {
  code: string
  /** 当前仍带该码的源数量 */
  sources: number
  /** 该码对应的累计失败次数 */
  failures: number
}

/** 一次源失败事件（设置页「最近失败事件」） */
export interface ErrorEvent {
  kind: string
  key: string
  label: string
  code: string | null
  /** 原始错误文本（含站点/jar 身份）；历史事件可能为空 */
  message: string | null
  createdAt: number
}

/** 某天的请求成败计数（设置页「近 7 天」趋势） */
export interface DailyStat {
  day: string
  ok: number
  fail: number
}

/* ---------------- 网盘账号登录（W13） ---------------- */

/** 二维码 / 设备码票据（后端安全视图：内部 uid/sign/device_code 不下发前端） */
export interface PanQrTicket {
  ticket_id: string
  /** qr_code = 二维码内容；device_code = 设备码（content 为验证地址） */
  kind: 'qr_code' | 'device_code'
  /** 二维码要编码的 URL，或设备码验证地址 */
  content: string
  /** 二维码图片地址（115 官方接口） */
  image_url: string
  /** 本地渲染的可扫二维码 data URL（夸克/UC/迅雷设备码均有） */
  qr_image: string
  /** 有效期（秒） */
  expires_in: number
  /** 过期时刻（Unix 秒；0 表示未知） */
  expires_at: number
}

/** 账号状态（W14 账号卡片徽标） */
export type PanAccountStatus = 'connected' | 'expired' | 'not_logged_in'

/** 账号摘要：凭据只留在后端，这里只有掩码与状态 */
export interface PanAccountView {
  account_id: string
  provider: string
  display_name: string | null
  /** 账号标识掩码（u***88 / 138****678） */
  masked_id: string | null
  status: PanAccountStatus
  /** 最后更新时间（Unix 秒） */
  updated_at: number
}

/** 登录轮询结果（成功时已落盘加密凭据，只回账号摘要） */
export type PanLoginPollResult =
  | { state: 'waiting' }
  | { state: 'scanned' }
  | { state: 'success'; account: PanAccountView }
  | { state: 'expired' }
  | { state: 'failure'; message: string }

/** 单个 provider 的登录能力 */
export interface PanLoginProvider {
  provider: string
  /** 支持协议登录（login_start / login_poll） */
  protocol: boolean
  /** 有网页登录兜底（open_web_login） */
  webLogin: boolean
}

/** 豆瓣主创（演员/导演）条目：点播详情页「演员真实照片」用 */
export interface DoubanPerson {
  name: string
  role?: string | null
  avatar?: string | null
}

/** 豆瓣条目元信息：详情页「影视信息」用 */
export interface DoubanSubjectMeta {
  /** 豆瓣评分（一位小数） */
  rating?: string | null
  /** 评价人数 */
  ratingCount?: number | null
  genres: string[]
  pubdate?: string | null
  durations: string[]
  countries: string[]
  languages: string[]
}

/** 详情页豆瓣扩展数据：主创照片 / 剧照 / 影视信息（一次请求返回） */
export interface DoubanSubjectDetail {
  people: DoubanPerson[]
  stills: string[]
  meta: DoubanSubjectMeta
}
