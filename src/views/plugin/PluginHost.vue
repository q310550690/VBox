<!-- 常驻插件宿主：主窗口内只保留一份 PluginView/iframe，路由切走时只隐藏，
     返回或浮窗切换都不重新加载插件页面。浮窗是内容区内的可拖动面板，
     与停靠态共用同一个 iframe（不跨 Tauri 窗口搬移 DOM）。 -->
<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, shallowRef, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import * as api from '@/api'
import SolarIcon from '@/components/SolarIcon.vue'
import { solarIcons, type SolarIconName } from '@/icons/solar'
import { usePluginHostStore, type PluginHostEntry } from '@/store/pluginHost'
import { usePluginsStore } from '@/store/plugins'
import { useUiStore } from '@/store/ui'

type PluginViewComponent = (typeof import('./index.vue'))['default']
const PluginView = shallowRef<PluginViewComponent | null>(null)
const viewLoadError = ref('')
const VIEW_LOAD_TIMEOUT_MS = 15000
let viewLoadPromise: Promise<void> | null = null
let viewLoadTimer: number | null = null

function clearViewLoadTimer(): void {
  if (viewLoadTimer !== null) {
    window.clearTimeout(viewLoadTimer)
    viewLoadTimer = null
  }
}

function loadPluginView(): Promise<void> {
  if (PluginView.value) return Promise.resolve()
  if (viewLoadPromise) return viewLoadPromise
  viewLoadError.value = ''
  clearViewLoadTimer()
  viewLoadTimer = window.setTimeout(() => {
    viewLoadTimer = null
    if (!PluginView.value) viewLoadError.value = '插件页面加载超时，请重试'
  }, VIEW_LOAD_TIMEOUT_MS)
  viewLoadPromise = import('./index.vue')
    .then((mod) => {
      clearViewLoadTimer()
      PluginView.value = mod.default
      viewLoadError.value = ''
    })
    .catch((error) => {
      clearViewLoadTimer()
      PluginView.value = null
      viewLoadError.value = error instanceof Error ? error.message : String(error)
    })
    .finally(() => {
      clearViewLoadTimer()
      viewLoadPromise = null
    })
  return viewLoadPromise
}

const route = useRoute()
const router = useRouter()
const host = usePluginHostStore()
const plugins = usePluginsStore()
const ui = useUiStore()

const rect = reactive({ x: 0, y: 0, width: 720, height: 520 })
let rectInitialized = false
let dragCleanup: (() => void) | null = null
const retractingKey = ref('')
let popupUnlisten: Array<() => void> = []

function entryFor(key: string, page: string) {
  return (
    plugins.navItems.find((item) => item.key === key && item.page === page) ||
    plugins.navItems.find((item) => item.key === key) ||
    null
  )
}

function entryTitle(key: string, page: string): string {
  const entry = entryFor(key, page)
  return entry?.pluginName || entry?.title || '插件'
}

function entryIcon(key: string, page: string): SolarIconName {
  const raw = entryFor(key, page)?.icon
  return raw && raw in solarIcons ? (raw as SolarIconName) : 'box'
}

function hostMetrics(): { width: number; height: number } {
  const box = document.querySelector<HTMLElement>('.app-content')?.getBoundingClientRect()
  return {
    width: Math.max(360, box?.width || window.innerWidth - 208),
    height: Math.max(280, box?.height || window.innerHeight - 32),
  }
}

function clampRect(): void {
  const { width: hostWidth, height: hostHeight } = hostMetrics()
  rect.width = Math.max(420, Math.min(rect.width, Math.max(420, hostWidth - 16)))
  rect.height = Math.max(280, Math.min(rect.height, Math.max(280, hostHeight - 16)))
  rect.x = Math.max(8, Math.min(rect.x, Math.max(8, hostWidth - rect.width - 8)))
  rect.y = Math.max(8, Math.min(rect.y, Math.max(8, hostHeight - rect.height - 8)))
}

function initFloatingRect(): void {
  if (!rectInitialized) {
    const { width, height } = hostMetrics()
    rect.width = Math.max(480, Math.min(width - 48, Math.round(width * 0.78)))
    rect.height = Math.max(320, Math.min(height - 40, Math.round(height * 0.8)))
    rect.x = Math.max(8, Math.round((width - rect.width) / 2))
    rect.y = Math.max(8, Math.round((height - rect.height) / 2))
    rectInitialized = true
  }
  clampRect()
}

const panelStyle = computed(() =>
  host.floating
    ? {
        left: `${rect.x}px`,
        top: `${rect.y}px`,
        width: `${rect.width}px`,
        height: `${rect.height}px`,
      }
    : {},
)

const resizeStyle = computed(() => ({
  left: `${rect.x + rect.width - 18}px`,
  top: `${rect.y + rect.height - 18}px`,
}))

function syncRoute(): void {
  const isPlugin = route.name === 'plugin'
  const key = isPlugin ? String(route.params.key ?? '') : ''
  const page = isPlugin ? String(route.params.page ?? '') : ''
  host.syncRoute(route.name, key, page)
  if (isPlugin) void loadPluginView()
}

watch(() => [route.name, route.params.key, route.params.page] as const, syncRoute, {
  immediate: true,
  flush: 'sync',
})

watch(
  () => host.floating,
  async (floating) => {
    if (floating) {
      await nextTick()
      initFloatingRect()
    }
    host.touchLayout()
    window.requestAnimationFrame(() => host.touchLayout())
  },
  { immediate: true },
)

/* ---------------- 浮窗拖动 / 缩放 / 缩回 ---------------- */

function onTitlebarPointerDown(event: PointerEvent): void {
  if (!host.floating || event.button !== 0) return
  const target = event.target as Element | null
  if (target?.closest('button')) return
  event.preventDefault()
  const startX = event.clientX
  const startY = event.clientY
  const originX = rect.x
  const originY = rect.y
  const bar = event.currentTarget as HTMLElement
  try {
    bar.setPointerCapture(event.pointerId)
  } catch {
    // pointer capture 不可用时退回 window 监听
  }
  const move = (ev: PointerEvent) => {
    rect.x = originX + (ev.clientX - startX)
    rect.y = originY + (ev.clientY - startY)
    clampRect()
    host.touchLayout()
  }
  const finish = (ev?: PointerEvent) => {
    window.removeEventListener('pointermove', move)
    window.removeEventListener('pointerup', finish)
    window.removeEventListener('pointercancel', finish)
    if (ev) {
      try {
        bar.releasePointerCapture(ev.pointerId)
      } catch {
        // 已释放
      }
    }
    dragCleanup = null
    host.touchLayout()
  }
  dragCleanup?.()
  dragCleanup = () => finish()
  window.addEventListener('pointermove', move)
  window.addEventListener('pointerup', finish)
  window.addEventListener('pointercancel', finish)
}

function onResizePointerDown(event: PointerEvent): void {
  if (!host.floating || event.button !== 0) return
  event.preventDefault()
  event.stopPropagation()
  const startX = event.clientX
  const startY = event.clientY
  const originWidth = rect.width
  const originHeight = rect.height
  const handle = event.currentTarget as HTMLElement
  try {
    handle.setPointerCapture(event.pointerId)
  } catch {
    // 忽略
  }
  const move = (ev: PointerEvent) => {
    rect.width = originWidth + (ev.clientX - startX)
    rect.height = originHeight + (ev.clientY - startY)
    clampRect()
    host.touchLayout()
  }
  const finish = (ev?: PointerEvent) => {
    window.removeEventListener('pointermove', move)
    window.removeEventListener('pointerup', finish)
    window.removeEventListener('pointercancel', finish)
    if (ev) {
      try {
        handle.releasePointerCapture(ev.pointerId)
      } catch {
        // 已释放
      }
    }
    dragCleanup = null
    host.touchLayout()
  }
  dragCleanup?.()
  dragCleanup = () => finish()
  window.addEventListener('pointermove', move)
  window.addEventListener('pointerup', finish)
  window.addEventListener('pointercancel', finish)
}

function retract(): void {
  const targetKey = host.key
  const targetPage = host.page
  host.setFloating(false)
  const alreadyHere =
    route.name === 'plugin' &&
    String(route.params.key ?? '') === targetKey &&
    String(route.params.page ?? '') === targetPage
  if (!alreadyHere) {
    void router.push({ name: 'plugin', params: { key: targetKey, page: targetPage } })
  }
}

function popupOpen(key: string, page: string): boolean {
  return plugins.isPopupWindowOpen(key, page)
}

async function retractPopup(entry: PluginHostEntry): Promise<void> {
  if (retractingKey.value) return
  retractingKey.value = entry.key
  try {
    await api.pluginWindowClose(entry.key, entry.page)
    // Destroyed 事件也会同步一次；这里先乐观移除，避免窗口未产生事件时卡在占位态。
    plugins.markPopupWindowClosed(entry.key, entry.page)
  } catch (error) {
    ui.notify(`缩回弹窗失败：${api.formatError(error)}`, 'error')
  } finally {
    retractingKey.value = ''
  }
}

function onWindowResize(): void {
  if (host.floating) {
    clampRect()
    host.touchLayout()
  }
}

onMounted(() => {
  window.addEventListener('resize', onWindowResize)
  void api
    .pluginWindowList()
    .then((list) => plugins.setPopupWindows(list))
    .catch(() => {})
  if (api.isTauri) {
    void (async () => {
      try {
        const { listen } = await import('@tauri-apps/api/event')
        popupUnlisten = await Promise.all([
          listen<{ key?: string; page?: string }>('plugin-window-opened', (event) => {
            const key = event.payload?.key
            if (!key) return
            plugins.markPopupWindowOpen(key, event.payload?.page ?? '')
          }),
          listen<{ key?: string; page?: string }>('plugin-window-closed', (event) => {
            const key = event.payload?.key
            if (!key) return
            plugins.markPopupWindowClosed(key, event.payload?.page ?? '')
          }),
        ])
      } catch {
        // 浏览器预览 / 事件总线不可用：忽略
      }
    })()
  }
})

onBeforeUnmount(() => {
  clearViewLoadTimer()
  dragCleanup?.()
  dragCleanup = null
  window.removeEventListener('resize', onWindowResize)
  for (const unlisten of popupUnlisten) unlisten()
  popupUnlisten = []
})
</script>

<template>
  <div
    v-for="entry in host.entries"
    :key="entry.key"
    v-show="host.isEntryVisible(entry.key)"
    class="plugin-host"
    :class="{ 'is-floating': host.floating && entry.key === host.activeKey }"
  >
    <div
      class="plugin-host-panel"
      :class="{ 'is-floating': host.floating && entry.key === host.activeKey }"
      :style="host.floating && entry.key === host.activeKey ? panelStyle : {}"
    >
      <header
        v-if="host.floating && entry.key === host.activeKey"
        class="plugin-float-bar"
        @pointerdown="onTitlebarPointerDown"
      >
        <button
          type="button"
          class="plugin-float-retract"
          title="缩回主界面"
          aria-label="缩回主界面"
          @pointerdown.stop
          @click.stop="retract"
        >
          <SolarIcon name="quit-pip" :size="14" />
          <span>缩回</span>
        </button>
        <div class="plugin-float-title">
          <SolarIcon :name="entryIcon(entry.key, entry.page)" :size="14" />
          <span>{{ entryTitle(entry.key, entry.page) }}</span>
        </div>
      </header>

      <div class="plugin-host-body">
        <div
          v-if="popupOpen(entry.key, entry.page)"
          class="plugin-popout-state"
          role="status"
        >
          <div class="plugin-popout-icon" aria-hidden="true">
            <SolarIcon name="pip" :size="26" />
          </div>
          <p class="plugin-popout-title">已在独立窗口显示</p>
          <p class="plugin-popout-desc">
            {{ entryTitle(entry.key, entry.page) }} 正在独立窗口中运行
          </p>
          <el-button
            type="primary"
            size="small"
            :loading="retractingKey === entry.key"
            @click="retractPopup(entry)"
          >
            <template #icon><SolarIcon name="quit-pip" :size="14" /></template>
            缩回弹窗
          </el-button>
        </div>
        <div
          v-else-if="!PluginView && viewLoadError"
          class="plugin-popout-state is-error"
          role="alert"
        >
          <div class="plugin-popout-icon is-error" aria-hidden="true">
            <SolarIcon name="danger-triangle" :size="26" />
          </div>
          <p class="plugin-popout-title">插件加载失败</p>
          <p class="plugin-popout-desc">{{ viewLoadError }}</p>
          <el-button type="primary" size="small" @click="loadPluginView">重试</el-button>
        </div>
        <div
          v-else-if="!PluginView"
          class="plugin-popout-state is-loading"
          role="status"
        >
          <span class="plugin-host-spinner" aria-hidden="true" />
          <p class="plugin-popout-title">插件加载中…</p>
          <p class="plugin-popout-desc">{{ entryTitle(entry.key, entry.page) }}</p>
        </div>
        <component
          v-else
          :is="PluginView"
          :plugin-key="entry.key"
          :plugin-page="entry.page"
          :active="host.isEntryVisible(entry.key)"
          :floating="host.floating && entry.key === host.activeKey"
          :layout-tick="host.layoutTick"
        />
      </div>
    </div>

    <div
      v-if="host.floating && entry.key === host.activeKey"
      class="plugin-float-resize"
      :style="resizeStyle"
      role="presentation"
      title="拖动调整大小"
      @pointerdown="onResizePointerDown"
    />
  </div>
</template>

<style scoped>
.plugin-host {
  position: absolute;
  inset: 0;
  z-index: 12;
  pointer-events: none;
}

.plugin-host-panel {
  position: absolute;
  inset: 0;
  display: flex;
  flex-direction: column;
  overflow: hidden;
  pointer-events: auto;
  background: transparent;
}

.plugin-host-panel.is-floating {
  inset: auto;
  border: 1px solid var(--border);
  border-radius: var(--radius-lg);
  background: var(--content-bg, var(--shell-bg));
  box-shadow: 0 18px 48px rgba(0, 0, 0, 0.45);
}

.plugin-host-body {
  position: relative;
  flex: 1;
  min-height: 0;
  overflow: hidden;
  background: transparent;
}

.plugin-popout-state {
  position: absolute;
  inset: 0;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 10px;
  padding: 24px;
  text-align: center;
  user-select: none;
}

.plugin-popout-icon {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 54px;
  height: 54px;
  border-radius: 50%;
  background: var(--surface-2);
  color: var(--accent);
}

.plugin-popout-icon.is-error {
  background: var(--danger-weak, color-mix(in srgb, var(--danger) 14%, transparent));
  color: var(--danger);
}

.plugin-host-spinner {
  width: 26px;
  height: 26px;
  border: 2px solid var(--border, rgba(127, 127, 127, 0.25));
  border-top-color: var(--accent, #5b8cff);
  border-radius: 50%;
  animation: plugin-host-spin 0.9s linear infinite;
}

@keyframes plugin-host-spin {
  to {
    transform: rotate(360deg);
  }
}

.plugin-popout-title {
  margin: 0;
  font-size: 15px;
  font-weight: 600;
  color: var(--text-strong);
}

.plugin-popout-desc {
  margin: 0 0 4px;
  font-size: 12px;
  line-height: 1.6;
  color: var(--text-muted);
}

.plugin-float-bar {
  display: flex;
  align-items: center;
  flex: none;
  gap: 8px;
  height: 36px;
  padding: 0 10px 0 8px;
  border-bottom: 1px solid var(--border-light);
  background: var(--shell-bg);
  color: var(--text-regular);
  user-select: none;
  cursor: move;
  touch-action: none;
}

.plugin-float-retract {
  display: inline-flex;
  align-items: center;
  flex-shrink: 0;
  gap: 5px;
  height: 26px;
  padding: 0 10px 0 8px;
  border: 1px solid var(--border-light);
  border-radius: 8px;
  background: var(--surface-2);
  color: var(--text-regular);
  font-size: 12px;
  font-weight: 550;
  cursor: pointer;
  transition:
    background-color 0.15s var(--ease),
    border-color 0.15s var(--ease),
    color 0.15s var(--ease);
}

.plugin-float-retract:hover {
  border-color: color-mix(in srgb, var(--accent) 45%, transparent);
  background: color-mix(in srgb, var(--accent) 14%, var(--surface-2));
  color: var(--text-strong);
}

.plugin-float-title {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
  color: var(--text-strong);
  font-size: 12.5px;
  font-weight: 600;
}

.plugin-float-title :deep(svg) {
  flex-shrink: 0;
  color: var(--accent);
}

.plugin-float-title span {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.plugin-float-resize {
  position: absolute;
  z-index: 2;
  width: 18px;
  height: 18px;
  pointer-events: auto;
  cursor: nwse-resize;
  touch-action: none;
}

.plugin-float-resize::after {
  content: '';
  position: absolute;
  right: 5px;
  bottom: 5px;
  width: 9px;
  height: 9px;
  border-right: 2px solid var(--text-muted);
  border-bottom: 2px solid var(--text-muted);
  border-radius: 0 0 2px 0;
  opacity: 0.7;
}
</style>
