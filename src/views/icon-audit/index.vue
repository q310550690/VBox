<!-- 临时审计页：测量所有已注册图标的墨迹包围盒（仅开发环境使用，测完删除） -->
<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { solarIcons, type SolarIconName } from '@/icons/solar'

const names = Object.keys(solarIcons) as SolarIconName[]
const grid = ref<HTMLElement | null>(null)

onMounted(() => {
  const rows = names.map((name) => {
    const el = grid.value?.querySelector(`[data-name="${name}"] svg`) as SVGSVGElement | null
    if (!el) return { name, w: 0, h: 0, area: 0 }
    let box: { x: number; y: number; w: number; h: number } | null = null
    for (const p of el.querySelectorAll('path,circle,rect,line,polyline,polygon')) {
      let r: DOMRect
      try {
        r = (p as SVGGraphicsElement).getBBox()
      } catch {
        continue
      }
      if (!box) box = { x: r.x, y: r.y, w: r.width, h: r.height }
      else {
        const x1 = Math.min(box.x, r.x)
        const y1 = Math.min(box.y, r.y)
        const x2 = Math.max(box.x + box.w, r.x + r.width)
        const y2 = Math.max(box.y + box.h, r.y + r.height)
        box = { x: x1, y: y1, w: x2 - x1, h: y2 - y1 }
      }
    }
    return {
      name,
      w: box ? +box.w.toFixed(2) : 0,
      h: box ? +box.h.toFixed(2) : 0,
      area: box ? Math.round(box.w * box.h) : 0,
    }
  })
  ;(window as unknown as { __iconAudit: typeof rows }).__iconAudit = rows
})
</script>

<template>
  <div ref="grid" style="display: flex; flex-wrap: wrap; gap: 8px; padding: 24px">
    <div v-for="name in names" :key="name" :data-name="name" :title="name">
      <component :is="solarIcons[name].linear" :size="24" />
    </div>
  </div>
</template>
