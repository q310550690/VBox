<!-- 页面级滚动容器：每个页面自己持有 el-scrollbar，
     页面被 KeepAlive 缓存时，滚动位置随页面 DOM 一起保留，不再依赖外壳的共享滚动区。 -->
<script setup lang="ts">
import { ref } from 'vue'
import { ElScrollbar } from 'element-plus'
import SolarIcon from '@/components/SolarIcon.vue'

defineOptions({ name: 'PageScroll', inheritAttrs: false })

// fill: 页面内容不足一屏时也撑满滚动视口（页内 flex 才能拿到剩余高度）
const props = withDefaults(
  defineProps<{
    fill?: boolean
    backTop?: boolean
    backTopThreshold?: number
  }>(),
  {
    fill: false,
    backTop: true,
    backTopThreshold: 360,
  },
)

const emit = defineEmits<{
  (e: 'scroll', payload: { scrollTop: number; scrollLeft: number }): void
}>()

const scrollbarRef = ref<InstanceType<typeof ElScrollbar> | null>(null)
const showBackTop = ref(false)

function onScroll(payload: { scrollTop: number; scrollLeft: number }): void {
  if (props.backTop) showBackTop.value = payload.scrollTop > props.backTopThreshold
  emit('scroll', payload)
}

function scrollToTop(): void {
  const smooth =
    typeof window !== 'undefined' &&
    !window.matchMedia('(prefers-reduced-motion: reduce)').matches
  scrollbarRef.value?.scrollTo({ top: 0, behavior: smooth ? 'smooth' : 'auto' })
  showBackTop.value = false
}

function setScrollTop(value: number): void {
  scrollbarRef.value?.setScrollTop(value)
  if (value <= props.backTopThreshold) showBackTop.value = false
}

function setScrollLeft(value: number): void {
  scrollbarRef.value?.setScrollLeft(value)
}

function scrollTo(target: ScrollToOptions | number, y?: number): void {
  if (typeof target === 'number') {
    scrollbarRef.value?.scrollTo({ left: target, top: y ?? 0 })
    return
  }
  scrollbarRef.value?.scrollTo(target)
  if ((target.top ?? 0) <= props.backTopThreshold) showBackTop.value = false
}

function update(): void {
  scrollbarRef.value?.update()
}

defineExpose({ scrollToTop, setScrollTop, setScrollLeft, scrollTo, update })
</script>

<template>
  <el-scrollbar
    ref="scrollbarRef"
    v-bind="$attrs"
    class="page-scroll vbox-page-scroll"
    :class="{ 'page-scroll--fill vbox-page-scroll--fill': fill }"
    @scroll="onScroll"
  >
    <slot />
  </el-scrollbar>
  <button
    v-if="backTop"
    type="button"
    class="vbox-back-top"
    :class="{ 'is-visible': showBackTop }"
    :aria-hidden="!showBackTop"
    :tabindex="showBackTop ? 0 : -1"
    aria-label="返回顶部"
    title="返回顶部"
    @click="scrollToTop"
  >
    <SolarIcon name="alt-arrow-up" :size="18" />
  </button>
</template>
