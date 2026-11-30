<!-- 统一图标组件：所有界面图标都从这里渲染
     - 图标源：@solar-icons/vue@2（Solar Icons v2，https://solar-icons.dev/）
     - 用法：<SolarIcon name="play" :size="18" />
     - linear = 常规线性；line-duotone = 选中/填充态（与 Linear 同一套线稿，只多一层 50% 副色填充）
     - 颜色跟随 CSS `color`/`currentColor`，大小由 size（px 或 CSS 长度）决定
     - 需要转圈（loading）时传 spin -->
<script setup lang="ts">
import { computed } from 'vue'
import { resolveSolarIconSize, solarIcons, type SolarIconName, type SolarIconWeight } from '@/icons/solar'

const props = withDefaults(
  defineProps<{
    /** 图标名（Solar v2，见 src/icons/solar.ts） */
    name: SolarIconName
    /** 图标尺寸，数字按 px 处理；不传则跟随父级字号（1em） */
    size?: number | string
    /** 字重：linear = 常规；line-duotone = 选中/填充态 */
    weight?: SolarIconWeight
    /** 是否旋转（loading 类图标） */
    spin?: boolean
    /** 无障碍名称；不传则视为纯装饰图标（aria-hidden） */
    label?: string
  }>(),
  {
    size: undefined,
    weight: 'linear',
    spin: false,
    label: undefined,
  },
)

const icon = computed(() =>
  props.weight === 'line-duotone'
    ? solarIcons[props.name].lineDuotone
    : solarIcons[props.name].linear,
)

/** 最终尺寸 = 名义尺寸 × 字形光学校正（见 icons/solar.ts） */
const renderedSize = computed(() => resolveSolarIconSize(props.name, props.size))
</script>

<template>
  <component
    :is="icon"
    class="solar-icon"
    :class="{ 'is-spin': spin }"
    :size="renderedSize"
    :alt="label"
    :aria-hidden="label ? undefined : 'true'"
  />
</template>

<style scoped>
.solar-icon {
  flex-shrink: 0;
  vertical-align: -0.125em;
}

.solar-icon.is-spin {
  animation: solar-icon-spin 1s linear infinite;
}

@keyframes solar-icon-spin {
  to {
    transform: rotate(360deg);
  }
}
</style>
