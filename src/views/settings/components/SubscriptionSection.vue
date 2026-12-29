<!-- 设置页 · 订阅管理分区（frontend-design.md §6.8）：迁移旧 Settings.vue 的全部订阅行为 -->
<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import { ElMessageBox } from 'element-plus'
import SolarIcon from '@/components/SolarIcon.vue'
import HintBar from '@/components/HintBar.vue'
import * as api from '@/api'
import { useConfigStore } from '@/store/config'
import { useUiStore } from '@/store/ui'
import { describeSiteStats } from '@/utils/siteSupport'
import type { ConfigLine, JvmPrepareSnapshot, SiteStats, Subscription } from '@/types'

const store = useConfigStore()
const ui = useUiStore()

/** 当前线路的源能力统计（本机 / jar / Python / 未适配） */
const activeStats = computed<SiteStats>(() => store.siteStats)
/** 当前线路没有本机可用源（Python 未就绪等） */
const activeLineNoLocal = computed(
  () => activeStats.value.total > 0 && activeStats.value.local === 0,
)

/** 某条线路的源能力文案（未切换过的线路没有缓存，提示切换后再统计） */
function statsTextOf(lineUrl: string): string {
  const stats = store.lineStatsOf(lineUrl)
  return stats ? describeSiteStats(stats) : '切换后统计源能力'
}

/** 已知该线路没有本机可用源（纯 jar / jar+未适配）→ 文案标警示色 */
function lineNoLocal(lineUrl: string): boolean {
  const stats = store.lineStatsOf(lineUrl)
  return Boolean(stats && stats.total > 0 && stats.local === 0)
}

/** 「重新加载启用源」按钮的加载态（调用 reload_enabled，默认强制刷新） */
const reloading = ref(false)
/** 添加 / 编辑共用同一个对话框；editingOldUrl 只在编辑时有值 */
const dialogOpen = ref(false)
const dialogMode = ref<'add' | 'edit'>('add')
const editingOldUrl = ref<string | null>(null)
const editName = ref('')
const editUrl = ref('')
const savingEdit = ref(false)
const dialogTitle = computed(() => (dialogMode.value === 'add' ? '添加订阅' : '编辑订阅'))
const canSubmitDialog = computed(
  () => editName.value.trim().length > 0 && editUrl.value.trim().length > 0,
)
/** 当前展开的订阅行（按订阅 URL 记录） */
const openRows = ref<Set<string>>(new Set())

/* ---------------- 导入 / 导出 / 定时刷新 / 编辑 ---------------- */

const importing = ref(false)
const exporting = ref(false)
const savingRefresh = ref(false)
const REFRESH_OPTIONS = [
  { value: 0, label: '关闭' },
  { value: 15, label: '每 15 分钟' },
  { value: 30, label: '每 30 分钟' },
  { value: 60, label: '每 60 分钟' },
  { value: 180, label: '每 3 小时' },
]

async function onImport() {
  if (importing.value) return
  importing.value = true
  try {
    await store.importSubscriptionsFromFile()
  } finally {
    importing.value = false
  }
}

async function onExport() {
  if (exporting.value) return
  exporting.value = true
  try {
    await store.exportSubscriptionsToFile()
  } finally {
    exporting.value = false
  }
}

async function onRefreshChange(value: string | number) {
  if (savingRefresh.value) return
  savingRefresh.value = true
  try {
    await store.setRefreshMinutes(Number(value) || 0)
  } finally {
    savingRefresh.value = false
  }
}

function openAdd() {
  dialogMode.value = 'add'
  editingOldUrl.value = null
  editName.value = ''
  editUrl.value = ''
  dialogOpen.value = true
}

function openEdit(sub: Subscription) {
  dialogMode.value = 'edit'
  editingOldUrl.value = sub.url
  editName.value = sub.name
  editUrl.value = sub.url
  dialogOpen.value = true
}

function closeDialog() {
  dialogOpen.value = false
  editingOldUrl.value = null
}

/** 添加 / 保存编辑：成功后关闭对话框，失败保留输入（错误提示由 store 统一 toast） */
async function onSubmitDialog() {
  if (!canSubmitDialog.value || savingEdit.value) return
  savingEdit.value = true
  try {
    if (dialogMode.value === 'add') {
      const u = editUrl.value.trim()
      await store.addSubscription(editName.value.trim(), u)
      if (store.subscriptions.some((sub) => sub.url === u)) closeDialog()
    } else if (editingOldUrl.value) {
      await store.updateSubscription(editingOldUrl.value, editName.value, editUrl.value)
      closeDialog()
    }
  } catch {
    // 错误提示已由 store 统一 toast；保留对话框便于修改
  } finally {
    savingEdit.value = false
  }
}

function isRowOpen(sub: Subscription): boolean {
  return openRows.value.has(sub.url)
}

/** 展开 / 收起订阅详情；首次展开时补拉线路列表 */
async function toggleRow(sub: Subscription) {
  const next = new Set(openRows.value)
  if (next.has(sub.url)) {
    next.delete(sub.url)
    openRows.value = next
    return
  }
  next.add(sub.url)
  openRows.value = next
  if (!store.addressGroups[sub.url]) {
    await store.toggleExpand(sub.name, sub.url)
  }
}

/** 启用某条线路（单线路订阅传订阅 URL，多仓线路传子线路 URL；sourceUrl 均为所属订阅） */
const enablingLine = ref('')
async function onEnableLine(sub: Subscription, url: string) {
  if (enablingLine.value || !url) return
  if (isLineActive(url) && isSubActive(sub)) return
  enablingLine.value = url
  try {
    await store.setEnabled(url, sub.url)
  } finally {
    enablingLine.value = ''
  }
}

/** 取某订阅的线路列表（get_addresses 的 lines；当前激活订阅也可回退已加载配置） */
function linesOf(sub: Subscription): ConfigLine[] {
  const group = store.addressGroups[sub.url]
  if (group?.lines.length) return group.lines
  if (store.sourceUrl === sub.url && store.loaded?.lines.length) return store.loaded.lines
  return []
}

/** 是否多仓：多仓展开后显示线路列表，单仓直接展示当前线路信息 */
function isMulti(sub: Subscription): boolean {
  const group = store.addressGroups[sub.url]
  if (group) return group.kind === 'multi'
  return store.sourceUrl === sub.url && store.loaded?.kind === 'multi' && store.loaded.lines.length > 0
}

/** 订阅形态标签：多仓显示线路数量，单线路显示「单线路」 */
function subKindText(sub: Subscription): string {
  const group = store.addressGroups[sub.url]
  if (group) {
    return group.kind === 'multi' ? `多仓 · ${group.lines.length} 条线路` : '单线路'
  }
  if (store.sourceUrl === sub.url && store.loaded) {
    return store.loaded.kind === 'multi'
      ? `多仓 · ${store.loaded.lines.length} 条线路`
      : '单线路'
  }
  return ''
}

/** 是否当前激活线路 */
function isLineActive(url: string): boolean {
  return Boolean(url) && (url === store.enabled || url === store.activeLine)
}

/** 当前线路展示名（多仓取线路名，单线路取订阅名） */
function activeLineNameOf(sub: Subscription): string {
  const activeUrl = store.activeLine || store.enabled
  const line = linesOf(sub).find((item) => item.url === activeUrl)
  if (line?.name) return line.name
  if (store.activeLineName) return store.activeLineName
  if (!isMulti(sub)) return sub.name
  return activeUrl || sub.name
}

/** 当前线路 URL（与订阅入口不同时单独展示，避免重复） */
function activeLineUrlOf(sub: Subscription): string {
  const activeUrl = store.activeLine || store.enabled
  return activeUrl && activeUrl !== sub.url ? activeUrl : ''
}

/** 配置格式 → 友好文案 */
function formatLabel(format: string): string {
  switch (format) {
    case 'plain':
      return '明文 JSON'
    case 'base64-marker':
      return 'Base64 包装'
    case 'aes-cbc-2423':
      return 'AES-CBC 加密'
    case 'aes-ecb-pk':
      return 'AES-ECB 加密'
    default:
      return format || '未知格式'
  }
}

/** 当前启用线路摘要（标题下方副标题） */
const activeSummary = computed(() => {
  const sub = store.subscriptions.find((item) => isSubActive(item))
  const line = store.activeLineName || store.activeLine || store.enabled
  if (sub) {
    return line && line !== sub.name && line !== sub.url ? `${sub.name} · ${line}` : sub.name
  }
  return line || ''
})

/** 当前启用线路是否属于该订阅（单仓含自身；多仓含任一子线路 / sourceUrl 匹配） */
function isSubActive(sub: Subscription): boolean {
  if (store.enabled === sub.url) return true
  if (store.sourceUrl === sub.url) return true
  if (store.addressGroups[sub.url]?.lines.some((line) => line.url === store.enabled)) return true
  return store.loaded?.input === sub.url
}

/** 删除订阅：二次确认后才真正删除 */
async function onRemove(sub: Subscription) {
  try {
    await ElMessageBox.confirm(
      `删除订阅「${sub.name}」后，其下地址将不可用。确认删除？`,
      '删除订阅',
      { confirmButtonText: '删除', cancelButtonText: '取消', type: 'warning' },
    )
    await store.removeSubscription(sub.url)
  } catch {
    /* 用户取消，或删除失败（失败已由 store 提示） */
  }
}

/** 重新加载当前启用源（reload_enabled + 强制刷新） */
async function onReload() {
  if (reloading.value || !store.enabled) return
  reloading.value = true
  try {
    await store.reload(true)
  } finally {
    reloading.value = false
  }
}

/* ---------------- 当前线路的 jar 准备（按 jar 去重，转换缓存复用） ---------------- */

const prepareSnapshot = ref<JvmPrepareSnapshot | null>(null)
const preparing = ref(false)
let prepareTimer: number | undefined

/** 当前配置里的 jar 站点（type=3 且带 jar 字段） */
const jarSites = computed(() =>
  store.sites.filter((site) => site.type === 3 && (site.jar ?? '').trim() !== ''),
)
/** 按 jar 字段去重后的数量（后端用 JarSpec 缓存键去重，这里用于未准备时先给出预期值） */
const distinctJarCount = computed(
  () => new Set(jarSites.value.map((site) => (site.jar ?? '').trim())).size,
)

const prepareSites = computed(() => prepareSnapshot.value?.sites || jarSites.value.length)
const prepareTotal = computed(() => prepareSnapshot.value?.total || distinctJarCount.value)
/** 当前线路存在待准备 / 已记录的 jar 时显示 jar 准备块 */
const hasJarPrepare = computed(
  () => prepareTotal.value > 0 || (prepareSnapshot.value?.jars.length ?? 0) > 0,
)

const preparePercent = computed(() => {
  const snap = prepareSnapshot.value
  if (!snap || !snap.total) return 0
  return Math.min(100, Math.round((snap.finished / snap.total) * 100))
})

function formatMs(ms: number): string {
  if (!ms) return '0 ms'
  return ms < 1000 ? `${ms} ms` : `${(ms / 1000).toFixed(1)} s`
}

function stageText(it: JvmPrepareSnapshot['jars'][number]): string {
  if (it.done) {
    if (!it.ok) return '准备失败'
    return it.cached ? '已就绪（转换缓存复用）' : '已转换并预热'
  }
  switch (it.stage) {
    case 'pending':
      return '排队中'
    case 'download':
      return '下载 jar'
    case 'convert':
      return '转换 class（dex → jar）'
    case 'convert-cached':
      return '转换缓存命中'
    case 'warm':
      return '预热宿主（首次解密较慢）'
    case 'payload':
      return '安装加固壳载荷'
    default:
      return it.stage
  }
}

function stageIconName(it: JvmPrepareSnapshot['jars'][number]) {
  if (it.done) return it.ok ? 'check-circle' : 'close-circle'
  // 进行中的行统一用「刷新」图标旋转；下载 / 转换 / 预热等阶段由右侧文字说明。
  // 不要把下载、齿轮、播放、盒子这类语义图标旋转起来。
  if (prepareSnapshot.value?.running && it.stage !== 'pending') return 'refresh'
  return 'clock-circle'
}

function rowState(it: JvmPrepareSnapshot['jars'][number]): string {
  if (it.done) return it.ok ? 'is-ok' : 'is-error'
  if (prepareSnapshot.value?.running && it.stage !== 'pending') return 'is-running'
  return 'is-pending'
}

async function loadPrepareProgress() {
  if (api.demoMode || !store.enabled) return
  try {
    prepareSnapshot.value = await api.jvmPrepareProgress()
  } catch {
    // 进度是增强信息，失败不影响订阅管理
  }
}

/** 手动准备当前线路的 jar（与配置加载后的自动准备同一流程，幂等）。 */
async function onPrepare() {
  if (preparing.value || !store.enabled) return
  preparing.value = true
  try {
    await api.jvmPrepare()
    await loadPrepareProgress()
    const snap = prepareSnapshot.value
    const total = snap?.total ?? 0
    const ok = snap?.jars.filter((it) => it.ok).length ?? 0
    ui.notify(`jar 准备完成：${ok}/${total} 只（转换 ${snap?.converted ?? 0} · 复用 ${snap?.reused ?? 0}）`, 'success')
  } catch (e) {
    ui.notify('jar 准备失败：' + api.formatError(e), 'error')
  } finally {
    preparing.value = false
  }
}

/** 切换线路后：先清掉上一条线路的结果，等新线路的后台准备推进。 */
watch(
  () => store.activeLine,
  () => {
    prepareSnapshot.value = null
    void loadPrepareProgress()
  },
)

/** 直达设置页时由本组件兜底初始化（store.init 内部有 loading/initialized 幂等保护） */
onMounted(() => {
  if (!store.initialized && !store.loading) void store.init()
  void loadPrepareProgress()
  // 准备任务通常 10~60s：800ms 轮询能看清「下载 → 转换 → 预热 → 载荷」的推进。
  prepareTimer = window.setInterval(() => void loadPrepareProgress(), 800)
})

onUnmounted(() => {
  if (prepareTimer) window.clearInterval(prepareTimer)
})
</script>

<template>
  <section
    class="settings-section sub-section"
    aria-labelledby="settings-subscription"
  >
    <HintBar v-if="store.demoMode">
      浏览器演示模式：以下订阅与地址均为演示数据，不会读写本地配置。
    </HintBar>
    <HintBar
      v-if="store.error"
      variant="error"
    >订阅初始化失败：{{ store.error }}</HintBar>

    <header class="sub-header">
      <div class="sub-header__lead">
        <div class="sub-title-row">
          <h2
            id="settings-subscription"
            class="section-title"
          >
            订阅列表
          </h2>
          <span class="sub-count">{{ store.subscriptions.length }}</span>
        </div>
        <p
          class="sub-header__summary"
          :class="{ 'is-empty': !activeSummary }"
          :title="activeSummary || undefined"
        >
          {{ activeSummary ? `当前启用：${activeSummary}` : '尚未启用任何线路' }}
        </p>
      </div>
      <div class="sub-toolbar">
        <div class="refresh-control">
          <SolarIcon
            name="refresh"
            :size="14"
            aria-hidden="true"
          />
          <span class="refresh-label">定时刷新</span>
          <el-select
            :model-value="store.refreshMinutes"
            :disabled="api.demoMode || savingRefresh"
            class="refresh-select"
            aria-label="定时刷新间隔"
            @change="onRefreshChange"
          >
            <el-option
              v-for="option in REFRESH_OPTIONS"
              :key="option.value"
              :label="option.label"
              :value="option.value"
            />
          </el-select>
        </div>
        <span
          class="toolbar-sep"
          aria-hidden="true"
        />
        <el-button
          text
          :disabled="api.demoMode || importing"
          @click="onImport"
        >
          <template #icon><SolarIcon name="cloud-upload" /></template>
          导入订阅
        </el-button>
        <el-button
          text
          :disabled="api.demoMode || exporting || !store.subscriptions.length"
          @click="onExport"
        >
          <template #icon><SolarIcon name="download" /></template>
          导出订阅
        </el-button>
        <el-button
          type="primary"
          @click="openAdd"
        >
          <template #icon><SolarIcon name="add" /></template>
          添加订阅
        </el-button>
      </div>
    </header>

    <div
      v-if="!store.subscriptions.length && !store.loading"
      class="empty-hint"
    >
      <p class="empty-title">还没有订阅</p>
      <p class="empty-desc">点击右上角「添加订阅」，填写名称与订阅链接。</p>
    </div>
    <p
      v-else-if="store.loading && !store.subscriptions.length"
      class="loading-hint"
    >
      订阅数据加载中…
    </p>
    <ul
      v-else
      class="sub-list"
      aria-label="订阅列表"
    >
      <li
        v-for="sub in store.subscriptions"
        :key="sub.url"
        class="sub-card"
        :class="{ 'is-active': isSubActive(sub), 'is-open': isRowOpen(sub) }"
      >
        <div class="sub-card__head">
          <div
            class="sub-card__summary"
            role="button"
            tabindex="0"
            :aria-expanded="isRowOpen(sub)"
            :aria-label="isRowOpen(sub) ? `收起 ${sub.name}` : `展开 ${sub.name}`"
            @click="toggleRow(sub)"
            @keydown.enter.prevent="toggleRow(sub)"
            @keydown.space.prevent="toggleRow(sub)"
          >
            <span
              class="sub-icon"
              :class="{ 'is-active': isSubActive(sub) }"
              aria-hidden="true"
            >
              <SolarIcon
                :name="isMulti(sub) ? 'layers' : 'playlist'"
                :size="17"
              />
            </span>
            <span class="sub-info">
              <span class="sub-title-line">
                <span
                  class="sub-name ellipsis-1"
                  :title="sub.name"
                >{{ sub.name }}</span>
                <span
                  v-if="isSubActive(sub)"
                  class="sub-badge is-active"
                >当前启用</span>
                <span
                  v-if="subKindText(sub)"
                  class="sub-badge"
                >{{ subKindText(sub) }}</span>
              </span>
              <span class="sub-url-line">
                <SolarIcon
                  name="link-round"
                  :size="12"
                  aria-hidden="true"
                />
                <span
                  class="sub-url ellipsis-1"
                  :title="sub.url"
                >{{ sub.url }}</span>
              </span>
              <span
                v-if="isSubActive(sub) && activeLineNoLocal"
                class="line-warn"
              >
                当前线路没有本机可用站点，请切换其他线路
              </span>
            </span>
          </div>

          <div class="sub-actions">
            <el-button
              v-if="isSubActive(sub)"
              text
              size="small"
              :loading="reloading"
              :disabled="reloading"
              @click="onReload"
            >
              <template #icon><SolarIcon name="refresh" /></template>
              重新加载
            </el-button>
            <el-button
              v-if="!isMulti(sub) && !isSubActive(sub)"
              text
              size="small"
              :loading="enablingLine === sub.url"
              :disabled="!!enablingLine && enablingLine !== sub.url"
              @click="onEnableLine(sub, sub.url)"
            >
              <template #icon><SolarIcon name="refresh-circle" /></template>
              启用线路
            </el-button>
            <el-button
              text
              size="small"
              @click="openEdit(sub)"
            >
              <template #icon><SolarIcon name="file-pen" /></template>
              编辑
            </el-button>
            <el-button
              text
              size="small"
              class="sub-action-danger"
              @click="onRemove(sub)"
            >
              <template #icon><SolarIcon name="trash-bin-minimalistic" /></template>
              删除
            </el-button>
            <button
              type="button"
              class="row-toggle"
              :aria-expanded="isRowOpen(sub)"
              :aria-label="isRowOpen(sub) ? `收起 ${sub.name}` : `展开 ${sub.name}`"
              @click="toggleRow(sub)"
            >
              <SolarIcon
                name="alt-arrow-down"
                :size="16"
                :class="{ 'is-open': isRowOpen(sub) }"
              />
            </button>
          </div>
        </div>

        <div
          v-if="isRowOpen(sub)"
          class="sub-body"
        >
          <section
            v-if="isMulti(sub)"
            class="sub-block"
          >
            <header class="block-head">
              <h3 class="block-title">线路</h3>
              <span
                v-if="isMulti(sub)"
                class="block-hint"
              >
                {{ linesOf(sub).length }} 条线路 ·
                {{ isSubActive(sub) ? '点击切换' : '点击启用' }}
              </span>
            </header>

            <template v-if="isMulti(sub)">
              <p
                v-if="!linesOf(sub).length"
                class="block-empty"
              >
                该订阅暂无可用线路。
              </p>
              <el-scrollbar
                v-else
                class="line-scroll"
                max-height="320px"
              >
                <div
                  class="line-list"
                  role="radiogroup"
                  :aria-label="`${sub.name} 的线路列表`"
                >
                  <button
                    v-for="addr in linesOf(sub)"
                    :key="addr.url"
                    type="button"
                    role="radio"
                    :aria-checked="isLineActive(addr.url)"
                    class="line-row"
                    :class="{
                      'is-current': isLineActive(addr.url),
                      'is-enabling': enablingLine === addr.url,
                    }"
                    :disabled="!!enablingLine"
                    @click="onEnableLine(sub, addr.url)"
                  >
                    <span
                      class="line-marker"
                      aria-hidden="true"
                    >
                      <SolarIcon
                        v-if="enablingLine === addr.url"
                        name="refresh"
                        :size="14"
                        spin
                      />
                      <SolarIcon
                        v-else-if="isLineActive(addr.url)"
                        name="check-circle"
                        :size="16"
                      />
                      <span
                        v-else
                        class="line-marker-dot"
                      />
                    </span>
                    <span class="line-copy">
                      <span class="line-title-row">
                        <span
                          class="line-name ellipsis-1"
                          :title="addr.name || addr.url"
                        >{{ addr.name || addr.url }}</span>
                        <span
                          v-if="isLineActive(addr.url)"
                          class="line-current"
                        >当前线路</span>
                      </span>
                      <span
                        v-if="addr.name && addr.name !== addr.url"
                        class="line-url ellipsis-1"
                        :title="addr.url"
                      >{{ addr.url }}</span>
                    </span>
                    <span
                      class="line-stats"
                      :class="{
                        'is-warn': lineNoLocal(addr.url),
                        'is-muted': !store.lineStatsOf(addr.url),
                      }"
                    >{{ statsTextOf(addr.url) }}</span>
                  </button>
                </div>
              </el-scrollbar>
            </template>
          </section>

          <p
            v-if="!isMulti(sub) && !isSubActive(sub)"
            class="block-empty single-hint"
          >
            该订阅为单线路配置，启用后可查看当前线路与 jar 准备情况。
          </p>

          <div
            v-if="isSubActive(sub) && store.enabled"
            class="sub-status-row"
            :class="{ 'is-two-col': hasJarPrepare }"
          >
            <section class="sub-block">
              <header class="block-head">
                <h3 class="block-title">当前线路</h3>
                <span class="block-hint">{{ isMulti(sub) ? '多仓订阅' : '单线路订阅' }}</span>
              </header>
              <div class="detail-card">
                <dl class="detail-grid">
                  <div class="detail-item detail-item--wide">
                    <dt>线路</dt>
                    <dd>
                      <span class="detail-strong">{{ activeLineNameOf(sub) }}</span>
                      <span
                        v-if="activeLineUrlOf(sub)"
                        class="detail-sub ellipsis-1"
                        :title="activeLineUrlOf(sub)"
                      >{{ activeLineUrlOf(sub) }}</span>
                    </dd>
                  </div>
                  <div
                    v-if="store.format"
                    class="detail-item"
                  >
                    <dt>配置格式</dt>
                    <dd>
                      {{ formatLabel(store.format) }}
                      <span class="detail-muted">· {{ store.cacheHit ? '缓存命中' : '已联网拉取' }}</span>
                    </dd>
                  </div>
                  <div
                    v-if="activeStats.total"
                    class="detail-item"
                  >
                    <dt>可用站点</dt>
                    <dd class="stats-line">
                      <span class="stat-chip">本机 {{ activeStats.local }}</span>
                      <span
                        v-if="activeStats.python"
                        class="stat-chip"
                      >Python {{ activeStats.python }}</span>
                      <span
                        v-if="activeStats.unsupported"
                        class="stat-chip is-warn"
                      >未适配 {{ activeStats.unsupported }}</span>
                    </dd>
                  </div>
                  <div
                    v-if="store.sourceUrl && store.sourceUrl !== sub.url"
                    class="detail-item detail-item--wide"
                  >
                    <dt>来源</dt>
                    <dd class="detail-mono">{{ store.sourceUrl }}</dd>
                  </div>
                </dl>
              </div>
            </section>

            <section
              v-if="hasJarPrepare"
              class="sub-block"
              aria-labelledby="jar-prepare-title"
            >
              <header class="block-head">
                <h3
                  id="jar-prepare-title"
                  class="block-title"
                >
                  <SolarIcon
                    name="box"
                    :size="15"
                    aria-hidden="true"
                  />
                  jar 准备
                </h3>
                <el-button
                  text
                  size="small"
                  :loading="preparing"
                  @click="onPrepare"
                >
                  <template #icon><SolarIcon name="refresh-circle" /></template>
                  立即准备
                </el-button>
              </header>

              <div class="jar-card">
                <p class="jar-desc">
                  同一 jar 的站点共用一个宿主，内容相同的 jar 会复用转换缓存。
                </p>
                <div class="jar-summary-row">
                  <span class="jar-count">{{ prepareSites }} 个站点 · {{ prepareTotal }} 个 jar</span>
                  <span
                    class="jar-state"
                    :class="{ 'is-running': prepareSnapshot?.running }"
                  >
                    <template v-if="prepareSnapshot?.running">
                      准备中 {{ prepareSnapshot.finished }}/{{ prepareSnapshot.total }} ·
                      {{ formatMs(prepareSnapshot.elapsedMs) }}
                    </template>
                    <template v-else-if="prepareSnapshot?.total">
                      上次准备转换 {{ prepareSnapshot.converted }} · 复用 {{ prepareSnapshot.reused }} ·
                      {{ formatMs(prepareSnapshot.elapsedMs) }}
                    </template>
                    <template v-else>尚未准备</template>
                  </span>
                </div>

                <el-progress
                  v-if="prepareSnapshot?.running"
                  class="jar-prepare-bar"
                  :percentage="preparePercent"
                  :stroke-width="6"
                  :show-text="false"
                />

                <ul
                  v-if="prepareSnapshot?.jars.length"
                  class="jar-list"
                >
                  <li
                    v-for="it in prepareSnapshot.jars"
                    :key="it.jar"
                    class="jar-row"
                  >
                    <span
                      class="jar-row-icon"
                      :class="rowState(it)"
                    >
                      <SolarIcon
                        :name="stageIconName(it)"
                        :size="15"
                        :spin="!!prepareSnapshot.running && !it.done && it.stage !== 'pending'"
                        aria-hidden="true"
                      />
                    </span>
                    <span class="jar-row-body">
                      <span
                        class="jar-row-name ellipsis-1"
                        :title="it.jar"
                      >{{ it.jar }}</span>
                      <span class="jar-row-meta">
                        覆盖 {{ it.sites }} 站 · {{ stageText(it) }}
                        <template v-if="it.elapsedMs"> · {{ formatMs(it.elapsedMs) }}</template>
                        <template v-if="it.error"> · {{ it.error }}</template>
                      </span>
                    </span>
                  </li>
                </ul>
                <p
                  v-else-if="prepareTotal"
                  class="jar-empty"
                >
                  线路加载完成后会显示准备进度。
                </p>
                <p
                  v-if="prepareSnapshot?.error"
                  class="jar-empty is-error"
                >{{ prepareSnapshot.error }}</p>
              </div>
            </section>
          </div>
        </div>
      </li>
    </ul>

    <!-- 添加 / 编辑订阅（同一个对话框） -->
    <el-dialog
      :model-value="dialogOpen"
      :title="dialogTitle"
      class="dlg-md sub-dialog"
      append-to-body
      align-center
      @update:model-value="(visible: boolean) => !visible && closeDialog()"
    >
      <div class="edit-field">
        <label
          class="switch-label"
          for="sub-name-input"
        >订阅名称</label>
        <el-input
          id="sub-name-input"
          v-model="editName"
          maxlength="40"
          placeholder="例如：我的订阅"
          aria-label="订阅名称"
          @keyup.enter="onSubmitDialog"
        />
      </div>
      <div class="edit-field">
        <label
          class="switch-label"
          for="sub-url-input"
        >订阅链接</label>
        <el-input
          id="sub-url-input"
          v-model="editUrl"
          placeholder="https://example.com/config.json"
          aria-label="订阅链接"
          @keyup.enter="onSubmitDialog"
        />
        <p class="field-hint">需要完整的 http(s) 地址。</p>
      </div>
      <template #footer>
        <div class="edit-footer">
          <el-button @click="closeDialog">
            <template #icon><SolarIcon name="close" /></template>
            取消
          </el-button>
          <el-button
            type="primary"
            :loading="savingEdit"
            :disabled="!canSubmitDialog"
            @click="onSubmitDialog"
          >
            <template #icon><SolarIcon name="check-circle" /></template>
            {{ dialogMode === 'add' ? '添加' : '保存' }}
          </el-button>
        </div>
      </template>
    </el-dialog>
  </section>
</template>
<style scoped>
/* 订阅管理：标题区 + 订阅卡片列表 + 展开后的线路/当前线路/jar 准备分层 */
.sub-section {
  display: flex;
  flex-direction: column;
  gap: var(--space-3);
  min-width: 0;
}

.sub-header {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  flex-wrap: wrap;
  gap: var(--space-3);
}

.sub-header__lead {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}

.sub-title-row {
  display: flex;
  align-items: center;
  gap: var(--space-2);
  min-width: 0;
}

.sub-count {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-width: 20px;
  height: 20px;
  padding: 0 6px;
  border-radius: var(--radius-pill);
  background: var(--surface-inset);
  color: var(--text-muted);
  font-size: 11px;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
  line-height: 1;
}

.sub-header__summary {
  margin: 0;
  max-width: 520px;
  overflow: hidden;
  color: var(--text-muted);
  font-size: var(--fs-meta);
  line-height: 1.5;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.sub-header__summary.is-empty {
  color: var(--text-faint);
}

.sub-toolbar {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: var(--space-2);
}

.refresh-control {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  color: var(--text-muted);
  font-size: var(--fs-meta);
  white-space: nowrap;
}

.refresh-label {
  color: var(--text-muted);
}

.refresh-select {
  width: 118px;
}

.toolbar-sep {
  flex: none;
  width: 1px;
  height: 18px;
  background: var(--border-light);
}

/* 空 / 加载状态 */
.empty-hint {
  margin: 0;
  padding: var(--space-5) var(--space-4);
  border: 1px dashed var(--edge);
  border-radius: var(--radius-md);
  text-align: center;
}

.empty-title {
  margin: 0;
  color: var(--text-regular);
  font-size: var(--fs-body);
  font-weight: 500;
}

.empty-desc {
  margin: var(--space-1) 0 0;
  color: var(--text-muted);
  font-size: var(--fs-meta);
}

.loading-hint {
  margin: 0;
  color: var(--text-muted);
  font-size: var(--fs-meta);
}

/* 订阅卡片列表 */
.sub-list {
  display: flex;
  flex-direction: column;
  gap: 10px;
  margin: 0;
  padding: 0;
  list-style: none;
}

.sub-card {
  overflow: hidden;
  border: 1px solid var(--border-light);
  border-radius: var(--radius-md);
  background: var(--surface-card);
  transition:
    border-color 0.16s var(--ease),
    box-shadow 0.16s var(--ease),
    background-color 0.16s var(--ease);
}

.sub-card:hover {
  border-color: var(--edge, var(--border-light));
}

.sub-card.is-active {
  border-color: color-mix(in srgb, var(--accent) 24%, var(--border-light));
  background: var(--surface-card);
}

.sub-card.is-open {
  box-shadow: var(--shadow-1);
}

.sub-card__head {
  display: flex;
  align-items: center;
  gap: var(--space-2);
  padding: 10px 12px;
}

.sub-card__summary {
  display: flex;
  flex: 1;
  align-items: center;
  gap: 10px;
  min-width: 0;
  border-radius: var(--radius-sm);
  outline: none;
  cursor: pointer;
}

.sub-card__summary:focus-visible {
  box-shadow: var(--ring);
}

.sub-card__summary:hover .sub-name {
  color: var(--accent);
}

.sub-icon {
  display: grid;
  place-items: center;
  flex: none;
  width: 34px;
  height: 34px;
  border-radius: 10px;
  background: var(--surface-inset);
  color: var(--text-muted);
  transition:
    background-color 0.16s var(--ease),
    color 0.16s var(--ease);
}

.sub-icon.is-active {
  background: var(--accent-weak);
  color: var(--accent);
}

.sub-info {
  display: flex;
  flex: 1;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}

.sub-title-line {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
}

.sub-name {
  min-width: 0;
  color: var(--text);
  font-size: 14px;
  font-weight: 600;
  line-height: 1.4;
  transition: color 0.14s var(--ease);
}

.sub-badge {
  display: inline-flex;
  align-items: center;
  flex: none;
  gap: 4px;
  padding: 0 7px;
  border-radius: var(--radius-pill);
  background: var(--surface-inset);
  color: var(--text-muted);
  font-size: 11px;
  line-height: 18px;
  white-space: nowrap;
}

.sub-badge.is-active {
  background: var(--accent-weak);
  color: var(--accent);
  font-weight: 500;
}

.sub-badge.is-active::before {
  content: '';
  width: 5px;
  height: 5px;
  border-radius: 50%;
  background: currentColor;
}

.sub-url-line {
  display: flex;
  align-items: center;
  gap: 5px;
  min-width: 0;
  color: var(--text-faint);
  font-size: var(--fs-meta);
}

.sub-url {
  min-width: 0;
  color: var(--text-muted);
  line-height: 1.5;
}

.sub-actions {
  display: flex;
  align-items: center;
  flex: none;
  gap: 2px;
}

.sub-actions :deep(.el-button.is-text) {
  padding-left: var(--space-2);
  padding-right: var(--space-2);
}

.sub-action-danger {
  --el-button-text-color: var(--danger);
  --el-button-hover-link-text-color: var(--danger);
  --el-button-hover-bg-color: var(--danger-weak);
  --el-button-active-color: var(--danger);
  color: var(--danger);
}

.sub-actions .sub-action-danger:hover:not(:disabled) {
  color: var(--danger);
}

.row-toggle {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 28px;
  height: 28px;
  border: none;
  border-radius: var(--radius-md);
  background: transparent;
  color: var(--text-muted);
  cursor: pointer;
  transition:
    background-color 0.16s var(--ease),
    color 0.16s var(--ease);
}

.row-toggle:hover {
  background: var(--surface-2);
  color: var(--text);
}

.row-toggle:focus-visible {
  outline: none;
  box-shadow: var(--ring);
}

.row-toggle :deep(.solar-icon) {
  transition: transform 0.18s var(--ease);
}

.row-toggle :deep(.solar-icon.is-open) {
  transform: rotate(180deg);
}

.line-warn {
  display: inline-flex;
  align-self: flex-start;
  margin-top: 2px;
  padding: 1px 8px;
  border-radius: var(--radius-sm);
  background: var(--warning-weak);
  color: var(--warning);
  font-size: 11px;
  line-height: 1.6;
}

/* 展开后的内容区 */
.sub-body {
  display: flex;
  flex-direction: column;
  gap: var(--space-3);
  padding: var(--space-4) var(--space-3);
  border-top: 1px solid var(--border-lighter);
}

.sub-status-row {
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  gap: var(--space-4);
  align-items: start;
}

.sub-status-row.is-two-col {
  grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
}

.sub-block {
  display: flex;
  flex-direction: column;
  gap: var(--space-2);
  min-width: 0;
}

.block-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--space-2);
  min-height: 22px;
}

.block-title {
  display: flex;
  align-items: center;
  gap: 6px;
  margin: 0;
  color: var(--text-regular);
  font-size: var(--fs-meta);
  font-weight: 600;
  letter-spacing: 0.02em;
  line-height: 1.5;
}

.block-hint {
  min-width: 0;
  overflow: hidden;
  color: var(--text-muted);
  font-size: 11px;
  line-height: 1.5;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.block-empty {
  margin: 0;
  padding: 10px 12px;
  border: 1px dashed var(--border);
  border-radius: var(--radius-md);
  color: var(--text-muted);
  font-size: var(--fs-meta);
  line-height: 1.6;
}

/* 多仓线路列表：重置 .vbox-panel 全局 scrollbar 的负边距补偿，保证与下方内容左右对齐 */
.sub-body .line-scroll {
  margin-left: 0;
  margin-right: 0;
  padding: 0;
  border: 1px solid var(--border-lighter);
  border-radius: var(--radius-md);
  background: transparent;
}

.sub-body .line-scroll :deep(.el-scrollbar__wrap) {
  margin-left: 0;
  margin-right: 0;
  padding: 4px;
  box-sizing: border-box;
}

.line-list {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.line-row {
  display: flex;
  align-items: center;
  gap: 10px;
  width: 100%;
  min-width: 0;
  padding: 8px 10px;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: inherit;
  font: inherit;
  text-align: left;
  cursor: pointer;
  transition:
    background-color 0.14s var(--ease),
    opacity 0.14s var(--ease);
}

.line-row:hover:not(:disabled) {
  background: var(--surface-2);
}

.line-row:focus-visible {
  outline: none;
  box-shadow: var(--ring);
}

.line-row.is-current {
  background: var(--accent-weak);
}

.line-row.is-current:hover:not(:disabled) {
  background: var(--accent-weak-hover);
}

.line-row:disabled {
  cursor: default;
  opacity: 0.72;
}

.line-row.is-enabling {
  opacity: 1;
}

.line-marker {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex: none;
  width: 18px;
  height: 18px;
  color: var(--text-faint);
}

.line-row.is-current .line-marker {
  color: var(--accent);
}

.line-marker-dot {
  box-sizing: border-box;
  width: 14px;
  height: 14px;
  border: 1.5px solid var(--edge-strong);
  border-radius: 50%;
  transition: border-color 0.14s var(--ease);
}

.line-row:hover .line-marker-dot {
  border-color: var(--accent);
}

.line-copy {
  display: flex;
  flex: 1;
  flex-direction: column;
  gap: 1px;
  min-width: 0;
}

.line-title-row {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
}

.line-name {
  min-width: 0;
  color: var(--text);
  font-size: var(--fs-body);
  font-weight: 500;
  line-height: 1.4;
}

.line-row.is-current .line-name {
  color: var(--accent);
  font-weight: 600;
}

.line-current {
  flex: none;
  padding: 0 6px;
  border-radius: var(--radius-pill);
  background: color-mix(in srgb, var(--accent) 14%, transparent);
  color: var(--accent);
  font-size: 10px;
  font-weight: 500;
  line-height: 17px;
  white-space: nowrap;
}

.line-url {
  color: var(--text-muted);
  font-size: 11px;
  line-height: 1.4;
}

.line-stats {
  flex: none;
  max-width: 46%;
  overflow: hidden;
  color: var(--text-muted);
  font-size: 11px;
  line-height: 1.4;
  text-align: right;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.line-stats.is-muted {
  color: var(--text-faint);
}

.line-stats.is-warn {
  color: var(--warning);
}

/* 当前线路详情 */
.detail-card {
  padding: 12px 14px;
  border: 1px solid var(--border-lighter);
  border-radius: var(--radius-md);
  background: transparent;
}

.detail-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(150px, 1fr));
  gap: 12px 18px;
  margin: 0;
}

.detail-item {
  display: flex;
  flex-direction: column;
  gap: 3px;
  min-width: 0;
}

.detail-item--wide {
  grid-column: 1 / -1;
}

.detail-item dt {
  margin: 0;
  color: var(--text-muted);
  font-size: 11px;
  line-height: 1.4;
}

.detail-item dd {
  margin: 0;
  min-width: 0;
  color: var(--text-regular);
  font-size: var(--fs-body);
  line-height: 1.5;
  overflow-wrap: anywhere;
}

.detail-strong {
  color: var(--text);
  font-weight: 600;
}

.detail-sub {
  display: block;
  max-width: 100%;
  margin-top: 1px;
  color: var(--text-muted);
  font-family: var(--font-mono);
  font-size: 11px;
}

.detail-muted {
  color: var(--text-muted);
  font-size: 11px;
}

.detail-mono {
  color: var(--text-muted);
  font-family: var(--font-mono);
  font-size: 11px;
  word-break: break-all;
}

.stats-line {
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
}

.stat-chip {
  display: inline-flex;
  align-items: center;
  padding: 1px 7px;
  border: 1px solid var(--border-lighter);
  border-radius: var(--radius-pill);
  background: var(--surface-card);
  color: var(--text-regular);
  font-size: 11px;
  line-height: 18px;
  white-space: nowrap;
}

.stat-chip.is-warn {
  border-color: color-mix(in srgb, var(--warning) 28%, var(--border-lighter));
  color: var(--warning);
}

/* jar 准备 */
.jar-card {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 12px 14px;
  border: 1px solid var(--border-lighter);
  border-radius: var(--radius-md);
  background: transparent;
}

.jar-desc {
  margin: 0;
  color: var(--text-muted);
  font-size: 11px;
  line-height: 1.6;
}

.jar-summary-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  flex-wrap: wrap;
  gap: 4px 12px;
  padding-top: 8px;
  border-top: 1px solid var(--border-lighter);
  color: var(--text-muted);
  font-size: 11px;
  line-height: 1.5;
}

.jar-count {
  color: var(--text-regular);
  font-weight: 500;
}

.jar-state {
  margin-left: auto;
  font-variant-numeric: tabular-nums;
}

.jar-state.is-running {
  color: var(--accent);
}

.jar-prepare-bar {
  margin: 0;
}

.jar-list {
  display: flex;
  flex-direction: column;
  gap: 2px;
  margin: 0;
  padding: 0;
  list-style: none;
}

.jar-row {
  display: flex;
  align-items: flex-start;
  gap: var(--space-2);
  min-width: 0;
  padding: 5px 0;
}

.jar-row-icon {
  display: inline-flex;
  flex: 0 0 auto;
  margin-top: 2px;
  color: var(--text-muted);
}

.jar-row-icon.is-running {
  color: var(--accent);
}

.jar-row-icon.is-ok {
  color: var(--success);
}

.jar-row-icon.is-error {
  color: var(--danger);
}

.jar-row-body {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}

.jar-row-name {
  color: var(--text);
  font-size: var(--fs-meta);
}

.jar-row-meta {
  color: var(--text-muted);
  font-size: 11px;
  line-height: 1.5;
}

.jar-empty {
  margin: 0;
  color: var(--text-muted);
  font-size: 11px;
  line-height: 1.5;
}

.jar-empty.is-error {
  color: var(--danger);
}

/* 添加 / 编辑订阅弹窗 */
.edit-field {
  display: flex;
  flex-direction: column;
  gap: var(--space-2);
  margin-bottom: var(--space-4);
}

.edit-field .switch-label {
  font-size: var(--fs-meta);
  color: var(--text-muted);
}

.edit-field .field-hint {
  margin: 0;
}

.edit-footer {
  display: flex;
  justify-content: flex-end;
  gap: var(--space-2);
}

/* 弹窗被 teleport 到 body，设置页的输入框样式够不到，这里单独补一层 */
:global(.sub-dialog .el-input__wrapper) {
  background-color: var(--surface);
  box-shadow: 0 0 0 1px var(--edge-strong) inset !important;
  transition: box-shadow 0.16s var(--ease);
}

:global(.sub-dialog .el-input__wrapper:hover) {
  box-shadow: 0 0 0 1px var(--accent) inset !important;
}

:global(.sub-dialog .el-input__wrapper.is-focus) {
  box-shadow: 0 0 0 1px var(--accent) inset, var(--ring) !important;
}

@media (max-width: 900px) {
  .sub-status-row.is-two-col {
    grid-template-columns: minmax(0, 1fr);
  }
}

@media (max-width: 720px) {
  .sub-toolbar {
    width: 100%;
  }

  .toolbar-sep {
    display: none;
  }

  .line-stats {
    display: none;
  }

  .sub-badge:not(.is-active) {
    display: none;
  }
}

@media (prefers-reduced-motion: reduce) {
  .sub-card,
  .sub-card__summary,
  .sub-icon,
  .row-toggle,
  .line-row,
  .line-marker-dot {
    transition: none;
  }
}
</style>
