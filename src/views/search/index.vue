<!-- 搜索页（全站点搜索）：左右布局
     上：搜索输入框 / 搜索历史（左）+ 热搜 tag（右）
     下：3/7 布局 —— 左侧站点列表，右侧当前站点结果卡片；全部滚动交给 el-scrollbar，
     结果没有分页按钮，滚到底部自动追加下一页；刷新按钮为圆形图标按钮。
     KeepAlive include="SearchView"：点进详情再返回时不重新挂载 / 不重新搜索，
     结果卡片、选中站点、已加载页数与滚动位置全部保持。 -->
<script setup lang="ts">
import { computed, nextTick, onActivated, onDeactivated, onMounted, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import type { ScrollbarInstance } from 'element-plus'
import SolarIcon from '@/components/SolarIcon.vue'
import SearchInput from './components/SearchInput.vue'
import KeywordHistory from './components/KeywordHistory.vue'
import HotSearch from './components/HotSearch.vue'
import VideoGrid from '@/components/VideoGrid.vue'
import SkeletonGrid from '@/components/SkeletonGrid.vue'
import EmptyState from '@/components/EmptyState.vue'
import ErrorState from '@/components/ErrorState.vue'
import * as api from '@/api'
import { useConfigStore } from '@/store/config'
import {
  useSearchStore,
  type SearchSelection,
  type SearchSiteGroup,
  type SearchSiteRef,
} from '@/store/search'
import { useUiStore } from '@/store/ui'
import { isSameNavRoute, navReturnTarget } from '@/router/navMemory'
import { classifySite } from '@/utils/siteSupport'
import type { SearchHit, VideoItem } from '@/types'

/** KeepAlive 白名单按组件名匹配（见 layouts/default）：必须与 include 里的名字一致 */
defineOptions({ name: 'SearchView' })

const router = useRouter()
const route = useRoute()
const config = useConfigStore()
const searchStore = useSearchStore()
const ui = useUiStore()

const inputRef = ref<InstanceType<typeof SearchInput> | null>(null)
const resultScrollRef = ref<ScrollbarInstance | null>(null)
const siteScrollRef = ref<ScrollbarInstance | null>(null)
const showResultBackTop = ref(false)

function scrollResultToTop(): void {
  const smooth = !window.matchMedia('(prefers-reduced-motion: reduce)').matches
  resultScrollRef.value?.scrollTo({ top: 0, behavior: smooth ? 'smooth' : 'auto' })
  showResultBackTop.value = false
}

/* ---------------- KeepAlive 缓存：结果与滚动位置 ----------------
   本页在 default 布局里被 KeepAlive 缓存（include="SearchView"）：
   点进详情再返回时不重新挂载、不重新请求，结果 / 选中站点 / 已加载页数都原样保留。
   页面内部是独立 el-scrollbar（内容区外层容器不滚动），DOM 停用后重新插入会丢掉
   scrollTop，所以进入时按离开前的位置恢复。 */
let pageActive = false
/** 已经处理过的 route.query.q：从详情返回时 q 不变，不能因此重复搜索 */
let appliedQuery: string | null = null
/** 结果区 / 站点列表离开前的滚动位置（滚动事件里实时记录） */
let savedResultScroll = 0
let savedSiteScroll = 0
/** 正在按 q 搜索的关键词：onMounted / onActivated 连续触发时避免重复发请求 */
let pendingQuery = ''
/** 本机图片代理前缀（catvod 结果封面可能带 `@Referer=…` 防盗链标记） */
const imageProxyBase = ref<string | null>(null)

/* ---------------- 子分类导航（TVBox folder / cover 语义，与点播页一致） ----------------
   folder / cover 条目只在同一站点内下钻：进入时把所属站点 + 条目标签页 id 压栈，
   返回上一级时出栈并重拉；栈空即回到搜索结果（关键词与结果一直保存在 search store 里）。 */

/** 子分类层级：path 最后一项为当前层，空数组 = 搜索结果态 */
interface FolderStep {
  /** 该层所属站点（子分类不跨站） */
  siteKey: string
  /** 该层分类 id（进入时用条目 id） */
  category: string
  /** 该层名称（结果头展示） */
  name: string
}

/** 子分类导航栈 */
const folderPath = ref<FolderStep[]>([])
/** 当前子分类列表 */
const folderItems = ref<VideoItem[]>([])
const folderLoading = ref(false)
/** 当前子分类加载失败原因 */
const folderError = ref('')
/** 当前子分类已加载到的页码（下一页 = folderPage + 1） */
const folderPage = ref(1)
/** 当前子分类是否可能还有下一页（后端空数组即末页） */
const folderHasNext = ref(false)
/** 子分类列表请求序号：切层级 / 返回时让在途请求失效 */
let folderReqSeq = 0
/** 子分类列表离开前的滚动位置 */
let savedFolderScroll = 0

/** 可搜索站点：与 TVBox FastSearch 的过滤保持一致（只搜 searchable=true 的源，
 *  type=-1 内置推送不参与），再排除本机不可加载的源（jar 等）——这些站点无法在本机发起搜索。
 *  注意旧口径 `searchable !== false` 会把 searchable=0 的源也算进来（aowu 源有 19 个），
 *  既拖慢首屏又和 TVBox 的结果集不一致。 */
const searchSites = computed<SearchSiteRef[]>(() =>
  config.sortedSites
    .filter((site) => site.type !== -1 && site.searchable === true && classifySite(site).local)
    .map((site) => ({ key: site.key, name: site.name, type: site.type, api: site.api })),
)

/** 顶部状态条：源总数 / 可搜 / 已搜 / 命中 / 超时 / 失败 / 不支持（对齐 TVBox FastSearch 顶部）。 */
const searchStatus = computed(() => {
  const stats = searchStore.searchStats
  const total = config.sortedSites.length
  return {
    total,
    searchable: searchSites.value.length,
    done: stats.done,
    hit: stats.hit,
    timeout: stats.timeout,
    failed: stats.failed,
    /** 不支持 = 源里不参与搜索的（searchable=0 / type=-1 / 本机跑不了的接口） */
    unsupported: Math.max(0, total - searchSites.value.length),
  }
})

/** 侧栏站点类型徽标：TVBox 的 type + api 前缀 → 简短标签（JAR / CMS / PY / JSON / T3 / T4）。 */
function siteKindTag(group: SearchSiteGroup): { label: string; title: string } {
  const type = group.type
  const api = (group.api || '').toLowerCase()
  if (type === 3) {
    if (api.startsWith('csp_')) return { label: 'JAR', title: 'TVBox type3 · 安卓 jar 爬虫（JVM 车道）' }
    if (api.startsWith('py')) return { label: 'PY', title: 'TVBox type3 · Python 爬虫' }
    if (api.startsWith('js') || api.includes('drpy')) return { label: 'JS', title: 'TVBox type3 · JS(DRPY) 爬虫' }
    if (api.startsWith('xyq')) return { label: 'XYQ', title: 'TVBox type3 · XYQHiker 规则' }
    if (api.startsWith('xbpq')) return { label: 'XBPQ', title: 'TVBox type3 · XBPQ 规则' }
    return { label: 'T3', title: 'TVBox type3 · 可执行 Spider 接口' }
  }
  if (type === 0) return { label: 'CMS', title: 'TVBox type0 · XML/CMS 采集接口' }
  if (type === 1) return { label: 'JSON', title: 'TVBox type1 · JSON 采集接口' }
  if (type === 4) return { label: 'T4', title: 'TVBox type4 · HTTP 远程接口' }
  if (type === 2) return { label: 'T2', title: 'TVBox type2 接口' }
  return { label: '—', title: '未知类型' }
}

/** 当前选中项标题（结果头左侧「搜索的名称」） */
const selectedLabel = computed(() => {
  if (searchStore.selectedKey === 'all') return '全部站点'
  return searchStore.selectedGroup?.name ?? '站点'
})

/** 当前是否正在刷新（全量搜索或单站刷新） */
const refreshing = computed(
  () => searchStore.loading || Boolean(searchStore.selectedGroup?.loading),
)

/** 站点 key → 名称：结果卡片上标注该条来自哪个站点（全部站点聚合时尤其需要） */
const siteNameByKey = computed(() => {
  const map = new Map<string, string>()
  for (const group of searchStore.groups) map.set(group.key, group.name)
  return map
})

/** 左栏站点列表：
 *  - 搜索开始时就列出**全部可搜索站点**（配置顺序），每个站点在自己的请求返回前显示转圈；
 *  - 结果只追加到对应站点，不改变左栏结构，避免「站点一个个冒出来」造成漏站和等待错觉。
 *  注：TVBox 的 msearch 过滤栏只显示有结果的源，但桌面搜索页保留「全量源 + 进度」更直观。 */
const sidebarGroups = computed(() => searchStore.groups)

/** 是否正在浏览子分类（folder / cover 条目打开） */
const inFolder = computed(() => folderPath.value.length > 0)

/** 当前子分类层级（不在子分类时为 undefined） */
const folderCurrent = computed(() => folderPath.value[folderPath.value.length - 1])

/** 当前子分类名称（结果头展示） */
const folderTitle = computed(() => folderCurrent.value?.name ?? '')

/** 当前子分类来源站点名 */
const folderSiteName = computed(() => {
  const key = folderCurrent.value?.siteKey
  return key ? (siteNameByKey.value.get(key) ?? key) : ''
})

/** 子分类列表底部提示 */
const folderHint = computed(() => {
  if (folderLoading.value) return '正在加载…'
  return folderHasNext.value ? '滚动到底部继续加载…' : '已经到底啦'
})

/** 当前选中项已展示的结果（给 id 加站点/下标前缀，避免跨站同名资源撞 key） */
const resultItems = computed<VideoItem[]>(() => {
  const entries: { groupKey: string; hit: SearchHit }[] = []
  if (searchStore.selectedKey === 'all') {
    for (const group of searchStore.orderedGroups) {
      for (const hit of group.hits) entries.push({ groupKey: group.key, hit })
    }
  } else {
    const group = searchStore.selectedGroup
    if (group) for (const hit of group.hits) entries.push({ groupKey: group.key, hit })
  }
  return entries
    .slice(0, searchStore.visibleCount)
    .map(({ groupKey, hit }, index) => ({
      ...hit,
      id: `${groupKey}:${index}:${hit.id}`,
      siteName: siteNameByKey.value.get(groupKey) ?? groupKey,
    }))
})

/** 当前可见结果对应的原始命中（点击卡片时按 id 反查站点） */
const visibleHits = computed<{ groupKey: string; hit: SearchHit }[]>(() => {
  const entries: { groupKey: string; hit: SearchHit }[] = []
  if (searchStore.selectedKey === 'all') {
    for (const group of searchStore.orderedGroups) {
      for (const hit of group.hits) entries.push({ groupKey: group.key, hit })
    }
  } else {
    const group = searchStore.selectedGroup
    if (group) for (const hit of group.hits) entries.push({ groupKey: group.key, hit })
  }
  return entries.slice(0, searchStore.visibleCount)
})

/** 空结果文案：区分「全部站点都没命中」与「当前站点没命中」 */
const emptyDesc = computed(() => {
  if (searchStore.selectedKey !== 'all') {
    return '该站点没有匹配结果，可以切到「全部」看看，或在设置页增加搜索线程后重试'
  }
  return '所有站点都没有匹配结果：试试更短的关键词，或在设置页调整搜索线程后刷新'
})

/** 当前选中项是否仍在等待结果（用于决定显示骨架还是空态） */
const selectedPending = computed(() =>
  searchStore.selectedKey === 'all'
    ? searchStore.loading
    : Boolean(searchStore.selectedGroup?.loading),
)

/** 结果底部提示：边搜边展示时明确告诉用户“还在继续搜” */
const streamingHint = computed(() => {
  if (selectedPending.value) {
    return searchStore.selectedKey === 'all' ? '正在搜索其它站点…' : '正在搜索该站点…'
  }
  if (searchStore.hasMore) return '正在加载下一页…'
  return '已经到底啦'
})

/** 紧凑模式：由 msearch 条目进入（route.query.mode === 'compact'），顶部改为「返回 + 剧名 + 刷新」 */
const compactMode = computed(() => route.query.mode === 'compact')

/** 紧凑模式顶部显示的剧名（优先最近一次搜索词） */
const compactTitle = computed(
  () => searchStore.lastKeyword || searchStore.keyword || readQueryKeyword() || '搜索',
)

const compactRefreshing = computed(() => refreshing.value || searchStore.loading)

/** 紧凑模式返回：优先回到同一级菜单内的上一页（详情 / 列表），跨菜单历史或
 *  无历史时用同级来源页兜底，再没有才回点播首页 */
function onCompactBack() {
  const nav = String(route.meta.nav ?? '')
  const previous = (window.history.state as { back?: unknown } | null)?.back
  if (isSameNavRoute(router, previous, nav) && previous !== route.fullPath) {
    router.back()
    return
  }
  void router.push(navReturnTarget(router, nav, '/vod'))
}

onMounted(() => {
  pageActive = true
  // 热搜异步加载，不阻塞搜索
  void searchStore.loadHotKeywords()
  // 首次进入：/search?q=片名（首页豆瓣卡片 / msearch: 条目）自动搜索；无 q 则保持初始态
  applyQuerySearch()
  // 本机图片代理基址（失败时保持 null，封面退化为直连）
  void api
    .localBase()
    .then((base) => {
      imageProxyBase.value = base ? `${base}/img?url=` : null
    })
    .catch(() => {
      imageProxyBase.value = null
    })
})

onActivated(() => {
  pageActive = true
  // KeepAlive 复用：只有 q 变化才重新搜索；从详情返回时 q 不变，直接复用缓存结果
  applyQuerySearch()
  restoreScroll()
})

onDeactivated(() => {
  pageActive = false
  // 点进详情 / 切走时停止继续派发剩余站点，避免后台搜索继续吃 CPU 和宿主池。
  api.cancelSearch()
})

/**
 * 按路由 query.q 触发搜索（等配置初始化完成再搜）。
 * 同一个 q 只处理一次：从详情返回、再次点同一张豆瓣卡片都复用已有结果，不再发请求。
 */
function applyQuerySearch() {
  const keyword = readQueryKeyword()
  if (keyword === appliedQuery) {
    // q 没变（多为从详情返回）：结果还在就直接复用；结果被清掉（如中途切换线路）才按 q 补搜
    if (keyword && !searchStore.searched && !searchStore.loading && pendingQuery !== keyword) {
      searchStore.setKeyword(keyword)
      void searchFromQuery(keyword)
    }
    return
  }
  appliedQuery = keyword
  // 无 q：保留当前结果（从详情返回 / 侧栏进入都走这里）
  if (!keyword) return
  // 该关键词已经搜过：只回填输入框，展示缓存结果
  if (searchStore.searched && searchStore.lastKeyword === keyword) {
    searchStore.setKeyword(keyword)
    return
  }
  searchStore.setKeyword(keyword)
  void searchFromQuery(keyword)
}

/** 读取 route.query.q（可能是数组 / 空值） */
function readQueryKeyword(): string {
  const raw = route.query.q
  const value = typeof raw === 'string' ? raw : Array.isArray(raw) ? (raw[0] ?? '') : ''
  return value.trim()
}

/** 带 q 进入搜索页：等配置初始化完成再搜索 */
async function searchFromQuery(keyword: string) {
  if (pendingQuery === keyword) return
  pendingQuery = keyword
  try {
    for (let i = 0; i < 30 && !config.initialized; i += 1) {
      await new Promise((resolve) => window.setTimeout(resolve, 100))
    }
    await runSearch()
  } finally {
    if (pendingQuery === keyword) pendingQuery = ''
  }
}

/* ---------------- 滚动位置：KeepAlive 停用后恢复 ---------------- */

function scrollWrap(scroller: ScrollbarInstance | null): HTMLElement | undefined {
  const el = scroller?.$el as HTMLElement | undefined
  return el?.querySelector<HTMLElement>('.el-scrollbar__wrap') ?? undefined
}

/** 只在当前还在更上方时回填，避免和用户返回后的手动滚动打架 */
function restoreOne(scroller: ScrollbarInstance | null, target: number) {
  if (!scroller || target <= 0) return
  if ((scrollWrap(scroller)?.scrollTop ?? 0) >= target) return
  scroller.setScrollTop(target)
}

/** 缓存页面重新插入后恢复结果区（子分类导航时是分类列表）/ 站点列表的滚动位置 */
function restoreScroll() {
  void nextTick(() => {
    restoreResultScroll()
    restoreOne(siteScrollRef.value, savedSiteScroll)
    // 卡片高度可能受图片 / 字体二次布局影响，稍后再补一次（不会盖住用户的新位置）
    window.setTimeout(() => {
      restoreResultScroll()
      restoreOne(siteScrollRef.value, savedSiteScroll)
    }, 80)
  })
}

/** 结果区恢复：子分类导航时套用分类列表的位置，否则套用搜索结果的位置 */
function restoreResultScroll() {
  restoreOne(
    resultScrollRef.value,
    inFolder.value ? savedFolderScroll : savedResultScroll,
  )
}

/** KeepAlive 复用期间 q 变化（再次从首页豆瓣卡片进入）时按新关键词搜索 */
watch(
  () => route.query.q,
  () => {
    if (!pageActive || route.name !== 'search') return
    applyQuerySearch()
  },
)

/** 离开搜索页去别的页面（详情页除外）时清掉 q 记忆：下次带 q 进入按新入口重新搜索 */
watch(
  () => route.name,
  (name, prev) => {
    if (prev !== 'search' || name === 'search' || name === 'detail') return
    appliedQuery = null
    // 离开搜索页：子分类导航状态不再保留（下次进入按新入口重新开始）
    resetFolder()
  },
)

/* ---------------- 搜索动作 ---------------- */

async function runSearch() {
  const keyword = searchStore.keyword.trim()
  if (!keyword) {
    ui.notify('请输入关键词后再搜索', 'warning')
    inputRef.value?.focus()
    return
  }
  // 新搜索从搜索结果态开始：退出子分类导航（与点播页切换分类时清空 folderStack 一致）
  resetFolder()
  // 首次进入时配置可能还没加载完：等一小会再判断“没有可搜索站点”
  for (let i = 0; i < 30 && !config.initialized && !searchSites.value.length; i += 1) {
    await new Promise((resolve) => window.setTimeout(resolve, 100))
  }
  if (!searchSites.value.length) {
    ui.notify('当前线路没有可搜索的本机站点', 'warning')
    return
  }
  await searchStore.searchAll(searchSites.value)
  scrollResultTop()
}

async function onRefresh() {
  // 子分类导航：刷新当前分类列表（而不是搜索结果）
  if (inFolder.value) {
    if (folderLoading.value) return
    await loadFolder(1)
    scrollFolderTop()
    return
  }
  if (refreshing.value) return
  await searchStore.refreshCurrent(searchSites.value)
  scrollResultTop()
}

function onKeywordUpdate(value: string) {
  searchStore.setKeyword(value)
}

/** 点击历史 / 热搜：回填并立即搜索 */
function onPick(keyword: string) {
  searchStore.setKeyword(keyword)
  void runSearch()
}

function onRemove(keyword: string) {
  searchStore.removeKeyword(keyword)
}

function onClearHistory() {
  searchStore.clearHistory()
  ui.notify('已清空搜索历史', 'success')
}

/** Esc / 清空：输入与结果一起复位，回到初始态 */
function onClearInput() {
  resetFolder()
  searchStore.reset()
  inputRef.value?.focus()
}

function focusInput() {
  inputRef.value?.focus()
}

/** 点击站点：切换右侧结果并回到顶部；子分类导航状态下切站点先回到搜索结果态 */
function onSelectSite(key: SearchSelection) {
  const wasInFolder = inFolder.value
  // 子分类列表只属于当前站点：切站点时先退出子分类导航
  if (wasInFolder) resetFolder()
  if (!wasInFolder && searchStore.selectedKey === key) return
  searchStore.selectSite(key)
  scrollResultTop()
}

function scrollResultTop() {
  // 新结果从顶部开始：同步清掉记住的位置，避免返回时又滚回旧位置
  savedResultScroll = 0
  void nextTick(() => resultScrollRef.value?.setScrollTop(0))
}

/* ---------------- 结果滚动：到底部自动加载下一页 ---------------- */

function resultWrap(): HTMLElement | undefined {
  return scrollWrap(resultScrollRef.value)
}

function onResultScroll(payload: { scrollTop: number; scrollLeft: number }) {
  if (!pageActive) return
  showResultBackTop.value = payload.scrollTop > 360
  // 子分类导航：滚动到底部继续拉该分类的下一页
  if (inFolder.value) {
    savedFolderScroll = payload.scrollTop
    const wrap = resultWrap()
    if (!wrap) return
    if (
      wrap.scrollHeight - payload.scrollTop - wrap.clientHeight < 120 &&
      folderHasNext.value &&
      !folderLoading.value
    ) {
      void loadFolder(folderPage.value + 1)
    }
    return
  }
  // 记录位置：KeepAlive 停用后 DOM 重新插入会丢 scrollTop
  savedResultScroll = payload.scrollTop
  const wrap = resultWrap()
  if (!wrap) return
  // 距离底部 120px 内视为到底：追加一页（本地分页，无需再请求）
  if (wrap.scrollHeight - payload.scrollTop - wrap.clientHeight < 120) {
    searchStore.loadMore()
  }
}

function onSiteScroll(payload: { scrollTop: number; scrollLeft: number }) {
  if (!pageActive) return
  savedSiteScroll = payload.scrollTop
}

/** 选中站点变化后回到结果顶部 */
watch(
  () => searchStore.selectedKey,
  () => scrollResultTop(),
)

/** 切换线路后旧结果属于上一条线路，直接回到初始态 */
watch(
  () => config.enabled,
  (next, prev) => {
    if (prev && next && next !== prev) {
      searchStore.resetResults()
      resetFolder()
    }
  },
)

/** 结果总量变化（重新搜索）时回到顶部 */
watch(
  () => searchStore.searched,
  () => scrollResultTop(),
)

/* ---------------- 条目点击：action / folder / 详情（与点播页一致） ---------------- */

/** 按钮条目动作回执 → 提示文案：解析 JSON 的 `msg`；不是 JSON 时把原文当提示（与点播页一致） */
function actionMessage(raw: string | null): string {
  const text = raw?.trim()
  if (!text) return ''
  try {
    const parsed = JSON.parse(text) as unknown
    if (typeof parsed === 'string') return parsed.trim()
    if (parsed && typeof parsed === 'object') {
      const msg = (parsed as { msg?: unknown }).msg
      if (typeof msg === 'string') return msg.trim()
    }
  } catch {
    // 不是 JSON：当作纯文本提示
  }
  return text
}

/** 执行按钮条目动作：按回执 msg 提示，随后刷新当前列表（动作可能改变列表内容） */
async function runItemAction(siteKey: string, action: string) {
  try {
    const raw = await api.runAction(siteKey, action)
    const msg = actionMessage(raw)
    if (msg) ui.notify(msg, 'warning')
    // 动作可能改变当前列表内容：子分类里刷新分类列表，搜索结果里刷新当前搜索结果
    if (inFolder.value) await loadFolder(1)
    else await searchStore.refreshCurrent(searchSites.value)
  } catch (e) {
    ui.notify('动作执行失败：' + api.formatError(e), 'error')
  }
}

/** 进入 folder / cover 子分类：用条目 id 作为分类重新拉列表 */
function enterFolder(item: VideoItem, siteKey: string) {
  folderPath.value = [
    ...folderPath.value,
    { siteKey, category: item.id, name: item.name },
  ]
  folderItems.value = []
  folderError.value = ''
  folderPage.value = 1
  folderHasNext.value = false
  folderReqSeq += 1
  scrollFolderTop()
  void loadFolder(1)
}

/** 返回上一级：出栈并重拉上一级列表；栈空即回到搜索前的搜索结果态 */
function backFolder() {
  if (!folderPath.value.length) return
  folderPath.value = folderPath.value.slice(0, -1)
  folderItems.value = []
  folderError.value = ''
  folderPage.value = 1
  folderHasNext.value = false
  folderReqSeq += 1
  if (!folderPath.value.length) {
    // 搜索结果一直保存在 search store 里：回到搜索态只恢复滚动位置，不重新请求
    void nextTick(() => {
      restoreResultScroll()
      window.setTimeout(restoreResultScroll, 80)
    })
    return
  }
  scrollFolderTop()
  void loadFolder(1)
}

/** 退出子分类导航（新搜索 / 清空 / 切站点 / 切线路时） */
function resetFolder() {
  folderPath.value = []
  folderItems.value = []
  folderError.value = ''
  folderPage.value = 1
  folderHasNext.value = false
  folderReqSeq += 1
}

/** 拉取当前子分类列表：page=1 替换，后续页按 id 去重追加 */
async function loadFolder(page = folderPage.value) {
  const current = folderCurrent.value
  if (!current) return
  const seq = ++folderReqSeq
  folderLoading.value = true
  folderError.value = ''
  try {
    const res = await api.listVideos(current.siteKey, current.category, page)
    if (seq !== folderReqSeq) return
    if (page === 1) {
      folderItems.value = res
      folderHasNext.value = res.length > 0
    } else {
      const known = new Set(folderItems.value.map((item) => item.id))
      const added = res.filter((item) => !known.has(item.id))
      folderItems.value = [...folderItems.value, ...added]
      // 后端返回空数组即末页；整页重复（源不支持翻页）也视为到底，避免滚动反复请求
      folderHasNext.value = res.length > 0 && added.length > 0
    }
    folderPage.value = page
  } catch (e) {
    if (seq !== folderReqSeq) return
    folderError.value = api.formatError(e)
    if (page === 1) folderItems.value = []
    folderHasNext.value = false
  } finally {
    if (seq === folderReqSeq) folderLoading.value = false
  }
}

/** 子分类列表回到顶部 */
function scrollFolderTop() {
  savedFolderScroll = 0
  void nextTick(() => resultScrollRef.value?.setScrollTop(0))
}

/**
 * 点击结果卡片（与点播页一致的三类语义）：
 * ① `action` 非空 → 按钮项：执行 spider 动作，不进入详情；
 * ② `tag` 为 folder / cover → 子分类导航：用条目 id 作为分类重新拉列表；
 * ③ 其余 → 进入详情。
 */
async function onSelect(item: VideoItem) {
  // 子分类列表里的条目：站点取当前层级来源站点，id 就是源站原始 id
  if (inFolder.value) {
    const current = folderCurrent.value
    if (!current) return
    if (item.action) {
      await runItemAction(current.siteKey, item.action)
      return
    }
    if (item.tag === 'folder' || item.tag === 'cover') {
      enterFolder(item, current.siteKey)
      return
    }
    void router.push({
      name: 'vod-detail',
      params: { site: current.siteKey, id: item.id },
      state: { vodCategory: folderTitle.value },
    })
    return
  }
  // 搜索结果条目：按命中项自带的 siteKey 定位站点（展示 id 带前缀，跳转用原始 id）
  const entry = visibleHits.value.find(({ groupKey, hit }, index) => {
    return `${groupKey}:${index}:${hit.id}` === item.id
  })
  if (!entry) return
  if (entry.hit.action) {
    await runItemAction(entry.groupKey, entry.hit.action)
    return
  }
  if (entry.hit.tag === 'folder' || entry.hit.tag === 'cover') {
    enterFolder(entry.hit, entry.groupKey)
    return
  }
  void router.push({
    name: 'vod-detail',
    params: { site: entry.groupKey, id: entry.hit.id },
  })
}

/** 返回点播父级首页：搜索是 /vod 的子路由，不跟随浏览器历史回到其他一级菜单 */
function goBack() {
  void router.push('/vod')
}
</script>

<template>
  <div class="search-page vbox-page-fixed">
    <!-- 顶部：紧凑模式（msearch 进入：返回 + 剧名 + 刷新）/ 常规模式（搜索框 + 历史 + 热搜） -->
    <section
      v-if="compactMode"
      class="search-top search-top-compact vbox-panel"
    >
      <el-button
        circle
        aria-label="返回上一页"
        @click="onCompactBack"
      >
        <template #icon><SolarIcon name="arrow-left" /></template>
      </el-button>
      <span class="compact-title" :title="compactTitle">{{ compactTitle }}</span>
      <!-- 搜索状态并入 header（不单独占一行）：源/已搜/超时/失败/不支持/命中 -->
      <span class="compact-status" role="status" aria-live="polite">
        <span class="search-status-main">
          搜索{{ searchStore.loading ? '中' : '完成' }} {{ searchStore.totalCount }}
        </span>
        <span class="search-status-item">源 {{ searchStatus.searchable }}</span>
        <span class="search-status-item">已搜 {{ searchStatus.done }}/{{ searchStatus.searchable }}</span>
        <span class="search-status-item" :class="{ warn: searchStatus.timeout > 0 }">
          超时 {{ searchStatus.timeout }}
        </span>
        <span class="search-status-item" :class="{ warn: searchStatus.failed > 0 }">
          失败 {{ searchStatus.failed }}
        </span>
        <span class="search-status-item">不支持 {{ searchStatus.unsupported }}</span>
        <span class="search-status-item hint">命中 {{ searchStatus.hit }} 个源</span>
      </span>
      <el-button
        circle
        class="refresh-btn"
        :loading="compactRefreshing"
        aria-label="刷新搜索结果"
        @click="onRefresh"
      >
        <template #icon>
          <SolarIcon name="refresh" :class="{ spinning: compactRefreshing }" />
        </template>
      </el-button>
    </section>
    <template v-else>
      <header class="search-page-head vbox-page-header">
        <button
          type="button"
          class="vbox-icon-btn vbox-page-header__back vbox-page-header__back--titled"
          aria-label="返回点播首页"
          title="返回"
          @click="goBack"
        >
          <SolarIcon name="arrow-left" size="16" />
          <span class="vbox-page-header__back-sep" aria-hidden="true"></span>
          <span class="vbox-page-header__name">搜索</span>
        </button>
        <div class="search-head-input">
          <SearchInput
            ref="inputRef"
            :model-value="searchStore.keyword"
            :loading="searchStore.loading"
            @update:model-value="onKeywordUpdate"
            @search="runSearch"
            @clear="onClearInput"
          />
        </div>
      </header>
      <section class="search-top">
        <HotSearch
          :items="searchStore.hotKeywords"
          :loading="searchStore.hotLoading"
          @pick="onPick"
        />
        <KeywordHistory
          :items="searchStore.history"
          @pick="onPick"
          @remove="onRemove"
          @clear="onClearHistory"
        />
      </section>
    </template>

    <!-- 结果：3/7 布局（左站点 / 右当前站点卡片） -->
    <section class="search-results">
      <!-- 左：站点列表 -->
      <aside class="site-nav vbox-panel" aria-label="搜索站点">
        <el-scrollbar
          ref="siteScrollRef"
          class="site-scroll"
          @scroll="onSiteScroll"
        >
          <button
            type="button"
            class="site-item"
            :class="{ active: searchStore.selectedKey === 'all' }"
            @click="onSelectSite('all')"
          >
            <span class="site-name">全部</span>
            <span class="site-count">{{ searchStore.totalCount }}</span>
          </button>
          <button
            v-for="group in sidebarGroups"
            :key="group.key"
            type="button"
            class="site-item"
            :class="{ active: searchStore.selectedKey === group.key }"
            :title="group.name"
            @click="onSelectSite(group.key)"
          >
            <span class="site-name">{{ group.name }}</span>
            <span class="site-kind" :title="siteKindTag(group).title">{{ siteKindTag(group).label }}</span>
            <span v-if="group.loading" class="site-loading" aria-label="搜索中" />
            <span v-else class="site-count" :class="{ zero: !group.total && !group.hits.length }">
              {{ group.total || group.hits.length }}
            </span>
          </button>
        </el-scrollbar>
      </aside>

      <!-- 右：当前站点结果 -->
      <section class="result-pane vbox-panel" aria-label="搜索结果">
        <!-- 紧凑模式顶部已显示剧名/状态，结果区不再重复一行；子分类（folder）仍保留返回上一级 -->
        <header v-if="!compactMode || inFolder" class="result-head">
          <div class="result-title">
            <!-- 子分类导航：返回上一级 + 当前分类名（与点播页 folder 语义一致） -->
            <template v-if="inFolder">
              <button type="button" class="folder-back" @click="backFolder">
                ← 返回上一级
              </button>
              <span class="result-keyword">{{ folderTitle || '子分类' }}</span>
              <span class="result-meta">
                {{ folderItems.length }} 条 · {{ folderSiteName }}
              </span>
            </template>
            <template v-else>
              <span class="result-keyword">
                搜索「{{ searchStore.lastKeyword || searchStore.keyword || '—' }}」
              </span>
              <span class="result-meta">
                {{ searchStore.selectedTotal }} 条 · {{ selectedLabel }}
                <template v-if="searchStore.selectedKey === 'all'">
                  · {{ searchStore.hitSiteCount }} 个站点命中
                </template>
              </span>
              <el-tag v-if="config.demoMode" effect="light" type="warning">演示数据</el-tag>
            </template>
          </div>
          <!-- 常规模式：仅在结果头右侧补「源/已搜/超时/失败/不支持」；
               条数与命中站数已在标题行，避免同一信息出现两次（整行单行显示） -->
          <span v-if="!compactMode" class="result-status" role="status" aria-live="polite">
            <span class="search-status-item">源 {{ searchStatus.searchable }}</span>
            <span class="search-status-item">已搜 {{ searchStatus.done }}/{{ searchStatus.searchable }}</span>
            <span class="search-status-item" :class="{ warn: searchStatus.timeout > 0 }">
              超时 {{ searchStatus.timeout }}
            </span>
            <span class="search-status-item" :class="{ warn: searchStatus.failed > 0 }">
              失败 {{ searchStatus.failed }}
            </span>
            <span class="search-status-item">不支持 {{ searchStatus.unsupported }}</span>
          </span>
          <!-- 紧凑模式顶部已有刷新按钮，结果头不再重复 -->
          <el-button
            v-if="!compactMode"
            circle
            class="refresh-btn"
            :disabled="
              inFolder
                ? folderLoading
                : !searchStore.searched || !searchStore.lastKeyword || refreshing
            "
            :aria-label="
              inFolder
                ? `刷新${folderTitle || '当前'}分类列表`
                : `刷新${selectedLabel}搜索结果`
            "
            @click="onRefresh"
          >
            <template #icon>
              <SolarIcon
                name="refresh"
                :class="{ spinning: inFolder ? folderLoading : refreshing }"
              />
            </template>
          </el-button>
        </header>

        <el-scrollbar
          ref="resultScrollRef"
          class="result-scroll"
          @scroll="onResultScroll"
        >
          <div class="result-body" :class="{ 'result-body--compact': compactMode }">
            <!-- 子分类导航（TVBox folder / cover 条目）：用条目 id 作为分类重新拉取的列表 -->
            <template v-if="inFolder">
              <ErrorState
                v-if="folderError"
                :message="folderError"
                title="加载分类列表失败"
                retry-text="重试"
                @retry="loadFolder(1)"
              />

              <!-- 首次进入该分类、仍在加载：骨架 -->
              <SkeletonGrid v-else-if="!folderItems.length && folderLoading" :count="12" />

              <EmptyState
                v-else-if="!folderItems.length"
                title="该分类暂无内容"
                desc="返回上一级，或切换到其它站点看看"
              />

              <!-- 分类条目卡片 + 滚动到底自动加载下一页 -->
              <template v-else>
                <VideoGrid :items="folderItems" :image-proxy="imageProxyBase" @select="onSelect" />
                <p class="load-more">{{ folderHint }}</p>
              </template>
            </template>

            <!-- 搜索结果态：原有三态交互保持不变 -->
            <template v-else>
              <!-- ① 全局搜索失败（如当前线路没有可搜索站点） -->
              <ErrorState
                v-if="searchStore.error"
                :message="searchStore.error"
                title="搜索失败"
                retry-text="重试"
                @retry="runSearch"
              />

              <!-- ② 已搜索：结果边到边展示，不再等所有站点一次性返回 -->
              <template v-else-if="searchStore.searched">
                <!-- 单站刷新失败 -->
                <ErrorState
                  v-if="searchStore.selectedGroup?.error && !resultItems.length"
                  :message="searchStore.selectedGroup.error"
                  title="站点搜索失败"
                  retry-text="重试"
                  @retry="onRefresh"
                />

                <!-- 还没有任何结果、仍在检索：骨架 -->
                <SkeletonGrid v-else-if="!resultItems.length && selectedPending" :count="12" />

                <!-- 搜索结束且没有结果 -->
                <EmptyState
                  v-else-if="!resultItems.length"
                  title="没有找到相关结果"
                  :desc="emptyDesc"
                  action-text="换个关键词"
                  @action="focusInput"
                />

                <!-- 结果卡片 + 滚动到底自动加载下一页 -->
                <template v-else>
                  <VideoGrid :items="resultItems" :image-proxy="imageProxyBase" @select="onSelect" />
                  <p class="load-more">{{ streamingHint }}</p>
                </template>
              </template>

              <!-- ③ 初始态 -->
              <EmptyState
                v-else
                title="输入关键词开始搜索"
                desc="默认全站点搜索：输入片名 / 演员 / 关键词，按 Enter 直接搜索；结果按站点分组展示"
              />
            </template>
          </div>
        </el-scrollbar>
      </section>
    </section>
    <button
      type="button"
      class="vbox-back-top"
      :class="{ 'is-visible': showResultBackTop }"
      :aria-hidden="!showResultBackTop"
      :tabindex="showResultBackTop ? 0 : -1"
      aria-label="返回顶部"
      title="返回顶部"
      @click="scrollResultToTop"
    >
      <SolarIcon name="alt-arrow-up" :size="18" />
    </button>
  </div>
</template>

<style scoped>

/* 保留：搜索框插槽样式 */
/* 页面固定一屏：顶部搜索区 + 下方结果区各自内部滚动（内容区外层 el-scrollbar 不再滚动） */

.search-page-head {
  flex: none;
  min-width: 0;
}

.search-head-input {
  display: flex;
  flex: 1 1 0%;
  align-items: center;
  min-width: 160px;
  margin-left: auto;
}

/* —— 顶部两张卡片：官方热搜在左、搜索历史在右；固定高度，热搜只露出 3 行 —— */
.search-top {
  display: grid;
  grid-template-columns: minmax(0, 1fr) minmax(260px, 34%);
  gap: var(--space-4);
  flex-shrink: 0;
  height: 158px;
  min-height: 0;
}

.hot-panel {
  min-width: 0;
  min-height: 0;
}

/* —— 紧凑模式顶部：与详情页头部一致（返回 / 剧名 / 刷新），高度远小于常规搜索区 —— */
.search-top-compact {
  display: flex;
  align-items: center;
  gap: var(--space-3);
  height: 56px;
  min-height: 56px;
  padding: 8px 12px;
  box-sizing: border-box;
}

.compact-status {
  display: flex;
  flex: 1;
  flex-wrap: nowrap;
  align-items: center;
  gap: var(--space-3);
  min-width: 0;
  overflow: hidden;
  font-size: 12px;
  color: var(--text-muted);
  white-space: nowrap;
}

.compact-title {
  flex: 0 0 auto;
  max-width: 40%;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 18px;
  font-weight: 600;
}

/* —— 顶部状态条（源/已搜/超时/失败/不支持） —— */
.search-status {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: var(--space-3);
  flex-shrink: 0;
  padding: 8px 14px;
  font-size: 12px;
  color: var(--text-muted, #9aa3af);
  line-height: 1.4;
}

.search-status-main {
  font-weight: 600;
  color: var(--text);
}

.search-status-item {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  white-space: nowrap;
}

.search-status-item.warn {
  color: #e0a458;
}

.search-status-item.hint {
  margin-left: auto;
  opacity: 0.85;
}

/* —— 侧栏类型标识（JAR/CMS/PY/JSON/T*）：与数量同款小字，不抢站点名 —— */
.site-kind {
  flex-shrink: 0;
  min-width: 0;
  padding: 0 2px;
  background: none;
  color: var(--text-faint);
  font-size: 10.5px;
  font-weight: 500;
  letter-spacing: 0.02em;
  line-height: 18px;
  text-align: right;
  font-variant-numeric: tabular-nums;
}

.site-item:hover .site-kind {
  color: var(--text-muted);
}

.site-item.active .site-kind {
  color: var(--accent);
  opacity: 0.72;
}

/* —— 结果 3/7 布局 —— */
.search-results {
  display: grid;
  grid-template-columns: minmax(180px, 3fr) 7fr;
  gap: var(--space-4);
  flex: 1;
  min-height: 0;
}

.vbox-panel {
  min-height: 0;
}

/* 左：站点列表（内边距跟 .vbox-panel 一致，12px） */
.site-nav {
  display: flex;
  flex-direction: column;
  min-width: 0;
}

.site-scroll {
  flex: 1;
  min-height: 0;
}

.site-item {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--space-2);
  width: 100%;
  min-width: 0;
  margin: 0;
  padding: 7px var(--space-2);
  border: 0;
  border-radius: var(--radius-md);
  background: transparent;
  color: var(--text-regular);
  font: inherit;
  font-size: 13px;
  text-align: left;
  cursor: pointer;
}

.site-item:hover {
  background-color: var(--fill-1);
  color: var(--text);
}

.site-item.active {
  background-color: var(--surface-inset);
  color: var(--accent);
  font-weight: 600;
}

.site-name {
  flex: 1 1 auto;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.site-count {
  flex-shrink: 0;
  min-width: 22px;
  padding: 0 5px;
  border-radius: var(--radius-pill);
  background: var(--surface-3);
  color: var(--text-muted);
  font-size: 11px;
  line-height: 18px;
  text-align: center;
  font-variant-numeric: tabular-nums;
}

.site-item.active .site-count {
  background: var(--accent-weak-hover);
  color: var(--accent);
}

.site-count.zero {
  opacity: 0.55;
}

/* 单站检索中：静态浅色轨道 + 旋转的高亮弧（手绘圆环观感）。
   高亮弧不再用 border-top-color 旋转——小尺寸边框每帧重新栅格化，转起来会「一甩一甩」、
   不是正圆；这里用锥形渐变画 90° 弧、径向 mask 裁成 2px 圆环，旋转时是整块图层，边缘稳定。 */
.site-loading {
  position: relative;
  flex-shrink: 0;
  box-sizing: border-box;
  width: 18px;
  height: 18px;
  border: 2px solid var(--accent-weak-hover);
  border-radius: 50%;
}

.site-loading::after {
  content: '';
  position: absolute;
  inset: -2px;
  border-radius: 50%;
  background: conic-gradient(
    from 315deg,
    var(--accent) 0deg 90deg,
    transparent 90deg 360deg
  );
  -webkit-mask: radial-gradient(
    farthest-side,
    transparent calc(100% - 2px),
    #000 calc(100% - 2px)
  );
  mask: radial-gradient(
    farthest-side,
    transparent calc(100% - 2px),
    #000 calc(100% - 2px)
  );
  animation: spin 0.8s linear infinite;
}

/* 右：结果面板 */
.result-pane {
  display: flex;
  flex-direction: column;
  min-width: 0;
  overflow: hidden;
}

.result-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--space-2);
  flex-shrink: 0;
}

.result-title {
  display: flex;
  align-items: center;
  flex-wrap: nowrap;
  gap: var(--space-2);
  min-width: 0;
  overflow: hidden;
}

.result-keyword {
  font-size: 14px;
  font-weight: 600;
  color: var(--text);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  max-width: 100%;
}

.result-meta {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 12px;
  line-height: 1;
  color: var(--text-muted);
}
.result-status {
  display: flex;
  flex-wrap: nowrap;
  align-items: center;
  justify-content: flex-end;
  gap: var(--space-2);
  margin-left: auto;
  min-width: 0;
  overflow: hidden;
  font-size: 12px;
  color: var(--text-muted);
  white-space: nowrap;
}

/* 子分类返回上一级（与点播页 folder-bar 的返回入口同款） */
.folder-back {
  flex-shrink: 0;
  height: 30px;
  padding: 0 12px;
  border: 0;
  border-radius: var(--radius-pill);
  background: var(--fill-1);
  color: var(--text);
  font: inherit;
  font-size: 13px;
  cursor: pointer;
  transition: var(--transition-color);
}

.folder-back:hover {
  color: var(--accent);
}

.refresh-btn {
  flex-shrink: 0;
}

.result-scroll {
  flex: 1;
  min-height: 0;
}

.result-body {
  padding: var(--space-3) 0;
  padding-bottom: 0;
}

/* 紧凑模式顶部已是 56px 的返回/剧名/刷新条，结果区不再留上边距；常规模式保留 */
.result-body--compact {
  padding-top: 0;
}

.load-more {
  margin: var(--space-3) 0 0;
  color: var(--text-faint);
  font-size: 12px;
  text-align: center;
}

.spinning {
  animation: spin 0.8s linear infinite;
}

@keyframes spin {
  to {
    transform: rotate(360deg);
  }
}

@media (prefers-reduced-motion: reduce) {
  .spinning,
  .site-loading::after {
    animation: none;
  }
}
</style>
