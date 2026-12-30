/**
 * VBox 应用型插件 SDK 类型声明（插件规范 v1.1 契约；当前宿主 SDK 1.14.0）
 *
 * 用法：把本文件复制到插件工程的 src/vbox-api.d.ts（保持 .d.ts 后缀即可），
 * TypeScript 会自动获得 window.vbox 的类型；不需要 import。
 *
 * 注意：
 * - 本文件是规范的一部分，不是宿主已经实现完成的证据。标「规划」的能力
 *   需要宿主版本支持，运行时先用 vbox.supports() 检测。
 * - 仅声明公开桥接 API；插件不得直接调用 Tauri IPC 或浏览器原生网络。
 */

interface Window {
  /** 宿主在页面脚本执行前注入的只读 SDK 对象 */
  readonly vbox: VBoxSdk
}

/* ---------------- 基础元信息 ---------------- */

interface VBoxSdk {
  readonly app: VBoxAppInfo
  /** 宿主系统时钟（system.clock 能力） */
  readonly system: VBoxSystem
  readonly theme: VBoxTheme
  readonly ui: VBoxUi
  readonly log: VBoxLog
  readonly net: VBoxNet
  /** 同步加密/哈希原语（纯本地计算，无需权限、不走网络） */
  readonly crypto: VBoxCrypto | null
  readonly media: VBoxMedia
  readonly player: VBoxPlayer
  readonly danmaku: VBoxDanmaku
  readonly download: VBoxDownload
  readonly filters: VBoxFilters
  readonly storage: VBoxStorage
  readonly history: VBoxHistory
  readonly favorites: VBoxFavorites
  readonly auth: VBoxAuth
  readonly files: VBoxFiles
  /** 宿主是否实现某能力（不代表已授予对应权限） */
  supports(capability: VBoxCapability | string): boolean
}

interface VBoxAppInfo {
  /** 插件 id，与 plugin.json 一致 */
  readonly id: string
  readonly name: string
  readonly version: string
  /** 宿主实现的 SDK 版本（语义化版本） */
  readonly sdkVersion: string
  /** VBox 应用版本 */
  readonly hostVersion: string
  /** 是否以开发模式（未打包）加载 */
  readonly isDev: boolean
  /**
   * 宿主窗口角色（SDK 1.7.0+）：'main' 主窗口 / 'popup' 独立插件窗口。
   * 旧宿主可能没有该字段，按 'main' 处理；独立窗口是新的 iframe 会话，
   * 与主窗口共享 vbox.storage 与插件 Cookie 容器，可用于状态接力。
   */
  readonly windowKind?: 'main' | 'popup'
}

/* ---------------- 系统时钟（system.clock） ---------------- */

interface VBoxSystemClock {
  /** 宿主当前 UTC 毫秒时间戳 */
  epochMs: number
  /** 宿主本地时间（24 小时制 HH:mm:ss） */
  time: string
  /** 宿主本地时区相对 UTC 的分钟偏移（东为正，如北京时间 480） */
  utcOffsetMinutes: number
  /** 宿主本地 IANA 时区名（未知为空串） */
  timeZone: string
}

interface VBoxSystem {
  /** 读取宿主当前系统时钟；调用前用 vbox.supports('system.clock') 检测 */
  clock(): Promise<VBoxSystemClock>
}

type VBoxCapability =
  | 'net'
  | 'crypto'
  | 'media.image'
  | 'media.prefetch'
  | 'media.stream'
  | 'player.overlay'
  | 'player.embed'
  | 'player.controls'
  | 'player.surface'
  | 'player.tracks'
  | 'player.cache'
  | 'danmaku'
  | 'download'
  | 'filters'
  | 'storage'
  | 'history'
  | 'favorites'
  | 'auth.login'
  | 'auth.token'
  | 'files.pick'
  | 'ui'
  | 'ui.kit'
  | 'log'
  | 'theme'
  | 'system.clock'

/* ---------------- 错误 ---------------- */

type VBoxErrorCode =
  | 'E_PERMISSION_DENIED'
  | 'E_NOT_ALLOWED'
  | 'E_NOT_SUPPORTED'
  | 'E_INVALID_ARGUMENT'
  | 'E_NOT_FOUND'
  | 'E_BUSY'
  | 'E_TIMEOUT'
  | 'E_NETWORK'
  | 'E_HTTP'
  | 'E_DECODE'
  | 'E_CANCELLED'
  | 'E_PLAYER'
  | 'E_STORAGE_QUOTA'
  | 'E_INTERNAL'

/** 所有失败操作 reject 的错误形态；用 code 判断，不要解析 message 文本 */
interface VBoxError extends Error {
  readonly code: VBoxErrorCode
  readonly details?: Record<string, unknown>
}

/* ---------------- 加密原语（同步、纯本地） ---------------- */

/**
 * 宿主 crypto.Buffer 返回的 Buffer 形态（buffer polyfill 子类）。
 * 可按 Uint8Array 使用，同时支持常用 Node Buffer 读写/编码方法。
 */
interface VBoxCryptoBuffer extends Uint8Array<ArrayBuffer> {
  toString(encoding?: string, start?: number, end?: number): string
  equals(other: Uint8Array): boolean
  compare(other: Uint8Array): number
  copy(target: Uint8Array, targetStart?: number, sourceStart?: number, sourceEnd?: number): number
  fill(value: number | string | Uint8Array, start?: number, end?: number, encoding?: string): this
  write(string: string, offset?: number, length?: number, encoding?: string): number
  readUInt8(offset?: number): number
  readUInt16LE(offset?: number): number
  readUInt16BE(offset?: number): number
  readUInt32LE(offset?: number): number
  readUInt32BE(offset?: number): number
  readInt8(offset?: number): number
  readInt16LE(offset?: number): number
  readInt16BE(offset?: number): number
  readInt32LE(offset?: number): number
  readInt32BE(offset?: number): number
  readFloatLE(offset?: number): number
  readFloatBE(offset?: number): number
  readDoubleLE(offset?: number): number
  readDoubleBE(offset?: number): number
  writeUInt8(value: number, offset?: number): number
  writeUInt16LE(value: number, offset?: number): number
  writeUInt16BE(value: number, offset?: number): number
  writeUInt32LE(value: number, offset?: number): number
  writeUInt32BE(value: number, offset?: number): number
  writeInt8(value: number, offset?: number): number
  writeInt16LE(value: number, offset?: number): number
  writeInt16BE(value: number, offset?: number): number
  writeInt32LE(value: number, offset?: number): number
  writeInt32BE(value: number, offset?: number): number
  writeFloatLE(value: number, offset?: number): number
  writeFloatBE(value: number, offset?: number): number
  writeDoubleLE(value: number, offset?: number): number
  writeDoubleBE(value: number, offset?: number): number
  swap16(): VBoxCryptoBuffer
  swap32(): VBoxCryptoBuffer
  swap64(): VBoxCryptoBuffer
  indexOf(value: string | number | Uint8Array, byteOffset?: number, encoding?: string): number
  includes(value: string | number | Uint8Array, byteOffset?: number, encoding?: string): boolean
  slice(start?: number, end?: number): VBoxCryptoBuffer
  subarray(start?: number, end?: number): VBoxCryptoBuffer
}

interface VBoxCryptoBufferConstructor {
  from(arrayBuffer: ArrayBuffer, byteOffset?: number, length?: number): VBoxCryptoBuffer
  from(data: Uint8Array | string | number[], encoding?: string): VBoxCryptoBuffer
  alloc(size: number, fill?: number | string | Uint8Array, encoding?: string): VBoxCryptoBuffer
  allocUnsafe(size: number): VBoxCryptoBuffer
  concat(list: readonly Uint8Array[], totalLength?: number): VBoxCryptoBuffer
  isBuffer(value: unknown): value is VBoxCryptoBuffer
  byteLength(value: string | Uint8Array | ArrayBuffer, encoding?: string): number
  compare(a: Uint8Array, b: Uint8Array): number
}

/**
 * 宿主注入的同步加密/编码工具。全部为同步函数，不产生网络请求、不需要权限，
 * 适合在签名算法中高频调用（不走 postMessage，避免异步往返开销）。
 * 输入接受 Uint8Array / ArrayBuffer / string（按 UTF-8）；返回值是 Buffer，
 * 即 Uint8Array 的子类，可直接当 Uint8Array 使用，也带 toString('hex'|'base64')
 * 与 readUInt32LE / writeUInt32BE 等常用 Buffer 方法。
 * 在浏览器环境下由宿主注入；用 vbox.supports('crypto') 检测，缺失时为 null。
 */
interface VBoxCrypto {
  /** buffer polyfill 的 Buffer 构造器（可用于 concat/alloc/readUInt32LE 等） */
  readonly Buffer: VBoxCryptoBufferConstructor
  md5(data: Uint8Array | ArrayBuffer | string): VBoxCryptoBuffer
  sha256(data: Uint8Array | ArrayBuffer | string): VBoxCryptoBuffer
  sha512(data: Uint8Array | ArrayBuffer | string): VBoxCryptoBuffer
  /** 国密 SM3（GB/T 32905-2016） */
  sm3(data: Uint8Array | ArrayBuffer | string): VBoxCryptoBuffer
  /** AES-CBC 加密，无填充（调用方自行 PKCS#7  padding） */
  aesCbcEncryptNoPad(key: Uint8Array, iv: Uint8Array, data: Uint8Array): VBoxCryptoBuffer
  /** AES-CBC 解密，无填充 */
  aesCbcDecryptNoPad(key: Uint8Array, iv: Uint8Array, data: Uint8Array): VBoxCryptoBuffer
  /** AES-ECB 加密，无填充（SDK 1.11.0） */
  aesEcbEncryptNoPad(key: Uint8Array, data: Uint8Array): VBoxCryptoBuffer
  /** AES-ECB 解密，无填充（SDK 1.11.0） */
  aesEcbDecryptNoPad(key: Uint8Array, data: Uint8Array): VBoxCryptoBuffer
  /** HMAC-SHA256，返回 32 字节摘要（SDK 1.11.0） */
  hmacSha256(key: Uint8Array | ArrayBuffer | string, data: Uint8Array | ArrayBuffer | string): VBoxCryptoBuffer
  gzipSync(data: Uint8Array | ArrayBuffer | string, options?: { level?: number }): VBoxCryptoBuffer
  gunzipSync(data: Uint8Array | ArrayBuffer): VBoxCryptoBuffer
  /** 密码学安全随机字节；count 会被钳制到 0..1048576 */
  randomBytes(count: number): VBoxCryptoBuffer
  base64Encode(data: Uint8Array | ArrayBuffer | string): string
  base64Decode(text: string): VBoxCryptoBuffer
  hexEncode(data: Uint8Array | ArrayBuffer | string): string
  hexDecode(text: string): VBoxCryptoBuffer
  /** 生成 RFC 4122 v4 UUID */
  uuid(): string
  /** 32 位小端字节序 */
  le32(n: number): VBoxCryptoBuffer
  /** JSON.parse，但把 16 位以上的整数转成字符串避免精度丢失 */
  parseExactJSON<T = unknown>(text: string): T
}

/* ---------------- 主题 ---------------- */

type VBoxThemeMode = 'light' | 'dark'

interface VBoxTheme {
  readonly mode: VBoxThemeMode
  /** 当前设计 token 键值（键名以 -- 开头，只读快照） */
  readonly tokens: Readonly<Record<string, string>>
  /** 主题（亮暗或配色）变化时触发；返回取消监听函数 */
  onChange(listener: (mode: VBoxThemeMode) => void): () => void
}

/* ---------------- 宿主 UI / 日志 ---------------- */

type VBoxToastType = 'info' | 'success' | 'warning' | 'error'

interface VBoxToastOptions {
  type?: VBoxToastType
  /** 毫秒，默认 2500，范围 1500–8000 */
  duration?: number
}

interface VBoxConfirmOptions {
  title?: string
  message: string
  confirmText?: string
  cancelText?: string
  /** 确认按钮使用危险色 */
  danger?: boolean
}

interface VBoxPosterCardAction {
  /** 按钮文本（纯文本） */
  label?: string
  /** label 的别名 */
  text?: string
  ariaLabel?: string
  title?: string
  disabled?: boolean
  onClick?: (event: MouseEvent) => void
}

interface VBoxPosterCardBadge {
  text: string
  /** progress = 播放进度胶囊（白字）；rating = 评分（金色） */
  tone?: 'progress' | 'rating'
}

interface VBoxPosterCardOptions {
  title: string
  /** 封面 URL（远程图片请先走 vbox.media.image() 换成代理地址） */
  cover?: string | null
  alt?: string
  badge?: VBoxPosterCardBadge | string | null
  /** 封面底部进度百分比 0-100 */
  progress?: number
  subtitle?: string
  description?: string
  hint?: string
  disabled?: boolean
  ariaLabel?: string
  actions?: VBoxPosterCardAction[]
  onOpen?: () => void
}

interface VBoxUi {
  /** VBox SDK UI Kit 版本（当前 1.3.0） */
  readonly kitVersion: string
  /**
   * 创建与 VBox 首页一致的海报卡片 DOM（结构使用 SDK 注入的 vbox-ui-kit 样式）。
   * 插件侧组件也可以直接使用公开类名：
   * .vbox-card / .vbox-panel（--inset）/ .vbox-tag / .vbox-toolbar / .vbox-toolbar__sep /
   * .vbox-icon-btn / .vbox-segmented（--inset / --wrap / is-scrollable）/ .vbox-segmented__viewport /
   * .vbox-segmented__item（is-active / is-muted）/ .vbox-segmented__count（--alert）/
   * .vbox-btn（--primary / --danger / --quiet / --sm / --lg / --circle）/
   * .vbox-icon-btn--soft / .vbox-sr-only / .vbox-input-wrap /
   * .vbox-notice / .vbox-empty / .vbox-stat-grid /
   * .vbox-page-scroll / .vbox-page-scroll--fill / .vbox-page-fixed / .vbox-page-content / .vbox-page-body /
   * .vbox-page-head（is-sticky / is-wrap，__lead / __tools） /
   * .vbox-page-header、__back、__back--titled、__back-sep、__title、__name、__sep、__meta、__spacer、__tools /
   * .vbox-search-page / .vbox-search-top / .vbox-search-bar / .vbox-search-history /
   * .vbox-search-hot / .vbox-search-hot-tags / .vbox-search-hot-tag / .vbox-search-hot-icon /
   * .vbox-search-hot-rank / .vbox-search-chip / .vbox-search-chip__pick / .vbox-search-chip__remove /
   * .vbox-search-results / .vbox-search-panel-head / .vbox-search-panel-title / .vbox-search-clear /
   * .vbox-search-result-head / .vbox-search-result-scroll /
   * .vbox-poster-grid / .vbox-poster-skeleton /
   * .vbox-poster-card、__cover、__img、__fallback、__badge、__actions、__action、
   * __progress、__progress-fill、__meta、__title、__line、__line--desc。
   *
   * 搜索页约定：顶部使用 .vbox-page-header（返回胶囊可带标题 + 右侧胶囊搜索框）；
   * 其下 .vbox-search-top 固定高度，左热搜（主区域）/ 右搜索历史（约 34%）；
   * 热搜用 .vbox-search-hot-tag + .vbox-search-hot-icon（热度只染小图标，不铺整块底色，
   * 自然换行，滚动区只露 3 行）；历史 .vbox-search-chip__pick 完整显示关键词不截断。
   * 局部滚动区统一用 ElScrollbar（避免原生滚动条样式不统一）。
   *
   * 视频叠层约定：宿主内嵌播放时插件 iframe 是透明视频洞。推荐在页面根节点固定一个
   * 不随内容滚动的透明挖空元素（所有视频/切集复用同一元素），由插件 DOM 封面与
   * 淡入淡出过渡遮挡切换过程，不要依赖宿主滚动冻结。覆盖层避免使用
   * backdrop-filter（滚动/重绘时合成层反复计算会让背景视频闪烁）；横向滚动等
   * 局部滚动容器优先用 transform 平移。
   *
   * 插件运行在无 allow-forms 的沙箱 iframe 中：不要依赖原生 <form> submit，
   * 搜索/提交按钮直接 @click 调用，Enter 用 @keydown.enter 自行处理。
   * 所有间距 / 圆角 / 字号优先使用 --space-* / --radius-* / --fs-* token。
   *
   * .vbox-page-header 是与收藏等列表页一致的浮动胶囊组：无标题时是 40px 圆形返回胶囊
   * （直接子元素 .vbox-icon-btn 或 __back）；有标题时用 __back--titled 在返回胶囊内用
   * __back-sep 竖线分隔并合并标题（__name / __sep / __meta）；右侧工具胶囊为 .vbox-toolbar。
   * 放进 .vbox-toolbar 内的 .vbox-icon-btn 自动变为 32px、--surface-2 底且无投影。
   */
  posterCard(options: VBoxPosterCardOptions): HTMLElement
  /** 轻提示，纯文本 */
  toast(message: string, options?: VBoxToastOptions): void
  /** 宿主原生确认框；点确定返回 true，取消/Esc/关闭返回 false */
  confirm(options: VBoxConfirmOptions): Promise<boolean>
  /** 复制文本到系统剪贴板 */
  copyText(text: string): Promise<void>
  /** 用系统默认浏览器打开 http(s) 链接（用户手势内调用） */
  openUrl(url: string): Promise<void>
}

interface VBoxLog {
  debug(...args: unknown[]): void
  info(...args: unknown[]): void
  warn(...args: unknown[]): void
  error(...args: unknown[]): void
}

/* ---------------- 网络 ---------------- */

type VBoxHttpMethod = 'GET' | 'POST' | 'PUT' | 'PATCH' | 'DELETE' | 'HEAD'
type VBoxResponseType = 'text' | 'json' | 'bytes'
type VBoxQueryValue = string | number | boolean | null | undefined

interface VBoxRequest {
  url: string
  method?: VBoxHttpMethod
  /** 自定义请求头；Cookie / Host 等宿主管理的头会被忽略 */
  headers?: Record<string, string>
  /** 自动拼接到 URL 查询串；null / undefined 项跳过 */
  query?: Record<string, VBoxQueryValue>
  body?: string | ArrayBuffer | Uint8Array | URLSearchParams
  /** 默认 text；bytes 返回 ArrayBuffer；json 解析失败抛 E_DECODE */
  responseType?: VBoxResponseType
  /** 毫秒，默认 15000，最大 60000 */
  timeoutMs?: number
  /**
   * 重定向策略，默认 'follow'（宿主自动跟随，每跳仍受 net 白名单约束）。
   * 'manual' 时不跟随：直接返回 3xx 状态与 Location 响应头，由插件自行处理。
   */
  redirect?: 'follow' | 'manual'
}

type VBoxRequestInit = Omit<VBoxRequest, 'url' | 'responseType'>

interface VBoxResponse<T = unknown> {
  status: number
  statusText: string
  /** 响应头，键名小写；set-cookie 不会暴露 */
  headers: Record<string, string>
  data: T
  /** 最终地址（跟随重定向后） */
  url: string
}

interface VBoxNet {
  /**
   * 发起 HTTP 请求。request() 对 4xx/5xx 不 reject，由插件检查 status；
   * 网络失败、超时、白名单外地址等仍然 reject。
   * 登录后的 Cookie 由宿主按插件会话自动附带、Set-Cookie 自动持久化，
   * 插件无法读写 Cookie 明文（需登录时先用 vbox.auth.openLogin）。
   */
  request<T = string>(request: VBoxRequest): Promise<VBoxResponse<T>>
  /** request() 的便捷封装：返回解析后的 JSON；非 2xx 抛 E_HTTP */
  json<T = unknown>(url: string, init?: VBoxRequestInit): Promise<T>
  /** request() 的便捷封装：返回文本；非 2xx 抛 E_HTTP */
  text(url: string, init?: VBoxRequestInit): Promise<string>
}

/* ---------------- 媒体资源代理 ---------------- */

interface VBoxMediaSource {
  url: string
  /** 附加请求头；Cookie 由宿主按插件会话自动附带，禁止手动设置 */
  headers?: Record<string, string>
  referer?: string
  userAgent?: string
  /** 按源解密密钥（base64/hex/spade_a）；CENC 加密直链由宿主解密后经本地代理输出 */
  decryptKey?: string
}

interface VBoxMediaStream {
  /**
   * 可直接放进 <video> 或 hls.js 的宿主代理地址：
   * HLS 源为本地 `/hls/...`（清单/分片/密钥地址已重写）；普通直链为 `/stream/<token>`（流式转发）。
   * 两者均支持 Range，宿主自动附带登录态；无需插件自行代理。
   */
  readonly url: string
  /** 过期时间（毫秒时间戳，默认签发后 1 小时）；过期后地址失效，需重新申请 */
  readonly expiresAt: number
  /** 立即失效该地址并释放宿主会话（幂等，重复调用无副作用） */
  release(): Promise<void>
}

interface VBoxMediaAccessOptions {
  /**
   * 缓存策略：auto（默认，优先命中宿主缓存）/ refresh（绕过旧缓存重新拉取并写入）/
   * no-store（不读不写宿主缓存，响应 no-store）。
   */
  cache?: 'auto' | 'refresh' | 'no-store'
  /** 缓存秒数，60–604800（默认 86400）；超出范围按边界钳制 */
  ttlSec?: number
}

interface VBoxMediaPrefetchOptions extends VBoxMediaAccessOptions {
  /** 插件页内并行预加载并发数 1–16，默认 6 */
  concurrency?: number
  /** 是否在插件页内用 Image 预加载（默认 true）；false 时只批量返回代理地址 */
  load?: boolean
}

interface VBoxMediaPrefetchResult {
  /** 与输入顺序一致的宿主代理地址 */
  urls: string[]
  /** 预加载成功/失败计数（load=false 时均为 0） */
  loaded: number
  failed: number
}

interface VBoxMedia {
  /**
   * 把远程图片转成宿主可用的地址（给 <img> / CSS background）。
   * 图片域名必须命中插件 manifest 的 net 白名单；宿主会自动附带该插件
   * 隔离 Cookie 容器里的登录态（前提：插件已通过 vbox.auth.openLogin 登录），
   * 插件无法手动设置 Cookie。需要 Referer 的图床可用 referer / headers。
   * 宿主磁盘缓存默认 1 天、按 64 MB / 512 文件淘汰，并配合浏览器 Cache-Control。
   */
  image(source: string | VBoxMediaSource, options?: VBoxMediaAccessOptions): Promise<string>
  /**
   * 批量把远程图片解析成宿主代理地址（最多 64 张），默认并行预加载/解码以预热
   * 浏览器与宿主缓存；单张失败只计入 failed，不使整批 reject。
   */
  prefetch(
    sources: Array<string | VBoxMediaSource>,
    options?: VBoxMediaPrefetchOptions,
  ): Promise<VBoxMediaPrefetchResult>
  /**
   * 为 <video> / hls.js 申请带登录态的流代理地址。需要 `media` 权限。
   * 源地址（含 m3u8 内分片域名）必须命中插件 net 白名单；宿主自动附带该插件
   * 隔离 Cookie 容器里的登录态，插件无法手动设置 Cookie。
   * 返回的 url 是本地代理地址并支持 Range；用毕调用 release() 释放。
   * 单个插件可通过多次调用持有多个流（各自独立令牌）。
   */
  stream(source: string | VBoxMediaSource): Promise<VBoxMediaStream>
}

/* ---------------- 播放器 ---------------- */

type VBoxFit = 'contain' | 'cover'

type VBoxPlaybackState =
  | 'idle'
  | 'opening'
  | 'playing'
  | 'paused'
  | 'ended'
  | 'error'

interface VBoxSubtitleTrack {
  url: string
  title?: string
  lang?: string
}

interface VBoxPlaySource {
  url: string
  headers?: Record<string, string>
  referer?: string
  userAgent?: string
  /** 覆盖层标题 / 下载或历史记录展示名 */
  title?: string
  /** 起播位置（秒），默认 0 */
  startSec?: number
  /**
   * 按源解密密钥（base64/hex/spade_a）。提供时宿主识别 CENC(AES-128-CTR) 加密 MP4，
   * 解密到本地缓存后播放；明文源忽略该字段。HLS/DRM 加密流不在支持范围内。
   */
  decryptKey?: string
  /** 外挂字幕（URL 需在 net 白名单内） */
  subtitles?: VBoxSubtitleTrack[]
}

interface VBoxPlayOptions {
  /** 画面填充方式，默认 contain；player.mount 表面支持 cover（player.embed 按比例完整显示） */
  fit?: VBoxFit
  /** 默认 false */
  muted?: boolean
  /** 0–100，默认 100 */
  volume?: number
  /** 初始播放倍速（0.25–4，默认 1；SDK 1.10.0，旧宿主忽略） */
  rate?: number
  /**
   * 传入插件页面中的占位元素时，VBox 把原生 mpv 画面绘制到该元素的位置
   * （内嵌元素模式，需 supports('player.embed')）。元素本身不渲染视频像素，
   * 插件 DOM 仍可叠加在视频上方；不传时使用 VBox 全屏播放覆盖层。
   */
  element?: HTMLElement
  /** 元素可见比例低于 50% / 页面隐藏时自动暂停且可见恢复不自动续播；默认 true，仅 surface 使用 */
  autoPause?: boolean
}

interface VBoxPlaybackProgress {
  /** 当前播放位置（秒） */
  time: number
  /** 总时长（秒）；未知/直播为 null */
  duration: number | null
  /** 0-100；未知为 null */
  percent: number | null
  /** 当前网络缓冲/下载速度（字节/秒；0 表示未知或未在下载） */
  bufferSpeedBps: number
}

interface VBoxPlaybackHandle {
  readonly id: string
  /** 读取当前状态 */
  readonly state: VBoxPlaybackState
  play(): Promise<void>
  pause(): Promise<void>
  toggle(): Promise<void>
  seek(seconds: number): Promise<void>
  setVolume(volume: number): Promise<void>
  setMuted(muted: boolean): Promise<void>
  /** 设置播放倍速（0.25–4；SDK 1.10.0） */
  setRate(rate: number): Promise<void>
  stop(): Promise<void>
  on(event: 'state', listener: (state: VBoxPlaybackState) => void): () => void
  on(event: 'progress', listener: (progress: VBoxPlaybackProgress) => void): () => void
  on(event: 'ended', listener: () => void): () => void
  on(event: 'error', listener: (error: VBoxError) => void): () => void
}

interface VBoxSurfaceHandle extends VBoxPlaybackHandle {
  /** 切换表面填充方式（contain 完整显示 / cover 铺满裁切） */
  setFit(fit: VBoxFit): Promise<void>
  /** 保持表面与位置不变，替换片源（信息流换片用）；重新进入起播流程 */
  setSource(source: VBoxPlaySource): Promise<void>
  /** 停止播放并释放表面；之后该句柄所有方法与事件失效 */
  destroy(): Promise<void>
}

/* ---------------- 字幕 / 音轨轨道（player.tracks） ---------------- */

interface VBoxPlayerTrack {
  /** mpv 轨道 id（十进制字符串）；'no' 表示关闭 */
  readonly id: string
  readonly label: string
  readonly lang?: string
  readonly codec?: string
  readonly external: boolean
}

interface VBoxPlayerTracksSnapshot {
  audioTracks: VBoxPlayerTrack[]
  subtitleTracks: VBoxPlayerTrack[]
  /** 当前音轨 id；'no' = 关闭 */
  activeAudioId: string
  /** 当前字幕轨 id；'no' = 关闭 */
  activeSubtitleId: string
}

interface VBoxPlayerTracks {
  /** 读取当前插件播放的轨道快照；无活动播放时返回空列表 */
  get(): Promise<VBoxPlayerTracksSnapshot>
  /** 切换音轨（传 'no' 关闭）；轨道变化时 onChange 触发 */
  setAudio(id: string): Promise<void>
  /** 切换字幕轨（传 'no' 关闭） */
  setSubtitle(id: string): Promise<void>
  /** 打开宿主原生字幕选择框并加载到当前插件播放；取消返回 null */
  pickSubtitle(): Promise<VBoxPickedFile | null>
  /** 加载本会话通过 vbox.files.pick* 或 pickSubtitle() 选过的本地字幕文件 */
  addSubtitle(path: string): Promise<void>
  /** 轨道列表或当前轨道变化时触发；返回取消监听函数 */
  onChange(listener: (snapshot: VBoxPlayerTracksSnapshot) => void): () => void
}

/* ---------------- 宿主播放器控制条（player.controls） ---------------- */

type VBoxPlayerControlButton =
  | 'prev'
  | 'play'
  | 'next'
  | 'replay'
  | 'loop'
  | 'episodes'
  | 'intro'
  | 'outro'
  | 'danmaku'
  | 'mini-progress'
  | 'enhance'
  | 'download'
  | 'quality'
  | 'rate'
  | 'volume'
  | 'fullscreen'

interface VBoxPlayerControlQuality {
  id: string
  label: string
  detail?: string
  badge?: string
}

interface VBoxPlayerControlEpisode {
  title: string
}

/** 进度条章节（秒；endSec 缺省时延续到下一章或视频结尾） */
interface VBoxPlayerControlChapter {
  startSec: number
  endSec?: number
  title?: string
  /** 章节封面图（http(s) URL；无画面预览时用于悬停卡片兜底） */
  image?: string
}

/** 进度条悬停画面预览的拼图（按 cols × rows 排布的连续帧，SDK 1.13.0） */
interface VBoxPlayerControlPreviewSheet {
  /** 拼图图片地址（http(s) URL） */
  url: string
  /** 拼图列数（1-32） */
  cols: number
  /** 拼图行数（1-32） */
  rows: number
  /** 单帧像素宽（用于保持预览比例） */
  cellWidth: number
  /** 单帧像素高 */
  cellHeight: number
  /** 该拼图首帧对应的时间（秒）；缺省时按前序拼图帧数顺延 */
  startSec?: number
  /** 该拼图有效帧数；缺省为 cols × rows */
  frameCount?: number
}

/** 进度条悬停画面预览（时间轴拼图，SDK 1.13.0；总帧数上限 5000） */
interface VBoxPlayerControlPreview {
  /** 相邻两帧的时间间隔（秒，0 < intervalSec <= 3600） */
  intervalSec: number
  /** 按时间顺序排列的拼图（最多 64 张） */
  sheets: VBoxPlayerControlPreviewSheet[]
}

/** 高能进度条采样点（timeSec 秒；value 为 0-1 相对强度） */
interface VBoxPlayerControlHighlightPoint {
  timeSec: number
  value: number
}

type VBoxDanmakuFontFamily = 'default' | 'sans' | 'serif' | 'kai' | 'round'

interface VBoxPlayerControlsOptions {
  /** 显示哪些按钮；省略 = 宿主支持的全部按钮（无 filters 权限时不含 enhance） */
  buttons?: VBoxPlayerControlButton[]
  episodes?: VBoxPlayerControlEpisode[]
  /** 「选集」按钮不打开宿主内置选集浮层，点击时改为向插件派发 episodes 动作 */
  episodesExternal?: boolean
  activeEpisode?: number
  /** 覆盖上一集/上一项按钮禁用态；省略时按 episodes + activeEpisode 推导（例如信息流视频上下切换） */
  prevDisabled?: boolean
  /** 覆盖下一集/下一项按钮禁用态；省略时按 episodes + activeEpisode 推导 */
  nextDisabled?: boolean
  /** 正在播放的视频/合集下方显示弹幕输入框（非合集信息流也可使用；提交时派发 send-danmaku 动作） */
  danmakuInput?: boolean
  /** 弹幕输入框占位文案（省略使用默认文案） */
  danmakuInputPlaceholder?: string
  qualities?: VBoxPlayerControlQuality[]
  activeQuality?: string
  loop?: boolean
  danmaku?: boolean
  /** 兼容保留：控制栏弹幕按钮始终悬停展开宿主原版弹幕设置弹层，点击切换开关 */
  danmakuSettings?: boolean
  danmakuOpacity?: number
  danmakuSpeed?: number
  danmakuFontSize?: number
  danmakuArea?: 'quarter' | 'half' | 'threeQuarter' | 'full'
  /** 弹幕字体：default（默认）/ sans（黑体）/ serif（宋体）/ kai（楷体）/ round（圆体） */
  danmakuFontFamily?: VBoxDanmakuFontFamily
  /** 弹幕粗细（字重 100-900，面板提供 400 细体 / 600 中等 / 800 粗体） */
  danmakuFontWeight?: number
  /** 弹幕颜色（#RRGGBB / rgb() 等 CSS 颜色） */
  danmakuColor?: string
  miniProgress?: boolean
  /** 当前集下载状态：downloading 下载/排队中（下载图标播放动画）；paused 已暂停 */
  downloadState?: 'idle' | 'downloading' | 'paused'
  introSec?: number | null
  outroSec?: number | null
  /** 章节进度条：章节起点/终点、标题与可选章节封面（按时间升序渲染章节刻度与悬停章节名） */
  chapters?: VBoxPlayerControlChapter[]
  /** 高能进度条：按时间分布的 0-1 热度采样点，渲染为进度条上方热度曲线 */
  highlightPoints?: VBoxPlayerControlHighlightPoint[]
  /** 进度条悬停画面预览（时间轴拼图，SDK 1.13.0）；传 null 清除 */
  preview?: VBoxPlayerControlPreview | null
  /** 临时隐藏控制条（例如插件打开自己的抽屉/弹层）；等价于 setHidden() */
  hidden?: boolean
  /** 插件侧加载/切集阶段：保持控制条显示，不自动隐藏 */
  loading?: boolean
  /**
   * 鼠标悬停在插件自绘 UI 上时保持控制条显示（暂停自动隐藏倒计时）。
   * 也可给 UI 容器加 `data-vbox-controls-hover` 属性，由 SDK 自动跟踪并更新（与手动值取或）。
   */
  hovering?: boolean
}

interface VBoxPlayerControlsAction {
  type:
    | 'prev'
    | 'next'
    | 'replay'
    | 'episodes'
    | 'download-current'
    | 'download-all'
    | 'download-pause'
    | 'download-resume'
    | 'select-episode'
    | 'toggle-loop'
    | 'toggle-danmaku'
    | 'set-danmaku-opacity'
    | 'set-danmaku-speed'
    | 'set-danmaku-font-size'
    | 'set-danmaku-area'
    | 'set-danmaku-font-family'
    | 'set-danmaku-font-weight'
    | 'set-danmaku-color'
    | 'toggle-mini-progress'
    | 'select-quality'
    | 'rate'
    | 'set-intro'
    | 'clear-intro'
    | 'set-outro'
    | 'clear-outro'
    | 'volume'
    | 'mute'
    | 'send-danmaku'
  index?: number
  qualityId?: string
  /** set-danmaku-area 动作附带的显示区域 */
  area?: 'quarter' | 'half' | 'threeQuarter' | 'full'
  /** set-danmaku-font-family 动作附带的字体 */
  fontFamily?: VBoxDanmakuFontFamily
  /** set-danmaku-font-weight 动作附带的字重 */
  fontWeight?: number
  /** set-danmaku-color 动作附带的颜色 */
  color?: string
  /** volume 动作附带 0-100 的音量值；set-danmaku-opacity/speed/font-size 与 rate 动作附带对应数值（SDK 1.10.0 起宿主应用倍速后回传 rate） */
  value?: number
  /** mute/volume 同步宿主执行后的静音状态 */
  muted?: boolean
  /** send-danmaku 动作附带的弹幕文本（已去除首尾空白，最长 50 字） */
  text?: string
}

interface VBoxPlayerControlsHandle {
  readonly id: string
  /** 局部更新声明式配置（只合并传入字段） */
  update(patch: Partial<VBoxPlayerControlsOptions>): Promise<void>
  /** 临时隐藏/恢复控制条，等价于 update({ hidden }) */
  setHidden(hidden: boolean): Promise<void>
  /**
   * 监听宿主交互事件。播放/暂停/进度/音量/静音/倍速/全屏由宿主直接作用于
   * 当前播放器；插件需要处理选集、重播、循环、弹幕、分辨率、片头片尾等事件。
   * volume/mute/rate 事件仅用于同步宿主已执行后的状态（SDK 1.10.0 起回传 rate）。
   * 打开插件自己的抽屉/弹层时用 setHidden(true)，加载/切集用 update({ loading: true })。
   */
  on(event: 'action', listener: (action: VBoxPlayerControlsAction) => void): () => void
  destroy(): Promise<void>
}

interface VBoxPlayerControls {
  /**
   * 在宿主插件页底部渲染 VBox 原版 PlayerControls；需 player.controls 能力。
   * 控制条仅在真正播放（playing 且有画面、未暂停、未缓冲）后才会在鼠标空闲
   * 约 2.8 秒自动隐藏；loading / 暂停 / 缓冲 / 悬停时保持可见。
   */
  mount(options?: VBoxPlayerControlsOptions): Promise<VBoxPlayerControlsHandle>
  /**
   * 监听宿主控制条整体显隐（加载、切集、悬停、自动隐藏等都会触发）。
   * 注册后若宿主已同步过状态会立即回调一次；返回取消监听函数。
   * SDK 同时维护 `<html data-player-controls="visible|hidden">` 供 CSS 使用。
   */
  onVisibility(listener: (visible: boolean) => void): () => void
}

/* ---------------- 插件播放缓存（player.cache，SDK 1.12.0） ---------------- */

interface VBoxCacheEntry<T = unknown> {
  /** 写入时的 JSON 值 */
  value: T
  /** 写入时间戳（Unix 毫秒） */
  savedAt: number
  /** 实际过期时间戳（Unix 毫秒，取 now + ttl 与 options.expiresAt 的较早值） */
  expiresAt: number
}

interface VBoxCacheSetOptions {
  /** 相对 TTL 秒数；默认 86400，超出 60–604800 会被夹到范围内 */
  ttlSec?: number
  /** 绝对过期时间戳（Unix 毫秒）；与 ttlSec 计算出的过期时间取较早值；已过期则不写入 */
  expiresAt?: number
}

interface VBoxPlayerCache {
  /** 读取未过期条目；不存在或已过期返回 null（过期条目由宿主清理） */
  get<T = unknown>(key: string): Promise<VBoxCacheEntry<T> | null>
  /**
   * 写入 JSON 兼容值；需 player 权限。过期时间 = min(now + ttlSec, expiresAt)。
   * 键 1–128 字符（禁止控制字符）；单值序列化后 ≤ 1 MB；总容量 ≤ 8 MB / 256 条，
   * 超限时按 savedAt 淘汰最旧条目。仅支持 JSON 值，undefined 非法。
   */
  set<T = unknown>(key: string, value: T, options?: VBoxCacheSetOptions): Promise<void>
  /** 删除指定键；不存在时也成功 */
  remove(key: string): Promise<void>
  /** 清空本插件的全部播放缓存 */
  clear(): Promise<void>
  /** 返回尚未过期的缓存键（排序） */
  keys(): Promise<string[]>
}

interface VBoxPlayer {
  /**
   * 预加载原生播放源：对 CENC 加密 MP4 在后台下载并解密到共享缓存，
   * 之后 play 同一地址 + decryptKey 直接命中缓存；不打断当前播放。
   * 需要 player 权限；返回是否已开始后台预加载。
   */
  prefetch(source: VBoxPlaySource): Promise<boolean>
  /**
   * 使用 VBox 自带的播放覆盖层播放（复用 mpv / 滤镜 / 字幕 / 音量体系）。
   * 同一时刻整个 VBox 只有一路原生播放：调用它会接管当前播放。
   * 传入 options.element 时改为内嵌原生画面模式，画面跟随该元素位置。
   */
  play(source: VBoxPlaySource, options?: VBoxPlayOptions): Promise<VBoxPlaybackHandle>
  controls: VBoxPlayerControls
  tracks: VBoxPlayerTracks
  /**
   * 插件播放缓存（`player.cache`，SDK 1.12.0）：持久化详情/解析结果/短期播放地址，
   * 独立文件不占 `vbox.storage` 配额。需 `player` 权限。
   */
  cache: VBoxPlayerCache
  /**
   * 在插件页面内嵌原生 mpv 表面（`player.surface`）。
   * 传入页面中的占位元素，宿主把原生画面绘制到该元素的位置，并在
   * 滚动/动画/窗口缩放时自动同步矩形；元素本身不渲染视频像素。
   * 每个插件同时只能持有一个表面（销毁或停止保留期间重复 mount 会抛 E_BUSY）。
   */
  mount(
    element: HTMLElement,
    source: VBoxPlaySource,
    options?: VBoxPlayOptions,
  ): Promise<VBoxSurfaceHandle>
}

/* ---------------- 下载 ---------------- */

interface VBoxDownloadRequest {
  url: string
  /** 任务展示名（必填） */
  title: string
  /** 剧名 / 合集目录名；未传时使用 title（插件下载落盘会跳过线路目录层） */
  seriesTitle?: string
  /** 集名（文件主干名）；未传时使用 title */
  episodeTitle?: string
  /** 封面 URL（需在 net 白名单内） */
  cover?: string
  headers?: Record<string, string>
  referer?: string
  userAgent?: string
  /** 按源解密密钥（base64/hex/spade_a）；提供时宿主在下载完成后解密为明文 MP4 */
  decryptKey?: string
  /** 随视频一起下载的弹幕（可选）；完成后写到视频旁的 `<集名>.danmaku.json`，本地播放自动加载 */
  danmaku?: VBoxDanmakuItem[]
}

interface VBoxDownloadProgress {
  receivedBytes: number
  /** 未知时为 null */
  totalBytes: number | null
  /** 0–100；未知时为 null */
  percent: number | null
  /** 字节/秒；未知时为 null */
  speedBytesPerSec: number | null
}

type VBoxDownloadStatus =
  | 'queued'
  | 'downloading'
  | 'paused'
  | 'completed'
  | 'failed'
  | 'cancelled'

interface VBoxDownloadTask {
  readonly id: string
  readonly title: string
  readonly url: string
  readonly status: VBoxDownloadStatus
  readonly progress: VBoxDownloadProgress
  readonly createdAt: number
  readonly completedAt: number | null
  /** 失败原因；无错误时为空字符串 */
  readonly error: string
}

interface VBoxDownload {
  /** 创建下载任务；任务由 VBox 全局队列管理，插件页面关闭后继续 */
  create(request: VBoxDownloadRequest): Promise<VBoxDownloadTask>
  /** 本插件创建的任务 */
  list(): Promise<VBoxDownloadTask[]>
  /** 找不到或不属于本插件时返回 null */
  get(id: string): Promise<VBoxDownloadTask | null>
  pause(id: string): Promise<void>
  resume(id: string): Promise<void>
  cancel(id: string): Promise<void>
  /** 重试失败/取消的任务 */
  retry(id: string): Promise<void>
  /** 任务创建、状态或进度变化（进度节流）；返回取消监听函数 */
  onChange(listener: (task: VBoxDownloadTask) => void): () => void
}

/* ---------------- 弹幕叠加层（danmaku 能力） ---------------- */

type VBoxDanmakuMode = 'rtl' | 'ltr' | 'top' | 'bottom'

interface VBoxDanmakuItem {
  id?: string
  /** 出现时间（毫秒） */
  timeMs: number
  text: string
  /** 默认 rtl；也接受 B 站数值 1-3=rtl、4=bottom、5=top */
  mode?: VBoxDanmakuMode | number
  /** 颜色：0xRRGGBB 数值或 CSS 颜色 */
  color?: number | string
  /** 单条字号（px，可选） */
  fontSize?: number
}

interface VBoxDanmakuOptions {
  items?: VBoxDanmakuItem[]
  enabled?: boolean
  /** 滚动速度（px/s，默认 150） */
  speed?: number
  /** 默认字号（px，默认 16） */
  fontSize?: number
  /** 叠加层透明度 0-1，默认 1 */
  opacity?: number
  /** 弹幕可用高度：25% / 50% / 75% / 100%（默认 quarter） */
  area?: 'quarter' | 'half' | 'threeQuarter' | 'full'
  /** 弹幕字体（默认 default） */
  fontFamily?: VBoxDanmakuFontFamily
  /** 弹幕字重（100-900，默认 600） */
  fontWeight?: number
  /** 弹幕颜色（默认 #ffffff；单条 item.color 优先） */
  color?: string
}

interface VBoxDanmakuUpdate {
  enabled?: boolean
  speed?: number
  fontSize?: number
  opacity?: number
  area?: 'quarter' | 'half' | 'threeQuarter' | 'full'
  fontFamily?: VBoxDanmakuFontFamily
  fontWeight?: number
  color?: string
}

interface VBoxDanmakuHandle {
  readonly id: string
  /** 替换全部弹幕（切集/重新加载）；自动重置时钟游标 */
  setItems(items: VBoxDanmakuItem[]): Promise<void>
  /** 追加弹幕（分页窗口/本地新发） */
  addItems(items: VBoxDanmakuItem[]): Promise<void>
  setEnabled(enabled: boolean): Promise<void>
  update(patch: VBoxDanmakuUpdate): Promise<void>
  clear(): Promise<void>
  destroy(): Promise<void>
}

interface VBoxDanmaku {
  /**
   * 在宿主播放器页叠加 danmaku 库弹幕层，跟随宿主当前原生播放进度显隐/暂停。
   * 需 player 权限；同一插件会话同时只能挂载一个弹幕层。
   */
  mount(options?: VBoxDanmakuOptions): Promise<VBoxDanmakuHandle>
}

/* ---------------- 滤镜 ---------------- */

type VBoxFilterKind = 'shader' | 'lavfi' | 'bundle'

interface VBoxFilterPack {
  readonly id: string
  readonly name: string
  readonly kind: VBoxFilterKind
  readonly version: string
  readonly description: string
  readonly author: string
  /** VBox 全局设置里是否已启用（仅供展示；插件 apply 不受此限制） */
  readonly enabled: boolean
}

/** 滤镜包 */
interface VBoxFilters {
  /** 已安装到 VBox 的滤镜资源包 */
  list(): Promise<VBoxFilterPack[]>
  /**
   * 设置插件会话附加的滤镜包（按数组顺序）。立即作用于当前原生播放会话，
   * 也会在之后本插件的原生播放中生效；不修改 VBox 全局滤镜设置。
   * 传入空数组等于 clear()。
   */
  apply(packIds: string[]): Promise<void>
  /** 移除插件会话附加的全部滤镜包（全局滤镜设置不变） */
  clear(): Promise<void>
}

/* ---------------- 存储 ---------------- */

interface VBoxStorage {
  /** 键不存在时返回 undefined；值按 JSON 反序列化 */
  get<T = unknown>(key: string): Promise<T | undefined>
  /** 写入 JSON 兼容值；undefined 不是合法值 */
  set(key: string, value: unknown): Promise<void>
  remove(key: string): Promise<void>
  clear(): Promise<void>
  keys(): Promise<string[]>
}

/* ---------------- 收藏与历史（v1.2 · library 权限） ---------------- */

interface VBoxHistoryItem {
  /** 插件内稳定的记录 id（同一 id 覆盖更新） */
  id: string
  name: string
  cover?: string
  epIndex?: number
  epTitle?: string
  positionSec?: number
  durationSec?: number
  /** 毫秒时间戳；不传时由宿主使用当前时间 */
  updatedAt?: number
}

interface VBoxHistory {
  /** 记录/更新一条观看历史（同一 id 覆盖），返回宿主保存后的记录 */
  record(item: VBoxHistoryItem): Promise<VBoxHistoryItem>
  /** 读取本插件的全部观看历史（按 updatedAt 倒序） */
  list(): Promise<VBoxHistoryItem[]>
  remove(id: string): Promise<void>
  clear(): Promise<void>
}

interface VBoxFavoriteItem {
  /** 插件内稳定的收藏 id（同一 id 覆盖更新） */
  id: string
  name: string
  cover?: string
  year?: string
  area?: string
  remark?: string
  /** 毫秒时间戳；不传时由宿主使用当前时间 */
  createdAt?: number
}

interface VBoxFavorites {
  list(): Promise<VBoxFavoriteItem[]>
  add(item: VBoxFavoriteItem): Promise<VBoxFavoriteItem>
  remove(id: string): Promise<void>
  check(id: string): Promise<boolean>
}

/* ---------------- 登录（v1.1 · auth.login 能力；SDK 1.14.0 新增 auth.token） ---------------- */

interface VBoxAuthLoginOptions {
  /** 登录页 URL，必须在插件 net 白名单内 */
  url: string
  /** 判定登录成功的 Cookie 名，默认 "sessionid"（未设置 readyTokenKey 时生效） */
  readyCookie?: string
  /**
   * 判定登录成功的 Web Storage 键（SDK 1.14.0 / auth.token）：设置后进入 token 模式，
   * 不再等待 readyCookie；登录窗打开时会先清掉该键残留的旧令牌。
   */
  readyTokenKey?: string
  /** 读取令牌的 Web Storage 区域，默认 "local"；"session" 读取 sessionStorage */
  tokenStorage?: 'local' | 'session'
  /**
   * readyTokenKey 的值为 JSON 时的令牌点路径（如 "value" 或 "data.token"）。
   * 省略时：JSON 字符串直接取值，JSON 对象依次尝试 value / token / accessToken / access_token / tokenValue。
   */
  tokenPath?: string
  /** 等待登录的超时秒数，默认 180（范围 30–900） */
  timeoutSecs?: number
  /** 登录窗口宽度（像素，默认 520，范围 360–1920） */
  windowWidth?: number
  /** 登录窗口高度（像素，默认 720，范围 480–1200） */
  windowHeight?: number
  /** 可选：页面加载后自动点击文字匹配的登录入口（如「登录」），直接展示扫码/验证码登录弹窗 */
  autoClickText?: string
}

interface VBoxAuthLoginResult {
  /** 是否检测到登录成功 Cookie / 令牌并写入宿主隔离存储；false 表示用户取消 */
  success: boolean
  /** token 模式登录成功时返回捕获到的令牌（同时已持久化，可用 getToken 读取） */
  token?: string
}

interface VBoxAuthStatusResult {
  /** 该插件的 Cookie 容器或登录令牌是否至少有一项非空 */
  loggedIn: boolean
}

interface VBoxAuth {
  /**
   * 打开宿主管理的登录窗口。用户扫码/登录后宿主自动把 Cookie 存入该插件
   * 隔离的容器，后续 net.request 会带上；Cookie 明文不返回插件。
   * 配置 readyTokenKey 时（需要 auth.token 能力）还会从登录页 Web Storage
   * 捕获令牌、持久化并在结果中返回 token。
   */
  openLogin(options: VBoxAuthLoginOptions): Promise<VBoxAuthLoginResult>
  /** 查询当前是否已登录（Cookie 容器或令牌非空）。 */
  status(): Promise<VBoxAuthStatusResult>
  /** 读取 openLogin 捕获并持久化的登录令牌；没有登录令牌时返回 null。需要 auth.token。 */
  getToken(): Promise<string | null>
  /** 退出登录，清空该插件的 Cookie 容器与登录令牌。 */
  logout(): Promise<void>
}

/* ---------------- 本地文件选择（files.pick） ---------------- */

interface VBoxFileFilter {
  /** 过滤器显示名（1–40 字符单行文本） */
  name: string
  /** 扩展名（不含点，1–16 个字母数字；最多 16 项） */
  extensions: string[]
}

interface VBoxFilePickOptions {
  /** 原生对话框标题（最多 80 字符单行文本） */
  title?: string
  /** 文件类型过滤器（最多 8 项） */
  filters?: VBoxFileFilter[]
}

interface VBoxPickedFile {
  /** 本地绝对路径（仅由宿主原生文件选择器产生） */
  path: string
  name: string
  /** 文件字节数 */
  size?: number
}

interface VBoxFiles {
  /** 打开宿主原生文件选择框；取消返回 null。需要 `files` 权限 */
  pick(options?: VBoxFilePickOptions): Promise<VBoxPickedFile | null>
  /** 打开宿主原生多选文件框；取消返回空数组。需要 `files` 权限 */
  pickMultiple(options?: VBoxFilePickOptions): Promise<VBoxPickedFile[]>
}
