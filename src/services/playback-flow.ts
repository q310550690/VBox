// 播放流程（纯逻辑，不依赖 Vue / Tauri / 浏览器 API）。
//
// 负责回答三个问题：
// - 上/下一集是否越界、要切到哪一集；
// - 播放结束 / 到达片尾标记时，应该重播、下一集还是停住；
// - 收起独立窗口后从哪个位置续播。
//
// 事件桥接（Tauri listen/emit）在 `player-window-bridge.ts`，避免流程逻辑被运行环境绑死。

export interface PlayerWindowClosedPayload {
  positionSec?: number
  released?: boolean
  /** 后端已完成「预滚 → 首帧 → 切回内嵌」，页面不要再 loadfile。 */
  resumed?: boolean
}

/** 收起独立窗口后的续播位置：优先后端回传，其次播放器快照。 */
export function resumedPosition(
  payload: PlayerWindowClosedPayload | null | undefined,
  fallback: number,
): number {
  const position = Number(payload?.positionSec)
  return Math.max(0, Number.isFinite(position) ? position : fallback || 0)
}

/** 上/下一集：越界返回 null。 */
export function stepEpisode(active: number, total: number, delta: number): number | null {
  if (!Number.isFinite(active) || active < 0) return null
  const next = active + delta
  if (next < 0 || next >= total) return null
  return next
}

/** 是否存在上/下一集。 */
export function canStep(active: number, total: number, delta: number): boolean {
  return stepEpisode(active, total, delta) !== null
}

/** 播放流程要执行的动作。 */
export type PlaybackAction = 'none' | 'replay' | 'next'

/** 触发动作的原因。 */
export type AdvanceReason = 'none' | 'ended' | 'outro'

export interface AdvanceContext {
  /** 播放器状态（idle / opening / playing / paused / buffering / ended / error） */
  status: string
  /** 当前播放位置（秒） */
  position: number
  /** 循环开关 */
  loop: boolean
  /** 片尾标记（秒）；null = 未设置 */
  outroSec: number | null
  /** 当前集之后是否还有下一集 */
  canGoNext: boolean
  /** 本集片尾是否已经触发过（防止 5Hz 状态刷新重复触发） */
  outroFired: boolean
}

export interface AdvanceDecision {
  action: PlaybackAction
  reason: AdvanceReason
  /** 决策后的「片尾已触发」状态；replay 会复位，next / 停住会置位。 */
  outroFired: boolean
}

/**
 * 纯决策：
 * - `ended` + loop → replay；否则停住（保留结束浮层）；
 * - `playing` 且到达片尾，且本集未触发过：
 *   - loop → replay；
 *   - 有下一集 → next；
 *   - 最后一集 → 停住（但标记已触发，避免反复提示）；
 * - 其它状态 / 未到片尾 → none。
 *
 * replay 时复位 `outroFired`，保证循环播放时每次到片尾都能再次触发。
 */
export function decideAdvance(context: AdvanceContext): AdvanceDecision {
  const keep = (action: PlaybackAction, reason: AdvanceReason, fired = context.outroFired): AdvanceDecision => ({
    action,
    reason,
    outroFired: fired,
  })

  if (context.status === 'ended') {
    return context.loop ? keep('replay', 'ended', false) : keep('none', 'ended')
  }
  if (context.status !== 'playing') return keep('none', 'none')

  const outro = context.outroSec
  if (outro === null || !Number.isFinite(outro) || outro < 0) return keep('none', 'none')
  if (context.outroFired) return keep('none', 'outro', true)
  if (!Number.isFinite(context.position) || context.position < outro) return keep('none', 'none')

  if (context.loop) return keep('replay', 'outro', false)
  if (context.canGoNext) return keep('next', 'outro', true)
  return keep('none', 'outro', true)
}

/** 页面注入给流程的宿主能力：只读选集数量/当前下标，执行真正的切集。 */
export interface PlaybackFlowHost {
  episodeCount(): number
  activeIndex(): number
  playAt(index: number): void
}

export interface PlaybackFlow {
  /** 切到下一集；越界返回 false。 */
  next(): boolean
  /** 切到上一集；越界返回 false。 */
  prev(): boolean
  /** 按步长切集；越界返回 false。 */
  step(delta: number): boolean
}

/**
 * 创建上/下一集流程：把「算下标 + 触发切集」从页面/组件里收回来。
 * 真正的解析、历史、自动保存仍由宿主 `playAt(index)` 完成。
 */
export function createPlaybackFlow(host: PlaybackFlowHost): PlaybackFlow {
  const step = (delta: number): boolean => {
    const index = stepEpisode(host.activeIndex(), host.episodeCount(), delta)
    if (index === null) return false
    host.playAt(index)
    return true
  }
  return {
    next: () => step(1),
    prev: () => step(-1),
    step,
  }
}
