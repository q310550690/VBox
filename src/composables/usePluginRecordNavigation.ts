// 点击插件来源的收藏/历史记录时，跳到对应插件页面。
import { useRouter } from 'vue-router'
import { usePluginsStore } from '@/store/plugins'
import { useUiStore } from '@/store/ui'
import { pluginIdFromSourceKey, sourceKeyForSiteKey } from '@/utils/librarySource'

export function usePluginRecordNavigation() {
  const router = useRouter()
  const plugins = usePluginsStore()
  const ui = useUiStore()

  /** 返回 true 表示这是插件来源记录，已处理跳转 */
  function openPluginRecord(siteKey: string): boolean {
    const pluginId = pluginIdFromSourceKey(sourceKeyForSiteKey(siteKey))
    if (!pluginId) return false
    const installed = plugins.installed.find((plugin) => plugin.id === pluginId)
    if (installed) {
      if (!installed.ratingAllowed) {
        ui.notify('插件「' + (installed.name || pluginId) + '」为 R18 插件，请先开启「显示 R18 插件」', 'warning')
        return true
      }
      const page = installed.nav[0]?.page
      void router.push({
        name: 'plugin',
        params: { key: installed.id, ...(page ? { page } : {}) },
      })
      return true
    }
    const dev = plugins.dev.find((item) => item.pluginId === pluginId)
    if (dev) {
      if (!dev.ratingAllowed) {
        ui.notify(
          '开发插件「' + (dev.name || pluginId) + '」为 R18 插件，请先开启「显示 R18 插件」',
          'warning',
        )
        return true
      }
      if (!dev.enabled || !dev.available) {
        ui.notify(`开发插件「${dev.name || pluginId}」当前不可用`, 'warning')
        return true
      }
      const page = dev.contributes.nav[0]?.page
      void router.push({
        name: 'plugin',
        params: { key: dev.key, ...(page ? { page } : {}) },
      })
      return true
    }
    ui.notify('对应插件未安装或已被移除，无法打开该记录', 'warning')
    return true
  }

  return { openPluginRecord }
}
