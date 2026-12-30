<!-- 应用插件页面：在沙箱 iframe 中运行插件的 HTML 应用。
     宿主负责：创建运行时会话、注入 boot/SDK、postMessage 桥接 window.vbox 能力、
     同步 VBox 主题 token、原生播放覆盖层、下载任务与开发模式调试。 -->
<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { ElMessage, ElMessageBox } from 'element-plus'
import * as api from '@/api'
import PlayerPane from '@/components/PlayerPane.vue'
import SolarIcon from '@/components/SolarIcon.vue'
import PluginDanmaku from '@/components/PluginDanmaku.vue'
import PluginPlayerControls from '@/components/PluginPlayerControls.vue'
import { usePlayer } from '@/composables/usePlayer'
import { usePlaybackStore } from '@/store/playback'
import { usePluginsStore } from '@/store/plugins'
import { useUiStore } from '@/store/ui'
import { copyToClipboard } from '@/utils/clipboard'
import {
  claimPluginPlaybackOwner,
  isPluginPlaybackOwner,
  nextPluginPlaybackOwnerId,
  releasePluginPlaybackOwner,
  runPluginPlaybackOp,
} from './playbackCoordinator'
import {
  DEFAULT_DANMAKU_COLOR,
  DEFAULT_DANMAKU_FONT_FAMILY,
  DEFAULT_DANMAKU_FONT_WEIGHT,
  isDanmakuColor,
  isDanmakuFontFamily,
  normalizeDanmakuColor as normalizeCssColor,
  normalizeDanmakuFontWeight,
} from '@/utils/danmaku'
import type {
  DownloadAction,
  DownloadDanmakuItem,
  DownloadStartPayload,
  DownloadTask,
  DanmakuOverlayItem,
  ExtFileFilter,
  ExtFilePickOptions,
  ExtSessionInfo,
  FavoriteItem,
  HistoryItem,
  PlayerChapter,
  PlayerHighlightPoint,
  PlayerPreviewSheet,
  PlayerState,
  PlayerTrack,
  PluginInfo,
  PluginDanmakuConfig,
  PluginPlayerControlQuality,
  PluginPlayerControlsAction,
  PluginPlayerControlsConfig,
} from '@/types'

type PlaybackState = 'idle' | 'opening' | 'playing' | 'paused' | 'ended' | 'error'

interface RpcError extends Error {
  code: string
  details?: unknown
}

interface PlayerHandle {
  id: string
  state: PlaybackState
  ready: Promise<void>
  lastProgressAt: number
  mode: 'overlay' | 'embedded' | 'surface'
}

type PluginFit = 'contain' | 'cover'

interface PluginPlaySource {
  url: string
  headers?: Record<string, string>
  referer?: string
  userAgent?: string
  title?: string
  startSec?: number
  decryptKey?: string
  subtitles?: Array<{ url: string; title?: string; lang?: string }>
}

interface PluginSurfaceState {
  id: string
  fit: PluginFit
  autoPause: boolean
  muted: boolean
  volume: number
  source: PluginPlaySource | null
  handle: PlayerHandle | null
  autoPaused: boolean
  rect: Record<string, unknown> | null
}

interface PluginTrackSnapshotItem {
  id: string
  label: string
  lang?: string
  codec?: string
  external: boolean
}

interface PluginTracksSnapshot {
  audioTracks: PluginTrackSnapshotItem[]
  subtitleTracks: PluginTrackSnapshotItem[]
  activeAudioId: string
  activeSubtitleId: string
}

interface PluginDownloadEntry {
  url: string
  title: string
  task?: DownloadTask
  fingerprint?: string
}

interface PluginMessage {
  source?: string
  type?: string
  id?: string | number
  method?: string
  params?: Record<string, unknown>
}

const props = withDefaults(
  defineProps<{
    /** 常驻宿主传入的插件 key；留空时回退到当前路由参数（兼容独立插件窗口） */
    pluginKey?: string
    pluginPage?: string
    /** 宿主页面是否可见：隐藏时只暂停并关闭视频洞，不销毁 iframe 和会话 */
    active?: boolean
    floating?: boolean
    /** 浮窗拖动 / 缩放 / 显隐时递增，用于触发视频洞重新同步 */
    layoutTick?: number
  }>(),
  { pluginKey: '', pluginPage: '', active: true, floating: false, layoutTick: 0 },
)

const route = useRoute()
const router = useRouter()
const ui = useUiStore()
const playback = usePlaybackStore()
const plugins = usePluginsStore()
const embeddedPlayer = usePlayer()
/** 当前宿主页在共享 libmpv 上的持有者标识。 */
const playbackOwnerId = nextPluginPlaybackOwnerId()
/** 隐藏插件的内嵌播放已挂起：句柄保留，但后端媒体已卸载，回到前台时按记录恢复。 */
let embeddedSuspended = false
let embeddedSuspendResume = false
let embeddedSessionSource: PluginPlaySource | null = null
let lastEmbeddedPosition = 0
let lastEmbeddedWasPlaying = false
let lastEmbeddedMuted = false
let lastEmbeddedVolume = 100
let lastEmbeddedRate = 1
let hostActiveToken = 0

const key = computed(() => props.pluginKey || String(route.params.key ?? ''))
const page = computed(() => props.pluginPage || String(route.params.page ?? ''))
const session = ref<ExtSessionInfo | null>(null)
const localBase = ref('')
const loading = ref(true)
const errorText = ref('')
const pageReady = ref(false)
const PLUGIN_READY_TIMEOUT_MS = 20000
let pageReadyTimer: number | null = null
const showPageLoading = computed(
  () => !errorText.value && (loading.value || (!!session.value && !pageReady.value)),
)

function clearPageReadyTimer(): void {
  if (pageReadyTimer !== null) {
    window.clearTimeout(pageReadyTimer)
    pageReadyTimer = null
  }
}

function armPageReadyTimer(): void {
  clearPageReadyTimer()
  pageReadyTimer = window.setTimeout(() => {
    pageReadyTimer = null
    if (!pageReady.value && !errorText.value) {
      errorText.value = `插件加载超时（${PLUGIN_READY_TIMEOUT_MS / 1000} 秒），请检查插件或开发服务后重试`
    }
  }, PLUGIN_READY_TIMEOUT_MS)
}

const iframeEl = ref<HTMLIFrameElement | null>(null)
const pluginPageEl = ref<HTMLElement | null>(null)

const pluginControls = ref<{ id: string; config: PluginPlayerControlsConfig } | null>(null)
const pluginControlsTick = ref(0)
/** 仅由插件 iframe 内的指针活动递增，用于清除宿主控制条的悬停态 */
const pluginControlsPointerTick = ref(0)
const pluginControlsVisible = ref(false)
const pluginFullscreen = ref(false)
let controlsSeq = 0

const pluginDanmaku = ref<{ id: string; config: PluginDanmakuConfig } | null>(null)
let danmakuSeq = 0

let surfaceSeq = 0
let pluginSurface: PluginSurfaceState | null = null
let embeddedVisibleRatio = 0
const pickedFilePaths = new Set<string>()
let imageRequestSeq = 0
const MAX_IMAGE_PREFETCH = 64

const overlayVisible = ref(false)
const playerTitle = ref('')
const playerPane = ref<InstanceType<typeof PlayerPane> | null>(null)
const embedStageEl = ref<HTMLElement | null>(null)
let activeHandle: PlayerHandle | null = null
let handleSeq = 0
let sdkReady = false
let loadSeq = 0
let embeddedActive = false
const pluginEmbeddedActive = ref(false)
let lastEmbeddedRect: Record<string, unknown> | null = null
let embeddedObserver: ResizeObserver | null = null
let embedVisibility: Promise<void> = Promise.resolve()

function setEmbedVisible(visible: boolean): Promise<void> {
  // 宿主页隐藏时无论内部调用方请求什么都保持原生画面关闭
  const allowed = visible && props.active
  const task = embedVisibility.then(
    () => embeddedPlayer.setVisible(allowed),
    () => embeddedPlayer.setVisible(allowed),
  )
  embedVisibility = task.catch(() => {})
  return task
}

function enqueuePlayerOp<T>(operation: () => Promise<T> | T): Promise<T> {
  return runPluginPlaybackOp(operation)
}

const downloads = new Map<string, PluginDownloadEntry>()
let downloadTimer: number | undefined
/** 防止同一会话并发打开多个登录窗口。 */
let authLoginPending = false

const entryPath = computed(() => {
  const current = session.value
  if (!current) return ''
  return current.entry.split('/').map(encodeURIComponent).join('/')
})

const iframeSrc = computed(() => {
  const current = session.value
  const base = current?.devBase || localBase.value
  if (!current || !base) return ''
  const hash = page.value ? `#/${encodeURIComponent(page.value)}` : '#/'
  // 独立插件窗口：通过查询参数声明窗口角色，SDK 暴露为 vbox.app.windowKind；
  // 状态接力仍由插件通过共享的 vbox.storage 完成。
  const windowQuery = route.name === 'plugin-window' ? '?vbox_window=popup' : ''
  return `${base.replace(/\/+$/, '')}/ext/${encodeURIComponent(current.sessionId)}/${entryPath.value}${windowQuery}${hash}`
})

function rpcError(code: string, message: string, details?: unknown): RpcError {
  const error = new Error(message) as RpcError
  error.code = code
  error.details = details
  return error
}

function serializeError(error: unknown): { code: string; message: string; details?: unknown } {
  if (error && typeof error === 'object' && 'code' in error) {
    const coded = error as RpcError
    return {
      code: typeof coded.code === 'string' ? coded.code : 'E_INTERNAL',
      message: coded.message || '插件调用失败',
      ...(coded.details !== undefined ? { details: coded.details } : {}),
    }
  }
  const text = api.formatError(error)
  const match = /^([A-Z][A-Z0-9_]+):\s*(.+)$/s.exec(text)
  if (match) return { code: match[1], message: match[2] }
  return { code: 'E_INTERNAL', message: text || '插件调用失败' }
}

function asRecord(value: unknown): Record<string, unknown> | null {
  return value && typeof value === 'object' && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : null
}

function asString(value: unknown): string {
  return typeof value === 'string' ? value : ''
}

function requireSession(): ExtSessionInfo {
  const current = session.value
  if (!current) throw rpcError('E_INTERNAL', '插件会话尚未就绪')
  return current
}

function requirePermission(permission: string): ExtSessionInfo {
  const current = requireSession()
  if (!current.permissions.includes(permission)) {
    throw rpcError('E_PERMISSION_DENIED', `插件清单未声明 ${permission} 权限`)
  }
  return current
}

function normalizePluginFit(value: unknown): PluginFit {
  if (value === undefined || value === null || value === '') return 'contain'
  if (value === 'contain' || value === 'cover') return value
  throw rpcError('E_INVALID_ARGUMENT', 'fit 只能是 contain 或 cover')
}

function normalizePluginSource(raw: Record<string, unknown> | null): PluginPlaySource {
  if (!raw) throw rpcError('E_INVALID_ARGUMENT', '缺少播放源')
  const url = asString(raw.url).trim()
  if (!/^https?:\/\//i.test(url)) {
    throw rpcError('E_INVALID_ARGUMENT', '需要有效的 http(s) 视频 URL')
  }
  const headers: Record<string, string> = {}
  const rawHeaders = asRecord(raw.headers)
  if (rawHeaders) {
    for (const [name, value] of Object.entries(rawHeaders)) {
      if (name.trim() && typeof value === 'string') headers[name] = value
    }
  }
  const startRaw = Number(raw.startSec)
  const subtitles: NonNullable<PluginPlaySource['subtitles']> = []
  if (Array.isArray(raw.subtitles)) {
    for (const item of raw.subtitles.slice(0, 16)) {
      const row = asRecord(item)
      const subtitleUrl = asString(row?.url).trim()
      if (!row || !/^https?:\/\//i.test(subtitleUrl)) continue
      const track: { url: string; title?: string; lang?: string } = { url: subtitleUrl }
      const title = asString(row.title)
      const lang = asString(row.lang)
      if (title) track.title = title.slice(0, 120)
      if (lang) track.lang = lang.slice(0, 32)
      subtitles.push(track)
    }
  }
  const source: PluginPlaySource = { url }
  if (Object.keys(headers).length) source.headers = headers
  const referer = asString(raw.referer).trim()
  if (referer) source.referer = referer
  const userAgent = asString(raw.userAgent).trim()
  if (userAgent) source.userAgent = userAgent
  const title = asString(raw.title).trim()
  if (title) source.title = title.slice(0, 200)
  const decryptKey = asString(raw.decryptKey).trim()
  if (decryptKey) source.decryptKey = decryptKey
  if (Number.isFinite(startRaw) && startRaw > 0) source.startSec = startRaw
  if (subtitles.length) source.subtitles = subtitles
  return source
}

function pluginFitOrThrow(fit: unknown): PluginFit {
  if (fit !== 'contain' && fit !== 'cover') {
    throw rpcError('E_INVALID_ARGUMENT', 'fit 只能是 contain 或 cover')
  }
  return fit
}

/** 当前插件播放的轨道快照；无活动播放时返回空轨道，避免带出其它页面状态。 */
function currentPluginTracks(): PluginTracksSnapshot {
  const snap = playback.snapshot
  const mapTrack = (track: PlayerTrack): PluginTrackSnapshotItem => {
    const item: PluginTrackSnapshotItem = {
      id: String(track.id),
      label: track.label || `轨道 ${track.id}`,
      external: Boolean(track.external),
    }
    if (track.lang) item.lang = track.lang
    if (track.codec) item.codec = track.codec
    return item
  }
  return {
    audioTracks: (snap.audioTracks ?? []).map(mapTrack),
    subtitleTracks: (snap.subtitleTracks ?? []).map(mapTrack),
    activeAudioId: snap.activeAudioId || 'no',
    activeSubtitleId: snap.activeSubtitleId || 'no',
  }
}

function emptyPluginTracks(): PluginTracksSnapshot {
  return {
    audioTracks: [],
    subtitleTracks: [],
    activeAudioId: 'no',
    activeSubtitleId: 'no',
  }
}

function emitPluginTracks(): void {
  const handle = activeHandle
  if (!sdkReady || !handle || !isHandleLive(handle)) return
  sendEvent('player-tracks', { handleId: handle.id, ...currentPluginTracks() })
}

function fileNameFromPath(path: string): string {
  const parts = path.split(/[\\/]/)
  return parts[parts.length - 1] || path
}

function sendToPlugin(message: Record<string, unknown>) {
  iframeEl.value?.contentWindow?.postMessage(message, '*')
}

function reply(id: string | number, result: unknown) {
  sendToPlugin({ source: 'vbox-host', type: 'reply', id, ok: true, result })
}

function replyError(id: string | number, error: unknown) {
  sendToPlugin({ source: 'vbox-host', type: 'reply', id, ok: false, error: serializeError(error) })
}

function sendEvent(event: string, payload: unknown) {
  sendToPlugin({ source: 'vbox-host', type: 'event', event, payload })
}

/* ---------------- 宿主页面显隐保活（不销毁 iframe/session） ---------------- */

/** 记录当前持有共享 libmpv 时插件页的播放快照，供挂起/切回时恢复。 */
function rememberEmbeddedSnapshot(force = false): void {
  if (!embeddedActive || !isPluginPlaybackOwner(playbackOwnerId)) return
  if (!force && (!props.active || embeddedSuspended)) return
  const snap = playback.snapshot
  if (snap.status === 'idle') return
  lastEmbeddedPosition = snap.positionSec
  lastEmbeddedWasPlaying =
    (snap.status === 'playing' || snap.status === 'buffering' || snap.status === 'opening') &&
    !snap.paused
  lastEmbeddedMuted = snap.muted
  lastEmbeddedVolume = snap.volume
  lastEmbeddedRate = Number.isFinite(snap.rate) && snap.rate > 0 ? snap.rate : 1
}

/** 切换插件时单一 libmpv 不能同时保留两个插件的媒体：挂起当前页并释放后端。 */
async function suspendEmbeddedPlayback(): Promise<void> {
  const handle = activeHandle
  const hasEmbeddedSession = embeddedActive && !!handle && isEmbeddedMode(handle.mode)
  pluginEmbeddedActive.value = false
  if (!hasEmbeddedSession) {
    embeddedSuspended = false
    return
  }
  const owned = isPluginPlaybackOwner(playbackOwnerId)
  if (owned) rememberEmbeddedSnapshot(true)
  embeddedSuspended = true
  embeddedSuspendResume = lastEmbeddedWasPlaying
  if (!owned) return
  try {
    await setEmbedVisible(false)
  } catch {
    // 原生窗口可能已不可用
  }
  releasePluginPlaybackOwner(playbackOwnerId)
  try {
    await embeddedPlayer.close()
  } catch {
    // 播放器已卸载时忽略
  }
  embeddedPlayer.stopRectSync()
}

/** 如果共享播放器当前由其它插件页持有，先清掉对方媒体再接管，避免显示上一个插件的画面。 */
async function detachForeignPlayback(): Promise<void> {
  if (isPluginPlaybackOwner(playbackOwnerId)) return
  try {
    await setEmbedVisible(false)
  } catch {
    // 原生窗口可能已不可用
  }
  try {
    await embeddedPlayer.close()
  } catch {
    // 播放器已卸载时忽略
  }
}

async function restoreEmbeddedPlayback(): Promise<void> {
  const handle = activeHandle
  const source = embeddedSessionSource
  if (!handle || handle.mode !== 'embedded' || !source) return
  await detachForeignPlayback()
  claimPluginPlaybackOwner(playbackOwnerId)
  embeddedSuspended = false
  pluginEmbeddedActive.value = true
  await nextTick()
  markSurfaceOwned()
  applyEmbeddedRect(lastEmbeddedRect)
  try {
    await setEmbedVisible(true)
  } catch {
    // 原生窗口尚未就绪时由状态流程兜底
  }
  const startSec = Math.max(0, Number(lastEmbeddedPosition) || 0)
  const shouldResume = embeddedSuspendResume
  const savedMuted = lastEmbeddedMuted
  const savedVolume = lastEmbeddedVolume
  const savedRate = lastEmbeddedRate
  handle.state = 'opening'
  handle.lastProgressAt = 0
  sendPlayerEvent(handle.id, 'state', 'opening')
  handle.ready = embeddedPlayer
    .open(
      source.url,
      buildPlayHeaders(source),
      startSec,
      null,
      false,
      source.decryptKey,
    )
    .then(
      async () => {
        if (activeHandle?.id !== handle.id) return
        try {
          if (Number.isFinite(savedVolume)) await embeddedPlayer.setVolume(savedVolume)
          await embeddedPlayer.setMute(savedMuted)
          if (Number.isFinite(savedRate) && savedRate > 0) {
            await embeddedPlayer.setRate(Math.min(4, Math.max(0.25, savedRate)))
          }
        } catch {
          // 音量为尽力恢复
        }
        if (!shouldResume) {
          try {
            await embeddedPlayer.pause()
          } catch {
            // 保持暂停失败时由状态事件兜底
          }
        }
      },
      (error) => {
        if (activeHandle?.id !== handle.id) return
        if (handle.state !== 'error') {
          handle.state = 'error'
          sendPlayerEvent(handle.id, 'state', 'error')
          sendPlayerEvent(handle.id, 'error', serializeError(error))
        }
      },
    )
}

async function restoreSurfacePlayback(): Promise<void> {
  const surface = pluginSurface
  const handle = activeHandle
  if (!surface || !handle || handle.mode !== 'surface' || !surface.source) return
  await detachForeignPlayback()
  embeddedSuspended = false
  const shouldResume = embeddedSuspendResume
  const startSec = Math.max(0, Number(lastEmbeddedPosition) || 0)
  surface.source = { ...surface.source, startSec }
  const restored = await startSurfacePlayback(
    surface,
    surface.source,
    surface.rect,
    lastEmbeddedRate,
  )
  sendPlayerEvent(restored.id, 'state', 'opening')
  if (!shouldResume) {
    await restored.ready.catch(() => {})
    try {
      await embeddedPlayer.pause()
    } catch {
      // 保持暂停失败时由状态事件兜底
    }
  }
}

async function deactivatePluginHost(): Promise<void> {
  ++hostActiveToken
  if (pluginFullscreen.value) {
    if (api.isTauri) void getCurrentWindow().setFullscreen(false).catch(() => {})
    if (document.fullscreenElement === pluginPageEl.value) {
      void document.exitFullscreen().catch(() => {})
    }
    applyPluginFullscreenChrome(false)
    clearPluginFullscreenTimers()
  }
  await suspendEmbeddedPlayback()
  pluginControlsVisible.value = false
  sendControlsVisible()
}

async function activatePluginHost(): Promise<void> {
  const token = ++hostActiveToken
  await nextTick()
  await new Promise<void>((resolve) => window.requestAnimationFrame(() => resolve()))
  if (token !== hostActiveToken || !props.active) return
  const handle = activeHandle
  if (embeddedActive && handle && isEmbeddedMode(handle.mode)) {
    if (embeddedSuspended || !isPluginPlaybackOwner(playbackOwnerId)) {
      if (handle.mode === 'surface') await restoreSurfacePlayback()
      else await restoreEmbeddedPlayback()
    } else {
      refreshEmbeddedRect()
      try {
        await setEmbedVisible(true)
      } catch {
        // 原生窗口可能已不可用
      }
      if (embeddedSuspendResume && activeHandle && props.active) {
        embeddedSuspendResume = false
        try {
          await embeddedPlayer.play()
        } catch {
          // 恢复播放失败时保持暂停态
        }
      }
    }
  }
  if (sdkReady) {
    sendTheme()
    sendFullscreenState()
    sendControlsVisible()
  }
}

function handleHostActive(active: boolean): void {
  void runPluginPlaybackOp(() => (active ? activatePluginHost() : deactivatePluginHost())).catch(
    () => {},
  )
}

const pluginOverlayActive = computed(() => pluginEmbeddedActive.value && props.active)
/** 内嵌播放中或插件加载/切集阶段保持控制条挂载可见（loading 由插件声明） */
const pluginControlsActive = computed(
  () =>
    props.active &&
    (pluginEmbeddedActive.value || Boolean(pluginControls.value?.config.loading)),
)

watch(
  () => props.active,
  (active) => {
    handleHostActive(active)
  },
)

watch(
  () => props.layoutTick,
  () => {
    if (!props.active) return
    window.requestAnimationFrame(() => {
      refreshEmbeddedRect()
    })
  },
)

/* ---------------- 主题 token 同步 ---------------- */

function collectThemeTokens(): Record<string, string> {
  const names = new Set<string>()
  const scan = (rules: CSSRuleList | undefined) => {
    if (!rules) return
    for (const rule of Array.from(rules)) {
      const withChildren = rule as CSSRule & { cssRules?: CSSRuleList }
      if (withChildren.cssRules) scan(withChildren.cssRules)
      const text = rule.cssText ?? ''
      const regex = /(--[a-zA-Z0-9_-]+)\s*:/g
      let match: RegExpExecArray | null
      while ((match = regex.exec(text))) {
        if (!match[1].startsWith('--vbox-hole-')) names.add(match[1])
      }
    }
  }
  for (const sheet of Array.from(document.styleSheets)) {
    try {
      scan(sheet.cssRules)
    } catch {
      // 跨域样式表不可读，跳过
    }
  }
  if (!names.size) {
    for (const name of [
      '--bg',
      '--surface',
      '--surface-card',
      '--text',
      '--text-regular',
      '--text-muted',
      '--text-strong',
      '--border',
      '--border-light',
      '--accent',
      '--accent-hover',
      '--accent-contrast',
      '--danger',
      '--success',
      '--warning',
      '--info',
      '--radius-sm',
      '--radius-md',
      '--radius-lg',
      '--shadow-1',
      '--shadow-2',
      '--font-mono',
    ]) {
      names.add(name)
    }
  }
  const style = getComputedStyle(document.documentElement)
  const tokens: Record<string, string> = {}
  for (const name of names) {
    const value = style.getPropertyValue(name).trim()
    if (value) tokens[name] = value
  }
  return tokens
}

function sendTheme() {
  if (!sdkReady) return
  sendEvent('theme', { mode: ui.resolvedMode, tokens: collectThemeTokens() })
}

watch(
  () => [ui.resolvedMode, ui.hue, ui.backdrop],
  async () => {
    await nextTick()
    sendTheme()
  },
)

/* ---------------- 会话生命周期 ---------------- */

function clearSessionFilters() {
  void api.pluginClearSessionFilters().catch(() => {})
}

function closeCurrentSession() {
  const current = session.value
  session.value = null
  pluginControls.value = null
  pluginControlsTick.value = 0
  pluginControlsPointerTick.value = 0
  pluginDanmaku.value = null
  pluginSurface = null
  pickedFilePaths.clear()
  embeddedVisibleRatio = 0
  clearSessionFilters()
  if (current) {
    void api.appPluginSessionClose(current.sessionId).catch(() => {})
  }
}

async function init() {
  const target = key.value
  const seq = ++loadSeq
  pluginControls.value = null
  pluginControlsTick.value = 0
  pluginControlsPointerTick.value = 0
  pluginDanmaku.value = null
  pluginSurface = null
  pickedFilePaths.clear()
  clearSessionFilters()
  void stopPluginPlayback(false)
  stopDownloadPolling()
  downloads.clear()
  closeCurrentSession()
  clearPageReadyTimer()
  sdkReady = false
  pageReady.value = false
  loading.value = true
  errorText.value = ''
  if (!target) {
    loading.value = false
    errorText.value = '缺少插件标识'
    return
  }
  try {
    const info = await api.appPluginSessionOpen(target)
    if (seq !== loadSeq) {
      void api.appPluginSessionClose(info.sessionId).catch(() => {})
      return
    }
    // 本地服务既用于开发插件的文档源兜底，也始终用于图片代理 / 媒体流 / 下载链接；
    // 开发插件同样必须拿到 localBase，否则 media.image 会报“本地服务尚未启动”。
    const base = await api.localBase()
    if (!base) throw new Error('本地服务尚未启动')
    if (seq !== loadSeq) {
      void api.appPluginSessionClose(info.sessionId).catch(() => {})
      return
    }
    localBase.value = base.replace(/\/+$/, '')
    session.value = info
    armPageReadyTimer()
  } catch (error) {
    clearPageReadyTimer()
    if (seq === loadSeq) errorText.value = api.formatError(error)
  } finally {
    if (seq === loadSeq) loading.value = false
  }
}

watch(key, () => {
  void init()
})

/* ---------------- 原生播放覆盖层 ---------------- */

function mapPlaybackState(status: string): PlaybackState {
  if (status === 'buffering') return 'playing'
  if (
    status === 'idle' ||
    status === 'opening' ||
    status === 'playing' ||
    status === 'paused' ||
    status === 'ended' ||
    status === 'error'
  ) {
    return status
  }
  return 'playing'
}

function sendPlayerEvent(handleId: string, event: string, data?: unknown) {
  sendEvent('player', { handleId, event, ...(data !== undefined ? { data } : {}) })
}

function setHandleState(handle: PlayerHandle, state: PlaybackState) {
  if (handle.state === state) return
  handle.state = state
  sendPlayerEvent(handle.id, 'state', state)
  if (state === 'ended') sendPlayerEvent(handle.id, 'ended')
  if (state === 'error') {
    const message = (playback.snapshot as PlayerState & { error?: string }).error ?? '播放失败'
    sendPlayerEvent(handle.id, 'error', { code: 'E_PLAYER', message })
  }
}

function isHandleLive(handle: PlayerHandle | null): handle is PlayerHandle {
  if (!handle || !props.active || embeddedSuspended) return false
  return handle.mode === 'overlay' ? overlayVisible.value : embeddedActive
}

watch(
  () => [playback.snapshot.status, playback.snapshot.videoReady] as const,
  ([status, videoReady]) => {
    const handle = activeHandle
    if (!isHandleLive(handle)) return
    // 切换内嵌播放时，旧会话关闭或新会话初始化会短暂回到 idle；
    // 这时不能把 idle 发给新句柄，否则插件的 rect 追踪器会停止、视频画面丢失。
    if (status === 'idle') return
    // 首帧真正输出前不要报 playing：插件据此隐藏封面，过早隐藏会在开洞前露底闪烁。
    const effective =
      (status === 'playing' || status === 'buffering') && !videoReady
        ? 'opening'
        : mapPlaybackState(status)
    if (effective === 'playing') {
      // 等宿主真正打开视频洞后再通知插件隐藏封面，避免封面先消失露出背景。
      const targetHandle = handle
      const notifyPlaying = (attempt = 0): void => {
        window.requestAnimationFrame(() => {
          if (activeHandle !== targetHandle || !isHandleLive(targetHandle)) return
          if (
            isEmbeddedMode(targetHandle.mode) &&
            !embeddedPlayer.videoRect.value &&
            attempt < 12
          ) {
            notifyPlaying(attempt + 1)
            return
          }
          setHandleState(targetHandle, 'playing')
        })
      }
      notifyPlaying()
      return
    }
    setHandleState(handle, effective)
  },
)

watch(
  () => [
    playback.snapshot.positionSec,
    playback.snapshot.durationSec,
    playback.snapshot.bufferSpeedBps,
  ],
  () => {
    const handle = activeHandle
    if (!isHandleLive(handle)) return
    if (handle.state !== 'opening' && handle.state !== 'playing' && handle.state !== 'paused') {
      return
    }
    const now = performance.now()
    if (now - handle.lastProgressAt < 200) return
    handle.lastProgressAt = now
    const snap = playback.snapshot
    const time = snap.positionSec ?? 0
    const duration = snap.durationSec || 0
    const bufferSpeedBps = Math.max(0, Number(snap.bufferSpeedBps) || 0)
    sendPlayerEvent(handle.id, 'progress', {
      time,
      duration: duration > 0 ? duration : null,
      percent: duration > 0 ? Math.min(100, Math.max(0, (time / duration) * 100)) : null,
      bufferSpeedBps,
    })
  },
)

watch(
  () => {
    const snap = playback.snapshot
    const trackKey = (tracks: PlayerTrack[] | undefined) =>
      (tracks ?? [])
        .map(
          (track) =>
            `${track.id}:${track.label}:${track.lang ?? ''}:${track.codec ?? ''}:${
              track.external ? 1 : 0
            }`,
        )
        .join('|')
    return `${snap.activeAudioId}|${snap.activeSubtitleId}|${trackKey(
      snap.audioTracks,
    )}|${trackKey(snap.subtitleTracks)}`
  },
  () => {
    if (!props.active || embeddedSuspended) return
    emitPluginTracks()
  },
)

watch(
  () => [
    playback.snapshot.status,
    playback.snapshot.positionSec,
    playback.snapshot.paused,
    playback.snapshot.muted,
    playback.snapshot.volume,
    playback.snapshot.rate,
  ] as const,
  () => {
    rememberEmbeddedSnapshot()
  },
)

watch(
  () => [playback.snapshot.status, playback.snapshot.paused] as const,
  () => {
    evaluateSurfaceAutoPause()
  },
)

function isEmbeddedMode(mode: PlayerHandle['mode']): boolean {
  return mode === 'embedded' || mode === 'surface'
}

async function stopPluginPlayback(notifySdk: boolean): Promise<void> {
  const handle = activeHandle
  const wasSurface = handle?.mode === 'surface'
  if (handle) {
    activeHandle = null
    if (pluginSurface && pluginSurface.id === handle.id) {
      pluginSurface.handle = null
      pluginSurface.autoPaused = false
    }
    if (notifySdk) {
      handle.state = 'idle'
      sendPlayerEvent(handle.id, 'state', 'idle')
    }
  }
  const wasOverlay = overlayVisible.value
  if (wasOverlay) overlayVisible.value = false

  if (embeddedActive) {
    const owned = isPluginPlaybackOwner(playbackOwnerId)
    embeddedActive = false
    pluginEmbeddedActive.value = false
    embeddedSuspended = false
    embeddedSuspendResume = false
    embeddedSessionSource = null
    lastEmbeddedRect = null
    embeddedVisibleRatio = 0
    if (owned) {
      try {
        await setEmbedVisible(false)
      } catch {
        // 原生窗口可能已关闭
      }
      releasePluginPlaybackOwner(playbackOwnerId)
      try {
        await embeddedPlayer.close()
      } catch {
        // 播放器已卸载时忽略
      }
      embeddedPlayer.stopRectSync()
    }
    const stage = embedStageEl.value
    if (stage) {
      stage.style.left = '0px'
      stage.style.top = '0px'
      stage.style.width = '0px'
      stage.style.height = '0px'
      stage.style.clipPath = ''
      stage.style.setProperty('-webkit-clip-path', '')
    }
  }

  if (wasOverlay) {
    await nextTick()
    const pane = playerPane.value
    if (pane) {
      try {
        await pane.close()
      } catch {
        // 播放器已卸载时忽略
      }
    }
  }

  // 表面停止后恢复普通播放器的默认填充；下次表面 mount / setFit 会重新设置。
  if (wasSurface) {
    try {
      await api.playerSetFit('contain')
    } catch {
      // 旧后端或演示模式忽略
    }
  }
}

/** 释放当前插件表面（destroy / 新 play / 页面切换）：通知句柄 idle 并停止播放。 */
async function releasePluginSurface(notifySdk: boolean): Promise<void> {
  const surface = pluginSurface
  if (!surface) return
  pluginSurface = null
  const handle = activeHandle
  if (handle && handle.mode === 'surface' && handle.id === surface.id) {
    await stopPluginPlayback(notifySdk)
    return
  }
  if (notifySdk) {
    if (surface.handle) surface.handle.state = 'idle'
    sendPlayerEvent(surface.id, 'state', 'idle')
  }
  surface.handle = null
  try {
    await api.playerSetFit('contain')
  } catch {
    // 忽略
  }
}

function stopFromOverlay() {
  void stopPluginPlayback(true)
}

function buildPlayHeaders(source: {
  headers?: unknown
  referer?: unknown
  userAgent?: unknown
}): Record<string, string> {
  const headers: Record<string, string> = {}
  const rawHeaders = asRecord(source.headers)
  if (rawHeaders) {
    for (const [name, value] of Object.entries(rawHeaders)) {
      if (name.trim() && typeof value === 'string') headers[name] = value
    }
  }
  const referer = asString(source.referer)
  const userAgent = asString(source.userAgent)
  if (referer) headers.Referer = referer
  if (userAgent) headers['User-Agent'] = userAgent
  return headers
}

function intersectCssRect(
  a: { x: number; y: number; width: number; height: number },
  b: { x: number; y: number; width: number; height: number },
) {
  const x0 = Math.max(a.x, b.x)
  const y0 = Math.max(a.y, b.y)
  const x1 = Math.min(a.x + a.width, b.x + b.width)
  const y1 = Math.min(a.y + a.height, b.y + b.height)
  return { x: x0, y: y0, width: Math.max(0, x1 - x0), height: Math.max(0, y1 - y0) }
}

interface CornerRadii {
  tl: number
  tr: number
  br: number
  bl: number
}

function readCornerRadii(el: HTMLElement): CornerRadii {
  try {
    const cs = window.getComputedStyle(el)
    const parse = (value: string) => {
      const n = parseFloat(value)
      return Number.isFinite(n) && n > 0 ? n : 0
    }
    return {
      tl: parse(cs.borderTopLeftRadius),
      tr: parse(cs.borderTopRightRadius),
      br: parse(cs.borderBottomRightRadius),
      bl: parse(cs.borderBottomLeftRadius),
    }
  } catch {
    return { tl: 0, tr: 0, br: 0, bl: 0 }
  }
}

function defaultEmbeddedRadius(): number {
  try {
    const raw = window.getComputedStyle(document.documentElement).getPropertyValue('--radius-lg')
    const value = parseFloat(raw)
    if (Number.isFinite(value) && value > 0) return value
  } catch {
    // 读取失败时退回默认圆角
  }
  return 12
}

/**
 * 视频洞四角圆角：非全屏时主窗口默认圆角（--radius-lg）；
 * 贴着宿主内容区 / 浮窗面板的角时跟随容器轮廓（例如停靠态只圆左侧两角）；
 * 独立插件窗口本身是方角容器、不再套 VBox 界面圆角，默认直角（仅保留插件自己声明的圆角）；
 * 全屏时全部直角（全屏视频铺满窗口，直角）。
 */
function embeddedHoleRadii(
  full: { x: number; y: number; width: number; height: number },
  reportedRadius: number,
): CornerRadii {
  if (pluginFullscreen.value) return { tl: 0, tr: 0, br: 0, bl: 0 }
  const popupWindow = route.name === 'plugin-window'
  const fallback = popupWindow
    ? reportedRadius
    : reportedRadius > 0
      ? reportedRadius
      : defaultEmbeddedRadius()
  const radii: CornerRadii = { tl: fallback, tr: fallback, br: fallback, bl: fallback }
  const page = pluginPageEl.value
  const hostEl = props.floating
    ? page?.closest<HTMLElement>('.plugin-host-panel')
    : popupWindow
      ? page?.closest<HTMLElement>('.pw-body')
      : page?.closest<HTMLElement>('.app-content')
  if (!hostEl) return radii
  const hostRect = hostEl.getBoundingClientRect()
  const hostRadii = readCornerRadii(hostEl)
  const eps = 1.5
  const right = full.x + full.width
  const bottom = full.y + full.height
  if (Math.abs(full.x - hostRect.left) <= eps && Math.abs(full.y - hostRect.top) <= eps) {
    radii.tl = Math.max(hostRadii.tl, reportedRadius)
  }
  if (Math.abs(right - hostRect.right) <= eps && Math.abs(full.y - hostRect.top) <= eps) {
    radii.tr = Math.max(hostRadii.tr, reportedRadius)
  }
  if (Math.abs(right - hostRect.right) <= eps && Math.abs(bottom - hostRect.bottom) <= eps) {
    radii.br = Math.max(hostRadii.br, reportedRadius)
  }
  if (Math.abs(full.x - hostRect.left) <= eps && Math.abs(bottom - hostRect.bottom) <= eps) {
    radii.bl = Math.max(hostRadii.bl, reportedRadius)
  }
  return radii
}

function resetEmbeddedStage(): void {
  embeddedVisibleRatio = 0
  const stage = embedStageEl.value
  if (stage) {
    stage.style.left = '0px'
    stage.style.top = '0px'
    stage.style.width = '0px'
    stage.style.height = '0px'
    stage.style.clipPath = ''
    stage.style.setProperty('-webkit-clip-path', '')
  }
  if (stage) embeddedPlayer.syncRect(stage, { full: null, clip: null })
  evaluateSurfaceAutoPause()
}

/** 把插件 iframe 里上报的「完整元素矩形 + 可见裁剪矩形」换算成宿主坐标并同步。 */
function applyEmbeddedRect(rect: Record<string, unknown> | null): void {
  const stage = embedStageEl.value
  const frame = iframeEl.value
  if (!stage || !frame || !rect) {
    resetEmbeddedStage()
    return
  }
  const fr = frame.getBoundingClientRect()
  const x = Number(rect.x)
  const y = Number(rect.y)
  const width = Number(rect.width)
  const height = Number(rect.height)
  if (![x, y, width, height].every(Number.isFinite) || width < 1 || height < 1) {
    resetEmbeddedStage()
    return
  }
  // 全屏时视频直接铺满整个 iframe/窗口，不再依赖插件页内部上报的旧尺寸
  const full = pluginFullscreen.value
    ? { x: fr.left, y: fr.top, width: fr.width, height: fr.height }
    : { x: fr.left + x, y: fr.top + y, width, height }
  // 可见裁剪矩形：来自 SDK 对 overflow 祖先 + iframe 视口的求交，并再与 iframe 求交。
  const rawClip = asRecord(rect.clip)
  let clip = full
  if (!pluginFullscreen.value && rawClip) {
    const cx = Number(rawClip.x)
    const cy = Number(rawClip.y)
    const cw = Number(rawClip.width)
    const ch = Number(rawClip.height)
    if ([cx, cy, cw, ch].every(Number.isFinite)) {
      clip = { x: fr.left + cx, y: fr.top + cy, width: Math.max(0, cw), height: Math.max(0, ch) }
    }
  }
  clip = intersectCssRect(clip, { x: fr.left, y: fr.top, width: fr.width, height: fr.height })
  clip = intersectCssRect(clip, {
    x: 0,
    y: 0,
    width: window.innerWidth,
    height: window.innerHeight,
  })
  const visibleClip = clip.width >= 1 && clip.height >= 1 ? clip : null
  embeddedVisibleRatio =
    visibleClip && full.width * full.height > 0
      ? (visibleClip.width * visibleClip.height) / (full.width * full.height)
      : 0
  const rawRadius = Number(rect.radius)
  const reportedRadius = Number.isFinite(rawRadius) && rawRadius > 0 ? rawRadius : 0

  stage.style.left = `${full.x}px`
  stage.style.top = `${full.y}px`
  stage.style.width = `${full.width}px`
  stage.style.height = `${full.height}px`
  if (visibleClip) {
    const top = Math.max(0, visibleClip.y - full.y)
    const left = Math.max(0, visibleClip.x - full.x)
    const right = Math.max(0, full.x + full.width - (visibleClip.x + visibleClip.width))
    const bottom = Math.max(0, full.y + full.height - (visibleClip.y + visibleClip.height))
    const clipPath = `inset(${top}px ${right}px ${bottom}px ${left}px)`
    stage.style.clipPath = clipPath
    stage.style.setProperty('-webkit-clip-path', clipPath)
  } else {
    stage.style.clipPath = 'inset(100%)'
    stage.style.setProperty('-webkit-clip-path', 'inset(100%)')
  }
  embeddedPlayer.syncRect(stage, {
    full,
    clip: visibleClip,
    radii: embeddedHoleRadii(full, reportedRadius),
  })
  evaluateSurfaceAutoPause()
}

function evaluateSurfaceAutoPause(): void {
  const surface = pluginSurface
  if (!surface || !surface.autoPause) return
  const handle = activeHandle
  if (
    !embeddedActive ||
    embeddedSuspended ||
    !handle ||
    handle.mode !== 'surface' ||
    handle.id !== surface.id
  ) {
    return
  }
  const frame = iframeEl.value
  const frameRect = frame?.getBoundingClientRect()
  const visibleInHost =
    props.active &&
    document.visibilityState !== 'hidden' &&
    !!frameRect &&
    frameRect.width >= 1 &&
    frameRect.height >= 1
  if (visibleInHost && embeddedVisibleRatio >= 0.5) {
    surface.autoPaused = false
    return
  }
  if (surface.autoPaused) return
  const snap = playback.snapshot
  if (snap.paused || !['playing', 'buffering'].includes(snap.status)) return
  surface.autoPaused = true
  void embeddedPlayer.pause().catch(() => {})
}

function refreshEmbeddedRect() {
  if (!embeddedActive || !props.active || embeddedSuspended) return
  applyEmbeddedRect(lastEmbeddedRect)
}

/**
 * mpv 以主窗口表面渲染后，亚克力半透明外壳会透出视频表面的黑色。
 * 普通 PlayerPane 在 open() 里会调用 markSurfaceOwned；内嵌播放直接走 usePlayer，
 * 这里同样补上，让外壳改用不透明主题色，避免整页出现黑色蒙层。
 */
function markSurfaceOwned(): void {
  // mpv 接管主窗口表面后必须用不透明外壳，否则亚克力会透出 mpv 的黑底形成蒙层。
  if (/Windows/i.test(navigator.userAgent)) {
    document.documentElement.classList.add('player-shell-solid')
    return
  }
  document.documentElement.classList.add('player-shell-solid')
}

async function startPluginPlay(params: Record<string, unknown>): Promise<unknown> {
  const current = requirePermission('player')
  const source = normalizePluginSource(asRecord(params.source))
  const options = asRecord(params.options) ?? {}
  const embedded = options.embedded === true
  // 连续内嵌播放（例如自动切下一集）：不关闭表面、不隐藏视频洞，
  // 直接让同一个 mpv 实例 loadfile 替换媒体，避免黑屏与等待提示。
  const previousHandle = activeHandle
  const canReuseEmbedded =
    embedded && !pluginSurface && embeddedActive && previousHandle?.mode === 'embedded'
  if (pluginSurface) await releasePluginSurface(true)
  if (activeHandle && !canReuseEmbedded) await stopPluginPlayback(true)
  const handle: PlayerHandle = {
    id: `ph-${++handleSeq}`,
    state: 'opening',
    ready: Promise.resolve(),
    lastProgressAt: 0,
    mode: embedded ? 'embedded' : 'overlay',
  }
  activeHandle = handle
  if (canReuseEmbedded && previousHandle) {
    previousHandle.state = 'idle'
    sendPlayerEvent(previousHandle.id, 'state', 'idle')
  }
  playerTitle.value = source.title || current.name
  const startSec = source.startSec ?? 0
  const applyVolume = async (): Promise<void> => {
    if (options.muted === true) {
      await api.playerSetMute(true).catch(() => {})
    }
    if (typeof options.volume === 'number' && Number.isFinite(options.volume)) {
      const volume = Math.min(100, Math.max(0, options.volume))
      await api.playerSetVolume(volume).catch(() => {})
    }
  }
  const requestedRate = Number(options.rate)
  const initialRate = Number.isFinite(requestedRate)
    ? Math.min(4, Math.max(0.25, requestedRate))
    : 1
  const applyRate = async (): Promise<void> => {
    await embeddedPlayer.setRate(initialRate).catch(() => {})
  }
  lastEmbeddedRate = initialRate
  if (embedded) {
    await detachForeignPlayback()
    embeddedSuspended = false
    embeddedSuspendResume = false
    embeddedSessionSource = { ...source }
    lastEmbeddedPosition = startSec
    lastEmbeddedWasPlaying = true
    lastEmbeddedMuted = options.muted === true
    lastEmbeddedVolume =
      typeof options.volume === 'number' && Number.isFinite(options.volume)
        ? Math.min(100, Math.max(0, options.volume))
        : playback.snapshot.volume || 100
    await nextTick()
    markSurfaceOwned()
    embeddedActive = true
    pluginEmbeddedActive.value = true
    lastEmbeddedRect = asRecord(options.rect)
    applyEmbeddedRect(lastEmbeddedRect)
    try {
      await setEmbedVisible(true)
    } catch {
      // 原生窗口尚未就绪时由状态流程兜底
    }
    claimPluginPlaybackOwner(playbackOwnerId)
    handle.ready = embeddedPlayer.open(
      source.url,
      buildPlayHeaders(source),
      startSec,
      null,
      false,
      source.decryptKey,
    ).then(
      () => {
        void applyVolume()
        void applyRate()
      },
      (error) => {
        if (activeHandle?.id !== handle.id) return
        if (handle.state !== 'error') {
          handle.state = 'error'
          sendPlayerEvent(handle.id, 'state', 'error')
          sendPlayerEvent(handle.id, 'error', serializeError(error))
        }
      },
    )
    return { handleId: handle.id, state: 'opening', embedded: true }
  }
  overlayVisible.value = true
  await nextTick()
  const pane = playerPane.value
  if (!pane) {
    activeHandle = null
    overlayVisible.value = false
    throw rpcError('E_INTERNAL', '播放器组件未就绪')
  }
  handle.ready = pane.open(
    source.url,
    buildPlayHeaders(source),
    startSec,
    { decryptKey: source.decryptKey },
  ).then(
    () => {
      void applyVolume()
      void applyRate()
    },
    (error) => {
      if (activeHandle?.id !== handle.id) return
      if (handle.state !== 'error') {
        handle.state = 'error'
        sendPlayerEvent(handle.id, 'state', 'error')
        sendPlayerEvent(handle.id, 'error', serializeError(error))
      }
      activeHandle = null
      overlayVisible.value = false
      const currentPane = playerPane.value
      if (currentPane) void currentPane.close().catch(() => {})
    },
  )
  return { handleId: handle.id, state: 'opening' }
}

async function applySurfaceAudio(surface: PluginSurfaceState): Promise<void> {
  if (surface.muted) {
    await api.playerSetMute(true).catch(() => {})
  } else {
    await api.playerSetMute(false).catch(() => {})
  }
  const volume = Math.min(100, Math.max(0, surface.volume))
  await api.playerSetVolume(volume).catch(() => {})
}

function handleSurfaceOpenError(handle: PlayerHandle, error: unknown): void {
  if (activeHandle?.id !== handle.id) return
  if (handle.state !== 'error') {
    handle.state = 'error'
    sendPlayerEvent(handle.id, 'state', 'error')
    sendPlayerEvent(handle.id, 'error', serializeError(error))
  }
}

async function startSurfacePlayback(
  surface: PluginSurfaceState,
  source: PluginPlaySource,
  initialRect?: Record<string, unknown> | null,
  rate?: number,
): Promise<PlayerHandle> {
  const targetRate =
    typeof rate === 'number' && Number.isFinite(rate)
      ? Math.min(4, Math.max(0.25, rate))
      : 1
  const handle: PlayerHandle = {
    id: surface.id,
    state: 'opening',
    ready: Promise.resolve(),
    lastProgressAt: 0,
    mode: 'surface',
  }
  activeHandle = handle
  surface.handle = handle
  surface.source = source
  surface.autoPaused = false
  if (initialRect) surface.rect = initialRect
  playerTitle.value = source.title || session.value?.name || ''
  await detachForeignPlayback()
  claimPluginPlaybackOwner(playbackOwnerId)
  embeddedSuspended = false
  embeddedSuspendResume = false
  lastEmbeddedPosition = source.startSec ?? 0
  lastEmbeddedWasPlaying = true
  lastEmbeddedMuted = surface.muted
  lastEmbeddedVolume = surface.volume
  lastEmbeddedRate = targetRate
  await nextTick()
  markSurfaceOwned()
  embeddedActive = true
  pluginEmbeddedActive.value = true
  lastEmbeddedRect = surface.rect
  applyEmbeddedRect(lastEmbeddedRect)
  try {
    await setEmbedVisible(true)
  } catch {
    // 原生窗口尚未就绪时由状态流程兜底
  }
  try {
    await api.playerSetFit(surface.fit)
  } catch {
    // 旧后端不支持 fit 时保持 contain
  }
  handle.ready = embeddedPlayer.open(
    source.url,
    buildPlayHeaders(source),
    source.startSec ?? 0,
    null,
    false,
    source.decryptKey,
  ).then(
    () => {
      if (activeHandle?.id !== handle.id) return
      void applySurfaceAudio(surface)
      void embeddedPlayer.setRate(targetRate).catch(() => {})
      evaluateSurfaceAutoPause()
    },
    (error) => handleSurfaceOpenError(handle, error),
  )
  evaluateSurfaceAutoPause()
  return handle
}

async function startPluginSurface(params: Record<string, unknown>): Promise<unknown> {
  requirePermission('player')
  if (pluginSurface) throw rpcError('E_BUSY', '当前插件已有活动表面')
  const source = normalizePluginSource(asRecord(params.source))
  const options = asRecord(params.options) ?? {}
  const fit = normalizePluginFit(options.fit)
  const autoPause = options.autoPause !== false
  const muted = options.muted === true
  const volumeRaw = Number(options.volume)
  const volume =
    options.volume !== undefined && Number.isFinite(volumeRaw)
      ? Math.min(100, Math.max(0, volumeRaw))
      : 100
  const rect = asRecord(params.rect)
  if (!rect) throw rpcError('E_INVALID_ARGUMENT', 'player.mount 缺少表面元素矩形')
  if (activeHandle) await stopPluginPlayback(true)
  const surface: PluginSurfaceState = {
    id: `sf-${++surfaceSeq}`,
    fit,
    autoPause,
    muted,
    volume,
    source,
    handle: null,
    autoPaused: false,
    rect,
  }
  pluginSurface = surface
  try {
    const requestedRate = Number(options.rate)
    const initialRate = Number.isFinite(requestedRate)
      ? Math.min(4, Math.max(0.25, requestedRate))
      : 1
    await startSurfacePlayback(surface, source, rect, initialRate)
  } catch (error) {
    pluginSurface = null
    throw error
  }
  return { surfaceId: surface.id, handleId: surface.id, state: 'opening' }
}

async function handleSurfaceSetSource(
  surface: PluginSurfaceState,
  source: PluginPlaySource,
): Promise<void> {
  surface.source = source
  const handle = surface.handle
  if (!handle || !activeHandle || activeHandle.id !== surface.id || activeHandle.mode !== 'surface') {
    await startSurfacePlayback(surface, source)
    return
  }
  playerTitle.value = source.title || session.value?.name || ''
  if (!isPluginPlaybackOwner(playbackOwnerId)) {
    await detachForeignPlayback()
    claimPluginPlaybackOwner(playbackOwnerId)
  }
  embeddedSuspended = false
  embeddedSuspendResume = false
  lastEmbeddedPosition = source.startSec ?? 0
  lastEmbeddedWasPlaying = true
  lastEmbeddedMuted = surface.muted
  lastEmbeddedVolume = surface.volume
  surface.autoPaused = false
  handle.state = 'opening'
  handle.lastProgressAt = 0
  sendPlayerEvent(handle.id, 'state', 'opening')
  handle.ready = embeddedPlayer.open(
    source.url,
    buildPlayHeaders(source),
    source.startSec ?? 0,
    null,
    false,
    source.decryptKey,
  ).then(
    () => {
      if (activeHandle?.id !== handle.id) return
      evaluateSurfaceAutoPause()
    },
    (error) => handleSurfaceOpenError(handle, error),
  )
  evaluateSurfaceAutoPause()
}

interface PluginFilterPack {
  id: string
  name: string
  kind: 'shader' | 'lavfi' | 'bundle'
  version: string
  description: string
  author: string
  enabled: boolean
}

function isFilterPlugin(plugin: PluginInfo): boolean {
  return (
    plugin.status !== 'error' &&
    (plugin.shaders.length > 0 || plugin.videoFilters.length > 0 || plugin.audioFilters.length > 0)
  )
}

function filterPackKind(plugin: PluginInfo): PluginFilterPack['kind'] {
  const hasShader = plugin.shaders.length > 0
  const hasFilter = plugin.videoFilters.length > 0 || plugin.audioFilters.length > 0
  if (hasShader && hasFilter) return 'bundle'
  if (hasShader) return 'shader'
  if (hasFilter) return 'lavfi'
  return plugin.type === 'shader' ? 'shader' : plugin.type === 'filter' ? 'lavfi' : 'bundle'
}

async function handleFiltersCall(method: string, params: Record<string, unknown>): Promise<unknown> {
  requirePermission('filters')
  if (method === 'list') {
    const overview = await api.pluginOverview()
    if (overview.disabled) return []
    return overview.plugins
      .filter(isFilterPlugin)
      .slice()
      .sort((a, b) => a.order - b.order)
      .map<PluginFilterPack>((plugin) => ({
        id: plugin.id,
        name: plugin.name || plugin.id,
        kind: filterPackKind(plugin),
        version: plugin.version || '',
        description: plugin.description || '',
        author: plugin.author || '',
        // `enabled` is the global VBox toggle; plugins may still attach a
        // globally disabled pack to their own session.
        enabled: plugin.enabled,
      }))
  }
  if (method === 'clear') {
    await api.pluginClearSessionFilters()
    return undefined
  }
  if (method === 'apply') {
    const raw = params.packIds
    if (!Array.isArray(raw)) {
      throw rpcError('E_INVALID_ARGUMENT', 'filters.apply 需要 packIds 数组')
    }
    const ids: string[] = []
    for (const item of raw) {
      if (typeof item !== 'string' || !item.trim()) {
        throw rpcError('E_INVALID_ARGUMENT', 'packIds 必须是非空字符串数组')
      }
      if (!ids.includes(item)) ids.push(item)
    }
    if (!ids.length) {
      await api.pluginClearSessionFilters()
      return undefined
    }
    const overview = await api.pluginOverview()
    if (overview.disabled) throw rpcError('E_NOT_FOUND', '当前 VBox 已禁用滤镜插件')
    const installed = new Map(overview.plugins.map((plugin) => [plugin.id, plugin]))
    for (const id of ids) {
      const plugin = installed.get(id)
      if (!plugin || !isFilterPlugin(plugin)) {
        throw rpcError('E_NOT_FOUND', `滤镜包不存在或未安装: ${id}`)
      }
    }
    try {
      await api.pluginSetSessionFilters(ids)
    } catch (error) {
      const text = api.formatError(error)
      if (/不存在|未安装|不可用|不包含滤镜/.test(text)) {
        throw rpcError('E_NOT_FOUND', text)
      }
      throw error
    }
    return undefined
  }
  throw rpcError('E_NOT_SUPPORTED', `filters.${method} 尚未支持`)
}

const PLUGIN_CONTROL_BUTTONS = [
  'prev',
  'play',
  'next',
  'replay',
  'loop',
  'episodes',
  'intro',
  'outro',
  'danmaku',
  'mini-progress',
  'enhance',
  'download',
  'quality',
  'rate',
  'volume',
  'fullscreen',
] as const
const PLUGIN_CONTROL_BUTTON_SET = new Set<string>(PLUGIN_CONTROL_BUTTONS)

function normalizePlayerControlsPatch(raw: Record<string, unknown>): PluginPlayerControlsConfig {
  const out: PluginPlayerControlsConfig = {}
  const has = (key: string) => Object.prototype.hasOwnProperty.call(raw, key)
  if (has('buttons')) {
    if (!Array.isArray(raw.buttons)) {
      throw rpcError('E_INVALID_ARGUMENT', 'player.controls 的 buttons 必须是字符串数组')
    }
    const next: string[] = []
    for (const item of raw.buttons) {
      if (typeof item !== 'string' || !PLUGIN_CONTROL_BUTTON_SET.has(item)) {
        throw rpcError('E_INVALID_ARGUMENT', `不支持的播放器控制按钮: ${String(item)}`)
      }
      if (!next.includes(item)) next.push(item)
    }
    out.buttons = next
  }
  if (has('episodes')) {
    if (!Array.isArray(raw.episodes) || raw.episodes.length > 2000) {
      throw rpcError('E_INVALID_ARGUMENT', 'player.controls 的 episodes 必须是不超过 2000 项的数组')
    }
    out.episodes = raw.episodes.map((item) => {
      const row = asRecord(item)
      if (!row) throw rpcError('E_INVALID_ARGUMENT', 'episodes 项必须是对象')
      return { title: typeof row.title === 'string' ? row.title.slice(0, 200) : '' }
    })
  }
  if (has('episodesExternal')) {
    if (typeof raw.episodesExternal !== 'boolean') {
      throw rpcError('E_INVALID_ARGUMENT', 'episodesExternal 必须是布尔值')
    }
    out.episodesExternal = raw.episodesExternal
  }
  if (has('activeEpisode')) {
    const value = Number(raw.activeEpisode)
    if (!Number.isFinite(value)) {
      throw rpcError('E_INVALID_ARGUMENT', 'activeEpisode 必须是数字')
    }
    out.activeEpisode = Math.trunc(value)
  }
  if (has('prevDisabled')) {
    if (typeof raw.prevDisabled !== 'boolean') {
      throw rpcError('E_INVALID_ARGUMENT', 'prevDisabled 必须是布尔值')
    }
    out.prevDisabled = raw.prevDisabled
  }
  if (has('nextDisabled')) {
    if (typeof raw.nextDisabled !== 'boolean') {
      throw rpcError('E_INVALID_ARGUMENT', 'nextDisabled 必须是布尔值')
    }
    out.nextDisabled = raw.nextDisabled
  }
  if (has('danmakuInput')) {
    if (typeof raw.danmakuInput !== 'boolean') {
      throw rpcError('E_INVALID_ARGUMENT', 'danmakuInput 必须是布尔值')
    }
    out.danmakuInput = raw.danmakuInput
  }
  if (has('danmakuInputPlaceholder')) {
    if (typeof raw.danmakuInputPlaceholder !== 'string') {
      throw rpcError('E_INVALID_ARGUMENT', 'danmakuInputPlaceholder 必须是字符串')
    }
    out.danmakuInputPlaceholder = raw.danmakuInputPlaceholder.trim().slice(0, 60)
  }
  if (has('qualities')) {
    if (!Array.isArray(raw.qualities) || raw.qualities.length > 32) {
      throw rpcError('E_INVALID_ARGUMENT', 'player.controls 的 qualities 必须是不超过 32 项的数组')
    }
    out.qualities = raw.qualities.map((item) => {
      const row = asRecord(item)
      if (!row) throw rpcError('E_INVALID_ARGUMENT', 'qualities 项必须是对象')
      const id = typeof row.id === 'string' ? row.id.trim() : ''
      const label = typeof row.label === 'string' ? row.label.trim() : ''
      if (!id || !label) throw rpcError('E_INVALID_ARGUMENT', 'qualities 项需要非空 id 与 label')
      const quality: PluginPlayerControlQuality = {
        // 插件常用完整媒体 URL 作为 id（带签名的地址可能远超 200 字符），截断会导致回传后无法匹配清晰度
        id: id.slice(0, 8192),
        label: label.slice(0, 80),
      }
      if (typeof row.detail === 'string' && row.detail.trim()) {
        quality.detail = row.detail.trim().slice(0, 120)
      }
      if (typeof row.badge === 'string' && row.badge.trim()) {
        quality.badge = row.badge.trim().slice(0, 24)
      }
      return quality
    })
  }
  if (has('activeQuality')) {
    if (typeof raw.activeQuality !== 'string') {
      throw rpcError('E_INVALID_ARGUMENT', 'activeQuality 必须是字符串')
    }
    out.activeQuality = raw.activeQuality.slice(0, 8192)
  }
  if (has('loop')) {
    if (typeof raw.loop !== 'boolean') throw rpcError('E_INVALID_ARGUMENT', 'loop 必须是布尔值')
    out.loop = raw.loop
  }
  if (has('danmaku')) {
    if (typeof raw.danmaku !== 'boolean') {
      throw rpcError('E_INVALID_ARGUMENT', 'danmaku 必须是布尔值')
    }
    out.danmaku = raw.danmaku
  }
  if (has('danmakuSettings')) {
    if (typeof raw.danmakuSettings !== 'boolean') {
      throw rpcError('E_INVALID_ARGUMENT', 'danmakuSettings 必须是布尔值')
    }
    out.danmakuSettings = raw.danmakuSettings
  }
  if (has('danmakuOpacity')) {
    out.danmakuOpacity = danmakuNumber(raw.danmakuOpacity, 0.1, 1, 'danmakuOpacity')
  }
  if (has('danmakuSpeed')) {
    out.danmakuSpeed = danmakuNumber(raw.danmakuSpeed, 30, 1000, 'danmakuSpeed')
  }
  if (has('danmakuFontSize')) {
    out.danmakuFontSize = danmakuNumber(raw.danmakuFontSize, 8, 64, 'danmakuFontSize')
  }
  if (has('danmakuArea')) {
    out.danmakuArea = normalizeDanmakuArea(raw.danmakuArea, 'quarter')
  }
  if (has('danmakuFontFamily')) {
    if (!isDanmakuFontFamily(raw.danmakuFontFamily)) {
      throw rpcError('E_INVALID_ARGUMENT', 'danmakuFontFamily 只能是 default / sans / serif / kai / round')
    }
    out.danmakuFontFamily = raw.danmakuFontFamily
  }
  if (has('danmakuFontWeight')) {
    out.danmakuFontWeight = danmakuNumber(raw.danmakuFontWeight, 100, 900, 'danmakuFontWeight')
  }
  if (has('danmakuColor')) {
    if (!isDanmakuColor(raw.danmakuColor)) {
      throw rpcError('E_INVALID_ARGUMENT', 'danmakuColor 必须是有效的颜色值')
    }
    out.danmakuColor = normalizeCssColor(raw.danmakuColor)
  }
  if (has('miniProgress')) {
    if (typeof raw.miniProgress !== 'boolean') {
      throw rpcError('E_INVALID_ARGUMENT', 'miniProgress 必须是布尔值')
    }
    out.miniProgress = raw.miniProgress
  }
  if (has('downloadState')) {
    if (
      raw.downloadState !== 'idle' &&
      raw.downloadState !== 'downloading' &&
      raw.downloadState !== 'paused'
    ) {
      throw rpcError('E_INVALID_ARGUMENT', 'downloadState 只能是 idle / downloading / paused')
    }
    out.downloadState = raw.downloadState
  }
  for (const key of ['introSec', 'outroSec'] as const) {
    if (!has(key)) continue
    const value = raw[key]
    if (value === null) {
      out[key] = null
    } else if (typeof value === 'number' && Number.isFinite(value) && value >= 0) {
      out[key] = value
    } else {
      throw rpcError('E_INVALID_ARGUMENT', `${key} 必须是非负数字或 null`)
    }
  }
  if (has('chapters')) {
    if (!Array.isArray(raw.chapters) || raw.chapters.length > 200) {
      throw rpcError('E_INVALID_ARGUMENT', 'player.controls 的 chapters 必须是不超过 200 项的数组')
    }
    const chapters: PlayerChapter[] = raw.chapters.map((item) => {
      const row = asRecord(item)
      if (!row) throw rpcError('E_INVALID_ARGUMENT', 'chapters 的每一项必须是对象')
      const startSec = Number(row.startSec)
      if (!Number.isFinite(startSec) || startSec < 0) {
        throw rpcError('E_INVALID_ARGUMENT', 'chapters 的 startSec 必须是非负数字')
      }
      const chapter: PlayerChapter = { startSec }
      if (row.endSec !== undefined && row.endSec !== null) {
        const endSec = Number(row.endSec)
        if (!Number.isFinite(endSec) || endSec <= startSec) {
          throw rpcError(
            'E_INVALID_ARGUMENT',
            'chapters 的 endSec 必须是大于 startSec 的数字或 null',
          )
        }
        chapter.endSec = endSec
      }
      if (typeof row.title === 'string' && row.title.trim()) {
        chapter.title = row.title.trim().slice(0, 120)
      }
      if (typeof row.image === 'string' && row.image.trim()) {
        const image = row.image.trim()
        if (!/^https?:\/\//i.test(image) || image.length > 2048) {
          throw rpcError('E_INVALID_ARGUMENT', 'chapters 的 image 必须是有效的 http(s) 图片地址')
        }
        chapter.image = image
      }
      return chapter
    })
    out.chapters = chapters.sort((a, b) => a.startSec - b.startSec)
  }
  if (has('highlightPoints')) {
    if (!Array.isArray(raw.highlightPoints) || raw.highlightPoints.length > 600) {
      throw rpcError(
        'E_INVALID_ARGUMENT',
        'player.controls 的 highlightPoints 必须是不超过 600 项的数组',
      )
    }
    const points: PlayerHighlightPoint[] = raw.highlightPoints.map((item) => {
      const row = asRecord(item)
      if (!row) throw rpcError('E_INVALID_ARGUMENT', 'highlightPoints 的每一项必须是对象')
      const timeSec = Number(row.timeSec)
      if (!Number.isFinite(timeSec) || timeSec < 0) {
        throw rpcError('E_INVALID_ARGUMENT', 'highlightPoints 的 timeSec 必须是非负数字')
      }
      const value = Number(row.value)
      if (!Number.isFinite(value)) {
        throw rpcError('E_INVALID_ARGUMENT', 'highlightPoints 的 value 必须是数字')
      }
      return { timeSec, value: Math.min(1, Math.max(0, value)) }
    })
    out.highlightPoints = points.sort((a, b) => a.timeSec - b.timeSec)
  }
  if (has('preview')) {
    if (raw.preview === null) {
      out.preview = null
    } else {
      const node = asRecord(raw.preview)
      if (!node) throw rpcError('E_INVALID_ARGUMENT', 'preview 必须是对象或 null')
      const intervalSec = Number(node.intervalSec)
      if (!Number.isFinite(intervalSec) || intervalSec <= 0 || intervalSec > 3600) {
        throw rpcError('E_INVALID_ARGUMENT', 'preview 的 intervalSec 必须是 (0, 3600] 的数字')
      }
      if (!Array.isArray(node.sheets) || node.sheets.length > 64) {
        throw rpcError('E_INVALID_ARGUMENT', 'preview 的 sheets 必须是不超过 64 项的数组')
      }
      let totalFrames = 0
      const sheets: PlayerPreviewSheet[] = node.sheets.map((item) => {
        const row = asRecord(item)
        if (!row) throw rpcError('E_INVALID_ARGUMENT', 'preview 的每一项必须是对象')
        const url = typeof row.url === 'string' ? row.url.trim() : ''
        if (!/^https?:\/\//i.test(url) || url.length > 2048) {
          throw rpcError('E_INVALID_ARGUMENT', 'preview 的 url 必须是有效的 http(s) 地址')
        }
        const cols = Math.floor(Number(row.cols))
        const rows = Math.floor(Number(row.rows))
        const cellWidth = Number(row.cellWidth)
        const cellHeight = Number(row.cellHeight)
        if (!Number.isFinite(cols) || cols < 1 || cols > 32) {
          throw rpcError('E_INVALID_ARGUMENT', 'preview 的 cols 必须在 1-32 之间')
        }
        if (!Number.isFinite(rows) || rows < 1 || rows > 32) {
          throw rpcError('E_INVALID_ARGUMENT', 'preview 的 rows 必须在 1-32 之间')
        }
        if (!Number.isFinite(cellWidth) || cellWidth <= 0 || cellWidth > 4096) {
          throw rpcError('E_INVALID_ARGUMENT', 'preview 的 cellWidth 必须在 (0, 4096] 之间')
        }
        if (!Number.isFinite(cellHeight) || cellHeight <= 0 || cellHeight > 4096) {
          throw rpcError('E_INVALID_ARGUMENT', 'preview 的 cellHeight 必须在 (0, 4096] 之间')
        }
        if (totalFrames >= 5000) {
          throw rpcError('E_INVALID_ARGUMENT', 'preview 的总帧数不能超过 5000')
        }
        const maxFrames = cols * rows
        let frameCount = maxFrames
        if (row.frameCount !== undefined && row.frameCount !== null) {
          const parsed = Math.floor(Number(row.frameCount))
          if (!Number.isFinite(parsed) || parsed < 1 || parsed > maxFrames) {
            throw rpcError('E_INVALID_ARGUMENT', 'preview 的 frameCount 必须在 1 到 cols × rows 之间')
          }
          frameCount = parsed
        }
        totalFrames += frameCount
        if (totalFrames > 5000) {
          throw rpcError('E_INVALID_ARGUMENT', 'preview 的总帧数不能超过 5000')
        }
        const sheet: PlayerPreviewSheet = { url, cols, rows, cellWidth, cellHeight, frameCount }
        if (row.startSec !== undefined && row.startSec !== null) {
          const startSec = Number(row.startSec)
          if (!Number.isFinite(startSec) || startSec < 0) {
            throw rpcError('E_INVALID_ARGUMENT', 'preview 的 startSec 必须是非负数')
          }
          sheet.startSec = startSec
        }
        return sheet
      })
      out.preview = { intervalSec, sheets }
    }
  }
  if (has('hidden')) {
    if (typeof raw.hidden !== 'boolean') {
      throw rpcError('E_INVALID_ARGUMENT', 'hidden 必须是布尔值')
    }
    out.hidden = raw.hidden
  }
  if (has('loading')) {
    if (typeof raw.loading !== 'boolean') {
      throw rpcError('E_INVALID_ARGUMENT', 'loading 必须是布尔值')
    }
    out.loading = raw.loading
  }
  if (has('hovering')) {
    if (typeof raw.hovering !== 'boolean') {
      throw rpcError('E_INVALID_ARGUMENT', 'hovering 必须是布尔值')
    }
    out.hovering = raw.hovering
  }
  return out
}

function createPlayerControlsConfig(
  raw: Record<string, unknown>,
  sessionInfo: ExtSessionInfo,
): PluginPlayerControlsConfig {
  const explicitButtons = Object.prototype.hasOwnProperty.call(raw, 'buttons')
  const patch = normalizePlayerControlsPatch(raw)
  const defaults: PluginPlayerControlsConfig = {
    buttons: explicitButtons
      ? patch.buttons
      : PLUGIN_CONTROL_BUTTONS.filter(
          (key) =>
            (key !== 'enhance' || sessionInfo.permissions.includes('filters')) &&
            (key !== 'download' || sessionInfo.permissions.includes('download')),
        ),
    episodes: [],
    episodesExternal: false,
    activeEpisode: -1,
    danmakuInput: false,
    danmakuInputPlaceholder: '',
    qualities: [],
    activeQuality: '',
    loop: false,
    danmaku: false,
    danmakuSettings: false,
    danmakuOpacity: 0.9,
    danmakuSpeed: 150,
    danmakuFontSize: 16,
    danmakuArea: 'quarter',
    danmakuFontFamily: DEFAULT_DANMAKU_FONT_FAMILY,
    danmakuFontWeight: DEFAULT_DANMAKU_FONT_WEIGHT,
    danmakuColor: DEFAULT_DANMAKU_COLOR,
    miniProgress: false,
    introSec: null,
    outroSec: null,
    chapters: [],
    highlightPoints: [],
    preview: null,
    hidden: false,
    downloadState: 'idle',
    loading: false,
    hovering: false,
  }
  const next = { ...defaults, ...patch }
  if (explicitButtons && next.buttons?.includes('enhance')) requirePermission('filters')
  if (explicitButtons && next.buttons?.includes('download')) requirePermission('download')
  return next
}

function updatePlayerControlsConfig(
  current: PluginPlayerControlsConfig,
  raw: Record<string, unknown>,
): PluginPlayerControlsConfig {
  const next = { ...current, ...normalizePlayerControlsPatch(raw) }
  if (next.buttons?.includes('enhance')) requirePermission('filters')
  if (next.buttons?.includes('download')) requirePermission('download')
  return next
}

/* ---------------- 弹幕叠加层（danmaku 能力） ---------------- */

const DANMAKU_MAX_ITEMS = 10000

function normalizeDanmakuMode(value: unknown): DanmakuOverlayItem['mode'] {
  if (value === 'rtl' || value === 'ltr' || value === 'top' || value === 'bottom') return value
  if (typeof value === 'number' && Number.isFinite(value)) {
    if (value === 4) return 'bottom'
    if (value === 5) return 'top'
  }
  return 'rtl'
}

function normalizeDanmakuColor(value: unknown): string | undefined {
  if (typeof value === 'number' && Number.isFinite(value) && value >= 0) {
    return `#${(Math.floor(value) & 0xffffff).toString(16).padStart(6, '0')}`
  }
  if (typeof value !== 'string') return undefined
  const text = value.trim()
  if (!text || text.length > 32) return undefined
  if (/^#[0-9a-f]{3,8}$/i.test(text) || /^rgba?\([\d.,\s%]+\)$/i.test(text) || /^[a-z]{3,20}$/i.test(text)) {
    return text
  }
  return undefined
}

function normalizeDanmakuItems(value: unknown): DanmakuOverlayItem[] {
  if (!Array.isArray(value) || value.length > DANMAKU_MAX_ITEMS) {
    throw rpcError('E_INVALID_ARGUMENT', `danmaku items 必须是不超过 ${DANMAKU_MAX_ITEMS} 项的数组`)
  }
  const out: DanmakuOverlayItem[] = []
  for (const item of value) {
    const row = asRecord(item)
    if (!row) throw rpcError('E_INVALID_ARGUMENT', 'danmaku item 必须是对象')
    const text = asString(row.text).trim().slice(0, 200)
    if (!text) continue
    const timeMs = Number(row.timeMs)
    if (!Number.isFinite(timeMs) || timeMs < 0) {
      throw rpcError('E_INVALID_ARGUMENT', 'danmaku item 需要非负的 timeMs')
    }
    const next: DanmakuOverlayItem = {
      timeMs: Math.floor(timeMs),
      text,
      mode: normalizeDanmakuMode(row.mode),
    }
    if (typeof row.id === 'string' && row.id) next.id = row.id.slice(0, 120)
    const color = normalizeDanmakuColor(row.color)
    if (color) next.color = color
    if (typeof row.fontSize === 'number' && Number.isFinite(row.fontSize)) {
      next.fontSize = Math.min(64, Math.max(8, row.fontSize))
    }
    out.push(next)
  }
  return out
}

function danmakuNumber(value: unknown, min: number, max: number, label: string): number {
  const num = Number(value)
  if (!Number.isFinite(num)) throw rpcError('E_INVALID_ARGUMENT', `${label} 必须是数字`)
  return Math.min(max, Math.max(min, num))
}

function normalizeDanmakuArea(value: unknown, fallback: PluginDanmakuConfig['area']): PluginDanmakuConfig['area'] {
  if (value === undefined || value === null) return fallback
  if (value === 'quarter' || value === 'half' || value === 'threeQuarter' || value === 'full') {
    return value
  }
  if (value === 'most' || value === '25') return 'quarter'
  if (value === '75') return 'threeQuarter'
  if (value === '50') return 'half'
  if (value === '100') return 'full'
  throw rpcError('E_INVALID_ARGUMENT', 'danmaku area 只能是 quarter / half / threeQuarter / full')
}

function normalizeDanmakuPatch(
  current: PluginDanmakuConfig,
  raw: Record<string, unknown>,
): PluginDanmakuConfig {
  const has = (key: string) => Object.prototype.hasOwnProperty.call(raw, key)
  let next: PluginDanmakuConfig = { ...current, items: current.items }
  if (has('items')) {
    next.items = normalizeDanmakuItems(raw.items)
    next.epoch = current.epoch + 1
  }
  if (has('append')) {
    const added = normalizeDanmakuItems(raw.append)
    const merged = next.items.slice()
    const seen = new Set(merged.map((item) => (item.id ? `id:${item.id}` : `${item.timeMs}:${item.text}`)))
    for (const item of added) {
      const key = item.id ? `id:${item.id}` : `${item.timeMs}:${item.text}`
      if (seen.has(key)) continue
      seen.add(key)
      merged.push(item)
    }
    if (merged.length > DANMAKU_MAX_ITEMS) {
      throw rpcError('E_INVALID_ARGUMENT', `danmaku 总条目不能超过 ${DANMAKU_MAX_ITEMS}`)
    }
    next.items = merged
  }
  if (has('enabled')) {
    if (typeof raw.enabled !== 'boolean') throw rpcError('E_INVALID_ARGUMENT', 'enabled 必须是布尔值')
    next.enabled = raw.enabled
  }
  if (has('speed')) next.speed = danmakuNumber(raw.speed, 30, 1000, 'speed')
  if (has('fontSize')) next.fontSize = danmakuNumber(raw.fontSize, 8, 64, 'fontSize')
  if (has('opacity')) next.opacity = danmakuNumber(raw.opacity, 0, 1, 'opacity')
  if (has('area')) next.area = normalizeDanmakuArea(raw.area, current.area)
  if (has('fontFamily')) {
    if (!isDanmakuFontFamily(raw.fontFamily)) {
      throw rpcError('E_INVALID_ARGUMENT', 'danmaku fontFamily 只能是 default / sans / serif / kai / round')
    }
    next.fontFamily = raw.fontFamily
  }
  if (has('fontWeight')) {
    next.fontWeight = normalizeDanmakuFontWeight(danmakuNumber(raw.fontWeight, 100, 900, 'fontWeight'))
  }
  if (has('color')) {
    if (!isDanmakuColor(raw.color)) {
      throw rpcError('E_INVALID_ARGUMENT', 'danmaku color 必须是有效的颜色值')
    }
    next.color = normalizeCssColor(raw.color)
  }
  return next
}

async function handleDanmakuCall(method: string, params: Record<string, unknown>): Promise<unknown> {
  requirePermission('player')
  if (method === 'mount') {
    if (pluginDanmaku.value) throw rpcError('E_BUSY', '弹幕叠加层已挂载')
    const raw = asRecord(params.options) ?? {}
    const config: PluginDanmakuConfig = {
      items: normalizeDanmakuItems(raw.items ?? []),
      enabled: typeof raw.enabled === 'boolean' ? raw.enabled : true,
      speed: raw.speed === undefined ? 150 : danmakuNumber(raw.speed, 30, 1000, 'speed'),
      fontSize: raw.fontSize === undefined ? 16 : danmakuNumber(raw.fontSize, 8, 64, 'fontSize'),
      opacity: raw.opacity === undefined ? 1 : danmakuNumber(raw.opacity, 0, 1, 'opacity'),
      area: normalizeDanmakuArea(raw.area, 'quarter'),
      fontFamily:
        raw.fontFamily === undefined
          ? DEFAULT_DANMAKU_FONT_FAMILY
          : isDanmakuFontFamily(raw.fontFamily)
            ? raw.fontFamily
            : (() => {
                throw rpcError('E_INVALID_ARGUMENT', 'danmaku fontFamily 只能是 default / sans / serif / kai / round')
              })(),
      fontWeight:
        raw.fontWeight === undefined
          ? DEFAULT_DANMAKU_FONT_WEIGHT
          : normalizeDanmakuFontWeight(danmakuNumber(raw.fontWeight, 100, 900, 'fontWeight')),
      color:
        raw.color === undefined
          ? DEFAULT_DANMAKU_COLOR
          : isDanmakuColor(raw.color)
            ? normalizeCssColor(raw.color)
            : (() => {
                throw rpcError('E_INVALID_ARGUMENT', 'danmaku color 必须是有效的颜色值')
              })(),
      epoch: 1,
    }
    const id = `dm-${++danmakuSeq}`
    pluginDanmaku.value = { id, config }
    return { danmakuId: id }
  }
  if (method === 'update') {
    const current = pluginDanmaku.value
    const danmakuId = asString(params.danmakuId)
    if (!current || current.id !== danmakuId) {
      throw rpcError('E_NOT_FOUND', '弹幕叠加层句柄已失效')
    }
    const patch = asRecord(params.patch) ?? {}
    pluginDanmaku.value = {
      id: current.id,
      config: normalizeDanmakuPatch(current.config, patch),
    }
    return undefined
  }
  if (method === 'destroy') {
    const current = pluginDanmaku.value
    if (current && current.id === asString(params.danmakuId)) pluginDanmaku.value = null
    return undefined
  }
  throw rpcError('E_NOT_SUPPORTED', `danmaku.${method} 尚未支持`)
}

async function handlePlayerControlsCall(
  method: string,
  params: Record<string, unknown>,
): Promise<unknown> {
  requirePermission('player')
  if (method === 'mount') {
    if (pluginControls.value) throw rpcError('E_BUSY', '播放器控制条已挂载')
    const rawOptions = asRecord(params.options) ?? {}
    const config = createPlayerControlsConfig(rawOptions, requireSession())
    const id = `pc-${++controlsSeq}`
    pluginControls.value = { id, config }
    pluginControlsTick.value = 0
    pluginControlsPointerTick.value = 0
    return { controlsId: id }
  }
  if (method === 'update') {
    const current = pluginControls.value
    const controlsId = asString(params.controlsId)
    if (!current || current.id !== controlsId) {
      throw rpcError('E_NOT_FOUND', '播放器控制条句柄已失效')
    }
    const patch = asRecord(params.patch) ?? {}
    const config = updatePlayerControlsConfig(current.config, patch)
    pluginControls.value = { id: current.id, config }
    return undefined
  }
  if (method === 'activity') {
    const current = pluginControls.value
    if (current && current.id === asString(params.controlsId)) {
      pluginControlsTick.value += 1
      if (params.pointer === true) pluginControlsPointerTick.value += 1
    }
    return undefined
  }
  if (method === 'destroy') {
    const current = pluginControls.value
    if (current && current.id === asString(params.controlsId)) {
      pluginControls.value = null
      pluginControlsTick.value = 0
      pluginControlsPointerTick.value = 0
      clearSessionFilters()
    }
    return undefined
  }
  throw rpcError('E_NOT_SUPPORTED', `player.controls.${method} 尚未支持`)
}

function sendControlsAction(action: Record<string, unknown>): void {
  const current = pluginControls.value
  if (!current) return
  sendEvent('player-controls', { controlsId: current.id, action })
}

let pluginFullscreenTimers: number[] = []

function clearPluginFullscreenTimers(): void {
  for (const id of pluginFullscreenTimers) window.clearTimeout(id)
  pluginFullscreenTimers = []
}

function schedulePluginFullscreenSync(): void {
  clearPluginFullscreenTimers()
  const sync = () => refreshEmbeddedRect()
  sync()
  for (const delay of [80, 240, 600]) {
    pluginFullscreenTimers.push(window.setTimeout(sync, delay))
  }
}

function sendFullscreenState(): void {
  if (!sdkReady) return
  sendEvent('fullscreen', { active: pluginFullscreen.value })
}

function sendControlsVisible(): void {
  if (!sdkReady) return
  sendEvent('controls-visible', { visible: pluginControlsVisible.value })
}

function onPluginControlsVisible(visible: boolean): void {
  pluginControlsVisible.value = visible
  sendControlsVisible()
}

function applyPluginFullscreenChrome(on: boolean): void {
  pluginFullscreen.value = on
  if (on) document.documentElement.setAttribute('data-player-fullscreen', '')
  else document.documentElement.removeAttribute('data-player-fullscreen')
  sendFullscreenState()
  window.requestAnimationFrame(() => {
    refreshEmbeddedRect()
    schedulePluginFullscreenSync()
  })
  schedulePluginFullscreenSync()
}

async function syncPluginFullscreen(): Promise<void> {
  if (!api.isTauri) return
  try {
    const active = await getCurrentWindow().isFullscreen()
    if (active !== pluginFullscreen.value) applyPluginFullscreenChrome(active)
  } catch {
    // 窗口 API 不可用时保持现状
  }
}

async function togglePluginFullscreen(): Promise<void> {
  const target = pluginPageEl.value
  try {
    if (api.isTauri) {
      const win = getCurrentWindow()
      const next = !(await win.isFullscreen())
      await win.setFullscreen(next)
      applyPluginFullscreenChrome(next)
      return
    }
    if (document.fullscreenElement) {
      await document.exitFullscreen()
    } else if (target?.requestFullscreen) {
      await target.requestFullscreen()
    }
  } catch (error) {
    ElMessage.error(api.formatError(error))
  }
}

function onFullscreenChange(): void {
  if (api.isTauri) return
  applyPluginFullscreenChrome(
    !!pluginPageEl.value && document.fullscreenElement === pluginPageEl.value,
  )
}

function onPluginWindowResize(): void {
  refreshEmbeddedRect()
  if (pluginFullscreen.value) schedulePluginFullscreenSync()
  if (api.isTauri) void syncPluginFullscreen()
}

async function handlePluginControlsAction(action: PluginPlayerControlsAction): Promise<void> {
  const current = pluginControls.value
  if (!current || action.controlsId !== current.id) return
  try {
    switch (action.type) {
      case 'toggle':
        await embeddedPlayer.togglePause()
        break
      case 'seek': {
        const sec = Number(action.value)
        if (!Number.isFinite(sec) || sec < 0) return
        await embeddedPlayer.seek(sec)
        break
      }
      case 'volume': {
        const value = Math.min(100, Math.max(0, Math.round(Number(action.value) || 0)))
        await embeddedPlayer.setVolume(value)
        sendControlsAction({
          type: 'volume',
          value,
          muted: value > 0 ? false : playback.snapshot.muted,
        })
        break
      }
      case 'mute': {
        const next = !playback.snapshot.muted
        await embeddedPlayer.setMute(next)
        sendControlsAction({ type: 'mute', muted: next })
        break
      }
      case 'rate': {
        const rate = Number(action.value)
        if (!Number.isFinite(rate)) return
        const clamped = Math.min(4, Math.max(0.25, rate))
        await embeddedPlayer.setRate(clamped)
        sendControlsAction({ type: 'rate', value: clamped })
        break
      }
      case 'fullscreen':
        await togglePluginFullscreen()
        break
      default: {
        const { controlsId: _controlsId, ...forwarded } = action
        sendControlsAction(forwarded)
        break
      }
    }
  } catch (error) {
    ElMessage.error(api.formatError(error))
  }
}

async function handlePlayerPlay(params: Record<string, unknown>): Promise<unknown> {
  if (!props.active) throw rpcError('E_PLAYER', '插件页面当前不可见，无法开始播放')
  // 同一时刻只允许一路原生播放；串行化 play 请求，后一次调用接管前一次。
  return enqueuePlayerOp(() => startPluginPlay(params))
}

async function handlePlayerPrefetch(params: Record<string, unknown>): Promise<unknown> {
  requirePermission('player')
  const source = normalizePluginSource(asRecord(params.source))
  const started = await api.playerPrefetch(source.url, buildPlayHeaders(source), source.decryptKey)
  return { started: Boolean(started) }
}

async function handlePlayerMount(params: Record<string, unknown>): Promise<unknown> {
  if (!props.active) throw rpcError('E_PLAYER', '插件页面当前不可见，无法开始播放')
  return enqueuePlayerOp(() => startPluginSurface(params))
}

function handlePlayerRect(params: Record<string, unknown>): void {
  requirePermission('player')
  const handle = activeHandle
  const handleId = asString(params.handleId)
  if (!handle || handle.id !== handleId || !isEmbeddedMode(handle.mode)) return
  const rect = asRecord(params.rect)
  if (!rect) return
  const width = Number(rect.width)
  const height = Number(rect.height)
  const validSize =
    Number.isFinite(width) && width >= 1 && Number.isFinite(height) && height >= 1
  // 隐藏的插件页可能上报 0 尺寸；保留最后一次有效矩形用于切回时恢复视频洞。
  if (validSize) lastEmbeddedRect = rect
  if (pluginSurface && pluginSurface.id === handle.id && validSize) pluginSurface.rect = rect
  if (props.active && !embeddedSuspended) applyEmbeddedRect(validSize ? rect : lastEmbeddedRect)
}

function stalePlayerHandleError(handleId: string): RpcError {
  if (handleId.startsWith('sf-')) {
    return rpcError('E_PLAYER', '播放器表面句柄已失效')
  }
  return rpcError('E_INVALID_ARGUMENT', '播放器句柄已失效')
}

async function handlePlayerControl(params: Record<string, unknown>): Promise<void> {
  requirePermission('player')
  const handle = activeHandle
  const handleId = asString(params.handleId)
  if (!handle || handle.id !== handleId) {
    throw stalePlayerHandleError(handleId)
  }
  const action = asString(params.action)
  const value = params.value
  // 隐藏/挂起中的插件页不应操作当前由其它插件占用的共享 mpv，只更新自身挂起状态。
  if (!props.active || embeddedSuspended) {
    if (action === 'stop') {
      await enqueuePlayerOp(() => stopPluginPlayback(true))
      return
    }
    if (action === 'play') {
      lastEmbeddedWasPlaying = true
      embeddedSuspendResume = true
    } else if (action === 'pause') {
      lastEmbeddedWasPlaying = false
      embeddedSuspendResume = false
    } else if (action === 'toggle') {
      lastEmbeddedWasPlaying = !lastEmbeddedWasPlaying
      embeddedSuspendResume = lastEmbeddedWasPlaying
    } else if (action === 'seek') {
      const sec = Number(value)
      if (!Number.isFinite(sec) || sec < 0) {
        throw rpcError('E_INVALID_ARGUMENT', 'seek 需要非负秒数')
      }
      lastEmbeddedPosition = sec
    } else if (action === 'setVolume') {
      const volume = Number(value)
      if (!Number.isFinite(volume)) {
        throw rpcError('E_INVALID_ARGUMENT', 'setVolume 需要数字')
      }
      lastEmbeddedVolume = Math.min(100, Math.max(0, volume))
    } else if (action === 'setMuted') {
      lastEmbeddedMuted = Boolean(value)
    } else if (action === 'setRate') {
      const rate = Number(value)
      if (!Number.isFinite(rate) || rate <= 0) {
        throw rpcError('E_INVALID_ARGUMENT', 'setRate 需要 0.25–4 之间的倍速数字')
      }
      lastEmbeddedRate = Math.min(4, Math.max(0.25, rate))
    }
    return
  }
  await handle.ready
  if (!activeHandle || activeHandle.id !== handleId) {
    throw stalePlayerHandleError(handleId)
  }
  const surface =
    handle.mode === 'surface' && pluginSurface?.id === handle.id ? pluginSurface : null
  switch (action) {
    case 'play':
      if (surface) surface.autoPaused = false
      await api.playerPlay()
      if (surface) evaluateSurfaceAutoPause()
      break
    case 'pause':
      await api.playerPause()
      break
    case 'toggle':
      await api.playerTogglePause()
      break
    case 'seek': {
      const sec = Number(value)
      if (!Number.isFinite(sec) || sec < 0) throw rpcError('E_INVALID_ARGUMENT', 'seek 需要非负秒数')
      await api.playerSeek(sec)
      break
    }
    case 'setVolume': {
      const volume = Number(value)
      if (!Number.isFinite(volume)) throw rpcError('E_INVALID_ARGUMENT', 'setVolume 需要数字')
      await api.playerSetVolume(Math.min(100, Math.max(0, volume)))
      break
    }
    case 'setMuted':
      await api.playerSetMute(Boolean(value))
      break
    case 'setRate': {
      const rate = Number(value)
      if (!Number.isFinite(rate) || rate <= 0) {
        throw rpcError('E_INVALID_ARGUMENT', 'setRate 需要 0.25–4 之间的倍速数字')
      }
      const clamped = Math.min(4, Math.max(0.25, rate))
      lastEmbeddedRate = clamped
      await embeddedPlayer.setRate(clamped)
      break
    }
    case 'stop':
      await enqueuePlayerOp(() => stopPluginPlayback(true))
      break
    default:
      throw rpcError('E_INVALID_ARGUMENT', `未知的播放器操作: ${action}`)
  }
}

async function handleSurfaceCall(
  method: string,
  params: Record<string, unknown>,
): Promise<unknown> {
  requirePermission('player')
  const surfaceId = asString(params.surfaceId)
  if (method === 'destroy') {
    if (pluginSurface && pluginSurface.id === surfaceId) {
      await enqueuePlayerOp(() => releasePluginSurface(true))
    }
    return undefined
  }
  const surface = pluginSurface
  if (!surface || surface.id !== surfaceId) {
    throw rpcError('E_PLAYER', '播放器表面句柄已失效')
  }
  if (method === 'setFit') {
    const fit = pluginFitOrThrow(params.fit)
    surface.fit = fit
    if (activeHandle?.mode === 'surface' && activeHandle.id === surface.id) {
      await api.playerSetFit(fit)
    }
    return undefined
  }
  if (method === 'setSource') {
    const source = normalizePluginSource(asRecord(params.source))
    await enqueuePlayerOp(() => handleSurfaceSetSource(surface, source))
    return undefined
  }
  throw rpcError('E_NOT_SUPPORTED', `player.surface.${method} 尚未支持`)
}

/* ---------------- 字幕 / 音轨（player.tracks） ---------------- */

async function handleTracksCall(
  method: string,
  params: Record<string, unknown>,
): Promise<unknown> {
  requirePermission('player')
  if (method === 'get') {
    const handle = activeHandle
    return handle && isHandleLive(handle) ? currentPluginTracks() : emptyPluginTracks()
  }
  const requirePlayback = () => {
    const handle = activeHandle
    if (!handle || !isHandleLive(handle)) {
      throw rpcError('E_PLAYER', '当前没有本插件正在播放的原生媒体')
    }
    return handle
  }
  const normalizeTrackId = (): string => {
    const id = asString(params.id).trim()
    if (!id || id.length > 64) throw rpcError('E_INVALID_ARGUMENT', '轨道 id 不合法')
    return id
  }
  const ensureTrack = (kind: 'audio' | 'subtitle', id: string) => {
    if (id === 'no') return
    const snapshot = currentPluginTracks()
    const tracks = kind === 'audio' ? snapshot.audioTracks : snapshot.subtitleTracks
    if (tracks.length && !tracks.some((track) => track.id === id)) {
      throw rpcError('E_NOT_FOUND', `轨道不存在: ${id}`)
    }
  }
  if (method === 'setAudio') {
    requirePlayback()
    const id = normalizeTrackId()
    ensureTrack('audio', id)
    await api.playerSetAudioTrack(id)
    playback.patch({ activeAudioId: id })
    emitPluginTracks()
    return undefined
  }
  if (method === 'setSubtitle') {
    requirePlayback()
    const id = normalizeTrackId()
    ensureTrack('subtitle', id)
    await api.playerSetSubtitleTrack(id)
    playback.patch({ activeSubtitleId: id })
    emitPluginTracks()
    return undefined
  }
  if (method === 'pickSubtitle') {
    requirePlayback()
    const path = await api.playerPickSubtitle()
    if (!path) return null
    pickedFilePaths.add(path)
    await api.playerAddSubtitle(path)
    return { path, name: fileNameFromPath(path) }
  }
  if (method === 'addSubtitle') {
    requirePlayback()
    const path = asString(params.path).trim()
    if (!path) throw rpcError('E_INVALID_ARGUMENT', 'addSubtitle 需要 path')
    if (!pickedFilePaths.has(path)) {
      throw rpcError('E_PERMISSION_DENIED', 'addSubtitle 只能加载本会话通过宿主文件选择器选中的字幕文件')
    }
    await api.playerAddSubtitle(path)
    return undefined
  }
  throw rpcError('E_NOT_SUPPORTED', `player.tracks.${method} 尚未支持`)
}

function normalizeFileFilters(raw: unknown): ExtFileFilter[] | undefined {
  if (raw === undefined) return undefined
  if (!Array.isArray(raw) || raw.length > 8) {
    throw rpcError('E_INVALID_ARGUMENT', 'files.pick 的 filters 必须是不超过 8 项的数组')
  }
  const out: ExtFileFilter[] = []
  for (const item of raw) {
    const row = asRecord(item)
    if (!row) throw rpcError('E_INVALID_ARGUMENT', 'files.pick 的 filters 项必须是对象')
    const rawName = row.name === undefined ? '' : row.name
    if (typeof rawName !== 'string' || rawName.length > 40 || /[\u0000-\u001f\u007f]/.test(rawName)) {
      throw rpcError('E_INVALID_ARGUMENT', '文件类型过滤器名称必须是不超过 40 个字符的单行文本')
    }
    if (!Array.isArray(row.extensions) || row.extensions.length > 16) {
      throw rpcError('E_INVALID_ARGUMENT', '文件类型扩展名必须是不超过 16 项的数组')
    }
    const extensions: string[] = []
    for (const rawExt of row.extensions) {
      if (typeof rawExt !== 'string') {
        throw rpcError('E_INVALID_ARGUMENT', '文件扩展名必须是字符串')
      }
      const ext = rawExt.trim().replace(/^\.+/, '').toLowerCase()
      if (!ext || ext.length > 16 || !/^[a-z0-9]+$/.test(ext)) {
        throw rpcError('E_INVALID_ARGUMENT', `文件扩展名不合法: ${rawExt}`)
      }
      if (!extensions.includes(ext)) extensions.push(ext)
    }
    if (!extensions.length) continue
    out.push({ name: rawName.trim() || '文件', extensions })
  }
  return out.length ? out : undefined
}

function normalizeFilePickOptions(
  raw: Record<string, unknown>,
  multiple: boolean,
): ExtFilePickOptions {
  const options: ExtFilePickOptions = { multiple }
  if (raw.title !== undefined) {
    const title = asString(raw.title)
    if (typeof raw.title !== 'string' || title.length > 80 || /[\u0000-\u001f\u007f]/.test(title)) {
      throw rpcError('E_INVALID_ARGUMENT', '文件选择框标题必须是不超过 80 个字符的单行文本')
    }
    if (title.trim()) options.title = title.trim()
  }
  const filters = normalizeFileFilters(raw.filters)
  if (filters) options.filters = filters
  return options
}

async function handleFilesCall(
  method: string,
  params: Record<string, unknown>,
): Promise<unknown> {
  requirePermission('files')
  if (method !== 'pick' && method !== 'pickMultiple') {
    throw rpcError('E_NOT_SUPPORTED', `files.${method} 尚未支持`)
  }
  const raw = asRecord(params.options) ?? {}
  const multiple = method === 'pickMultiple'
  const options = normalizeFilePickOptions(raw, multiple)
  const files = await api.appPluginPickFiles(options)
  for (const file of files) {
    if (file && typeof file.path === 'string' && file.path) pickedFilePaths.add(file.path)
  }
  return multiple ? files : files[0] ?? null
}

/* ---------------- 收藏 / 历史桥接（library 权限） ---------------- */

function libraryText(value: unknown, field: string, max: number, required = false): string {
  const text = asString(value).trim()
  if (required && !text) throw rpcError('E_INVALID_ARGUMENT', `${field} 不能为空`)
  if (text.length > max) throw rpcError('E_INVALID_ARGUMENT', `${field} 不能超过 ${max} 个字符`)
  if (/[\u0000-\u001f\u007f]/.test(text)) {
    throw rpcError('E_INVALID_ARGUMENT', `${field} 不能包含控制字符`)
  }
  return text
}

function libraryInt(value: unknown, fallback = 0, max = 1_000_000_000): number {
  const parsed = typeof value === 'number' ? value : Number(value)
  if (!Number.isFinite(parsed)) return fallback
  return Math.max(0, Math.min(max, Math.floor(parsed)))
}

function libraryTimestamp(value: unknown): number | null {
  const parsed = typeof value === 'number' ? value : Number(value)
  return Number.isFinite(parsed) && parsed > 0 ? Math.floor(parsed) : null
}

function toSdkHistoryItem(item: HistoryItem): Record<string, unknown> {
  return {
    id: item.id,
    name: item.name,
    cover: item.cover ?? '',
    epIndex: item.epIndex,
    epTitle: item.epTitle,
    positionSec: item.positionSec,
    durationSec: item.durationSec,
    updatedAt: item.updatedAt,
  }
}

function toSdkFavoriteItem(item: FavoriteItem): Record<string, unknown> {
  return {
    id: item.vodId,
    name: item.name,
    cover: item.cover ?? '',
    year: item.year ?? '',
    area: item.area ?? '',
    remark: item.remark ?? '',
    createdAt: item.createdAt,
  }
}

async function handleLibraryCall(
  method: string,
  params: Record<string, unknown>,
): Promise<unknown> {
  const current = requirePermission('library')
  const siteKey = pluginSiteKey(current)

  if (method === 'history.record') {
    const raw = asRecord(params.item) ?? {}
    const id = libraryText(raw.id, 'id', 200, true)
    const name = libraryText(raw.name ?? raw.title, 'name', 200) || id
    const item: HistoryItem = {
      siteKey,
      siteName: current.name,
      id,
      name,
      cover: libraryText(raw.cover, 'cover', 2048) || undefined,
      epIndex: libraryInt(raw.epIndex, 0, 100_000),
      epTitle: libraryText(raw.epTitle, 'epTitle', 200),
      positionSec: libraryInt(raw.positionSec, 0, 100_000_000),
      durationSec: libraryInt(raw.durationSec, 0, 100_000_000),
      updatedAt: libraryTimestamp(raw.updatedAt) ?? Date.now(),
    }
    const list = await api.historyUpsert(item)
    const saved = list.find((entry) => entry.siteKey === siteKey && entry.id === id) ?? item
    return toSdkHistoryItem(saved)
  }
  if (method === 'history.list') {
    const list = await api.historyList()
    return list.filter((entry) => entry.siteKey === siteKey).map(toSdkHistoryItem)
  }
  if (method === 'history.remove') {
    const id = libraryText(params.id, 'id', 200, true)
    await api.historyRemove(siteKey, id)
    return undefined
  }
  if (method === 'history.clear') {
    await api.historyClear(siteKey)
    return undefined
  }
  if (method === 'favorites.list') {
    const list = await api.favoriteList()
    return list.filter((entry) => entry.siteKey === siteKey).map(toSdkFavoriteItem)
  }
  if (method === 'favorites.add') {
    const raw = asRecord(params.item) ?? {}
    const id = libraryText(raw.id, 'id', 200, true)
    const name = libraryText(raw.name ?? raw.title, 'name', 200) || id
    const item: FavoriteItem = {
      siteKey,
      siteName: current.name,
      vodId: id,
      name,
      cover: libraryText(raw.cover, 'cover', 2048) || undefined,
      year: libraryText(raw.year, 'year', 32) || undefined,
      area: libraryText(raw.area, 'area', 32) || undefined,
      remark: libraryText(raw.remark, 'remark', 200) || undefined,
      createdAt: libraryTimestamp(raw.createdAt) ?? Date.now(),
    }
    const list = await api.favoriteAdd(item)
    const saved =
      list.find((entry) => entry.siteKey === siteKey && entry.vodId === id) ?? item
    return toSdkFavoriteItem(saved)
  }
  if (method === 'favorites.remove') {
    const id = libraryText(params.id, 'id', 200, true)
    await api.favoriteRemove(siteKey, id)
    return undefined
  }
  if (method === 'favorites.check') {
    const id = libraryText(params.id, 'id', 200, true)
    return api.favoriteCheck(siteKey, id)
  }
  throw rpcError('E_NOT_SUPPORTED', `${method} 尚未支持`)
}

/* ---------------- 下载桥接 ---------------- */

function pluginSiteKey(current: ExtSessionInfo) {
  return `plugin:${current.pluginId}`
}

function toSdkTask(task: DownloadTask, entry?: PluginDownloadEntry): Record<string, unknown> {
  return {
    id: task.id,
    title: entry?.title || task.name || task.epTitle || '',
    url: entry?.url ?? '',
    status: task.status,
    progress: {
      receivedBytes: task.downloadedBytes ?? 0,
      totalBytes: task.sizeBytes ?? null,
      percent: typeof task.progress === 'number' ? task.progress : null,
      speedBytesPerSec: task.speedBps ?? null,
    },
    createdAt: task.createdAt,
    completedAt: task.status === 'completed' ? (task.updatedAt ?? task.createdAt) : null,
    error: task.error ?? '',
  }
}

function stopDownloadPolling() {
  if (downloadTimer !== undefined) {
    window.clearInterval(downloadTimer)
    downloadTimer = undefined
  }
}

function ensureDownloadPolling(active: boolean) {
  if (active) {
    if (downloadTimer !== undefined) return
    downloadTimer = window.setInterval(() => {
      void syncDownloads(true).catch(() => {})
    }, 1000)
  } else {
    stopDownloadPolling()
  }
}

async function syncDownloads(emitEvents: boolean): Promise<DownloadTask[]> {
  const current = session.value
  if (!current) throw rpcError('E_INTERNAL', '插件会话尚未就绪')
  const siteKey = pluginSiteKey(current)
  const all = await api.downloadList()
  const mine = all.filter((task) => task.siteKey === siteKey)
  let hasActive = false
  for (const task of mine) {
    const entry = downloads.get(task.id) ?? { url: '', title: task.name || task.epTitle || '' }
    downloads.set(task.id, entry)
    entry.task = task
    const fingerprint = `${task.status}|${task.progress}|${task.downloadedBytes ?? ''}|${
      task.sizeBytes ?? ''
    }|${task.speedBps ?? ''}|${task.error ?? ''}`
    if (emitEvents && entry.fingerprint !== fingerprint) {
      sendEvent('download', { task: toSdkTask(task, entry) })
    }
    entry.fingerprint = fingerprint
    if (task.status === 'queued' || task.status === 'downloading' || task.status === 'paused') {
      hasActive = true
    }
  }
  ensureDownloadPolling(hasActive)
  return mine
}

function normalizeDownloadDanmaku(value: unknown): DownloadDanmakuItem[] | undefined {
  if (!Array.isArray(value)) return undefined
  const out: DownloadDanmakuItem[] = []
  for (const raw of value.slice(0, 20000)) {
    const row = asRecord(raw)
    if (!row) continue
    const text = asString(row.text).trim().slice(0, 200)
    if (!text) continue
    const timeMs = Number(row.timeMs)
    if (!Number.isFinite(timeMs) || timeMs < 0) continue
    const item: DownloadDanmakuItem = { timeMs: Math.floor(timeMs), text }
    if (typeof row.mode === 'number' && Number.isFinite(row.mode)) {
      item.mode = Math.floor(row.mode)
    } else if (
      row.mode === 'rtl' ||
      row.mode === 'ltr' ||
      row.mode === 'top' ||
      row.mode === 'bottom'
    ) {
      item.mode = row.mode
    }
    if (typeof row.color === 'number' && Number.isFinite(row.color)) {
      item.color = Math.floor(row.color) & 0xffffff
    } else if (typeof row.color === 'string' && /^#[0-9a-f]{3,8}$/i.test(row.color.trim())) {
      item.color = row.color.trim().toLowerCase()
    }
    out.push(item)
  }
  return out.length ? out : undefined
}

async function handleDownloadCall(method: string, params: Record<string, unknown>): Promise<unknown> {
  const current = requirePermission('download')
  if (method === 'create') {
    const request = asRecord(params.request)
    const url = asString(request?.url)
    const title = asString(request?.title).trim()
    if (!request || !/^https?:\/\//i.test(url)) {
      throw rpcError('E_INVALID_ARGUMENT', 'download.create 需要有效的 URL')
    }
    if (!title) throw rpcError('E_INVALID_ARGUMENT', 'download.create 需要 title')
    const seriesTitle = asString(request?.seriesTitle).trim().slice(0, 200) || title
    const episodeTitle = asString(request?.episodeTitle).trim().slice(0, 200) || title
    const headers = buildPlayHeaders(request)
    const payload: DownloadStartPayload = {
      siteKey: pluginSiteKey(current),
      siteName: current.name,
      name: seriesTitle,
      epTitle: episodeTitle,
      cover: asString(request.cover) || undefined,
      url,
      headers: Object.keys(headers).length ? headers : undefined,
      decryptKey: asString(request.decryptKey) || undefined,
      priority: 0,
      danmaku: normalizeDownloadDanmaku(request.danmaku),
    }
    const task = await api.downloadStart(payload)
    const entry: PluginDownloadEntry = { url, title, task }
    downloads.set(task.id, entry)
    ensureDownloadPolling(
      task.status === 'queued' || task.status === 'downloading' || task.status === 'paused',
    )
    void syncDownloads(true).catch(() => {})
    return toSdkTask(task, entry)
  }
  if (method === 'list') {
    const mine = await syncDownloads(false)
    return mine.map((task) => toSdkTask(task, downloads.get(task.id)))
  }
  if (method === 'get') {
    const id = asString(params.id)
    if (!id) throw rpcError('E_INVALID_ARGUMENT', 'download.get 需要 id')
    const mine = await syncDownloads(false)
    const task = mine.find((item) => item.id === id)
    if (!task) throw rpcError('E_NOT_FOUND', '下载任务不存在')
    return toSdkTask(task, downloads.get(id))
  }
  if (method === 'control') {
    const id = asString(params.id)
    const action = asString(params.action)
    if (!id) throw rpcError('E_INVALID_ARGUMENT', 'download.control 需要 id')
    if (!['pause', 'resume', 'cancel', 'retry'].includes(action)) {
      throw rpcError('E_INVALID_ARGUMENT', `未知的下载操作: ${action}`)
    }
    const before = downloads.get(id)
    const known = await syncDownloads(false)
    if (!before && !known.some((task) => task.id === id)) {
      throw rpcError('E_NOT_FOUND', '下载任务不存在')
    }
    const tasks = await api.downloadControl(id, action as DownloadAction)
    const updated = tasks.find((task) => task.id === id)
    if (updated) {
      const entry = downloads.get(id) ?? { url: '', title: updated.name || updated.epTitle || '' }
      entry.task = updated
      downloads.set(id, entry)
    }
    await syncDownloads(true).catch(() => {})
    if (action === 'cancel' && !updated) {
      if (before?.task) {
        const cancelled = { ...toSdkTask(before.task, before), status: 'cancelled' }
        sendEvent('download', { task: cancelled })
        return cancelled
      }
      throw rpcError('E_NOT_FOUND', '下载任务不存在')
    }
    const task = updated ?? known.find((item) => item.id === id)
    if (!task) throw rpcError('E_NOT_FOUND', '下载任务不存在')
    return toSdkTask(task, downloads.get(id))
  }
  throw rpcError('E_NOT_SUPPORTED', `download.${method} 尚未支持`)
}

/* ---------------- 其他 RPC ---------------- */

interface ImageAccessOptions {
  cache: 'auto' | 'refresh' | 'no-store'
  ttlSec?: number
}

function normalizeImageAccessOptions(raw: Record<string, unknown> | null): ImageAccessOptions {
  const src = raw ?? {}
  const cacheRaw = src.cache === undefined ? 'auto' : src.cache
  if (cacheRaw !== 'auto' && cacheRaw !== 'refresh' && cacheRaw !== 'no-store') {
    throw rpcError('E_INVALID_ARGUMENT', 'media.image cache 只能是 auto / refresh / no-store')
  }
  const access: ImageAccessOptions = { cache: cacheRaw }
  if (src.ttlSec !== undefined) {
    const ttl = Number(src.ttlSec)
    if (!Number.isFinite(ttl)) {
      throw rpcError('E_INVALID_ARGUMENT', 'media.image ttlSec 必须是数字')
    }
    access.ttlSec = Math.min(604800, Math.max(60, Math.round(ttl)))
  }
  return access
}

function buildImageProxy(
  sourceRaw: Record<string, unknown> | null,
  access: ImageAccessOptions,
): string {
  requirePermission('media')
  const url = asString(sourceRaw?.url)
  if (!sourceRaw || !/^https?:\/\//i.test(url)) {
    throw rpcError('E_INVALID_ARGUMENT', 'media.image 需要有效的 URL')
  }
  const base = localBase.value
  if (!base) throw rpcError('E_INTERNAL', '本地服务尚未启动')
  const current = requireSession()
  const query = new URLSearchParams({ url, sid: current.sessionId })
  const headers = asRecord(sourceRaw.headers)
  const referer =
    asString(sourceRaw.referer) ||
    asString(headers?.Referer) ||
    asString(headers?.referer)
  const userAgent =
    asString(sourceRaw.userAgent) ||
    asString(headers?.['User-Agent']) ||
    asString(headers?.['user-agent'])
  if (referer) query.set('ref', referer)
  if (userAgent) query.set('ua', userAgent)
  if (access.cache !== 'auto') {
    query.set('cache', access.cache)
    // refresh / no-store 需要绕开浏览器按 URL 命中的旧缓存
    query.set('cb', `${Date.now().toString(36)}-${++imageRequestSeq}`)
  }
  if (access.ttlSec !== undefined) query.set('ttl', String(access.ttlSec))
  return `${base}/img?${query.toString()}`
}

function buildImageProxyFromParams(params: Record<string, unknown>): string {
  const access = normalizeImageAccessOptions(asRecord(params.options))
  return buildImageProxy(asRecord(params.source), access)
}

async function handleMediaPrefetch(params: Record<string, unknown>): Promise<unknown> {
  requirePermission('media')
  if (!Array.isArray(params.sources)) {
    throw rpcError('E_INVALID_ARGUMENT', 'media.prefetch 需要 sources 数组')
  }
  if (params.sources.length > MAX_IMAGE_PREFETCH) {
    throw rpcError('E_INVALID_ARGUMENT', `media.prefetch 单次最多 ${MAX_IMAGE_PREFETCH} 张图片`)
  }
  const access = normalizeImageAccessOptions(asRecord(params.options))
  const urls = params.sources.map((item) => {
    const source = typeof item === 'string' ? { url: item } : asRecord(item)
    return buildImageProxy(source, access)
  })
  return { urls }
}

async function handleMediaStream(params: Record<string, unknown>) {
  requirePermission('media')
  const source = asRecord(params.source)
  const url = asString(source?.url)
  if (!source || !/^https?:\/\//i.test(url)) {
    throw rpcError('E_INVALID_ARGUMENT', 'media.stream 需要有效的 URL')
  }
  const current = requireSession()
  const result = await api.appPluginMediaStream(current.sessionId, source)
  return {
    url: result.url,
    sessionId: result.sessionId,
    expiresAt: result.expiresAt,
  }
}

async function handleMediaStreamRelease(params: Record<string, unknown>) {
  requirePermission('media')
  const token = asString(params.sessionId)
  if (!token) throw rpcError('E_INVALID_ARGUMENT', 'media.stream release 需要 sessionId')
  const current = requireSession()
  await api.appPluginMediaStreamRelease(current.sessionId, token)
  return undefined
}

async function handleUiCall(method: string, params: Record<string, unknown>): Promise<unknown> {
  if (method === 'toast') {
    const message = asString(params.message)
    if (!message) return undefined
    const options = asRecord(params.options)
    const type = asString(options?.type)
    ui.notify(
      message,
      type === 'success' || type === 'warning' || type === 'error' ? type : 'info',
    )
    return undefined
  }
  if (method === 'confirm') {
    const options = asRecord(params.options) ?? {}
    const message = asString(options.message) || '确定要继续吗？'
    const title = asString(options.title) || 'VBox'
    try {
      await ElMessageBox.confirm(message, title, {
        confirmButtonText: asString(options.confirmText) || '确定',
        cancelButtonText: asString(options.cancelText) || '取消',
        type: options.danger ? 'warning' : 'info',
        showClose: false,
        closeOnClickModal: false,
      })
      return true
    } catch {
      return false
    }
  }
  if (method === 'copyText') {
    const text = asString(params.text)
    if (!text) throw rpcError('E_INVALID_ARGUMENT', 'copyText 需要非空文本')
    await copyToClipboard(text)
    return undefined
  }
  if (method === 'openUrl') {
    const url = asString(params.url)
    if (!/^https?:\/\//i.test(url)) throw rpcError('E_INVALID_ARGUMENT', '只允许打开 http(s) 链接')
    await api.pluginOpenUrl(url)
    return undefined
  }
  throw rpcError('E_NOT_SUPPORTED', `ui.${method} 尚未支持`)
}

async function handlePluginCacheCall(
  method: string,
  params: Record<string, unknown>,
): Promise<unknown> {
  requirePermission('player')
  const current = requireSession()
  const key = asString(params.key)
  if (method === 'get') return api.appPluginCacheGet(current.sessionId, key)
  if (method === 'set') {
    if (!Object.prototype.hasOwnProperty.call(params, 'value') || params.value === undefined) {
      throw rpcError('E_INVALID_ARGUMENT', 'player.cache.set 需要 value')
    }
    const rawOptions = asRecord(params.options) ?? {}
    const options: { ttlSec?: number; expiresAt?: number } = {}
    if (rawOptions.ttlSec !== undefined) {
      const ttl = Number(rawOptions.ttlSec)
      if (!Number.isFinite(ttl)) {
        throw rpcError('E_INVALID_ARGUMENT', 'player.cache ttlSec 必须是数字')
      }
      options.ttlSec = ttl
    }
    if (rawOptions.expiresAt !== undefined) {
      const expiresAt = Number(rawOptions.expiresAt)
      if (!Number.isFinite(expiresAt)) {
        throw rpcError('E_INVALID_ARGUMENT', 'player.cache expiresAt 必须是数字')
      }
      options.expiresAt = expiresAt
    }
    return api.appPluginCacheSet(current.sessionId, key, params.value, options)
  }
  if (method === 'remove') return api.appPluginCacheRemove(current.sessionId, key)
  if (method === 'clear') return api.appPluginCacheClear(current.sessionId)
  if (method === 'keys') return api.appPluginCacheKeys(current.sessionId)
  throw rpcError('E_NOT_SUPPORTED', `player.cache.${method} 尚未支持`)
}

async function dispatchRpc(method: string, params: Record<string, unknown>): Promise<unknown> {
  const current = requireSession()
  switch (method) {
    case 'net.request':
      requirePermission('net')
      return api.appPluginNetRequest(current.sessionId, params.request as Record<string, unknown>)
    case 'media.image':
      return buildImageProxyFromParams(params)
    case 'media.prefetch':
      return handleMediaPrefetch(params)
    case 'media.stream':
      return handleMediaStream(params)
    case 'media.streamRelease':
      return handleMediaStreamRelease(params)
    case 'player.play':
      return handlePlayerPlay(params)
    case 'player.prefetch':
      return handlePlayerPrefetch(params)
    case 'player.rect':
      handlePlayerRect(params)
      return undefined
    case 'player.controls.mount':
    case 'player.controls.update':
    case 'player.controls.activity':
    case 'player.controls.destroy':
      return handlePlayerControlsCall(method.split('.')[2], params)
    case 'danmaku.mount':
    case 'danmaku.update':
    case 'danmaku.destroy':
      return handleDanmakuCall(method.split('.')[1], params)
    case 'player.mount':
      return handlePlayerMount(params)
    case 'player.surface.setFit':
    case 'player.surface.setSource':
    case 'player.surface.destroy':
      return handleSurfaceCall(method.split('.')[2], params)
    case 'player.tracks.get':
    case 'player.tracks.setAudio':
    case 'player.tracks.setSubtitle':
    case 'player.tracks.addSubtitle':
    case 'player.tracks.pickSubtitle':
      return handleTracksCall(method.split('.')[2], params)
    case 'player.cache.get':
    case 'player.cache.set':
    case 'player.cache.remove':
    case 'player.cache.clear':
    case 'player.cache.keys':
      return handlePluginCacheCall(method.split('.')[2], params)
    case 'player.handle':
      await handlePlayerControl(params)
      return undefined
    case 'files.pick':
    case 'files.pickMultiple':
      return handleFilesCall(method.split('.')[1], params)
    case 'download.create':
    case 'download.list':
    case 'download.get':
    case 'download.control':
      return handleDownloadCall(method.split('.')[1], params)
    case 'history.record':
    case 'history.list':
    case 'history.remove':
    case 'history.clear':
    case 'favorites.list':
    case 'favorites.add':
    case 'favorites.remove':
    case 'favorites.check':
      return handleLibraryCall(method, params)
    case 'filters.list':
    case 'filters.apply':
    case 'filters.clear':
      return handleFiltersCall(method.split('.')[1], params)
    case 'storage.get':
      return api.appPluginStorageGet(current.sessionId, asString(params.key))
    case 'storage.set':
      await api.appPluginStorageSet(current.sessionId, asString(params.key), params.value)
      return undefined
    case 'storage.remove':
      await api.appPluginStorageRemove(current.sessionId, asString(params.key))
      return undefined
    case 'storage.clear':
      await api.appPluginStorageClear(current.sessionId)
      return undefined
    case 'storage.keys':
      return api.appPluginStorageKeys(current.sessionId)
    case 'auth.openLogin': {
      requirePermission('auth')
      if (authLoginPending) throw rpcError('E_BUSY', '已有登录窗口正在进行中')
      const options = asRecord(params.options) ?? {}
      authLoginPending = true
      try {
        return await api.appPluginAuthOpenLogin(current.sessionId, options)
      } finally {
        authLoginPending = false
      }
    }
    case 'auth.status':
      requirePermission('auth')
      return api.appPluginAuthStatus(current.sessionId)
    case 'auth.getToken':
      requirePermission('auth')
      return api.appPluginAuthGetToken(current.sessionId)
    case 'auth.logout':
      requirePermission('auth')
      await api.appPluginAuthLogout(current.sessionId)
      return undefined
    case 'ui.toast':
    case 'ui.confirm':
    case 'ui.copyText':
    case 'ui.openUrl':
      return handleUiCall(method.split('.')[1], params)
    case 'log': {
      const level = asString(params.level)
      const args = Array.isArray(params.args) ? params.args : []
      const fn =
        level === 'error'
          ? console.error
          : level === 'warn'
            ? console.warn
            : level === 'debug'
              ? console.debug
              : console.info
      fn.call(console, `[plugin:${current.pluginId}]`, ...args)
      return undefined
    }
    case 'theme.get':
      return { mode: ui.resolvedMode, tokens: collectThemeTokens() }
    case 'system.clock': {
      const now = new Date()
      const pad = (value: number) => String(value).padStart(2, '0')
      let timeZone = ''
      try {
        timeZone = Intl.DateTimeFormat().resolvedOptions().timeZone || ''
      } catch {
        timeZone = ''
      }
      return {
        epochMs: now.getTime(),
        time: `${pad(now.getHours())}:${pad(now.getMinutes())}:${pad(now.getSeconds())}`,
        utcOffsetMinutes: -now.getTimezoneOffset(),
        timeZone,
      }
    }
    default:
      throw rpcError('E_NOT_SUPPORTED', `未知的 SDK 方法: ${method}`)
  }
}

function onMessage(event: MessageEvent) {
  const frame = iframeEl.value
  if (!frame || event.source !== frame.contentWindow) return
  const data = event.data as PluginMessage | null
  if (!data || typeof data !== 'object' || data.source !== 'vbox-plugin') return
  if (data.type === 'ready') {
    sdkReady = true
    pageReady.value = true
    clearPageReadyTimer()
    sendTheme()
    emitPluginTracks()
    sendFullscreenState()
    sendControlsVisible()
    return
  }
  if (
    data.type !== 'call' ||
    (typeof data.id !== 'string' && typeof data.id !== 'number') ||
    typeof data.method !== 'string'
  ) {
    return
  }
  const id = data.id
  const params = asRecord(data.params) ?? {}
  void dispatchRpc(data.method, params).then(
    (result) => reply(id, result),
    (error) => replyError(id, error),
  )
}

function onIframeLoad() {
  // 新文档的 SDK 可能在 load 事件之前就 post 了 ready，甚至已经完成了
  // player.controls.mount / danmaku.mount；不能在 load 时把它们清掉，
  // 否则控制条/弹幕会立刻消失（旧文档卸载清理由 SDK 的 pagehide 负责）。
  // 播放/表面清理只在确实发生过旧文档播放时执行。
  if (embeddedActive || activeHandle) void stopPluginPlayback(true)
  if (pluginSurface) {
    pluginSurface = null
    pickedFilePaths.clear()
    clearSessionFilters()
  }
}

async function retry() {
  await init()
}

function goBack() {
  router.push('/settings')
}

let devChangedUnlisten: (() => void) | null = null
let pluginWindowOpenedUnlisten: (() => void) | null = null

onMounted(() => {
  window.addEventListener('message', onMessage)
  window.addEventListener('resize', onPluginWindowResize)
  document.addEventListener('fullscreenchange', onFullscreenChange)
  document.addEventListener('visibilitychange', evaluateSurfaceAutoPause)
  void init()
  void (async () => {
    try {
      const { listen } = await import('@tauri-apps/api/event')
      devChangedUnlisten = await listen<{ key?: string }>('ext:dev-changed', (event) => {
        if (event.payload?.key !== key.value) return
        void plugins.refresh()
        void init()
      })
      pluginWindowOpenedUnlisten = await listen('plugin-window-opened', () => {
        // 插件的独立窗口已创建：主窗口让出全局 mpv 实例与插件会话播放
        void stopPluginPlayback(true)
      })
    } catch {
      // 浏览器预览没有 Tauri 事件系统
    }
  })()
})

onBeforeUnmount(() => {
  loadSeq += 1
  clearPageReadyTimer()
  devChangedUnlisten?.()
  devChangedUnlisten = null
  pluginWindowOpenedUnlisten?.()
  pluginWindowOpenedUnlisten = null
  window.removeEventListener('message', onMessage)
  window.removeEventListener('resize', onPluginWindowResize)
  document.removeEventListener('fullscreenchange', onFullscreenChange)
  document.removeEventListener('visibilitychange', evaluateSurfaceAutoPause)
  if (document.fullscreenElement === pluginPageEl.value) {
    void document.exitFullscreen().catch(() => {})
  }
  if (api.isTauri && pluginFullscreen.value) {
    void getCurrentWindow().setFullscreen(false).catch(() => {})
  }
  pluginControls.value = null
  pluginDanmaku.value = null
  pluginSurface = null
  pickedFilePaths.clear()
  applyPluginFullscreenChrome(false)
  clearPluginFullscreenTimers()
  embeddedObserver?.disconnect()
  embeddedObserver = null
  stopDownloadPolling()
  void stopPluginPlayback(false)
  closeCurrentSession()
  document.documentElement.classList.remove('player-shell-solid')
})

watch(iframeEl, (el, prev) => {
  if (prev) embeddedObserver?.unobserve(prev)
  if (!el) return
  if (!embeddedObserver && typeof ResizeObserver !== 'undefined') {
    embeddedObserver = new ResizeObserver(() => refreshEmbeddedRect())
  }
  embeddedObserver?.observe(el)
  refreshEmbeddedRect()
})
</script>

<template>
  <div ref="pluginPageEl" class="plugin-page">
    <div v-if="showPageLoading" class="plugin-page-state is-loading" role="status">
      <span class="plugin-page-spinner" aria-hidden="true" />
      <p>插件加载中…</p>
    </div>

    <div v-else-if="errorText" class="plugin-page-state is-error" role="alert">
      <div class="plugin-page-error-icon" aria-hidden="true">
        <SolarIcon name="danger-triangle" :size="28" />
      </div>
      <p class="plugin-page-error-title">无法打开插件</p>
      <p class="plugin-page-error-text">{{ errorText }}</p>
      <div class="plugin-page-actions">
        <el-button type="primary" @click="retry">重试</el-button>
        <el-button @click="goBack">返回设置</el-button>
      </div>
    </div>

    <iframe
      v-if="session && !errorText"
      ref="iframeEl"
      class="plugin-frame"
      :src="iframeSrc"
      title="应用插件"
      :sandbox="session.devBase ? 'allow-scripts allow-same-origin' : 'allow-scripts'"
      allow="autoplay; fullscreen; picture-in-picture"
      referrerpolicy="no-referrer"
      @load="onIframeLoad"
    />

    <!-- 原生视频区的占位层：只提供位置同步（固定挖空区，不随插件内容滚动）。 -->
    <div ref="embedStageEl" class="plugin-embed-stage" aria-hidden="true" />

    <PluginDanmaku
      v-if="pluginDanmaku"
      :danmaku-id="pluginDanmaku.id"
      :config="pluginDanmaku.config"
      :active="pluginOverlayActive"
    />

    <PluginPlayerControls
      v-if="pluginControls"
      :controls-id="pluginControls.id"
      :plugin-id="session ? session.pluginId || session.key : ''"
      :config="pluginControls.config"
      :active="pluginControlsActive"
      :fullscreen="pluginFullscreen"
      :activity-tick="pluginControlsTick"
      :pointer-tick="pluginControlsPointerTick"
      @action="handlePluginControlsAction"
      @controls-visible="onPluginControlsVisible"
    />

    <div v-if="overlayVisible" class="plugin-player-overlay" aria-label="插件播放器">
      <PlayerPane ref="playerPane" :title="playerTitle" :has-media="true" window-mode />
    </div>

    <Teleport to="body">
      <button
        v-if="overlayVisible"
        type="button"
        class="plugin-player-back"
        @click="stopFromOverlay"
      >
        返回插件
      </button>
    </Teleport>
  </div>
</template>

<style scoped>
.plugin-page {
  position: absolute;
  inset: 0;
  overflow: hidden;
  background: transparent;
}

.plugin-frame {
  position: relative;
  z-index: 1;
  display: block;
  width: 100%;
  height: 100%;
  border: 0;
  background: transparent;
}

.plugin-page-state {
  position: absolute;
  inset: 0;
  z-index: 4;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 12px;
  padding: 24px;
  background: var(--content-bg, var(--bg, var(--surface-card)));
  color: var(--text-regular);
  text-align: center;
}

.plugin-page-error-icon {
  display: grid;
  place-items: center;
  width: 52px;
  height: 52px;
  border-radius: 50%;
  background: var(--danger-weak, color-mix(in srgb, var(--danger) 14%, transparent));
  color: var(--danger);
}

.plugin-page-state p {
  margin: 0;
}

.plugin-page-error-title {
  font-size: 16px;
  font-weight: 600;
  color: var(--text-strong);
}

.plugin-page-error-text {
  max-width: 520px;
  font-size: 13px;
  line-height: 1.6;
  color: var(--text-muted);
  word-break: break-word;
}

.plugin-page-actions {
  display: flex;
  gap: 10px;
  margin-top: 4px;
}

.plugin-page-spinner {
  width: 26px;
  height: 26px;
  border: 2px solid var(--border, rgba(127, 127, 127, 0.25));
  border-top-color: var(--accent, #5b8cff);
  border-radius: 50%;
  animation: plugin-spin 0.9s linear infinite;
}

@keyframes plugin-spin {
  to {
    transform: rotate(360deg);
  }
}

.plugin-player-overlay {
  position: fixed;
  inset: 0;
  z-index: 130;
  background: #000;
}

/* 原生播放器的透明占位层：只提供尺寸与位置，画面由 mpv 通过视频洞绘制。 */
.plugin-embed-stage {
  position: fixed;
  left: 0;
  top: 0;
  width: 0;
  height: 0;
  z-index: 0;
  pointer-events: none;
}

.plugin-embed-snapshot {
  display: block;
  width: 100%;
  height: 100%;
  object-fit: contain;
  background: #000;
}

.plugin-player-back {
  position: fixed;
  top: 18px;
  left: 18px;
  z-index: 2147483001;
  display: inline-flex;
  align-items: center;
  height: 34px;
  padding: 0 14px;
  border: 1px solid rgba(255, 255, 255, 0.22);
  border-radius: 999px;
  background: rgba(16, 18, 24, 0.72);
  color: #fff;
  font-size: 13px;
  font-weight: 600;
  cursor: pointer;
  backdrop-filter: blur(12px);
  transition:
    background-color 0.16s ease,
    border-color 0.16s ease;
}

.plugin-player-back:hover {
  background: rgba(16, 18, 24, 0.9);
  border-color: rgba(255, 255, 255, 0.4);
}
</style>
