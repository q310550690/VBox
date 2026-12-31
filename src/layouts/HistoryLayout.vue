<!-- 历史记录层级布局：/history 下的历史列表 / 详情共用。
     详情复用点播的 DetailView；返回时从 KeepAlive 剔除。 -->
<script setup lang="ts">
import { computed } from 'vue'
import { RouterView, useRoute } from 'vue-router'
import LayoutFade from '@/components/LayoutFade.vue'
import { detailCached } from './vodDetailCache'
import { EmptyRouteView } from './layoutGuard'

defineOptions({ name: 'HistoryLayout' })

const route = useRoute()
/** 仅当前路由属于历史分组时才渲染（隐藏/缓存状态下不跟随别家路由挂载详情页） */
const isOwnRoute = computed(() => route.matched[0]?.path === '/history')
const keepAliveInclude = computed(() =>
  detailCached.value
    ? ['HistoryView', 'DetailView']
    : ['HistoryView'],
)
</script>

<template>
  <LayoutFade :depth="1">
    <RouterView v-slot="{ Component }">
      <KeepAlive :include="keepAliveInclude">
        <component :is="isOwnRoute ? Component : EmptyRouteView" />
      </KeepAlive>
    </RouterView>
  </LayoutFade>
</template>
