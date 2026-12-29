// 可选运行时（Python / Node / JVM / FFmpeg）在线安装状态
import { defineStore } from 'pinia'
import * as api from '@/api'
import type {
  RuntimeCatalogItem,
  RuntimeId,
  RuntimeProvisionProgress,
} from '@/types'

type ProgressMap = Partial<Record<RuntimeId, RuntimeProvisionProgress>>

let listening: Promise<() => void> | null = null
let loadingTask: Promise<void> | null = null

export const useRuntimeStore = defineStore('runtime', {
  state: () => ({
    items: [] as RuntimeCatalogItem[],
    loaded: false,
    loading: false,
    progress: {} as ProgressMap,
  }),
  getters: {
    itemOf(state) {
      return (id: RuntimeId) => state.items.find((item) => item.id === id) ?? null
    },
    isProvisioning(state) {
      return (id: RuntimeId) =>
        Boolean(state.progress[id] && !['done', 'error'].includes(state.progress[id]!.phase)) ||
        Boolean(state.items.find((item) => item.id === id)?.provisioning)
    },
  },
  actions: {
    async ensureListener() {
      if (listening || !api.isTauri || api.demoMode) return
      listening = api
        .onRuntimeProvision((payload) => {
          this.progress = { ...this.progress, [payload.runtime]: payload }
          if (payload.phase === 'done' || payload.phase === 'error') {
            const idx = this.items.findIndex((item) => item.id === payload.runtime)
            if (idx >= 0) {
              const next = [...this.items]
              next[idx] = { ...next[idx], provisioning: false }
              this.items = next
            }
          }
        })
        .catch(() => () => {})
    },
    async load() {
      if (loadingTask) return loadingTask
      this.loading = true
      loadingTask = (async () => {
        try {
          await this.ensureListener()
          this.items = await api.runtimeCatalog()
          this.loaded = true
          for (const item of this.items) {
            if (item.provisioning && !this.progress[item.id]) {
              this.progress = {
                ...this.progress,
                [item.id]: {
                  runtime: item.id,
                  phase: 'download',
                  downloaded: 0,
                  total: item.downloadSize,
                  message: '正在准备运行时…',
                },
              }
            }
          }
        } finally {
          this.loading = false
          loadingTask = null
        }
      })()
      return loadingTask
    },
    async install(id: RuntimeId) {
      await this.ensureListener()
      const label = this.itemOf(id)?.label ?? id
      this.progress = {
        ...this.progress,
        [id]: {
          runtime: id,
          phase: 'download',
          downloaded: 0,
          total: this.itemOf(id)?.downloadSize ?? 0,
          message: `准备下载 ${label}…`,
        },
      }
      try {
        this.items = await api.runtimeInstall(id)
        const latest = this.itemOf(id)
        this.progress = {
          ...this.progress,
          [id]: {
            runtime: id,
            phase: 'done',
            downloaded: latest?.downloadSize ?? 0,
            total: latest?.downloadSize ?? 0,
            message: `${label} 已安装`,
          },
        }
        return latest
      } catch (error) {
        this.progress = {
          ...this.progress,
          [id]: {
            runtime: id,
            phase: 'error',
            downloaded: 0,
            total: 0,
            message: api.formatError(error),
          },
        }
        throw error
      }
    },
    async uninstall(id: RuntimeId) {
      this.items = await api.runtimeUninstall(id)
      const next = { ...this.progress }
      delete next[id]
      this.progress = next
      return this.itemOf(id)
    },
  },
})
