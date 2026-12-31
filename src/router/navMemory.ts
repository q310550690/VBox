/**
 * 侧栏一级菜单的“最后位置”记忆。
 *
 * 路由 meta.nav 把详情页归到点播、本地播放归到下载、设置页归到设置；
 * 每次导航后把 fullPath 记到当前窗口的 sessionStorage，点一级菜单时优先回到
 * 该菜单上次停留的页面（而不是固定回 /vod 等首页）。
 *
 * 同时记住每个一级菜单内“进入当前页之前的那一页”（navPrevious）：
 * 从插件等其它菜单通过侧栏回到该菜单的详情页时，浏览器历史的上一条是插件页，
 * 不能直接 router.back()，需要用这个同级来源页作为“返回上一级”的兜底。
 *
 * 用 sessionStorage 而不是 localStorage：语义上接近 KeepAlive，
 * 应用窗口关闭后清空；同一窗口内刷新仍会保留。
 */
import type { RouteLocationNormalized, Router } from 'vue-router'

const STORAGE_PREFIX = 'vbox.nav.last.'
const PREVIOUS_PREFIX = 'vbox.nav.prev.'

function storageKey(nav: string): string {
  return `${STORAGE_PREFIX}${nav}`
}

function previousKey(nav: string): string {
  return `${PREVIOUS_PREFIX}${nav}`
}

/** 导航完成后记录：当前页面属于哪个一级菜单，就更新哪个菜单的最后位置。 */
export function rememberNavRoute(
  route: RouteLocationNormalized,
  from?: RouteLocationNormalized,
): void {
  const nav = typeof route.meta.nav === 'string' ? route.meta.nav : ''
  if (!nav) return
  // 独立日志窗口不参与主窗口的菜单位置记忆。
  if (route.path === '/log-window') return

  try {
    // 只有同一级菜单内的跳转才更新“同级来源页”；跨菜单跳转（含侧栏恢复上次位置）
    // 保留原来的来源页，供返回时找回真正的上一级。
    const fromNav = from && typeof from.meta.nav === 'string' ? from.meta.nav : ''
    if (from && fromNav === nav && from.path !== route.path) {
      sessionStorage.setItem(previousKey(nav), from.fullPath)
    }
    sessionStorage.setItem(storageKey(nav), route.fullPath)
  } catch {
    // sessionStorage 不可用（隐私模式/配额）时静默降级为“总是回首页”
  }
}

/** 取某个一级菜单内进入当前页之前的同级来源页 fullPath。 */
export function navPrevious(nav: string): string | null {
  try {
    const saved = sessionStorage.getItem(previousKey(nav))
    if (saved && saved.startsWith('/')) return saved
  } catch {
    // 忽略读取失败
  }
  return null
}

/**
 * 判断浏览器历史里的某条路径是否与当前处于同一个一级菜单。
 * 跨菜单的历史记录（例如详情页 → 插件 → 侧栏切回点播恢复详情页）不能 router.back()，
 * 否则会退回插件等别的页面。
 */
export function isSameNavRoute(router: Router, path: unknown, nav: string): boolean {
  if (typeof path !== 'string' || !path.startsWith('/')) return false
  try {
    return String(router.resolve(path).meta.nav ?? '') === nav
  } catch {
    return false
  }
}

/**
 * 跨菜单返回时解析“上一级”目标：优先使用同级菜单内记住的来源页，
 * 没有记录或记录不合法（不在同一菜单 / 就是当前页）时退回 fallback。
 */
export function navReturnTarget(router: Router, nav: string, fallback: string): string {
  const remembered = navPrevious(nav)
  if (!remembered) return fallback
  try {
    const resolved = router.resolve(remembered)
    const current = router.currentRoute.value
    if (String(resolved.meta.nav ?? '') !== nav) return fallback
    if (resolved.path === current.path || remembered === current.fullPath) return fallback
    return remembered
  } catch {
    return fallback
  }
}

/** 清除某个一级菜单的“最后位置”，下次点击回到默认入口。 */
export function forgetNavRoute(nav: string): void {
  try {
    sessionStorage.removeItem(storageKey(nav))
  } catch {
    // sessionStorage 不可用时无需处理
  }
}

/** 取某个一级菜单上次停留的 fullPath；没有记录时回退到默认入口。 */
export function navTarget(nav: string, fallback: string): string {
  try {
    const saved = sessionStorage.getItem(storageKey(nav))
    if (saved && saved.startsWith('/')) return saved
  } catch {
    // 忽略读取失败，使用默认入口
  }
  return fallback
}
