//! JVM 宿主缓存自动清理（`<jvm cache>/work`）。
//!
//! # 动机
//!
//! 每个宿主 JVM 都会把壳的 native 库和内层载荷写进自己的 `work` 目录，且**按宿主运行次数累积**，
//! 长期跑源会无声地把数据目录撑爆（实测一次全量探针后：458 个 `.awenso*`（约 1.7 MB/个）
//! + 20 个 `.pvideo-load*`（约 16.9 MB/个）≈ 1.08 GB；另有每次宿主 4.9 MB 的
//! `inner-payload-<pid>-<ms>-<n>.jar`）。这些文件都只在**当前宿主启动/解密阶段**有用：
//! - `work/native/.awenso*`：壳 native 库的随机名副本（unidbg/scijava nativelib 落地）；
//! - `work/native/.pvideo-load*`：载荷 Go 运行时库（被跳过的仍会落盘）；
//! - `work/inner-payload-*.jar`：Java 侧导出、Rust 侧 `harvest_payload()` 消费完就删的临时载荷
//!   （旧版本固定名 `inner-payload.jar`；同目录其他 jar 会让 Windows `renameTo` 失败，故已唯一化）。
//!
//! # 规则（保守，全部可用环境变量覆盖）
//!
//! 1. **native 年龄清理**：**递归**扫描 `work/native/`（真实布局是
//!    `native/<动态jar名>/payload/.awenso*`、`native/<动态jar名>/so/*.so`，旧版本也可能直接放
//!    `native/` 根下），名字匹配 `.awenso*`、`.pvideo-load*`、`*.so` 的普通文件，mtime 早于
//!    [`DEFAULT_NATIVE_KEEP_HOURS`]（默认 12 小时，`VBOX_JVM_NATIVE_KEEP_HOURS`）的删除。
//! 2. **native 总量上限**：年龄清理后若 `work/native/` **递归**总大小仍超过
//!    [`DEFAULT_NATIVE_MAX_MB`]（默认 512 MB，`VBOX_JVM_NATIVE_MAX_MB`），按 mtime 从旧到新继续删，
//!    直到不超过上限；**至少保留最新 1 个**受管文件（避免把刚启动/正在使用的宿主库删光）。
//! 3. **内层载荷年龄清理**：`work/inner-payload-*.jar` 与旧名 `inner-payload.jar`，mtime 早于
//!    [`DEFAULT_PAYLOAD_KEEP_HOURS`]（默认 24 小时，`VBOX_JVM_PAYLOAD_KEEP_HOURS`）的删除。
//! 4. **安全阀**：mtime 在最近 [`SAFETY_WINDOW`]（10 分钟）内的文件一律不动 —— 可能正被运行中的
//!    宿主使用；mtime 取不到/在未来（时钟回拨、跨机拷贝）同样按「新鲜」处理，宁可不删。
//! 5. 删除失败的条目跳过并计入 [`PruneReport::errors`]，不 panic、不把宿主启动拖死。
//! 6. `VBOX_JVM_CLEANUP=0`（或 `false`/`off`/`no`）整体关闭。
//!
//! # 安全边界
//!
//! - 只处理**调用方指定的 work 目录**：`work/native/` 的直接子文件与 `work/` 的直接子文件；
//!   不递归、不碰 `payloads/`（已安装载荷缓存）、`spider/`、`runtime-dex/`、`logs/`、`jre/`。
//! - 总量上限统计的是 `work/native/` 下**递归普通文件**大小之和；递归深度上限 8（真实布局
//!   3 层），且不跟随符号链接/重解析点。
//! - 调用点只在 `HostProcess::spawn`（见 `host.rs`），每次宿主启动最多一次目录枚举；
//!   多宿主并发时靠安全阀（10 分钟）保证不误删刚写出的文件。
//! - 失败一律 best-effort：清理是「省磁盘」的增强，不是宿主启动的前提。

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// native 缓存保留时长（小时）。
pub const ENV_NATIVE_KEEP_HOURS: &str = "VBOX_JVM_NATIVE_KEEP_HOURS";
/// `work/native/` 总大小上限（MB）。
pub const ENV_NATIVE_MAX_MB: &str = "VBOX_JVM_NATIVE_MAX_MB";
/// 内层载荷 jar 保留时长（小时）。
pub const ENV_PAYLOAD_KEEP_HOURS: &str = "VBOX_JVM_PAYLOAD_KEEP_HOURS";
/// `work/` 下内层载荷 jar 总大小上限（MB）。
pub const ENV_PAYLOAD_MAX_MB: &str = "VBOX_JVM_PAYLOAD_MAX_MB";
/// 总开关：`0`/`false`/`off`/`no` 时不做任何清理。
pub const ENV_CLEANUP: &str = "VBOX_JVM_CLEANUP";

/// `work/native/` 默认保留 12 小时（宿主一次完整探针通常远小于这个窗口）。
pub const DEFAULT_NATIVE_KEEP_HOURS: u64 = 12;
/// `work/native/` 默认上限 512 MB。
pub const DEFAULT_NATIVE_MAX_MB: u64 = 512;
/// 内层载荷默认保留 24 小时。
pub const DEFAULT_PAYLOAD_KEEP_HOURS: u64 = 24;
/// `work/` 下内层载荷总量默认上限 256 MB（单个约 4.9 MB；只靠年龄的话旧版本一小时能攒下几个 GB）。
pub const DEFAULT_PAYLOAD_MAX_MB: u64 = 256;
/// `work/hs_err_pid*.log`（JVM 崩溃日志）最多保留的份数。
pub const DEFAULT_CRASH_LOG_KEEP: usize = 20;
/// 安全阀：最近 10 分钟内改动过的文件一律不动（可能正被运行中的宿主使用）。
pub const SAFETY_WINDOW: Duration = Duration::from_secs(10 * 60);

/// 清理配置。默认值见各常量；实际调用点用 [`CleanupConfig::from_env`] 读取环境变量。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanupConfig {
    /// native 文件保留时长（mtime 早于 `now - native_keep` 才删）。
    pub native_keep: Duration,
    /// `work/native/` 直接文件总大小上限（字节）。
    pub native_max_bytes: u64,
    /// 内层载荷 jar 保留时长。
    pub payload_keep: Duration,
    /// `work/` 下内层载荷 jar 总大小上限（字节）。
    pub payload_max_bytes: u64,
    /// 安全阀：mtime 晚于 `now - safety_window` 的文件不删。
    pub safety_window: Duration,
    /// `false` 时直接返回空报告（等价于 `VBOX_JVM_CLEANUP=0`）。
    pub enabled: bool,
}

impl Default for CleanupConfig {
    fn default() -> Self {
        CleanupConfig {
            native_keep: hours_to_duration(DEFAULT_NATIVE_KEEP_HOURS),
            native_max_bytes: mb_to_bytes(DEFAULT_NATIVE_MAX_MB),
            payload_keep: hours_to_duration(DEFAULT_PAYLOAD_KEEP_HOURS),
            payload_max_bytes: mb_to_bytes(DEFAULT_PAYLOAD_MAX_MB),
            safety_window: SAFETY_WINDOW,
            enabled: true,
        }
    }
}

impl CleanupConfig {
    /// 从 `VBOX_JVM_*` 环境变量读取；非法值回退默认，绝不报错。
    pub fn from_env() -> Self {
        let mut cfg = CleanupConfig::default();
        if let Some(hours) = env_u64(ENV_NATIVE_KEEP_HOURS) {
            cfg.native_keep = hours_to_duration(hours);
        }
        if let Some(mb) = env_u64(ENV_NATIVE_MAX_MB) {
            cfg.native_max_bytes = mb_to_bytes(mb);
        }
        if let Some(hours) = env_u64(ENV_PAYLOAD_KEEP_HOURS) {
            cfg.payload_keep = hours_to_duration(hours);
        }
        if let Some(mb) = env_u64(ENV_PAYLOAD_MAX_MB) {
            cfg.payload_max_bytes = mb_to_bytes(mb);
        }
        if let Some(enabled) = env_flag(ENV_CLEANUP) {
            cfg.enabled = enabled;
        }
        cfg
    }
}

/// 一次清理的统计结果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PruneReport {
    /// 成功删除的文件数（native + payload 合计）。
    pub removed_files: usize,
    /// 成功删除的文件字节数（按删除前 metadata 的长度累计）。
    pub removed_bytes: u64,
    /// 实际枚举成功的目录数（`work` 与 `work/native`，0..=2）。
    pub scanned_dirs: usize,
    /// 读取/删除失败的条目数（已跳过，不影响宿主启动）。
    pub errors: usize,
}

impl PruneReport {
    /// 什么都没做（目录不存在/开关关闭/无可删文件）。
    pub fn is_noop(&self) -> bool {
        self.removed_files == 0 && self.errors == 0
    }
}

/// 清理宿主 `work` 目录（按环境变量配置）。
///
/// 典型调用点：`HostProcess::spawn` 拿到实际 work 目录之后、拉起 Java 之前。
/// 只做目录枚举 + 删除，best-effort：不会 panic；删除失败只体现在返回值里。
pub fn prune_work_dir(work: &Path) -> PruneReport {
    prune_work_dir_with(work, &CleanupConfig::from_env())
}

/// 同 [`prune_work_dir`]，但使用显式配置（测试/多实例隔离用，保证不读进程环境）。
pub fn prune_work_dir_with(work: &Path, cfg: &CleanupConfig) -> PruneReport {
    let mut report = PruneReport::default();
    if !cfg.enabled {
        return report;
    }
    prune_native_dir(&work.join("native"), cfg, &mut report);
    prune_payload_jars(work, cfg, &mut report);
    prune_crash_logs(work, cfg, &mut report);
    report
}

/// `work/native/` 条目：年龄清理 + 总量上限。
///
/// 递归扫描：真实布局是 `native/<动态jar名>/payload/.awenso*` 与
/// `native/<动态jar名>/so/*.so`（unidbg 解壳按 jar 建目录），旧版本也可能直接放在
/// `native/` 根下。只清理受管命名，`rootfs/`、`payload-rootfs/` 等日志不受影响。
fn prune_native_dir(native: &Path, cfg: &CleanupConfig, report: &mut PruneReport) {
    let Some(scan) = scan_native_tree(native, report) else {
        // 目录不存在（还没跑过/已被清空）：正常情况，不算错误。
        return;
    };
    let NativeScan {
        files,
        mut total_bytes,
    } = scan;
    let now = SystemTime::now();
    let mut survivors: Vec<FileEntry> = Vec::with_capacity(files.len());

    // 1) 年龄清理：只删本次宿主管辖的命名；安全阀内的文件一律保留。
    for file in files {
        let removable = is_native_cache_file(&file.path)
            && !is_fresh(file.modified, now, cfg.safety_window)
            && is_older_than(file.modified, now, cfg.native_keep);
        if removable {
            match fs::remove_file(&file.path) {
                Ok(()) => {
                    report.removed_files += 1;
                    report.removed_bytes += file.len;
                    total_bytes = total_bytes.saturating_sub(file.len);
                    continue;
                }
                Err(_) => report.errors += 1,
            }
        }
        survivors.push(file);
    }

    // 2) 总量上限：仍超限时按 mtime 从旧到新删，但至少保留最新 1 个受管文件。
    if total_bytes <= cfg.native_max_bytes {
        return;
    }
    let mut deletable: Vec<FileEntry> = survivors
        .into_iter()
        .filter(|f| is_native_cache_file(&f.path) && !is_fresh(f.modified, now, cfg.safety_window))
        .collect();
    deletable.sort_by(|a, b| {
        a.modified
            .cmp(&b.modified)
            .then_with(|| a.path.cmp(&b.path))
    });
    let newest = deletable.len().saturating_sub(1);
    for (idx, file) in deletable.iter().enumerate() {
        if total_bytes <= cfg.native_max_bytes || idx == newest {
            break;
        }
        match fs::remove_file(&file.path) {
            Ok(()) => {
                report.removed_files += 1;
                report.removed_bytes += file.len;
                total_bytes = total_bytes.saturating_sub(file.len);
            }
            Err(_) => report.errors += 1,
        }
    }
}

/// `work/inner-payload-*.jar`（含旧名 `inner-payload.jar`）：年龄清理 + 总量上限。
fn prune_payload_jars(work: &Path, cfg: &CleanupConfig, report: &mut PruneReport) {
    let Some(files) = scan_files(work, report) else {
        return;
    };
    let now = SystemTime::now();
    let mut total_bytes: u64 = 0;
    let mut survivors: Vec<FileEntry> = Vec::new();
    for file in files {
        if !is_payload_jar(&file.path) {
            continue;
        }
        let removable = !is_fresh(file.modified, now, cfg.safety_window)
            && is_older_than(file.modified, now, cfg.payload_keep);
        if removable {
            match fs::remove_file(&file.path) {
                Ok(()) => {
                    report.removed_files += 1;
                    report.removed_bytes += file.len;
                    continue;
                }
                Err(_) => report.errors += 1,
            }
        }
        total_bytes = total_bytes.saturating_add(file.len);
        survivors.push(file);
    }

    // 总量上限：旧版本每个宿主都会导出 ~4.9MB，光靠年龄（24h）也能攒到几个 GB。
    if total_bytes <= cfg.payload_max_bytes {
        return;
    }
    survivors.sort_by(|a, b| {
        a.modified
            .cmp(&b.modified)
            .then_with(|| a.path.cmp(&b.path))
    });
    let newest = survivors.len().saturating_sub(1);
    for (idx, file) in survivors.iter().enumerate() {
        if total_bytes <= cfg.payload_max_bytes || idx == newest {
            break;
        }
        if is_fresh(file.modified, now, cfg.safety_window) {
            continue;
        }
        match fs::remove_file(&file.path) {
            Ok(()) => {
                report.removed_files += 1;
                report.removed_bytes += file.len;
                total_bytes = total_bytes.saturating_sub(file.len);
            }
            Err(_) => report.errors += 1,
        }
    }
}

/// `work/hs_err_pid*.log`（JVM 崩溃日志）：只保留最新 N 份，避免长期积累。
fn prune_crash_logs(work: &Path, cfg: &CleanupConfig, report: &mut PruneReport) {
    let Some(files) = scan_files(work, report) else {
        return;
    };
    let now = SystemTime::now();
    let mut logs: Vec<FileEntry> = files
        .into_iter()
        .filter(|f| is_crash_log(&f.path))
        .collect();
    if logs.len() <= DEFAULT_CRASH_LOG_KEEP {
        return;
    }
    logs.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| b.path.cmp(&a.path)));
    for file in logs.into_iter().skip(DEFAULT_CRASH_LOG_KEEP) {
        if is_fresh(file.modified, now, cfg.safety_window) {
            continue;
        }
        match fs::remove_file(&file.path) {
            Ok(()) => {
                report.removed_files += 1;
                report.removed_bytes += file.len;
            }
            Err(_) => report.errors += 1,
        }
    }
}

/// 直接子文件清单项。
struct FileEntry {
    path: PathBuf,
    len: u64,
    modified: SystemTime,
}

/// 枚举 `dir` 下的直接普通文件；目录不存在返回 `None`，其他 IO 错误计入 `errors`。
///
/// 不递归、不跟随符号链接（`DirEntry::metadata` 不解析链接），避免清理越界。
fn scan_files(dir: &Path, report: &mut PruneReport) -> Option<Vec<FileEntry>> {
    let rd = match fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(err) if err.kind() == ErrorKind::NotFound => return None,
        Err(_) => {
            report.errors += 1;
            return None;
        }
    };
    report.scanned_dirs += 1;
    let mut files = Vec::new();
    for entry in rd {
        let entry = match entry {
            Ok(entry) => entry,
            Err(_) => {
                report.errors += 1;
                continue;
            }
        };
        // DirEntry::metadata 不跟随符号链接：链接本身不会进清理清单。
        let meta = match entry.metadata() {
            Ok(meta) => meta,
            Err(_) => {
                report.errors += 1;
                continue;
            }
        };
        if !meta.is_file() {
            continue;
        }
        let modified = match meta.modified() {
            Ok(modified) => modified,
            Err(_) => {
                // 读不到 mtime 时按「不够旧」处理，跳过（保守，不删除）。
                report.errors += 1;
                continue;
            }
        };
        files.push(FileEntry {
            path: entry.path(),
            len: meta.len(),
            modified,
        });
    }
    Some(files)
}

/// 递归扫描结果：native 树里的全部普通文件 + 递归总字节数。
struct NativeScan {
    files: Vec<FileEntry>,
    total_bytes: u64,
}

/// 递归深度上限：真实布局 `native/<jar>/payload/.awenso*` 只有 3 层，留余量给版本差异，
/// 同时兜底异常目录结构（不跟随符号链接，但目录项仍可能是重解析点）。
const MAX_NATIVE_SCAN_DEPTH: usize = 8;

/// 递归枚举 `root` 下的普通文件（不跟随符号链接，深度上限 [`MAX_NATIVE_SCAN_DEPTH`]）。
///
/// 目录不存在返回 `None`；单个条目 IO 错误计入 `errors` 并跳过，绝不 panic。
fn scan_native_tree(root: &Path, report: &mut PruneReport) -> Option<NativeScan> {
    let mut files = Vec::new();
    let mut stack: Vec<(PathBuf, usize)> = vec![(root.to_path_buf(), 0)];
    while let Some((dir, depth)) = stack.pop() {
        let rd = match fs::read_dir(&dir) {
            Ok(rd) => rd,
            Err(err) if err.kind() == ErrorKind::NotFound && depth == 0 => return None,
            Err(_) => {
                report.errors += 1;
                continue;
            }
        };
        report.scanned_dirs += 1;
        for entry in rd {
            let entry = match entry {
                Ok(entry) => entry,
                Err(_) => {
                    report.errors += 1;
                    continue;
                }
            };
            let file_type = match entry.file_type() {
                Ok(file_type) => file_type,
                Err(_) => {
                    report.errors += 1;
                    continue;
                }
            };
            // 不跟随符号链接/重解析点：只清理真实文件，避免越界删除。
            if file_type.is_symlink() {
                continue;
            }
            if file_type.is_dir() {
                if depth < MAX_NATIVE_SCAN_DEPTH {
                    stack.push((entry.path(), depth + 1));
                }
                continue;
            }
            if !file_type.is_file() {
                continue;
            }
            let meta = match entry.metadata() {
                Ok(meta) => meta,
                Err(_) => {
                    report.errors += 1;
                    continue;
                }
            };
            let modified = match meta.modified() {
                Ok(modified) => modified,
                Err(_) => {
                    // 读不到 mtime 时按「不够旧」处理，跳过（保守，不删除）。
                    report.errors += 1;
                    continue;
                }
            };
            files.push(FileEntry {
                path: entry.path(),
                len: meta.len(),
                modified,
            });
        }
    }
    let total_bytes = files.iter().map(|f| f.len).sum();
    Some(NativeScan { files, total_bytes })
}

/// `work/native/` 下本次宿主管辖的文件名：`.awenso*`、`.pvideo-load*`、`*.so`。
fn is_native_cache_file(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    lower.starts_with(".awenso") || lower.starts_with(".pvideo-load") || lower.ends_with(".so")
}

/// 内层载荷导出文件：`inner-payload-*.jar` 或旧固定名 `inner-payload.jar`。
fn is_payload_jar(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    lower == "inner-payload.jar" || (lower.starts_with("inner-payload-") && lower.ends_with(".jar"))
}

/// JVM 崩溃日志（`hs_err_pid*.log`）：宿主偶尔会被壳/原生桥打崩，这类文件只留最新几份。
fn is_crash_log(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    lower.starts_with("hs_err_pid") && lower.ends_with(".log")
}

/// mtime 是否落在安全阀窗口内（含 mtime 在未来/取不到的情况：无法判断就不删）。
fn is_fresh(modified: SystemTime, now: SystemTime, window: Duration) -> bool {
    match now.duration_since(modified) {
        Ok(age) => age <= window,
        Err(_) => true,
    }
}

/// mtime 是否早于 `now - keep`。
fn is_older_than(modified: SystemTime, now: SystemTime, keep: Duration) -> bool {
    match now.duration_since(modified) {
        Ok(age) => age > keep,
        Err(_) => false,
    }
}

fn hours_to_duration(hours: u64) -> Duration {
    Duration::from_secs(hours.saturating_mul(60 * 60))
}

fn mb_to_bytes(mb: u64) -> u64 {
    mb.saturating_mul(1024 * 1024)
}

/// 读取非负整数环境变量；空串/非法值返回 `None`（回退默认）。
fn env_u64(name: &str) -> Option<u64> {
    std::env::var(name).ok()?.trim().parse::<u64>().ok()
}

/// 读取开关型环境变量：`0`/`false`/`off`/`no` 返回 `Some(false)`，其他值 `Some(true)`。
fn env_flag(name: &str) -> Option<bool> {
    let value = std::env::var(name).ok()?;
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    let off = value == "0"
        || value.eq_ignore_ascii_case("false")
        || value.eq_ignore_ascii_case("off")
        || value.eq_ignore_ascii_case("no");
    Some(!off)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIB: u64 = 1024 * 1024;
    const MIB_USIZE: usize = 1024 * 1024;

    /// 仓库内临时目录（系统的 %TEMP% 在受限进程里可能不可写，不能放那儿）。
    fn test_dir(tag: &str) -> PathBuf {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/tmp/vbox_jvm_cleanup")
            .join(format!("{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// 自动清理测试目录（断言失败也尝试删除，避免 target/tmp 攒垃圾）。
    struct CleanupDir(PathBuf);

    impl CleanupDir {
        fn new(tag: &str) -> Self {
            CleanupDir(test_dir(tag))
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for CleanupDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn make_file(path: &Path, len: usize, age: Duration) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, vec![0u8; len]).unwrap();
        if age > Duration::ZERO {
            set_age(path, age);
        }
    }

    /// 单独调整 mtime（同一测试里造出「新旧不同」的候选，用于总量上限/份数上限）。
    fn set_age(path: &Path, age: Duration) {
        let file = fs::OpenOptions::new().write(true).open(path).unwrap();
        file.set_modified(SystemTime::now() - age).unwrap();
    }

    fn dir_total(dir: &Path) -> u64 {
        fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| e.metadata().unwrap())
            .filter(|m| m.is_file())
            .map(|m| m.len())
            .sum()
    }

    fn hours(h: u64) -> Duration {
        Duration::from_secs(h * 60 * 60)
    }

    /// 基础配置：所有测试显式给配置，避免进程级环境变量互相干扰。
    fn cfg() -> CleanupConfig {
        CleanupConfig::default()
    }

    #[test]
    fn native_age_prunes_old_files_only() {
        let root = CleanupDir::new("native_age");
        let work = root.path().join("work");
        let native = work.join("native");
        // 老的受管文件（24h）→ 删；新鲜受管文件（刚写）→ 安全阀保留；
        // 非受管文件即使很老也不动。
        let awenso_old = native.join(".awenso-oldest");
        let pvideo_old = native.join(".pvideo-load-old");
        let so_old = native.join("libaw-android-old.so");
        let awenso_fresh = native.join(".awenso-fresh");
        let notes = native.join("notes.txt");
        make_file(&awenso_old, MIB_USIZE, hours(24));
        make_file(&pvideo_old, 2 * MIB_USIZE, hours(24));
        make_file(&so_old, 512 * 1024, hours(24));
        make_file(&awenso_fresh, MIB_USIZE, Duration::ZERO);
        make_file(&notes, 128, hours(48));

        let report = prune_work_dir_with(&work, &cfg());

        assert_eq!(report.removed_files, 3, "{report:?}");
        assert_eq!(
            report.removed_bytes,
            MIB + 2 * MIB + 512 * 1024,
            "{report:?}"
        );
        assert_eq!(report.errors, 0, "{report:?}");
        // work/native + work（载荷 / 崩溃日志各自枚举一次）。
        assert_eq!(report.scanned_dirs, 3, "{report:?}");
        assert!(!awenso_old.exists());
        assert!(!pvideo_old.exists());
        assert!(!so_old.exists());
        assert!(awenso_fresh.exists(), "安全阀内的 fresh 文件不能被删");
        assert!(notes.exists(), "非受管文件不能被删");
    }

    #[test]
    fn native_tree_recurses_into_jar_dirs() {
        let root = CleanupDir::new("native_recursive");
        let work = root.path().join("work");
        let native = work.join("native");
        // 真实布局：`native/<动态jar名>/payload/.awenso*`、`native/<动态jar名>/so/*.so`。
        let jar_dir =
            native.join("aa53e9780016f10341bd97374f16bc4cf89d8a41acb6b739cf7f9be22069e991.jar");
        let old_payload = jar_dir.join("payload/.awenso-old");
        let old_pvideo = jar_dir.join("payload/.pvideo-load-old");
        let old_so = jar_dir.join("so/libaw-android-old.so");
        let fresh_payload = jar_dir.join("payload/.awenso-fresh");
        let stdout = jar_dir.join("rootfs/stdout.txt");
        make_file(&old_payload, MIB_USIZE, hours(24));
        make_file(&old_pvideo, 2 * MIB_USIZE, hours(24));
        make_file(&old_so, 256 * 1024, hours(24));
        make_file(&fresh_payload, MIB_USIZE, Duration::ZERO);
        make_file(&stdout, 64, hours(48));

        let report = prune_work_dir_with(&work, &cfg());

        assert_eq!(report.removed_files, 3, "{report:?}");
        assert_eq!(
            report.removed_bytes,
            MIB + 2 * MIB + 256 * 1024,
            "{report:?}"
        );
        assert_eq!(report.errors, 0, "{report:?}");
        assert!(report.scanned_dirs > 2, "子目录也要枚举：{report:?}");
        assert!(!old_payload.exists(), "嵌套 jar 目录下的旧 .awenso 应清掉");
        assert!(!old_pvideo.exists());
        assert!(!old_so.exists(), "嵌套 so/ 下的旧 .so 应清掉");
        assert!(fresh_payload.exists(), "安全阀内的新鲜文件不能删");
        assert!(stdout.exists(), "rootfs 日志不属于清理范围");
    }

    #[test]
    fn native_size_cap_counts_nested_files() {
        let root = CleanupDir::new("native_cap_nested");
        let work = root.path().join("work");
        let native = work.join("native");
        let jar_dir = native.join("payload-dir");
        // 3 × 1 MiB 受管文件（4~6 小时，年龄规则不触发）+ 1 MiB 不受管日志（计入总量但不删）。
        for (name, age) in [("a", hours(6)), ("b", hours(5)), ("c", hours(4))] {
            make_file(
                &jar_dir.join(format!("payload/.awenso-{name}")),
                MIB_USIZE,
                age,
            );
        }
        let keep_log = jar_dir.join("rootfs/stdout.txt");
        make_file(&keep_log, MIB_USIZE, hours(6));
        let mut config = cfg();
        config.native_max_bytes = 2 * MIB + MIB / 2; // 总量 4 MiB → 要删 2 个受管文件

        let report = prune_work_dir_with(&work, &config);

        assert_eq!(report.removed_files, 2, "{report:?}");
        assert_eq!(report.removed_bytes, 2 * MIB, "{report:?}");
        assert_eq!(report.errors, 0, "{report:?}");
        assert!(!jar_dir.join("payload/.awenso-a").exists(), "最旧的应先删");
        assert!(!jar_dir.join("payload/.awenso-b").exists());
        assert!(
            jar_dir.join("payload/.awenso-c").exists(),
            "至少保留最新 1 个"
        );
        assert!(keep_log.exists(), "非受管文件不能被删");
    }

    #[test]
    fn native_size_cap_prunes_oldest_first() {
        let root = CleanupDir::new("native_cap");
        let work = root.path().join("work");
        let native = work.join("native");
        // 4 × 1 MiB = 4 MiB，上限 2.5 MiB：按 mtime 从旧到新删 2 个 → 2 MiB。
        let names = [".awenso-0", ".awenso-1", ".awenso-2", ".awenso-3"];
        let ages = [hours(5), hours(4), hours(3), hours(2)];
        for (name, age) in names.iter().zip(ages) {
            make_file(&native.join(name), MIB_USIZE, age);
        }
        let mut config = cfg();
        config.native_max_bytes = 2 * MIB + MIB / 2;

        let report = prune_work_dir_with(&work, &config);

        assert_eq!(report.removed_files, 2, "{report:?}");
        assert_eq!(report.removed_bytes, 2 * MIB, "{report:?}");
        assert_eq!(report.errors, 0, "{report:?}");
        assert!(!native.join(names[0]).exists(), "最旧的应先删");
        assert!(!native.join(names[1]).exists());
        assert!(native.join(names[2]).exists());
        assert!(native.join(names[3]).exists(), "最新的必须保留");
        assert!(dir_total(&native) <= config.native_max_bytes);
    }

    #[test]
    fn native_size_cap_keeps_at_least_newest() {
        let root = CleanupDir::new("native_cap_keep_one");
        let work = root.path().join("work");
        let native = work.join("native");
        let oldest = native.join(".pvideo-load-old");
        let newest = native.join(".pvideo-load-new");
        make_file(&oldest, MIB_USIZE, hours(3));
        make_file(&newest, MIB_USIZE, hours(2));
        let mut config = cfg();
        config.native_max_bytes = 1; // 极端上限：也只能删到剩 1 个

        let report = prune_work_dir_with(&work, &config);

        assert_eq!(report.removed_files, 1, "{report:?}");
        assert!(!oldest.exists());
        assert!(newest.exists(), "至少保留最新 1 个，避免删光正在使用的库");
    }

    #[test]
    fn safety_valve_protects_recent_files() {
        let root = CleanupDir::new("safety_valve");
        let work = root.path().join("work");
        let native = work.join("native");
        // keep=0 且上限=0：规则上「所有文件都该删」，但安全阀内的必须留下。
        let fresh = native.join(".awenso-just-written");
        let old = native.join(".awenso-old");
        let payload_fresh = work.join("inner-payload-1-2-3.jar");
        let payload_old = work.join("inner-payload-9-9-9.jar");
        make_file(&fresh, MIB_USIZE, Duration::ZERO);
        make_file(&old, MIB_USIZE, hours(2));
        make_file(&payload_fresh, 1024, Duration::ZERO);
        make_file(&payload_old, 1024, hours(2));
        let mut config = cfg();
        config.native_keep = Duration::ZERO;
        config.native_max_bytes = 0;
        config.payload_keep = Duration::ZERO;

        let report = prune_work_dir_with(&work, &config);

        // 只删掉两个 old；fresh 两个都在安全阀内。
        assert_eq!(report.removed_files, 2, "{report:?}");
        assert_eq!(report.errors, 0, "{report:?}");
        assert!(fresh.exists(), "10 分钟内写出的 native 文件不能删");
        assert!(payload_fresh.exists(), "10 分钟内写出的载荷不能删");
        assert!(!old.exists());
        assert!(!payload_old.exists());
    }

    #[test]
    fn payload_jars_pruned_by_age() {
        let root = CleanupDir::new("payload_age");
        let work = root.path().join("work");
        fs::create_dir_all(&work).unwrap();
        let old_unique = work.join("inner-payload-123-456-0.jar");
        let old_legacy = work.join("inner-payload.jar");
        let fresh = work.join("inner-payload-123-456-1.jar");
        let not_a_jar = work.join("inner-payload-notes.txt");
        let partial = work.join("inner-payload-123-456-2.jar.part.jar.dex");
        make_file(&old_unique, 4096, hours(48));
        make_file(&old_legacy, 4096, hours(48));
        make_file(&fresh, 4096, Duration::ZERO);
        make_file(&not_a_jar, 4096, hours(48));
        make_file(&partial, 4096, hours(48));

        let report = prune_work_dir_with(&work, &cfg());

        assert_eq!(report.removed_files, 2, "{report:?}");
        assert_eq!(report.removed_bytes, 8192, "{report:?}");
        assert_eq!(report.errors, 0, "{report:?}");
        assert_eq!(
            report.scanned_dirs, 2,
            "work/native 不存在，只枚举 work（载荷 + 崩溃日志各一次）：{report:?}"
        );
        assert!(!old_unique.exists());
        assert!(!old_legacy.exists(), "旧固定名 inner-payload.jar 也要清");
        assert!(fresh.exists());
        assert!(not_a_jar.exists());
        assert!(partial.exists(), "非 .jar 后缀的中间产物不动");
    }

    #[test]
    fn payload_jars_pruned_by_size_cap() {
        let root = CleanupDir::new("payload_cap");
        let work = root.path().join("work");
        fs::create_dir_all(&work).unwrap();
        // 三个未过年龄线（24h）的老载荷，总量 12KB；上限 8KB → 只能留最新两个（按 mtime 从旧到新删）。
        let oldest = work.join("inner-payload-1-1-0.jar");
        let middle = work.join("inner-payload-1-1-1.jar");
        let newest = work.join("inner-payload-1-1-2.jar");
        make_file(&oldest, 4096, hours(6));
        make_file(&middle, 4096, hours(5));
        make_file(&newest, 4096, hours(4));

        let mut config = cfg();
        config.payload_max_bytes = 8192;
        let report = prune_work_dir_with(&work, &config);

        assert_eq!(report.removed_files, 1, "{report:?}");
        assert_eq!(report.removed_bytes, 4096, "{report:?}");
        assert!(!oldest.exists(), "最旧的应被总量上限删掉");
        assert!(middle.exists());
        assert!(newest.exists());
    }

    #[test]
    fn crash_logs_keep_only_newest() {        let root = CleanupDir::new("crash_logs");
        let work = root.path().join("work");
        fs::create_dir_all(&work).unwrap();
        for i in 0..25 {
            let path = work.join(format!("hs_err_pid{}.log", 1000 + i));
            make_file(&path, 128, hours(48));
            set_age(&path, hours(48 - i));
        }
        let report = prune_work_dir_with(&work, &cfg());

        assert_eq!(report.removed_files, 5, "{report:?}");
        assert!(work.join("hs_err_pid1024.log").exists(), "最新的 20 份保留");
        assert!(!work.join("hs_err_pid1000.log").exists(), "最旧的应清掉");
    }

    #[test]
    fn disabled_config_does_nothing() {
        let root = CleanupDir::new("disabled");
        let work = root.path().join("work");
        let old = work.join("native/.awenso-old");
        make_file(&old, MIB_USIZE, hours(48));
        let mut config = cfg();
        config.enabled = false;

        let report = prune_work_dir_with(&work, &config);

        assert_eq!(report, PruneReport::default());
        assert!(old.exists());
    }

    /// 手动对真实 work 目录跑一次清理并打印报告：
    /// `VBOX_CLEANUP_WORK=<dir> cargo test -p vbox_jvm --lib prune_real_work -- --ignored --nocapture`
    ///
    /// 注意：在受限/沙箱环境里跑测试时，删除用户目录可能被拒绝（`errors` 变大、`removed_files` 为 0），
    /// 这是进程沙箱的写权限问题，不是清理规则失效。
    #[test]
    #[ignore = "会真的删除 VBOX_CLEANUP_WORK 下的缓存文件"]
    fn prune_real_work_manual() {
        let Some(dir) = std::env::var_os("VBOX_CLEANUP_WORK") else {
            eprintln!("跳过：未设置 VBOX_CLEANUP_WORK");
            return;
        };
        let work = PathBuf::from(dir);
        let before = fs::read_dir(&work).map(|rd| rd.count()).unwrap_or(0);
        let report = prune_work_dir_with(&work, &cfg());
        let after = fs::read_dir(&work).map(|rd| rd.count()).unwrap_or(0);
        eprintln!(
            "work={} entries {} → {}；report={report:?}",
            work.display(),
            before,
            after
        );
    }
}
