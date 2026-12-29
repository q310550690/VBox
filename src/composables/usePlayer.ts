// ============================================================
// 播放器组合式函数（libmpv 原生子窗口）
// - 订阅后端 `player-state` 事件（约 5Hz），维护前端 PlayerState
// - 封装 player_* 命令；非 Tauri（浏览器预览）一律 no-op，绝不把异常抛到页面
// - syncRect(el)：把播放器窗格的可视矩形按物理像素上报给后端原生窗口，
//   用 requestAnimationFrame 节流，并在 ResizeObserver / window resize /
//   内容滚动容器 `.app-content .el-scrollbar__wrap` 的 scroll(capture) 上重算。
// - 组件卸载时自动解绑事件、断开 rect 监听并隐藏原生窗口。
// 后端契约见 src/types/index.ts 的 PlayerState / PlayerStatus。
// ============================================================
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import type { UnlistenFn } from '@tauri-apps/api/event'
import { listen } from '@tauri-apps/api/event'
import { getCurrentWindow } from '@tauri-apps/api/window'
import * as api from '@/api'
import { usePlaybackStore, type HostEventPayload } from '@/store/playback'
import type {
  DownloadFileInfo,
  PlayerBufferRange,
  PlayerState,
  PlayerStatus,
  PlayerTrack,
} from '@/types'

/** 合法状态集合（后端新增状态时前端保守回退到 idle） */
const PLAYER_STATUSES: readonly PlayerStatus[] = [
  'idle',
  'opening',
  'playing',
  'paused',
  'buffering',
  'ended',
  'error',
]

/** 只有这些状态才可能有真实视频画面（用于开启 .app-shell 的视频洞） */
const HOLE_STATUSES: readonly PlayerStatus[] = ['playing', 'paused', 'buffering', 'ended']

/** 数值容错：非法值回退到缺省 */
function num(value: unknown, fallback = 0): number {
  const n = typeof value === 'number' ? value : Number(value)
  return Number.isFinite(n) ? n : fallback
}

/** 轨道数组容错：字段缺失/类型不符时丢条目而不是抛错 */
function normalizeTracks(value: unknown): PlayerTrack[] {
  if (!Array.isArray(value)) return []
  const tracks: PlayerTrack[] = []
  for (const item of value) {
    if (!item || typeof item !== 'object') continue
    const track = item as Partial<PlayerTrack>
    if (track.id === undefined || track.id === null) continue
    tracks.push({
      id: String(track.id),
      label: typeof track.label === 'string' && track.label ? track.label : `轨道 ${track.id}`,
      lang: typeof track.lang === 'string' && track.lang ? track.lang : undefined,
      codec: typeof track.codec === 'string' && track.codec ? track.codec : undefined,
      external: Boolean(track.external),
    })
  }
  return tracks
}

/** 缓冲区间容错：丢弃非法/空区间，按起点排序并限制段数（后端已裁剪/合并，这里防御旧事件或异常） */
function normalizeBufferRanges(value: unknown): PlayerBufferRange[] {
  if (!Array.isArray(value)) return []
  const out: PlayerBufferRange[] = []
  for (const item of value) {
    if (out.length >= 64) break
    if (!item || typeof item !== 'object') continue
    const row = item as Partial<PlayerBufferRange>
    const start = typeof row.startSec === 'number' ? row.startSec : Number(row.startSec)
    const end = typeof row.endSec === 'number' ? row.endSec : Number(row.endSec)
    if (!Number.isFinite(start) || !Number.isFinite(end)) continue
    const from = Math.max(0, start)
    const to = Math.max(0, end)
    if (to - from <= 0.001) continue
    out.push({ startSec: from, endSec: to })
  }
  out.sort((a, b) => a.startSec - b.startSec || a.endSec - b.endSec)
  return out
}

/** 事件载荷容错：字段缺失 / 类型不符时补缺省值（事件来自原生侧，不能假设完整） */
function normalizeState(raw: unknown): PlayerState {
  const base = api.playerIdleState()
  if (!raw || typeof raw !== 'object') return base
  const payload = raw as Partial<PlayerState>
  const status =
    typeof payload.status === 'string' && PLAYER_STATUSES.includes(payload.status)
      ? payload.status
      : 'idle'
  return {
    status,
    url: typeof payload.url === 'string' ? payload.url : '',
    positionSec: num(payload.positionSec),
    durationSec: num(payload.durationSec),
    paused: Boolean(payload.paused),
    buffering: Boolean(payload.buffering),
    volume: num(payload.volume, base.volume),
    muted: Boolean(payload.muted),
    rate: num(payload.rate, 1) || 1,
    width: num(payload.width),
    height: num(payload.height),
    cacheSec: num(payload.cacheSec),
    bufferedRanges: normalizeBufferRanges(payload.bufferedRanges),
    bufferSpeedBps: num(payload.bufferSpeedBps),
    videoReady: Boolean(payload.videoReady),
    containerFps: num(payload.containerFps),
    estimatedFps: num(payload.estimatedFps),
    hwdecCurrent: typeof payload.hwdecCurrent === 'string' ? payload.hwdecCurrent : '',
    displayFps: num(payload.displayFps),
    frameDrops: num(payload.frameDrops),
    decoderFrameDrops: num(payload.decoderFrameDrops),
    videoPrimaries: typeof payload.videoPrimaries === 'string' ? payload.videoPrimaries : '',
    videoGamma: typeof payload.videoGamma === 'string' ? payload.videoGamma : '',
    videoSigPeak: num(payload.videoSigPeak),
    videoOutPrimaries:
      typeof payload.videoOutPrimaries === 'string' ? payload.videoOutPrimaries : '',
    videoOutGamma: typeof payload.videoOutGamma === 'string' ? payload.videoOutGamma : '',
    videoOutSigPeak: num(payload.videoOutSigPeak),
    audioTracks: normalizeTracks(payload.audioTracks),
    subtitleTracks: normalizeTracks(payload.subtitleTracks),
    activeAudioId:
      typeof payload.activeAudioId === 'string' && payload.activeAudioId
        ? payload.activeAudioId
        : 'no',
    activeSubtitleId:
      typeof payload.activeSubtitleId === 'string' && payload.activeSubtitleId
        ? payload.activeSubtitleId
        : 'no',
    error: typeof payload.error === 'string' ? payload.error : '',
  }
}

/** 播放器区域矩形（物理像素） */
interface PixelRect {
  x: number
  y: number
  width: number
  height: number
}

/** 播放器区域矩形（CSS 像素 / 视口坐标；用于 clip-path 挖洞与 teleport 浮层定位） */
interface CssRect {
  x: number
  y: number
  width: number
  height: number
}

/** 从播放器窗格向上找它所属页面的滚动容器（缓存页面可能同时留在 DOM 里） */
function pageScrollWrap(el: HTMLElement): HTMLElement | null {
  return el.closest<HTMLElement>('.page-scroll')?.querySelector<HTMLElement>('.el-scrollbar__wrap') ?? null
}

/** 把一组点格式化成 polygon() 里的坐标串（用于带圆角的内洞路径，支持单角半径）。 */
function roundedHolePoints(
  x: number,
  y: number,
  width: number,
  height: number,
  radii: number | { tl: number; tr: number; br: number; bl: number },
): string {
  const fmt = (value: number) => `${Math.round(value * 100) / 100}px`
  const raw =
    typeof radii === 'number'
      ? { tl: radii, tr: radii, br: radii, bl: radii }
      : radii
  const clampR = (value: number) =>
    Math.max(0, Math.min(Number.isFinite(value) ? value : 0, width / 2, height / 2))
  const tl = clampR(raw.tl)
  const tr = clampR(raw.tr)
  const br = clampR(raw.br)
  const bl = clampR(raw.bl)
  const points: string[] = []
  const push = (px: number, py: number) => points.push(`${fmt(px)} ${fmt(py)}`)
  if (tl < 0.01 && tr < 0.01 && br < 0.01 && bl < 0.01) {
    push(x, y)
    push(x + width, y)
    push(x + width, y + height)
    push(x, y + height)
    // 必须显式闭合回起点：polygon(evenodd, outer, inner) 是「一条」闭合路径，
    // 浏览器会把 inner 末点自动连回全局起点 (0,0)。若不闭合，这条连线与
    // outer→inner 的第一条连接线不重合，evenodd 会把「洞左下角→窗口左上角」
    // 围成的三角形判为填充区，露出底层 mpv 黑底（播放后侧栏出现的黑色楔形）。
    // 有圆角分支的弧末点恰好回到起点，天然闭合，所以只有这里会出问题。
    push(x, y)
    return points.join(', ')
  }
  const segments = 6
  // 顶边 → 右上角
  push(x + tl, y)
  push(x + width - tr, y)
  for (let i = 1; i <= segments; i++) {
    const a = -Math.PI / 2 + (Math.PI / 2) * (i / segments)
    push(x + width - tr + Math.cos(a) * tr, y + tr + Math.sin(a) * tr)
  }
  // 右边 → 右下角
  push(x + width, y + height - br)
  for (let i = 1; i <= segments; i++) {
    const a = (Math.PI / 2) * (i / segments)
    push(x + width - br + Math.cos(a) * br, y + height - br + Math.sin(a) * br)
  }
  // 底边 → 左下角
  push(x + bl, y + height)
  for (let i = 1; i <= segments; i++) {
    const a = Math.PI / 2 + (Math.PI / 2) * (i / segments)
    push(x + bl + Math.cos(a) * bl, y + height - bl + Math.sin(a) * bl)
  }
  // 左边 → 左上角
  push(x, y + tl)
  for (let i = 1; i <= segments; i++) {
    const a = Math.PI + (Math.PI / 2) * (i / segments)
    push(x + tl + Math.cos(a) * tl, y + tl + Math.sin(a) * tl)
  }
  return points.join(', ')
}

/** 四角圆角半径（CSS px） */
interface CornerRadii {
  tl: number
  tr: number
  br: number
  bl: number
}

function normalizeCornerRadii(
  radii: number | Partial<CornerRadii> | null | undefined,
): CornerRadii {
  if (typeof radii === 'number') {
    const value = Math.max(0, Number.isFinite(radii) ? radii : 0)
    return { tl: value, tr: value, br: value, bl: value }
  }
  const clamp = (value: unknown) => {
    const n = Number(value)
    return Number.isFinite(n) ? Math.max(0, n) : 0
  }
  return {
    tl: clamp(radii?.tl),
    tr: clamp(radii?.tr),
    br: clamp(radii?.br),
    bl: clamp(radii?.bl),
  }
}

/** 被可视区域裁掉的边不再保留圆角（圆角只在元素原始四角上出现）。 */
function cornerRadii(
  full: { x: number; y: number; width: number; height: number },
  clip: { x: number; y: number; width: number; height: number },
  radius: number | Partial<CornerRadii>,
): CornerRadii {
  const r = normalizeCornerRadii(radius)
  const eps = 0.5
  const fullRight = full.x + full.width
  const fullBottom = full.y + full.height
  const clipRight = clip.x + clip.width
  const clipBottom = clip.y + clip.height
  const leftFull = clip.x <= full.x + eps
  const rightFull = clipRight >= fullRight - eps
  const topFull = clip.y <= full.y + eps
  const bottomFull = clipBottom >= fullBottom - eps
  return {
    tl: leftFull && topFull ? r.tl : 0,
    tr: rightFull && topFull ? r.tr : 0,
    br: rightFull && bottomFull ? r.br : 0,
    bl: leftFull && bottomFull ? r.bl : 0,
  }
}

function elementCornerRadius(el: HTMLElement): number {
  try {
    const cs = window.getComputedStyle(el)
    const values = [
      cs.borderTopLeftRadius,
      cs.borderTopRightRadius,
      cs.borderBottomRightRadius,
      cs.borderBottomLeftRadius,
    ]
    let max = 0
    for (const value of values) {
      if (!value || !value.endsWith('px')) continue
      const parsed = parseFloat(value)
      if (Number.isFinite(parsed)) max = Math.max(max, parsed)
    }
    return max
  } catch {
    return 0
  }
}

/* ---------------- 共享事件订阅（按窗口引用计数，状态事件合帧） ---------------- */

/**
 * 同一窗口内可能有多个 usePlayer 实例（详情页、插件覆盖层等），
 * 它们订阅的是同一份 `player-state`。以前每个实例各自监听、各自 normalize 并
 * 整包写入 store；现在合并成一份订阅 + 合帧，既减少 IPC 监听数，也避免 5Hz
 * 状态突发时重复刷新。
 */
const STATE_COALESCE_MS = 50

let subscriberCount = 0
let sharedStore: ReturnType<typeof usePlaybackStore> | null = null
let sharedUnlisteners: UnlistenFn[] = []
let subscribeToken = 0
let hasPendingState = false
let pendingRawState: unknown = undefined
let pendingTimer: number | null = null

/**
 * 本地命令（静音/音量/seek）发出后，后端 5Hz 快照可能仍在路上携带旧值；
 * 在短时间内用乐观值覆盖旧快照，避免开关静音时 UI 来回跳 0% ↔ 100%。
 */
interface PendingOverride<T> {
  value: T
  until: number
}
const OPTIMISTIC_HOLD_MS = 600
let pendingMute: PendingOverride<boolean> | null = null
let pendingVolume: PendingOverride<number> | null = null
let pendingSeek: PendingOverride<number> | null = null

function clearOptimisticOverrides(): void {
  pendingMute = null
  pendingVolume = null
  pendingSeek = null
}

function applyOptimisticOverrides(state: PlayerState): PlayerState {
  const now = Date.now()
  if (pendingMute) {
    if (now >= pendingMute.until) pendingMute = null
    else if (state.muted === pendingMute.value) pendingMute = null
    else state.muted = pendingMute.value
  }
  if (pendingVolume) {
    if (now >= pendingVolume.until) pendingVolume = null
    else if (Math.round(state.volume) === pendingVolume.value) pendingVolume = null
    else state.volume = pendingVolume.value
  }
  if (pendingSeek) {
    if (now >= pendingSeek.until) pendingSeek = null
    else if (Math.abs(state.positionSec - pendingSeek.value) <= 1.2) pendingSeek = null
    else state.positionSec = pendingSeek.value
  }
  return state
}

function flushPendingState(): void {
  pendingTimer = null
  if (!hasPendingState) return
  hasPendingState = false
  const raw = pendingRawState
  pendingRawState = undefined
  sharedStore?.applySnapshot(applyOptimisticOverrides(normalizeState(raw)))
}

function scheduleStateApply(raw: unknown): void {
  pendingRawState = raw
  hasPendingState = true
  if (pendingTimer !== null) return
  pendingTimer = window.setTimeout(flushPendingState, STATE_COALESCE_MS)
}

/** 关闭/复位播放器时丢弃尚未应用的旧快照，避免迟到的合帧把 idle 覆盖回旧状态。 */
function discardPendingState(): void {
  hasPendingState = false
  pendingRawState = undefined
  clearOptimisticOverrides()
  if (pendingTimer !== null) {
    window.clearTimeout(pendingTimer)
    pendingTimer = null
  }
}

function acquirePlayerEvents(playback: ReturnType<typeof usePlaybackStore>): void {
  subscriberCount += 1
  sharedStore = playback
  if (subscriberCount > 1) return

  const token = subscribeToken
  const track = (fn: UnlistenFn) => {
    if (token !== subscribeToken || subscriberCount === 0) fn()
    else sharedUnlisteners.push(fn)
  }
  // 插件独立窗口各有一路独立 libmpv，状态事件单独路由，不能串到主窗口或其它插件窗口。
  const pluginWindow = api.isTauri && getCurrentWindow().label.startsWith('plugin-window-')
  const stateEvent = pluginWindow ? 'plugin-window-player-state' : 'player-state'
  void listen<PlayerState>(stateEvent, (event) => {
    if (token !== subscribeToken) return
    scheduleStateApply(event.payload)
  })
    .then(track)
    .catch(() => {
      // 事件总线不可用：保留本地乐观状态，不阻塞页面
    })
  void listen('playback:host', (event) => {
    if (token !== subscribeToken) return
    sharedStore?.applyHost((event.payload ?? null) as HostEventPayload | null)
  })
    .then(track)
    .catch(() => {
      // 旧版后端没有该事件：忽略
    })
  void listen<{ scope?: string; message?: string; recoverable?: boolean }>(
    'playback:error',
    (event) => {
      if (token !== subscribeToken) return
      const scope = event.payload?.scope
      sharedStore?.setError({
        scope: scope === 'session' || scope === 'host' ? scope : 'handoff',
        message: event.payload?.message || '播放器错误',
        recoverable: Boolean(event.payload?.recoverable),
      })
    },
  )
    .then(track)
    .catch(() => {
      // 同上
    })
}

function releasePlayerEvents(): void {
  subscriberCount = Math.max(0, subscriberCount - 1)
  if (subscriberCount > 0) return
  subscribeToken += 1
  discardPendingState()
  for (const off of sharedUnlisteners.splice(0)) {
    try {
      off()
    } catch {
      // 解绑失败不影响页面卸载
    }
  }
  sharedStore = null
}

export function usePlayer() {
  const playback = usePlaybackStore()
  /** 播放器状态（唯一真相在 playback store；Tauri 下由 player-state 事件驱动） */
  const state = computed(() => playback.snapshot)

  /** 当前「视频洞」矩形（CSS px / 视口坐标）；null = 洞关闭（无原生画面） */
  const videoRect = ref<CssRect | null>(null)

  /* ---------------- 事件订阅 ---------------- */

  onMounted(() => {
    if (!api.isTauri) return
    acquirePlayerEvents(playback)
  })

  onUnmounted(() => {
    if (api.isTauri) releasePlayerEvents()
    stopRectSync()
  })

  /* ---------------- 命令封装（永不抛错） ---------------- */

  /** 乐观更新本地状态（事件到达后会被后端状态覆盖） */
  function patch(patchState: Partial<PlayerState>) {
    playback.patch(patchState)
  }

  /** 演示模式 / 未就绪时的失败兜底：只降级为 error 态，不抛出 */
  function fail(e: unknown) {
    patch({ status: 'error', error: api.formatError(e), buffering: false })
  }

  /** 打开直链；后端未就绪时把错误落到 error 态（播放器窗格展示重试） */
  async function open(
    url: string,
    headers?: Record<string, string>,
    startSec?: number,
    mediaInfo?: DownloadFileInfo | null,
    forceDirect?: boolean,
    decryptKey?: string,
  ): Promise<void> {
    // 浏览器预览没有原生窗口：保留 idle，由 PlayerPane 展示占位说明
    // （Tauri mock 演示模式下 demoMode 同样为 true，但播放走真实 mpv，不能在这里拦）
    if (!api.isTauri) {
      patch({ status: 'idle', url, positionSec: startSec ?? 0, error: '', paused: false })
      return
    }
    // 先进入 opening：解析成功 → 等后端首个 player-state 事件接管
    clearOptimisticOverrides()
    patch({
      status: 'opening',
      url,
      positionSec: startSec ?? 0,
      durationSec: 0,
      paused: false,
      buffering: true,
      cacheSec: 0,
      bufferedRanges: [],
      bufferSpeedBps: 0,
      videoReady: false,
      audioTracks: [],
      subtitleTracks: [],
      activeAudioId: 'no',
      activeSubtitleId: 'no',
      error: '',
    })
    try {
      await api.playerOpen(url, headers, startSec, mediaInfo ?? undefined, forceDirect, decryptKey)
    } catch (e) {
      fail(e)
    }
  }

  /** 关闭播放器并复位状态 */
  async function close(): Promise<void> {
    try {
      if (api.isTauri) await api.playerClose()
    } catch {
      // 关闭失败不影响页面离开
    } finally {
      discardPendingState()
      playback.reset()
    }
  }

  async function play(): Promise<void> {
    if (!api.isTauri) return
    try {
      await api.playerPlay()
      patch({ paused: false })
    } catch {
      // 播放命令失败由状态事件体现，避免弹错
    }
  }

  async function pause(): Promise<void> {
    if (!api.isTauri) return
    try {
      await api.playerPause()
      patch({ paused: true })
    } catch {
      // 同上
    }
  }

  /** 切换播放/暂停：以后端返回值为准，失败时按本地 paused 取反 */
  async function togglePause(): Promise<void> {
    if (!api.isTauri) return
    try {
      const paused = await api.playerTogglePause()
      patch({ paused, status: paused ? 'paused' : 'playing' })
    } catch {
      const paused = !state.value.paused
      patch({ paused, status: paused ? 'paused' : 'playing' })
    }
  }

  /**
   * 重播：EOF 后必须重新 loadfile（keep-open=no 已卸载媒体，seek/play 无效）；
   * 普通播放中仍用 seek(0)+play，避免 HLS 重新拉流。
   */
  async function replay(): Promise<void> {
    if (!api.isTauri) {
      patch({ status: 'playing', positionSec: 0, paused: false })
      return
    }
    if (state.value.status === 'ended') {
      try {
        await api.playerReplay()
        return
      } catch {
        // 没有可用 source（极端情况）：退回 seek+play
      }
    }
    await seek(0)
    await play()
  }

  async function seek(sec: number): Promise<void> {
    if (!api.isTauri) return
    const target = Math.max(0, sec)
    pendingSeek = { value: target, until: Date.now() + OPTIMISTIC_HOLD_MS }
    patch({ positionSec: target })
    try {
      await api.playerSeek(target)
    } catch {
      pendingSeek = null
      // 跳转失败不弹错；下一次状态事件会纠正进度
    }
  }

  /** 音量 0-100 */
  async function setVolume(volume: number): Promise<void> {
    if (!api.isTauri) return
    const value = Math.min(100, Math.max(0, Math.round(volume)))
    const until = Date.now() + OPTIMISTIC_HOLD_MS
    pendingVolume = { value, until }
    if (value > 0) pendingMute = { value: false, until }
    patch({ volume: value, muted: value > 0 ? false : state.value.muted })
    try {
      await api.playerSetVolume(value)
    } catch {
      pendingVolume = null
      // 忽略
    }
  }

  async function setMute(muted: boolean): Promise<void> {
    if (!api.isTauri) return
    pendingMute = { value: muted, until: Date.now() + OPTIMISTIC_HOLD_MS }
    patch({ muted })
    try {
      await api.playerSetMute(muted)
    } catch {
      pendingMute = null
      // 忽略
    }
  }

  async function setRate(rate: number): Promise<void> {
    if (!api.isTauri) return
    const value = Math.min(4, Math.max(0.25, rate))
    patch({ rate: value })
    try {
      await api.playerSetRate(value)
    } catch {
      // 忽略
    }
  }

  async function setVisible(visible: boolean): Promise<void> {
    wantsVisible = visible
    if (!api.isTauri) return
    // 先同步上报一次 rect / 洞，避免原生窗口或裁剪洞短暂停在旧位置
    pushRect()
    try {
      await api.playerSetVisible(visible)
    } catch {
      // 原生窗口未就绪时忽略
    }
  }

  /* ---------------- 矩形同步（物理像素 + rAF 节流） ---------------- */

  /** 需要上报的 DOM 元素（播放器窗格） */
  let targetEl: HTMLElement | null = null
  let resizeObserver: ResizeObserver | null = null
  /** 挂过 scroll 监听的容器（元素替换时需解绑） */
  let scrollEl: HTMLElement | null = null
  let rafId: number | null = null
  /** 上一次上报的矩形：值不变时不重复 invoke */
  let lastRect: PixelRect | null = null
  /** 上一次写入的视频洞 CSS 变量（key 化，避免逐帧写 DOM） */
  let lastHoleKey = ''
  /** 原生窗口期望可见（由 setVisible 控制） */
  let wantsVisible = false
  /** 上一次实际下发的可见性（与 wantsVisible/矩形可见性合成后） */
  let lastVisible = false
  /** 外部直接提供的完整矩形、可见裁剪矩形与四角圆角（插件 iframe 上报时使用） */
  let manualRect: { full: CssRect | null; clip: CssRect | null; radii: CornerRadii } | null = null

  /** 元素完整矩形（CSS px / 视口坐标，允许负数或超出视口） */
  function fullCssRect(el: HTMLElement): CssRect | null {
    const box = el.getBoundingClientRect()
    if (!(box.width >= 2 && box.height >= 2)) return null
    return { x: box.left, y: box.top, width: box.width, height: box.height }
  }

  /** 把完整矩形裁剪到宿主可见区 + 窗口视口（用于 CSS 挖洞裁剪）。 */
  function clipToHost(el: HTMLElement, rect: CssRect): CssRect | null {
    const hostEl = el.closest<HTMLElement>('.page-scroll, .plugin-page')
    const host = hostEl?.getBoundingClientRect()
    const left = Math.max(0, host?.left ?? 0, rect.x)
    const top = Math.max(0, host?.top ?? 0, rect.y)
    const right = Math.min(window.innerWidth, host?.right ?? window.innerWidth, rect.x + rect.width)
    const bottom = Math.min(
      window.innerHeight,
      host?.bottom ?? window.innerHeight,
      rect.y + rect.height,
    )
    const width = right - left
    const height = bottom - top
    if (width < 2 || height < 2) return null
    return { x: left, y: top, width, height }
  }

  /** CSS px 矩形 → 物理像素矩形（player_set_rect 用） */
  function toPixelRect(rect: CssRect): PixelRect {
    const dpr = window.devicePixelRatio || 1
    return {
      x: Math.round(rect.x * dpr),
      y: Math.round(rect.y * dpr),
      width: Math.round(rect.width * dpr),
      height: Math.round(rect.height * dpr),
    }
  }

  function sameRect(a: CssRect | null, b: CssRect | null): boolean {
    if (!a || !b) return a === b
    return a.x === b.x && a.y === b.y && a.width === b.width && a.height === b.height
  }

  function flushRect() {
    rafId = null
    pushRect()
  }

  /** 写 / 清 documentElement 上的视频洞变量（CSS px；值不变不重复写） */
  function applyHole(
    rect: CssRect | null,
    radii:
      | number
      | { tl: number; tr: number; br: number; bl: number } = 0,
  ): void {
    if (!api.isTauri) return
    const style = document.documentElement.style
    if (!rect) {
      if (lastHoleKey === 'closed') return
      lastHoleKey = 'closed'
      style.setProperty('--vbox-hole-w', '0px')
      style.setProperty('--vbox-hole-h', '0px')
      style.setProperty('--vbox-hole-content-w', '0px')
      style.setProperty('--vbox-hole-content-h', '0px')
      style.setProperty('--vbox-hole-clip', 'none')
      style.setProperty('--vbox-hole-content-clip', 'none')
      style.setProperty('--vbox-hole-radius', '0px')
      return
    }
    const px = (value: number) => `${Math.round(value * 100) / 100}px`
    const x = px(rect.x)
    const y = px(rect.y)
    const width = px(rect.width)
    const height = px(rect.height)
    const rawRadii =
      typeof radii === 'number'
        ? { tl: radii, tr: radii, br: radii, bl: radii }
        : radii
    const clampRadius = (value: number) =>
      Number.isFinite(value) ? Math.round(Math.max(0, value) * 100) / 100 : 0
    const safeRadii = {
      tl: clampRadius(rawRadii.tl),
      tr: clampRadius(rawRadii.tr),
      br: clampRadius(rawRadii.br),
      bl: clampRadius(rawRadii.bl),
    }
    const key = `${x},${y},${width},${height},${safeRadii.tl},${safeRadii.tr},${safeRadii.br},${safeRadii.bl}`
    if (key === lastHoleKey) return
    lastHoleKey = key
    style.setProperty('--vbox-hole-x', x)
    style.setProperty('--vbox-hole-y', y)
    style.setProperty('--vbox-hole-w', width)
    style.setProperty('--vbox-hole-h', height)
    // .app-content 不是从窗口原点开始（右侧避开侧栏、下方避开标题栏），
    // 它自己的裁剪坐标系要以元素盒子为原点，所以单独换算一份相对坐标。
    const content = document.querySelector<HTMLElement>('.app-content')?.getBoundingClientRect()
    const cx = rect.x - (content?.left ?? 0)
    const cy = rect.y - (content?.top ?? 0)
    style.setProperty('--vbox-hole-content-x', px(cx))
    style.setProperty('--vbox-hole-content-y', px(cy))
    style.setProperty('--vbox-hole-content-w', width)
    style.setProperty('--vbox-hole-content-h', height)
    // 圆角洞：外轮廓整窗 + evenodd 内洞（四角分别控制，被裁剪的边不再是圆角）。
    const outer = '0px 0px, 100% 0px, 100% 100%, 0px 100%, 0px 0px'
    const inner = roundedHolePoints(rect.x, rect.y, rect.width, rect.height, safeRadii)
    style.setProperty('--vbox-hole-clip', `polygon(evenodd, ${outer}, ${inner})`)
    const innerContent = roundedHolePoints(cx, cy, rect.width, rect.height, safeRadii)
    style.setProperty('--vbox-hole-content-clip', `polygon(evenodd, ${outer}, ${innerContent})`)
    // 浮层（teleport 到 body 的控制条/状态遮罩）与洞共用同一组圆角，
    // 保证非全屏时底部两角也被裁圆；全屏时 radius=0 自动保持方角。
    style.setProperty(
      '--vbox-hole-radius',
      `${px(safeRadii.tl)} ${px(safeRadii.tr)} ${px(safeRadii.br)} ${px(safeRadii.bl)}`,
    )
  }

  /** 同步 videoRect（teleport 浮层定位用；避免逐帧触发无意义的重渲染） */
  function setVideoRect(next: CssRect | null): void {
    if (sameRect(videoRect.value, next)) return
    videoRect.value = next
  }

  /**
   * 计算并下发：物理 rect（原生窗口）+ 可见性 + CSS rect（视频洞 / teleport 浮层）。
   * 三者必须同一 rAF 节拍内更新，否则视频窗口与裁剪洞会错位。
   */
  function pushRect() {
    const el = targetEl
    if (!api.isTauri) return
    if (!el) {
      applyHole(null)
      setVideoRect(null)
      return
    }
    // 完整矩形决定 mpv 里视频的尺寸与位置（不因滚出可视区而缩小）；
    // clip 矩形只决定 CSS 挖洞的可见区域，越界部分被裁切。
    const full = manualRect ? manualRect.full : fullCssRect(el)
    const clip =
      manualRect
        ? manualRect.clip
          ? clipToHost(el, manualRect.clip)
          : null
        : full
          ? clipToHost(el, full)
          : null
    // 洞开启条件：真实视频帧已输出 + 播放状态 + 期望可见 + 有效可见矩形。
    // opening / 首次缓冲阶段 mpv 还没有画面，若此时开洞会露出透明窗口（看到桌面），
    // 所以必须等 videoReady（后端 VIDEO_RECONFIG 事件）后再挖洞。
    const holeOn =
      Boolean(clip) &&
      wantsVisible &&
      state.value.videoReady &&
      HOLE_STATUSES.includes(state.value.status)
    let radii: number | CornerRadii
    if (manualRect) {
      radii =
        holeOn && clip && full
          ? cornerRadii(full, clip, manualRect.radii)
          : manualRect.radii
    } else {
      const radius = elementCornerRadius(el)
      radii = holeOn && clip && full ? cornerRadii(full, clip, radius) : radius
    }
    applyHole(holeOn ? clip : null, radii)
    setVideoRect(holeOn ? clip : null)

    const rect = full ? toPixelRect(full) : null
    // 滚出视口 / 尺寸为 0 时隐藏原生窗口，避免它悬在其它 UI 上
    const visible = Boolean(clip) && wantsVisible
    // 先下发完整位置，再切换可见性：滚动结束恢复时避免用旧 rect 亮一帧。
    if (rect && !sameRect(rect, lastRect)) {
      lastRect = rect
      void api.playerSetRect(rect).catch(() => {
        // 后端命令未就绪 / 窗口重建中：下一次节拍继续尝试
      })
    } else if (!rect) {
      lastRect = null
    }
    if (visible !== lastVisible) {
      lastVisible = visible
      void api.playerSetVisible(visible).catch(() => {
        // 后端命令未就绪：忽略
      })
    }
  }

  /** rAF 节流：一帧最多上报一次 */
  function scheduleRect() {
    if (!api.isTauri || rafId !== null) return
    rafId = window.requestAnimationFrame(flushRect)
  }

  function detachRectTarget() {
    if (rafId !== null) {
      window.cancelAnimationFrame(rafId)
      rafId = null
    }
    if (resizeObserver) {
      resizeObserver.disconnect()
      resizeObserver = null
    }
    window.removeEventListener('resize', scheduleRect)
    document.removeEventListener('scroll', scheduleRect, true)
    if (scrollEl) {
      scrollEl.removeEventListener('scroll', scheduleRect, true)
      scrollEl = null
    }
    targetEl = null
    manualRect = null
    lastRect = null
    lastVisible = false
    // 组件卸载 / 目标切换：关闭视频洞，恢复 .app-shell 完整绘制
    applyHole(null)
    setVideoRect(null)
  }

  /**
   * 开始/切换同步目标（播放器窗格）。
   * 位置变化来源：ResizeObserver、window resize、内容区滚动（capture）。
   * `manual` 用于插件 iframe 主动上报的「完整矩形 + 可见裁剪矩形」。
   */
  function syncRect(
    el: HTMLElement | null,
    manual?: {
      full: CssRect | null
      clip: CssRect | null
      radius?: number
      radii?: Partial<CornerRadii>
    },
  ): void {
    if (!api.isTauri) return
    if (!el) {
      detachRectTarget()
      return
    }
    if (el !== targetEl) {
      detachRectTarget()
      targetEl = el
      if (typeof ResizeObserver !== 'undefined') {
        resizeObserver = new ResizeObserver(scheduleRect)
        resizeObserver.observe(el)
      }
      window.addEventListener('resize', scheduleRect)
      // 兜底：页面级滚动（含 el-scrollbar 内部滚动）同样会改变窗格位置
      document.addEventListener('scroll', scheduleRect, { passive: true, capture: true })
      scrollEl = pageScrollWrap(el)
      scrollEl?.addEventListener('scroll', scheduleRect, { passive: true, capture: true })
    }
    manualRect = manual
      ? {
          full: manual.full,
          clip: manual.clip,
          radii: manual.radii
            ? normalizeCornerRadii(manual.radii)
            : normalizeCornerRadii(manual.radius ?? 0),
        }
      : null
    // 同一元素也可能因滚动/布局变化改了位置：强制重算
    lastRect = null
    scheduleRect()
  }

  /** 停止 rect 同步（组件离开 / 全屏切换前） */
  function stopRectSync(): void {
    detachRectTarget()
  }

  /* ---------------- 状态 → 视频洞（下一帧与 rect 一起重算） ---------------- */

  watch(
    () => [state.value.status, state.value.videoReady] as const,
    () => scheduleRect(),
  )

  return {
    /** 播放器状态（只读快照，响应式） */
    state,
    /** 视频洞 / teleport 浮层矩形（CSS px / 视口坐标）；null 表示当前无原生画面 */
    videoRect,
    open,
    close,
    play,
    pause,
    togglePause,
    replay,
    seek,
    setVolume,
    setMute,
    setRate,
    setVisible,
    syncRect,
    stopRectSync,
  }
}
