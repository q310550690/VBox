<!-- 设置页 · 源健康：站点/线路连续失败记录（变灰禁用来源、可手动重置） -->
<script setup lang="ts">
import { computed, nextTick, onMounted, ref } from 'vue'
import SolarIcon from '@/components/SolarIcon.vue'
import HintBar from '@/components/HintBar.vue'
import * as api from '@/api'
import { formatRelativeTime } from '@/utils/format'
import { CATVOD_ERROR_COPY, translateCatvodError } from '@/utils/catvodErrors'
import type { DailyStat, ErrorCodeStat, ErrorEvent, SourceHealth } from '@/types'
import { useConfigStore } from '@/store/config'
import { groupApiFailures } from '@/utils/sourceHealthStats'

const items = ref<SourceHealth[]>([])
const codeStats = ref<ErrorCodeStat[]>([])
const recentEvents = ref<ErrorEvent[]>([])
const dailyStats = ref<DailyStat[]>([])
const config = useConfigStore()
const loading = ref(false)
const resettingKey = ref('')
const resettingAll = ref(false)
const error = ref('')

const disabledCount = computed(() => items.value.filter((item) => item.disabled).length)

/** 失败原因默认折叠 4 行（栈/长 URL 很占高度），只有实际被截断的行才显示「展开全部」 */
const expandedErrors = ref<Set<string>>(new Set())
const errorOverflow = ref<Set<string>>(new Set())
function toggleError(item: SourceHealth) {
  const key = itemKey(item)
  const next = new Set(expandedErrors.value)
  if (next.has(key)) next.delete(key)
  else next.add(key)
  expandedErrors.value = next
}
function isErrorExpandable(item: SourceHealth) {
  return errorOverflow.value.has(itemKey(item))
}
/** 布局后实测哪些错误文案被 4 行截断（CSS line-clamp 不提供 overflow 信号） */
async function measureErrorOverflow() {
  await nextTick()
  const next = new Set<string>()
  for (const row of Array.from(document.querySelectorAll<HTMLElement>('.health-row'))) {
    const key = row.dataset.key || ''
    if (!key || expandedErrors.value.has(key)) continue
    const err = row.querySelector<HTMLElement>('.health-error')
    if (err && err.scrollHeight > err.clientHeight + 1) next.add(key)
  }
  errorOverflow.value = next
}

async function load() {
  if (api.demoMode) return
  loading.value = true
  error.value = ''
  try {
    const [nextItems, nextStats, nextEvents, nextDaily] = await Promise.all([
      api.sourceHealthList(),
      api.sourceHealthCodeStats(),
      api.sourceHealthRecentEvents(),
      api.sourceHealthDaily(7),
    ])
    items.value = nextItems
    codeStats.value = nextStats
    recentEvents.value = nextEvents
    dailyStats.value = nextDaily
    void measureErrorOverflow()
  } catch (e) {
    error.value = api.formatError(e)
  } finally {
    loading.value = false
  }
}

const itemKey = (item: SourceHealth) => `${item.kind}:${item.key}`
const kindLabel = (item: SourceHealth) => (item.kind === 'line' ? '线路' : '站点')
const itemTitle = (item: SourceHealth) => item.label.trim() || item.key
const codeLabel = (code: string) => CATVOD_ERROR_COPY[code]?.title ?? code
const codeAction = (code: string) => CATVOD_ERROR_COPY[code]?.action ?? ''
const errorText = (message?: string) =>
  message ? (translateCatvodError(message) ?? message) : ''
const dailyMax = computed(() =>
  Math.max(1, ...dailyStats.value.map((item) => item.ok + item.fail)),
)
const dailyBarWidth = (item: DailyStat) => `${Math.round(((item.ok + item.fail) / dailyMax.value) * 100)}%`
const dailyOkWidth = (item: DailyStat) => {
  const total = item.ok + item.fail
  return total === 0 ? '0%' : `${Math.round((item.ok / total) * 100)}%`
}
const dayLabel = (day: string) => day.slice(5)
const apiFailures = computed(() => groupApiFailures(items.value, config.sites, 8))

async function resetOne(item: SourceHealth) {
  if (resettingKey.value) return
  resettingKey.value = itemKey(item)
  try {
    await api.sourceHealthReset(item.kind, item.key)
    await load()
    // 同步全局健康快照：站点选择器/首页的 isSiteDisabled 依赖 store.config.health
    await config.loadHealth()
  } catch (e) {
    error.value = api.formatError(e)
  } finally {
    resettingKey.value = ''
  }
}

async function resetAll() {
  if (resettingAll.value) return
  resettingAll.value = true
  try {
    await api.sourceHealthResetAll()
    await load()
    await config.loadHealth()
  } catch (e) {
    error.value = api.formatError(e)
  } finally {
    resettingAll.value = false
  }
}

onMounted(() => {
  void load()
})
</script>

<template>
  <section class="settings-cards" aria-labelledby="settings-source-health">
    <div class="settings-card vbox-panel">
    <header class="section-head">
      <div class="section-head-text">
        <h2 id="settings-source-health" class="section-title">源健康</h2>
        <p class="section-desc">站点/线路连续失败 3 次后自动变灰禁用；成功一次即自动恢复。</p>
      </div>
      <el-button
        text
        :loading="loading || resettingAll"
        :disabled="api.demoMode || !items.length"
        @click="resetAll"
      >
        <template #icon><SolarIcon name="restart" /></template>
        全部重置
      </el-button>
    </header>

    <HintBar v-if="api.demoMode">浏览器预览模式无真实源请求，源健康记录为空。</HintBar>
    <HintBar v-if="error" variant="error">读取/重置源健康失败：{{ error }}</HintBar>

    <p v-if="!items.length && !loading" class="health-empty">
      暂无失败记录。源请求失败会自动记录，连续失败达到阈值后会在点播页变灰并自动切换。
    </p>
    <p v-else-if="loading && !items.length" class="health-empty">正在读取源健康记录…</p>

    <el-scrollbar v-else-if="items.length" class="health-scroll" max-height="520px">
      <ul class="health-list" aria-label="源健康记录">
        <li v-for="item in items" :key="itemKey(item)" :data-key="itemKey(item)" class="health-row">
          <div class="health-main">
            <div class="health-title-line">
              <span class="health-kind">{{ kindLabel(item) }}</span>
              <span class="health-name ellipsis-1" :title="itemTitle(item)">{{ itemTitle(item) }}</span>
              <span
                class="health-badge"
                :class="item.disabled ? 'is-disabled' : 'is-ok'"
              >
                {{ item.disabled ? '已禁用' : '可用' }}
              </span>
            </div>
            <p class="health-meta">
              连续失败 <strong>{{ item.failures }}</strong> 次 · 累计 {{ item.totalFailures }} 次 ·
              {{ formatRelativeTime(item.updatedAt) }}
            </p>
            <div v-if="item.lastError" class="health-error-wrap">
              <p
                class="health-error"
                :class="{ 'is-expanded': expandedErrors.has(itemKey(item)) }"
              >
                <span class="health-error-label">最近错误</span>{{ errorText(item.lastError) }}
              </p>
              <button
                v-if="isErrorExpandable(item)"
                type="button"
                class="health-error-toggle"
                @click="toggleError(item)"
              >
                <SolarIcon
                  :name="expandedErrors.has(itemKey(item)) ? 'alt-arrow-up' : 'alt-arrow-down'"
                  :size="12"
                />
                {{ expandedErrors.has(itemKey(item)) ? '收起' : '展开全部' }}
              </button>
            </div>
          </div>
          <div class="health-actions">
            <el-button
              text
              size="small"
              :loading="resettingKey === itemKey(item)"
              :disabled="api.demoMode || item.failures === 0"
              @click="resetOne(item)"
            >
              <template #icon><SolarIcon name="restart" /></template>
              重置
            </el-button>
          </div>
        </li>
      </ul>
    </el-scrollbar>

    <p v-if="disabledCount > 0" class="health-note">
      当前有 {{ disabledCount }} 个源因连续失败被禁用；点播页会自动跳过它们。
    </p>
    </div>

    <div class="health-stats-grid">

      <div class="settings-card vbox-panel">
        <header class="health-stat-head"><SolarIcon name="chart-2" :size="15" /><span>近 7 天成败</span></header>
        <el-scrollbar v-if="dailyStats.length" class="health-stat-scroll" max-height="200px">
          <ul class="health-daily-list">
            <li v-for="item in dailyStats" :key="item.day" class="health-daily-row">
              <span class="health-daily-day">{{ dayLabel(item.day) }}</span>
              <span class="health-daily-track" :style="{ width: dailyBarWidth(item) }">
                <span v-if="item.ok" class="health-daily-ok" :style="{ width: dailyOkWidth(item) }" />
                <span v-if="item.fail" class="health-daily-fail" :style="{ width: `${100 - Number.parseFloat(dailyOkWidth(item))}%` }" />
              </span>
              <span class="health-daily-meta">成功 {{ item.ok }} · 失败 {{ item.fail }}</span>
            </li>
          </ul>
        </el-scrollbar>
        <p v-else class="health-stat-empty">暂无成败记录</p>
      </div>

      <div class="settings-card vbox-panel">
        <header class="health-stat-head"><SolarIcon name="danger-triangle" :size="15" /><span>最近失败事件</span></header>
        <el-scrollbar v-if="recentEvents.length" class="health-stat-scroll" max-height="200px">
          <ul class="health-event-list">
            <li v-for="(event, index) in recentEvents.slice(0, 6)" :key="`${event.createdAt}-${index}`" class="health-event-row">
              <span class="health-event-time">{{ formatRelativeTime(event.createdAt) }}</span>
              <span class="health-event-name ellipsis-1" :title="event.key">{{ event.label || event.key }}</span>
              <span class="health-event-code" :title="event.message ? errorText(event.message) : (event.code ?? '')">{{ event.code ? codeLabel(event.code) : '未识别' }}</span>
            </li>
          </ul>
        </el-scrollbar>
        <p v-else class="health-stat-empty">暂无失败事件</p>
      </div>

      <div class="settings-card vbox-panel health-codes-card">
        <header class="health-stat-head"><SolarIcon name="code-square" :size="15" /><span>错误码分布</span><span class="health-stat-hint">最近一次失败</span></header>
        <el-scrollbar v-if="codeStats.length" class="health-stat-scroll" max-height="152px">
          <ul class="health-code-list">
            <li v-for="stat in codeStats" :key="stat.code" class="health-code-row">
              <span class="health-code-name" :title="codeAction(stat.code)">{{ codeLabel(stat.code) }}</span>
              <span class="health-code-meta">{{ stat.sources }} 个源 · 累计 {{ stat.failures }} 次</span>
            </li>
          </ul>
        </el-scrollbar>
        <p v-else class="health-stat-empty">暂无错误码统计</p>
      </div>

      <div class="settings-card vbox-panel health-api-card">
        <header class="health-stat-head"><SolarIcon name="ranking" :size="15" /><span>Top 失败来源</span><span class="health-stat-hint">按 api</span></header>
        <el-scrollbar v-if="apiFailures.length" class="health-stat-scroll" max-height="224px">
          <ul class="health-api-list">
            <li v-for="stat in apiFailures" :key="stat.api" class="health-api-row">
              <span class="health-api-name ellipsis-1" :title="stat.api">{{ stat.api }}</span>
              <span class="health-api-meta">
                {{ stat.sites }} 站 · 累计 {{ stat.failures }} 次<template v-if="stat.disabled"> · 禁用 {{ stat.disabled }}</template>
              </span>
              <span
                v-if="stat.lastCode"
                class="health-api-code"
                :title="codeLabel(stat.lastCode) + (codeAction(stat.lastCode) ? '：' + codeAction(stat.lastCode) : '')"
              >{{ codeLabel(stat.lastCode) }}</span>
            </li>
          </ul>
        </el-scrollbar>
        <p v-else class="health-stat-empty">暂无失败来源</p>
      </div>
    </div>
  </section>
</template>

<style scoped>

/* 保留：健康统计滚动条内部 DOM */
.health-empty {
  margin: 0;
  font-size: 12px;
  color: var(--text-muted);
}

.health-stat-empty {
  display: flex;
  align-items: center;
  justify-content: center;
  min-height: 84px;
  margin: 0;
  color: var(--text-faint);
  font-size: 12px;
}

.health-stats-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: var(--space-3);
}

@media (max-width: 1100px) {
  .health-stats-grid {
    grid-template-columns: minmax(0, 1fr);
  }
}

.health-codes-card,
.health-api-card {
  grid-column: 1 / -1;
}

.health-stat-scroll {
  width: 100%;
}

.health-stat-scroll :deep(.el-scrollbar__wrap) {
  padding-right: 2px;
}

.health-stat-head {
  display: flex;
  align-items: center;
  gap: var(--space-2);
  margin: 0 0 var(--space-2);
  font-size: 12px;
  font-weight: 600;
  color: var(--text-muted);
}

.health-stat-hint {
  font-size: 12px;
  font-weight: 400;
  color: var(--text-muted);
}

.health-daily-list {
  display: flex;
  flex-direction: column;
  gap: 2px;
  margin: 0;
  padding: 0;
  list-style: none;
}

.health-daily-row {
  display: flex;
  align-items: center;
  gap: var(--space-2);
  font-size: 12px;
  color: var(--text-muted);
}

.health-daily-day {
  flex-shrink: 0;
  width: 44px;
}

.health-daily-track {
  display: inline-flex;
  align-items: center;
  height: 8px;
  min-width: 2px;
  overflow: hidden;
  border-radius: 4px;
  background: var(--surface-3);
}

.health-daily-ok {
  height: 100%;
  background: var(--success, #22c55e);
}

.health-daily-fail {
  height: 100%;
  background: var(--warning, #f59e0b);
}

.health-daily-meta {
  flex-shrink: 0;
  color: var(--text-muted);
}

.health-events {
  margin-top: var(--space-3);
  padding-top: var(--space-2);
  border-top: 1px dashed var(--border-lighter);
}

.health-event-list {
  display: flex;
  flex-direction: column;
  gap: 2px;
  margin: 0;
  padding: 0;
  list-style: none;
}

.health-event-row {
  display: flex;
  align-items: center;
  gap: var(--space-2);
  min-width: 0;
  font-size: 12px;
  color: var(--text-muted);
}

.health-event-time {
  flex-shrink: 0;
  width: 64px;
}

.health-event-name {
  flex: 1;
  min-width: 0;
  color: var(--text);
}

.health-event-code {
  flex-shrink: 0;
  color: var(--text-muted);
}

.health-codes {
  margin-top: var(--space-3);
  padding-top: var(--space-2);
  border-top: 1px dashed var(--border-lighter);
}

.health-codes-title {
  margin: 0 0 var(--space-2);
  font-size: 12px;
  color: var(--text-muted);
}

.health-code-list {
  display: flex;
  flex-wrap: wrap;
  gap: var(--space-2);
  margin: 0;
  padding: 0;
  list-style: none;
}

.health-code-row {
  display: inline-flex;
  align-items: center;
  gap: var(--space-2);
  padding: 2px var(--space-2);
  border: 1px solid var(--border-lighter);
  border-radius: var(--radius-sm);
  background: transparent;
  font-size: 12px;
}

.health-code-name {
  color: var(--text);
}

.health-code-meta {
  color: var(--text-muted);
}

/* 记录多时限制高度在内部滚动：标题与「全部重置」保持可见，页面不被撑得很长 */
.health-scroll {
  padding-right: var(--space-2);
  margin-top: -10px;
}

.health-list {
  display: flex;
  flex-direction: column;
  margin: 0;
  padding: 0;
  list-style: none;
}

.health-row {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: var(--space-3);
  padding: 10px 10px 10px 2px;
  border: 0;
  border-bottom: 1px solid var(--border-lighter);
  border-radius: 0;
  background: transparent;
}

/* 行本身不可点（只有「展开/收起」和「重置」可点）：不做 hover 整行高亮，
   避免给人「整行可点」的错误暗示。 */

.health-main {
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.health-title-line {
  display: flex;
  align-items: center;
  gap: var(--space-2);
  min-width: 0;
}

.health-kind {
  flex-shrink: 0;
  font-size: 12px;
  color: var(--text-muted);
}

.health-name {
  font-size: 13px;
  color: var(--text);
  min-width: 0;
}

.health-badge {
  flex-shrink: 0;
  padding: 0;
  font-size: 12px;
  line-height: 1.4;
}

.health-badge.is-disabled {
  color: var(--danger);
}

.health-badge.is-ok {
  color: var(--text-muted);
}

.health-meta {
  margin: 0;
  font-size: 12px;
  color: var(--text-muted);
}

.health-actions {
  flex-shrink: 0;
  display: flex;
  align-items: center;
  padding-top: 2px;
}

.health-error-wrap {
  min-width: 0;
  margin-top: 2px;
}

.health-error {
  margin: 0;
  font-size: 12px;
  line-height: 1.55;
  color: var(--danger);
  white-space: pre-wrap;
  overflow-wrap: anywhere;
  display: -webkit-box;
  -webkit-box-orient: vertical;
  -webkit-line-clamp: 4;
  overflow: hidden;
}

.health-error.is-expanded {
  display: block;
  -webkit-line-clamp: unset;
  overflow: visible;
}

.health-error-label {
  margin-right: 4px;
  color: var(--text-muted);
}

.health-error-toggle {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  margin-top: 2px;
  padding: 0;
  border: 0;
  background: none;
  font-size: 12px;
  color: var(--accent);
  cursor: pointer;
}

.health-error-toggle:hover {
  text-decoration: underline;
}

.health-note {
  margin: var(--space-3) 0 0;
  font-size: 12px;
  color: var(--text-muted);
}

.health-api {
  margin-top: var(--space-3);
  padding-top: var(--space-2);
  border-top: 1px dashed var(--border-lighter);
}

.health-api-list {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 2px var(--space-4);
  margin: 0;
  padding: 0;
  list-style: none;
}

@media (max-width: 1080px) {
  .health-api-list {
    grid-template-columns: minmax(0, 1fr);
  }
}

.health-api-row {
  display: flex;
  align-items: center;
  gap: var(--space-2);
  min-width: 0;
  font-size: 12px;
}

.health-api-name {
  flex: 1 1 auto;
  min-width: 0;
  color: var(--text);
  font-family: var(--font-mono, ui-monospace, SFMono-Regular, Menlo, monospace);
}

.health-api-meta {
  flex: 0 0 150px;
  color: var(--text-muted);
  text-align: right;
}

.health-api-code {
  flex: 0 0 132px;
  padding: 1px 5px;
  text-align: center;
  border-radius: var(--radius-sm);
  color: var(--warning, #f59e0b);
  background: color-mix(in srgb, var(--warning, #f59e0b) 12%, transparent);
}
</style>
