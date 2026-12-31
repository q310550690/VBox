<!-- 插件中心内容页：插件市场 + 已安装管理 + 主侧边栏插件排序/固定/隐藏 + 仓库/开发者/文档入口 -->
<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { ElMessageBox } from 'element-plus'
import * as api from '@/api'
import EmptyState from '@/components/EmptyState.vue'
import HintBar from '@/components/HintBar.vue'
import PageHead from '@/components/PageHead.vue'
import PageScroll from '@/components/PageScroll.vue'
import SolarIcon from '@/components/SolarIcon.vue'
import StatusTabs from '@/components/StatusTabs.vue'
import { solarIcons, type SolarIconName } from '@/icons/solar'
import { proxyImage } from '@/utils/image'
import { usePointerReorder } from '@/utils/pointerReorder'
import { useUiStore } from '@/store/ui'
import { usePluginsStore, type PluginCenterView, type PluginNavEntry } from '@/store/plugins'
import type { PluginNavManagedEntry } from '@/store/pluginNav'
import type {
  AppPluginInfo,
  AppPluginOverview,
  AppPluginPreview,
  AppPluginRepoEntry,
  AppPluginRepoOverview,
  AppPluginRepoPlugin,
  AppPluginRepoVersion,
  AppPluginRating,
  ExtDevSessionInfo,
  AppPluginNav,
  PluginProxyMode,
} from '@/types'
const PERMISSION_LABELS: Record<string, string> = {
  net: '网络访问',
  media: '媒体',
  player: '播放控制',
  download: '下载',
  filters: '滤镜',
  storage: '本地存储',
  auth: '账号登录',
  files: '本地文件',
  library: '收藏与历史',
}

const PLUGIN_PROXY_MODES: Array<{ value: PluginProxyMode; label: string; desc: string }> = [
  { value: 'global', label: '跟随全局', desc: '使用设置页「网络代理」中的全局出网模式' },
  { value: 'direct', label: '直连', desc: '该插件的所有请求直接连接，不使用代理' },
  { value: 'system', label: '系统代理', desc: '该插件跟随系统 / 环境变量代理，未检测到时直连' },
  { value: 'custom', label: '自定义代理', desc: '该插件单独使用指定的 HTTP(S) 代理服务器' },
]

function proxyModeDesc(mode: PluginProxyMode): string {
  return PLUGIN_PROXY_MODES.find((item) => item.value === mode)?.desc ?? ''
}

const CATEGORY_ORDER = ['影音娱乐', '工具效率', '开发工具', '其他']
/** 与宿主 src-tauri/src/plugin_sdk.js 的 ui.kitVersion 保持一致 */
const UI_KIT_VERSION = '1.3.0'

const PAGE_TABS: Array<{ value: PluginCenterView; label: string }> = [
  { value: 'all', label: '全部插件' },
  { value: 'installed', label: '已安装' },
  { value: 'updates', label: '可更新' },
]

interface MarketItem {
  id: string
  name: string
  summary: string
  icon: string | null
  homepage: string | null
  categories: string[]
  author: string
  license: string
  latest: AppPluginRepoVersion | null
  installed: AppPluginInfo | null
  repoEntry: AppPluginRepoPlugin | null
  official: boolean
  source: string
  hidden: boolean
  updateAvailable: boolean
  permissions: string[]
  net: string[]
  rating: AppPluginRating
}

const ui = useUiStore()
const router = useRouter()
const route = useRoute()
const plugins = usePluginsStore()

const overview = ref<AppPluginOverview>({
  root: '',
  dataRoot: '',
  sdkVersion: '',
  disabled: false,
  lastError: '',
  showR18: false,
  plugins: [],
})
const loading = ref(true)
const busy = ref('')
const repoOverview = ref<AppPluginRepoOverview | null>(plugins.repoOverview)
const repoLoading = ref(false)
const repoError = ref('')
const repoBusy = ref('')
const devSessions = ref<ExtDevSessionInfo[]>([])
const devBusy = ref('')
const devError = ref('')
const imageProxyBase = ref<string | null>(null)
const ratingDialogOpen = ref(false)
const showR18Busy = ref(false)
const legalDialogOpen = ref(false)

function viewFromQuery(raw: unknown): PluginCenterView {
  const value = typeof raw === 'string' ? raw.trim() : ''
  if (
    value === 'all' ||
    value === 'installed' ||
    value === 'updates' ||
    value === 'sidebar' ||
    value === 'repos' ||
    value === 'developer'
  ) {
    return value
  }
  return 'all'
}

const activeView = ref<PluginCenterView>(viewFromQuery(route.query.view))
const selectedCategory = ref('all')
const searchQuery = ref('')
const expandedId = ref('')

interface PluginSettingsTarget {
  kind: 'installed' | 'dev'
  key: string
  name: string
  version: string
  permissions: string[]
}

const settingsOpen = ref(false)
const settingsBusy = ref(false)
const settingsTarget = ref<PluginSettingsTarget | null>(null)
const settingsProxyMode = ref<PluginProxyMode>('global')
const settingsCustomProxy = ref('')
const settingsDisabledPermissions = ref<string[]>([])

const settingsTargetTitle = computed(() => {
  const target = settingsTarget.value
  if (!target) return ''
  return target.version ? `${target.name} · v${target.version}` : target.name
})

const settingsPermissionEnabledCount = computed(() => {
  const target = settingsTarget.value
  if (!target) return 0
  return Math.max(0, target.permissions.length - settingsDisabledPermissions.value.length)
})

const ratingButtonTitle = computed(() =>
  overview.value.showR18
    ? '插件分级设置（R18 插件已显示）'
    : '插件分级设置（R18 插件已隐藏）',
)

const visibleDevSessions = computed(() =>
  devSessions.value.filter((dev) => isPluginVisible(dev.rating)),
)

function isR18Plugin(rating: AppPluginRating | null | undefined): boolean {
  return rating === 'R18'
}

function isPluginVisible(rating: AppPluginRating | null | undefined): boolean {
  return !isR18Plugin(rating) || overview.value.showR18
}

function visibleRepoPlugins(repo: AppPluginRepoEntry): AppPluginRepoPlugin[] {
  return repo.plugins.filter((item) => isPluginVisible(item.latest?.rating))
}

function openRatingDialog() {
  if (showR18Busy.value) return
  ratingDialogOpen.value = true
}

function requestShowR18Change(show: boolean) {
  if (showR18Busy.value) return
  if (show) {
    legalDialogOpen.value = true
    return
  }
  void toggleShowR18(false)
}

function cancelLegalShowR18() {
  if (showR18Busy.value) return
  legalDialogOpen.value = false
}

async function confirmLegalShowR18() {
  if (showR18Busy.value) return
  legalDialogOpen.value = false
  await toggleShowR18(true)
}

async function toggleShowR18(show: boolean) {
  if (showR18Busy.value) return
  showR18Busy.value = true
  try {
    const next = await api.appPluginSetShowR18(show)
    overview.value = next
    plugins.setInstalled(next.plugins)
    plugins.setShowR18(next.showR18)
    await loadDev()
    ui.notify(show ? '已开启显示 R18 插件' : '已隐藏 R18 插件', 'success')
  } catch (error) {
    ui.notify('切换分级设置失败：' + api.formatError(error), 'error')
  } finally {
    showR18Busy.value = false
  }
}

function proxyModeLabel(mode: PluginProxyMode | undefined): string {
  return PLUGIN_PROXY_MODES.find((item) => item.value === mode)?.label ?? '跟随全局'
}

function openInstalledSettings(plugin: AppPluginInfo) {
  settingsTarget.value = {
    kind: 'installed',
    key: plugin.id,
    name: plugin.name,
    version: plugin.version,
    permissions: plugin.permissions,
  }
  settingsProxyMode.value = plugin.proxyMode ?? 'global'
  settingsCustomProxy.value = plugin.customProxy ?? ''
  const disabled = new Set(
    (plugin.disabledPermissions ?? []).filter((item) => plugin.permissions.includes(item)),
  )
  settingsDisabledPermissions.value = Array.from(disabled)
  settingsOpen.value = true
}

function openDevSettings(dev: ExtDevSessionInfo) {
  settingsTarget.value = {
    kind: 'dev',
    key: dev.key,
    name: dev.name || dev.pluginId || '开发插件',
    version: dev.version,
    permissions: dev.permissions,
  }
  settingsProxyMode.value = dev.proxyMode ?? 'global'
  settingsCustomProxy.value = dev.customProxy ?? ''
  const disabled = new Set(
    (dev.disabledPermissions ?? []).filter((item) => dev.permissions.includes(item)),
  )
  settingsDisabledPermissions.value = Array.from(disabled)
  settingsOpen.value = true
}

function toggleSettingsPermission(permission: string, enabled: boolean) {
  const disabled = new Set(settingsDisabledPermissions.value)
  if (enabled) disabled.delete(permission)
  else disabled.add(permission)
  settingsDisabledPermissions.value = Array.from(disabled)
}

async function confirmPluginSettings() {
  if (settingsBusy.value) return
  const target = settingsTarget.value
  if (!target) return
  const mode = settingsProxyMode.value
  const custom = settingsCustomProxy.value.trim()
  if (mode === 'custom' && !custom) {
    ui.notify('请填写自定义代理地址，例如 http://127.0.0.1:7890', 'warning')
    return
  }
  settingsBusy.value = true
  try {
    if (target.kind === 'installed') {
      const next = await api.appPluginSetSettings(
        target.key,
        mode,
        custom,
        settingsDisabledPermissions.value,
      )
      overview.value = next
      plugins.setInstalled(next.plugins)
    } else {
      const updated = await api.appPluginDevSetSettings(
        target.key,
        mode,
        custom,
        settingsDisabledPermissions.value,
      )
      const next = devSessions.value.map((item) => (item.key === updated.key ? updated : item))
      devSessions.value = next
      plugins.setDev(next)
    }
    settingsOpen.value = false
    ui.notify(`已保存「${target.name}」的插件设置`, 'success')
  } catch (error) {
    ui.notify('保存插件设置失败：' + api.formatError(error), 'error')
  } finally {
    settingsBusy.value = false
  }
}

const preview = ref<AppPluginPreview | null>(null)
const previewOpen = ref(false)
const remoteOpen = ref(false)
const remoteUrl = ref('')
const remoteSha = ref('')
const remoteBusy = ref(false)
const repoDialogOpen = ref(false)
const repoUrlInput = ref('')
const repoAddBusy = ref(false)
const devDialogOpen = ref(false)
const devDialogMode = ref<'add' | 'edit'>('add')
const devDialogKey = ref('')
const devDialogPath = ref('')
const devDialogServer = ref('')
const devDialogBusy = ref(false)

const sidebarListRef = ref<HTMLElement | null>(null)
const {
  draggingKey: navDraggingKey,
  dropTarget: navDropTarget,
  onPointerDown: onNavPointerDown,
} = usePointerReorder({
  getContainer: () => sidebarListRef.value,
  rowSelector: '[data-nav-sort-key]',
  rowKeyAttribute: 'data-nav-sort-key',
  ignoreSelector: 'button, a, input, .el-switch',
  onReorder: (source, target, after) => plugins.moveNavEntry(source, target, after),
})

function iconSrc(icon: string | null | undefined): string {
  return proxyImage(icon, imageProxyBase.value)
}

function permissionLabel(permission: string): string {
  return PERMISSION_LABELS[permission] ?? permission
}

function sourceText(source: string): string {
  if (!source || source === 'local') return '本地插件包'
  return source
}

function formatSize(bytes: number | null | undefined): string {
  if (bytes == null || !Number.isFinite(bytes) || bytes <= 0) return ''
  if (bytes < 1024) return `${bytes} B`
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`
}

function navText(nav: AppPluginNav[]): string {
  if (!nav.length) return '未声明'
  return nav.map((item) => `${item.title}（${item.page}）`).join('、')
}

function inferCategories(input: {
  categories?: string[]
  name?: string
  summary?: string
  description?: string
  id?: string
  permissions?: string[]
}): string[] {
  const explicit = (input.categories ?? []).map((item) => item.trim()).filter(Boolean)
  if (explicit.length) return explicit
  const text = [
    input.name ?? '',
    input.summary ?? input.description ?? '',
    input.id ?? '',
    (input.permissions ?? []).join(' '),
  ].join(' ')
  if (/红果|抖音|短剧|影视|视频|播放|音乐|动漫|漫画|番剧|电影|电视剧/.test(text)) {
    return ['影音娱乐']
  }
  if (/开发|调试|能力演示|hello|代码|sdk|接口|示例/i.test(text)) {
    return ['开发工具']
  }
  if (/下载|工具|搜索|网络|文件|效率|管理/.test(text)) {
    return ['工具效率']
  }
  return ['其他']
}

const installedById = computed<Map<string, AppPluginInfo>>(
  () => new Map(overview.value.plugins.map((plugin) => [plugin.id, plugin])),
)

function buildRepoCard(
  entry: AppPluginRepoPlugin,
  installedOverride?: AppPluginInfo | null,
): MarketItem {
  const installed = installedOverride ?? installedById.value.get(entry.id) ?? null
  const latest = entry.latest
  return {
    id: entry.id,
    name: entry.name || installed?.name || entry.id,
    summary: entry.summary || installed?.description || '',
    icon: entry.icon || installed?.icon || null,
    homepage: entry.homepage || installed?.homepage || null,
    categories: inferCategories({
      categories: entry.categories,
      name: entry.name || installed?.name,
      summary: entry.summary || installed?.description,
      id: entry.id,
      permissions: latest?.permissions ?? installed?.permissions,
    }),
    author: installed?.author || '',
    license: installed?.license || '',
    latest,
    installed,
    repoEntry: entry,
    official: entry.official,
    source: entry.source,
    hidden: entry.hidden,
    updateAvailable: entry.updateAvailable,
    permissions: latest?.permissions ?? installed?.permissions ?? [],
    net: latest?.net ?? installed?.net ?? [],
    rating: installed?.rating ?? latest?.rating ?? 'G',
  }
}

function buildInstalledOnlyCard(plugin: AppPluginInfo): MarketItem {
  return {
    id: plugin.id,
    name: plugin.name || plugin.id,
    summary: plugin.description || '',
    icon: plugin.icon,
    homepage: plugin.homepage || null,
    categories: inferCategories({
      name: plugin.name,
      description: plugin.description,
      id: plugin.id,
      permissions: plugin.permissions,
    }),
    author: plugin.author || '',
    license: plugin.license || '',
    latest: null,
    installed: plugin,
    repoEntry: null,
    official: false,
    source: plugin.source,
    hidden: false,
    updateAvailable: false,
    permissions: plugin.permissions,
    net: plugin.net,
    rating: plugin.rating,
  }
}

const allRepoEntries = computed<Array<{ repo: AppPluginRepoEntry; entry: AppPluginRepoPlugin }>>(() => {
  const out: Array<{ repo: AppPluginRepoEntry; entry: AppPluginRepoPlugin }> = []
  for (const repo of repoOverview.value?.repos ?? []) {
    for (const entry of repo.plugins) out.push({ repo, entry })
  }
  return out
})

const repoCards = computed<MarketItem[]>(() => {
  const seen = new Set<string>()
  const rows: MarketItem[] = []
  for (const { entry } of allRepoEntries.value) {
    if (seen.has(entry.id)) continue
    seen.add(entry.id)
    rows.push(buildRepoCard(entry))
  }
  return rows
})

const repoCardById = computed<Map<string, MarketItem>>(
  () => new Map(repoCards.value.map((item) => [item.id, item])),
)

const repoIdSet = computed(() => new Set(repoCards.value.map((item) => item.id)))

const marketCards = computed<MarketItem[]>(() =>
  repoCards.value.filter((item) => !item.hidden && isPluginVisible(item.rating)),
)

const extraInstalledCards = computed<MarketItem[]>(() =>
  overview.value.plugins
    .filter((plugin) => !repoIdSet.value.has(plugin.id) && isPluginVisible(plugin.rating))
    .map((plugin) => buildInstalledOnlyCard(plugin)),
)

const allMarketItems = computed<MarketItem[]>(() => [
  ...marketCards.value,
  ...extraInstalledCards.value,
])

const visibleInstalledPlugins = computed(() =>
  overview.value.plugins.filter((plugin) => isPluginVisible(plugin.rating)),
)

const installedItems = computed<MarketItem[]>(() =>
  visibleInstalledPlugins.value.map(
    (plugin) => repoCardById.value.get(plugin.id) ?? buildInstalledOnlyCard(plugin),
  ),
)

const hiddenRepoItems = computed<MarketItem[]>(() =>
  repoCards.value.filter((item) => item.hidden && isPluginVisible(item.rating)),
)

const updatableItems = computed<MarketItem[]>(() =>
  installedItems.value.filter((item) => item.updateAvailable),
)

const categoryOptions = computed<Array<{ name: string; count: number }>>(() => {
  const counts = new Map<string, number>()
  for (const item of allMarketItems.value) {
    for (const category of item.categories) {
      counts.set(category, (counts.get(category) ?? 0) + 1)
    }
  }
  return Array.from(counts.entries())
    .map(([name, count]) => ({ name, count }))
    .sort((left, right) => {
      const li = CATEGORY_ORDER.indexOf(left.name)
      const ri = CATEGORY_ORDER.indexOf(right.name)
      if (li >= 0 && ri >= 0) return li - ri
      if (li >= 0) return -1
      if (ri >= 0) return 1
      return left.name.localeCompare(right.name)
    })
})

const selectedCategoryLabel = computed(() => {
  if (selectedCategory.value === 'all') {
    return categoryOptions.value.length ? '全部分类' : '暂无分类'
  }
  return selectedCategory.value
})

const filteredItems = computed<MarketItem[]>(() => {
  let list: MarketItem[]
  if (activeView.value === 'all') {
    list = allMarketItems.value
  } else if (activeView.value === 'installed') {
    list = installedItems.value
  } else if (activeView.value === 'updates') {
    list = updatableItems.value
  } else {
    list = []
  }
  if (selectedCategory.value !== 'all') {
    list = list.filter((item) => item.categories.includes(selectedCategory.value))
  }
  const query = searchQuery.value.trim().toLowerCase()
  if (!query) return list
  return list.filter((item) =>
    [item.name, item.summary, item.id, item.author, item.categories.join(' ')]
      .join(' ')
      .toLowerCase()
      .includes(query),
  )
})

const emptyTitle = computed(() => {
  if (searchQuery.value.trim() || selectedCategory.value !== 'all') return '没有找到匹配的插件'
  if (activeView.value === 'updates') return '所有插件都是最新版本'
  if (activeView.value === 'installed') return '还没有安装任何插件'
  return '暂无可用插件'
})

const emptyDesc = computed(() => {
  if (searchQuery.value.trim() || selectedCategory.value !== 'all') {
    return '换个关键词或分类试试，或切换到「全部插件」查看。'
  }
  if (activeView.value === 'updates') return '插件仓库有新版本时会自动提示，也可手动刷新插件列表。'
  if (activeView.value === 'installed')
    return '前往「全部插件」安装喜欢的插件，安装后会自动出现在左侧边栏。'
  return '可以刷新插件仓库，或通过右上角「本地安装 / 网络安装」导入插件包。'
})

const initialLoading = computed(
  () => (loading.value || repoLoading.value) && !repoOverview.value && !overview.value.plugins.length,
)

const refreshing = computed(() => loading.value || repoLoading.value)

const isAnyBusy = computed(() => !!busy.value || !!repoBusy.value || repoLoading.value)

const managedNavEntries = computed<PluginNavManagedEntry<PluginNavEntry>[]>(
  () => plugins.managedNavEntries,
)

const hasNavCustom = computed(
  () => plugins.navOrder.length > 0 || plugins.navHidden.length > 0 || plugins.navPinned.length > 0,
)

const hiddenNavCount = computed(() => plugins.navHidden.length)

const canAddRepo = computed(
  () => /^https:\/\//i.test(repoUrlInput.value.trim()) && !repoAddBusy.value,
)

const canRemoteSubmit = computed(
  () => /^https:\/\//i.test(remoteUrl.value.trim()) && !remoteBusy.value,
)

const devDialogTitle = computed(() =>
  devDialogMode.value === 'add' ? '添加开发插件' : '开发服务器地址',
)

function splitDevPathLines(raw: string): string[] {
  const out: string[] = []
  const seen = new Set<string>()
  for (const line of raw.split(/\r?\n/)) {
    const value = line.trim()
    if (!value || seen.has(value)) continue
    seen.add(value)
    out.push(value)
  }
  return out
}

const devDialogPathList = computed(() => {
  if (devDialogMode.value === 'edit') {
    return devDialogPath.value.trim() ? [devDialogPath.value.trim()] : []
  }
  return splitDevPathLines(devDialogPath.value)
})

const canSubmitDevDialog = computed(
  () =>
    !devDialogBusy.value &&
    (devDialogMode.value === 'edit' || devDialogPathList.value.length > 0),
)

const previewPrimaryText = computed(() => {
  const current = preview.value
  if (!current) return '确认安装'
  if (!current.isUpdate) return '确认安装'
  return current.isDowngrade ? '降级安装' : '确认更新'
})

function isNewPermission(permission: string): boolean {
  return !!preview.value?.isUpdate && preview.value.addedPermissions.includes(permission)
}

function isNewNet(host: string): boolean {
  return !!preview.value?.isUpdate && preview.value.addedNet.includes(host)
}

function repoInstallKey(entry: AppPluginRepoPlugin): string {
  return `install:${entry.source}:${entry.id}`
}

function isItemDownloading(item: MarketItem): boolean {
  return !!item.repoEntry && repoBusy.value === repoInstallKey(item.repoEntry)
}

function isItemDisabled(item: MarketItem): boolean {
  if (!item.repoEntry || !item.latest) return true
  if (!!busy.value) return true
  if (repoBusy.value && !isItemDownloading(item)) return true
  return repoLoading.value
}

function setView(view: string | PluginCenterView) {
  if (
    view === 'all' ||
    view === 'installed' ||
    view === 'updates' ||
    view === 'sidebar' ||
    view === 'repos' ||
    view === 'developer'
  ) {
    activeView.value = view
  }
  searchQuery.value = ''
  expandedId.value = ''
}

async function openDocsWindow() {
  if (!api.isTauri) {
    void router.push({ name: 'plugin-docs-window' })
    return
  }
  try {
    await api.openPluginDocsWindow()
  } catch (error) {
    ui.notify('打开开发文档窗口失败：' + api.formatError(error), 'error')
  }
}

function navIcon(entry: { icon: string | null }): SolarIconName {
  return entry.icon && entry.icon in solarIcons ? (entry.icon as SolarIconName) : 'box'
}

function toggleExpanded(id: string) {
  expandedId.value = expandedId.value === id ? '' : id
}

async function loadOverview() {
  loading.value = true
  try {
    const next = await api.appPluginOverview()
    overview.value = next
    plugins.setInstalled(next.plugins)
    plugins.setShowR18(next.showR18)
  } catch (error) {
    ui.notify('读取插件列表失败：' + api.formatError(error), 'error')
  } finally {
    loading.value = false
  }
}

async function loadDev() {
  devError.value = ''
  try {
    const list = await api.appPluginDevOverview()
    devSessions.value = list
    plugins.setDev(list)
  } catch (error) {
    devSessions.value = []
    devError.value = api.formatError(error)
  }
}

async function loadRepos(manual = false) {
  if (repoLoading.value) return
  repoLoading.value = true
  repoError.value = ''
  try {
    const next = await api.appPluginRepoRefresh()
    repoOverview.value = next
    plugins.setRepoOverview(next)
    if (manual) ui.notify('插件列表已刷新', 'success')
  } catch (error) {
    repoError.value = api.formatError(error)
    if (manual) ui.notify('刷新插件列表失败：' + repoError.value, 'error')
  } finally {
    repoLoading.value = false
  }
}

async function refreshAll() {
  if (refreshing.value || busy.value || repoBusy.value) return
  await Promise.all([loadOverview(), loadDev(), loadRepos(true)])
}

async function installFromRepo(entry: AppPluginRepoPlugin) {
  const latest = entry.latest
  if (!latest || busy.value || repoBusy.value) return
  repoBusy.value = repoInstallKey(entry)
  try {
    const result = await api.appPluginDownload(latest.download, latest.sha256)
    preview.value = result
    previewOpen.value = true
  } catch (error) {
    ui.notify('从插件仓库下载失败：' + api.formatError(error), 'error')
  } finally {
    repoBusy.value = ''
  }
}

function installItem(item: MarketItem) {
  if (!item.repoEntry) return
  void installFromRepo(item.repoEntry)
}

function launchPlugin(plugin: AppPluginInfo) {
  if (!isPluginVisible(plugin.rating)) {
    ui.notify(`「${plugin.name}」为 R18 插件，请先开启「显示 R18 插件」`, 'warning')
    openRatingDialog()
    return
  }
  if (!plugin.enabled) {
    ui.notify('插件已停用，请先在「已安装」中启用', 'warning')
    return
  }
  const page = plugin.nav[0]?.page
  void router.push({
    name: 'plugin',
    params: { key: plugin.id, ...(page ? { page } : {}) },
  })
}

function launchDev(dev: ExtDevSessionInfo) {
  if (!isPluginVisible(dev.rating)) {
    ui.notify(`「${dev.name || '开发插件'}」为 R18 插件，请先开启「显示 R18 插件」`, 'warning')
    openRatingDialog()
    return
  }
  if (!dev.enabled || !dev.available) return
  const page = dev.contributes.nav[0]?.page
  void router.push({
    name: 'plugin',
    params: { key: dev.key, ...(page ? { page } : {}) },
  })
}

async function togglePlugin(plugin: AppPluginInfo, enabled: boolean) {
  if (busy.value) return
  if (enabled && !isPluginVisible(plugin.rating)) {
    ui.notify(`「${plugin.name}」为 R18 插件，请先开启「显示 R18 插件」`, 'warning')
    openRatingDialog()
    return
  }
  busy.value = `toggle:${plugin.id}`
  try {
    const next = await api.appPluginSetEnabled(plugin.id, enabled)
    overview.value = next
    plugins.setInstalled(next.plugins)
    ui.notify(enabled ? `已启用「${plugin.name}」` : `已停用「${plugin.name}」`, 'success')
  } catch (error) {
    ui.notify('操作失败：' + api.formatError(error), 'error')
  } finally {
    busy.value = ''
  }
}

async function uninstall(plugin: AppPluginInfo) {
  if (busy.value) return
  try {
    await ElMessageBox.confirm(
      `卸载「${plugin.name}」将删除插件程序和它的本地数据（含 Cookie / 存储），且无法恢复。`,
      '卸载插件',
      {
        type: 'warning',
        confirmButtonText: '卸载',
        cancelButtonText: '取消',
        confirmButtonClass: 'el-button--danger',
      },
    )
  } catch {
    return
  }
  busy.value = `remove:${plugin.id}`
  try {
    const next = await api.appPluginUninstall(plugin.id)
    overview.value = next
    plugins.setInstalled(next.plugins)
    plugins.forgetPluginNav(plugin.id)
    expandedId.value = expandedId.value === plugin.id ? '' : expandedId.value
    ui.notify(`已卸载「${plugin.name}」`, 'success')
    if (route.name === 'plugin' && String(route.params.key ?? '') === plugin.id) {
      void router.push('/vod')
    }
    await loadRepos()
  } catch (error) {
    ui.notify('卸载失败：' + api.formatError(error), 'error')
  } finally {
    busy.value = ''
  }
}

async function openLocalInstall() {
  if (busy.value) return
  busy.value = 'pick'
  try {
    const result = await api.appPluginPickPackage()
    if (result) {
      preview.value = result
      previewOpen.value = true
    }
  } catch (error) {
    ui.notify('导入插件包失败：' + api.formatError(error), 'error')
  } finally {
    busy.value = ''
  }
}

function openRemoteInstall() {
  if (busy.value) return
  remoteUrl.value = ''
  remoteSha.value = ''
  remoteOpen.value = true
}

async function submitRemoteInstall() {
  if (!canRemoteSubmit.value) return
  const url = remoteUrl.value.trim()
  const sha = remoteSha.value.trim()
  if (sha && !/^[0-9a-f]{64}$/i.test(sha)) {
    ui.notify('SHA-256 应为 64 位十六进制字符串', 'warning')
    return
  }
  remoteBusy.value = true
  try {
    const result = await api.appPluginDownload(url, sha || undefined)
    remoteOpen.value = false
    preview.value = result
    previewOpen.value = true
  } catch (error) {
    ui.notify('下载插件包失败：' + api.formatError(error), 'error')
  } finally {
    remoteBusy.value = false
  }
}

function openRepoDialog() {
  if (isAnyBusy.value) return
  repoUrlInput.value = ''
  repoDialogOpen.value = true
}

async function submitRepoAdd() {
  if (!canAddRepo.value) return
  repoAddBusy.value = true
  try {
    await api.appPluginRepoAdd(repoUrlInput.value.trim())
    repoDialogOpen.value = false
    ui.notify('已添加插件仓库', 'success')
    await loadRepos()
  } catch (error) {
    ui.notify('添加插件仓库失败：' + api.formatError(error), 'error')
  } finally {
    repoAddBusy.value = false
  }
}

async function removeRepo(repo: AppPluginRepoEntry) {
  if (isAnyBusy.value) return
  try {
    await ElMessageBox.confirm(
      `移除插件仓库「${repo.url}」只影响列表显示，不会卸载已安装的插件。`,
      '移除插件仓库',
      {
        type: 'warning',
        confirmButtonText: '移除',
        cancelButtonText: '取消',
      },
    )
  } catch {
    return
  }
  repoBusy.value = `remove:${repo.url}`
  try {
    await api.appPluginRepoRemove(repo.url)
    ui.notify('已移除插件仓库', 'success')
    await loadRepos()
  } catch (error) {
    ui.notify('移除插件仓库失败：' + api.formatError(error), 'error')
  } finally {
    repoBusy.value = ''
  }
}

async function confirmInstall() {
  const current = preview.value
  if (!current || busy.value) return
  busy.value = 'commit'
  try {
    const wasInstalled = installedById.value.has(current.id)
    const next = await api.appPluginCommit(current.token)
    overview.value = next
    plugins.setInstalled(next.plugins)
    previewOpen.value = false
    preview.value = null
    if (!wasInstalled) {
      plugins.showPluginNav(current.id)
      if (!isPluginVisible(current.rating)) {
        ui.notify(`已安装「${current.name}」，开启「显示 R18 插件」后才会显示`, 'warning')
      } else {
        ui.notify(`已安装「${current.name}」，已添加到侧边栏`, 'success')
      }
    } else if (!isPluginVisible(current.rating)) {
      ui.notify(`已更新「${current.name}」，开启「显示 R18 插件」后才会显示`, 'warning')
    } else {
      ui.notify(`已更新「${current.name}」`, 'success')
    }
    await loadRepos()
  } catch (error) {
    ui.notify('安装失败：' + api.formatError(error), 'error')
  } finally {
    busy.value = ''
  }
}

async function cancelPreview() {
  if (busy.value === 'commit') return
  const current = preview.value
  preview.value = null
  previewOpen.value = false
  if (!current) return
  try {
    await api.appPluginCancel(current.token)
  } catch {
    /* 临时目录由宿主清理 */
  }
}

function onPreviewClosed() {
  const current = preview.value
  preview.value = null
  if (!current) return
  void api.appPluginCancel(current.token).catch(() => {
    /* 忽略清理失败 */
  })
}

async function openDir() {
  if (busy.value) return
  busy.value = 'dir'
  try {
    await api.appPluginOpenDir()
  } catch (error) {
    ui.notify('打开插件目录失败：' + api.formatError(error), 'error')
  } finally {
    busy.value = ''
  }
}

async function openUrl(url?: string | null) {
  if (!url) return
  try {
    await api.pluginOpenUrl(url)
  } catch (error) {
    ui.notify('打开主页失败：' + api.formatError(error), 'error')
  }
}

function openAddDevDialog() {
  if (devBusy.value || busy.value) return
  devDialogMode.value = 'add'
  devDialogKey.value = ''
  devDialogPath.value = ''
  devDialogServer.value = ''
  devDialogOpen.value = true
}

function openEditDevDialog(dev: ExtDevSessionInfo) {
  if (devBusy.value || busy.value) return
  devDialogMode.value = 'edit'
  devDialogKey.value = dev.key
  devDialogPath.value = dev.root
  devDialogServer.value = dev.devServer ?? ''
  devDialogOpen.value = true
}

async function pickDevDialogDirs() {
  if (devDialogBusy.value || devDialogMode.value !== 'add') return
  try {
    const picked = await api.appPluginDevPickDirs()
    if (!picked.length) return
    const merged = splitDevPathLines([...splitDevPathLines(devDialogPath.value), ...picked].join('\n'))
    devDialogPath.value = merged.join('\n')
  } catch (error) {
    ui.notify('选择开发目录失败：' + api.formatError(error), 'error')
  }
}

async function submitDevDialog() {
  if (devDialogBusy.value) return
  const server = devDialogServer.value.trim()
  if (devDialogMode.value === 'add') {
    const paths = devDialogPathList.value
    if (!paths.length) {
      ui.notify('请选择包含 plugin.json 的开发目录', 'warning')
      return
    }
    if (paths.length > 1 && server) {
      ui.notify('一次添加多个目录时请留空 Dev Server 地址，可在添加后逐个设置', 'warning')
      return
    }
    devDialogBusy.value = true
    const added: ExtDevSessionInfo[] = []
    const failed: Array<{ path: string; message: string }> = []
    try {
      for (const path of paths) {
        try {
          const info = await api.appPluginDevOpen(path, paths.length === 1 ? server || null : null)
          added.push(info)
        } catch (error) {
          failed.push({ path, message: api.formatError(error) })
        }
      }
      if (added.length && !failed.length) {
        ui.notify(
          added.length === 1
            ? `已添加开发插件「${added[0].name}」`
            : `已添加 ${added.length} 个开发插件`,
          'success',
        )
        devDialogOpen.value = false
      } else if (added.length && failed.length) {
        ui.notify(
          `已添加 ${added.length} 个开发插件，${failed.length} 个失败：${failed[0].message}`,
          'warning',
        )
        devDialogPath.value = failed.map((item) => item.path).join('\n')
      } else {
        ui.notify(`添加开发插件失败：${failed[0]?.message ?? '未知错误'}`, 'error')
      }
    } finally {
      devDialogBusy.value = false
      await loadDev()
      for (const info of added) plugins.showPluginNav(info.key)
    }
    return
  }
  devDialogBusy.value = true
  try {
    const info = await api.appPluginDevSetServer(devDialogKey.value, server || null)
    ui.notify(`已更新「${info.name}」的开发服务器`, 'success')
    devDialogOpen.value = false
    await loadDev()
  } catch (error) {
    ui.notify('更新开发服务器失败：' + api.formatError(error), 'error')
  } finally {
    devDialogBusy.value = false
  }
}

async function refreshDev(dev: ExtDevSessionInfo) {
  if (devBusy.value || busy.value) return
  devBusy.value = `refresh:${dev.key}`
  try {
    const info = await api.appPluginDevRefresh(dev.key)
    ui.notify(`已重新读取「${info.name || '开发插件'}」的插件清单`, 'success')
  } catch (error) {
    ui.notify('刷新插件清单失败：' + api.formatError(error), 'error')
  } finally {
    devBusy.value = ''
    await loadDev()
  }
}

async function toggleDevEnabled(dev: ExtDevSessionInfo, enabled: boolean) {
  if (devBusy.value || busy.value) return
  if (enabled && !isPluginVisible(dev.rating)) {
    ui.notify(`「${dev.name || '开发插件'}」为 R18 插件，请先开启「显示 R18 插件」`, 'warning')
    openRatingDialog()
    return
  }
  devBusy.value = `toggle:${dev.key}`
  try {
    await api.appPluginDevSetEnabled(dev.key, enabled)
    await loadDev()
  } catch (error) {
    ui.notify('切换开发插件状态失败：' + api.formatError(error), 'error')
  } finally {
    devBusy.value = ''
  }
}

async function closeDev(dev: ExtDevSessionInfo) {
  if (devBusy.value || busy.value) return
  devBusy.value = `close:${dev.key}`
  try {
    await api.appPluginDevClose(dev.key)
    plugins.forgetPluginNav(dev.key)
    await loadDev()
  } catch (error) {
    ui.notify('移除开发插件失败：' + api.formatError(error), 'error')
  } finally {
    devBusy.value = ''
  }
}

function resetNavLayout() {
  plugins.resetNavLayout()
  ui.notify('侧边栏插件布局已重置', 'info')
}

let devChangedUnlisten: (() => void) | null = null

onMounted(() => {
  activeView.value = viewFromQuery(route.query.view)
  void loadOverview()
  void loadDev()
  void loadRepos()
  void api
    .localBase()
    .then((base) => {
      imageProxyBase.value = base ? `${base}/img?url=` : null
    })
    .catch(() => {
      imageProxyBase.value = null
    })
  void (async () => {
    try {
      const { listen } = await import('@tauri-apps/api/event')
      devChangedUnlisten = await listen('ext:dev-changed', () => {
        void loadDev()
      })
    } catch {
      // 浏览器预览没有 Tauri 事件系统
    }
  })()
})

watch(
  () => route.query.view,
  (value) => {
    activeView.value = viewFromQuery(value)
  },
)

onBeforeUnmount(() => {
  devChangedUnlisten?.()
  devChangedUnlisten = null
  const current = preview.value
  if (current) void api.appPluginCancel(current.token).catch(() => {})
})
</script>

<template>
  <PageScroll fill>
    <div class="vbox-page-content plugin-center-page">
      <PageHead class="list-toolbar" wrap>
        <el-select
          v-model="selectedCategory"
          class="pc-category-select"
          aria-label="插件分类"
        >
          <template #label>
            <span class="pc-select-label">
              <SolarIcon name="layers" :size="15" />
              <span>{{ selectedCategoryLabel }}</span>
            </span>
          </template>
          <el-option label="全部分类" value="all" />
          <el-option
            v-for="category in categoryOptions"
            :key="category.name"
            :label="`${category.name}（${category.count}）`"
            :value="category.name"
          />
        </el-select>

        <StatusTabs
          :model-value="activeView"
          :items="PAGE_TABS"
          aria-label="插件视图"
          @update:model-value="setView"
        />

        <el-input
          v-model="searchQuery"
          class="pc-search-pill"
          placeholder="搜索插件名称、分类"
          clearable
          aria-label="搜索插件"
        >
          <template #prefix>
            <SolarIcon name="magnifier" :size="15" />
          </template>
        </el-input>

        <template #tools>
          <div class="page-toolbar page-toolbar--meta">
            <span class="pc-toolbar-stats">
              共 {{ allMarketItems.length }} 个
              · 已安装 {{ visibleInstalledPlugins.length }}
              <template v-if="updatableItems.length">· 可更新 {{ updatableItems.length }}</template>
            </span>
            <span class="page-toolbar__sep" aria-hidden="true" />
            <el-button
              circle
              :disabled="isAnyBusy"
              :loading="refreshing"
              aria-label="刷新插件列表"
              title="刷新插件列表"
              @click="refreshAll"
            >
              <template #icon><SolarIcon name="refresh" :size="15" /></template>
            </el-button>
            <el-button
              circle
              :loading="busy === 'pick'"
              :disabled="!!busy"
              aria-label="本地安装"
              title="本地安装 .vboxpkg"
              @click="openLocalInstall"
            >
              <template #icon><SolarIcon name="folder-open" :size="15" /></template>
            </el-button>
            <el-button
              circle
              :disabled="!!busy"
              aria-label="网络安装"
              title="网络安装（HTTPS）"
              @click="openRemoteInstall"
            >
              <template #icon><SolarIcon name="download" :size="15" /></template>
            </el-button>
            <span class="page-toolbar__sep" aria-hidden="true" />
            <el-button
              circle
              :type="activeView === 'sidebar' ? 'primary' : 'default'"
              aria-label="侧边栏插件"
              title="管理主侧边栏插件"
              :aria-pressed="activeView === 'sidebar'"
              @click="setView('sidebar')"
            >
              <template #icon><SolarIcon name="panel-left-open" :size="15" /></template>
            </el-button>
            <el-button
              circle
              :type="activeView === 'repos' ? 'primary' : 'default'"
              aria-label="插件仓库"
              title="插件仓库"
              :aria-pressed="activeView === 'repos'"
              @click="setView('repos')"
            >
              <template #icon><SolarIcon name="layers" :size="15" /></template>
            </el-button>
            <el-button
              circle
              :type="activeView === 'developer' ? 'primary' : 'default'"
              aria-label="开发者模式"
              title="开发者模式"
              :aria-pressed="activeView === 'developer'"
              @click="setView('developer')"
            >
              <template #icon><SolarIcon name="code-square" :size="15" /></template>
            </el-button>
            <el-button
              circle
              :type="overview.showR18 ? 'primary' : 'default'"
              :disabled="showR18Busy"
              aria-label="插件分级设置"
              :title="ratingButtonTitle"
              aria-haspopup="dialog"
              @click="openRatingDialog"
            >
              <template #icon><SolarIcon name="lock" :size="15" /></template>
            </el-button>
            <el-button
              circle
              aria-label="开发文档"
              title="开发文档（独立窗口）"
              @click="openDocsWindow"
            >
              <template #icon><SolarIcon name="book-2" :size="15" /></template>
            </el-button>
          </div>
        </template>
      </PageHead>

      <div class="vbox-page-body">
        <div v-if="overview.disabled || overview.lastError || repoError" class="pc-alerts">
          <HintBar v-if="overview.disabled" variant="warning">
            应用插件已被安全模式禁用：当前以 <code>VBOX_DISABLE_APP_PLUGINS=1</code> 启动，
            已安装插件不会加载；去掉该环境变量后重启即可恢复。
          </HintBar>
          <HintBar v-if="overview.lastError" variant="error">{{ overview.lastError }}</HintBar>
          <HintBar v-if="repoError" variant="error">{{ repoError }}</HintBar>
        </div>

        <template v-if="activeView === 'sidebar'">
          <section class="pc-panel">
            <header class="pc-section-head">
              <div>
                <h2>主侧边栏插件</h2>
                <p>管理主界面左侧插件区：在此拖动排序，或固定置顶、隐藏显示；也可在侧边栏插件项右侧菜单操作。</p>
              </div>
              <button
                v-if="hasNavCustom"
                type="button"
                class="vbox-btn"
                @click="resetNavLayout"
              >
                重置布局
              </button>
            </header>
            <ul v-if="managedNavEntries.length" ref="sidebarListRef" class="pc-sidebar-list">
              <li
                v-for="row in managedNavEntries"
                :key="row.navKey"
                class="pc-sidebar-row"
                :class="{
                  'is-pinned': row.pinned,
                  'is-hidden': row.hidden,
                  'is-dragging': navDraggingKey === row.navKey,
                  'is-drop-before':
                    navDropTarget?.key === row.navKey && !navDropTarget.after,
                  'is-drop-after':
                    navDropTarget?.key === row.navKey && navDropTarget.after,
                }"
                :data-nav-sort-key="row.navKey"
                @pointerdown="onNavPointerDown($event, row.navKey)"
                @dragstart.prevent
              >
                <span class="pc-nav-grip" aria-hidden="true">
                  <SolarIcon name="grip-vertical" :size="14" />
                </span>
                <span class="pc-sidebar-icon">
                  <img
                    v-if="row.entry.pluginIcon"
                    :src="row.entry.pluginIcon"
                    alt=""
                    draggable="false"
                  />
                  <SolarIcon v-else :name="navIcon(row.entry)" :size="17" />
                </span>
                <span class="pc-sidebar-name">{{ row.entry.title }}</span>
                <span v-if="row.pinned" class="pc-pill is-accent">已固定</span>
                <span v-if="row.hidden" class="pc-pill is-warning">已隐藏</span>
                <span class="pc-sidebar-source">{{ row.entry.pluginName }}</span>
                <button
                  type="button"
                  class="vbox-btn vbox-btn--quiet"
                  :class="{ 'is-active': row.pinned }"
                  :title="row.pinned ? '取消固定' : '固定到顶部'"
                  :aria-label="row.pinned ? `取消固定 ${row.entry.title}` : `固定 ${row.entry.title} 到顶部`"
                  :aria-pressed="row.pinned"
                  @click.stop="plugins.toggleNavPinned(row.navKey)"
                >
                  <SolarIcon
                    :name="row.pinned ? 'pin-off' : 'pin'"
                    :size="14"
                    :weight="row.pinned ? 'line-duotone' : 'linear'"
                  />
                  {{ row.pinned ? '取消固定' : '固定到顶部' }}
                </button>
                <button
                  type="button"
                  class="vbox-btn vbox-btn--quiet"
                  :title="row.hidden ? '显示在侧边栏' : '不显示在侧边栏'"
                  :aria-label="row.hidden ? `在侧边栏显示 ${row.entry.title}` : `在侧边栏隐藏 ${row.entry.title}`"
                  :aria-pressed="row.hidden"
                  @click.stop="plugins.toggleNavHidden(row.navKey)"
                >
                  <SolarIcon
                    :name="row.hidden ? 'eye' : 'eye-closed'"
                    :size="14"
                    :weight="row.hidden ? 'line-duotone' : 'linear'"
                  />
                  {{ row.hidden ? '恢复显示' : '隐藏' }}
                </button>
              </li>
            </ul>
            <EmptyState
              v-else
              fill
              title="侧边栏还没有插件"
              desc="安装插件后会自动加入侧边栏，可在这里拖动排序、固定或隐藏。"
            >
              <template #icon><SolarIcon name="layers" :size="34" /></template>
            </EmptyState>
            <p v-if="hiddenNavCount" class="pc-sidebar-footnote">
              已隐藏 {{ hiddenNavCount }} 项，点「恢复显示」让它重新出现在左侧边栏。
            </p>
          </section>
        </template>

        <template v-else-if="activeView === 'repos'">
                <section class="pc-panel">
                  <header class="pc-section-head">
                    <div>
                      <h2>已配置的插件仓库</h2>
                      <p>官方仓库内置，最多可添加 5 个 HTTPS 自定义索引。</p>
                    </div>
                    <button
                      type="button"
                      class="vbox-btn vbox-btn--primary"
                      :disabled="isAnyBusy"
                      @click="openRepoDialog"
                    >
                      <SolarIcon name="add" :size="15" />
                      添加仓库
                    </button>
                  </header>
                  <div v-if="repoLoading && !repoOverview" class="pc-loading">正在读取插件仓库…</div>
                  <EmptyState
                    v-else-if="!repoOverview?.repos.length"
                    fill
                    title="暂无插件仓库"
                    desc="点击右上角「添加仓库」填写 HTTPS 索引地址。"
                  >
                    <template #icon><SolarIcon name="layers" :size="34" /></template>
                  </EmptyState>
                  <div v-else class="pc-repo-list">
                    <article
                      v-for="repo in repoOverview?.repos ?? []"
                      :key="repo.url"
                      class="pc-repo-card"
                    >
                      <div class="pc-repo-head">
                        <div class="pc-repo-title">
                          <span class="pc-pill" :class="{ 'is-accent': repo.official }">
                            {{ repo.official ? '官方仓库' : '自定义仓库' }}
                          </span>
                          <code class="pc-repo-url" :title="repo.url">{{ repo.url }}</code>
                        </div>
                        <button
                          v-if="!repo.official"
                          type="button"
                          class="pc-link is-danger"
                          :disabled="isAnyBusy"
                          @click="removeRepo(repo)"
                        >
                          移除
                        </button>
                      </div>
                      <HintBar v-if="repo.error" variant="error">{{ repo.error }}</HintBar>
                      <template v-else>
                        <p class="pc-repo-summary">
                          共 {{ visibleRepoPlugins(repo).filter((item) => !item.hidden).length }} 个可用插件
                          <span v-if="visibleRepoPlugins(repo).some((item) => item.hidden)">
                            · {{ visibleRepoPlugins(repo).filter((item) => item.hidden).length }} 个隐藏条目
                          </span>
                        </p>
                        <div
                          v-if="visibleRepoPlugins(repo).some((item) => !item.hidden)"
                          class="pc-repo-chips"
                        >
                          <button
                            v-for="plugin in visibleRepoPlugins(repo).filter((item) => !item.hidden).slice(0, 8)"
                            :key="plugin.id"
                            type="button"
                            class="pc-chip is-button"
                            @click="setView('all')"
                          >
                            {{ plugin.name }}
                          </button>
                        </div>
                      </template>
                    </article>
                  </div>
                </section>
              </template>

              <template v-else-if="activeView === 'developer'">
                <section class="pc-panel">
                  <header class="pc-section-head">
                    <div>
                      <h2>开发者模式</h2>
                      <p>
                        登记包含 <code>plugin.json</code> 的本机目录，支持 Vite Dev Server（HMR）与目录构建产物。
                      </p>
                      <div class="pc-dev-versions">
                        <span class="pc-chip">SDK {{ overview.sdkVersion || '—' }}</span>
                        <span class="pc-chip">UI Kit {{ UI_KIT_VERSION }}</span>
                      </div>
                    </div>
                    <div class="pc-head-actions">
                      <button
                        type="button"
                        class="vbox-btn"
                        :disabled="!overview.root || !!busy"
                        @click="openDir"
                      >
                        <SolarIcon name="folder-open" :size="15" />
                        打开插件目录
                      </button>
                      <button
                        type="button"
                        class="vbox-btn vbox-btn--primary"
                        :disabled="!!busy || !!devBusy"
                        @click="openAddDevDialog"
                      >
                        <SolarIcon name="add" :size="15" />
                        添加开发插件
                      </button>
                    </div>
                  </header>
                  <HintBar v-if="devError" variant="error">读取开发插件失败：{{ devError }}</HintBar>
                  <ul
                    v-if="hiddenRepoItems.length || devSessions.length"
                    class="pc-dev-list"
                  >
                    <li
                      v-for="item in hiddenRepoItems"
                      :key="`hidden:${item.source}:${item.id}`"
                      class="pc-dev-card"
                    >
                      <div class="pc-dev-main">
                        <div class="pc-card-icon pc-dev-icon">
                          <img
                            v-if="item.icon"
                            :src="iconSrc(item.icon)"
                            :alt="item.name"
                            loading="lazy"
                            decoding="async"
                          />
                          <SolarIcon v-else name="box" :size="21" />
                        </div>
                        <div class="pc-dev-text">
                          <div class="pc-dev-title">
                            <strong>{{ item.name }}</strong>
                            <span class="pc-pill">插件库隐藏条目</span>
                            <span v-if="isR18Plugin(item.rating)" class="pc-pill is-r18">R18</span>
                            <span v-if="item.installed" class="pc-pill is-success">已安装</span>
                            <span v-if="item.updateAvailable" class="pc-pill is-accent">可更新</span>
                          </div>
                          <p class="pc-dev-meta">
                            v{{ item.latest?.version || item.installed?.version || '—' }} ·
                            SDK {{ item.latest?.sdk || item.installed?.sdk || '—' }} ·
                            更新跟随插件仓库
                          </p>
                          <p v-if="item.summary" class="pc-dev-desc">{{ item.summary }}</p>
                        </div>
                      </div>
                      <div class="pc-dev-actions">
                        <button
                          v-if="!item.installed"
                          type="button"
                          class="vbox-btn vbox-btn--primary"
                          :disabled="isItemDisabled(item) || !item.latest"
                          @click="installItem(item)"
                        >
                          <SolarIcon name="download" :size="14" />
                          {{ isItemDownloading(item) ? '下载中…' : '安装' }}
                        </button>
                        <template v-else>
                          <button
                            v-if="item.updateAvailable"
                            type="button"
                            class="vbox-btn"
                            :disabled="isItemDisabled(item)"
                            @click="installItem(item)"
                          >
                            更新
                          </button>
                          <button
                            type="button"
                            class="vbox-btn vbox-btn--primary"
                            :disabled="!item.installed.enabled"
                            @click="launchPlugin(item.installed)"
                          >
                            <SolarIcon name="square-arrow-right-up" :size="14" />
                            打开
                          </button>
                          <el-switch
                            :model-value="item.installed.enabled"
                            :disabled="overview.disabled || !!busy"
                            size="small"
                            :aria-label="`启用或停用 ${item.name}`"
                            @change="(value) => item.installed && togglePlugin(item.installed, Boolean(value))"
                          />
                          <button
                            type="button"
                            class="pc-link is-danger"
                            :disabled="!!busy"
                            @click="uninstall(item.installed)"
                          >
                            卸载
                          </button>
                        </template>
                      </div>
                    </li>

                    <li v-for="dev in visibleDevSessions" :key="dev.key" class="pc-dev-card">
                      <div class="pc-dev-main">
                        <div class="pc-card-icon pc-dev-icon">
                          <img
                            v-if="dev.icon"
                            :src="iconSrc(dev.icon)"
                            :alt="dev.name"
                            loading="lazy"
                            decoding="async"
                          />
                          <SolarIcon v-else name="code-square" :size="21" />
                        </div>
                        <div class="pc-dev-text">
                          <div class="pc-dev-title">
                            <strong>{{ dev.name || '（清单不可用）' }}</strong>
                            <span v-if="dev.version" class="pc-pill">v{{ dev.version }}</span>
                            <span v-if="isR18Plugin(dev.rating)" class="pc-pill is-r18">R18</span>
                            <span class="pc-pill is-accent">开发中</span>
                            <span v-if="dev.devServer" class="pc-pill">Vite · {{ dev.devServer }}</span>
                            <span v-if="!dev.enabled" class="pc-pill is-warning">已停用</span>
                            <span v-if="!dev.available" class="pc-pill is-danger">不可用</span>
                          </div>
                          <p class="pc-dev-meta">
                            {{ dev.pluginId || '—' }} · {{ dev.entry || '—' }} ·
                            {{ dev.devServer ? '开发服务器模式（HMR）' : '目录静态文件模式' }}
                          </p>
                          <p class="pc-dev-path" :title="dev.root">{{ dev.root }}</p>
                          <HintBar v-if="dev.error" variant="error">{{ dev.error }}</HintBar>
                          <div v-if="dev.permissions.length" class="pc-card-tags">
                            <span
                              v-for="permission in dev.permissions"
                              :key="permission"
                              class="pc-chip"
                            >
                              {{ permissionLabel(permission) }}
                            </span>
                          </div>
                        </div>
                      </div>
                      <div class="pc-dev-actions">
                        <button
                          type="button"
                          class="vbox-btn vbox-btn--primary"
                          :disabled="!dev.enabled || !dev.available"
                          :title="
                            !dev.available
                              ? '开发插件不可用'
                              : dev.enabled
                                ? '打开插件'
                                : '开发插件已停用'
                          "
                          @click="launchDev(dev)"
                        >
                          <SolarIcon name="square-arrow-right-up" :size="14" />
                          {{ !dev.available ? '不可用' : dev.enabled ? '打开' : '已停用' }}
                        </button>
                        <button
                          type="button"
                          class="vbox-btn"
                          :disabled="!!busy || !!devBusy"
                          @click="openEditDevDialog(dev)"
                        >
                          开发地址
                        </button>
                        <button
                          type="button"
                          class="vbox-btn"
                          :disabled="!!busy || !!devBusy"
                          :aria-busy="devBusy === `refresh:${dev.key}`"
                          @click="refreshDev(dev)"
                        >
                          刷新清单
                        </button>
                        <button
                          type="button"
                          class="vbox-btn"
                          :disabled="!!busy"
                          @click="openDevSettings(dev)"
                        >
                          <SolarIcon name="settings" :size="14" />
                          设置
                        </button>
                        <button
                          type="button"
                          class="pc-link is-danger"
                          :disabled="!!busy || !!devBusy"
                          @click="closeDev(dev)"
                        >
                          移除
                        </button>
                        <el-switch
                          :model-value="dev.enabled"
                          :disabled="overview.disabled || !!busy || !!devBusy"
                          size="small"
                          :aria-label="`启用或停用 ${dev.name || dev.root}`"
                          @change="(value) => toggleDevEnabled(dev, Boolean(value))"
                        />
                      </div>
                    </li>
                  </ul>
                  <EmptyState
                    v-else
                    fill
                    title="还没有开发中的插件"
                    desc="点击「添加开发插件」选择包含 plugin.json 的目录（可多选）；使用 Vite 时填写 npm run dev 的本地地址即可带 HMR 调试。"
                    action-text="添加开发插件"
                    @action="openAddDevDialog"
                  >
                    <template #icon><SolarIcon name="code-square" :size="34" /></template>
                  </EmptyState>
                </section>
              </template>

              <template v-else>
                <div v-if="initialLoading" class="pc-loading">正在读取插件列表…</div>
                <EmptyState
                  v-else-if="!filteredItems.length"
                  fill
                  :title="emptyTitle"
                  :desc="emptyDesc"
                  :action-text="activeView === 'installed' ? '浏览插件市场' : ''"
                  @action="setView('all')"
                >
                  <template #icon><SolarIcon name="puzzle" :size="34" /></template>
                </EmptyState>
                <div v-else class="pc-grid">
                  <article
                    v-for="item in filteredItems"
                    :key="item.id"
                    class="pc-card"
                    :class="{
                      'is-installed': !!item.installed,
                      'is-update': item.updateAvailable,
                    }"
                  >
                    <div class="pc-card-head">
                      <div class="pc-card-icon">
                        <img
                          v-if="item.icon"
                          :src="iconSrc(item.icon)"
                          :alt="item.name"
                          loading="lazy"
                          decoding="async"
                        />
                        <SolarIcon v-else name="puzzle" :size="23" />
                      </div>
                      <div class="pc-card-title">
                        <div class="pc-card-name-row">
                          <h3 :title="item.name">{{ item.name }}</h3>
                          <span v-if="isR18Plugin(item.rating)" class="pc-pill is-r18">R18</span>
                          <span
                            v-if="item.installed"
                            class="pc-pill"
                            :class="item.installed.enabled ? 'is-success' : 'is-warning'"
                          >
                            {{ item.installed.enabled ? '已安装' : '已停用' }}
                          </span>
                          <span v-if="item.updateAvailable" class="pc-pill is-accent">可更新</span>
                        </div>
                        <p class="pc-card-byline">
                          <span>v{{ item.latest?.version || item.installed?.version || '—' }}</span>
                          <span v-if="item.author">· {{ item.author }}</span>
                          <span v-if="item.latest?.size">· {{ formatSize(item.latest.size) }}</span>
                        </p>
                      </div>
                    </div>

                    <p class="pc-card-desc">{{ item.summary || '暂无简介' }}</p>

                    <div class="pc-card-tags">
                      <span
                        v-for="category in item.categories"
                        :key="`cat:${category}`"
                        class="pc-chip is-category"
                      >
                        {{ category }}
                      </span>
                      <span
                        v-for="permission in item.permissions.slice(0, 4)"
                        :key="`perm:${permission}`"
                        class="pc-chip"
                      >
                        {{ permissionLabel(permission) }}
                      </span>
                      <span v-if="item.permissions.length > 4" class="pc-chip">
                        +{{ item.permissions.length - 4 }}
                      </span>
                    </div>

                    <div class="pc-card-foot">
                      <div class="pc-card-meta">
                        <button
                          v-if="item.homepage"
                          type="button"
                          class="pc-link"
                          :title="item.homepage"
                          @click="openUrl(item.homepage)"
                        >
                          <SolarIcon name="square-arrow-right-up" :size="12" />
                          项目主页
                        </button>
                        <span v-if="item.installed && item.latest && item.installed.version !== item.latest.version">
                          v{{ item.installed.version }} → v{{ item.latest.version }}
                        </span>
                      </div>
                      <div class="pc-card-actions">
                        <button
                          type="button"
                          class="vbox-btn vbox-btn--quiet"
                          @click="toggleExpanded(item.id)"
                        >
                          {{ expandedId === item.id ? '收起' : '详情' }}
                        </button>
                        <button
                          v-if="item.installed && item.updateAvailable"
                          type="button"
                          class="vbox-btn"
                          :disabled="isItemDisabled(item)"
                          @click="installItem(item)"
                        >
                          {{ isItemDownloading(item) ? '更新中…' : '更新' }}
                        </button>
                        <button
                          v-if="!item.installed"
                          type="button"
                          class="vbox-btn vbox-btn--primary"
                          :disabled="isItemDisabled(item) || !item.latest"
                          :title="!item.latest ? '当前 VBox SDK 没有兼容版本' : ''"
                          @click="installItem(item)"
                        >
                          <SolarIcon v-if="!isItemDownloading(item)" name="download" :size="15" />
                          {{
                            isItemDownloading(item)
                              ? '下载中…'
                              : !item.latest
                                ? '无兼容版本'
                                : '安装'
                          }}
                        </button>
                        <button
                          v-else
                          type="button"
                          class="vbox-btn vbox-btn--primary"
                          :disabled="!item.installed.enabled"
                          :title="
                            item.installed.enabled
                              ? '打开插件'
                              : '插件已停用，请先在已安装中启用'
                          "
                          @click="launchPlugin(item.installed)"
                        >
                          <SolarIcon name="square-arrow-right-up" :size="15" />
                          {{ item.installed.enabled ? '打开' : '已停用' }}
                        </button>
                      </div>
                    </div>

                    <div v-if="item.installed && activeView === 'installed'" class="pc-card-manage">
                      <span class="pc-manage-label">启用</span>
                      <el-switch
                        :model-value="item.installed.enabled"
                        :disabled="overview.disabled || !!busy"
                        size="small"
                        :aria-label="`启用或停用 ${item.name}`"
                        @change="(value) => item.installed && togglePlugin(item.installed, Boolean(value))"
                      />
                      <span class="pc-manage-spacer" />
                      <button
                        type="button"
                        class="pc-link is-danger"
                        :disabled="!!busy"
                        @click="uninstall(item.installed)"
                      >
                        卸载
                      </button>
                    </div>

                    <div v-if="expandedId === item.id" class="pc-card-details">
                      <dl class="pc-detail-grid">
                        <dt>插件 ID</dt>
                        <dd>{{ item.id }}</dd>
                        <dt>版本</dt>
                        <dd>
                          {{ item.installed ? `已安装 v${item.installed.version}` : `仓库 v${item.latest?.version || '—'}` }}
                          <template v-if="item.latest && item.installed && item.latest.version !== item.installed.version">
                            · 最新 v{{ item.latest.version }}
                          </template>
                        </dd>
                        <dt>SDK 范围</dt>
                        <dd>{{ item.installed?.sdk || item.latest?.sdk || '—' }}</dd>
                        <dt>安装来源</dt>
                        <dd class="is-break">
                          {{ item.installed ? sourceText(item.installed.source) : item.source || '插件仓库' }}
                        </dd>
                        <dt>作者</dt>
                        <dd>{{ item.author || '未提供' }}</dd>
                        <template v-if="isR18Plugin(item.rating)">
                          <dt>分级</dt>
                          <dd><span class="pc-pill is-r18">R18</span></dd>
                        </template>
                        <dt v-if="item.license">许可证</dt>
                        <dd v-if="item.license">{{ item.license }}</dd>
                        <dt>导航入口</dt>
                        <dd>{{ item.installed ? navText(item.installed.nav) : '安装后在侧边栏中提供' }}</dd>
                        <dt>可访问主机</dt>
                        <dd class="is-break">{{ item.net.length ? item.net.join('、') : '无' }}</dd>
                        <dt v-if="item.installed?.entry">入口页面</dt>
                        <dd v-if="item.installed?.entry" class="is-break">{{ item.installed.entry }}</dd>
                      </dl>

                      <div v-if="item.installed" class="pc-detail-settings-entry">
                        <div class="pc-detail-settings-text">
                          <strong>插件设置</strong>
                          <span>
                            网络代理：{{ proxyModeLabel(item.installed.proxyMode) }} · 已启用权限
                            {{ item.installed.effectivePermissions.length }}/{{ item.installed.permissions.length }}
                          </span>
                        </div>
                        <el-button size="small" @click="openInstalledSettings(item.installed)">
                          <SolarIcon name="settings" :size="14" />
                          打开设置
                        </el-button>
                      </div>
                    </div>
                  </article>
                </div>
              </template>
      </div>
    </div>
  </PageScroll>

      <el-dialog
        v-model="settingsOpen"
        class="pc-settings-dialog pc-dialog dlg-md"
        align-center
        append-to-body
        :close-on-click-modal="!settingsBusy"
        :close-on-press-escape="!settingsBusy"
        :show-close="!settingsBusy"
        @closed="settingsTarget = null"
      >
        <template #header>
          <div class="pc-settings-dialog__head">
            <div class="pc-settings-dialog__icon">
              <SolarIcon name="settings" :size="20" />
            </div>
            <div class="pc-settings-dialog__title">
              <h3>插件设置</h3>
              <p>{{ settingsTargetTitle }}</p>
            </div>
          </div>
        </template>

        <div v-if="settingsTarget" class="pc-settings-dialog__body">
          <p class="pc-settings-dialog__intro">
            以下设置只对该插件生效，不影响全局代理和其他插件；保存后立即生效，已打开的插件页面刷新后同步权限显示。
          </p>

          <section class="pc-dialog-section">
            <div class="pc-dialog-section__head">
              <span class="pc-dialog-section__title">网络代理</span>
              <span class="pc-dialog-section__desc">{{ proxyModeDesc(settingsProxyMode) }}</span>
            </div>
            <div class="pc-mode-grid" role="radiogroup" aria-label="网络代理模式">
              <button
                v-for="mode in PLUGIN_PROXY_MODES"
                :key="mode.value"
                type="button"
                class="pc-mode-card"
                :class="{ 'is-active': settingsProxyMode === mode.value }"
                role="radio"
                :aria-checked="settingsProxyMode === mode.value"
                :disabled="settingsBusy"
                @click="settingsProxyMode = mode.value"
              >
                <span class="pc-mode-card__dot" aria-hidden="true"><span /></span>
                <span class="pc-mode-card__text">
                  <span class="pc-mode-card__label">{{ mode.label }}</span>
                  <span class="pc-mode-card__desc">{{ mode.desc }}</span>
                </span>
              </button>
            </div>
            <div v-if="settingsProxyMode === 'custom'" class="pc-dialog-proxy-input">
              <el-input
                v-model="settingsCustomProxy"
                placeholder="http://127.0.0.1:7890（可省略 http://，支持 user:pass@）"
                clearable
                :disabled="settingsBusy"
                @keyup.enter="confirmPluginSettings"
              />
              <p class="pc-setting-hint">
                仅支持 HTTP(S) 代理，可省略 http://；需要认证时可写 http://user:pass@host:port。
              </p>
            </div>
          </section>

          <section class="pc-dialog-section">
            <div class="pc-dialog-section__head">
              <span class="pc-dialog-section__title">权限</span>
              <span class="pc-dialog-section__count">
                已启用 {{ settingsPermissionEnabledCount }}/{{ settingsTarget?.permissions.length ?? 0 }}
              </span>
            </div>
            <p class="pc-setting-hint">
              关闭某项权限后，宿主会以 E_PERMISSION_DENIED 拒绝该能力，效果等同清单未声明。
            </p>
            <div v-if="settingsTarget?.permissions.length" class="pc-perm-list">
              <div
                v-for="permission in settingsTarget?.permissions ?? []"
                :key="permission"
                class="pc-perm-row"
              >
                <div class="pc-perm-text">
                  <span class="pc-perm-name">{{ permissionLabel(permission) }}</span>
                  <code class="pc-perm-code">{{ permission }}</code>
                </div>
                <el-switch
                  :model-value="!settingsDisabledPermissions.includes(permission)"
                  :disabled="settingsBusy"
                  size="small"
                  :aria-label="`启用或禁用 ${settingsTarget?.name ?? ''} 的${permissionLabel(permission)}权限`"
                  @change="(value) => toggleSettingsPermission(permission, Boolean(value))"
                />
              </div>
            </div>
            <p v-else class="pc-setting-hint">该插件未声明任何权限。</p>
          </section>
        </div>

        <template #footer>
          <div class="pc-settings-dialog__footer">
            <el-button :disabled="settingsBusy" @click="settingsOpen = false">取消</el-button>
            <el-button type="primary" :loading="settingsBusy" @click="confirmPluginSettings">
              保存设置
            </el-button>
          </div>
        </template>
      </el-dialog>

      <el-dialog
        v-model="previewOpen"
        title="安装插件"
        class="pc-dialog dlg-md"
        align-center
        append-to-body
        :close-on-click-modal="false"
        @closed="onPreviewClosed"
      >
        <div v-if="preview" class="preview-body">
          <div class="preview-head">
            <div class="preview-icon">
              <img
                v-if="preview.icon"
                :src="iconSrc(preview.icon)"
                :alt="preview.name"
                decoding="async"
              />
              <SolarIcon v-else name="puzzle" :size="26" />
            </div>
            <div class="preview-title-text">
              <h3 class="preview-name">
                {{ preview.name }}
                <span class="pc-pill">v{{ preview.version }}</span>
                <span v-if="isR18Plugin(preview.rating)" class="pc-pill is-r18">R18</span>
              </h3>
              <p class="preview-sub">
                {{ preview.source === 'local' ? '本地安装' : '网络安装' }}
                <template v-if="preview.author"> · 作者 {{ preview.author }}</template>
                <template v-if="preview.license"> · {{ preview.license }}</template>
              </p>
            </div>
          </div>

          <HintBar v-if="preview.isUpdate" :variant="preview.isDowngrade ? 'warning' : 'info'">
            <template v-if="preview.isDowngrade">
              即将把已安装的 v{{ preview.oldVersion }} 降级到 v{{ preview.version }}。
            </template>
            <template v-else>
              将把已安装的 v{{ preview.oldVersion }} 更新到 v{{ preview.version }}，本地数据与 Cookie 会保留。
            </template>
          </HintBar>

          <HintBar
            v-if="preview.isUpdate && (preview.addedPermissions.length || preview.addedNet.length)"
            variant="warning"
          >
            本次更新新增了权限或可访问主机，请确认后再安装。
          </HintBar>

          <HintBar v-if="isR18Plugin(preview.rating) && !overview.showR18" variant="warning">
            该插件为 R18 插件，安装后需开启「显示 R18 插件」开关才会显示。
          </HintBar>

          <div class="preview-grid">
            <span class="preview-grid-label">插件 ID</span>
            <span class="preview-grid-value">{{ preview.id }}</span>
            <template v-if="isR18Plugin(preview.rating)">
              <span class="preview-grid-label">分级</span>
              <span class="preview-grid-value"><span class="pc-pill is-r18">R18</span></span>
            </template>
            <span class="preview-grid-label">入口页面</span>
            <span class="preview-grid-value">{{ preview.entry }}</span>
            <span class="preview-grid-label">安装来源</span>
            <span class="preview-grid-value is-break">{{ sourceText(preview.source) }}</span>
            <span class="preview-grid-label">包大小</span>
            <span class="preview-grid-value">{{ formatSize(preview.size) || '—' }}</span>
            <span class="preview-grid-label">作者</span>
            <span class="preview-grid-value">{{ preview.author || '未提供' }}</span>
            <span class="preview-grid-label">导航入口</span>
            <span class="preview-grid-value">{{ navText(preview.nav) }}</span>
          </div>

          <div class="preview-block">
            <p class="preview-label">
              申请权限
              <span v-if="preview.isUpdate && preview.addedPermissions.length" class="preview-new">
                新增 {{ preview.addedPermissions.length }} 项
              </span>
            </p>
            <div v-if="preview.permissions.length" class="pc-card-tags">
              <span
                v-for="permission in preview.permissions"
                :key="permission"
                class="pc-chip"
                :class="{ 'is-new': isNewPermission(permission) }"
              >
                {{ permissionLabel(permission) }}
              </span>
            </div>
            <span v-else class="preview-none">无</span>
          </div>

          <div class="preview-block">
            <p class="preview-label">
              可访问主机
              <span v-if="preview.isUpdate && preview.addedNet.length" class="preview-new">
                新增 {{ preview.addedNet.length }} 项
              </span>
            </p>
            <div v-if="preview.net.length" class="preview-hosts">
              <span
                v-for="host in preview.net"
                :key="host"
                class="preview-host"
                :class="{ 'is-new': isNewNet(host) }"
              >
                {{ host }}
              </span>
            </div>
            <span v-else class="preview-none">无</span>
          </div>

          <div v-if="preview.description" class="preview-block">
            <p class="preview-label">插件说明</p>
            <p class="preview-desc">{{ preview.description }}</p>
          </div>

          <p class="preview-note">
            安装后可在插件中心启用、停用或卸载；首次安装会默认添加到左侧边栏。停用会保留插件数据，
            卸载会删除插件程序和本地数据。
          </p>
        </div>

        <template #footer>
          <el-button :disabled="busy === 'commit'" @click="cancelPreview">取消</el-button>
          <el-button
            type="primary"
            :loading="busy === 'commit'"
            :disabled="busy === 'cancel'"
            @click="confirmInstall"
          >
            {{ previewPrimaryText }}
          </el-button>
        </template>
      </el-dialog>

      <el-dialog
        v-model="remoteOpen"
        title="网络安装"
        class="pc-dialog dlg-md"
        align-center
        append-to-body
        :close-on-click-modal="!remoteBusy"
        :close-on-press-escape="!remoteBusy"
        :show-close="!remoteBusy"
      >
        <div class="remote-body">
          <p class="remote-hint">
            填写插件包的 HTTPS 直链。下载后会先校验清单与包内容，再弹出确认框。
          </p>
          <label class="remote-label" for="vbox-ext-url">插件包地址</label>
          <el-input
            id="vbox-ext-url"
            v-model="remoteUrl"
            placeholder="https://example.com/plugin.vboxpkg"
            clearable
            :disabled="remoteBusy"
          />
          <label class="remote-label" for="vbox-ext-sha">SHA-256（可选）</label>
          <el-input
            id="vbox-ext-sha"
            v-model="remoteSha"
            placeholder="64 位十六进制校验值"
            clearable
            :disabled="remoteBusy"
          />
          <p class="remote-hint">仅接受 https:// 地址，插件包上限 50 MB。</p>
        </div>
        <template #footer>
          <el-button :disabled="remoteBusy" @click="remoteOpen = false">取消</el-button>
          <el-button
            type="primary"
            :loading="remoteBusy"
            :disabled="!canRemoteSubmit"
            @click="submitRemoteInstall"
          >
            下载并校验
          </el-button>
        </template>
      </el-dialog>

      <el-dialog
        v-model="repoDialogOpen"
        title="添加插件仓库"
        class="pc-dialog dlg-md"
        align-center
        append-to-body
        :close-on-click-modal="!repoAddBusy"
        :close-on-press-escape="!repoAddBusy"
        :show-close="!repoAddBusy"
      >
        <div class="remote-body">
          <p class="remote-hint">
            填写插件仓库索引的 HTTPS 地址，或直接填写 GitHub 仓库地址（自动读取
            <code>main</code> 分支的 <code>catalog/index.json</code>）。
          </p>
          <label class="remote-label" for="vbox-repo-url">仓库地址</label>
          <el-input
            id="vbox-repo-url"
            v-model="repoUrlInput"
            placeholder="https://github.com/owner/repo"
            clearable
            :disabled="repoAddBusy"
          />
          <p class="remote-hint">最多添加 5 个自定义仓库，官方插件库始终内置。</p>
        </div>
        <template #footer>
          <el-button :disabled="repoAddBusy" @click="repoDialogOpen = false">取消</el-button>
          <el-button
            type="primary"
            :loading="repoAddBusy"
            :disabled="!canAddRepo"
            @click="submitRepoAdd"
          >
            添加
          </el-button>
        </template>
      </el-dialog>

      <el-dialog
        v-model="devDialogOpen"
        :title="devDialogTitle"
        class="pc-dialog dlg-md"
        align-center
        append-to-body
        :close-on-click-modal="!devDialogBusy"
        :close-on-press-escape="!devDialogBusy"
        :show-close="!devDialogBusy"
      >
        <div class="remote-body">
          <template v-if="devDialogMode === 'add'">
            <label class="remote-label" for="vbox-dev-path">
              开发目录（每行一个，可同时添加多个）
            </label>
            <div class="dev-dialog-path">
              <el-input
                id="vbox-dev-path"
                v-model="devDialogPath"
                type="textarea"
                :rows="3"
                resize="vertical"
                placeholder="包含 plugin.json 的项目目录；可点击「选择目录」一次选择多个，或每行填写一个目录"
                :disabled="devDialogBusy"
              />
              <el-button :disabled="devDialogBusy" @click="pickDevDialogDirs">选择目录</el-button>
            </div>
          </template>
          <template v-else>
            <p class="remote-hint">目录：<code>{{ devDialogPath }}</code></p>
          </template>
          <label class="remote-label" for="vbox-dev-server">Dev Server 地址（可选）</label>
          <el-input
            id="vbox-dev-server"
            v-model="devDialogServer"
            placeholder="http://localhost:5173"
            clearable
            :disabled="devDialogBusy"
          />
          <p class="remote-hint">
            仅支持 <code>http://localhost</code> 或 <code>http://127.0.0.1</code>（可省略
            <code>http://</code>）。留空时优先使用 <code>plugin.json</code> 的
            <code>dev.url</code>，否则加载目录中的 <code>dist</code> 构建产物。一次添加多个目录时请留空，
            添加后可在列表中逐个设置。
          </p>
        </div>
        <template #footer>
          <el-button :disabled="devDialogBusy" @click="devDialogOpen = false">取消</el-button>
          <el-button
            type="primary"
            :loading="devDialogBusy"
            :disabled="!canSubmitDevDialog"
            @click="submitDevDialog"
          >
            {{ devDialogMode === 'add' ? '添加' : '保存' }}
          </el-button>
        </template>
      </el-dialog>

      <el-dialog
        v-model="ratingDialogOpen"
        title="插件分级设置"
        class="pc-rating-dialog pc-dialog dlg-sm"
        align-center
        append-to-body
        :close-on-click-modal="!showR18Busy"
        :close-on-press-escape="!showR18Busy"
        :show-close="!showR18Busy"
      >
        <div class="remote-body">
          <div class="pc-perm-list pc-rating-list">
            <div class="pc-perm-row">
              <div class="pc-perm-text">
                <span class="pc-perm-name">显示 R18 插件</span>
                <code class="pc-perm-code">
                  默认关闭；开启后才会在插件市场、已安装、开发者模式和侧边栏显示声明为 R18 的插件
                </code>
              </div>
              <el-switch
                :model-value="overview.showR18"
                :disabled="showR18Busy"
                size="small"
                aria-label="显示 R18 插件"
                @change="(value) => requestShowR18Change(Boolean(value))"
              />
            </div>
          </div>
        </div>
        <template #footer>
          <el-button :disabled="showR18Busy" @click="ratingDialogOpen = false">完成</el-button>
        </template>
      </el-dialog>

      <el-dialog
        v-model="legalDialogOpen"
        title="开启 R18 插件显示"
        class="pc-dialog dlg-md"
        align-center
        append-to-body
        :close-on-click-modal="!showR18Busy"
        :close-on-press-escape="!showR18Busy"
        :show-close="!showR18Busy"
      >
        <div class="pc-legal-notice">
          <p>开启「显示 R18 插件」前，请仔细阅读并确认以下协议与法律法规提示：</p>
          <ol>
            <li>你已阅读并同意遵守所在国家/地区的法律法规及平台规则，不利用插件从事任何违法违规活动。</li>
            <li>插件及其内容由第三方提供，VBox 不提供任何内容，也不对第三方插件内容承担责任。</li>
            <li>你应自行判断插件内容的合法性与适宜性，并承担使用插件产生的一切风险与后果。</li>
            <li>请妥善保管设备，避免未成年人接触不适宜的内容；因未妥善管理造成的后果由你自行承担。</li>
            <li>R18 插件可能包含仅限成年人浏览的内容，请确认你已年满 18 周岁，并遵守当地关于成人内容的全部法律法规。</li>
          </ol>
          <p>点击「确定」即表示你已阅读、理解并同意上述协议及法律法规要求。</p>
        </div>
        <template #footer>
          <el-button :disabled="showR18Busy" @click="cancelLegalShowR18">取消</el-button>
          <el-button type="primary" :loading="showR18Busy" @click="confirmLegalShowR18">
            确定
          </el-button>
        </template>
      </el-dialog>
</template>

<style scoped>
/* 插件中心内容页：使用 VBox 标准内容区固定布局（padding / 圆角卡片），保留标题栏与主侧边栏 */
.plugin-center {
  color: var(--text);
}

.plugin-center-shell {
  display: flex;
  flex: 1 1 auto;
  width: 100%;
  height: 100%;
  min-width: 0;
  min-height: 0;
  overflow: hidden;
  border: 1px solid var(--border-light);
  border-radius: var(--radius-xl);
  background: var(--surface-card);
  box-shadow: var(--shadow-1);
}

/* —— 左侧菜单：分类 / 侧栏插件管理 / 仓库 / 开发者 / 文档 —— */
.pc-side {
  display: flex;
  flex-direction: column;
  flex: none;
  width: 264px;
  min-height: 0;
  border-right: 1px solid var(--border-light);
  background: color-mix(in srgb, var(--shell-bg) 86%, var(--surface));
}

.pc-side-head {
  display: flex;
  align-items: center;
  flex: none;
  height: 68px;
  padding: 0 18px;
}

.pc-brand {
  display: flex;
  align-items: center;
  gap: 10px;
  min-width: 0;
}

.pc-brand-badge {
  display: grid;
  place-items: center;
  flex: none;
  width: 36px;
  height: 36px;
  border-radius: 11px;
  background: var(--accent-weak);
  color: var(--accent);
}

.pc-brand-text {
  display: flex;
  flex-direction: column;
  min-width: 0;
  gap: 2px;
}

.pc-brand-text strong {
  color: var(--text-strong);
  font-size: 15px;
  font-weight: 650;
  letter-spacing: 0.2px;
}

.pc-brand-text span {
  color: var(--text-muted);
  font-size: 11px;
  white-space: nowrap;
}

.pc-side-scroll {
  flex: 1;
  min-height: 0;
}

.pc-side-scroll :deep(.el-scrollbar__view) {
  padding: 4px 10px 12px;
}

.pc-side-body {
  display: flex;
  flex-direction: column;
  gap: 16px;
}

.pc-nav-section {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.pc-nav-label-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 0 8px 2px 10px;
}

.pc-nav-label {
  margin: 0;
  padding: 0 10px 4px;
  color: var(--text-faint);
  font-size: 11px;
  font-weight: 600;
  letter-spacing: 0.08em;
}

.pc-nav-label-row .pc-nav-label {
  padding: 0;
}

.pc-nav-item {
  display: flex;
  align-items: center;
  gap: 9px;
  width: 100%;
  height: 34px;
  padding: 0 10px;
  border: 0;
  border-radius: var(--radius-md);
  background: transparent;
  color: var(--text-regular);
  font: inherit;
  font-size: 13px;
  text-align: left;
  cursor: pointer;
  transition:
    background-color 0.15s var(--ease),
    color 0.15s var(--ease);
}

.pc-nav-item > span:nth-child(2) {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.pc-nav-item:hover {
  background: var(--surface-2);
  color: var(--text-strong);
}

.pc-nav-item.is-active {
  background: var(--accent-weak);
  color: var(--accent);
  font-weight: 600;
}

.pc-nav-item.is-active :deep(.solar-icon) {
  color: var(--accent);
}

.pc-nav-count {
  flex: none;
  min-width: 20px;
  padding: 1px 6px;
  border-radius: var(--radius-pill);
  background: var(--surface-2);
  color: var(--text-muted);
  font-size: 11px;
  font-weight: 500;
  line-height: 1.5;
  text-align: center;
}

.pc-nav-count.is-accent {
  background: var(--accent);
  color: var(--text-on-accent);
  font-weight: 650;
}

.pc-nav-item.is-active .pc-nav-count {
  background: color-mix(in srgb, var(--accent) 18%, transparent);
  color: var(--accent);
}

.pc-nav-item.is-active .pc-nav-count.is-accent {
  background: var(--accent);
  color: var(--text-on-accent);
}

.pc-mini-link {
  padding: 0;
  border: 0;
  background: transparent;
  color: var(--text-muted);
  font: inherit;
  font-size: 11px;
  cursor: pointer;
}

.pc-mini-link:hover {
  color: var(--accent);
}

.pc-sidebar-section {
  padding-top: 2px;
  border-top: 1px solid var(--border-lighter);
}

.pc-sidebar-hint {
  margin: 0;
  padding: 0 10px 6px;
  color: var(--text-faint);
  font-size: 11px;
  line-height: 1.5;
}

.pc-nav-manage {
  display: flex;
  flex-direction: column;
  gap: 2px;
  margin: 0;
  padding: 0;
  list-style: none;
}

.pc-nav-row {
  position: relative;
  display: flex;
  align-items: center;
  gap: 6px;
  min-height: 34px;
  padding: 0 4px 0 2px;
  border-radius: var(--radius-md);
  transition: background-color 0.15s var(--ease);
}

.pc-nav-row:hover {
  background: var(--surface-2);
}

.pc-nav-row.is-pinned {
  background: color-mix(in srgb, var(--accent) 7%, transparent);
}

.pc-nav-row.is-hidden {
  opacity: 0.58;
}

.pc-nav-row.is-dragging {
  opacity: 0.4;
}

.pc-nav-row.is-drop-before::before,
.pc-nav-row.is-drop-after::after {
  content: '';
  position: absolute;
  left: 4px;
  right: 4px;
  z-index: 2;
  height: 2px;
  border-radius: var(--radius-pill);
  background: var(--accent);
  pointer-events: none;
}

.pc-nav-row.is-drop-before::before {
  top: -2px;
}

.pc-nav-row.is-drop-after::after {
  bottom: -2px;
}

.pc-nav-grip {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex: none;
  width: 16px;
  color: var(--text-faint);
  cursor: grab;
}

.pc-nav-row:active .pc-nav-grip {
  cursor: grabbing;
}

.pc-nav-icon {
  display: grid;
  place-items: center;
  flex: none;
  width: 24px;
  height: 24px;
  overflow: hidden;
  border-radius: 7px;
  background: var(--surface-2);
  color: var(--text-muted);
}

.pc-nav-icon img {
  width: 100%;
  height: 100%;
  object-fit: cover;
}

.pc-nav-name {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  color: var(--text-regular);
  font-size: 12.5px;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.pc-nav-action {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex: none;
  width: 24px;
  height: 24px;
  padding: 0;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: var(--text-faint);
  cursor: pointer;
  transition:
    background-color 0.15s var(--ease),
    color 0.15s var(--ease);
}

.pc-nav-action:hover {
  background: var(--surface-3);
  color: var(--accent);
}

.pc-nav-action.is-active {
  color: var(--accent);
}

.pc-sidebar-empty,
.pc-sidebar-footnote {
  margin: 4px 10px 0;
  color: var(--text-faint);
  font-size: 11px;
  line-height: 1.6;
}

.pc-side-foot {
  display: flex;
  flex-direction: column;
  flex: none;
  gap: 2px;
  padding: 10px 10px 14px;
  border-top: 1px solid var(--border-light);
}

.pc-side-meta {
  margin: 8px 10px 0;
  color: var(--text-faint);
  font-family: var(--font-mono);
  font-size: 10.5px;
  letter-spacing: 0.1px;
}

/* —— 右侧主区 —— */
.pc-main {
  display: flex;
  flex: 1;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
  background:
    radial-gradient(circle at 92% -8%, var(--accent-weak), transparent 34%),
    var(--surface-card);
}

.pc-topbar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  flex: none;
  gap: 18px;
  min-height: 68px;
  padding: 12px 22px 12px 26px;
  border-bottom: 1px solid var(--border-lighter);
  background: color-mix(in srgb, var(--surface-card) 84%, transparent);
  backdrop-filter: blur(16px);
  -webkit-backdrop-filter: blur(16px);
}

.pc-topbar-title {
  min-width: 0;
}

.pc-topbar-title h1 {
  margin: 0;
  color: var(--text-strong);
  font-size: 20px;
  font-weight: 680;
  line-height: 1.3;
  letter-spacing: 0.2px;
}

.pc-topbar-title p {
  margin: 3px 0 0;
  overflow: hidden;
  color: var(--text-muted);
  font-size: 12px;
  line-height: 1.5;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.pc-topbar-actions {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  justify-content: flex-end;
  gap: 8px;
  flex: none;
}

.pc-search {
  width: 240px;
}

.pc-icon-btn,
.pc-text-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  height: 34px;
  border: 1px solid var(--border-light);
  border-radius: var(--radius-md);
  background: var(--surface);
  color: var(--text-regular);
  font: inherit;
  font-size: 12.5px;
  cursor: pointer;
  transition:
    background-color 0.15s var(--ease),
    border-color 0.15s var(--ease),
    color 0.15s var(--ease),
    box-shadow 0.15s var(--ease);
}

.pc-icon-btn {
  width: 34px;
  padding: 0;
}

.pc-text-btn {
  padding: 0 12px;
  white-space: nowrap;
}

.pc-icon-btn:hover:not(:disabled),
.pc-text-btn:hover:not(:disabled) {
  border-color: var(--accent);
  background: var(--accent-weak);
  color: var(--accent);
}

.pc-icon-btn:focus-visible,
.pc-text-btn:focus-visible,
.pc-link:focus-visible,
.pc-mini-link:focus-visible,
.pc-nav-item:focus-visible,
.pc-nav-action:focus-visible {
  outline: none;
  box-shadow: var(--ring);
}

.pc-icon-btn:disabled,
.pc-text-btn:disabled,
.pc-link:disabled {
  opacity: 0.5;
  cursor: default;
}

.pc-close-btn {
  border-color: transparent;
  background: transparent;
}

.pc-close-btn:hover:not(:disabled) {
  border-color: var(--border-light);
  background: var(--surface-2);
  color: var(--text-strong);
}

.pc-content-scroll {
  flex: 1;
  min-height: 0;
}

.pc-content-scroll :deep(.el-scrollbar__view) {
  min-height: 100%;
}

.pc-content {
  display: flex;
  flex-direction: column;
  gap: var(--space-4);
  min-height: 100%;
  box-sizing: border-box;
  padding: 22px 26px 34px;
}

.pc-alerts {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.pc-loading {
  padding: 60px 0;
  color: var(--text-muted);
  font-size: 13px;
  text-align: center;
}

.pc-empty {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 8px;
  min-height: 320px;
  padding: 48px 24px;
  border: 1px dashed var(--border-light);
  border-radius: var(--radius-lg);
  background: color-mix(in srgb, var(--surface) 55%, transparent);
  text-align: center;
}

.pc-empty-icon {
  display: grid;
  place-items: center;
  width: 58px;
  height: 58px;
  margin-bottom: 4px;
  border-radius: 18px;
  background: var(--surface-2);
  color: var(--text-muted);
}

.pc-empty h3 {
  margin: 0;
  color: var(--text-strong);
  font-size: 15px;
  font-weight: 600;
}

.pc-empty p {
  max-width: 46ch;
  margin: 0;
  color: var(--text-muted);
  font-size: 12px;
  line-height: 1.7;
}

.pc-empty code,
.pc-panel code {
  padding: 1px 5px;
  border-radius: 4px;
  background: var(--surface-2);
  font-family: var(--font-mono);
  font-size: 11.5px;
}

/* —— 标准页面顶部筛选 / 工具 —— */
.pc-toolbar-stats {
  font-size: 12px;
  color: var(--text-muted);
  font-variant-numeric: tabular-nums;
}

.pc-dev-versions {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  margin-top: 8px;
}

.pc-category-select {
  flex: none;
  width: max-content;
  min-width: 132px;
  max-width: 220px;
}

.pc-category-select :deep(.el-select__wrapper) {
  box-sizing: border-box;
  height: 40px;
  min-height: 40px;
  padding: 0 12px;
  border: 0;
  border-radius: var(--radius-pill);
  background: var(--surface-card);
  box-shadow: var(--shadow-1) !important;
  line-height: 1;
}

.pc-category-select :deep(.el-select__wrapper.is-focused) {
  box-shadow: var(--ring), var(--shadow-1) !important;
}

.pc-select-label {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
  color: var(--text-regular);
  font-size: 13px;
}

.pc-select-label span {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.pc-search-pill {
  flex: none;
  width: 190px;
}

.pc-search-pill :deep(.el-input__wrapper) {
  box-sizing: border-box;
  height: 40px;
  padding: 0 12px;
  border: 0;
  border-radius: var(--radius-pill);
  background: var(--surface-card);
  box-shadow: var(--shadow-1) !important;
}

.pc-search-pill :deep(.el-input__wrapper.is-focus) {
  box-shadow: var(--ring), var(--shadow-1) !important;
}

.pc-sidebar-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
  margin: 0;
  padding: 0;
  list-style: none;
}

.pc-sidebar-row {
  position: relative;
  display: flex;
  align-items: center;
  gap: 10px;
  min-height: 54px;
  padding: 8px 14px 8px 8px;
  border: 1px solid var(--border-light);
  border-radius: var(--radius-lg);
  background: var(--surface-card);
  box-shadow: var(--shadow-1);
  cursor: grab;
  user-select: none;
  transition:
    border-color 0.15s var(--ease),
    box-shadow 0.15s var(--ease),
    opacity 0.15s var(--ease);
}

.pc-sidebar-row.is-dragging {
  cursor: grabbing;
}

.pc-sidebar-row:hover {
  box-shadow: var(--shadow-2);
}

.pc-sidebar-row.is-pinned {
  border-color: var(--edge-accent);
}

.pc-sidebar-row.is-hidden {
  opacity: 0.62;
}

.pc-sidebar-row.is-dragging {
  opacity: 0.4;
}

.pc-sidebar-row.is-drop-before::before,
.pc-sidebar-row.is-drop-after::after {
  content: '';
  position: absolute;
  left: 12px;
  right: 12px;
  z-index: 2;
  height: 2px;
  border-radius: var(--radius-pill);
  background: var(--accent);
  pointer-events: none;
}

.pc-sidebar-row.is-drop-before::before {
  top: -5px;
}

.pc-sidebar-row.is-drop-after::after {
  bottom: -5px;
}

.pc-sidebar-icon {
  display: grid;
  place-items: center;
  flex: none;
  width: 30px;
  height: 30px;
  overflow: hidden;
  border-radius: 9px;
  background: var(--surface-2);
  color: var(--accent);
}

.pc-sidebar-icon img {
  width: 100%;
  height: 100%;
  object-fit: cover;
}

.pc-sidebar-name {
  flex: none;
  max-width: 32%;
  overflow: hidden;
  color: var(--text-strong);
  font-size: 13px;
  font-weight: 600;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.pc-sidebar-source {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  color: var(--text-muted);
  font-size: 12px;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.pc-sidebar-row .vbox-btn--quiet.is-active {
  background: var(--accent-weak);
  color: var(--accent);
}

.pc-sidebar-row .vbox-btn--quiet {
  padding: 0 var(--space-2);
}

.pc-sidebar-footnote {
  margin: 0;
  color: var(--text-muted);
  font-size: 12px;
}

/* —— 插件卡片网格 —— */
.pc-grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(300px, 1fr));
  gap: 14px;
  align-content: start;
}

.pc-card {
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-width: 0;
  padding: 16px;
  border: 1px solid var(--border-light);
  border-radius: var(--radius-lg);
  background: var(--surface);
  box-shadow: var(--shadow-1);
  transition:
    border-color 0.16s var(--ease),
    box-shadow 0.16s var(--ease),
    transform 0.16s var(--ease);
}

.pc-card:hover {
  border-color: var(--edge-accent);
  box-shadow: var(--shadow-2);
  transform: translateY(-1px);
}

.pc-card.is-update {
  border-color: color-mix(in srgb, var(--accent) 32%, var(--border-light));
}

.pc-card-head {
  display: flex;
  align-items: flex-start;
  gap: 12px;
  min-width: 0;
}

.pc-card-icon {
  display: grid;
  place-items: center;
  flex: none;
  width: 50px;
  height: 50px;
  overflow: hidden;
  border: 1px solid var(--border-lighter);
  border-radius: 14px;
  background:
    linear-gradient(145deg, var(--surface-2), var(--accent-weak));
  color: var(--accent);
}

.pc-card-icon img {
  width: 100%;
  height: 100%;
  object-fit: cover;
}

.pc-card-title {
  min-width: 0;
  flex: 1;
}

.pc-card-name-row {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px;
  min-width: 0;
}

.pc-card-name-row h3 {
  max-width: 100%;
  margin: 0;
  overflow: hidden;
  color: var(--text-strong);
  font-size: 14.5px;
  font-weight: 650;
  line-height: 1.35;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.pc-card-byline {
  margin: 4px 0 0;
  color: var(--text-muted);
  font-size: 11.5px;
  line-height: 1.45;
}

.pc-card-byline span + span {
  margin-left: 4px;
}

.pc-card-desc {
  display: -webkit-box;
  min-height: 40px;
  margin: 0;
  overflow: hidden;
  color: var(--text-regular);
  font-size: 12px;
  line-height: 1.65;
  overflow-wrap: anywhere;
  -webkit-box-orient: vertical;
  -webkit-line-clamp: 2;
}

.pc-card-tags {
  display: flex;
  flex-wrap: wrap;
  gap: 5px;
  min-height: 20px;
}

.pc-chip {
  display: inline-flex;
  align-items: center;
  height: 20px;
  padding: 0 7px;
  border: 1px solid var(--border-lighter);
  border-radius: 5px;
  background: var(--surface-2);
  color: var(--text-muted);
  font-size: 10.5px;
  line-height: 1;
  white-space: nowrap;
}

.pc-chip.is-category {
  border-color: transparent;
  background: var(--accent-weak);
  color: var(--accent);
  font-weight: 500;
}

.pc-chip.is-button {
  border: 1px solid var(--border-light);
  background: var(--surface);
  cursor: pointer;
  transition:
    border-color 0.15s var(--ease),
    color 0.15s var(--ease);
}

.pc-chip.is-button:hover {
  border-color: var(--accent);
  color: var(--accent);
}

.pc-chip.is-new {
  border-color: var(--accent);
  background: var(--accent-weak);
  color: var(--accent);
}

.pc-pill {
  display: inline-flex;
  align-items: center;
  height: 19px;
  padding: 0 7px;
  border: 1px solid var(--border-lighter);
  border-radius: var(--radius-pill);
  background: var(--surface-2);
  color: var(--text-muted);
  font-size: 10.5px;
  font-weight: 500;
  line-height: 1;
  white-space: nowrap;
}

.pc-pill.is-success {
  border-color: transparent;
  background: var(--success-weak);
  color: var(--success);
}

.pc-pill.is-accent {
  border-color: transparent;
  background: var(--accent-weak);
  color: var(--accent);
}

.pc-pill.is-warning {
  border-color: transparent;
  background: var(--warning-weak);
  color: var(--warning);
}

.pc-pill.is-danger {
  border-color: transparent;
  background: var(--danger-weak);
  color: var(--danger);
}

.pc-pill.is-r18 {
  border-color: transparent;
  background: var(--danger);
  color: #fff;
  font-weight: 700;
  letter-spacing: 0.3px;
}

.pc-legal-notice {
  display: flex;
  flex-direction: column;
  gap: 10px;
  color: var(--text-regular);
  font-size: 12.5px;
  line-height: 1.75;
}

.pc-legal-notice p {
  margin: 0;
}

.pc-legal-notice ol {
  display: flex;
  flex-direction: column;
  gap: 6px;
  margin: 0;
  padding-left: 18px;
}

.pc-card-foot {
  display: flex;
  align-items: center;
  justify-content: space-between;
  flex-wrap: wrap;
  gap: 8px;
  margin-top: auto;
  padding-top: 10px;
  border-top: 1px solid var(--border-lighter);
}

.pc-card-meta {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px 10px;
  min-width: 0;
  color: var(--text-faint);
  font-size: 11px;
}

.pc-card-actions {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px;
  margin-left: auto;
}

.pc-link {
  display: inline-flex;
  align-items: center;
  gap: 3px;
  padding: 0;
  border: 0;
  background: transparent;
  color: var(--accent);
  font: inherit;
  font-size: 11.5px;
  cursor: pointer;
}

.pc-link:hover:not(:disabled) {
  text-decoration: underline;
}

.pc-link.is-danger {
  color: var(--danger);
}

.pc-card-manage {
  display: flex;
  align-items: center;
  gap: 8px;
  padding-top: 10px;
  border-top: 1px solid var(--border-lighter);
}

.pc-manage-label {
  color: var(--text-muted);
  font-size: 11.5px;
}

.pc-manage-spacer {
  flex: 1;
}

.pc-card-details {
  padding: 12px;
  border: 1px solid var(--border-lighter);
  border-radius: var(--radius-md);
  background: var(--surface-inset);
}

.pc-detail-grid {
  display: grid;
  grid-template-columns: max-content minmax(0, 1fr);
  gap: 6px 12px;
  margin: 0;
  font-size: 11.5px;
}

.pc-detail-grid dt {
  color: var(--text-muted);
  white-space: nowrap;
}

.pc-detail-grid dd {
  margin: 0;
  color: var(--text-regular);
  overflow-wrap: anywhere;
}

.pc-detail-grid dd.is-break {
  word-break: break-word;
}

.pc-detail-settings-entry {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  margin-top: 12px;
  padding-top: 12px;
  border-top: 1px solid var(--border-lighter);
}

.pc-detail-settings-text {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}

.pc-detail-settings-text strong {
  color: var(--text-strong);
  font-size: 12.5px;
  font-weight: 600;
}

.pc-detail-settings-text span,
.pc-setting-hint {
  margin: 0;
  color: var(--text-muted);
  font-size: 11.5px;
  line-height: 1.55;
}

/* —— 插件设置弹窗 —— */
.pc-settings-dialog__head {
  display: flex;
  align-items: center;
  gap: 12px;
}

.pc-settings-dialog__icon {
  display: grid;
  place-items: center;
  flex: none;
  width: 32px;
  height: 32px;
  color: var(--accent);
}

.pc-settings-dialog__title {
  min-width: 0;
}

.pc-settings-dialog__title h3 {
  margin: 0;
  color: var(--text-strong);
  font-size: 15px;
  font-weight: 650;
}

.pc-settings-dialog__title p {
  margin: 3px 0 0;
  color: var(--text-muted);
  font-size: 12px;
  overflow-wrap: anywhere;
}

.pc-settings-dialog__body {
  display: flex;
  flex-direction: column;
  gap: 16px;
}

.pc-settings-dialog__intro {
  margin: 0;
  color: var(--text-muted);
  font-size: 12px;
  line-height: 1.6;
}

.pc-dialog-section {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding-top: 16px;
  border-top: 1px solid var(--border-lighter);
}

.pc-dialog-section__head {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  gap: 10px;
}

.pc-dialog-section__title {
  color: var(--text-strong);
  font-size: 12.5px;
  font-weight: 650;
}

.pc-dialog-section__desc,
.pc-dialog-section__count {
  color: var(--text-muted);
  font-size: 11.5px;
}

.pc-mode-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 8px;
}

.pc-mode-card {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  min-width: 0;
  padding: 9px 10px;
  border: 1px solid var(--border-lighter);
  border-radius: 10px;
  background: transparent;
  color: inherit;
  text-align: left;
  cursor: pointer;
  transition: border-color 0.15s ease;
}

.pc-mode-card:hover:not(:disabled) {
  border-color: var(--accent);
}

.pc-mode-card.is-active {
  border-color: var(--accent);
}

.pc-mode-card:disabled {
  cursor: not-allowed;
  opacity: 0.65;
}

.pc-mode-card__dot {
  display: grid;
  place-items: center;
  flex: none;
  width: 14px;
  height: 14px;
  margin-top: 2px;
  border: 1.5px solid var(--border-light);
  border-radius: 50%;
  background: var(--surface);
}

.pc-mode-card.is-active .pc-mode-card__dot {
  border-color: var(--accent);
}

.pc-mode-card__dot span {
  display: none;
  width: 7px;
  height: 7px;
  border-radius: 50%;
  background: var(--accent);
}

.pc-mode-card.is-active .pc-mode-card__dot span {
  display: block;
}

.pc-mode-card__text {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}

.pc-mode-card__label {
  color: var(--text-strong);
  font-size: 12px;
  font-weight: 600;
}

.pc-mode-card__desc {
  color: var(--text-muted);
  font-size: 11px;
  line-height: 1.45;
}

.pc-dialog-proxy-input {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.pc-perm-list {
  display: flex;
  flex-direction: column;
  border-top: 1px solid var(--border-lighter);
}

.pc-perm-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 8px 2px;
  border-bottom: 1px solid var(--border-lighter);
}

.pc-rating-list {
  border-top: 0;
}

.pc-rating-list .pc-perm-row:first-child {
  padding-top: 4px;
}

.pc-rating-list .pc-perm-row:last-child {
  border-bottom: 0;
  padding-bottom: 4px;
}

.pc-perm-text {
  display: flex;
  flex-direction: column;
  gap: 1px;
  min-width: 0;
}

.pc-perm-name {
  color: var(--text-regular);
  font-size: 12px;
}

.pc-perm-code {
  color: var(--text-muted);
  font-family: var(--font-mono);
  font-size: 10.5px;
}

/* —— 仓库 / 开发者 / 文档面板 —— */
.pc-panel {
  display: flex;
  flex: 1 1 auto;
  flex-direction: column;
  gap: 16px;
  min-width: 0;
  min-height: 0;
}

.pc-section-head {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  flex-wrap: wrap;
  gap: 12px;
}

.pc-section-head h2 {
  margin: 0;
  color: var(--text-strong);
  font-size: 15px;
  font-weight: 650;
}

.pc-section-head p {
  margin: 4px 0 0;
  color: var(--text-muted);
  font-size: 12px;
  line-height: 1.6;
}

.pc-head-actions {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}

.pc-repo-list {
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.pc-repo-card {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 16px;
  border: 1px solid var(--border-light);
  border-radius: var(--radius-lg);
  background: var(--surface);
  box-shadow: var(--shadow-1);
}

.pc-repo-head {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 12px;
}

.pc-repo-title {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
  min-width: 0;
}

.pc-repo-url {
  min-width: 0;
  color: var(--text-muted);
  font-family: var(--font-mono);
  font-size: 11px;
  overflow-wrap: anywhere;
}

.pc-repo-summary {
  margin: 0;
  color: var(--text-muted);
  font-size: 12px;
}

.pc-repo-chips {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.pc-dev-list {
  display: flex;
  flex-direction: column;
  gap: 10px;
  margin: 0;
  padding: 0;
  list-style: none;
}

.pc-dev-card {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  flex-wrap: wrap;
  gap: 12px 18px;
  padding: 14px 16px;
  border: 1px solid var(--border-light);
  border-radius: var(--radius-lg);
  background: var(--surface);
}

.pc-dev-main {
  display: flex;
  flex: 1;
  align-items: flex-start;
  gap: 12px;
  min-width: 260px;
}

.pc-dev-icon {
  width: 44px;
  height: 44px;
  border-radius: 12px;
}

.pc-dev-text {
  display: flex;
  flex: 1;
  flex-direction: column;
  gap: 5px;
  min-width: 0;
}

.pc-dev-title {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px;
}

.pc-dev-title strong {
  color: var(--text-strong);
  font-size: 13.5px;
  font-weight: 650;
}

.pc-dev-meta {
  margin: 0;
  color: var(--text-muted);
  font-family: var(--font-mono);
  font-size: 11px;
  overflow-wrap: anywhere;
}

.pc-dev-path {
  margin: 0;
  color: var(--text-faint);
  font-family: var(--font-mono);
  font-size: 11px;
  overflow-wrap: anywhere;
}

.pc-dev-desc {
  display: -webkit-box;
  margin: 0;
  overflow: hidden;
  color: var(--text-muted);
  font-size: 12px;
  line-height: 1.6;
  -webkit-box-orient: vertical;
  -webkit-line-clamp: 2;
}

.pc-dev-actions {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
}

.pc-settings-dialog__footer {
  display: flex;
  justify-content: flex-end;
  gap: 8px;
}

.pc-docs-panel {
  min-height: 100%;
}

/* —— 弹窗内容 —— */
.preview-body {
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.preview-head {
  display: flex;
  align-items: center;
  gap: 12px;
}

.preview-icon {
  display: grid;
  place-items: center;
  flex: none;
  width: 48px;
  height: 48px;
  overflow: hidden;
  border: 1px solid var(--border-lighter);
  border-radius: 14px;
  background: var(--surface-2);
  color: var(--accent);
}

.preview-icon img {
  width: 100%;
  height: 100%;
  object-fit: cover;
}

.preview-title-text {
  min-width: 0;
}

.preview-name {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
  margin: 0;
  color: var(--text-strong);
  font-size: 15px;
  font-weight: 600;
}

.preview-sub {
  margin: 3px 0 0;
  color: var(--text-muted);
  font-size: 12px;
  overflow-wrap: anywhere;
}

.preview-grid {
  display: grid;
  grid-template-columns: max-content minmax(0, 1fr);
  gap: 6px 14px;
  font-size: 12px;
}

.preview-grid-label {
  color: var(--text-muted);
}

.preview-grid-value {
  color: var(--text-regular);
  overflow-wrap: anywhere;
}

.preview-grid-value.is-break {
  word-break: break-word;
}

.preview-block {
  min-width: 0;
}

.preview-label {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px;
  margin: 0 0 6px;
  color: var(--text-regular);
  font-size: 12px;
  font-weight: 600;
}

.preview-new {
  color: var(--accent);
  font-size: 11px;
  font-weight: 500;
}

.preview-none {
  color: var(--text-faint);
  font-size: 12px;
}

.preview-hosts {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.preview-host {
  padding: 1px 6px;
  border: 1px solid var(--border-lighter);
  border-radius: 4px;
  background: var(--surface-2);
  color: var(--text-regular);
  font-family: var(--font-mono);
  font-size: 11px;
  line-height: 1.6;
  overflow-wrap: anywhere;
}

.preview-host.is-new {
  border-color: var(--accent);
  background: var(--accent-weak);
  color: var(--accent);
}

.preview-desc {
  margin: 0;
  color: var(--text-regular);
  font-size: 12px;
  line-height: 1.7;
  overflow-wrap: anywhere;
}

.preview-note {
  margin: 0;
  color: var(--text-muted);
  font-size: 12px;
  line-height: 1.65;
}

.remote-body {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.remote-hint {
  margin: 0;
  color: var(--text-muted);
  font-size: 12px;
  line-height: 1.65;
}

.remote-label {
  margin-top: 6px;
  color: var(--text-regular);
  font-size: 13px;
}

.dev-dialog-path {
  display: flex;
  align-items: flex-start;
  gap: var(--space-2);
}

.dev-dialog-path :deep(.el-textarea) {
  flex: 1 1 auto;
}

.dev-dialog-path :deep(.el-button) {
  flex: none;
}

.is-spinning {
  animation: pc-spin 0.85s linear infinite;
}

@keyframes pc-spin {
  to {
    transform: rotate(360deg);
  }
}

@media (max-width: 1120px) {
  .pc-search {
    width: 190px;
  }

  .pc-text-btn span {
    display: none;
  }

  .pc-text-btn {
    width: 34px;
    padding: 0;
  }
}

@media (max-width: 900px) {
  .pc-side {
    width: 224px;
  }

  .pc-topbar {
    align-items: flex-start;
    flex-direction: column;
    gap: 10px;
    padding: 14px 16px;
  }

  .pc-topbar-actions {
    justify-content: flex-start;
    width: 100%;
  }

  .pc-search {
    flex: 1;
    width: auto;
    min-width: 160px;
  }

  .pc-content {
    padding: 16px 16px 28px;
  }
}

@media (max-width: 700px) {
  .plugin-center-shell {
    flex-direction: column;
  }

  .pc-side {
    width: 100%;
    max-height: 46vh;
    border-right: 0;
    border-bottom: 1px solid var(--border-light);
  }

  .pc-side-foot {
    display: none;
  }

  .pc-grid {
    grid-template-columns: minmax(0, 1fr);
  }
}

@media (prefers-reduced-motion: reduce) {
  .plugin-center {
    animation: none;
  }

  .pc-card,
  .pc-icon-btn,
  .pc-text-btn,
  .pc-nav-item {
    transition: none;
  }

  .pc-card:hover {
    transform: none;
  }

  .is-spinning {
    animation: none;
  }
}
</style>

<style>
/* el-dialog append-to-body 会 teleport 到 body，scoped 选择器无法命中弹窗外壳。
   统一弹窗规则：使用 base.css 的 dlg-* 宽度档位 + align-center，并限制最大高度 80vh：
   header / footer 固定，内容区在弹窗内滚动。 */
.pc-dialog {
  display: flex;
  flex-direction: column;
  max-height: 80vh;
  overflow: hidden;
}

.pc-dialog .el-dialog__header,
.pc-dialog .el-dialog__footer {
  flex: 0 0 auto;
}

.pc-dialog .el-dialog__body {
  flex: 1 1 auto;
  min-height: 0;
  overflow-y: auto;
  overscroll-behavior: contain;
}

.pc-rating-dialog .el-dialog__body {
  padding-top: 8px;
  padding-bottom: 8px;
}
</style>
