<!-- 把 UiEvents 的扁平视图树按 depth 还原成嵌套结构并渲染 -->
<script setup lang="ts">
import { computed, provide, ref } from 'vue'
import type { UiNode } from '@/api/siteUi'
import type { UiTreeItem } from './siteUiTree'
import SiteUiNode from './SiteUiNode.vue'
import SiteUiAbsNode from './SiteUiAbsNode.vue'

const props = defineProps<{
  nodes: UiNode[]
  busy?: boolean
  /** 已在弹窗标题展示的节点下标（不再在内容里重复渲染） */
  hideIndex?: number | null
}>()

const emit = defineEmits<{
  (e: 'click', node: UiNode): void
  (e: 'edit', node: UiNode, text: string): void
}>()

/** 输入框草稿：节点下标 → 文本 */
const drafts = ref<Record<number, string>>({})

function draft(node: UiNode): string {
  return drafts.value[node.i] ?? node.text ?? ''
}

function setDraft(node: UiNode, text: string) {
  drafts.value = { ...drafts.value, [node.i]: text }
}

provide('siteUiCtx', {
  get busy() {
    return Boolean(props.busy)
  },
  click: (node: UiNode) => emit('click', node),
  edit: (node: UiNode, text: string) => emit('edit', node, text),
  draft,
  setDraft,
})

const tree = computed<UiTreeItem[]>(() => {
  const items = props.nodes.filter((n) => n.i !== props.hideIndex)
  const roots: UiTreeItem[] = []
  const stack: UiTreeItem[] = []
  for (const node of items) {
    const item: UiTreeItem = { node, children: [] }
    while (stack.length && stack[stack.length - 1]!.node.depth >= node.depth) stack.pop()
    if (stack.length) stack[stack.length - 1]!.children.push(item)
    else roots.push(item)
    stack.push(item)
  }
  return roots
})

/** 根节点带 measure/layout 结果时走绝对定位（像素级还原） */
const absolute = computed(() => {
  const root = props.nodes[0]
  return Boolean(root && root.bounds && root.bounds.length === 4 && (root.bounds[2] ?? 0) > 0)
})
</script>

<template>
  <div v-if="absolute && tree.length" class="site-ui-abs-wrap">
    <SiteUiAbsNode :item="tree[0]!" root />
  </div>
  <div v-else class="site-ui-tree">
    <SiteUiNode v-for="item in tree" :key="item.node.i" :item="item" />
  </div>
</template>

<style scoped>
.site-ui-tree {
  display: flex;
  flex-direction: column;
  gap: 2px;
  /* 不再套第二层滚动：内容里已经有 Android ScrollView，由它负责滚动 */
  max-height: none;
  overflow: visible;
}

.site-ui-abs-wrap {
  display: flex;
  justify-content: center;
  overflow: visible;
}
</style>
