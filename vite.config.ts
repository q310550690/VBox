import { defineConfig } from "vite";
import vue from "@vitejs/plugin-vue";
import { fileURLToPath, URL } from "node:url";
import { readFileSync } from "node:fs";

// 构建期注入应用版本（关于页 / 浏览器预览模式显示用；桌面端仍以 Tauri 的版本为准）
const pkg = JSON.parse(
  readFileSync(new URL("./package.json", import.meta.url), "utf8"),
) as { version: string };

// 开发期文件监听要跳过的「大目录 / 生成物目录」。
// 关键：chokidar 只有在判断「目录本身」被忽略时才会剪枝整棵子树；
// 写成 glob（例如 '**/src-tauri/**'）只会过滤文件，仍会递归进入
// src-tauri/target 逐个子目录注册 fs.watch（本项目 2700+ 目录），
// 再加上项目根下的 target 链接（8000+ 目录），冷启动时会把 Vite 主线程
// 同步阻塞几十秒～数分钟，表现就是「第一次启动一直卡在启动画面」。
// 因此这里用函数式 ignored，按路径段直接剪掉整棵子树。
const WATCH_IGNORE_DIRS = [
  "src-tauri",
  "target",
  "crates",
  "jvm",
  "dist",
  "docs",
  "tests",
  "node_modules",
  ".git",
  ".github",
  ".idea",
  ".openidea",
  ".preview",
  ".tools",
  ".vbox-jvm-work",
];

function isWatchIgnored(p: string): boolean {
  const posix = p.replace(/\\/g, "/");
  // 通用规则：任何以 .probe- 开头的目录段（本地探针/临时脚本）都不监听
  if (posix.split("/").some((seg) => seg.startsWith(".probe-"))) return true;
  return WATCH_IGNORE_DIRS.some(
    (dir) => posix.includes("/" + dir + "/") || posix.endsWith("/" + dir),
  );
}

// Vite 配置：Vue 3 + Tauri 2 桌面端
// 该文件由 `cargo create-tauri-app` 生成的官方脚手架调整而来：
// 保留了端口 1420 / strictPort / clearScreen:false 等 Tauri 必需项，
// 额外补充了 base:'./'（打包后相对路径）与 '@' 别名（对应 tsconfig 的 paths）。
export default defineConfig(() => {
  // 允许通过 TAURI_DEV_HOST 指定移动端真机调试的宿主地址
  const host = process.env.TAURI_DEV_HOST;

  return {
    plugins: [vue()],
    // 构建期常量：应用版本（Tauri 环境读不到时作为兜底 / 浏览器预览显示）
    define: {
      __APP_VERSION__: JSON.stringify(pkg.version),
    },
    // Tauri 打包后资源用相对路径，便于定位
    base: "./",
    resolve: {
      alias: {
        "@": fileURLToPath(new URL("./src", import.meta.url)),
      },
    },
    // 防止 Vite 清屏遮住 Rust 报错
    clearScreen: false,
    // 依赖预构建清单：把首屏和常用依赖提前固定下来。
    // 不写这份清单时，dev 运行中一旦发现新依赖就要重新预构建并整页刷新，
    // 冷启动会多出「预构建 → reload → 再预构建」的时间。
    optimizeDeps: {
      include: [
        "vue",
        "vue-router",
        "pinia",
        "element-plus",
        "element-plus/es/locale/lang/zh-cn",
        "@tauri-apps/api/core",
        "@tauri-apps/api/event",
        "@tauri-apps/api/window",
        "@tauri-apps/api/webview",
        "@tauri-apps/api/app",
        "@tauri-apps/plugin-process",
        "@tauri-apps/plugin-updater",
      ],
    },
    // Tauri 期望固定端口，且严格占用，防止漂移导致拉不起前端
    server: {
      port: 1420,
      strictPort: true,
      host: host || false,
      // 预热首屏模块：dev server 启动时先把入口/布局/首屏页面编译好，
      // 这样第一次页面请求不用排在冷编译队列后面等。
      warmup: {
        clientFiles: [
          "./src/main.ts",
          "./src/App.vue",
          "./src/router/index.ts",
          "./src/layouts/default/index.vue",
          "./src/layouts/VodLayout.vue",
          "./src/views/vod/index.vue",
        ],
      },
      hmr: host
        ? { protocol: "ws", host, port: 1421 }
        : undefined,
      watch: {
        // 不跟随符号链接/junction（项目根下的 target 就是指向 src-tauri/target 的链接）
        followSymlinks: false,
        ignored: isWatchIgnored,
      },
    },
    envPrefix: ["VITE_", "TAURI_"],
  };
});
