// 播放偏好：循环、片头/片尾标记（localStorage）。
// 只负责「值」与持久化；到达片尾/结束后的动作由 services/playback-flow 决策。
import { computed, ref, watch, type ComputedRef, type Ref } from 'vue'
import { formatDuration } from '@/utils/format'

type Notify = (text: string, level?: 'success' | 'info' | 'warning' | 'error') => unknown

const PREF_LOOP = 'vbox.player.loop'
const MARKER_STORAGE = 'vbox.player.markers'

interface MarkerSet {
  intro?: number
  outro?: number
}

function readBoolPref(key: string, fallback: boolean): boolean {
  try {
    const raw = localStorage.getItem(key)
    if (raw === null) return fallback
    return raw === '1'
  } catch {
    return fallback
  }
}

function writeBoolPref(key: string, value: boolean) {
  try {
    localStorage.setItem(key, value ? '1' : '0')
  } catch {
    // localStorage 不可用（隐私模式等）：仅内存态
  }
}

function readMarkerStore(): Record<string, MarkerSet> {
  try {
    const raw = localStorage.getItem(MARKER_STORAGE)
    const parsed = raw ? (JSON.parse(raw) as unknown) : null
    return parsed && typeof parsed === 'object' ? (parsed as Record<string, MarkerSet>) : {}
  } catch {
    return {}
  }
}

function writeMarkerStore(store: Record<string, MarkerSet>) {
  try {
    localStorage.setItem(MARKER_STORAGE, JSON.stringify(store))
  } catch {
    // 忽略持久化失败
  }
}

export function usePlaybackMarkers(options: {
  markerKey: ComputedRef<string>
  seriesName: ComputedRef<string>
  title: ComputedRef<string>
  position: Readonly<Ref<number>>
  ui: { notify: Notify }
}) {
  const loop = ref(readBoolPref(PREF_LOOP, false))
  const introSec = ref<number | null>(null)
  const outroSec = ref<number | null>(null)
  /** 本集片尾是否已触发；由流程决策更新，打开新媒体 / 重设片尾时复位。 */
  const outroFired = ref(false)

  watch(loop, (value) => writeBoolPref(PREF_LOOP, value))

  /** 当前标记键：优先 markerKey，退化到剧集名 / 单集标题 */
  const markerId = computed(() => options.markerKey.value || options.seriesName.value || options.title.value || '')

  function loadMarkers() {
    const id = markerId.value
    if (!id) {
      introSec.value = null
      outroSec.value = null
      return
    }
    const set = readMarkerStore()[id]
    introSec.value = typeof set?.intro === 'number' ? set.intro : null
    outroSec.value = typeof set?.outro === 'number' ? set.outro : null
  }

  watch(markerId, loadMarkers, { immediate: true })

  function persistMarkers() {
    const id = markerId.value
    if (!id) return
    const store = readMarkerStore()
    const next: MarkerSet = {}
    if (typeof introSec.value === 'number') next.intro = introSec.value
    if (typeof outroSec.value === 'number') next.outro = outroSec.value
    if (next.intro === undefined && next.outro === undefined) delete store[id]
    else store[id] = next
    writeMarkerStore(store)
  }

  const currentPosition = computed(() => Math.max(0, Math.round(options.position.value)))

  function setIntro() {
    introSec.value = currentPosition.value
    persistMarkers()
    options.ui.notify(`片头已设为 ${formatDuration(currentPosition.value)}`, 'success')
  }

  function clearIntro() {
    introSec.value = null
    persistMarkers()
    options.ui.notify('已清除片头标记', 'info')
  }

  function setOutro() {
    outroSec.value = currentPosition.value
    outroFired.value = false
    persistMarkers()
    options.ui.notify(`片尾已设为 ${formatDuration(currentPosition.value)}`, 'success')
  }

  function clearOutro() {
    outroSec.value = null
    outroFired.value = false
    persistMarkers()
    options.ui.notify('已清除片尾标记', 'info')
  }

  function toggleLoop() {
    loop.value = !loop.value
    options.ui.notify(loop.value ? '已开启循环播放' : '已关闭循环播放', 'info')
  }

  /** 打开新媒体前复位片尾触发标记。 */
  function resetOutro() {
    outroFired.value = false
  }

  return {
    loop,
    introSec,
    outroSec,
    outroFired,
    markerId,
    setIntro,
    clearIntro,
    setOutro,
    clearOutro,
    toggleLoop,
    resetOutro,
  }
}
