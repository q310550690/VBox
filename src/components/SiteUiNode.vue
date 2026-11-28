<!-- Android View 树节点渲染：按 jar 里 setXxx 的布局/样式还原（LinearLayout/TextView/ImageView…） -->
<script setup lang="ts">
import { computed, inject } from 'vue'
import type { SiteUiContext, UiTreeItem } from './siteUiTree'

const props = defineProps<{ item: UiTreeItem }>()

const ctx = inject<SiteUiContext>('siteUiCtx')!

const node = computed(() => props.item.node)
const cls = computed(() => node.value.cls ?? '')

const isGroup = computed(
  () => /ViewGroup|Layout|ScrollView|RecyclerView|ViewPager/.test(cls.value) || props.item.children.length > 0,
)
const isImage = computed(() => cls.value.includes('ImageView') && Boolean(node.value.image))
const isEdit = computed(() => node.value.editable || cls.value.includes('EditText'))
const isText = computed(() => !isGroup.value && !isImage.value)
const hidden = computed(() => node.value.visibility === 8)
const invisible = computed(() => node.value.visibility === 4)

/** Android ARGB int → CSS rgba；alpha=0 视为透明 */
function cssColor(argb: number | null | undefined): string | undefined {
  if (argb == null) return undefined
  const u = argb >>> 0
  const a = ((u >>> 24) & 255) / 255
  if (a === 0) return undefined
  const r = (u >>> 16) & 255
  const g = (u >>> 8) & 255
  const b = u & 255
  return `rgba(${r}, ${g}, ${b}, ${Number(a.toFixed(3))})`
}

const isVertical = computed(() => node.value.orientation !== 0)

const style = computed<Record<string, string>>(() => {
  const n = node.value
  const s: Record<string, string> = {}

  const p = n.padding ?? []
  if (p.some((v) => v)) {
    s.padding = `${p[1] || 0}px ${p[2] || 0}px ${p[3] || 0}px ${p[0] || 0}px`
  }
  const bg = cssColor(n.bg)
  if (bg) s.background = bg
  if (n.corner) s.borderRadius = `${n.corner}px`
  const stroke = n.stroke
  if (stroke && stroke.length >= 2 && stroke[0] > 0) {
    s.border = `${Math.max(1, stroke[0])}px solid ${cssColor(stroke[1]) ?? 'rgba(0, 0, 0, 0.12)'}`
  }

  const lp = n.lp
  if (lp) {
    if (lp.w === -1) s.width = '100%'
    else if (lp.w && lp.w > 0) s.width = `${lp.w}px`
    // match_parent 高度在 wrap_content 的父容器里按内容算（Android 的 AT_MOST 语义），
    // 不能直接 100%，否则列表行会被撑成一整屏。
    if (lp.h && lp.h > 0) s.height = `${lp.h}px`
    if ([lp.ml, lp.mt, lp.mr, lp.mb].some((v) => v)) {
      s.margin = `${lp.mt || 0}px ${lp.mr || 0}px ${lp.mb || 0}px ${lp.ml || 0}px`
    }
    if (lp.weight && lp.weight > 0) s.flex = `${lp.weight} 1 0%`
  }

  if (isGroup.value) {
    s.display = 'flex'
    s.flexDirection = isVertical.value ? 'column' : 'row'
    if (/ScrollView/.test(cls.value)) {
      s.overflow = 'auto'
      // Android 弹窗的 ScrollView 通常有固定高度；桌面按视口给上限，只保留这一层滚动
      s.maxHeight = '52vh'
    }
    const g = n.gravity ?? 0
    const gh = g & 7
    const gv = g & 0x70
    if (isVertical.value) {
      if (gv === 16) s.justifyContent = 'center'
      if (gh === 1) s.alignItems = 'center'
      else if (gh === 3 || gh === 5) s.alignItems = 'flex-end'
    } else {
      if (gh === 1) s.justifyContent = 'center'
      else if (gh === 3 || gh === 5) s.justifyContent = 'flex-end'
      if (gv === 16) s.alignItems = 'center'
    }
  }

  if (isText.value || isEdit.value) {
    s.fontSize = `${n.textSize ?? 14}px`
    const color = cssColor(n.textColor)
    if (color) s.color = color
    if (n.bold) s.fontWeight = '600'
    const gh = (n.gravity ?? 0) & 7
    if (gh === 1) s.textAlign = 'center'
    else if (gh === 3 || gh === 5) s.textAlign = 'right'
    s.whiteSpace = 'pre-wrap'
    s.overflowWrap = 'anywhere'
  }
  return s
})

function onClick() {
  if (node.value.clickable && !node.value.editable && !ctx.busy) ctx.click(node.value)
}

function onInput(event: Event) {
  ctx.setDraft(node.value, (event.target as HTMLInputElement).value)
}

function onChange(event: Event) {
  ctx.edit(node.value, (event.target as HTMLInputElement).value)
}
</script>

<template>
  <template v-if="!hidden">
    <img
      v-if="isImage"
      class="site-node site-img"
      :src="node.image ?? ''"
      :style="style"
      :class="{ 'is-hidden': invisible, 'is-clickable': node.clickable && !ctx.busy }"
      alt=""
      @click="onClick"
    />
    <input
      v-else-if="isEdit"
      class="site-node site-input"
      :style="style"
      :value="ctx.draft(node)"
      :placeholder="node.hint || node.label || ''"
      :disabled="ctx.busy"
      @input="onInput"
      @change="onChange"
    />
    <div
      v-else
      class="site-node"
      :class="{
        'is-clickable': node.clickable && !node.editable && !ctx.busy,
        'is-hidden': invisible,
        'is-group': isGroup,
      }"
      :style="style"
      @click="onClick"
    >
      <template v-if="isText">{{ node.text ?? '' }}</template>
      <SiteUiNode v-for="child in item.children" :key="child.node.i" :item="child" />
    </div>
  </template>
</template>

<style scoped>
.site-node {
  box-sizing: border-box;
  min-width: 0;
  flex-shrink: 0;
}

.is-group {
  align-self: stretch;
}

.site-node.is-clickable {
  cursor: pointer;
}

.site-node.is-clickable:hover {
  filter: brightness(0.97);
}

.site-node.is-hidden {
  visibility: hidden;
}

.site-img {
  display: block;
  /* 二维码/大图按容器缩放：桌面弹窗比 Android 屏幕矮，不缩放会显示不全 */
  width: auto !important;
  height: auto !important;
  max-width: 100% !important;
  max-height: 46vh !important;
  object-fit: contain;
  margin: 0 auto;
}

.site-input {
  min-height: 32px;
  padding: 6px 10px;
  border: 1px solid var(--el-border-color);
  border-radius: 8px;
  outline: none;
  background: color-mix(in srgb, var(--surface-inset) 60%, transparent);
  color: var(--text-regular);
  font: inherit;
}

.site-input:focus {
  border-color: var(--el-color-primary);
}
</style>
