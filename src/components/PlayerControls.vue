<!-- 播放器控制条（受控组件）：悬浮在视频底部，跟随鼠标移入显隐（显隐逻辑由 PlayerPane 统一控制）
     - 第一行：可拖拽进度条（约占 90%）+ 右侧总时长；进度点上方浮动当前时间
     - 第二行：左「上一集 / 播放·暂停 / 下一集 / 重播 / 循环 / 选集 / 片头 / 片尾」
              右「下载（hover 展开：下载本集 / 下载全部） / 弹幕 / 字幕 / 音轨 / 画质（Anime4K 超分） / 倍速 / 音量 / 小窗播放 / 全屏」
     - 只负责展示与 emit；播放命令、状态、持久化都在 PlayerPane / usePlayer 内 -->
<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import type { CSSProperties } from 'vue'
import SolarIcon from '@/components/SolarIcon.vue'
import MorphIcon from '@/components/MorphIcon.vue'
import PlayerProgressBar from '@/components/PlayerProgressBar.vue'
import type { SolarIconName } from '@/icons/solar'
import { formatDuration } from '@/utils/format'
import {
  DANMAKU_COLOR_OPTIONS,
  DANMAKU_EMOJI_OPTIONS,
  DANMAKU_FONT_OPTIONS,
  DANMAKU_WEIGHT_OPTIONS,
  DEFAULT_DANMAKU_COLOR,
  DEFAULT_DANMAKU_FONT_FAMILY,
  DEFAULT_DANMAKU_FONT_WEIGHT,
} from '@/utils/danmaku'
import type {
  DanmakuFontFamily,
  Episode,
  PlayerChapter,
  PlayerHighlightPoint,
  PlayerPreview,
  PlayerState,
  PlayerTrack,
  PluginInfo,
} from '@/types'

interface PlayerQualityOption {
  id: string
  label: string
  detail?: string
  badge?: string
}

const props = withDefaults(
  defineProps<{
    /** 播放器状态（进度 / 时长 / 音量 / 暂停） */
    state: PlayerState
    /** 可选按钮白名单；不传 = 保持原有完整按钮集 */
    buttons?: string[]
    /** 分辨率选项（非空时显示分辨率选择按钮） */
    qualities?: PlayerQualityOption[]
    /** 当前选中的分辨率 id */
    activeQuality?: string
    /** 是否显示（父组件控制 hover 显隐；隐藏时淡出且不拦截鼠标） */
    visible?: boolean
    /** 是否处于窗格全屏 */
    fullscreen?: boolean
    /** 是否处于小窗态 */
    mini?: boolean
  /** 独立播放器窗口内隐藏「弹窗播放」（本身已是独立窗口） */
  allowPopOut?: boolean
  /** 独立播放器窗口内显示「收回内嵌播放」 */
  allowPopIn?: boolean
  /** 独立播放器窗口内显示「PiP 小窗」按钮（同一窗口改几何，不重建播放器） */
  allowPip?: boolean
  /** 当前是否处于 PiP 小窗态 */
  pip?: boolean
    /** 禁用全部控件（error / opening 时） */
    disabled?: boolean
    /** 循环播放开关状态 */
    loop?: boolean
    /** 弹幕开关状态 */
    danmaku?: boolean
    /** 兼容保留：弹幕按钮现在始终悬停展开宿主原版弹幕设置弹层，点击切换开关 */
    danmakuSettings?: boolean
    danmakuOpacity?: number
    danmakuSpeed?: number
    danmakuFontSize?: number
    danmakuArea?: 'quarter' | 'half' | 'threeQuarter' | 'full'
    danmakuFontFamily?: DanmakuFontFamily
    danmakuFontWeight?: number
    danmakuColor?: string
    /** 迷你进度条开关状态 */
    miniProgress?: boolean
    /** 当前线路的选集；空数组时「选集」按钮置灰 */
    episodes?: Episode[]
    /** 当前集在线路内的下标（-1 = 未选中） */
    activeEpisode?: number
    /** 覆盖上一集/上一项按钮禁用态；null = 按 episodes + activeEpisode 推导 */
    prevDisabled?: boolean | null
    /** 覆盖下一集/下一项按钮禁用态；null = 按 episodes + activeEpisode 推导 */
    nextDisabled?: boolean | null
    /** 「选集」按钮不打开宿主内置选集弹层，改为向父组件派发 episodes 事件（插件自绘选集弹窗） */
    episodesExternal?: boolean
    /** 在按钮行中间显示弹幕输入框，提交时 emit send-danmaku */
    danmakuInput?: boolean
    /** 弹幕输入框占位文案 */
    danmakuInputPlaceholder?: string
    /** 可选字幕轨道（后端未接入时为空） */
    subtitleTracks?: PlayerTrack[]
    /** 可选音轨（后端未接入时为空） */
    audioTracks?: PlayerTrack[]
    /** 当前字幕轨 id */
    activeSubtitle?: string
    /** 当前音轨 id */
    activeAudio?: string
    /** 画质增强档位：off / lite / standard / strong（播放器页面的「画质」开关） */
    enhance?: string
    /** 已安装插件（GLSL 着色器 / lavfi 滤镜），画质浮层里快速启停 */
    pluginItems?: PluginInfo[]
    /** 已设置的片头位置（秒）；null/undefined = 未设置 */
    introSec?: number | null
    /** 已设置的片尾位置（秒）；null/undefined = 未设置 */
    outroSec?: number | null
    /** 章节进度条：章节起点/终点、标题与可选封面（按时间升序渲染章节刻度与悬停章节名） */
    chapters?: PlayerChapter[]
    /** 高能进度条：按时间分布的 0-1 热度采样点，渲染为进度条上方曲线 */
    highlightPoints?: PlayerHighlightPoint[]
    /** 进度条悬停画面预览（时间轴雪碧图） */
    preview?: PlayerPreview | null
    /** 当前集下载状态：downloading 下载/排队中（图标播放动画）；paused 已暂停 */
    downloadState?: 'idle' | 'downloading' | 'paused'
  }>(),
  {
    buttons: undefined,
    qualities: () => [],
    activeQuality: '',
    visible: true,
    fullscreen: false,
    mini: false,
    allowPopOut: true,
    allowPopIn: false,
    allowPip: false,
    pip: false,
    disabled: false,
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
    episodes: () => [],
    activeEpisode: -1,
    prevDisabled: null,
    nextDisabled: null,
    episodesExternal: false,
    danmakuInput: false,
    danmakuInputPlaceholder: '',
    subtitleTracks: () => [],
    audioTracks: () => [],
    activeSubtitle: '',
    activeAudio: '',
    enhance: 'off',
    pluginItems: () => [],
    introSec: null,
    outroSec: null,
    chapters: () => [],
    highlightPoints: () => [],
    preview: null,
    downloadState: 'idle',
  },
)

const emit = defineEmits<{
  (e: 'toggle'): void
  (e: 'prev'): void
  (e: 'next'): void
  (e: 'replay'): void
  (e: 'seek', sec: number): void
  (e: 'volume', value: number): void
  (e: 'mute'): void
  (e: 'fullscreen'): void
  (e: 'select-episode', index: number): void
  (e: 'episodes'): void
  (e: 'toggle-loop'): void
  (e: 'toggle-danmaku'): void
  (e: 'send-danmaku', text: string): void
  (e: 'set-danmaku-opacity', value: number): void
  (e: 'set-danmaku-speed', value: number): void
  (e: 'set-danmaku-font-size', value: number): void
  (e: 'set-danmaku-area', value: 'quarter' | 'half' | 'threeQuarter' | 'full'): void
  (e: 'set-danmaku-font-family', value: DanmakuFontFamily): void
  (e: 'set-danmaku-font-weight', value: number): void
  (e: 'set-danmaku-color', value: string): void
  (e: 'toggle-mini-progress'): void
  (e: 'select-quality', id: string): void
  (e: 'toggle-subtitle'): void
  (e: 'select-subtitle', id: string): void
  (e: 'load-subtitle'): void
  (e: 'search-online-subtitle'): void
  (e: 'select-audio', id: string): void
  (e: 'enhance', mode: string): void
  (e: 'toggle-filters'): void
  (e: 'select-plugin-preset', id: string, preset: string): void
  (e: 'toggle-plugin', id: string, enabled: boolean): void
  (e: 'rate', value: number): void
  (e: 'pop-out'): void
  (e: 'pop-in'): void
  (e: 'toggle-pip'): void
  (e: 'set-intro'): void
  (e: 'set-outro'): void
  (e: 'clear-intro'): void
  (e: 'clear-outro'): void
  (e: 'download-current'): void
  (e: 'download-all'): void
  (e: 'download-pause'): void
  (e: 'download-resume'): void
  (e: 'panel-toggle', open: boolean): void
}>()

/* ---------------- 窄屏折叠：左右各一个「更多」 ---------------- */

/** 左侧从右往左收起：片尾 → 片头 → 循环 → 重播 → 选集（播放/上一集/下一集保留） */
const LEFT_COLLAPSE_ORDER = ['outro', 'intro', 'loop', 'replay', 'episodes'] as const
/** 右侧从内侧收起，音量/全屏始终保留 */
const RIGHT_COLLAPSE_ORDER = [
  'danmaku',
  'enhance',
  'rate',
  'mini-progress',
  'quality',
  'download',
  'pip',
  'subtitle',
  'audio',
] as const
type LeftCollapseKey = (typeof LEFT_COLLAPSE_ORDER)[number]
type RightCollapseKey = (typeof RIGHT_COLLAPSE_ORDER)[number]
type MoreRightSub = 'danmaku' | 'enhance' | 'rate' | 'quality' | 'download' | 'subtitle' | 'audio'

const rootRef = ref<HTMLElement | null>(null)
const barWidth = ref(0)
const rootWidth = ref(0)
const compactLayout = computed(() => rootWidth.value > 0 && rootWidth.value <= 760)
const moreLeftOpen = ref(false)
const moreRightOpen = ref(false)
/** 「更多」菜单内联展开的二级选项，避免关闭菜单后弹层锚点失效导致漂移 */
const moreEpisodesOpen = ref(false)
const moreRightSub = ref<MoreRightSub | null>(null)
function subModel(key: MoreRightSub) {
  return computed<boolean>({
    get: () => moreRightSub.value === key,
    set: (visible: boolean) => {
      if (visible) moreRightSub.value = key
      else if (moreRightSub.value === key) moreRightSub.value = null
    },
  })
}
const moreDanmakuOpen = subModel('danmaku')
const moreEnhanceOpen = subModel('enhance')
const moreRateOpen = subModel('rate')
const moreQualityOpen = subModel('quality')
const moreDownloadOpen = subModel('download')
const moreSubtitleOpen = subModel('subtitle')
const moreAudioOpen = subModel('audio')

/** 按钮白名单（未声明时显示原版全部按钮） */
const buttonSet = computed(() => (Array.isArray(props.buttons) ? new Set(props.buttons) : null))
function hasButton(key: string): boolean {
  return !buttonSet.value || buttonSet.value.has(key)
}

interface CollapsePlan {
  left: Set<string>
  right: Set<string>
}

/**
 * 按实际可用宽度和当前按钮集合计算需要收起的按钮（最小收起数量）。
 * 收起任意按钮都会在本组最内侧补一个「更多」，所以至少收起两个才会真正省出宽度；
 * 之前固定用 620px 阈值估算，插件按钮较少时还留有大量空隙就提前收起了按钮。
 */
const collapsePlan = computed<CollapsePlan>(() => {
  const empty: CollapsePlan = { left: new Set(), right: new Set() }
  const root = rootRef.value
  const width = barWidth.value
  if (!root || width <= 0) return empty

  const leftGroup = root.querySelector<HTMLElement>('.btn-group-left')
  const stdBtn = leftGroup?.querySelector<HTMLElement>('.pc-btn:not(.pc-btn-main)')
  const stdWidth = stdBtn?.getBoundingClientRect().width || 30
  const groupGap = parseFloat(getComputedStyle(leftGroup ?? root).columnGap) || 2
  const rowGap = parseFloat(getComputedStyle(leftGroup?.parentElement ?? root).columnGap) || 8
  const spacerMin = 8

  const playEl = root.querySelector<HTMLElement>('.pc-btn-main')
  let playWidth = stdWidth
  if (playEl) {
    const playStyle = getComputedStyle(playEl)
    playWidth =
      playEl.getBoundingClientRect().width +
      (parseFloat(playStyle.marginLeft) || 0) +
      (parseFloat(playStyle.marginRight) || 0)
  }

  const qualityEl = root.querySelector<HTMLElement>('.quality-btn')
  const qualityLabel =
    props.qualities.find((item) => item.id === props.activeQuality)?.label ||
    props.qualities[0]?.label ||
    ''
  const qualityRect = qualityEl?.getBoundingClientRect().width ?? 0
  const qualityWidth = qualityRect > 0 ? qualityRect : 34 + qualityLabel.length * 6.2

  const rateEl = root.querySelector<HTMLElement>('.rate-btn')
  const rateRect = rateEl?.getBoundingClientRect().width ?? 0
  const rateLabel = `${Number(props.state.rate || 1)}x`
  const rateWidth = rateRect > 0 ? rateRect : 28 + rateLabel.length * 8

  const introEl = root.querySelector<HTMLElement>('.mark-group:not(.mark-group--outro)')
  const introRect = introEl?.getBoundingClientRect().width ?? 0
  const introWidth =
    introRect > 0 ? introRect : typeof props.introSec === 'number' ? 102 : 32
  const outroEl = root.querySelector<HTMLElement>('.mark-group--outro')
  const outroRect = outroEl?.getBoundingClientRect().width ?? 0
  const outroWidth =
    outroRect > 0 ? outroRect : typeof props.outroSec === 'number' ? 102 : 32

  const leftKeys: string[] = []
  for (const key of ['prev', 'play', 'next', 'replay', 'loop', 'episodes', 'intro', 'outro']) {
    if (hasButton(key)) leftKeys.push(key)
  }

  const rightKeys: string[] = []
  if (hasButton('download') && hasEpisodes.value) rightKeys.push('download')
  if (hasButton('danmaku')) rightKeys.push('danmaku')
  if (props.buttons?.includes('mini-progress')) rightKeys.push('mini-progress')
  if (hasButton('subtitle')) rightKeys.push('subtitle')
  if (hasButton('audio')) rightKeys.push('audio')
  if (hasButton('quality') && props.qualities.length > 0) rightKeys.push('quality')
  if (hasButton('enhance')) rightKeys.push('enhance')
  if (hasButton('rate')) rightKeys.push('rate')
  if (hasButton('volume')) rightKeys.push('volume')
  if (hasButton('pip')) {
    if (props.allowPip) rightKeys.push('pip')
    if ((props.allowPopOut || props.allowPopIn) && !(props.allowPip && props.pip)) {
      rightKeys.push('pip')
    }
  }
  if (hasButton('fullscreen')) rightKeys.push('fullscreen')

  const widthOf = (key: string): number => {
    if (key === 'play') return playWidth
    if (key === 'quality') return qualityWidth
    if (key === 'rate') return rateWidth
    if (key === 'intro') return introWidth
    if (key === 'outro') return outroWidth
    return stdWidth
  }
  const groupWidth = (keys: string[], hidden: Set<string>): number => {
    const visible = keys.filter((key) => !hidden.has(key))
    let total = visible.reduce((sum, key) => sum + widthOf(key), 0)
    if (visible.length > 1) total += (visible.length - 1) * groupGap
    if (hidden.size > 0) {
      total += stdWidth + (visible.length > 0 ? groupGap : 0)
    }
    return total
  }

  const leftCandidates = LEFT_COLLAPSE_ORDER.filter((key) => leftKeys.includes(key))
  const rightCandidates = RIGHT_COLLAPSE_ORDER.filter((key) => rightKeys.includes(key))
  const danmakuInputMinWidth = props.danmakuInput ? 120 : 0
  const rowFixed = rowGap * 2 + spacerMin + danmakuInputMinWidth

  // 只有在当前宽度确实放不下时才继续收起按钮，优先收右侧再收左侧
  for (
    let total = 0;
    total <= leftCandidates.length + rightCandidates.length;
    total += 1
  ) {
    let chosen: { left: number; right: number } | null = null
    const minLeft = Math.max(0, total - rightCandidates.length)
    const maxLeft = Math.min(total, leftCandidates.length)
    for (let left = minLeft; left <= maxLeft; left += 1) {
      const right = total - left
      const leftHidden = new Set<string>(leftCandidates.slice(0, left))
      const rightHidden = new Set<string>(rightCandidates.slice(0, right))
      const needed =
        groupWidth(leftKeys, leftHidden) + groupWidth(rightKeys, rightHidden) + rowFixed
      if (needed <= width + 0.5 && (!chosen || right > chosen.right)) {
        chosen = { left, right }
      }
    }
    if (chosen) {
      return {
        left: new Set(leftCandidates.slice(0, chosen.left)),
        right: new Set(rightCandidates.slice(0, chosen.right)),
      }
    }
  }
  return { left: new Set(leftCandidates), right: new Set(rightCandidates) }
})

const leftCollapsed = computed(() => collapsePlan.value.left)
const rightCollapsed = computed(() => collapsePlan.value.right)
const compact = computed(() => leftCollapsed.value.size > 0 || rightCollapsed.value.size > 0)
const isLeftCollapsed = (key: LeftCollapseKey) => leftCollapsed.value.has(key)
const isRightCollapsed = (key: RightCollapseKey) => rightCollapsed.value.has(key)

let resizeObserver: ResizeObserver | null = null

onMounted(() => {
  if (!rootRef.value || typeof ResizeObserver === 'undefined') return
  resizeObserver = new ResizeObserver((entries) => {
    const entry = entries[0]
    barWidth.value = entry?.contentRect.width ?? 0
    const target = entry?.target as HTMLElement | undefined
    rootWidth.value = target?.getBoundingClientRect().width ?? rootWidth.value
  })
  resizeObserver.observe(rootRef.value)
})

onBeforeUnmount(() => {
  resizeObserver?.disconnect()
  resizeObserver = null
  clearVolumeDraftTimer()
})

/* ---------------- 状态派生 ---------------- */

const isPlaying = computed(() => props.state.status === 'playing' && !props.state.paused)

const canPrev = computed(() =>
  typeof props.prevDisabled === 'boolean' ? !props.prevDisabled : props.activeEpisode > 0,
)
const canNext = computed(() =>
  typeof props.nextDisabled === 'boolean'
    ? !props.nextDisabled
    : props.activeEpisode >= 0 && props.activeEpisode < props.episodes.length - 1,
)
const hasEpisodes = computed(() => props.episodes.length > 0)

const danmakuText = ref('')
const danmakuInputEl = ref<HTMLInputElement | null>(null)
const danmakuEmojiOpen = ref(false)

function submitDanmaku(): void {
  const text = danmakuText.value.trim()
  if (!text || props.disabled) return
  emit('send-danmaku', text.slice(0, 50))
  danmakuText.value = ''
  danmakuEmojiOpen.value = false
}

function insertDanmakuEmoji(emoji: string): void {
  if (props.disabled) return
  const current = danmakuText.value
  const remaining = 50 - Array.from(current).length
  if (remaining <= 0) return
  const addition = Array.from(emoji).slice(0, remaining).join('')
  danmakuText.value = `${current}${addition}`
  danmakuInputEl.value?.focus()
}

function onDanmakuInputKeydown(event: KeyboardEvent): void {
  event.stopPropagation()
  if (event.key !== 'Escape') return
  event.preventDefault()
  danmakuInputEl.value?.blur()
}

/** 音量图标随音量大小变化（静音 / 小 / 中 / 大） */
const volumeIcon = computed<SolarIconName>(() => {
  if (props.state.muted || props.state.volume <= 0) return 'muted'
  if (props.state.volume < 34) return 'volume'
  if (props.state.volume < 67) return 'volume-small'
  return 'volume-loud'
})

/** 音量滑杆双向绑定（静音时显示 0；拖拽期间优先本地草稿，避免后端 5Hz 旧快照把滑块拉回） */
const volumeDraft = ref<number | null>(null)
let volumeDraftTimer: ReturnType<typeof setTimeout> | null = null
function clearVolumeDraftTimer(): void {
  if (volumeDraftTimer) {
    clearTimeout(volumeDraftTimer)
    volumeDraftTimer = null
  }
}
function scheduleVolumeDraftRelease(delay: number): void {
  clearVolumeDraftTimer()
  volumeDraftTimer = setTimeout(() => {
    volumeDraftTimer = null
    volumeDraft.value = null
  }, delay)
}
const volumeValue = computed({
  get: () => volumeDraft.value ?? (props.state.muted ? 0 : Math.round(props.state.volume)),
  set: (value: number) => {
    const next = Math.max(0, Math.min(100, Math.round(Number(value) || 0)))
    volumeDraft.value = next
    emit('volume', next)
    scheduleVolumeDraftRelease(400)
  },
})
function onVolumeChange(): void {
  scheduleVolumeDraftRelease(80)
}
watch(
  () => props.state.muted,
  (muted) => {
    if (muted) {
      clearVolumeDraftTimer()
      volumeDraft.value = null
    }
  },
)

const introLabel = computed(() =>
  typeof props.introSec === 'number' ? formatDuration(props.introSec) : '未设置',
)
const outroLabel = computed(() =>
  typeof props.outroSec === 'number' ? formatDuration(props.outroSec) : '未设置',
)
/** 是否已设置片头 / 片尾（决定是否显示时间 + 取消按钮） */
const introSet = computed(() => typeof props.introSec === 'number')
const outroSet = computed(() => typeof props.outroSec === 'number')

/* ---------------- 弹层开关 ---------------- */

const episodesOpen = ref(false)
const qualityOpen = ref(false)
const subtitleOpen = ref(false)
const audioOpen = ref(false)
const enhanceOpen = ref(false)
const rateOpen = ref(false)
const volumeOpen = ref(false)
const downloadOpen = ref(false)
const danmakuOpen = ref(false)

function sliderNumber(value: number | number[]): number {
  return Array.isArray(value) ? Number(value[0]) || 0 : Number(value) || 0
}

function onDanmakuOpacity(value: number | number[]): void {
  emit('set-danmaku-opacity', Math.min(1, Math.max(0.1, sliderNumber(value) / 100)))
}

function onDanmakuSpeed(value: number | number[]): void {
  emit('set-danmaku-speed', Math.min(320, Math.max(60, Math.round(sliderNumber(value)))))
}

function onDanmakuFontSize(value: number | number[]): void {
  emit('set-danmaku-font-size', Math.min(30, Math.max(12, Math.round(sliderNumber(value)))))
}

/** 退出窄屏时收起「更多」 */
watch(compact, (isCompact) => {
  if (!isCompact) {
    moreLeftOpen.value = false
    moreRightOpen.value = false
  }
})
watch(
  () => leftCollapsed.value.size,
  (size) => {
    if (!size) {
      moreLeftOpen.value = false
      moreEpisodesOpen.value = false
    }
  },
)
watch(
  () => rightCollapsed.value.size,
  (size) => {
    if (!size) {
      moreRightOpen.value = false
      moreRightSub.value = null
    }
  },
)

/** 二级浮层互斥：打开一个时收起其余的 */
watch(moreEpisodesOpen, (open) => {
  if (open) moreLeftOpen.value = true
})
watch(moreLeftOpen, (open) => {
  if (!open) moreEpisodesOpen.value = false
})
watch(moreRightOpen, (open) => {
  if (open) {
    enhanceOpen.value = false
    rateOpen.value = false
  }
  moreRightSub.value = null
})

/** 弹层统一深色半透明（inline style 兜底，避免 popper 默认白底） */
const POPOVER_STYLE: CSSProperties = {
  padding: 'var(--space-2)',
  border: '1px solid rgba(255, 255, 255, 0.14)',
  borderRadius: 'var(--radius-md)',
  background: 'rgba(18, 18, 22, 0.72)',
  color: 'rgba(255, 255, 255, 0.9)',
  boxShadow: '0 12px 32px rgba(0, 0, 0, 0.45)',
  backdropFilter: 'blur(14px) saturate(140%)',
  WebkitBackdropFilter: 'blur(14px) saturate(140%)',
  minWidth: 0,
}

/** 有弹层打开时通知父组件保持控制条常显（弹层被 teleport 到 body，鼠标会离开窗格） */
const anyPanelOpen = computed(
  () =>
    episodesOpen.value ||
    qualityOpen.value ||
    subtitleOpen.value ||
    audioOpen.value ||
    enhanceOpen.value ||
    rateOpen.value ||
    volumeOpen.value ||
    downloadOpen.value ||
    danmakuOpen.value ||
    moreEpisodesOpen.value ||
    moreRightSub.value !== null ||
    moreLeftOpen.value ||
    moreRightOpen.value,
)

watch(anyPanelOpen, (open) => emit('panel-toggle', open))

function onSelectEpisode(index: number) {
  emit('select-episode', index)
  episodesOpen.value = false
  moreEpisodesOpen.value = false
}

function onSelectQuality(id: string) {
  emit('select-quality', id)
  qualityOpen.value = false
  moreRightSub.value = null
}

const activeQualityLabel = computed(
  () => props.qualities.find((item) => item.id === props.activeQuality)?.label || props.qualities[0]?.label || '画质',
)

function onSelectSubtitle(id: string) {
  emit('select-subtitle', id)
  // 悬浮配置层保持展开（像音量面板一样），仅收起窄屏「更多」里的二级菜单
  if (moreRightSub.value === 'subtitle') moreRightSub.value = null
}

/** 加载本地外挂字幕：关闭弹层并交给父组件开原生文件对话框 */
function onLoadSubtitle() {
  emit('load-subtitle')
  subtitleOpen.value = false
  moreRightSub.value = null
}

/** 在线搜索字幕：关闭弹层并交给父组件打开搜索弹窗 */
function onSearchOnlineSubtitle() {
  emit('search-online-subtitle')
  subtitleOpen.value = false
  moreRightSub.value = null
}

function onSelectAudio(id: string) {
  emit('select-audio', id)
  audioOpen.value = false
  moreRightSub.value = null
}

/** 下载二级菜单：收起菜单并触发下载当前集 / 下载全部 */
function onDownloadMenuItem(scope: 'current' | 'all') {
  downloadOpen.value = false
  if (scope === 'all') emit('download-all')
  else emit('download-current')
}

/** 点击下载图标：空闲时下载本集；下载中暂停；已暂停继续 */
function onDownloadButtonClick() {
  if (props.downloadState === 'downloading') emit('download-pause')
  else if (props.downloadState === 'paused') emit('download-resume')
  else emit('download-current')
}

/* ---------------- 画质增强（插件滤镜 / 超分） ---------------- */

/** 当前档位（后端回填前默认 off；仅用于兼容旧版四档画质与无插件列表时的标题）。 */
const currentEnhance = computed(() => props.enhance || 'off')
const enhanceLabel = computed(() => {
  if (currentEnhance.value === 'lite') return '轻量'
  if (currentEnhance.value === 'standard') return '标准'
  if (currentEnhance.value === 'strong') return '强力'
  return '关闭'
})

/* ---------------- 插件（按用途分组） ---------------- */

type PluginPurpose = 'upscale' | 'hdr' | 'sharpen' | 'repair' | 'style' | 'other'

const PURPOSE_ORDER: { key: PluginPurpose; title: string; hint: string }[] = [
  { key: 'upscale', title: '超分', hint: '单选' },
  { key: 'hdr', title: 'HDR / 色彩', hint: '单选' },
  { key: 'sharpen', title: '锐化', hint: '可叠加' },
  { key: 'repair', title: '修复', hint: '可叠加' },
  { key: 'style', title: '调色 / 风格', hint: '可叠加' },
  { key: 'other', title: '其它', hint: '' },
]

/** 插件用途：取第一个带 category 的贡献项。 */
function pluginPurpose(plugin: PluginInfo): PluginPurpose {
  const entries = [
    ...plugin.shaders,
    ...plugin.videoFilters,
    ...plugin.audioFilters,
  ]
  const category = entries.find((entry) => entry.category)?.category
  if (
    category === 'upscale' ||
    category === 'hdr' ||
    category === 'sharpen' ||
    category === 'repair' ||
    category === 'style'
  ) {
    return category
  }
  return 'other'
}

/** 多预设插件（Anime4K / FSRCNNX 等）展开二级预设选择。 */
const presetOpenId = ref<string | null>(null)

function supportsPresets(plugin: PluginInfo) {
  return plugin.shaders.length > 1
}

/** 弹窗播放 / 收回内嵌：按当前窗口模式决定 emit 哪个事件 */
function onPopToggle() {
  if (props.allowPopIn) emit('pop-in')
  else emit('pop-out')
}

/** 小窗里原来的「放大窗口」改为收回详情页内嵌；普通独立窗口仍可缩回小窗 */
function onPipButton() {
  if (props.pip) emit('pop-in')
  else emit('toggle-pip')
}

function onPluginClick(plugin: PluginInfo) {
  if (supportsPresets(plugin)) {
    presetOpenId.value = presetOpenId.value === plugin.id ? null : plugin.id
    return
  }
  emit('toggle-plugin', plugin.id, !plugin.enabled)
}

function onPickPreset(plugin: PluginInfo, preset: string) {
  // 选择预设后保持子集展开，方便连续切换；再次点击当前预设 = 关闭该插件。
  const close = plugin.enabled && plugin.preset === preset
  emit('select-plugin-preset', plugin.id, close ? '' : preset)
}

function gpuLoadLabel(load?: string) {
  if (load === 'high') return '高负载'
  if (load === 'medium') return '中负载'
  if (load === 'low') return '低负载'
  return ''
}

function pluginSubLabel(plugin: PluginInfo) {
  if (supportsPresets(plugin)) {
    const current = plugin.shaders.find((shader) => shader.id === plugin.preset)
    return current?.name || (plugin.enabled ? '选择预设' : '预设')
  }
  return plugin.type === 'shader' ? '着色器' : plugin.type === 'filter' ? '滤镜' : '组合'
}

/** 只展示设置页已启用的滤镜，未启用项由设置页管理，避免播放器浮层出现未开启滤镜。 */
const visiblePluginItems = computed(() =>
  props.pluginItems.filter((plugin) => plugin.available === true || plugin.enabled),
)
/** 任一滤镜/画质插件处于启用状态（控制栏「滤镜」按钮的点击总开关状态） */
const hasActiveEnhance = computed(
  () => currentEnhance.value !== 'off' || visiblePluginItems.value.some((plugin) => plugin.enabled),
)
/** 当前启用的滤镜名称摘要（Anime4K / ArtCNN / FSRCNNX 等统一展示，不再只认 Anime4K 档位） */
const activeEnhanceLabel = computed(() => {
  const names = visiblePluginItems.value
    .filter((plugin) => plugin.enabled)
    .map((plugin) => plugin.name || plugin.id)
  if (names.length) {
    return names.length <= 2 ? names.join(' / ') : `${names[0]} 等 ${names.length} 项`
  }
  return currentEnhance.value === 'off' ? '' : `画质增强：${enhanceLabel.value}`
})

/** 按用途分组，只保留有插件的组。 */
const pluginGroups = computed(() => {
  const buckets = new Map<PluginPurpose, PluginInfo[]>()
  for (const plugin of visiblePluginItems.value) {
    const purpose = pluginPurpose(plugin)
    const list = buckets.get(purpose) ?? []
    list.push(plugin)
    buckets.set(purpose, list)
  }
  return PURPOSE_ORDER.map((group) => ({
    ...group,
    items: buckets.get(group.key) ?? [],
  })).filter((group) => group.items.length > 0)
})

/* ---------------- 倍速 ---------------- */

/** 可选倍速（mpv 支持 0.25–4.0，这里按从快到慢排列） */
const RATE_OPTIONS = [2, 1.5, 1.25, 1, 0.75, 0.5] as const

/** 当前倍速（做 0.01 容差，避免浮点比较失败） */
const currentRate = computed(() => {
  const value = props.state.rate || 1
  return value.toFixed(2)
})

function onSelectRate(value: number) {
  emit('rate', value)
  rateOpen.value = false
  moreRightSub.value = null
}

function episodeText(episode: Episode, index: number): string {
  return episode.title || `第${index + 1}集`
}
</script>

<template>
  <div
    ref="rootRef"
    class="player-controls"
    :class="{
      'is-visible': visible,
      'is-disabled': disabled,
      'is-mini': mini,
      'is-compact': compactLayout,
    }"
    role="toolbar"
    aria-label="播放控制条"
    @click.stop
    @mousedown.stop
    @dblclick.stop
  >
    <!-- 第一行：进度条（独立叶子组件，避免高频进度刷新带动整个控制条重渲染） -->
    <PlayerProgressBar
      :state="state"
      :disabled="disabled"
      :chapters="chapters"
      :highlight-points="highlightPoints"
      :preview="preview"
      @seek="(sec: number) => emit('seek', sec)"
    />

    <!-- 第二行：左操作区 / 右操作区 -->
    <div class="row buttons-row">
      <div class="btn-group btn-group-left">
        <!-- 左侧按钮被收起时，更多按钮贴在本组最右侧 -->
        <el-popover
          v-if="leftCollapsed.size > 0"
          v-model:visible="moreLeftOpen"
          placement="top-end"
          :width="208"
          trigger="click"
          :popper-style="POPOVER_STYLE"
          :show-arrow="false"
          popper-class="player-popover"
        >
          <template #reference>
            <button
              type="button"
              class="pc-btn more-left-btn"
              :disabled="disabled"
              aria-label="更多操作"
              title="更多操作"
            >
              <SolarIcon name="menu-dots" :size="18" />
            </button>
          </template>
          <div class="pop-head">
            <span>更多操作</span>
          </div>
          <div class="more-menu">
            <button
              v-if="hasButton('replay') && isLeftCollapsed('replay')"
              type="button"
              class="track-item"
              :disabled="disabled"
              @click="moreLeftOpen = false; emit('replay')"
            >
              <SolarIcon name="restart" :size="14" />
              <span class="track-text">重播</span>
            </button>
            <button
              v-if="hasButton('loop') && isLeftCollapsed('loop')"
              type="button"
              class="track-item"
              :class="{ 'is-current': loop }"
              :disabled="disabled"
              @click="moreLeftOpen = false; emit('toggle-loop')"
            >
              <SolarIcon name="repeat" :size="14" />
              <span class="track-text">{{ loop ? '关闭循环播放' : '开启循环播放' }}</span>
            </button>
            <button
              v-if="hasButton('intro') && isLeftCollapsed('intro')"
              type="button"
              class="track-item"
              :disabled="disabled"
              @click="moreLeftOpen = false; emit('set-intro')"
            >
              <SolarIcon name="flag" :size="14" />
              <span class="track-text">{{ introSet ? '重新设置片头' : '设置片头' }}</span>
              <span class="track-lang">{{ introLabel }}</span>
            </button>
            <button
              v-if="hasButton('intro') && isLeftCollapsed('intro') && introSet"
              type="button"
              class="track-item"
              :disabled="disabled"
              @click="moreLeftOpen = false; emit('clear-intro')"
            >
              <SolarIcon name="close" :size="14" />
              <span class="track-text">清除片头</span>
            </button>
            <button
              v-if="hasButton('outro') && isLeftCollapsed('outro')"
              type="button"
              class="track-item"
              :disabled="disabled"
              @click="moreLeftOpen = false; emit('set-outro')"
            >
              <SolarIcon name="flag-2" :size="14" />
              <span class="track-text">{{ outroSet ? '重新设置片尾' : '设置片尾' }}</span>
              <span class="track-lang">{{ outroLabel }}</span>
            </button>
            <button
              v-if="hasButton('outro') && isLeftCollapsed('outro') && outroSet"
              type="button"
              class="track-item"
              :disabled="disabled"
              @click="moreLeftOpen = false; emit('clear-outro')"
            >
              <SolarIcon name="close" :size="14" />
              <span class="track-text">清除片尾</span>
            </button>
            <button
              v-if="hasButton('episodes') && isLeftCollapsed('episodes') && episodesExternal"
              type="button"
              class="track-item"
              :disabled="disabled"
              aria-label="选集"
              title="选集"
              @click="moreLeftOpen = false; emit('episodes')"
            >
              <SolarIcon name="playlist" :size="14" />
              <span class="track-text">选集</span>
              <span class="track-lang">{{ episodes.length }} 集</span>
            </button>
            <el-popover
              v-else-if="hasButton('episodes') && isLeftCollapsed('episodes')"
              v-model:visible="moreEpisodesOpen"
              placement="right"
              :width="260"
              :popper-options="{ modifiers: [{ name: 'preventOverflow', options: { padding: 8, altAxis: true } }] }"
              trigger="click"
              :teleported="false"
              :popper-style="POPOVER_STYLE"
              :show-arrow="false"
              popper-class="player-popover"
            >
              <template #reference>
                <button
                  type="button"
                  class="track-item"
                  :disabled="disabled || !hasEpisodes"
                  aria-label="选集"
                  title="选集"
                >
                  <SolarIcon name="playlist" :size="14" />
                  <span class="track-text">选集</span>
                  <span class="track-lang">{{ episodes.length }} 集</span>
                </button>
              </template>
              <div class="pop-head">
                <span>选集</span>
                <span class="pop-count">共 {{ episodes.length }} 集</span>
              </div>
              <el-scrollbar max-height="240px">
                <div class="ep-list">
                  <button
                    v-for="(episode, index) in episodes"
                    :key="index"
                    type="button"
                    class="ep-item"
                    :class="{ 'is-current': index === activeEpisode }"
                    @click="onSelectEpisode(index)"
                  >
                    <span class="ep-item-text ellipsis-1">{{ episodeText(episode, index) }}</span>
                  </button>
                  <p v-if="!episodes.length" class="pop-empty">该线路暂无可播放剧集</p>
                </div>
              </el-scrollbar>
            </el-popover>
          </div>
        </el-popover>

        <!-- 上一集 -->
        <button
          v-if="hasButton('prev')"
          type="button"
          class="pc-btn"
          :disabled="disabled || !canPrev"
          aria-label="上一集"
          @click="emit('prev')"
        >
          <SolarIcon
            name="skip-previous"
            :size="18"
          />
        </button>

        <!-- 播放 / 暂停 -->
        <button
          v-if="hasButton('play')"
          type="button"
          class="pc-btn pc-btn-main"
          :disabled="disabled"
          :aria-label="isPlaying ? '暂停' : '播放'"
          :title="isPlaying ? '暂停' : '播放'"
          @click="emit('toggle')"
        >
          <MorphIcon
            :name="isPlaying ? 'pause' : 'play'"
            :size="22"
          />
        </button>

        <!-- 下一集 -->
        <button
          v-if="hasButton('next')"
          type="button"
          class="pc-btn"
          :disabled="disabled || !canNext"
          aria-label="下一集"
          @click="emit('next')"
        >
          <SolarIcon
            name="skip-next"
            :size="18"
          />
        </button>

        <!-- 重播 -->
        <button
          v-if="hasButton('replay') && !isLeftCollapsed('replay')"
          type="button"
          class="pc-btn"
          :disabled="disabled"
          aria-label="重播"
          @click="emit('replay')"
        >
          <SolarIcon
            name="restart"
            :size="18"
          />
        </button>

        <!-- 循环播放 -->
        <button
          v-if="hasButton('loop') && !isLeftCollapsed('loop')"
          type="button"
          class="pc-btn"
          :class="{ 'is-active': loop }"
          :disabled="disabled"
          :aria-pressed="loop"
          aria-label="循环播放"
          @click="emit('toggle-loop')"
        >
          <SolarIcon
            name="repeat"
            :size="18"
            :weight="loop ? 'line-duotone' : 'linear'"
          />
        </button>

        <!-- 选集（弹层） -->
        <button
          v-if="hasButton('episodes') && !isLeftCollapsed('episodes') && episodesExternal"
          type="button"
          class="pc-btn"
          :disabled="disabled"
          aria-label="选集"
          title="选集"
          @click="emit('episodes')"
        >
          <SolarIcon
            name="playlist"
            :size="18"
          />
        </button>
        <el-popover
          v-else-if="hasButton('episodes') && !isLeftCollapsed('episodes')"
          v-model:visible="episodesOpen"
          placement="top"
          :width="260"
          trigger="click"
          :popper-style="POPOVER_STYLE"
          :show-arrow="false"
          popper-class="player-popover"
        >
          <template #reference>
            <button
              type="button"
              class="pc-btn"
              :class="{ 'is-active': episodesOpen }"
              :disabled="disabled || !hasEpisodes"
              aria-label="选集"
              title="选集"
            >
              <SolarIcon
                name="playlist"
                :size="18"
              />
            </button>
          </template>
          <div class="pop-head">
            <span>选集</span>
            <span class="pop-count">共 {{ episodes.length }} 集</span>
          </div>
          <el-scrollbar max-height="240px">
            <div class="ep-list">
              <button
                v-for="(episode, index) in episodes"
                :key="index"
                type="button"
                class="ep-item"
                :class="{ 'is-current': index === activeEpisode }"
                @click="onSelectEpisode(index)"
              >
                <span class="ep-item-text ellipsis-1">{{ episodeText(episode, index) }}</span>
              </button>
              <p
                v-if="!episodes.length"
                class="pop-empty"
              >该线路暂无可播放剧集</p>
            </div>
          </el-scrollbar>
        </el-popover>

        <!-- 片头 / 片尾：点击图标即设为当前时间；已设置时显示时间，x 取消 -->
        <div
          v-if="hasButton('intro') && !isLeftCollapsed('intro')"
          class="mark-group"
          :class="{ 'is-disabled': disabled }"
          role="button"
          tabindex="0"
          :aria-label="introSet ? '重新设置片头为当前时间' : '设置当前时间为片头'"
          :title="introSet ? `重新设置为当前时间（当前 ${introLabel}）` : '设置当前时间为片头'"
          @click="!disabled && emit('set-intro')"
          @keydown.enter.prevent="!disabled && emit('set-intro')"
          @keydown.space.prevent="!disabled && emit('set-intro')"
        >
          <span class="mark-icon" :class="{ 'is-active': introSet }">
            <SolarIcon name="flag" :size="18" :weight="introSet ? 'line-duotone' : 'linear'" />
          </span>
          <template v-if="introSet">
            <span class="mark-time">{{ introLabel }}</span>
            <button
              type="button"
              class="mark-clear"
              :disabled="disabled"
              aria-label="取消片头"
              title="取消片头"
              @click.stop="emit('clear-intro')"
            >
              <SolarIcon name="close" :size="12" />
            </button>
          </template>
        </div>

        <!-- 片尾 -->
        <div
          v-if="hasButton('outro') && !isLeftCollapsed('outro')"
          class="mark-group mark-group--outro"
          :class="{ 'is-disabled': disabled }"
          role="button"
          tabindex="0"
          :aria-label="outroSet ? '重新设置片尾为当前时间' : '设置当前时间为片尾'"
          :title="outroSet ? `重新设置为当前时间（当前 ${outroLabel}）` : '设置当前时间为片尾'"
          @click="!disabled && emit('set-outro')"
          @keydown.enter.prevent="!disabled && emit('set-outro')"
          @keydown.space.prevent="!disabled && emit('set-outro')"
        >
          <span class="mark-icon" :class="{ 'is-active': outroSet }">
            <SolarIcon name="flag-2" :size="18" :weight="outroSet ? 'line-duotone' : 'linear'" />
          </span>
          <template v-if="outroSet">
            <span class="mark-time">{{ outroLabel }}</span>
            <button
              type="button"
              class="mark-clear"
              :disabled="disabled"
              aria-label="取消片尾"
              title="取消片尾"
              @click.stop="emit('clear-outro')"
            >
              <SolarIcon name="close" :size="12" />
            </button>
          </template>
        </div>
      </div>

      <span class="btn-spacer" />

      <form
        v-if="danmakuInput"
        class="danmaku-input-form"
        role="search"
        aria-label="发送弹幕"
        @submit.prevent="submitDanmaku"
      >
        <el-popover
          v-model:visible="danmakuEmojiOpen"
          placement="top-start"
          :width="344"
          trigger="click"
          :disabled="disabled"
          :popper-style="POPOVER_STYLE"
          :show-arrow="false"
          popper-class="player-popover danmaku-emoji-popover"
        >
          <template #reference>
            <button
              type="button"
              class="danmaku-emoji-btn"
              :class="{ 'is-active': danmakuEmojiOpen }"
              :disabled="disabled"
              aria-label="表情"
              title="表情"
            >
              <SolarIcon name="smile-circle" :size="17" />
            </button>
          </template>
          <div class="danmaku-emoji-panel" role="listbox" aria-label="选择表情">
            <button
              v-for="emoji in DANMAKU_EMOJI_OPTIONS"
              :key="emoji"
              type="button"
              class="danmaku-emoji-item"
              role="option"
              :aria-label="`插入表情 ${emoji}`"
              @click="insertDanmakuEmoji(emoji)"
            >
              {{ emoji }}
            </button>
          </div>
        </el-popover>
        <input
          ref="danmakuInputEl"
          v-model="danmakuText"
          class="danmaku-input"
          type="text"
          maxlength="50"
          autocomplete="off"
          spellcheck="false"
          :disabled="disabled"
          :placeholder="danmakuInputPlaceholder || '发一条友善的弹幕吧…'"
          aria-label="弹幕内容"
          @keydown="onDanmakuInputKeydown"
        />
        <button
          type="submit"
          class="danmaku-send-btn"
          :disabled="disabled || !danmakuText.trim()"
          aria-label="发送弹幕"
          title="发送弹幕"
        >
          <SolarIcon name="plane-3" :size="15" />
        </button>
      </form>

      <span v-if="danmakuInput" class="btn-spacer" />

      <div class="btn-group btn-group-right">
        <!-- 下载：hover 展开二级菜单（下载本集 / 下载全部）；点击图标直接下载当前集 -->
        <el-popover
          v-if="hasButton('download') && hasEpisodes && !isRightCollapsed('download')"
          v-model:visible="downloadOpen"
          placement="top"
          :width="210"
          trigger="hover"
          :show-after="80"
          :hide-after="120"
          :popper-style="POPOVER_STYLE"
          :show-arrow="false"
          popper-class="player-popover"
        >
          <template #reference>
            <button
              type="button"
              class="pc-btn download-btn"
              :class="{
                'is-active': downloadOpen,
                'is-downloading': downloadState === 'downloading',
                'is-download-paused': downloadState === 'paused',
              }"
              :disabled="disabled"
              aria-label="下载"
              title="下载（本集 / 全集）"
              @click="onDownloadButtonClick"
            >
              <SolarIcon name="download" :size="18" />
            </button>
          </template>

          <div class="pop-head">
            <span>下载</span>
            <span class="pop-count">{{ activeEpisode >= 0 ? `第 ${activeEpisode + 1} 集` : '当前集' }}</span>
          </div>
          <button
            type="button"
            class="track-item"
            :disabled="disabled"
            @click="onDownloadMenuItem('current')"
          >
            <SolarIcon name="download" :size="14" />
            <span class="track-text ellipsis-1">下载本集</span>
          </button>
          <button
            type="button"
            class="track-item"
            :disabled="disabled"
            @click="onDownloadMenuItem('all')"
          >
            <SolarIcon name="download-minimalistic" :size="14" />
            <span class="track-text ellipsis-1">下载全集</span>
          </button>
        </el-popover>

        <!-- 弹幕：悬停展开设置（与音量一致），点击按钮切换开关 -->
        <el-popover
          v-if="hasButton('danmaku') && !isRightCollapsed('danmaku')"
          v-model:visible="danmakuOpen"
          placement="top"
          :width="268"
          trigger="hover"
          :show-after="80"
          :hide-after="120"
          :popper-style="POPOVER_STYLE"
          :show-arrow="false"
          popper-class="player-popover"
        >
          <template #reference>
            <button
              type="button"
              class="pc-btn"
              :class="{ 'is-active': danmaku || danmakuOpen }"
              :disabled="disabled"
              :aria-pressed="danmaku"
              :aria-label="danmaku ? '关闭弹幕' : '开启弹幕'"
              :title="danmaku ? '关闭弹幕' : '开启弹幕'"
              @click="emit('toggle-danmaku')"
            >
              <SolarIcon
                name="chat-square-line"
                :size="18"
                :weight="danmaku ? 'line-duotone' : 'linear'"
              />
            </button>
          </template>
          <div class="pop-head">
            <span>弹幕设置</span>
            <span class="pop-count">{{ danmaku ? '已开启' : '已关闭' }}</span>
          </div>
          <div class="danmaku-settings">
            <div class="danmaku-setting-row">
              <span>显示区域</span>
              <div class="danmaku-area-segments" role="group" aria-label="弹幕显示区域">
                <button
                  v-for="option in [
                    { id: 'quarter', label: '25%' },
                    { id: 'half', label: '50%' },
                    { id: 'threeQuarter', label: '75%' },
                    { id: 'full', label: '100%' },
                  ]"
                  :key="option.id"
                  type="button"
                  class="danmaku-area-segment"
                  :class="{ 'is-current': danmakuArea === option.id }"
                  :aria-pressed="danmakuArea === option.id"
                  @click="
                    emit(
                      'set-danmaku-area',
                      option.id as 'quarter' | 'half' | 'threeQuarter' | 'full',
                    )
                  "
                >
                  {{ option.label }}
                </button>
              </div>
            </div>
            <div class="danmaku-setting-row">
              <span>字体</span>
              <div class="danmaku-area-segments danmaku-font-segments" role="group" aria-label="弹幕字体">
                <button
                  v-for="option in DANMAKU_FONT_OPTIONS"
                  :key="option.id"
                  type="button"
                  class="danmaku-area-segment"
                  :class="{ 'is-current': danmakuFontFamily === option.id }"
                  :aria-pressed="danmakuFontFamily === option.id"
                  @click="emit('set-danmaku-font-family', option.id)"
                >
                  {{ option.label }}
                </button>
              </div>
            </div>
            <div class="danmaku-setting-row">
              <span>粗细</span>
              <div class="danmaku-area-segments danmaku-weight-segments" role="group" aria-label="弹幕粗细">
                <button
                  v-for="option in DANMAKU_WEIGHT_OPTIONS"
                  :key="option.value"
                  type="button"
                  class="danmaku-area-segment"
                  :class="{ 'is-current': danmakuFontWeight === option.value }"
                  :aria-pressed="danmakuFontWeight === option.value"
                  @click="emit('set-danmaku-font-weight', option.value)"
                >
                  {{ option.label }}
                </button>
              </div>
            </div>
            <div class="danmaku-setting-row">
              <span>颜色</span>
              <div class="danmaku-color-swatches" role="group" aria-label="弹幕颜色">
                <button
                  v-for="option in DANMAKU_COLOR_OPTIONS"
                  :key="option.value"
                  type="button"
                  class="danmaku-color-swatch"
                  :class="{ 'is-current': String(danmakuColor).toLowerCase() === option.value }"
                  :style="{ '--swatch-color': option.value }"
                  :aria-label="option.label"
                  :title="option.label"
                  :aria-pressed="String(danmakuColor).toLowerCase() === option.value"
                  @click="emit('set-danmaku-color', option.value)"
                ></button>
              </div>
            </div>
            <label class="danmaku-setting-slider">
              <span class="danmaku-setting-label">
                不透明度
                <em>{{ Math.round(danmakuOpacity * 100) }}%</em>
              </span>
              <el-slider
                :model-value="Math.round(danmakuOpacity * 100)"
                :min="10"
                :max="100"
                :step="1"
                :show-tooltip="false"
                :disabled="disabled"
                @update:model-value="onDanmakuOpacity"
              />
            </label>
            <label class="danmaku-setting-slider">
              <span class="danmaku-setting-label">
                滚动速度
                <em>{{ danmakuSpeed }} px/s</em>
              </span>
              <el-slider
                :model-value="danmakuSpeed"
                :min="60"
                :max="320"
                :step="10"
                :show-tooltip="false"
                :disabled="disabled"
                @update:model-value="onDanmakuSpeed"
              />
            </label>
            <label class="danmaku-setting-slider">
              <span class="danmaku-setting-label">
                字号
                <em>{{ danmakuFontSize }} px</em>
              </span>
              <el-slider
                :model-value="danmakuFontSize"
                :min="12"
                :max="30"
                :step="1"
                :show-tooltip="false"
                :disabled="disabled"
                @update:model-value="onDanmakuFontSize"
              />
            </label>
          </div>
        </el-popover>

        <!-- 迷你进度条开关（仅插件显式声明时显示） -->
        <button
          v-if="buttons?.includes('mini-progress') && !isRightCollapsed('mini-progress')"
          type="button"
          class="pc-btn mini-progress-btn"
          :class="{ 'is-active': miniProgress }"
          :disabled="disabled"
          :aria-pressed="miniProgress"
          aria-label="迷你进度条"
          title="迷你进度条"
          @click="emit('toggle-mini-progress')"
        >
          <SolarIcon
            name="panel-bottom"
            :size="18"
            :weight="miniProgress ? 'line-duotone' : 'linear'"
          />
        </button>

        <!-- 字幕：悬停展开轨道配置，点击按钮开关（主开关交给父组件记住上次字幕轨） -->
        <el-popover
          v-if="hasButton('subtitle') && !isRightCollapsed('subtitle')"
          v-model:visible="subtitleOpen"
          placement="top"
          :width="220"
          trigger="hover"
          :show-after="80"
          :hide-after="120"
          :popper-style="POPOVER_STYLE"
          :show-arrow="false"
          popper-class="player-popover"
        >
          <template #reference>
            <button
              type="button"
              class="pc-btn"
              :class="{ 'is-active': Boolean(activeSubtitle) || subtitleOpen }"
              :disabled="disabled"
              :aria-pressed="Boolean(activeSubtitle)"
              aria-label="字幕"
              :title="activeSubtitle ? '关闭字幕' : '开启字幕'"
              @click="emit('toggle-subtitle')"
            >
              <SolarIcon
                name="subtitles"
                :size="18"
                :weight="activeSubtitle ? 'line-duotone' : 'linear'"
              />
            </button>
          </template>
          <div class="pop-head">
            <span>字幕</span>
            <span class="pop-count">{{ subtitleTracks.length ? `${subtitleTracks.length} 条` : '默认' }}</span>
          </div>
          <el-scrollbar max-height="240px">
            <div class="track-list">
              <button
                type="button"
                class="track-item"
                :class="{ 'is-current': !activeSubtitle }"
                @click="onSelectSubtitle('')"
              >
                <SolarIcon
                  v-if="!activeSubtitle"
                  name="check-circle"
                  :size="14"
                />
                <span class="track-text ellipsis-1">关闭字幕</span>
              </button>
              <button
                v-for="track in subtitleTracks"
                :key="track.id"
                type="button"
                class="track-item"
                :class="{ 'is-current': track.id === activeSubtitle }"
                @click="onSelectSubtitle(track.id)"
              >
                <SolarIcon
                  v-if="track.id === activeSubtitle"
                  name="check-circle"
                  :size="14"
                />
                <span class="track-text ellipsis-1">{{ track.label }}</span>
                <span
                  v-if="track.lang"
                  class="track-lang"
                >{{ track.lang }}</span>
                <span
                  v-if="track.external"
                  class="track-tag"
                >外挂</span>
              </button>
              <p
                v-if="!subtitleTracks.length"
                class="pop-empty"
              >暂无可用字幕</p>
            </div>
          </el-scrollbar>
          <button
            type="button"
            class="track-add"
            :disabled="disabled"
            title="选择本地字幕文件（srt / ass / vtt 等）"
            @click="onLoadSubtitle"
          >
            <SolarIcon
              name="add"
              :size="14"
            />
            <span class="track-text">加载本地字幕…</span>
          </button>
          <button
            type="button"
            class="track-add"
            :disabled="disabled"
            title="在线搜索字幕（SubHD）"
            @click="onSearchOnlineSubtitle"
          >
            <SolarIcon
              name="magnifier"
              :size="14"
            />
            <span class="track-text">在线搜索字幕…</span>
          </button>
        </el-popover>

        <!-- 音轨 -->
        <el-popover
          v-if="hasButton('audio') && !isRightCollapsed('audio')"
          v-model:visible="audioOpen"
          placement="top"
          :width="220"
          trigger="click"
          :popper-style="POPOVER_STYLE"
          :show-arrow="false"
          popper-class="player-popover"
        >
          <template #reference>
            <button
              type="button"
              class="pc-btn"
              :class="{ 'is-active': Boolean(activeAudio) }"
              aria-label="音轨"
              title="音轨"
            >
              <SolarIcon
                name="music-note-slider"
                :size="18"
              />
            </button>
          </template>
          <div class="pop-head">
            <span>音轨</span>
            <span class="pop-count">{{ audioTracks.length ? `${audioTracks.length} 条` : '默认' }}</span>
          </div>
          <el-scrollbar max-height="240px">
            <div class="track-list">
              <button
                v-for="track in audioTracks"
                :key="track.id"
                type="button"
                class="track-item"
                :class="{ 'is-current': track.id === activeAudio }"
                @click="onSelectAudio(track.id)"
              >
                <SolarIcon
                  v-if="track.id === activeAudio"
                  name="check-circle"
                  :size="14"
                />
                <span class="track-text ellipsis-1">{{ track.label }}</span>
                <span
                  v-if="track.lang"
                  class="track-lang"
                >{{ track.lang }}</span>
              </button>
              <p
                v-if="!audioTracks.length"
                class="pop-empty"
              >暂无其它音轨</p>
            </div>
          </el-scrollbar>
        </el-popover>

        <!-- 分辨率 -->
        <el-popover
          v-if="hasButton('quality') && qualities.length && !isRightCollapsed('quality')"
          v-model:visible="qualityOpen"
          placement="top"
          :width="236"
          trigger="click"
          :popper-style="POPOVER_STYLE"
          :show-arrow="false"
          popper-class="player-popover"
        >
          <template #reference>
            <button
              type="button"
              class="pc-btn quality-btn"
              :class="{ 'is-active': qualityOpen || Boolean(activeQuality) }"
              :disabled="disabled"
              aria-label="分辨率"
              title="分辨率"
            >
              <SolarIcon name="monitor" :size="18" />
              <span class="quality-text">{{ activeQualityLabel }}</span>
            </button>
          </template>
          <div class="pop-head">
            <span>分辨率</span>
            <span class="pop-count">{{ qualities.length }} 档</span>
          </div>
          <div class="track-list">
            <button
              v-for="item in qualities"
              :key="item.id"
              type="button"
              class="track-item"
              :class="{ 'is-current': item.id === activeQuality }"
              @click="onSelectQuality(item.id)"
            >
              <SolarIcon
                v-if="item.id === activeQuality"
                name="check-circle"
                :size="14"
              />
              <span class="track-text ellipsis-1">{{ item.label }}</span>
              <span v-if="item.badge" class="track-tag">{{ item.badge }}</span>
              <span v-if="item.detail" class="track-lang">{{ item.detail }}</span>
            </button>
          </div>
        </el-popover>

        <!-- 滤镜 / 画质增强：悬停展开可配置项，点击按钮一键关闭/恢复上次启用项 -->
        <el-popover
          v-if="hasButton('enhance')"
          v-model:visible="enhanceOpen"
          placement="top"
          :width="230"
          trigger="hover"
          :show-after="80"
          :hide-after="120"
          :popper-style="POPOVER_STYLE"
          :show-arrow="false"
          popper-class="player-popover"
        >
          <template #reference>
            <button
              type="button"
              class="pc-btn"
              :class="{
                'is-active': hasActiveEnhance || enhanceOpen,
                'pc-collapsed': isRightCollapsed('enhance'),
              }"
              :disabled="disabled"
              :aria-pressed="hasActiveEnhance"
              aria-label="滤镜与画质增强"
              :title="hasActiveEnhance ? (activeEnhanceLabel ? `关闭全部滤镜（${activeEnhanceLabel}）` : '关闭全部滤镜') : '恢复上次滤镜'"
              @click="emit('toggle-filters')"
            >
              <SolarIcon
                name="high-quality"
                :size="18"
                :weight="hasActiveEnhance ? 'line-duotone' : 'linear'"
              />
            </button>
          </template>
          <template v-if="visiblePluginItems.length">
            <div class="pop-head pop-head--plugins">
              <span>插件</span>
              <span class="pop-count">{{ visiblePluginItems.filter((item) => item.enabled).length }} 个启用</span>
            </div>
            <el-scrollbar max-height="220px">
              <div class="track-list track-list--plugins">
              <section
                v-for="group in pluginGroups"
                :key="group.key"
                class="plugin-group"
              >
                <div class="plugin-group-head">
                  <span>{{ group.title }}</span>
                  <span v-if="group.hint" class="plugin-group-hint">{{ group.hint }}</span>
                </div>
                <div v-for="plugin in group.items" :key="plugin.id" class="plugin-entry">
                  <button
                    type="button"
                    class="track-item"
                    :class="{ 'is-current': plugin.enabled }"
                    :title="plugin.error || plugin.description || plugin.name"
                    @click="onPluginClick(plugin)"
                  >
                    <SolarIcon
                      v-if="plugin.enabled"
                      name="check-circle"
                      :size="14"
                    />
                    <span class="track-text ellipsis-1">{{ plugin.name || plugin.id }}</span>
                    <span
                      v-if="plugin.videoFilters.length > 0"
                      class="plugin-decode is-soft"
                      title="启用后会切到 CPU 软解（lavfi 视频滤镜）"
                    >
                      软解
                    </span>
                    <span class="track-lang">{{ pluginSubLabel(plugin) }}</span>
                  </button>
                  <div v-if="presetOpenId === plugin.id" class="plugin-presets">
                    <button
                      v-for="shader in plugin.shaders"
                      :key="shader.id"
                      type="button"
                      class="track-item plugin-preset"
                      :class="{ 'is-current': plugin.enabled && plugin.preset === shader.id }"
                      :title="shader.gpuLoad ? `GPU 负载：${shader.gpuLoad}` : ''"
                      @click="onPickPreset(plugin, shader.id)"
                    >
                      <SolarIcon
                        v-if="plugin.enabled && plugin.preset === shader.id"
                        name="check-circle"
                        :size="14"
                      />
                      <span class="track-text ellipsis-1">{{ shader.name || shader.id }}</span>
                      <span v-if="gpuLoadLabel(shader.gpuLoad)" class="track-lang">
                        {{ gpuLoadLabel(shader.gpuLoad) }}
                      </span>
                    </button>
                  </div>
                </div>
              </section>
              </div>
            </el-scrollbar>
          </template>
          <p v-else class="pop-empty">设置中未启用任何滤镜</p>
        </el-popover>

        <!-- 倍速 -->
        <el-popover
          v-if="hasButton('rate')"
          v-model:visible="rateOpen"
          placement="top"
          :width="140"
          trigger="click"
          :popper-style="POPOVER_STYLE"
          :show-arrow="false"
          popper-class="player-popover"
        >
          <template #reference>
            <button
              type="button"
              class="pc-btn rate-btn"
              :class="{ 'is-active': Math.abs(state.rate - 1) > 0.01, 'pc-collapsed': isRightCollapsed('rate') }"
              :disabled="disabled"
              :aria-label="`播放倍速 ${currentRate}x`"
              title="播放倍速"
            >
              <SolarIcon
                name="playback-speed"
                :size="18"
                :weight="Math.abs(state.rate - 1) > 0.01 ? 'line-duotone' : 'linear'"
              />
              <span class="rate-text">{{ Number(currentRate) }}x</span>
            </button>
          </template>
          <div class="pop-head">
            <span>播放倍速</span>
            <span class="pop-count">{{ Number(currentRate) }}x</span>
          </div>
          <div class="track-list">
            <button
              v-for="rate in RATE_OPTIONS"
              :key="rate"
              type="button"
              class="track-item"
              :class="{ 'is-current': Math.abs(state.rate - rate) < 0.01 }"
              @click="onSelectRate(rate)"
            >
              <SolarIcon
                v-if="Math.abs(state.rate - rate) < 0.01"
                name="check-circle"
                :size="14"
              />
              <span class="track-text ellipsis-1">{{ rate }}x</span>
            </button>
          </div>
        </el-popover>

        <!-- 音量：鼠标移入展开滑杆，点击图标静音/取消静音 -->
        <el-popover
          v-if="hasButton('volume')"
          v-model:visible="volumeOpen"
          placement="top"
          :width="34"
          trigger="hover"
          :show-after="80"
          :hide-after="120"
          :popper-style="POPOVER_STYLE"
          :show-arrow="false"
          popper-class="player-popover player-popover-volume"
        >
          <template #reference>
            <button
              type="button"
              class="pc-btn"
              :class="{ 'is-active': volumeOpen || state.muted }"
              :disabled="disabled"
              :aria-label="state.muted ? '取消静音' : '静音'"
              :title="state.muted ? '取消静音' : '静音'"
              @click="emit('mute')"
            >
              <SolarIcon
                :name="volumeIcon"
                :size="18"
              />
            </button>
          </template>
          <div class="volume-panel">
            <el-slider
              v-model="volumeValue"
              vertical
              height="104px"
              :show-tooltip="false"
              :disabled="disabled"
              aria-label="音量"
              @change="onVolumeChange"
            />
            <span class="volume-num">{{ volumeValue }}%</span>
          </div>
        </el-popover>

        <!-- 小窗：收回内嵌。普通独立窗口：缩回置顶小窗 -->
        <button
          v-if="hasButton('pip') && allowPip && !isRightCollapsed('pip')"
          type="button"
          class="pc-btn"
          :disabled="disabled"
          :aria-label="pip ? '收回内嵌' : '小窗播放'"
          @click="onPipButton"
        >
          <MorphIcon
            :name="pip ? 'quit-pip' : 'to-pip'"
            :size="18"
          />
        </button>

        <!-- 弹窗播放 / 收回内嵌。小窗已由上面的按钮收回，这里不再重复 -->
        <button
          v-if="hasButton('pip') && (allowPopOut || allowPopIn) && !(allowPip && pip) && !isRightCollapsed('pip')"
          type="button"
          class="pc-btn"
          :disabled="disabled"
          :aria-label="allowPopIn ? '收回内嵌播放' : '小窗播放'"
          @click="onPopToggle"
        >
          <MorphIcon
            :name="allowPopIn ? 'quit-pip' : 'to-pip'"
            :size="18"
          />
        </button>

        <!-- 全屏 -->
        <button
          v-if="hasButton('fullscreen')"
          type="button"
          class="pc-btn"
          :aria-label="fullscreen ? '退出全屏' : '全屏'"
          @click="emit('fullscreen')"
        >
          <MorphIcon
            :name="fullscreen ? 'quit-full-screen' : 'full-screen'"
            :size="18"
          />
        </button>

        <!-- 右侧按钮被收起时，更多按钮贴在本组最左侧 -->
        <el-popover
          v-if="rightCollapsed.size > 0"
          v-model:visible="moreRightOpen"
          placement="top"
          :width="200"
          :popper-options="{ modifiers: [{ name: 'preventOverflow', options: { padding: 8 } }] }"
          trigger="click"
          :popper-style="POPOVER_STYLE"
          :show-arrow="false"
          popper-class="player-popover more-right-popover"
        >
          <template #reference>
            <button
              type="button"
              class="pc-btn more-right-btn"
              :disabled="disabled"
              aria-label="更多操作"
              title="更多操作"
            >
              <SolarIcon name="menu-dots" :size="18" />
            </button>
          </template>
          <div class="pop-head">
            <span>更多操作</span>
          </div>
          <div class="more-menu">
            <!-- 弹幕：收进更多菜单后仍保留悬停设置，点击切换开关 -->
            <el-popover
              v-if="hasButton('danmaku') && isRightCollapsed('danmaku')"
              v-model:visible="moreDanmakuOpen"
              placement="left"
              :width="268"
              :popper-options="{ modifiers: [{ name: 'preventOverflow', options: { padding: 8, altAxis: true } }] }"
              trigger="hover"
              :show-after="80"
              :hide-after="120"
              :teleported="false"
              :popper-style="POPOVER_STYLE"
              :show-arrow="false"
              popper-class="player-popover"
            >
              <template #reference>
                <button
                  type="button"
                  class="track-item"
                  :class="{ 'is-current': danmaku || moreDanmakuOpen }"
                  :disabled="disabled"
                  :aria-pressed="danmaku"
                  :aria-label="danmaku ? '关闭弹幕' : '开启弹幕'"
                  @click="emit('toggle-danmaku')"
                >
                  <SolarIcon
                    name="chat-square-line"
                    :size="14"
                    :weight="danmaku ? 'line-duotone' : 'linear'"
                  />
                  <span class="track-text">{{ danmaku ? '关闭弹幕' : '开启弹幕' }}</span>
                </button>
              </template>
              <div class="pop-head">
                <span>弹幕设置</span>
                <span class="pop-count">{{ danmaku ? '已开启' : '已关闭' }}</span>
              </div>
              <div class="danmaku-settings">
                <div class="danmaku-setting-row">
                  <span>显示区域</span>
                  <div class="danmaku-area-segments" role="group" aria-label="弹幕显示区域">
                    <button
                      v-for="option in [
                        { id: 'quarter', label: '25%' },
                        { id: 'half', label: '50%' },
                        { id: 'threeQuarter', label: '75%' },
                        { id: 'full', label: '100%' },
                      ]"
                      :key="option.id"
                      type="button"
                      class="danmaku-area-segment"
                      :class="{ 'is-current': danmakuArea === option.id }"
                      :aria-pressed="danmakuArea === option.id"
                      @click="
                        emit(
                          'set-danmaku-area',
                          option.id as 'quarter' | 'half' | 'threeQuarter' | 'full',
                        )
                      "
                    >
                      {{ option.label }}
                    </button>
                  </div>
                </div>
                <div class="danmaku-setting-row">
                  <span>字体</span>
                  <div class="danmaku-area-segments danmaku-font-segments" role="group" aria-label="弹幕字体">
                    <button
                      v-for="option in DANMAKU_FONT_OPTIONS"
                      :key="option.id"
                      type="button"
                      class="danmaku-area-segment"
                      :class="{ 'is-current': danmakuFontFamily === option.id }"
                      :aria-pressed="danmakuFontFamily === option.id"
                      @click="emit('set-danmaku-font-family', option.id)"
                    >
                      {{ option.label }}
                    </button>
                  </div>
                </div>
                <div class="danmaku-setting-row">
                  <span>粗细</span>
                  <div class="danmaku-area-segments danmaku-weight-segments" role="group" aria-label="弹幕粗细">
                    <button
                      v-for="option in DANMAKU_WEIGHT_OPTIONS"
                      :key="option.value"
                      type="button"
                      class="danmaku-area-segment"
                      :class="{ 'is-current': danmakuFontWeight === option.value }"
                      :aria-pressed="danmakuFontWeight === option.value"
                      @click="emit('set-danmaku-font-weight', option.value)"
                    >
                      {{ option.label }}
                    </button>
                  </div>
                </div>
                <div class="danmaku-setting-row">
                  <span>颜色</span>
                  <div class="danmaku-color-swatches" role="group" aria-label="弹幕颜色">
                    <button
                      v-for="option in DANMAKU_COLOR_OPTIONS"
                      :key="option.value"
                      type="button"
                      class="danmaku-color-swatch"
                      :class="{ 'is-current': String(danmakuColor).toLowerCase() === option.value }"
                      :style="{ '--swatch-color': option.value }"
                      :aria-label="option.label"
                      :title="option.label"
                      :aria-pressed="String(danmakuColor).toLowerCase() === option.value"
                      @click="emit('set-danmaku-color', option.value)"
                    ></button>
                  </div>
                </div>
                <label class="danmaku-setting-slider">
                  <span class="danmaku-setting-label">
                    不透明度
                    <em>{{ Math.round(danmakuOpacity * 100) }}%</em>
                  </span>
                  <el-slider
                    :model-value="Math.round(danmakuOpacity * 100)"
                    :min="10"
                    :max="100"
                    :step="1"
                    :show-tooltip="false"
                    :disabled="disabled"
                    @update:model-value="onDanmakuOpacity"
                  />
                </label>
                <label class="danmaku-setting-slider">
                  <span class="danmaku-setting-label">
                    滚动速度
                    <em>{{ danmakuSpeed }} px/s</em>
                  </span>
                  <el-slider
                    :model-value="danmakuSpeed"
                    :min="60"
                    :max="320"
                    :step="10"
                    :show-tooltip="false"
                    :disabled="disabled"
                    @update:model-value="onDanmakuSpeed"
                  />
                </label>
                <label class="danmaku-setting-slider">
                  <span class="danmaku-setting-label">
                    字号
                    <em>{{ danmakuFontSize }} px</em>
                  </span>
                  <el-slider
                    :model-value="danmakuFontSize"
                    :min="12"
                    :max="30"
                    :step="1"
                    :show-tooltip="false"
                    :disabled="disabled"
                    @update:model-value="onDanmakuFontSize"
                  />
                </label>
              </div>
            </el-popover>
            <!-- 滤镜 / 画质增强：二级浮层挂在菜单项上，菜单本身保持打开；点击菜单项一键开关全部滤镜 -->
            <el-popover
              v-if="hasButton('enhance') && isRightCollapsed('enhance')"
              v-model:visible="moreEnhanceOpen"
              placement="left"
              :width="200"
              :popper-options="{ modifiers: [{ name: 'preventOverflow', options: { padding: 8, altAxis: true } }] }"
              trigger="hover"
              :show-after="80"
              :hide-after="120"
              :teleported="false"
              :popper-style="POPOVER_STYLE"
              :show-arrow="false"
              popper-class="player-popover"
            >
              <template #reference>
                <button
                  type="button"
                  class="track-item"
                  :class="{ 'is-current': hasActiveEnhance || moreEnhanceOpen }"
                  :disabled="disabled"
                  :aria-pressed="hasActiveEnhance"
                  @click="emit('toggle-filters')"
                >
                  <SolarIcon name="high-quality" :size="14" />
                  <span class="track-text">滤镜与画质增强</span>
                  <span class="track-lang">{{ hasActiveEnhance ? '已开启' : '已关闭' }}</span>
                </button>
              </template>
              <div class="pop-head pop-head--plugins">
                <span>插件</span>
                <span class="pop-count">{{ visiblePluginItems.filter((item) => item.enabled).length }} 个启用</span>
              </div>
              <el-scrollbar v-if="visiblePluginItems.length" max-height="220px">
                <div class="track-list track-list--plugins">
                <section
                  v-for="group in pluginGroups"
                  :key="group.key"
                  class="plugin-group"
                >
                  <div class="plugin-group-head">
                    <span>{{ group.title }}</span>
                    <span v-if="group.hint" class="plugin-group-hint">{{ group.hint }}</span>
                  </div>
                  <div v-for="plugin in group.items" :key="plugin.id" class="plugin-entry">
                    <button
                      type="button"
                      class="track-item"
                      :class="{ 'is-current': plugin.enabled }"
                      :title="plugin.error || plugin.description || plugin.name"
                      @click="onPluginClick(plugin)"
                    >
                      <SolarIcon
                        v-if="plugin.enabled"
                        name="check-circle"
                        :size="14"
                      />
                      <span class="track-text ellipsis-1">{{ plugin.name || plugin.id }}</span>
                      <span
                        v-if="plugin.videoFilters.length > 0"
                        class="plugin-decode is-soft"
                        title="启用后会切到 CPU 软解（lavfi 视频滤镜）"
                      >
                        软解
                      </span>
                      <span class="track-lang">{{ pluginSubLabel(plugin) }}</span>
                    </button>
                    <div v-if="presetOpenId === plugin.id" class="plugin-presets">
                      <button
                        v-for="shader in plugin.shaders"
                        :key="shader.id"
                        type="button"
                        class="track-item plugin-preset"
                        :class="{ 'is-current': plugin.enabled && plugin.preset === shader.id }"
                        :title="shader.gpuLoad ? `GPU 负载：${shader.gpuLoad}` : ''"
                        @click="onPickPreset(plugin, shader.id)"
                      >
                        <SolarIcon
                          v-if="plugin.enabled && plugin.preset === shader.id"
                          name="check-circle"
                          :size="14"
                        />
                        <span class="track-text ellipsis-1">{{ shader.name || shader.id }}</span>
                        <span v-if="gpuLoadLabel(shader.gpuLoad)" class="track-lang">
                          {{ gpuLoadLabel(shader.gpuLoad) }}
                        </span>
                      </button>
                    </div>
                  </div>
                </section>
                </div>
              </el-scrollbar>
              <p v-else class="pop-empty">设置中未启用任何滤镜</p>
            </el-popover>

            <!-- 播放倍速：同样作为二级浮层 -->
            <el-popover
              v-if="hasButton('rate') && isRightCollapsed('rate')"
              v-model:visible="moreRateOpen"
              placement="left-start"
              :width="140"
              trigger="click"
              :teleported="false"
              :popper-style="POPOVER_STYLE"
              :show-arrow="false"
              popper-class="player-popover"
            >
              <template #reference>
                <button
                  type="button"
                  class="track-item"
                  :class="{ 'is-current': Math.abs(state.rate - 1) > 0.01 }"
                  :disabled="disabled"
                >
                  <SolarIcon name="playback-speed" :size="14" />
                  <span class="track-text">播放倍速</span>
                  <span class="track-lang">{{ Number(currentRate) }}x</span>
                </button>
              </template>
              <div class="pop-head">
                <span>播放倍速</span>
                <span class="pop-count">{{ Number(currentRate) }}x</span>
              </div>
              <div class="track-list">
                <button
                  v-for="rate in RATE_OPTIONS"
                  :key="rate"
                  type="button"
                  class="track-item"
                  :class="{ 'is-current': Math.abs(state.rate - rate) < 0.01 }"
                  @click="onSelectRate(rate)"
                >
                  <SolarIcon
                    v-if="Math.abs(state.rate - rate) < 0.01"
                    name="check-circle"
                    :size="14"
                  />
                  <span class="track-text ellipsis-1">{{ rate }}x</span>
                </button>
              </div>
            </el-popover>

            <!-- 下载（收进更多菜单后）：本集 / 全部 -->
            <el-popover
              v-if="hasButton('download') && isRightCollapsed('download') && hasEpisodes"
              v-model:visible="moreDownloadOpen"
              placement="left"
              :width="200"
              :popper-options="{ modifiers: [{ name: 'preventOverflow', options: { padding: 8, altAxis: true } }] }"
              trigger="click"
              :teleported="false"
              :popper-style="POPOVER_STYLE"
              :show-arrow="false"
              popper-class="player-popover"
            >
              <template #reference>
                <button
                  type="button"
                  class="track-item"
                  :class="{ 'is-current': moreDownloadOpen }"
                  :disabled="disabled"
                  aria-label="下载"
                >
                  <SolarIcon name="download" :size="14" />
                  <span class="track-text">下载</span>
                  <span class="track-lang">本集 / 全部</span>
                </button>
              </template>
              <div class="pop-head">
                <span>下载</span>
                <span class="pop-count">{{ activeEpisode >= 0 ? `第 ${activeEpisode + 1} 集` : '当前集' }}</span>
              </div>
              <button
                type="button"
                class="track-item"
                :disabled="disabled"
                @click="moreRightOpen = false; emit('download-current')"
              >
                <SolarIcon name="download" :size="14" />
                <span class="track-text ellipsis-1">下载本集</span>
              </button>
              <button
                type="button"
                class="track-item"
                :disabled="disabled"
                @click="moreRightOpen = false; emit('download-all')"
              >
                <SolarIcon name="download-minimalistic" :size="14" />
                <span class="track-text ellipsis-1">下载全集</span>
              </button>
            </el-popover>

            <!-- 迷你进度条 -->
            <button
              v-if="buttons?.includes('mini-progress') && isRightCollapsed('mini-progress')"
              type="button"
              class="track-item"
              :class="{ 'is-current': miniProgress }"
              :disabled="disabled"
              @click="emit('toggle-mini-progress')"
            >
              <SolarIcon
                name="panel-bottom"
                :size="14"
                :weight="miniProgress ? 'line-duotone' : 'linear'"
              />
              <span class="track-text">迷你进度条</span>
              <span class="track-lang">{{ miniProgress ? '已开启' : '已关闭' }}</span>
            </button>

            <!-- 字幕：二级浮层悬停展开轨道列表，点击菜单项切换主开关 -->
            <el-popover
              v-if="hasButton('subtitle') && isRightCollapsed('subtitle')"
              v-model:visible="moreSubtitleOpen"
              placement="left"
              :width="236"
              :popper-options="{ modifiers: [{ name: 'preventOverflow', options: { padding: 8, altAxis: true } }] }"
              trigger="hover"
              :show-after="80"
              :hide-after="120"
              :teleported="false"
              :popper-style="POPOVER_STYLE"
              :show-arrow="false"
              popper-class="player-popover"
            >
              <template #reference>
                <button
                  type="button"
                  class="track-item"
                  :class="{ 'is-current': Boolean(activeSubtitle) || moreSubtitleOpen }"
                  :disabled="disabled"
                  :aria-pressed="Boolean(activeSubtitle)"
                  aria-label="字幕"
                  @click="emit('toggle-subtitle')"
                >
                  <SolarIcon name="subtitles" :size="14" />
                  <span class="track-text">字幕</span>
                  <span class="track-lang">{{ activeSubtitle ? '已开启' : '已关闭' }}</span>
                </button>
              </template>
              <div class="pop-head">
                <span>字幕</span>
                <span class="pop-count">{{ subtitleTracks.length ? `${subtitleTracks.length} 条` : '默认' }}</span>
              </div>
              <el-scrollbar max-height="240px">
                <div class="track-list">
                  <button
                    type="button"
                    class="track-item"
                    :class="{ 'is-current': !activeSubtitle }"
                    @click="onSelectSubtitle('')"
                  >
                    <SolarIcon v-if="!activeSubtitle" name="check-circle" :size="14" />
                    <span class="track-text ellipsis-1">关闭字幕</span>
                  </button>
                  <button
                    v-for="track in subtitleTracks"
                    :key="track.id"
                    type="button"
                    class="track-item"
                    :class="{ 'is-current': track.id === activeSubtitle }"
                    @click="onSelectSubtitle(track.id)"
                  >
                    <SolarIcon
                      v-if="track.id === activeSubtitle"
                      name="check-circle"
                      :size="14"
                    />
                    <span class="track-text ellipsis-1">{{ track.label }}</span>
                    <span v-if="track.lang" class="track-lang">{{ track.lang }}</span>
                    <span v-if="track.external" class="track-tag">外挂</span>
                  </button>
                  <p v-if="!subtitleTracks.length" class="pop-empty">暂无可用字幕</p>
                </div>
              </el-scrollbar>
              <button
                type="button"
                class="track-add"
                :disabled="disabled"
                title="选择本地字幕文件（srt / ass / vtt 等）"
                @click="onLoadSubtitle"
              >
                <SolarIcon name="add" :size="14" />
                <span class="track-text">加载本地字幕文件</span>
              </button>
              <button
                type="button"
                class="track-add"
                :disabled="disabled"
                title="在线搜索字幕（SubHD）"
                @click="onSearchOnlineSubtitle"
              >
                <SolarIcon name="magnifier" :size="14" />
                <span class="track-text">在线搜索字幕</span>
              </button>
            </el-popover>

            <!-- 音轨 -->
            <el-popover
              v-if="hasButton('audio') && isRightCollapsed('audio')"
              v-model:visible="moreAudioOpen"
              placement="left"
              :width="220"
              :popper-options="{ modifiers: [{ name: 'preventOverflow', options: { padding: 8, altAxis: true } }] }"
              trigger="click"
              :teleported="false"
              :popper-style="POPOVER_STYLE"
              :show-arrow="false"
              popper-class="player-popover"
            >
              <template #reference>
                <button
                  type="button"
                  class="track-item"
                  :class="{ 'is-current': Boolean(activeAudio) }"
                  :disabled="disabled"
                  aria-label="音轨"
                >
                  <SolarIcon name="music-note-slider" :size="14" />
                  <span class="track-text">音轨</span>
                  <span class="track-lang">{{ audioTracks.length ? `${audioTracks.length} 条` : '默认' }}</span>
                </button>
              </template>
              <div class="pop-head">
                <span>音轨</span>
                <span class="pop-count">{{ audioTracks.length ? `${audioTracks.length} 条` : '默认' }}</span>
              </div>
              <el-scrollbar max-height="240px">
                <div class="track-list">
                  <button
                    v-for="track in audioTracks"
                    :key="track.id"
                    type="button"
                    class="track-item"
                    :class="{ 'is-current': track.id === activeAudio }"
                    @click="onSelectAudio(track.id)"
                  >
                    <SolarIcon
                      v-if="track.id === activeAudio"
                      name="check-circle"
                      :size="14"
                    />
                    <span class="track-text ellipsis-1">{{ track.label }}</span>
                    <span v-if="track.lang" class="track-lang">{{ track.lang }}</span>
                  </button>
                  <p v-if="!audioTracks.length" class="pop-empty">暂无其它音轨</p>
                </div>
              </el-scrollbar>
            </el-popover>

            <!-- 分辨率 -->
            <el-popover
              v-if="hasButton('quality') && isRightCollapsed('quality') && qualities.length"
              v-model:visible="moreQualityOpen"
              placement="left"
              :width="236"
              :popper-options="{ modifiers: [{ name: 'preventOverflow', options: { padding: 8, altAxis: true } }] }"
              trigger="click"
              :teleported="false"
              :popper-style="POPOVER_STYLE"
              :show-arrow="false"
              popper-class="player-popover"
            >
              <template #reference>
                <button
                  type="button"
                  class="track-item"
                  :class="{ 'is-current': Boolean(activeQuality) }"
                  :disabled="disabled"
                  aria-label="分辨率"
                >
                  <SolarIcon name="monitor" :size="14" />
                  <span class="track-text">分辨率</span>
                  <span class="track-lang">{{ activeQualityLabel }}</span>
                </button>
              </template>
              <div class="pop-head">
                <span>分辨率</span>
                <span class="pop-count">{{ qualities.length }} 档</span>
              </div>
              <div class="track-list">
                <button
                  v-for="item in qualities"
                  :key="item.id"
                  type="button"
                  class="track-item"
                  :class="{ 'is-current': item.id === activeQuality }"
                  @click="onSelectQuality(item.id)"
                >
                  <SolarIcon
                    v-if="item.id === activeQuality"
                    name="check-circle"
                    :size="14"
                  />
                  <span class="track-text ellipsis-1">{{ item.label }}</span>
                  <span v-if="item.badge" class="track-tag">{{ item.badge }}</span>
                  <span v-if="item.detail" class="track-lang">{{ item.detail }}</span>
                </button>
              </div>
            </el-popover>

            <!-- 小窗 / 收回内嵌 -->
            <button
              v-if="hasButton('pip') && allowPip && isRightCollapsed('pip')"
              type="button"
              class="track-item"
              :disabled="disabled"
              @click="moreRightOpen = false; onPipButton()"
            >
              <MorphIcon :name="pip ? 'quit-pip' : 'to-pip'" :size="14" />
              <span class="track-text">{{ pip ? '收回内嵌' : '小窗播放' }}</span>
            </button>
            <button
              v-if="hasButton('pip') && (allowPopOut || allowPopIn) && !(allowPip && pip) && isRightCollapsed('pip')"
              type="button"
              class="track-item"
              :disabled="disabled"
              @click="moreRightOpen = false; onPopToggle()"
            >
              <MorphIcon :name="allowPopIn ? 'quit-pip' : 'to-pip'" :size="14" />
              <span class="track-text">{{ allowPopIn ? '收回内嵌播放' : '小窗播放' }}</span>
            </button>
          </div>
        </el-popover>
      </div>
    </div>
  </div>
</template>

<style scoped>

/* 保留：播放器音量滑块与浮层交互样式，组件特有 */
.player-controls {
  position: absolute;
  right: 0;
  bottom: 0;
  left: 0;
  z-index: 3;
  display: flex;
  flex-direction: column;
  gap: 0;
  box-sizing: border-box;
  padding: var(--space-4);
  color: rgba(255, 255, 255, 0.92);
  background: linear-gradient(to bottom,
      rgba(0, 0, 0, 0) 0%,
      rgba(0, 0, 0, 0.58) 42%,
      rgba(0, 0, 0, 0.84) 100%);
  opacity: 0;
  pointer-events: none;
  transform: translateY(6px);
  transition:
    opacity 0.22s ease,
    transform 0.22s ease;
}

.player-controls.is-visible {
  opacity: 1;
  pointer-events: auto;
  transform: translateY(0);
}

.player-controls.is-disabled {
  opacity: 0.55;
}



.row {
  display: flex;
  align-items: center;
  min-width: 0;
}

/* ---------------- 第二行：按钮组 ---------------- */

.buttons-row {
  gap: var(--space-2);
}

.btn-group {
  display: flex;
  flex-shrink: 0;
  gap: 2px;
  align-items: center;
  min-width: 0;
}

.btn-spacer {
  flex: 1;
  min-width: var(--space-2);
}

/* 控制条内嵌弹幕输入框：居中胶囊，窄屏自动收缩 */
.danmaku-input-form {
  display: flex;
  flex: 0 1 300px;
  align-items: center;
  gap: 4px;
  min-width: 100px;
  height: 32px;
  padding: 0 4px;
  border: 1px solid rgba(255, 255, 255, 0.16);
  border-radius: 10000px;
  background: rgba(8, 12, 18, 0.42);
  color: rgba(255, 255, 255, 0.86);
  backdrop-filter: blur(10px);
  -webkit-backdrop-filter: blur(10px);
  transition:
    border-color 0.16s ease,
    background-color 0.16s ease;
}

.danmaku-input-form:focus-within {
  border-color: color-mix(in srgb, var(--accent) 68%, transparent);
  background: rgba(8, 12, 18, 0.58);
}

.danmaku-emoji-btn {
  display: inline-flex;
  flex: none;
  align-items: center;
  justify-content: center;
  width: 24px;
  height: 24px;
  padding: 0;
  border: 0;
  border-radius: 50%;
  background: transparent;
  color: inherit;
  cursor: pointer;
  transition: background-color 0.16s ease;
}

.danmaku-emoji-btn:hover:not(:disabled),
.danmaku-emoji-btn.is-active {
  background: rgba(255, 255, 255, 0.12);
}

.danmaku-emoji-btn:disabled {
  opacity: 0.5;
  cursor: default;
}

.danmaku-input {
  flex: 1;
  min-width: 0;
  height: 26px;
  padding: 0 2px;
  border: 0;
  outline: none;
  background: transparent;
  color: #fff;
  font: inherit;
  font-size: 12px;
}

.danmaku-input::placeholder {
  color: rgba(255, 255, 255, 0.4);
}

.danmaku-input:disabled {
  opacity: 0.5;
}

.danmaku-send-btn {
  display: inline-flex;
  flex: none;
  align-items: center;
  justify-content: center;
  width: 24px;
  height: 24px;
  padding: 0;
  border: 0;
  border-radius: 50%;
  background: var(--accent);
  color: var(--text-on-accent, #0b0f17);
  cursor: pointer;
  transition:
    opacity 0.16s ease,
    filter 0.16s ease;
}

.danmaku-send-btn:hover:not(:disabled) {
  filter: brightness(1.08);
}

.danmaku-send-btn:disabled {
  opacity: 0.32;
  cursor: default;
}

/* 「更多」贴在各自区域的内侧：左组最右、右组最左 */
.more-left-btn {
  order: 10;
}

.more-right-btn {
  order: -1;
}

.pc-btn {
  display: inline-flex;
  flex-shrink: 0;
  align-items: center;
  justify-content: center;
  width: 30px;
  height: 30px;
  padding: 0;
  border: none;
  border-radius: var(--radius-sm);
  background: transparent;
  color: inherit;
  font: inherit;
  line-height: 1;
  cursor: pointer;
  transition:
    background-color 0.16s ease,
    color 0.16s ease;
}

.pc-btn:hover:not(:disabled) {
  background: rgba(255, 255, 255, 0.16);
}

.pc-btn:disabled {
  cursor: not-allowed;
  opacity: 0.4;
}

.pc-btn.is-active {
  color: var(--accent);
}

@keyframes pc-download-flow {
  0% {
    opacity: 0.4;
    transform: translateY(-2px);
  }
  45% {
    opacity: 1;
    transform: translateY(1.5px);
  }
  100% {
    opacity: 0.3;
    transform: translateY(3px);
  }
}

.pc-btn.is-downloading :deep(.solar-icon) {
  color: var(--accent);
  animation: pc-download-flow 0.9s ease-in-out infinite;
}

.pc-btn.is-download-paused :deep(.solar-icon) {
  color: var(--accent);
  opacity: 0.72;
}

/* 窄屏收进「更多」菜单的按钮：保留 DOM，只隐藏，避免弹层锚点丢失 */
.pc-collapsed {
  display: none !important;
}

/* 倍速按钮：图标 + 当前倍速文字（比纯图标略宽） */
.pc-btn.rate-btn {
  width: auto;
  gap: 3px;
  padding: 0 6px;
  font-variant-numeric: tabular-nums;
}

.rate-text {
  font-size: 11.5px;
  line-height: 1;
}

/* 分辨率：图标 + 当前档位文字 */
.pc-btn.quality-btn {
  width: auto;
  gap: 3px;
  padding: 0 6px;
  font-variant-numeric: tabular-nums;
}

.quality-text {
  font-size: 11.5px;
  line-height: 1;
}

/* 播放/暂停：稍大一点，视觉重心 */
.pc-btn-main {
  width: 36px;
  height: 36px;
  margin: 0 2px;
}

.pc-btn-main:hover:not(:disabled) {
  background: rgba(255, 255, 255, 0.22);
}

/* ---------------- 片头 / 片尾（图标 + 时间 + x） ---------------- */

.mark-group {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 0 2px;
  border-radius: var(--radius-sm);
  cursor: pointer;
  user-select: none;
}

.mark-group.is-disabled {
  opacity: 0.45;
  pointer-events: none;
}

.mark-icon {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 28px;
  height: 28px;
  border-radius: var(--radius-sm);
  color: rgba(255, 255, 255, 0.88);
  transition:
    background-color 0.16s ease,
    color 0.16s ease;
}

.mark-group:hover .mark-icon {
  background: rgba(255, 255, 255, 0.16);
}

.mark-icon.is-active {
  color: var(--accent);
  background: var(--accent-weak);
}

.mark-time {
  font-family: var(--font-mono);
  font-size: 11.5px;
  font-variant-numeric: tabular-nums;
  color: rgba(255, 255, 255, 0.78);
  white-space: nowrap;
}

.mark-clear {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 18px;
  height: 18px;
  padding: 0;
  border: none;
  border-radius: 50%;
  background: transparent;
  color: rgba(255, 255, 255, 0.6);
  cursor: pointer;
  transition:
    background-color 0.16s ease,
    color 0.16s ease;
}

.mark-clear:hover {
  background: rgba(255, 255, 255, 0.16);
  color: #fff;
}

.mark-group--outro {
  margin-left: var(--space-2);
}

/* ---------------- 弹层内容 ---------------- */

.pop-head {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  margin-bottom: 6px;
  font-size: 12.5px;
  font-weight: 600;
  color: var(--text);
}

.pop-count {
  font-size: 11px;
  font-weight: 400;
  color: var(--text-muted);
}

.pop-empty {
  margin: 4px 0 2px;
  font-size: 12px;
  color: var(--text-muted);
}

.ep-list {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.ep-item,
.track-item {
  display: flex;
  gap: 6px;
  align-items: center;
  width: 100%;
  padding: 6px 8px;
  border: none;
  border-radius: var(--radius-sm);
  background: transparent;
  color: var(--text-regular);
  font: inherit;
  font-size: 12.5px;
  text-align: left;
  cursor: pointer;
}

.ep-item:hover,
.track-item:hover {
  background: var(--fill-1);
}

.ep-item.is-current,
.track-item.is-current {
  color: var(--accent);
  font-weight: 600;
  background: var(--accent-weak);
}

.ep-item-text,
.track-text {
  flex: 1;
  min-width: 0;
}

.track-list {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.track-lang {
  flex-shrink: 0;
  font-size: 11px;
  color: var(--text-faint);
}

/* 外挂字幕标记 */
.track-tag {
  flex-shrink: 0;
  padding: 1px 5px;
  border-radius: 999px;
  background: var(--accent-weak);
  color: var(--accent);
  font-size: 10px;
  line-height: 1.5;
}

/* 弹层底部「加载本地字幕」入口（与列表项同构，加一条分隔线） */
.track-add {
  display: flex;
  gap: 6px;
  align-items: center;
  width: 100%;
  margin-top: 4px;
  padding: 7px 8px;
  border: none;
  border-top: 1px solid var(--border);
  border-radius: 0 0 var(--radius-sm) var(--radius-sm);
  background: transparent;
  color: var(--text-muted);
  font: inherit;
  font-size: 12.5px;
  text-align: left;
  cursor: pointer;
}

.track-add:hover:not(:disabled) {
  color: var(--accent);
  background: var(--fill-1);
}

.track-add:disabled {
  opacity: 0.5;
  cursor: not-allowed;
}

/* 第二个入口（在线搜索）不再重复画分隔线 */
.track-add+.track-add {
  margin-top: 0;
  border-top: none;
}

.pop-actions {
  display: flex;
  gap: var(--space-2);
  margin-top: 2px;
}

.pop-hint {
  margin: 8px 0 0;
  font-size: 11px;
  line-height: 1.5;
  color: var(--text-faint);
}

/* ---------------- 音量弹层（参考网易云：窄竖条 + 百分比） ---------------- */

.volume-panel {
  display: flex;
  flex-direction: column;
  gap: var(--space-2);
  align-items: center;
  width: 100%;
  padding: var(--space-2);
  padding-bottom: 0;
}

.volume-panel :deep(.el-slider.is-vertical) {
  --el-slider-height: 6px;
  --el-slider-button-size: 12px;
  --el-slider-button-wrapper-size: 22px;
  /* wrapper 居中到 6px 导轨：(22 - 6) / 2 = 8 */
  --el-slider-button-wrapper-offset: -8px;
  height: 104px;
}

.volume-panel :deep(.el-slider__runway) {
  width: 6px;
  margin: 0 auto;
  background: rgba(255, 255, 255, 0.18);
}

.volume-panel :deep(.el-slider__bar) {
  width: 6px;
  background: var(--accent);
}

.volume-panel :deep(.el-slider__button) {
  width: 12px;
  height: 12px;
  border: 2px solid #fff;
  background: var(--accent);
  box-shadow: 0 1px 4px rgb(0 0 0 / 45%);
}

.volume-panel :deep(.el-slider__button-wrapper) {
  background: transparent;
}

.volume-num {
  font-family: var(--font-mono);
  font-size: 11px;
  font-variant-numeric: tabular-nums;
  color: rgba(255, 255, 255, 0.7);
  line-height: 1;
}

/* 小窗 = 铺满窗口的纯播放器视图，控制条保持常规尺寸（无需压缩） */

/* 窄窗格压缩间距，避免按钮换行溢出（与插件 760px 响应式同步） */
.player-controls.is-compact {
  padding: var(--space-2);
}

.player-controls.is-compact .buttons-row {
  gap: var(--space-1);
}

.player-controls.is-compact .pc-btn {
  width: 28px;
  height: 28px;
}

.player-controls.is-compact .pc-btn-main {
  width: 32px;
  height: 32px;
}

/* 分辨率/倍速按钮带文字，保持自适应宽度，避免紧凑模式下图标文字互相挤压 */
.player-controls.is-compact .pc-btn.quality-btn,
.player-controls.is-compact .pc-btn.rate-btn {
  width: auto;
}

.player-controls.is-compact .danmaku-input-form {
  flex-basis: 190px;
  min-width: 96px;
  height: 28px;
  padding-left: 4px;
}

.player-controls.is-compact .danmaku-input {
  height: 22px;
  font-size: 11.5px;
}

.player-controls.is-compact .danmaku-send-btn {
  width: 22px;
  height: 22px;
}

@media (prefers-reduced-motion: reduce) {

  .player-controls {
    transition: none;
  }
}

/* ---------------- 弹层深色配色（内容在 popper 内，沿用 scoped 属性） ---------------- */

.more-menu {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.danmaku-settings {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 2px 2px 4px;
}

.danmaku-setting-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  color: rgba(255, 255, 255, 0.84);
  font-size: 12px;
}

.danmaku-area-segments {
  display: inline-grid;
  grid-template-columns: repeat(4, auto);
  gap: 3px;
  padding: 3px;
  border-radius: 9px;
  background: rgba(255, 255, 255, 0.06);
}

.danmaku-area-segment {
  height: 24px;
  padding: 0 8px;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: rgba(255, 255, 255, 0.56);
  font-size: 11px;
  cursor: pointer;
  transition:
    background-color 0.16s ease,
    color 0.16s ease;
}

.danmaku-area-segment:hover {
  color: rgba(255, 255, 255, 0.86);
}

.danmaku-area-segment.is-current {
  background: var(--accent);
  color: var(--text-on-accent, #fff);
  font-weight: 600;
}

.danmaku-font-segments {
  grid-template-columns: repeat(5, auto);
}

.danmaku-weight-segments {
  grid-template-columns: repeat(3, auto);
}

.danmaku-color-swatches {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

.danmaku-color-swatch {
  width: 20px;
  height: 20px;
  padding: 0;
  border: 2px solid rgba(255, 255, 255, 0.28);
  border-radius: 50%;
  background: var(--swatch-color);
  cursor: pointer;
  transition:
    transform 0.16s ease,
    border-color 0.16s ease,
    box-shadow 0.16s ease;
}

.danmaku-color-swatch:hover {
  border-color: rgba(255, 255, 255, 0.7);
  transform: scale(1.08);
}

.danmaku-color-swatch.is-current {
  border-color: #fff;
  box-shadow: 0 0 0 2px var(--accent);
  transform: scale(1.08);
}

.danmaku-setting-slider {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.danmaku-setting-label {
  display: flex;
  align-items: center;
  justify-content: space-between;
  color: rgba(255, 255, 255, 0.66);
  font-size: 11px;
}

.danmaku-setting-label em {
  color: rgba(255, 255, 255, 0.86);
  font-style: normal;
  font-variant-numeric: tabular-nums;
}

.danmaku-setting-slider :deep(.el-slider) {
  --el-slider-height: 4px;
  --el-slider-button-size: 12px;
  box-sizing: border-box;
  /* Element Plus .el-slider 自带 width: 100%，再加左右 margin 会向右溢出导致右侧边距变窄 */
  width: calc(100% - 8px);
  margin: 0 4px;
}

.danmaku-setting-slider :deep(.el-slider__bar) {
  background: var(--accent);
}

.danmaku-setting-slider :deep(.el-slider__button) {
  border-color: #fff;
  background: var(--accent);
}

.more-volume {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 4px 8px;
}

.more-volume :deep(.el-slider) {
  flex: 1;
  min-width: 90px;
}

.more-volume-num {
  font-family: var(--font-mono);
  font-size: 11px;
  color: rgba(255, 255, 255, 0.7);
}

.pop-head {
  color: rgba(255, 255, 255, 0.94);
}

.pop-count,
.pop-empty,
.pop-hint,
.track-lang,
.volume-num {
  color: rgba(255, 255, 255, 0.6);
}

.ep-item,
.track-item {
  color: rgba(255, 255, 255, 0.86);
}

.ep-item:hover,
.track-item:hover {
  background: rgba(255, 255, 255, 0.12);
}

.ep-item.is-current,
.track-item.is-current {
  color: #fff;
  background: rgba(255, 255, 255, 0.18);
}

.track-tag {
  background: rgba(255, 255, 255, 0.16);
  color: rgba(255, 255, 255, 0.9);
}

.track-add {
  color: rgba(255, 255, 255, 0.7);
  border-top-color: rgba(255, 255, 255, 0.12);
}

.track-add:hover:not(:disabled) {
  color: #fff;
  background: rgba(255, 255, 255, 0.12);
}

.volume-mute {
  color: rgba(255, 255, 255, 0.8);
}

.volume-mute:hover {
  color: #fff;
  background: rgba(255, 255, 255, 0.14);
}

.volume-panel :deep(.el-slider__runway) {
  background: rgba(255, 255, 255, 0.18);
}
</style>

<style>
/* 播放器弹层统一深色半透明（popper 由 Element Plus teleport 到 body，不能用 scoped） */
.el-popper.el-popover.player-popover {
  min-width: 0;
  padding: var(--space-2);
  border: 1px solid rgba(255, 255, 255, 0.14);
  border-radius: var(--radius-md);
  background: rgba(18, 18, 22, 0.72);
  color: rgba(255, 255, 255, 0.9);
  box-shadow: 0 12px 32px rgba(0, 0, 0, 0.45);
  backdrop-filter: blur(14px) saturate(140%);
  -webkit-backdrop-filter: blur(14px) saturate(140%);
}

.el-popper.el-popover.player-popover .el-popper__arrow {
  display: none;
}

.el-popper.el-popover.player-popover .el-popper__arrow::before {
  border-color: rgba(255, 255, 255, 0.14);
  background: rgba(18, 18, 22, 0.72);
}

/* 弹层里的默认按钮也用半透明深色，避免白块 */
.el-popper.el-popover.player-popover .el-button:not(.el-button--primary) {
  --el-button-bg-color: rgba(255, 255, 255, 0.1);
  --el-button-border-color: rgba(255, 255, 255, 0.18);
  --el-button-text-color: rgba(255, 255, 255, 0.9);
  --el-button-hover-bg-color: rgba(255, 255, 255, 0.18);
  --el-button-hover-border-color: rgba(255, 255, 255, 0.28);
  --el-button-hover-text-color: #fff;
}

/* 画质浮层里的插件快捷列表：外层 el-scrollbar 使用覆盖式滚动条，不再占内容宽度 */
.track-list--plugins {
  min-width: 0;
}

.el-popper.el-popover.player-popover .el-scrollbar__thumb {
  background: rgba(255, 255, 255, 0.28);
}

.el-popper.el-popover.player-popover .el-scrollbar__thumb:hover {
  background: rgba(255, 255, 255, 0.46);
}

/* 弹层内容由内部 wrap 负责裁剪；根节点允许滚动条溢出到右侧 padding，不占用/遮挡内容 */
.el-popper.el-popover.player-popover .el-scrollbar {
  overflow: visible;
}

.el-popper.el-popover.player-popover .el-scrollbar__bar.is-vertical {
  right: -6px;
  width: 5px;
}

.danmaku-emoji-panel {
  box-sizing: border-box;
  display: grid;
  grid-template-columns: repeat(8, minmax(0, 1fr));
  gap: 6px;
  width: 100%;
  max-height: 252px;
  padding: 4px;
  overflow-x: hidden;
  overflow-y: auto;
  scrollbar-width: none;
}

.danmaku-emoji-panel::-webkit-scrollbar {
  display: none;
}

.danmaku-emoji-item {
  display: grid;
  place-items: center;
  width: 100%;
  min-width: 0;
  height: 34px;
  padding: 0;
  border: 0;
  border-radius: 10px;
  background: transparent;
  font-size: 20px;
  line-height: 1;
  cursor: pointer;
  transition: background-color 0.16s ease, transform 0.12s ease;
}

.danmaku-emoji-item:hover {
  background: rgba(255, 255, 255, 0.12);
}

.danmaku-emoji-item:active {
  transform: scale(0.9);
}

.plugin-group + .plugin-group {
  margin-top: 8px;
  padding-top: 8px;
  border-top: 1px solid rgba(255, 255, 255, 0.14);
}

.plugin-group-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 4px 8px;
  font-size: 11px;
  color: rgba(255, 255, 255, 0.92);
}

.plugin-group-hint {
  opacity: 0.65;
}

.plugin-decode {
  flex: none;
  padding: 1px 6px;
  border-radius: 4px;
  font-size: 10px;
  line-height: 14px;
  font-weight: 500;
}

.plugin-decode.is-soft {
  color: #1b1b1f;
  background: rgba(230, 162, 60, 0.95);
}

.plugin-entry {
  display: flex;
  flex-direction: column;
}

.plugin-presets {
  display: flex;
  flex-direction: column;
  padding: 0px 0 0px 18px;
}
</style>
