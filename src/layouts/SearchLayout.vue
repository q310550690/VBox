<!-- 点播搜索层级布局：/vod/search 下的搜索页 / 详情页共用。
     详情页返回时由 evictDetailView() 暂时从 include 中移除，确保页面销毁；
     侧栏切走时不调用，详情页仍随本布局缓存。 -->
<script setup lang="ts">
import { computed } from 'vue'
import { RouterView, useRoute } from 'vue-router'
import LayoutFade from '@/components/LayoutFade.vue'
import { detailCached } from './vodDetailCache'
import { EmptyRouteView } from './layoutGuard'

defineOptions({ name: 'SearchLayout' })

const route = useRoute()
/** 仅当前路由属于搜索子路由时才渲染（隐藏/缓存状态下不跟随别家路由挂载详情页） */
const isOwnRoute = computed(() => route.matched.some((r) => r.path === '/vod/search'))
const keepAliveInclude = computed(() =>
  detailCached.value
    ? ['SearchView', 'DetailView']
    : ['SearchView'],
)
</script>

<template>
  <LayoutFade :depth="2">
    <RouterView v-slot="{ Component }">
      <KeepAlive :include="keepAliveInclude">
        <component :is="isOwnRoute ? Component : EmptyRouteView" />
      </KeepAlive>
    </RouterView>
  </LayoutFade>
</template>
