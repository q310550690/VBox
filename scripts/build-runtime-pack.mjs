#!/usr/bin/env node
/**
 * 构建可在线下载的运行时归档 + runtime-manifest.json
 *
 * 产物写入 `.tools/runtime-release/`：
 *   vbox-runtime-python-<ver>-win-x64.zip
 *   vbox-runtime-node-<ver>-win-x64.zip
 *   vbox-runtime-jvm-<ver>-win-x64.zip
 *   vbox-runtime-ffmpeg-<ver>-win-x64.zip
 *
 * 同时生成 `src-tauri/resources/runtime-manifest.json`（随应用编译进二进制）。
 * 归档使用固定时间戳 + 排序条目，保证同内容重复构建 SHA-256 稳定。
 *
 * 用法：
 *   node scripts/build-runtime-pack.mjs
 *   node scripts/build-runtime-pack.mjs --base-url https://github.com/<owner>/<repo>/releases/download/runtime-v1
 *   node scripts/build-runtime-pack.mjs --tag runtime-v1
 */
import { existsSync, mkdirSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from 'node:fs'
import crypto from 'node:crypto'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { zipSync } from 'fflate'

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..')
const resources = path.join(root, 'src-tauri', 'resources')
const outDir = path.join(root, '.tools', 'runtime-release')
rmSync(outDir, { recursive: true, force: true })
mkdirSync(outDir, { recursive: true })

const argv = process.argv.slice(2)
function argValue(flag, fallback) {
  const i = argv.indexOf(flag)
  if (i >= 0 && argv[i + 1]) return argv[i + 1]
  const pref = `${flag}=`
  const hit = argv.find((a) => a.startsWith(pref))
  return hit ? hit.slice(pref.length) : fallback
}

const appVersion = JSON.parse(readFileSync(path.join(root, 'package.json'), 'utf8')).version
const releaseTag = argValue('--tag', process.env.VBOX_RUNTIME_TAG || `v${appVersion}`)
const repo = process.env.GITHUB_REPOSITORY || 'q310550690/VBox'
const baseUrl = argValue(
  '--base-url',
  process.env.VBOX_RUNTIME_BASE_URL ||
    `https://github.com/${repo}/releases/download/${releaseTag}`,
)
const allowMissing = argv.includes('--allow-missing')

const RUNTIMES = [
  {
    id: 'python',
    label: 'Python',
    version: '3.12.8',
    summary: '执行 .py 蜘蛛脚本',
    description: 'CPython 3.12 嵌入式运行时，含 requests / bs4 / lxml / pycryptodome / pyquery 依赖。',
    source: path.join(resources, 'python'),
    target: 'python',
    executable: 'python.exe',
  },
  {
    id: 'node',
    label: 'Node.js',
    version: '22.11.0',
    summary: '运行 drpy 规则',
    description: 'Node.js 22 运行时，供 drpy / drpy2 规则脚本执行。',
    source: path.join(resources, 'node'),
    target: 'node',
    executable: 'node.exe',
  },
  {
    id: 'jvm',
    label: 'JRE / JVM',
    version: '17.0.21',
    summary: '运行 jar 蜘蛛（兼容层）',
    description: 'Temurin JRE 17 + VBox JVM 兼容层（stubs / libs / dex2jar / unidbg），用于运行 jar 蜘蛛。',
    source: path.join(resources, 'jvm'),
    target: 'jvm',
    executable: 'jre/bin/java.exe',
  },
  {
    id: 'ffmpeg',
    label: 'FFmpeg',
    version: '2026-11-02',
    summary: 'AES 解密与音轨合并',
    description: 'FFmpeg 静态构建，用于 SAMPLE-AES 解密、音轨合并与 DASH/MP4 兜底保存。',
    source: path.join(resources, 'ffmpeg'),
    target: 'ffmpeg',
    executable: 'ffmpeg.exe',
  },
]

// ZIP 的 DOS 时间戳按本地时间写入；用本地 1980-01-01 00:00 保证跨时区产物字节一致。
const FIXED_MTIME = new Date(1980, 0, 1, 0, 0, 0)

function walkFiles(dir, base = dir, out = []) {
  const entries = readdirSync(dir, { withFileTypes: true }).sort((a, b) =>
    a.name < b.name ? -1 : a.name > b.name ? 1 : 0,
  )
  for (const entry of entries) {
    const full = path.join(dir, entry.name)
    if (entry.isDirectory()) {
      walkFiles(full, base, out)
    } else if (entry.isFile()) {
      const stat = statSync(full)
      if (stat.size >= 0) out.push(full)
    }
  }
  return out
}

function sha256(buf) {
  return crypto.createHash('sha256').update(buf).digest('hex')
}

function dirSize(dir) {
  if (!existsSync(dir)) return 0
  let total = 0
  for (const file of walkFiles(dir)) total += statSync(file).size
  return total
}

function packageRuntime(def) {
  const missing = !existsSync(def.source) || walkFiles(def.source).length === 0
  if (missing) {
    const msg = `缺少运行时源目录或为空: ${path.relative(root, def.source)}`
    if (allowMissing) {
      console.warn(`[runtime-pack] 跳过 ${def.id}：${msg}`)
      return null
    }
    throw new Error(`${msg}（先运行对应的 fetch 脚本，或传 --allow-missing）`)
  }
  if (def.id === 'jvm') {
    const java = path.join(def.source, 'jre', 'bin', 'java.exe')
    if (!existsSync(java)) {
      const msg = 'jvm 源目录缺少 jre/bin/java.exe（先运行 npm run fetch:jre）'
      if (allowMissing) {
        console.warn(`[runtime-pack] 警告：${msg}`)
      } else {
        throw new Error(msg)
      }
    }
  }
  const files = walkFiles(def.source)
  const zippable = {}
  for (const file of files) {
    const rel = path.relative(def.source, file).split(path.sep).join('/')
    zippable[rel] = [new Uint8Array(readFileSync(file)), { mtime: FIXED_MTIME }]
  }
  const bytes = Buffer.from(zipSync(zippable, { mtime: FIXED_MTIME, level: 6 }))
  const fileName = `vbox-runtime-${def.id}-${def.version.replace(/[^0-9A-Za-z._-]/g, '_')}-win-x64.zip`
  const outFile = path.join(outDir, fileName)
  writeFileSync(outFile, bytes)
  const digest = sha256(bytes)
  console.log(
    `[runtime-pack] ${def.id}: ${(bytes.length / 1048576).toFixed(1)} MB (源 ${(dirSize(def.source) / 1048576).toFixed(1)} MB) sha256=${digest.slice(0, 12)}…`,
  )
  return {
    id: def.id,
    label: def.label,
    version: def.version,
    summary: def.summary,
    description: def.description,
    fileName,
    url: `${baseUrl.replace(/\/+$/, '')}/${fileName}`,
    sha256: digest,
    size: bytes.length,
    target: def.target,
    executable: def.executable,
  }
}

const runtimes = []
for (const def of RUNTIMES) {
  const item = packageRuntime(def)
  if (item) runtimes.push(item)
}

const manifest = {
  version: 1,
  releaseTag,
  baseUrl,
  generatedAt: '2026-01-01T00:00:00Z',
  runtimes,
}
const manifestPath = path.join(resources, 'runtime-manifest.json')
writeFileSync(manifestPath, `${JSON.stringify(manifest, null, 2)}\n`, 'utf8')
console.log(`[runtime-pack] 已写入 ${path.relative(root, manifestPath)}（${runtimes.length} 项）`)
