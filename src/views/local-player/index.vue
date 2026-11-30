<!-- 本地文件播放页：只用于播放已下载到本地/下载目录里的文件（复用 PlayerPane） -->
<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import SolarIcon from '@/components/SolarIcon.vue'
import PlayerPane from '@/components/PlayerPane.vue'
import * as api from '@/api'
import { useUiStore } from '@/store/ui'
import type { DownloadFileInfo } from '@/types'

const route = useRoute()
const router = useRouter()
const ui = useUiStore()

/** 本地文件绝对路径（query 已由 router 解码；Windows 反斜杠原样保留） */
const filePath = computed(() => String(route.query.path ?? ''))
/** 播放缓存 id（下载页「缓存」→ 播放）：优先于本地文件路径 */
const cacheId = computed(() => String(route.query.cache ?? ''))

/** 展示名（下载记录里的「剧名 · 集名」） */
const title = computed(() => {
  const value = route.query.title
  if (typeof value === 'string' && value.trim()) return value
  return cacheId.value ? '缓存播放' : '本地播放'
})

const playerPane = ref<InstanceType<typeof PlayerPane> | null>(null)
/** 缓存条目携带的剧集信息：播放器「保存本集」/自动保存需要 */
const saveInfo = ref<DownloadFileInfo | null>(null)

interface MediaSource {
  url: string
  headers: Record<string, string>
  forceDirect: boolean
  info?: DownloadFileInfo
}

async function mediaSource(): Promise<MediaSource | null> {
  if (cacheId.value) {
    const cached = await api.playbackCachePlay(cacheId.value)
    saveInfo.value = cached.info ?? null
    return {
      url: cached.url,
      headers: cached.headers,
      // 完整缓存是本地 m3u8，绝不能再次交给 HLS 代理
      forceDirect: cached.forceDirect,
      info: cached.info,
    }
  }
  const raw = filePath.value
  if (!raw) return null
  saveInfo.value = null
  try {
    // 走本地 HTTP（Range 按需读取）：moov 在尾部的 MP4 也能快速起播/拖动。
    // 本地 m3u8 也直接播放，不再包一层 HLS 代理。
    return { url: await api.localMediaUrl(raw), headers: {}, forceDirect: true }
  } catch {
    // 本地服务未就绪时退回绝对路径，保证仍能播放。
    return { url: raw, headers: {}, forceDirect: true }
  }
}

async function openLocal() {
  if (!filePath.value && !cacheId.value) return
  try {
    const source = await mediaSource()
    if (!source) return
    await playerPane.value?.open(source.url, source.headers, 0, {
      info: source.info,
      forceDirect: source.forceDirect,
    })
  } catch (e) {
    ui.notify('打开失败：' + api.formatError(e), 'error')
  }
}

function goBack() {
  void router.push('/downloads')
}

onMounted(() => {
  void openLocal()
})

watch([filePath, cacheId], () => {
  void openLocal()
})

onBeforeUnmount(() => {
  void playerPane.value?.close()
})
</script>

<template>
  <div class="page local-player-page">
    <header class="page-header">
      <div class="heading">
        <el-button circle aria-label="返回" @click="goBack">
          <template #icon><SolarIcon name="arrow-left" /></template>
        </el-button>
        <h1 class="page-title ellipsis-1" :title="title">{{ title }}</h1>
      </div>
      <span class="muted path" :title="filePath || cacheId">
        {{ filePath || (cacheId ? `缓存 ${cacheId.slice(0, 8)}…` : '') }}
      </span>
    </header>

    <div class="pane-wrap">
      <PlayerPane
        ref="playerPane"
        :title="title"
        :series-name="title"
        :has-media="Boolean(filePath || cacheId)"
        :loading="false"
        :save-info="saveInfo"
      />
    </div>
  </div>
</template>

<style scoped>
.local-player-page {
  display: flex;
  flex-direction: column;
  gap: var(--space-3);
  min-height: 0;
}

.heading {
  display: flex;
  align-items: center;
  gap: var(--space-2);
  min-width: 0;
}

.page-title {
  min-width: 0;
}

.path {
  max-width: 46%;
  overflow: hidden;
  font-size: 12px;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.pane-wrap {
  position: relative;
  width: 100%;
  aspect-ratio: 16 / 9;
  max-height: calc(100vh - 180px);
  border-radius: var(--radius-lg);
  overflow: hidden;
  background: #000;
}
</style>
