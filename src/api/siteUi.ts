// 站点配置中心（JVM UI 桥）：Tauri 命令封装。
//
// 背景：type=3 的 jar 蜘蛛跑在常驻 Java 宿主里，它在 Android 上弹出的
// AlertDialog / EditText / 列表会被宿主记录成「UI 事件」，桌面端拉取事件后
// 渲染成 VBox 自己的弹窗，用户操作再回填给蜘蛛 —— 从而让「网盘登录 / 配置中心」
// 这类交互在桌面闭环。
//
// 说明：
// - 会话（sessionId）复用一个常驻宿主：宿主启动约 9~14s，打开后就别再关；
// - 事件是实时的：蜘蛛可能在 show() 之后异步 addView，所以每次操作后都要重新拉；
// - 只在 Tauri 下可用（浏览器演示模式请调用方先判 `demoMode`）。
import { invoke } from '@tauri-apps/api/core'

/** 视图树里的一个节点（点击 / 填值要用的下标就是 `i`） */
export interface UiNode {
  /** 节点下标，传给 siteUiClick / siteUiFill */
  i: number
  /** 深度（0 = 弹窗根），用于重建嵌套结构 */
  depth: number
  /** 完整类名，如 android.widget.Button */
  cls: string
  /** 节点文本（TextView / Button 的文案） */
  text: string | null
  /** 输入框 hint */
  hint: string | null
  /** 子树文本摘要（可点击行自身无文本时展示，如「夸夸网盘 未登录」） */
  label: string | null
  /** 是否 EditText（可填值） */
  editable: boolean
  /** 是否带点击监听 / isClickable */
  clickable: boolean
  /** 是否注册 OnTouchListener（自绘按钮可能只监听 touch） */
  touchable: boolean
  /** 点击监听器类名（诊断用） */
  listener: string | null
  /** 0=VISIBLE 4=INVISIBLE 8=GONE */
  visibility: number
  /** 内边距 [left, top, right, bottom] */
  padding: number[]
  /** TextView 字号 */
  textSize: number | null
  /** TextView 文字颜色（ARGB） */
  textColor: number | null
  /** gravity（TextView / LinearLayout） */
  gravity: number | null
  /** 是否粗体 */
  bold: boolean | null
  /** 最多行数（1 = 单行不换行） */
  maxLines: number | null
  /** Switch / CheckBox 选中状态 */
  checked: boolean | null
  /** ProgressBar / SeekBar 当前进度 */
  progress: number | null
  /** ProgressBar / SeekBar 最大值 */
  progressMax: number | null
  /** LinearLayout 方向：0=横 1=竖 */
  orientation: number | null
  /** 背景色（ARGB） */
  bg: number | null
  /** 圆角半径（px） */
  corner: number | null
  /** 描边 [width, color] */
  stroke: number[] | null
  /** 布局参数 */
  lp: UiLayoutParams | null
  /** measure/layout 后的最终位置 [x, y, w, h]（相对父容器） */
  bounds: number[]
  /** 是否 ScrollView（由它负责滚动） */
  scroll: boolean
  /** ImageView 的 scaleType */
  scale: string | null
  /** ImageView 位图（data URL） */
  image: string | null
}

/** 布局参数：-1=match_parent，-2=wrap_content */
export interface UiLayoutParams {
  w?: number | null
  h?: number | null
  ml?: number | null
  mt?: number | null
  mr?: number | null
  mb?: number | null
  weight?: number | null
  gravity?: number | null
}

/** 一条待处理的 UI 事件（蜘蛛弹窗 / Toast 提示） */
export interface UiEvent {
  id: number
  /** dialog / toast */
  type: string
  title: string | null
  message: string | null
  /** 第一个输入框的 hint */
  hint: string | null
  /** 第一个输入框的当前文本 */
  text: string | null
  /** 列表项文案（可能为空串） */
  items: string[]
  checked: number
  multi: boolean
  positive: string | null
  negative: string | null
  neutral: string | null
  /** 创建弹窗的类（自绘 Dialog 子类时用于定位） */
  viewClass: string | null
  /** 整棵视图树的文本摘要（换行分隔），适合直接展示 */
  viewText: string | null
  /** 视图树节点数 */
  nodes: number
  /** 视图树快照 */
  viewTree: UiNode[]
  /** 弹窗 Window 背景色（ARGB；0/null = 未设置） */
  windowBg: number | null
  /** 是否已通过 __uiInput__ 回填过 */
  submitted: boolean
}

/** siteUiOpen 的返回 */
export interface SiteUiSession {
  sessionId: string
  siteKey: string
  siteName: string
  /** 蜘蛛入口类，如 com.github.catvod.spider.XxxAmns */
  className: string
  /** 站点 ext（原样返回，排查用） */
  ext: string
  /** 宿主启动耗时（毫秒）；复用已有会话时为 0 */
  startupMs: number
}

/** 点击 / 填值 / 提交的返回：宿主原始结果 + 最新全量事件 */
export interface SiteUiOpResult {
  result: unknown
  events: UiEvent[]
}

/** 执行 action 的返回：蜘蛛回执（JSON 文本，可能为空）+ 动作后的事件 */
export interface SiteUiActionResult {
  /** 蜘蛛 `action()` 的原始回执（JSON 编码的字符串 / 对象；空串时后端给 null） */
  result: string | null
  events: UiEvent[]
}

/** 打开站点配置中心（复用同一站点存活的宿主会话；首次约 10s） */
export function siteUiOpen(siteKey: string): Promise<SiteUiSession> {
  return invoke<SiteUiSession>('site_ui_open', { siteKey })
}

/** 执行蜘蛛 action（login / switch / thread / backup 等），返回回执与动作后的事件 */
export function siteUiAction(sessionId: string, action: string): Promise<SiteUiActionResult> {
  return invoke<SiteUiActionResult>('site_ui_action', { sessionId, action })
}

/**
 * 只拉事件。
 * `waitMs > 0` 时最多等这么久的新弹窗（点击后蜘蛛异步 show 时用），0 = 立即取快照。
 */
export function siteUiEvents(sessionId: string, waitMs = 0): Promise<UiEvent[]> {
  return invoke<UiEvent[]>('site_ui_events', { sessionId, waitMs })
}

/** 点击某条事件视图树的第 index 个节点（label 用于索引漂移时按文本重新定位） */
export function siteUiClick(
  sessionId: string,
  id: number,
  index: number,
  label?: string,
): Promise<SiteUiOpResult> {
  return invoke<SiteUiOpResult>('site_ui_click', { sessionId, id, index, label })
}

/** 给某条事件视图树的第 index 个可编辑节点填文本（不提交） */
export function siteUiFill(
  sessionId: string,
  id: number,
  index: number,
  text: string,
): Promise<SiteUiOpResult> {
  return invoke<SiteUiOpResult>('site_ui_fill', { sessionId, id, index, text })
}

/**
 * 旧式回填（兜底）：`which` -1 确定 / -2 取消 / -3 其他 / >=0 列表项下标。
 * 会先设置输入框文本，再回调蜘蛛注册的 listener。
 */
export function siteUiSubmit(
  sessionId: string,
  id: number,
  text: string,
  which: number,
): Promise<SiteUiOpResult> {
  return invoke<SiteUiOpResult>('site_ui_submit', { sessionId, id, text, which })
}

/** 关闭某条弹窗（点遮罩只关最上层） */
export function siteUiDismiss(sessionId: string, id: number): Promise<void> {
  return invoke<void>('site_ui_dismiss', { sessionId, id })
}

/** 关闭会话并 shutdown 宿主（幂等） */
export function siteUiClose(sessionId: string): Promise<void> {
  return invoke<void>('site_ui_close', { sessionId })
}
