<!-- 搜索输入框：自动聚焦、Enter 搜索、Esc 清空、前缀搜索图标；搜索按钮为 32px 圆形纯图标 -->
<script setup lang="ts">
import { nextTick, onMounted, ref } from 'vue'
import type { InputInstance } from 'element-plus'
import SolarIcon from '@/components/SolarIcon.vue'

withDefaults(
  defineProps<{
    /** 当前关键词（v-model） */
    modelValue: string
    /** 搜索请求进行中（搜索按钮 loading） */
    loading?: boolean
    /** 占位文案 */
    placeholder?: string
  }>(),
  {
    loading: false,
    placeholder: '输入片名 / 演员 / 关键词',
  },
)

const emit = defineEmits<{
  (e: 'update:modelValue', value: string): void
  (e: 'search'): void
  (e: 'clear'): void
}>()

const inputRef = ref<InputInstance>()

/** 聚焦输入框（页面空态「换个关键词」与自动聚焦复用） */
function focus() {
  void nextTick(() => inputRef.value?.focus())
}

onMounted(focus)

defineExpose({ focus })

function onUpdate(value: string) {
  emit('update:modelValue', value)
}

/** Enter 触发搜索；Esc 清空输入并通知页面复位结果 */
function onKeydown(evt: Event) {
  const event = evt as KeyboardEvent
  if (event.key === 'Enter') {
    event.preventDefault()
    emit('search')
  } else if (event.key === 'Escape') {
    event.preventDefault()
    emit('update:modelValue', '')
    emit('clear')
  }
}
</script>

<template>
  <div class="search-input">
    <el-input
      ref="inputRef"
      :model-value="modelValue"
      :placeholder="placeholder"
      clearable
      aria-label="搜索关键词"
      @update:model-value="onUpdate"
      @keydown="onKeydown"
    >
      <template #prefix>
        <SolarIcon name="magnifier" size="1em" />
      </template>
    </el-input>
    <el-button
      type="primary"
      circle
      :loading="loading"
      aria-label="搜索"
      @click="emit('search')"
    >
      <template #icon><SolarIcon name="magnifier" size="1em" /></template>
    </el-button>
  </div>
</template>

<style scoped>

/* 保留：搜索输入撑满布局（min-width:0，与路径输入不同） */
.search-input {
  box-sizing: border-box;
  display: flex;
  align-items: center;
  gap: var(--space-1);
  width: 100%;
  min-width: 0;
  height: 40px;
  padding: var(--space-1);
  border-radius: var(--radius-pill);
  background: var(--surface-card);
  box-shadow: var(--shadow-1);
}

.search-input :deep(.el-input) {
  flex: 1 1 auto;
  min-width: 0;
  height: 32px;
}

.search-input :deep(.el-input__wrapper) {
  height: 32px;
  padding: 0 var(--space-2) 0 var(--space-3);
  border-radius: var(--radius-pill);
  background: var(--surface-inset);
  box-shadow: none;
}

.search-input :deep(.el-input__wrapper:hover) {
  box-shadow: none;
}

.search-input :deep(.el-input__wrapper.is-focus) {
  box-shadow: var(--ring);
}

.search-input :deep(.el-input__inner) {
  height: 32px;
  color: var(--text);
  font-size: var(--fs-body);
  line-height: 32px;
}

.search-input :deep(.el-input__prefix) {
  color: var(--text-muted);
}

.search-input :deep(.el-input__clear) {
  color: var(--text-muted);
}

.search-input :deep(.el-button) {
  flex: none;
  width: 32px;
  height: 32px;
  min-height: 32px;
  margin: 0;
  padding: 0;
  border-radius: 50%;
}
</style>
