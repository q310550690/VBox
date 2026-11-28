#!/usr/bin/env node
/**
 * 构建产物清理器（VBox）
 * ---------------------------------------------------------------------------
 * 本项目有两个独立的 Cargo workspace，各自的 target 目录都会随编译无限膨胀：
 *   - 根目录 VBox/Cargo.toml      -> target/            （核心库 / CLI / 测试）
 *   - VBox/src-tauri/Cargo.toml   -> src-tauri/target/  （Tauri 桌面端）
 *
 * 清理规则（每次编译前自动执行，见 package.json 的 predev / prebuild / pretauri*）：
 *   1. 删除 Vite 的临时预构建目录（node_modules/.vite/deps_temp_*、.vite-temp、探针缓存等）；
 *   2. 删除 cargo 的临时目录 target/tmp；
 *   3. 删除 target 根目录下不属于 cargo 的杂项（浏览器 profile、截图、日志、cloud-state-* 等）；
 *   4. incremental 按天数清理（默认保留最近 3 天）；总量超过配额（默认 3GB）时删最旧的一半；
 *   5. 两个 target 合计超过预算（默认 20GB）时自动彻底清理；每天最多检查一次体积。
 *
 * 用法：
 *   node scripts/clean-artifacts.mjs            # quick（编译前自动调用的就是这个）
 *   node scripts/clean-artifacts.mjs --deep     # 彻底清理（删除整个 target 目录）
 *   node scripts/clean-artifacts.mjs --dry-run  # 只打印将删除什么
 *   node scripts/clean-artifacts.mjs --quick --force  # 跳过 60 秒防抖
 *
 * 环境变量：
 *   VBOX_CLEAN_BUDGET_GB=20       target 合计预算，超了自动深清
 *   VBOX_CLEAN_KEEP_DAYS=3        incremental 保留天数
 *   VBOX_CLEAN_INCREMENTAL_GB=3   incremental 总量配额
 *   VBOX_CLEAN_NO_AUTO_DEEP=1     禁止自动深清
 *   VBOX_CLEAN_DRY_RUN=1          等价 --dry-run
 */
import { existsSync, readdirSync, statSync, rmSync, writeFileSync, readFileSync, unlinkSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const ROOT = resolve(fileURLToPath(new URL('..', import.meta.url)));
const isWin = process.platform === 'win32';

const argv = process.argv.slice(2);
const DEEP = argv.includes('--deep');
const DRY = argv.includes('--dry-run') || process.env.VBOX_CLEAN_DRY_RUN === '1';
const FORCE = argv.includes('--force');

const BUDGET_GB = positiveNum(process.env.VBOX_CLEAN_BUDGET_GB, 20);
const KEEP_DAYS = positiveNum(process.env.VBOX_CLEAN_KEEP_DAYS, 3);
const INCREMENTAL_GB = positiveNum(process.env.VBOX_CLEAN_INCREMENTAL_GB, 3);
const NO_AUTO_DEEP = process.env.VBOX_CLEAN_NO_AUTO_DEEP === '1';

const TARGET_ROOTS = [join(ROOT, 'target'), join(ROOT, 'src-tauri', 'target')];
const STAMP = join(ROOT, '.clean-artifacts.stamp');

function positiveNum(v, d) { const n = Number(v); return Number.isFinite(n) && n > 0 ? n : d; }
function human(n) {
  if (n >= 1024 ** 4) return (n / 1024 ** 4).toFixed(2) + ' TB';
  if (n >= 1024 ** 3) return (n / 1024 ** 3).toFixed(2) + ' GB';
  if (n >= 1024 ** 2) return (n / 1024 ** 2).toFixed(1) + ' MB';
  if (n >= 1024) return (n / 1024).toFixed(0) + ' KB';
  return Math.round(n) + ' B';
}

/** 统计目录占用的实际字节数（跳过符号链接/junction） */
function sizeOf(p) {
  let st;
  try { st = statSync(p, { throwIfNoEntry: false }); } catch { return 0; }
  if (!st || st.isSymbolicLink()) return 0;
  if (!st.isDirectory()) return st.size;
  let ents;
  try { ents = readdirSync(p, { withFileTypes: true }); } catch { return 0; }
  let total = 0;
  for (const e of ents) {
    const full = join(p, e.name);
    try {
      if (e.isSymbolicLink()) continue;
      if (e.isDirectory()) total += sizeOf(full);
      else total += statSync(full, { throwIfNoEntry: false })?.size ?? 0;
    } catch { /* 忽略无法访问的条目 */ }
  }
  return total;
}

function rmPath(p, label) {
  if (!existsSync(p)) return 0;
  const bytes = sizeOf(p);
  if (bytes === 0 && !isDirectoryEmpty(p)) {
    // 目录非空但大小为 0（极少见）：仍按存在处理
  }
  if (DRY) { console.log('  [dry] 删除 ' + label + ' (' + human(bytes) + ')'); return 0; }
  try {
    if (isWin) {
      // Windows 下用 rd /s /q 比 Node 递归删除快很多（target 动辄十万个文件）
      spawnSync('cmd', ['/c', 'rd', '/s', '/q', resolve(p).replace(/\//g, '\\')], { stdio: 'ignore' });
    }
    if (existsSync(p)) rmSync(p, { recursive: true, force: true, maxRetries: 3 });
    console.log('  清理 ' + label + ' (' + human(bytes) + ')');
    return bytes;
  } catch (err) {
    console.warn('  跳过 ' + label + '：' + (err?.message ?? err));
    return 0;
  }
}

function isDirectoryEmpty(p) {
  try { return readdirSync(p).length === 0; } catch { return true; }
}

/** 1) Vite 临时目录 */
function cleanViteTemp() {
  const nm = join(ROOT, 'node_modules');
  if (!existsSync(nm)) return 0;
  let freed = 0;
  for (const e of readdirSync(nm, { withFileTypes: true })) {
    if (!e.isDirectory() || !e.name.startsWith('.vite')) continue;
    const full = join(nm, e.name);
    if (e.name === '.vite') {
      for (const d of readdirSync(full, { withFileTypes: true })) {
        if (d.isDirectory() && (d.name.startsWith('deps_temp_') || d.name === 'temp')) {
          freed += rmPath(join(full, d.name), 'node_modules/.vite/' + d.name);
        }
      }
    } else {
      freed += rmPath(full, 'node_modules/' + e.name);
    }
  }
  return freed;
}

/** 2)+3) cargo 临时目录 + target 根目录杂项 */
function cleanTargetJunk() {
  let freed = 0;
  const KEEP_AT_TARGET_ROOT = new Set(['debug', 'release', 'doc', 'CACHEDIR.TAG', '.rustc_info.json']);
  for (const t of TARGET_ROOTS) {
    if (!existsSync(t)) continue;
    const rel = t === join(ROOT, 'target') ? 'target' : 'src-tauri/target';
    freed += rmPath(join(t, 'tmp'), rel + '/tmp');
    let ents = [];
    try { ents = readdirSync(t, { withFileTypes: true }); } catch { continue; }
    for (const e of ents) {
      if (KEEP_AT_TARGET_ROOT.has(e.name)) continue;
      if (!e.isDirectory() && /\.(json|lock)$/i.test(e.name)) continue;
      // 其余都是历史上把 target 当暂存目录留下的垃圾（edge-*、cloud-state-*、*.log、*.png、*.js）
      freed += rmPath(join(t, e.name), rel + '/' + e.name);
    }
  }
  return freed;
}

/** 4) incremental：按天数清理 + 超配额删最旧的一半 */
function pruneIncremental() {
  let freed = 0;
  const cutoff = Date.now() - KEEP_DAYS * 24 * 3600 * 1000;
  for (const t of TARGET_ROOTS) {
    const inc = join(t, 'debug', 'incremental');
    if (!existsSync(inc)) continue;
    const rel = (t === join(ROOT, 'target') ? 'target' : 'src-tauri/target') + '/debug/incremental';
    let ents = [];
    try { ents = readdirSync(inc, { withFileTypes: true }); } catch { continue; }
    const rows = [];
    for (const e of ents) {
      if (!e.isDirectory()) continue;
      const full = join(inc, e.name);
      let mt = 0;
      try { mt = statSync(full).mtimeMs; } catch { /* ignore */ }
      rows.push({ full, name: e.name, mt });
    }
    // 4.1 超过保留天数的一律删除
    const kept = [];
    for (const r of rows) {
      if (r.mt < cutoff) freed += rmPath(r.full, rel + '/' + r.name);
      else kept.push(r);
    }
    // 4.2 总量超配额：删最旧的一半（不逐个统计大小，只在最后量一次总量）
    if (kept.length > 1) {
      const totalInc = sizeOf(inc);
      if (totalInc > INCREMENTAL_GB * 1024 ** 3) {
        kept.sort((a, b) => a.mt - b.mt);
        const drop = kept.slice(0, Math.ceil(kept.length / 2));
        console.log('  incremental 共 ' + human(totalInc) + '，超过 ' + INCREMENTAL_GB + 'GB 配额，删除最旧的 ' + drop.length + ' 个');
        for (const r of drop) freed += rmPath(r.full, rel + '/' + r.name);
      }
    }
  }
  return freed;
}

/** 5) 预算检查 */
function targetsSize() {
  return TARGET_ROOTS.reduce((a, t) => a + sizeOf(t), 0);
}

function readStamp() {
  try { return JSON.parse(readFileSync(STAMP, 'utf8')); } catch { return {}; }
}
function writeStamp(extra = {}) {
  if (DRY) return;
  try {
    writeFileSync(STAMP, JSON.stringify({ ...readStamp(), ...extra, lastRun: new Date().toISOString() }, null, 2) + '\n');
  } catch { /* ignore */ }
}

function deepClean() {
  console.log('\n[deep] 彻底清理编译产物…');
  let freed = 0;
  for (const t of TARGET_ROOTS) {
    freed += rmPath(t, (t === join(ROOT, 'target') ? 'target' : 'src-tauri/target') + '（debug/release/incremental/deps）');
  }
  freed += cleanViteTemp();
  freed += cleanTargetJunk();
  freed += rmPath(join(ROOT, '.tools', 'tmp'), '.tools/tmp');
  for (const f of ['nohup.out', 'vite.e5.config.ts']) freed += rmPath(join(ROOT, f), f);
  freed += rmPath(join(ROOT, '.probe-startup'), '.probe-startup');
  return freed;
}

function quickClean() {
  console.log('[quick] 清理编译临时产物…');
  let freed = 0;
  freed += cleanViteTemp();
  freed += cleanTargetJunk();
  freed += pruneIncremental();
  if (NO_AUTO_DEEP) return freed;

  const stamp = readStamp();
  const lastCheck = Number(stamp.lastBudgetCheck ?? 0);
  if (Date.now() - lastCheck < 24 * 3600 * 1000) {
    console.log('  [budget] 24 小时内已检查过 target 体积，跳过');
    return freed;
  }
  const total = targetsSize();
  console.log('  [budget] 两个 target 合计约 ' + human(total) + '（预算 ' + BUDGET_GB + ' GB）');
  writeStamp({ lastBudgetCheck: Date.now(), lastTotal: total });
  if (total > BUDGET_GB * 1024 ** 3) {
    console.log('  [budget] 超出预算 → 自动彻底清理（设 VBOX_CLEAN_NO_AUTO_DEEP=1 可关闭）');
    freed += deepClean();
  }
  return freed;
}

/** 编译进行中时不要删：正在写入的 target 被删会导致编译失败 */
function buildInProgress() {
  try {
    if (isWin) {
      const names = ['cargo.exe', 'rustc.exe'];
      for (const n of names) {
        const out = spawnSync('tasklist', ['/FI', 'IMAGENAME eq ' + n, '/NH'], { encoding: 'utf8' }).stdout || '';
        if (out.toLowerCase().includes(n)) return true;
      }
      return false;
    }
    const out = spawnSync('sh', ['-c', 'pgrep -x cargo || pgrep -x rustc'], { encoding: 'utf8' }).stdout || '';
    return out.trim().length > 0;
  } catch { return false; }
}

function main() {
  const t0 = Date.now();
  const stamp = readStamp();
  const lastRun = Date.parse(stamp.lastRun ?? 0);
  if (!DEEP && !FORCE && Date.now() - lastRun < 60 * 1000) {
    console.log('[clean] 60 秒内已清理过，跳过（--force 可强制）');
    return;
  }
  if (buildInProgress()) {
    console.log('[clean] 检测到 cargo / rustc 正在编译，跳过本次清理（避免删坏正在写入的 target）');
    return;
  }
  const freed = DEEP ? deepClean() : quickClean();
  const after = targetsSize();
  console.log('\n[clean] 完成：回收约 ' + human(freed) + '，两个 target 现在共约 ' + human(after) + '（用时 ' + ((Date.now() - t0) / 1000).toFixed(1) + 's）' + (DRY ? ' [dry-run]' : ''));
  writeStamp({ lastTotal: after });
}

main();
