<!-- 视频卡片：点播 / 搜索等列表复用（视觉与交互统一在 PosterCard，这里只做数据映射） -->
<script setup lang="ts">
import { computed } from 'vue'
import PosterCard from '@/components/PosterCard.vue'
import { proxyImage } from '@/utils/image'
import type { VideoItem } from '@/types'

const props = defineProps<{
  /** 视频条目 */
  item: VideoItem
  /** 禁用态（如源类型暂不支持时置灰） */
  disabled?: boolean
  /** 本机图片代理前缀（空 = 直连封面地址） */
  imageProxy?: string | null
}>()

/** catvod 封面可能带 `@Referer=…` 防盗链标记，统一走本机代理（空时原样返回） */
const cover = computed(() => proxyImage(props.item.cover, props.imageProxy))

const emit = defineEmits<{
  (e: 'open', item: VideoItem): void
}>()
</script>

<template>
  <PosterCard
    :title="props.item.name"
    :cover="cover"
    :subtitle="props.item.remark ?? ''"
    :description="props.item.siteName ? `来源 · ${props.item.siteName}` : undefined"
    :disabled="props.disabled"
    @open="emit('open', props.item)"
  />
</template>
