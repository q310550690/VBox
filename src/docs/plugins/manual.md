# VBox 插件开发手册

本手册按「从零到上架」的顺序讲解如何写一个 VBox 应用型插件。接口语义以《VBox 应用型插件规范 v1.1》为准，类型声明见 `vbox-api.d.ts`（当前宿主 SDK 1.14.0）。

> 状态：插件管理、运行时（沙箱 iframe 与 `window.vbox` 注入）、内嵌播放（`player.embed` / `player.surface`）、宿主控制条（`player.controls`，含章节进度条与悬停画面预览，SDK 1.13.0）、字幕/音轨轨道（`player.tracks`）、插件播放缓存（`player.cache`，SDK 1.12.0）、弹幕（`danmaku`）、统一文件选择（`files.pick`）、图片批量预取（`media.prefetch`）、受控视频预览流（`media.stream`）、登录（`auth.login`，SDK 1.14.0 新增 `auth.token` 令牌捕获）、会话滤镜（`filters`）、收藏与历史（`history` / `favorites`）、系统时钟（`system.clock`）、SDK UI Kit（`ui.kit`）与开发者模式均已实现。调用能力前先用 `vbox.supports()` 检测，并为不支持的情况准备降级界面。

完整可运行示例位于 `VBox-plugins` 仓库的 `plugins/vbox-hello/`：它演示网络、媒体、播放、下载、滤镜、存储与开发者模式的常用用法及降级处理，并通过 `player.embed` 与宿主 libmpv 演示竖屏视频流的上下滑动切换；既可以通过开发者模式直接打开目录调试，也可以使用 `vbox-hello` 插件包安装运行。

## 1. 你需要会什么

- HTML / CSS / JavaScript 或 TypeScript；可以用 Vue、React、Svelte 或原生 JS，任选熟悉的前端栈。
- 构建工具建议 Vite。插件最终交付的是一个普通静态站点加 `plugin.json`。
- 不需要写 Rust，不需要了解 Tauri，也不需要碰 VBox 内部的 Vue 组件。

你交付的东西：

```
douyin-1.0.0.vboxpkg
├─ plugin.json        插件清单（id、版本、权限、导航）
└─ dist/              构建产物（index.html + assets）
```

## 2. 从零创建插件

### 2.1 目录结构

```
vbox-douyin/
├─ package.json
├─ vite.config.ts
├─ plugin.json
├─ index.html
└─ src/
   ├─ main.ts
   ├─ App.vue
   └─ vbox-api.d.ts     从 VBox 文档复制的类型声明
```

### 2.2 Vite 配置

```ts
import { defineConfig } from 'vite'
import vue from '@vitejs/plugin-vue'

export default defineConfig({
  base: './',
  plugins: [vue()],
  build: {
    outDir: 'dist',
    assetsDir: 'assets',
    sourcemap: false,
  },
})
```

关键点：

- `base: './'` 必须设置，否则构建出的 `/assets/...` 绝对路径在宿主的插件协议下会 404。
- 使用 Vue 的预编译 SFC，不要引入带运行时模板编译器的构建；CSP 禁止 `eval` / `new Function`。
- 路由用 hash 路由：Vue Router 用 `createWebHashHistory()`，React Router 用 `createHashRouter()` 或手动监听 `hashchange`。不要用 history 模式。
- 字体、图标、图片随包构建，不要引用外部 CDN（CSP 不允许）。
- 开发阶段无需额外修改 Vite 配置：在 VBox 开发者模式中把目录和 `http://localhost:5173` 一起登记即可走 dev server（`npm run dev`），VBox 会自动注入 `window.vbox`、保持 Vite HMR，并监听 `plugin.json` 变化自动重载。

### 2.3 入口 HTML

```html
<!doctype html>
<html lang="zh-CN">
  <head>
    <meta charset="UTF-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1.0" />
    <title>抖音</title>
    <link rel="stylesheet" href="./src/style.css" />
  </head>
  <body>
    <div id="app"></div>
    <script type="module" src="./src/main.ts"></script>
  </body>
</html>
```

不要写内联 `<script>`、`onclick="..."` 或 `javascript:` 链接：这些会被 CSP 拦截。

### 2.4 最小清单

```json
{
  "manifestVersion": 1,
  "id": "com.example.douyin",
  "name": "抖音",
  "version": "1.0.0",
  "sdk": "^1.0.0",
  "entry": "dist/index.html",
  "icon": "dist/icon.png",
  "description": "在 VBox 中刷抖音",
  "author": { "name": "你的名字", "url": "https://example.com" },
  "homepage": "https://github.com/example/vbox-douyin",
  "rating": "G",
  "permissions": ["net", "media", "player", "download", "storage"],
  "net": [
    "www.douyin.com",
    "*.douyin.com",
    "*.douyinvod.com",
    "*.douyinpic.com"
  ],
  "contributes": {
    "nav": [
      { "id": "home", "title": "抖音", "icon": "video", "page": "home" }
    ]
  }
}
```

- `id` 用反向域名风格，安装后不能变；它是存储、Cookie 和权限的隔离键。
- `sdk` 写成宿主 SDK 的语义范围，例如 `^1.0.0`。
- `permissions` 只写真正用到的；`net` 只写真正访问的主机。权限越多、白名单越宽，用户的安装确认页越不信任。
- `rating` 可选，声明插件分级：`G`（全年龄，默认）或 `R18`（也接受 `ALL` / `全年龄` 并归一化为 `G`）。插件默认按全年龄处理；只有显式声明 `"rating": "R18"` 的插件才受 VBox 插件中心「显示 R18 插件」开关控制——开关默认关闭，关闭时 R18 插件完全隐藏，开启前会弹出协议与法律法规提示，确认后才显示。仅 R18 插件显示醒目的 `R18` 标记。
- `contributes.nav` 的 `page` 决定侧栏点击后 iframe 的 hash 路由（`#/home`）。一个插件可以提供多个导航项，共用一个 SPA。
- 开发期可在清单里加 `"dev": { "url": "http://localhost:5173" }` 指定 Vite dev server；VBox 开发者模式里填写的地址优先级更高。打包发布时该字段可保留或删除，正式安装运行不会使用它。

## 3. 页面骨架与导航

### 3.1 一个最小页面

```ts
// src/main.ts
import './style.css'

function currentPage(): string {
  // 例：#/home -> home；#/detail/123 -> detail/123
  return location.hash.replace(/^#\/?/, '').split('?')[0] || 'home'
}

function render() {
  const page = currentPage()
  const root = document.querySelector<HTMLDivElement>('#app')!
  if (page === 'home') root.innerHTML = '<h1>推荐</h1><p>首页内容</p>'
  else root.innerHTML = `<h1>页面</h1><p>${page}</p>`
}

window.addEventListener('hashchange', render)
render()
```

- 侧栏点击 `home` 时宿主会把 iframe 定位到 `#/home`。请让入口页同时处理首次加载时已有 hash 的情况。
- 尽量在一个 SPA 里用 hash 路由切换页面，不要重新加载 iframe；重新加载会丢失页面状态和播放中的表面。
- 页面的标题、返回按钮、底部 tab 等由插件自己绘制；VBox 只提供侧栏入口和外层容器。

### 3.2 使用主题 token

宿主的 token 已注入 iframe 的 `:root`。直接引用变量即可，不要写死颜色：

```css
:root {
  font-family: var(--font-family);
}

/* 页面根背景保持透明，透出 VBox app-content 的背景与亚克力效果 */
.page {
  min-height: 100vh;
  padding: var(--space-4);
}

.card {
  background: var(--surface-card);
  color: var(--text);
  border: 1px solid var(--border-light);
  border-radius: var(--radius-lg);
  padding: var(--space-3);
  box-shadow: var(--shadow-1);
}

.btn {
  height: 36px;
  padding: 0 var(--space-3);
  border: 0;
  border-radius: var(--radius-pill);
  background: var(--accent);
  color: var(--text-on-accent);
  cursor: pointer;
}

.btn:focus-visible {
  outline: none;
  box-shadow: var(--ring);
}

/* 暗色下的微调：优先用 token，确实需要特殊处理时用 data-vbox-theme */
[data-vbox-theme='dark'] .cover {
  filter: brightness(0.92);
}
```

主题切换时 token 会自动变化，不需要刷新页面；需要通知 canvas / WebGL 时监听：

```ts
const off = vbox.theme.onChange((mode) => {
  // 'light' | 'dark'
  rebuildPalette(mode)
})
```

支持的完整 token 表见规范第 8 节。不要使用 `--el-*` 内部变量；公开的 SDK UI Kit 类名（`.vbox-*`）是稳定接口。

### 3.3 背景透明与亚克力

插件页面的根背景必须保持透明，这样 VBox 的 `.app-content` 背景才能透出来；开启亚克力效果时，`.app-content` 变为透明并露出窗口毛玻璃，插件页面也能一起透出玻璃效果。Windows 上内嵌 mpv 仍画在主窗口的原生表面上，由透明 WebView 挖洞露出视频区域；视频流插件应把挖空元素固定在页面根节点，不随内容滚动/切换移动，并用 DOM 封面与淡入淡出过渡遮挡切换过程（宿主不再做自动滚动冻结帧）。播放内嵌视频不会把整个应用外壳切换成不透明。

- 宿主容器、iframe 元素和插件文档的 `html` / `body` 都不设置背景色；VBox 注入的基础样式会强制 `html, body { background: transparent !important; }`。
- 不要给 `html`、`body`、`#app` 或全屏根容器设置不透明背景（例如 `background: var(--bg)` 铺满整页）。需要背景、卡片或面板时，把背景放在局部容器上并使用 `--surface-card`、`--surface-2` 等主题 token。
- 进入全屏的视频流、播放器等沉浸式页面时，可以给该页面自己的舞台容器设置深色背景；普通内容页不要用全屏不透明遮罩把 VBox 背景盖住。

### 3.4 使用 SDK UI Kit（SDK 1.3.0）

宿主随 SDK 注入公开样式 `<style id="vbox-ui-kit">`，提供与 VBox 首页一致的卡片样式，插件不需要复制一份。该样式与 VBox 前端共用同一份源文件（`src/styles/vbox-ui-kit.css`），原生组件也直接使用这些 `.vbox-*` 类：

```html
<!-- 也可以直接用 vbox.ui.posterCard() 创建同样结构的 DOM -->
<div class="vbox-poster-grid">
  <div class="vbox-poster-card" role="button" tabindex="0">
    <span class="vbox-poster-card__cover">
      <img class="vbox-poster-card__img" src="..." alt="" />
      <span class="vbox-poster-card__badge">共 95 集</span>
      <span class="vbox-poster-card__progress"><span class="vbox-poster-card__progress-fill" style="width: 35%"></span></span>
    </span>
    <span class="vbox-poster-card__meta">
      <span class="vbox-poster-card__title">短剧标题</span>
      <span class="vbox-poster-card__line">现代 · 甜宠</span>
      <span class="vbox-poster-card__line vbox-poster-card__line--desc">简介…</span>
    </span>
  </div>
</div>
```

```ts
// 需要先检测：if (vbox.supports('ui.kit'))
const grid = document.querySelector('.vbox-poster-grid')!
grid.appendChild(
  vbox.ui.posterCard({
    title: '短剧标题',
    cover: await vbox.media.image({ url: rawCover }),
    badge: '共 95 集',
    subtitle: '现代 · 甜宠',
    description: '简介…',
    progress: 35,
    onOpen: () => openPlay(item),
  }),
)
```

- 公开类名：`vbox-card`、`vbox-panel`（`--inset`）、`vbox-tag`、`vbox-toolbar`（`__sep` 为胶囊内竖线分隔）、`vbox-icon-btn`、`vbox-segmented`（`--inset` / `--wrap` / `.is-scrollable`，配合 `vbox-segmented__viewport`、`vbox-segmented__item` / `.is-active` / `.is-muted`、`vbox-segmented__count` / `--alert`）、`vbox-page-scroll`（`--fill`）、`vbox-page-fixed`（固定分割整屏：统一 `padding: var(--space-4)` / `gap: var(--space-4)`，搭配 `vbox-page-scroll` 时禁用外层滚动，顶部导航与下方内容区固定在一屏内）、`vbox-page-content`（滚动页内容壳，同 `padding` / `gap`）、`vbox-page-body`（顶部导航下方主体区，撑满剩余高度）、`vbox-page-head`（`is-sticky` / `is-wrap`，配合 `__lead` / `__tools`）、`vbox-page-header`（`__back` / `__back--titled` / `__back-sep` / `__title` / `__name` / `__sep` / `__meta` / `__spacer` / `__tools`，与 VBox 点播详情页一致的浮动胶囊顶部：无标题为 40px 圆形返回胶囊，有标题时用 `__back--titled` 把返回箭头、`__back-sep` 竖线与标题合并进同一胶囊，右侧为工具胶囊）、`vbox-poster-grid`、`vbox-poster-card` 及其 BEM 元素（`__cover` / `__img` / `__fallback` / `__badge` / `__actions` / `__action` / `__progress` / `__progress-fill` / `__meta` / `__title` / `__line` / `__line--desc`）、`vbox-poster-skeleton`（`__cover` / `__line` / `__line--short`）、`vbox-skeleton`。样式完全由 token 驱动，自动适配亮/暗主题；`.vbox-toolbar` 内的 `.vbox-icon-btn` 自动使用 32px 紧凑样式。
- `vbox.ui.kitVersion` 返回 UI Kit 版本（当前 `1.3.0`，`1.2.0` 新增视频插件共享评论抽屉 / 选集面板 `.vbox-video-*` 样式，`1.3.0` 新增评论回复列表样式 `.vbox-video-comment-replies` / `.vbox-video-comment-reply*`）；`vbox.supports('ui.kit')` 用于检测宿主是否支持。使用 `@vbox/ui-kit` 的 `VideoCommentDrawer` 时，传入 `loadReplies(comment, cursor)` 与 `submitReply(comment, text, replyTo)` 即可展开、分页加载和发表评论回复；评论数据可携带 `replyCount` / `parentId`。
- 视频插件图标统一使用 `@vbox/ui-kit` 的 `AppIcon`：普通态 `weight="linear"`，选中 / 开启态 `weight="line-duotone"`（已点赞、收藏、追更、预约、关注、当前评论/弹幕 Tab、开启弹幕等）；选中色沿用各控件原有主题色，不额外覆盖 `--solar-secondary-opacity`（保持 Solar 默认值）。

## 4. 开发期预览与 mock

开发早期或没有 VBox 时可以先用浏览器预览界面（真实 VBox 已支持应用型插件宿主与开发者模式）。浏览器里没有 `window.vbox`，需要一个仅用于开发的 mock；**不要把 mock 打进发布包**。

```ts
// DEV ONLY：src/dev-mock.ts，在开发环境入口里条件调用
export function installDevMock() {
  if (window.vbox) return // 在真实宿主里跳过
  const data = new Map<string, string>()
  ;(window as any).vbox = {
    app: {
      id: 'com.example.douyin',
      name: '抖音',
      version: '1.0.0',
      sdkVersion: '1.14.0',
      hostVersion: '0.0.0-dev',
      isDev: true,
      windowKind: 'main',
    },
    system: {
      clock: async () => {
        const now = new Date()
        const pad = (v: number) => String(v).padStart(2, '0')
        return {
          epochMs: now.getTime(),
          time: `${pad(now.getHours())}:${pad(now.getMinutes())}:${pad(now.getSeconds())}`,
          utcOffsetMinutes: -now.getTimezoneOffset(),
          timeZone: 'Local',
        }
      },
    },
    supports: () => true,
    theme: {
      mode: 'light',
      tokens: {},
      onChange: () => () => {},
    },
    ui: {
      toast: (msg: string) => console.log('[toast]', msg),
      confirm: async () => true,
      copyText: (text: string) => navigator.clipboard.writeText(text),
      openUrl: (url: string) => window.open(url, '_blank'),
    },
    log: { debug: console.debug, info: console.info, warn: console.warn, error: console.error },
    net: {
      json: async (url: string) => (await fetch(url)).json(),
      text: async (url: string) => (await fetch(url)).text(),
      request: async (req: any) => {
        const res = await fetch(req.url, { method: req.method, headers: req.headers })
        return { status: res.status, statusText: res.statusText, headers: {}, data: await res.text(), url: res.url }
      },
    },
    media: {
      image: async (source: any) => (typeof source === 'string' ? source : source.url),
      stream: async () => { throw new Error('mock: media.stream 不可用') },
    },
    player: {
      play: async () => { throw new Error('mock: player 不可用') },
      mount: async () => { throw new Error('mock: player.mount 不可用') },
    },
    download: {
      create: async () => { throw new Error('mock: download 不可用') },
      list: async () => [],
      get: async () => null,
      pause: async () => {},
      resume: async () => {},
      cancel: async () => {},
      retry: async () => {},
      onChange: () => () => {},
    },
    filters: { list: async () => [], apply: async () => {}, clear: async () => {} },
    storage: {
      get: async (key: string) => (data.has(key) ? JSON.parse(data.get(key)!) : undefined),
      set: async (key: string, value: unknown) => { data.set(key, JSON.stringify(value)) },
      remove: async (key: string) => { data.delete(key) },
      clear: async () => { data.clear() },
      keys: async () => [...data.keys()],
    },
    auth: { openLogin: async () => { throw new Error('mock: auth 不可用') } },
  }
}
```

注意：

- 浏览器 mock 的 `fetch` 受 CORS 限制，只适合本机或允许 CORS 的测试接口；真实 VBox 里由宿主代发请求，没有 CORS 问题，但受 `net` 白名单限制。
- mock 不需要模拟全部 API，只模拟当前页面用到的部分即可；用 `Object.assign` 或 `as any` 写都行。
- 开发者模式：点击侧栏「插件」标题右侧的 + 打开插件中心，在左侧「开发者模式」中添加包含 `plugin.json` 的目录（例如 `VBox-plugins` 仓库的 `plugins/vbox-hello/`）；支持一次选择或粘贴多个目录批量登记，可同时登记多个开发插件。登记信息会持久化到 `<app_data_dir>/extensions.json`，重启 VBox 后自动恢复。推荐同时填写 Vite dev server 地址（如 `http://localhost:5173`，仅支持 `http://localhost` / `http://127.0.0.1`），也可以写在 `plugin.json` 的 `dev.url` 中；填写后 VBox 会从 dev server 加载入口页面并保留 Vite HMR，修改源码无需 build。留空时则加载目录中的 `dist/` 构建产物。一次添加多个目录时需留空 dev server 地址，添加后可在列表中为每个插件分别设置。
- 修改 `plugin.json` 或目录模式下的入口文件后，VBox 会自动刷新清单并重载当前插件页，也可以手动点击「刷新清单」；插件页在开发服务器变化或清单变更后会自动重新载入。开发插件的 `vbox.app.isDev` 为 `true`，权限同样以清单为准；开发插件的 `vbox.storage` 数据隔离在 `<app_data_dir>/extensions-dev-data/<dev key>/`，不会污染同 id 的正式安装插件。

## 5. 网络：`vbox.net` 与 `vbox.media.image`

### 5.1 请求接口

```ts
async function fetchFeed(cursor = 0) {
  try {
    const data = await vbox.net.json<{ list: FeedItem[]; next: number }>(
      'https://www.douyin.com/aweme/v1/web/tab/feed/',
      {
        method: 'GET',
        query: { count: 10, cursor },
        headers: {
          'User-Agent': navigator.userAgent,
          Referer: 'https://www.douyin.com/',
        },
      },
    )
    return data
  } catch (err: any) {
    if (err?.code === 'E_HTTP' && err.details?.status === 401) {
      // 未登录：引导去登录（auth.login）
      return { list: [], next: cursor }
    }
    if (err?.code === 'E_NOT_ALLOWED') {
      vbox.ui.toast('接口域名未在插件的 net 白名单中', { type: 'error' })
    }
    throw err
  }
}
```

约定回顾：

- 用 `vbox.net.request()` 时可以自己检查 `status`（4xx/5xx 不会 reject）；`json()` / `text()` 在非 2xx 时抛 `E_HTTP`。
- `body` 传对象前先 `JSON.stringify`，并设置 `Content-Type: application/json`。表单用 `new URLSearchParams({ ... })`，宿主会自动补 `Content-Type`。
- 二进制用 `responseType: 'bytes'`，返回 `ArrayBuffer`。
- **Cookie 不用手动处理**：宿主会带上该插件容器的 Cookie；不要试图通过 `document.cookie` 或请求头 `Cookie` 读写（会被拒绝）。
- 白名单以主机名为准：请求 `https://www.douyin.com/...` 需要 `www.douyin.com` 或 `*.douyin.com`（通配不匹配裸域）。重定向的每一跳也必须在白名单里。
- 不要在插件里用 `fetch` / `XMLHttpRequest` / `WebSocket`，CSP 会拦截；`vbox.net` 是唯一的远程网络入口。

### 5.2 图片

```ts
const cover = await vbox.media.image({
  url: item.coverUrl,
  referer: 'https://www.douyin.com/',
})
coverEl.src = cover

// 批量预取（可选 cache: 'auto' | 'refresh' | 'no-store'，ttlSec: 60–604800）
if (vbox.supports('media.prefetch')) {
  const batch = await vbox.media.prefetch(
    list.slice(0, 12).map((row) => ({ url: row.cover, referer: 'https://www.douyin.com/' })),
    { cache: 'auto', ttlSec: 86400, concurrency: 6 },
  )
  // batch.urls 与输入顺序一致；batch.loaded / batch.failed 为预加载计数
}
```

- 直接 `<img src="https://...">` 会被 CSP 拦截；远程图片一律经 `vbox.media.image()` 换成宿主代理地址。
- 返回地址有时效（至少 10 分钟）；不要持久化到存储里，渲染时重新获取即可。宿主磁盘缓存默认 1 天（`Cache-Control: public, max-age=86400`），并限制 64 MB / 512 文件按时间淘汰；需要刷新用 `{ cache: 'refresh' }`，不希望落缓存用 `{ cache: 'no-store' }`。
- `media.prefetch` 一次最多 64 张，默认在插件页用 `Image` 按并发数（1–16，默认 6）预加载；`load: false` 仅解析地址。单张失败只计入 `failed`。
- 支持传入 `headers` / `userAgent`，Cookie 由宿主自动附带；缓存键按 URL + 生效请求头隔离，不会串用其它插件的登录态。

### 5.3 视频预览流（`media.stream`，已实现）

如果只想在 iframe 里用 `<video>` 做一个轻量预览（不需要 mpv 滤镜/字幕），使用已实现的 `media.stream`：

```ts
if (vbox.supports('media.stream')) {
  const stream = await vbox.media.stream({
    url: item.playUrl,
    referer: 'https://www.douyin.com/',
  })
  video.src = stream.url
  // 切换或离开页面时：stream.release()
}
```

HLS 清单里的分片域名也要在 `net` 白名单里；宿主会把清单里的地址改写成代理地址。主播放（需要 VBox 的 mpv、滤镜、字幕、下载）仍应走 `vbox.player`，不要用 `<video>` 冒充。

## 6. 播放器接入

### 6.1 覆盖层播放

最简单的接入：点播放按钮，交给 VBox 播放覆盖层。

```ts
async function playItem(item: FeedItem) {
  try {
    const handle = await vbox.player.play({
      url: item.playUrl,
      referer: 'https://www.douyin.com/',
      headers: { 'User-Agent': navigator.userAgent },
      title: item.title,
      startSec: 0,
    })
    handle.on('state', (state) => {
      // 'opening' | 'playing' | 'paused' | 'ended' | 'error' | 'idle'
      updatePlayButton(state)
    })
    handle.on('progress', ({ time, duration }) => {
      if (duration) updateProgress(time / duration)
    })
    handle.on('ended', () => {
      // 自动播下一个：再次调用 vbox.player.play()
    })
    handle.on('error', (err) => {
      vbox.ui.toast(`播放失败：${err.message}`, { type: 'error' })
    })
  } catch (err: any) {
    vbox.ui.toast(err?.message ?? '播放失败', { type: 'error' })
  }
}
```

要点：

- 覆盖层由 VBox 绘制控件，插件不要自己画进度条/音量条；播放时插件页仍在后台存活。
- `vbox.player.prefetch(source)` 可在后台预下载并解密 CENC 加密 MP4 到共享缓存，之后 `play()` 同地址 + `decryptKey` 直接命中，不打断当前播放；调用前检查该方法存在（旧宿主可能没有）。
- `handle.on('progress')` 载荷包含 `time` / `duration` / `percent` / `bufferSpeedBps`（当前网络缓冲速度，字节/秒；0 表示未知或未在下载），可用来显示播放器 HUD 的实时网速。
- `play()` 会接管当前 VBox 原生播放（全局只有一路播放器）。
- 用 `vbox.filters.apply(['artcnn'])` 可以在覆盖层里使用已安装的滤镜包（见第 8 节）。
- 需要把 mpv 画面直接嵌在插件页面的某个元素里（例如竖屏视频流的每一张卡片）时，给 `play()` 传 `options.element`，见 6.2。

### 6.2 内嵌到页面元素（`player.embed`）

`vbox.player.play()` 传入 `options.element` 时进入内嵌模式：**mpv 不是 iframe 里的 `<video>`，而是宿主窗口上的一块原生画面**。宿主把 mpv 画面画在指定元素的矩形位置，插件页面通过透明 iframe 叠在画面之上，因此作者名、点赞、播放按钮等 DOM 仍然正常显示和响应点击。调用前用 `vbox.supports('player.embed')` 判断。

```ts
const screen = card.querySelector<HTMLElement>('.video-screen')!

if (vbox.supports('player.embed')) {
  const handle = await vbox.player.play(
    {
      url: item.playUrl,
      referer: 'https://www.douyin.com/',
      title: item.title,
    },
    {
      element: screen, // 透明占位元素：画面画在它的位置，DOM 叠在上面
      muted: true,
      volume: 100,
    },
  )
  handle.on('progress', ({ percent }) => updateProgress(percent))
  handle.on('error', (err) => vbox.ui.toast(err.message, { type: 'error' }))
} else {
  // 旧版 VBox 没有内嵌能力：降级为覆盖层播放
  const handle = await vbox.player.play({ url: item.playUrl, title: item.title })
}
```

要点：

- **元素就是播放画面**：占位元素本身不渲染视频像素，不要在里面放 `<video>`，也不要给元素或页面根节点设置不透明背景。它的背景保持透明，mpv 画面才露得出来。
- **几何自动跟随，固定挖空区**：SDK 在句柄存活期间逐帧测量元素的 `getBoundingClientRect()` 并上报宿主；窗口缩放和 CSS 动画时画面会跟着元素走。竖向切换请把挖空元素固定在页面根节点，不随卡片滚动/切换移动；宿主已移除滚动冻结帧，切换过程由插件 DOM 封面与淡入淡出过渡遮挡。宿主会把矩形限制在 iframe 可见区域内，元素完全移出视口或尺寸为 0 时画面隐藏。
- **单实例全局播放**：整个 VBox 同一时间只有一路原生 mpv。再次调用 `player.play()` 会接管当前播放；切换卡片时建议先 `await handle.stop()` 再播新卡片，或用旧的 `handle.stop()` 后创建新句柄（当前 `play` 句柄没有 `setSource`）。
- **控制与事件**：返回的仍是 `VBoxPlaybackHandle`，`play/pause/toggle/seek/setVolume/setMuted/setRate/stop` 和 `state/progress/ended/error` 事件都可用；`muted`、`volume`、`rate` 会在起播后生效。
- **自管理可见性**：内嵌模式不会替你做 `autoPause`。上下滑动时由插件监听滚动停稳或 `IntersectionObserver`，决定停止旧句柄并播放新卡片；切换期间用封面过渡遮住固定挖空区。信息流推荐 `muted: true`，用户点击后 `handle.setMuted(false)`。
- **元素尺寸**：内嵌模式始终按比例完整显示；`fit: 'cover'` 裁剪、`setSource()` 换片源、`setFit()` 与 `autoPause` 请使用下面的 `player.surface` 表面 API。
- **与覆盖层互斥**：覆盖层和嵌入画面共享同一个全局播放器；打开任一方都会停止另一方。关闭视频流或离开插件页时记得 `stop()`。

### 6.3 竖屏视频流示例（`player.embed` + 固定挖空区）

完整实现见 `VBox-plugins` 仓库的 `plugins/vbox-douyin` 与 `plugins/vbox-hongguo` 的 `src/pages/HomePage.vue`；`plugins/vbox-hello` 只演示最小 `player.embed` 调用。竖屏信息流不依赖 `<video>`：

- 外层 `.feed-viewport` 开启 `scroll-snap-type: y mandatory`，每张 `.feed-slide` 占满视口并设置 `scroll-snap-align: start`；页面根节点放置一个固定的透明 `.feed-screen` 挖空元素（不随滚动移动）。
- 卡片只渲染封面、文案、点赞按钮与进度条等 DOM 叠层；封面淡入淡出使用 50ms 过渡，拖动/滚动/自动切换时显示相邻卡片封面，新视频真正 `playing` 后至少保持 100ms 再淡出封面露出视频。
- 所有切换都复用同一个固定 `.feed-screen` 调用 `vbox.player.play(source, { element: screen, muted: true })`；切换前先递增播放令牌并 `stop()` 旧句柄，忽略旧句柄的迟到事件。
- 滚轮、拖拽、方向键、触摸滑动只驱动滚动/卡片位移；拖动未达到切换阈值松手时平滑回弹到原视频且不重新打开播放器。宿主不再自动隐藏/暂停 mpv，也不提供滚动冻结帧。
- 进度条读取 `handle.on('progress')` 的 `percent`/`time`/`duration`；静音按钮调用 `handle.setMuted(...)`；关闭浮层时 `stop()` 句柄并清空令牌。
- 视频素材可以随插件包提供；需要远程视频源、自定义 Header 或 Cookie 时，仍使用 `vbox.player.play` 的 `source` 字段（或把素材随包提供）。不要用 iframe 内 `<video>` 冒充 mpv 信息流。

### 6.4 宿主播放器控制条（`player.controls`，已实现）

插件布局阶段声明需要的按钮与选项，由宿主在视频区底部渲染 VBox 原版 `PlayerControls`：

```ts
if (vbox.supports('player.controls')) {
  const controls = await vbox.player.controls.mount({
    buttons: ['prev', 'play', 'next', 'loop', 'episodes', 'danmaku', 'enhance', 'quality', 'rate', 'volume', 'fullscreen'],
    episodes: [{ title: '第1集' }, { title: '第2集' }],
    activeEpisode: 0,
    qualities: [
      { id: '1080p', label: '1080P', detail: '1920×1080 · H.264' },
      { id: '720p', label: '720P', detail: '1280×720 · H.264' },
    ],
    activeQuality: '1080p',
    danmaku: true,
    // 章节进度条（SDK 1.9.0）：章节起点/终点与标题；image 为可选章节封面（SDK 1.13.0）
    chapters: [
      { startSec: 0, endSec: 95, title: '开场', image: 'https://example.com/ch0.jpg' },
      { startSec: 95, endSec: 420, title: '正片' },
    ],
    // 高能进度条（SDK 1.9.0）：按时间分布 0-1 热度采样点
    highlightPoints: [
      { timeSec: 0, value: 0.1 },
      { timeSec: 120, value: 0.85 },
      { timeSec: 360, value: 0.35 },
    ],
    // 进度条悬停画面预览（SDK 1.13.0）：按时间轴排列的雪碧图
    preview: {
      intervalSec: 3,
      sheets: [
        { url: 'https://example.com/sprite-0.jpg', cols: 5, rows: 5, cellWidth: 240, cellHeight: 136, frameCount: 25 },
        { url: 'https://example.com/sprite-1.jpg', cols: 5, rows: 5, cellWidth: 240, cellHeight: 136, startSec: 75, frameCount: 12 },
      ],
    },
  })
  controls.on('action', (action) => {
    // prev / next / replay / episodes / select-episode / toggle-loop / toggle-danmaku /
    // toggle-mini-progress / select-quality / set-intro / set-outro / set-danmaku-* 等由插件执行，再用 update() 回写状态。
    if (action.type === 'next') { /* 切换下一集 */ }
  })
  // 加载/切集阶段声明 loading，控制条保持显示；切集前即使已自动隐藏也会先显示
  await controls.update({ loading: true })
  await controls.update({ loading: false })
  // 跟随宿主控制条整体显隐（自绘顶栏/信息区/HUD 用）
  const offVisibility = vbox.player.controls.onVisibility((visible) => {
    root.classList.toggle('is-ui-hidden', !visible)
  })
}
```

- 播放/暂停、进度拖拽、音量/静音、倍速、全屏和 `enhance` 会话滤镜浮层由宿主直接执行；`episodes` 驱动选集浮层，`qualities` 驱动分辨率浮层（`activeQuality` 为选中项 id）。
- `episodesExternal: true` 时「选集」按钮不打开宿主内置选集浮层，点击改为向插件派发 `episodes` action；插件可借此打开自绘选集弹窗（旧宿主会忽略该字段并保留内置浮层作为降级）。
- 弹幕按钮默认悬停展开宿主弹幕设置浮层（显示区域、字体 `danmakuFontFamily`：默认/黑体/宋体/楷体/圆体、粗细 `danmakuFontWeight`：细体/中等/粗体、颜色 `danmakuColor`、不透明度、滚动速度、字号），点击按钮切换开关；`danmakuSettings: true` 仅为兼容保留。监听 `set-danmaku-font-family` / `set-danmaku-font-weight` / `set-danmaku-color` 等 action 并回写 `update()`。弹幕按钮收进「更多操作」后仍保留同一弹幕设置二级浮层。
- 控制条自动隐藏规则：只有真正进入播放（`playing` 且有画面、未暂停、未缓冲）后，鼠标空闲约 2.8 秒才自动隐藏；加载、切集、暂停、缓冲、播完时保持可见。切集/切推荐时先通过 `controls.update({ loading: true })`（以及 `activeEpisode`/`episodes` 变化）让宿主立即显示控制条，开始播放后再关闭 `loading` 交给宿主倒计时。
- 控制条显隐与悬停：
  - 插件不要自己实现一套与宿主不同步的显隐计时器；用 `vbox.player.controls.onVisibility(listener)` 订阅整体显隐（SDK 也维护 `<html data-player-controls="visible|hidden">` 和全屏属性 `data-player-fullscreen`；旧宿主可退回 `window.addEventListener('vbox:controls-visible', ...)`）。
  - 插件自绘 UI（顶栏、左下信息/选集区、右侧互动栏等）容器加 `data-vbox-controls-hover` 属性，SDK 自动跟踪指针悬停并通过 `hovering` 通知宿主暂停自动隐藏倒计时；也可以手动 `controls.update({ hovering: true/false })`（自动与手动值取或）。
- 先检测 `vbox.supports('player.controls')`；缺失时退回覆盖层播放以保留宿主原版控件。打开自己的抽屉/弹层时调用 `controls.setHidden(true)`，关闭后恢复；`controls.destroy()` 或页面卸载会移除控制条并清理会话滤镜。
- 启用 `enhance` 按钮需要 `filters` 权限；按钮只能取 `vbox-api.d.ts` 中的 `VBoxPlayerControlButton` 列表（含 `mini-progress`）。
- 章节进度条与高能进度条（SDK 1.9.0）：`chapters`（最多 200 项，`startSec` 必填，`endSec` / `title` 可选）在进度条上渲染章节起点刻度，悬停提示显示章节名与时间；`highlightPoints`（最多 600 项，`value` 0-1）在进度条上方绘制热度曲线并在悬停时显示高能百分比。通过 `controls.update({ chapters, highlightPoints })` 整体替换，传 `[]` 清除；旧宿主会忽略未知字段，可直接传入但建议用 `vbox.supports('player.controls')` 检测能力并准备降级。
- 章节封面与悬停画面预览（SDK 1.13.0）：`chapters[].image` 可传章节封面 http(s) URL；`preview` 传 `{ intervalSec, sheets }`，每张拼图 `{ url, cols, rows, cellWidth, cellHeight, startSec?, frameCount? }`（`intervalSec` 为帧间隔秒；`startSec` 缺省按前序拼图顺延，`frameCount` 缺省为 `cols × rows`；最多 64 张拼图、总帧数不超过 5000）。宿主按悬停时间显示对应缩略帧、时间与章节名；无 `preview` 或图片失败时退回章节封面或紧凑文字提示。`controls.update({ preview: null })` 可清除；旧宿主忽略该字段，原有进度条交互不变。
- 播放倍速（SDK 1.10.0）：`vbox.player.play(source, { rate })` 与 `vbox.player.mount(element, source, { rate })` 支持 `rate`（0.25–4，默认 1），`handle.setRate(rate)` 可随时调整；宿主控制条点击倍速后执行并派发 `rate` action（`value` 为裁剪后的倍速），插件监听后只同步本地偏好即可，不需要再次调用 `setRate`。旧宿主会忽略 `options.rate`，`setRate` 方法可能不存在，调用前检查类型。

### 6.5 表面 API（`player.surface`，已实现）

```ts
const slot = card.querySelector<HTMLElement>('.video-slot')!

if (vbox.supports('player.surface')) {
  const surface = await vbox.player.mount(slot, playSource, {
    fit: 'cover',       // 'contain'（默认）| 'cover'
    muted: true,
    volume: 100,
    autoPause: true,    // 可见比例 < 50% / 页面隐藏时暂停，恢复后不自动续播
  })
  surface.on('state', (state) => updateIcon(state))
  // 信息流换片：await surface.setSource(nextSource)
  // 动态切换填充：await surface.setFit('contain')
  // 用户离开：await surface.destroy()
} else {
  // 降级：player.embed / 覆盖层 player.play
}
```

- 与 `player.embed` 一样，`element` 只是透明占位，mpv 画面在宿主窗口层；宿主逐帧测量元素矩形并自动同步。每插件只能有一个表面，重复 `mount()` 返回 `E_BUSY`；`destroy()` 释放后可重新挂载。需要无闪烁竖向切换时，把表面固定在页面根节点不随内容滚动，并在切换内容上叠加封面做淡入淡出过渡。
- `setFit()` 动态切换填充；`setSource()` 保持表面与位置不变换片源并重新进入起播；`stop()` 停止但保留表面，`destroy()` 停止并释放。
- `autoPause: true` 时元素可见面积低于 50%、iframe/页面隐藏时宿主暂停播放；恢复可见不会自动续播，由插件决定何时 `play()`。`autoPause: false` 则保持播放只隐藏画面。
- `play()` 会先释放本插件当前表面；被接管的表面句柄后续操作 reject `E_PLAYER` 并收到 `state: 'idle'`。

### 6.5.1 字幕与音轨（`player.tracks`，已实现）

```ts
if (vbox.supports('player.tracks')) {
  const tracks = await vbox.player.tracks.get()
  // tracks.audioTracks / subtitleTracks / activeAudioId / activeSubtitleId

  await vbox.player.tracks.setAudio('2')
  await vbox.player.tracks.setSubtitle('no') // 'no' = 关闭字幕

  const picked = await vbox.player.tracks.pickSubtitle() // 宿主原生字幕选择框；取消 null
  // 或先统一选文件，再加载本会话选过的路径：
  const file = await vbox.files.pick({
    title: '选择字幕',
    filters: [{ name: '字幕', extensions: ['srt', 'ass', 'vtt'] }],
  })
  if (file) await vbox.player.tracks.addSubtitle(file.path)

  const off = vbox.player.tracks.onChange((next) => renderTracks(next))
  off()
}
```

- `get()` 返回当前插件原生播放的轨道（来自 mpv `track-list`）；没有活动播放时返回空快照。切换不存在的 id 返回 `E_NOT_FOUND`，无活动播放返回 `E_PLAYER`；需要 `player` 权限。
- `pickSubtitle()` 选完即加载并返回 `{ path, name }`；`addSubtitle(path)` 只允许本会话通过宿主文件选择器选过的路径，iframe 重载或会话切换后白名单清空。

### 6.5.2 统一文件选择（`vbox.files.pick`，需 `files` 权限）

```ts
const file = await vbox.files.pick({
  title: '选择本地字幕',
  filters: [{ name: '字幕文件', extensions: ['srt', 'ass', 'vtt'] }],
})
if (file) {
  // { path, name, size }
  await vbox.player.tracks.addSubtitle(file.path)
}

const files = await vbox.files.pickMultiple({ filters: [{ name: '图片', extensions: ['png', 'jpg', 'webp'] }] })
```

- `pick()` 取消返回 `null`，`pickMultiple()` 取消返回 `[]`；只返回用户明确选择的普通文件。标题 ≤ 80 字符、最多 8 个过滤器、每个过滤器最多 16 个扩展名（字母数字，长度 1–16）。
- 插件沙箱仍无法直接读文件内容；路径只能交给需要本地路径的宿主能力（如 `addSubtitle`，且另受本会话选择白名单限制）。不要持久化或泄露本地路径。

### 6.5.3 系统时钟（`vbox.system.clock`，已实现）

```ts
if (vbox.supports('system.clock')) {
  const clock = await vbox.system.clock()
  // clock.time 形如 '10:32:16'，可直接做播放器右上角时钟
  renderClock(clock.time)
}
```

- `clock()` 返回 `{ epochMs, time, utcOffsetMinutes, timeZone }`：宿主当前 UTC 毫秒时间戳、宿主本地 `HH:mm:ss`、相对 UTC 的分钟偏移（东为正）和 IANA 时区名（未知为空串）。
- 纯本地读取，无权限要求；调用前用 `vbox.supports('system.clock')` 检测。旧宿主可降级为浏览器本地 `new Date()` 格式化。

### 6.5.4 插件播放缓存（`vbox.player.cache`，SDK 1.12.0，需 `player` 权限）

用于缓存剧集详情、解析结果、短期播放地址等可重新获取的数据，独立落盘、不占 `vbox.storage` 配额：

```ts
if (vbox.supports('player.cache')) {
  await vbox.player.cache.set('detail:123', detail, { ttlSec: 7 * 86400 })
  const hit = await vbox.player.cache.get<typeof detail>('detail:123')
  if (hit) renderDetail(hit.value) // hit 还带 savedAt / expiresAt（Unix 毫秒）

  await vbox.player.cache.set('play:123|sid-1|HD', playback, {
    ttlSec: 7 * 86400,
    expiresAt: playback.expiresAt, // 与 now + ttlSec 取较早值
  })
  const keys = await vbox.player.cache.keys()
  await vbox.player.cache.remove('detail:123')
  await vbox.player.cache.clear()
} else {
  // 旧宿主退化为 vbox.storage，自行控制条目数与 TTL
}
```

- 键 1–128 字符（禁止控制字符）；值必须是 JSON 兼容值；单值序列化后 ≤ 1 MB；总容量 ≤ 8 MB / 256 条，超限按 `savedAt` 淘汰最旧条目。`ttlSec` 默认 86400 秒，超出 60–604800 会夹到范围；`expiresAt` 为绝对毫秒时间戳，实际过期时间取二者较早值，已过期不会写入。
- `get()` 对不存在或已过期条目返回 `null`；`keys()` 只返回未过期键。缓存不加密，不要存 Cookie、账号密码等长期凭据；播放地址过期/失败时仍需失效并重新解析。
- 旧宿主没有 `vbox.player.cache`，调用前用 `vbox.supports('player.cache')` 判断；宿主会按插件隔离缓存文件，卸载插件时随插件数据清除。

### 6.6 弹幕叠加层（`vbox.danmaku`，已实现）

```ts
if (vbox.supports('danmaku')) {
  const danmaku = await vbox.danmaku.mount({
    items: [{ id: '1', timeMs: 800, text: '前方高能', mode: 'rtl' }],
    enabled: true,
    speed: 150,
    fontSize: 16,
    fontFamily: 'default',
    fontWeight: 600,
    color: '#ffffff',
  })
  await danmaku.addItems([{ timeMs: 1200, text: '顶部弹幕', mode: 'top', color: '#ffcc66' }])
  await danmaku.setEnabled(danmakuVisible)
  // 切集时 setItems(nextList)；卸载时 destroy()
}
```

- 宿主用 `danmaku` 库把弹幕叠加在原生播放器上，跟随宿主播放进度自动显隐、暂停与 seek；VBox 原生播放器的弹幕也改为使用同一组件与库（不再走 mpv ASS 字幕）。
- `timeMs` 毫秒；`mode` 支持 `rtl` / `ltr` / `top` / `bottom`，也兼容 B 站数值（4 底部、5 顶部）；`color` 可传 `0xRRGGBB` 或 CSS 颜色。最多 10000 条，单条文本截断 200 字符。
- 全局外观支持 `fontFamily`（`default` / `sans` / `serif` / `kai` / `round`）、`fontWeight`（100-900）与 `color`；单条 `item.color` 优先。文本中的 `[笑哭]`、`[赞]` 等平台表情码会转为 Emoji 并附带 Emoji 字体回退。
- 切集用 `setItems()`（重置游标），分页/新发用 `addItems()`（按 id 或时间+文本去重）；打开插件自己的抽屉/弹层时可 `setEnabled(false)`；`update()` 可更新 `enabled` / `speed` / `fontSize` / `opacity` / `area` / `fontFamily` / `fontWeight` / `color`；`destroy()` 或 iframe 卸载移除。需要 `player` 权限，同一插件会话只允许一个弹幕层。

## 7. 下载：`vbox.download`

```ts
async function downloadItem(item: FeedItem) {
  // 简单去重：先看已有任务
  const tasks = await vbox.download.list()
  const existing = tasks.find((t) => t.url === item.playUrl && t.status !== 'failed' && t.status !== 'cancelled')
  if (existing) {
    vbox.ui.toast('这个视频已经在下载队列里了')
    return
  }

  const task = await vbox.download.create({
    url: item.playUrl,
    title: item.title,
    cover: item.coverUrl,
    referer: 'https://www.douyin.com/',
  })
  vbox.ui.toast('已加入下载队列', { type: 'success' })
  console.log('download task', task.id)
}

const off = vbox.download.onChange((task) => {
  // 插件页存活时收到创建/状态/进度变化（进度最多每秒 2 次）
  renderTask(task)
})
```

- 任务进入 VBox 全局下载队列，关闭插件页后继续下载；重新打开页面时用 `list()` 恢复显示。
- 插件只能看到自己创建的任务；`pause / resume / cancel / retry` 的参数是本插件任务 id。
- `title` 必填；下载目录由 VBox 下载设置决定，插件不能指定任意路径。
- 不要用 `vbox.net` 拉大文件自己保存——插件没有文件系统权限，也用不了持久存储；下载一律走 `vbox.download`。
- 去重由插件自己处理，宿主不会自动合并同 URL 的任务。

## 8. 滤镜：`vbox.filters`

```ts
const packs = await vbox.filters.list()
// 例：[{ id: 'artcnn', name: 'ArtCNN', kind: 'shader', enabled: true, ... }]

// 在本插件的播放会话里附加滤镜包（按顺序追加在 VBox 全局滤镜之后）
await vbox.filters.apply(['artcnn', 'cas'])
// 取消附加（不影响 VBox 全局滤镜设置）
await vbox.filters.clear()
```

- `apply()` 接受的是**已安装滤镜包的 id**，不是 GLSL 源码或 lavfi 字符串；不能注入任意滤镜代码。
- 插件会话滤镜 = VBox 全局已启用滤镜 + 插件附加的滤镜包；插件不能停用全局滤镜。
- `apply` / `clear` 对当前和之后本插件的原生播放生效（覆盖层或表面）；页面刷新/卸载后附加列表清空，需要重新应用。
- 这些滤镜只作用于 mpv 播放。iframe 里的 `<video>` 不走 VBox 滤镜管线，只能用 CSS 滤镜或 WebGL；不要把 CSS 效果说成 VBox 滤镜。
- 如果用户没装你依赖的滤镜包，`apply` 会以 `E_NOT_FOUND` 失败；先 `list()` 检查并在界面上引导用户去 VBox 设置安装，不要自动安装或下载滤镜包（那不是插件权限内的能力）。

## 9. 存储：`vbox.storage`

```ts
type HistoryItem = { id: string; title: string; cover: string; at: number }

async function remember(item: HistoryItem) {
  const history = (await vbox.storage.get<HistoryItem[]>('history')) ?? []
  history.unshift(item)
  await vbox.storage.set('history', history.slice(0, 100))
}

async function loadHistory() {
  return (await vbox.storage.get<HistoryItem[]>('history')) ?? []
}
```

- 键名只允许字母、数字、`.`、`_`、`-`，长度 1–128；值必须是 JSON 兼容数据；`undefined` 不能存。
- 每插件总配额 5 MB，单值 1 MB；超限会得到 `E_STORAGE_QUOTA`，写入不会部分生效。
- 存储按插件 `id` 隔离，更新插件时保留，卸载时删除。
- 存储不加密，不要存密码、令牌、Cookie 等敏感数据；登录态由宿主管理。
- 不要用 `localStorage` / `IndexedDB`：沙箱是不透明源，它们不可用。

## 9.1 收藏与历史：`vbox.history` / `vbox.favorites`（SDK 1.2.0，`library` 权限）

插件可以把收藏和观看历史同步到 VBox 的「收藏 / 历史记录 / 下载」统一页面，用户在对应页面按来源下拉框（点播 / 直播 / 云盘 / 插件名）筛选管理。

```ts
// 记录/更新观看历史（同一 id 覆盖；记录归属当前插件）
await vbox.history.record({
  id: 'series-123',
  name: '示例短剧',
  cover: 'https://example.com/cover.jpg',
  epIndex: 2,
  epTitle: '第 3 集',
  positionSec: 95,
  durationSec: 1200,
})
const history = await vbox.history.list()
await vbox.history.remove('series-123')

// 收藏
await vbox.favorites.add({ id: 'series-123', name: '示例短剧', cover: 'https://example.com/cover.jpg' })
const favorites = await vbox.favorites.list()
const liked = await vbox.favorites.check('series-123')
await vbox.favorites.remove('series-123')
```

- 需要在 `plugin.json` 的 `permissions` 中声明 `library`；未声明时调用返回 `E_PERMISSION_DENIED`。
- 调用前可用 `vbox.supports('history')` / `vbox.supports('favorites')` 检测宿主能力并准备降级。
- 记录存储在 VBox 宿主的收藏 / 历史 SQLite 中，来源为 `plugin:<插件 id>`；卸载插件不会自动删除这些记录；插件只能读写自己的记录。
- 点击插件来源的收藏/历史记录时，VBox 会打开对应插件页面。

## 10. 登录（`auth.login`，已实现）

登录需要宿主提供 `auth.login` 能力；在支持之前，需要登录才能工作的插件应检测能力并提示用户升级 VBox。

```ts
if (vbox.supports('auth.login')) {
  const { success } = await vbox.auth.openLogin({
    url: 'https://www.douyin.com/',
    readyCookie: 'sessionid', // 判定登录成功的 Cookie 名，默认 sessionid
    timeoutSecs: 180,
    autoClickText: '登录',     // 可选：自动点击文字匹配的登录入口，直接展示扫码/验证码弹窗
  })
  if (!success) {
    // 用户取消或超时
  } else {
    // 窗口关闭后自己验证是否登录成功
    const me = await vbox.net.json('https://www.douyin.com/aweme/v1/web/aweme/me/')
    updateLoginState(me)
  }
  const { loggedIn } = await vbox.auth.status()
  // 退出登录：await vbox.auth.logout()
}
```

- 登录窗口由 VBox 打开，使用按插件隔离的 Cookie 容器；用户自己扫码、输入验证码。插件看不到 Cookie。
- **token 体系站点（SDK 1.14.0，需 `vbox.supports('auth.token')`）**：有些站点登录态存在 `localStorage` / `sessionStorage` 而不是 Cookie（例如人人视频的 `localStorage.token = {"value":"...","exp":...}`）。传入 `readyTokenKey` 即可让宿主在登录窗口中捕获令牌：

```ts
if (vbox.supports('auth.login') && vbox.supports('auth.token')) {
  const result = await vbox.auth.openLogin({
    url: 'https://example.com/login',
    readyTokenKey: 'token',   // 该 Web Storage 键非空即视为登录成功
    tokenStorage: 'local',    // 默认 local；也可用 'session'
    tokenPath: 'value',       // 键值是 JSON 时取 value 字段；省略会尝试 value/token/accessToken 等
    timeoutSecs: 180,
    autoClickText: '登录',
  })
  if (result.success && result.token) {
    // 插件把 token 放到自己的业务请求头里（例如 token / Authorization）
  }
  // 重新打开应用后可读取宿主持久化的令牌：
  const token = await vbox.auth.getToken()  // string | null
  // 退出登录会同时清空 Cookie 容器与令牌：await vbox.auth.logout()
}
```

- token 模式下宿主会先清掉登录窗里该键残留的旧令牌，避免退出后重新登录捕获到失效令牌；`openLogin` 成功后令牌同时持久化到 `extensions-data/<id>/auth-token.json`，`status()` 的 `loggedIn` 在 Cookie 或令牌任一非空时为 `true`。插件不得把 token 写日志或放进展示缓存。
- 登录后，宿主会在该插件命中白名单的请求里自动附带 Cookie；视频 CDN 需要的 Referer / Cookie、播放和下载请求也一样。
- 登录页和跳转域名必须在 `net` 白名单里；把 OAuth 相关域名提前写进清单。
- 不要在插件 iframe 里嵌入登录页：`frame-src 'none'` 会拦截，而且站点通常会禁止被 iframe 嵌入。
- 站点反爬/验证码/设备风控由站点决定，插件不得绕过；如果网页登录后仍拿不到播放地址，可能需要用户手动提供 Cookie 或该站点不支持通过插件访问。

## 11. 打包、导入与发布

### 11.1 打包

1. `npm run build`，确认 `dist/index.html` 中引用的资源是 `./assets/...` 相对路径。
2. 让插件根目录同时包含 `plugin.json` 和 `dist/`，然后只压缩这两项：

```bash
# Linux / macOS（Windows 可用 PowerShell Compress-Archive 或 7-Zip）
cd vbox-douyin
zip -r ../douyin-1.0.0.vboxpkg plugin.json dist
```

3. 计算摘要，交给仓库索引或直链下载者校验：

```bash
sha256sum douyin-1.0.0.vboxpkg
# Windows PowerShell: Get-FileHash .\douyin-1.0.0.vboxpkg -Algorithm SHA256
```

要求：

- `plugin.json` 必须在 ZIP 根目录；包内不要放 `node_modules`、源码、测试或本地配置。
- 删除旧构建产物再打包，避免把旧版资源带进去；文件名用 `<id>-<version>.vboxpkg` 只是约定，不是强制格式。
- 更新插件时递增 `version`；如果新增了权限或 `net` 主机，用户会被再次要求确认。
- 图标：256×256 的 PNG/WebP/JPG，≤ 1 MB，放在包内并在清单里用相对路径引用。

### 11.2 本地导入

在插件中心（侧栏「插件」标题右侧 +）点击「本地安装」选择 `.vboxpkg`，核对安装确认页上的插件名、版本、作者、权限和白名单主机，然后确认。安装失败会显示具体校验原因；首次安装完成后插件会默认加入左侧边栏，卡片按钮变为「打开」。

已安装插件的卡片展开「详情」后可在「插件设置」中单独配置网络代理（跟随全局 / 直连 / 系统代理 / 自定义代理）和逐项启用或禁用权限。设置只对该插件生效并立即应用到宿主侧的权限校验；已打开的插件页面刷新后会同步最新权限列表。关闭某项权限后，对应 API 返回 `E_PERMISSION_DENIED`，效果等同清单未声明该权限。开发者模式中的开发插件同样可在卡片上点击「设置」配置代理和权限。

### 11.3 发布到插件仓库

把 `.vboxpkg` 上传到 HTTPS 可访问的位置（如 GitHub Releases），然后提供一个仓库索引 JSON：

```json
{
  "schemaVersion": 1,
  "plugins": [
    {
      "id": "com.example.douyin",
      "name": "抖音",
      "summary": "在 VBox 中刷抖音",
      "categories": ["影音娱乐"],
      "icon": "https://cdn.example.com/douyin.png",
      "homepage": "https://github.com/example/vbox-douyin",
      "versions": [
        {
          "version": "1.0.0",
          "sdk": "^1.0.0",
          "download": "https://github.com/example/vbox-douyin/releases/download/v1.0.0/douyin-1.0.0.vboxpkg",
          "sha256": "（64 位十六进制摘要）",
          "size": 1234567,
          "publishedAt": "2026-01-01T00:00:00Z",
          "permissions": ["net", "media", "player", "download", "storage"],
          "net": ["www.douyin.com", "*.douyin.com", "*.douyinvod.com", "*.douyinpic.com"]
        }
      ]
    }
  ]
}
```

- `categories` 用于插件中心的分类筛选（最多 6 项，每项 1–24 个字符）；省略时前端按名称/简介回退分类。
- 索引中的权限与白名单只用于安装前预览，最终以包内 `plugin.json` 为准。
- `sha256` 在仓库安装中必填；宿主校验失败会拒绝安装。
- 用户把仓库地址添加到 VBox 后即可浏览和安装；仓库必须是 HTTPS。
- v1 没有发布者签名，仓库主人对索引中的下载地址负责；不要从未知来源安装插件。

## 12. 调试与排错

- 日志：`vbox.log.info(...)` 会出现在 VBox 运行日志里，前缀 `[plugin:<id>]`；不要在日志里输出 Cookie/手机号/令牌。
- 错误处理：统一检查 `err.code`；`err.message` 适合直接展示给用户，但逻辑判断用 `code`。
- CSP 报错：控制台出现 `Refused to load...` 通常是引用了外部 CDN、内联脚本、直接 `<img src="https://...">` 或直接 `fetch`；改用 `vbox.media.image`、`vbox.net`，并确保脚本/样式随包分发。
- 网络失败：先确认主机是否在 `net` 白名单（注意 `*.example.com` 不匹配 `example.com`），再看状态码；不要在不允许时尝试绕过白名单。
- 白屏/脚本不执行：检查 `base: './'`、入口文件和资源路径；`eval` / `new Function` 被 CSP 禁止（Vue 运行时模板编译器会用到）。
- 页面导航失效：不要用 history 路由和 `history.pushState`，用 hash 路由；不要使用 `target="_blank"`。
- 播放没有画面：`player.embed` 需要宿主支持（先检查 `vbox.supports('player.embed')`）；确认占位元素有非零尺寸、在 iframe 可见区域内且页面根节点透明；播放错误看 `handle.on('error')`。信息流里不要用 `<video>` 冒充 mpv。
- 控制条不显示/切集后闪隐：检查是否声明了 `loading: true`、是否在切集前同步 `activeEpisode`/`episodes`，并确认用 `onVisibility` 同步自绘 UI；只在真正播放后由宿主自动隐藏。
- 独立窗口没有接力状态：确认 `vbox.app.windowKind === 'popup'`（旧宿主看 hash `?handoff=1`）、共享 `vbox.storage` 快照已写入且未过期，且没有保存播放地址/密钥；独立窗口是新的 iframe 会话，不共享内存状态。
- 切插件后页面/播放状态异常：宿主会保活最近多个插件 iframe（切走时暂停播放），不要假设切走会触发卸载清理；恢复显示时重新同步控制条/表面/播放状态。
- 修改样式后界面仍是旧样子：Vite dev server 可能缓存了 CSS/JS transform，重启插件 dev server 与 VBox 再验证。

常见错误码与处理：

| 错误码 | 常见原因 | 处理 |
| --- | --- | --- |
| `E_PERMISSION_DENIED` | 清单没有授予对应权限，或用户停用了插件 | 检查 `permissions`，引导用户查看插件权限 |
| `E_NOT_ALLOWED` | 主机不在 `net` 白名单、设置了被禁止的请求头 | 补全白名单；移除 `Cookie` / `Host` 等头 |
| `E_NOT_FOUND` | 滤镜包 id 拼错或未安装；任务不属于本插件 | 先 `list()`；使用自己任务 id |
| `E_BUSY` | 播放器或表面正忙（已有播放/表面） | 先停止旧句柄；同一个插件同时只保留一路原生播放 |
| `E_PLAYER` | 片源无法打开；对已停止句柄操作 | 监听 `error` 事件；为句柄状态做保护 |
| `E_STORAGE_QUOTA` | 超过 5 MB 配额 | 清理旧记录、压缩数据 |
| `E_HTTP` | 接口返回 4xx/5xx | 检查 `err.details.status`，处理登录失效/限流 |

## 13. 一个完整的最小插件

`plugin.json`：

```json
{
  "manifestVersion": 1,
  "id": "com.example.hello",
  "name": "Hello",
  "version": "1.0.0",
  "sdk": "^1.0.0",
  "entry": "dist/index.html",
  "permissions": ["storage"],
  "contributes": {
    "nav": [{ "id": "hello", "title": "Hello", "icon": "box", "page": "hello" }]
  }
}
```

`dist/index.html`：

```html
<!doctype html>
<html lang="zh-CN">
  <head>
    <meta charset="UTF-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1.0" />
    <title>Hello</title>
    <link rel="stylesheet" href="./style.css" />
  </head>
  <body>
    <main class="page">
      <h1>Hello，VBox</h1>
      <p id="meta"></p>
      <button id="count" class="btn" type="button">点我 +1</button>
    </main>
    <script type="module" src="./app.js"></script>
  </body>
</html>
```

`dist/style.css`：

```css
.page {
  min-height: 100vh;
  padding: var(--space-5);
  color: var(--text);
}
h1 {
  font-size: var(--fs-display);
  margin: 0 0 var(--space-3);
}
.btn {
  height: 36px;
  padding: 0 var(--space-4);
  border: 0;
  border-radius: var(--radius-pill);
  background: var(--accent);
  color: var(--text-on-accent);
  cursor: pointer;
}
```

`dist/app.js`：

```js
const meta = document.querySelector('#meta')
const button = document.querySelector('#count')

meta.textContent = `${vbox.app.name} v${vbox.app.version} · SDK ${vbox.app.sdkVersion}`
meta.dataset.theme = vbox.theme.mode

let count = (await vbox.storage.get('count')) ?? 0
button.textContent = `点我 +1（${count}）`

button.addEventListener('click', async () => {
  count += 1
  button.textContent = `点我 +1（${count}）`
  await vbox.storage.set('count', count)
  vbox.ui.toast(`已点击 ${count} 次`, { type: 'success' })
})

vbox.theme.onChange((mode) => {
  meta.dataset.theme = mode
})
```

打包时把 `plugin.json` 和 `dist/` 放在 ZIP 根目录即可。这个插件只有一个导航项「Hello」、只申请 `storage` 权限、不需要网络，是验证安装与权限流程的最小样本。

## 14. 实战经验：沉浸式播放插件

以下经验来自 `vbox-hongguo`（红果短剧）等沉浸式信息流插件的开发与调试，适用于任何依赖宿主 mpv 画面、宿主控制条和自绘全屏 UI 的插件。

### 14.1 控制条与自绘 UI 的显隐由宿主统一

- 不要复制或猜测宿主控制条的显隐计时器。宿主控制条只在真正播放（`playing` 且有画面、未暂停、未缓冲）后，鼠标空闲约 2.8 秒才会自动隐藏；加载、切集、暂停、缓冲、播完、鼠标悬停在控制条或插件 UI 上时必须保持可见。
- 切集/切换推荐短剧/解析片源的整个阶段用 `controls.update({ loading: true })`；播放真正开始后再传 `false`。同时更新 `episodes` / `activeEpisode` / `qualities` / `activeQuality`，让宿主即使原本已隐藏控制条也先重新显示。
- 自绘顶栏、信息区、选集条、互动栏等容器加 `data-vbox-controls-hover`，SDK 自动跟踪指针悬停并更新 `hovering`；需要手动控制时再用 `update({ hovering })`（两者取或）。不要把悬停判断写成一堆全局 `pointermove` + `getBoundingClientRect()` 矩形计算。
- 插件自己的 UI 跟随宿主控制条显隐：用 `vbox.player.controls.onVisibility(...)`（旧宿主退回 `vbox:controls-visible` 事件），SDK 还维护 `data-player-controls="visible|hidden"` 与 `data-player-fullscreen` 属性。不要在插件里另起计时器；宿主发来的显隐事件是唯一真实来源。
- 打开插件自己的抽屉/选集弹窗时用 `controls.setHidden(true)`，关闭后恢复；不要卸载控制条。

### 14.2 独立窗口与状态接力

- 宿主支持把插件打开为独立窗口（`#/plugin-window/...`），这是新的 iframe 会话，不是把主窗口 iframe 搬过去。用 `vbox.app.windowKind === 'popup'` 判断（旧宿主可兼容 hash 里的 `?handoff=1`）。
- 两个窗口共享 `vbox.storage` 与按插件隔离的 Cookie 容器，但不共享内存。可把状态写入一个带版本号的快照 key（例如 `hongguo.handoff.v1`）：
  - 字段包含 `version`、`savedAt`、当前队列/详情/集下标/进度/详情模式等；
  - 恢复端校验版本、`savedAt` 未过期（例如 3 分钟内）、数组与详情结构合法、集下标在范围内；
  - 只保存 ID、标题、封面、进度、模式等非敏感元数据，不保存播放 URL、解密密钥、Cookie/令牌；
  - 写入防抖（约 250–300 ms）+ 播放进度最多每秒一次；写入失败静默降级，不影响正常播放；
  - 恢复后调用 `player.play` 并从保存进度续播，同时恢复自己的 UI 状态。
- 不要通过 URL 传递大段 JSON；URL 只用于普通路由/短参数（如 `#/home?play=<id>`）。独立窗口恢复失败时回退普通本地恢复（例如最近观看记录）。

### 14.3 宿主保活与多插件常驻

- 主窗口会保活最近打开的多个插件 iframe（默认最多 8 个常驻条目），切换到设置/其它插件时只是隐藏并暂停原生播放，不卸载页面。插件不能假设切走就会触发 `onBeforeUnmount`/`pagehide` 做状态清理或保存。
- 自己的保存点要在状态变化、暂停、切集、页面隐藏时主动落盘；恢复显示时重新同步控制条、弹幕、表面/播放句柄状态。
- 仍然必须在真正卸载时清理所有监听、定时器、观察者、播放/表面句柄、弹幕和滤镜会话，避免内存与宿主资源泄漏。

### 14.4 本地记录、进度与 HUD

- 需要「每集独立进度」这类宿主 `vbox.history` 没有的结构时，用 `vbox.storage` 保存带版本号的本地记录（裁剪到合理条数/体积），只存 ID、下标、位置、时长等；云端 `vbox.history` 只记录最近观看节点，两者可以并存。
- 宿主 `vbox.history` / `vbox.favorites` 需要清单声明 `library` 权限；先 `vbox.supports('history' / 'favorites')` 检测并降级。
- 播放 HUD：用 `vbox.system.clock()`（先 `vbox.supports('system.clock')` 检测，旧宿主回退 `Date`）和 `progress` 事件的 `bufferSpeedBps`（0 也显示 `0 KB/s`）；隐藏/后台时停止时钟定时器，避免无意义 DOM 更新。
- 所有 URL（包括图片/流/字幕内的地址）都要经过 `net` 白名单；图片使用 `vbox.media.image/prefetch`，预览流使用 `vbox.media.stream` 并记得 `release()`。

### 14.5 调试与交付

- 开发者模式：登记插件目录并填 Vite dev server 地址（`http://localhost:5173` / `http://127.0.0.1:5173`）即可保留 HMR；修改清单/入口会自动重载。
- 如果改了 CSS/样式后界面仍是旧的，先重启插件 dev server 与 VBox（Vite 可能缓存旧 transform）；再用真实宿主逐项验证控制条显隐、切集/切推荐、悬停、独立窗口接力、评论/弹幕抽屉和多插件切换。
- 交付前至少运行 `npm test`（如有）、`npm run build`、`node tests/audit-dist.mjs`；类型声明 `vbox-api.d.ts` 必须从宿主文档原样复制，不能手写近似类型；汇报写明真实宿主的验证范围与未验证项。
