import type { UiNode } from '@/api/siteUi'

/** 按 depth 还原后的视图树节点 */
export interface UiTreeItem {
  node: UiNode
  children: UiTreeItem[]
}

/** 提供给递归节点的交互上下文（SiteUiViewTree provide / SiteUiNode inject） */
export interface SiteUiContext {
  busy: boolean
  click(node: UiNode): void
  edit(node: UiNode, text: string): void
  draft(node: UiNode): string
  setDraft(node: UiNode, text: string): void
}
