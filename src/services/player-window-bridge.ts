// 独立播放器窗口 → 主窗口的 Tauri 事件桥（运行环境相关，和纯流程逻辑分开）。
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import { isTauri } from '@/api'
import type { PlayerWindowClosedPayload } from '@/services/playback-flow'

export interface PlayerWindowBridge {
  /** 独立窗口内点选集 */
  onEpisode(index: number): void
  /** 独立窗口内点重试 */
  onRetry(): void
  /** 独立窗口内切换「本片自动保存」 */
  onAutoSaveToggle(): void
  /** 独立窗口收起（Alt+F4 / 收回内嵌） */
  onClosed(payload: PlayerWindowClosedPayload): void
  /** 弹窗交接失败（已自动回滚主窗） */
  onHandoffFailed(message: string): void
}

/** 订阅独立播放器窗口回传主窗口的事件；返回解绑函数（非 Tauri 返回 no-op）。 */
export function attachPlayerWindowBridge(bridge: PlayerWindowBridge): () => void {
  if (!isTauri) return () => {}
  const offs: UnlistenFn[] = []
  const track = (fn: UnlistenFn) => offs.push(fn)
  void listen<{ index?: number }>('player-window-episode', (event) => {
    const index = Number(event.payload?.index)
    if (!Number.isFinite(index) || index < 0) return
    bridge.onEpisode(index)
  })
    .then(track)
    .catch(() => {})
  void listen('player-window-retry', () => bridge.onRetry())
    .then(track)
    .catch(() => {})
  void listen('player-window-autosave-toggle', () => bridge.onAutoSaveToggle())
    .then(track)
    .catch(() => {})
  void listen<PlayerWindowClosedPayload>('player-window-closed', (event) =>
    bridge.onClosed(event.payload ?? {}),
  )
    .then(track)
    .catch(() => {})
  void listen<{ message?: string }>('player-window-handoff-failed', (event) =>
    bridge.onHandoffFailed(event.payload?.message || '未知错误'),
  )
    .then(track)
    .catch(() => {})

  return () => {
    for (const off of offs.splice(0)) {
      try {
        off()
      } catch {
        // 解绑失败不影响窗口销毁
      }
    }
  }
}
