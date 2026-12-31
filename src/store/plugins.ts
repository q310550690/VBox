// 应用插件目录：已安装插件 + 开发插件（本地目录），统一生成左侧导航入口。
// 插件运行时本身不常驻内存；这里只读取清单，真正打开页面时由 plugin 页面创建会话。
import { markRaw } from 'vue'
import { defineStore } from 'pinia'
import * as api from '@/api'
import type {
  AppPluginInfo,
  AppPluginRepoOverview,
  ExtDevSessionInfo,
  PluginWindowInfo,
} from '@/types'
import {
  applyPluginNavPrefs,
  movePluginNavKey,
  pluginNavKey,
  readPluginNavPrefs,
  sortPluginNavBase,
  writePluginNavPrefs,
  type PluginNavManagedEntry,
} from './pluginNav'

export type PluginCenterView =
  | 'all'
  | 'installed'
  | 'updates'
  | 'sidebar'
  | 'repos'
  | 'developer'

export interface PluginUpdateEntry {
  id: string
  name: string
  currentVersion: string
  latestVersion: string
  source: string
  icon: string | null
}

export interface PluginNavEntry {
  /** 打开会话使用的 key：安装插件为插件 ID，开发插件为 dev- 开头 key */
  key: string
  pluginId: string
  pluginName: string
  title: string
  icon: string | null
  /** 插件清单声明的图标（data URL / 图片地址），侧栏优先于 nav.icon 展示 */
  pluginIcon: string | null
  page: string
  order: number
  isDev: boolean
}

function collectPluginNavEntries(
  installed: AppPluginInfo[],
  dev: ExtDevSessionInfo[],
): PluginNavEntry[] {
  const entries: PluginNavEntry[] = []
  for (const plugin of installed) {
    if (!plugin.enabled || !plugin.ratingAllowed) continue
    for (const nav of plugin.nav) {
      entries.push({
        key: plugin.id,
        pluginId: plugin.id,
        pluginName: plugin.name,
        title: nav.title,
        icon: nav.icon,
        pluginIcon: plugin.icon,
        page: nav.page,
        order: nav.order,
        isDev: false,
      })
    }
  }
  for (const session of dev) {
    if (!session.enabled || !session.available || !session.ratingAllowed) continue
    for (const nav of session.contributes.nav) {
      entries.push({
        key: session.key,
        pluginId: session.pluginId,
        pluginName: session.name,
        title: nav.title,
        icon: nav.icon,
        pluginIcon: session.icon,
        page: nav.page,
        order: nav.order,
        isDev: true,
      })
    }
  }
  return sortPluginNavBase(entries)
}

export const usePluginsStore = defineStore('plugins', {
  state: () => {
    const navPrefs = readPluginNavPrefs()
    return {
      installed: [] as AppPluginInfo[],
      dev: [] as ExtDevSessionInfo[],
      /** 是否显示 R18 插件（与后端设置同步） */
      showR18: false,
      loaded: false,
      repoOverview: null as AppPluginRepoOverview | null,
      /** 当前打开中的插件独立窗口（主窗口据此显示占位与「缩回弹窗」） */
      popupWindows: [] as PluginWindowInfo[],
      updatesChecking: false,
      updatesError: '',
      /** 侧栏插件偏好（主窗口 localStorage 持久化） */
      navOrder: navPrefs.order,
      navHidden: navPrefs.hidden,
      navPinned: navPrefs.pinned,
    }
  },

  getters: {
    /** 已安装插件在任意仓库索引中的可用更新（按插件 id 去重） */
    availableUpdates(state): PluginUpdateEntry[] {
      const map = new Map<string, PluginUpdateEntry>()
      for (const repo of state.repoOverview?.repos ?? []) {
        for (const plugin of repo.plugins) {
          if (!plugin.updateAvailable || !plugin.latest || !plugin.installedVersion) continue
          if (plugin.latest.rating === 'R18' && !state.showR18) continue
          if (map.has(plugin.id)) continue
          map.set(plugin.id, {
            id: plugin.id,
            name: plugin.name,
            currentVersion: plugin.installedVersion,
            latestVersion: plugin.latest.version,
            source: plugin.source,
            icon: plugin.icon,
          })
        }
      }
      return Array.from(map.values()).sort((a, b) => a.name.localeCompare(b.name))
    },
    updateCount(): number {
      return this.availableUpdates.length
    },
    /** 全部入口（含被用户隐藏的侧栏项）：仅已启用插件与当前可用的开发插件 */
    navItems(state): PluginNavEntry[] {
      return collectPluginNavEntries(state.installed, state.dev)
    },
    /** 左侧「侧边栏」管理列表：包含隐藏项，按固定/自定义顺序排列 */
    managedNavEntries(state): PluginNavManagedEntry<PluginNavEntry>[] {
      return applyPluginNavPrefs(this.navItems, {
        order: state.navOrder,
        hidden: state.navHidden,
        pinned: state.navPinned,
      })
    },
    /** 侧栏实际展示项：过滤隐藏项并应用固定/自定义顺序 */
    sidebarNavEntries(): PluginNavEntry[] {
      return this.managedNavEntries.filter((row) => !row.hidden).map((row) => row.entry)
    },
  },

  actions: {
    setInstalled(list: AppPluginInfo[]) {
      this.installed = markRaw(list)
    },
    setDev(list: ExtDevSessionInfo[]) {
      this.dev = markRaw(list)
    },
    setShowR18(value: boolean) {
      this.showR18 = value
    },
    async refresh() {
      const [installedResult, devResult] = await Promise.allSettled([
        api.appPluginOverview(),
        api.appPluginDevOverview(),
      ])
      if (installedResult.status === 'fulfilled') {
        this.installed = markRaw(installedResult.value.plugins)
        this.showR18 = installedResult.value.showR18
      }
      if (devResult.status === 'fulfilled') {
        this.dev = markRaw(devResult.value)
      }
      this.loaded = true
    },
    setRepoOverview(overview: AppPluginRepoOverview | null) {
      this.repoOverview = overview ? markRaw(overview) : null
    },
    setPopupWindows(list: PluginWindowInfo[]) {
      this.popupWindows = list.map((item) => ({
        key: String(item.key ?? ''),
        page: String(item.page ?? ''),
      }))
    },
    markPopupWindowOpen(key: string, page: string) {
      const k = String(key ?? '')
      const p = String(page ?? '')
      if (!k) return
      if (this.popupWindows.some((item) => item.key === k && item.page === p)) return
      this.popupWindows.push({ key: k, page: p })
    },
    markPopupWindowClosed(key: string, page: string) {
      const k = String(key ?? '')
      const p = String(page ?? '')
      this.popupWindows = this.popupWindows.filter(
        (item) => !(item.key === k && item.page === p),
      )
    },
    isPopupWindowOpen(key: string, page: string): boolean {
      return this.popupWindows.some((item) => item.key === key && item.page === (page ?? ''))
    },
    persistNavPrefs() {
      writePluginNavPrefs({
        order: this.navOrder,
        hidden: this.navHidden,
        pinned: this.navPinned,
      })
    },
    /** 在侧栏 / 管理列表中拖动排序（source 移到 target 之前或之后） */
    moveNavEntry(sourceKey: string, targetKey: string, after: boolean) {
      const ordered = this.managedNavEntries.map((row) => row.navKey)
      const next = movePluginNavKey(ordered, sourceKey, targetKey, after)
      if (next.length === ordered.length && next.every((key, index) => key === ordered[index])) return
      this.navOrder = next
      this.persistNavPrefs()
    },
    toggleNavPinned(navKey: string) {
      if (!navKey) return
      this.navPinned = this.navPinned.includes(navKey)
        ? this.navPinned.filter((key) => key !== navKey)
        : [...this.navPinned, navKey]
      this.persistNavPrefs()
    },
    toggleNavHidden(navKey: string) {
      if (!navKey) return
      this.navHidden = this.navHidden.includes(navKey)
        ? this.navHidden.filter((key) => key !== navKey)
        : [...this.navHidden, navKey]
      this.persistNavPrefs()
    },
    /** 新安装 / 新添加的开发插件：默认显示在侧栏并追加到自定义顺序末尾 */
    showPluginNav(ownerKey: string) {
      if (!ownerKey) return
      const prefix = `${ownerKey}::`
      let changed = false
      const nextHidden = this.navHidden.filter((key) => !key.startsWith(prefix))
      if (nextHidden.length !== this.navHidden.length) {
        this.navHidden = nextHidden
        changed = true
      }
      if (this.navOrder.length) {
        const nextOrder = [...this.navOrder]
        for (const item of this.navItems) {
          if (item.key !== ownerKey) continue
          const key = pluginNavKey(item.key, item.page)
          if (!nextOrder.includes(key)) nextOrder.push(key)
        }
        if (nextOrder.length !== this.navOrder.length) {
          this.navOrder = nextOrder
          changed = true
        }
      }
      if (changed) this.persistNavPrefs()
    },
    /** 卸载 / 移除开发插件后清理其侧栏偏好，保证重新安装为默认可见 */
    forgetPluginNav(ownerKey: string) {
      if (!ownerKey) return
      const prefix = `${ownerKey}::`
      const filter = (list: string[]) => list.filter((key) => !key.startsWith(prefix))
      this.navOrder = filter(this.navOrder)
      this.navHidden = filter(this.navHidden)
      this.navPinned = filter(this.navPinned)
      this.persistNavPrefs()
    },
    resetNavLayout() {
      this.navOrder = []
      this.navHidden = []
      this.navPinned = []
      this.persistNavPrefs()
    },
    /** 检查插件仓库更新；默认复用本会话已加载的索引，force=true 强制联网刷新 */
    async checkPluginUpdates(force = false): Promise<PluginUpdateEntry[]> {
      if (this.updatesChecking) return this.availableUpdates
      if (!force && this.repoOverview) return this.availableUpdates
      this.updatesChecking = true
      this.updatesError = ''
      try {
        this.repoOverview = markRaw(await api.appPluginRepoRefresh())
      } catch (error) {
        this.updatesError = api.formatError(error)
      } finally {
        this.updatesChecking = false
      }
      return this.availableUpdates
    },
  },
})
