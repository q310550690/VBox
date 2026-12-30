// 插件宿主保活状态：插件页面按插件 key 常驻默认布局，切到其它页面 / 其它插件时
// 只改变可见性与暂停状态，不销毁 iframe 与后端会话；再次切回同一个插件时直接复用。
import { defineStore } from 'pinia'

export interface PluginHostEntry {
  key: string
  page: string
}

const MAX_HOST_ENTRIES = 8

export const usePluginHostStore = defineStore('pluginHost', {
  state: () => ({
    /** 已挂载的插件宿主（按首次打开顺序，超出上限淘汰最久未激活的隐藏项） */
    entries: [] as PluginHostEntry[],
    /** 当前路由对应的插件 key（空串 = 当前没有激活插件） */
    activeKey: '',
    /** 当前路由是否停在插件页 */
    routeVisible: false,
    /** 是否处于应用内浮窗态（保留兼容；侧栏弹窗现已改为独立系统窗口） */
    floating: false,
    /** 浮窗拖动 / 缩放 / 显隐变化时递增，用于通知插件页重新同步视频洞 */
    layoutTick: 0,
  }),

  getters: {
    mounted(state): boolean {
      return state.entries.length > 0
    },
    key(state): string {
      return state.activeKey
    },
    page(state): string {
      return state.entries.find((entry) => entry.key === state.activeKey)?.page ?? ''
    },
    visible(state): boolean {
      return state.routeVisible || state.floating
    },
  },

  actions: {
    syncRoute(name: string | symbol | null | undefined, key: string, page: string) {
      if (name === 'plugin' && key) {
        const changed = this.activeKey !== key
        const existing = this.entries.find((entry) => entry.key === key)
        if (existing) {
          existing.page = page
        } else {
          this.entries.push({ key, page })
          if (this.entries.length > MAX_HOST_ENTRIES) {
            const dropIndex = this.entries.findIndex(
              (entry) => entry.key !== key && entry.key !== this.activeKey,
            )
            if (dropIndex >= 0) this.entries.splice(dropIndex, 1)
          }
        }
        this.activeKey = key
        this.routeVisible = true
        // 切到另一个插件入口时回到停靠态；返回同一插件则保留浮窗状态
        if (changed && this.floating) {
          this.floating = false
          this.layoutTick += 1
        }
        return
      }
      this.routeVisible = false
    },
    isEntryVisible(key: string): boolean {
      if (key !== this.activeKey) return false
      return this.routeVisible || this.floating
    },
    setFloating(value: boolean) {
      if (this.floating === value) return
      this.floating = value
      this.layoutTick += 1
    },
    toggleFloating() {
      this.setFloating(!this.floating)
    },
    /** 完全退出插件：卸载 iframe 与宿主会话，下次打开重新初始化 */
    removeEntry(key: string) {
      const index = this.entries.findIndex((entry) => entry.key === key)
      if (index >= 0) this.entries.splice(index, 1)
      if (this.activeKey === key) {
        this.activeKey = ''
        this.routeVisible = false
        this.floating = false
      }
      this.layoutTick += 1
    },
    touchLayout() {
      this.layoutTick += 1
    },
  },
})
