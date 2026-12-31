<!-- 本地文件播放页：只用于播放已下载到本地/下载目录里的文件（复用 PlayerPane） -->
<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import SolarIcon from '@/components/SolarIcon.vue'
import PageHead from '@/components/PageHead.vue'
import ConfirmDialog from '@/components/ConfirmDialog.vue'
import PlayerPane from '@/components/PlayerPane.vue'
import * as api from '@/api'
import { useUiStore } from '@/store/ui'
import { formatRelativeTime } from '@/utils/format'
import type { CachedEpisode, DownloadFileInfo, DownloadTask } from '@/types'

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
/** 缓存条目携带的剧集信息：导出与播放缓存 manifest 需要 */
const saveInfo = ref<DownloadFileInfo | null>(null)
/** 当前播放对应的下载任务 / 播放缓存记录（用于完成时间与删除） */
const downloadTask = ref<DownloadTask | null>(null)
const cachedEntry = ref<CachedEpisode | null>(null)
const confirmOpen = ref(false)
const removeFile = ref(false)

const completedAt = computed(() => {
  if (downloadTask.value) {
    return downloadTask.value.updatedAt || downloadTask.value.createdAt || 0
  }
  if (cachedEntry.value) {
    return cachedEntry.value.updatedAt || cachedEntry.value.lastUsedAt || 0
  }
  return 0
})

const completionText = computed(() => {
  if (!completedAt.value) return ''
  const when = formatRelativeTime(completedAt.value)
  return downloadTask.value ? `下载完成 ${when}` : `缓存时间 ${when}`
})

const canDeleteLocal = computed(() => Boolean(downloadTask.value || cachedEntry.value))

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

async function loadLocalMeta(): Promise<void> {
  downloadTask.value = null
  cachedEntry.value = null
  const id = String(route.params.id ?? '').trim()
  try {
    const tasks = await api.downloadList()
    downloadTask.value =
      tasks.find(
        (task) =>
          (id && task.id === id) ||
          (filePath.value && task.filePath === filePath.value),
      ) || null
  } catch {
    // 下载记录读取失败不影响本地播放
  }
  if (!downloadTask.value && cacheId.value) {
    try {
      const entries = await api.playbackCacheList()
      cachedEntry.value = entries.find((entry) => entry.id === cacheId.value) || null
    } catch {
      // 缓存记录读取失败不影响播放
    }
  }
}

function onOpenDeleteConfirm(): void {
  if (!canDeleteLocal.value) return
  removeFile.value = false
  confirmOpen.value = true
}

async function onConfirmDelete(): Promise<void> {
  const task = downloadTask.value
  const cache = cachedEntry.value
  if (!task && !cache) return
  try {
    await playerPane.value?.close()
    if (task) {
      const withFile = removeFile.value
      await api.downloadRemove(task.id, withFile)
      ui.notify(
        withFile ? '已删除下载记录和本地文件' : '已删除下载记录（本地文件保留）',
        'success',
      )
    } else if (cache) {
      await api.playbackCacheRemove(cache.id)
      ui.notify('已删除播放缓存', 'success')
    }
    confirmOpen.value = false
    removeFile.value = false
    void router.replace('/downloads')
  } catch (e) {
    ui.notify('删除失败：' + api.formatError(e), 'error')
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
  void loadLocalMeta()
  void openLocal()
})

watch([filePath, cacheId], () => {
  void loadLocalMeta()
  void openLocal()
})

onBeforeUnmount(() => {
  void playerPane.value?.close()
})
</script>

<template>
  <div class="vbox-page-fixed local-player-page">
    <PageHead class="local-player-head" :sticky="false">
      <div class="page-toolbar local-player-title-capsule">
        <el-button circle aria-label="返回" title="返回" @click="goBack">
          <template #icon><SolarIcon name="arrow-left" :size="16" /></template>
        </el-button>
        <span class="page-toolbar__sep" aria-hidden="true" />
        <h1 class="local-player-title ellipsis-1" :title="title">{{ title }}</h1>
      </div>
      <template #tools>
        <div
          v-if="canDeleteLocal"
          class="page-toolbar page-toolbar--meta local-player-tools"
        >
          <span v-if="completionText" class="completed-at" :title="completionText">
            {{ completionText }}
          </span>
          <span v-if="completionText" class="page-toolbar__sep" aria-hidden="true" />
          <el-button
            circle
            type="danger"
            aria-label="删除下载"
            title="删除下载"
            @click="onOpenDeleteConfirm"
          >
            <template #icon><SolarIcon name="trash-bin-minimalistic" :size="16" /></template>
          </el-button>
        </div>
      </template>
    </PageHead>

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

    <ConfirmDialog
      :open="confirmOpen"
      title="删除下载记录"
      :message="`确认删除「${title}」的下载记录？`"
      confirm-text="删除"
      cancel-text="取消"
      danger
      :checkbox-label="downloadTask ? '同时删除本地文件（不可恢复）' : undefined"
      :checkbox="removeFile"
      @update:checkbox="removeFile = $event"
      @confirm="onConfirmDelete"
      @cancel="confirmOpen = false"
      @update:open="confirmOpen = $event"
    />
  </div>
</template>

<style scoped>
.local-player-page {
  box-sizing: border-box;
  display: flex;
  flex-direction: column;
  gap: var(--space-4);
  height: 100%;
  min-height: 0;
  overflow: hidden;
}

.local-player-head {
  flex: none;
  min-width: 0;
}

.local-player-title-capsule {
  flex: 0 1 auto;
  min-width: 0;
  max-width: 100%;
}

.local-player-title-capsule .el-button {
  margin: 0;
}

.local-player-title {
  flex: 0 1 auto;
  min-width: 0;
  margin: 0;
  padding: 0 var(--space-2) 0 2px;
  color: var(--text);
  font-size: var(--fs-body);
  font-weight: 600;
  line-height: 1.2;
  letter-spacing: 0.2px;
}

.local-player-tools {
  flex: 0 1 auto;
  min-width: 0;
  height: 40px;
  padding: 4px 4px 4px var(--space-3);
}

.local-player-tools .el-button {
  margin: 0;
}

.completed-at {
  min-width: 0;
  overflow: hidden;
  color: var(--text-muted);
  font-size: 12px;
  text-overflow: ellipsis;
  white-space: nowrap;
}

/* 让 PlayerPane 自带的 16:9 舞台铺满内容区宽度；不要在这里铺不透明底色或裁切，
   否则会盖住宿主挖出的原生视频洞（只剩边缘露出画面）。 */
.pane-wrap {
  position: relative;
  width: 100%;
  min-width: 0;
  min-height: 0;
  margin: 0 auto;
}
</style>
