<!-- 播放器窗格（详情页内嵌）：16:9 + 状态浮层 + hover 显隐控制条 + 窗格全屏
     - 视频由 libmpv 原生子窗口渲染（位于 WebView2 下层）：播放/暂停/缓冲/结束时，
       .app-shell 会用 evenodd clip-path 挖出视频洞（见 layouts/default），窗格本身完全透明；
       洞内不能有任何 HTML 绘制，否则挡住视频。
     - 洞开启时，交互层 / 控制条 / 标题用 <Teleport to="body"> 渲染成 fixed 浮层（位于洞上层），
       坐标复用 usePlayer 上报的同一份 CSS rect；视频不可见时（idle/opening/error/demo）不 teleport。
     - 原生窗口是矩形且不能圆角裁剪：播放态该区域方角，外框用 1px 描边处理。
     - 浏览器演示模式没有原生视频：展示占位说明，不伪造播放画面。 -->
<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import PlayerChrome from '@/components/player/PlayerChrome.vue'
import PlayerSurface from '@/components/player/PlayerSurface.vue'
import SubtitleSearchDialog from '@/components/SubtitleSearchDialog.vue'
import { usePlayer } from '@/composables/usePlayer'
import { usePlayerStatus } from '@/composables/usePlayerStatus'
import { usePlayerChrome } from '@/composables/usePlayerChrome'
import { usePlayerExtras } from '@/composables/usePlayerExtras'
import { usePlaybackMarkers } from '@/composables/usePlaybackMarkers'
import { decideAdvance, type AdvanceDecision } from '@/services/playback-flow'
import { useUiStore } from '@/store/ui'
import { useDownloadsStore } from '@/store/downloads'
import type { DownloadFileInfo, Episode, PlayerState, PlayerTrack } from '@/types'

const props = withDefaults(
  defineProps<{
    /** 单集标题（idle/opening 浮层展示） */
    title?: string
    /** 剧集名称（顶部信息条左上角） */
    seriesName?: string
    /** 当前集文案，如「第 3 集」 */
    episodeLabel?: string
    /** 当前线路的选集（底部「选集」弹层 + 上/下一集可用性） */
    episodes?: Episode[]
    /** 当前集在线路内的下标（-1 = 未选中） */
    activeEpisode?: number
    /** 可选字幕轨道（旧参数；真实值来自 player-state） */
    subtitleTracks?: PlayerTrack[]
    /** 可选音轨（旧参数；真实值来自 player-state） */
    audioTracks?: PlayerTrack[]
    /** 当前字幕轨 id（旧参数） */
    activeSubtitle?: string
    /** 当前音轨 id（旧参数） */
    activeAudio?: string
    /** 片头/片尾标记的存储键（一般传 siteKey/videoId；缺省时用剧集名） */
    markerKey?: string
    /** 封面（idle 态模糊背景 + 演示模式占位） */
    cover?: string | null
    /** 是否已选中剧集 / 已有媒体（false = idle「选择剧集开始播放」） */
    hasMedia?: boolean
    /** 是否正在解析（显示 opening 态文案；不伪造播放） */
    loading?: boolean
    /** opening 态文案（解析 / 打开播放器） */
    loadingText?: string
    /** 无媒体时的错误文案（解析失败），显示 error 态 + 重试 */
    errorText?: string
    /** 单片「边下边播」开关状态（详情页算好：本片覆盖优先，否则跟随全局设置） */
    autoSave?: boolean
    /** 当前播放集的站点 / 线路 / 影片 / 集信息；用于「保存本集」计算下载目录 */
    saveInfo?: DownloadFileInfo | null
    /** 独立播放器窗口模式：窗格铺满整个窗口（无 16:9 / 圆角），并显示 HDR 标识 */
    windowMode?: boolean
    /**
     * 视频已切到独立窗口：内嵌窗格不再显示原生画面（只留封面 + 提示），
     * 避免「同一部片在页面里停着最后一帧」的残留。
     */
    detached?: boolean
  }>(),
  {
    title: '',
    seriesName: '',
    episodeLabel: '',
    episodes: () => [],
    activeEpisode: -1,
    subtitleTracks: () => [],
    audioTracks: () => [],
    activeSubtitle: '',
    activeAudio: '',
    markerKey: '',
    cover: null,
    hasMedia: false,
    loading: false,
    loadingText: '',
    errorText: '',
    autoSave: false,
    saveInfo: null,
    windowMode: false,
    detached: false,
  },
)

const emit = defineEmits<{
  (e: 'retry'): void
  (e: 'prev'): void
  (e: 'next'): void
  (e: 'select-episode', index: number): void
  (e: 'toggle-auto-save'): void
  /** 播放器进入 error 态（详情页据此做「复用缓存地址失效 → 重新解析」回退） */
  (e: 'error', message: string): void
  /** 控制条「弹窗播放」：交给详情页切到独立播放器窗口 */
  (e: 'pop-out'): void
  /** 独立播放器窗口模式：用户点击右上角关闭按钮 */
  (e: 'close-window'): void
}>()

const ui = useUiStore()
const downloads = useDownloadsStore()

/** 播放器状态 / 命令 / 视频洞矩形的唯一来源。 */
const {
  state: playerState,
  videoRect,
  open: playerOpen,
  close,
  togglePause,
  replay,
  seek,
  setVolume,
  setMute,
  setRate,
  setVisible,
  syncRect,
  stopRectSync,
} = usePlayer()

/** 播放器窗格（原生窗口 rect 上报目标） */
const stageRef = ref<HTMLElement | null>(null)

/** PlayerSurface 挂载/卸载时回传真实的窗格元素（rect 同步与视频洞都依赖它）。 */
function onStage(el: HTMLElement | null) {
  stageRef.value = el
  syncRect(el)
}

/** props → 组合式函数需要的 ref；保持模板只读 props 的习惯。 */
const hasMedia = computed(() => props.hasMedia)
const loading = computed(() => props.loading)
const errorText = computed(() => props.errorText)
const loadingText = computed(() => props.loadingText)
const cover = computed(() => props.cover)
const title = computed(() => props.title ?? '')
const seriesName = computed(() => props.seriesName ?? '')
const episodeLabel = computed(() => props.episodeLabel ?? '')
const markerKey = computed(() => props.markerKey ?? '')
const saveInfo = computed(() => props.saveInfo)
const autoSave = computed(() => props.autoSave)
const windowMode = computed(() => Boolean(props.windowMode))
const detached = computed(() => Boolean(props.detached))
const episodes = computed(() => props.episodes)
const activeEpisode = computed(() => props.activeEpisode)

const {
  status,
  mediaActive,
  stageLive,
  teleportActive,
  overlayStyle,
  hdrLabel,
  hdrOutput,
  hdrHint,
  openingText,
  shownError,
  showErrorOverlay,
  showIdleOverlay,
  showDemoOverlay,
  showOpeningOverlay,
  showEndedOverlay,
  showParsingPill,
  showBuffering,
} = usePlayerStatus({
  playerState,
  hasMedia,
  loading,
  errorText,
  loadingText,
  videoRect,
})

const {
  fullscreen,
  mini,
  pip,
  controlsVisible,
  hideCursor,
  toggleFullscreen,
  togglePip,
  syncStageMode,
  flashControls,
  onActivity,
  onLeave,
  onPanelToggle,
  onSurfaceClick,
  onOverlayClick,
  onOverlayDblClick,
  prepareRelease,
  markSurfaceOwned,
} = usePlayerChrome({
  hasMedia,
  loading,
  windowMode,
  detached,
  mediaActive,
  stageLive,
  teleportActive,
  playerState,
  stageRef,
  syncRect,
  stopRectSync,
  setVisible,
  togglePause,
  seek,
  setVolume,
  setMute,
  ui,
})

const canGoNext = computed(
  () => activeEpisode.value >= 0 && activeEpisode.value < episodes.value.length - 1,
)

/** 循环 / 片头片尾：只负责取值与持久化。 */
const {
  loop,
  introSec,
  outroSec,
  outroFired,
  setIntro,
  clearIntro,
  setOutro,
  clearOutro,
  toggleLoop,
  resetOutro,
} = usePlaybackMarkers({
  markerKey,
  seriesName,
  title,
  position: computed(() => playerState.value.positionSec),
  ui,
})

const {
  danmaku,
  enhance,
  pluginItems,
  subtitleTracks,
  audioTracks,
  activeSubtitle,
  activeAudio,
  activeAudioLabel,
  canSaveEpisode,
  saveState,
  subtitleDialogOpen,
  onlineSubtitleQuery,
  loadDanmakuForCurrent,
  toggleDanmaku,
  onEnhance,
  onTogglePlugin,
  onSelectPluginPreset,
  onSelectSubtitle,
  onSelectAudio,
  onLoadSubtitle,
  onSearchOnlineSubtitle,
  onOnlineSubtitleLoaded,
  onSaveEpisode,
  onRate,
} = usePlayerExtras({
  playerState,
  ui,
  downloads,
  title,
  seriesName,
  episodeLabel,
  cover,
  saveInfo,
  setRate,
})

/** 只执行流程决策：组件不再自行判断「该重播还是下一集」。 */
function applyAdvance(decision: AdvanceDecision) {
  outroFired.value = decision.outroFired
  if (decision.action === 'replay') {
    void replay()
    return
  }
  if (decision.action === 'next') {
    if (decision.reason === 'outro') ui.notify('已跳过片尾，播放下一集', 'info')
    emit('next')
  }
}

function advanceContext(statusValue: string) {
  return {
    status: statusValue,
    position: playerState.value.positionSec,
    loop: loop.value,
    outroSec: outroSec.value,
    canGoNext: canGoNext.value,
    outroFired: outroFired.value,
  }
}

/** 播放结束：仍然只在状态进入 ended 时判断一次，避免 5Hz 刷新重复重播。 */
watch(status, (next) => {
  if (next !== 'ended') return
  applyAdvance(decideAdvance(advanceContext(next)))
})

/** 播放位置：只有 playing 时才检查片尾；outroFired 防止同一集重复触发。 */
watch(
  () => playerState.value.positionSec,
  () => {
    if (status.value !== 'playing') return
    applyAdvance(decideAdvance(advanceContext(status.value)))
  },
)

/** 播放失败：只在「进入 error 的瞬间」抛一次，避免 5Hz 状态刷新反复触发页面回退逻辑 */
watch(status, (next, prev) => {
  if (next === 'error' && prev !== 'error') {
    emit('error', playerState.value.error ?? '')
  }
})

/* ---------------- 对外 API（详情页通过 ref 调用） ---------------- */

/** 打开媒体：应用片头标记（起始位置早于片头时直接跳到片头）。 */
async function open(
  url: string,
  headers?: Record<string, string>,
  startSec?: number,
  options?: { info?: DownloadFileInfo | null; forceDirect?: boolean },
) {
  // 起播后 mpv 接管主窗口表面：外壳改用不透明主题色，避免亚克力透出视频表面的黑色
  markSurfaceOwned()
  // 起播瞬间先亮出控制条，之后由鼠标静止计时自动收起
  flashControls()
  resetOutro()
  const intro = introSec.value
  const start = startSec ?? 0
  await playerOpen(
    url,
    headers,
    intro !== null && start < intro ? intro : startSec,
    options?.info ?? saveInfo.value ?? undefined,
    options?.forceDirect,
  )
  // 起播后按开关补拉弹幕（player-state 稍后回填 url 时由 watch 兜底）
  void loadDanmakuForCurrent()
}

function onToggle() {
  void togglePause()
}
function onSeek(sec: number) {
  void seek(sec)
}
function onVolume(value: number) {
  void setVolume(value)
}
function onMute() {
  void setMute(!playerState.value.muted)
}
function onPrev() {
  emit('prev')
}
function onNext() {
  emit('next')
}
function onReplay() {
  void replay()
}
function onSelectEpisode(index: number) {
  emit('select-episode', index)
}

defineExpose({
  open,
  close,
  /** 播放器状态 ref（expose proxy 会自动解包）：页面可直接响应式读取速度 / 缓存等字段 */
  state: playerState,
  /** 供页面在离开前写回历史进度 */
  getState: (): PlayerState => playerState.value,
  /** 释放前卸载（撤下原生视频 + 停 rect 同步 + 等两帧） */
  prepareRelease,
  /** 从后端同步形态（打开即为小窗时，控制条用「收回内嵌」） */
  syncStageMode,
})
</script>

<template>
  <div
    class="player-pane"
    :class="{
      'is-fullscreen': fullscreen,
      'is-mini': mini,
      'is-window': windowMode,
      'is-pip': pip,
      'is-live': stageLive,
      'hide-cursor': hideCursor,
    }"
    @mouseenter="onActivity"
    @mousemove="onActivity"
    @mouseleave="onLeave"
  >
    <!-- 独立播放器窗口：右上角只保留 HDR 标识（关闭走 Alt+F4 / 控制条「收回内嵌」） -->
    <div
      v-if="windowMode && hdrLabel"
      class="window-chrome"
      :class="{ 'is-hidden': !controlsVisible }"
    >
      <!-- 徽标只表示「片源带 HDR 元数据」；是否真在 HDR 输出看 title 里的输出色彩空间 -->
      <span class="hdr-badge" :class="{ 'is-output': hdrOutput }" :title="hdrHint">{{
        hdrLabel
      }}</span>
    </div>

    <PlayerSurface
      :stage-live="stageLive"
      :fullscreen="fullscreen"
      :detached="detached"
      @stage="onStage"
      @surface-click="onSurfaceClick"
      @close-window="emit('close-window')"
    >
      <!-- 顶部条 / 控制条 / 状态浮层：唯一一份。
           视频洞开启后由 PlayerChrome 自己 Teleport 到 body，坐标与洞完全一致。 -->
      <PlayerChrome
        :state="playerState"
        :has-media="hasMedia"
        :window-mode="windowMode"
        :fullscreen="fullscreen"
        :mini="mini"
        :pip="pip"
        :allow-pop-out="!windowMode"
        :allow-pop-in="windowMode"
        :allow-pip="windowMode"
        :teleport-active="teleportActive"
        :overlay-style="overlayStyle"
        :controls-visible="controlsVisible"
        :stage-live="stageLive"
        :hide-cursor="hideCursor"
        :cover="cover"
        :title="title"
        :series-name="seriesName"
        :episode-label="episodeLabel"
        :show-idle="showIdleOverlay"
        :show-opening="showOpeningOverlay"
        :show-demo="showDemoOverlay"
        :show-error="showErrorOverlay"
        :show-ended="showEndedOverlay"
        :show-buffering="showBuffering"
        :show-parsing="showParsingPill"
        :opening-text="openingText"
        :shown-error="shownError"
        :hdr-label="hdrLabel"
        :loop="loop"
        :danmaku="danmaku"
        :episodes="episodes"
        :active-episode="activeEpisode"
        :subtitle-tracks="subtitleTracks"
        :audio-tracks="audioTracks"
        :active-subtitle="activeSubtitle"
        :active-audio="activeAudio"
        :audio-label="activeAudioLabel"
        :enhance="enhance"
        :plugin-items="pluginItems"
        :intro-sec="introSec"
        :outro-sec="outroSec"
        :can-save="canSaveEpisode"
        :save-state="saveState"
        :auto-save="autoSave"
        :disabled="status === 'error'"
        @activity="onActivity"
        @leave="onLeave"
        @retry="emit('retry')"
        @overlay-click="onOverlayClick"
        @overlay-dblclick="onOverlayDblClick"
        @toggle="onToggle"
        @seek="onSeek"
        @volume="onVolume"
        @mute="onMute"
        @prev="onPrev"
        @next="onNext"
        @replay="onReplay"
        @select-episode="onSelectEpisode"
        @toggle-loop="toggleLoop"
        @toggle-danmaku="toggleDanmaku"
        @select-subtitle="onSelectSubtitle"
        @load-subtitle="onLoadSubtitle"
        @search-online-subtitle="onSearchOnlineSubtitle"
        @select-audio="onSelectAudio"
        @enhance="onEnhance"
        @toggle-plugin="onTogglePlugin"
        @select-plugin-preset="onSelectPluginPreset"
        @rate="onRate"
        @fullscreen="toggleFullscreen"
        @pop-out="emit('pop-out')"
        @pop-in="emit('close-window')"
        @toggle-pip="togglePip"
        @set-intro="setIntro"
        @set-outro="setOutro"
        @clear-intro="clearIntro"
        @clear-outro="clearOutro"
        @save-episode="onSaveEpisode"
        @toggle-auto-save="emit('toggle-auto-save')"
        @panel-toggle="onPanelToggle"
      />
    </PlayerSurface>
  </div>
  <!-- 在线字幕搜索弹窗（teleport 到 body，与视频洞/全屏状态无关） -->
  <SubtitleSearchDialog
    v-model="subtitleDialogOpen"
    :default-query="onlineSubtitleQuery"
    @loaded="onOnlineSubtitleLoaded"
  />
</template>

<style scoped src="./player/player-pane.css"></style>

<style src="./player/player-pane-global.css"></style>
