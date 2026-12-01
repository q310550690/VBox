<!-- 应用根组件：只做全局初始化（主题 / 订阅配置），具体布局由 layouts/default 提供 -->
<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import DefaultLayout from '@/layouts/default/index.vue'
import { useConfigStore } from '@/store/config'
import { useUiStore } from '@/store/ui'
import { isTauri, jvmPrewarm } from '@/api'
import { useUpdateStore } from '@/store/update'

const route = useRoute()
const router = useRouter()
const ui = useUiStore()
const config = useConfigStore()
const updates = useUpdateStore()

/** 独立窗口（日志 / 播放器）：不套主布局（无侧栏 / 标题栏） */
const standalone = computed(
  () => route.name === 'log-window' || route.name === 'player-window',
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

/**
 * 启动后接管更新：先读本地已下载缓存（有就立即提示安装），
 * 5s 后联网检查；发现新版本自动后台下载，下载完成再提示安装。
 * 只在主窗口执行（播放器 / 日志独立窗口不参与）。
 */
function scheduleUpdateCheck() {
  if (!updates.supported || standalone.value) return
  void updates.init()
}

onMounted(async () => {
  ui.init()
  await config.init()
  // 后台预热 JVM 宿主：把 10–15s 的宿主冷启动藏到导航之前，第一次搜索直接见效（失败静默）
  void jvmPrewarm()
  scheduleUpdateCheck()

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
})
</script>

<template>
  <RouterView v-if="standalone" />
  <DefaultLayout v-else />
</template>
