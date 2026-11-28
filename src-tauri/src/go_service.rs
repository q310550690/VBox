//! 设置页 · 「Go 兼容服务」管理。
//!
//! # 动机
//!
//! aowu 这类加固种 jar 的载荷里，`com.github.catvod.spider.Proxy.getProxyUrlDo(url)` 会返回
//! `http://127.0.0.1:2626/proxyurl/<token>`，Android 上由 jar 内自带的 **Go 管理器
//! （GoManager / MyProxy）**把 token 还原成真实 CDN 地址并回源。桌面没有可执行的 Go 运行时
//! （Go 库是 32 位 ARM ELF，unidbg 也带不动 Go runtime），所以本应用内置了一个
//! **原生实现的替代服务**（`crates/vbox_jvm/src/proxyurl.rs`，Rust 进程内监听 127.0.0.1），
//! 不需要下载或安装 Go 工具链，也不需要联网安装。
//!
//! 本模块负责：把「是否启用 / 监听端口」持久化到 `<app_data_dir>/go-service.json`，
//! 启动时应用，并提供设置页使用的 Tauri 命令。
//!
//! # 与无头 CLI / 探针的关系
//!
//! 服务本身在 `vbox_jvm` 里，CLI 与探针进程也会自动拉起（见 `HostProcess::spawn` 注入
//! `-Dtvbox.proxyurl.port`）。本模块只做「应用内」的开关与端口持久化；环境变量
//! `VBOX_PROXYURL_SERVICE=0` / `VBOX_PROXYURL_PORT` 仍可覆盖。

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::State;

/// 设置文件名（位于 app_data_dir 下）。
const FILE_NAME: &str = "go-service.json";

/// 允许的端口下限：小于 1024 需要管理员权限，桌面端不提议用户去抢系统端口。
pub const MIN_PORT: u16 = 1024;
/// 允许的端口上限（u16 天然上限，保留常量便于前端展示）。
pub const MAX_PORT: u16 = u16::MAX;
/// 默认端口：与 Android 侧 `Proxy`/GoManager 的 2626 保持一致。
pub const DEFAULT_PORT: u16 = 2626;

fn default_enabled() -> bool {
    false
}

fn default_port() -> u16 {
    DEFAULT_PORT
}

/// Go 兼容服务的持久化配置。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoServicePrefs {
    /// 是否启用（关闭后不再监听端口，proxyurl 地址会 404，与没有 Go 管理器时的行为一致）。
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    /// 监听端口（1024..=65535；默认 2626）。
    #[serde(default = "default_port")]
    pub port: u16,
}

impl Default for GoServicePrefs {
    fn default() -> Self {
        Self {
            enabled: default_enabled(),
            port: default_port(),
        }
    }
}

impl GoServicePrefs {
    /// 归一化：端口夹到允许区间。
    pub fn normalized(self) -> Self {
        Self {
            enabled: self.enabled,
            port: self.port.clamp(MIN_PORT, MAX_PORT),
        }
    }
}

/// 设置页「Go 兼容服务」的存储（Tauri managed state）。
pub struct GoServiceStore {
    path: PathBuf,
    /// 串行化读改写，避免并发保存互相覆盖。
    lock: Mutex<()>,
}

impl GoServiceStore {
    /// 绑定到 `<dir>/go-service.json`；目录创建失败时忽略（保存时还会再尝试）。
    pub fn new(dir: &Path) -> Self {
        let _ = std::fs::create_dir_all(dir);
        Self {
            path: dir.join(FILE_NAME),
            lock: Mutex::new(()),
        }
    }

    /// 读取持久化配置；缺失/损坏时回退默认值（不影响启动）。
    fn read_persisted(&self) -> GoServicePrefs {
        std::fs::read_to_string(&self.path)
            .ok()
            .and_then(|text| serde_json::from_str::<GoServicePrefs>(&text).ok())
            .unwrap_or_default()
            .normalized()
    }

    /// 当前生效的配置（以持久化文件为准）。
    pub fn prefs(&self) -> GoServicePrefs {
        let _guard = self.lock.lock();
        self.read_persisted()
    }

    /// 保存配置（原子写：先写临时文件再 rename，避免掉电写坏 JSON）。
    pub fn save(&self, prefs: &GoServicePrefs) -> Result<GoServicePrefs, String> {
        let normalized = prefs.clone().normalized();
        let _guard = self.lock.lock();
        if let Some(parent) = self.path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let json = serde_json::to_string_pretty(&normalized).map_err(|e| e.to_string())?;
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, json).map_err(|e| format!("写入 Go 服务设置失败：{e}"))?;
        std::fs::rename(&tmp, &self.path).map_err(|e| format!("替换 Go 服务设置失败：{e}"))?;
        Ok(normalized)
    }

    /// 把持久化配置应用到进程内服务（应用启动时调用一次）。
    pub fn init(&self) {
        apply_prefs(&self.prefs());
    }
}

/// 把配置应用到 `vbox_jvm::proxyurl` 的进程内服务。
///
/// 关：先停服务再改端口；开：先确保端口，再启用（启用会立即尝试监听）。
pub fn apply_prefs(prefs: &GoServicePrefs) {
    let prefs = prefs.clone().normalized();
    if prefs.enabled {
        vbox_jvm::proxyurl::set_default_port(prefs.port);
        vbox_jvm::proxyurl::set_enabled(true);
    } else {
        vbox_jvm::proxyurl::set_enabled(false);
        vbox_jvm::proxyurl::set_default_port(prefs.port);
    }
}

fn status_json(store: &GoServiceStore) -> serde_json::Value {
    let prefs = store.prefs();
    let status = vbox_jvm::proxyurl::status();
    let port = status.port.unwrap_or(prefs.port);
    serde_json::json!({
        // 「安装」语义：本服务随应用内置，没有下载/安装步骤；该字段供前端展示「已内置」。
        "installed": true,
        "implementation": "builtin",
        "implementationLabel": "内置实现（Rust，无需 Go 工具链）",
        "enabled": prefs.enabled,
        "running": status.running,
        "port": status.port,
        "preferredPort": prefs.port,
        "endpoint": format!("http://127.0.0.1:{port}"),
        "minPort": MIN_PORT,
        "maxPort": MAX_PORT,
        "requests": status.requests,
        "lastTarget": status.last_target,
        "lastError": status.last_error,
        "uptimeSecs": status.uptime_secs,
        "note": "本服务为桌面替代实现：提供 aowu 等 jar 内 GoManager/MyProxy 的 /proxyurl 路由与 /healthz 健康检查，随应用启动，无需联网安装 Go。",
        "limitations": [
            "proxyurl 的 token 需由载荷通过桌面替身生成（base64url 编码）；部分站点（如 Xfdh）的 token 由载荷自行用 Go 协议生成，当前仍无法还原（已定位：其播放路径不经 com.github.catvod.spider.Proxy 替身）。",
            "弹幕 / 网盘等 Go 侧扩展路由暂未实现，相应站点会回退到 Java 侧代理或提示未登录。",
        ],
    })
}

/// `go_service_status`：设置页展示的服务状态（运行中/端口/请求数/最近目标/错误）。
#[tauri::command]
pub fn go_service_status(store: State<'_, GoServiceStore>) -> serde_json::Value {
    status_json(&store)
}

/// `go_service_set_enabled`：启用/关闭服务并持久化（对应设置页「安装 / 卸载」语义）。
#[tauri::command]
pub fn go_service_set_enabled(
    store: State<'_, GoServiceStore>,
    enabled: bool,
) -> Result<serde_json::Value, String> {
    let mut prefs = store.prefs();
    prefs.enabled = enabled;
    let saved = store.save(&prefs)?;
    apply_prefs(&saved);
    Ok(status_json(&store))
}

/// `go_service_set_port`：修改监听端口并持久化（运行中会立即重启到新端口）。
#[tauri::command]
pub fn go_service_set_port(
    store: State<'_, GoServiceStore>,
    port: u16,
) -> Result<serde_json::Value, String> {
    if !(MIN_PORT..=MAX_PORT).contains(&port) {
        return Err(format!("端口需在 {MIN_PORT}..={MAX_PORT} 之间"));
    }
    let mut prefs = store.prefs();
    prefs.port = port;
    let saved = store.save(&prefs)?;
    apply_prefs(&saved);
    Ok(status_json(&store))
}

/// `go_service_restart`：按当前配置重启服务（端口被占用等异常后的一键恢复）。
#[tauri::command]
pub fn go_service_restart(store: State<'_, GoServiceStore>) -> serde_json::Value {
    vbox_jvm::proxyurl::stop();
    let prefs = store.prefs();
    apply_prefs(&prefs);
    status_json(&store)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 端口归一化：越界值夹到允许区间。
    #[test]
    fn prefs_normalize_clamps_port() {
        let low = GoServicePrefs {
            enabled: true,
            port: 80,
        }
        .normalized();
        assert_eq!(low.port, MIN_PORT);
        // u16 本身放不下 >65535 的值；上界分支用 u16::MAX 覆盖（clamp 后仍是 MAX_PORT）。
        let high = GoServicePrefs {
            enabled: false,
            port: u16::MAX,
        }
        .normalized();
        assert_eq!(high.port, MAX_PORT);
    }

    /// 保存 → 读取往返（用仓库内 target/tmp，避免系统 TEMP 在 Windows 沙箱下的权限问题）。
    #[test]
    fn store_round_trips_prefs() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/tmp/go-service-test");
        let _ = std::fs::remove_dir_all(&dir);
        let store = GoServiceStore::new(&dir);
        let saved = store
            .save(&GoServicePrefs {
                enabled: false,
                port: 12345,
            })
            .expect("save");
        assert_eq!(saved.port, 12345);
        let read = store.prefs();
        assert!(!read.enabled);
        assert_eq!(read.port, 12345);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
