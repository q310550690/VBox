<!-- 设置页 · 关于分区：版本 / 技术栈 / 自动更新 / 不内置任何源 -->
<script setup lang="ts">
import { computed, onMounted } from 'vue'
import SolarIcon from '@/components/SolarIcon.vue'
import HintBar from '@/components/HintBar.vue'
import { useConfigStore } from '@/store/config'
import { useUpdateStore } from '@/store/update'

const config = useConfigStore()
const update = useUpdateStore()

const version = computed(() => update.currentVersion || '—')

const statusText = computed(() => {
  if (!update.supported) return '浏览器预览模式不支持自动更新（需桌面端）'
  switch (update.phase) {
    case 'checking':
      return '正在检查更新…'
    case 'latest':
      return `已是最新版本（v${version.value}）`
    case 'available':
      return `发现新版本 v${update.available?.version ?? ''}，正在后台下载…`
    case 'downloading':
      return `正在下载更新 ${update.percent}%`
    case 'ready':
      return `新版本 v${update.cached?.version ?? ''} 已下载完成，安装后会自动重启。`
    case 'error':
      return '更新检查或下载失败，点击「检查更新」重试。'
    default:
      return '检查更新以获取新版本；更新包会校验签名后再安装。'
  }
})

const notes = computed(() => update.available?.notes || update.cached?.notes || '')

onMounted(() => {
  // 启动后 5s 才会自动检查；提前进入设置页时这里兜底初始化（内部幂等）
  void update.init()
})
</script>

<template>
  <section class="settings-section" aria-labelledby="settings-about">
    <header class="section-head">
      <h2 id="settings-about" class="section-title">关于</h2>
      <p class="section-desc">版本、运行环境与自动更新。</p>
    </header>

    <dl class="about-list">
      <div class="about-row">
        <dt class="about-key">应用</dt>
        <dd class="about-value">VBox {{ version }}</dd>
      </div>
      <div class="about-row">
        <dt class="about-key">标语</dt>
        <dd class="about-value">一匣藏山海，万象皆入画</dd>
      </div>
      <div class="about-row">
        <dt class="about-key">技术栈</dt>
        <dd class="about-value">Vue 3 + Element Plus + Tauri 2</dd>
      </div>
      <div class="about-row">
        <dt class="about-key">运行模式</dt>
        <dd class="about-value">
          {{ config.demoMode ? '浏览器演示模式（无 Tauri IPC）' : 'Tauri 桌面端' }}
        </dd>
      </div>
    </dl>

    <div class="update-box">
      <div class="update-head">
        <div class="update-text">
          <p class="update-title">自动更新</p>
          <p class="update-desc">
            {{ statusText }}
          </p>
        </div>
        <el-button
          text
          class="update-check"
          :loading="update.phase === 'checking'"
          :disabled="!update.supported || update.busy"
          @click="update.check()"
        >
          <template #icon>
            <SolarIcon name="refresh" />
          </template>
          检查更新
        </el-button>
      </div>

      <el-progress
        v-if="update.phase === 'downloading'"
        class="update-progress"
        :percentage="update.percent"
        :stroke-width="6"
      />

      <div v-if="update.ready" class="update-available">
        <p class="update-available-title">
          新版本 v{{ update.cached?.version }} 已下载完成
        </p>
        <pre v-if="notes" class="update-notes">{{ notes }}</pre>
        <el-button
          type="primary"
          :disabled="!update.supported"
          @click="update.install()"
        >
          <template #icon>
            <SolarIcon name="download" />
          </template>
          安装更新并重启
        </el-button>
      </div>

      <div
        v-else-if="update.available && (update.phase === 'available' || update.phase === 'downloading')"
        class="update-available"
      >
        <p class="update-available-title">新版本 v{{ update.available.version }}</p>
        <pre v-if="notes" class="update-notes">{{ notes }}</pre>
        <p class="update-desc">
          正在后台下载，完成后会弹出安装提示；也可以留在此页等待「安装更新」按钮出现。
        </p>
      </div>

      <p v-if="update.error" class="update-error">
        <SolarIcon name="danger-triangle" :size="14" aria-hidden="true" />
        {{ update.error }}
      </p>
    </div>

    <p class="about-note">
      <SolarIcon class="about-note-icon" name="info-circle" aria-hidden="true" />
      VBox 不内置任何源：所有影视 / 直播内容均来自你自行添加的订阅源；请确保订阅源合法合规。
    </p>

    <HintBar v-if="config.demoMode">
      当前为浏览器演示模式：页面数据均来自 mock，不会读写本地配置与文件。
    </HintBar>
  </section>
</template>

<style scoped>
.about-list {
  display: flex;
  flex-direction: column;
  gap: var(--space-2);
  margin: 0;
}

.about-row {
  display: flex;
  gap: var(--space-2);
  font-size: 13px;
}

.about-key {
  flex: 0 0 72px;
  color: var(--text-muted);
}

.about-value {
  margin: 0;
  color: var(--text);
}

.update-box {
  margin-top: var(--space-4);
  padding: var(--space-3);
  border-radius: 0;
  background: transparent;
  border-top: 1px solid var(--border-lighter);
}

.update-head {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: var(--space-3);
}

.update-text {
  min-width: 0;
}

.update-title {
  margin: 0;
  font-size: 13px;
  font-weight: 600;
  color: var(--text);
}

.update-desc {
  margin: var(--space-1) 0 0;
  font-size: 12px;
  color: var(--text-muted);
  line-height: 1.5;
}

.update-check {
  flex-shrink: 0;
}

.update-progress {
  margin-top: var(--space-3);
}

.update-available {
  margin-top: var(--space-3);
  display: flex;
  flex-direction: column;
  gap: var(--space-2);
  align-items: flex-start;
}

.update-available-title {
  margin: 0;
  font-size: 13px;
  color: var(--text);
}

.update-notes {
  margin: 0;
  max-height: 160px;
  overflow: auto;
  padding: var(--space-2);
  width: 100%;
  box-sizing: border-box;
  border: 1px solid var(--border-lighter);
  border-radius: var(--radius-sm);
  background: transparent;
  color: var(--text-muted);
  font-family: inherit;
  font-size: 12px;
  line-height: 1.6;
  white-space: pre-wrap;
  word-break: break-word;
}

.update-error {
  display: flex;
  align-items: flex-start;
  gap: var(--space-1);
  margin: var(--space-2) 0 0;
  font-size: 12px;
  color: var(--danger);
}

.about-note {
  display: flex;
  align-items: flex-start;
  gap: var(--space-2);
  margin: var(--space-4) 0 0;
  font-size: 12px;
  color: var(--text-muted);
  line-height: 1.6;
}

.about-note + .hint-bar.is-info {
  margin-top: var(--space-4);
}

.about-note-icon {
  flex-shrink: 0;
  margin-top: 2px;
  color: var(--accent);
}
</style>
