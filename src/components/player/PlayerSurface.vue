<!-- 播放器表面：16:9 窗格 + 视频洞 + 切到独立窗口时的提示。
     只负责几何与交互入口，状态浮层/控制条由默认插槽里的 PlayerChrome 渲染。 -->
<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from 'vue'
import SolarIcon from '@/components/SolarIcon.vue'

withDefaults(
  defineProps<{
    /** 原生视频窗口真正可见（播放态） */
    stageLive?: boolean
    /** 窗格全屏 */
    fullscreen?: boolean
    /** 画面已切到独立窗口 */
    detached?: boolean
  }>(),
  {
    stageLive: false,
    fullscreen: false,
    detached: false,
  },
)

const emit = defineEmits<{
  (e: 'stage', el: HTMLElement | null): void
  (e: 'surface-click'): void
  (e: 'pointer-down', event: PointerEvent): void
  (e: 'close-window'): void
}>()

const stageEl = ref<HTMLElement | null>(null)

onMounted(() => emit('stage', stageEl.value))
onBeforeUnmount(() => emit('stage', null))
</script>

<template>
  <div
    ref="stageEl"
    class="player-stage"
    :class="{ 'is-live': stageLive, 'is-fullscreen': fullscreen }"
  >
    <!-- 视频「洞」：播放态完全透明，露出下层原生窗口（洞开启时整个窗格被 clip-path 裁掉） -->
    <div
      class="video-hole"
      @click="emit('surface-click')"
      @pointerdown="emit('pointer-down', $event)"
    />

    <!-- 画面已切到独立窗口：内嵌窗格只留封面与提示，避免残留最后一帧 -->
    <div v-if="detached" class="detached-badge">
      <SolarIcon name="square-arrow-right-up" :size="16" />
      <span>正在独立窗口播放</span>
      <button type="button" class="detached-recall" @click="emit('close-window')">
        收回内嵌
      </button>
    </div>

    <slot />
  </div>
</template>

<style src="./player-surface.css"></style>
