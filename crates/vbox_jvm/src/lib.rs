//! vbox_jvm —— jar 蜘蛛的 JVM 车道（P0：运行时定位 + 探针）。
//!
//! 设计要点（对应 `docs/type3兼容/type3-JVM兼容层实施计划.md`）：
//! - 真 JRE 17 在进程外运行，宿主 `SpiderHost` 与兼容层 `stubs.jar` 一起进 classpath；
//! - 本 crate 只暴露**阻塞** API（vbox_core 不带 async runtime）；
//! - P0 只实现 `--probe`：验证运行时装配（java 版本、class 版本、stubs/libs 可见性）；
//! - P1 再加 `--serve` 长驻进程、请求信封与五入口分派。

pub mod cleanup;
mod dex;
pub mod diag;
mod errors;
mod host;
mod pool;
mod proto;
/// 桌面「Go 兼容服务」：把 jar 载荷生成的 /proxyurl/<token> 还原成 302 CDN 地址。
pub mod proxyurl;
mod runtime;
pub mod shell;
pub mod shell_family;
pub mod surface;
pub mod telemetry;

/// Windows GUI 进程启动控制台程序（java.exe 等）时隐藏新控制台窗口。
#[cfg(windows)]
pub(crate) fn hide_console(cmd: &mut std::process::Command) {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
}

#[cfg(not(windows))]
pub(crate) fn hide_console(_cmd: &mut std::process::Command) {}

pub use dex::{
    active_conversions, cached_product, class_total, convert_progress, ensure_loadable,
    extract_zip, needs_conversion, progress_begin, progress_finish, progress_line, sha256_file,
    ConvertProgress, DexOptions,
};
pub use diag::{
    extract_missing_class, extract_missing_primitive, missing_classes, missing_primitives,
    note_missing_class, note_missing_primitive, primitive_counts, MissingClass, MissingPrimitive,
    PrimitiveKind,
};
pub use errors::{JvmError, Result};
pub use host::{Call, HostOptions, HostProcess, Reply};
pub use pool::{HostItem, Lease, Pool, PoolConfig, PoolKey, PoolSpawnError, PoolStats, Slot};
pub use proto::{Envelope, Probe};
pub use runtime::{java_major, read_java_version, set_managed_root, JavaRuntime, Runtime, RuntimeManifest};
pub use shell::{
    describe as describe_payload, install_payload, payload_root, reset_payload,
    resolve as resolve_payload, unsupported_hint, Payload,
};
pub use shell_family::{fingerprint as shell_fingerprint, ShellFingerprint};
pub use surface::{audit_jar, audit_path, SurfaceReport};

/// 与 `scripts/build-jvm.mjs` / `scripts/fetch-jre.ps1` 约定的产物名。
pub const STUBS_JAR: &str = "stubs.jar";
/// 运行时按需生成的「兼容层缺口」jar：同名类排在 `stubs.jar` 之前，
/// 用来给已有类补上缺失方法（见 `scripts/jvm-gap-stubs.mjs` / `jvm/compat/tools`）。
pub const STUBS_GAP_JAR: &str = "stubs-gap.jar";
pub const HOST_JAR: &str = "spider-host.jar";
pub const LIBS_DIR: &str = "libs";
pub const JRE_DIR: &str = "jre";
pub const TOOLS_JAR: &str = "jvm-tools.jar";
/// 纯 Java 影子 `DexNative`（加固壳解密出内层 dex 后的快路径，见 host.rs 的 VBOX_SHELL_SHIM）。
pub const SHELL_SHIM_JAR: &str = "shell-shim.jar";
pub const NATIVE_BRIDGE_JAR: &str = "native-bridge.jar";
pub const UNIDBG_DIR: &str = "unidbg";
pub const DEX2JAR_DIR: &str = "dex2jar";
pub const SHIMS_MANIFEST: &str = "manifest.json";
pub const JRE_MARKER: &str = "marker.json";
