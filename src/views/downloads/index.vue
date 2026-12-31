<!-- 下载页（frontend-design.md §6.7）：一部剧一张卡片，头部显示整组总进度/状态，可折叠展开每集进度
     数据来自 Rust 下载引擎（浏览器预览走 mock + localStorage，1s ticker 推进演示状态）。 -->
<script setup lang="ts">
import { computed, onActivated, onMounted, ref, watch } from 'vue'
import { useRouter } from 'vue-router'
import { ElMessageBox } from 'element-plus'
import SolarIcon from '@/components/SolarIcon.vue'
import * as api from '@/api'
import ConfirmDialog from '@/components/ConfirmDialog.vue'
import HintBar from '@/components/HintBar.vue'
import StatusTabs from '@/components/StatusTabs.vue'
import PageHead from '@/components/PageHead.vue'
import LibrarySourceSelect from '@/components/LibrarySourceSelect.vue'
import DownloadGroup from './components/DownloadGroup.vue'
import CacheList from './components/CacheList.vue'
import { buildDownloadGroups } from './components/downloadGroups'
import EmptyState from '@/components/EmptyState.vue'
import ErrorState from '@/components/ErrorState.vue'
import PageScroll from '@/components/PageScroll.vue'
import SkeletonGrid from '@/components/SkeletonGrid.vue'
import { useDownloadsStore } from '@/store/downloads'
import { useUiStore } from '@/store/ui'
import { formatSpeed } from '@/utils/format'
import { matchesLibrarySource } from '@/utils/librarySource'
import type { SolarIconName } from '@/icons/solar'
import type { CachedEpisode, DownloadAction, DownloadTask } from '@/types'

defineOptions({ name: 'DownloadsView' })

const router = useRouter()
const ui = useUiStore()
const store = useDownloadsStore()

/** 浏览器预览模式：下载任务为本地演示数据 */
const isDemo = api.demoMode

/** 删除已结束任务（completed / failed）前的二次确认 */
const confirmOpen = ref(false)
const pendingDelete = ref<DownloadTask | null>(null)

/** 状态筛选：全部 / 已完成 / 下载中 / 暂停中 */
type StatusTab = 'all' | 'completed' | 'downloading' | 'paused'

const TABS: { value: StatusTab; label: string }[] = [
  { value: 'all', label: '全部' },
  { value: 'completed', label: '已完成' },
  { value: 'downloading', label: '下载中' },
  { value: 'paused', label: '暂停中' },
]

const activeTab = ref<StatusTab>('all')
/** 下载来源：全部 / 点播 / 直播 / 云盘 / 插件 */
const sourceKey = ref('all')

const sourceTasks = computed(() =>
  store.tasks.filter((task) => matchesLibrarySource(task.siteKey, sourceKey.value)),
)

const sourceCounts = computed(() => ({
  downloading: sourceTasks.value.filter((task) => task.status === 'downloading').length,
  completed: sourceTasks.value.filter((task) => task.status === 'completed').length,
  failed: sourceTasks.value.filter((task) => task.status === 'failed').length,
}))

/** 播放缓存筛选：全部 / 完整 / 部分（与下载页共用 StatusTabs 样式） */
type CacheTab = 'all' | 'complete' | 'partial'

const CACHE_TABS: { value: CacheTab; label: string }[] = [
  { value: 'all', label: '全部' },
  { value: 'complete', label: '完整' },
  { value: 'partial', label: '部分' },
]

const cacheTab = ref<CacheTab>('all')

/** 下载 / 缓存 视图切换（圆形按钮，放在工具栏最左侧） */
type ViewMode = 'downloads' | 'cache'
const viewMode = ref<ViewMode>('downloads')
const VIEW_OPTIONS: { tip: string; value: ViewMode; icon: SolarIconName }[] = [
  { tip: '下载任务', value: 'downloads', icon: 'list-arrow-down' },
  { tip: '播放缓存', value: 'cache', icon: 'box' },
]

/** 缓存播放列表 */
const cacheEntries = ref<CachedEpisode[]>([])
const cacheLoading = ref(false)
const cacheError = ref('')

/** 按「完整 / 部分」筛选后的缓存列表（统计仍用全量 cacheEntries） */
const filteredCacheEntries = computed<CachedEpisode[]>(() => {
  if (cacheTab.value === 'complete') return cacheEntries.value.filter((entry) => entry.complete)
  if (cacheTab.value === 'partial') return cacheEntries.value.filter((entry) => !entry.complete)
  return cacheEntries.value
})

async function loadCache() {
  cacheLoading.value = true
  cacheError.value = ''
  try {
    cacheEntries.value = await api.playbackCacheList()
  } catch (e) {
    cacheError.value = api.formatError(e)
  } finally {
    cacheLoading.value = false
  }
}

function cacheTitle(entry: CachedEpisode): string {
  if (!entry.name) return '未知缓存'
  return entry.epTitle ? `${entry.name} · ${entry.epTitle}` : entry.name
}

/** 缓存播放：进入本地播放页，由该页调用后端生成/打开离线 m3u8 */
function onCachePlay(entry: CachedEpisode) {
  void router.push({
    path: `/local/${encodeURIComponent(entry.id)}`,
    query: { cache: entry.id, title: cacheTitle(entry) },
  })
}

/** 从缓存导出为文件：完整缓存走离线导出，不完整则复用缓存补流后导出 */
async function onCacheExport(entry: CachedEpisode) {
  try {
    const task = await api.playbackCacheDownload(entry.id)
    ui.notify(
      task.status === 'completed' ? '已有导出文件' : '已开始导出，可在下载页查看进度',
      'success',
    )
    viewMode.value = 'downloads'
    activeTab.value =
      task.status === 'completed'
        ? 'completed'
        : task.status === 'paused'
          ? 'paused'
          : 'downloading'
    await store.refresh()
  } catch (e) {
    ui.notify('导出失败：' + api.formatError(e), 'error')
  }
}

/** 批量导出全部完整缓存（一次启动多条后台导出任务，由后端串行落盘） */
const exportingAllCache = ref(false)
async function onCacheExportAll() {
  if (exportingAllCache.value) return
  const targets = cacheEntries.value.filter((entry) => entry.complete)
  if (!targets.length) {
    ui.notify('暂无可导出的完整缓存', 'info')
    return
  }
  exportingAllCache.value = true
  let started = 0
  let existing = 0
  let failed = 0
  try {
    for (const entry of targets) {
      try {
        const task = await api.playbackCacheDownload(entry.id)
        if (task.status === 'completed') existing += 1
        else started += 1
      } catch {
        failed += 1
      }
    }
    const parts = [
      started ? `已开始导出 ${started} 集` : '',
      existing ? `${existing} 集已有导出文件` : '',
      failed ? `${failed} 集失败` : '',
    ].filter(Boolean)
    ui.notify(parts.join('，'), failed ? 'warning' : 'success')
    if (started > 0 || existing > 0) {
      viewMode.value = 'downloads'
      activeTab.value = started > 0 ? 'downloading' : 'completed'
      await store.refresh()
    }
  } finally {
    exportingAllCache.value = false
  }
}

async function onCacheRemove(entry: CachedEpisode) {
  try {
    await ElMessageBox.confirm(
      `确认删除「${cacheTitle(entry)}」的播放缓存？删除后需要重新在线拉流才能观看。`,
      '删除播放缓存',
      { type: 'warning', confirmButtonText: '删除', cancelButtonText: '取消' },
    )
  } catch {
    return
  }
  try {
    await api.playbackCacheRemove(entry.id)
    ui.notify('已删除播放缓存', 'success')
    await loadCache()
  } catch (e) {
    ui.notify('删除缓存失败：' + api.formatError(e), 'error')
  }
}

/** 先按来源与状态过滤任务，再聚合成剧集卡片（卡片统计随筛选变化） */
const filteredTasks = computed<DownloadTask[]>(() => {
  switch (activeTab.value) {
    case 'completed':
      return sourceTasks.value.filter((task) => task.status === 'completed')
    case 'downloading':
      return sourceTasks.value.filter(
        (task) => task.status === 'downloading' || task.status === 'queued',
      )
    case 'paused':
      return sourceTasks.value.filter((task) => task.status === 'paused')
    default:
      return sourceTasks.value
  }
})

const groups = computed(() => buildDownloadGroups(filteredTasks.value))

/** 当前来源下载任务的实时总速度（页头展示；暂停任务不贡献速度） */
const totalSpeedText = computed(() => {
  const speed = sourceTasks.value.reduce(
    (sum, task) => sum + (task.status === 'downloading' ? (task.speedBps ?? 0) : 0),
    0,
  )
  return speed > 0 ? `↓ ${formatSpeed(speed)}` : ''
})

/** 卡片展开状态：首次出现的组有进行中任务时默认展开，其余默认收起；用户点过后保留选择 */
const expanded = ref<Record<string, boolean>>({})

watch(
  groups,
  (list) => {
    for (const group of list) {
      if (expanded.value[group.key] === undefined) expanded.value[group.key] = group.active > 0
    }
  },
  { immediate: true },
)

function onToggleGroup(key: string) {
  expanded.value = { ...expanded.value, [key]: !expanded.value[key] }
}

watch(viewMode, (mode) => {
  if (mode === 'cache') void loadCache()
})

/** 删除时是否同时删除本地文件（默认关闭，防止误删） */
const removeFile = ref(false)

const confirmMessage = computed(() => {
  const task = pendingDelete.value
  if (!task) return ''
  return `确认删除「${task.name} · ${task.epTitle}」的下载记录？勾选下方选项可一起删除本地文件。`
})

/** 「全部暂停」仅在当前来源存在可暂停任务时可用 */
const canPauseAll = computed(() =>
  sourceTasks.value.some((task) => task.status === 'downloading' || task.status === 'queued'),
)

/** 「全部下载」：当前来源有暂停或失败任务时可用（继续/重试） */
const canDownloadAll = computed(() =>
  sourceTasks.value.some((task) => task.status === 'paused' || task.status === 'failed'),
)

/** 当前来源下是否一个任务都没有 */
const sourceEmpty = computed(() => sourceTasks.value.length === 0)

/** 当前来源 + 状态筛选下是否没有任务 */
const filterEmpty = computed(() => !sourceEmpty.value && groups.value.length === 0)

async function onOpenDir() {
  if (isDemo) {
    ui.notify('浏览器预览模式不支持打开本地目录', 'info')
    return
  }
  try {
    await api.downloadOpenDir()
    ui.notify('已打开下载目录', 'info')
  } catch (e) {
    ui.notify('打开目录失败：' + api.formatError(e), 'error')
  }
}

/** 打开所在位置：定位到具体文件（资源管理器/Finder 选中）；无本地文件时提示 */
async function onOpenLocation(task: DownloadTask) {
  if (isDemo) {
    ui.notify('浏览器预览模式不支持打开本地文件', 'info')
    return
  }
  if (!task.filePath) {
    ui.notify('该任务还没有本地文件', 'warning')
    return
  }
  try {
    await api.downloadOpenFileLocation(task.id)
  } catch (e) {
    ui.notify('打开所在位置失败：' + api.formatError(e), 'error')
  }
}

/** 进行中任务的操作：暂停 / 继续 / 重试 / 取消（取消直接移除，无需确认） */
async function onControl(id: string, action: DownloadAction) {
  const ok = await store.control(id, action)
  if (!ok) {
    ui.notify('操作失败：' + (store.error || '未知错误'), 'error')
    return
  }
  // 暂停/继续后状态会切到另一个 tab：跟着切一下，否则卡片会「凭空消失」，
  // 看起来像「点了继续但下载页没反应」。
  if (action === 'pause' && activeTab.value === 'downloading') activeTab.value = 'paused'
  if (action === 'resume' && activeTab.value === 'paused') activeTab.value = 'downloading'
  switch (action) {
    case 'pause':
      ui.notify('已暂停该下载任务', 'info')
      break
    case 'resume':
      ui.notify('已继续该下载任务', 'info')
      break
    case 'retry':
      ui.notify('已重新加入下载队列', 'info')
      break
    case 'cancel':
      ui.notify('已取消该下载任务', 'info')
      break
    default:
      break
  }
}

/** 删除：已结束任务走二次确认（可选同时删除本地文件） */
function onRemove(task: DownloadTask) {
  pendingDelete.value = task
  removeFile.value = false
  confirmOpen.value = true
}

async function onConfirmRemove() {
  const task = pendingDelete.value
  const withFile = removeFile.value
  if (task) {
    const ok = await store.remove(task.id, withFile)
    if (ok) {
      ui.notify(
        withFile ? '已删除下载记录和本地文件' : '已删除下载记录（本地文件保留）',
        'success',
      )
    } else {
      ui.notify('删除失败：' + (store.error || '未知错误'), 'error')
    }
  }
  pendingDelete.value = null
  removeFile.value = false
  confirmOpen.value = false
}

/** 播放已完成任务：有本地文件路径才跳转本地播放页 */
function onPlay(task: DownloadTask) {
  if (!task.filePath) {
    ui.notify('文件路径未知或文件不存在，无法播放', 'warning')
    return
  }
  void router.push({
    path: `/local/${encodeURIComponent(task.id)}`,
    query: { path: task.filePath, title: `${task.name} · ${task.epTitle}` },
  })
}

async function onPauseAll() {
  const ids = sourceTasks.value
    .filter((task) => task.status === 'downloading' || task.status === 'queued')
    .map((task) => task.id)
  if (!ids.length) return
  const ok = await store.controlMany(ids, 'pause')
  if (ok) ui.notify('已暂停当前来源的全部下载任务', 'info')
  else ui.notify('暂停失败：' + (store.error || '未知错误'), 'error')
}

/** 全部下载：继续当前来源所有已暂停任务 + 重试所有失败任务 */
async function onDownloadAll() {
  const ids = sourceTasks.value
    .filter((task) => task.status === 'paused' || task.status === 'failed')
    .map((task) => task.id)
  if (!ids.length) return
  const ok = await store.downloadMany(ids)
  if (ok) ui.notify('已继续/重试当前来源的可下载任务', 'info')
  else ui.notify('操作失败：' + (store.error || '未知错误'), 'error')
}

/** 剧集卡片的总开关：整组下载（继续/重试）或整组暂停 */
async function onGroupBulk(action: 'download' | 'pause', ids: string[]) {
  if (!ids.length) return
  const ok =
    action === 'pause' ? await store.controlMany(ids, 'pause') : await store.downloadMany(ids)
  if (ok) {
    if (action === 'pause' && activeTab.value === 'downloading') activeTab.value = 'paused'
    if (action === 'download' && activeTab.value === 'paused') activeTab.value = 'downloading'
    ui.notify(action === 'pause' ? '已暂停该剧集下载' : '已继续/重试该剧集下载', 'info')
  } else {
    ui.notify('操作失败：' + (store.error || '未知错误'), 'error')
  }
}

function goVod() {
  void router.push('/vod')
}

onMounted(() => {
  // store.load() 内部会启动 1s 演示进度 ticker（演示状态机）
  void store.load()
})

onActivated(() => {
  // 从缓存播放页返回时缓存列表可能已变化
  if (viewMode.value === 'cache') void loadCache()
})
</script>

<template>
  <PageScroll fill>
    <div class="vbox-page-content downloads-page">
    <!-- 页头：标题 + 状态筛选 tab + 统计/目录 + 全局圆形操作 -->
    <PageHead class="downloads-head" wrap>
      <div class="header-left">
        <LibrarySourceSelect
          v-if="viewMode === 'downloads'"
          v-model="sourceKey"
          aria-label="下载来源"
        />
        <StatusTabs
          v-if="viewMode === 'downloads'"
          v-model="activeTab"
          :items="TABS"
          aria-label="下载状态筛选"
        />
        <StatusTabs
          v-else
          v-model="cacheTab"
          :items="CACHE_TABS"
          aria-label="播放缓存筛选"
        />
      </div>
      <template #tools>
        <div class="page-toolbar page-toolbar--meta">
            <span class="stats">
              <template v-if="viewMode === 'downloads'">
                共 {{ groups.length }} 部 · 下载中 {{ sourceCounts.downloading }} · 已完成
                {{ sourceCounts.completed }} · 失败 {{ sourceCounts.failed }}
                <template v-if="totalSpeedText"> · <span class="stats-speed">{{ totalSpeedText }}</span></template>
              </template>
              <template v-else>缓存 {{ cacheEntries.length }} 集</template>
            </span>
            <!-- <span class="dir" :title="store.settings.dir">
              目录：{{ store.settings.dir || '加载中…' }}
            </span> -->
          <span class="page-toolbar__sep" aria-hidden="true" />
          <!-- 下载 / 缓存 视图切换：圆形按钮，位于工具栏最左侧 -->
          <div class="view-switch" role="group" aria-label="切换下载或缓存视图">
            <el-button
              v-for="option in VIEW_OPTIONS"
              :key="option.value"
              circle
              :type="viewMode === option.value ? 'primary' : 'default'"
              :aria-label="option.tip"
              :aria-pressed="viewMode === option.value"
              @click="viewMode = option.value"
            >
              <template #icon><SolarIcon :name="option.icon" :size="16" /></template>
            </el-button>
          </div>
          <span class="page-toolbar__sep" aria-hidden="true" />
          <!-- <el-tooltip content="播放本地文件：把视频/音频拖到窗口任意位置" placement="bottom">
            <el-button circle aria-label="播放本地文件" @click="onLocalFileTips">
              <template #icon><SolarIcon name="play" :size="16" /></template>
            </el-button>
          </el-tooltip> -->
          <el-button
            circle
            :disabled="viewMode === 'cache' || !canDownloadAll"
            aria-label="全部下载"
            @click="onDownloadAll"
          >
            <template #icon><SolarIcon name="download" :size="16" /></template>
          </el-button>
          <el-button
            circle
            type="warning"
            :disabled="viewMode === 'cache' || !canPauseAll"
            aria-label="全部暂停"
            @click="onPauseAll"
          >
            <template #icon><SolarIcon name="pause" :size="16" /></template>
          </el-button>
          <el-button circle aria-label="打开目录" @click="onOpenDir">
            <template #icon><SolarIcon name="folder-open" :size="16" /></template>
          </el-button>
        </div>
      </template>
    </PageHead>

    <div class="vbox-page-body">
    <!-- 浏览器预览才提示：任务为本地演示数据，不会真实下载 -->
    <HintBar v-if="isDemo">
      浏览器预览模式：以下为本地演示数据，不会真实下载；桌面端由 Rust 下载引擎执行。
    </HintBar>

    <template v-if="viewMode === 'downloads'">
      <SkeletonGrid v-if="store.loading && !store.initialized" variant="row" :count="4" />

      <ErrorState
        v-else-if="store.error && !store.tasks.length"
        :message="store.error"
        @retry="store.load"
      />

      <EmptyState
        v-else-if="store.isEmpty"
        fill
        title="暂无下载任务"
        desc="在详情页点「下载」或「下载全集」加入下载任务"
        action-text="去点播"
        @action="goVod"
      />

      <EmptyState
        v-else-if="sourceEmpty"
        fill
        title="当前来源下没有下载任务"
        desc="切换上方来源，或去点播页添加下载。"
      />

      <EmptyState
        v-else-if="filterEmpty"
        fill
        title="当前筛选下没有任务"
        desc="换「全部」或其它状态看看。"
        action-text="查看全部"
        @action="activeTab = 'all'"
      />

      <template v-else>
        <HintBar v-if="store.error" variant="error">刷新失败：{{ store.error }}</HintBar>

        <!-- 一部剧一张卡片：头部总进度 + 可折叠的每集进度 -->
        <div class="series-list" aria-label="下载剧集列表">
          <DownloadGroup
            v-for="group in groups"
            :key="group.key"
            :group="group"
            :expanded="expanded[group.key] === true"
            @toggle="onToggleGroup"
            @control="onControl"
            @remove="onRemove"
            @play="onPlay"
            @open-location="onOpenLocation"
            @bulk="onGroupBulk"
          />
        </div>
      </template>
    </template>

    <template v-else>
      <HintBar v-if="cacheError" variant="error">读取缓存失败：{{ cacheError }}</HintBar>
      <CacheList
        :entries="filteredCacheEntries"
        :filter="cacheTab"
        :loading="cacheLoading"
        :exporting-all="exportingAllCache"
        @play="onCachePlay"
        @export="onCacheExport"
        @export-all="onCacheExportAll"
        @remove="onCacheRemove"
      />
    </template>

    <!-- 删除已结束任务前的确认 -->
    <ConfirmDialog
      :open="confirmOpen"
      title="删除下载记录"
      :message="confirmMessage"
      confirm-text="删除"
      cancel-text="取消"
      danger
      checkbox-label="同时删除本地文件（不可恢复）"
      :checkbox="removeFile"
      @update:checkbox="removeFile = $event"
      @confirm="onConfirmRemove"
      @cancel="confirmOpen = false"
      @update:open="confirmOpen = $event"
    />
    </div>
    </div>
  </PageScroll>
</template>

<style scoped>

/* 保留：页头工具区插槽样式 */
.downloads-head {
  gap: var(--space-4);
}

.downloads-head :deep(.page-head__tools) {
  flex: 0 1 auto;
  flex-wrap: wrap;
  justify-content: flex-end;
  min-width: 0;
}

.header-left {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: var(--space-2);
  min-width: 0;
}

/* 下载 / 缓存切换：圆形按钮组（位于工具栏最左侧），与统计文字、操作按钮之间用 page-toolbar__sep 分隔 */
.view-switch {
  display: inline-flex;
  flex-shrink: 0;
  align-items: center;
  gap: var(--space-1);
}

/* 工具条胶囊首项是圆形按钮，左右留白对称（--meta 默认给左侧文字留 14px）；
   窄窗口时允许胶囊收缩，让文字省略而不是把页头撑出横向滚动 */
.page-toolbar--meta {
  flex: 0 1 auto;
  min-width: 0;
  padding-left: 8px;
}

/* 胶囊是 flex 行：统计/目录用块级排版，避免 --meta 的 inline-flex 把插值文本拆成多个带 4px 间距的 flex 项 */
.page-toolbar--meta > .stats,
.page-toolbar--meta > .dir {
  display: block;
  flex: 0 1 auto;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
}

/* 左上角状态筛选 tab 样式在通用组件 StatusTabs 中 */

.stats {
  font-size: 12px;
  color: var(--text-muted);
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
}

.stats-speed {
  color: var(--accent);
}

.dir {
  max-width: 360px;
  overflow: hidden;
  font-size: 12px;
  color: var(--text-muted);
  text-overflow: ellipsis;
  white-space: nowrap;
}

/* 剧集卡片列表：一部剧一张卡片，卡片之间留间距 */
.series-list {
  display: flex;
  flex-direction: column;
  gap: var(--space-4);
}
</style>
