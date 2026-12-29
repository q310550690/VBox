<!-- 下载页「缓存」列表：一集一行，展示播放缓存占用与完整度，支持播放 / 导出为文件 / 删除。 -->
<script setup lang="ts">
import { computed } from 'vue'
import SolarIcon from '@/components/SolarIcon.vue'
import type { CachedEpisode } from '@/types'
import { formatBytes, formatRelativeTime } from '@/utils/format'

const props = defineProps<{
  entries: CachedEpisode[]
  loading?: boolean
  /** 当前筛选（非 all 时，空列表提示换成「当前筛选下没有缓存」） */
  filter?: 'all' | 'complete' | 'partial'
  /** 批量导出完整缓存进行中 */
  exportingAll?: boolean
}>()

const emit = defineEmits<{
  (e: 'play', entry: CachedEpisode): void
  (e: 'export', entry: CachedEpisode): void
  (e: 'export-all'): void
  (e: 'remove', entry: CachedEpisode): void
}>()

/** 每条的可播放/可导出能力：完整缓存完全离线；不完整则需要原始 source。 */
const canPlay = (entry: CachedEpisode) => entry.complete || entry.hasSource
const canExport = (entry: CachedEpisode) => entry.complete || entry.hasSource

/** 可一键导出的完整缓存数量（部分缓存依赖原始地址补流，不纳入批量） */
const completeCount = computed(() => props.entries.filter((entry) => entry.complete).length)

const titleOf = (entry: CachedEpisode) => {
  if (!entry.name) return '未知缓存'
  return entry.epTitle ? `${entry.name} · ${entry.epTitle}` : entry.name
}

const percent = (entry: CachedEpisode) =>
  entry.segmentTotal > 0
    ? Math.round((entry.segmentCached / entry.segmentTotal) * 100)
    : 0

const summary = computed(() => {
  const bytes = props.entries.reduce((sum, entry) => sum + entry.bytes, 0)
  return `${props.entries.length} 集 · ${formatBytes(bytes)}`
})
</script>

<template>
  <section class="cache-list" aria-label="播放缓存列表">
    <div class="cache-summary">
      <span>{{ summary }}</span>
      <button
        type="button"
        class="cache-export-all"
        :disabled="exportingAll || completeCount === 0"
        @click="emit('export-all')"
      >
        <SolarIcon name="download-minimalistic" :size="14" />
        {{ exportingAll ? '正在导出…' : `导出全部完整缓存（${completeCount}）` }}
      </button>
      <span class="cache-hint">缓存位于下载目录的 cache/hls，导出成功后自动清理</span>
    </div>

    <div v-if="loading && !entries.length" class="cache-empty">正在读取缓存…</div>
    <div v-else-if="!entries.length" class="cache-empty">
      {{
        filter && filter !== 'all'
          ? '当前筛选下没有缓存，换「全部」看看。'
          : '暂无播放缓存。播放 HLS 剧集后，看过的分片会出现在这里。'
      }}
    </div>

    <article
      v-for="entry in entries"
      :key="entry.id"
      class="cache-row"
      :class="{ 'is-partial': !entry.complete }"
    >
      <div class="cover">
        <img v-if="entry.cover" class="cover-img" :src="entry.cover" :alt="entry.name" loading="lazy" decoding="async" />
        <span v-else class="cover-fallback">{{ (entry.name || '缓').charAt(0) }}</span>
      </div>

      <div class="info">
        <div class="row-top">
          <h3 class="name ellipsis-1" :title="titleOf(entry)">{{ titleOf(entry) }}</h3>
          <span class="badge" :class="entry.complete ? 'is-complete' : 'is-partial'">
            {{ entry.complete ? '完整缓存' : '部分缓存' }}
          </span>
        </div>

        <p class="meta ellipsis-1">
          {{ formatBytes(entry.bytes) }} · 已缓存 {{ entry.segmentCached }}/{{ entry.segmentTotal }} 段
          · 最近使用 {{ formatRelativeTime(entry.lastUsedAt) }}
        </p>

        <div class="bar-line">
          <div class="bar" aria-hidden="true">
            <span class="bar-fill" :style="{ width: `${percent(entry)}%` }" />
          </div>
          <span class="bar-percent">{{ percent(entry) }}%</span>
        </div>
      </div>

      <div class="actions">
        <el-button
          circle
          type="primary"
          aria-label="播放缓存"
          :disabled="!canPlay(entry)"
          @click="emit('play', entry)"
        >
          <template #icon><SolarIcon name="play" :size="16" /></template>
        </el-button>
        <el-button
          circle
          aria-label="导出为文件"
          title="导出为文件"
          :disabled="!canExport(entry)"
          @click="emit('export', entry)"
        >
          <template #icon><SolarIcon name="download" :size="16" /></template>
        </el-button>
        <el-button circle type="danger" aria-label="删除缓存" @click="emit('remove', entry)">
          <template #icon><SolarIcon name="trash-bin-minimalistic" :size="16" /></template>
        </el-button>
      </div>
    </article>
  </section>
</template>

<style scoped>
.cache-list {
  display: flex;
  flex-direction: column;
  gap: var(--space-2);
}

.cache-summary {
  display: flex;
  flex-wrap: wrap;
  gap: var(--space-2);
  align-items: baseline;
  font-size: 12px;
  color: var(--text-muted);
}

.cache-hint {
  color: var(--text-faint);
}

.cache-export-all {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 26px;
  padding: 0 10px;
  border: 0;
  border-radius: var(--radius-pill);
  background: var(--accent-weak);
  color: var(--accent);
  font: inherit;
  font-size: 12px;
  line-height: 1;
  white-space: nowrap;
  cursor: pointer;
  transition: background-color 0.16s var(--ease), opacity 0.16s var(--ease);
}

.cache-export-all:hover:not(:disabled) {
  background: var(--accent-weak-hover);
}

.cache-export-all:disabled {
  opacity: 0.5;
  cursor: default;
}

.cache-empty {
  padding: var(--space-6) var(--space-3);
  text-align: center;
  color: var(--text-muted);
  font-size: 13px;
}

.cache-row {
  display: flex;
  align-items: center;
  gap: var(--space-2);
  padding: var(--space-2);
  border: 1px solid var(--border-lighter);
  border-radius: var(--radius-md);
  background: var(--surface);
}

.cache-row.is-partial {
  border-style: dashed;
}

.cover {
  flex: 0 0 56px;
  width: 56px;
  height: 80px;
  border-radius: var(--radius-md);
  overflow: hidden;
  background: var(--surface-2);
}

.cover-img {
  width: 100%;
  height: 100%;
  object-fit: cover;
  display: block;
}

.cover-fallback {
  display: flex;
  align-items: center;
  justify-content: center;
  width: 100%;
  height: 100%;
  color: var(--text-muted);
  font-size: 20px;
  font-weight: 600;
}

.info {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: var(--space-1);
}

.row-top {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  gap: var(--space-3);
}

.name {
  margin: 0;
  min-width: 0;
  font-size: 14px;
  font-weight: 600;
  color: var(--text);
}

.badge {
  flex-shrink: 0;
  padding: 2px 8px;
  border-radius: var(--radius-pill);
  font-size: 11px;
  font-weight: 600;
}

.badge.is-complete {
  color: var(--success);
  background: color-mix(in srgb, var(--success) 12%, transparent);
}

.badge.is-partial {
  color: var(--warning);
  background: color-mix(in srgb, var(--warning) 12%, transparent);
}

.meta {
  margin: 0;
  font-size: 12px;
  color: var(--text-muted);
}

.bar-line {
  display: flex;
  align-items: center;
  gap: var(--space-2);
  min-width: 0;
}

.bar {
  flex: 1;
  min-width: 0;
  height: 4px;
  border-radius: var(--radius-pill);
  background: var(--surface-3);
  overflow: hidden;
}

.bar-fill {
  display: block;
  height: 100%;
  border-radius: var(--radius-pill);
  background: var(--accent);
}

.is-partial .bar-fill {
  background: var(--warning);
}

.bar-percent {
  flex-shrink: 0;
  min-width: 34px;
  color: var(--text-muted);
  font-size: 12px;
  font-variant-numeric: tabular-nums;
  text-align: right;
}

.actions {
  display: flex;
  align-items: center;
  gap: var(--space-2);
  flex-wrap: wrap;
  justify-content: flex-end;
}

@media (max-width: 720px) {
  .cache-row {
    align-items: flex-start;
  }

  .actions {
    flex-direction: column;
  }
}
</style>
