<!-- 播放器进度条（独立叶子组件）：
     - 只依赖高频字段（positionSec / durationSec / bufferedRanges / bufferSpeedBps）
     - 从 PlayerControls 拆出，避免 5Hz 进度刷新带动整个控制条 VDOM 重渲染 -->
<script setup lang="ts">
import { computed, ref, useId } from 'vue'
import { formatDuration } from '@/utils/format'
import type { PlayerChapter, PlayerHighlightPoint, PlayerState } from '@/types'

const props = withDefaults(
  defineProps<{
    state: PlayerState
    disabled?: boolean
    /** 章节进度条：章节起点/终点与标题（按时间升序渲染章节刻度与悬停章节名） */
    chapters?: PlayerChapter[]
    /** 高能进度条：按时间分布的 0-1 热度采样点，渲染为进度条上方曲线 */
    highlightPoints?: PlayerHighlightPoint[]
  }>(),
  {
    disabled: false,
    chapters: () => [],
    highlightPoints: () => [],
  },
)

const emit = defineEmits<{
  (e: 'seek', sec: number): void
}>()

const highlightGradientId = `pc-highlight-${useId()}`

const duration = computed(() => (props.state.durationSec > 0 ? props.state.durationSec : 0))
const position = computed(() => {
  const pos = Math.max(0, props.state.positionSec)
  return duration.value > 0 ? Math.min(pos, duration.value) : pos
})
const percent = computed(() => {
  if (duration.value <= 0) return 0
  return Math.min(100, Math.max(0, (position.value / duration.value) * 100))
})
/** 真实已缓冲且可寻址的区间（可多段、可不连续；不随播放位或拖动改变位置） */
const bufferedSegments = computed(() => {
  if (duration.value <= 0) return []
  const total = duration.value
  const segments: Array<{ left: number; width: number; key: string }> = []
  for (const range of props.state.bufferedRanges ?? []) {
    const start = Math.max(0, Math.min(total, Number(range.startSec)))
    const end = Math.max(start, Math.min(total, Number(range.endSec)))
    if (!Number.isFinite(start) || !Number.isFinite(end) || end - start <= 0.05) continue
    const left = (start / total) * 100
    const width = ((end - start) / total) * 100
    segments.push({ left, width, key: `${start.toFixed(3)}-${end.toFixed(3)}` })
  }
  return segments.slice(0, 64)
})
const totalLabel = computed(() => (duration.value > 0 ? formatDuration(duration.value) : '--:--'))

/* ---------------- 进度条：hover 提示 + 拖拽 seek ---------------- */

const trackRef = ref<HTMLElement | null>(null)
const dragging = ref(false)
const dragPercent = ref(0)
/** 鼠标悬停位置（0-100）；null = 未悬停 */
const hoverPercent = ref<number | null>(null)

function percentAt(clientX: number): number {
  const rect = trackRef.value?.getBoundingClientRect()
  if (!rect || rect.width <= 0) return 0
  return Math.min(100, Math.max(0, ((clientX - rect.left) / rect.width) * 100))
}

function onTrackDown(event: PointerEvent) {
  if (props.disabled || duration.value <= 0) return
  dragging.value = true
  dragPercent.value = percentAt(event.clientX)
  hoverPercent.value = dragPercent.value
    ; (event.currentTarget as HTMLElement).setPointerCapture?.(event.pointerId)
}

function onTrackMove(event: PointerEvent) {
  const percentValue = percentAt(event.clientX)
  hoverPercent.value = percentValue
  if (dragging.value) dragPercent.value = percentValue
}

function onTrackUp(event: PointerEvent) {
  if (!dragging.value) return
  const percentValue = percentAt(event.clientX)
  dragging.value = false
    ; (event.currentTarget as HTMLElement).releasePointerCapture?.(event.pointerId)
  emit('seek', (percentValue / 100) * duration.value)
}

function onTrackLeave() {
  if (!dragging.value) hoverPercent.value = null
}

/** 滑块位置：拖拽时跟手，否则跟随播放进度 */
const thumbPercent = computed(() => (dragging.value ? dragPercent.value : percent.value))
/** 滑块本身就是当前播放时间（拖拽时显示目标时间） */
const thumbLabel = computed(() => {
  if (duration.value <= 0) return '--:--'
  return formatDuration((thumbPercent.value / 100) * duration.value)
})
/** 悬停提示：鼠标在进度条上时显示该位置的时间 */
const hoverLabel = computed(() => {
  if (hoverPercent.value === null || duration.value <= 0) return ''
  return formatDuration((hoverPercent.value / 100) * duration.value)
})
/** 两端向内收，避免滑块 / 提示被裁掉 */
const thumbLeft = computed(() => `clamp(24px, ${thumbPercent.value}%, calc(100% - 24px))`)
const hoverLeft = computed(() =>
  hoverPercent.value === null
    ? '0'
    : `clamp(30px, ${hoverPercent.value}%, calc(100% - 30px))`,
)

/* ---------------- 章节进度条 / 高能进度条 ---------------- */

const normalizedChapters = computed(() => {
  const out: Array<{
    startSec: number
    endSec: number | null
    title: string
    key: string
  }> = []
  props.chapters.forEach((chapter, index) => {
    const startSec = Number(chapter?.startSec)
    if (!Number.isFinite(startSec) || startSec < 0) return
    const endRaw = chapter?.endSec
    const endSec =
      typeof endRaw === 'number' && Number.isFinite(endRaw) && endRaw > startSec ? endRaw : null
    const title = typeof chapter?.title === 'string' ? chapter.title.trim() : ''
    out.push({ startSec, endSec, title, key: `${index}-${startSec}-${title}` })
  })
  return out.sort((a, b) => a.startSec - b.startSec)
})

const chapterMarkers = computed(() => {
  if (duration.value <= 0) return []
  return normalizedChapters.value
    .filter((chapter) => chapter.startSec > 0.05 && chapter.startSec < duration.value - 0.05)
    .map((chapter) => ({
      ...chapter,
      left: (chapter.startSec / duration.value) * 100,
    }))
})

function chapterAtTime(sec: number) {
  let found: (typeof normalizedChapters.value)[number] | null = null
  for (const chapter of normalizedChapters.value) {
    if (chapter.startSec <= sec + 1e-3) found = chapter
    else break
  }
  if (!found) return null
  if (typeof found.endSec === 'number' && sec > found.endSec + 1e-3) return null
  return found
}

const normalizedHighlights = computed(() => {
  const points: Array<{ timeSec: number; value: number }> = []
  for (const point of props.highlightPoints) {
    const timeSec = Number(point?.timeSec)
    const rawValue = Number(point?.value)
    if (!Number.isFinite(timeSec) || timeSec < 0 || !Number.isFinite(rawValue)) continue
    points.push({ timeSec, value: Math.min(1, Math.max(0, rawValue)) })
  }
  points.sort((a, b) => a.timeSec - b.timeSec)
  const merged: Array<{ timeSec: number; value: number }> = []
  for (const point of points) {
    const last = merged[merged.length - 1]
    if (last && Math.abs(last.timeSec - point.timeSec) < 1e-3) {
      last.value = Math.max(last.value, point.value)
    } else {
      merged.push({ ...point })
    }
  }
  return merged.slice(0, 600)
})

const hasHighlight = computed(
  () =>
    duration.value > 0 &&
    normalizedHighlights.value.some((point) => point.value > 0.01),
)

const hoverSec = computed(() => {
  if (hoverPercent.value === null || duration.value <= 0) return null
  return (hoverPercent.value / 100) * duration.value
})

const hoverChapter = computed(() =>
  hoverSec.value === null ? null : chapterAtTime(hoverSec.value),
)

function highlightValueAt(sec: number): number | null {
  const points = normalizedHighlights.value
  if (!points.length) return null
  if (sec <= points[0].timeSec) return points[0].value
  const last = points[points.length - 1]
  if (sec >= last.timeSec) return last.value
  let lo = 0
  let hi = points.length - 1
  while (lo + 1 < hi) {
    const mid = (lo + hi) >> 1
    if (points[mid].timeSec <= sec) lo = mid
    else hi = mid
  }
  const a = points[lo]
  const b = points[hi]
  if (b.timeSec <= a.timeSec) return a.value
  const t = (sec - a.timeSec) / (b.timeSec - a.timeSec)
  return a.value + (b.value - a.value) * t
}

const hoverHighlightPercent = computed(() => {
  if (hoverSec.value === null || !hasHighlight.value) return null
  const value = highlightValueAt(hoverSec.value)
  return value === null ? null : Math.round(value * 100)
})

/** 高能曲线：SVG viewBox 0 0 1000 24，底部基线 23，顶部留 2px */
const highlightGeometry = computed(() => {
  if (!hasHighlight.value) return { line: '', area: '' }
  const total = duration.value
  const width = 1000
  const height = 24
  const baseline = height - 1
  const top = 2
  const raw = normalizedHighlights.value.map((point) => ({
    x: Math.min(width, Math.max(0, (point.timeSec / total) * width)),
    y: baseline - point.value * (baseline - top),
  }))
  const points = [...raw]
  if (points[0].x > 0.5) points.unshift({ x: 0, y: baseline })
  if (points[points.length - 1].x < width - 0.5) points.push({ x: width, y: baseline })
  let line = `M ${points[0].x.toFixed(2)} ${points[0].y.toFixed(2)}`
  for (let i = 1; i < points.length; i += 1) {
    const prev = points[i - 1]
    const cur = points[i]
    const midX = (prev.x + cur.x) / 2
    line += ` C ${midX.toFixed(2)} ${prev.y.toFixed(2)}, ${midX.toFixed(2)} ${cur.y.toFixed(2)}, ${cur.x.toFixed(2)} ${cur.y.toFixed(2)}`
  }
  const first = points[0]
  const last = points[points.length - 1]
  const area = `${line} L ${last.x.toFixed(2)} ${baseline} L ${first.x.toFixed(2)} ${baseline} Z`
  return { line, area }
})
</script>

<template>
  <div class="row progress-row">
    <div
      ref="trackRef"
      class="progress"
      :class="{
        'is-dragging': dragging,
        'is-disabled': disabled || duration <= 0,
        'has-highlight': hasHighlight,
      }"
      role="slider"
      aria-label="播放进度"
      :aria-valuemin="0"
      :aria-valuemax="100"
      :aria-valuenow="Math.round(percent)"
      tabindex="0"
      @pointerdown="onTrackDown"
      @pointermove="onTrackMove"
      @pointerup="onTrackUp"
      @pointercancel="onTrackUp"
      @pointerleave="onTrackLeave"
    >
      <!-- 高能进度条：按时间分布的热度曲线，绘制在轨道上方 -->
      <svg
        v-if="hasHighlight"
        class="progress-highlight"
        viewBox="0 0 1000 24"
        preserveAspectRatio="none"
        aria-hidden="true"
      >
        <defs>
          <linearGradient :id="highlightGradientId" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" class="progress-highlight-stop-top" />
            <stop offset="100%" class="progress-highlight-stop-bottom" />
          </linearGradient>
        </defs>
        <path :d="highlightGeometry.area" :fill="`url(#${highlightGradientId})`" />
      </svg>
      <div class="progress-track">
        <!-- 真实缓冲区间（可多段、可不连续；不随播放位或拖动改变位置） -->
        <div
          v-for="segment in bufferedSegments"
          :key="segment.key"
          class="progress-buffer"
          :style="{ left: `${segment.left}%`, width: `${segment.width}%` }"
        />
        <div
          class="progress-fill"
          :style="{ width: `${percent}%` }"
        />
      </div>
      <!-- 章节进度条：章节起点刻度 -->
      <div
        v-if="chapterMarkers.length"
        class="progress-chapter-marks"
        aria-hidden="true"
      >
        <span
          v-for="chapter in chapterMarkers"
          :key="chapter.key"
          class="progress-chapter-mark"
          :style="{ left: `${chapter.left}%` }"
        />
      </div>
      <!-- 滑块 = 当前播放时间（10000px 圆角胶囊） -->
      <div
        class="progress-thumb"
        :style="{ left: thumbLeft }"
      >{{ thumbLabel }}</div>
      <!-- hover 时在光标位置显示该处时间 / 章节 / 高能值 -->
      <div
        v-if="hoverPercent !== null"
        class="progress-tip"
        :style="{ left: hoverLeft }"
      >
        <span v-if="hoverChapter?.title" class="progress-tip-chapter">
          {{ hoverChapter.title }}
        </span>
        <span class="progress-tip-time">
          {{ hoverLabel
          }}<span
            v-if="hoverHighlightPercent !== null && hoverHighlightPercent > 0"
            class="progress-tip-highlight"
          > · 高能 {{ hoverHighlightPercent }}%</span>
        </span>
      </div>
    </div>

    <span class="time-total">{{ totalLabel }}</span>
  </div>
</template>

<style scoped>
.row {
  display: flex;
  align-items: center;
  min-width: 0;
}

/* ---------------- 第一行：进度条 + 总时长 ---------------- */

.progress-row {
  gap: var(--space-3);
  padding-bottom: 2px;
}

.progress {
  position: relative;
  flex: 1;
  min-width: 0;
  height: 22px;
  cursor: pointer;
  touch-action: none;
}

.progress.is-disabled {
  cursor: default;
  opacity: 0.6;
}

/* 高能进度条：进度轨道上方的热度面积曲线 */
.progress-highlight {
  position: absolute;
  right: 0;
  bottom: calc(50% + 3px);
  left: 0;
  width: 100%;
  height: 14px;
  overflow: visible;
  pointer-events: none;
}

.progress-highlight-stop-top {
  stop-color: var(--accent);
  stop-opacity: 0.78;
}

.progress-highlight-stop-bottom {
  stop-color: var(--accent);
  stop-opacity: 0.06;
}

.progress-track {
  position: absolute;
  top: 50%;
  right: 0;
  left: 0;
  height: 4px;
  border-radius: 10000px;
  background: rgba(255, 255, 255, 0.28);
  transform: translateY(-50%);
}

.progress-fill {
  position: absolute;
  top: 0;
  bottom: 0;
  left: 0;
  border-radius: 10000px;
  background: var(--accent);
  /* 后端状态约 5Hz 推送：补间过渡，避免进度条/滑块一格一格跳 */
  transition: width 0.18s linear;
}

/* 拖动进度条时实时跟手，不做补间 */
.progress.is-dragging .progress-fill,
.progress.is-dragging .progress-thumb {
  transition: none;
}

/* 缓存进度：半透明白，叠在轨道背景上、播放进度下方；宽度变化带过渡（后端约 5Hz 更新） */
.progress-buffer {
  position: absolute;
  top: 0;
  bottom: 0;
  border-radius: 10000px;
  background: rgba(255, 255, 255, 0.45);
  transition: width 0.2s ease;
  pointer-events: none;
}

/* 章节进度条：章节起点刻度 */
.progress-chapter-marks {
  position: absolute;
  inset: 0;
  pointer-events: none;
}

.progress-chapter-mark {
  position: absolute;
  top: 50%;
  width: 1.5px;
  height: 10px;
  border-radius: 10000px;
  background: rgba(255, 255, 255, 0.9);
  box-shadow: 0 0 0 1px rgba(0, 0, 0, 0.22);
  transform: translate(-50%, -50%);
}

/* 滑块 = 当前播放时间（胶囊） */
.progress-thumb {
  position: absolute;
  top: 50%;
  display: flex;
  align-items: center;
  justify-content: center;
  height: 20px;
  padding: 0 8px;
  border-radius: 10000px;
  background: var(--accent);
  color: #fff;
  font-family: var(--font-mono);
  font-size: 11px;
  font-variant-numeric: tabular-nums;
  line-height: 1;
  white-space: nowrap;
  box-shadow: 0 1px 6px rgba(0, 0, 0, 0.35);
  transform: translate(-50%, -50%);
  transition: left 0.18s linear;
  pointer-events: none;
}

/* hover 进度条：在光标位置显示该处时间 / 章节 / 高能值 */
.progress-tip {
  position: absolute;
  bottom: calc(100% - 2px);
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 1px;
  padding: 3px 9px;
  border-radius: 9px;
  background: rgba(0, 0, 0, 0.78);
  color: rgba(255, 255, 255, 0.94);
  font-family: var(--font-mono);
  font-size: 11px;
  font-variant-numeric: tabular-nums;
  line-height: 1.35;
  white-space: nowrap;
  transform: translateX(-50%);
  pointer-events: none;
}

.progress-tip-chapter {
  max-width: 180px;
  overflow: hidden;
  font-family: var(--font-family);
  font-weight: 600;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.progress-tip-time {
  color: rgba(255, 255, 255, 0.88);
}

.progress-tip-highlight {
  color: color-mix(in srgb, var(--accent) 78%, #fff);
}

.time-total {
  flex-shrink: 0;
  min-width: 46px;
  font-family: var(--font-mono);
  font-size: 12px;
  font-variant-numeric: tabular-nums;
  color: rgba(255, 255, 255, 0.78);
  text-align: right;
}

@media (prefers-reduced-motion: reduce) {
  .progress-track,
  .progress-buffer,
  .progress-thumb {
    transition: none;
  }
}
</style>
