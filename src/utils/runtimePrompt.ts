// 缺失运行时的识别与统一弹窗确认
import { ElMessage, ElMessageBox } from 'element-plus'
import router from '@/router'
import { useRuntimeStore } from '@/store/runtime'
import type { RuntimeId } from '@/types'

export const RUNTIME_LABEL: Record<RuntimeId, string> = {
  python: 'Python',
  node: 'Node.js',
  jvm: 'JRE / JVM',
  ffmpeg: 'FFmpeg',
}

export const RUNTIME_PURPOSE: Record<RuntimeId, string> = {
  python: '执行 .py 蜘蛛脚本',
  node: '运行 drpy 规则',
  jvm: '运行 jar 蜘蛛站点（兼容层）',
  ffmpeg: '下载合并、AES 解密与音轨合并',
}

/** 从后端错误消息里识别缺失的运行时 */
export function detectMissingRuntime(message: string): RuntimeId | null {
  const text = message || ''
  const lower = text.toLowerCase()
  if (
    text.includes('catvod.host.unavailable') ||
    lower.includes('jvm 运行时') ||
    text.includes('未找到 JVM')
  ) {
    return 'jvm'
  }
  if (
    text.includes('未找到可用的 Python') ||
    text.includes('Python spider 需要') ||
    text.includes('Python 解释器') ||
    (lower.includes('python') && text.includes('运行时'))
  ) {
    return 'python'
  }
  if (
    text.includes('未找到可用的 Node') ||
    text.includes('drpy 需要') ||
    (text.includes('Node.js') && text.includes('未找到'))
  ) {
    return 'node'
  }
  if (
    lower.includes('ffmpeg') &&
    (text.includes('未找到') ||
      text.includes('未就绪') ||
      text.includes('不可用') ||
      text.includes('需要'))
  ) {
    return 'ffmpeg'
  }
  return null
}

function formatSize(bytes?: number | null): string {
  if (!bytes || bytes <= 0) return ''
  return `约 ${(bytes / 1_048_576).toFixed(1)} MB`
}

function goRuntimeSettings(runtime: RuntimeId) {
  void router.push({
    path: '/settings',
    query: { section: 'anchor-runtime', runtime },
  })
}

const activePrompts = new Map<RuntimeId, Promise<void>>()

async function runPrompt(
  runtime: RuntimeId,
  options?: { reason?: string; onInstalled?: () => void | Promise<void> },
): Promise<void> {
  const store = useRuntimeStore()
  await store.load()
  const item = store.itemOf(runtime)
  if (item?.available) {
    if (options?.onInstalled) await options.onInstalled()
    return
  }
  if (store.isProvisioning(runtime)) {
    ElMessage.info(`${RUNTIME_LABEL[runtime]} 正在下载安装，请稍候`)
    return
  }
  const label = item?.label || RUNTIME_LABEL[runtime]
  const sizeText = formatSize(item?.downloadSize)
  const message = [
    `当前功能需要 ${label} 运行时：${RUNTIME_PURPOSE[runtime]}。`,
    sizeText ? `下载大小约 ${sizeText.replace(/^约\s*/, '')}，` : '',
    '安装后即可继续使用。',
  ].join('')
  if (!item?.canInstall) {
    try {
      await ElMessageBox.confirm(message, `需要 ${label} 运行时`, {
        confirmButtonText: '去运行环境',
        cancelButtonText: '取消',
        type: 'info',
      })
      goRuntimeSettings(runtime)
    } catch {
      /* 用户取消 */
    }
    return
  }
  try {
    await ElMessageBox.confirm(message, `需要 ${label} 运行时`, {
      confirmButtonText: '立即下载',
      cancelButtonText: '去运行环境',
      distinguishCancelAndClose: true,
      type: 'info',
    })
  } catch (action) {
    if (action === 'cancel') goRuntimeSettings(runtime)
    return
  }
  ElMessage.info(`开始下载 ${label} 运行时…`)
  try {
    await store.install(runtime)
    ElMessage.success(`${label} 运行时已安装`)
    if (options?.onInstalled) await options.onInstalled()
  } catch (error) {
    ElMessage.error(`${label} 安装失败：${error instanceof Error ? error.message : String(error)}`)
  }
}

/**
 * 统一处理缺失运行时：弹窗确认「立即下载 / 去运行环境」。
 * 同一运行时的并发调用复用同一个弹窗/安装流程，避免连续弹窗。
 */
export function promptMissingRuntime(
  runtime: RuntimeId,
  options?: { reason?: string; onInstalled?: () => void | Promise<void> },
): Promise<void> {
  const running = activePrompts.get(runtime)
  if (running) return running
  const task = runPrompt(runtime, options).finally(() => {
    activePrompts.delete(runtime)
  })
  activePrompts.set(runtime, task)
  return task
}

/** 如果错误是运行时缺失则弹窗处理并返回 true */
export async function handleMissingRuntimeError(
  errorText: string,
  options?: { reason?: string; onInstalled?: () => void | Promise<void> },
): Promise<boolean> {
  const runtime = detectMissingRuntime(errorText)
  if (!runtime) return false
  await promptMissingRuntime(runtime, options)
  return true
}
