<!-- 点播层级布局：/vod 下的首页 / 搜索布局共用。
     父布局被默认布局的 KeepAlive 缓存；搜索布局自己缓存搜索页和详情页。 -->
<script setup lang="ts">
import { computed } from 'vue'
import { RouterView, useRoute } from 'vue-router'
import LayoutFade from '@/components/LayoutFade.vue'
import { EmptyRouteView } from './layoutGuard'

defineOptions({ name: 'VodLayout' })

const route = useRoute()
/** 仅当前路由属于本布局时才渲染子 RouterView（避免 KeepAlive 隐藏布局跟随全局路由挂载别家页面） */
const isOwnRoute = computed(() => route.matched[0]?.path === '/vod')
</script>

<template>
  <LayoutFade :depth="1">
    <RouterView v-slot="{ Component }">
      <KeepAlive :include="['VodView', 'SearchLayout']">
        <component :is="isOwnRoute ? Component : EmptyRouteView" />
      </KeepAlive>
    </RouterView>
  </LayoutFade>
</template>
