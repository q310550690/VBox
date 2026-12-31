<!-- 直播层级布局：/live 下的频道列表 / 频道详情共用。
     父布局被默认布局的 KeepAlive 缓存，从详情返回列表时不重新加载分组。 -->
<script setup lang="ts">
import { computed } from 'vue'
import { RouterView, useRoute } from 'vue-router'
import LayoutFade from '@/components/LayoutFade.vue'
import { EmptyRouteView } from './layoutGuard'

defineOptions({ name: 'LiveLayout' })

const route = useRoute()
/** 仅当前路由属于直播分组时才渲染（隐藏/缓存状态下不跟随别家路由挂载子页面） */
const isOwnRoute = computed(() => route.matched[0]?.path === '/live')
</script>

<template>
  <LayoutFade :depth="1">
    <RouterView v-slot="{ Component }">
      <KeepAlive :include="['LiveView', 'LiveDetailView']">
        <component :is="isOwnRoute ? Component : EmptyRouteView" />
      </KeepAlive>
    </RouterView>
  </LayoutFade>
</template>
