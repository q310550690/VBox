// 插件侧栏偏好：顺序 / 固定 / 隐藏；保存在主窗口 localStorage（vbox.ui 之外独立版本键）
export interface PluginNavPrefs {
  order: string[]
  hidden: string[]
  pinned: string[]
}

export const PLUGIN_NAV_PREFS_KEY = 'vbox.plugins.nav.v1'

/** 侧栏插件入口唯一键：会话 key（已安装=插件 id / 开发插件=dev key）+ 页面 */
export function pluginNavKey(key: string, page: string): string {
  return `${key}::${page}`
}

function cleanKeyList(value: unknown, max = 500): string[] {
  if (!Array.isArray(value)) return []
  const out: string[] = []
  for (const raw of value) {
    if (typeof raw !== 'string') continue
    const item = raw.trim()
    if (!item || item.length > 512 || out.includes(item)) continue
    out.push(item)
    if (out.length >= max) break
  }
  return out
}

export function normalizePluginNavPrefs(raw: unknown): PluginNavPrefs {
  const value = raw && typeof raw === 'object' ? (raw as Record<string, unknown>) : {}
  return {
    order: cleanKeyList(value.order),
    hidden: cleanKeyList(value.hidden),
    pinned: cleanKeyList(value.pinned),
  }
}

export function readPluginNavPrefs(): PluginNavPrefs {
  try {
    const raw = localStorage.getItem(PLUGIN_NAV_PREFS_KEY)
    if (!raw) return { order: [], hidden: [], pinned: [] }
    return normalizePluginNavPrefs(JSON.parse(raw))
  } catch {
    return { order: [], hidden: [], pinned: [] }
  }
}

export function writePluginNavPrefs(prefs: PluginNavPrefs): void {
  try {
    localStorage.setItem(PLUGIN_NAV_PREFS_KEY, JSON.stringify(normalizePluginNavPrefs(prefs)))
  } catch {
    // 存储不可用时仅当前会话生效
  }
}

export interface PluginNavManagedEntry<T> {
  entry: T
  navKey: string
  pinned: boolean
  hidden: boolean
}

/**
 * 按用户偏好排序：固定项置顶（保留自定义相对顺序），其余按自定义顺序；
 * 未写入 order 的新插件排在末尾并保持原始顺序（order/pluginName/page）。
 */
export function applyPluginNavPrefs<T extends { key: string; page: string }>(
  entries: T[],
  prefs: PluginNavPrefs,
): PluginNavManagedEntry<T>[] {
  const orderIndex = new Map<string, number>()
  prefs.order.forEach((key, index) => {
    if (!orderIndex.has(key)) orderIndex.set(key, index)
  })
  const pinnedSet = new Set(prefs.pinned)
  const hiddenSet = new Set(prefs.hidden)
  const rows = entries.map((entry, baseIndex) => {
    const navKey = pluginNavKey(entry.key, entry.page)
    return {
      entry,
      navKey,
      pinned: pinnedSet.has(navKey),
      hidden: hiddenSet.has(navKey),
      baseIndex,
      orderIndex: orderIndex.get(navKey) ?? Number.POSITIVE_INFINITY,
    }
  })
  rows.sort((left, right) => {
    if (left.pinned !== right.pinned) return left.pinned ? -1 : 1
    if (left.orderIndex !== right.orderIndex) return left.orderIndex - right.orderIndex
    return left.baseIndex - right.baseIndex
  })
  return rows.map((row) => ({
    entry: row.entry,
    navKey: row.navKey,
    pinned: row.pinned,
    hidden: row.hidden,
  }))
}

export function movePluginNavKey(
  orderedKeys: string[],
  sourceKey: string,
  targetKey: string,
  after: boolean,
): string[] {
  if (!sourceKey || !targetKey || sourceKey === targetKey) return orderedKeys.slice()
  const next = orderedKeys.filter((key) => key !== sourceKey)
  const targetIndex = next.indexOf(targetKey)
  if (targetIndex < 0) return orderedKeys.slice()
  next.splice(after ? targetIndex + 1 : targetIndex, 0, sourceKey)
  return next
}

/** 供 store 在构建侧栏条目时使用的基础排序（未套用用户偏好） */
export function sortPluginNavBase<T extends { order: number; pluginName: string; page: string }>(
  entries: T[],
): T[] {
  return entries.sort(
    (left, right) =>
      left.order - right.order ||
      left.pluginName.localeCompare(right.pluginName) ||
      left.page.localeCompare(right.page),
  )
}
