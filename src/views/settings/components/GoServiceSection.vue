<!-- 设置页 · Go 兼容服务：桌面替代 jar 内 GoManager/MyProxy 的本地 proxyurl 服务 -->
<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import SolarIcon from '@/components/SolarIcon.vue'
import HintBar from '@/components/HintBar.vue'
import * as api from '@/api'
import { useUiStore } from '@/store/ui'
import type { GoServiceStatus } from '@/types'

const ui = useUiStore()

const status = ref<GoServiceStatus | null>(null)
const loading = ref(false)
const saving = ref(false)
const portInput = ref(2626)
const error = ref('')

const enabled = computed(() => status.value?.enabled ?? false)
const running = computed(() => status.value?.running ?? false)

const statusText = computed(() => {
  if (!status.value) return '未检测'
  if (!status.value.enabled) return '已停用（不监听端口）'
  if (!status.value.running) return '已启用但未监听（看下方错误）'
  return `监听中 · ${status.value.endpoint}`
})

const uptimeText = computed(() => {
  const secs = status.value?.uptimeSecs ?? 0
  if (!secs) return '—'
  if (secs < 60) return `${secs}s`
  if (secs < 3600) return `${Math.floor(secs / 60)}m ${secs % 60}s`
  return `${Math.floor(secs / 3600)}h ${Math.floor((secs % 3600) / 60)}m`
})

const canSavePort = computed(
  () => (status.value?.minPort ?? 1024) <= portInput.value && portInput.value <= (status.value?.maxPort ?? 65535),
)

async function load() {
  if (api.demoMode) return
  loading.value = true
  error.value = ''
  try {
    status.value = await api.goServiceStatus()
    portInput.value = status.value.preferredPort || status.value.port || 2626
  } catch (e) {
    error.value = api.formatError(e)
  } finally {
    loading.value = false
  }
}

async function toggle(next: boolean) {
  if (api.demoMode) return
  saving.value = true
  error.value = ''
  try {
    status.value = await api.goServiceSetEnabled(next)
    ui.notify(next ? 'Go 兼容服务已启用' : 'Go 兼容服务已停用', 'success')
  } catch (e) {
    error.value = api.formatError(e)
    ui.notify('切换 Go 兼容服务失败：' + error.value, 'error')
  } finally {
    saving.value = false
  }
}

async function savePort() {
  if (api.demoMode || !canSavePort.value) return
  saving.value = true
  error.value = ''
  try {
    status.value = await api.goServiceSetPort(portInput.value)
    ui.notify(`Go 兼容服务端口已设为 ${status.value.port}`, 'success')
  } catch (e) {
    error.value = api.formatError(e)
    ui.notify('设置端口失败：' + error.value, 'error')
  } finally {
    saving.value = false
  }
}

async function restart() {
  if (api.demoMode) return
  saving.value = true
  error.value = ''
  try {
    status.value = await api.goServiceRestart()
    ui.notify('Go 兼容服务已重启', 'success')
  } catch (e) {
    error.value = api.formatError(e)
    ui.notify('重启失败：' + error.value, 'error')
  } finally {
    saving.value = false
  }
}

onMounted(() => {
  void load()
})
</script>

<template>
  <section class="settings-section" aria-labelledby="settings-go-service">
    <header class="section-head">
      <h2 id="settings-go-service" class="section-title">Go 兼容服务</h2>
      <p class="section-desc">
        部分 jar 站点的播放地址是 <code>http://127.0.0.1:2626/proxyurl/&lt;token&gt;</code>，由 jar 自带的
        GoManager/MyProxy 提供。桌面端没有 Go 运行时（ARM32 的 Go 库也无法用模拟器执行），所以 VBox
        内置了等价的本地服务：把 <code>/proxyurl/&lt;token&gt;</code> 跳转到真实媒体地址，并兼容
        <code>/stop</code>、<code>/start</code> 控制端点。无需安装 Go 工具链。
      </p>
    </header>

    <HintBar v-if="api.demoMode">
      浏览器演示模式：Go 兼容服务不可用；桌面端（Tauri）才会真正监听本地端口。
    </HintBar>

    <div class="go-status" :class="{ ok: enabled && running, bad: status && (!enabled || !running) }">
      <span class="status-dot" />
      <div class="status-text">
        <strong>{{ statusText }}</strong>
        <span v-if="status" class="status-label">
          实现：{{ status.implementationLabel }}（{{ status.installed ? '可用' : '不可用' }}）
        </span>
        <span v-if="status" class="status-label">
          请求：{{ status.requests }} 次 · 运行 {{ uptimeText }}
        </span>
        <span v-if="status?.lastTarget" class="status-label">最近跳转：{{ status.lastTarget }}</span>
        <span v-if="status?.lastError" class="status-label go-error">最近错误：{{ status.lastError }}</span>
      </div>
      <el-button text :loading="loading" @click="load">
        <template #icon><SolarIcon name="refresh" /></template>
        刷新状态
      </el-button>
    </div>

    <div class="go-controls">
      <label class="go-toggle">
        <el-switch
          :model-value="enabled"
          :loading="saving"
          :disabled="api.demoMode || loading"
          @update:model-value="(v: string | number | boolean) => toggle(Boolean(v))"
        />
        <span>启用（随应用启动自动监听）</span>
      </label>

      <div class="go-port">
        <span class="go-port-label">端口</span>
        <el-input-number
          v-model="portInput"
          :min="status?.minPort ?? 1024"
          :max="status?.maxPort ?? 65535"
          :step="1"
          step-strictly
          controls-position="right"
          :disabled="api.demoMode || loading || !enabled"
        />
        <el-button type="primary" :loading="saving" :disabled="api.demoMode || !enabled || !canSavePort" @click="savePort">
          应用端口
        </el-button>
        <el-button :loading="saving" :disabled="api.demoMode || !enabled" @click="restart">重启服务</el-button>
      </div>
    </div>

    <HintBar v-if="error" variant="error">{{ error }}</HintBar>

    <ul v-if="status?.limitations?.length" class="go-limits">
      <li v-for="line in status.limitations" :key="line">{{ line }}</li>
    </ul>
    <p v-if="status?.note" class="go-note">{{ status.note }}</p>
  </section>
</template>

<style scoped>
.go-status {
  display: flex;
  align-items: flex-start;
  gap: var(--space-2);
  padding: 6px 0 6px var(--space-3);
  margin: var(--space-3) 0;
  border: 0;
  border-left: 2px solid var(--border);
  border-radius: 0;
  background: transparent;
}

.go-status.ok {
  border-color: var(--el-color-success);
}

.go-status.bad {
  border-color: var(--el-color-warning);
}

.status-dot {
  flex: none;
  width: 8px;
  height: 8px;
  margin-top: 6px;
  border-radius: 50%;
  background: var(--text-faint);
}

.go-status.ok .status-dot {
  background: var(--el-color-success);
}

.go-status.bad .status-dot {
  background: var(--el-color-warning);
}

.status-text {
  display: flex;
  flex: 1;
  flex-direction: column;
  gap: 3px;
  min-width: 0;
  font-size: 12px;
  line-height: 1.6;
}

.status-label {
  color: var(--el-text-color-regular);
  word-break: break-all;
}

.go-error {
  color: var(--el-color-danger);
}

.go-controls {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: var(--space-4);
  margin: var(--space-3) 0;
}

.go-toggle {
  display: inline-flex;
  align-items: center;
  gap: var(--space-2);
  color: var(--el-text-color-regular);
  font-size: 13px;
}

.go-port {
  display: inline-flex;
  flex-wrap: wrap;
  align-items: center;
  gap: var(--space-2);
}

.go-port-label {
  color: var(--el-text-color-regular);
  font-size: 13px;
}

.go-limits {
  margin: var(--space-2) 0 0;
  padding-left: 18px;
  color: var(--el-text-color-regular);
  font-size: 12px;
  line-height: 1.9;
}

.go-note {
  margin: var(--space-2) 0 0;
  color: var(--el-text-color-secondary);
  font-size: 12px;
  line-height: 1.7;
}
</style>
