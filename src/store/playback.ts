// 播放状态唯一真相（方案 §5.1）：快照 + 宿主 + 媒体上下文 + 可恢复错误。
// 说明：每个窗口（主窗 / player-window）各有独立 Pinia 实例；跨窗口靠后端事件同步。
import { defineStore } from 'pinia'
import * as api from '@/api'
import type { Episode, PlayerState } from '@/types'

export type PlaybackHost = 'inline' | 'stage'
export type StageMode = 'window' | 'pip' | 'fullscreen'
export type TransitionPhase = 'preloading' | 'committed' | 'rolledBack'

export interface HostTransition {
  from: PlaybackHost
  to: PlaybackHost
  phase: TransitionPhase
}

export interface PlaybackHostState {
  active: PlaybackHost
  stageMode: StageMode
  transition: HostTransition | null
}

export interface PlaybackMediaState {
  seriesName: string
  episodeLabel: string
  episodes: Episode[]
  activeEpisode: number
  cover: string | null
}

export interface PlaybackError {
  scope: 'session' | 'host' | 'handoff'
  message: string
  recoverable: boolean
}

/** 后端 `playback:host` 事件载荷（字段容错在 action 内完成）。 */
export interface HostEventPayload {
  active?: string
  stageMode?: string
  transition?: { from?: string; to?: string; phase?: string } | null
}

function asHost(value: unknown): PlaybackHost | null {
  return value === 'inline' || value === 'stage' ? value : null
}

function asStageMode(value: unknown): StageMode | null {
  return value === 'window' || value === 'pip' || value === 'fullscreen' ? value : null
}

/**
 * 字段级相等判断：后端 5Hz 推送的完整快照里，绝大多数数组（轨道/缓冲区间）并不变化。
 * 相等时返回 true，避免把新数组写回 store 触发无关依赖刷新。
 */
function sameRanges(a: unknown, b: unknown): boolean {
  if (!Array.isArray(a) || !Array.isArray(b)) return Object.is(a, b)
  if (a.length !== b.length) return false
  for (let i = 0; i < a.length; i += 1) {
    const x = a[i] as { startSec?: number; endSec?: number } | undefined
    const y = b[i] as { startSec?: number; endSec?: number } | undefined
    if (!x || !y || x.startSec !== y.startSec || x.endSec !== y.endSec) return false
  }
  return true
}

function sameTracks(a: unknown, b: unknown): boolean {
  if (!Array.isArray(a) || !Array.isArray(b)) return Object.is(a, b)
  if (a.length !== b.length) return false
  for (let i = 0; i < a.length; i += 1) {
    const x = a[i] as Record<string, unknown> | undefined
    const y = b[i] as Record<string, unknown> | undefined
    if (!x || !y) return false
    if (
      x.id !== y.id ||
      x.label !== y.label ||
      x.lang !== y.lang ||
      x.codec !== y.codec ||
      Boolean(x.external) !== Boolean(y.external)
    ) {
      return false
    }
  }
  return true
}

function sameValue(key: keyof PlayerState, a: unknown, b: unknown): boolean {
  if (key === 'bufferedRanges') return sameRanges(a, b)
  if (key === 'audioTracks' || key === 'subtitleTracks') return sameTracks(a, b)
  return Object.is(a, b)
}

/** 把 next 中发生变化的字段就地写入 target（target 为响应式对象）。 */
function applyFields(target: PlayerState, next: Partial<PlayerState>): void {
  for (const key of Object.keys(next) as (keyof PlayerState)[]) {
    const value = next[key]
    if (value === undefined) continue
    if (sameValue(key, target[key], value)) continue
    ;(target as unknown as Record<string, unknown>)[key] = value
  }
}

export const usePlaybackStore = defineStore('playback', {
  state: () => ({
    snapshot: api.playerIdleState() as PlayerState,
    host: {
      active: 'inline',
      stageMode: 'window',
      transition: null,
    } as PlaybackHostState,
    media: {
      seriesName: '',
      episodeLabel: '',
      episodes: [],
      activeEpisode: -1,
      cover: null,
    } as PlaybackMediaState,
    error: null as PlaybackError | null,
  }),
  actions: {
    /**
     * 字段级写入快照：不替换 snapshot 对象本身，只更新真正变化的字段。
     * 这样高频进度（positionSec 等）变化时，只依赖 status/tracks 等字段的组件不会重渲染。
     */
    applySnapshot(snapshot: PlayerState) {
      applyFields(this.snapshot, snapshot as Partial<PlayerState>)
    },
    patch(patch: Partial<PlayerState>) {
      applyFields(this.snapshot, patch)
    },
    reset() {
      applyFields(this.snapshot, api.playerIdleState() as Partial<PlayerState>)
      this.error = null
    },
    applyHost(payload: HostEventPayload | null | undefined) {
      if (!payload) return
      const active = asHost(payload.active)
      const stageMode = asStageMode(payload.stageMode)
      if (active) this.host.active = active
      if (stageMode) this.host.stageMode = stageMode
      if (payload.transition) {
        const from = asHost(payload.transition.from)
        const to = asHost(payload.transition.to)
        const phase = payload.transition.phase
        this.host.transition =
          from && to && (phase === 'preloading' || phase === 'committed' || phase === 'rolledBack')
            ? { from, to, phase }
            : null
      } else {
        this.host.transition = null
      }
    },
    setMedia(next: Partial<PlaybackMediaState>) {
      this.media = { ...this.media, ...next }
    },
    setError(error: PlaybackError | null) {
      this.error = error
    },
  },
})
