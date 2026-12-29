<!-- 应用插件宿主控制条：渲染 VBox 原版 PlayerControls，宿主直接处理原生播放命令，
     插件相关操作通过 emit('action') 交回插件页转发给 SDK。 -->
<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import { ElMessage } from 'element-plus'
import PlayerControls from '@/components/PlayerControls.vue'
import * as api from '@/api'
import { usePlaybackStore } from '@/store/playback'
import type {
  DanmakuFontFamily,
  Episode,
  PluginInfo,
  PluginPlayerControlsAction,
  PluginPlayerControlsConfig,
} from '@/types'

const props = defineProps<{
  controlsId: string
  /** 所属插件标识，用于按插件持久化上次控制栏滤镜选择 */
  pluginId?: string
  config: PluginPlayerControlsConfig
  /** 只有内嵌原生播放处于活动状态时才显示控制条 */
  active: boolean
  fullscreen: boolean
  /** 由插件 iframe 内用户操作触发的活动信号 */
  activityTick?: number
  /** 仅由插件 iframe 内的指针活动递增（用于清除宿主控制条悬停态） */
  pointerTick?: number
}>()

const emit = defineEmits<{
  (e: 'action', action: PluginPlayerControlsAction): void
  (e: 'controls-visible', visible: boolean): void
}>()

const playback = usePlaybackStore()
const state = computed(() => playback.snapshot)
const status = computed(() => state.value.status)

/* ---------------- 显隐：与 VBox PlayerChrome 一致的自动隐藏 ---------------- */

const panelOpen = ref(false)
const show = ref(false)
let hideTimer: number | undefined
let disposed = false

function clearHideTimer(): void {
  if (hideTimer !== undefined) {
    window.clearTimeout(hideTimer)
    hideTimer = undefined
  }
}

const hidden = computed(() => Boolean(props.config.hidden))
const loading = computed(() => Boolean(props.config.loading))
const pluginHovering = computed(() => Boolean(props.config.hovering))
const hostHovering = ref(false)
/** 控制条内弹幕输入框聚焦时保持控制条可见，避免输入到一半自动隐藏 */
const inputFocused = ref(false)
/** 只有真正进入播放（有画面、未暂停、未缓冲）后才允许自动隐藏 */
const isActivelyPlaying = computed(
  () =>
    status.value === 'playing' &&
    !state.value.paused &&
    !state.value.buffering &&
    state.value.videoReady,
)

function scheduleHide(): void {
  clearHideTimer()
  if (disposed || hidden.value || panelOpen.value || loading.value) return
  if (pluginHovering.value || hostHovering.value || inputFocused.value) return
  if (!isActivelyPlaying.value) return
  hideTimer = window.setTimeout(() => {
    hideTimer = undefined
    show.value = false
  }, 2800)
}

function onControlsFocusIn(): void {
  inputFocused.value = true
  clearHideTimer()
}

function onControlsFocusOut(): void {
  inputFocused.value = false
  scheduleHide()
}

function noticeActivity(): void {
  if (disposed || hidden.value || !props.active) return
  show.value = true
  scheduleHide()
}

watch(
  () => props.activityTick,
  () => noticeActivity(),
)

watch(
  () => props.pointerTick,
  () => {
    // WebView2 下指针从宿主控制条移入插件 iframe（跨 OOPIF）时，宿主文档不会收到
    // pointerleave/pointerout，只靠 @pointerleave 会把 hostHovering 永久卡在 true。
    // 插件 iframe 内有指针活动就说明指针已不在宿主控制条上，这里主动清掉悬停态。
    if (hostHovering.value) hostHovering.value = false
  },
)

watch(loading, (value) => {
  if (disposed || !props.active || hidden.value || panelOpen.value) return
  if (value) {
    // 切集/解析/缓冲只保持当前显隐状态，不在隐藏状态下自动弹出控制条
    clearHideTimer()
  } else if (show.value) {
    scheduleHide()
  }
})

watch([pluginHovering, hostHovering, inputFocused], ([plugin, host, input]) => {
  if (disposed || !props.active || hidden.value || panelOpen.value) return
  if (plugin || host || input) {
    clearHideTimer()
    show.value = true
  } else if (show.value) {
    scheduleHide()
  }
})

watch(
  () => [props.config.activeEpisode, props.config.episodes?.length ?? 0] as const,
  ([index, length], [oldIndex, oldLength]) => {
    if (index === oldIndex && length === oldLength) return
    // 自动切集只更新选集数据；隐藏状态保持隐藏，可见时重新计时隐藏
    if (show.value && !panelOpen.value) scheduleHide()
  },
)

watch(
  () => [props.active, hidden.value, panelOpen.value] as const,
  ([active, isHidden, panel]) => {
    clearHideTimer()
    if (disposed) return
    if (!active || isHidden) {
      show.value = false
      return
    }
    if (panel) {
      show.value = true
      return
    }
    show.value = true
    scheduleHide()
  },
  { immediate: true },
)

watch(isActivelyPlaying, (playing) => {
  if (disposed || !props.active || hidden.value || panelOpen.value || loading.value) return
  if (playing) {
    if (show.value) scheduleHide()
  } else {
    // 片尾/切集 opening/缓冲过渡不主动弹出控制条，避免隐藏状态被重置为显示
    clearHideTimer()
  }
})

const visible = computed(() => {
  if (!props.active || hidden.value) return false
  if (panelOpen.value) return true
  return show.value
})

watch(
  visible,
  (value) => emit('controls-visible', value),
  { immediate: true },
)

/* ---------------- 会话滤镜（复用 VBox PlayerControls 原生插件列表） ---------------- */

const rawPlugins = ref<PluginInfo[]>([])
const filterIds = ref<string[]>([])
const sessionPresets = ref<Record<string, string>>({})
let pluginsLoaded = false
let pluginsLoading = false

const FILTER_PREFS_PREFIX = 'vbox.plugin.session-filters.'
const LAST_FILTER_PREFS_PREFIX = 'vbox.plugin.session-filters-last.'

interface SessionFilterPrefs {
  ids: string[]
  presets: Record<string, string>
}

function filterPrefsKey(prefix = FILTER_PREFS_PREFIX): string {
  return `${prefix}${props.pluginId || 'default'}`
}

function parseFilterPrefs(raw: string | null): SessionFilterPrefs | null {
  if (!raw) return null
  const parsed = JSON.parse(raw) as Partial<SessionFilterPrefs> | null
  if (!parsed || !Array.isArray(parsed.ids)) return null
  const presets: Record<string, string> = {}
  if (parsed.presets && typeof parsed.presets === 'object') {
    for (const [key, value] of Object.entries(parsed.presets)) {
      if (typeof value === 'string' && value) presets[key] = value
    }
  }
  return {
    ids: parsed.ids.filter((id): id is string => typeof id === 'string' && id.length > 0),
    presets,
  }
}

function readFilterPrefs(prefix = FILTER_PREFS_PREFIX): SessionFilterPrefs | null {
  try {
    return parseFilterPrefs(localStorage.getItem(filterPrefsKey(prefix)))
  } catch {
    return null
  }
}

function writeFilterPrefs(
  ids: string[],
  presets: Record<string, string>,
  prefix = FILTER_PREFS_PREFIX,
): void {
  try {
    localStorage.setItem(filterPrefsKey(prefix), JSON.stringify({ ids, presets }))
  } catch {
    // localStorage 不可用时仅当前会话生效
  }
}

function readSessionFilterPrefs(): SessionFilterPrefs | null {
  return readFilterPrefs(FILTER_PREFS_PREFIX)
}

function persistSessionFilters(ids: string[], presets: Record<string, string>): void {
  // 当前会话选择（允许为空）；非空时同步记录「上一次开启的内容」，供主按钮一键恢复
  writeFilterPrefs(ids, presets, FILTER_PREFS_PREFIX)
  if (ids.length) writeFilterPrefs(ids, presets, LAST_FILTER_PREFS_PREFIX)
}

const needsFilters = computed(
  () => !props.config.buttons || props.config.buttons.includes('enhance'),
)

async function loadPlugins(): Promise<void> {
  if (pluginsLoaded || pluginsLoading) return
  pluginsLoading = true
  try {
    const overview = await api.pluginOverview()
    if (disposed) return
    pluginsLoaded = true
    rawPlugins.value = overview.disabled
      ? []
      : overview.plugins
          .filter(
            (plugin) =>
              plugin.status !== 'error' &&
              (plugin.shaders.length > 0 ||
                plugin.videoFilters.length > 0 ||
                plugin.audioFilters.length > 0),
          )
          .slice()
          .sort((a, b) => a.order - b.order)
      if (!overview.disabled) {
        const availableIds = new Set(
          rawPlugins.value.filter((plugin) => plugin.enabled).map((plugin) => plugin.id),
        )
        const stored = readSessionFilterPrefs()
        let activeIds: string[]
        const presets: Record<string, string> = {}
        if (stored) {
          activeIds = normalizeSessionFilters(stored.ids.filter((id) => availableIds.has(id)))
          for (const plugin of rawPlugins.value) {
            if (!activeIds.includes(plugin.id)) continue
            const savedPreset = stored.presets[plugin.id]
            const preset =
              savedPreset && plugin.shaders.some((shader) => shader.id === savedPreset)
                ? savedPreset
                : plugin.preset || plugin.shaders[0]?.id || ''
            if (preset) presets[plugin.id] = preset
          }
        } else {
          const enabledIds = rawPlugins.value
            .filter((plugin) => plugin.enabled)
            .map((plugin) => plugin.id)
          activeIds = normalizeSessionFilters(enabledIds)
          for (const plugin of rawPlugins.value) {
            if (!activeIds.includes(plugin.id)) continue
            if (plugin.preset) presets[plugin.id] = plugin.preset
          }
        }
        filterIds.value = activeIds
        sessionPresets.value = presets
        if (activeIds.length) writeFilterPrefs(activeIds, presets, LAST_FILTER_PREFS_PREFIX)
        if (stored) {
          await applySessionFilters(activeIds, presets).catch(() => {})
        }
      }
  } catch {
    // 滤镜列表失败不影响控制条其余功能；下次挂载可重试
  } finally {
    pluginsLoading = false
  }
}

watch(
  needsFilters,
  (needed) => {
    if (needed) void loadPlugins()
  },
  { immediate: true },
)

const pluginItems = computed<PluginInfo[]>(() =>
  rawPlugins.value
    .filter((plugin) => plugin.enabled)
    .map((plugin) => {
      const preset =
        sessionPresets.value[plugin.id] || plugin.preset || plugin.shaders[0]?.id || ''
      return {
        ...plugin,
        available: true,
        enabled: filterIds.value.includes(plugin.id),
        preset,
      }
    }),
)

/** 兼容旧版四档「画质」高亮：仅在会话启用默认超分插件 Anime4K 时反推档位 */
const sessionEnhance = computed(() => {
  const bundledId = 'vbox.anime4k'
  if (!filterIds.value.includes(bundledId)) return 'off'
  const plugin = rawPlugins.value.find((item) => item.id === bundledId)
  const preset = sessionPresets.value[bundledId] || plugin?.preset || 'standard'
  return ['lite', 'standard', 'strong'].includes(preset) ? preset : 'off'
})

function pluginPurposeById(id: string): string {
  const plugin = rawPlugins.value.find((item) => item.id === id)
  if (!plugin) return ''
  const entries = [...plugin.shaders, ...plugin.videoFilters, ...plugin.audioFilters]
  return entries.find((entry) => entry.category)?.category || ''
}

function normalizeSessionFilters(ids: string[]): string[] {
  const out: string[] = []
  for (const id of ids) {
    const category = pluginPurposeById(id)
    const exclusive = category === 'upscale' || category === 'hdr'
    if (exclusive && out.some((item) => pluginPurposeById(item) === category)) continue
    out.push(id)
  }
  return out
}

function mergeExclusive(previous: string[], id: string): string[] {
  const category = pluginPurposeById(id)
  const exclusive = category === 'upscale' || category === 'hdr'
  const kept = previous.filter((item) => {
    if (item === id) return false
    if (!exclusive) return true
    return pluginPurposeById(item) !== category
  })
  return [...kept, id]
}

async function applySessionFilters(next: string[], presets: Record<string, string>): Promise<void> {
  // 空列表也要调用 set（建立空的会话覆盖），避免回落到全局启用滤镜。
  await api.pluginSetSessionFilters(next, presets)
  persistSessionFilters(next, presets)
}

async function onTogglePlugin(id: string, enabled: boolean): Promise<void> {
  const previous = filterIds.value
  const previousPresets = sessionPresets.value
  const next = enabled ? mergeExclusive(previous, id) : previous.filter((item) => item !== id)
  if (next.length === previous.length && next.every((item, index) => item === previous[index])) return
  const nextPresets = { ...previousPresets }
  if (enabled) {
    const plugin = rawPlugins.value.find((item) => item.id === id)
    if (plugin?.shaders.length) {
      nextPresets[id] = nextPresets[id] || plugin.preset || plugin.shaders[0].id
    }
  } else {
    delete nextPresets[id]
  }
  for (const key of Object.keys(nextPresets)) {
    if (!next.includes(key)) delete nextPresets[key]
  }
  filterIds.value = next
  sessionPresets.value = nextPresets
  try {
    await applySessionFilters(next, nextPresets)
  } catch (error) {
    filterIds.value = previous
    sessionPresets.value = previousPresets
    ElMessage.error(api.formatError(error))
  }
}

async function onSelectPluginPreset(id: string, preset: string): Promise<void> {
  const previous = filterIds.value
  const previousPresets = sessionPresets.value
  const nextPresets = { ...previousPresets }
  let next: string[]
  if (!preset) {
    next = previous.filter((item) => item !== id)
    delete nextPresets[id]
  } else {
    next = mergeExclusive(previous, id)
    nextPresets[id] = preset
    for (const key of Object.keys(nextPresets)) {
      if (!next.includes(key)) delete nextPresets[key]
    }
  }
  filterIds.value = next
  sessionPresets.value = nextPresets
  try {
    await applySessionFilters(next, nextPresets)
  } catch (error) {
    filterIds.value = previous
    sessionPresets.value = previousPresets
    ElMessage.error(api.formatError(error))
  }
}

let filtersToggleBusy = false

/** 控制栏「滤镜」按钮点击：有启用的滤镜则全部关闭并记住，否则恢复上次启用的一组（或默认内置插件） */
async function onToggleFilters(): Promise<void> {
  if (filtersToggleBusy) return
  filtersToggleBusy = true
  const previousIds = filterIds.value
  const previousPresets = sessionPresets.value
  try {
    if (previousIds.length > 0) {
      writeFilterPrefs(previousIds, previousPresets, LAST_FILTER_PREFS_PREFIX)
      filterIds.value = []
      sessionPresets.value = {}
      try {
        await applySessionFilters([], {})
      } catch (error) {
        filterIds.value = previousIds
        sessionPresets.value = previousPresets
        ElMessage.error(api.formatError(error))
      }
      return
    }

    const available = rawPlugins.value.filter((plugin) => plugin.status !== 'error')
    const availableById = new Map(available.map((plugin) => [plugin.id, plugin] as const))
    const saved = readFilterPrefs(LAST_FILTER_PREFS_PREFIX)
    let nextIds = normalizeSessionFilters(
      (saved?.ids ?? []).filter((id) => availableById.has(id)),
    )
    const nextPresets: Record<string, string> = {}
    for (const id of nextIds) {
      const plugin = availableById.get(id)
      const savedPreset = saved?.presets[id]
      const preset =
        savedPreset && plugin?.shaders.some((shader) => shader.id === savedPreset)
          ? savedPreset
          : plugin?.preset || plugin?.shaders[0]?.id || ''
      if (preset) nextPresets[id] = preset
    }
    if (!nextIds.length && available.length) {
      const fallback = available.find((plugin) => plugin.id === 'vbox.anime4k') || available[0]
      if (fallback) {
        nextIds = [fallback.id]
        const preset = fallback.preset || fallback.shaders[0]?.id || ''
        if (preset) nextPresets[fallback.id] = preset
      }
    }
    if (!nextIds.length) return

    filterIds.value = nextIds
    sessionPresets.value = nextPresets
    try {
      await applySessionFilters(nextIds, nextPresets)
    } catch (error) {
      filterIds.value = previousIds
      sessionPresets.value = previousPresets
      ElMessage.error(api.formatError(error))
    }
  } finally {
    filtersToggleBusy = false
  }
}

/* ---------------- 适配 PlayerControls 声明式数据 ---------------- */

const episodes = computed<Episode[]>(() =>
  (props.config.episodes ?? []).map((episode) => ({ title: episode.title, url: '' })),
)

function emitAction(
  type: PluginPlayerControlsAction['type'],
  extra: Partial<PluginPlayerControlsAction> = {},
): void {
  emit('action', { controlsId: props.controlsId, type, ...extra })
}

onBeforeUnmount(() => {
  disposed = true
  clearHideTimer()
  if (pluginsLoaded) {
    void api.pluginClearSessionFilters().catch(() => {})
  }
})
</script>

<template>
  <div
    class="plugin-player-controls"
    @pointermove="noticeActivity"
    @pointerdown="noticeActivity"
    @focusin="onControlsFocusIn"
    @focusout="onControlsFocusOut"
  >
    <PlayerControls
      @pointerenter="hostHovering = true"
      @pointerleave="hostHovering = false"
      :state="state"
      :visible="visible"
      :buttons="config.buttons"
      :qualities="config.qualities ?? []"
      :active-quality="config.activeQuality ?? ''"
      :episodes="episodes"
      :active-episode="config.activeEpisode ?? -1"
      :prev-disabled="typeof config.prevDisabled === 'boolean' ? config.prevDisabled : null"
      :next-disabled="typeof config.nextDisabled === 'boolean' ? config.nextDisabled : null"
      :episodes-external="Boolean(config.episodesExternal)"
      :danmaku-input="Boolean(config.danmakuInput)"
      :danmaku-input-placeholder="config.danmakuInputPlaceholder ?? ''"
      :loop="Boolean(config.loop)"
      :danmaku="Boolean(config.danmaku)"
      :danmaku-settings="Boolean(config.danmakuSettings)"
      :danmaku-opacity="config.danmakuOpacity ?? 0.9"
      :danmaku-speed="config.danmakuSpeed ?? 150"
      :danmaku-font-size="config.danmakuFontSize ?? 16"
      :danmaku-area="config.danmakuArea ?? 'quarter'"
      :danmaku-font-family="config.danmakuFontFamily ?? 'default'"
      :danmaku-font-weight="config.danmakuFontWeight ?? 600"
      :danmaku-color="config.danmakuColor ?? '#ffffff'"
      :mini-progress="Boolean(config.miniProgress)"
      :enhance="sessionEnhance"
      :plugin-items="pluginItems"
      :intro-sec="config.introSec ?? null"
      :outro-sec="config.outroSec ?? null"
      :chapters="config.chapters ?? []"
      :highlight-points="config.highlightPoints ?? []"
      :preview="config.preview ?? null"
      :allow-pop-out="false"
      :allow-pop-in="false"
      :allow-pip="false"
      :fullscreen="fullscreen"
      :disabled="status === 'error'"
      :download-state="config.downloadState ?? 'idle'"
      @toggle="emitAction('toggle')"
      @seek="(sec: number) => emitAction('seek', { value: sec })"
      @volume="(value: number) => emitAction('volume', { value })"
      @mute="emitAction('mute')"
      @rate="(value: number) => emitAction('rate', { value })"
      @prev="emitAction('prev')"
      @next="emitAction('next')"
      @replay="emitAction('replay')"
      @select-episode="(index: number) => emitAction('select-episode', { index })"
      @episodes="emitAction('episodes')"
      @download-current="emitAction('download-current')"
      @download-all="emitAction('download-all')"
      @download-pause="emitAction('download-pause')"
      @download-resume="emitAction('download-resume')"
      @toggle-loop="emitAction('toggle-loop')"
      @toggle-danmaku="emitAction('toggle-danmaku')"
      @send-danmaku="(text: string) => emitAction('send-danmaku', { text })"
      @set-danmaku-opacity="(value: number) => emitAction('set-danmaku-opacity', { value })"
      @set-danmaku-speed="(value: number) => emitAction('set-danmaku-speed', { value })"
      @set-danmaku-font-size="(value: number) => emitAction('set-danmaku-font-size', { value })"
      @set-danmaku-area="
        (value: 'quarter' | 'half' | 'threeQuarter' | 'full') =>
          emitAction('set-danmaku-area', { area: value })
      "
      @set-danmaku-font-family="
        (value: DanmakuFontFamily) => emitAction('set-danmaku-font-family', { fontFamily: value })
      "
      @set-danmaku-font-weight="
        (value: number) => emitAction('set-danmaku-font-weight', { fontWeight: value })
      "
      @set-danmaku-color="(value: string) => emitAction('set-danmaku-color', { color: value })"
      @toggle-mini-progress="emitAction('toggle-mini-progress')"
      @select-quality="(qualityId: string) => emitAction('select-quality', { qualityId })"
      @set-intro="emitAction('set-intro')"
      @clear-intro="emitAction('clear-intro')"
      @set-outro="emitAction('set-outro')"
      @clear-outro="emitAction('clear-outro')"
      @fullscreen="emitAction('fullscreen')"
      @toggle-filters="onToggleFilters"
      @toggle-plugin="onTogglePlugin"
      @select-plugin-preset="onSelectPluginPreset"
      @panel-toggle="panelOpen = $event"
    />
  </div>
</template>

<style scoped>
.plugin-player-controls {
  position: absolute;
  inset: 0;
  z-index: 4;
  pointer-events: none;
}
</style>
