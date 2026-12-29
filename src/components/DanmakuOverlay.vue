<!-- 弹幕叠加层：轻量 DOM 轨道渲染，暂停时保留画面并冻结位移（不重新入场、不回退）。 -->
<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import type { DanmakuFontFamily, DanmakuOverlayItem, PlayerState } from '@/types'
import {
  DEFAULT_DANMAKU_FONT_FAMILY,
  DEFAULT_DANMAKU_FONT_WEIGHT,
  danmakuFontStack,
  formatDanmakuText,
  normalizeDanmakuFontWeight,
} from '@/utils/danmaku'

const props = withDefaults(
  defineProps<{
    items: DanmakuOverlayItem[]
    /** 静态/外部驱动的当前时间（秒）；提供 playerState 时改用其 positionSec */
    currentTime?: number
    /** 宿主播放状态：由本组件直接读取 positionSec，避免父组件因 5Hz 进度而重渲染 */
    playerState?: PlayerState
    /** 是否在播放；暂停时只冻结位置，不隐藏也不清空当前弹幕 */
    playing: boolean
    enabled: boolean
    /** 切换剧集/清空时递增，重置游标与舞台 */
    epoch?: number
    /** 滚动速度（px/s） */
    speed?: number
    fontSize?: number
    opacity?: number
    /** 播放倍速：弹幕时钟按倍速推进，滚动速度同步变快 */
    rate?: number
    /** 弹幕可用高度：25% / 50% / 75% / 100% */
    area?: 'quarter' | 'half' | 'threeQuarter' | 'full'
    /** 全局字体：default / sans / serif / kai / round */
    fontFamily?: DanmakuFontFamily
    /** 全局字重（100-900） */
    fontWeight?: number
    /** 全局颜色；单条 item.color 优先 */
    color?: string
  }>(),
  {
    currentTime: 0,
    epoch: 0,
    speed: 150,
    fontSize: 16,
    opacity: 1,
    rate: 1,
    area: 'quarter',
    fontFamily: DEFAULT_DANMAKU_FONT_FAMILY,
    fontWeight: DEFAULT_DANMAKU_FONT_WEIGHT,
    color: '',
  },
)

interface ActiveComment {
  key: string
  el: HTMLDivElement
  mode: 'rtl' | 'ltr' | 'top' | 'bottom'
  startClock: number
  duration: number
  width: number
  y: number
  /** 单条弹幕自带的颜色（B 站等来源）；为空时跟随全局颜色设置 */
  ownColor?: string
}

const host = ref<HTMLElement | null>(null)
/** 供本组件内部（watch / rAF）读取的当前时间；依赖在本组件内收集，不牵连父组件 */
const resolvedTime = computed(() =>
  props.playerState ? props.playerState.positionSec : props.currentTime,
)
const sorted = computed(() =>
  props.items
    .slice()
    .sort((a, b) => a.timeMs - b.timeMs || (a.id || '').localeCompare(b.id || '')),
)

const active: ActiveComment[] = []
const sent = new Set<string>()
let cursor = 0
let clock = 0
let lastTs = 0
let rafId = 0
let stageWidth = 0
let stageHeight = 0
let nextLane = 0
let laneFree: number[] = []
let resizeObserver: ResizeObserver | null = null

function keyOf(item: DanmakuOverlayItem): string {
  return item.id || `${item.timeMs}:${item.text}`
}

function lowerBound(targetMs: number): number {
  const list = sorted.value
  let low = 0
  let high = list.length
  while (low < high) {
    const mid = (low + high) >> 1
    if (list[mid].timeMs < targetMs) low = mid + 1
    else high = mid
  }
  return low
}

function laneRowCount(lineHeight: number): number {
  const ratio =
    props.area === 'quarter'
      ? 0.25
      : props.area === 'half'
        ? 0.5
        : props.area === 'threeQuarter'
          ? 0.75
          : 1
  return Math.max(1, Math.floor(Math.max(1, stageHeight * ratio - 8) / lineHeight))
}

function measureStage(): void {
  const el = host.value
  if (!el) return
  stageWidth = el.clientWidth || 0
  stageHeight = el.clientHeight || 0
  const rows = laneRowCount(Math.max(18, props.fontSize * 1.45))
  if (laneFree.length !== rows) laneFree = new Array(rows).fill(0)
}

function removeActive(index: number): void {
  const item = active[index]
  if (!item) return
  item.el.remove()
  active.splice(index, 1)
}

function clearStage(): void {
  while (active.length) removeActive(active.length - 1)
  nextLane = 0
  laneFree = []
}

function resetAt(timeSec: number): void {
  clearStage()
  sent.clear()
  clock = Math.max(0, Number(timeSec) || 0)
  lastTs = 0
  cursor = lowerBound(Math.max(0, Math.floor(clock * 1000)))
  measureStage()
}

function normalizeMode(mode: DanmakuOverlayItem['mode']): 'rtl' | 'ltr' | 'top' | 'bottom' {
  return mode === 'ltr' || mode === 'top' || mode === 'bottom' ? mode : 'rtl'
}

function spawn(item: DanmakuOverlayItem): void {
  const el = host.value
  if (!el || stageWidth < 2 || stageHeight < 2) return
  const mode = normalizeMode(item.mode)
  const fontSize = Math.max(8, Math.min(64, Number(item.fontSize) || props.fontSize))
  const node = document.createElement('div')
  node.textContent = formatDanmakuText(item.text)
  node.style.position = 'absolute'
  node.style.left = '0'
  node.style.top = '0'
  node.style.whiteSpace = 'nowrap'
  node.style.willChange = 'transform'
  // 宿主全局 `* { transition: all .1s }` 会让弹幕从初始位置滑入轨道，必须显式关闭
  node.style.transition = 'none'
  node.style.pointerEvents = 'none'
  node.style.fontWeight = String(normalizeDanmakuFontWeight(props.fontWeight))
  node.style.lineHeight = '1.35'
  node.style.fontFamily = danmakuFontStack(props.fontFamily)
  node.style.color = item.color || props.color || 'rgba(255, 255, 255, 0.88)'
  node.style.fontSize = `${fontSize}px`
  node.style.textShadow = '0 1px 4px rgba(0, 0, 0, 0.72)'
  node.style.transform = 'translate3d(-9999px, -9999px, 0)'
  el.appendChild(node)
  const width = node.offsetWidth || Math.max(1, item.text.length * fontSize)
  const lineHeight = Math.max(18, fontSize * 1.45)
  const rows = laneRowCount(lineHeight)
  if (laneFree.length !== rows) laneFree = new Array(rows).fill(0)
  let lane = 0
  if (mode === 'rtl' || mode === 'ltr') {
    lane = -1
    for (let offset = 0; offset < rows; offset += 1) {
      const index = (nextLane + offset) % rows
      if ((laneFree[index] || 0) <= clock) {
        lane = index
        break
      }
    }
    if (lane < 0) lane = nextLane % rows
  } else {
    lane = nextLane % rows
  }
  nextLane = (lane + 1) % rows
  const speed = Math.max(30, Number(props.speed) || 150)
  laneFree[lane] = clock + Math.max(0.4, (width + 32) / speed)
  const y =
    mode === 'bottom'
      ? Math.max(4, stageHeight - lineHeight - lane * lineHeight)
      : 4 + lane * lineHeight
  const entry: ActiveComment = {
    key: keyOf(item),
    el: node,
    mode,
    startClock: clock,
    duration: Math.max(0.4, (stageWidth + width) / speed),
    width,
    y,
    ownColor: item.color,
  }
  active.push(entry)
  updatePosition(entry)
}

function updatePosition(item: ActiveComment): void {
  const elapsed = clock - item.startClock
  if (item.mode === 'rtl') {
    const x = stageWidth - (elapsed / item.duration) * (stageWidth + item.width)
    item.el.style.transform = `translate3d(${Math.round(x)}px, ${Math.round(item.y)}px, 0)`
    return
  }
  if (item.mode === 'ltr') {
    const x = -item.width + (elapsed / item.duration) * (stageWidth + item.width)
    item.el.style.transform = `translate3d(${Math.round(x)}px, ${Math.round(item.y)}px, 0)`
    return
  }
  const x = (stageWidth - item.width) / 2
  item.el.style.transform = `translate3d(${Math.round(x)}px, ${Math.round(item.y)}px, 0)`
}

function emitDue(): void {
  const list = sorted.value
  while (cursor < list.length && list[cursor].timeMs / 1000 <= clock + 0.001) {
    const item = list[cursor]
    cursor += 1
    if (clock - item.timeMs / 1000 > 8) continue
    const key = keyOf(item)
    if (sent.has(key)) continue
    sent.add(key)
    spawn(item)
  }
}

function updateActive(): void {
  for (let i = active.length - 1; i >= 0; i -= 1) {
    const item = active[i]
    if (clock - item.startClock > item.duration) {
      removeActive(i)
      continue
    }
    updatePosition(item)
  }
}

function tick(timestamp: number): void {
  rafId = requestAnimationFrame(tick)
  if (!lastTs) lastTs = timestamp
  const dt = Math.min(0.1, Math.max(0, (timestamp - lastTs) / 1000))
  lastTs = timestamp
  if (!host.value || !props.playing || !props.enabled) return
  const rate =
    Number.isFinite(props.rate) && (props.rate || 0) > 0
      ? Math.min(4, Math.max(0.25, Number(props.rate)))
      : 1
  clock += dt * rate
  emitDue()
  updateActive()
}

watch(
  () => props.epoch,
  () => resetAt(resolvedTime.value),
)

watch(
  () => props.area,
  () => resetAt(resolvedTime.value),
)

// 字体 / 粗细 / 颜色设置即时应用到屏幕上的弹幕与新弹幕
watch(
  () => [props.fontFamily, props.fontWeight, props.color] as const,
  () => {
    const family = danmakuFontStack(props.fontFamily)
    const weight = String(normalizeDanmakuFontWeight(props.fontWeight))
    for (const item of active) {
      item.el.style.fontFamily = family
      item.el.style.fontWeight = weight
      item.el.style.color = item.ownColor || props.color || 'rgba(255, 255, 255, 0.88)'
      item.width = item.el.offsetWidth || item.width
    }
  },
)

watch(
  resolvedTime,
  (time) => {
    const next = Math.max(0, Number(time) || 0)
    const predicted = clock
    if (!props.playing) {
      // 暂停时只响应真正的 seek；进度事件不应当清空正在显示的弹幕
      if (Math.abs(next - predicted) > 1.2) resetAt(next)
      return
    }
    if (Math.abs(next - predicted) > 1.2) {
      resetAt(next)
      return
    }
    // 事件进度只做轻微校准，避免 5Hz 进度推回导致弹幕倒退
    if (Math.abs(next - predicted) > 0.35) clock = next
  },
)

watch(
  () => props.playing,
  (playing) => {
    lastTs = 0
    if (playing && Math.abs(Math.max(0, resolvedTime.value) - clock) > 1.2) {
      resetAt(resolvedTime.value)
    }
  },
)

const sortedWatchSource = () =>
  `${sorted.value.length}:${sorted.value[sorted.value.length - 1]?.timeMs ?? 0}`
watch(sortedWatchSource, () => {
  cursor = lowerBound(Math.max(0, Math.floor((clock - 1) * 1000)))
})

function onResize(): void {
  measureStage()
}

onMounted(() => {
  measureStage()
  resetAt(resolvedTime.value)
  rafId = requestAnimationFrame(tick)
  if (typeof ResizeObserver !== 'undefined' && host.value) {
    resizeObserver = new ResizeObserver(onResize)
    resizeObserver.observe(host.value)
  }
  window.addEventListener('resize', onResize)
})

onBeforeUnmount(() => {
  cancelAnimationFrame(rafId)
  resizeObserver?.disconnect()
  resizeObserver = null
  window.removeEventListener('resize', onResize)
  clearStage()
  sent.clear()
})
</script>

<template>
  <div
    ref="host"
    class="vbox-danmaku-layer"
    :style="{ opacity: enabled ? opacity : 0 }"
    aria-hidden="true"
  ></div>
</template>

<style scoped>
.vbox-danmaku-layer {
  position: absolute;
  inset: 0;
  z-index: 2;
  overflow: hidden;
  pointer-events: none;
  transition: opacity 0.16s ease;
}
</style>
