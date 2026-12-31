/** 来源下拉框：点播 / 云盘 / 直播 + 已安装（或开发中）插件名称。 */
<script setup lang="ts">
import { computed, onMounted } from 'vue'
import SolarIcon from '@/components/SolarIcon.vue'
import { solarIcons, type SolarIconName } from '@/icons/solar'
import { usePluginsStore } from '@/store/plugins'
import {
  LIBRARY_BUILTIN_SOURCES,
  pluginSourceKey,
  type LibrarySourceOption,
} from '@/utils/librarySource'

const props = defineProps<{
  modelValue: string
  ariaLabel?: string
}>()

const emit = defineEmits<{
  (e: 'update:modelValue', value: string): void
}>()

const plugins = usePluginsStore()

function pluginIcon(icon: string | null | undefined): SolarIconName {
  return icon && icon in solarIcons ? (icon as SolarIconName) : 'box'
}

const options = computed<LibrarySourceOption[]>(() => {
  const list = [...LIBRARY_BUILTIN_SOURCES]
  const seen = new Set<string>()
  for (const plugin of plugins.installed) {
    if (!plugin.id || !plugin.ratingAllowed || seen.has(plugin.id)) continue
    seen.add(plugin.id)
    list.push({
      key: pluginSourceKey(plugin.id),
      label: plugin.name || plugin.id,
      icon: pluginIcon(plugin.nav[0]?.icon),
      iconImage: plugin.icon || null,
      kind: 'plugin',
      pluginId: plugin.id,
    })
  }
  for (const dev of plugins.dev) {
    if (!dev.pluginId || !dev.enabled || !dev.available || !dev.ratingAllowed || seen.has(dev.pluginId)) continue
    seen.add(dev.pluginId)
    list.push({
      key: pluginSourceKey(dev.pluginId),
      label: dev.name || dev.pluginId,
      icon: pluginIcon(dev.contributes.nav[0]?.icon),
      iconImage: dev.icon || null,
      kind: 'plugin',
      pluginId: dev.pluginId,
    })
  }
  return list
})

const selectedOption = computed<LibrarySourceOption>(
  () => options.value.find((option) => option.key === props.modelValue) ?? options.value[0],
)

function onChange(value: unknown) {
  const next = String(value ?? '')
  if (next !== props.modelValue) emit('update:modelValue', next)
}

onMounted(() => {
  if (!plugins.loaded) void plugins.refresh()
})
</script>

<template>
  <el-select
    class="library-source-select"
    :model-value="modelValue"
    :aria-label="ariaLabel || '选择来源'"
    @update:model-value="onChange"
  >
    <template #label>
      <span class="library-source-option">
        <img
          v-if="selectedOption.iconImage"
          class="library-source-icon library-source-image"
          :src="selectedOption.iconImage"
          alt=""
          aria-hidden="true"
          decoding="async"
          draggable="false"
        />
        <SolarIcon v-else class="library-source-icon" :name="selectedOption.icon" :size="15" />
        <span class="library-source-label">{{ selectedOption.label }}</span>
      </span>
    </template>
    <el-option
      v-for="option in options"
      :key="option.key"
      :label="option.label"
      :value="option.key"
    >
      <span class="library-source-option">
        <img
          v-if="option.iconImage"
          class="library-source-icon library-source-image"
          :src="option.iconImage"
          alt=""
          aria-hidden="true"
          loading="lazy"
          decoding="async"
          draggable="false"
        />
        <SolarIcon v-else class="library-source-icon" :name="option.icon" :size="15" />
        <span class="library-source-label">{{ option.label }}</span>
      </span>
    </el-option>
  </el-select>
</template>

<style scoped>
.library-source-select {
  flex: none;
  width: max-content;
  min-width: 96px;
  max-width: 240px;
}

.library-source-select :deep(.el-select__wrapper) {
  box-sizing: border-box;
  display: flex;
  align-items: center;
  gap: 4px;
  height: 40px;
  min-height: 40px;
  padding: 0 12px;
  border: 0;
  border-radius: var(--radius-pill);
  background: var(--surface-card);
  box-shadow: var(--shadow-1) !important;
  line-height: 1;
  transition: box-shadow 0.18s var(--ease);
}

.library-source-select :deep(.el-select__wrapper:hover),
.library-source-select :deep(.el-select__wrapper.is-focused) {
  border: 0;
  box-shadow: var(--shadow-1) !important;
}

.library-source-select :deep(.el-select__selection) {
  display: flex;
  flex: 1 1 auto;
  align-items: center;
  min-width: 0;
  height: 100%;
  gap: 4px;
  line-height: 1;
}

.library-source-select :deep(.el-select__selected-item) {
  display: flex;
  align-items: center;
  color: var(--text-muted);
  font-size: 12.5px;
  font-weight: 500;
  line-height: 1;
}

.library-source-select :deep(.el-select__placeholder) {
  position: static;
  display: flex;
  align-items: center;
  width: auto;
  max-width: 100%;
  height: auto;
  overflow: hidden;
  text-overflow: ellipsis;
  transform: none;
  line-height: 1;
}

.library-source-select :deep(.el-select__suffix) {
  display: flex;
  flex: none;
  align-items: center;
  line-height: 1;
}

.library-source-select :deep(.el-select__caret) {
  color: var(--text-muted);
}
</style>

<style>
.library-source-option {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
  line-height: 1;
}

.library-source-option .library-source-icon {
  flex: none;
  width: 15px;
  height: 15px;
  color: var(--text-muted);
}

.library-source-option .library-source-image {
  display: block;
  border-radius: 4px;
  object-fit: cover;
}

.library-source-option .library-source-label {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  line-height: 15px;
}
</style>
