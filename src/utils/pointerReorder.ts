// 指针拖拽排序：不依赖 HTML5 Drag and Drop，避免 Tauri（Windows/WebView2）原生文件拖放
// 拦截前端 dragstart 导致无法拖动排序的问题。按下后移动超过阈值才进入拖拽，普通点击不受影响。
import { onBeforeUnmount, ref } from 'vue'

export interface PointerDropTarget {
  key: string
  after: boolean
}

export interface PointerReorderOptions {
  /** 当前可参与排序的列表容器 */
  getContainer: () => HTMLElement | null
  /** 排序行选择器（行上需带 rowKeyAttribute 指定的属性） */
  rowSelector: string
  /** 行对应的排序键属性名，默认 data-sort-key */
  rowKeyAttribute?: string
  /** 命中这些元素时不启动拖拽（如内部按钮、菜单、输入框） */
  ignoreSelector?: string
  /** 启动拖拽所需的移动距离（px） */
  threshold?: number
  /** 松手并命中有效目标时回调 */
  onReorder: (sourceKey: string, targetKey: string, after: boolean) => void
}

export function usePointerReorder(options: PointerReorderOptions) {
  const draggingKey = ref('')
  const dropTarget = ref<PointerDropTarget | null>(null)
  const keyAttribute = options.rowKeyAttribute ?? 'data-sort-key'
  let cleanup: (() => void) | null = null
  let swallowHandler: ((event: MouseEvent) => void) | null = null
  let swallowTimer: number | undefined

  /** 拖拽结束后浏览器仍会派发一次 click（会误触链接跳转/按钮），吞掉这一次 */
  function swallowNextClick() {
    if (swallowHandler) {
      window.removeEventListener('click', swallowHandler, true)
      swallowHandler = null
    }
    if (swallowTimer !== undefined) {
      window.clearTimeout(swallowTimer)
      swallowTimer = undefined
    }
    const handler = (event: MouseEvent) => {
      event.preventDefault()
      event.stopPropagation()
      window.removeEventListener('click', handler, true)
      if (swallowHandler === handler) swallowHandler = null
    }
    swallowHandler = handler
    window.addEventListener('click', handler, true)
    swallowTimer = window.setTimeout(() => {
      window.removeEventListener('click', handler, true)
      if (swallowHandler === handler) swallowHandler = null
      swallowTimer = undefined
    }, 80)
  }

  function onPointerDown(event: PointerEvent, sourceKey: string) {
    if (event.button !== 0 || !event.isPrimary || draggingKey.value) return
    if (!sourceKey) return
    const target = event.target as Element | null
    if (options.ignoreSelector && target?.closest(options.ignoreSelector)) return

    const rowEl = event.currentTarget as HTMLElement | null
    const startX = event.clientX
    const startY = event.clientY
    const threshold = options.threshold ?? 6
    let started = false
    let captured = false

    const move = (ev: PointerEvent) => {
      if (ev.pointerId !== event.pointerId) return
      if (!started) {
        const dx = ev.clientX - startX
        const dy = ev.clientY - startY
        if (Math.hypot(dx, dy) < threshold) return
        started = true
        draggingKey.value = sourceKey
        dropTarget.value = null
        document.body.classList.add('is-pointer-reordering')
        if (rowEl && !captured) {
          try {
            rowEl.setPointerCapture(ev.pointerId)
            captured = true
          } catch {
            // 不支持指针捕获时继续依赖 window 监听
          }
        }
      }
      ev.preventDefault()

      const container = options.getContainer()
      if (!container) return
      const rows = Array.from(container.querySelectorAll<HTMLElement>(options.rowSelector))
      let best: { key: string; rect: DOMRect; distance: number } | null = null
      for (const row of rows) {
        const key = row.getAttribute(keyAttribute) ?? ''
        if (!key || key === sourceKey) continue
        const rect = row.getBoundingClientRect()
        const distance =
          ev.clientY < rect.top
            ? rect.top - ev.clientY
            : ev.clientY > rect.bottom
              ? ev.clientY - rect.bottom
              : 0
        if (!best || distance < best.distance) best = { key, rect, distance }
      }
      if (!best || best.distance > 48) {
        dropTarget.value = null
        return
      }
      const after = ev.clientY > best.rect.top + best.rect.height / 2
      const current = dropTarget.value
      if (!current || current.key !== best.key || current.after !== after) {
        dropTarget.value = { key: best.key, after }
      }
    }

    const finish = () => {
      window.removeEventListener('pointermove', move, true)
      window.removeEventListener('pointerup', finish, true)
      window.removeEventListener('pointercancel', finish, true)
      window.removeEventListener('blur', finish)
      cleanup = null
      if (captured && rowEl) {
        try {
          rowEl.releasePointerCapture(event.pointerId)
        } catch {
          // 已释放
        }
      }
      const wasDragging = started
      const target = dropTarget.value
      draggingKey.value = ''
      dropTarget.value = null
      document.body.classList.remove('is-pointer-reordering')
      if (wasDragging) {
        swallowNextClick()
        if (target && target.key !== sourceKey) {
          options.onReorder(sourceKey, target.key, target.after)
        }
      }
    }

    cleanup?.()
    cleanup = finish
    window.addEventListener('pointermove', move, true)
    window.addEventListener('pointerup', finish, true)
    window.addEventListener('pointercancel', finish, true)
    window.addEventListener('blur', finish)
  }

  onBeforeUnmount(() => {
    cleanup?.()
    cleanup = null
    if (swallowHandler) {
      window.removeEventListener('click', swallowHandler, true)
      swallowHandler = null
    }
    if (swallowTimer !== undefined) {
      window.clearTimeout(swallowTimer)
      swallowTimer = undefined
    }
    document.body.classList.remove('is-pointer-reordering')
  })

  return { draggingKey, dropTarget, onPointerDown }
}
