// 自动更新（后端 app_update 命令 + Tauri updater 插件）
//
// 流程：检查 → 后台下载到本地缓存（下载时校验签名）→ 提示安装。
// 下载结果持久化在 `<app_data_dir>/updates/`，因此本次不安装，下次启动仍可直接安装，
// 不需要重新下载；只有服务端出现更高版本时才会替换缓存。

import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'

/** 桌面端（Tauri）环境检测：浏览器预览没有 IPC。 */
export const updatesSupported = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window

/** 可更新的版本信息 */
export interface UpdateBrief {
  version: string
  notes: string
  date: string
}

/** 已下载到本地的更新包 */
export interface CachedUpdate {
  version: string
  notes: string
  date: string
  file: string
  size: number
  downloadedAt: number
}

/** 检查结果：线上可用版本 + 本地已下载缓存 */
export interface UpdateStatus {
  currentVersion: string
  available: UpdateBrief | null
  cached: CachedUpdate | null
}

/** 下载进度（total 未知时为 null） */
export interface UpdateProgress {
  version: string
  downloaded: number
  total: number | null
}

function requireTauri() {
  if (!updatesSupported) {
    throw new Error('浏览器预览模式不支持自动更新（需桌面端）')
  }
}

/** 当前应用版本：桌面端读 Tauri（与 tauri.conf.json / package.json 同步），预览模式用构建期常量。 */
export async function appVersion(): Promise<string> {
  if (!updatesSupported) return __APP_VERSION__
  const { getVersion } = await import('@tauri-apps/api/app')
  return getVersion()
}

/** 读取本地已下载的更新（不发网络请求，用于启动时立即点亮「已准备好」）。 */
export async function getCachedUpdate(): Promise<CachedUpdate | null> {
  if (!updatesSupported) return null
  return invoke<CachedUpdate | null>('update_cached')
}

/** 检查更新，并让后端把本地缓存与线上版本对齐。 */
export async function checkUpdateStatus(): Promise<UpdateStatus> {
  requireTauri()
  return invoke<UpdateStatus>('update_check')
}

/** 下载更新到本地缓存；已缓存且签名有效时后端直接复用。 */
export async function downloadUpdate(): Promise<CachedUpdate> {
  requireTauri()
  return invoke<CachedUpdate>('update_download')
}

/** 安装已下载的更新（Windows 安装后自动重启；macOS 由后端重启）。 */
export async function installUpdate(): Promise<void> {
  requireTauri()
  return invoke<void>('update_install')
}

/** 订阅下载进度事件（仅桌面端）。 */
export async function onUpdateProgress(
  handler: (progress: UpdateProgress) => void,
): Promise<UnlistenFn> {
  return listen<UpdateProgress>('update-progress', (event) => handler(event.payload))
}
