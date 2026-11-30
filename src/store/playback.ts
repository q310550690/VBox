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
    applySnapshot(snapshot: PlayerState) {
      this.snapshot = snapshot
    },
    patch(patch: Partial<PlayerState>) {
      this.snapshot = { ...this.snapshot, ...patch }
    },
    reset() {
      this.snapshot = api.playerIdleState()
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
