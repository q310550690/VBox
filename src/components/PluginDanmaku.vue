<!-- 插件页宿主弹幕叠加层：由 vbox.danmaku 能力驱动，使用与原生播放器相同的 danmaku 库组件。 -->
<script setup lang="ts">
import { computed } from 'vue'
import DanmakuOverlay from '@/components/DanmakuOverlay.vue'
import { usePlaybackStore } from '@/store/playback'
import type { PluginDanmakuConfig } from '@/types'

const props = defineProps<{
  danmakuId: string
  config: PluginDanmakuConfig
  active: boolean
}>()

const playback = usePlaybackStore()
const state = computed(() => playback.snapshot)
// 与插件播放器事件保持一致：视频尚未首帧就绪时仍处于 opening，不能提前启动弹幕时钟。
const effectiveStatus = computed(() => {
  const status = state.value.status
  if ((status === 'playing' || status === 'buffering') && !state.value.videoReady) return 'opening'
  if (status === 'buffering') return 'playing'
  return status
})
const isPlaying = computed(
  () => effectiveStatus.value === 'playing' && !state.value.paused,
)
const enabled = computed(
  () =>
    props.active &&
    props.config.enabled &&
    props.config.items.length > 0 &&
    effectiveStatus.value !== 'idle' &&
    effectiveStatus.value !== 'error' &&
    effectiveStatus.value !== 'opening',
)
</script>

<template>
  <div class="plugin-danmaku-layer">
    <DanmakuOverlay
      :items="config.items"
      :player-state="state"
      :playing="isPlaying"
      :enabled="enabled"
      :epoch="config.epoch"
      :speed="config.speed"
      :font-size="config.fontSize"
      :opacity="config.opacity"
      :rate="state.rate"
      :area="config.area"
      :font-family="config.fontFamily"
      :font-weight="config.fontWeight"
      :color="config.color"
    />
  </div>
</template>

<style scoped>
.plugin-danmaku-layer {
  position: absolute;
  inset: 60px 0 0 0;
  z-index: 3;
  overflow: hidden;
  pointer-events: none;
}
</style>
