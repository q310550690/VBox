<!-- 应用根组件：只做全局初始化（主题 / 订阅配置），具体布局由 layouts/default 提供 -->
<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { ElMessageBox } from 'element-plus'
import DefaultLayout from '@/layouts/default/index.vue'
import { useConfigStore } from '@/store/config'
import { useUiStore } from '@/store/ui'
import { isTauri, jvmPrewarm } from '@/api'
import { useUpdateStore } from '@/store/update'
import { usePluginsStore } from '@/store/plugins'

const route = useRoute()
const router = useRouter()
const ui = useUiStore()
const config = useConfigStore()
const updates = useUpdateStore()
const plugins = usePluginsStore()

/** 独立窗口（日志 / 播放器）：不套主布局（无侧栏 / 标题栏） */
const standalone = computed(
  () =>
    route.name === 'log-window' ||
    route.name === 'plugin-docs-window' ||
    route.name === 'player-window' ||
    route.name === 'plugin-window',
)

const MEDIA_EXT = new Set([
  'mp4', 'm4v', 'mkv', 'webm', 'mov', 'avi', 'flv', 'wmv',
  'ts', 'm2ts', 'mts', 'mpg', 'mpeg',
  'mp3', 'm4a', 'aac', 'flac', 'wav', 'ogg', 'opus',
])

/** 拖入文件 → 直接进本地播放页（走 PlayerPane，与下载页打开本地文件同一条链路） */
function handleDrop(paths: string[]) {
  const file = paths.find((path) => {
    const ext = path.split('.').pop()?.toLowerCase() ?? ''
    return MEDIA_EXT.has(ext)
  })
  if (!file) {
    ui.notify('只支持拖入视频或音频文件', 'info')
    return
  }
  const name = file.split(/[\\/]/).pop() ?? '本地播放'
  const title = name.replace(/\.[^.]+$/, '') || name
  void router.push({
    name: 'local-player',
    params: { id: 'dropped' },
    query: { path: file, title },
  })
}

let unlistenDrop: (() => void) | undefined
let unlistenPluginRetract: (() => void) | undefined
let pluginUpdateTimer: number | undefined
let pluginUpdatePrompted = false

/**
 * 启动后接管更新：先读本地已下载缓存（有就立即提示安装），
 * 5s 后联网检查；发现新版本自动后台下载，下载完成再提示安装。
 * 只在主窗口执行（播放器 / 日志独立窗口不参与）。
 */
function scheduleUpdateCheck() {
  if (!updates.supported || standalone.value) return
  void updates.init()
}

/** 启动后静默检查插件仓库更新；发现已安装插件可更新时提示一次 */
function schedulePluginUpdateCheck() {
  if (standalone.value) return
  pluginUpdateTimer = window.setTimeout(() => {
    pluginUpdateTimer = undefined
    void checkPluginUpdates()
  }, 7000)
}

async function checkPluginUpdates() {
  const available = await plugins.checkPluginUpdates()
  if (!available.length || pluginUpdatePrompted) return
  pluginUpdatePrompted = true
  const names = available
    .slice(0, 4)
    .map((item) => `${item.name} v${item.currentVersion} → v${item.latestVersion}`)
    .join('、')
  const suffix = available.length > 4 ? ` 等 ${available.length} 个插件` : ''
  try {
    await ElMessageBox.confirm(
      `检测到 ${available.length} 个插件有新版本：${names}${suffix}。前往「插件中心」安装更新。`,
      '发现插件更新',
      {
        confirmButtonText: '打开插件中心',
        cancelButtonText: '稍后',
        type: 'info',
        closeOnClickModal: false,
        distinguishCancelAndClose: true,
      },
    )
    await router.push({ name: 'plugin-center', query: { view: 'updates' } })
  } catch {
    // 用户选择「稍后」
  }
}

onMounted(async () => {
  ui.init()
  if (isTauri) {
    void (async () => {
      try {
        const { listen } = await import('@tauri-apps/api/event')
        unlistenPluginRetract = await listen<{ key?: string; page?: string }>(
          'plugin-window-retract',
          (event) => {
            const key = event.payload?.key
            if (!key) return
            void router.push({
              name: 'plugin',
              params: { key, page: event.payload?.page || '' },
            })
          },
        )
      } catch {
        // 事件总线不可用：忽略
      }
    })()
  }
  await config.init()
  // 后台预热 JVM 宿主：把 10–15s 的宿主冷启动藏到导航之前，第一次搜索直接见效（失败静默）
  void jvmPrewarm()
  scheduleUpdateCheck()
  schedulePluginUpdateCheck()

  // Tauri 原生拖放（WebView 默认把文件拖放交给系统处理，浏览器里没有这个事件）
  if (isTauri) {
    try {
      const { getCurrentWebview } = await import('@tauri-apps/api/webview')
      unlistenDrop = await getCurrentWebview().onDragDropEvent((event) => {
        if (event.payload.type !== 'drop') return
        handleDrop(event.payload.paths)
      })
    } catch (e) {
      console.warn('[VBox] 注册文件拖放失败：', e)
    }
  }
})

onBeforeUnmount(() => {
  unlistenDrop?.()
  unlistenPluginRetract?.()
  if (pluginUpdateTimer !== undefined) {
    window.clearTimeout(pluginUpdateTimer)
    pluginUpdateTimer = undefined
  }
})
</script>

<template>
  <RouterView v-if="standalone" />
  <DefaultLayout v-else />
</template>
