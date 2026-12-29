<!-- 海报卡片（统一样式基座）：历史记录 / 收藏 / 搜索 / 点播 / 豆瓣 共用一张卡
     结构固定为「2:3 封面 + 标题 + 次要信息 + 弱化信息」，避免各页面各写一套样式：
     - 封面：懒加载 + 失败回退首字
     - 右上角角标：进度百分比（progress）/ 豆瓣评分（rating）
     - 封面底部进度条（progress > 0 时显示）
     - 封面 hover 操作区：由业务方通过 #actions 插槽传入（播放 / 删除 / 取消收藏…），
       按钮统一用 .vbox-poster-card__action 样式（由 UI Kit 提供）
     只负责展示与点击语义；数据拼装、百分比/评分计算留在各业务卡片里。 -->
<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import SolarIcon from '@/components/SolarIcon.vue'

/** 封面右上角角标 */
interface PosterCardBadge {
  text: string
  /** progress = 播放进度胶囊（白字）；rating = 评分（金色 + 星标） */
  tone?: 'progress' | 'rating'
}

const props = withDefaults(
  defineProps<{
    /** 片名（卡片标题，最多 2 行） */
    title: string
    /** 封面地址 */
    cover?: string | null
    /** 封面 alt；默认用 title */
    alt?: string
    /** 右上角角标 */
    badge?: PosterCardBadge | null
    /** 封面底部进度条百分比 0-100（不传 / 0 不显示） */
    progress?: number
    /** 次要信息一行（如 站点·集数 / 年份·地区）；传空串会保留一行空白以对齐网格 */
    subtitle?: string
    /** 弱化信息一行（如 日期·已看时长 / 简介） */
    description?: string
    /** 原生 title 提示（悬停提示，如「点击继续观看」） */
    hint?: string
    /** 禁用态：点击与键盘都不触发 open */
    disabled?: boolean
    /** 无障碍名称；默认由 title / subtitle / description 拼出 */
    ariaLabel?: string
  }>(),
  {
    cover: null,
    alt: undefined,
    badge: null,
    progress: 0,
    subtitle: undefined,
    description: undefined,
    hint: undefined,
    disabled: false,
    ariaLabel: undefined,
  },
)

const emit = defineEmits<{
  (e: 'open'): void
}>()

/** 封面加载失败标记：失败后回退为首字占位 */
const coverFailed = ref(false)

/** 切换条目时复位失败标记，避免图片地址变化后仍显示占位 */
watch(
  () => props.cover,
  () => {
    coverFailed.value = false
  },
)

const showCover = computed(() => Boolean(props.cover) && !coverFailed.value)
const initial = computed(() => props.title.trim().charAt(0) || '影')
const progressPercent = computed(() => {
  const value = Number.isFinite(props.progress) ? props.progress : 0
  return Math.max(0, Math.min(100, Math.round(value)))
})

const computedAriaLabel = computed(() => {
  if (props.ariaLabel) return props.ariaLabel
  const bits = [props.title, props.subtitle, props.description]
    .filter((value): value is string => Boolean(value && value.trim()))
  return bits.join('，')
})

function open() {
  if (props.disabled) return
  emit('open')
}

function onKeydown(event: KeyboardEvent) {
  // 只处理卡片本身获得焦点时的按键；hover 操作按钮内部的按键不冒泡触发卡片
  if (event.target !== event.currentTarget) return
  if (event.key === 'Enter' || event.key === ' ') {
    event.preventDefault()
    open()
  }
}
</script>

<template>
  <div
    class="vbox-poster-card"
    :class="{ 'is-disabled': disabled }"
    role="button"
    :tabindex="disabled ? -1 : 0"
    :aria-disabled="disabled || undefined"
    :aria-label="computedAriaLabel"
    :title="hint"
    @click="open"
    @keydown="onKeydown"
  >
    <span class="vbox-poster-card__cover">
      <img
        v-if="showCover"
        class="vbox-poster-card__img"
        :src="cover ?? ''"
        :alt="alt ?? title"
        loading="lazy"
        decoding="async"
        @error="coverFailed = true"
      />
      <span v-else class="vbox-poster-card__fallback" aria-hidden="true">{{ initial }}</span>

      <!-- 右上角角标 -->
      <span v-if="badge" class="vbox-poster-card__badge" :class="`vbox-poster-card__badge--${badge.tone ?? 'progress'}`">
        <SolarIcon v-if="badge.tone === 'rating'" name="star" :size="11" />
        {{ badge.text }}
      </span>

      <!-- 封面 hover 操作：业务按钮（播放 / 删除 / 取消收藏…） -->
      <span v-if="$slots.actions" class="vbox-poster-card__actions">
        <slot name="actions" />
      </span>

      <!-- 封面底部进度条 -->
      <span v-if="progressPercent > 0" class="vbox-poster-card__progress" aria-hidden="true">
        <span class="vbox-poster-card__progress-fill" :style="{ width: `${progressPercent}%` }" />
      </span>
    </span>

    <span class="vbox-poster-card__meta">
      <span class="vbox-poster-card__title">{{ title }}</span>
      <span v-if="subtitle !== undefined" class="vbox-poster-card__line">{{ subtitle }}</span>
      <span v-if="description !== undefined" class="vbox-poster-card__line vbox-poster-card__line--desc">{{ description }}</span>
    </span>
  </div>
</template>

