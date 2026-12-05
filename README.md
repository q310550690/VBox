<div align="center">

<img src="public/logo.png" width="88" alt="VBox" />

# VBox

**一匣藏山海，万象皆入画**

桌面端 TVBox 兼容播放器 · 自备订阅 · 装完即用

[![Build](https://github.com/q310550690/VBox/actions/workflows/build.yml/badge.svg)](https://github.com/q310550690/VBox/actions/workflows/build.yml)
[![Release](https://img.shields.io/github/v/release/q310550690/VBox)](https://github.com/q310550690/VBox/releases)
[![License](https://img.shields.io/badge/license-AGPL--3.0-blue.svg)](LICENSE)
[![Platform](https://img.shields.io/badge/platform-Windows%20%7C%20macOS-5b6b5a.svg)](#已知边界)

[下载安装](https://github.com/q310550690/VBox/releases) · [功能](#功能) · [截图](#界面截图) · [快速开始](#快速开始)

</div>

> [!IMPORTANT]
> VBox **不内置、不提供、不分发任何影视内容或订阅源**，只作为你自备配置的解析与播放客户端。
> 下方截图使用项目内置的 mock 演示数据，仅用于展示界面与交互。

![VBox 点播首页](assets/screenshots/home.png)

## 为什么是 VBox

TVBox 的订阅生态很丰富，但大多数时候它生活在电视盒子和 Android 里。VBox 把同一套订阅协议带到桌面，并把 PC 端真正需要的体验补齐：

- **不绑定内容**：装好只是一个干净的客户端，看什么由你的订阅决定。
- **桌面级播放器**：内嵌 libmpv，硬件解码、音轨字幕、倍速、小窗、全屏、画质增强一应俱全。
- **订阅即生态**：苹果 CMS、XML、远程接口、JS / Python / drpy2 Spider、原生规则、部分 jar 源都能接入。
- **一个应用收尾**：搜索、详情、播放、下载、缓存、收藏、历史、云盘、直播节目单，不用在多个窗口之间来回切换。
- **装完即用**：libmpv、FFmpeg、Python、Node、JRE 等运行时可按需随安装包内置。

## 功能

### 订阅与多源

- 支持明文、Base64、`2423` AES-CBC、`;pk;` AES-ECB 等 TVBox 配置格式，自动归一化订阅地址。
- 多仓配置识别为「线路合集」，记住上次线路；配置本地缓存，源站不可达时可回退到缓存。
- 站点类型覆盖苹果 CMS XML / JSON（type 0 / 1）、HTTP 远程接口（type 4）、JS Spider（type 3）、Python Spider、drpy2（Node sidecar）与原生规则引擎（`csp_XYQHiker`、`csp_XBPQ`）。
- JS Spider 支持 ES Module 相对导入与 CommonJS `require`，内置 `cat.js`、`cheerio`、`crypto-js` 等常用库。
- 内置 JVM 车道（JRE 17 进程外宿主 + 兼容层），可加载部分 TVBox jar spider；加固壳、ARM native 等场景仍有明确边界。
- 源健康面板记录站点 / 线路失败次数，支持逐项重置与切换，不用靠猜判断哪条线路还能用。

### 发现与搜索

- **豆瓣首页**：热播轮播、热门电影 / 剧集 / 综艺 / 动漫、TOP250、影院热映、即将上映、纪录片，封面经本机图片代理加载。
- **继续观看**：从历史记录自动聚合最近未看完的剧集，点开直接定位到上次进度。
- **分类浏览**：站点分类、分页、子分类 folder / cover 导航，支持回退到上一级。
- **全源搜索**：当前源或全部站点并发搜索，实时显示命中站点数、结果数与超时 / 失败状态，可随时取消。
- **详情页**：豆瓣评分、主创头像、剧照、影视信息、线路与选集、解析进度、收藏 / 下载入口一次看全。

### 播放器

- 内嵌 libmpv 视频画面 + HTML 控制条，支持独立播放器窗口、小窗（PiP）与全屏；切场景不重建播放器。
- 进度、音量、倍速、循环、自动下一集、片头 / 片尾跳转、选集、上一集 / 下一集。
- 音轨与字幕轨切换、本地外挂字幕、在线字幕搜索；B 站弹幕可拉取并转为 ASS 外挂字幕。
- 硬件解码策略（自动 / D3D11VA / 关闭）与默认倍速可持久化；硬件解码失败自动回退软解。
- **画质增强**：内置 Anime4K、ArtCNN、FSRCNNX、CAS 与风格化 GLSL 着色器，播放器「画质」面板三档可选；也支持 GLSL / lavfi 滤镜插件扩展。
- HDR 片源识别、输出侧诊断与徽标提示；macOS 内嵌出画采用 macvk 自建窗口。
- 边下边播：HLS 本地代理按需拉段，看过的分片自动进入播放缓存。

### 云盘

- 一次搜索，聚合夸克、阿里、115、迅雷、PikPak、UC、百度等网盘分享与磁力 / 电驴结果，支持按网盘筛选、排序与分页。
- 115 / 夸克 / 阿里 / UC / 迅雷 / PikPak 扫码或设备码登录，凭据加密保存在本机。
- 云盘首页、账号胶囊、资源详情、转存与简单文件管理；可直接把可播放的分享链接交给播放器。
- 内置搜索内核默认可用，也可选配 PanSou 增强源做补充与死链检测。

### 下载与缓存

- 下载页按剧集分组，显示整组总进度与单集进度；支持 HTTP 直链与 HLS 分片合并。
- 暂停 / 继续 / 重试 / 删除，已完成任务可直接本地播放。
- 播放缓存独立视图：区分完整与部分缓存，完整缓存可离线播放、导出或删除，不完整缓存会回退到原始源。

### 直播与 EPG

- 支持 txt / m3u / JSON 直播源与 JS Spider 直播源，多源换源、分组、密码分组。
- XMLTV 节目单浏览，展示当前频道当天节目。
- 直播播放器仍在接入中；当前版本聚焦于把直播源、频道与节目单解析准确，不伪造可播放状态。

### 个人片库与体验

- 收藏与历史记录使用 SQLite 持久化；历史记录保留观看进度、集数与时间，可按保留天数 / 条数自动裁剪。
- 7 组配色 × 亮 / 暗主题，支持跟随系统与 Windows 亚克力；界面、播放器与空态保持统一视觉。
- 全局快捷键：`/` 搜索，`Alt+1…5` 切换点播 / 云盘 / 直播 / 历史 / 下载，`Alt+,` 打开设置。
- 网络请求日志与抓包面板、隐藏 WebView 媒体嗅探、本地 `/file` 与 `/proxy` 服务，方便排查源问题。
- 启动后自动检查更新，后台下载已验签的更新包，下载完成提示一键安装。

## 界面截图

> 截图来自项目内置的 mock 演示数据，实际内容取决于你的订阅与账号。

| 点播首页 | 全源搜索 |
| --- | --- |
| ![点播首页](assets/screenshots/home.png) | ![全源搜索](assets/screenshots/search.png) |

| 影片详情 | 下载管理 |
| --- | --- |
| ![影片详情](assets/screenshots/detail.png) | ![下载管理](assets/screenshots/downloads.png) |

| 历史记录 | 收藏 |
| --- | --- |
| ![历史记录](assets/screenshots/history.png) | ![收藏](assets/screenshots/favorites.png) |

## 技术栈

**Rust · Tauri 2 · Vue 3 + Vite + TypeScript + Pinia · Element Plus · libmpv · SQLite**

- 前端：Vue 3 单页应用，Element Plus + Solar Icons，听墨多主题设计系统。
- 壳层：Tauri 2 自定义标题栏、窗口特效、自动更新、本地文件 / 代理服务。
- 核心：`vbox_core` 负责订阅、站点、搜索、解析、云盘与缓存；`vbox_player` / `vbox_video` 负责 libmpv 与视频输出。
- 兼容层：`vbox_jvm` + `jvm/` 提供 JRE 17 进程外宿主与 jar / DEX 兼容能力。
- 运行时：CPython、Node.js、FFmpeg、libmpv、JRE 可按打包配置内置，也可使用系统环境。

## 快速开始

环境要求：Node.js 20.19+（或 22.12+）、Rust stable；Windows 需要 WebView2 + MSVC 构建工具，macOS 需要 Xcode Command Line Tools。

```bash
# 1) 安装前端依赖
npm install

# 2) 拉取原生依赖（首次 / 发布前各一次）
npm run fetch:tools

# 3) 开发运行
npm run tauri dev

# 4) 打包（默认内置运行时；--bundle none 为极简包）
npm run tauri:build
```

想看界面但还没有订阅？直接用 mock 演示模式：

```bash
# Tauri 桌面端 + 全套 mock 数据（播放器仍走真实 mpv + 公开测试样片；需已安装 pnpm）
npm run tauri:mock

# 或者只跑前端，在浏览器里预览（默认 demo 数据）
npm run dev
```

`tauri:mock` 会注入 `VITE_DEMO=1`，订阅、点播、搜索、豆瓣、直播、历史、收藏、下载全部使用演示数据，不会读写本地配置与文件。

## 打包与发布

- 随包运行时、构建参数与极简包说明见 `package.json` 脚本和 `.github/workflows/`。
- 自动更新使用 Tauri updater，更新包带独立签名校验；发布流程与凭据要求见 `docs/功能设计/发布与自动更新.md`（文档仓库）。
- Windows 安装包目前**未做代码签名**：SmartScreen 提示「Windows 已保护你的电脑」时选择「更多信息 → 仍要运行」即可。
- macOS 安装包未公证：首次打开如被拦截，请右键 App → 打开。

## 目录结构

```text
src/                  Vue 3 前端（页面 / 组件 / 状态 / mock / 主题）
src-tauri/            Tauri 壳、播放器、下载、更新、本地服务与系统命令
crates/vbox_core/     订阅、站点、搜索、解析、云盘、缓存等核心逻辑
crates/vbox_jvm/      JVM 车道与 jar / DEX 兼容
jvm/                  JRE 宿主、兼容层、工具与上游参考
scripts/              依赖拉取、构建与打包脚本
assets/screenshots/   README 界面截图
```

## 已知边界

- **不提供内容**：任何影视、直播、云盘资源都来自你自行添加的订阅或账号，项目本身不附带源。
- **直播播放**：直播源解析、分组与 EPG 已可用，直播播放器仍在接入。
- **云盘搜索**：内置搜索内核依赖外网连通性，网络受限时可能需要代理，或改用 PanSou 增强源。
- **jar 兼容**：JVM 车道覆盖部分常见 jar spider；加固壳、依赖 ARM native 的源仍需额外处理。
- **平台**：Windows 为完整发行目标；macOS 已支持构建运行，libmpv 依赖系统 / Homebrew 提供，HDR 出画使用 macvk。

## 参与贡献

欢迎提交 Issue 与 Pull Request。提交前建议至少跑一遍：

```bash
npm run build                          # vue-tsc + vite 构建
cargo test -p vbox_core --no-fail-fast
cargo test -p vbox_jvm
```

如果这个项目对你有帮助，欢迎点一个 Star。

## 开源协议

本项目采用 **GNU Affero 通用公共许可证第 3 版（AGPL-3.0-only）** 发布，详见 [LICENSE](LICENSE)。

随安装包分发的第三方组件（libmpv / mpv、FFmpeg、CPython、Node.js、JRE 等）分别遵循其自身的开源协议，与 VBox 自身的 AGPL-3.0 许可相互独立；分发或二次打包时请一并遵守。内置的 Anime4K 超分着色器遵循其 MIT 许可（见 `src-tauri/resources/shaders/anime4k/LICENSE-Anime4K.txt`）。

## 免责声明

VBox 不内置、不提供、不分发任何影视内容或订阅源，仅作为用户自备配置的解析与播放客户端。
请只使用你拥有合法访问权的订阅与内容，并遵守当地法律法规及内容服务条款。
