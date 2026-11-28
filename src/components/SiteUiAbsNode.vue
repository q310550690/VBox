<!-- 绝对定位渲染：按 UiLayout 计算出的 bounds 还原 Android 视图树（像素级布局） -->
<script setup lang="ts">
import { computed, inject } from 'vue'
import type { SiteUiContext, UiTreeItem } from './siteUiTree'

const props = defineProps<{ item: UiTreeItem; root?: boolean }>()

const ctx = inject<SiteUiContext>('siteUiCtx')!
const node = computed(() => props.item.node)
const cls = computed(() => node.value.cls ?? '')
const b = computed(() => node.value.bounds ?? [])
const width = computed(() => (b.value.length === 4 ? b.value[2] ?? 0 : 0))
const height = computed(() => (b.value.length === 4 ? b.value[3] ?? 0 : 0))
const left = computed(() => (b.value.length === 4 ? b.value[0] ?? 0 : 0))
const top = computed(() => (b.value.length === 4 ? b.value[1] ?? 0 : 0))

const isGroup = computed(
  () => /ViewGroup|Layout|ScrollView|RecyclerView|ViewPager/.test(cls.value) || props.item.children.length > 0,
)
const isEdit = computed(() => node.value.editable || cls.value.includes('EditText'))
const isMultiline = computed(() => isEdit.value && height.value > 44)
const isImage = computed(() => cls.value.includes('ImageView') && Boolean(node.value.image))
const isSwitch = computed(() => /Switch/.test(cls.value))
const isCheck = computed(() => /CheckBox|RadioButton/.test(cls.value))
const isSeek = computed(() => /SeekBar|ProgressBar/.test(cls.value))
const isCustomCanvas = computed(() => {  const n = node.value
  return (
    props.item.children.length === 0 &&
    !isGroup.value &&
    !isImage.value &&
    !isEdit.value &&
    !n.text &&
    !n.bg &&
    !n.image &&
    !cls.value.startsWith('android.') &&
    width.value >= 120 &&
    height.value >= 120 &&
    Math.abs(width.value - height.value) <= width.value * 0.25
  )
})

const interactive = computed(
  () => (node.value.clickable || node.value.touchable) && !node.value.editable,
)

const seekPercent = computed(() => {
  const max = node.value.progressMax ?? 100
  return max > 0 ? Math.max(0, Math.min(100, ((node.value.progress ?? 0) / max) * 100)) : 0
})

function cssColor(argb: number | null | undefined): string | undefined {
  if (argb == null) return undefined
  const u = argb >>> 0
  const a = ((u >>> 24) & 255) / 255
  if (a === 0) return undefined
  return `rgba(${(u >>> 16) & 255}, ${(u >>> 8) & 255}, ${u & 255}, ${Number(a.toFixed(3))})`
}

function gravityStyle(gravity: number | null | undefined, isText: boolean): Record<string, string> {
  const g = gravity ?? 0
  const s: Record<string, string> = {}
  if (!isText) return s
  const gh = g & 7
  const gv = g & 0x70
  s.display = 'flex'
  s.alignItems = gv === 16 ? 'center' : gv === 0x50 ? 'flex-end' : 'flex-start'
  s.justifyContent = gh === 1 ? 'center' : gh === 3 || gh === 5 ? 'flex-end' : 'flex-start'
  // 多行文本按 gravity 逐行居中/右对齐（flex 的 justify-content 管不到行内文本）
  s.textAlign = gh === 1 ? 'center' : gh === 3 || gh === 5 ? 'right' : 'left'
  return s
}

const style = computed<Record<string, string>>(() => {
  const n = node.value
  const s: Record<string, string> = {
    // 根节点参与文档流（居中），其余在父容器里绝对定位
    position: props.root ? 'relative' : 'absolute',
    left: props.root ? 'auto' : `${left.value}px`,
    top: props.root ? 'auto' : `${top.value}px`,
    width: `${width.value}px`,
    height: `${height.value}px`,
    boxSizing: 'border-box',
  }
  if (props.root) {
    s.margin = '0 auto'
  }

  const bg = cssColor(n.bg)
  if (bg) s.background = bg
  if (n.corner) s.borderRadius = `${n.corner}px`
  const stroke = n.stroke
  if (stroke && stroke.length >= 2 && stroke[0] > 0) {
    s.border = `${Math.max(1, stroke[0])}px solid ${cssColor(stroke[1]) ?? 'rgba(0, 0, 0, 0.12)'}`
  }

  if (isGroup.value) {
    if (n.scroll) {
      // 只纵向滚动：横向滚动条通常是测量差 1~2px 造成的，直接隐藏
      s.overflowY = 'auto'
      s.overflowX = 'hidden'
    } else {
      s.overflow = 'hidden'
    }
  } else {
    const p = n.padding ?? []
    if (p.some((v) => v)) {
      s.padding = `${p[1] || 0}px ${p[2] || 0}px ${p[3] || 0}px ${p[0] || 0}px`
    }
    // 文字不要裁切：字号/字体映射有 1~2px 差异时，裁切比溢出更难看
    s.overflow = 'visible'
    s.lineHeight = '1.25'
  }

  if (!isImage.value) {
    s.fontSize = `${n.textSize ?? 14}px`
    // 与 JVM 里的逻辑字体对齐（Windows 上 SansSerif 实际落到微软雅黑），
    // 否则浏览器字体更宽/更高，文字会被排版盒裁切。
    s.fontFamily = '"Microsoft YaHei", "PingFang SC", "Noto Sans CJK SC", sans-serif'
    const color = cssColor(n.textColor)
    if (color) s.color = color
    if (n.bold) s.fontWeight = '600'
    if (isEdit.value) {
      // EditText：文本从左上开始（Android 默认 gravity=top|start），不要用 flex 居中
      s.textAlign = 'left'
      s.lineHeight = '1.4'
      s.whiteSpace = 'pre-wrap'
      s.overflowWrap = 'anywhere'
    } else {
      // 短文本（标题/按钮/数值）强制单行：浏览器字体比 AWT 略宽时也不会折成两行
      const shortText = (n.text ?? '').trim().length <= 20
      s.whiteSpace = n.maxLines === 1 || shortText ? 'nowrap' : 'pre-wrap'
      s.overflowWrap = 'anywhere'
      Object.assign(s, gravityStyle(n.gravity, true))
    }
  }
  return s
})

const imgFit = computed(() => {
  switch (node.value.scale) {
    case 'FIT_XY':
      return 'fill'
    case 'CENTER_CROP':
      return 'cover'
    default:
      return 'contain'
  }
})

function onClick(event: MouseEvent) {
  if (!interactive.value || ctx.busy) return
  // 只有可交互节点才拦截冒泡；子 TextView 的点击要冒泡给整行
  event.stopPropagation()
  ctx.click(node.value)
}

function onInput(event: Event) {
  ctx.setDraft(node.value, (event.target as HTMLInputElement).value)
}

function onChange(event: Event) {
  ctx.edit(node.value, (event.target as HTMLInputElement).value)
}
</script>

<template>
  <template v-if="node.visibility !== 8">
    <img
      v-if="isImage"
      class="abs-img"
      :src="node.image ?? ''"
      :style="{ ...style, objectFit: imgFit }"
      :class="{ 'is-clickable': interactive && !ctx.busy }"
      alt=""
      @click="onClick"
    />
    <textarea
      v-else-if="isEdit && isMultiline"
      class="abs-input abs-textarea"
      :style="style"
      :value="ctx.draft(node)"
      :placeholder="node.hint || node.label || ''"
      :disabled="ctx.busy"
      @input="onInput"
      @change="onChange"
    />
    <input
      v-else-if="isEdit"
      class="abs-input"
      :style="style"
      :value="ctx.draft(node)"
      :placeholder="node.hint || node.label || ''"
      :disabled="ctx.busy"
      @input="onInput"
      @change="onChange"
    />
    <div
      v-else-if="isSwitch"
      class="abs-switch"
      :class="{ on: node.checked }"
      :style="style"
      @click="onClick"
    />
    <div
      v-else-if="isCheck"
      class="abs-check"
      :class="{ on: node.checked }"
      :style="style"
      @click="onClick"
    />
    <div v-else-if="isSeek" class="abs-seek" :style="style">
      <span class="abs-seek-track" />
      <span class="abs-seek-thumb" :style="{ left: `${seekPercent}%` }" />
    </div>
    <div v-else-if="isCustomCanvas" class="abs-wheel" :style="style" />
    <div
      v-else
      :style="style"
      :class="{
        'abs-clickable': interactive && !ctx.busy,
        'abs-invisible': node.visibility === 4,
      }"
      @click="onClick"
    >
      <template v-if="!isGroup">{{ node.text ?? '' }}</template>
      <SiteUiAbsNode v-for="child in item.children" :key="child.node.i" :item="child" />
    </div>
  </template>
</template>

<style scoped>
.abs-clickable {
  cursor: pointer;
}

.abs-invisible {
  visibility: hidden;
}

.abs-img {
  display: block;
}

.abs-input {
  border: 1px solid var(--el-border-color);
  border-radius: 6px;
  outline: none;
  background: color-mix(in srgb, var(--surface-inset) 60%, transparent);
  color: var(--text-regular);
  font: inherit;
}

.abs-textarea {
  resize: none;
  vertical-align: top;
}

/* Switch：按 bounds 绘制胶囊 + 圆点 */
.abs-switch {
  position: absolute;
  border-radius: 999px;
  background: #d9d9d9;
  transition: background 0.15s ease;
}

.abs-switch.on {
  background: #19c37d;
}

.abs-switch::after {
  content: '';
  position: absolute;
  top: 2px;
  left: 2px;
  width: calc(50% - 2px);
  height: calc(100% - 4px);
  border-radius: 999px;
  background: #fff;
  box-shadow: 0 1px 2px rgba(0, 0, 0, 0.22);
  transition: left 0.15s ease;
}

.abs-switch.on::after {
  left: 50%;
}

.abs-check {
  position: absolute;
  border: 2px solid #b9bdc7;
  border-radius: 6px;
  background: transparent;
}

.abs-check.on {
  border-color: #19c37d;
  background: #19c37d;
}

.abs-check.on::after {
  content: '';
  position: absolute;
  left: 50%;
  top: 46%;
  width: 5px;
  height: 10px;
  border: solid #fff;
  border-width: 0 2px 2px 0;
  transform: translate(-50%, -50%) rotate(45deg);
}

.abs-seek {
  position: absolute;
}

.abs-seek-track {
  position: absolute;
  top: 50%;
  left: 0;
  right: 0;
  height: 2px;
  transform: translateY(-50%);
  border-radius: 2px;
  background: #19c37d;
}

.abs-seek-thumb {
  position: absolute;
  top: 50%;
  width: 12px;
  height: 12px;
  transform: translate(-50%, -50%);
  border-radius: 50%;
  background: #19c37d;
  box-shadow: 0 1px 3px rgba(0, 0, 0, 0.25);
}

/* 自绘 Canvas 视图（如弹幕颜色轮）：用色轮占位，至少形状/位置对 */
.abs-wheel {
  position: absolute;
  border-radius: 50%;
  background: conic-gradient(#ff0000, #ffff00, #00ff00, #00ffff, #0000ff, #ff00ff, #ff0000);
}
</style>
