# VBox 插件 AI 开发规范

本规范面向使用 AI 助手（或自己带着 AI 写代码）开发 VBox 应用型插件的场景。它规定 AI 必须遵守的边界、必须产出的文件，以及交付前的验收标准。

**规范的效力顺序**：`spec.md`（行为契约）＞ `vbox-api.d.ts`（类型）＞ `manual.md`（实操）＞ 本文。任何文档与类型冲突时，以 `spec.md` 为准，并在插件仓库的 issue 里报告文档差异；不要自行猜测新接口。

> 状态（SDK 1.14.0）：插件管理、运行时、内嵌元素播放（`player.embed`）、独立表面（`player.surface`）、字幕/音轨轨道（`player.tracks`）、插件播放缓存（`player.cache`）、宿主播放器控制条（`player.controls`，含 `loading` / `hovering` / `onVisibility` / `data-vbox-controls-hover`，以及章节进度条 `chapters`（含可选封面 `image`）/ 高能进度条 `highlightPoints` / 悬停画面预览 `preview`）、弹幕叠加层（`danmaku`）、图片批量预取与缓存（`media.prefetch`）、统一本地文件选择与本地字幕选择（`files.pick` + `player.tracks`）、同步加密原语（`crypto`）、受控视频预览流（`media.stream`）、登录（`auth.login`，SDK 1.14.0 新增 `auth.token`：`readyTokenKey` / `tokenPath` 捕获 Web Storage 令牌与 `getToken()`）、会话滤镜（`filters`）、收藏与历史（`history` / `favorites`，需 `library` 权限）、系统时钟（`system.clock`）、播放倍速（`options.rate` / `handle.setRate`）、SDK UI Kit 公共样式（含视频插件评论/回复、选集等，UI Kit 1.3.0）/ `vbox.ui.posterCard()`（`ui.kit`）、独立窗口角色（`vbox.app.windowKind`）与开发者模式均已实现。调用任何能力前仍应先用 `vbox.supports()` 检测，并为不支持的情况准备降级。开发者模式可在插件中心（点击侧栏「插件」标题右侧的 + 打开）左侧「开发者模式」中登记本地目录（重启后保留），填写 Vite dev server 地址后可直接带 HMR 调试、无需反复 build；清单变更会自动刷新重载。完整示例见 `VBox-plugins` 仓库的 `plugins/vbox-hello/`（演示常用公开能力与降级；个别新能力以本文档和 `vbox-api.d.ts` 为准）。

## 1. 给 AI 的固定输入

开始任务前，AI 应确认自己读到了以下材料。可以只把与本任务相关的部分贴进上下文，但 `vbox-api.d.ts` 必须完整提供：

- `spec.md`：插件包、清单、权限、API 语义、CSP 与限制。
- `vbox-api.d.ts`：唯一的类型来源；把声明文件复制进插件项目（例如 `src/vbox-api.d.ts`），不要手写一个近似版本。
- `manual.md`：Vite 配置、主题用法、播放器/下载/滤镜/存储示例。
- 本规范：AI 的硬性规则与验收清单。

在插件仓库里放一个 `AGENTS.md`，把这些材料的位置和硬性规则告诉后续的 AI 会话（可直接使用本文第 9 节的模板）。

开始前 AI 必须明确：插件要做什么、面向哪个站点/接口、是否需要登录、是否要求信息流内嵌 mpv、目标 VBox 最低版本。缺少这些信息时，先问 1～3 个关键问题；不要用假设悄悄补齐。

## 2. 硬性规则

### 2.1 运行时边界

- 插件是浏览器环境中的 HTML/JS 应用，运行在 `sandbox="allow-scripts"` 的 iframe 内，源是不透明源。**没有** `require`、`import('fs')`、`process`、`Buffer`、Node API、Tauri API、`invoke()`、`__TAURI__`。（开发者模式经本机 Vite dev server 调试时宿主临时允许 `allow-same-origin` 以支持 HMR，发布包不会也不应依赖该例外。）
- 禁止使用 `eval`、`new Function`、`WebAssembly`、`Worker`、`SharedWorker`、`importScripts`。Vue 必须使用预编译 SFC 和运行时构建；不要引入带模板编译器的构建或 `vue/dist/vue.esm-bundler.js` 这种需要动态编译的入口。
- 禁止直接发起网络访问：不使用 `fetch`、`XMLHttpRequest`、`WebSocket`、`EventSource`、`navigator.sendBeacon`，不创建 `<script src="http...">`、`<link href="http...">`、远程 `<img>`、`@import` 远程 CSS 或远程字体。远程内容只能通过 `vbox.net` 或 `vbox.media.image` 获取。
- 禁止使用 `localStorage`、`sessionStorage`、`IndexedDB`、`document.cookie`、Cache API。持久化只用 `vbox.storage`；登录态只由宿主管理。
- 禁止内联脚本（`<script>` 内含代码、`on*="..."`、`javascript:` URL）。样式优先写进随包的 CSS 文件；不要依赖 `unsafe-eval`。
- 禁止 `<iframe>`、`<embed>`、`<object>`、`<portal>`；不要在 iframe 里嵌入登录页或其他网站页面。
- 不使用 history 路由（`history.pushState` / `createWebHistory`）；使用 hash 路由，并把 `base: './'` 写进 Vite 配置。
- 插件功能必须自包含在插件包里：不修改 VBox 源码、不依赖 VBox 的 Vue 组件、不读写 VBox 的配置文件、不引用 `--el-*` 变量或 VBox 内部 CSS 类名。
- 插件页面的 `html`、`body`、`#app` 或全屏根容器不得设置不透明背景色，以免盖住 VBox 的 `.app-content` 背景与亚克力效果；页面根背景保持透明，只在卡片、面板等内容容器上使用 `--surface-*` token 设置背景。

### 2.2 能力调用边界

- 远程请求 → `vbox.net.request/json/text`。请求的主机必须在清单 `net` 白名单里。
- 图片 → `vbox.media.image`。远程 `<img src>` 被 CSP 禁止。
- 原生播放（VBox 的 mpv、覆盖层控件、滤镜、字幕）→ `vbox.player.play`；要把原生 mpv 画面嵌进插件页面的元素，传 `options.element`（`player.embed`，调用前检查 `vbox.supports('player.embed')`）。需要 `fit: 'cover'`、`setSource()`、`autoPause` 时用 `vbox.player.mount(element, source, options)`（`player.surface`，先 `supports('player.surface')`）。内嵌播放时可挂载 `vbox.player.controls` 声明并复用 VBox 原版播放器控制条（`buttons` 选择按钮，`qualities` 提供分辨率选择，`episodes` 提供选集，`episodesExternal: true` 改由插件自绘选集弹窗；`chapters` 提供章节刻度、章节名与可选封面（`image`），`highlightPoints` 提供 0-1 热度曲线，`preview` 提供按时间轴排列的雪碧图悬停缩略帧，用 `controls.update({ chapters, highlightPoints, preview })` 整体替换，传 `[]` / `null` 清除；`rate` 由宿主执行并派发 `rate` action 供插件同步）。播放倍速用 `play(source, { rate })` / `mount(element, source, { rate })` 或 `handle.setRate(rate)`（0.25–4，SDK 1.10.0），旧宿主忽略。
- 控制条显隐与自绘 UI：用 `vbox.player.controls.onVisibility(listener)` 跟随宿主控制条整体显隐（旧宿主退回 `vbox:controls-visible` 事件；SDK 同时维护 `data-player-controls` / `data-player-fullscreen` 属性）。加载/切集阶段用 `controls.update({ loading: true })` 保持控制条显示，开始播放后再设 `false`；自绘 UI 容器加 `data-vbox-controls-hover` 属性，SDK 自动跟踪悬停并更新 `hovering`，也可手动传 `hovering`。不要在插件里复制宿主控制条的隐藏计时器；宿主只在真正播放且鼠标空闲约 2.8 秒后自动隐藏。
- 字幕 / 音轨 → `vbox.player.tracks.get / setAudio / setSubtitle / pickSubtitle / addSubtitle / onChange`（需 `player` 权限）；统一选文件用 `vbox.files.pick / pickMultiple`（需 `files` 权限）；`addSubtitle` 仅接受本会话由宿主文件选择器选过的路径。
- 详情/解析结果/播放地址缓存 → 优先 `vbox.player.cache`（SDK 1.12.0，需 `player` 权限；`get/set/remove/clear/keys`，不占 `vbox.storage` 配额，支持 `ttlSec` 与绝对 `expiresAt`）；旧宿主 `vbox.supports('player.cache')` 为 false 时再降级到 `vbox.storage`。缓存不加密，不要存 Cookie、账号密码等长期凭据；签名地址过期或播放失败要自动失效重解析。
- 图片预取与缓存 → `vbox.media.prefetch(sources, { cache, ttlSec, concurrency, load })`（能力键 `media.prefetch`，需 `media` 权限）；`vbox.media.image(source, { cache, ttlSec })`（`cache`: `auto` / `refresh` / `no-store`）；受控预览流用 `vbox.media.stream(source)`（需 `media` 权限，用毕 `release()`）。
- 竖屏视频流的上下滑动切换用 `scroll-snap-type: y mandatory` + `IntersectionObserver` 时，把 `player.embed` / `player.surface` 的透明挖空元素固定在页面根节点，不随滚动/卡片移动；卡片只渲染封面与信息层，切换时由封面淡入淡出遮挡，新片开始 `playing` 后再淡出封面。不要为每张卡片挂载独立播放入口，也不要依赖宿主滚动冻结。需要播放画面裁剪/自动暂停/换源时用 `player.surface`（`vbox.player.mount`）。
- 收藏与历史 → `vbox.history.*` / `vbox.favorites.*`（需 `library` 权限，先 `supports('history' / 'favorites')`）；系统时钟 → `vbox.system.clock()`（`supports('system.clock')`，旧宿主回退 `Date`）；网速来自 `progress` 事件的 `bufferSpeedBps`（0 也显示 0）。
- 独立窗口与状态接力：独立插件窗口是新的 iframe 会话，通过 `vbox.app.windowKind === 'popup'` 识别（旧宿主可能无该字段）；与主窗口共享 `vbox.storage`，接力快照应带版本、时间戳、结构校验与过期时间，只存非敏感元数据（不存播放地址/密钥/Cookie）。不要依赖 `localStorage` 或窗口间内存共享。
- 下载 → `vbox.download.create`，任务进入 VBox 全局下载队列。不要自己下载文件再保存（插件也没有文件系统权限）。
- 滤镜 → `vbox.filters.list` / `apply` / `clear`，参数是已安装滤镜包的 id。不要内联 GLSL 或 lavfi 字符串；不要引导用户绕过 VBox 的滤镜设置；不要自动安装滤镜包。
- 持久化 → `vbox.storage`，值必须 JSON 可序列化；单插件配额 5 MB。
- 主题 → CSS 变量（`--bg`、`--surface-card`、`--text`、`--border-light`、`--accent`、`--text-on-accent`、`--space-*`、`--radius-*`、`--shadow-*`、`--fs-*` 等）加 `vbox.theme.onChange`；不要写死颜色。
- 统一卡片 UI → 优先使用 SDK UI Kit 公开类名（`.vbox-card`、`.vbox-poster-grid`、`.vbox-poster-card` 等）或 `vbox.ui.posterCard(options)`，不要重复实现 VBox 的封面卡片样式；检测 `vbox.supports('ui.kit')`。
- 系统交互 → `vbox.ui.toast / confirm / copyText / openUrl`。不要用 `window.open`、`alert`、`confirm`、`prompt` 代替。
- 登录 → `vbox.auth.openLogin`（必须 `vbox.supports('auth.login')`）；登录成功后在宿主里验证，插件永远拿不到 Cookie。登录态存在 Web Storage 的站点（如人人视频）需同时满足 `vbox.supports('auth.token')`：`openLogin` 传 `readyTokenKey`（可配 `tokenStorage` / `tokenPath`），成功后用返回的 `token` 或 `vbox.auth.getToken()` 读取令牌；旧宿主不支持 `auth.token` 时提示升级，不要自行读取 Cookie/在插件里搓登录页。
- 能力是否可用用 `vbox.supports(name)` 判断。能力或较新 SDK 字段不可用时，给出明确的降级提示（例如「当前 VBox 版本不支持内嵌播放，已改用覆盖层播放」或「请升级 VBox」）。**禁止**用 `<video>` 直接拉远程视频来假装 mpv 播放，也禁止用 iframe 内嵌网页代替所需功能。

### 2.3 安全与合规红线

- 不读取、推断或导出 VBox 自身或其它插件的 Cookie、令牌、用户数据；仅可通过 `vbox.auth.getToken()` 读取本插件自己的登录令牌（用于附加到本插件业务请求头），且不得把令牌写进日志、展示缓存或非插件隔离存储。
- 不实现绕过 DRM、付费墙、访问控制、验证码、风控或站点反爬的能力。登录只能由用户在宿主登录窗口中完成。
- 不伪装请求来源、不伪造 `Cookie` / `Host` / `Origin` / `Referer` 头来突破白名单或权限；请求头只设置业务需要的值。
- 不进行后台静默播放、自动批量下载、刷量、爬取用户通讯录等行为；所有下载与播放都要有明确的用户操作或可见的任务状态。
- 权限最小化：只申请用到的权限，`net` 主机按域名逐一列出，优先用精确主机名而不是 `*.example.com`。不要申请 `storage` 以外的「备用」权限。
- 第三方站点的使用条款与版权由插件作者和用户承担；AI 应在交付说明里提示这一点。

### 2.4 代码与交付

- 使用 TypeScript（`strict: true`）。复制 `vbox-api.d.ts` 作为全局声明，不要用 `any` 绕过类型来虚构 API；确实需要处理宿主数据时在边界处做校验。
- Vue 3 使用 `<script setup lang="ts">` 的 SFC；样式放 `<style scoped>` 或独立 CSS 文件。也可以不用框架。
- 每个事件监听、定时器、观察者、媒体流、播放句柄、表面句柄都必须在页面卸载时清理。
- 宿主会保活多个插件 iframe（主窗口最多 8 个常驻条目），切到其它页面/插件时只是隐藏并暂停原生播放，不会触发卸载；不要依赖切走时清理或保存状态，应在状态变化/暂停/切集时主动落盘，恢复显示时重新同步播放与控制条状态。
- 不把 `node_modules`、测试数据、开发 mock、源码映射、`plugin.json` 之外的配置文件打进发布包。
- 构建产物必须通过 `vite build`；`index.html` 的资源引用必须是 `./` 相对路径。
- 交付时给出：安装方式、权限与白名单的用途说明、已知限制（尤其是较新能力在旧宿主上的降级）、验证记录（构建/手动测试）、版本号，并说明真实 VBox 中的验证范围与未验证项。

## 3. 推荐的项目结构

```
vbox-<name>/
├─ AGENTS.md                   给 AI 的仓库规则（见第 9 节）
├─ plugin.json
├─ package.json
├─ vite.config.ts
├─ index.html
├─ src/
│  ├─ main.ts
│  ├─ App.vue
│  ├─ api/
│  │  ├─ client.ts             封装 vbox.net、错误映射、分页
│  │  └─ site.ts               站点接口与类型
│  ├─ components/
│  ├─ composables/             播放、主题、清理等可复用逻辑
│  ├─ vbox-api.d.ts
│  └─ styles/tokens.css        只用 var(--...) 的扩展样式
└─ tests/                      可选：纯函数与渲染测试
```

- 站点接口类型集中在 `api/site.ts`，页面组件不直接拼 URL。
- 需要在浏览器预览时，mock 放在 `src/dev-mock.ts`，只在 `import.meta.env.DEV` 下动态引入，确保构建产物不包含它（或在 `vite.config.ts` 里用条件入口）。
- 状态管理保持轻量：简单页面用组合式 API 或小 store 即可；不要为插件引入与 VBox 版本耦合的大型依赖。

## 4. AI 工作流

AI 应按下面的顺序工作，每一步产出可见结果，再进入下一步。

### 4.1 需求与能力对照

先把用户需求逐条映射成能力表。示例（抖音信息流）：

| 需求 | 能力 | 状态 | 降级/备注 |
| --- | --- | --- | --- |
| 推荐流接口 | `vbox.net.json` | 首期 | 域名必须进 `net` 白名单 |
| 封面/头像 | `vbox.media.image` / `vbox.media.prefetch` | 首期 | 不持久化代理地址；预取可配缓存策略 |
| 登录 | `vbox.auth.openLogin` / `getToken` | 已实现（`auth.token` 为 SDK 1.14.0） | Cookie 站点直接 `openLogin`；token 站点（Web Storage）需 `supports('auth.token')` + `readyTokenKey`，不支持时提示升级，不伪造登录 |
| 信息流内嵌 mpv | `vbox.player.play` + `options.element`（`player.embed`）或 `vbox.player.mount`（`player.surface`） | 首期 | 不支持 `player.surface` 时降级为 `player.embed` / 覆盖层 `player.play` |
| 字幕 / 音轨 / 本地字幕 | `vbox.player.tracks` + `vbox.files.pick` | 已实现 | 能力/权限缺失时隐藏对应 UI；`addSubtitle` 仅用本会话选过的路径 |
| 详情/播放地址缓存 | `vbox.player.cache`（SDK 1.12.0，`player` 权限） | 已实现 | 不占 `vbox.storage` 配额；旧宿主回退 `vbox.storage`；`expiresAt` 处理签名 URL 过期 |
| 下载 | `vbox.download.create` | 首期 | 进入 VBox 下载队列 |
| 滤镜 | `vbox.filters.apply` | 已实现 | 只引用已安装的包 id；不可用时提示 |
| 控制条 / 自绘 UI 显隐 | `vbox.player.controls`（`onVisibility` / `loading` / `hovering` / `data-vbox-controls-hover`；`chapters` / `highlightPoints` 进度条为 SDK 1.9.0；`rate` 动作回传为 SDK 1.10.0；章节封面 `image` 与悬停画面预览 `preview` 为 SDK 1.13.0） | 已实现 | 缺失时退覆盖层播放；不要自建隐藏计时器；旧宿主忽略进度条、预览与倍速字段，按普通进度条/默认 1x 降级 |
| 播放倍速 | `options.rate` / `handle.setRate`（SDK 1.10.0） | 已实现 | 旧宿主忽略 `rate` 选项；`setRate` 调用前检查存在，回退隐藏倍速 UI |
| 评论 / 回复 UI | `@vbox/ui-kit` `VideoCommentDrawer` + UI Kit 1.3.0 `.vbox-video-comment-replies`（SDK 1.10.0） | 已实现 | 未传 `loadReplies` / `submitReply` 时保持一级评论降级界面 |
| 弹幕叠加 | `vbox.danmaku` | 已实现 | 缺失时保持无弹幕叠加，不伪装成 CSS 弹幕 |
| HMAC-SHA256 / AES-ECB | `vbox.crypto.hmacSha256` / `aesEcbEncryptNoPad` / `aesEcbDecryptNoPad`（SDK 1.11.0） | 已实现 | 无填充模式，PKCS#7 由插件处理；缺失时禁用对应协议解析并提示升级 VBox，不在插件内降级打包加密库 |
| 收藏 / 历史 | `vbox.history` / `vbox.favorites`（`library` 权限） | 已实现 | 缺失或未授权时降级为本地 `vbox.storage` |
| 系统时钟 / 网速 HUD | `vbox.system.clock()` + `progress.bufferSpeedBps` | 已实现 | 旧宿主回退 `Date`；网速 0 也显示 0 KB/s |
| 独立窗口状态接力 | `vbox.app.windowKind` + `vbox.storage` 快照 | 已实现 | 版本/时间戳/校验/TTL；不存 URL、密钥、Cookie |

如果某个核心需求只能通过被禁止的方式实现，AI 必须停下来说明冲突，而不是绕开规则。

### 4.2 清单先行

先写 `plugin.json`：id、name、version、sdk、entry、perms、net 白名单、nav、rating 分级（可选，默认 G 全年龄；仅 R18 插件需要声明 `R18`）。再写页面。写完后回读一次，确认每个权限都有对应的调用点，每个调用点都有对应权限。

### 4.3 界面与 mock

先在没有宿主 API 的情况下把页面、路由、主题、加载/空/错误状态做出来。使用主题变量，不在组件里写死颜色；不依赖 VBox 内部类名。此时可以引入 `dev-mock.ts`，但要在交付前确认它不在发布包里。

### 4.4 接入真实能力

逐个替换 mock，按「网络 → 图片 → 播放 → 下载 → 存储」推进。每个能力都处理三类失败：权限/白名单错误、网络/HTTP 错误、业务空数据。不要只写 happy path。

### 4.5 构建与验收

- 运行 `npm run build`（或 `tsc --noEmit && vite build`）：类型错误、CSP 风险（按第 5 节人工检查）、绝对路径资源都算未完成。
- 如果不了解宿主，不要声称「已测试通过」：写清楚哪些验证做了、哪些只能在 VBox 宿主里验证。
- 交付前逐项过第 5 节的检查表。

## 5. 交付前检查表

**清单与权限**

- [ ] `id` 为反域名且未改过；`version` 递增；`sdk` 为宿主版本范围。
- [ ] `permissions` 与实际调用一致，无多余权限；`net` 只列必要主机，尽量精确。
- [ ] `entry` 指向构建产物；`icon` 存在且不超过 1 MB；`contributes.nav` 的 `page` 与路由一致。
- [ ] `manifestVersion: 1`；JSON 无注释、无尾随逗号；`rating` 默认 `G`（全年龄），仅成人/限制级插件声明 `R18`（需用户在插件中心开启「显示 R18 插件」并确认协议与法律法规提示后才显示）。

**安全/CSP**

- [ ] 没有内联脚本、`on*`、`javascript:`、`eval`、`new Function`、`WebAssembly`、Worker。
- [ ] 没有直接 `fetch`/XHR/WebSocket、`localStorage`/`IndexedDB`/`document.cookie`、远程 `img`/CSS/字体。
- [ ] 没有 `<iframe>`/`<embed>` 登录页；`openUrl` 只打开经用户确认的外部链接。
- [ ] 没有 Cookie/令牌/密码写入存储或日志；没有绕过登录/风控/DRM 的逻辑。
- [ ] 通过 `vbox.supports()` / 方法存在性检测所用能力（尤其较新能力）；不支持时有清晰提示或降级。

**功能**

- [ ] 首页、详情、搜索/分类（如适用）具备加载、空、错误状态；分页不重复、不丢失。
- [ ] 登录状态与失效（401）有处理；退出登录/失效后界面回到未登录态。
- [ ] 播放：覆盖层或表面至少一种可用；播放错误有提示；离开页面会停止播放并释放表面/句柄。
- [ ] 控制条：不自己实现显隐计时器；用 `onVisibility` 同步自绘 UI；加载/切集传 `loading: true` 并在真正播放后恢复；自绘 UI 加 `data-vbox-controls-hover` 或手动维护 `hovering`；打开抽屉/弹层用 `setHidden(true)`。
- [ ] 下载：任务进入队列、刷新后能恢复列表；重复点击不会造成明显重复任务；暂停/继续/取消/重试有反馈。
- [ ] 滤镜：只引用已安装包；缺包时提示去设置安装；页面卸载后不会继续假设滤镜已附加。
- [ ] 持久化：键名合法、体积受控、结构有版本字段（便于以后迁移）；只存非敏感元数据，不存播放地址/密钥/Cookie。
- [ ] 独立窗口接力（如适用）：用 `vbox.app.windowKind === 'popup'` 判断；快照有版本、时间戳、字段校验与过期时间；恢复失败回退普通本地恢复。
- [ ] 保活：切到其它页面/插件再切回后状态正常；不依赖切走触发卸载清理；恢复显示时重新同步播放/控制条/弹幕。
- [ ] 主题：浅色/深色都检查；所有颜色来自 token；不出现透明背景上的白字等对比度问题。
- [ ] 键盘可达（Tab/Enter/Esc）；按钮有可读文本或 `aria-label`；图片有 `alt`。

**生命周期与性能**

- [ ] 卸载时清理：事件监听、`setInterval`/`setTimeout`、IntersectionObserver、`handle.on` 取消、`media.stream.release()`、`surface.destroy()`、`player.stop()`。
- [ ] 长列表有分页或虚拟滚动；图片懒加载；没有每秒大量 DOM 更新。
- [ ] 窗口缩放、侧栏折叠、页面切换后布局正常；无横向滚动条。

**构建与打包**

- [ ] `base: './'`；`dist/index.html` 中没有 `src="/..."`、`href="/..."`。
- [ ] `dist/` 不含 mock、`node_modules`、源映射（如不需要）、测试文件、密钥。
- [ ] 发布包在根目录同时有 `plugin.json` 与 `dist/`；`sha256` 已计算。
- [ ] 在 VBox（或宿主可用时）走通一次「本地导入 → 权限确认 → 侧栏打开 → 播放/下载/存储」；在说明里写明验证范围与宿主版本。

## 6. 常见陷阱（AI 尤其容易犯）

| 现象 | 原因 | 正确做法 |
| --- | --- | --- |
| 打包后白屏，控制台 404 | Vite 没设 `base: './'` | `base: './'`，检查产物路径 |
| 控制台报 CSP 错误 | 内联脚本、远程 CDN、直接 `<img>` | 删除内联脚本/远程资源，改用 `vbox.net`、`vbox.media.image` |
| Vue 报错需要运行时编译器 | 用了带 compiler 的 Vue 构建或运行时字符串模板 | 只用 SFC 预编译；不要 `template:` 字符串 |
| 刷新后页面 404 | 用了 history 路由 | 用 `createWebHashHistory` 或手动 `hashchange` |
| 网络请求被拒 | 域名没进白名单或用了通配不匹配裸域 | 精确列出主机；重定向目标也要加 |
| 图片裂开 | 直接设置远程 URL 或持久化了代理 URL | 渲染时调用 `vbox.media.image()`，不持久化 |
| 表面挂载失败 `E_BUSY` | 重复 `mount()` | 复用单表面，或先 `destroy()` |
| 滑动后视频继续播放 | 没有处理 `autoPause` 后的恢复/切换 | 监听可见性，切换源或调用 `play()`；离开时释放 |
| `localStorage` 不工作 | 沙箱是不透明源 | 改用 `vbox.storage` |
| 存储报配额错误 | 累积历史/缓存过大 | 截断列表、压缩结构、旧数据迁移 |
| 缺滤镜时播放报错 | 用户未安装对应滤镜包 | 先 `list()` 检查并提示，不要自动安装 |
| 切集/加载时控制条被隐藏 | 没有声明 `loading: true`，或切集时宿主误以为没在播放 | 切集/解析片源阶段 `update({ loading: true })`，播放开始后再设 `false`；同时更新 `activeEpisode`/`episodes` |
| 鼠标停在插件自绘 UI 上控制条仍自动隐藏 | 只在插件内部自己判断悬停，没通知宿主 | 给 UI 容器加 `data-vbox-controls-hover`，让 SDK 同步 `hovering`；或手动 `update({ hovering })` |
| 自绘 UI 与控制条显隐不同步 | 插件自己写了一套计时器 | 用 `vbox.player.controls.onVisibility()`（旧宿主退回 `vbox:controls-visible`）并只跟随宿主状态 |
| 独立窗口里状态丢失/重新加载 | 独立窗口是新的 iframe 会话，内存不共享 | 通过共享 `vbox.storage` 写版本化接力快照（含 `savedAt`、TTL、字段校验），不要靠 URL/内存 |
| 把播放地址/密钥/Cookie 写进存储或接力快照 | 存储不加密且可能泄露/过期 | 只保存 ID、标题、封面、集下标、进度、模式等非敏感元数据 |
| 切到其它插件再切回后播放/UI 错乱 | 宿主保活 iframe（最多 8 个常驻），切走不触发卸载 | 不依赖切走清理；恢复显示时重新同步控制条、弹幕、播放句柄；卸载时才做完整清理 |
| 网速 HUD 一直空白 | 没监听 `bufferSpeedBps` 或没检测 `system.clock` | `progress` 事件读取 `bufferSpeedBps`（0 显示 0 KB/s）；时钟缺失回退 `Date` |
| 改 CSS 后界面还是旧样式 | Vite dev server 缓存旧 transform | 重启插件 dev server 与 VBox 后重新验证 |
| 发布包带进 mock/测试文件 | 直接压缩了整个项目目录 | 只压 `plugin.json` 和 `dist/`，打包前清理 |

## 7. AI 交付说明的格式

AI 完成任务时，用下面的结构汇报，避免只说「已完成」：

1. **做了什么**：页面/能力清单，关键文件。
2. **权限与白名单**：每个权限为什么需要；新增了哪些主机。
3. **能力状态**：哪些能力已用、哪些依赖较新 SDK 能力或权限、旧宿主降级方案是什么。
4. **验证情况**：执行过的命令与结果（如 `npm run build` 通过）、在 VBox 里实际验证过的范围；没验证的要明说。
5. **已知限制与风险**：站点接口变化、登录/风控、版权/条款、宿主最低版本。
6. **下一步**：可选项（例如接入 `player.surface`、`player.tracks` 或 `vbox.files.pick` 提升体验）。

## 8. 供人使用的审查要点

审 AI 生成的插件时，优先看这些地方，而不是逐行看样式：

- 清单与权限是否一致且最小化；`net` 是否过宽。
- 是否出现 `fetch`/`<video>`/`<iframe>`/`eval`/远程资源/`localStorage` 等禁用项（全局搜索）。
- 播放、下载、存储的失败分支是否处理；卸载是否清理表面、句柄与监听。
- 是否把规划中/未实现的能力当成已实现；是否用被禁止的方式「降级」。
- 控制条显隐：是否使用 `onVisibility`、`loading`、`hovering`/`data-vbox-controls-hover`，有没有自建与宿主不同步的隐藏计时器。
- 独立窗口接力：是否判断 `windowKind`，快照是否带版本/TTL/校验，是否误存播放地址、密钥或 Cookie。
- 宿主保活：是否把重要状态保存放在切走卸载时，切回后能否重新同步控制条/播放/弹幕。
- 登录、Cookie、站点状态风控相关代码是否合规；是否有静默下载/后台播放。
- 打包产物是否干净、路径是否相对、是否包含 mock。
- 是否在真实宿主或等价环境里走过一遍关键路径（至少导入 + 打开页面 + 一项核心能力）。

## 9. 可复制的 `AGENTS.md` 模板

把下面内容放进插件仓库根目录，让后续的 AI 会话先读规则再动手：

```markdown
# 插件仓库 AI 规则

本仓库是 VBox 应用型插件。VBox 宿主把插件作为 HTML 应用运行在沙箱 iframe 中。

## 必读

- docs/plugins/spec.md（插件规范，最高优先级）
- docs/plugins/vbox-api.d.ts（唯一的 API 类型来源，原样复制到 src/vbox-api.d.ts，不得手改）
- docs/plugins/manual.md（Vite/主题/播放/下载/滤镜/存储示例与第 14 节实战经验）
- docs/plugins/ai-development.md（本规则的完整版）

如果这些文件不在仓库内，先向用户索要最新版本；不要凭记忆写 API。

## 硬性规则

- 仅使用 `window.vbox` 的 API；禁止 fetch/XHR/WebSocket、localStorage/IndexedDB/document.cookie、eval/new Function/WASM/Worker、远程 CDN/字体/图片、iframe/embed 登录页。
- 网络只用 `vbox.net.*`；图片只用 `vbox.media.image/prefetch`；预览视频流只用 `vbox.media.stream` 并 `release()`；下载只用 `vbox.download`；滤镜只用已安装包的 id；存储只用 `vbox.storage`；登录态只用 `vbox.auth`。
- 不修改 VBox 源码，不依赖 VBox 内部 CSS/组件；UI 只用主题 token。
- 清单权限最小化；`net` 逐主机列出，禁止宽泛通配。
- 能力是否可用先用 `vbox.supports()` 检查并提供降级；`player.embed`、`player.surface`、`player.tracks`、`player.cache`、`player.controls`、`danmaku`、`media.prefetch`、`media.stream`、`files.pick`、`auth.login`、`filters`、`history`/`favorites`（`library` 权限）、`system.clock`、`ui.kit` 均已实现，但仍需按能力检测并准备降级。
- 宿主控制条：用 `vbox.player.controls.onVisibility()` 同步自绘 UI，加载/切集阶段 `update({ loading: true })`，自绘 UI 容器加 `data-vbox-controls-hover`（或手动 `hovering`）；不要自己写控制条隐藏计时器。有章节、高能或预览数据时用 `update({ chapters, highlightPoints, preview })` 交给宿主绘制章节刻度、热度曲线与悬停缩略帧，不要自制进度条。
- 宿主会保活多个插件 iframe（切走只隐藏并暂停、不卸载）；重要状态要在变化/暂停/切集时主动保存，卸载时才做完整清理。
- 独立窗口是新的 iframe 会话：用 `vbox.app.windowKind === 'popup'` 判断，通过共享 `vbox.storage` 写带版本/时间戳/校验/TTL 的非敏感快照接力；不存播放地址、密钥或 Cookie。
- 不得绕过登录、验证码、风控、DRM、付费墙；不得读取 Cookie/令牌。
- 使用 hash 路由与 `base: './'`；Vue 只用预编译 SFC，不使用运行时模板编译。
- 所有监听/定时器/观察者/播放句柄/表面句柄在卸载时清理。
- 交付前运行 `npm test`（如有）、`npm run build`、`node tests/audit-dist.mjs`，并按 ai-development.md 第 5 节自查；汇报时写明真实宿主验证范围与未验证项。
```

## 10. 可复用的提示词

**实现新页面/功能**

```text
你在开发一个 VBox 应用型插件。先阅读仓库中的 docs/plugins/spec.md、vbox-api.d.ts、manual.md（特别是第 14 节实战经验）、ai-development.md，并遵守其中的硬性规则。
需求：<用一两句话描述页面与操作>
涉及站点接口：<URL / 返回结构 / 是否需要登录>
请先列出：需要的能力与权限、兼容性/降级方案，以及控制条显隐、宿主保活/独立窗口接力等相关设计。
然后实现，最后运行测试与构建，并按 ai-development.md 第 7 节格式汇报。
不要编造 API；类型里没有的能力先向我确认。
```

**审查现有插件**

```text
请按 docs/plugins/ai-development.md 第 5 节和第 8 节审查这个插件。
重点检查：禁用 API、权限/白名单最小化、CSP、播放/下载/存储的失败分支、卸载清理、是否误用未实现能力、控制条显隐（onVisibility/loading/hovering）、独立窗口接力（windowKind + 版本化 storage 快照）、宿主保活假设、打包产物是否干净。
按「问题 - 位置 - 风险 - 修复建议」列出，不要改代码（除非我要求）。
```

**安全专项检查**

```text
只做安全审查：查找绕过登录/验证码/风控/DRM 的逻辑、Cookie/令牌读写、把敏感信息写入存储或日志、伪装请求头、静默后台播放或批量下载、危险的外部跳转、远程资源/内联脚本。
同时确认 `net` 白名单是否过宽、是否可能把数据发往非预期主机。给出风险等级和最小修复方案。
```
