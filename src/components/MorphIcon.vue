<!-- 形变图标：图标本身变化时（play↔pause、sun↔moon、pip↔quit-pip…）用 morphicons 做弹簧形变
     - 只在“换图标”时使用；Linear ↔ LineDuotone 属于同一图标换字重，交给 SolarIcon 直接切换
     - 端点数据直接取 Solar v2 组件渲染出的 SVG，保证形变终态与静态图标完全一致
     - 用法：<MorphIcon name="play" :size="22" />，name 变化时自动形变 -->
<!-- reduced-motion="never"：这是一个主动的图标过渡，即使系统关闭动画也播放；
     如要跟随系统“减少动态效果”，改成 "user" 即可 -->
<script setup lang="ts">
import { computed, createApp, h } from 'vue'
import { MorphIcon as BaseMorphIcon } from 'morphicons/vue'
import { svgToIcon } from 'morphicons/adapters'
import { resolveSolarIconSize, solarIcons, type SolarIconName } from '@/icons/solar'

type SpringPreset = 'snappy' | 'smooth' | 'bouncy'
type IconData = ReturnType<typeof svgToIcon>

const props = withDefaults(
  defineProps<{
    /** 图标名（Solar v2，见 src/icons/solar.ts） */
    name: SolarIconName
    /** 图标尺寸，数字按 px 处理；默认 1em 跟随父级字号 */
    size?: number | string
    /** 弹簧手感 */
    spring?: SpringPreset
    /** 无障碍名称；不传则视为纯装饰图标（aria-hidden） */
    label?: string
  }>(),
  {
    size: '1em',
    spring: 'snappy',
    label: undefined,
  },
)

/** SVG 标记 → morphicons 的 IconNode；按图标名缓存，每个图标只转一次 */
const iconCache = new Map<SolarIconName, IconData>()

function renderSvg(name: SolarIconName): string {
  if (typeof document === 'undefined') return ''
  const host = document.createElement('div')
  const app = createApp({ render: () => h(solarIcons[name].linear, { size: 24 }) })
  app.mount(host)
  const markup = host.querySelector('svg')?.outerHTML ?? ''
  app.unmount()
  return markup
}

function iconData(name: SolarIconName): IconData {
  let data = iconCache.get(name)
  if (!data) {
    const markup = renderSvg(name)
    if (!markup) throw new Error(`MorphIcon: 无法渲染图标 ${name}`)
    data = svgToIcon(markup)
    iconCache.set(name, data)
  }
  return data
}

const icon = computed(() => iconData(props.name))
const iconSize = computed(() => resolveSolarIconSize(props.name, props.size))
</script>

<template>
  <BaseMorphIcon
    class="solar-icon morph-icon"
    :icon="icon"
    :size="iconSize"
    :stroke-width="1.5"
    :spring="spring"
    :label="label"
    reduced-motion="never"
  />
</template>

<style scoped>
.morph-icon {
  flex-shrink: 0;
  vertical-align: -0.125em;
}
</style>
