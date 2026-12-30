<div align="center">

<img src="public/logo.png" width="88" alt="VBox" />

# VBox

**一匣藏山海，万象皆入画**

桌面 TVBox 播放器与插件系统 · 红果短剧、抖音、哔哩哔哩插件 · Windows / macOS

[![Build](https://github.com/q310550690/VBox/actions/workflows/build.yml/badge.svg)](https://github.com/q310550690/VBox/actions/workflows/build.yml)
[![Release](https://img.shields.io/github/v/release/q310550690/VBox)](https://github.com/q310550690/VBox/releases)
[![License](https://img.shields.io/badge/license-AGPL--3.0-blue.svg)](LICENSE)
[![Platform](https://img.shields.io/badge/platform-Windows%20%7C%20macOS-5b6b5a.svg)](#已知边界)

[项目主页](https://q310550690.github.io/VBox-web/) · [下载安装](https://github.com/q310550690/VBox/releases) · [插件仓库](https://github.com/q310550690/VBox-plugins) · [快速开始](#快速开始)

</div>

> [!IMPORTANT]
> VBox 不提供影视内容和订阅源，只做解析与播放。插件来自第三方，请自行判断来源；截图使用内置 mock 数据。

![VBox 首页](assets/screenshots/home.png)

## 简介

VBox 是 Windows / macOS 上的桌面 TVBox 播放器：导入自备订阅，可以搜片、播放、下载、看直播和管云盘。

它也支持插件。红果短剧、抖音、哔哩哔哩这类应用可以打包成 `.vboxpkg` 装进来，出现在侧栏，共用宿主播放器、登录态和收藏历史。

## 插件系统

插件是打包成 `.vboxpkg` 的普通 HTML 应用（Vue、React、原生 JS 均可），运行在沙箱 iframe 中，通过 `window.vbox` 调用宿主能力，权限由 `permissions` 控制。

| 插件 | 说明 |
| --- | --- |
| **红果短剧** `vbox-hongguo` | 竖屏短剧、上下滑切剧；频道、榜单、找剧、新剧日历；登录、评论弹幕、选集；CENC 解密播放与下载；历史收藏与主应用互通 |
| **抖音** `vbox-douyin` | 竖屏信息流，接入宿主控制条与播放器 |
| **哔哩哔哩** | 基于同一套 SDK 接入宿主控制条、弹幕层、滤镜、登录容器与下载队列 |

点击侧栏「插件」标题右侧的 `+` 打开插件中心内容页：按分类浏览插件市场、搜索、安装/更新/卸载，安装后按钮变为「打开」并默认加入侧栏；主侧边栏插件可直接拖动排序，也可点侧栏项右侧菜单或插件中心右上角「侧边栏插件」按钮固定置顶、取消显示；「开发文档」按钮会单独打开 Tauri 文档窗口。切到别的插件只隐藏并暂停，不卸载会话；插件也可以单独开浮窗。

宿主提供网络请求、图片代理与预取、mpv 播放与内嵌、宿主控制条（章节 / 高能进度条 / 悬停画面预览 / 倍速同步）、弹幕层、下载队列、滤镜、加解密、存储、插件播放缓存、独立登录 Cookie、文件选择、收藏历史互通和 UI Kit。开发者模式支持加载本地目录或连接 Vite dev server 热更新，当前 SDK 为 1.13.0。

插件源码与发行包在 [VBox-plugins](https://github.com/q310550690/VBox-plugins)，开发文档在 [src/docs/plugins](./src/docs/plugins/README.md)。

## 功能

- **订阅**：支持明文、Base64、`2423` AES-CBC、`;pk;` AES-ECB 等 TVBox 配置，多仓线路合集与缓存回退；站点覆盖苹果 CMS XML / JSON、远程接口、JS / Python / drpy2 Spider、原生规则和部分 jar spider；带源健康面板。
- **发现**：豆瓣首页、继续观看、分类浏览、全源并发搜索、详情页（评分、剧照、线路与选集、解析进度）。
- **播放器**：内嵌 libmpv，支持硬解、音轨字幕、倍速、循环、自动下一集、片头片尾跳转、独立播放器窗口、小窗和全屏；B 站弹幕可转 ASS 字幕；硬解失败自动回退软解。
- **画质增强**：内置 Anime4K、ArtCNN、FSRCNNX、CAS 和风格化 GLSL 着色器，三档可选；支持 GLSL / lavfi 滤镜插件，插件也能为当前会话附加滤镜；支持 HDR 识别。
- **云盘**：聚合搜索夸克、阿里、115、迅雷、PikPak、UC、百度等分享和磁力结果，支持扫码 / 设备码登录、转存与文件管理。
- **下载与缓存**：HTTP 直链和 HLS 合并、暂停 / 续传 / 重试；播放缓存区分完整和部分，完整缓存可离线播放和导出。
- **直播**：txt / m3u / JSON 与 JS Spider 源，换源、分组、密码分组和 XMLTV 节目单；直播播放器还在接入。
- **界面与设置**：7 组配色 × 亮暗主题；Windows 支持亚克力、Mica、Mica Art、背景图和玻璃控件；系统代理 / 直连 / 自定义代理，GitHub 国内代理测速；网络日志、抓包、媒体嗅探、快捷链接和自动更新。

## 界面截图

| 全源搜索 | 影片详情 |
| --- | --- |
| ![全源搜索](assets/screenshots/search.png) | ![影片详情](assets/screenshots/detail.png) |

| 下载管理 | 历史记录 |
| --- | --- |
| ![下载管理](assets/screenshots/downloads.png) | ![历史记录](assets/screenshots/history.png) |

## 插件开发

文档在 [src/docs/plugins](./src/docs/plugins/README.md)：规范 [spec.md](./src/docs/plugins/spec.md)、开发手册 [manual.md](./src/docs/plugins/manual.md)、AI 开发规范 [ai-development.md](./src/docs/plugins/ai-development.md)、类型声明 [vbox-api.d.ts](./src/docs/plugins/vbox-api.d.ts)。完整示例见 [VBox-plugins](https://github.com/q310550690/VBox-plugins) 的 `vbox-hello`。

## 技术栈

Rust · Tauri 2 · Vue 3 + Vite + TypeScript + Pinia · Element Plus · libmpv · SQLite · 插件沙箱 + JS SDK

核心逻辑在 `crates/vbox_core`，libmpv 与视频输出在 `crates/vbox_player` / `vbox_video`，插件宿主在 `src-tauri/src/app_plugins.rs` 和 `plugin_sdk.js`，JVM 兼容层在 `crates/vbox_jvm` + `jvm/`。

## 快速开始

需要 Node.js 20.19+（或 22.12+）、Rust stable；Windows 还要 WebView2 和 MSVC 构建工具，macOS 需要 Xcode Command Line Tools。

```bash
npm install                 # 安装前端依赖
npm run fetch:tools         # 拉取原生依赖（首次 / 发布前各一次）
npm run tauri               # 开发运行
npm run tauri:build         # 打包，默认内置运行时
```

没有订阅源时可以用 mock 数据启动：

```bash
npm run tauri:mock          # 桌面端 + mock 数据，播放器仍走真实 mpv 和公开测试样片（需要 pnpm）
npm run dev                 # 只跑前端，浏览器里预览
```

`tauri:mock` 会注入 `VITE_DEMO=1`，不读写本地配置和文件。

## 打包与发布

- Windows 提供 **完整版 Full**（内置 FFmpeg / Python / Node / JRE）与 **极简版 Lite**（仅应用 + libmpv）两个安装包；极简版在首次需要特定运行时（`.py` 蜘蛛、drpy 规则、jar 蜘蛛、FFmpeg 解密/合并）时弹窗确认后在线下载，安装后无需重启。
- 运行时归档按 `vbox-runtime-<id>-<version>-win-x64.zip` 独立命名并做 SHA-256 校验；构建脚本见 `scripts/build-runtime-pack.mjs`，列表见 `src-tauri/resources/runtime-manifest.json`。
- 自动更新用 Tauri updater，完整版与极简版分通道（`latest-full.json` / `latest-lite.json`，并保留 `latest.json` 指向完整版）；发布流程见 `docs/功能设计/发布与自动更新.md`（文档仓库）。
- 构建参数见 `package.json` 脚本：`npm run tauri:build -- --bundle all --variant full` / `--bundle none --variant lite`；CI 会自动构建并发布上述产物。
- Windows 安装包未签名，SmartScreen 提示时选「更多信息 → 仍要运行」；macOS 未公证，首次打开被拦截时右键打开。

## 目录结构

```text
src/                           Vue 3 前端
src/docs/plugins/              插件规范、手册、AI 规范和 d.ts
src-tauri/                     Tauri 壳、播放器、下载、更新、本地服务
crates/vbox_core/              订阅、站点、搜索、解析、云盘、缓存
crates/vbox_jvm/ + jvm/        JVM 车道与 jar / DEX 兼容
scripts/                       依赖拉取、构建与打包脚本
assets/screenshots/            README 截图
```

## 已知边界

- 不提供内容：影视、直播、云盘资源都来自你自备的订阅、插件或账号。
- 插件是第三方代码：虽然在受限 iframe 中运行、能力按权限校验，仍请只装可信来源的插件；第三方接口能否长期可用也取决于对方服务。
- 云盘内置搜索依赖外网连通性，网络受限时可能需要代理，或改用 PanSou 增强源。
- JVM 车道只覆盖部分常见 jar spider；加固壳、依赖 ARM native 的源需要额外处理。
- Windows 是完整发行目标；macOS 已支持构建运行，libmpv 依赖系统 / Homebrew 提供。

## 参与贡献

欢迎提 Issue 和 PR。提交前建议跑：

```bash
npm run build
npm run test:flow
cargo test -p vbox_core --no-fail-fast
cargo test -p vbox_jvm
```

插件相关的 Issue / PR 可以提到 [VBox-plugins](https://github.com/q310550690/VBox-plugins)。觉得好用点个 Star 就行。

## 开源协议

本项目采用 AGPL-3.0-only，见 [LICENSE](LICENSE)。随安装包分发的第三方组件（libmpv / mpv、FFmpeg、CPython、Node.js、JRE 等）遵循各自协议，分发或二次打包时请一并遵守；内置着色器许可见 `src-tauri/resources/shaders/`；插件遵循其所在仓库声明的协议。

## 免责声明

VBox 不内置、不提供、不分发任何影视内容或订阅源，只是用户自备配置的解析与播放客户端；插件由用户自行选择安装，内容和行为由插件作者负责。请只使用你拥有合法访问权的订阅、插件和内容，并遵守当地法律法规及内容服务条款。
