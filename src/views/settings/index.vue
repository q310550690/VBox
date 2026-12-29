<!-- 设置页：顶部 tab 切换分区（订阅管理 / 播放与下载 / 搜索与历史 / 滤镜 / 运行环境 / 网络与日志 / 外观 / 关于）。
     一次只展示一个分区的卡片，不再整页纵向堆叠滚动；分区首次点击才挂载，之后保活。
     旧锚点（云盘搜索 / 高级）走别名表映射到新分区，深链继续可用。 -->
<script setup lang="ts">
import { defineAsyncComponent, onMounted, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import StatusTabs from '@/components/StatusTabs.vue'
import PageScroll from '@/components/PageScroll.vue'
// 设置页各分区按需异步加载：首次切到对应 tab 才拉取该分区 chunk，
// 避免进入设置页就一次性下载/解析全部 1.5 万行设置组件。
const AboutSection = defineAsyncComponent(() => import('./components/AboutSection.vue'))
const AppearanceSection = defineAsyncComponent(() => import('./components/AppearanceSection.vue'))
const CloudSearchSection = defineAsyncComponent(() => import('./components/CloudSearchSection.vue'))
const DownloadSection = defineAsyncComponent(() => import('./components/DownloadSection.vue'))
const HistorySection = defineAsyncComponent(() => import('./components/HistorySection.vue'))
const LogsSection = defineAsyncComponent(() => import('./components/LogsSection.vue'))
const NetworkProxySection = defineAsyncComponent(() => import('./components/NetworkProxySection.vue'))
const NetworkSection = defineAsyncComponent(() => import('./components/NetworkSection.vue'))
const PlaybackCacheSection = defineAsyncComponent(() => import('./components/PlaybackCacheSection.vue'))
const PlaybackSection = defineAsyncComponent(() => import('./components/PlaybackSection.vue'))
const PluginSection = defineAsyncComponent(() => import('./components/PluginSection.vue'))
const RuntimeSection = defineAsyncComponent(() => import('./components/RuntimeSection.vue'))
const SearchSection = defineAsyncComponent(() => import('./components/SearchSection.vue'))
const SourceHealthSection = defineAsyncComponent(() => import('./components/SourceHealthSection.vue'))
const SubscriptionSection = defineAsyncComponent(() => import('./components/SubscriptionSection.vue'))

/** 设置页共享样式：各 section 完全一致的重复规则统一放这里（作用域 .settings-page） */
import './sections.css'

defineOptions({ name: 'SettingsView' })

/** 分区 tab；值即分区卡片 id（同时用于 ?section= 直达） */
const SECTION_TABS: { value: string; label: string }[] = [
  { value: 'anchor-subscription', label: '订阅管理' },
  { value: 'anchor-playback', label: '播放与下载' },
  { value: 'anchor-search', label: '搜索与历史' },
  { value: 'anchor-plugins', label: '滤镜' },
  { value: 'anchor-runtime', label: '运行环境' },
  { value: 'anchor-network', label: '网络与日志' },
  { value: 'anchor-appearance', label: '外观' },
  { value: 'anchor-about', label: '关于' },
]

/** 旧分区锚点 → 新分区（保持既有深链 /settings?section=anchor-* 可用） */
const SECTION_ALIASES: Record<string, string> = {
  'anchor-cloudsearch': 'anchor-search',
  'anchor-advanced': 'anchor-network',
}

function resolveSection(section: string): string | null {
  if (SECTION_TABS.some((item) => item.value === section)) return section
  return SECTION_ALIASES[section] ?? null
}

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
  const resolved = resolveSection(section)
  if (!resolved) return
  section = resolved
  activeSection.value = section
  if (!mountedSections.value.has(section)) {
    mountedSections.value = new Set(mountedSections.value).add(section)
  }
  resetScrollTop()
  syncSectionQuery(section)
}

/** 分区锚点直达：/settings?section=anchor-cloudsearch（供云盘搜索空态等入口跳转） */
function applySectionQuery() {
  const raw = route.query.section
  if (typeof raw !== 'string') return
  const section = resolveSection(raw)
  if (!section) return
  activeSection.value = section
  if (!mountedSections.value.has(section)) {
    mountedSections.value = new Set(mountedSections.value).add(section)
  }
  if (raw !== section) {
    router.replace({ query: { ...route.query, section } })
  }
}

onMounted(applySectionQuery)

watch(() => route.query.section, applySectionQuery)
</script>

<template>
  <PageScroll>
    <div class="vbox-page-content settings-page">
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

      <!-- 订阅管理 -->
      <div
        v-if="mountedSections.has('anchor-subscription')"
        v-show="activeSection === 'anchor-subscription'"
        id="anchor-subscription"
        class="settings-cards"
      >
        <div class="settings-card vbox-panel"><SubscriptionSection /></div>
        <SourceHealthSection />
      </div>

      <!-- 运行时：Python / JRE / Node / FFmpeg，一张卡片内按需展开 -->
      <div
        v-if="mountedSections.has('anchor-runtime')"
        v-show="activeSection === 'anchor-runtime'"
        id="anchor-runtime"
        class="settings-cards"
      >
        <div class="settings-card vbox-panel"><RuntimeSection /></div>
      </div>

      <!-- 播放与下载：播放 / 下载 / 播放缓存 -->
      <div
        v-if="mountedSections.has('anchor-playback')"
        v-show="activeSection === 'anchor-playback'"
        id="anchor-playback"
        class="settings-cards"
      >
        <div class="settings-card vbox-panel"><PlaybackSection /></div>
        <div class="settings-card vbox-panel"><DownloadSection /></div>
        <div class="settings-card vbox-panel"><PlaybackCacheSection /></div>
      </div>

      <!-- 搜索与历史：云盘搜索 / 站内搜索 / 历史记录 -->
      <div
        v-if="mountedSections.has('anchor-search')"
        v-show="activeSection === 'anchor-search'"
        id="anchor-search"
        class="settings-cards"
      >
        <div class="settings-card vbox-panel"><CloudSearchSection /></div>
        <div class="settings-card vbox-panel"><SearchSection /></div>
        <div class="settings-card vbox-panel"><HistorySection /></div>
      </div>

      <!-- 滤镜：GLSL 着色器包 / lavfi 滤镜包 -->
      <div
        v-if="mountedSections.has('anchor-plugins')"
        v-show="activeSection === 'anchor-plugins'"
        id="anchor-plugins"
        class="settings-cards"
      >
        <PluginSection />
      </div>

      <!-- 外观：主题 / 亚克力 / 配色 -->
      <div
        v-if="mountedSections.has('anchor-appearance')"
        v-show="activeSection === 'anchor-appearance'"
        id="anchor-appearance"
        class="settings-cards"
      >
        <AppearanceSection />
      </div>

      <!-- 网络与日志：网络与抓包 / 运行日志 -->
      <div
        v-if="mountedSections.has('anchor-network')"
        v-show="activeSection === 'anchor-network'"
        id="anchor-network"
        class="settings-cards"
      >
        <div class="settings-card vbox-panel"><NetworkProxySection /></div>
        <div class="settings-card vbox-panel"><NetworkSection /></div>
        <div class="settings-card vbox-panel"><LogsSection /></div>
      </div>

      <!-- 关于 -->
      <div
        v-if="mountedSections.has('anchor-about')"
        v-show="activeSection === 'anchor-about'"
        id="anchor-about"
        class="settings-cards"
      >
        <div class="settings-card vbox-panel"><AboutSection /></div>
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

/* 设置内容收窄到舒适阅读宽度：一行说明不超过 ~60 个汉字，眼睛不用来回扫 */
.settings-page {
  width: 100%;
  max-width: 1080px;
  margin-inline: auto;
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
