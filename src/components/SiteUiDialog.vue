<!-- 站点配置中心：把 JVM 车道里 jar 蜘蛛的 Android 弹窗渲染成 VBox 自己的弹窗 -->
<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import SolarIcon from '@/components/SolarIcon.vue'
import HintBar from '@/components/HintBar.vue'
import SiteUiViewTree from '@/components/SiteUiViewTree.vue'
import { useUiStore } from '@/store/ui'
import * as api from '@/api'
import type { UiEvent, UiNode } from '@/api/siteUi'

const props = defineProps<{
  /** 后端会话 id（site_ui_open 的返回） */
  sessionId: string
  /** 站点名（弹窗标题展示） */
  siteName: string
  /** 打开后自动执行的动作（列表页按钮条目传入；设置页默认 login） */
  initialAction?: string
  /** 精简模式：隐藏动作选择/事件调试信息，只渲染成原生弹窗的样子（列表页使用） */
  compact?: boolean
}>()

const emit = defineEmits<{
  (e: 'close'): void
}>()

/** 常用动作：登录 / 切换线路 / 线程 / 备份（AAConfig 配置中心支持这些） */
const ACTION_PRESETS = [
  { value: 'login', label: '网盘登录（login）' },
  { value: 'switch', label: '切换线路（switch）' },
  { value: 'thread', label: '线程设置（thread）' },
  { value: 'backup', label: '备份配置（backup）' },
]

/** 打开时默认执行的动作（来自列表项 `action`，缺省 login） */
const defaultAction = (props.initialAction ?? '').trim() || 'login'

const ui = useUiStore()
const visible = ref(true)
const events = ref<UiEvent[]>([])
const action = ref(defaultAction)
const busy = ref(false)
const busyText = ref('')
const error = ref('')

/* ---------------- 弹窗外顶部的操作提示（淡入淡出，最短显示 800ms） ---------------- */
const hintVisible = ref(false)
const hintText = ref('')
let hintShownAt = 0
let hintTimer: number | undefined

function showHint(text: string) {
  hintText.value = text
  hintVisible.value = true
  hintShownAt = Date.now()
  if (hintTimer !== undefined) {
    window.clearTimeout(hintTimer)
    hintTimer = undefined
  }
}

function hideHint() {
  const remain = Math.max(0, 800 - (Date.now() - hintShownAt))
  if (hintTimer !== undefined) window.clearTimeout(hintTimer)
  hintTimer = window.setTimeout(() => {
    hintVisible.value = false
    hintTimer = undefined
  }, remain)
}

// busy 一变化就更新顶部提示：操作开始时淡入，结束后至少保留 800ms 再淡出
watch([busy, busyText], ([isBusy, text]) => {
  if (isBusy && text) showHint(text)
  else if (!isBusy) hideHint()
})
/** 蜘蛛 `action()` 的文本回执（没有弹窗时用它向用户反馈，如「已清除」） */
const resultText = ref('')

/** 输入框草稿：`事件id:节点下标` → 文本（fill 不重新弹窗，本地先记住用户输入） */
const drafts = ref<Record<string, string>>({})

/** 空事件：`current` 永远有值，模板里不用到处判空 */
const EMPTY_EVENT: UiEvent = {
  id: 0,
  type: '',
  title: null,
  message: null,
  hint: null,
  text: null,
  items: [],
  checked: -1,
  multi: false,
  positive: null,
  negative: null,
  neutral: null,
  viewClass: null,
  viewText: null,
  nodes: 0,
  viewTree: [],
  windowBg: null,
  submitted: false,
}

/** 打开中的弹窗（不含 toast），按 id 升序 */
const dialogs = computed(() => events.value.filter((event) => event.type !== 'toast').sort((a, b) => a.id - b.id))

/** 当前要交互的弹窗（最新一个）；toast 只是提示，不能顶掉弹窗 */
const current = computed<UiEvent>(() => dialogs.value[dialogs.value.length - 1] ?? EMPTY_EVENT)

/** 下层弹窗：TVBox 二级弹窗是「新弹窗盖在旧弹窗上」，旧弹窗仍然可见 */
const underDialog = computed<UiEvent | null>(() =>
  props.compact && dialogs.value.length > 1 ? dialogs.value[dialogs.value.length - 2] ?? null : null,
)

/** 最新一条 toast：作为顶部提示条显示，不替换弹窗 */
const latestToast = computed<UiEvent | null>(() => {
  const toasts = events.value.filter((event) => event.type === 'toast').sort((a, b) => a.id - b.id)
  const toast = toasts[toasts.length - 1]
  if (!toast) return null
  return !current.value.id || toast.id > current.value.id ? toast : null
})

/** 历史弹窗（比当前 id 小）：只展示摘要，避免误点到已经失效的视图树 */
const history = computed(() =>
  dialogs.value.filter((event) => event.id !== current.value.id).sort((a, b) => b.id - a.id),
)

const clickableNodes = (event: UiEvent): UiNode[] =>
  event.viewTree.filter((node) => node.clickable && !node.editable)

const editableNodes = (event: UiEvent): UiNode[] => event.viewTree.filter((node) => node.editable)

/** 当前弹窗是否有可交互结构（行/按钮/输入框）：有则不再铺原始文本，避免一屏字 */
const hasStructured = computed(
  () => clickableNodes(current.value).length > 0 || editableNodes(current.value).length > 0,
)

/** 视图树里第一个可点击节点之前的所有文本：自绘弹窗的标题 / 说明 */
const headerTexts = computed(() => {
  const tree = current.value.viewTree
  const first = tree.find((node) => node.clickable && !node.editable)
  if (!first) return []
  return tree
    .filter((node) => node.i < first.i && !node.editable && (node.text ?? '').trim())
    .map((node) => ({ i: node.i, text: (node.text as string).trim() }))
})

/** 弹窗标题：优先事件 title，其次视图树首个文本（如「网盘登录」） */
const displayTitle = computed(
  () => (current.value.title ?? '').trim() || headerTexts.value[0]?.text || '',
)

/** 已在弹窗外层标题展示的节点：原生渲染时跳过，避免重复 */
const hideTitleIndex = computed(() =>
  displayTitle.value ? (headerTexts.value[0]?.i ?? null) : null,
)

/** 是否用「按 jar 视图树还原」的原生渲染（精简模式 + 有视图树） */
const useNativeTree = computed(
  () =>
    props.compact &&
    current.value.type !== 'toast' &&
    current.value.viewTree.length > 0 &&
    Boolean(current.value.type),
)

/** 根节点是否带 measure/layout 结果（绝对定位渲染） */
const useAbsolute = computed(() => {
  const root = current.value.viewTree[0]
  return Boolean(root && root.bounds && root.bounds.length === 4 && (root.bounds[2] ?? 0) > 0)
})

/** ARGB int → CSS rgba */
function cssArgb(argb: number | null | undefined): string | undefined {
  if (argb == null) return undefined
  const u = argb >>> 0
  const a = ((u >>> 24) & 255) / 255
  if (a === 0) return undefined
  return `rgba(${(u >>> 16) & 255}, ${(u >>> 8) & 255}, ${u & 255}, ${Number(a.toFixed(3))})`
}

/** 事件整体是否是深色弹窗（深色 Window 背景，或大部分文字是浅色） */
function eventDark(event: UiEvent): boolean {
  if (event.windowBg) {
    const u = event.windowBg >>> 0
    const lum = (0.2126 * ((u >>> 16) & 255) + 0.7152 * ((u >>> 8) & 255) + 0.0722 * (u & 255)) / 255
    if (((u >>> 24) & 255) > 200) return lum < 0.45
  }
  const texts = event.viewTree.filter((node) => (node.text ?? '').trim())
  if (!texts.length) return false
  const light = texts.filter((node) => {
    const u = (node.textColor ?? 0) >>> 0
    const lum = (0.2126 * ((u >>> 16) & 255) + 0.7152 * ((u >>> 8) & 255) + 0.0722 * (u & 255)) / 255
    return lum > 0.7
  }).length
  return light * 2 >= texts.length
}

const nativeDark = computed(() => eventDark(current.value))

/** 某条事件的背景（下层弹窗用） */
function envBg(event: UiEvent): Record<string, string> | undefined {
  const bg = cssArgb(event.windowBg)
  if (bg) return { background: bg, overflow: 'hidden' }
  return eventDark(event) ? { background: '#1e1e1e', overflow: 'hidden' } : undefined
}

/** 弹窗 Window 背景（深色底 + 白字的二维码弹窗靠它） */
const nativeBgStyle = computed<Record<string, string> | undefined>(() => {
  const bg = cssArgb(current.value.windowBg)
  if (!bg) return undefined
  return { background: bg, overflow: 'hidden' }
})

/** 弹窗宽度：跟着 measure 出来的内容宽度走 */
const popupStyle = computed<Record<string, string>>(() => {
  if (!props.compact) return { width: '760px' }
  // 还没有弹窗（宿主启动/动作执行中）：收成一个小提示卡，不要撑满一个大白框
  if (!dialogs.value.length) return { width: '260px' }
  const w = current.value.viewTree[0]?.bounds?.[2]
  return { width: `${Math.max(280, (w ?? 640) + 24)}px` }
})

/** 下层弹窗（列表）的位置/宽度：稍微缩小一点，露出边缘表示还在 */
const underStyle = computed<Record<string, string>>(() => {
  const w = underDialog.value?.viewTree[0]?.bounds?.[2] ?? 640
  return {
    width: `${Math.max(280, w + 24)}px`,
    left: '50%',
    top: '50%',
    transform: 'translate(-50%, -50%) translateY(10px) scale(0.965)',
    opacity: '0.55',
    pointerEvents: 'none',
  }
})

/** 节点展示文案：自绘弹窗的行容器本身没 text，用后端给的子树摘要 label */
function nodeLabel(node: UiNode): string {
  const label = (node.label ?? '').trim() || (node.text ?? '').trim()
  return label || `节点#${node.i}`
}

function draftKey(event: UiEvent, node: UiNode): string {
  return `${event.id}:${node.i}`
}

function draftOf(event: UiEvent, node: UiNode): string {
  return drafts.value[draftKey(event, node)] ?? node.text ?? ''
}

function setDraft(event: UiEvent, node: UiNode, text: string) {
  drafts.value = { ...drafts.value, [draftKey(event, node)]: text }
}

/** 是否已经出现过弹窗：出现过之后如果全部被 dismiss（如点「返回」），应自动收起整个面板 */
const sawDialog = ref(false)

/** 空事件防抖：蜘蛛切换层级时会有一瞬间「旧弹窗已 dismiss、新弹窗还没 show」，不能立刻关闭面板 */
let emptyTimer: number | undefined
/** 点击后快速轮询的令牌（避免多次点击的轮询互相覆盖） */
let fastPollToken = 0

function cancelEmptyClose() {
  if (emptyTimer !== undefined) {
    window.clearTimeout(emptyTimer)
    emptyTimer = undefined
  }
}

/** 点击后弹窗没立刻变化：用 150ms 间隔短轮询，避免等 2s 的常规轮询才切过去 */
async function fastPollForDialog() {
  const token = ++fastPollToken
  for (let i = 0; i < 14; i += 1) {
    await new Promise((resolve) => window.setTimeout(resolve, 150))
    if (token !== fastPollToken) return
    try {
      const snapshot = await api.siteUiEvents(props.sessionId, 0)
      if (snapshot.some((event) => event.type !== 'toast')) {
        applyEvents(snapshot)
        return
      }
    } catch {
      return
    }
  }
}

function scheduleEmptyClose() {
  if (emptyTimer !== undefined) return
  emptyTimer = window.setTimeout(async () => {
    emptyTimer = undefined
    // 再确认几次：层级切换的短暂空白（旧弹窗关、新弹窗还没 show）不能误关
    for (let i = 0; i < 5; i += 1) {
      try {
        const snapshot = await api.siteUiEvents(props.sessionId, 0)
        if (snapshot.some((event) => event.type !== 'toast')) {
          applyEvents(snapshot)
          return
        }
      } catch {
        // 忽略
      }
      await new Promise((resolve) => window.setTimeout(resolve, 200))
    }
    void close()
  }, 1200)
}

/** 最近一条 toast 文案：applyEvents 的「保留旧弹窗」分支不会写 events，需要单独记下来 */
const pendingToast = ref('')
let lastToastId = 0

/** 用后端返回的最新事件替换列表；顺带把输入框内容同步进草稿 */
function applyEvents(next: UiEvent[]) {
  const newestToast = next
    .filter((event) => event.type === 'toast')
    .sort((a, b) => b.id - a.id)[0]
  if (newestToast && newestToast.id > lastToastId) {
    lastToastId = newestToast.id
    pendingToast.value = (newestToast.message ?? '').trim()
  }

  const hasDialog = next.some((event) => event.type !== 'toast')
  if (hasDialog) {
    cancelEmptyClose()
    sawDialog.value = true
  } else if (sawDialog.value) {
    // 保持当前弹窗内容，等 900ms 后再确认是否真的关完了（避免层级切换时闪退）
    scheduleEmptyClose()
    return
  }

  events.value = next
  const merged: Record<string, string> = {}
  for (const event of next) {
    for (const node of event.viewTree) {
      if (!node.editable) continue
      const key = draftKey(event, node)
      merged[key] = drafts.value[key] ?? node.text ?? ''
    }
  }
  drafts.value = merged
}

/** 蜘蛛回执 → 可读文案：`"login"` / `{"msg":"…"}` / 纯文本 都兼容 */
function actionMessage(raw: string | null | undefined): string {
  const text = (raw ?? '').trim()
  if (!text) return ''
  try {
    const parsed: unknown = JSON.parse(text)
    if (typeof parsed === 'string') return parsed.trim()
    if (parsed && typeof parsed === 'object' && 'msg' in parsed) {
      const msg = (parsed as { msg?: unknown }).msg
      if (typeof msg === 'string') return msg.trim()
    }
    return ''
  } catch {
    return text
  }
}

/** 执行动作（login / switch / thread / backup 或任意自定义 action） */
async function runAction(name?: string) {
  if (busy.value) return
  const act = (name ?? action.value).trim()
  if (!act) return
  busy.value = true
  busyText.value = `正在执行动作 ${act}…`
  error.value = ''
  resultText.value = ''
  try {
    const res = await api.siteUiAction(props.sessionId, act)
    applyEvents(res.events)
    const msg = actionMessage(res.result)
    // 蜘蛛有时把动作名本身当回执（如 login），不显示；其它回执（错误/提示）照常展示
    if (msg && msg !== act) resultText.value = msg
  } catch (e) {
    error.value = api.formatError(e)
  } finally {
    busy.value = false
    busyText.value = ''
  }
}

/** 拉取事件；waitMs > 0 时等新弹窗（蜘蛛把 show 丢到线程池时用） */
async function refresh(waitMs = 3000) {
  if (busy.value) return
  busy.value = true
  busyText.value = waitMs > 0 ? '等待弹窗…' : '刷新事件…'
  error.value = ''
  try {
    applyEvents(await api.siteUiEvents(props.sessionId, waitMs))
  } catch (e) {
    error.value = api.formatError(e)
  } finally {
    busy.value = false
    busyText.value = ''
  }
}

/** 点击视图树里的按钮 */
async function clickNode(event: UiEvent, node: UiNode) {
  if (busy.value) return
  busy.value = true
  // 行标签通常形如「温和 选择」/「夸夸网盘 未登录」：提示只取主体名称，语义是执行而非打开
  const label = nodeLabel(node).trim()
  const name = label.split(/\s+/)[0] || label
  busyText.value = `正在执行「${name}」…`
  error.value = ''
  try {
    const result = await api.siteUiClick(props.sessionId, event.id, node.i, nodeLabel(node))
    applyEvents(result.events)
    // 没有立即返回新事件：蜘蛛可能在稍后 show，快速轮询一小段，避免等 2s 常规轮询
    if (!result.events.length) void fastPollForDialog()
  } catch (e) {
    error.value = api.formatError(e)
  } finally {
    busy.value = false
    busyText.value = ''
  }
}

/** 给输入框填值（不提交；提交要点下面的「确定」或 `__uiInput__` 兜底） */
async function fillNode(event: UiEvent, node: UiNode) {
  if (busy.value) return
  busy.value = true
  busyText.value = '回填输入框…'
  error.value = ''
  try {
    const text = draftOf(event, node)
    const result = await api.siteUiFill(props.sessionId, event.id, node.i, text)
    applyEvents(result.events)
  } catch (e) {
    error.value = api.formatError(e)
  } finally {
    busy.value = false
    busyText.value = ''
  }
}

/** 给输入框填值（原生视图树用：文本来自输入框，不再读 drafts） */
async function fillNodeText(event: UiEvent, node: UiNode, text: string) {
  if (busy.value) return
  busy.value = true
  busyText.value = '回填输入框…'
  error.value = ''
  try {
    const result = await api.siteUiFill(props.sessionId, event.id, node.i, text)
    applyEvents(result.events)
  } catch (e) {
    error.value = api.formatError(e)
  } finally {
    busy.value = false
    busyText.value = ''
  }
}

/** 事件对应的输入文本：取第一个输入框的草稿，否则用事件自带的文本 */
function eventText(event: UiEvent): string {
  const first = editableNodes(event)[0]
  if (first) return draftOf(event, first)
  return event.text ?? ''
}

/** 旧式回填兜底：`which` -1 确定 / -2 取消 / >=0 列表项 */
async function submitEvent(event: UiEvent, which: number) {
  if (busy.value) return
  busy.value = true
  busyText.value = which === -1 ? '提交…' : '回填…'
  error.value = ''
  try {
    const result = await api.siteUiSubmit(props.sessionId, event.id, eventText(event), which)
    applyEvents(result.events)
  } catch (e) {
    error.value = api.formatError(e)
  } finally {
    busy.value = false
    busyText.value = ''
  }
}

/** 列表项：等同 `__uiInput__ which=index` */
async function submitItem(event: UiEvent, index: number) {
  await submitEvent(event, index)
}

/** 主动关闭：默认保留后端会话（宿主），下次打开同一站点直接复用；
 *  蜘蛛的配置中心把模式存在宿主内存里，关掉宿主会退回默认「暴力」。 */
let closing = false
async function close() {
  if (closing) return
  closing = true
  fastPollToken += 1
  visible.value = false
  // 蜘蛛在动作完成时用 Toast 反馈（如「已设置：温和」）；面板关闭后转到页面级提示，
  // 否则弹窗一关 Toast 就看不到了。
  let msg = pendingToast.value
  pendingToast.value = ''
  if (!msg) {
    // 有些蜘蛛先 dismiss 再 toast：关闭前再拉一次，接住晚到的提示
    try {
      const snapshot = await api.siteUiEvents(props.sessionId, 0)
      const toast = snapshot
        .filter((event) => event.type === 'toast')
        .sort((a, b) => b.id - a.id)[0]
      msg = (toast?.message ?? '').trim()
    } catch {
      msg = ''
    }
  }
  if (msg) {
    const type = /失败|错误|无效|异常|未登录|不支持|请先/.test(msg) ? 'error' : 'success'
    ui.notify(msg, type)
  }
  emit('close')
}

/** 点遮罩：只关最上层弹窗，不穿透到底层 */
async function onOverlayClick() {
  if (dialogs.value.length > 1) {
    try {
      await api.siteUiDismiss(props.sessionId, current.value.id)
      applyEvents(await api.siteUiEvents(props.sessionId, 0))
    } catch (e) {
      error.value = api.formatError(e)
    }
    return
  }
  await close()
}

/** 静默轮询：蜘蛛可能在后台线程里异步 setImageBitmap / 改文案（如二维码） */
async function pollEvents() {
  if (busy.value || !visible.value) return
  try {
    applyEvents(await api.siteUiEvents(props.sessionId, 0))
  } catch {
    // 轮询失败忽略：下一次或用户操作会重试
  }
}

onMounted(async () => {
  // 弹窗打开期间锁住页面滚动，避免滚轮把背后的页面/外层容器滚走
  document.body.style.overflow = 'hidden'
  // 复用未关闭的宿主时可能已有残留事件：只有存在**弹窗**才跳过动作；
  // 只剩 toast（如上次的「已设置：温和」）不能算，否则会卡在等待弹窗。
  try {
    const snapshot = await api.siteUiEvents(props.sessionId, 0)
    applyEvents(snapshot)
    if (snapshot.some((event) => event.type !== 'toast')) {
      startPolling()
      return
    }
  } catch (e) {
    error.value = api.formatError(e)
    return
  }
  await runAction(defaultAction)
  startPolling()
})

/** 2 秒一轮拉事件：二维码/异步列表这类「先占位、后填充」的弹窗靠它自动刷新 */
let pollTimer: number | undefined
function startPolling() {
  if (pollTimer !== undefined) return
  pollTimer = window.setInterval(() => void pollEvents(), 2000)
}

onBeforeUnmount(() => {
  cancelEmptyClose()
  if (hintTimer !== undefined) window.clearTimeout(hintTimer)
  document.body.style.overflow = ''
  if (pollTimer !== undefined) {
    window.clearInterval(pollTimer)
    pollTimer = undefined
  }
  // 不关闭后端会话：宿主内存里保存着蜘蛛的配置中心状态（如 M3U8 去广告模式），
  // 下次打开同一站点直接复用。会话在应用退出时由 Exit 钩子统一释放。
})
</script>

<template>
  <Teleport to="body">
    <div v-if="visible" class="site-ui-overlay" @click.self="onOverlayClick">
      <!-- 下层弹窗：TVBox 的二级弹窗是盖在旧弹窗上的，旧弹窗仍然可见 -->
      <div v-if="underDialog" class="site-ui-popup is-under" :style="underStyle">
        <div class="site-ui-native" :style="envBg(underDialog)">
          <SiteUiViewTree :nodes="underDialog.viewTree" busy />
        </div>
      </div>

      <div
        class="site-ui-popup"
        :class="{ 'is-native': useNativeTree, 'is-dark': nativeDark && useNativeTree, 'is-debug': !compact }"
        :style="popupStyle"
      >
        <div v-if="!compact" class="site-ui-head">
          <div class="site-ui-title-row">
            <strong>站点配置中心 · {{ siteName }}</strong>
            <button type="button" class="site-ui-x" @click="close()">×</button>
          </div>
          <div class="site-ui-toolbar">
            <el-select
              v-model="action"
              class="site-ui-action"
              filterable
              allow-create
              default-first-option
              :disabled="busy"
            >
              <el-option
                v-for="preset in ACTION_PRESETS"
                :key="preset.value"
                :label="preset.label"
                :value="preset.value"
              />
            </el-select>
            <el-button type="primary" :loading="busy" @click="runAction()">
              <template #icon><SolarIcon name="play" /></template>
              执行动作
            </el-button>
            <el-button :disabled="busy" @click="refresh(3000)">
              <template #icon><SolarIcon name="refresh" /></template>
              等待弹窗
            </el-button>
          </div>
          <p class="site-ui-tip">
            蜘蛛的 Android 弹窗会实时同步到这里：点按钮 / 填输入框后自动刷新。
            常用动作：login 网盘登录、switch 切换线路、thread 线程、backup 备份。
          </p>
        </div>

        <HintBar v-if="error" variant="error">{{ error }}</HintBar>
        <HintBar v-else-if="resultText" variant="info">蜘蛛回执：{{ resultText }}</HintBar>

        <div v-if="latestToast" class="site-ui-toast">{{ latestToast.message }}</div>

        <div v-if="!dialogs.length" :class="compact ? 'site-ui-loading' : 'site-ui-empty'">
          <template v-if="compact">
            <span class="site-ui-spinner" />
            <span>{{ busy ? busyText || '正在打开…' : '等待弹窗…' }}</span>
          </template>
          <template v-else>
            <p class="site-ui-empty-text">{{ busy ? busyText || '正在等待蜘蛛响应…' : '等待弹窗…' }}</p>
            <el-button :disabled="busy" @click="refresh(5000)">再等 5 秒</el-button>
          </template>
        </div>

        <div v-else class="site-ui-events">
          <article class="site-ui-event" :class="{ 'is-native': useNativeTree }">
            <header v-if="!compact" class="site-ui-event-head">
              <span class="site-ui-event-id">#{{ current.id }}</span>
              <span class="site-ui-event-type">{{ current.type }}</span>
              <span v-if="current.viewClass" class="site-ui-event-class">{{ current.viewClass }}</span>
              <el-tag v-if="current.submitted" size="small" type="success">已提交</el-tag>
            </header>

            <div v-if="useNativeTree" class="site-ui-native" :style="nativeBgStyle">
              <SiteUiViewTree
                :nodes="current.viewTree"
                :busy="busy"
                :hide-index="useAbsolute ? null : hideTitleIndex"
                @click="clickNode(current, $event)"
                @edit="(node, text) => fillNodeText(current, node, text)"
              />
            </div>

            <template v-if="!useNativeTree">
              <p v-if="!compact && current.title" class="site-ui-event-title">{{ current.title }}</p>
              <p v-if="!hasStructured && current.viewText" class="site-ui-event-text">{{ current.viewText }}</p>
              <p v-else-if="!hasStructured && current.message" class="site-ui-event-text">{{ current.message }}</p>
              <el-collapse v-if="!compact && hasStructured && current.viewText" class="site-ui-raw">
                <el-collapse-item title="原始弹窗文本" name="raw">
                  <p class="site-ui-event-text">{{ current.viewText }}</p>
                </el-collapse-item>
              </el-collapse>
            </template>

            <div v-if="current.items.length" class="site-ui-block">
              <span class="site-ui-block-label">列表</span>
              <div class="site-ui-nodes">
                <el-button
                  v-for="(item, index) in current.items"
                  :key="`${current.id}-item-${index}`"
                  size="small"
                  :disabled="busy"
                  @click="submitItem(current, index)"
                >
                  {{ item || `列表项#${index}` }}
                </el-button>
              </div>
            </div>

            <div v-if="!useNativeTree && clickableNodes(current).length" class="site-ui-block">
              <span class="site-ui-block-label">操作</span>
              <div class="site-ui-rows">
                <button
                  v-for="node in clickableNodes(current)"
                  :key="`${current.id}-btn-${node.i}`"
                  type="button"
                  class="site-ui-row"
                  :disabled="busy"
                  @click="clickNode(current, node)"
                >
                  <span class="site-ui-row-text">{{ nodeLabel(node) }}</span>
                  <SolarIcon name="alt-arrow-right" />
                </button>
              </div>
            </div>

            <div v-if="!useNativeTree && editableNodes(current).length" class="site-ui-block">
              <span class="site-ui-block-label">输入</span>
              <div
                v-for="node in editableNodes(current)"
                :key="`${current.id}-edit-${node.i}`"
                class="site-ui-edit-row"
              >
                <el-input
                  :model-value="draftOf(current, node)"
                  :placeholder="node.hint || node.label || `节点#${node.i}`"
                  :disabled="busy"
                  clearable
                  @update:model-value="setDraft(current, node, $event)"
                />
                <el-button :disabled="busy" @click="fillNode(current, node)">填值</el-button>
              </div>
            </div>

            <div v-if="current.positive || current.negative" class="site-ui-event-footer">
              <el-button size="small" type="primary" :disabled="busy" @click="submitEvent(current, -1)">
                {{ current.positive || '确定' }}
              </el-button>
              <el-button v-if="current.negative" size="small" :disabled="busy" @click="submitEvent(current, -2)">
                {{ current.negative }}
              </el-button>
            </div>
          </article>

          <el-collapse v-if="!compact && history.length" class="site-ui-history">
            <el-collapse-item :title="`历史弹窗（${history.length}）`" name="history">
              <article v-for="event in history" :key="event.id" class="site-ui-event is-history">
                <header class="site-ui-event-head">
                  <span class="site-ui-event-id">#{{ event.id }}</span>
                  <span class="site-ui-event-type">{{ event.type }}</span>
                </header>
                <p class="site-ui-event-text">{{ event.viewText || event.message }}</p>
              </article>
            </el-collapse-item>
          </el-collapse>
        </div>

        <div v-if="!compact" class="site-ui-footer">
          <span class="site-ui-footer-hint">
            {{ busy ? busyText || '处理中…' : '关闭窗口会同时结束 JVM 会话' }}
          </span>
          <el-button @click="close()">关闭</el-button>
        </div>
      </div>

      <!-- 弹窗外顶部提示：淡入淡出，避免一闪而过看不到 -->
      <Transition name="site-hint">
        <div v-if="hintVisible && hintText" class="site-ui-hint">{{ hintText }}</div>
      </Transition>
    </div>
  </Teleport>
</template>


<style scoped>
/* 精简模式：不套 el-dialog，直接呈现 jar 弹窗本身 */
.site-ui-overlay {
  position: fixed;
  inset: 0;
  z-index: 3000;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 24px;
  background: rgba(0, 0, 0, 0.42);
}

.site-ui-popup {
  position: relative;
  z-index: 2;
  max-height: none;
  overflow: visible;
  padding: 16px;
  border-radius: 16px;
  background: var(--surface, #fff);
  box-shadow: 0 24px 70px rgba(0, 0, 0, 0.4);
}

/* 调试面板（设置页）内容长，允许单层滚动 */
.site-ui-popup.is-debug {
  max-height: 88vh;
  overflow: auto;
}

.site-ui-popup.is-under {
  position: absolute;
  left: 50%;
  top: 50%;
  z-index: 1;
  overflow: hidden;
}

.site-ui-popup.is-native {
  padding: 0;
  background: transparent;
  box-shadow: none;
  overflow: visible;
}

.site-ui-popup.is-native.is-dark {
  background: #1e1e1e;
  color: #f2f2f2;
}

.site-ui-native {
  overflow: hidden;
  border-radius: 16px;
}

.site-ui-event.is-native {
  padding: 0;
  border: 0;
  background: transparent;
}

.site-ui-items {
  margin-top: 8px;
}

.site-ui-head {
  margin-bottom: var(--space-3);
}

.site-ui-title-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--space-3);
  margin-bottom: var(--space-2);
}

.site-ui-x {
  width: 26px;
  height: 26px;
  border: 0;
  border-radius: 50%;
  background: rgba(0, 0, 0, 0.08);
  color: var(--text-regular);
  font-size: 18px;
  line-height: 1;
  cursor: pointer;
}

.site-ui-x:hover {
  background: rgba(0, 0, 0, 0.16);
}

.site-ui-toast {
  position: absolute;
  top: 8px;
  left: 50%;
  z-index: 6;
  transform: translateX(-50%);
  max-width: 80%;
  padding: 6px 14px;
  border-radius: 999px;
  background: rgba(0, 0, 0, 0.72);
  color: #fff;
  font-size: 12px;
  line-height: 1.5;
  text-align: center;
  pointer-events: none;
}

.site-ui-busy {
  position: absolute;
  top: 8px;
  left: 50%;
  z-index: 7;
  transform: translateX(-50%);
  padding: 5px 12px;
  border-radius: 999px;
  background: rgba(31, 31, 31, 0.8);
  color: #fff;
  font-size: 12px;
  line-height: 1.5;
  pointer-events: none;
}

/* 弹窗外顶部提示：固定屏幕上方居中，淡入淡出 */
.site-ui-hint {
  position: fixed;
  top: 56px;
  left: 50%;
  transform: translateX(-50%);
  z-index: 3200;
  max-width: 70vw;
  padding: 8px 16px;
  border-radius: 999px;
  background: rgba(24, 24, 24, 0.86);
  color: #fff;
  font-size: 13px;
  line-height: 1.5;
  box-shadow: 0 8px 24px rgba(0, 0, 0, 0.28);
  pointer-events: none;
}

.site-hint-enter-active,
.site-hint-leave-active {
  transition: opacity 0.22s ease, transform 0.22s ease;
}

.site-hint-enter-from,
.site-hint-leave-to {
  opacity: 0;
  transform: translateX(-50%) translateY(-8px);
}

.site-ui-toolbar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: var(--space-2);
}

.site-ui-action {
  width: 220px;
}

.site-ui-tip {
  margin: 8px 0 0;
  color: var(--el-text-color-secondary);
  font-size: 12px;
  line-height: 1.6;
}

.site-ui-empty {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: var(--space-3);
  padding: 36px 0;
  border-radius: var(--radius-md);
  background: var(--surface-inset);
}

/* 精简模式的等待提示：小卡片 + 转圈，不铺大块空白 */
.site-ui-loading {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 12px;
  padding: 26px 20px;
  color: var(--text-regular);
  font-size: 13px;
  line-height: 1.5;
}

.site-ui-spinner {
  width: 22px;
  height: 22px;
  border: 2px solid rgba(0, 0, 0, 0.12);
  border-top-color: var(--el-color-primary);
  border-radius: 50%;
  animation: site-ui-spin 0.8s linear infinite;
}

@keyframes site-ui-spin {
  to {
    transform: rotate(360deg);
  }
}

.site-ui-empty-text {
  margin: 0;
  color: var(--el-text-color-regular);
  font-size: 13px;
}

.site-ui-events {
  display: flex;
  flex-direction: column;
  gap: var(--space-3);
  /* 原生弹窗内容自带 ScrollView，这里不能再套一层滚动（会导致标题被滚走/双滚动条） */
  max-height: none;
  overflow: visible;
  padding-right: 0;
}

.site-ui-event {
  padding: 12px var(--space-3);
  border: 1px solid var(--el-border-color-lighter);
  border-radius: var(--radius-md);
  background: color-mix(in srgb, var(--surface-inset) 70%, transparent);
}

.site-ui-event.is-history {
  margin-bottom: var(--space-2);
  opacity: 0.8;
}

.site-ui-event.is-toast {
  border-color: color-mix(in srgb, var(--el-color-info) 40%, transparent);
}

.site-ui-event-head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
  margin-bottom: 6px;
}

.site-ui-event-id {
  color: var(--el-text-color-secondary);
  font-size: 12px;
  font-variant-numeric: tabular-nums;
}

.site-ui-event-type {
  padding: 0 6px;
  border-radius: 999px;
  background: color-mix(in srgb, var(--el-color-primary) 14%, transparent);
  color: var(--el-color-primary);
  font-size: 11px;
  line-height: 18px;
}

.site-ui-event-class {
  color: var(--el-text-color-placeholder);
  font-size: 11px;
  overflow-wrap: anywhere;
}

.site-ui-event-title {
  margin: 0 0 4px;
  color: var(--el-text-color-primary);
  font-size: 14px;
  font-weight: 600;
}

.site-ui-event-text {
  margin: 0;
  color: var(--text-regular);
  font-size: 13px;
  line-height: 1.7;
  white-space: pre-line;
  overflow-wrap: anywhere;
}

.site-ui-block {
  margin-top: 10px;
}

.site-ui-block-label {
  display: block;
  margin-bottom: 4px;
  color: var(--el-text-color-secondary);
  font-size: 11px;
}

.site-ui-nodes {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

/* 可点击行（自绘弹窗的 LinearLayout 行）：整行一个按钮，比小按钮更像原生列表 */
.site-ui-rows {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.site-ui-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--space-2);
  width: 100%;
  padding: 10px 12px;
  border: 1px solid var(--el-border-color-lighter);
  border-radius: var(--radius-md);
  background: color-mix(in srgb, var(--surface-inset) 55%, transparent);
  color: var(--text-regular);
  font: inherit;
  font-size: 13px;
  line-height: 1.5;
  text-align: left;
  cursor: pointer;
  transition: border-color 0.15s ease, background 0.15s ease;
}

.site-ui-row:hover:not(:disabled) {
  border-color: var(--el-color-primary-light-5);
  background: color-mix(in srgb, var(--el-color-primary) 8%, transparent);
}

.site-ui-row:disabled {
  opacity: 0.55;
  cursor: not-allowed;
}

.site-ui-row-text {
  flex: 1;
  overflow-wrap: anywhere;
}

.site-ui-row .solar-icon {
  color: var(--el-text-color-placeholder);
}

.site-ui-raw {
  margin-top: 8px;
  border: 0;
}

.site-ui-nodes .el-button {
  margin-left: 0;
}

.site-ui-edit-row {
  display: flex;
  align-items: center;
  gap: var(--space-2);
  margin-top: 6px;
}

.site-ui-event-footer {
  display: flex;
  justify-content: flex-end;
  gap: var(--space-2);
  margin-top: 10px;
}

.site-ui-history {
  border: 0;
}

.site-ui-footer {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--space-3);
}

.site-ui-footer-hint {
  color: var(--el-text-color-secondary);
  font-size: 12px;
  text-align: left;
}
</style>
