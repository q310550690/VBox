<!-- 收藏层级布局：/favorites 下的收藏列表 / 详情共用。
     详情复用点播的 DetailView；返回时从 KeepAlive 剔除。 -->
<script setup lang="ts">
import { computed } from 'vue'
import { RouterView, useRoute } from 'vue-router'
import LayoutFade from '@/components/LayoutFade.vue'
import { detailCached } from './vodDetailCache'
import { EmptyRouteView } from './layoutGuard'

defineOptions({ name: 'FavoritesLayout' })

const route = useRoute()
/** 仅当前路由属于收藏分组时才渲染（隐藏/缓存状态下不跟随别家路由挂载详情页） */
const isOwnRoute = computed(() => route.matched[0]?.path === '/favorites')
const keepAliveInclude = computed(() =>
  detailCached.value
    ? ['FavoritesView', 'DetailView']
    : ['FavoritesView'],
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
