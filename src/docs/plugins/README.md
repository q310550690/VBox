# VBox 应用型插件文档

VBox 应用型插件是一个**普通 HTML 应用**：作者用 Vue、React 或原生 JS 写好页面，打包成 `.vboxpkg`，安装后在 VBox 左侧导航出现入口。VBox 在沙箱 iframe 中运行插件，并注入 `window.vbox` 对象和设计 token；播放、下载、滤镜、网络、存储等能力全部通过 `window.vbox` 调用，由宿主做权限校验。

完整可运行示例见 `VBox-plugins` 仓库的 `plugins/vbox-hello/`：它演示网络、媒体、播放、下载、滤镜、存储与降级处理，并内置一个走宿主 libmpv（`player.embed`）的竖屏视频流，展示上下滑动切换视频。除了安装 `.vboxpkg`，也可以用开发者模式直接加载这个目录调试。更完整的沉浸式播放实践与踩坑总结见 [manual.md](./manual.md) 第 14 节和 [ai-development.md](./ai-development.md)。

本目录同时是插件中心「开发文档」独立窗口（`#/plugin-docs-window`）展示的文档源，随应用一起分发。

## 文档导航

| 文件 | 内容 |
| --- | --- |
| [spec.md](./spec.md) | 插件规范：包格式、`plugin.json` 清单、安装/更新/仓库索引、权限、CSP、`vbox.*` API 语义、错误码、限制与安全要求 |
| [manual.md](./manual.md) | 开发手册：从零建项目、Vite 配置、hash 路由、主题 token、浏览器 mock、播放/下载/滤镜/存储/登录/控制条示例、打包与发布、排错与第 14 节实战经验 |
| [ai-development.md](./ai-development.md) | AI 开发规范：AI 必须遵守的运行时/能力/安全红线、工作流、交付前检查表、常见陷阱、`AGENTS.md` 模板与提示词 |
| [vbox-api.d.ts](./vbox-api.d.ts) | SDK 的 TypeScript 类型声明（复制进插件项目使用） |
| [README.md](./README.md) | 本页：概览与阅读顺序 |

第一次接触：先看本页和 `manual.md` 第 2～3 节跑通一个 Hello 插件，再读 `spec.md` 第 3～5 节理解清单与权限。用 AI 写插件：把 `ai-development.md` 和 `vbox-api.d.ts` 一起给它，并在仓库里放一份第 9 节的 `AGENTS.md`。

## 一个插件长什么样

```
douyin-1.0.0.vboxpkg (zip)
├─ plugin.json         清单：id、版本、权限、导航入口
└─ dist/               构建产物
   ├─ index.html
   └─ assets/...
```

```json
{
  "manifestVersion": 1,
  "id": "com.example.douyin",
  "name": "抖音",
  "version": "1.0.0",
  "sdk": "^1.0.0",
  "entry": "dist/index.html",
  "rating": "G",
  "permissions": ["net", "media", "player", "download", "storage"],
  "net": ["www.douyin.com", "*.douyin.com", "*.douyinvod.com", "*.douyinpic.com"],
  "contributes": {
    "nav": [{ "id": "home", "title": "抖音", "icon": "video", "page": "home" }]
  }
}
```

```ts
// 页面里直接用宿主注入的 window.vbox
const feed = await vbox.net.json('https://www.douyin.com/aweme/v1/web/tab/feed/', {
  query: { count: 10 },
})
const cover = await vbox.media.image({ url: feed.list[0].cover })

const handle = await vbox.player.play({
  url: feed.list[0].playUrl,
  referer: 'https://www.douyin.com/',
  title: feed.list[0].title,
})
```

插件不需要引入 VBox 的代码，也不需要知道 mpv、Tauri 或下载器是怎么实现的；它只依赖 `vbox-api.d.ts` 里声明的接口。

## 宿主能力状态

| 能力 | 状态 | 说明 |
| --- | --- | --- |
| 插件生命周期、导航入口、iframe 沙箱、`window.vbox` 注入、主题 token、`vbox.ui`、`vbox.log`、`vbox.storage`、R18 插件显示开关 | 已实现 | 插件运行的基础；`plugin.json` 的 `rating` 默认 `G`（全年龄）/ 可选 `R18`；插件中心提供单一「显示 R18 插件」开关，默认关闭，关闭时 R18 插件隐藏，开启前需确认协议与法律法规提示；仅 R18 插件醒目标注 `R18` |
| `vbox.net`、`vbox.media.image`、`vbox.media.prefetch` | 已实现 | 宿主代发请求/图片代理与批量预取缓存，绕开 CORS 与 CSP |
| `vbox.crypto` | 已实现 | 宿主注入的同步加密/哈希/压缩/精确 JSON 原语（SDK 1.11.0 起含 `hmacSha256` 与 `aesEcbEncryptNoPad` / `aesEcbDecryptNoPad`），无需权限、不走网络 |
| `vbox.player.play` | 已实现 | VBox 原生 mpv 覆盖层播放；传入 `options.element` 时以 `player.embed` 内嵌到插件页元素位置；SDK 1.10.0 起支持 `options.rate` 与 `handle.setRate` 倍速 |
| `vbox.player.mount` | 已实现 | 独立表面 API（`player.surface`）：`setFit` / `setSource` / `autoPause` / `destroy` |
| `vbox.player.tracks` | 已实现 | 字幕 / 音轨轨道读取与切换、本地字幕选择与加载（`pickSubtitle` / `addSubtitle`） |
| `vbox.player.cache` | 已实现（SDK 1.12.0） | 插件独立播放缓存（详情/解析结果/短期播放地址，`get/set/remove/clear/keys`，TTL + `expiresAt`；不占 `vbox.storage` 配额） |
| `vbox.player.controls` | 已实现 | 宿主渲染 VBox 原版 `PlayerControls`；布局声明按钮、选集与分辨率，`episodesExternal`、`prevDisabled` / `nextDisabled`、`danmakuInput`（`send-danmaku` 动作带回 `text`）；`onVisibility` / `loading` / `hovering` / `data-vbox-controls-hover` 同步显隐与悬停，`setHidden` 让出抽屉/弹层；SDK 1.9.0 起支持章节进度条 `chapters` 与高能进度条 `highlightPoints`，SDK 1.10.0 起倍速执行后回传 `rate` 动作，SDK 1.13.0 起章节支持可选封面 `image`、控制条支持悬停画面预览 `preview`（时间轴雪碧图） |
| `vbox.danmaku` | 已实现 | 宿主用 `danmaku` 库渲染弹幕叠加层，原生播放器与插件页共用；支持替换/追加弹幕、外观与显隐 |
| `vbox.files` | 已实现 | 宿主原生文件选择器（`files.pick` / `pickMultiple`，需 `files` 权限）与本地字幕白名单 |
| `vbox.download` | 已实现 | 任务进入 VBox 全局下载队列 |
| `vbox.filters` | 已实现 | 插件会话级附加已安装的 GLSL / lavfi 滤镜包，不修改 VBox 全局滤镜设置 |
| `vbox.history` / `vbox.favorites` | 已实现（SDK 1.2.0） | 与 VBox 统一收藏 / 历史互通，按插件 id 隔离（需 `library` 权限） |
| `vbox.media.stream` | 已实现 | 带登录态的受控视频预览流代理（供 `<video>` 临时预览，不替代 mpv 主播放） |
| `vbox.auth.openLogin` / `getToken` | 已实现（`auth.token` 为 SDK 1.14.0） | 按插件隔离的登录窗口、持久化 Cookie 容器与登录令牌存储（`readyTokenKey` / `tokenStorage` / `tokenPath` 捕获 Web Storage 令牌） |
| `vbox.system.clock` | 已实现（SDK 1.5.0） | 宿主本地系统时钟（`epochMs` / `time` / `utcOffsetMinutes` / `timeZone`），用于播放器 HUD 等 |
| `vbox.app.windowKind` | 已实现（SDK 1.7.0） | 区分主窗口 `'main'` 与独立插件窗口 `'popup'`；独立窗口为新的 iframe 会话，共享 `vbox.storage` 与 Cookie 容器，用于状态接力 |
| `vbox.ui` UI Kit / `vbox.ui.posterCard` | 已实现（SDK 1.3.0；UI Kit 1.3.0） | 宿主注入 `.vbox-*` 公共样式，统一卡片与海报卡片（`ui.kit`）；UI Kit 1.3.0（SDK 1.10.0）新增视频插件评论回复列表样式与 `VideoCommentDrawer` 回复回调 |

**当前状态（SDK 1.14.0）：** 插件管理、插件运行时、内嵌元素播放、独立表面、轨道、插件播放缓存（`player.cache`，详情/播放地址独立持久化）、宿主控制条（含显隐/悬停同步与章节/高能进度条、章节封面与悬停画面预览 `preview`）、播放倍速（`options.rate` / `setRate` / 控制条 `rate` 回传）、弹幕叠加层、图片批量预取/缓存、统一文件选择、收藏与历史、登录（`auth.login` + SDK 1.14.0 `auth.token` Web Storage 令牌捕获/`getToken`）、系统时钟、SDK UI Kit 公共样式 / 海报卡片（UI Kit 1.3.0 含评论回复）、插件中心内容页（插件市场分类与搜索、安装后按钮变为打开、默认加入侧栏、主侧边栏插件拖动排序/固定置顶/隐藏显示）、插件仓库索引（官方源与自定义源、列表展示、兼容版本选择、启动后自动检测插件更新并提示，插件中心与侧栏同步显示可更新状态）、独立窗口角色与开发者模式均已实现。VBox 已支持应用型插件的本地/网络安装、启停与卸载（通过侧栏「插件」右侧 + 打开插件中心），并可在「插件仓库」中直接从 `VBox-plugins` 仓库索引查看插件列表与更新；也支持在「开发者模式」中持久化登记本地目录并在 VBox 运行时中调试（`vbox.app.isDev` 为 `true`）；可填写 Vite dev server 地址直接走 HMR 开发，清单/入口变化会自动刷新重载。插件通过 `vbox.supports(name)` 判断能力是否可用，调用前仍须检测并准备降级界面（例如 `vbox.player.mount` 不可用时改用带 `options.element` 的 `vbox.player.play`）。插件页面根背景保持透明以继承 VBox 的 `.app-content` 背景（支持亚克力），只给卡片等局部容器设置背景；示例中的竖屏视频流把 `vbox.player.play` + `options.element`（`player.embed`）的透明挖空元素固定在页面根节点，卡片只渲染封面并用淡入淡出遮挡切换，不使用 iframe 内 `<video>`。

> 宿主会按插件 key 保活多个插件 iframe（主窗口默认最多 8 个常驻条目）：切到其它插件/页面只隐藏并暂停播放，不卸载会话；切回后恢复显示（原先播放中则续播）。独立插件窗口（`#/plugin-window/...`）是新的 iframe 会话，通过 `vbox.app.windowKind === 'popup'` 与 `vbox.storage` 快照完成状态接力。

## 阅读与维护约定

- 行为以 `spec.md` 为准，类型以 `vbox-api.d.ts` 为准；`manual.md` 与 `ai-development.md` 必须和它们保持一致。
- 修改 API、错误码、清单字段、权限或限制时，同步更新 `spec.md`、`vbox-api.d.ts`、`manual.md`、`ai-development.md`、本页状态表，以及宿主 `src-tauri/src/plugin_sdk.js`（和 `SDK_VERSION` / `src-tauri/src/app_plugins.rs` 测试、`src/api/index.ts` 回退版本）、插件工程里的 `src/vbox-api.d.ts` 副本；如果影响 AI 的开发方式，也要更新 `ai-development.md` 与插件 `AGENTS.md`。
- 文档里标注为「规划」的内容不是当前可用能力；不要把它们写成已实现，也不要在示例里默认它们可用。
- 安全边界（沙箱、CSP、权限、白名单、Cookie 隔离）由宿主强制执行，插件文档只能声明预期行为；发现实现与规范不一致时以修复宿主实现为准，不要放宽文档来迁就实现。
- 示例中的站点、接口和字段仅用于演示接入方式；实际使用第三方服务时请遵守其条款与当地法律，尊重版权。

## 相关代码（宿主实现参考）

文档配套的类型与运行时约定落在 VBox 仓库的以下位置：

- 插件管理、运行时与开发者模式：`src-tauri/src/app_plugins.rs`，与现有滤镜资源包 `src-tauri/src/plugins.rs` 相互独立
- SDK 注入：`src-tauri/src/plugin_sdk.js`
- 插件页面与宿主桥接：`src/views/plugin/index.vue`、`src/store/plugins.ts`
- 插件协议、CSP 与本地资源服务：`src-tauri/tauri.conf.json`、`src-tauri/src/local_server.rs`
- 全能力演示：`VBox-plugins` 仓库的 `plugins/vbox-hello/`
- 播放器表面：`src-tauri/src/player.rs`（`player_set_rect` 与 `apply_margins_by_ratio`）、`src/components/PlayerPane.vue`、`src/layouts/default/index.vue`
- 插件入口：侧栏「插件」标题右侧 `+` → 插件中心内容页（`#/plugins`，`src/views/plugins/PluginCenter.vue`）；侧栏偏好保存在主窗口 `localStorage`（`vbox.plugins.nav.v1`）
