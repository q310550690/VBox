// 播放器状态投影：把 usePlayer 的原始快照 + 页面 props 合成状态浮层需要的布尔量。
// 只做派生，不持有播放命令，方便 PlayerPane / PlayerChrome 共用。
import { computed, type Ref } from 'vue'
import type { CSSProperties } from 'vue'
import { isTauri } from '@/api'
import { explainMediaError } from '@/utils/mediaError'
import type { PlayerState } from '@/types'

interface CssRect {
  x: number
  y: number
  width: number
  height: number
}

export function usePlayerStatus(options: {
  playerState: Readonly<Ref<PlayerState>>
  hasMedia: Readonly<Ref<boolean>>
  loading: Readonly<Ref<boolean>>
  errorText: Readonly<Ref<string>>
  loadingText: Readonly<Ref<string>>
  videoRect: Ref<CssRect | null>
}) {
  const status = computed(() => options.playerState.value.status)

  /** 有媒体且播放器已接管（idle/error 时不显示原生窗口） */
  const mediaActive = computed(
    () => options.hasMedia.value && !['idle', 'error'].includes(status.value),
  )

  /** 原生视频窗口真正应可见（演示模式无原生窗口） */
  const stageLive = computed(() => mediaActive.value && isTauri)

  /** 视频洞已开启（有真实画面）：此时窗格被裁剪，交互浮层走 Teleport */
  const teleportActive = computed(() => options.videoRect.value !== null)

  /** Teleport 浮层坐标：与 usePlayer 上报的 CSS rect 完全一致（视口坐标） */
  const overlayStyle = computed<CSSProperties | undefined>(() => {
    const rect = options.videoRect.value
    if (!rect) return undefined
    return {
      left: `${rect.x}px`,
      top: `${rect.y}px`,
      width: `${rect.width}px`,
      height: `${rect.height}px`,
    }
  })

  /** HDR / 宽色域标识（来自 mpv video-params；SDR 片源为空，不显示徽标） */
  const hdrLabel = computed(() => {
    const gamma = options.playerState.value.videoGamma
    const primaries = options.playerState.value.videoPrimaries
    if (gamma === 'pq') return 'HDR10'
    if (gamma === 'hlg') return 'HLG'
    if (primaries === 'bt.2020') return '宽色域'
    return ''
  })

  /** 解析 / 打开中的文案 */
  const openingText = computed(() => {
    if (options.loadingText.value) return options.loadingText.value
    if (options.loading.value) return '正在解析直链…'
    return '正在打开播放器…'
  })

  const shownError = computed(() =>
    explainMediaError(options.playerState.value.error || options.errorText.value, 'play'),
  )

  const showErrorOverlay = computed(
    () =>
      status.value === 'error' ||
      (!options.hasMedia.value && Boolean(options.errorText.value) && !options.loading.value),
  )

  const showIdleOverlay = computed(
    () => !options.hasMedia.value && !options.loading.value && !options.errorText.value,
  )

  /** 演示模式：没有原生视频，选中集后展示占位说明 */
  const showDemoOverlay = computed(
    () => !isTauri && options.hasMedia.value && !options.loading.value,
  )

  const showOpeningOverlay = computed(
    () =>
      !showIdleOverlay.value &&
      !showErrorOverlay.value &&
      (options.loading.value || status.value === 'opening'),
  )

  const showEndedOverlay = computed(
    () => !showErrorOverlay.value && status.value === 'ended',
  )

  /** 有媒体时解析新集：小胶囊提示，不遮挡正在播放的画面 */
  const showParsingPill = computed(
    () => options.loading.value && options.hasMedia.value && Boolean(options.playerState.value.url),
  )

  const showBuffering = computed(
    () =>
      status.value === 'buffering' &&
      !showOpeningOverlay.value &&
      !options.loading.value,
  )

  return {
    status,
    mediaActive,
    stageLive,
    teleportActive,
    overlayStyle,
    hdrLabel,
    openingText,
    shownError,
    showErrorOverlay,
    showIdleOverlay,
    showDemoOverlay,
    showOpeningOverlay,
    showEndedOverlay,
    showParsingPill,
    showBuffering,
  }
}
