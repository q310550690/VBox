// 播放器壳层交互：全屏 / 小窗 / PiP / 控制条显隐 / 键盘快捷键 / 画面点击与拖动。
// 只操作窗口与 UI，不碰媒体加载；PlayerPane 负责把命令与状态注入进来。
import {
  computed,
  nextTick,
  onBeforeUnmount,
  onMounted,
  ref,
  watch,
  type ComputedRef,
  type Ref,
} from 'vue'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { formatError, isTauri, playerDragWindow, playerSetChromeOverlay, playerStageState, playerWindowSetMode } from '@/api'
import type { PlayerState } from '@/types'

type Notify = (text: string, level?: 'success' | 'info' | 'warning' | 'error') => unknown

export function usePlayerChrome(options: {
  hasMedia: Readonly<Ref<boolean>>
  loading: Readonly<Ref<boolean>>
  windowMode: ComputedRef<boolean>
  detached: ComputedRef<boolean>
  mediaActive: ComputedRef<boolean>
  stageLive: ComputedRef<boolean>
  teleportActive: ComputedRef<boolean>
  playerState: Readonly<Ref<PlayerState>>
  stageRef: Ref<HTMLElement | null>
  syncRect: (el: HTMLElement | null) => void
  stopRectSync: () => void
  setVisible: (visible: boolean) => Promise<void>
  togglePause: () => Promise<void>
  seek: (sec: number) => Promise<void>
  setVolume: (volume: number) => Promise<void>
  setMute: (muted: boolean) => Promise<void>
  ui: { notify: Notify }
}) {
  const {
    hasMedia,
    loading,
    windowMode,
    detached,
    mediaActive,
    stageLive,
    teleportActive,
    playerState,
    stageRef,
    syncRect,
    stopRectSync,
    setVisible,
    togglePause,
    seek,
    setVolume,
    setMute,
    ui,
  } = options

  /* ---------------- 全屏 / 小窗 / PiP ---------------- */

  const fullscreen = ref(false)
  /** 小窗播放：窗格 fixed 到右下角，原生视频洞跟随 */
  const mini = ref(false)
  /** PiP：独立窗口内的「置顶小窗」形态（同一窗口改几何，不重建播放器） */
  const pip = ref(false)

  async function afterLayoutChange() {
    await nextTick()
    syncRect(stageRef.value)
  }

  /** 全屏切换请求进行中（防止连点导致窗口状态与本地状态错位） */
  let fullscreenBusy = false
  /** 这次全屏是从小窗进去的：退出后要回到无边框小窗，而不是留下系统标题栏 */
  let fullscreenFromPip = false
  /** 我们正在要求的全屏状态。动画中途系统会短暂报相反值，这段时间不要跟着改图标 */
  let fullscreenIntent: boolean | null = null
  let borderlessTimers: number[] = []
  let unlistenResize: (() => void) | null = null
  /** 组件已卸载：不再补发 rect 同步（卸载时 fullscreen 复位会触发 watcher） */
  let paneDisposed = false
  /** 全屏后窗口尺寸会分几帧才稳定：补发几次 rect 同步，避免 mpv 视频洞错位 */
  let fullscreenSyncTimers: number[] = []

  function clearFullscreenSyncTimers() {
    for (const id of fullscreenSyncTimers) window.clearTimeout(id)
    fullscreenSyncTimers = []
  }

  function scheduleFullscreenSync() {
    if (paneDisposed) return
    clearFullscreenSyncTimers()
    const sync = () => {
      if (!paneDisposed) syncRect(stageRef.value)
    }
    sync()
    for (const delay of [80, 240, 600]) {
      fullscreenSyncTimers.push(window.setTimeout(sync, delay))
    }
  }

  /** 外壳隐藏标记：用 <html data-player-fullscreen> 而不是 class，避免被主题重写 className 抹掉 */
  function applyFullscreenChrome(on: boolean) {
    const root = document.documentElement
    if (on) root.setAttribute('data-player-fullscreen', '')
    else root.removeAttribute('data-player-fullscreen')
  }

  /**
   * mpv 用 `--wid` 直接渲染在主窗口表面：第一次真正起播后，窗口内容被视频表面接管，
   * 半透明亚克力外壳会透出视频表面的黑色（亮色主题下侧栏/标题栏会变成深灰）。
   * 这里给 <html> 打标，让外壳改用不透明主题色。
   */
  function markSurfaceOwned() {
    if (!isTauri) return
    document.documentElement.classList.add('player-shell-solid')
  }

  function clearBorderlessTimers() {
    for (const id of borderlessTimers) window.clearTimeout(id)
    borderlessTimers = []
  }

  /**
   * macOS 退出全屏时会把无边框窗口的红绿灯标题栏加回来。
   * 主窗口一直无边框；从小窗进的全屏退出后回到小窗。普通独立窗口保留标题栏。
   */
  async function restoreUndecorated() {
    if (!isTauri || paneDisposed) return
    const win = getCurrentWindow()
    try {
      if (await win.isFullscreen()) return
    } catch {
      return
    }
    if (windowMode.value) {
      if (!(pip.value || fullscreenFromPip)) return
      fullscreenFromPip = false
      try {
        const mode = await playerWindowSetMode('pip')
        pip.value = mode === 'pip'
      } catch {
        /* 窗口已关：忽略 */
      }
      return
    }
    try {
      await win.setDecorations(false)
    } catch {
      /* 忽略 */
    }
  }

  /** 标题栏是退出动画结束后才冒出来的，所以多补几次 */
  function scheduleBorderlessRepair() {
    clearBorderlessTimers()
    const repair = () => {
      if (!paneDisposed) void restoreUndecorated()
    }
    repair()
    for (const delay of [80, 240, 600]) {
      borderlessTimers.push(window.setTimeout(repair, delay))
    }
  }

  /** 绿按钮 / Esc 直接退出系统全屏时，按钮图标和外壳要跟着复位 */
  async function syncNativeFullscreen() {
    if (!isTauri || paneDisposed || fullscreenBusy) return
    let native = false
    try {
      native = await getCurrentWindow().isFullscreen()
    } catch {
      return
    }
    if (fullscreenIntent !== null && native !== fullscreenIntent) return
    if (native === fullscreen.value) return
    if (!native) fullscreenFromPip = fullscreenFromPip || pip.value
    fullscreen.value = native
    applyFullscreenChrome(native)
    if (native) {
      showControls.value = true
      scheduleHide()
    } else {
      scheduleBorderlessRepair()
    }
    scheduleFullscreenSync()
  }

  /** 调用 Tauri 窗口 API 切换系统全屏；失败时退回窗格 CSS 全屏（不影响播放本身） */
  async function setWindowFullscreen(on: boolean) {
    if (!isTauri) return
    try {
      await getCurrentWindow().setFullscreen(on)
    } catch (e) {
      console.warn('[VBox] 切换系统全屏失败：', e)
      ui.notify(on ? '切换系统全屏失败，已使用播放器内全屏' : '退出系统全屏失败', 'error')
    }
  }

  async function toggleFullscreen() {
    if (fullscreenBusy) return
    fullscreenBusy = true
    const next = !fullscreen.value
    fullscreenIntent = next
    try {
      if (next) mini.value = false
      // 小窗进全屏只取消置顶。切到普通窗口会打开系统标题栏，退出全屏后红绿灯就留在那里。
      if (next && windowMode.value && pip.value) {
        fullscreenFromPip = true
        try {
          await getCurrentWindow().setAlwaysOnTop(false)
        } catch {
          /* 忽略 */
        }
      }
      await setWindowFullscreen(next)
      fullscreen.value = next
      applyFullscreenChrome(next)
      // 进出全屏先亮出控制条，之后由「鼠标静止 3s」计时自动收起
      if (next) {
        showControls.value = true
        scheduleHide()
      } else {
        scheduleBorderlessRepair()
      }
      await afterLayoutChange()
      scheduleFullscreenSync()
    } finally {
      fullscreenBusy = false
      const intent = next
      // 退出动画结束前系统仍可能报「还在全屏」，这段时间别把图标又点亮
      window.setTimeout(() => {
        if (fullscreenIntent === intent) fullscreenIntent = null
      }, 700)
    }
  }

  async function toggleMini() {
    if (fullscreen.value || windowMode.value) return
    mini.value = !mini.value
    await afterLayoutChange()
  }

  /**
   * PiP 小窗：独立窗口内把**同一个窗口**缩成右下角置顶小窗。
   * 只改几何与窗口样式，mpv 与播放进度都不动，所以切换是即时的。
   */
  async function togglePip() {
    if (!windowMode.value) return
    const next = !pip.value
    try {
      const mode = await playerWindowSetMode(next ? 'pip' : 'window')
      pip.value = mode === 'pip'
      // 小窗下强制显示控制条，否则只剩画面、无法退出
      if (pip.value) {
        showControls.value = true
        scheduleHide()
      }
    } catch (e) {
      ui.notify('切换小窗失败：' + formatError(e), 'error')
    }
  }

  /** 从后端同步当前窗口形态（打开时可能是 pip）；只在独立窗口内有效 */
  async function syncStageMode() {
    if (!windowMode.value) return
    const state = await playerStageState().catch(() => null)
    if (state) pip.value = state.mode === 'pip'
  }

  /* ---------------- 键盘 ---------------- */

  /** 焦点在输入类元素时不要抢按键（搜索框、设置项等） */
  function isTextInputTarget(target: EventTarget | null): boolean {
    const el = target as HTMLElement | null
    if (!el) return false
    const tag = el.tagName
    return (
      tag === 'INPUT' ||
      tag === 'TEXTAREA' ||
      tag === 'SELECT' ||
      el.isContentEditable ||
      Boolean(el.closest('[contenteditable="true"]'))
    )
  }

  /** 焦点在按钮/链接上时空格交给浏览器原生点击，避免播 / 暂停触发两次 */
  function isClickableTarget(target: EventTarget | null): boolean {
    const el = target as HTMLElement | null
    if (!el) return false
    return ['BUTTON', 'A', 'SUMMARY'].includes(el.tagName) || el.getAttribute('role') === 'button'
  }

  function flashControls() {
    showControls.value = true
    scheduleHide()
  }

  function onKeydown(event: KeyboardEvent) {
    if (event.ctrlKey || event.metaKey || event.altKey) return
    if (isTextInputTarget(event.target)) return

    if (event.key === 'Escape') {
      if (fullscreen.value) {
        event.preventDefault()
        void toggleFullscreen()
        return
      }
      if (mini.value) {
        event.preventDefault()
        void toggleMini()
      }
      return
    }

    // 只有真正有媒体时才接管快捷键，避免在空播放器/加载页吞掉页面按键
    if (!mediaActive.value) return

    switch (event.key) {
      case ' ':
      case 'k':
      case 'K': {
        if (event.repeat) return
        if (event.key === ' ' && isClickableTarget(event.target)) return
        event.preventDefault()
        flashControls()
        void togglePause()
        break
      }
      case 'ArrowLeft':
      case 'ArrowRight': {
        event.preventDefault()
        const step = event.shiftKey ? 30 : 5
        const dir = event.key === 'ArrowRight' ? 1 : -1
        const duration = playerState.value.durationSec || 0
        const target = playerState.value.positionSec + dir * step
        const clamped = duration > 0 ? Math.min(duration, Math.max(0, target)) : Math.max(0, target)
        flashControls()
        void seek(clamped)
        break
      }
      case 'ArrowUp':
      case 'ArrowDown': {
        event.preventDefault()
        const dir = event.key === 'ArrowUp' ? 1 : -1
        const next = Math.min(100, Math.max(0, Math.round(playerState.value.volume) + dir * 5))
        flashControls()
        void setVolume(next)
        break
      }
      case 'f':
      case 'F':
        event.preventDefault()
        flashControls()
        void toggleFullscreen()
        break
      case 'm':
      case 'M':
        event.preventDefault()
        flashControls()
        void setMute(!playerState.value.muted)
        break
      default:
        break
    }
  }

  onMounted(() => {
    syncRect(stageRef.value)
    window.addEventListener('keydown', onKeydown)
    window.addEventListener('pointerdown', onPipPointerDown, true)
    void setVisible(mediaActive.value)
    // 独立窗口可能是以 PiP 形态打开的：同步一次，控制条才显示「收回内嵌」。
    void syncStageMode()
    if (isTauri) {
      void getCurrentWindow()
        .onResized(() => {
          void syncNativeFullscreen()
        })
        .then((off) => {
          unlistenResize = off
        })
        .catch(() => {
          /* 非 Tauri 环境忽略 */
        })
    }
  })

  onBeforeUnmount(() => {
    paneDisposed = true
    unlistenResize?.()
    unlistenResize = null
    window.removeEventListener('keydown', onKeydown)
    window.removeEventListener('pointerdown', onPipPointerDown, true)
    stopSurfaceDragTracking()
    clearHideTimer()
    clearClickTimer()
    clearBorderlessTimers()
    // 离开播放页时务必退出系统全屏并恢复外壳，避免把整个应用卡在无标题栏的全屏态
    if (fullscreen.value) {
      fullscreen.value = false
      applyFullscreenChrome(false)
      void setWindowFullscreen(false)
      if (!windowMode.value) {
        for (const delay of [0, 200, 600]) {
          window.setTimeout(() => {
            void getCurrentWindow().setDecorations(false).catch(() => {
              /* 窗口可能已关 */
            })
          }, delay)
        }
      }
    }
    void setVisible(false)
    stopRectSync()
    clearFullscreenSyncTimers()
  })

  /* ---------------- 控制条 / 顶部信息条显隐 ---------------- */

  /** 鼠标静止多久后收起控制条（全屏下鼠标停在画面里不动同样生效） */
  const HIDE_DELAY_MS = 3000
  const showControls = ref(false)
  /** 控制条弹层（选集/字幕/音轨/音量/片头片尾）是否打开：打开时保持常显 */
  const panelOpen = ref(false)
  let hideTimer: number | null = null

  /** 最后一次鼠标位置（视口坐标）：静止收起前用它复查是否还停在控制区上 */
  let lastPointer: { x: number; y: number } | null = null
  /** 鼠标是否停在顶部信息条 / 控制条区域内：停住时保持常显、不自动收起 */
  const pointerOverUi = ref(false)

  /** 判断视口坐标是否落在顶部信息条 / 控制条（含进度条）的矩形内 */
  function isPointerOverUi(x: number, y: number): boolean {
    const nodes = document.querySelectorAll<HTMLElement>(
      '.player-controls.is-visible, .player-topbar.is-visible',
    )
    for (const el of nodes) {
      const rect = el.getBoundingClientRect()
      if (
        rect.width > 0 &&
        x >= rect.left &&
        x <= rect.right &&
        y >= rect.top &&
        y <= rect.bottom
      ) {
        return true
      }
    }
    return false
  }

  /** 顶部信息条与控制条同一显隐节奏：鼠标活动时显示；
   *  鼠标停在控制条 / 标题条 / 进度条上时保持常显（不自动收起），移开后按静止计时收起 */
  const controlsVisible = computed(
    () => hasMedia.value && (showControls.value || panelOpen.value || pointerOverUi.value),
  )

  /** 控制条弹层开关（弹层 teleport 到 body，鼠标会离开窗格） */
  function onPanelToggle(open: boolean) {
    panelOpen.value = open
    void playerSetChromeOverlay(open)
    if (open) {
      showControls.value = true
      clearHideTimer()
      return
    }
    scheduleHide()
  }

  function clearHideTimer() {
    if (hideTimer !== null) {
      window.clearTimeout(hideTimer)
      hideTimer = null
    }
  }

  /** 重新计时：HIDE_DELAY_MS 内没有新的鼠标活动就收起；
   *  收起前用最后一次指针位置复查：还停在控制条 / 标题条 / 进度条上则保持常显 */
  function scheduleHide() {
    clearHideTimer()
    if (panelOpen.value) return
    hideTimer = window.setTimeout(() => {
      hideTimer = null
      if (panelOpen.value) return
      if (lastPointer && isPointerOverUi(lastPointer.x, lastPointer.y)) {
        pointerOverUi.value = true
        return
      }
      pointerOverUi.value = false
      showControls.value = false
    }, HIDE_DELAY_MS)
  }

  /** 鼠标移入 / 在窗格/浮层内移动：显示控制条、记录指针位置并重置淡出计时 */
  function onActivity(event?: MouseEvent) {
    if (!hasMedia.value) return
    showControls.value = true
    if (event) {
      lastPointer = { x: event.clientX, y: event.clientY }
      pointerOverUi.value = isPointerOverUi(event.clientX, event.clientY)
    }
    scheduleHide()
  }

  /** 鼠标移出窗格：复位「停在控制区」状态，同样按静止计时收起（移回立即恢复） */
  function onLeave() {
    pointerOverUi.value = false
    lastPointer = null
    scheduleHide()
  }

  // 洞关闭（错误/离开播放）时复位控制条状态，避免浮层再次出现时控制条常驻
  watch(teleportActive, (active) => {
    if (!active) {
      showControls.value = false
      pointerOverUi.value = false
      lastPointer = null
      clearHideTimer()
      clearClickTimer()
    }
  })

  /** 控制条隐藏时隐藏鼠标指针（视频区域） */
  const hideCursor = computed(() => stageLive.value && !controlsVisible.value)

  /* ---------------- 原生窗口可见性 ---------------- */

  watch(
    () => [mediaActive.value, detached.value] as const,
    ([active, isDetached]) => {
      // 画面已切到独立窗口时，内嵌窗口不再显示原生视频（否则页面里会残留最后一帧）。
      const show = active && !isDetached
      void setVisible(show)
      if (show) syncRect(stageRef.value)
    },
  )

  watch(fullscreen, () => {
    if (paneDisposed) return
    // 进出全屏都会改变窗格几何：先同步一次，再在窗口尺寸稳定后补几次
    syncRect(stageRef.value)
    scheduleFullscreenSync()
  })

  /* ---------------- 画面点击 / 小窗拖动 ---------------- */

  /** 拖动后短时间内屏蔽 surface 的 click，避免「拖完窗口顺手暂停」 */
  let suppressSurfaceClickUntil = 0

  function onSurfaceClick() {
    if (Date.now() < suppressSurfaceClickUntil) return
    if (!hasMedia.value || loading.value) return
    if (['idle', 'error', 'ended', 'opening'].includes(playerState.value.status)) return
    void togglePause()
  }

  let dragPress: { x: number; y: number } | null = null
  let dragStarted = false

  /** 按钮、进度、滑杆、弹出菜单仍要点击，不拿来拖窗口 */
  function blocksWindowDrag(target: EventTarget | null): boolean {
    const el = target instanceof Element ? target : null
    return Boolean(
      el?.closest(
        'button, a, input, textarea, select, .progress, .el-slider, .el-popper, .el-scrollbar, .track-item',
      ),
    )
  }

  function onPipPointerDown(event: PointerEvent) {
    // 只有无边框小窗需要。普通窗口有标题栏，全屏不该拖。
    if (!windowMode.value || !pip.value || fullscreen.value || event.button !== 0) return
    if (blocksWindowDrag(event.target)) return
    dragPress = { x: event.clientX, y: event.clientY }
    dragStarted = false
    window.addEventListener('pointermove', onSurfacePointerMove)
    window.addEventListener('pointerup', onSurfacePointerUp, { once: true })
  }

  function onSurfacePointerMove(event: PointerEvent) {
    if (!dragPress || dragStarted) return
    const dx = event.clientX - dragPress.x
    const dy = event.clientY - dragPress.y
    if (Math.hypot(dx, dy) < 4) return
    dragStarted = true
    stopSurfaceDragTracking()
    suppressSurfaceClickUntil = Date.now() + 400
    void playerDragWindow()
  }

  function onSurfacePointerUp() {
    stopSurfaceDragTracking()
  }

  function stopSurfaceDragTracking() {
    dragPress = null
    window.removeEventListener('pointermove', onSurfacePointerMove)
    window.removeEventListener('pointerup', onSurfacePointerUp)
  }

  /* ---------------- Teleport 浮层交互（区分单击 toggle / 双击全屏） ---------------- */

  let clickTimer: number | null = null

  function clearClickTimer() {
    if (clickTimer !== null) {
      window.clearTimeout(clickTimer)
      clickTimer = null
    }
  }

  /** 单击：延迟 220ms 执行，避免双击时连触两次播放/暂停 */
  function onOverlayClick() {
    if (clickTimer !== null) return
    clickTimer = window.setTimeout(() => {
      clickTimer = null
      onSurfaceClick()
    }, 220)
  }

  /** 双击：窗格全屏 */
  function onOverlayDblClick() {
    clearClickTimer()
    void toggleFullscreen()
  }

  /** 后端即将销毁独立窗口：先撤下原生画面、停掉 rect 同步。
   *  两个 rAF 等待已移除：后台/被遮挡的 WebView 会把 rAF 节流到几百毫秒，
   *  超过后端的 400ms ack 超时；后端在 ack 后仍会排空 600ms 再 destroy。 */
  async function prepareRelease() {
    stopRectSync()
    try {
      await setVisible(false)
    } catch {
      /* 窗口已在关闭途中：忽略 */
    }
  }

  return {
    fullscreen,
    mini,
    pip,
    showControls,
    panelOpen,
    controlsVisible,
    hideCursor,
    toggleFullscreen,
    toggleMini,
    togglePip,
    syncStageMode,
    flashControls,
    onActivity,
    onLeave,
    onPanelToggle,
    onKeydown,
    onSurfaceClick,
    onOverlayClick,
    onOverlayDblClick,
    prepareRelease,
    markSurfaceOwned,
  }
}
