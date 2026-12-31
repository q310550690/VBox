<!-- 收藏页：筛选 + 卡片列表 + 四态（加载 / 错误 / 空 / 正常）
     桌面端数据来自 Rust SQLite 后端；浏览器预览为 mock + localStorage。 -->
<script setup lang="ts">
import { onMounted } from 'vue'
import { useRouter } from 'vue-router'
import SolarIcon from '@/components/SolarIcon.vue'
import * as api from '@/api'
import EmptyState from '@/components/EmptyState.vue'
import ErrorState from '@/components/ErrorState.vue'
import PageScroll from '@/components/PageScroll.vue'
import HintBar from '@/components/HintBar.vue'
import StatusTabs from '@/components/StatusTabs.vue'
import PageHead from '@/components/PageHead.vue'
import LibrarySourceSelect from '@/components/LibrarySourceSelect.vue'
import FavoriteCard from './components/FavoriteCard.vue'
import SkeletonGrid from '@/components/SkeletonGrid.vue'
import { useFavoritesStore } from '@/store/favorites'
import { useUiStore } from '@/store/ui'
import { usePluginRecordNavigation } from '@/composables/usePluginRecordNavigation'
import type { FavoriteFilter, FavoriteItem } from '@/types'

defineOptions({ name: 'FavoritesView' })

const router = useRouter()
const ui = useUiStore()
const store = useFavoritesStore()
const { openPluginRecord } = usePluginRecordNavigation()

/** 浏览器预览模式：收藏来自 mock + localStorage，需要明确标注 */
const isDemo = api.demoMode

/** 筛选 tab（与历史记录页共用 StatusTabs 组件） */
const FILTER_TABS: { value: FavoriteFilter; label: string }[] = [
  { value: 'all', label: '全部' },
  { value: 'week', label: '本周' },
  { value: 'earlier', label: '更早' },
]

function onFilterChange(val: string) {
  if (val === 'all' || val === 'week' || val === 'earlier') {
    store.setFilter(val as FavoriteFilter)
  }
}

/** 打开详情（插件记录跳到插件页面） */
function onOpen(item: FavoriteItem) {
  if (openPluginRecord(item.siteKey)) return
  void router.push({
    name: 'favorites-detail',
    params: { site: item.siteKey, id: item.vodId },
  })
}

/** 取消收藏：即时移除并提示 */
async function onRemove(item: FavoriteItem) {
  try {
    await store.remove(item.siteKey, item.vodId)
    ui.notify('已取消收藏', 'success')
  } catch (e) {
    ui.notify('取消收藏失败：' + api.formatError(e), 'error')
  }
}

function onReload() {
  void store.load()
}

function onResetFilter() {
  store.setFilter('all')
}

function goVod() {
  void router.push('/vod')
}

onMounted(() => {
  void store.load()
})
</script>

<template>
  <PageScroll fill>
    <div class="vbox-page-content favorites-page">
    <PageHead class="list-toolbar" wrap>
      <LibrarySourceSelect v-model="store.source" aria-label="收藏来源" />
      <StatusTabs
        :model-value="store.filter"
        :items="FILTER_TABS"
        aria-label="收藏筛选"
        @update:model-value="onFilterChange"
      />
      <span class="toolbar-spacer" />
      <template #tools>
      <div class="page-toolbar page-toolbar--meta">
        <span v-if="isDemo" class="demo-tag">本地演示数据</span>
        <span class="muted total">共 {{ store.sourceTotal }} 部</span>
        <span class="page-toolbar__sep" aria-hidden="true" />
        <el-button
          circle
          :loading="store.loading"
          aria-label="刷新收藏"
          @click="onReload"
        >
          <template #icon><SolarIcon name="refresh" :size="14" /></template>
        </el-button>
      </div>
      </template>
    </PageHead>

    <div class="vbox-page-body">
    <HintBar v-if="isDemo">
      浏览器预览模式：收藏保存在本地 localStorage，仅为演示数据；桌面端会写入本机 SQLite。
    </HintBar>

    <HintBar v-if="store.error && store.items.length" variant="error">
      刷新失败：{{ store.error }}
      <el-button text type="primary" @click="onReload">重试</el-button>
    </HintBar>

    <SkeletonGrid v-if="store.loading && !store.initialized" variant="card" :count="12" />

    <ErrorState
      v-else-if="store.error && !store.items.length"
      :message="store.error"
      @retry="onReload"
    />

    <EmptyState
      v-else-if="!store.items.length"
      fill
      title="还没有收藏"
      desc="在详情页点「收藏」，喜欢的影片会出现在这里。"
      action-text="去点播"
      @action="goVod"
    >
      <template #icon><SolarIcon name="star" :size="34" /></template>
    </EmptyState>

    <EmptyState
      v-else-if="!store.sourceItems.length"
      fill
      title="当前来源下没有收藏"
      desc="切换来源，或去点播页收藏喜欢的影片/短剧。"
      action-text="查看点播收藏"
      @action="store.setSource('vod')"
    >
      <template #icon><SolarIcon name="star" :size="34" /></template>
    </EmptyState>

    <EmptyState
      v-else-if="!store.filteredItems.length"
      fill
      title="当前筛选下没有收藏"
      desc="换成「全部」或「更早」再看看。"
      action-text="查看全部"
      @action="onResetFilter"
    />

    <div v-else class="favorites-grid">
      <FavoriteCard
        v-for="item in store.filteredItems"
        :key="`${item.siteKey}-${item.vodId}`"
        :item="item"
        @open="onOpen"
        @remove="onRemove"
      />
    </div>
    </div>
    </div>
  </PageScroll>
</template>

<style scoped>
.total {
  font-size: 12px;
  font-variant-numeric: tabular-nums;
}

.demo-tag {
  padding: 1px var(--space-2);
  border: 0;
  border-radius: var(--radius-pill);
  background: color-mix(in srgb, var(--el-color-warning) 12%, transparent);
  color: color-mix(in srgb, var(--el-color-warning) 80%, var(--el-text-color-primary));
  font-size: 11px;
  line-height: 18px;
}

/* 与历史记录页一致：自适应海报网格 */
.favorites-grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(158px, 1fr));
  gap: var(--space-3);
  min-width: 0;
}
</style>
