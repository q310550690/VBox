<!-- 详情页（frontend-design.md §6.2 改版）：上排封面 + 原版信息合并卡，下方整行选集
     - 播放默认回到**页内左上内嵌播放器**（PlayerPane 窗格，libmpv 原生子窗口 WebView2 下层挖洞），
       点击任意一集在窗格内直接播放；历史记录保留 upsert，离开页面时写回进度。
     - 播放器控制条上的「弹窗播放」按钮才把当前播放切到独立播放器窗口（views/player-window）：
       独立窗口用于解决 webview 挖洞定位不准 / HDR 无法播放的问题，保留不删。
     - 解析失败 / 取消 / 重试逻辑沿用原有进度面板；不伪造播放成功。 -->
<script setup lang="ts">
import { computed, markRaw, nextTick, onActivated, onBeforeUnmount, onDeactivated, onMounted, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { emit, listen } from '@tauri-apps/api/event'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { ElMessageBox } from 'element-plus'
import * as api from '@/api'
import SolarIcon from '@/components/SolarIcon.vue'
import PlayerPane from '@/components/PlayerPane.vue'
import DetailHero from './components/DetailHero.vue'
import DownloadDialog from './components/DownloadDialog.vue'
import EpisodeLines from '@/components/EpisodeLines.vue'
import EpisodeGrid from '@/components/EpisodeGrid.vue'
import EmptyState from '@/components/EmptyState.vue'
import ErrorState from '@/components/ErrorState.vue'
import PageScroll from '@/components/PageScroll.vue'
import ParseProgressPanel from '@/components/ParseProgressPanel.vue'
import { useParseProgress } from '@/composables/useParseProgress'
import { useConfigStore } from '@/store/config'
import { useDownloadsStore } from '@/store/downloads'
import { useFavoritesStore } from '@/store/favorites'
import { useHistoryStore } from '@/store/history'
import { useUiStore } from '@/store/ui'
import { clearResolveCache, getResolveCache, resolveCacheKey, setResolveCache } from '@/utils/resolveCache'
import { detectCatvodErrorCode } from '@/utils/catvodErrors'
import { detectMissingRuntime, promptMissingRuntime } from '@/utils/runtimePrompt'
import { lineLabelAt } from '@/utils/episodeLines'
import { evictDetailView } from '@/layouts/vodDetailCache'
import { isSameNavRoute, navReturnTarget } from '@/router/navMemory'
import type { DownloadFileInfo, Episode, PlayerState, VideoDetail } from '@/types'

defineOptions({ name: 'DetailView' })

const route = useRoute()
const router = useRouter()
const config = useConfigStore()
const downloads = useDownloadsStore()
const favorites = useFavoritesStore()
const history = useHistoryStore()
const ui = useUiStore()

/** 安全解码路由参数（key 可能含中文 / emoji） */
function safeDecode(value: unknown): string {
  const raw = typeof value === 'string' ? value : ''
  if (!raw) return ''
  try {
    return decodeURIComponent(raw)
  } catch {
    return raw
  }
}

const siteKey = computed(() => safeDecode(route.params.site))
const videoId = computed(() => safeDecode(route.params.id))
const siteName = computed(() => config.siteByKey(siteKey.value)?.name ?? siteKey.value)

const detail = ref<VideoDetail | null>(null)
const loading = ref(false)
const error = ref('')
const activeLine = ref(0)
const activeEp = ref(-1)
const resolving = ref(false)
/** 列表页经 history state 传来的分类名（仅用于元信息展示，不改路由 URL） */
const categoryName = ref('')

/* ---------------- 播放状态（独立播放器窗口） ---------------- */

/** 最近一次播放器状态快照（player-state 事件更新；离开页面写回历史进度用） */
const playerSnapshot = ref<PlayerState | null>(null)
/** player-state 监听解绑函数（onBeforeUnmount 调用） */
let unlistenPlayerState: (() => void) | null = null

/** 订阅播放器状态：进度写回、窗口播放错误回退都依赖它 */
function startPlayerStateListener() {
  if (unlistenPlayerState || !api.isTauri) return
  void listen<PlayerState>('player-state', (event) => {
    playerSnapshot.value = event.payload
    if (event.payload.status === 'error' && playingUrl.value) onPlayerError()
  }).then((unlisten) => {
    unlistenPlayerState = unlisten
  })
}

/** 播放器窗口 → 主窗口事件解绑函数（onBeforeUnmount 统一清理） */
let unlistenPlayerWindow: (() => void)[] = []

/** 订阅独立播放器窗口的反向事件：选集 / 重试 / 下载全部 */
function startPlayerWindowListeners() {
  if (unlistenPlayerWindow.length > 0 || !api.isTauri) return
  void listen<{ index?: number }>('player-window-episode', (event) => {
    const index = Number(event.payload?.index)
    if (!Number.isFinite(index) || index < 0) return
    const ep = episodes.value[index]
    if (ep) void playEpisode(ep, index)
  }).then((off) => unlistenPlayerWindow.push(off))
  void listen('player-window-retry', () => {
    onParseRetry()
  }).then((off) => unlistenPlayerWindow.push(off))
  // 独立窗口「下载全部」：主窗口打开下载线路/范围选择对话框
  void listen('player-window-download-all', () => {
    onDownloadAll()
  }).then((off) => unlistenPlayerWindow.push(off))
  // 独立窗口被收起（Alt+F4 / 收回内嵌按钮）：恢复详情页内嵌播放，并从收起时的进度续播。
  // 后端会保留主窗的 mpv 实例（挂起复用），这里只是重新 loadfile，不会重建播放器。
  void listen<{ positionSec?: number }>('player-window-closed', (event) => {
    poppedOut.value = false
    const url = playingUrl.value
    if (!url) return
    const start = Math.max(
      0,
      Number(event.payload?.positionSec) || playerSnapshot.value?.positionSec || 0,
    )
    void nextTick(() => {
      void playerPane.value?.open(url, playingHeaders.value, start, {
        forceDirect: playingOfflineCache.value,
        info: playerSaveInfo.value ?? undefined,
      })
    })
  }).then((off) => unlistenPlayerWindow.push(off))
}

/** 把解析失败原因同步给播放器窗口（窗口内展示错误态 + 重试按钮） */
function notifyPlayerWindowParseError(message: string) {
  if (!api.isTauri) return
  void emit('player-window-parse-error', { message })
}

/* ---------------- 页内内嵌播放器窗格（默认播放路径） ---------------- */

/** 内嵌播放器窗格组件实例（open/close/getState 由 defineExpose 暴露） */
const playerPane = ref<InstanceType<typeof PlayerPane> | null>(null)
/** 当前播放地址 / 标题 / 请求头（hasMedia 由 playingUrl 决定） */
const playingUrl = ref('')
const playingTitle = ref('')
const playingHeaders = ref<Record<string, string>>({})
/**
 * 当前播放的集坐标 + 起播时的影片元信息快照（写回历史用）。
 * 必须在起播瞬间把 siteKey/siteName/vodId/name 一起存下来：离开详情页时路由参数
 * 已经被切换到目标页面，再读 siteKey/siteName 会变成空串，导致写回的历史记录丢失
 * 站点信息（前端按「空站点记录不可打开」丢弃），表现为「历史进度不更新 / 不能续播」。
 */
const playing = ref<{
  gIndex: number
  epTitle: string
  index: number
  siteKey: string
  siteName: string
  line: string
  vodId: string
  name: string
  cover?: string
} | null>(null)
/** 当前播放集的保存信息（播放缓存 manifest / 导出 / 下载都按站点 + 线路计算落盘目录） */
const playerSaveInfo = computed<DownloadFileInfo | null>(() => {
  const p = playing.value
  if (!p) return null
  return {
    siteKey: p.siteKey,
    siteName: p.siteName,
    line: p.line,
    vodId: p.vodId,
    epIndex: p.gIndex,
    name: p.name,
    epTitle: p.epTitle,
    cover: p.cover,
  }
})

/** 解析失败的文案（无媒体时由播放器窗格展示 error 态 + 重试） */
const parseErrorText = ref('')
/** 本次起播是否复用了「解析结果 TTL 缓存」：播放报错时要清掉缓存并重新解析 */
const playingFromCache = ref(false)
/** 本次起播是否在播放已下载的本地成品（重试时重新判定本地/在线，而不是重开同一路径） */
const playingLocal = ref(false)
/** 本次起播是否是完整缓存生成的本地离线 m3u8（重开/弹窗时必须 forceDirect） */
const playingOfflineCache = ref(false)
/** 离线缓存播放失败后跳过一次缓存查询，直接走在线解析（避免反复打开坏缓存） */
const bypassCacheOnce = ref(false)
/** 复用缓存时对应的 cache key（失败回退时精确清理） */
const playingCacheKey = ref('')
/** 独立播放器窗口是否已弹出（「弹窗播放」按钮切换；离开页面时按需关闭） */
const poppedOut = ref(false)

let reqSeq = 0
/** 本地成品查询进行中（毫秒级；防止缓存查询窗口内的重复点击各发一次解析） */
let localLookupBusy = false

/* ---------------- 解析进度（parse-progress 事件 → 右上角胶囊弹出面板） ---------------- */

const {
  state: parseState,
  title: parseTitle,
  steps: parseSteps,
  elapsedMs: parseElapsedMs,
  stage: parseStage,
  errorMessage: parseError,
  begin: beginParse,
  finish: finishParse,
  cancel: cancelParseRun,
} = useParseProgress()

/** 解析进行中（running / cancelling）：右上角图标切换为旋转的刷新图标 */
const parseRunning = computed(
  () => parseState.value === 'running' || parseState.value === 'cancelling',
)
/** 解析过程浮层是否展开：点击右上角图标切换（解析不会自动弹出，仅图标转圈提示） */
const parsePanelOpen = ref(false)
/** 浮层实际可见：已经发生过解析（有状态/日志可看）且用户点击展开 */
const parsePanelVisible = computed(
  () => parsePanelOpen.value && parseState.value !== 'idle',
)
/** 右上角解析图标所在定位锚点（点击外部关闭浮层） */
const parseAnchor = ref<HTMLElement | null>(null)
/** 弹层宿主（Teleport 到 body，避免被 PageScroll 的 z-index 栈压在播放器 UI 浮层下面） */
const parsePanelHost = ref<HTMLElement | null>(null)
/** 弹层的 fixed 坐标：锚定在解析图标正下方、右边对齐图标右侧 */
const parsePopoverStyle = ref<Record<string, string>>({})

function updateParsePopoverPosition() {
  const anchor = parseAnchor.value
  if (!anchor) return
  const rect = anchor.getBoundingClientRect()
  parsePopoverStyle.value = {
    top: `${Math.round(rect.bottom + 12)}px`,
    right: `${Math.max(8, Math.round(window.innerWidth - rect.right))}px`,
  }
}

const parseToggleTitle = computed(() => {
  if (parseState.value === 'idle') return '解析过程（尚未解析）'
  const stateText = parseRunning.value
    ? parseState.value === 'cancelling'
      ? '正在取消解析…'
      : '正在解析…'
    : '解析过程'
  return parsePanelVisible.value ? `${stateText}（点击收起）` : `${stateText}（点击查看）`
})

function onDocumentPointerDown(event: PointerEvent) {
  if (!parsePanelOpen.value) return
  const anchor = parseAnchor.value
  const host = parsePanelHost.value
  const target = event.target
  if (anchor && target instanceof Node && anchor.contains(target)) return
  if (host && target instanceof Node && host.contains(target)) return
  parsePanelOpen.value = false
}

watch(parsePanelVisible, (visible) => {
  if (visible) void nextTick(updateParsePopoverPosition)
})

onMounted(() => {
  document.addEventListener('pointerdown', onDocumentPointerDown, true)
  window.addEventListener('resize', updateParsePopoverPosition)
})

onBeforeUnmount(() => {
  document.removeEventListener('pointerdown', onDocumentPointerDown, true)
  window.removeEventListener('resize', updateParsePopoverPosition)
})

/** 右上角「解析过程」图标：展开 / 收起浮层 */
function onToggleParseLog() {
  if (parseState.value === 'idle') return
  if (parsePanelOpen.value) {
    parsePanelOpen.value = false
    return
  }
  updateParsePopoverPosition()
  parsePanelOpen.value = true
}

/** 浮层内关闭按钮 / 点击外部 */
function closeParsePanel() {
  parsePanelOpen.value = false
}

/** 播放器窗格 opening 文案（解析中显示当前步骤；复用解析缓存时直接提示打开播放器） */
const paneLoadingText = computed(() => {
  if (!resolving.value) return ''
  if (playingFromCache.value) return '复用上次解析结果，正在打开播放器…'
  return `正在解析：${parseTitle.value || '等待后端返回'}`
})

/** 网盘未登录：解析失败后弹一次「去登录」引导（W13 错误联动；同一错误文案只弹一次） */
let panPromptedFor = ''
watch([parseState, parseError], ([state, message]) => {
  if (state !== 'error' || !message || message === panPromptedFor) return
  const needsLogin =
    detectCatvodErrorCode(message) === 'catvod.pan.cookie_required' ||
    /login_required|需要登录/.test(message)
  if (!needsLogin) return
  panPromptedFor = message
  void ElMessageBox.confirm('该资源需要登录网盘账号才能播放。是否现在去登录？', '需要登录网盘', {
    confirmButtonText: '去登录',
    cancelButtonText: '稍后',
    type: 'warning',
  })
    .then(() => router.push({ path: '/cloud', query: { accounts: '1' } }))
    .catch(() => undefined)
})

/** 最近一次发起解析的集：面板「重试」用它重新解析同一集 */
const lastAttempt = ref<{ ep: Episode; index: number } | null>(null)
/** 用户是否点过「取消解析」：仅用于把收尾提示从「失败」改成「已取消」 */
const cancelRequested = ref(false)

/** 面板「取消解析」：尽力而为，最终结果仍以 resolve/sniff 返回为准 */
function onParseCancel() {
  cancelRequested.value = true
  void cancelParseRun()
}

/** 面板「重试」：重新发起同一集的解析（resolving 守卫已复位） */
function onParseRetry() {
  const attempt = lastAttempt.value
  if (!attempt) return
  void playEpisode(attempt.ep, attempt.index)
}

function readCategoryState() {
  const state = window.history.state as Record<string, unknown> | null
  const value = state?.vodCategory
  categoryName.value = typeof value === 'string' ? value : ''
}

/** 只保留有内容的线路（后端可能返回空线路组） */
const lines = computed(() => (detail.value?.episodes ?? []).filter((g) => g.items.length > 0))
const currentLine = computed(() => lines.value[activeLine.value])
const episodes = computed<Episode[]>(() => currentLine.value?.items ?? [])
const hasEpisodes = computed(() => lines.value.length > 0)

/** 跨线路的全局集序号（0 起始），历史记录 epIndex 用该值 */
function globalEpisodeIndex(lineIndex: number, index: number): number {
  let offset = 0
  for (let i = 0; i < lineIndex; i += 1) offset += lines.value[i]?.items.length ?? 0
  return offset + index
}

/** 按全局集序号定位到具体线路 + 集（历史记录跳转用） */
function locateEpisode(gIndex: number): { line: number; index: number; ep: Episode } | null {
  for (let line = 0; line < lines.value.length; line += 1) {
    const items = lines.value[line]?.items ?? []
    const offset = globalEpisodeIndex(line, 0)
    if (gIndex >= offset && gIndex < offset + items.length) {
      return { line, index: gIndex - offset, ep: items[gIndex - offset] }
    }
  }
  return null
}

/* ---------------- 自动起播：历史 query 优先，否则第一条线路第一集 ---------------- */

/** ?ep=全局集序号&t=已看秒数（由历史记录页带上） */
function resumeQueryTarget(): { gIndex: number; startSec: number } | null {
  const epRaw = route.query.ep
  if (typeof epRaw !== 'string' || epRaw.trim() === '') return null
  const gIndex = Number(epRaw)
  if (!Number.isFinite(gIndex) || gIndex < 0) return null
  const tRaw = route.query.t
  const t = typeof tRaw === 'string' ? Number(tRaw) : 0
  return {
    gIndex: Math.floor(gIndex),
    startSec: Number.isFinite(t) && t > 5 ? Math.floor(t) : 0,
  }
}

// 同一个 DetailView 会被点播/历史/收藏三个布局各自 KeepAlive 缓存；记录本实例
// 创建时的详情路由名：只有当前路由仍属于本实例时才允许加载详情 / 自动起播，
// 否则多个缓存实例会同时 loadDetail 并各自自动起播，并发开出多个播放器窗口。
const DETAIL_ROUTE_NAMES = new Set(['vod-detail', 'history-detail', 'favorites-detail'])
const detailRouteName = String(route.name ?? '')
const isOwnDetailRoute = () => String(route.name) === detailRouteName

/** 同一次进入（同一影片）只自动起播一次（query 清理 / 刷新详情 / 重渲染都不重复） */
let autoStartedKey = ''

/**
 * 详情加载完成且有可用选集后自动起播一次：
 * - 有历史 query 且能定位到全局集序号 → 选中该集并带进度起播；
 * - 无 query / 定位失败（集数越界）→ 自动选中第一条线路第一集起播；
 * - 换影片（路由参数变化）后 key 不同，允许再次自动起播；刷新按钮加载同一影片不重复。
 */
watch(
  () => [detail.value?.id, loading.value, hasEpisodes.value] as const,
  async () => {
    // 只有当前路由属于本实例时才自动起播（其它布局缓存的 DetailView 不响应）
    if (!isOwnDetailRoute()) return
    const target = detail.value
    if (!target?.id || loading.value || !hasEpisodes.value) return
    const mediaKey = `${siteKey.value}/${target.id || videoId.value}`
    if (autoStartedKey === mediaKey) return
    autoStartedKey = mediaKey
    // 历史 query：起播前清掉 ep/t，避免返回详情页 / 刷新时重复自动播放
    const resume = resumeQueryTarget()
    if (resume) void router.replace({ query: { ...route.query, ep: undefined, t: undefined } })
    const found = resume ? locateEpisode(resume.gIndex) : null
    if (found && resume) {
      activeLine.value = found.line
      activeEp.value = found.index
      await nextTick()
      await playEpisode(found.ep, found.index, resume.startSec)
      return
    }
    // 无历史 query 或定位失败：回退第一条线路第一集
    const first = lines.value[0]?.items[0]
    if (!first) return
    activeLine.value = 0
    activeEp.value = 0
    await nextTick()
    await playEpisode(first, 0)
  },
)

/* ---------------- 详情加载 ---------------- */

/** 上一次加载的影片 key：路由参数变化时先复位正在播放的媒体 */
let lastMediaKey = ''

/** 关掉独立播放器窗口并复位播放相关状态 */
function resetPlayback() {
  // 独立窗口若弹出过则关掉（未弹出时调用也安全：窗口不存在直接跳过）
  void api.playerWindowClose()
  poppedOut.value = false
  // 页内窗格同步停播（pane.close = playerClose，幂等）
  const pane = playerPane.value
  if (pane) void pane.close()
  playingUrl.value = ''
  playingTitle.value = ''
  playingHeaders.value = {}
  playing.value = null
  playingFromCache.value = false
  playingLocal.value = false
  playingOfflineCache.value = false
  bypassCacheOnce.value = false
  playingCacheKey.value = ''
  parseErrorText.value = ''
}

async function loadDetail() {
  if (!siteKey.value || !videoId.value) {
    detail.value = null
    loading.value = false
    error.value = '缺少站点或资源参数，无法加载详情'
    return
  }
  const mediaKey = `${siteKey.value}/${videoId.value}`
  if (mediaKey !== lastMediaKey) {
    // 同一组件内直接切换影片（不走路由卸载）时也要先写回上一部的进度
    if (lastMediaKey) writebackProgress()
    resetPlayback()
    lastMediaKey = mediaKey
  }
  const seq = ++reqSeq
  loading.value = true
  error.value = ''
  detail.value = null
  activeLine.value = 0
  activeEp.value = -1
  try {
    const res = await api.getDetail(siteKey.value, videoId.value)
    if (seq !== reqSeq) return
    if (!res || !res.id) {
      error.value = '详情为空：后端未返回有效数据'
      return
    }
    detail.value = markRaw(res)
  } catch (e) {
    if (seq !== reqSeq) return
    const message = api.formatError(e)
    error.value = message
    const missing = detectMissingRuntime(message)
    if (missing) {
      void promptMissingRuntime(missing, {
        reason: message,
        onInstalled: () => loadDetail(),
      })
    }
  } finally {
    if (seq === reqSeq) loading.value = false
  }
}

watch(
  () => [
    siteKey.value,
    videoId.value,
    config.initialized,
    config.activeSiteKey('vod'),
  ] as const,
  () => {
    // 同一个 DetailView 被三个布局各自缓存：非本实例所属的详情路由一律不响应，
    // 否则缓存实例会各自 loadDetail → 自动起播 → 并发开出多个播放器窗口
    if (!isOwnDetailRoute()) return
    // 离开详情页时 route.params 会先变空，不能把已有的详情清掉
    if (!config.initialized || !siteKey.value || !videoId.value) return
    // 从搜索/设置切回同一部影片时复用 KeepAlive 中的详情，避免重新加载
    const mediaKey = `${siteKey.value}/${videoId.value}`
    if (detail.value?.id && lastMediaKey === mediaKey) return
    readCategoryState()
    void loadDetail()
  },
  { immediate: true },
)

/** 播放中定时写回进度的间隔：直接关窗 / 崩溃时 onBeforeUnmount 不一定触发，最多丢 15s */
const PROGRESS_WRITEBACK_MS = 15_000
let progressTimer: number | null = null

/** 播放进度定时器可被激活/停用复用：详情页所在的一级布局会被 KeepAlive 缓存 */
function startProgressTimer() {
  if (progressTimer !== null) return
  progressTimer = window.setInterval(() => {
    if (playing.value) writebackProgress()
  }, PROGRESS_WRITEBACK_MS)
}

function stopProgressTimer() {
  if (progressTimer === null) return
  window.clearInterval(progressTimer)
  progressTimer = null
}

onMounted(() => {
  // 滚动位置由 default 布局按路由（fullPath）统一记住/恢复；详情页首次进入自然在顶部
  readCategoryState()
  // 历史进度用于「继续观看」起播位置；未初始化时补一次加载
  if (!history.initialized) void history.load()
  // 收藏列表用于「已收藏」按钮状态；未初始化时补一次加载
  if (!favorites.initialized) void favorites.load()
  // 播放中定时落一次进度：避免用户直接关窗口时历史进度丢失
  startProgressTimer()
  startPlayerStateListener()
  startPlayerWindowListeners()
  window.addEventListener('beforeunload', writebackProgress)
})

// 一级布局被 KeepAlive 缓存：切走时停掉播放/定时器，回来时不保留后台播放
onDeactivated(() => {
  writebackProgress()
  stopProgressTimer()
  resetPlayback()
})

onActivated(() => {
  if (isOwnDetailRoute()) startProgressTimer()
})

/**
 * 外层布局被默认布局 KeepAlive 缓存时，子组件不会触发 onDeactivated；
 * 这里直接监听路由，离开详情页（切设置/历史/搜索）就停播并复位，避免后台继续播放。
 * 回到详情页时重新启动进度定时器（此时 onActivated 也不一定触发）。
 */
watch(
  () => route.fullPath,
  () => {
    if (isOwnDetailRoute() && DETAIL_ROUTE_NAMES.has(detailRouteName)) {
      startProgressTimer()
      return
    }
    writebackProgress()
    stopProgressTimer()
    resetPlayback()
  },
  // 同步执行：路由参数一变就先停播，避免布局被 KeepAlive 移走后再 close 时播放器已不可用
  { flush: 'sync' },
)

onBeforeUnmount(() => {
  writebackProgress()
  stopProgressTimer()
  resetPlayback()
  window.removeEventListener('beforeunload', writebackProgress)
  unlistenPlayerState?.()
  unlistenPlayerState = null
  for (const off of unlistenPlayerWindow.splice(0)) {
    try {
      off()
    } catch {
      // 解绑失败不影响页面卸载
    }
  }
})

/* ---------------- 交互 ---------------- */

function onLineSelect(index: number) {
  if (index === activeLine.value) return
  activeLine.value = index
  activeEp.value = -1
}

/** 从历史记录取起播位置（仅同一影片同一集，且进度有效时） */
function resumeStartSec(gIndex: number): number {
  const item = history.items.find(
    (it) =>
      it.siteKey === siteKey.value &&
      it.id === (detail.value?.id || videoId.value) &&
      it.epIndex === gIndex,
  )
  if (!item) return 0
  const pos = item.positionSec || 0
  if (pos <= 5) return 0
  if (item.durationSec > 0 && pos >= item.durationSec - 10) return 0
  return Math.floor(pos)
}

/**
 * 写回当前播放进度到历史（离开页面 / 切换影片时调用）。
 * 注意：一律使用 playing 里的元信息快照，不能在离开时再读 siteKey/siteName ——
 * 此时路由已切到目标页面，route.params 为空，会写出「空站点」记录而被历史列表丢弃。
 */
function writebackProgress() {
  const played = playing.value
  const paneState = playerSnapshot.value
  if (!played || !paneState || !paneState.url) return
  const positionSec = Math.round(paneState.positionSec || 0)
  if (positionSec <= 0) return
  void history.upsert({
    siteKey: played.siteKey,
    siteName: played.siteName,
    id: played.vodId,
    name: played.name,
    cover: played.cover,
    epIndex: played.gIndex,
    epTitle: played.epTitle,
    positionSec,
    durationSec: Math.round(paneState.durationSec || 0),
    updatedAt: Date.now(),
  })
}

/**
 * 该集是否已有可用的本地成品（下载 / 边看边存导出）。
 * 后端校验「completed 且文件仍存在」；命中返回绝对路径，供直接本地播放，
 * 避免已下载的集从历史记录点进来又走一遍在线解析 + HLS 缓存。
 */
function downloadInfoFor(
  target: VideoDetail,
  gIndex: number,
  epTitle: string,
  line: string,
): DownloadFileInfo {
  return {
    siteKey: siteKey.value,
    siteName: siteName.value,
    line,
    vodId: target.id || videoId.value,
    epIndex: gIndex,
    name: target.name,
    epTitle,
    cover: target.cover ?? undefined,
  }
}

async function findLocalPlaybackFile(info: DownloadFileInfo): Promise<string | null> {
  try {
    const task = await api.downloadLocalFile(info)
    return task?.filePath || null
  } catch {
    return null
  }
}

/**
 * 独立播放器窗口需要的完整播放上下文：剧名 / 集名 / 全部选集 / 当前集 / 封面 / 播放缓存信息。
 * 窗口内不再回主窗查询；切集通过 player-window-episode 事件回到本页解析。
 */
function playerWindowContext(epTitle: string, index: number) {
  return {
    seriesName: detail.value?.name || videoId.value,
    episodeLabel: epTitle,
    episodes: episodes.value.map((it) => ({ title: it.title, url: it.url })),
    activeEpisode: index,
    cover: detail.value?.cover ?? undefined,
    // 写入播放缓存 manifest：缓存页 / 离线播放 / 历史优先命中都依赖它
    mediaInfo: playerSaveInfo.value ?? undefined,
  }
}

/**
 * 「弹窗播放」：把当前这一集从内嵌播放器切到独立播放器窗口。
 * 独立窗口只为解决 WebView 挖洞的定位 / HDR 问题——默认仍走页内内嵌播放，
 * 点了本按钮（或窗口内后续切集）才走 playerWindowOpen。
 */
async function onPopOutWindow() {
  const url = playingUrl.value
  if (!url) {
    ui.notify('请先播放一集，再弹出独立窗口', 'info')
    return
  }
  const played = playing.value
  const startSec = Math.round(playerSnapshot.value?.positionSec || 0)
  const originRect = await stageOriginRect()
  try {
    // 先标记弹出：后续切集 / 重试走 playerWindowOpen，保持在独立窗口内
    poppedOut.value = true
    await api.playerWindowOpen({
      url,
      headers: playingHeaders.value,
      startSec,
      title: playingTitle.value,
      originRect,
      forceDirect: playingOfflineCache.value,
      // 默认「小窗播放」：独立无边框、置顶、右下角；需要大窗时在播放器里点「放大」。
      stageMode: 'pip',
      ...(played ? playerWindowContext(played.epTitle, played.index) : {}),
    })
    ui.notify('已在独立小窗播放', 'success')
  } catch (e) {
    poppedOut.value = false
    ui.notify('打开独立播放器窗口失败：' + api.formatError(e), 'error')
  }
}

/**
 * 当前内嵌窗格在**屏幕物理像素**里的矩形：独立窗口会先出现在这里，
 * 首帧就绪后再动画到目标形态，用户看到的是「视频长成一个窗口」而不是黑屏等待。
 */
async function stageOriginRect(): Promise<{ x: number; y: number; width: number; height: number } | undefined> {
  if (!api.isTauri) return undefined
  const el = document.querySelector<HTMLElement>('.player-pane .player-stage')
  if (!el) return undefined
  try {
    const rect = el.getBoundingClientRect()
    if (rect.width < 2 || rect.height < 2) return undefined
    const win = getCurrentWindow()
    const [pos, scale] = await Promise.all([win.outerPosition(), win.scaleFactor()])
    return {
      x: pos.x + Math.round(rect.left * scale),
      y: pos.y + Math.round(rect.top * scale),
      width: Math.max(1, Math.round(rect.width * scale)),
      height: Math.max(1, Math.round(rect.height * scale)),
    }
  } catch {
    return undefined
  }
}

/** 内嵌窗格上的「收回内嵌」：与关闭独立窗口同一条链路（后端会带回进度）。 */
function onRecallFromStage() {
  void api.playerWindowClose()
}

/**
 * 点击集：解析直链（resolve + 需要时 sniff）→ 记录历史 → 直接在内嵌播放器窗格播放。
 * 解析/抓包全程通过 parse-progress 事件推进右上角胶囊里的解析过程浮层；requestId 在 invoke 之前生成，
 * 保证后端第一批事件不丢。解析失败保留解析日志（含重试），不伪造播放成功。
 */
async function playEpisode(
  ep: Episode,
  index: number,
  startOverride?: number,
  fallbackUsed = false,
) {
  const target = detail.value
  if (!target || resolving.value) return
  activeEp.value = index
  /** 解析失败后要自动切换的线路（finally 后重试，避免 resolving 守卫拦截） */
  let fallback: { line: number; index: number; ep: Episode } | null = null

  const gIndex = globalEpisodeIndex(activeLine.value, index)
  const epTitle = ep.title || `第${index + 1}集`
  const line = lineLabelAt(lines.value, activeLine.value)
  const startSec = startOverride ?? resumeStartSec(gIndex)

  // 0) 该集已有本地成品（下载 / 边看边存）：直接播本地文件，跳过在线解析与 HLS 缓存。
  //    历史续播点进来时尤其重要：已下载的集不应再走一遍 resolve + 新缓存。
  if (localLookupBusy) return
  localLookupBusy = true
  const downloadInfo = downloadInfoFor(target, gIndex, epTitle, line)
  let localPath: string | null = null
  let cachedOfflineUrl: string | null = null
  try {
    // bypassCacheOnce：上一轮本地成品 / 离线缓存播放报错后，本次跳过两者直接走在线解析，
    // 避免坏文件或坏缓存反复重开形成死循环。
    if (!bypassCacheOnce.value) {
      localPath = await findLocalPlaybackFile(downloadInfo)
      // 本地成品没有时，优先查播放缓存；完整缓存直接走离线 m3u8。
      // 不完整时让正常解析路径去建 HLS 会话（缺的分片再补），不在这里强行打开。
      if (!localPath) {
        try {
          const cached = await api.playbackCacheLookup(downloadInfo)
          if (cached?.offline) cachedOfflineUrl = cached.url
        } catch {
          // 缓存查询失败不影响在线播放
        }
      }
    }
    bypassCacheOnce.value = false
  } finally {
    localLookupBusy = false
  }
  if (localPath || cachedOfflineUrl) {
    // 本地成品也走本地 HTTP（/file + Range）：moov 在尾部的 MP4 能快速起播/拖动。
    // 本地服务不可用时退回绝对路径，保证仍能播放；离线缓存 URL 已经是本地 HTTP，直接用。
    const localMedia =
      cachedOfflineUrl ??
      (localPath ? await api.localMediaUrl(localPath).catch(() => localPath) : '')
    lastAttempt.value = { ep, index }
    cancelRequested.value = false
    parseErrorText.value = ''
    playingFromCache.value = false
    playingCacheKey.value = ''
    playingLocal.value = Boolean(localPath)
    // 本地文件（尤其是 m3u8）也直接交给 mpv，不再包一层 HLS 代理。
    playingOfflineCache.value = Boolean(cachedOfflineUrl || localPath)
    playingUrl.value = localMedia
    playingHeaders.value = {}
    playingTitle.value = epTitle
    playing.value = {
      gIndex,
      epTitle,
      index,
      siteKey: siteKey.value,
      siteName: siteName.value,
      line,
      vodId: target.id || videoId.value,
      name: target.name,
      cover: target.cover ?? undefined,
    }
    await history.upsert({
      siteKey: siteKey.value,
      siteName: siteName.value,
      id: target.id || videoId.value,
      name: target.name,
      cover: target.cover ?? undefined,
      epIndex: gIndex,
      epTitle,
      positionSec: startSec,
      durationSec: 0,
      updatedAt: Date.now(),
    })
    await nextTick()
    try {
      if (poppedOut.value) {
        // 已弹出独立窗口：继续在窗口里播
        await api.playerWindowOpen({
          url: localMedia,
          startSec,
          title: target.name,
          forceDirect: playingOfflineCache.value,
          ...playerWindowContext(epTitle, index),
        })
      } else {
        // 默认：页内左上内嵌窗格直接播放
        await playerPane.value?.open(localMedia, {}, startSec, {
          info: downloadInfo,
          forceDirect: playingOfflineCache.value,
        })
      }
      ui.notify(
        cachedOfflineUrl
          ? `播放缓存内容：${epTitle}`
          : `播放本地已下载文件：${epTitle}`,
        'success',
      )
      return
    } catch (openError) {
      // 本地文件/缓存打不开（被删 / 损坏 / 编码不支持）：回退在线解析，不影响观看
      playingLocal.value = false
      playingOfflineCache.value = false
      ui.notify('本地文件播放失败，改为在线解析：' + api.formatError(openError), 'warning')
    }
  }

  if (!ep?.url) {
    ui.notify('该集缺少播放地址，无法解析', 'warning')
    return
  }

  const cacheKey = resolveCacheKey({
    siteKey: siteKey.value,
    vodId: target.id || videoId.value,
    line: currentLine.value?.group ?? '',
    epIndex: gIndex,
    parseName: 'auto',
    epUrl: ep.url,
  })
  lastAttempt.value = { ep, index }
  cancelRequested.value = false
  resolving.value = true
  parseErrorText.value = ''
  playingFromCache.value = false
  playingCacheKey.value = ''
  playingOfflineCache.value = false
  playingLocal.value = false
  try {
    // 解析结果 TTL 缓存：同一集 30 分钟内再次进入直接复用上次的直链 + 请求头，跳过 resolve/抓包
    const cached = getResolveCache(cacheKey)
    let playUrl = ''
    let headers: Record<string, string> = {}
    let usedCache = false
    if (cached) {
      playUrl = cached.url
      headers = cached.headers
      usedCache = true
      playingFromCache.value = true
      playingCacheKey.value = cacheKey
    } else {
      // begin() 必须在真正 invoke 之前：否则后端最先发出的进度事件会被过滤掉
      const requestId = beginParse({ title: ep.title || `第${index + 1}集` })
      const first = await api.resolveSource({
        site: siteKey.value,
        flag: currentLine.value?.group,
        url: ep.url,
        id: target.id || videoId.value,
        requestId,
      })

      // 后端标记 sniff=true：交给桌面端 WebView 抓包拿真实直链
      playUrl = first.url
      headers = first.headers ?? {}
      if (first.sniff) {
        const sniffedResult = await api.sniff({
          url: first.url,
          headers: first.headers,
          click: config.siteByKey(siteKey.value)?.click || undefined,
          // 同一次解析沿用同一个 requestId，进度事件才能继续落到本面板
          requestId,
        })
        playUrl = sniffedResult.url || first.url
        headers = sniffedResult.headers ?? headers
      }

      if (!playUrl) {
        const message = '解析完成但未返回播放地址'
        parseErrorText.value = message
        finishParse('error', message)
        ui.notify(message, 'warning')
        return
      }

      finishParse('success')

      // 记住这次解析结果（含抓包后的最终地址 + 请求头）：TTL 内同集直接复用，失败时清掉重解析
      setResolveCache(cacheKey, playUrl, headers)
    }

        playingUrl.value = playUrl
    playingHeaders.value = headers
    playingTitle.value = epTitle
    playing.value = {
      gIndex,
      epTitle,
      index,
      // 快照：离开页面时路由已切走，siteKey/siteName 会变空，写回历史必须用这份值
      siteKey: siteKey.value,
      siteName: siteName.value,
      line,
      vodId: target.id || videoId.value,
      name: target.name,
      cover: target.cover ?? undefined,
    }

    await history.upsert({
      siteKey: siteKey.value,
      siteName: siteName.value,
      id: target.id || videoId.value,
      name: target.name,
      cover: target.cover ?? undefined,
      epIndex: gIndex,
      epTitle,
      positionSec: startSec,
      durationSec: 0,
      updatedAt: Date.now(),
    })

    // 详情页内直接播放（不再 router.push 到 /player）；后端会 replace 当前媒体
    await nextTick()
    try {
      if (poppedOut.value) {
        // 已弹出独立窗口：继续在窗口里播
        await api.playerWindowOpen({
          url: playUrl,
          headers,
          startSec,
          title: target.name,
          ...playerWindowContext(epTitle, index),
        })
      } else {
        // 默认：页内左上内嵌窗格直接播放
        await playerPane.value?.open(playUrl, headers, startSec)
      }
    } catch (openError) {
      // 复用的缓存地址可能已过期 / 被防盗链拒绝：清掉该条，等 resolving 复位后再重新解析一次
      if (!usedCache) throw openError
      clearResolveCache(cacheKey)
      playingFromCache.value = false
      playingCacheKey.value = ''
      ui.notify('缓存地址已失效，正在重新解析…', 'info')
      window.setTimeout(() => {
        void playEpisode(ep, index, startOverride, fallbackUsed)
      }, 0)
      return
    }
  } catch (e) {
    // 失败既 notify 又保留面板（面板里是完整解析日志，方便排障）
    const message = api.formatError(e)
    parseErrorText.value = message
    finishParse('error', message)
    notifyPlayerWindowParseError(message)
    if (cancelRequested.value) {
      ui.notify('已取消解析', 'info')
    } else {
      const missing = detectMissingRuntime(message)
      if (missing) {
        void promptMissingRuntime(missing, {
          reason: message,
          onInstalled: () => playEpisode(ep, index, startOverride, fallbackUsed),
        })
      } else {
        ui.notify('解析失败：' + message, 'error')
        // 记录当前线路失败（源健康度），并准备自动换线路重试一次
        const lineKey = config.enabled || config.loaded?.activeLine || ''
        if (lineKey) {
          void api.sourceHealthRecord('line', lineKey, config.activeLineName, false, message)
        }
        if (!fallbackUsed) fallback = pickFallbackLine(index, ep.title)
      }
    }
  } finally {
    resolving.value = false
  }
  if (fallback) {
    const lineName = lines.value[fallback.line]?.group || `线路 ${fallback.line + 1}`
    ui.notify(`当前线路解析失败，已自动切换到「${lineName}」重试`, 'warning')
    activeLine.value = fallback.line
    void playEpisode(fallback.ep, fallback.index, startOverride, true)
  }
}

/**
 * 解析失败后的备用线路：优先同集下标，退化到同集标题；仅取第一条有播放地址的线路。
 * 返回 null 表示没有其它可用线路（保持原失败提示）。
 */
function pickFallbackLine(
  index: number,
  title: string,
): { line: number; index: number; ep: Episode } | null {
  const current = activeLine.value
  for (let line = 0; line < lines.value.length; line += 1) {
    if (line === current) continue
    const items = lines.value[line]?.items ?? []
    if (!items.length) continue
    const same = items[index] ?? items.find((item) => (item.title || '') === (title || ''))
    if (!same?.url) continue
    return { line, index: items.indexOf(same), ep: same }
  }
  return null
}

/** EpisodeGrid 的 play 事件（ep + 当前线路内下标） */
function onEpisodePlay(ep: Episode, index: number) {
  void playEpisode(ep, index)
}

/** 换源：带片名回搜索页（compact 模式）重新搜全部站点，让用户选其它源 */
function findOtherSources() {
  const name = detail.value?.name?.trim()
  if (!name) return
  void router.push({ path: '/vod/search', query: { q: name, mode: 'compact' } })
}

/* ---------------- 收藏 ---------------- */

/** 收藏操作进行中（按钮 loading，避免重复提交） */
const favoriteLoading = ref(false)

/** 当前影片是否已收藏（详情加载前用路由 id 兜底，加载后以详情 id 为准） */
const favorited = computed(() => favorites.isFavorite(siteKey.value, detail.value?.id || videoId.value))

/** 收藏 / 取消收藏：成功后同步 store 列表并提示 */
async function onToggleFavorite() {
  const target = detail.value
  if (!target || favoriteLoading.value) return
  favoriteLoading.value = true
  try {
    const nowFavorited = await favorites.toggle({
      siteKey: siteKey.value,
      siteName: siteName.value,
      vodId: target.id || videoId.value,
      name: target.name,
      cover: target.cover ?? undefined,
      year: target.year ?? undefined,
      area: target.area ?? undefined,
      remark: target.desc ? target.desc.slice(0, 100) : undefined,
      createdAt: Date.now(),
    })
    ui.notify(nowFavorited ? '已收藏' : '已取消收藏', 'success')
  } catch (e) {
    ui.notify('收藏操作失败：' + api.formatError(e), 'error')
  } finally {
    favoriteLoading.value = false
  }
}

/* ---------------- 下载：解析直链 → 交给 Rust 下载引擎 ---------------- */

/** 「下载」/「下载全部」按钮 loading（互斥，避免同时大量解析） */
const downloading = ref(false)
const downloadingAll = ref(false)
/** 下载线路/范围选择对话框 */
const downloadDialogOpen = ref(false)
const downloadDialogDefaultScope = ref<'current' | 'all'>('current')
/** 当前播放/选中集在当前线路内的下标（对话框「当前集」默认目标） */
const downloadActiveIndex = computed(() => {
  const played = playing.value?.index ?? -1
  if (played >= 0) return played
  return Math.max(activeEp.value, 0)
})

/**
 * 静默解析一集直链（resolve + 按需 sniff）。
 * 使用独立 requestId、不占用播放解析状态（resolving / 进度面板）：
 * 下载不应打断正在播放或正在解析的剧集。
 */
async function resolveForDownload(
  ep: Episode,
  index: number,
  lineIndex = activeLine.value,
): Promise<{ url: string; headers: Record<string, string> }> {
  const target = detail.value
  if (!target) throw new Error('详情尚未加载')
  if (!ep?.url) throw new Error('该集缺少播放地址')
  // 独立 requestId：进度事件不会串到播放解析面板
  const requestId = `dl-${Date.now().toString(36)}-${lineIndex}-${index}`
  const first = await api.resolveSource({
    site: siteKey.value,
    flag: lines.value[lineIndex]?.group,
    url: ep.url,
    id: target.id || videoId.value,
    requestId,
  })
  let url = first.url
  let headers = first.headers ?? {}
  if (first.sniff) {
    const sniffed = await api.sniff({
      url: first.url,
      headers: first.headers,
      click: config.siteByKey(siteKey.value)?.click || undefined,
      requestId,
    })
    url = sniffed.url || first.url
    headers = sniffed.headers ?? headers
  }
  if (!url) throw new Error('解析完成但未返回直链')
  return { url, headers }
}

/** 打开「选择下载线路」对话框：线路通常对应不同清晰度/速度 */
function openDownloadDialog(scope: 'current' | 'all') {
  if (downloading.value || downloadingAll.value) return
  if (!detail.value || !lines.value.length) {
    ui.notify('该资源暂无可下载的选集', 'warning')
    return
  }
  downloadDialogDefaultScope.value = scope
  downloadDialogOpen.value = true
}

/** 「下载」：先选线路，再解析当前集加入队列 */
function onDownload() {
  openDownloadDialog('current')
}

/** 「下载全部」：先选线路，再解析该线路全部选集加入队列 */
function onDownloadAll() {
  openDownloadDialog('all')
}

/** 下载对话框确认：按选中的线路 + 范围解析并入队 */
async function onDownloadConfirm(payload: { lineIndex: number; scope: 'current' | 'all' }) {
  const target = detail.value
  const group = lines.value[payload.lineIndex]
  if (!target || !group || !group.items.length) {
    ui.notify('该线路暂无可下载的选集', 'warning')
    return
  }
  const lineIndex = payload.lineIndex
  const line = lineLabelAt(lines.value, lineIndex)

  if (payload.scope === 'current') {
    downloading.value = true
    try {
      const index = Math.min(Math.max(downloadActiveIndex.value, 0), group.items.length - 1)
      const ep = group.items[index]
      const { url, headers } = await resolveForDownload(ep, index, lineIndex)
      const epTitle = ep.title || `第${index + 1}集`
      await downloads.start({
        siteKey: siteKey.value,
        siteName: siteName.value,
        line,
        vodId: target.id || videoId.value,
        epIndex: globalEpisodeIndex(lineIndex, index),
        name: target.name,
        epTitle,
        cover: target.cover ?? undefined,
        url,
        headers,
      })
      ui.notify(`已加入下载队列：${epTitle}`, 'success')
      downloadDialogOpen.value = false
    } catch (e) {
      const message = api.formatError(e)
      const missing = detectMissingRuntime(message)
      if (missing) {
        void promptMissingRuntime(missing, {
          reason: message,
          onInstalled: () => onDownloadConfirm(payload),
        })
      } else {
        ui.notify('加入下载失败：' + message, 'error')
      }
    } finally {
      downloading.value = false
    }
    return
  }

  // 本线路全部：串行解析，单集失败继续并汇总
  const list = [...group.items]
  downloadingAll.value = true
  let added = 0
  let failed = 0
  let missingRuntime: ReturnType<typeof detectMissingRuntime> = null
  let missingMessage = ''
  ui.notify(`正在解析并加入 ${list.length} 集下载任务…`, 'info')
  try {
    for (let i = 0; i < list.length; i += 1) {
      const ep = list[i]
      try {
        const { url, headers } = await resolveForDownload(ep, i, lineIndex)
        const epTitle = ep.title || `第${i + 1}集`
        await downloads.start({
          siteKey: siteKey.value,
          siteName: siteName.value,
          line,
          vodId: target.id || videoId.value,
          epIndex: globalEpisodeIndex(lineIndex, i),
          name: target.name,
          epTitle,
          cover: target.cover ?? undefined,
          url,
          headers,
        })
        added += 1
      } catch (e) {
        // 单集失败不影响后续；最终统一汇总提示
        failed += 1
        if (!missingRuntime) {
          const message = api.formatError(e)
          const detected = detectMissingRuntime(message)
          if (detected) {
            missingRuntime = detected
            missingMessage = message
          }
        }
      }
    }
  } finally {
    downloadingAll.value = false
    downloadDialogOpen.value = false
  }
  if (missingRuntime) {
    void promptMissingRuntime(missingRuntime, {
      reason: missingMessage,
      onInstalled: () => onDownloadConfirm({ lineIndex, scope: 'all' }),
    })
    return
  }
  if (added > 0 && failed > 0) {
    ui.notify(`已加入 ${added} 个下载任务，${failed} 集解析失败`, 'warning')
  } else if (added > 0) {
    ui.notify(`已加入 ${added} 个下载任务`, 'success')
  } else {
    ui.notify(`全部 ${failed} 集解析失败，未加入下载任务`, 'error')
  }
}

/** 播放器「选集」弹层：按线路内下标播放 */
function playEpisodeAt(index: number) {
  const ep = episodes.value[index]
  if (ep) void playEpisode(ep, index)
}

/** 播放器「上一集」 */
function playPrevEpisode() {
  const index = playing.value?.index ?? -1
  if (index > 0) playEpisodeAt(index - 1)
}

/** 播放器「下一集」 */
function playNextEpisode() {
  const index = playing.value?.index ?? -1
  if (index >= 0 && index < episodes.value.length - 1) playEpisodeAt(index + 1)
}

/** [▶ 播放第一集]（沿用按钮，直接在窗格内播放第一集） */
function playFirst() {
  const first = episodes.value[0]
  if (!first) {
    ui.notify('该资源暂无可播放线路', 'warning')
    return
  }
  void playEpisode(first, 0)
}

/**
 * 播放器窗格「重试 / 重播」：
 * - 本次起播用的是缓存地址：清掉缓存并重新解析（旧地址可能已失效）；
 * - 否则优先重开当前直链，最后才重新解析最近一集。
 */
function onPlayerRetry() {
  // 本地文件播放失败（被删 / 损坏）：重新判定该集——本地仍可用就重开，否则自动回退在线解析
  if (playingLocal.value) {
    const attempt = lastAttempt.value
    if (attempt) {
      void playEpisode(attempt.ep, attempt.index)
      return
    }
  }
  if (playingFromCache.value) {
    const attempt = lastAttempt.value
    clearResolveCache(playingCacheKey.value)
    playingFromCache.value = false
    playingCacheKey.value = ''
    if (attempt) {
      ui.notify('正在重新解析该集…', 'info')
      void playEpisode(attempt.ep, attempt.index)
      return
    }
  }
  if (playingUrl.value) {
    void playerPane.value?.open(playingUrl.value, playingHeaders.value, undefined, {
      forceDirect: playingOfflineCache.value,
      info: playerSaveInfo.value ?? undefined,
    })
    return
  }
  const attempt = lastAttempt.value
  if (attempt) {
    void playEpisode(attempt.ep, attempt.index)
    return
  }
  ui.notify('暂无可重试的剧集，请重新选择', 'info')
}

/**
 * 播放器进入 error 态（多为缓存的直链已过期 / 被防盗链拒绝）：清缓存并自动重新解析一次。
 * 只对「本次起播复用了缓存」生效；清掉标记后不会再次自动重试，避免死循环。
 */
function onPlayerError() {
  // 离线缓存损坏/被外部删掉：跳过缓存直接重新解析一次，避免反复打开同一个坏 m3u8。
  if (playingOfflineCache.value) {
    const attempt = lastAttempt.value
    playingOfflineCache.value = false
    bypassCacheOnce.value = true
    if (!attempt) return
    ui.notify('本地/缓存播放失败，正在重新在线获取…', 'info')
    void playEpisode(attempt.ep, attempt.index)
    return
  }
  if (!playingFromCache.value) return
  const attempt = lastAttempt.value
  clearResolveCache(playingCacheKey.value)
  playingFromCache.value = false
  playingCacheKey.value = ''
  if (!attempt) return
  ui.notify('缓存地址已失效，正在重新解析…', 'info')
  void playEpisode(attempt.ep, attempt.index)
}

function goBack() {
  // 返回按钮意味着真正离开详情页：先停播，返回父级后从 KeepAlive 中剔除，
  // 避免页面留在后台继续播放/占用内存。侧栏切走不走这里，仍保留缓存。
  writebackProgress()
  stopProgressTimer()
  resetPlayback()

  // 详情页 URL 固定挂在 /vod/search 下，但进入详情页的入口可能是首页、搜索、
  // 历史或收藏，静态 meta.back 只能表示“搜索进入”这一种来源。这里优先跟随真实
  // 浏览器历史返回（从首页继续观看点进来就回首页），但只在历史上一页仍属于
  // 同一个一级菜单时才跟随：从插件等菜单通过侧栏切回时，历史上一页是插件页，
  // 直接 back 会退回别的菜单，应改用同级来源页 / meta.back 返回上一级。
  const nav = String(route.meta.nav ?? '')
  const previous = (window.history.state as { back?: unknown } | null)?.back
  if (isSameNavRoute(router, previous, nav) && previous !== route.fullPath) {
    const off = router.afterEach(() => {
      off()
      evictDetailView()
    })
    router.back()
    return
  }

  const back = route.meta.back
  const fallback = typeof back === 'string' && back.startsWith('/') ? back : '/vod'
  const target = navReturnTarget(router, nav, fallback)
  void router.push(target).then(() => {
    evictDetailView()
  })
}

function goList() {
  goBack()
}
</script>

<template>
  <!-- 整页模糊封面背景：铺满内容区，滚动内容浮在其上（无封面时露出页面底色） -->
  <PageScroll>
  <div class="vbox-page-fixed detail-page">
    <!-- 顶部操作条：与收藏等列表页统一的浮动胶囊组（有标题时合并进返回胶囊 + 右侧工具胶囊） -->
    <header class="vbox-page-header detail-head">
      <button
        v-if="detail?.name || siteName"
        type="button"
        class="vbox-icon-btn vbox-page-header__back back-btn vbox-page-header__back--titled"
        aria-label="返回上一页"
        :title="detail?.name && siteName ? `${detail.name} · ${siteName}` : (detail?.name || siteName)"
        @click="goBack"
      >
        <SolarIcon name="arrow-left" :size="16" />
        <span class="vbox-page-header__back-sep" aria-hidden="true" />
        <span v-if="detail?.name" class="vbox-page-header__name">{{ detail.name }}</span>
        <span v-if="detail?.name && siteName" class="vbox-page-header__sep" aria-hidden="true">·</span>
        <span v-if="siteName" class="vbox-page-header__meta">{{ siteName }}</span>
      </button>
      <button
        v-else
        type="button"
        class="vbox-icon-btn vbox-page-header__back back-btn"
        aria-label="返回上一页"
        title="返回上一页"
        @click="goBack"
      >
        <SolarIcon name="arrow-left" :size="16" />
      </button>

      <span class="vbox-page-header__spacer" />

      <div class="vbox-toolbar detail-tools" role="group" aria-label="详情操作">
        <!-- 演示数据提示：收成 chip，完整说明放 title -->
        <span
          v-if="config.demoMode"
          class="demo-chip"
          :title="config.demoInApp
            ? '演示数据：当前为 Tauri mock 模式，详情与选集来自 mock 适配层；播放使用公开测试样片'
            : '演示数据：当前为浏览器预览模式，详情与选集来自 mock 适配层；本地播放器需桌面端'"
        >
          <SolarIcon :size="12" name="info-circle" />
          演示数据
        </span>
        <span v-if="config.demoMode" class="vbox-toolbar__sep" aria-hidden="true" />

        <!-- 解析过程：圆形图标，点击弹出解析进度；解析进行中图标切换为旋转的刷新图标 -->
        <div ref="parseAnchor" class="parse-anchor">
          <button
            type="button"
            class="vbox-icon-btn parse-toggle"
            :class="{ 'is-open': parsePanelVisible }"
            :disabled="parseState === 'idle'"
            :aria-expanded="parsePanelVisible"
            :title="parseToggleTitle"
            aria-label="解析过程"
            @click="onToggleParseLog"
          >
            <SolarIcon
              :name="parseRunning ? 'refresh' : 'info-circle'"
              :size="15"
              :spin="parseRunning"
            />
          </button>
        </div>

        <!-- 换源：当前线路是加密令牌/不可播时，用片名回搜索页找其它站点 -->
        <button
          v-if="detail?.name"
          type="button"
          class="vbox-icon-btn"
          :disabled="loading"
          aria-label="换源"
          title="换源：用片名在其他站点找可用源"
          @click="findOtherSources"
        >
          <SolarIcon name="repeat" :size="15" />
        </button>

        <button
          type="button"
          class="vbox-icon-btn"
          :disabled="loading"
          aria-label="重新加载详情"
          title="重新加载详情"
          @click="loadDetail"
        >
          <SolarIcon name="refresh" :size="15" />
        </button>
      </div>
    </header>

    <!-- 解析过程弹层：Teleport 到 body（z-index 高于播放器 UI 浮层 32，低于全局消息 / 弹窗层） -->
    <Teleport to="body">
      <Transition name="parse-popover">
        <div
          v-if="parsePanelVisible"
          ref="parsePanelHost"
          class="parse-popover-host"
          :style="parsePopoverStyle"
        >
          <ParseProgressPanel
            class="parse-popover"
            popover
            :visible="true"
            :state="parseState"
            :title="parseTitle"
            :steps="parseSteps"
            :elapsed-ms="parseElapsedMs"
            :stage="parseStage"
            :error-message="parseError"
            @cancel="onParseCancel"
            @retry="onParseRetry"
            @close="closeParsePanel"
          />
        </div>
      </Transition>
    </Teleport>

    <!-- ① 加载骨架：左侧 16:9 播放器 + 右侧信息面板 -->
    <div v-if="loading" class="watch-skeleton" aria-label="详情加载中">
      <el-skeleton animated>
        <template #template>
          <div class="sk-layout">
            <el-skeleton-item variant="image" class="sk-player" />
            <div class="sk-info">
              <div class="sk-head">
                <el-skeleton-item variant="image" class="sk-poster" />
                <div class="sk-head-lines">
                  <el-skeleton-item variant="h1" class="sk-title" />
                  <el-skeleton-item variant="text" class="sk-text-60" />
                  <el-skeleton-item variant="text" class="sk-text-80" />
                </div>
              </div>
              <el-skeleton-item variant="text" class="sk-text-full" />
              <el-skeleton-item variant="text" class="sk-text-full" />
              <el-skeleton-item variant="text" class="sk-text-80" />
            </div>
          </div>
        </template>
      </el-skeleton>
    </div>

    <!-- ② 错误 -->
    <ErrorState
      v-else-if="error"
      :message="error"
      title="加载详情失败"
      retry-text="重试"
      @retry="loadDetail"
    />

    <!-- ③ 空 -->
    <EmptyState
      v-else-if="!detail"
      title="详情为空"
      desc="后端未返回该资源详情，可能已下架或换源"
      action-text="回列表"
      @action="goList"
    />

    <!-- ④ 正常：双列工作台——左列播放器 + 选集（紧贴上下），右列信息常驻（列内滚动） -->
    <template v-else>
      <section class="detail-layout">
        <div class="watch-col">
          <div class="player-col">
            <PlayerPane
              ref="playerPane"
              :title="playingTitle"
              :series-name="detail.name"
              :episode-label="playing ? `第${playing.index + 1}集` : ''"
              :episodes="episodes"
              :active-episode="playing?.index ?? -1"
              :marker-key="`${siteKey}/${videoId}`"
              :cover="detail.cover"
              :has-media="Boolean(playingUrl)"
              :loading="resolving"
              :loading-text="paneLoadingText"
              :error-text="parseErrorText"
              :detached="poppedOut"
              :save-info="playerSaveInfo"
              @download-current="onDownload"
              @download-all="onDownloadAll"
              @retry="onPlayerRetry"
              @error="onPlayerError"
              @prev="playPrevEpisode"
              @next="playNextEpisode"
              @select-episode="playEpisodeAt"
            @pop-out="onPopOutWindow"
            @close-window="onRecallFromStage"
            />
          </div>

          <!-- 选集：紧贴播放器下方，吃掉左列剩余高度 -->
          <section class="episodes">
            <div class="episodes-main vbox-panel">
              <div v-if="!hasEpisodes" class="no-episodes muted">该资源暂无可播放线路</div>
              <template v-else>
                <div class="episodes-head">
                  <span class="episodes-title">选集</span>
                  <span class="episodes-count muted">共 {{ episodes.length }} 集</span>
                  <span class="episodes-spacer" />
                  <!-- 线路切换：紧靠选集标题行右侧，线路多时横向滚动 -->
                  <EpisodeLines :groups="lines" :active-line="activeLine" @select="onLineSelect" />
                </div>

                <!-- 只有集数网格滚动：线路 / 标题固定在面板头部 -->
                <el-scrollbar class="episode-scroll">
                  <EpisodeGrid
                    class="episodes-grid"
                    compact
                    :items="episodes"
                    :active-ep="activeEp"
                    @play="onEpisodePlay"
                  />
                </el-scrollbar>
              </template>
            </div>
          </section>
        </div>

        <aside class="info-panel vbox-panel">
          <el-scrollbar class="info-scroll">
            <DetailHero
              :detail="detail"
              :category="categoryName"
              :download-loading="downloading"
              :download-all-loading="downloadingAll"
              :download-disabled="!hasEpisodes"
              :favorited="favorited"
              :favorite-loading="favoriteLoading"
              @play="playFirst"
              @download="onDownload"
              @download-all="onDownloadAll"
              @toggle-favorite="onToggleFavorite"
            />
          </el-scrollbar>
        </aside>
      </section>
    </template>

    <!-- 下载前选择线路（清晰度）/ 范围 -->
    <DownloadDialog
      v-model:open="downloadDialogOpen"
      :lines="lines"
      :active-line="activeLine"
      :active-index="downloadActiveIndex"
      :default-scope="downloadDialogDefaultScope"
      :loading="downloading || downloadingAll"
      @confirm="onDownloadConfirm"
    />
    </div>
  </PageScroll>
</template>

<style scoped>
/* 详情页：40px 胶囊页头 + 双列工作台（左列播放器/选集一体、右列信息常驻），1280×720 一屏闭环 */
.detail-page {
  display: flex;
  flex-direction: column;
  /* 工作台锁定一屏：不出现页面级滚动；内容超出时由右栏 / 选集面板各自内部滚动 */
  height: calc(100vh - var(--titlebar-h));
  min-height: 0;
  overflow: hidden;
}

/* 整页模糊背景之上：滚动层要压住背景层（BlurBackdrop 为 position:absolute; z-index:0） */
.page-scroll {
  position: relative;
  z-index: 1;
}

/* ---------------- 顶部：与列表页统一的浮动胶囊组（样式来自 vbox-ui-kit） ---------------- */

.detail-head {
  flex-shrink: 0;
}

/* 演示数据 chip：22px 胶囊，放进右侧工具胶囊里不抢主内容视觉重量 */
.demo-chip {
  display: inline-flex;
  flex-shrink: 0;
  align-items: center;
  gap: 4px;
  height: 22px;
  padding: 0 8px;
  border-radius: var(--radius-pill);
  background: var(--info-weak);
  color: var(--info);
  font-size: 11px;
  line-height: 1;
  white-space: nowrap;
}

.demo-chip .solar-icon {
  flex-shrink: 0;
}

/* ---------------- 双列工作台：左播放器 + 选集 / 右信息常驻 ---------------- */

.detail-layout {
  display: grid;
  /* 左列自适应吃满剩余宽度，右列固定 356px 信息栏（放得下 2×2 操作 + 简介 + 横滑演职员） */
  grid-template-columns: minmax(0, 1fr) 356px;
  gap: var(--space-4);
  align-items: stretch;
  flex: 1 1 0;
  min-width: 0;
  min-height: 0;
}

.watch-col {
  display: flex;
  flex-direction: column;
  gap: var(--space-3);
  min-width: 0;
  min-height: 0;
}

/* 播放器列：宽度决定 16:9 高度（PlayerPane 内 .player-stage 自带 aspect-ratio） */
.player-col {
  align-self: stretch;
  width: 100%;
  min-width: 0;
}

/* 右列（封面 + 资料 + 演职员）：与左列等高，列内滚动，不再嵌套滚动条 */
.info-panel {
  box-sizing: border-box;
  display: flex;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
  /* 内边距交给 .vbox-panel 默认的 --space-3：全局 `.vbox-panel .el-scrollbar` 用 -space-3 负 margin
     把滚动条贴到面板右缘，这里改小内边距会把滚动条推出面板、被 overflow:hidden 裁掉 */
  /* 整列内容超出面板高度时，由内部 el-scrollbar 兜底滚动；栏本身不再原生滚动 */
  overflow: hidden;
}

.info-scroll {
  flex: 1 1 0;
  min-height: 0;
}

.info-scroll :deep(.el-scrollbar__view) {
  padding-right: 2px;
  padding-bottom: 2px;
}

/* ---------------- 选集：紧贴播放器下方，吃掉左列剩余高度 ---------------- */

.episodes {
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  gap: var(--space-3);
  align-items: stretch;
  flex: 1 1 auto;
  min-width: 0;
  min-height: 0;
}

.episodes-main {
  display: flex;
  flex-direction: column;
  gap: var(--space-2);
  min-width: 0;
  min-height: 0;
  padding: var(--space-3);
  overflow: hidden;
}

.episodes-grid {
  min-height: 0;
}

/* 只有集数网格滚动：顶部标题 / 线路固定不动 */
.episode-scroll {
  flex: 1 1 0;
  min-height: 0;
}

.episode-scroll :deep(.el-scrollbar__view) {
  padding-right: 2px;
}

.episodes-head {
  display: flex;
  flex-wrap: nowrap;
  flex-shrink: 0;
  align-items: center;
  gap: var(--space-2);
  min-width: 0;
}

.episodes-spacer {
  flex: 1;
  min-width: 0;
}

.episodes-title {
  flex: none;
  font-size: 14px;
  font-weight: 600;
  color: var(--text);
}

.episodes-count {
  flex: none;
  font-size: 12px;
  font-variant-numeric: tabular-nums;
}

.no-episodes {
  display: flex;
  flex: 1;
  align-items: center;
  justify-content: center;
  padding: var(--space-4);
  font-size: 13px;
}

/* ---------------- 右上角解析过程弹层 ---------------- */

.parse-anchor {
  position: relative;
  display: inline-flex;
  flex: none;
  align-items: center;
}

/* 解析过程弹层：挂在 body 下，压住播放器 UI 浮层（其 z-index 为 32） */
.parse-popover-host {
  position: fixed;
  z-index: 900;
  transform-origin: top right;
  will-change: transform, opacity;
}

.parse-popover-enter-active,
.parse-popover-leave-active {
  transition:
    opacity 0.18s var(--ease),
    transform 0.18s var(--ease);
}

.parse-popover-leave-active {
  pointer-events: none;
}

.parse-popover-enter-from,
.parse-popover-leave-to {
  opacity: 0;
  transform: translate3d(0, -8px, 0) scale(0.97);
}

@media (prefers-reduced-motion: reduce) {
  .parse-popover-enter-active,
  .parse-popover-leave-active {
    transition: none;
  }
}

.parse-toggle.is-open {
  background: var(--surface-3);
  color: var(--text-strong);
}

/* ---------------- 骨架 ---------------- */

.watch-skeleton {
  padding: var(--space-3);
  background: var(--surface-card);
  border: 0;
  border-radius: var(--radius-lg);
}

.sk-layout {
  display: grid;
  grid-template-columns: minmax(0, 1fr) 332px;
  gap: var(--space-4);
}

.sk-player {
  width: 100%;
  aspect-ratio: 16 / 9;
  border-radius: var(--radius-lg);
}

.sk-info {
  display: flex;
  flex-direction: column;
  gap: var(--space-3);
  min-width: 0;
}

.sk-head {
  display: flex;
  gap: var(--space-3);
}

.sk-poster {
  flex: 0 0 104px;
  width: 104px;
  aspect-ratio: 2 / 3;
  border-radius: var(--radius-md);
}

.sk-head-lines {
  display: flex;
  flex: 1;
  flex-direction: column;
  gap: var(--space-2);
  min-width: 0;
}

.sk-title {
  width: 64%;
  height: 24px;
}

.sk-text-full {
  width: 100%;
}

.sk-text-80 {
  width: 80%;
}

.sk-text-60 {
  width: 60%;
}
</style>
