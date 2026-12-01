// 全局更新状态：启动检查 → 自动下载 → 提示安装 → 设置页手动安装。
//
// 触发点：
// - App.vue 启动后（主窗口）调用 init()；
// - 设置 → 关于、侧栏「检查更新」调用 check()；
// - 下载完成后弹出「更新已准备好」对话框，选择「稍后」后可直接到设置 → 关于安装。

import { computed, ref } from 'vue'
import { defineStore } from 'pinia'
import { ElMessageBox } from 'element-plus'
import { formatError } from '@/api'
import {
  appVersion,
  checkUpdateStatus,
  downloadUpdate,
  getCachedUpdate,
  installUpdate,
  onUpdateProgress,
  updatesSupported,
  type CachedUpdate,
  type UpdateBrief,
} from '@/api/update'
import { useUiStore } from '@/store/ui'

export type UpdatePhase =
  | 'idle'
  | 'checking'
  | 'available'
  | 'downloading'
  | 'ready'
  | 'latest'
  | 'error'

export const useUpdateStore = defineStore('update', () => {
  const ui = useUiStore()
  const supported = updatesSupported

  const currentVersion = ref(__APP_VERSION__)
  const available = ref<UpdateBrief | null>(null)
  const cached = ref<CachedUpdate | null>(null)
  const phase = ref<UpdatePhase>('idle')
  const downloaded = ref(0)
  const total = ref<number | null>(null)
  const error = ref('')

  const percent = computed(() =>
    total.value && total.value > 0
      ? Math.min(100, Math.round((downloaded.value / total.value) * 100))
      : 0,
  )
  const busy = computed(() => phase.value === 'checking' || phase.value === 'downloading')
  const ready = computed(() => phase.value === 'ready' && !!cached.value)

  let started = false
  let checking = false
  let installing = false
  let promptedVersion = ''
  let unlisten: (() => void) | undefined

  function setCached(meta: CachedUpdate | null) {
    cached.value = meta
    if (meta) phase.value = 'ready'
  }

  /** 启动时初始化：先读本地缓存（跨启动可安装），再联网检查是否过期/有更新。 */
  async function init() {
    if (!supported || started) return
    started = true
    try {
      currentVersion.value = await appVersion()
    } catch {
      currentVersion.value = __APP_VERSION__
    }
    try {
      unlisten = await onUpdateProgress((progress) => {
        if (available.value && progress.version !== available.value.version) return
        downloaded.value = progress.downloaded
        total.value = progress.total
        if (phase.value !== 'downloading') phase.value = 'downloading'
      })
    } catch {
      // 进度事件只是增强信息，监听失败不影响更新
    }

    try {
      const meta = await getCachedUpdate()
      if (meta) {
        setCached(meta)
        // 上次没装：启动后立刻提示，不用等联网检查，也不需要重新下载
        void promptInstall()
      }
    } catch {
      // 缓存读取失败按未缓存处理
    }

    // 避开启动高峰：5s 后再联网检查（发现新版本会自动下载；缓存过期会被替换）
    window.setTimeout(() => void check({ silent: true }), 5000)
  }

  /** 检查更新；发现新版本会自动后台下载。 */
  async function check(opts: { silent?: boolean } = {}) {
    if (!supported || checking || phase.value === 'downloading') return
    checking = true
    const hadCached = !!cached.value
    error.value = ''
    phase.value = 'checking'
    try {
      const status = await checkUpdateStatus()
      currentVersion.value = status.currentVersion || currentVersion.value
      available.value = status.available
      setCached(status.cached)

      if (status.cached) {
        phase.value = 'ready'
        if (!opts.silent) void promptInstall()
        return
      }
      if (status.available) {
        phase.value = 'available'
        ui.notify(`发现新版本 v${status.available.version}，正在后台下载…`, 'info')
        await download()
        return
      }
      phase.value = 'latest'
    } catch (e) {
      error.value = formatError(e)
      if (hadCached && cached.value) {
        // 断网时仍允许安装此前已验签的缓存包（Windows 支持离线安装）
        phase.value = 'ready'
        if (!opts.silent) ui.notify(`检查更新失败，已下载的版本仍可安装：${error.value}`, 'info')
      } else {
        phase.value = 'error'
      }
    } finally {
      checking = false
    }
  }

  /** 下载当前可用更新到本地缓存。 */
  async function download() {
    if (!supported || !available.value) return
    error.value = ''
    phase.value = 'downloading'
    downloaded.value = 0
    total.value = null
    try {
      const meta = await downloadUpdate()
      available.value = null
      setCached(meta)
      ui.notify(`新版本 v${meta.version} 已下载完成`, 'success')
      void promptInstall()
    } catch (e) {
      error.value = formatError(e)
      phase.value = 'error'
    }
  }

  /** 安装本地缓存的更新（Windows 成功后进程退出并自动重启）。 */
  async function install() {
    if (!cached.value || installing) return
    installing = true
    error.value = ''
    try {
      await installUpdate()
    } catch (e) {
      error.value = formatError(e)
      // 缓存过期/校验失败/被清理：重新检查并下载新版本
      if (/过期|没有已下载|校验失败|重新下载/.test(error.value)) {
        cached.value = null
        await check()
      } else {
        phase.value = 'ready'
      }
    } finally {
      installing = false
    }
  }

  /** 下载完成后的统一提示；同一版本每次启动只弹一次。 */
  async function promptInstall() {
    const meta = cached.value
    if (!meta || promptedVersion === meta.version) return
    promptedVersion = meta.version
    try {
      await ElMessageBox.confirm(
        `新版本 v${meta.version} 已下载完成。立即安装并重启 VBox？选择「稍后」可随时到「设置 → 关于」安装。`,
        '更新已准备好',
        {
          confirmButtonText: '立即安装',
          cancelButtonText: '稍后',
          type: 'success',
          closeOnClickModal: false,
          distinguishCancelAndClose: true,
        },
      )
      await install()
    } catch {
      // 用户选择「稍后」
    }
  }

  return {
    supported,
    currentVersion,
    available,
    cached,
    phase,
    downloaded,
    total,
    percent,
    busy,
    ready,
    error,
    init,
    check,
    download,
    install,
    promptInstall,
    dispose() {
      unlisten?.()
      unlisten = undefined
    },
  }
})
