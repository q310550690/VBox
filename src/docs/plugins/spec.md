# VBox 应用型插件规范 v1.1（SDK 1.14.0）

> 状态：规范 v1.1；插件管理、运行时、开发者模式与本文列出的能力均已实现（标注「规划」的条目除外）。插件调用能力前仍必须用 `vbox.supports()` 检测并准备降级。VBox 现有的滤镜资源包（`<app_data_dir>/plugins/` 下的 GLSL / lavfi 包）是另一套机制，不受本文影响。

## 1. 定位与设计原则

应用型插件是一个**静态 HTML 应用**，运行在 VBox 内的沙箱 iframe 中。插件可以使用 Vue、React、Svelte 或原生 JS 开发，通过宿主注入的 `window.vbox` 调用 VBox 的播放、下载、滤镜、网络、存储等能力；宿主的界面设计 token（CSS 变量）也会注入插件页面。

设计原则：

1. **普通 Web 开发体验**：插件作者只写网页，不学习 VBox 私有 UI 树，不写 Rust，不接触 Tauri IPC。
2. **能力由宿主代执行**：网络、播放、下载、滤镜、剪贴板等都由 VBox 宿主完成；插件不直接联网、不直接操作宿主的文件系统和播放器。
3. **只编排，不重造**：播放交给 VBox 的 mpv 管线，下载进入 VBox 下载队列，滤镜使用 VBox 已安装的滤镜包。
4. **最小权限**：插件在清单里声明权限，用户安装时可见并授权；宿主在运行时逐次校验。
5. **单向信任**：插件代码永远是不可信代码。安全边界由宿主强制执行，不能依赖插件“自觉遵守”。

术语：

- **宿主**：VBox 桌面应用。
- **插件包**：一个 `.vboxpkg` 文件（ZIP），包含 `plugin.json` 和构建后的静态站点。
- **SDK**：宿主注入的 `window.vbox` 对象及其 TypeScript 声明 `vbox-api.d.ts`。
- **插件会话**：一个插件 iframe 从加载到销毁的期间，包括它的播放会话、存储命名空间和 Cookie 容器。

## 2. 包格式

```
douyin-1.0.0.vboxpkg（ZIP）
├─ plugin.json          清单，必须在 ZIP 根目录
└─ dist/
   ├─ index.html        入口页面（entry 指向它）
   └─ assets/           打包后的 JS / CSS / 字体 / 图片
```

约束：

- ZIP 根目录必须直接包含 `plugin.json`；不允许把整个目录再包一层（`repo/plugin.json` 不合法）。
- 文件路径使用 `/` 分隔，区分大小写；禁止绝对路径、`..`、符号链接、加密条目和重复条目。
- 入口必须是包内一个 `.html` 文件，默认 `dist/index.html`。
- 包内代码是纯静态资源，没有服务端代码。构建产物中的资源 URL 必须是相对路径（Vite 设 `base: './'`）。
- 插件不得依赖宿主文件系统布局；只能引用包内文件和 `window.vbox` 返回的地址。

宿主默认限制（实现可更严格，但不得更宽松）：

| 限制 | 默认值 |
| --- | --- |
| 压缩包大小 | ≤ 50 MB |
| 解压后总大小 | ≤ 200 MB |
| ZIP 条目数 | ≤ 5000 |
| 单个文件解压后大小 | ≤ 50 MB |
| `plugin.json` 大小 | ≤ 128 KB |
| 图标文件大小 | ≤ 1 MB，PNG / WebP / JPG（不接受 SVG） |

## 3. 清单 plugin.json

### 3.1 示例

```json
{
  "manifestVersion": 1,
  "id": "com.example.douyin",
  "name": "抖音",
  "version": "1.0.0",
  "sdk": "^1.0.0",
  "entry": "dist/index.html",
  "icon": "dist/icon.png",
  "description": "在 VBox 里刷抖音，支持登录、推荐、搜索、播放与下载。",
  "author": { "name": "Example", "url": "https://example.com" },
  "homepage": "https://github.com/example/vbox-douyin",
  "license": "MIT",
  "rating": "G",
  "permissions": ["net", "media", "player", "download", "storage"],
  "net": [
    "api.example.com",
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

### 3.2 字段

| 字段 | 类型 | 必填 | 说明 |
| --- | --- | --- | --- |
| `manifestVersion` | number | 是 | 当前必须为 `1` |
| `id` | string | 是 | 插件唯一标识：小写字母、数字、连字符和点，至少两段，每段以字母或数字开头结尾，总长 3–64，例如 `com.example.douyin`。安装后不可变，同时是存储、Cookie 和权限的主体 |
| `name` | string | 是 | 显示名，1–24 字符；建议不超过 8 个汉字，避免侧栏折行 |
| `version` | string | 是 | 语义化版本，如 `1.2.0`；同一 `id` 递增安装即更新 |
| `sdk` | string | 是 | 兼容的 SDK 版本范围（npm 语义，如 `^1.0.0`）；必须包含宿主 SDK 版本才允许安装 |
| `entry` | string | 是 | 入口 HTML 相对路径，如 `dist/index.html` |
| `icon` | string | 否 | 图标相对路径；256×256、PNG/WebP/JPG，≤ 1 MB。侧栏按 16–18px 显示 |
| `description` | string | 否 | 一句话说明，≤ 200 字符 |
| `author` | object | 否 | `{ "name": "...", "url": "https://..." }`；`url` 可省略 |
| `homepage` | string | 否 | 项目主页，`https://` |
| `license` | string | 否 | SPDX 标识或许可证名称 |
| `rating` | string | 否 | 插件分级：`G`（全年龄，默认）/ `R18`；也接受 `ALL` 或 `全年龄` 并归一化为 `G`，大小写不敏感；非法值拒绝安装。只有显式声明 `R18` 的插件才受插件中心「显示 R18 插件」开关控制：开关默认关闭，关闭时 R18 插件在插件市场、已安装、开发者模式和侧边栏中完全隐藏且不能打开；开启前前端需弹出协议与法律法规提示并由用户确认，开启后才显示 R18 插件，关闭时立即隐藏并断开已打开的 R18 会话。仅 R18 插件展示醒目的 `R18` 标记；未声明或 `G` 插件默认按全年龄处理且不显示分级标记 |
| `permissions` | string[] | 否 | 权限列表，见第 5 节；默认空数组 |
| `net` | string[] | 否 | 网络主机白名单，见 3.3；使用 `net` / `media` / `player` / `download` / `auth` 权限时通常必填 |
| `auth` | object | 否 | 登录态 Cookie 的宿主受控桥接配置（`cookieBridge`），需同时声明 `auth` 权限；见 3.6 |
| `contributes` | object | 否 | 宿主界面扩展点，目前只有 `nav` |
| `dev` | object | 否 | 仅开发模式使用的本地调试配置：`{ "url": "http://localhost:5173" }`。`url` 仅允许 `http://localhost` 或 `http://127.0.0.1`（不得带子路径/查询）；正式安装运行忽略该字段，VBox 中登记的开发地址优先级高于 `dev.url` |

宿主对未知字段：**忽略**（便于未来小版本扩展）；对已知字段的非法值：**拒绝安装**。`plugin.json` 必须是 UTF-8 编码、合法 JSON，不允许注释和尾随逗号。

### 3.3 net 主机白名单

`net` 数组元素只能是主机名，不含协议、端口、路径：

- 精确主机：`api.example.com`
- 通配子域：`*.example.com` 匹配 `a.example.com`、`b.a.example.com`，**不匹配**裸域 `example.com`；如果裸域也要访问，请同时写 `example.com`。不支持 `*` 或 `*.*` 这类通配。
- 主机名不区分大小写；国际化域名写成 Punycode（`xn--...`）。

匹配规则：

- 请求 URL 的主机必须在白名单中，重定向的每一跳同样必须匹配；否则以 `E_NOT_ALLOWED` 拒绝。
- 只允许 HTTPS（默认 443 端口）。`http://localhost` 和 `http://127.0.0.1`（任意端口）仅用于开发调试，生产安装可被宿主策略禁止。
- 插件在 `vbox.net`、`vbox.media`、`vbox.player`、`vbox.download` 中传入的所有 URL（包括请求头里的 `referer` 目标、字幕、封面）都要经过白名单校验；登录窗口跳转也受白名单约束，详见第 7.10 节。

### 3.4 导航项 contributes.nav

`contributes.nav` 是一个数组，最多 8 项。每一项在侧栏「插件」分组生成一个入口，点击后打开插件入口页并切到对应 hash 路由（`#/<page>`）。

| 字段 | 类型 | 必填 | 说明 |
| --- | --- | --- | --- |
| `id` | string | 是 | 导航项稳定标识，插件内唯一，`[a-z0-9][a-z0-9-]{0,31}` |
| `title` | string | 是 | 侧栏显示文字，1–12 字符 |
| `icon` | string | 否 | VBox 图标名，默认 `box`；不支持的自定义图标会回退到默认值 |
| `page` | string | 是 | 插件内的页面路由名，`[a-z0-9][a-z0-9-]{0,31}`；点击后宿主把 iframe 定位到 `#/<page>` |
| `order` | number | 否 | 排序值，升序；默认 `100`。同值按清单中出现的顺序 |

- `id` 与 `page` 可以相同，也可以不同；导航项的激活状态由宿主根据当前 hash 路由对应到 `page` 得出。
- 插件也可以不贡献导航项；这种插件没有可见入口（例如只提供数据能力），但 v1 不支持插件向 VBox 主界面注入搜索源或菜单项，那是后续能力。
- 插件页面可以把多个 `page` 放在同一个 SPA 里，用 hash 路由切换；例如 `#/home`、`#/search`、`#/detail/123`（详情页的 id 段不受 `page` 的 `[a-z0-9-]` 限制，但插件应自行编码参数）。

### 3.5 校验失败

任何清单校验失败都**不安装、不更新**，保留已安装的旧版本；向用户展示第一个错误原因。宿主应校验：

1. ZIP 结构（第 2 节）、路径穿越、大小限制。
2. `plugin.json` 合法性、必填字段、类型、长度、版本格式。
3. `entry` / `icon` 路径在包内存在。
4. `sdk` 范围是否包含宿主 SDK 版本。
5. `permissions` 是否只包含已知权限；`net` 格式；`auth.cookieBridge` 规则（来源/目标主机、Cookie 名、是否声明 `auth` 权限）；`nav` 字段与数量；`dev.url`（如提供）是否为本机回环地址；`rating` 是否为 `G`（或兼容别名 `ALL` / `全年龄`）或 `R18`。
6. 包内不得包含可执行文件、原生库、安装脚本；宿主可只接受白名单扩展名的静态资源。

### 3.6 auth.cookieBridge（登录态跨域桥接）

部分平台会把 Web 登录 Cookie（如 `sessionid`）转发给不同域名的 App API。为避免插件读取或伪造 Cookie，桥接由清单声明、宿主执行：

```json
{
  "permissions": ["net", "auth"],
  "auth": {
    "cookieBridge": [
      {
        "from": "example.com",
        "to": ["api.example.com"],
        "names": ["sessionid", "sessionid_ss"]
      }
    ]
  }
}
```

- 最多 8 条规则；`from` 必须是精确主机（不支持通配符/协议/端口），`to` 为 1–16 个目标主机（规则同 `net`，可写 `*.example.com`），`names` 最多 32 个 Cookie 名（省略或空数组表示该来源域容器中的全部 Cookie）。
- 只有该插件经 `vbox.auth.openLogin()` 写入其隔离 Cookie 容器的来源域 Cookie 才会被桥接；仅当请求目标命中 `to` 时，宿主才在 `vbox.net` / `vbox.media` / `player` / `download` 的请求中自动追加对应 Cookie 头。同名 Cookie 以目标域自身 Cookie 优先。
- 非空 `cookieBridge` 必须同时声明 `auth` 权限，否则清单校验失败。规则与 Cookie 明文对插件 JS 不可见；`vbox.auth.logout()` 清空容器后桥接随即失效。

## 4. 运行模型与安全边界

### 4.1 iframe 沙箱

插件在宿主渲染进程的独立 iframe 中加载，沙箱属性等价于：

```html
<iframe sandbox="allow-scripts" />
```

即：**只允许脚本**。没有 `allow-same-origin`、`allow-top-navigation`、`allow-popups`、`allow-forms`、`allow-modals`、`allow-downloads`、`allow-pointer-lock` 等。由此：

- 插件文档的源是**不透明源（opaque origin）**，与宿主不同源，无法读取宿主 DOM、Cookie、localStorage 或 Tauri 注入对象。
- 例外：开发者模式使用本机 Vite dev server（`http://localhost` / `http://127.0.0.1`）调试时，宿主可为 HMR 额外允许 `allow-same-origin`；该模式只用于本机开发，不用于发布的插件包。
- 不能打开弹窗、不能跳转顶层页面、不能提交表单、不能触发浏览器原生下载；这些行为通过 `vbox.ui` 或 `vbox.download` 提供。
- 不能使用 `localStorage`、`sessionStorage`、IndexedDB、Cache Storage 等按源隔离的浏览器存储（不透明源下不可用）；持久化一律走 `vbox.storage`。
- 不能直接 `fetch` / `XMLHttpRequest` / `WebSocket` / `EventSource`，网络一律走 `vbox.net`、`vbox.media`、`vbox.player`、`vbox.download`。
- 不能嵌入第三方 iframe（`frame-src 'none'`），登录等第三方页面由宿主窗口承载。

插件文档从宿主私有协议加载（实现可叫 `vbox-plugin://<插件 id>/...`），只暴露包内文件，不提供目录列表。入口页可直接从 `/dist/index.html` 访问，相对资源（`./assets/...`）随之解析；插件不得把协议名写死，资源一律用相对路径。

### 4.2 SDK 注入

宿主在插件页面自己的脚本执行**之前**注入 `window.vbox`，并保证：

- 它只暴露本文档列出的 API，不暴露 Tauri IPC、`require`、`process`、文件系统对象。
- 插件页面还是普通网页：`window.vbox` 不可被删除；向它挂载额外属性不会影响宿主。
- SDK 的异步调用通过内部 `postMessage` 桥接完成。**该消息协议不是公开 API**，插件不得绕过 SDK 直接向宿主发消息，也不得依赖消息格式；宿主会校验消息来源并忽略未知消息。
- 宿主在 iframe 卸载、导航或插件停用时，立即销毁该插件的播放句柄、流代理令牌和事件监听；下载任务仍按第 7.6 节继续运行。

### 4.3 内容安全策略（CSP）

宿主对插件文档施加 CSP，基线要求：

```
default-src 'none';
script-src 'self';
style-src 'self' 'unsafe-inline';
img-src 'self' data: blob: <受控媒体源>;
media-src 'self' blob: <受控媒体源>;
font-src 'self' data:;
connect-src 'self';
frame-src 'none';
object-src 'none';
base-uri 'none';
form-action 'none';
```

- `<受控媒体源>` 是宿主为 `vbox.media.image` / `vbox.media.stream` 提供的代理地址所在的源，由宿主实现决定；插件只需把返回值直接放进 `src`，不要解析或拼接地址。
- **不允许内联脚本**：不能有 `<script>...</script>` 内联块，不能写 `onclick="..."` 这类内联事件属性，不能 `eval` / `new Function`。Vue 必须使用预编译的 SFC（不要运行时模板编译）；`v-html` 里的 HTML 不含脚本，但不要用它渲染不可信内容。
- 允许内联样式与 `<style>`（`style-src 'unsafe-inline'`），方便组件库使用动态样式。
- 不允许 WASM（`wasm-unsafe-eval` 未开放），不允许 Worker，不允许外部 CDN 脚本、样式、字体；依赖必须打包进插件。
- 远程图片不能直接 `<img src="https://...">`，必须经 `vbox.media.image()` 换成宿主地址；否则会被 CSP 拦截。图片占位、图标等随包分发的资源可以用相对路径。
- 链接：`target="_blank"` 不会生效，请用 `vbox.ui.openUrl()`（首期）打开系统浏览器；文档内的 `#` 锚点只用于页内导航。

### 4.4 生命周期

1. 宿主加载包 → 校验清单 → 用户授予权限 → 插件出现在侧栏。
2. 用户点击导航项：宿主加载入口页并注入 SDK、token 与基础样式；入口页脚本读取 `location.hash` 决定显示哪个页面。
3. iframe 保活：主窗口会按插件入口保留多个已打开的插件 iframe（默认最多 8 个常驻条目）；切换设置页、其它页面或其它插件不会卸载正在运行的插件页。切走时宿主暂停该插件的原生播放、隐藏控制条并保留 iframe/会话，切回时恢复显示并在原先播放时恢复播放；插件不能假设切换插件会触发 `pagehide`/卸载清理。宿主也可对后台插件页面做冻结（隐藏、暂停动画、不接收键盘），但 `window.vbox` 的未完成调用与下载任务不受影响；表面播放按 `autoPause` 规则处理。
4. 独立插件窗口：用户可从侧栏把插件打开为宿主独立窗口（`#/plugin-window/...`）。这是一个新的 iframe 会话（不是主窗口 iframe 的搬移），与主窗口共享同一个插件的 `vbox.storage` 数据与 Cookie 容器；SDK 通过 `vbox.app.windowKind === 'popup'` 标识。需要从主窗口接力播放/页面状态时，插件应把非敏感、带版本与时间戳的快照写入 `vbox.storage`，独立窗口启动时校验并恢复（不要通过 URL 传递大状态、播放地址或密钥）。
5. 插件页关闭、刷新或插件停用：该插件的原生播放、表面、流代理令牌全部释放；`vbox.storage` 数据、Cookie 保留。重新打开页面时从存储恢复状态。

## 5. 权限模型

| 权限 | 解锁的能力 | 说明 |
| --- | --- | --- |
| `net` | `vbox.net.*`，以及 `media` / `player` / `download` / `filters` 中需要访问的 URL | 仍受 `net` 白名单约束 |
| `media` | `vbox.media.image`、`vbox.media.prefetch`、`vbox.media.stream` | 图片 / 预览流代理 |
| `player` | `vbox.player.play`（含 `element` 内嵌模式）、`vbox.player.mount`、`vbox.player.tracks`、`vbox.player.cache` | 原生播放；single-player，接管现有播放；插件播放缓存 |
| `download` | `vbox.download.*` | 下载队列 |
| `filters` | `vbox.filters.*` | 只对已安装滤镜包做选择，不能注入任意 GLSL / lavfi 字符串 |
| `storage` | `vbox.storage.*` | 插件私有存储，有配额 |
| `auth` | `vbox.auth.openLogin` / `status` / `getToken` / `logout` | 已实现（`getToken` 与 `readyTokenKey` 需 SDK 1.14.0 / `auth.token`） |
| `files` | `vbox.files.pick` / `pickMultiple` | 宿主原生文件选择框（返回用户明确选择的本地路径） |
| `library` | `vbox.history.*` / `vbox.favorites.*` | 插件与 VBox 收藏、历史记录互通（记录按插件 id 隔离） |

- `vbox.ui`、`vbox.log`、`vbox.theme`、`vbox.app`、`vbox.supports()` 不需要权限；但 `openUrl()` 只接受 `http:` / `https:` 链接，且宿主可以在非用户手势时拒绝。
- 权限在**安装或更新时**由用户确认；安装确认页必须逐项列出权限和对应能力、白名单主机列表、插件 `name`、`id`、`version`、作者。更新如果新增了权限或放宽了 `net` 白名单，必须重新确认；去掉权限/收紧白名单则直接生效。
- 没有权限调用对应 API 时，Promise 以 `E_PERMISSION_DENIED` 拒绝；白名单外地址以 `E_NOT_ALLOWED` 拒绝。两种情况都不应产生任何网络请求或副作用。
- 插件中心中每个插件的「详情」内提供逐权限开关和独立代理设置：用户可逐项启用/禁用清单已声明的权限，禁用后的权限等效于未授予（对应 API 返回 `E_PERMISSION_DENIED`，宿主广播给插件的权限列表也会移除该项）；重新启用后恢复。代理可选「跟随全局 / 直连 / 系统代理 / 自定义代理」，自定义代理仅对该插件的网络请求（含图片、预览流、下载相关宿主代理）生效，不影响其他插件与全局设置。设置持久化在 `extensions.json` 的插件条目中，卸载插件时一并清除。

## 6. SDK 通用约定

### 6.1 版本与能力

- `vbox.app.sdkVersion` 是宿主 SDK 版本；插件清单的 `sdk` 范围必须包含它。
- `vbox.supports(capability)` 返回宿主是否实现了某能力。它**不**检查权限；调用是否被允许仍以安装时授予的权限为准。
- 当前 SDK 1.14.0 状态：

| 能力 | `supports` 键 | 状态 | 权限 |
| --- | --- | --- | --- |
| 网络请求 | `net` | 首期 | `net` |
| 同步加密原语 | `crypto` | 已实现 | 无（纯本地计算） |
| 图片代理 | `media.image` | 首期 | `media` |
| 图片批量预取 / 缓存策略 | `media.prefetch` | 已实现 | `media` |
| 视频预览流代理 | `media.stream` | 已实现 | `media` |
| 播放覆盖层 | `player.overlay` | 首期 | `player` |
| 内嵌元素播放 | `player.embed` | 首期 | `player` |
| 宿主播放器控制条 | `player.controls` | 已实现 | `player`（启用 `enhance` 还需 `filters`；`onVisibility` / `loading` / `hovering` / `data-vbox-controls-hover` 为 SDK 1.6/1.7；`chapters` / `highlightPoints` 进度条为 SDK 1.9.0；章节封面 `image` 与悬停画面预览 `preview` 为 SDK 1.13.0） |
| 弹幕叠加层 | `danmaku` | 已实现 | `player` |
| 内嵌 mpv 表面 | `player.surface` | 已实现 | `player` |
| 字幕 / 音轨轨道 | `player.tracks` | 已实现 | `player` |
| 插件播放缓存 | `player.cache` | 已实现（SDK 1.12.0） | `player` |
| 下载 | `download` | 首期 | `download` |
| 滤镜 | `filters` | 已实现 | `filters` |
| 存储 | `storage` | 首期 | `storage` |
| 观看历史 | `history` | 已实现（SDK 1.2.0） | `library` |
| 收藏 | `favorites` | 已实现（SDK 1.2.0） | `library` |
| 登录窗口 / 令牌捕获 | `auth.login` / `auth.token` | 已实现（`auth.token` 为 SDK 1.14.0） | `auth` |
| 本地文件选择 | `files.pick` | 已实现 | `files` |
| 宿主 UI / 日志 / 主题 | `ui`、`log`、`theme` | 首期 | 无 |
| VBox UI Kit 公共样式 / 海报卡片 | `ui.kit` | 已实现（SDK 1.3.0） | 无 |
| 系统时钟 | `system.clock` | 已实现（SDK 1.5.0） | 无 |

当前已包含 `player.embed`（`player.play` 的 `element` 选项）、`player.controls`（宿主渲染 VBox 原版播放器控制条，插件声明按钮与分辨率选项；`onVisibility` / `loading` / `hovering` / `data-vbox-controls-hover` 同步显隐与悬停；`chapters` 章节进度条与 `highlightPoints` 高能进度条为 SDK 1.9.0；章节封面 `image` 与悬停画面预览 `preview` 为 SDK 1.13.0）、`player.surface`（独立表面句柄：`setFit` / `setSource` / `autoPause` / `destroy`）、`player.tracks`（轨道读取、音轨/字幕切换、本地字幕选择与加载）、`player.cache`（插件独立播放缓存：详情/解析结果/短期播放地址持久化，不占 `vbox.storage` 配额；SDK 1.12.0）、`danmaku`（宿主用 `danmaku` 库渲染弹幕叠加层，原生播放器与插件共用）、`auth.login`（登录窗口 + 按插件隔离的持久化 Cookie 容器；SDK 1.14.0 起可通过 `readyTokenKey` 捕获 Web Storage 登录令牌并在 `auth.token` 能力下用 `getToken()` 读取）、`crypto`（同步加密原语，纯本地计算、无需权限）、`media.stream`（带登录态的预览流代理，复用 HlsProxy）、`media.prefetch`（批量解析并在插件页内预加载图片，配合宿主磁盘缓存与缓存策略）、`files.pick`（统一原生文件选择器）与 `filters`（插件会话级附加已安装滤镜包，不修改全局设置）；`play()` / `mount()` 的 `options.rate` 与 `handle.setRate()` 倍速控制为 SDK 1.10.0；UI Kit 1.3.0 新增视频插件评论回复样式（SDK 1.10.0）；`vbox.app.windowKind`（SDK 1.7.0）标识主窗口/独立窗口。调用前仍应用 `vbox.supports()` 检测能力并准备降级界面。

### 6.2 错误约定

所有失败操作 reject 一个错误对象，至少包含 `code`、`message`，可能带 `details`。判断错误请用 `code`，不要解析 `message`（便于本地化）。

| code | 含义 | 典型场景 |
| --- | --- | --- |
| `E_PERMISSION_DENIED` | 清单未授予该权限，或用户撤销 | 无 `net` 却调用 `vbox.net` |
| `E_NOT_ALLOWED` | 超出白名单 / 安全策略 | URL 主机不在 `net`、禁止的请求头、CSP 拦截 |
| `E_NOT_SUPPORTED` | 宿主版本或平台不支持该能力或格式 | 旧宿主无 `player.embed`/`player.mount`、下载器不支持的 URL 类型 |
| `E_INVALID_ARGUMENT` | 参数、键名、值或状态不合法 | 空 URL、`volume` 超过 100、存储键非法、对已完成任务 `pause` |
| `E_NOT_FOUND` | 资源不存在或不属于本插件 | 未知滤镜包 id、未知下载任务 id |
| `E_BUSY` | 资源被占用 | 已有播放/表面资源仍被占用；player 正忙 |
| `E_TIMEOUT` | 操作超时 | 网络请求超时 |
| `E_NETWORK` | 连接失败 | DNS、TLS、断网 |
| `E_HTTP` | HTTP 非 2xx（仅 `net.json` / `net.text` 便捷方法） | 接口返回 404/500 |
| `E_DECODE` | 响应无法解码 | `responseType: 'json'` 但响应不是 JSON |
| `E_CANCELLED` | 操作被取消 | 请求 / 登录窗口 / 播放打开过程被中止 |
| `E_PLAYER` | 播放器状态不允许该操作或播放失败 | 未开始播放就 `seek`；片源打不开 |
| `E_STORAGE_QUOTA` | 存储配额超限 | 写入后超过 `vbox.storage` 配额或 `player.cache` 单条/总容量上限 |
| `E_INTERNAL` | 宿主内部错误 | 未分类的宿主故障 |

### 6.3 方法与事件

- 除 `vbox.ui.toast()`、`vbox.log.*`、事件监听外，所有能力方法都返回 Promise；Promise 在宿主完成对应动作（或明确失败）后 settle。
- 事件注册方法 `on(...)`、`onChange(...)` 返回取消监听函数；句柄销毁后事件不再派发。
- 回调在插件 JS 线程执行；回调抛出的异常不会传回宿主，宿主只记录一条告警。请在回调里自行 `try/catch`。
- 时间参数（`startSec`、`seek`）单位为秒（可带小数）；时间戳（`createdAt`、`expiresAt`）为 Unix 毫秒。
- URL 参数一律是**完整 URL**（带协议）；相对地址不合法（除非本文特别说明）。

### 6.4 默认限制

| 项 | 默认值 |
| --- | --- |
| 网络超时 | 默认 15 s，最大 60 s；`timeoutMs` 超过上限按上限处理或拒绝 |
| 网络响应体 | 最大 10 MB，超出按网络错误拒绝 |
| 网络重定向 | 最多 5 跳 |
| 单插件并发请求 | 6 个；超出的排队（最多排队 32 个） |
| 存储配额 | 每插件 5 MB；单值序列化后 ≤ 1 MB；键 1–128 字符，允许字母、数字、`.`、`_`、`-` |
| 播放缓存（`player.cache`） | 独立文件不占 `storage` 配额；键 1–128 字符（禁止控制字符）；单值序列化后 ≤ 1 MB；总容量 ≤ 8 MB / 256 条；TTL 60 秒–7 天（默认 1 天），`expiresAt` 与 `now + ttl` 取较早值 |
| 日志参数 | 每次调用序列化后截断到 4 KB |
| 提示条 | 默认 2500 ms，可设 1500–8000 ms；文本截断到 300 字符 |
| 图片代理地址有效期 | ≥ 10 分钟；宿主磁盘缓存默认 1 天，可按 `ttlSec` 设 60 秒–7 天，上限 64 MB / 512 文件 |
| 图片批量预取 | 单次最多 64 张；插件页内预加载并发 1–16（默认 6） |
| 视频流代理地址有效期 | ≥ 30 分钟（滑动或固定由宿主实现，以 `expiresAt` 为准） |
| 播放进度事件 | 播放中约每 500 ms 一次 |
| 下载进度事件 | 每任务最多每秒 2 次，且只在插件 iframe 存活时派发 |
| 单个 iframe 同时持有的表面 | 1 个（全局同一时间只有一路原生播放） |
| 字幕 / 音轨轨道 | 轨道来自 mpv `track-list`；本地字幕只允许本会话通过宿主文件选择器选中的路径 |
| 插件控制条自动隐藏 | 仅在真正播放（playing 且未暂停/未缓冲）且鼠标空闲约 2.8 秒后隐藏；加载、切集、暂停、缓冲、播完、悬停时保持可见 |

## 7. 能力 API

类型签名以 `vbox-api.d.ts` 为准；以下说明语义和约束。

### 7.1 vbox.app / vbox.supports / vbox.log

```ts
vbox.app // { id, name, version, sdkVersion, hostVersion, isDev, windowKind? }
vbox.supports('player.surface') // boolean；当前宿主 SDK 1.14.0
vbox.log.info('loaded', { count })
```

- `vbox.log.*` 的日志进入 VBox 运行日志，前缀 `[plugin:<id>]`；不要把 Cookie、令牌、手机号等敏感信息写进日志。
- `vbox.app.isDev` 为 true 时表示宿主以开发模式加载（可能是未打包目录）；发布版本不应依赖它改变核心行为。
- `vbox.app.windowKind`（SDK 1.7.0+）为 `'main'`（主窗口）或 `'popup'`（独立插件窗口）；旧宿主可能没有该字段，按 `'main'` 处理。独立窗口是新的 iframe 会话，与主窗口共享 `vbox.storage` 与 Cookie 容器。

### 7.2 vbox.net

```ts
const res = await vbox.net.request({
  url: 'https://api.example.com/feed',
  method: 'POST',
  headers: { 'Content-Type': 'application/json' },
  body: JSON.stringify({ cursor: 0 }),
  responseType: 'json',
})
if (res.status === 200) {
  // res.data 已按 json 解析
}

const detail = await vbox.net.json('https://api.example.com/video/123')
const page = await vbox.net.text('https://www.example.com/page')
```

约定：

- `request()` 对任何已收到的 HTTP 状态码都 resolve（包括 4xx/5xx），由插件检查 `status`；网络层失败、超时、白名单/权限错误才 reject。
- `json()` / `text()` 是便捷方法：非 2xx 抛 `E_HTTP`（`details` 含 `status`、`url`）；`json()` 解析失败抛 `E_DECODE`。
- `responseType` 默认 `text`；`json` 时空响应体按 `null` 处理；`bytes` 返回 `ArrayBuffer`。
- `body` 为 `URLSearchParams` 时，宿主自动序列化并在未指定 `Content-Type` 时补 `application/x-www-form-urlencoded`。`ArrayBuffer` / `Uint8Array` 按原始字节发送。
- `query` 里的 `null` / `undefined` 会被跳过；其余值按 `encodeURIComponent` 编码。
- 请求头：可设置 `Content-Type`、`Accept`、`Accept-Language`、`Referer`、`User-Agent`、`Range` 等业务需要且不在禁止列表中的头。**禁止**设置 `Host`、`Cookie`、`Content-Length`、`Connection`、`Proxy-Authorization`、`Transfer-Encoding`、`Upgrade` 等由宿主控制的头，否则以 `E_NOT_ALLOWED` 拒绝。
- Cookie：宿主按插件 id 维护独立 Cookie 容器，持久化到 `extensions-data/<id>/cookies.json`（含会话 Cookie），后续 `vbox.net` / 媒体 / 播放 / 下载请求自动附带；插件**无法读取或写入 Cookie**（响应头里不包含 `set-cookie`，请求头里 `cookie` 被忽略）。登录由 `vbox.auth.openLogin()` 完成；token 体系站点的登录令牌单独持久化到同目录 `auth-token.json`，仅能由 `openLogin` 返回值或 `vbox.auth.getToken()` 读取（SDK 1.14.0 / `auth.token`），由插件自行附加到业务请求头。
- 重定向：默认自动跟随，每一跳都必须命中 `net` 白名单；最终 `res.url` 是跟随后的地址。传 `redirect: 'manual'` 时宿主不跟随，直接返回 3xx 状态与 `Location` 响应头，`res.url` 为当前请求地址，由插件自行决定是否发起下一跳（下一跳同样受白名单约束）。
- 由于 CSP 的 `connect-src 'self'`，`fetch` / `XHR` 不可用于远程请求；所有网络必须走本节 API。插件无法控制 DNS、代理或 TLS 校验，宿主使用自己的网络栈（跟随 VBox 的网络设置）。

#### vbox.crypto（同步加密原语）

```ts
// 无需 supports() 之外的权限：纯本地计算，不访问网络或宿主资源
if (vbox.crypto) {
  const digest = vbox.crypto.hexEncode(vbox.crypto.md5('abc'))
  const key = vbox.crypto.base64Decode(keyBase64)
  const plain = vbox.crypto.aesCbcDecryptNoPad(key, iv, body)
}
```

- `vbox.crypto` 由宿主以本地脚本注入 iframe，是**同步** API（不走 `postMessage`），适合签名算法里成百上千次哈希调用；用 `vbox.supports('crypto')` 或判空检测，`null` 表示宿主未提供。
- 提供：`Buffer`（buffer polyfill）、`md5` / `sha256` / `sha512` / `sm3`、`hmacSha256`（SDK 1.11.0）、`aesCbcEncryptNoPad` / `aesCbcDecryptNoPad`、`aesEcbEncryptNoPad` / `aesEcbDecryptNoPad`（SDK 1.11.0，均为无填充模式，PKCS#7 由插件自行处理）、`gzipSync` / `gunzipSync`、`randomBytes`、`base64Encode` / `base64Decode`、`hexEncode` / `hexDecode`、`uuid`、`le32`、`parseExactJSON`。
- 所有字节函数接受 `Uint8Array` / `ArrayBuffer` / 字符串，返回 `Buffer`（`Uint8Array` 子类）。`parseExactJSON` 会把 16 位以上的整数转成字符串，避免大整数 ID 丢精度。
- 该能力**不需要在 `permissions` 声明**，也不受 `net` 白名单约束；插件仍可用自己的算法库，`crypto` 只是免去重复打包常见原语。
- 注意：这里只提供通用原语，不含任何平台私有签名（如字节系 Gorgon/Argus）；这类算法仍由插件自行实现。

### 7.3 vbox.media

```ts
const cover = await vbox.media.image({
  url: 'https://p3.douyinpic.com/cover.jpg',
  referer: 'https://www.douyin.com/',
})
// <img :src="cover" />

// 批量解析并预热缓存：refresh 绕过旧缓存重新拉取，ttlSec 控制缓存时间
const batch = await vbox.media.prefetch(
  feed.list.slice(0, 12).map((item) => ({ url: item.cover })),
  { cache: 'auto', ttlSec: 86400, concurrency: 6 },
)
// batch.urls 与输入一一对应；batch.loaded / batch.failed 为预加载计数

// 用于 iframe 里的预览播放
if (vbox.supports('media.stream')) {
  const stream = await vbox.media.stream({
    url: 'https://www.douyin.com/aweme/v1/play/?video_id=...',
    referer: 'https://www.douyin.com/',
  })
  video.src = stream.url
  // 页面结束或切换前：await stream.release()
}
```

- `image(source, options?)` 返回宿主代理地址，有效期至少 10 分钟；只用于图片（`<img>`、CSS `background-image`），不要用于 `<video>` / `<audio>`。`headers` / `referer` / `userAgent` 用于宿主拉取远程图片。图片域名必须命中插件 `net` 白名单（与 `net.request` 同一套规则），否则宿主代理返回 403；宿主会自动附带该插件隔离 Cookie 容器中的登录态，插件**不能**通过 `headers` 手动设置 `Cookie`（会被忽略）。`options.cache` 支持 `auto`（默认，读/写宿主磁盘缓存）/ `refresh`（绕过旧缓存重拉并覆写）/ `no-store`（不读不写、响应 `no-store`）；`ttlSec` 范围 60–604800，默认 86400（`Cache-Control: public, max-age=...`）。宿主磁盘缓存按 URL + 生效请求头（Referer / UA / Cookie）哈希隔离登录态，上限 64 MB / 512 文件并按时间淘汰；响应带 `X-VBox-Image-Cache: hit|miss|bypass` 便于排查。
- `prefetch(sources, options?)`（能力键 `media.prefetch`）批量把最多 64 张图片解析成代理地址（返回与输入顺序一致的 `urls`），默认在插件页内用 `Image` 按 `concurrency`（1–16，默认 6）并行加载/解码以预热浏览器缓存；返回 `{ urls, loaded, failed }`，单张加载失败只计入 `failed`。`load: false` 时只解析地址不加载。缓存策略选项与 `image()` 相同。
- `stream()` 返回 `<video>` 可用的代理地址：宿主代加请求头 / Cookie（来自该插件隔离 Cookie 容器），支持 Range（206）。HLS（`.m3u8`）源复用宿主 HlsProxy，返回 `/hls/...` 地址并改写清单与分片地址；普通直链（mp4 等）返回 `/stream/<token>` 流式转发地址。若 `source.decryptKey` 存在且源为 CENC（AES-128-CTR）加密 MP4，宿主会先拉取并解密到本地缓存，再返回按 Range 提供明文 MP4 的 `/stream/<token>` 地址。源地址必须命中插件 `net` 白名单；HLS 清单里出现的分片主机也必须在白名单内，否则对应分片会被拒绝。把 `stream.url` 直接交给 `<video>` 或 hls.js，不要再拼接原始片源地址。插件可通过 `headers` / `referer` / `userAgent` 补充请求头，但不能手动设置 `Cookie`（会被忽略）。
- 流代理地址与插件会话签发的令牌绑定（默认 1 小时过期，以 `expiresAt` 为准）；重新调用 `stream()` 获取新地址。离开插件页面或调用 `release()` 后立即失效；`release()` 幂等。一个插件可持有多个独立流令牌。
- `image()` / `stream()` 只解决跨域与防盗链，不会绕过站点登录：请求会自动带上插件 Cookie 容器中的 Cookie，但站点是否接受由站点决定。
- 插件若需要在 iframe 内嵌原生 mpv 画面，不要用 `<video>` 模拟；请使用 `player.play(source, { element })`（`player.embed`）或 `player.mount(element, source, options)`（`player.surface`）。

### 7.4 vbox.player

VBox 同一时间只有一路原生播放器（一个 mpv 实例），所有来源共享它。调用任一播放 API 会**接管**当前播放：正在播放的覆盖层或表面被停止，本插件此前的表面也会被释放。插件界面应据此设计（不要同时保持两路原生播放）。

```ts
const handle = await vbox.player.play({
  url: 'https://www.douyin.com/aweme/v1/play/?video_id=...',
  referer: 'https://www.douyin.com/',
  headers: { 'User-Agent': '...' },
  title: '视频标题',
  startSec: 0,
})
handle.on('state', (state) => console.log(state))
handle.on('progress', ({ time, duration }) => { /* 更新进度条 */ })
handle.on('ended', () => { /* 自动下一个 */ })
```

#### 7.4.1 覆盖层：`vbox.player.play()`（不传 `element`）

- 使用 VBox 自己的播放器覆盖层：播放画面、进度条、音量、全屏、字幕、滤镜全部由 VBox 控制，插件不需要也不应该画播放控件。`fit`、`autoPause` 在这个模式被忽略。
- `play()` resolve 表示覆盖层已经打开并进入起播流程；此时 handle 的 `state` 可能是 `opening` 或已进入 `playing`。真正致命错误（片源打不开）先通过 `error` 事件报告，并反映在 `state: 'error'`；`play()` 自身也可能直接 reject `E_PLAYER`（例如 URL 不合法）。
- `handle.pause()` / `play()` / `toggle()` / `seek()` / `setVolume()` / `setMuted()` / `setRate()` 控制覆盖层播放；`handle.stop()` 停止并关闭覆盖层，返回插件页面。
- 用户点击覆盖层的关闭按钮、播放结束或切换片源时，句柄状态相应变化；`ended` 在自然播完时触发一次，`stop()` 不触发 `ended`。
- `source.decryptKey`（base64 的 16 字节 content key、32 位 hex，或上游 `spade_a` base64）会随播放源一起保存，重播时不会丢失。提供该字段且源为 CENC（AES-128-CTR）加密 MP4 时，宿主会在起播前拉取并解密到本地缓存（`cache/cenc`），再交给 mpv 播放明文文件；URL 标记为 HLS 或明文源时该字段被忽略。解密失败时 `play()` 或 `error` 事件会报告对应错误；DRM/付费内容仍由站点限制，插件不得绕过。
- 覆盖层打开时插件页仍在后台存活；不要卸载 iframe，否则播放会被停止。

#### 7.4.2 内嵌元素：`vbox.player.play(source, { element })`（`player.embed`）

```ts
const screen = card.querySelector<HTMLElement>('.video-screen')!
const handle = await vbox.player.play(
  {
    url: 'https://www.douyin.com/aweme/v1/play/?video_id=...',
    referer: 'https://www.douyin.com/',
    title: '视频标题',
  },
  { element: screen, muted: true, volume: 100 },
)
handle.on('progress', ({ percent }) => updateProgress(percent))
```

- 传入 `options.element` 时，宿主把原生 mpv 画面画在该元素的位置；元素本身不渲染视频像素，不使用 `<video>`。插件 DOM 通过透明 iframe 叠在画面之上，可以继续显示作者、点赞、进度条等 UI。
- SDK 在句柄存活期间逐帧测量元素的 `getBoundingClientRect()` 并通过桥接上报；宿主按 iframe 位置换算到宿主窗口坐标，并把矩形限制在 iframe 可见区域内。元素移出视口、隐藏或尺寸为 0 时画面隐藏。
- 返回的仍是 `VBoxPlaybackHandle`；`muted`、`volume`、`rate`（0.25–4，默认 1）在起播后生效。当前内嵌模式保持视频比例在元素矩形内完整显示，不提供 `fit: 'cover'`、`autoPause` 或 `setSource()`；需要这些能力请用 `player.mount()`（`player.surface`）。
- 内嵌模式不会自动暂停：由插件在滚动/切换卡片时调用 `pause()`/`stop()` 并起播新句柄。切换前记得停止旧句柄；旧句柄的迟到事件应被插件忽略。内嵌和覆盖层共享同一个全局播放器，互相接管。
- 该能力需要 `player` 权限；调用前用 `vbox.supports('player.embed')` 判断，不支持时降级为覆盖层播放。

#### 7.4.3 内嵌表面：`vbox.player.mount()`（`player.surface`，已实现）

```ts
// 信息流：每个卡片有一个占位元素，滚到当前卡片时挂载到它的槽位
const slot = cardEl.querySelector('.video-slot') as HTMLElement
const surface = await vbox.player.mount(slot, playSource, {
  fit: 'cover',
  muted: true,
  autoPause: true,
})
surface.on('state', (s) => { /* 更新卡片上的播放/暂停图标 */ })
// 用户上下滑，卡片离屏：宿主按 autoPause 自动暂停
// 需要复用同一个表面换片源：surface.setSource(nextSource)
// 离开页面：await surface.destroy()
```

- mpv 的原生画面**不会进入 iframe 的 DOM**；宿主把 mpv 画在 iframe 之下，并按 `element` 的边界矩形做裁剪。插件在该元素位置放置一个透明占位块即可，不要在里面再放 `<video>` 或试图给画面截图。
- 几何同步：`element` 的 border-box 矩形映射到宿主窗口坐标，受 iframe 位置、滚动、CSS 动画、缩放、窗口移动影响时宿主自动跟随（通过宿主侧持续采样；插件无需手写 requestAnimationFrame 同步）。元素移出 iframe 视口、`display:none`、宽高为 0 时表面隐藏；现象上等同于画面消失。
- 每插件同时只能有一个活动表面；再次 `mount()` 返回 `E_BUSY`。修改同一个元素可以，但请复用句柄而不是重复创建。`destroy()` 之后可重新 mount 到新元素。
- `fit: 'contain'`（默认）完整显示并按比例留黑边；`fit: 'cover'` 铺满元素并裁切超出部分（信息流竖屏推荐）。`setFit()` 可动态切换。
- `autoPause: true`（默认）：当元素在 iframe 可视区域内可见比例低于 50%，或 iframe 被宿主隐藏 / 插件页切到后台时，宿主暂停播放；恢复可见后**不会自动续播**，由插件调用 `handle.play()`（或在自己的滚动逻辑里决定）。设为 `false` 则在不可见时继续播放声音，仅隐藏画面。
- `muted`、`volume`、`rate` 默认 `false`、`100`、`1`；信息流推荐 `muted: true` 以静音起播，由用户点击卡片取消静音。`rate` 范围 0.25–4（SDK 1.10.0），超出范围按边界裁剪。
- `setSource(source)`：保持表面、位置、音量与播放选项不变，切换片源并重新进入起播流程；`title` 等元信息随之更新。`play()` 可恢复暂停；`stop()` 停止但保留表面（画面清空）；`destroy()` 停止并释放。
- 表面与覆盖层互斥：对某插件调用 `player.play()` 会先释放它当前的表面；任何 `mount()` 或 `play()` 都会停止全局当前播放。被接管的表面句柄后续操作会 reject `E_PLAYER`，并收到 `state: 'idle'`。
- 平台限制：表面能力依赖 VBox 当前的 mpv 原生嵌入实现（Windows：mpv 以主窗口 HWND 起窗 + 透明 WebView 挖洞；macOS：mpv 子窗口贴到内容视图）。若当前平台无法实现，`supports('player.surface')` 为 false，`mount()` reject `E_NOT_SUPPORTED`。不要把“画面在 iframe 里”作为需求；它始终是宿主窗口层上的原生画面。
- 字幕：`source.subtitles` 中的外挂字幕由 mpv 渲染到表面上；没有内嵌字幕 UI，插件需要自己提供字幕选择界面（如需要）。

#### 7.4.4 通用播放约定

- 所有事件在 handle 所属的插件 iframe 中派发。事件派发不保证与 Promise settle 的先后顺序；判断状态请读 `handle.state`，不要靠事件顺序推断。
- `seek(seconds)`：`0 ≤ seconds < 时长`（未知时长时允许尝试），非法值抛 `E_INVALID_ARGUMENT`；直播/不可 seek 片源抛 `E_PLAYER`。
- `setVolume(volume)`：`0 ≤ volume ≤ 100`，超出范围抛 `E_INVALID_ARGUMENT`；静音状态由 `setMuted` 独立控制。
- `setRate(rate)`（SDK 1.10.0）：设置播放倍速（0.25–4，默认 1），超出范围按边界裁剪；非数字或非正数由宿主拒绝（`E_INVALID_ARGUMENT`）。`options.rate` 可在 `play()` / `mount()` 起播时指定初始倍速，旧宿主会忽略该字段。
- `play()` / `pause()` 对已在目标状态是 no-op；`stop()` 之后 handle 仍可读取状态（`idle`），但 `play()`/`seek()` 等会 reject `E_PLAYER`，除非覆盖层靠近 `play()` 重新创建。`destroy()` 后所有方法和事件失效。
- 播放成功不等于内容能播放：DRM、付费墙、地区限制由站点决定。插件不得尝试绕过 DRM 或收费限制。
- 滤镜：用 `vbox.filters` 在当前插件播放会话中附加滤镜包；不要尝试通过 `user-agent` / URL 参数注入 mpv 选项，宿主只接受受控的片源字段。
- `vbox.player.prefetch(source)`（需 `player` 权限）：对 CENC（AES-128-CTR）加密 MP4 在后台下载并解密到共享缓存（`cache/cenc`），之后 `play()` 使用同一地址与 `decryptKey` 可直接命中缓存；不打断当前播放，返回 `true` 表示已开始后台预加载。旧宿主可能没有该方法，调用前检查 `typeof vbox.player.prefetch === 'function'`；明文源或 HLS 不会预解密。

#### 7.4.5 宿主播放器控制条：`vbox.player.controls`（`player.controls`）

```ts
if (vbox.supports('player.controls')) {
  const controls = await vbox.player.controls.mount({
    // 布局时声明显示哪些按钮；省略则使用宿主支持的全部按钮
    buttons: ['prev', 'play', 'next', 'replay', 'loop', 'episodes', 'danmaku', 'mini-progress', 'enhance', 'quality', 'rate', 'volume', 'fullscreen'],
    episodes: [{ title: '第1集' }, { title: '第2集' }],
    episodesExternal: true,
    activeEpisode: 0,
    // 信息流等非剧集场景可覆盖上一项/下一项按钮禁用态；省略时按 episodes + activeEpisode 推导
    prevDisabled: false,
    nextDisabled: false,
    // 在按钮行中间渲染弹幕输入框，提交时派发 send-danmaku（action.text）
    danmakuInput: true,
    danmakuInputPlaceholder: '发一条友善的弹幕吧',
    qualities: [
      { id: '1080p', label: '1080P', detail: '1920×1080 · H.264' },
      { id: '720p', label: '720P', detail: '1280×720 · H.264' },
    ],
    activeQuality: '1080p',
    loop: false,
    danmaku: true,
    // 章节进度条（SDK 1.9.0）：startSec / endSec / title，按时间升序渲染刻度与 hover 章节名；
    // image 为可选章节封面（SDK 1.13.0），用于无帧预览时的悬停预览兜底
    chapters: [
      { startSec: 0, endSec: 95, title: '开场', image: 'https://example.com/ch0.jpg' },
      { startSec: 95, endSec: 420, title: '正片' },
    ],
    // 高能进度条（SDK 1.9.0）：timeSec 秒 + 0-1 热度值，渲染为进度条上方曲线
    highlightPoints: [
      { timeSec: 0, value: 0.1 },
      { timeSec: 120, value: 0.85 },
      { timeSec: 360, value: 0.35 },
    ],
    // 悬停画面预览（SDK 1.13.0）：按时间轴排列的雪碧图，鼠标悬停进度条时显示对应缩略帧
    preview: {
      intervalSec: 3,
      sheets: [
        { url: 'https://example.com/sprite-0.jpg', cols: 5, rows: 5, cellWidth: 240, cellHeight: 136, frameCount: 25 },
        { url: 'https://example.com/sprite-1.jpg', cols: 5, rows: 5, cellWidth: 240, cellHeight: 136, startSec: 75, frameCount: 12 },
      ],
    },
  })
  controls.on('action', (action) => {
    if (action.type === 'next') { /* 插件切换下一集并 update activeEpisode */ }
    if (action.type === 'episodes') { /* 打开插件自绘选集弹窗 */ }
    if (action.type === 'send-danmaku') { /* 用 action.text 处理弹幕发送 */ }
    if (action.type === 'select-quality') { /* 用 action.qualityId 切源，再 update activeQuality */ }
  })
  await controls.update({ activeEpisode: 1, activeQuality: '720p' })
  // 加载/切集阶段保持控制条显示；开始真正播放后再交由宿主计时自动隐藏
  await controls.update({ loading: true })
  await controls.update({ loading: false })
  // 打开插件自己的抽屉/弹层时临时隐藏；关闭后恢复
  await controls.setHidden(true)
  await controls.setHidden(false)
  // 插件自绘 UI 跟随宿主控制条显隐（不要自己实现隐藏计时器）
  const offVisibility = vbox.player.controls.onVisibility((visible) => {
    document.documentElement.classList.toggle('is-ui-hidden', !visible)
  })
  offVisibility()
}
```

- 宿主在插件页视频区底部直接渲染 VBox 原版的 `PlayerControls`（进度条、手势拖拽、音量浮层、倍速、全屏、选集、弹幕开关、滤镜/画质增强浮层等），插件不需要也不能复制一套自己的播放控制条样式。能力为 `player.controls`；调用前用 `vbox.supports('player.controls')` 检测，缺失时改用覆盖层播放（`player.play` 不传 `element`，由宿主自带控制条）。
- `buttons` 是布局声明：只渲染列出的按钮，顺序沿用 VBox 原版布局；支持 `prev` / `play` / `next` / `replay` / `loop` / `episodes` / `intro` / `outro` / `danmaku` / `mini-progress` / `enhance` / `quality` / `rate` / `volume` / `fullscreen`。`quality` 需要同时传 `qualities`（当前 `activeQuality` 为选中项 id）；`episodes` 提供剧集标题列表，宿主用于选集浮层及上一集/下一集禁用判断；`episodesExternal: true` 时内置选集浮层不响应，点击「选集」按钮（含折叠进「更多操作」的入口）改为派发 `episodes` action，供插件打开自绘选集弹窗。`prevDisabled` / `nextDisabled` 可覆盖上一项/下一项按钮禁用态（例如信息流视频上下切换）。`danmakuInput: true` 会在按钮行中间渲染紧凑弹幕输入框（`danmakuInputPlaceholder` 可选），提交时派发 `send-danmaku` 动作并携带 `text`（已去首尾空白、最长 50 字）；输入框聚焦时宿主保持控制条可见。启用 `enhance` 还需要 `filters` 权限，会话滤镜由宿主控制条的原生浮层管理并遵守会话滤镜规则。
- 宿主直接执行原生命令：播放/暂停、seek、音量/静音、倍速、全屏（以及 `enhance` 浮层里的会话滤镜开关）；`volume` / `mute` / `rate` 执行后向插件派发同名 `action`（`rate` 携带 `value`，SDK 1.10.0 起）仅用于同步插件本地状态。其余变化发 `action` 给插件处理：`prev`、`next`、`replay`、`episodes`（`episodesExternal` 模式下点击选集按钮）、`send-danmaku`（带 `text`）、`select-episode`（带 `index`）、`toggle-loop`、`toggle-danmaku`、`toggle-mini-progress`、`select-quality`（带 `qualityId`）、`set-intro` / `clear-intro`、`set-outro` / `clear-outro`、`set-danmaku-opacity` / `set-danmaku-speed` / `set-danmaku-font-size` / `set-danmaku-area` / `set-danmaku-font-family` / `set-danmaku-font-weight` / `set-danmaku-color`。插件处理后用 `update()` 回写 `activeEpisode`、`activeQuality`、`loop`、`danmaku`、`introSec`、`outroSec`、`chapters`、`highlightPoints` 等声明式状态。
- 章节进度条（`chapters`）与高能进度条（`highlightPoints`，SDK 1.9.0）：`chapters` 为 `{ startSec, endSec?, title?, image? }[]`（最多 200 项），宿主在进度条上渲染章节起点刻度，悬停提示显示章节名、时间与画面预览；`endSec` 缺省时该章节延续到下一章或视频结尾；`image`（SDK 1.13.0）为可选章节封面 http(s) URL，在无帧预览或帧预览加载失败时作为悬停卡片兜底。`highlightPoints` 为 `{ timeSec, value }[]`（最多 600 项，`value` 裁剪到 0-1），宿主在进度条上方绘制平滑热度曲线并在悬停提示中显示高能百分比。两者都遵循 `update()` 整体替换语义，传 `[]` 可清除；不影响进度条原有的缓冲区间、片头片尾标记与拖动交互。
- 进度条悬停画面预览（`preview`，SDK 1.13.0）：`{ intervalSec, sheets }`，`intervalSec` 为相邻帧时间间隔（秒，0 < intervalSec <= 3600），`sheets` 是按时间顺序排列的雪碧图数组（最多 64 张、总帧数不超过 5000）：`{ url, cols, rows, cellWidth, cellHeight, startSec?, frameCount? }`。`url` 必须为 http(s) 图片地址，`cols` / `rows` 取 1-32，`cellWidth` / `cellHeight` 为单帧像素尺寸（0-4096）；`frameCount` 缺省为 `cols × rows`，`startSec` 缺省时按前序拼图的帧数与 `intervalSec` 顺延。宿主按悬停时间定位拼图与格子并显示缩略帧、时间与章节名；无 `preview`、图片加载失败或无对应章节时降级为章节封面或紧凑文字提示。`preview` 遵循整对象替换语义，传 `null` 清除；旧宿主忽略该字段，不影响原有进度条交互。
- `update(patch)` 只合并传入字段（浅合并，数组/对象整体替换）；`setHidden(true)` 用于插件打开自己的评论抽屉/全集弹层/表单时让出底部交互区域，关闭后恢复。`loading: true`（插件解析片源/加载详情/切集阶段）会保持控制条显示且不自动隐藏；`hovering: true` 手动声明鼠标悬停在插件自绘 UI 上时暂停自动隐藏倒计时。也可以在插件自绘 UI 容器上添加 `data-vbox-controls-hover` 属性，SDK 会自动跟踪指针悬停并通过 `hovering` 通知宿主（与手动值取或）。控制条只有真正进入播放（playing 且有画面、未暂停、未缓冲）后才会在鼠标空闲约 2.8 秒时自动隐藏；加载、切集、暂停、缓冲、播完或悬停时保持可见。切集/切换推荐剧时，插件应先让宿主显示控制条并声明 `loading`，即使此前已自动隐藏也要先显示；开始播放后才重新开始倒计时。
- 显隐订阅：`vbox.player.controls.onVisibility(listener)` 在控制条整体显隐变化时回调，注册后若宿主已同步过状态会立即回调一次，返回取消监听函数。SDK 同时维护 `<html data-player-controls="visible|hidden">` 与 `<html data-player-fullscreen>`（全屏态）属性，以及旧宿主仍会派发的 `vbox:controls-visible` 窗口事件，供插件的自绘顶栏/信息区/HUD 跟随控制条显隐。
- 同一时刻每个插件会话只允许挂载一个控制条，重复 `mount()` 返回 `E_BUSY`；`controls.destroy()` 或 iframe 重载/页面卸载会移除控制条并清理会话滤镜。宿主在内嵌原生播放进行中或插件声明 `loading: true` 时挂载/显示控制条，覆盖层播放由宿主自己的播放器页面控件接管。
- 弹幕设置：弹幕按钮默认悬停展开宿主弹幕设置浮层（显示区域、字体 `danmakuFontFamily`：`default` / `sans` / `serif` / `kai` / `round`、粗细 `danmakuFontWeight`：400 细体 / 600 中等 / 800 粗体、颜色 `danmakuColor`、不透明度、速度、字号）；`danmakuSettings` 仅为兼容保留，不再控制浮层显隐；对应变化通过 `set-danmaku-font-family` / `set-danmaku-font-weight` / `set-danmaku-color` 等 action 回传插件。点击弹幕按钮切换总开关；按钮收进「更多操作」后仍保留同一弹幕设置二级浮层。弹幕叠加层按这些配置渲染，并将文本中的 `[笑哭]` 等平台表情码转换为 Emoji（附带 Emoji 字体回退）。
- 控制条只负责 UI：播放画面仍是 `vbox.player.play(..., { element })` 的内嵌 mpv；`vbox.player.controls` 本身不启动播放。

#### 7.4.8 竖向视频流切换约定（固定挖空区 + 封面过渡）

- 插件把 `vbox.player.play(..., { element })` 或 `vbox.player.surface` 使用的透明元素放在页面根节点，并保持其位置/尺寸在切换期间不变；不要让挖空元素随 `scroll-snap` 卡片一起滚动。
- 卡片列表只负责封面、信息与交互层；拖动/滚动/自动切换时显示相邻卡片封面并滑动，封面淡入与淡出建议使用 50ms 过渡，新视频真正进入 `playing` 后至少保持 100ms 再淡出封面露出视频，避免打开阶段露出黑帧。
- 拖动未达到切换阈值松手时必须平滑回弹到原视频且不重新打开播放器；宿主不自动隐藏/暂停 mpv，也不再提供滚动冻结帧或 `data-vbox-scroll-ignore` 约定。

#### 7.4.6 字幕 / 音轨轨道：`vbox.player.tracks`（`player.tracks`，已实现）

```ts
if (vbox.supports('player.tracks')) {
  const tracks = await vbox.player.tracks.get()
  tracks.audioTracks // [{ id, label, lang?, codec?, external }]
  tracks.subtitleTracks
  tracks.activeAudioId // 'no' = 关闭
  tracks.activeSubtitleId

  await vbox.player.tracks.setAudio('2')
  await vbox.player.tracks.setSubtitle('no')

  // 直接弹出宿主原生字幕文件选择框并加载（取消返回 null）
  const picked = await vbox.player.tracks.pickSubtitle()
  // 或用统一文件选择器选文件后加载（只允许本会话选过的路径）
  const file = await vbox.files.pick({
    title: '选择字幕',
    filters: [{ name: '字幕', extensions: ['srt', 'ass', 'ssa', 'vtt'] }],
  })
  if (file) await vbox.player.tracks.addSubtitle(file.path)

  const off = vbox.player.tracks.onChange((snapshot) => {
    // 轨道列表或当前轨道变化
  })
  off()
}
```

- `get()` 返回当前本插件原生播放的轨道快照（来自 mpv `track-list`）；插件没有活动原生播放时返回空列表。`setAudio(id)` / `setSubtitle(id)` 切换轨道，`id` 为轨道 id 字符串或 `'no'`；轨道列表已知时切换不存在的 id 返回 `E_NOT_FOUND`；无活动播放返回 `E_PLAYER`。需要 `player` 权限。
- `pickSubtitle()` 打开宿主原生字幕选择框（`srt/ass/ssa/vtt/sub/sup/smi/lrc/ttml/dfxp`），选中后经 `player_add_subtitle` 加载到当前播放并自动选中新轨；返回 `{ path, name }`，取消返回 `null`。
- `addSubtitle(path)` 只接受本会话通过 `vbox.files.pick*` 或 `pickSubtitle()` 选择过的路径，否则以 `E_PERMISSION_DENIED` 拒绝，防止插件猜测任意本地文件路径；`iframe` 重载/会话切换会清空白名单。加载失败（文件被删/格式不支持）由宿主报错。
- `onChange(listener)` 在轨道列表或当前轨道变化时触发，返回取消监听函数。
- `progress` 事件载荷包含 `time` / `duration` / `percent` 与 `bufferSpeedBps`（当前网络缓冲/下载速度，字节/秒；0 表示未知或未在下载），可用于播放器 HUD 的实时网速显示。

#### 7.4.7 插件播放缓存：`vbox.player.cache`（`player.cache`，已实现，SDK 1.12.0）

```ts
if (vbox.supports('player.cache')) {
  await vbox.player.cache.set('detail:123', detail, { ttlSec: 7 * 86400 })
  const hit = await vbox.player.cache.get('detail:123') // { value, savedAt, expiresAt } | null
  await vbox.player.cache.set('play:123|sid-1|HD', playback, {
    ttlSec: 7 * 86400,
    expiresAt: playback.expiresAt, // 绝对毫秒时间戳；与 now + ttlSec 取较早值
  })
  const keys = await vbox.player.cache.keys()
  await vbox.player.cache.remove('detail:123')
  await vbox.player.cache.clear()
}
```

- 用于缓存剧集详情、解析结果与短期播放地址等**可重新获取**的数据；持久化到宿主插件数据目录的独立 `playback-cache.json`，**不占 `vbox.storage` 配额**，卸载插件时随插件数据目录清除。需 `player` 权限；旧宿主没有该能力时先用 `vbox.supports('player.cache')` 判断并回退 `vbox.storage`。
- `get(key)`：键不存在或已过期返回 `null`（过期条目由宿主清理）；命中返回 `{ value, savedAt, expiresAt }`，时间戳均为 Unix 毫秒。
- `set(key, value, options?)`：只接受 JSON 兼容值（`undefined` 非法）；`ttlSec` 默认 `86400`，超出 `60–604800` 会夹到范围内；`expiresAt` 必须是正数毫秒时间戳；实际过期时间 = `min(now + ttlSec, expiresAt)`，若已过期则不会写入并移除同键旧项。
- `keys()` 只返回未过期的键（排序）；`remove` / `clear` 幂等。
- 配额与淘汰：键 1–128 字符（禁止控制字符）；单值 UTF-8 JSON 序列化后 ≤ 1 MB；总容量 ≤ 8 MB / 256 条；写入前先清理过期条目，仍超限时按 `savedAt` 淘汰最旧条目；单条超限抛 `E_STORAGE_QUOTA`。文件损坏时按空缓存处理，下次写入覆盖重建。
- 跨窗口/重启共享：同一插件的所有会话（主窗口、独立插件窗口、开发会话）读写同一份缓存；按插件会话隔离，不能读取其它插件的缓存。
- 缓存文件**不加密**，不要存 Cookie、账号密码、长期 token 等敏感凭据；带签名的播放地址应把 `expiresAt` 传给宿主并做好播放失败后的失效重解析，缓存内容只是加速，不应成为唯一数据源。
- 旧宿主（SDK < 1.12.0）没有 `player.cache`；插件可检测 `vbox.supports('player.cache')` 后降级到 `vbox.storage`，并注意 `vbox.storage` 的配额限制。

### 7.5 系统时钟：`vbox.system.clock()`（`system.clock`，已实现）

```ts
if (vbox.supports('system.clock')) {
  const clock = await vbox.system.clock()
  // { epochMs, time: 'HH:mm:ss', utcOffsetMinutes: 480, timeZone: 'Asia/Shanghai' }
}
```

- 读取宿主本地系统时钟：`epochMs` 为 UTC 毫秒时间戳，`time` 为宿主本地 24 小时制 `HH:mm:ss`，`utcOffsetMinutes` 为相对 UTC 的分钟偏移（东为正），`timeZone` 为 IANA 时区名（未知为空串）。纯本地读取，无需权限；调用前用 `vbox.supports('system.clock')` 检测，旧宿主可退回浏览器本地 `Date`。

### 7.6 vbox.download

```ts
const task = await vbox.download.create({
  url: 'https://www.douyin.com/aweme/v1/play/?video_id=...',
  title: '视频标题',
  cover: 'https://p3.douyinpic.com/cover.jpg',
  referer: 'https://www.douyin.com/',
})
vbox.download.onChange((t) => {
  // t.id === task.id 时更新进度；用 t.status 判断完成/失败
})
```

- 下载任务进入 VBox 的全局下载队列，和 VBox 自身/其它插件的下载任务一起排队；关闭插件页或重启 VBox 后任务仍存在（队列的持久化与恢复由宿主负责）。插件页关闭后 `onChange` 不再派发，重新打开时用 `list()` 拉取当前状态。
- 字段：`title` 必填（任务展示名，最终文件名由 VBox 下载设置决定）；`url`、`cover` 都要命中 `net` 白名单；`headers`、`referer`、`userAgent` 用于下载请求，Cookie 自动附带插件容器里的 Cookie；`decryptKey`（可选）接受 base64 的 16 字节 content key、32 位 hex 或 `spade_a` base64，提供时宿主在直链下载完成后把 CENC（AES-128-CTR）加密 MP4 解密为普通 MP4 再登记完成（任务字节数按成品统计）；下载器不支持的 URL 类型（如需要额外解密的私有协议或 HLS/DRM）以 `E_NOT_SUPPORTED` 拒绝。
- 任务只对创建它的插件可见：`list()` 只返回本插件创建的任务；`get()` 对未知或不归属的任务返回 `null`；`pause` / `resume` / `cancel` / `retry` 对未知任务抛 `E_NOT_FOUND`，对状态不允许的任务（如 `pause` 一个已完成任务）抛 `E_INVALID_ARGUMENT`。
- 状态机：`queued → downloading ↔ paused`，`downloading → completed | failed | cancelled`，`failed | cancelled → queued`（`retry()`）。`completed` 是终态；`cancel()` 后不可 `resume`，需要 `retry()` 重新入队。
- 下载进度：`onChange` 在任务创建、状态变化、进度变化时触发；进度节流到每任务每秒最多 2 次；`percent` 在总大小未知时为 null。宿主不保证 `onChange` 送达每一条中间进度，UI 请以最新一条快照为准。
- 插件不得自行用 `vbox.net` 下载大文件再转存；这是下载能力存在的意义，也避免把文件内容塞进 iframe 内存。
- 去重由插件负责（例如用 `vbox.storage` 记录已发起任务的 key，或先 `list()` 检查同 URL 的未完成任务）；宿主不会阻止同一 URL 的多次下载。

### 7.7 vbox.filters

```ts
const packs = await vbox.filters.list()
// [{ id: 'artcnn', name: 'ArtCNN', kind: 'shader', enabled: true, ... }]
await vbox.filters.apply(['artcnn', 'cas']) // 按顺序附加到本插件会话
// 当前插件没有原生播放时调用也可以，设置会在下一次播放生效
await vbox.filters.clear()
```

- `list()` 返回 VBox 已安装的滤镜资源包（内置和用户安装的），`kind` 为 `shader`（GLSL 着色器包）、`lavfi`（FFmpeg 滤镜包）或 `bundle`（两者都有）；`enabled` 是 VBox 全局设置中的启用状态。包的具体内容（着色器、预设、参数）由其自身清单决定，插件只能按包 id 选择，不能下发任意 GLSL 代码、lavfi 字符串或 mpv 选项。
- 插件会话的实际滤镜链 = VBox 全局已启用的滤镜包 + 通过 `apply()` 附加的包（按 `apply()` 数组顺序追加、按包 id 去重）。全局设置始终由用户控制，插件不能停用或修改它。
- `apply(packIds)` 全量替换本插件的附加列表；任一 id 未安装则整次调用以 `E_NOT_FOUND` 失败，列表保持不变。传入 `[]` 等同 `clear()`。
- `apply()` / `clear()` 立即作用于本插件当前的原生播放会话，并在之后本插件发起的播放中保持；插件 iframe 卸载或页面刷新后附加列表清空，下一次打开需要重新 `apply()`。不改变 VBox 全局滤镜设置，也不影响其它插件或普通播放。
- 滤镜作用于 mpv 播放的原生画面（覆盖层和表面）；iframe 内的 `<video>` 不走 VBox 滤镜管线，只能用 CSS/WebGL 做轻量视觉处理，不能声称使用了 VBox 滤镜。

### 7.7.1 vbox.danmaku（danmaku 能力）

```ts
const danmaku = await vbox.danmaku.mount({
  items: [
    { id: '1', timeMs: 800, text: '前方高能', mode: 'rtl', color: '#ffffff' },
    { id: '2', timeMs: 1200, text: '顶部弹幕', mode: 'top' },
  ],
  enabled: true,
  speed: 150,
  fontSize: 16,
})
await danmaku.addItems([{ timeMs: 5000, text: '追加载入的弹幕' }])
await danmaku.setItems([{ timeMs: 1000, text: '切集后替换列表' }])
await danmaku.setEnabled(false) // 打开插件自己的抽屉/弹层时暂停显示
await danmaku.destroy()
```

- 宿主在原生播放器上方使用开源库 `danmaku`（weizhenye/Danmaku，DOM 引擎）渲染弹幕，并跟随宿主原生播放进度显隐/暂停/seek；VBox 原生播放器（B 站弹幕）与插件页叠加层使用同一套渲染组件和 `danmaku` 库，不再通过 mpv ASS 外挂字幕绘制弹幕。
- `VBoxDanmakuItem.timeMs` 为出现时间（毫秒）；`mode` 默认 `rtl`，也接受 B 站数值（1-3 滚动、4 底部、5 顶部）；`color` 可传 `0xRRGGBB` 数值或 CSS 颜色；单条 `fontSize` 可覆盖默认字号。数组最多 10000 条，单条文本截断到 200 字符。
- `setItems()` 全量替换并重置时间游标（切集/换列表用）；`addItems()` 按 `id` 或 `timeMs+text` 去重后追加（分页窗口/用户新发弹幕用），超过上限抛 `E_INVALID_ARGUMENT`；`setEnabled()` 只控制显隐，保留列表与进度；`update({ enabled, speed, fontSize, opacity, area, fontFamily, fontWeight, color })` 调样式/速度；`clear()` 清空列表；`destroy()` 移除叠加层。
- 同一插件会话只允许挂载一个弹幕层，重复 `mount()` 返回 `E_BUSY`；挂载需 `player` 权限。宿主只在内嵌原生播放活跃时显示插件弹幕；覆盖层播放或 iframe 卸载/`destroy()` 后立即移除。
- 插件只用 `vbox.supports('danmaku')` 检测能力；缺失时保持无弹幕叠加，不应把该能力宣称为 CSS 弹幕或 `<video>` 弹幕。

### 7.8 vbox.storage

```ts
await vbox.storage.set('liked', ['123', '456'])
const liked = await vbox.storage.get<string[]>('liked') ?? []
const allKeys = await vbox.storage.keys()
```

- 以插件 `id` 为命名空间隔离，键值对按 JSON 序列化持久化到宿主数据目录；数据可在插件更新后保留，卸载插件时随插件数据删除（宿主卸载确认页会说明）。
- 键：1–128 字符，只允许字母、数字、`.`、`_`、`-`；值：JSON 兼容（对象、数组、字符串、有限数字、布尔、null）；`undefined` 不是合法值（get 不存在返回 `undefined`，与存入 `null` 不同）。`Date`、`Map`、`Set`、函数、循环引用、`BigInt` 会被拒绝（`E_INVALID_ARGUMENT`）。
- 配额：每插件总计 5 MB（按 UTF-8 JSON 字节数计），单值 ≤ 1 MB；超限抛 `E_STORAGE_QUOTA` 且不产生部分写入。
- 存储**不加密**，不要存密码、Cookie、令牌等敏感信息；登录态由宿主的 Cookie 容器管理。
- 操作串行化由宿主保证：同一插件的 `set` / `remove` / `clear` 按调用顺序生效；不要依赖不同 key 写入的原子事务。
- 跨窗口状态接力（主窗口 → 独立插件窗口）：两个窗口共享同一插件的 `vbox.storage`。建议写入带 `version`、`savedAt` 的原子快照，恢复端校验版本、字段合法性和过期时间（例如 3 分钟内），只保存短剧/分集 ID、下标、进度、详情模式等非敏感元数据；不要持久化播放地址、解密密钥或 Cookie。独立窗口可通过 `vbox.app.windowKind === 'popup'` 判断并优先从接力快照恢复，失败时回退普通本地恢复流程。主窗口写入时注意节流（例如 250–300 ms 防抖、播放进度每秒最多一次），避免频繁写配额。

### 7.8.1 vbox.history / vbox.favorites（`library` 权限，SDK 1.2.0）

- `vbox.history.record({ id, name, cover?, epIndex?, epTitle?, positionSec?, durationSec?, updatedAt? })`：写入/更新本插件的一条观看历史（同一 `id` 覆盖），返回保存后的记录。
- `vbox.history.list()`：读取本插件的全部观看历史（`updatedAt` 倒序）。
- `vbox.history.remove(id)` / `vbox.history.clear()`：删除单条或清空本插件的观看历史。
- `vbox.favorites.list()` / `add({ id, name, cover?, year?, area?, remark?, createdAt? })` / `remove(id)` / `check(id)`：读写本插件收藏；`add` 返回保存后的记录。
- 记录在宿主中以 `siteKey = plugin:<插件 id>`、`siteName = 插件清单 name` 保存，与 VBox 统一收藏/历史/下载页面互通；插件只能操作自己的记录，越权 id 仍按同一站点前缀隔离。
- 需要清单声明 `library` 权限；调用前先用 `vbox.supports('history')` / `vbox.supports('favorites')` 检测能力，不支持时优雅降级。

### 7.9 vbox.ui / vbox.theme

```ts
vbox.ui.toast('已加入收藏', { type: 'success' })
const ok = await vbox.ui.confirm({
  title: '删除收藏',
  message: '确定取消收藏这个视频吗？',
  danger: true,
})
await vbox.ui.copyText('https://www.douyin.com/video/123')
await vbox.ui.openUrl('https://www.douyin.com/')

const off = vbox.theme.onChange((mode) => {
  // mode: 'light' | 'dark'，CSS token 已同步更新
})
```

- `toast` 纯文本，不允许 HTML；`confirm` 的标题、按钮文案由插件提供，样式由宿主统一（危险操作用 `danger: true` 把确认按钮标红）；不使用浏览器原生 `alert` / `confirm` / `prompt`（沙箱下被禁用）。
- `copyText` 复制纯文本；`openUrl` 仅接受 `http:` / `https:`，在用户手势内调用，宿主可用系统浏览器打开。
- 主题：宿主在 iframe 文档上注入设计 token 与基础样式，并在 `<html>` 设置 `data-vbox-theme="light"` 或 `"dark"`；`vbox.theme.tokens` 是当前 token 的快照，`onChange` 在主题切换后触发。插件应只使用 token，不写死颜色（详见第 8 节）。
- **SDK UI Kit（SDK 1.3.0）**：宿主随 SDK 注入公共样式 `<style id="vbox-ui-kit">`，提供与 VBox 宿主一致的卡片与海报卡片样式（只依赖设计 token，跟随主题与亚克力变化）。样式源与 VBox 前端共用同一份 `src/styles/vbox-ui-kit.css`，原生组件（面板、分段标签、海报卡片等）也直接使用这些类：
  - 布局 / 通用：`.vbox-card`、`.vbox-panel`（`--inset`）、`.vbox-tag`、`.vbox-toolbar`、`.vbox-icon-btn`、`.vbox-segmented`（`--inset` / `--wrap` / `is-scrollable`）+ `.vbox-segmented__viewport` / `.vbox-segmented__item`（`is-active` / `is-muted`）/ `.vbox-segmented__count`（`--alert`）、`.vbox-poster-grid`、`.vbox-poster-skeleton`（配合 BEM 元素 `__cover` / `__line` / `__line--short`）。
  - 工具条 / 分段筛选 / 圆形按钮：与 VBox 收藏页等列表页头部同款「卡片底 + `--shadow-1`」胶囊；`.vbox-toolbar__sep` 为胶囊内 1px 竖线分隔；`.vbox-segmented__item.is-active` 为实心主色胶囊，`.vbox-icon-btn` 为 36px 圆形按钮（hover 升级 `--shadow-2`）；放进 `.vbox-toolbar` 内的 `.vbox-icon-btn` 自动变为 32px、`--surface-2` 底且无投影的紧凑按钮。
  - 滚动与吸顶页头：`.vbox-page-scroll`（配 ElScrollbar，`--fill` 撑满一屏；宿主历史/收藏/下载与插件二级页共用同一整页滚动结构）、`.vbox-page-fixed`（固定分割整屏布局：统一 `padding: var(--space-4)` / `gap: var(--space-4)`，顶部导航与下方内容区固定在一屏内，内容区各自内部滚动）、`.vbox-page-content`（滚动页内容壳，统一 `padding: var(--space-4)` / `gap: var(--space-4)`）、`.vbox-page-body`（顶部导航下方主体区，撑满剩余高度）、`.vbox-page-head`（`is-sticky` 吸顶 `top: var(--space-4)` / `z-index: 99`、`is-wrap` 允许换行，配合 `__lead` / `__tools` 左右槽位）。
  - 顶部操作条：`.vbox-page-header`（浮动胶囊组，无整条卡片底，`min-height: 40px`）：无标题页面使用左上角独立的 40px 圆形返回胶囊（直接子元素 `.vbox-icon-btn` 或 `.vbox-page-header__back`）；有标题页面使用 `.vbox-page-header__back--titled` 把返回箭头、`.vbox-page-header__back-sep` 竖线与标题（`__name` / `__sep` / `__meta`）合并进同一个 40px 胶囊；右侧工具胶囊 `.vbox-toolbar`（或 `.vbox-page-header__tools`，默认靠右；文字动作可用 `.vbox-btn--quiet`，分隔用 `.vbox-toolbar__sep`）。需要把工具胶囊与左侧内容拉开时可在中间放 `.vbox-page-header__spacer`。旧版独立标题胶囊 `.vbox-page-header__title` 保留兼容。与 VBox 点播详情页和插件子页共用同一份样式。
  - 海报卡片：`.vbox-poster-card`（状态 `.is-disabled`），元素 `.vbox-poster-card__cover`、`__img`、`__fallback`、`__badge`（修饰 `--rating`）、`__actions`、`__action`、`__progress`、`__progress-fill`、`__meta`、`__title`、`__line`、`__line--desc`。封面固定 `2:3`，标题 2 行截断，其余信息单行省略；hover/focus 上浮并显示操作按钮。
  - 视频插件面板与覆盖层：`.vbox-video-drawer*`（右侧评论 / 弹幕抽屉，含评论回复列表 `.vbox-video-comment-replies` / `.vbox-video-comment-reply*`）、`.vbox-video-sheet*` 与 `.vbox-video-episode-*`（底部选集面板、虚拟卡片、覆盖式滚动条）、`.vbox-video-buffering`（居中玻璃胶囊加载提示），以及 `.vbox-video-stage` / `.vbox-video-scrim` / `.vbox-video-topbar` / `.vbox-video-meta` / `.vbox-video-rail` / `.vbox-video-hud`（标题、简介、互动栏、顶部栏、控制栏统一显隐动画：顶部栏 0.22s 上移 6px，其余 0.24s，简介下移 8px、互动栏右移 10px）；与 `VBox-plugins/packages/vbox-ui-kit` 的 `VideoCommentDrawer` / `VideoEpisodeSheet` / `VideoBuffering` 组件配套使用，所有视频插件共享同一份 DOM 结构与视觉样式。UI Kit 1.3.0（SDK 1.10.0）起 `VideoCommentDrawer` 支持通过 `loadReplies(comment, cursor)` / `submitReply(comment, text, replyTo)` 回调展开、加载更多与发表评论回复。
  - 视频插件图标：统一使用 `@vbox/ui-kit` 的 `AppIcon`（Solar Icons，支持 `weight="linear | line-duotone"`）。普通态用 `linear`，选中 / 开启态用 `line-duotone`（如已点赞 `heart`、已收藏 `star`、已追更 `bell-ring`、已预约 `star/check`、已关注 `userCheck`、当前评论/弹幕 Tab 与开启的弹幕）；选中色沿用各控件原有主题色，不额外覆盖 `--solar-secondary-opacity`（保持 Solar 默认值）。
  - JS 便捷方法：`vbox.ui.posterCard(options)` 返回一个填充了类名、结构、键盘/点击语义和操作按钮的 `HTMLElement`；`vbox.ui.kitVersion` 为 UI Kit 版本（当前 `1.3.0`）；支持检测使用 `vbox.supports('ui.kit')`。Vue / React 组件可直接按上述类名渲染，也可以用 `posterCard()` 生成节点。

### 7.10 vbox.auth（auth.login / auth.token 能力）

```ts
// 仅当 supports('auth.login') 为 true 时可用
const { success } = await vbox.auth.openLogin({
  url: 'https://www.douyin.com/',
  readyCookie: 'sessionid',   // 判定登录成功的 Cookie 名，默认 sessionid
  timeoutSecs: 180,
})
if (!success) return  // 用户取消或超时
const logged = await vbox.auth.status()   // { loggedIn: boolean }
const me = await vbox.net.json('https://www.douyin.com/aweme/v1/web/aweme/me/')
// 退出登录：await vbox.auth.logout()

// token 体系站点（SDK 1.14.0+，需 supports('auth.token')）：登录态在 localStorage / sessionStorage
if (vbox.supports('auth.login') && vbox.supports('auth.token')) {
  const result = await vbox.auth.openLogin({
    url: 'https://example.com/login',
    readyTokenKey: 'token',      // 轮询该 Web Storage 键，非空即视为登录成功（token 模式优先于 readyCookie）
    tokenStorage: 'local',       // 'local'（默认）或 'session'
    tokenPath: 'value',          // 键值为 JSON 时取 value 字段；省略时自动尝试 value/token/accessToken/access_token/tokenValue
    timeoutSecs: 180,
  })
  if (result.success && result.token) {
    // 插件自行把令牌放到业务请求头（如 token / Authorization），由宿主隔离存储持久化
  }
  const saved = await vbox.auth.getToken()   // 再次读取宿主持久化的令牌；无则 null
  // 退出登录：await vbox.auth.logout()
}
```

- 宿主打开一个由宿主 UI 承载的独立登录窗口（不是插件 iframe 内的页面），使用**按插件 id 隔离**的 Cookie 容器与登录令牌存储；用户自己完成扫码、验证码、登录等流程。默认轮询 Cookie：发现 `readyCookie` 出现即视为登录成功并 resolve `{ success: true }`；用户关闭窗口 resolve `{ success: false }`；超时以 `E_TIMEOUT` 拒绝。
- token 模式（SDK 1.14.0，`auth.token`）：设置 `readyTokenKey` 后不再等待 `readyCookie`，宿主通过 WebView 读取 `tokenStorage` 中该键的原始值，按 `tokenPath`（JSON 点路径）或常见字段提取令牌；登录窗首次加载时清除该键残留旧令牌（`sessionStorage` 标记避免站内跳转误清）。成功后返回 `{ success: true, token }`，同时把令牌持久化到 `extensions-data/<id>/auth-token.json`（会话 Cookie 仍倒入 Cookie 容器）。`vbox.auth.getToken()` 返回持久化令牌或 `null`；`status()` 的 `loggedIn` 为 Cookie 容器或令牌任一非空；`logout()` 同时清空 Cookie 容器与令牌。
- `openLogin()` 的 `url` 必须命中该插件 `net` 白名单，否则以 `E_NOT_ALLOWED` 拒绝。跨域 OAuth 跳转涉及的域名需提前写进 `net`。
- 登录窗口中的 Cookie 保存在宿主（持久化到 `extensions-data/<id>/cookies.json`），插件无法读取、写入或导出；之后该插件在 `net` / 媒体 / 播放 / 下载中命中白名单的请求会自动附带这些 Cookie。token 模式返回的令牌由插件显式附加到业务请求头，不写日志；`status()` / `getToken()` / `logout()` 分别用于查询登录态、读取令牌和清除登录态。
- 若业务 API 位于不同域名，需在清单 `auth.cookieBridge` 声明来源域、目标主机与 Cookie 名（见 3.6）；宿主只在来源 Cookie 与目标主机均匹配时自动桥接，插件不能绕过该规则在同源以外直接携带 Cookie。
- 插件应始终用 `vbox.net` 发一个自身业务请求来确认登录态可用，不要仅凭 `success` 判断业务接口权限。

### 7.11 示例：一次完整交互

```ts
async function openVideo(item: FeedItem) {
  // 1. 图片走宿主代理，自动带 Cookie/Referer
  item.coverUrl = await vbox.media.image({
    url: item.cover,
    referer: 'https://www.douyin.com/',
  })

  // 2. 原生播放：覆盖层；首期即可用
  const handle = await vbox.player.play({
    url: item.playUrl,
    referer: 'https://www.douyin.com/',
    headers: { 'User-Agent': navigator.userAgent },
    title: item.title,
  })
  handle.on('ended', () => nextVideo())

  // 3. 用户点下载：进入 VBox 下载队列
  await vbox.download.create({
    url: item.playUrl,
    title: item.title,
    cover: item.cover,
    referer: 'https://www.douyin.com/',
  })

  // 4. 记住最近观看
  await vbox.storage.set('lastWatched', { id: item.id, at: Date.now() })
}
```

### 7.12 vbox.files（files.pick 能力，已实现）

```ts
if (vbox.supports('files.pick')) {
  const one = await vbox.files.pick({
    title: '选择本地字幕',
    filters: [{ name: '字幕文件', extensions: ['srt', 'ass', 'vtt'] }],
  })
  // one: { path, name, size } | null
  const many = await vbox.files.pickMultiple({
    title: '选择图片',
    filters: [{ name: '图片', extensions: ['png', 'jpg', 'jpeg', 'webp'] }],
  })
  // many: VBoxPickedFile[]（取消返回 []）
}
```

- 打开宿主原生文件对话框（`rfd`），只返回用户明确选择的普通文件；取消时 `pick()` 返回 `null`，`pickMultiple()` 返回 `[]`。需要 `files` 权限。
- `title` 最多 80 字符单行文本；`filters` 最多 8 项，每项名称最多 40 字符，`extensions` 最多 16 个（不含点的 1–16 位 ASCII 字母数字，入参中的点/大小写会被规范化）；非法参数返回 `E_INVALID_ARGUMENT`。
- 返回的路径属于宿主本机文件系统；插件沙箱仍无法直接读取文件内容，只能用需要本地路径的宿主能力（如 `vbox.player.tracks.addSubtitle(path)`，且 `addSubtitle` 另有限定本会话选择白名单）。不要持久化或向第三方泄露路径。

## 8. 主题与基础样式注入

宿主要求：

- 在插件文档的脚本执行前，注入 VBox 当前主题的全部设计 token（与 VBox 前端 `src/styles/tokens.css` 同源）和一份基础样式；token 随主题切换实时更新，不需要刷新 iframe。
- 在 `<html>` 上设置 `data-vbox-theme="light" | "dark"`，并同步 `color-scheme`，保证原生表单控件、滚动条在暗色下正确。
- 宿主容器、iframe 元素和插件文档的根背景必须透明：VBox 的 `.app-content` 负责页面背景，开启亚克力效果时它可以透出窗口毛玻璃；插件只在卡片、面板等局部容器上使用 `--surface-*` 背景，不要用 `--bg` 铺满整个页面。
- 基础样式最小集（除根背景透明外，插件可以覆盖）：

```css
*, *::before, *::after { box-sizing: border-box; }
html, body { margin: 0; padding: 0; min-height: 100%; background: transparent !important; }
body {
  font-family: var(--font-family);
  font-size: var(--fs-body);
  color: var(--text);
  -webkit-font-smoothing: antialiased;
}
button, input, select, textarea { font: inherit; color: inherit; }
```

- 只注入 token、基础样式、SDK 与公开 VBox UI Kit 样式；不注入 VBox 的私有 Vue 组件或 Element Plus 样式。插件可直接使用 UI Kit 公开 `.vbox-*` 类或 `vbox.ui.posterCard()`，其余 UI 组件库仍按自己的包分发。

常用 token（键名以 `--` 开头）：

| 类别 | 变量 |
| --- | --- |
| 背景 / 表面 | `--bg`、`--surface`、`--surface-2`、`--surface-3`、`--surface-4`、`--surface-card`、`--surface-inset`、`--overlay`、`--content-bg`、`--shell-bg`、`--glass-bg`、`--glass-bg2`、`--glass-overlay-bg` |
| 文本 | `--text`、`--text-regular`、`--text-muted`、`--text-faint`、`--text-disabled`、`--text-strong`、`--text-on-accent` |
| 描边 | `--border`、`--border-light`、`--border-lighter`、`--edge`、`--edge-strong`、`--edge-accent` |
| 主色 / 语义 | `--accent`、`--accent-hover`、`--accent-weak`、`--accent-weak-hover`、`--accent-contrast`、`--danger`、`--danger-weak`、`--success`、`--success-weak`、`--warning`、`--warning-weak`、`--info`、`--info-weak` |
| 阴影 / 焦点 | `--shadow-1`、`--shadow-2`、`--shadow-3`、`--ring` |
| 圆角 | `--radius-sm`、`--radius-md`、`--radius-lg`、`--radius-xl`、`--radius-pill` |
| 字号 / 字体 | `--fs-display`、`--fs-title`、`--fs-body`、`--fs-meta`、`--font-family`、`--font-mono` |
| 间距 | `--space-1` … `--space-6` |
| 动效 | `--ease`、`--dur-fast`、`--dur-base`、`--dur-slow` |

示例：

```css
.card {
  background: var(--surface-card);
  color: var(--text);
  border: 1px solid var(--border-light);
  border-radius: var(--radius-lg);
  padding: var(--space-3);
  box-shadow: var(--shadow-1);
}
.primary { background: var(--accent); color: var(--text-on-accent); }
.danger { color: var(--danger); }
```

注意：

- `--glass-*` 仅在 VBox 开启亚克力时有意义；插件 iframe 不是毛玻璃层，使用它们作为普通半透明底色即可，不要假设能透出桌面。
- 不要把 VBox 内部的 `--el-*` 变量当作公共 API；也不要在插件里引用 VBox 的 CSS 类名。
- 需要针对暗色做额外调整时，用 `[data-vbox-theme="dark"]` 或 `vbox.theme.mode`，不要只依赖 `prefers-color-scheme`。

## 9. 安装、更新与分发

### 9.1 本地导入

用户在 VBox 插件中心（侧栏「插件」标题右侧的 + 打开）点击「本地安装」选择 `.vboxpkg` 文件：

1. 宿主校验 ZIP 结构、大小、清单和入口（第 2、3 节），解析真实的 `permissions`、`net`、`name`、`version`、`author`。
2. 展示安装确认页：插件信息、分级（仅 R18 插件显示 `R18` 标识）、权限清单、白名单主机、版本号（更新时显示新旧版本）；用户确认后写入插件目录并启用。若为 R18 插件且「显示 R18 插件」开关未开启，确认页提示安装后需开启该开关才会显示；未开启期间 R18 插件隐藏且启用/打开请求会被宿主拒绝。
3. 安装失败时保留旧版本（如果存在），向用户显示失败原因。
4. 本地导入不受网络限制，但仍受尺寸、路径安全和清单校验限制。浏览器/其它程序不能自动触发安装；必须由用户在 VBox 界面中选择文件。

### 9.2 网络安装

两种形式：

**（1）插件仓库索引**：宿主内置官方插件库索引
`https://raw.githubusercontent.com/q310550690/VBox-plugins/main/catalog/index.json`，并允许用户添加最多 5 个自定义仓库（HTTPS 索引地址，或 `https://github.com/<owner>/<repo>` 简写，自动映射为该仓库 `main` 分支的 `catalog/index.json`）。自定义仓库地址保存在 `<app_data_dir>/extensions.json` 的 `repos` 字段；插件中心的「插件仓库」页读取并显示索引中的插件列表、已安装版本与可更新状态，插件市场按 `categories` 分类筛选并支持搜索。索引格式（schemaVersion 1）：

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
      "order": 10,
      "homepage": "https://github.com/example/vbox-douyin",
      "versions": [
        {
          "version": "1.0.0",
          "sdk": "^1.0.0",
          "download": "https://github.com/example/vbox-douyin/releases/download/v1.0.0/douyin-1.0.0.vboxpkg",
          "sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
          "size": 1234567,
          "publishedAt": "2026-01-01T00:00:00Z",
          "rating": "G",
          "permissions": ["net", "media", "player", "download", "storage"],
          "net": ["api.example.com", "*.douyin.com", "*.douyinvod.com", "*.douyinpic.com"]
        }
      ]
    }
  ]
}
```

- 索引里的 `permissions` / `net` / `name` / `rating` 只用于列表预览，**最终以插件包内的 `plugin.json` 为准**；宿主下载后必须重新展示实际权限与分级并让用户确认。宿主解析索引时会校验 `permissions` 为已知权限、`net` 为主机白名单格式、`rating` 为合法分级（`G` / `R18`，省略时按默认 `G` 处理），并规范化去重。
- 仓库条目的 `categories` 为可选分类字符串数组（如 `["影音娱乐", "工具效率"]`，每项 1–24 个字符且不含控制字符，最多 6 项，自动去重）；仅用于插件中心的分类筛选，省略时前端按名称/简介回退分类。
- 仓库条目的 `icon` 为可选 HTTPS 图片地址（建议 256×256 的 PNG / WebP / JPG），`order` 为可选排序值（数字，升序；省略按 100，同值保持索引中的先后顺序）；两者仅影响仓库列表展示，不影响安装与更新。
- 仓库条目的 `hidden` 为可选布尔值（默认 `false`）；为 `true` 时不在插件市场列表展示，但仍参与更新检测与下载安装，用于仅供特定入口（如开发者模式中的能力演示）安装的插件。
- `sha256` 在索引安装中必填（64 位十六进制，宿主统一小写），宿主下载后校验失败则拒绝安装；`size` 可选但建议提供，用于提前判断大小（提供时须大于 0 且不超过 50 MB）。
- 仓库地址自身不受插件 `net` 白名单约束（它不是插件的行为，是用户主动添加的仓库），但必须使用 HTTPS；重定向也必须是 HTTPS。宿主对单个索引设置 1 MB 大小上限和 20 秒超时，拉取失败只在该仓库上显示错误，不影响其它仓库。
- 一个仓库可以列出多个插件和多个版本（`versions` 至少一项，宿主按版本号降序排列）；宿主用 `sdk` 语义范围匹配当前宿主 SDK 版本，默认选择最新兼容版本。没有兼容版本时仍显示条目但不可安装；已安装版本低于最新兼容版本时标记为可更新，更新走与网络安装相同的下载、SHA-256 校验、预览与用户确认流程。
- 索引中的 `versions` 通过 `download` 指向 HTTPS 插件包地址（通常是发布仓库的 GitHub Release 附件），安装来源会记录为该下载地址；同一索引内插件 `id` 与版本号不能重复。

**（2）直链安装**：用户粘贴 `.vboxpkg` 的 HTTPS 地址，宿主下载后按本地导入同样的流程校验并请求权限确认。直链安装不提供发布者签名（v1 未签名），用户应只安装信任来源的包；可选要求用户提供 `sha256` 进行校验（规划）。

无论哪种方式，安装前都要向用户展示权限确认；下载、校验、解压期间显示进度并允许取消。

### 9.3 更新

- 宿主主窗口启动后会静默检查官方与自定义插件仓库索引（延迟执行、失败静默，不阻塞启动）；发现已安装插件存在兼容的新版本时，侧栏插件入口与对应插件入口显示更新标记，并弹出一次更新提示，用户可打开插件中心的「可更新」页确认更新。安装完成后插件默认加入侧栏；可在插件中心的「侧边栏插件」页拖动排序，也可通过侧栏每项右侧菜单或插件中心右上角「侧边栏插件」按钮固定置顶、隐藏显示；插件中心的「开发文档」按钮在独立 Tauri 窗口中打开开发文档。
- 同一个 `id`、更高 `version` 的新包视为更新。仓库安装可检查更新；本地导入高版本同样可更新。
- 更新流程与安装相同：重新校验 → 对比权限和 `net` → 若有新增权限/主机，必须让用户再次确认；没有新增则可以直接替换。更新后的 `rating` 以新包清单为准；若新版本变为 R18 且「显示 R18 插件」开关未开启，插件会被隐藏，直到开启该开关。
- 更新后保留该插件的 `vbox.storage` 与 Cookie 容器；插件在更新后的首次启动负责迁移自己的存储结构。
- 降级（安装同 id 的旧版本）允许但必须弹出确认；不同 `id` 视为不同插件。
- 签名：v1 不带发布者签名；后续版本可增加 Ed25519 签名清单（规划），宿主在签名策略启用时拒绝未签名的仓库包。

### 9.4 停用与卸载

- **停用**：侧栏入口隐藏，正在运行的播放/表面停止；数据、Cookie 保留；不删除下载任务。
- **卸载**：需要用户确认；删除包目录、该插件的 `vbox.storage` 与 Cookie 容器、停止其播放并清理侧栏入口；已经完成的下载文件保留在磁盘上，未完成的下载任务被取消（或按宿主下载设置处理）。卸载后重新安装视为全新安装，不恢复旧数据。
- **安全模式**：宿主支持环境变量 `VBOX_DISABLE_APP_PLUGINS=1` 启动时加载所有应用型插件为禁用状态，用于插件导致启动异常时排查（规划，但建议首期实现）。

## 10. 版本策略

- 插件规范大版本为 1 时，宿主应向后兼容已发布的 v1 插件；SDK 只做加字段、加能力，不改变现有语义。
- `plugin.json` 的 `sdk` 必须用语义范围声明兼容性；宿主 SDK 版本不在范围内时拒绝加载并提示升级插件或 VBox。
- 新增权限或新增能力前，插件应先用 `vbox.supports()` 检测能力；需要新权限的版本应提高自身版本号并让用户重新确认。
- 本文中标「规划」的能力在实现的宿主上才会返回 `supports() === true`；不实现的宿主上必须优雅降级，而不是崩溃或依赖未声明的行为。

## 11. 与 VBox 现有实现的关系（宿主实现者参考）

- VBox 现有的「滤镜资源包」位于 `<app_data_dir>/plugins/<id>/plugin.json`（Rust：`src-tauri/src/plugins.rs`），只做清单校验、路径安全、白色名单、体积限制和启用/预设状态，不执行脚本。应用型插件必须使用独立目录（建议 `<app_data_dir>/extensions/<id>/`）、独立状态文件（建议 `extensions.json`）、独立命令前缀（建议 `ext_`），避免与 `plugin_*` 命令和设置页「滤镜」分区冲突。
- 当前 VBox 的滤镜能力通过 libmpv 的 `glsl-shaders` 与 lavfi 滤镜链实现；`vbox.filters` 只索引这些已安装资源包，不接收任意代码。
- 宿主播放器控制条 `player.controls` 在插件页挂载 VBox 原版 `components/PlayerControls.vue`（通过 `PluginPlayerControls.vue` 桥接）。原生播放/进度/音量/静音/倍速/全屏和会话滤镜浮层由宿主直接驱动；插件只收到需要自身处理的 `action` 事件并回写声明式配置（`episodes` / `qualities` / `loop` / `danmaku` / `introSec` / `outroSec` / `chapters` / `highlightPoints` / `preview` / `hidden`）。按钮由 `buttons` 白名单控制，默认使用宿主支持的全部按钮，不改变普通详情页的默认控件。
- 播放器是单实例单 mpv：现有命令 `player_open` 接收 URL 与请求头，`player_set_rect` 控制覆盖矩形的定位，`player_set_fit` 控制 contain/cover 填充，Windows 用主窗口 HWND 起窗 + 透明 WebView 挖洞露画面，macOS 用子窗口贴合内容视图。`player.embed` 与 `player.surface` 通过插件页里的占位元素矩形驱动同一套定位：SDK 逐帧测量元素并上报 `player.rect`，宿主把 mpv 的裁剪/挖洞放到背景层，保证 iframe 内的 DOM 覆盖层不会被裁掉；`player.surface` 额外提供 fit/setSource/autoPause 状态机，停止表面后恢复 contain。需要小心与页面切换、设置弹层、亚克力窗口、全屏的合成顺序。
- 网络请求应复用 VBox 既有 Rust HTTP 栈与代理/证书设置；本地媒体代理可扩展现有 `local_server.rs` 的 Range 文件服务，新增按令牌鉴权、按插件隔离的路由，并设置正确的 CSP 源与 CORS 头；严禁让现有仅按路径访问本地文件的代理路由暴露给插件。
- 现有 `src-tauri/tauri.conf.json` 的 CSP 与 capabilities 需要为插件 iframe、SDK 桥和受控媒体源单独放行；不要为了插件把主窗口的来源限制整体放开。SDK 注入脚本由宿主从可信协议下发，插件不能伪造宿主侧 CSP。
- 实现顺序：安装/校验与权限 → net/storage/ui/log/theme → 覆盖层播放 → download → 侧栏导航与插件管理页 → 内嵌元素播放（`player.embed`）、登录桥（`auth.login` + 按插件隔离的持久化 Cookie 容器）、同步加密原语（`crypto`）、带登录态的预览流代理（`media.stream`）、插件会话滤镜（`filters`）、宿主控制条（`player.controls`，含 `onVisibility` / `loading` / `hovering` / `data-vbox-controls-hover`）、弹幕叠加层（`danmaku`）、独立表面（`player.surface`）、轨道（`player.tracks`）、插件播放缓存（`player.cache`）、图片批量预取/缓存（`media.prefetch`）、统一文件选择（`files.pick`）、系统时钟（`system.clock`）、统一收藏/历史（`history` / `favorites`，`library` 权限）与独立窗口角色（`app.windowKind`）均已完成；宿主 SDK 版本随能力更新递增（当前 1.14.0，新增 `auth.token`：登录窗按 `readyTokenKey` / `tokenPath` 捕获 Web Storage 登录令牌并持久化，`vbox.auth.getToken()` 读取，`openLogin` 结果返回 `token`）。仓库签名排在后面。
