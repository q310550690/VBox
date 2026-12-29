<!-- 默认布局（AppShell）：自定义标题栏 + 侧栏 + 内容区。
     层级只用颜色区分：外壳（TitleBar / SideNav）一层底色，内容区一层更深底色；
     不做留白/阴影/分割线，也不放全局 TopBar。 -->
<script setup lang="ts">
import { onMounted, onUnmounted } from 'vue'
import { RouterView, useRoute, useRouter } from 'vue-router'
import * as api from '@/api'
import { navTarget } from '@/router/navMemory'
import TitleBar from './components/TitleBar.vue'
import SideNav from './components/SideNav.vue'
import NoticeToast from './components/NoticeToast.vue'
import PluginHost from '@/views/plugin/PluginHost.vue'

const router = useRouter()
const route = useRoute()

/** 焦点是否在可编辑元素内（此时不拦截 "/"，避免影响输入） */
function isEditableFocus(): boolean {
  const el = document.activeElement
  if (!(el instanceof HTMLElement)) return false
  const tag = el.tagName.toLowerCase()
  return tag === 'input' || tag === 'textarea' || tag === 'select' || el.isContentEditable
}

/** 全局快捷键：/ 搜索；Alt+1..5 一级菜单（含云盘）；Alt+, 设置（输入框内 Alt 组合键仍生效） */
function onKeydown(event: KeyboardEvent) {
  if (event.defaultPrevented || event.repeat) return

  if (event.key === '/' && !event.ctrlKey && !event.metaKey && !event.altKey) {
    if (isEditableFocus()) return
    event.preventDefault()
    void router.push('/vod/search')
    return
  }

  if (!event.altKey || event.ctrlKey || event.metaKey) return
  const currentNav = String(route.meta.nav ?? '')
  const linkTo = (nav: string, fallback: string): string =>
    currentNav === nav ? fallback : navTarget(nav, fallback)
  const targets: Record<string, string> = {
    Digit1: linkTo('vod', '/vod'),
    Digit2: linkTo('cloud', '/cloud'),
    Digit3: linkTo('live', '/live'),
    Digit4: linkTo('history', '/history'),
    Digit5: linkTo('downloads', '/downloads'),
    Comma: linkTo('settings', '/settings'),
  }
  const target = targets[event.code]
  if (!target) return
  event.preventDefault()
  void router.push(target)
}

onMounted(() => {
  window.addEventListener('keydown', onKeydown)
  // 仅保留一次原生背景状态查询用于首屏探针；实际材质由后端按持久化偏好在窗口创建时应用，
  // 前端 store.init() 只负责同步 CSS 类与主题明暗，不再重复 apply。
  void api.windowBackdrop()
})
onUnmounted(() => window.removeEventListener('keydown', onKeydown))
</script>

<template>
  <div class="app-shell">
    <!-- 背景层：视频洞只在这层挖，内容层（包括插件 iframe）不会被一起裁掉，
         这样插件可以在 mpv 画面上叠加自己的 DOM UI。 -->
    <div class="app-backdrop" aria-hidden="true" />
    <TitleBar />
    <div class="app-body">
      <SideNav />
      <div class="app-main">
        <NoticeToast />
        <!-- 外壳不再提供滚动容器：滚动条下沉到每个页面（PageScroll），
             页面被 KeepAlive 缓存时滚动位置随页面 DOM 一起保留。
             不要在外层包 Transition：KeepAlive 切换缓存布局时会移动 DOM，
             Transition 的 leave 回调会在已移走的节点上执行，触发
             `el[leaveCbKey] is not a function` / parentNode 为 null 并卡死路由。 -->
        <main class="app-content">
          <RouterView v-slot="{ Component }">
            <KeepAlive
              :include="[
                'VodLayout',
                'CloudLayout',
                'LiveLayout',
                'HistoryLayout',
                'FavoritesLayout',
              ]"
            >
              <component :is="Component" />
            </KeepAlive>
          </RouterView>
          <PluginHost />
        </main>
      </div>
    </div>
  </div>
</template>

<style scoped>
/* 外壳统一底色；内容区仅用更深的底色区分层级 */
/* 播放时 .app-backdrop / .app-content::before 用 evenodd clip-path 挖出播放器「视频洞」：
   - html/body/#app 透明（base.css），洞内不绘制任何内容 → 露出下层 libmpv 原生子窗口；
   - 洞外仍由 --shell-bg / --content-bg 正常绘制，窗口观感不变；
   - 变量由 usePlayer 以 CSS 像素 / 视口坐标写入 documentElement，默认 0（无洞）；
   - 洞不再裁整个 .app-shell：侧栏/内容/插件 iframe 都绘制在背景层之上，
     视频区域里的插件 DOM（信息流文案、点赞等）可以正常叠加。 */
.app-shell {
  position: relative;
  display: flex;
  flex-direction: column;
  height: 100vh;
  width: 100vw;
  overflow: hidden;
  background: transparent;
}
.app-backdrop {
  position: absolute;
  inset: 0;
  z-index: 0;
  pointer-events: none;
  background: var(--shell-bg);
  transition: var(--transition-color);
  clip-path: var(--vbox-hole-clip, polygon(
    evenodd,
    0 0,
    100% 0,
    100% 100%,
    0 100%,
    0 0,
    var(--vbox-hole-x, 0px) var(--vbox-hole-y, 0px),
    var(--vbox-hole-x, 0px) calc(var(--vbox-hole-y, 0px) + var(--vbox-hole-h, 0px)),
    calc(var(--vbox-hole-x, 0px) + var(--vbox-hole-w, 0px))
      calc(var(--vbox-hole-y, 0px) + var(--vbox-hole-h, 0px)),
    calc(var(--vbox-hole-x, 0px) + var(--vbox-hole-w, 0px)) var(--vbox-hole-y, 0px),
    var(--vbox-hole-x, 0px) var(--vbox-hole-y, 0px)
  ));
}

.app-body {
  position: relative;
  z-index: 1;
  flex: 1;
  display: flex;
  min-height: 0;
  overflow: hidden;
  background: transparent;
}

.app-main {
  flex: 1;
  display: flex;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
  overflow: hidden;
  background: transparent;
  transition: var(--transition-color);
}

.app-content {
  flex: 1;
  min-height: 0;
  position: relative;
  overflow: hidden;
  isolation: isolate;
  background: transparent;
  border-top-left-radius: var(--radius-lg);
  border-bottom-left-radius: var(--radius-lg);
  transition: var(--transition-color);
}
.app-content::before {
  content: '';
  position: absolute;
  inset: 0;
  z-index: -1;
  pointer-events: none;
  background: var(--content-bg);
  border-radius: inherit;
  transition: var(--transition-color);
  clip-path: var(--vbox-hole-content-clip, polygon(
    evenodd,
    0 0,
    100% 0,
    100% 100%,
    0 100%,
    0 0,
    var(--vbox-hole-content-x, 0px) var(--vbox-hole-content-y, 0px),
    var(--vbox-hole-content-x, 0px)
      calc(var(--vbox-hole-content-y, 0px) + var(--vbox-hole-content-h, 0px)),
    calc(var(--vbox-hole-content-x, 0px) + var(--vbox-hole-content-w, 0px))
      calc(var(--vbox-hole-content-y, 0px) + var(--vbox-hole-content-h, 0px)),
    calc(var(--vbox-hole-content-x, 0px) + var(--vbox-hole-content-w, 0px))
      var(--vbox-hole-content-y, 0px),
    var(--vbox-hole-content-x, 0px) var(--vbox-hole-content-y, 0px)
  ));
}
</style>
