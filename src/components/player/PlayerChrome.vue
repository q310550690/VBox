<!-- 播放器浮层（唯一一份控制条）：
     - 视频洞未开启时，作为 .player-stage 的普通子节点（display: contents）；
     - 视频洞开启后（有真实画面），同一份 DOM 通过 Teleport 渲染成 fixed 浮层，
       坐标与 usePlayer 上报的视频洞完全一致。
     这样内嵌 / 独立窗口 / 全屏 / PiP 都只有一份 PlayerTopBar + PlayerControls。 -->
<script setup lang="ts">
import SolarIcon from '@/components/SolarIcon.vue'
import PlayerTopBar from '@/components/PlayerTopBar.vue'
import PlayerControls from '@/components/PlayerControls.vue'
import DanmakuOverlay from '@/components/DanmakuOverlay.vue'
import type { CSSProperties } from 'vue'
import {
  DEFAULT_DANMAKU_COLOR,
  DEFAULT_DANMAKU_FONT_FAMILY,
  DEFAULT_DANMAKU_FONT_WEIGHT,
} from '@/utils/danmaku'
import type {
  DanmakuFontFamily,
  DanmakuOverlayItem,
  Episode,
  PlayerState,
  PlayerTrack,
  PluginInfo,
} from '@/types'

withDefaults(
  defineProps<{
    state: PlayerState
    hasMedia: boolean
    windowMode?: boolean
    fullscreen?: boolean
    mini?: boolean
    pip?: boolean
    allowPopOut?: boolean
    allowPopIn?: boolean
    allowPip?: boolean
    /** 视频洞已开启：浮层需要 Teleport 到 body 并跟随洞的矩形 */
    teleportActive?: boolean
    /** Teleport 浮层坐标（CSS px / 视口坐标） */
    overlayStyle?: CSSProperties
    /** 控制条 / 顶部条是否可见 */
    controlsVisible?: boolean
    /** 原生视频窗口真正可见（演示模式为 false） */
    stageLive?: boolean
    hideCursor?: boolean
    cover?: string | null
    title?: string
    seriesName?: string
    episodeLabel?: string
    /** 状态浮层（只在洞未开启时展示） */
    showIdle?: boolean
    showOpening?: boolean
    showDemo?: boolean
    showError?: boolean
    showEnded?: boolean
    showBuffering?: boolean
    showParsing?: boolean
    openingText?: string
    shownError?: string
    hdrLabel?: string
    /* 控制条数据 */
    loop?: boolean
    danmaku?: boolean
    danmakuItems?: DanmakuOverlayItem[]
    danmakuEpoch?: number
    danmakuOpacity?: number
    danmakuSpeed?: number
    danmakuFontSize?: number
    danmakuArea?: 'quarter' | 'half' | 'threeQuarter' | 'full'
    danmakuFontFamily?: DanmakuFontFamily
    danmakuFontWeight?: number
    danmakuColor?: string
    episodes?: Episode[]
    activeEpisode?: number
    subtitleTracks?: PlayerTrack[]
    audioTracks?: PlayerTrack[]
    activeSubtitle?: string
    activeAudio?: string
    /** 顶部信息条展示的音轨文案（名称 + 编码） */
    audioLabel?: string
    enhance?: string
    pluginItems?: PluginInfo[]
    introSec?: number | null
    outroSec?: number | null
    /** error / opening 时禁用控件 */
    disabled?: boolean
  }>(),
  {
    windowMode: false,
    fullscreen: false,
    mini: false,
    pip: false,
    allowPopOut: true,
    allowPopIn: false,
    allowPip: false,
    teleportActive: false,
    controlsVisible: false,
    stageLive: false,
    hideCursor: false,
    cover: null,
    title: '',
    seriesName: '',
    episodeLabel: '',
    showIdle: false,
    showOpening: false,
    showDemo: false,
    showError: false,
    showEnded: false,
    showBuffering: false,
    showParsing: false,
    openingText: '',
    shownError: '',
    hdrLabel: '',
    loop: false,
    danmaku: false,
    danmakuItems: () => [],
    danmakuEpoch: 0,
    danmakuOpacity: 0.9,
    danmakuSpeed: 150,
    danmakuFontSize: 16,
    danmakuArea: 'quarter',
    danmakuFontFamily: DEFAULT_DANMAKU_FONT_FAMILY,
    danmakuFontWeight: DEFAULT_DANMAKU_FONT_WEIGHT,
    danmakuColor: DEFAULT_DANMAKU_COLOR,
    episodes: () => [],
    activeEpisode: -1,
    subtitleTracks: () => [],
    audioTracks: () => [],
    activeSubtitle: '',
    activeAudio: '',
    audioLabel: '',
    enhance: 'off',
    pluginItems: () => [],
    introSec: null,
    outroSec: null,
    disabled: false,
  },
)

const emit = defineEmits<{
  (e: 'activity', event: MouseEvent): void
  (e: 'leave'): void
  (e: 'retry'): void
  (e: 'close-window'): void
  (e: 'overlay-click'): void
  (e: 'overlay-dblclick'): void
  (e: 'toggle'): void
  (e: 'prev'): void
  (e: 'next'): void
  (e: 'replay'): void
  (e: 'seek', sec: number): void
  (e: 'volume', value: number): void
  (e: 'mute'): void
  (e: 'fullscreen'): void
  (e: 'select-episode', index: number): void
  (e: 'toggle-loop'): void
  (e: 'toggle-danmaku'): void
  (e: 'toggle-subtitle'): void
  (e: 'select-subtitle', id: string): void
  (e: 'load-subtitle'): void
  (e: 'search-online-subtitle'): void
  (e: 'select-audio', id: string): void
  (e: 'enhance', mode: string): void
  (e: 'toggle-filters'): void
  (e: 'set-danmaku-opacity', value: number): void
  (e: 'set-danmaku-speed', value: number): void
  (e: 'set-danmaku-font-size', value: number): void
  (e: 'set-danmaku-area', value: 'quarter' | 'half' | 'threeQuarter' | 'full'): void
  (e: 'set-danmaku-font-family', value: DanmakuFontFamily): void
  (e: 'set-danmaku-font-weight', value: number): void
  (e: 'set-danmaku-color', value: string): void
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
  (e: 'panel-toggle', open: boolean): void
}>()
</script>

<template>
  <Teleport to="body" :disabled="!teleportActive">
    <div
      :class="[
        teleportActive ? 'player-overlay' : 'player-chrome-host',
        { 'is-pip': teleportActive && pip },
      ]"
      :style="teleportActive ? overlayStyle : undefined"
      @mouseenter="teleportActive && emit('activity', $event)"
      @mousemove="teleportActive && emit('activity', $event)"
      @mouseleave="teleportActive && emit('leave')"
    >
      <!-- 洞未开启：整块状态浮层（idle / 解析中 / 演示 / 错误） -->
      <template v-if="!teleportActive">
        <div v-if="showIdle" class="overlay idle-overlay">
          <img v-if="cover" class="idle-cover" :src="cover" alt="" aria-hidden="true" />
          <div class="idle-scrim" aria-hidden="true" />
          <div class="overlay-body">
            <SolarIcon class="overlay-icon" name="videocamera" :size="40" />
            <p class="overlay-title">选择剧集开始播放</p>
            <p class="overlay-desc">点下方任意一集，解析成功后直接在此窗格播放</p>
          </div>
        </div>

        <div v-else-if="showOpening" class="overlay opening-overlay">
          <img
            v-if="cover && !stageLive"
            class="idle-cover"
            :src="cover"
            alt=""
            aria-hidden="true"
          />
          <div class="idle-scrim" aria-hidden="true" />
          <div class="overlay-body">
            <SolarIcon class="overlay-icon spin" name="refresh-circle" :size="34" />
            <p class="overlay-title">{{ openingText }}</p>
            <p v-if="title" class="overlay-desc ellipsis-1">{{ title }}</p>
          </div>
        </div>

        <div v-else-if="showDemo" class="overlay demo-overlay">
          <img v-if="cover" class="idle-cover" :src="cover" alt="" aria-hidden="true" />
          <div class="idle-scrim" aria-hidden="true" />
          <div class="overlay-body">
            <SolarIcon class="overlay-icon" name="videocamera" :size="36" />
            <p class="overlay-title">演示模式不渲染视频</p>
            <p class="overlay-desc">本地播放器（libmpv）仅在桌面端可用；直链解析流程已就绪</p>
          </div>
        </div>

        <div v-else-if="showError" class="overlay error-overlay">
          <div class="overlay-body">
            <SolarIcon class="overlay-icon error-icon" name="danger-triangle" :size="34" />
            <p class="overlay-title">无法播放</p>
            <p class="overlay-error" :title="shownError">{{ shownError || '播放器未返回可用地址' }}</p>
            <el-button size="small" type="primary" @click.stop="emit('retry')">
              <template #icon><SolarIcon name="refresh" /></template>
              重试
            </el-button>
          </div>
        </div>
      </template>

      <!-- 洞开启：透明点击层（单击播放/暂停、双击全屏） -->
      <div
        v-if="teleportActive"
        class="overlay-hit"
        role="button"
        tabindex="-1"
        aria-label="播放器画面（单击播放/暂停，双击全屏）"
        @click="emit('overlay-click')"
        @dblclick="emit('overlay-dblclick')"
      />

      <!-- 播放结束（覆盖在最后一帧上；洞内时按钮可交互、其余区域穿透） -->
      <div
        v-if="showEnded"
        class="overlay ended-overlay"
        :class="{ 'overlay-pass': teleportActive }"
      >
        <div class="overlay-body">
          <SolarIcon class="overlay-icon" name="pause" :size="34" />
          <p class="overlay-title">播放结束</p>
          <el-button size="small" type="primary" @click.stop="emit('retry')">
            <template #icon><SolarIcon name="play" /></template>
            重播
          </el-button>
        </div>
      </div>

      <!-- 缓冲中 -->
      <div v-if="showBuffering" class="buffering-badge" aria-label="缓冲中">
        <SolarIcon class="spin" name="refresh-circle" :size="22" />
      </div>

      <!-- 有媒体时解析新集：顶部胶囊提示，不盖住当前画面 -->
      <div v-if="showParsing" class="parsing-pill" role="status">
        <SolarIcon class="spin" name="refresh-circle" :size="12" />
        <span class="ellipsis-1">{{ openingText }}</span>
      </div>

      <!-- 弹幕叠加层（danmaku 库；原生播放器与插件叠加层共用组件） -->
      <DanmakuOverlay
        v-if="hasMedia"
        :items="danmakuItems"
        :player-state="state"
        :playing="state.status === 'playing' && !state.paused"
        :enabled="danmaku && danmakuItems.length > 0"
        :epoch="danmakuEpoch"
        :speed="danmakuSpeed"
        :font-size="danmakuFontSize"
        :opacity="danmakuOpacity"
        :area="danmakuArea"
        :font-family="danmakuFontFamily"
        :font-weight="danmakuFontWeight"
        :color="danmakuColor"
        :rate="state.rate"
      />

      <!-- 顶部信息条（剧集名/集数、分辨率、当前时间） -->
      <PlayerTopBar
        v-if="hasMedia"
        :title="seriesName"
        :episode-label="episodeLabel"
        :episode-title="title"
        :player-state="state"
        :audio-label="audioLabel"
        :visible="controlsVisible"
      />

      <!-- 控制条：全应用唯一一份 -->
      <PlayerControls
        v-if="hasMedia"
        :state="state"
        :visible="controlsVisible"
        :fullscreen="fullscreen"
        :mini="mini"
        :allow-pop-out="allowPopOut"
        :allow-pop-in="allowPopIn"
        :allow-pip="allowPip"
        :pip="pip"
        :disabled="disabled"
        :loop="loop"
        :danmaku="danmaku"
        :danmaku-opacity="danmakuOpacity"
        :danmaku-speed="danmakuSpeed"
        :danmaku-font-size="danmakuFontSize"
        :danmaku-area="danmakuArea"
        :danmaku-font-family="danmakuFontFamily"
        :danmaku-font-weight="danmakuFontWeight"
        :danmaku-color="danmakuColor"
        :episodes="episodes"
        :active-episode="activeEpisode"
        :subtitle-tracks="subtitleTracks"
        :audio-tracks="audioTracks"
        :active-subtitle="activeSubtitle"
        :active-audio="activeAudio"
        :enhance="enhance"
        :plugin-items="pluginItems"
        :intro-sec="introSec"
        :outro-sec="outroSec"
        @toggle="emit('toggle')"
        @seek="(sec: number) => emit('seek', sec)"
        @volume="(value: number) => emit('volume', value)"
        @mute="emit('mute')"
        @prev="emit('prev')"
        @next="emit('next')"
        @replay="emit('replay')"
        @select-episode="(index: number) => emit('select-episode', index)"
        @toggle-loop="emit('toggle-loop')"
        @toggle-danmaku="emit('toggle-danmaku')"
        @set-danmaku-opacity="(value: number) => emit('set-danmaku-opacity', value)"
        @set-danmaku-speed="(value: number) => emit('set-danmaku-speed', value)"
        @set-danmaku-font-size="(value: number) => emit('set-danmaku-font-size', value)"
        @set-danmaku-area="
          (value: 'quarter' | 'half' | 'threeQuarter' | 'full') =>
            emit('set-danmaku-area', value)
        "
        @set-danmaku-font-family="(value: DanmakuFontFamily) => emit('set-danmaku-font-family', value)"
        @set-danmaku-font-weight="(value: number) => emit('set-danmaku-font-weight', value)"
        @set-danmaku-color="(value: string) => emit('set-danmaku-color', value)"
        @toggle-subtitle="emit('toggle-subtitle')"
        @select-subtitle="(id: string) => emit('select-subtitle', id)"
        @load-subtitle="emit('load-subtitle')"
        @search-online-subtitle="emit('search-online-subtitle')"
        @select-audio="(id: string) => emit('select-audio', id)"
        @enhance="(mode: string) => emit('enhance', mode)"
        @toggle-filters="emit('toggle-filters')"
        @toggle-plugin="(id: string, enabled: boolean) => emit('toggle-plugin', id, enabled)"
        @select-plugin-preset="(id: string, preset: string) => emit('select-plugin-preset', id, preset)"
        @rate="(value: number) => emit('rate', value)"
        @fullscreen="emit('fullscreen')"
        @pop-out="emit('pop-out')"
        @pop-in="emit('pop-in')"
        @toggle-pip="emit('toggle-pip')"
        @set-intro="emit('set-intro')"
        @set-outro="emit('set-outro')"
        @clear-intro="emit('clear-intro')"
        @clear-outro="emit('clear-outro')"
        @download-current="emit('download-current')"
        @download-all="emit('download-all')"
        @panel-toggle="(open: boolean) => emit('panel-toggle', open)"
      />
    </div>
  </Teleport>
</template>

<style scoped>

/* 保留：播放器浮层按钮交互样式（pointer-events / 白玻璃），组件特有 */
/* 未开洞时不要制造新的定位上下文：子元素仍相对 .player-stage 绝对定位 */
.player-chrome-host {
  display: contents;
}

/* ---------------- Teleport 浮层（洞上层；根节点不画背景） ---------------- */

.player-overlay {
  position: fixed;
  z-index: 32;
  overflow: hidden;
  /* 与视频洞共用圆角：非全屏裁圆、全屏方角（变量由 usePlayer 写入 documentElement） */
  border-radius: var(--vbox-hole-radius, 0px);
  /* 只让点击层/控件自身接收事件，根不遮挡 */
  pointer-events: none;
}

.player-overlay.hide-cursor {
  cursor: none;
}

/* 透明点击层：铺满视频洞，负责 hover 计时、单击 toggle、双击全屏 */
.overlay-hit {
  position: absolute;
  inset: 0;
  z-index: 0;
  background: transparent;
  pointer-events: auto;
  cursor: pointer;
}

/* 小窗没有标题栏：按住画面拖动，光标提示可拖 */
.player-overlay.is-pip,
.player-overlay.is-pip .overlay-hit,
.player-overlay.is-pip .overlay-hit:active {
  cursor: grab;
}

.player-overlay.hide-cursor .overlay-hit {
  cursor: none;
}

/* ---------------- 状态浮层（小/整块浮层都在 webview 层，可带背景） ---------------- */

.overlay {
  position: absolute;
  inset: 0;
  z-index: 1;
  display: flex;
  align-items: center;
  justify-content: center;
  box-sizing: border-box;
  padding: var(--space-4);
  text-align: center;
}

/* 结束态浮层：自身不拦截点击（只让内部按钮可点） */
.overlay-pass {
  pointer-events: none;
}

.overlay-pass :deep(.el-button) {
  pointer-events: auto;
}

.idle-overlay,
.demo-overlay,
.opening-overlay {
  background: color-mix(in srgb, var(--el-color-black) 62%, transparent);
}

.error-overlay {
  background: color-mix(in srgb, var(--el-color-black) 78%, transparent);
}

.ended-overlay {
  background: color-mix(in srgb, var(--el-color-black) 66%, transparent);
}

/* 封面模糊底：只在没有原生视频的状态下出现 */
.idle-cover {
  position: absolute;
  inset: -24px;
  width: calc(100% + 48px);
  height: calc(100% + 48px);
  object-fit: cover;
  filter: blur(26px) brightness(0.58) saturate(0.95);
  transform: scale(1.04);
  pointer-events: none;
}

.idle-scrim {
  position: absolute;
  inset: 0;
  background: radial-gradient(
    circle at 50% 45%,
    color-mix(in srgb, var(--el-color-black) 26%, transparent),
    color-mix(in srgb, var(--el-color-black) 68%, transparent) 78%
  );
}

.overlay-body {
  position: relative;
  z-index: 1;
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: var(--space-2);
  max-width: 86%;
}

/* 深色视频底上的操作按钮：白色玻璃质感，避免主题主色对比不足 */
.overlay-body :deep(.el-button--primary) {
  --el-button-bg-color: rgba(255, 255, 255, 0.16);
  --el-button-border-color: rgba(255, 255, 255, 0.42);
  --el-button-text-color: rgba(255, 255, 255, 0.95);
  --el-button-hover-bg-color: rgba(255, 255, 255, 0.26);
  --el-button-hover-border-color: rgba(255, 255, 255, 0.6);
  --el-button-hover-text-color: #fff;
  --el-button-active-bg-color: rgba(255, 255, 255, 0.3);
  --el-button-active-border-color: rgba(255, 255, 255, 0.68);
}

.overlay-icon {
  color: rgba(255, 255, 255, 0.82);
}

.error-icon {
  color: var(--danger);
}

.overlay-title {
  margin: 0;
  font-size: 15px;
  font-weight: 600;
  color: rgba(255, 255, 255, 0.94);
}

.overlay-desc {
  margin: 0;
  max-width: 100%;
  font-size: 12.5px;
  line-height: 1.6;
  color: rgba(255, 255, 255, 0.66);
}

.overlay-error {
  margin: 0;
  max-width: 100%;
  max-height: 74px;
  overflow: hidden;
  font-family: var(--font-mono);
  font-size: 11.5px;
  line-height: 1.5;
  color: rgba(255, 255, 255, 0.76);
  overflow-wrap: anywhere;
}

/* 缓冲小转圈 */
.buffering-badge {
  position: absolute;
  top: 50%;
  left: 50%;
  z-index: 2;
  display: flex;
  align-items: center;
  justify-content: center;
  width: 48px;
  height: 48px;
  border-radius: var(--radius-pill);
  background: rgba(0, 0, 0, 0.5);
  color: #fff;
  transform: translate(-50%, -50%);
  pointer-events: none;
}

/* 解析胶囊：顶部居中（不遮挡画面主体） */
.parsing-pill {
  position: absolute;
  top: var(--space-3);
  left: 50%;
  z-index: 2;
  display: flex;
  gap: var(--space-1);
  align-items: center;
  max-width: 72%;
  padding: 4px 10px;
  border-radius: var(--radius-pill);
  background: rgba(0, 0, 0, 0.62);
  color: rgba(255, 255, 255, 0.9);
  font-size: 12px;
  transform: translateX(-50%);
  pointer-events: none;
}

/* 左上角标题已由 PlayerTopBar 接管（跟随控制条显隐） */

.spin {
  animation: player-spin 1s linear infinite;
}

@keyframes player-spin {
  to {
    transform: rotate(360deg);
  }
}

@media (prefers-reduced-motion: reduce) {
  .spin {
    animation: none;
  }
}
</style>
