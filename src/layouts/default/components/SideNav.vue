<!-- 侧栏导航（frontend-design.md §2 / §5.1）
     - 品牌行：/logo.png + VBox（折叠时只留 logo）
     - 分组菜单：媒体 / 我的 / 插件（插件组由 pluginItems 驱动，接入插件后自动出现）
     - 底部：纯文字信息块（名称 / 简介 / 版本 / 协议 / 版权）+ 横排小图标（主题、设置）
     - 展开 / 折叠由标题栏最左侧按钮控制（ui.sidebarCollapsed），折叠时还原为 64px 图标栏 -->
<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { RouterLink, useRoute, useRouter } from 'vue-router'
import SolarIcon from '@/components/SolarIcon.vue'
import { solarIcons, type SolarIconName } from '@/icons/solar'
import { navTarget } from '@/router/navMemory'
import ThemeToggle from './ThemeToggle.vue'
import { useUiStore } from '@/store/ui'
import { formatError, isTauri, pluginWindowClose, pluginWindowOpen } from '@/api'
import { appVersion, updatesSupported } from '@/api/update'
import { useUpdateStore } from '@/store/update'
import { usePluginsStore } from '@/store/plugins'
import { usePluginHostStore } from '@/store/pluginHost'

interface NavItem {
  /** 对应 route.meta.nav（点播详情、搜索页都归在 vod 下） */
  nav: string
  to: string
  label: string
  icon: SolarIconName
  /** 插件自身图标（图片 / data URL）；存在时替代 icon 显示 */
  iconImage?: string | null
  /** 应用插件入口：值为会话 key，用于在 /plugin/:key/:page 下高亮 */
  pluginKey?: string
  page?: string
  /** 侧栏偏好中的唯一键（仅插件入口） */
  entryId?: string
  /** 固定在侧栏顶部 */
  pinned?: boolean
  /** 插件仓库检测到已安装版本可更新 */
  hasUpdate?: boolean
}

interface NavGroup {
  key: string
  title: string
  items: NavItem[]
}

const ui = useUiStore()
const route = useRoute()
const router = useRouter()
const plugins = usePluginsStore()
const pluginHost = usePluginHostStore()

/** 展开 / 折叠由 store 统一管理（标题栏按钮切换，窗口 < 960px 自动折叠） */
const collapsed = computed<boolean>(() => ui.sidebarCollapsed)

/** 版本：桌面端读 Tauri 运行时版本，浏览器预览用构建期常量兜底；协议固定 */
const APP_VERSION = ref(__APP_VERSION__)
const APP_LICENSE = 'AGPL-3.0-only'

onMounted(async () => {
  void plugins.refresh()
  try {
    APP_VERSION.value = await appVersion()
  } catch {
    // 浏览器预览：保留构建期版本
  }
})

/** 插件入口：由插件目录 store 根据清单里的 contributes.nav 生成（已应用隐藏/固定/排序偏好） */
const updateIds = computed(() => new Set(plugins.availableUpdates.map((item) => item.id)))
const pluginUpdateCount = computed(() => plugins.updateCount)
const pluginItems = computed<NavItem[]>(() =>
  plugins.managedNavEntries
    .filter((row) => !row.hidden)
    .map(({ entry, navKey, pinned }) => ({
      nav: `plugin:${entry.key}:${entry.page}`,
      to: `/plugin/${encodeURIComponent(entry.key)}/${encodeURIComponent(entry.page)}`,
      label: entry.title,
      icon:
        entry.icon && entry.icon in solarIcons
          ? (entry.icon as SolarIconName)
          : 'box',
      iconImage: entry.pluginIcon,
      pluginKey: entry.key,
      page: entry.page,
      entryId: navKey,
      pinned,
      hasUpdate: updateIds.value.has(entry.pluginId),
    })),
)

/** 侧栏插件直接拖动排序 */
const draggingPluginKey = ref('')
const pluginDropTarget = ref<{ key: string; after: boolean } | null>(null)
let suppressPluginNavClick = false

function resetPluginDrag() {
  draggingPluginKey.value = ''
  pluginDropTarget.value = null
}

function onPluginNavClick(event: MouseEvent, item: NavItem) {
  if (item.entryId && suppressPluginNavClick) {
    event.preventDefault()
    event.stopPropagation()
  }
}

function onPluginDragStart(event: DragEvent, item: NavItem) {
  if (!item.entryId || !item.pluginKey) return
  draggingPluginKey.value = item.entryId
  pluginDropTarget.value = null
  suppressPluginNavClick = true
  window.setTimeout(() => {
    suppressPluginNavClick = false
  }, 300)
  if (event.dataTransfer) {
    event.dataTransfer.effectAllowed = 'move'
    event.dataTransfer.setData('text/plain', item.entryId)
  }
}

function onPluginDragOver(event: DragEvent, item: NavItem) {
  if (!draggingPluginKey.value || !item.entryId || item.entryId === draggingPluginKey.value) return
  event.preventDefault()
  if (event.dataTransfer) event.dataTransfer.dropEffect = 'move'
  const el = event.currentTarget as HTMLElement | null
  if (!el) return
  const rect = el.getBoundingClientRect()
  const after = event.clientY > rect.top + rect.height / 2
  if (
    !pluginDropTarget.value ||
    pluginDropTarget.value.key !== item.entryId ||
    pluginDropTarget.value.after !== after
  ) {
    pluginDropTarget.value = { key: item.entryId, after }
  }
}

function onPluginDragLeave(event: DragEvent, item: NavItem) {
  if (!pluginDropTarget.value || pluginDropTarget.value.key !== item.entryId) return
  const el = event.currentTarget as HTMLElement | null
  const related = event.relatedTarget as Node | null
  if (el && related && el.contains(related)) return
  pluginDropTarget.value = null
}

function onPluginDrop(event: DragEvent, item: NavItem) {
  event.preventDefault()
  const source = draggingPluginKey.value
  const target = item.entryId ?? ''
  const after = pluginDropTarget.value?.key === target ? pluginDropTarget.value.after : false
  resetPluginDrag()
  if (!source || !target || source === target) return
  plugins.moveNavEntry(source, target, after)
}

function onPluginDragEnd() {
  resetPluginDrag()
}

const updates = useUpdateStore()
const checkingUpdate = computed(() => updates.phase === 'checking')
const pluginCenterActive = computed(() => route.name === 'plugin-center')

function openPluginCenter() {
  if (pluginCenterActive.value) {
    void router.replace({ name: 'plugin-center' })
    return
  }
  void router.push({ name: 'plugin-center' })
}

/** 检查更新（桌面端真检查；浏览器预览直接告知不支持） */
async function onCheckUpdate() {
  if (checkingUpdate.value) return
  if (!updatesSupported) {
    ui.notify('浏览器预览模式不支持检查更新（需桌面端）', 'info')
    return
  }
  await updates.check()
  if (updates.phase === 'latest') ui.notify('已是最新版本', 'success')
  else if (updates.phase === 'error') ui.notify(`检查更新失败：${updates.error}`, 'error')
  // 发现新版本 / 已下载：由 update store 负责下载提示与安装弹窗
}

/** 分享：复制项目主页地址到剪贴板 */
const HOMEPAGE_URL = 'https://q310550690.github.io/VBox-web/'

async function onShare() {
  try {
    await navigator.clipboard.writeText(HOMEPAGE_URL)
    ui.notify('项目主页链接已复制', 'success')
  } catch {
    ui.notify('复制失败，请检查剪贴板权限', 'error')
  }
}

const navGroups = computed<NavGroup[]>(() => [
  {
    key: 'media',
    title: '媒体',
    items: [
      { nav: 'vod', to: '/vod', label: '点播', icon: 'clapperboard' },
      { nav: 'cloud', to: '/cloud', label: '云盘', icon: 'cloud-storage' },
      { nav: 'live', to: '/live', label: '直播', icon: 'videocamera' },
    ],
  },
  {
    key: 'mine',
    title: '我的',
    items: [
      { nav: 'favorites', to: '/favorites', label: '收藏', icon: 'star' },
      { nav: 'history', to: '/history', label: '历史记录', icon: 'clock-circle' },
      { nav: 'downloads', to: '/downloads', label: '下载', icon: 'download' },
    ],
  },
  { key: 'plugin', title: '插件', items: pluginItems.value },
])

/** 插件分组始终保留标题与「+」入口（空态也能打开插件中心）；其它空分组不渲染 */
const visibleGroups = computed<NavGroup[]>(() =>
  navGroups.value.filter((group) => group.key === 'plugin' || group.items.length > 0),
)

/** 当前路由所属一级菜单（点播/直播的子页面同样归到对应菜单） */
const activeNav = computed<string>(() => String(route.meta.nav ?? ''))

function isActive(nav: string, item?: NavItem): boolean {
  if (item?.pluginKey) {
    return (
      route.name === 'plugin' &&
      String(route.params.key ?? '') === item.pluginKey &&
      String(route.params.page ?? '') === (item.page ?? '')
    )
  }
  return activeNav.value === nav
}

/**
 * 点一级菜单时：
 * - 已在该菜单内：回该菜单默认入口（例如详情页点「点播」回点播首页）
 * - 不在该菜单内：回到该菜单上次停留的页面（例如从设置点「点播」回详情页）
 */
function targetFor(nav: string, fallback: string): string {
  return isActive(nav) ? fallback : navTarget(nav, fallback)
}

/** 在独立 Tauri 窗口中打开插件；浏览器预览退回当前窗口路由 */
async function openPluginWindow(item: NavItem): Promise<void> {
  if (!item.pluginKey) return
  if (!isTauri) {
    void router.push(item.to)
    return
  }
  try {
    await pluginWindowOpen(item.pluginKey, item.page ?? '', item.label)
  } catch (error) {
    ui.notify(`打开独立窗口失败：${formatError(error)}`, 'error')
  }
}

/** 完全退出插件：关闭独立窗口，离开插件路由并销毁 iframe / 宿主会话 */
async function exitPlugin(item: NavItem): Promise<void> {
  const key = item.pluginKey
  if (!key) return
  const popups = plugins.popupWindows.filter((win) => win.key === key)
  for (const win of popups) {
    if (isTauri) {
      try {
        await pluginWindowClose(key, win.page || '')
      } catch {
        // 窗口可能已关闭
      }
    }
    plugins.markPopupWindowClosed(key, win.page || '')
  }
  if (route.name === 'plugin' && String(route.params.key ?? '') === key) {
    await router.push('/vod')
  }
  pluginHost.removeEntry(key)
}

function onPluginMenuCommand(item: NavItem, command: string): void {
  if (!item.entryId) return
  if (command === 'pin') {
    plugins.toggleNavPinned(item.entryId)
    return
  }
  if (command === 'hide') {
    plugins.toggleNavHidden(item.entryId)
    return
  }
  if (command === 'popout') void openPluginWindow(item)
  if (command === 'exit') void exitPlugin(item)
}
</script>

<template>
  <aside
    class="sidebar"
    :class="{ 'is-collapsed': collapsed }"
    aria-label="应用导航"
  >
    <el-scrollbar class="sidebar-scroll">
      <nav class="nav" aria-label="一级菜单">
        <section
          v-for="group in visibleGroups"
          :key="group.key"
          class="nav-group"
        >
          <button
            v-if="group.key === 'plugin'"
            type="button"
            class="nav-group-head nav-group-head--action"
            :class="{ 'is-active': pluginCenterActive }"
            :aria-label="
              pluginUpdateCount > 0
                ? `打开插件中心（${pluginUpdateCount} 个插件可更新）`
                : '打开插件中心'
            "
            :title="
              pluginUpdateCount > 0
                ? `插件中心 · ${pluginUpdateCount} 个插件可更新`
                : '插件中心'
            "
            @click="openPluginCenter"
          >
            <span class="nav-group-title">{{ group.title }}</span>
            <span class="nav-group-add" :class="{ 'has-update': pluginUpdateCount > 0 }">
              <SolarIcon name="add" :size="15" />
              <span v-if="pluginUpdateCount > 0" class="nav-add-badge" aria-hidden="true">
                {{ pluginUpdateCount > 9 ? '9+' : pluginUpdateCount }}
              </span>
            </span>
          </button>
          <div v-else class="nav-group-head">
            <p class="nav-group-title">{{ group.title }}</p>
          </div>
          <div
            v-for="item in group.items"
            :key="item.nav"
            class="nav-item-wrap"
            :class="{
              'has-popout': !!item.pluginKey,
              'is-pinned': item.pinned,
              'is-dragging': !!item.entryId && draggingPluginKey === item.entryId,
              'is-drop-before':
                !!item.entryId &&
                pluginDropTarget?.key === item.entryId &&
                !pluginDropTarget.after,
              'is-drop-after':
                !!item.entryId &&
                pluginDropTarget?.key === item.entryId &&
                pluginDropTarget.after,
            }"
            :draggable="item.entryId ? 'true' : undefined"
            @dragstart="onPluginDragStart($event, item)"
            @dragover="onPluginDragOver($event, item)"
            @dragleave="onPluginDragLeave($event, item)"
            @drop="onPluginDrop($event, item)"
            @dragend="onPluginDragEnd"
          >
            <RouterLink
              class="nav-item"
              :class="{ 'is-active': isActive(item.nav, item) }"
              :to="item.pluginKey ? item.to : targetFor(item.nav, item.to)"
              :aria-label="item.label"
              :aria-current="isActive(item.nav, item) ? 'page' : undefined"
              :title="item.pluginKey ? `${item.label}（拖动排序，点右侧菜单可固定或隐藏）` : item.label"
              :draggable="item.entryId ? 'true' : 'false'"
              @click="onPluginNavClick($event, item)"
            >
              <img
                v-if="item.iconImage"
                class="nav-icon nav-plugin-icon"
                :src="item.iconImage"
                alt=""
                aria-hidden="true"
                draggable="false"
              />
              <SolarIcon
                v-else
                class="nav-icon"
                :size="18"
                :name="item.icon"
                :weight="isActive(item.nav, item) ? 'line-duotone' : 'linear'"
              />
              <span class="nav-label">{{ item.label }}</span>
              <SolarIcon
                v-if="item.pinned"
                class="nav-pin-mark"
                name="pin"
                :size="11"
                aria-hidden="true"
              />
              <span
                v-if="item.hasUpdate"
                class="nav-update-dot"
                title="有新版本可更新"
                aria-label="有新版本可更新"
              />
            </RouterLink>
            <el-dropdown
              v-if="item.pluginKey"
              class="nav-menu"
              trigger="click"
              placement="right-start"
              @command="(command) => onPluginMenuCommand(item, command)"
            >
              <button
                type="button"
                class="nav-menu-btn"
                :aria-label="`${item.label} 插件菜单`"
                :title="`${item.label} 插件菜单`"
                draggable="false"
                @dragstart.stop.prevent
              >
                <SolarIcon name="menu-dots" :size="15" />
              </button>
              <template #dropdown>
                <el-dropdown-menu>
                  <el-dropdown-item command="pin">
                    <span class="nav-menu-item">
                      <SolarIcon :name="item.pinned ? 'pin-off' : 'pin'" :size="14" />
                      {{ item.pinned ? '取消固定' : '固定到顶部' }}
                    </span>
                  </el-dropdown-item>
                  <el-dropdown-item command="hide">
                    <span class="nav-menu-item">
                      <SolarIcon name="eye-closed" :size="14" />
                      不显示在侧边栏
                    </span>
                  </el-dropdown-item>
                  <el-dropdown-item command="popout" divided>
                    <span class="nav-menu-item">
                      <SolarIcon name="pip" :size="14" />
                      在独立窗口打开
                    </span>
                  </el-dropdown-item>
                  <el-dropdown-item command="exit" divided>
                    <span class="nav-menu-item is-danger">
                      <SolarIcon name="close-circle" :size="14" />
                      完全退出插件
                    </span>
                  </el-dropdown-item>
                </el-dropdown-menu>
              </template>
            </el-dropdown>
          </div>
        </section>
      </nav>

      <div class="spacer" />

      <div class="bottom">
        <div class="brand" aria-label="VBox">
          <div class="brand-top">
            <img class="brand-logo" src="/logo.png" alt="VBox" draggable="false" />
            <span class="brand-name">VBox</span>
          </div>
          <span class="brand-sub">一匣藏山海，万象皆入画</span>
        </div>
        <div class="meta" aria-label="版本与协议">
          <div class="meta-line">Ver {{ APP_VERSION }} · {{ APP_LICENSE }}</div>
          <div class="meta-line">© {{ new Date().getFullYear() }} 诗小柒</div>
        </div>
        <div class="rail">
          <button
            class="rail-item"
            type="button"
            :disabled="updates.busy"
            aria-label="检查更新"
            title="检查更新"
            @click="onCheckUpdate"
          >
            <SolarIcon :size="18" name="refresh-circle" />
          </button>
          <button
            class="rail-item"
            type="button"
            aria-label="复制项目主页链接"
            title="分享 · 复制项目主页链接"
            @click="onShare"
          >
            <SolarIcon :size="18" name="link-round" />
          </button>
          <ThemeToggle
            :mode="ui.mode"
            :resolved="ui.resolvedMode"
            collapsed
            @toggle="ui.cycleMode()"
          />
          <RouterLink
            class="rail-item"
            :class="{ 'is-active': isActive('settings') }"
            :to="targetFor('settings', '/settings')"
            aria-label="设置"
            title="设置"
          >
            <SolarIcon
              :size="18"
              name="settings"
              :weight="isActive('settings') ? 'line-duotone' : 'linear'"
            />
          </RouterLink>
        </div>

      </div>
    </el-scrollbar>
  </aside>
</template>

<style scoped>

/* 保留：滚动条布局 + 折叠态主题按钮，组件特有交互 */
.sidebar {
  display: flex;
  flex-direction: column;
  flex-shrink: 0;
  width: 160px;
  overflow: hidden;
  background: var(--shell-bg);
  user-select: none;
  transition: width 0.18s var(--ease), background-color 0.18s ease;
  position: relative;
  z-index: 100;
}

/* —— 品牌行 —— */
.brand {
  display: flex;
  flex-direction: column;
  flex-shrink: 0;
  gap: 4px;
  padding-bottom: 4px;
}

/* logo 与名称同一行、垂直居中；标语另起一行，从 logo 左缘起排 */
.brand-top {
  display: flex;
  align-items: center;
  gap: 6px;
  min-height: 30px;
}

.brand-logo {
  flex-shrink: 0;
  width: 32px;
  height: 32px;
  object-fit: contain;
}

.brand-name {
  font-size: 15px;
  font-weight: 650;
  letter-spacing: 0.2px;
  color: var(--text-strong);
  line-height: 1.3;
}

.brand-sub {
  overflow: hidden;
  font-size: 11px;
  color: var(--text-muted);
  text-overflow: ellipsis;
  white-space: nowrap;
  text-align: justify;
  text-align-last: justify;
}

.sidebar-scroll {
  flex: 1;
  min-height: 0;
}

.sidebar :deep(.el-scrollbar__view) {
  display: flex;
  flex-direction: column;
  min-height: 100%;
  box-sizing: border-box;
  padding: 4px 8px 8px;
}

/* —— 分组 —— */
.nav {
  display: flex;
  flex-direction: column;
  flex-shrink: 0;
}

.nav-group {
  display: flex;
  flex-direction: column;
  gap: 1px;
}

.nav-group + .nav-group {
  margin-top: 6px;
}

.nav-group-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 4px;
  min-height: 24px;
  margin: 5px 0 2px;
  padding: 0 3px 0 10px;
}

.nav-group-title {
  margin: 0;
  padding: 0;
  font-size: 11px;
  font-weight: 500;
  letter-spacing: 0.04em;
  color: var(--text-muted);
}

.nav-group-head--action {
  width: calc(100% + 0px);
  border: 0;
  background: transparent;
  font: inherit;
  text-align: left;
  cursor: pointer;
  border-radius: var(--radius-md);
  transition:
    background-color 0.16s var(--ease),
    color 0.16s var(--ease);
}

.nav-group-head--action:hover {
  background: var(--surface-2);
}

.nav-group-head--action:hover .nav-group-title {
  color: var(--text-strong);
}

.nav-group-head--action.is-active {
  background: var(--accent-weak);
}

.nav-group-head--action.is-active .nav-group-title {
  color: var(--accent);
}

.nav-group-head--action:focus-visible {
  outline: none;
  box-shadow: var(--ring);
}

.nav-group-add {
  position: relative;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex: none;
  width: 22px;
  height: 22px;
  padding: 0;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: var(--text-muted);
  opacity: 0.78;
  pointer-events: none;
  transition:
    color 0.16s var(--ease),
    opacity 0.16s var(--ease);
}

.nav-group-head--action:hover .nav-group-add,
.nav-group-head--action.is-active .nav-group-add {
  color: var(--accent);
  opacity: 1;
}

.nav-group-add.has-update {
  color: var(--accent);
  opacity: 1;
}

.nav-add-badge {
  position: absolute;
  top: -2px;
  right: -2px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-width: 13px;
  height: 13px;
  padding: 0 3px;
  border-radius: var(--radius-pill);
  background: var(--accent);
  color: var(--text-on-accent);
  font-size: 8px;
  font-weight: 700;
  line-height: 1;
  box-shadow: 0 0 0 1.5px var(--shell-bg);
}

.nav-group-add:focus-visible {
  outline: none;
  box-shadow: var(--ring);
  opacity: 1;
}

.nav-item-wrap {
  position: relative;
  display: flex;
  flex-shrink: 0;
  min-width: 0;
}

.nav-item-wrap > .nav-item {
  flex: 1;
  min-width: 0;
}

.sidebar:not(.is-collapsed) .nav-item-wrap.has-popout .nav-item {
  padding-right: 32px;
}

.nav-item-wrap:hover .nav-item {
  background: var(--surface-2);
  color: var(--text-strong);
}

/* 插件入口：直接拖动排序 + 固定 / 拖放指示 */
.nav-item-wrap[draggable='true'] .nav-item {
  cursor: grab;
  user-select: none;
}

.nav-item-wrap.is-dragging .nav-item {
  cursor: grabbing;
}

.nav-item-wrap.is-dragging {
  opacity: 0.45;
}

.nav-item-wrap.is-drop-before::before,
.nav-item-wrap.is-drop-after::after {
  content: '';
  position: absolute;
  left: 6px;
  right: 6px;
  z-index: 2;
  height: 2px;
  border-radius: var(--radius-pill);
  background: var(--accent);
  pointer-events: none;
}

.nav-item-wrap.is-drop-before::before {
  top: -2px;
}

.nav-item-wrap.is-drop-after::after {
  bottom: -2px;
}

.nav-menu {
  position: absolute;
  top: 50%;
  right: 4px;
  z-index: 2;
  display: inline-flex;
  opacity: 0;
  pointer-events: none;
  transform: translateY(-50%);
  transition: opacity 0.15s var(--ease);
}

.nav-item-wrap:hover .nav-menu,
.nav-item-wrap:focus-within .nav-menu {
  opacity: 1;
  pointer-events: auto;
}

.nav-menu-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 24px;
  height: 24px;
  padding: 0;
  border: 0;
  border-radius: 7px;
  background: transparent;
  color: var(--text-muted);
  cursor: pointer;
  transition:
    background-color 0.15s var(--ease),
    color 0.15s var(--ease);
}

.nav-menu-btn:hover {
  background: var(--surface-3);
  color: var(--accent);
}

.nav-menu-item {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

.nav-menu-item.is-danger {
  color: var(--danger);
}

.nav-item {
  display: flex;
  align-items: center;
  flex-shrink: 0;
  gap: 10px;
  height: 34px;
  padding: 0 10px;
  border-radius: var(--radius-md);
  color: var(--text-regular);
  text-decoration: none;
  white-space: nowrap;
  transition: background-color 0.16s var(--ease), color 0.16s var(--ease);
}

.nav-item:hover {
  background: var(--surface-2);
  color: var(--text-strong);
}

.nav-item.is-active {
  background: var(--surface-2);
  color: var(--text-strong);
  font-weight: 600;
}

.nav-item.is-active .nav-icon {
  color: var(--accent);
}

.nav-item.is-active .nav-label {
  color: var(--accent);
}

.nav-icon {
  flex-shrink: 0;
}

.nav-plugin-icon {
  width: 18px;
  height: 18px;
  border-radius: 5px;
  object-fit: cover;
}

.nav-label {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  font-size: 13px;
  text-overflow: ellipsis;
}

.nav-pin-mark {
  flex: none;
  color: var(--accent);
  opacity: 0.72;
}

.nav-update-dot {
  flex: none;
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: var(--accent);
  box-shadow: 0 0 0 2px color-mix(in srgb, var(--accent) 22%, transparent);
}

.spacer {
  flex: 1;
  min-height: var(--space-4);
}

/* —— 底部：文字信息 + 横排小图标 —— */
.bottom {
  display: flex;
  flex-direction: column;
  flex-shrink: 0;
  padding: 0 8px;
}

/* —— 版本 / 协议 / 版权（纯文字，无控件感） —— */
.meta {
  display: flex;
  flex-direction: column;
  flex-shrink: 0;
  gap: 4px;
  padding-bottom: 4px;
}

.meta-line {
  margin: 0;
  font-size: 11px;
  letter-spacing: 0.2px;
  color: var(--text-muted);
  text-overflow: ellipsis;
  white-space: nowrap;
}

.rail {
  display: flex;
  align-items: center;
  gap: 2px;
  /* 抵消 el-scrollbar__view 的 8px 内边距，让第一个图标与导航图标同一列（中心 27px） */
  margin-left: -6px;
  margin-right: -6px;
}

.rail-item {
  position: relative;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex-shrink: 0;
  width: 34px;
  height: 34px;
  padding: 0;
  border: none;
  border-radius: var(--radius-md);
  background: transparent;
  font: inherit;
  color: var(--text-regular);
  cursor: pointer;
  text-decoration: none;
  transition: background-color 0.16s var(--ease), color 0.16s var(--ease);
}

.rail-item:disabled {
  opacity: 0.5;
  cursor: default;
}

.rail-item:hover {
  color: var(--accent);
}

.rail-item.is-active {
  color: var(--accent);
}

/* —— 折叠：还原为 64px 图标栏 —— */
.sidebar.is-collapsed {
  width: 64px;
}

.is-collapsed .brand {
  display: none;
}

.is-collapsed .meta {
  display: none;
}

.is-collapsed .brand-sub,
.is-collapsed .nav-group-title,
.is-collapsed .nav-label,
.is-collapsed .nav-pin-mark {
  display: none;
}

.is-collapsed .nav-group-head {
  justify-content: center;
  min-height: 0;
  margin: 0 0 2px;
  padding: 0;
}

.is-collapsed .nav-group-head--action {
  width: 40px;
  height: 36px;
  padding: 0;
  border-radius: 10px;
}

.is-collapsed .nav-group-add {
  width: 32px;
  height: 32px;
  border-radius: 9px;
  opacity: 1;
}

.is-collapsed .sidebar :deep(.el-scrollbar__view) {
  align-items: center;
  padding: 4px 0 8px;
}

.is-collapsed .nav-group,
.is-collapsed .nav {
  align-items: center;
}

.is-collapsed .nav-group {
  /* 折叠后与旧图标栏一致：40px 方块、间距 8（分组标题隐藏，间距统一） */
  gap: 8px;
}

.is-collapsed .nav-group + .nav-group {
  margin-top: 8px;
}

.is-collapsed .nav-item {
  justify-content: center;
  gap: 0;
  width: 40px;
  height: 40px;
  padding: 0;
  border-radius: 10px;
}

.is-collapsed .nav-item-wrap {
  width: 40px;
}

.is-collapsed .nav-menu {
  display: none;
}

.is-collapsed .nav-update-dot {
  display: none;
}

.is-collapsed .bottom {
  align-items: center;
  padding: 0;
}

.is-collapsed .rail {
  flex-direction: column;
  gap: 8px;
  margin: 8px 0 0;
}

/* 折叠态与上面的导航方块同规矩：40×40，移入 / 选中都铺 --surface-2，图标转 --accent */
.is-collapsed .rail-item,
.is-collapsed .rail :deep(.theme-toggle) {
  width: 40px;
  height: 40px;
  border-radius: 10px;
}

.is-collapsed .rail-item:hover,
.is-collapsed .rail-item.is-active,
.is-collapsed .rail :deep(.theme-toggle:hover),
.is-collapsed .rail :deep(.theme-toggle:active) {
  background: var(--surface-2);
  color: var(--accent);
}
</style>
