<!-- 设置页：顶部 tab 切换分区（订阅 / 运行环境 / 播放与缓存 / 插件 / 云盘搜索 / 搜索与历史 / 网络与日志 / 外观 / 关于）。
     一次只展示一个分区的卡片，不再整页纵向堆叠滚动；分区首次点击才挂载，之后保活。 -->
<script setup lang="ts">
import { onMounted, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import StatusTabs from '@/components/StatusTabs.vue'
import PageScroll from '@/components/PageScroll.vue'
import AboutSection from './components/AboutSection.vue'
import AppearanceSection from './components/AppearanceSection.vue'
import CloudSearchSection from './components/CloudSearchSection.vue'
import DownloadSection from './components/DownloadSection.vue'
import FfmpegSection from './components/FfmpegSection.vue'
import HistorySection from './components/HistorySection.vue'
import LogsSection from './components/LogsSection.vue'
import NetworkSection from './components/NetworkSection.vue'
import NodeSection from './components/NodeSection.vue'
import PlaybackCacheSection from './components/PlaybackCacheSection.vue'
import PlaybackSection from './components/PlaybackSection.vue'
import PluginSection from './components/PluginSection.vue'
import PythonSection from './components/PythonSection.vue'
import JvmSection from './components/JvmSection.vue'
import GoServiceSection from './components/GoServiceSection.vue'
import SearchSection from './components/SearchSection.vue'
import SourceHealthSection from './components/SourceHealthSection.vue'
import SubscriptionSection from './components/SubscriptionSection.vue'

/** 设置页共享样式：各 section 完全一致的重复规则统一放这里（作用域 .settings-page） */
import './sections.css'

defineOptions({ name: 'SettingsView' })

/** 分区 tab；值即分区卡片 id（同时用于 ?section= 直达） */
const SECTION_TABS: { value: string; label: string }[] = [
  { value: 'anchor-subscription', label: '订阅管理' },
  { value: 'anchor-runtime', label: '运行环境' },
  { value: 'anchor-playback', label: '播放与缓存' },
  { value: 'anchor-plugins', label: '插件' },
  { value: 'anchor-cloudsearch', label: '云盘搜索' },
  { value: 'anchor-search', label: '搜索与历史' },
  { value: 'anchor-network', label: '网络与日志' },
  { value: 'anchor-appearance', label: '外观' },
  { value: 'anchor-about', label: '关于' },
]

/** 当前显示的分区 */
const activeSection = ref<string>(SECTION_TABS[0].value)

/**
 * 已挂载过的分区：首次点击才挂载（避免进设置页就把所有分区一起加载），
 * 之后用 v-show 保活，切回来不重新请求。
 */
const mountedSections = ref<Set<string>>(new Set([SECTION_TABS[0].value]))

const route = useRoute()
const router = useRouter()

/** 把当前分区写回地址栏（保持 /settings?section=… 直达/刷新一致） */
function syncSectionQuery(section: string) {
  if (route.query.section === section) return
  router.replace({ query: { ...route.query, section } })
}

/** 切换分区后内容整体替换，滚动位置回到顶部 */
function resetScrollTop() {
  const wrap = document
    .querySelector<HTMLElement>('.settings-page')
    ?.closest<HTMLElement>('.page-scroll')
    ?.querySelector<HTMLElement>('.el-scrollbar__wrap')
  if (wrap) wrap.scrollTop = 0
}

function showSection(section: string) {
  if (!SECTION_TABS.some((item) => item.value === section)) return
  activeSection.value = section
  if (!mountedSections.value.has(section)) {
    mountedSections.value = new Set(mountedSections.value).add(section)
  }
  resetScrollTop()
  syncSectionQuery(section)
}

/** 分区锚点直达：/settings?section=anchor-cloudsearch（供云盘搜索空态等入口跳转） */
function applySectionQuery() {
  const section = route.query.section
  if (typeof section !== 'string') return
  if (!SECTION_TABS.some((item) => item.value === section)) return
  activeSection.value = section
  if (!mountedSections.value.has(section)) {
    mountedSections.value = new Set(mountedSections.value).add(section)
  }
}

onMounted(applySectionQuery)

watch(() => route.query.section, applySectionQuery)
</script>

<template>
  <PageScroll>
    <div class="page settings-page">
      <!-- 顶部分区 tab：点击即切换内容；每个 tab 由多张独立卡片组成，不再拼成一张长卡片 -->
      <div class="settings-nav head-sticky">
        <StatusTabs
          :model-value="activeSection"
          :items="SECTION_TABS"
          aria-label="设置分区导航"
          wrap
          @update:model-value="showSection"
        />
      </div>

      <!-- 订阅管理 + 源健康（站点/线路失败计数与重置，分开卡片便于独立查看） -->
      <div
        v-if="mountedSections.has('anchor-subscription')"
        v-show="activeSection === 'anchor-subscription'"
        id="anchor-subscription"
        class="settings-cards"
      >
        <div class="settings-card panel"><SubscriptionSection /></div>
        <SourceHealthSection />
      </div>

      <!-- 运行环境：Python / JVM / Go 服务 / Node / FFmpeg，各自一张卡片 -->
      <div
        v-if="mountedSections.has('anchor-runtime')"
        v-show="activeSection === 'anchor-runtime'"
        id="anchor-runtime"
        class="settings-cards"
      >
        <div class="settings-card panel"><PythonSection /></div>
        <div class="settings-card panel"><JvmSection /></div>
        <div class="settings-card panel"><GoServiceSection /></div>
        <div class="settings-card panel"><NodeSection /></div>
        <div class="settings-card panel"><FfmpegSection /></div>
      </div>

      <!-- 播放与缓存：播放 / 下载与缓存 / 播放缓存 -->
      <div
        v-if="mountedSections.has('anchor-playback')"
        v-show="activeSection === 'anchor-playback'"
        id="anchor-playback"
        class="settings-cards"
      >
        <div class="settings-card panel"><PlaybackSection /></div>
        <div class="settings-card panel"><DownloadSection /></div>
        <div class="settings-card panel"><PlaybackCacheSection /></div>
      </div>

      <!-- 插件：GLSL 着色器包 / lavfi 滤镜包 -->
      <div
        v-if="mountedSections.has('anchor-plugins')"
        v-show="activeSection === 'anchor-plugins'"
        id="anchor-plugins"
        class="settings-cards"
      >
        <div class="settings-card panel"><PluginSection /></div>
      </div>

      <!-- 云盘搜索源：内置内核状态 / PanSou 可选增强源（W14） -->
      <div
        v-if="mountedSections.has('anchor-cloudsearch')"
        v-show="activeSection === 'anchor-cloudsearch'"
        id="anchor-cloudsearch"
        class="settings-cards"
      >
        <div class="settings-card panel"><CloudSearchSection /></div>
      </div>

      <!-- 搜索与历史：搜索 / 历史记录 -->
      <div
        v-if="mountedSections.has('anchor-search')"
        v-show="activeSection === 'anchor-search'"
        id="anchor-search"
        class="settings-cards"
      >
        <div class="settings-card panel"><SearchSection /></div>
        <div class="settings-card panel"><HistorySection /></div>
      </div>

      <!-- 网络与日志：网络与抓包 / 运行日志 -->
      <div
        v-if="mountedSections.has('anchor-network')"
        v-show="activeSection === 'anchor-network'"
        id="anchor-network"
        class="settings-cards"
      >
        <div class="settings-card panel"><NetworkSection /></div>
        <div class="settings-card panel"><LogsSection /></div>
      </div>

      <!-- 外观：主题 / 亚克力 / 配色 -->
      <div
        v-if="mountedSections.has('anchor-appearance')"
        v-show="activeSection === 'anchor-appearance'"
        id="anchor-appearance"
        class="settings-cards"
      >
        <div class="settings-card panel"><AppearanceSection /></div>
      </div>

      <!-- 关于：版本与更新 -->
      <div
        v-if="mountedSections.has('anchor-about')"
        v-show="activeSection === 'anchor-about'"
        id="anchor-about"
        class="settings-cards"
      >
        <div class="settings-card panel"><AboutSection /></div>
      </div>
    </div>
  </PageScroll>
</template>

<style scoped>
/* 吸顶导航容器：tab 样式由 StatusTabs 组件提供 */
.settings-nav {
  width: fit-content;
  max-width: 100%;
}

/* 一个 tab = 一列独立卡片（每张卡片一个分区），卡片之间留白分隔 */
.settings-cards {
  display: flex;
  flex-direction: column;
  gap: var(--space-3);
}

.settings-card {
  border-radius: var(--radius-lg);
}

/* 分区内容块与卡片同圆角，避免嵌套时出现两层不同曲率 */
.settings-card .settings-section {
  border-radius: var(--radius-lg);
}

/* 设置页的提示条（is-info 等）与下方字段留出固定间距，避免贴在一起 */
.settings-page :deep(.hint-bar) {
  margin-bottom: var(--space-2);
}

/* 精简文案：设置页不再展示各分区的一长串介绍文字（只保留字段标签与操作提示） */
.settings-page :deep(.section-desc) {
  display: none;
}

/* 卡片内按钮统一由 flex/grid gap 控制间距，去掉 Element Plus 的相邻按钮 margin */
.settings-page :deep(.el-button + .el-button) {
  margin-left: 0;
}
</style>
