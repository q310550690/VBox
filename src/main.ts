// 应用入口：Vue 3 + Pinia + Vue Router + Element Plus（按需引入）
// 图标统一使用 @solar-icons/vue v2 的 Linear / LineDuotone（经 components/SolarIcon.vue 渲染）；
// 颜色/字体全部由 styles/theme.scss（听墨主题）提供
import { createApp } from 'vue'
import { createPinia } from 'pinia'
import {
  ElAlert,
  ElButton,
  ElCheckbox,
  ElCollapse,
  ElCollapseItem,
  ElDialog,
  ElDropdown,
  ElDropdownItem,
  ElDropdownMenu,
  ElEmpty,
  ElImage,
  ElInput,
  ElInputNumber,
  ElOption,
  ElPagination,
  ElPopconfirm,
  ElPopover,
  ElProgress,
  ElRadio,
  ElRadioGroup,
  ElScrollbar,
  ElSelect,
  ElSkeleton,
  ElSkeletonItem,
  ElSlider,
  ElSwitch,
  ElTable,
  ElTableColumn,
  ElTag,
  ElTooltip,
  provideGlobalConfig,
} from 'element-plus'
import zhCn from 'element-plus/es/locale/lang/zh-cn'

// 样式加载顺序不可调换：
// 1) Element Plus 按需组件样式（含 base / popper 等依赖）  2) 官方暗色变量
// 3) 听墨多主题  4) 设计 token / 全局基础
// 5) 共享 VBox UI Kit（原生组件与插件 iframe 同一份样式源）  6) Element Plus 用户覆盖层（必须最后加载）
import 'element-plus/es/components/alert/style/css'
import 'element-plus/es/components/button/style/css'
import 'element-plus/es/components/checkbox/style/css'
import 'element-plus/es/components/collapse/style/css'
import 'element-plus/es/components/collapse-item/style/css'
import 'element-plus/es/components/dialog/style/css'
import 'element-plus/es/components/dropdown/style/css'
import 'element-plus/es/components/dropdown-item/style/css'
import 'element-plus/es/components/dropdown-menu/style/css'
import 'element-plus/es/components/empty/style/css'
import 'element-plus/es/components/image/style/css'
import 'element-plus/es/components/input/style/css'
import 'element-plus/es/components/input-number/style/css'
import 'element-plus/es/components/option/style/css'
import 'element-plus/es/components/pagination/style/css'
import 'element-plus/es/components/popconfirm/style/css'
import 'element-plus/es/components/popover/style/css'
import 'element-plus/es/components/progress/style/css'
import 'element-plus/es/components/radio/style/css'
import 'element-plus/es/components/radio-group/style/css'
import 'element-plus/es/components/scrollbar/style/css'
import 'element-plus/es/components/select/style/css'
import 'element-plus/es/components/skeleton/style/css'
import 'element-plus/es/components/skeleton-item/style/css'
import 'element-plus/es/components/slider/style/css'
import 'element-plus/es/components/switch/style/css'
import 'element-plus/es/components/table/style/css'
import 'element-plus/es/components/table-column/style/css'
import 'element-plus/es/components/tag/style/css'
import 'element-plus/es/components/tooltip/style/css'
// 命令式组件（ElMessage / ElMessageBox 在业务模块里直接 import，不会走模板解析）
import 'element-plus/es/components/message/style/css'
import 'element-plus/es/components/message-box/style/css'
import 'element-plus/theme-chalk/dark/css-vars.css'
import './styles/theme.scss'
import './styles/tokens.css'
import './styles/base.css'
import './styles/vbox-ui-kit.css'
import './styles/element-user.scss'

import { getCurrentWindow } from '@tauri-apps/api/window'

import App from './App.vue'
import router from './router'

/** 全局注册的 Element Plus 组件（模板中出现的全部 el-* 标签） */
const ELEMENT_COMPONENTS = [
  ElAlert,
  ElButton,
  ElCheckbox,
  ElCollapse,
  ElCollapseItem,
  ElDialog,
  ElDropdown,
  ElDropdownItem,
  ElDropdownMenu,
  ElEmpty,
  ElImage,
  ElInput,
  ElInputNumber,
  ElOption,
  ElPagination,
  ElPopconfirm,
  ElPopover,
  ElProgress,
  ElRadio,
  ElRadioGroup,
  ElScrollbar,
  ElSelect,
  ElSkeleton,
  ElSkeletonItem,
  ElSlider,
  ElSwitch,
  ElTable,
  ElTableColumn,
  ElTag,
  ElTooltip,
]

async function bootstrap(): Promise<void> {
  const app = createApp(App)
  app.use(createPinia())
  for (const component of ELEMENT_COMPONENTS) app.use(component)
  // 等价于原先 app.use(ElementPlus, { locale: zhCn }) 的全局配置（语言包等）
  provideGlobalConfig({ locale: zhCn }, app, true)
  app.use(router)
  // 等初始路由（含懒加载视图）解析完再挂载：否则独立插件窗口会先按默认路由渲染一帧
  // DefaultLayout（主窗口侧栏/点播页），表现为弹窗打开瞬间闪出左边栏。
  try {
    await router.isReady()
  } catch (err) {
    console.warn('[vbox] 初始路由解析失败', err)
  }
  app.mount('#app')

  // 窗口创建时即显示（tauri.conf.json 的 visible: true），由 index.html 里的内联启动占位
  // 保证「立刻有画面」；挂载完成后的首帧把占位淡出。浏览器预览同样适用。
  const bootSplash = document.getElementById('boot-splash')
  if (bootSplash) {
    const dismissSplash = () => {
      bootSplash.classList.add('boot-splash--hide')
      window.setTimeout(() => bootSplash.remove(), 220)
    }
    requestAnimationFrame(() => requestAnimationFrame(dismissSplash))
  }

  // 兜底：若窗口仍以隐藏方式创建（自定义配置/旧二进制），挂载后主动 show。
  if (typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window) {
    let shown = false
    const reveal = () => {
      if (shown) return
      shown = true
      const win = getCurrentWindow()
      void win.show().then(() => win.setFocus()).catch((err) => console.warn('[vbox] 窗口显示失败', err))
    }
    requestAnimationFrame(() => requestAnimationFrame(reveal))
    window.setTimeout(reveal, 3000)
  }
}

void bootstrap()
