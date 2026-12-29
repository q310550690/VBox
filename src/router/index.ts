// 应用路由（frontend-design.md §3）：侧栏 5 项 + 点播/直播/历史/收藏层级子页
// Tauri 文件路径下 hash 路由更稳，保持 createWebHashHistory。
//
// 路由层级：
//   /vod                          点播（父布局）
//     ├─ /vod                     点播首页
//     └─ /vod/search（SearchLayout）
//        ├─ /vod/search          点播搜索
//        └─ /vod/search/detail/... 点播详情
//   /live                         直播（父布局）
//     ├─ /live                    直播频道列表
//     └─ /live/detail/...         直播频道详情
//   /history（HistoryLayout）
//     ├─ /history                 历史记录
//     └─ /history/detail/...      历史详情（复用 DetailView）
//   /favorites（FavoritesLayout）
//     ├─ /favorites               收藏
//     └─ /favorites/detail/...    收藏详情（复用 DetailView）
//   /downloads /settings /local/:id 保持顶级单页
import { createRouter, createWebHashHistory } from 'vue-router'
import type { RouteRecordRaw } from 'vue-router'

import { rememberNavRoute } from './navMemory'

// 路由组件全部改为懒加载：首屏只编译/加载当前页面用到的模块。
// 之前这里是 21 个静态 import，首屏必须排队编译整个应用的模块图，
// dev 冷缓存下会因此拖出几十秒的 splash。
const VodLayout = () => import('@/layouts/VodLayout.vue')
const LiveLayout = () => import('@/layouts/LiveLayout.vue')
const CloudLayout = () => import('@/layouts/CloudLayout.vue')
const SearchLayout = () => import('@/layouts/SearchLayout.vue')
const HistoryLayout = () => import('@/layouts/HistoryLayout.vue')
const FavoritesLayout = () => import('@/layouts/FavoritesLayout.vue')
const VodView = () => import('@/views/vod/index.vue')
const CloudHomeView = () => import('@/views/cloud/index.vue')
const CloudSearchView = () => import('@/views/cloud/search.vue')
const CloudManageView = () => import('@/views/cloud/manage.vue')
const DetailView = () => import('@/views/detail/index.vue')
const LocalPlayerView = () => import('@/views/local-player/index.vue')
const SearchView = () => import('@/views/search/index.vue')
const LiveView = () => import('@/views/live/index.vue')
const LiveDetailView = () => import('@/views/live/detail.vue')
const FavoritesView = () => import('@/views/favorites/index.vue')
const HistoryView = () => import('@/views/history/index.vue')
const DownloadsView = () => import('@/views/downloads/index.vue')
const LogWindowView = () => import('@/views/log-window/index.vue')
const PluginDocsWindowView = () => import('@/views/plugin-docs-window/index.vue')
const PlayerWindowView = () => import('@/views/player-window/index.vue')
const SettingsView = () => import('@/views/settings/index.vue')
const PluginCenterView = () => import('@/views/plugins/PluginCenter.vue')
// /plugin/... 只匹配路由；真正的插件页面由 DefaultLayout 中常驻的 PluginHost 渲染，
// 这样切到收藏/历史/下载再回来不会卸载 iframe 与会话。
const PluginRoutePlaceholder = () => import('@/views/plugin/placeholder.vue')
const PluginWindowView = () => import('@/views/plugin-window/index.vue')

const routes: RouteRecordRaw[] = [
  { path: '/', redirect: '/vod' },
  {
    path: '/vod',
    component: VodLayout,
    meta: { nav: 'vod' },
    children: [
      {
        path: '',
        name: 'vod',
        component: VodView,
        meta: { title: '点播', nav: 'vod' },
      },
      {
        path: 'search',
        component: SearchLayout,
        meta: { title: '搜索', nav: 'vod' },
        children: [
          {
            path: '',
            name: 'vod-search',
            component: SearchView,
            meta: { title: '搜索', nav: 'vod', back: '/vod' },
          },
          {
            path: 'detail/:site/:id',
            name: 'vod-detail',
            component: DetailView,
            meta: { title: '详情', nav: 'vod', back: '/vod/search' },
          },
        ],
      },
    ],
  },
  {
    path: '/cloud',
    component: CloudLayout,
    meta: { nav: 'cloud' },
    children: [
      {
        path: '',
        name: 'cloud',
        component: CloudHomeView,
        meta: { title: '云盘', nav: 'cloud' },
      },
      {
        path: 'search/:keyword',
        name: 'cloud-search',
        component: CloudSearchView,
        meta: { title: '云盘搜索', nav: 'cloud', back: '/cloud' },
      },
      {
        path: 'manage/:accountId',
        name: 'cloud-manage',
        component: CloudManageView,
        meta: { title: '云盘管理', nav: 'cloud', back: '/cloud' },
      },
    ],
  },
  {
    path: '/live',
    component: LiveLayout,
    meta: { nav: 'live' },
    children: [
      {
        path: '',
        name: 'live',
        component: LiveView,
        meta: { title: '直播', nav: 'live' },
      },
      {
        path: 'detail/:group/:channel',
        name: 'live-detail',
        component: LiveDetailView,
        meta: { title: '直播详情', nav: 'live', back: '/live' },
      },
    ],
  },
  {
    path: '/history',
    component: HistoryLayout,
    meta: { nav: 'history' },
    children: [
      {
        path: '',
        name: 'history',
        component: HistoryView,
        meta: { title: '历史记录', nav: 'history' },
      },
      {
        path: 'detail/:site/:id',
        name: 'history-detail',
        component: DetailView,
        meta: { title: '详情', nav: 'history', back: '/history' },
      },
    ],
  },
  {
    path: '/favorites',
    component: FavoritesLayout,
    meta: { nav: 'favorites' },
    children: [
      {
        path: '',
        name: 'favorites',
        component: FavoritesView,
        meta: { title: '收藏', nav: 'favorites' },
      },
      {
        path: 'detail/:site/:id',
        name: 'favorites-detail',
        component: DetailView,
        meta: { title: '详情', nav: 'favorites', back: '/favorites' },
      },
    ],
  },
  {
    path: '/local/:id',
    name: 'local-player',
    component: LocalPlayerView,
    meta: { title: '本地播放', nav: 'downloads', back: '/downloads' },
  },
  {
    path: '/downloads',
    name: 'downloads',
    component: DownloadsView,
    meta: { title: '下载', nav: 'downloads' },
  },
  {
    path: '/player-window',
    name: 'player-window',
    component: PlayerWindowView,
    meta: { title: '播放器' },
  },
  {
    path: '/plugins',
    name: 'plugin-center',
    component: PluginCenterView,
    meta: { title: '插件中心', nav: 'plugin' },
  },
  {
    path: '/plugin/:key/:page?',
    name: 'plugin',
    component: PluginRoutePlaceholder,
    meta: { title: '插件', nav: 'plugin' },
  },
  // 插件独立窗口（由侧栏弹窗按钮通过 Tauri 创建，不套主布局）
  {
    path: '/plugin-window/:key/:page?',
    name: 'plugin-window',
    component: PluginWindowView,
    meta: { title: '插件窗口' },
  },
  {
    path: '/settings',
    name: 'settings',
    component: SettingsView,
    meta: { title: '设置', nav: 'settings' },
  },
  // 独立运行日志窗口（由 Rust 打开，不经过主布局）
  {
    path: '/log-window',
    name: 'log-window',
    component: LogWindowView,
    meta: { title: '运行日志', nav: 'settings' },
  },
  // 独立插件开发文档窗口（由 Rust 打开，不经过主布局）
  {
    path: '/plugin-docs-window',
    name: 'plugin-docs-window',
    component: PluginDocsWindowView,
    meta: { title: '插件开发文档' },
  },
  { path: '/:pathMatch(.*)*', redirect: '/vod' },
]

const router = createRouter({
  history: createWebHashHistory(),
  routes,
  // 页面滚动实际发生在内容区的 el-scrollbar 里（不是 window），这条只约束 window：
  // 每页独立的滚动位置由 layouts/default 按路由 fullPath 记忆/恢复。
  scrollBehavior: () => ({ top: 0 }),
})

// 离开详情页时先让后端暂停播放：KeepAlive 会缓存详情页，组件的
// onDeactivated / 路由监听在极端时序下可能晚于布局 DOM 移动；
// 这里在导航确认前直接调 player_pause 兜底，避免切到设置/其它菜单后声音还在继续。
const DETAIL_ROUTE_NAMES = new Set(['vod-detail', 'history-detail', 'favorites-detail'])
router.beforeEach((to, from) => {
  if (!DETAIL_ROUTE_NAMES.has(String(from.name ?? ''))) return
  // 详情页之间互相切换时由新详情页直接接管播放，异步 pause 可能误伤新播放器。
  if (DETAIL_ROUTE_NAMES.has(String(to.name ?? ''))) return
  void import('@/api')
    .then((api) => {
      if (api.isTauri) void api.playerPause().catch(() => {})
    })
    .catch(() => {})
})

// 每个一级菜单记住最后停留的页面，供侧栏点击时恢复。
router.afterEach((to, from, failure) => {
  if (!failure) rememberNavRoute(to, from)
})

export default router
