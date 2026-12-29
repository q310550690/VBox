// 云盘聚合搜索状态（W14 §7.3）：关键词、筛选、排序、分页、结果缓存与加载/错误态。
// KeepAlive 从详情/其它页返回本页时，同一「关键词|筛选|排序|页码」在 TTL 内直接复用缓存，
// 不重复请求后端；后端另有 50 关键词 LRU 兜底。
import { markRaw } from 'vue'
import { defineStore } from 'pinia'
import * as api from '@/api'
import type {
  CloudLinkCheckItem,
  CloudLinkState,
  CloudSearchPage,
  CloudSearchProvider,
  CloudSortBy,
} from '@/api'

export const CLOUD_SEARCH_PAGE_SIZE = 20
/** 前端结果缓存 TTL 与容量：只保会话内的最近查询，过期/超量自动淘汰 */
const CACHE_TTL_MS = 5 * 60 * 1000
const CACHE_MAX = 20

interface CachedPage {
  page: CloudSearchPage
  at: number
}

function cacheKeyOf(
  keyword: string,
  provider: CloudSearchProvider | '',
  sort: CloudSortBy,
  page: number,
): string {
  return `${keyword}|${provider}|${sort}|${page}`
}

const DEAD_LINKS_KEY = 'vbox.cloud.deadLinks'
const DEAD_LINKS_MAX = 200
/** 单次死链检测上限（后端也会截断到 20 条） */
const LINK_CHECK_MAX = 20

/**
 * 可做死链检测的网盘：只有官方 `/api/check/links` 支持的类型才会提交；
 * 磁力/电驴/PikPak/其它等不支持的类型直接跳过。
 */
const CHECKABLE_DISK_TYPES: Partial<Record<CloudSearchProvider, string>> = {
  quark: 'quark',
  aliyun: 'aliyun',
  p115: '115',
  xunlei: 'xunlei',
  uc: 'uc',
  baidu: 'baidu',
  tianyi: 'tianyi',
  mobile: 'mobile',
  p123: '123',
}

function loadDeadLinks(): string[] {
  try {
    const raw = sessionStorage.getItem(DEAD_LINKS_KEY)
    if (!raw) return []
    const parsed: unknown = JSON.parse(raw)
    if (!Array.isArray(parsed)) return []
    return parsed.filter((v): v is string => typeof v === 'string').slice(-DEAD_LINKS_MAX)
  } catch {
    return []
  }
}

function saveDeadLinks(list: string[]): void {
  try {
    sessionStorage.setItem(DEAD_LINKS_KEY, JSON.stringify(list))
  } catch {
    // 存储不可用时仅保留内存态
  }
}

function emptyPage(): CloudSearchPage {
  return {
    items: [],
    total: 0,
    partial: false,
    elapsedMs: 0,
    degradedSources: [],
    deduped: 0,
    providerCounts: [],
  }
}

export const useCloudSearchStore = defineStore('cloudSearch', {
  state: () => ({
    keyword: '',
    provider: '' as CloudSearchProvider | '',
    sort: 'relevance' as CloudSortBy,
    page: 1,
    pageSize: CLOUD_SEARCH_PAGE_SIZE,
    result: null as CloudSearchPage | null,
    loading: false,
    error: '',
    cache: {} as Record<string, CachedPage>,
    /** 本会话确认失效（被取消分享/已过期）的分享链接，用于结果行标记与播放禁用 */
    deadLinks: loadDeadLinks(),
    /** 死链检测结果（shareUrl -> 状态），用于结果行状态提示 */
    linkStates: {} as Record<string, { state: CloudLinkState; summary: string; at: number }>,
    checkingLinks: false,
  }),
  getters: {
    pageCount(state): number {
      if (!state.result || state.result.total <= 0) return 1
      return Math.max(1, Math.ceil(state.result.total / state.pageSize))
    },
    /** 去重后、provider 筛选前的分网盘计数（后端 SearchPage.providerCounts）。 */
    countsByProvider(state): Map<string, number> {
      const map = new Map<string, number>()
      for (const row of state.result?.providerCounts ?? []) map.set(row.provider, row.count)
      return map
    },
    allCount(state): number {
      return (state.result?.providerCounts ?? []).reduce((sum, row) => sum + row.count, 0)
    },
    /** 搜索源不可用：空结果且存在降级/超时来源（内置源依赖 Telegram，可能需要代理） */
    sourceTrouble(state): boolean {
      const value = state.result
      if (!value || value.items.length) return false
      return value.partial || value.degradedSources.length > 0
    },
    deadLinkSet(state): Set<string> {
      const set = new Set(state.deadLinks)
      for (const [url, info] of Object.entries(state.linkStates)) {
        if (info.state === 'bad') set.add(url)
      }
      return set
    },
    cacheKey(state): string {
      return cacheKeyOf(state.keyword, state.provider, state.sort, state.page)
    },
  },
  actions: {
    /** 路由 keyword 变化时重置筛选/排序/分页；同一关键词保留结果（返回本页不重复请求） */
    initialize(keyword: string): void {
      if (this.keyword === keyword) return
      this.keyword = keyword
      this.provider = ''
      this.sort = 'relevance'
      this.page = 1
      this.result = null
      this.error = ''
    },
    setFilter(provider: CloudSearchProvider | ''): void {
      if (this.provider === provider) return
      this.provider = provider
      this.page = 1
      void this.run(true)
    },
    setSort(sort: CloudSortBy): void {
      if (this.sort === sort) return
      this.sort = sort
      this.page = 1
      void this.run(true)
    },
    goPage(target: number): void {
      const next = Math.min(Math.max(1, target), this.pageCount)
      if (next === this.page) return
      this.page = next
      void this.run(true)
    },
    /** 每页条数：后端 page_size 上限 50，切页大小后回到第 1 页并重新请求 */
    setPageSize(size: number): void {
      const next = Math.min(Math.max(10, Math.round(size)), 50)
      if (next === this.pageSize) return
      this.pageSize = next
      this.page = 1
      void this.run(true)
    },
    /** 播放解析确认分享失效时标记，避免下次再点（仅本会话，最多 200 条） */
    markDead(shareUrl: string): void {
      if (!shareUrl || this.deadLinks.includes(shareUrl)) return
      this.deadLinks.push(shareUrl)
      if (this.deadLinks.length > DEAD_LINKS_MAX) this.deadLinks.splice(0, this.deadLinks.length - DEAD_LINKS_MAX)
      saveDeadLinks(this.deadLinks)
    },
    /** 同一链接重新解析成功后撤销失效标记 */
    unmarkDead(shareUrl: string): void {
      const index = this.deadLinks.indexOf(shareUrl)
      if (index < 0) return
      this.deadLinks.splice(index, 1)
      saveDeadLinks(this.deadLinks)
    },
    /**
     * 死链检测（W14）：把当前结果的分享链接交给 PanSou 官方 `/api/check/links`。
     * 只提交官方支持的网盘类型、按 shareUrl 去重、最多 20 条；bad 结果同时标记为失效。
     */
    async checkLinks(): Promise<{ ok: number; bad: number; locked: number; skipped: number }> {
      const summary = { ok: 0, bad: 0, locked: 0, skipped: 0 }
      if (this.checkingLinks || !this.result) return summary
      const seen = new Set<string>()
      const items: CloudLinkCheckItem[] = []
      for (const item of this.result.items) {
        const diskType = CHECKABLE_DISK_TYPES[item.provider]
        if (!diskType || !item.shareUrl || seen.has(item.shareUrl)) continue
        seen.add(item.shareUrl)
        items.push({ diskType, url: item.shareUrl, password: item.password ?? null })
        if (items.length >= LINK_CHECK_MAX) break
      }
      summary.skipped = this.result.items.length - items.length
      if (!items.length) return summary
      this.checkingLinks = true
      try {
        const results = await api.cloudCheckLinks(items)
        for (const result of results) {
          this.linkStates[result.url] = {
            state: result.state,
            summary: result.summary ?? '',
            at: Date.now(),
          }
          if (result.state === 'bad') {
            summary.bad += 1
            this.markDead(result.url)
          } else if (result.state === 'ok') {
            summary.ok += 1
          } else if (result.state === 'locked') {
            summary.locked += 1
          }
        }
        return summary
      } finally {
        this.checkingLinks = false
      }
    },
    pruneCache(now = Date.now()): void {
      for (const [key, entry] of Object.entries(this.cache)) {
        if (now - entry.at > CACHE_TTL_MS) delete this.cache[key]
      }
      const keys = Object.keys(this.cache)
      if (keys.length <= CACHE_MAX) return
      keys.sort((a, b) => this.cache[a].at - this.cache[b].at)
      for (const key of keys.slice(0, keys.length - CACHE_MAX)) delete this.cache[key]
    },
    async run(force = false): Promise<void> {
      if (!this.keyword) return
      const key = this.cacheKey
      this.pruneCache()
      if (!force) {
        const hit = this.cache[key]
        if (hit) {
          this.result = markRaw(hit.page)
          this.error = ''
          return
        }
      }
      this.loading = true
      this.error = ''
      try {
        if (api.demoMode) {
          this.result = markRaw(emptyPage())
          return
        }
        const page = markRaw(
          await api.cloudSearch({
            keyword: this.keyword,
            page: this.page,
            pageSize: this.pageSize,
            providers: this.provider ? [this.provider] : [],
            sort: this.sort,
          }),
        )
        this.result = page
        this.cache[key] = { page, at: Date.now() }
      } catch (err) {
        this.error = err instanceof Error ? err.message : String(err)
        this.result = null
      } finally {
        this.loading = false
      }
    },
  },
})