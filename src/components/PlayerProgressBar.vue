<!-- 播放器进度条（独立叶子组件）：
     - 只依赖高频字段（positionSec / durationSec / bufferedRanges / bufferSpeedBps）
     - 从 PlayerControls 拆出，避免 5Hz 进度刷新带动整个控制条 VDOM 重渲染 -->
<script setup lang="ts">
import { computed, onBeforeUnmount, reactive, ref, useId, watch } from 'vue'
import { formatDuration } from '@/utils/format'
import type { PlayerChapter, PlayerHighlightPoint, PlayerPreview, PlayerState } from '@/types'

const props = withDefaults(
  defineProps<{
    state: PlayerState
    disabled?: boolean
    /** 章节进度条：章节起点/终点、标题与可选封面（按时间升序渲染章节刻度与悬停章节名） */
    chapters?: PlayerChapter[]
    /** 高能进度条：按时间分布的 0-1 热度采样点，渲染为进度条上方曲线 */
    highlightPoints?: PlayerHighlightPoint[]
    /** 进度条悬停画面预览（时间轴雪碧图） */
    preview?: PlayerPreview | null
  }>(),
  {
    disabled: false,
    chapters: () => [],
    highlightPoints: () => [],
    preview: null,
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
const hoverElRef = ref<HTMLElement | null>(null)
/** 悬停提示/预览卡片当前宽度的一半，用于左右边界夹取，避免最左/最右时被裁切 */
let hoverHalfWidth = 98
let hoverResizeObserver: ResizeObserver | null = null

function syncHoverTransform(percent: number): void {
  const track = trackRef.value
  const hoverEl = hoverElRef.value
  if (!track || !hoverEl) return
  const width = track.clientWidth
  if (width <= 0) return
  // 到达两端时让提示卡片边缘与进度条轨道左右端对齐
  const minX = hoverHalfWidth
  const maxX = width - hoverHalfWidth
  const rawX = (percent / 100) * width
  // 轨道过窄、提示比轨道还宽时居中，避免左右夹取死循环
  const x = maxX <= minX ? width / 2 : Math.min(maxX, Math.max(minX, rawX))
  hoverEl.style.transform = `translate3d(${x.toFixed(1)}px, 0, 0) translateX(-50%)`
}

watch(
  hoverElRef,
  (el) => {
    hoverResizeObserver?.disconnect()
    hoverResizeObserver = null
    if (!el) return
    hoverHalfWidth = el.getBoundingClientRect().width / 2
    if (typeof ResizeObserver !== 'undefined') {
      hoverResizeObserver = new ResizeObserver(() => {
        if (hoverElRef.value !== el) return
        const width = el.getBoundingClientRect().width
        if (width > 0) {
          hoverHalfWidth = width / 2
          if (hoverPercent.value !== null) syncHoverTransform(hoverPercent.value)
        }
      })
      hoverResizeObserver.observe(el)
    }
    if (hoverPercent.value !== null) syncHoverTransform(hoverPercent.value)
  },
  { flush: 'post' },
)

onBeforeUnmount(() => {
  hoverResizeObserver?.disconnect()
  hoverResizeObserver = null
})

function percentAt(clientX: number): number {
  const rect = trackRef.value?.getBoundingClientRect()
  if (!rect || rect.width <= 0) return 0
  return Math.min(100, Math.max(0, ((clientX - rect.left) / rect.width) * 100))
}

function onTrackDown(event: PointerEvent) {
  if (props.disabled || duration.value <= 0) return
  event.preventDefault()
  dragging.value = true
  dragPercent.value = percentAt(event.clientX)
  hoverPercent.value = dragPercent.value
  syncHoverTransform(dragPercent.value)
    ; (event.currentTarget as HTMLElement).setPointerCapture?.(event.pointerId)
}

function onTrackMove(event: PointerEvent) {
  const percentValue = percentAt(event.clientX)
  hoverPercent.value = percentValue
  syncHoverTransform(percentValue)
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

/* ---------------- 章节进度条 / 高能进度条 ---------------- */

const normalizedChapters = computed(() => {
  const out: Array<{
    startSec: number
    endSec: number | null
    title: string
    image: string
    key: string
  }> = []
  props.chapters.forEach((chapter, index) => {
    const startSec = Number(chapter?.startSec)
    if (!Number.isFinite(startSec) || startSec < 0) return
    const endRaw = chapter?.endSec
    const endSec =
      typeof endRaw === 'number' && Number.isFinite(endRaw) && endRaw > startSec ? endRaw : null
    const title = typeof chapter?.title === 'string' ? chapter.title.trim() : ''
    const image = typeof chapter?.image === 'string' ? chapter.image.trim() : ''
    out.push({ startSec, endSec, title, image, key: `${index}-${startSec}-${title}` })
  })
  return out.sort((a, b) => a.startSec - b.startSec)
})

/* ---------------- 悬停画面预览（时间轴雪碧图 / 章节封面兜底） ---------------- */

interface NormalizedPreviewSheet {
  url: string
  cols: number
  rows: number
  cellWidth: number
  cellHeight: number
  startSec: number
  frameCount: number
}

const normalizedPreview = computed<{ intervalSec: number; sheets: NormalizedPreviewSheet[] } | null>(() => {
  const raw = props.preview
  if (!raw) return null
  const intervalSec = Number(raw.intervalSec)
  if (!Number.isFinite(intervalSec) || intervalSec <= 0 || intervalSec > 3600) return null
  const sheets: NormalizedPreviewSheet[] = []
  let cursor = 0
  let totalFrames = 0
  for (const sheet of Array.isArray(raw.sheets) ? raw.sheets : []) {
    if (sheets.length >= 64 || totalFrames >= 5000) break
    const url = typeof sheet?.url === 'string' ? sheet.url.trim() : ''
    if (!/^https?:\/\//i.test(url)) continue
    const cols = Math.floor(Number(sheet?.cols))
    const rows = Math.floor(Number(sheet?.rows))
    const cellWidth = Number(sheet?.cellWidth)
    const cellHeight = Number(sheet?.cellHeight)
    if (!Number.isFinite(cols) || cols < 1 || cols > 32) continue
    if (!Number.isFinite(rows) || rows < 1 || rows > 32) continue
    if (!Number.isFinite(cellWidth) || cellWidth <= 0 || cellWidth > 4096) continue
    if (!Number.isFinite(cellHeight) || cellHeight <= 0 || cellHeight > 4096) continue
    const maxFrames = cols * rows
    const rawCount = Number(sheet?.frameCount)
    const requested = Number.isFinite(rawCount) && rawCount >= 1 ? Math.floor(rawCount) : maxFrames
    const frameCount = Math.min(maxFrames, requested, 5000 - totalFrames)
    if (frameCount < 1) continue
    const rawStart = Number(sheet?.startSec)
    const hasStart = sheet?.startSec !== undefined && sheet?.startSec !== null
    const startSec = hasStart && Number.isFinite(rawStart) && rawStart >= 0 ? rawStart : cursor
    sheets.push({ url, cols, rows, cellWidth, cellHeight, startSec, frameCount })
    totalFrames += frameCount
    cursor = startSec + frameCount * intervalSec
  }
  return sheets.length ? { intervalSec, sheets } : null
})

const failedPreviewUrls = reactive(new Set<string>())
const failedChapterImages = reactive(new Set<string>())

function previewFrameAt(sec: number) {
  const preview = normalizedPreview.value
  if (!preview) return null
  const sheets = preview.sheets
  let chosen = sheets[sheets.length - 1]
  for (const sheet of sheets) {
    const end = sheet.startSec + sheet.frameCount * preview.intervalSec
    if (sec < end) {
      chosen = sheet
      break
    }
  }
  const rawLocal = Math.floor((sec - chosen.startSec) / preview.intervalSec)
  const local = Math.max(
    0,
    Math.min(chosen.frameCount - 1, Number.isFinite(rawLocal) ? rawLocal : 0),
  )
  return {
    sheet: chosen,
    col: local % chosen.cols,
    row: Math.floor(local / chosen.cols),
  }
}

const hoverPreviewFrame = computed(() =>
  hoverSec.value === null ? null : previewFrameAt(hoverSec.value),
)

const hoverSpriteFrame = computed(() => {
  const frame = hoverPreviewFrame.value
  if (!frame || failedPreviewUrls.has(frame.sheet.url)) return null
  return frame
})

const hoverChapterImage = computed(() => {
  const image = hoverChapter.value?.image || ''
  if (!image || failedChapterImages.has(image)) return ''
  return image
})

const showMediaPreview = computed(
  () => hoverPercent.value !== null && (!!hoverSpriteFrame.value || !!hoverChapterImage.value),
)

const hoverMediaStyle = computed(() => {
  const frame = hoverSpriteFrame.value
  return {
    aspectRatio: frame
      ? `${frame.sheet.cellWidth} / ${frame.sheet.cellHeight}`
      : '16 / 9',
  }
})

const hoverSpriteStyle = computed(() => {
  const frame = hoverSpriteFrame.value
  if (!frame) return undefined
  return {
    width: `${frame.sheet.cols * 100}%`,
    height: `${frame.sheet.rows * 100}%`,
    transform: `translate(${-frame.col * (100 / frame.sheet.cols)}%, ${-frame.row * (100 / frame.sheet.rows)}%)`,
  }
})

function onPreviewError(): void {
  const url = hoverSpriteFrame.value?.sheet.url
  if (url) failedPreviewUrls.add(url)
}

function onChapterImageError(): void {
  const image = hoverChapterImage.value
  if (image) failedChapterImages.add(image)
}

function preloadImage(url: string): void {
  if (!url || typeof Image === 'undefined') return
  try {
    const image = new Image()
    image.decoding = 'async'
    image.src = url
  } catch {
    // 忽略预加载失败；真正悬停时由 <img> error 事件降级
  }
}

watch(
  normalizedPreview,
  (preview) => {
    if (!preview) return
    for (const sheet of preview.sheets) preloadImage(sheet.url)
  },
  { immediate: true },
)

watch(
  () =>
    normalizedChapters.value
      .map((chapter) => chapter.image)
      .filter(Boolean)
      .join('|'),
  () => {
    for (const chapter of normalizedChapters.value) {
      if (chapter.image) preloadImage(chapter.image)
    }
  },
  { immediate: true },
)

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

/** 低于 2% 的曲线基本贴近基线，不展示“高能 1%”这类噪声文案 */
const MIN_HOVER_HIGHLIGHT_PERCENT = 2

const hoverHighlightPercent = computed(() => {
  if (hoverSec.value === null || !hasHighlight.value) return null
  const value = highlightValueAt(hoverSec.value)
  if (value === null) return null
  const percent = Math.round(value * 100)
  return percent >= MIN_HOVER_HIGHLIGHT_PERCENT ? percent : null
})

/** 保留上一次高能文案，让提示收起时也能平滑过渡宽度 */
const tipHighlightText = ref('')
watch(hoverHighlightPercent, (value) => {
  if (value !== null && value > 0) tipHighlightText.value = ` · 高能 ${value}%`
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
      <!-- hover 时显示画面预览卡片（帧拼图优先，其次章节封面） -->
      <div
        v-if="showMediaPreview"
        ref="hoverElRef"
        class="progress-preview"
      >
        <div
          class="progress-preview-media"
          :style="hoverMediaStyle"
        >
          <img
            v-if="hoverSpriteFrame"
            class="progress-preview-sprite"
            :src="hoverSpriteFrame.sheet.url"
            :style="hoverSpriteStyle"
            alt=""
            draggable="false"
            @error="onPreviewError"
          />
          <img
            v-else-if="hoverChapterImage"
            class="progress-preview-image"
            :src="hoverChapterImage"
            alt=""
            draggable="false"
            @error="onChapterImageError"
          />
          <span class="progress-preview-time">{{ hoverLabel }}</span>
        </div>
        <div
          v-if="hoverChapter?.title || (hoverHighlightPercent !== null && hoverHighlightPercent > 0)"
          class="progress-preview-meta"
        >
          <span v-if="hoverChapter?.title" class="progress-preview-title">{{ hoverChapter.title }}</span>
          <span
            v-if="hoverHighlightPercent !== null && hoverHighlightPercent > 0"
            class="progress-preview-highlight"
          >高能 {{ hoverHighlightPercent }}%</span>
        </div>
      </div>
      <!-- 无画面预览时退回紧凑文字提示：章节名 / 时间 / 高能值 -->
      <div
        v-else-if="hoverPercent !== null"
        ref="hoverElRef"
        class="progress-tip"
        :class="{ 'has-highlight': hoverHighlightPercent !== null && hoverHighlightPercent > 0 }"
      >
        <span v-if="hoverChapter?.title" class="progress-tip-chapter">
          {{ hoverChapter.title }}
        </span>
        <span class="progress-tip-time">
          {{ hoverLabel
          }}<span class="progress-tip-highlight">{{ tipHighlightText }}</span>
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
  height: 26px;
}

.progress {
  position: relative;
  flex: 1;
  min-width: 0;
  height: 26px;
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

/* hover 画面预览卡片：缩略帧 + 时间 + 章节名 */
.progress-preview {
  position: absolute;
  bottom: calc(100% + 4px);
  left: 0;
  z-index: 5;
  box-sizing: border-box;
  width: 196px;
  padding: 6px;
  border-radius: 12px;
  background: rgba(16, 18, 24, 0.92);
  color: rgba(255, 255, 255, 0.94);
  box-shadow: 0 10px 28px rgba(0, 0, 0, 0.46);
  transform: translateX(-50%);
  will-change: transform;
  /* 宿主全局 `* { transition: all .1s }` 会让提示/预览跟随鼠标时产生 100ms 拖尾，必须显式关闭 */
  transition: none;
  pointer-events: none;
}

.progress-preview-media {
  position: relative;
  width: 100%;
  overflow: hidden;
  border-radius: 8px;
  background: #000;
}

.progress-preview-sprite,
.progress-preview-image {
  position: absolute;
  top: 0;
  left: 0;
  display: block;
  max-width: none;
  user-select: none;
  -webkit-user-drag: none;
}

.progress-preview-sprite {
  /* 帧切换时雪碧图位移必须即时生效，同样不能继承全局 0.1s 过渡 */
  transition: none;
}

.progress-preview-image {
  width: 100%;
  height: 100%;
  object-fit: cover;
}

.progress-preview-time {
  position: absolute;
  bottom: 6px;
  left: 50%;
  padding: 2px 8px;
  border-radius: 10000px;
  background: rgba(0, 0, 0, 0.68);
  color: #fff;
  font-family: var(--font-mono);
  font-size: 11px;
  font-variant-numeric: tabular-nums;
  line-height: 1.3;
  white-space: nowrap;
  transform: translateX(-50%);
}

.progress-preview-meta {
  display: flex;
  flex-direction: column;
  gap: 1px;
  padding: 6px 2px 1px;
}

.progress-preview-title {
  overflow: hidden;
  font-size: 12px;
  font-weight: 600;
  line-height: 1.35;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.progress-preview-highlight {
  font-size: 10px;
  line-height: 1.35;
  color: color-mix(in srgb, var(--accent) 78%, #fff);
}

/* hover 进度条（无预览画面）：浮在进度条/滑块上方，避免被鼠标指针挡住 */
.progress-tip {
  position: absolute;
  top: auto;
  /* 提示底边与滑块顶边（容器顶部向下 3px）紧挨着 */
  bottom: calc(100% - 3px);
  left: 0;
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 1px;
  padding: 3px 9px;
  border-radius: 9px;
  background: #000;
  color: #fff;
  font-family: var(--font-mono);
  font-size: 11px;
  font-variant-numeric: tabular-nums;
  line-height: 1.35;
  white-space: nowrap;
  transform: translateX(-50%);
  will-change: transform;
  /* 覆盖宿主全局 `* { transition: all .1s }`，否则时间提示会滞后鼠标约 100ms */
  transition: none;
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
  color: #fff;
}

.progress-tip-highlight {
  display: inline-block;
  max-width: 0;
  overflow: hidden;
  color: color-mix(in srgb, var(--accent) 78%, #fff);
  vertical-align: bottom;
  white-space: nowrap;
  transition: max-width 0.18s ease;
}

.progress-tip.has-highlight .progress-tip-highlight {
  max-width: 9em;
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
