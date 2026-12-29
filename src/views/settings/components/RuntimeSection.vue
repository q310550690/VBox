<!-- 设置页 · 运行时：Python / JRE / Node / FFmpeg，支持随包内置或在线安装 -->
<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue'
import { useRoute } from 'vue-router'
import { ElMessageBox } from 'element-plus'
import SolarIcon from '@/components/SolarIcon.vue'
import HintBar from '@/components/HintBar.vue'
import * as api from '@/api'
import { useUiStore } from '@/store/ui'
import { useRuntimeStore } from '@/store/runtime'
import PythonSection from './PythonSection.vue'
import JvmSection from './JvmSection.vue'
import NodeSection from './NodeSection.vue'
import FfmpegSection from './FfmpegSection.vue'
import type {
  FfmpegStatus,
  JvmStatus,
  NodeStatus,
  PythonStatus,
  RuntimeId,
} from '@/types'

type RuntimeKey = RuntimeId

interface RuntimeRow {
  key: RuntimeKey
  label: string
  summary: string
  description: string
  ready: boolean | null
  source: string
  sourceText: string
  managed: boolean
  bundled: boolean
  canInstall: boolean
  downloadSize: number
  provisioning: boolean
  progressPhase: string
  progressMessage: string
  progressPercent: number
  cta: string
}

const route = useRoute()
const ui = useUiStore()
const runtimeStore = useRuntimeStore()

const python = ref<PythonStatus | null>(null)
const jvm = ref<JvmStatus | null>(null)
const node = ref<NodeStatus | null>(null)
const ffmpeg = ref<FfmpegStatus | null>(null)
const loading = ref(false)
const openKey = ref<RuntimeKey | null>(null)
const mountedKeys = ref<RuntimeKey[]>([])
const detailVersion = ref(0)

const SOURCE_LABEL: Record<string, string> = {
  bundled: '随包内置',
  managed: '已安装',
  system: '系统环境',
  missing: '未安装',
}

function isRuntimeKey(value: unknown): value is RuntimeKey {
  return value === 'python' || value === 'node' || value === 'jvm' || value === 'ffmpeg'
}

function toggle(key: RuntimeKey) {
  if (openKey.value === key) {
    openKey.value = null
    return
  }
  openKey.value = key
  if (!mountedKeys.value.includes(key)) mountedKeys.value = [...mountedKeys.value, key]
}

function tone(ready: boolean | null): string {
  if (ready === null) return 'is-idle'
  return ready ? 'is-ok' : 'is-bad'
}

function formatSize(bytes: number): string {
  if (!bytes || bytes <= 0) return ''
  return `${(bytes / 1_048_576).toFixed(1)} MB`
}

function progressPercentOf(key: RuntimeKey): number {
  const p = runtimeStore.progress[key]
  if (!p) return 0
  if (p.phase === 'done') return 100
  if (p.phase === 'verify' || p.phase === 'extract') return 99
  if (!p.total || p.total <= 0) return 0
  return Math.min(99, Math.round((p.downloaded / p.total) * 100))
}

const rows = computed<RuntimeRow[]>(() => {
  const catalog = runtimeStore.items
  const build = (
    key: RuntimeKey,
    fallbackLabel: string,
    fallbackSummary: string,
    fallbackReady: boolean | null,
    fallbackCta: string,
  ): RuntimeRow => {
    const item = catalog.find((entry) => entry.id === key)
    const p = runtimeStore.progress[key]
    const provisioning = runtimeStore.isProvisioning(key)
    if (item) {
      const phase = p?.phase ?? ''
      const canInstall = item.canInstall && !item.bundled
      return {
        key,
        label: item.label || fallbackLabel,
        summary: item.summary || fallbackSummary,
        description: item.description || '',
        ready: item.available,
        source: item.source,
        sourceText: SOURCE_LABEL[item.source] ?? item.source,
        managed: item.managed,
        bundled: item.bundled,
        canInstall,
        downloadSize: item.downloadSize,
        provisioning,
        progressPhase: phase,
        progressMessage: p?.message ?? '',
        progressPercent: progressPercentOf(key),
        cta: item.available ? '配置' : canInstall ? '下载' : '查看',
      }
    }
    return {
      key,
      label: fallbackLabel,
      summary: fallbackSummary,
      description: '',
      ready: fallbackReady,
      source: fallbackReady === null ? 'unknown' : fallbackReady ? 'system' : 'missing',
      sourceText: fallbackReady === null ? '未检测' : fallbackReady ? '可用' : '未安装',
      managed: false,
      bundled: false,
      canInstall: false,
      downloadSize: 0,
      provisioning,
      progressPhase: p?.phase ?? '',
      progressMessage: p?.message ?? '',
      progressPercent: progressPercentOf(key),
      cta: fallbackCta,
    }
  }

  return [
    build(
      'python',
      'Python',
      '执行 .py 蜘蛛脚本',
      python.value ? python.value.available : null,
      python.value && !python.value.available ? '修复方法' : '配置',
    ),
    build(
      'jvm',
      'JRE',
      '运行 jar 蜘蛛（兼容层）',
      jvm.value ? jvm.value.available : null,
      jvm.value && !jvm.value.available ? '修复方法' : '配置',
    ),
    build(
      'node',
      'Node.js',
      '运行 drpy 规则',
      node.value ? node.value.available : null,
      node.value && !node.value.available ? '修复方法' : '配置',
    ),
    build(
      'ffmpeg',
      'FFmpeg',
      'AES 解密与音轨合并',
      ffmpeg.value ? ffmpeg.value.available : null,
      ffmpeg.value && !ffmpeg.value.available ? '修复方法' : '配置',
    ),
  ]
})

async function loadStatuses() {
  const [p, j, n, f] = await Promise.allSettled([
    api.pythonStatus(),
    api.jvmStatus(),
    api.nodeStatus(),
    api.ffmpegStatus(),
  ])
  if (p.status === 'fulfilled') python.value = p.value
  if (j.status === 'fulfilled') jvm.value = j.value
  if (n.status === 'fulfilled') node.value = n.value
  if (f.status === 'fulfilled') ffmpeg.value = f.value
}

async function refreshData() {
  await runtimeStore.load()
  // 旧后端或目录异常时退回逐项状态探测，保证页面仍能展示状态。
  if (!runtimeStore.items.length) await loadStatuses()
}

async function load() {
  if (api.demoMode || loading.value) return
  loading.value = true
  try {
    await refreshData()
  } finally {
    loading.value = false
  }
}

async function reload(remount = false) {
  if (api.demoMode || loading.value) return
  if (remount) mountedKeys.value = []
  loading.value = true
  try {
    await refreshData()
  } finally {
    loading.value = false
  }
  if (remount) detailVersion.value += 1
  if (remount && openKey.value) {
    mountedKeys.value = [openKey.value]
  }
}

async function install(key: RuntimeKey) {
  const label = rows.value.find((row) => row.key === key)?.label ?? key
  try {
    await runtimeStore.install(key)
    ui.notify(`${label} 运行时已安装`, 'success')
    await reload(true)
  } catch (error) {
    ui.notify(`${label} 安装失败：${api.formatError(error)}`, 'error')
  }
}

async function uninstall(key: RuntimeKey) {
  const row = rows.value.find((entry) => entry.key === key)
  const label = row?.label ?? key
  try {
    await ElMessageBox.confirm(
      `卸载 ${label} 运行时后，需要它的订阅站点将无法使用，可随时重新下载。`,
      `卸载 ${label}`,
      { confirmButtonText: '卸载', cancelButtonText: '取消', type: 'warning' },
    )
  } catch {
    return
  }
  try {
    await runtimeStore.uninstall(key)
    ui.notify(`${label} 运行时已卸载`, 'success')
    await reload(true)
  } catch (error) {
    ui.notify(`${label} 卸载失败：` + api.formatError(error), 'error')
  }
}

async function openRuntimeFromQuery() {
  const raw = route.query.runtime
  if (!isRuntimeKey(raw)) return
  openKey.value = raw
  if (!mountedKeys.value.includes(raw)) mountedKeys.value = [...mountedKeys.value, raw]
  await nextTick()
  document.getElementById(`runtime-${raw}`)?.scrollIntoView({ block: 'nearest' })
}

onMounted(async () => {
  await runtimeStore.ensureListener()
  await load()
  await openRuntimeFromQuery()
})

watch(() => route.query.runtime, () => {
  void openRuntimeFromQuery()
})

onUnmounted(() => {
  // 事件监听由 store 统一持有，多个页面共享
})
</script>

<template>
  <section class="settings-section runtime-section" aria-labelledby="settings-runtime">
    <header class="section-head">
      <div class="section-head-text">
        <div class="section-heading">
          <h2 id="settings-runtime" class="section-title">运行时</h2>
          <el-popover
            placement="bottom-start"
            :width="380"
            trigger="click"
            popper-class="settings-help-popover"
          >
            <template #reference>
              <button
                type="button"
                class="help-button"
                aria-label="运行时说明"
              >
                <SolarIcon name="info-circle" :size="16" />
              </button>
            </template>
            <div class="help-content">
              <p>VBox 的脚本与媒体能力依赖这四类运行时：Python 执行 .py 蜘蛛，JRE / JVM 运行 jar 蜘蛛，Node.js 执行 drpy 规则，FFmpeg 负责 SAMPLE-AES 解密、音轨合并与兜底保存。</p>
              <p>全量安装包会随包内置；极简安装包可按需在线下载，安装后无需重启应用。只使用抖音、红果、人人等应用插件时，不需要安装这些运行时。</p>
            </div>
          </el-popover>
        </div>
      </div>
      <el-button
        text
        size="small"
        :loading="loading"
        :disabled="api.demoMode"
        @click="reload()"
      >
        <template #icon><SolarIcon name="refresh" /></template>
        重新检测
      </el-button>
    </header>

    <HintBar v-if="api.demoMode">
      浏览器预览模式：运行时检测不可用；桌面端（Tauri）才会真正探测本机环境。
    </HintBar>

    <div class="runtime-list">
      <div
        v-for="row in rows"
        :key="row.key"
        class="runtime-row"
        :class="{ 'is-provisioning': row.provisioning }"
      >
        <div class="runtime-row__head">
          <button
            type="button"
            class="runtime-row__toggle"
            :aria-expanded="openKey === row.key"
            :aria-controls="`runtime-${row.key}`"
            @click="toggle(row.key)"
          >
            <span
              class="runtime-dot"
              :class="tone(row.ready)"
              aria-hidden="true"
            />
            <span class="runtime-row__main">
              <span class="runtime-row__title">
                {{ row.label }}
                <span
                  v-if="row.sourceText"
                  class="runtime-row__source"
                  :class="`is-${row.source}`"
                >{{ row.sourceText }}</span>
              </span>
              <span class="runtime-row__summary">{{ row.summary }}</span>
            </span>
            <span class="runtime-row__cta">{{ row.cta }}</span>
            <SolarIcon
              name="alt-arrow-down"
              :size="16"
              class="runtime-row__chevron"
              :class="{ open: openKey === row.key }"
            />
          </button>

          <div class="runtime-row__actions">
            <el-button
              v-if="row.canInstall && !row.ready"
              type="primary"
              size="small"
              :loading="row.provisioning"
              :disabled="row.provisioning || api.demoMode"
              @click="install(row.key)"
            >
              <template #icon><SolarIcon name="download" /></template>
              {{ row.provisioning ? '安装中…' : '下载并安装' }}
              <template v-if="row.downloadSize && !row.provisioning">
                （{{ formatSize(row.downloadSize) }}）
              </template>
            </el-button>
            <el-button
              v-if="row.managed"
              text
              size="small"
              :disabled="row.provisioning || api.demoMode"
              @click="uninstall(row.key)"
            >
              卸载
            </el-button>
          </div>
        </div>

        <div
          v-if="row.provisioning || (row.progressPhase === 'error' && !row.ready)"
          class="runtime-progress"
        >
          <el-progress
            :percentage="row.progressPhase === 'error' ? 0 : row.progressPercent"
            :status="row.progressPhase === 'error' ? 'exception' : undefined"
            :stroke-width="6"
            :show-text="false"
          />
          <p class="runtime-progress__text">
            {{ row.progressMessage || '正在准备下载…' }}
          </p>
        </div>

        <div
          v-if="mountedKeys.includes(row.key)"
          v-show="openKey === row.key"
          :id="`runtime-${row.key}`"
          class="runtime-row__detail"
          role="region"
          :aria-label="`${row.label} 详情`"
        >
          <PythonSection
            v-if="row.key === 'python'"
            :key="`python-${detailVersion}`"
            @changed="reload()"
          />
          <JvmSection
            v-else-if="row.key === 'jvm'"
            :key="`jvm-${detailVersion}`"
            @changed="reload()"
          />
          <NodeSection
            v-else-if="row.key === 'node'"
            :key="`node-${detailVersion}`"
            @changed="reload()"
          />
          <FfmpegSection v-else :key="`ffmpeg-${detailVersion}`" @changed="reload()" />
        </div>
      </div>
    </div>
  </section>
</template>

<style scoped>
/* 保留：运行时详情插槽头部样式 */
.runtime-row {
  border-bottom: 1px solid var(--border-lighter);
}

.runtime-row:last-child {
  border-bottom: 0;
}

.runtime-row__head {
  display: flex;
  align-items: center;
  gap: var(--space-2);
}

.runtime-row__toggle {
  display: flex;
  flex: 1;
  align-items: center;
  gap: var(--space-3);
  min-width: 0;
  padding: var(--space-3) 0;
  border: 0;
  background: transparent;
  color: inherit;
  text-align: left;
  cursor: pointer;
}

.runtime-row__toggle:hover .runtime-row__title,
.runtime-row__toggle:focus-visible .runtime-row__title {
  color: var(--accent);
}

.runtime-row__toggle:focus-visible {
  outline: 2px solid var(--accent);
  outline-offset: -2px;
  border-radius: var(--radius-sm);
}

.runtime-row__actions {
  display: inline-flex;
  flex: none;
  align-items: center;
  gap: var(--space-2);
}

.runtime-dot {
  flex: none;
  width: 8px;
  height: 8px;
  border-radius: 50%;
  background: var(--text-faint);
}

.runtime-dot.is-ok {
  background: var(--el-color-success);
}

.runtime-dot.is-bad {
  background: var(--el-color-warning);
}

.runtime-row__main {
  display: flex;
  flex: 1;
  min-width: 0;
  flex-direction: column;
  gap: 2px;
}

.runtime-row__title {
  display: flex;
  align-items: center;
  gap: var(--space-2);
  font-size: 14px;
  font-weight: 600;
  color: var(--text-strong);
}

.runtime-row__source {
  padding: 0 6px;
  border-radius: var(--radius-pill);
  background: var(--surface-inset);
  color: var(--text-muted);
  font-size: 11px;
  font-weight: 500;
  line-height: 18px;
}

.runtime-row__source.is-bundled,
.runtime-row__source.is-managed {
  background: var(--accent-weak);
  color: var(--accent);
}

.runtime-row__summary {
  font-size: 13px;
  color: var(--text-muted);
}

.runtime-row__cta {
  flex: none;
  font-size: 13px;
  color: var(--accent);
}

.runtime-row__chevron {
  flex: none;
  color: var(--text-muted);
  transition: transform 0.18s ease;
}

.runtime-row__chevron.open {
  transform: rotate(180deg);
}

.runtime-progress {
  padding: 0 0 var(--space-3) 20px;
}

.runtime-progress__text {
  margin: 4px 0 0;
  font-size: 12px;
  color: var(--text-muted);
  word-break: break-word;
}

.runtime-row__detail {
  padding: 0 0 var(--space-4);
  border-top: 1px solid var(--border-lighter);
}

.runtime-row__detail :deep(.section-head) {
  display: none;
}

.runtime-row__detail :deep(.settings-section) {
  padding-top: 0;
}
</style>
