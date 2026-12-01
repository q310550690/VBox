//! JVM 车道：用真 JRE 17 + 兼容层跑原始 jar。
//!
//! 位置：`sources/spider.rs` 五个 `*_dispatch` 的**开头**（JVM 主力，失败回退原生）。
//!
//! 进程模型（P2）：`vbox_jvm::Pool<HostProcess>` 默认按 **jar** 分片（一只 jar 一个常驻宿主，
//! 84 个站点共用，冷启动只付一次）；宿主协议按信封 `id` 派发，多站可以**并发**调用同一宿主。
//! 诊断/隔离用 `VBOX_JVM_POOL_PER_EXT=1` 恢复「每 ext 一个宿主」。
//! 播放期用租约（`Lease`）把宿主钉住，避免取流时被回收。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::Value;

use super::contract::{CatvodError, ErrorClass, JarSpec};
use super::loader::{JarStore, LoadedJar};
use super::normalize;
use crate::model::TvConfig;
use crate::model::{Category, Site, VideoDetail, VideoItem};
use vbox_jvm::{
    Call, HostOptions, HostProcess, JvmError, Lease, Pool, PoolConfig, PoolKey, PoolSpawnError,
    PoolStats, Reply, Runtime, Slot,
};

/// 同时存活的宿主上限（每个约 60–120 MB 常驻）。
const DEFAULT_MAX_HOSTS: usize = 12;
/// 空闲宿主回收阈值。
// 宿主空闲保留时长：搜索是一轮一轮来的，600s 太短（一轮 65 站要几十秒，两次搜索间隔
// 常超过 10 分钟，宿主会被回收，下次搜索又要付 9~12s 冷启动）。默认留 30 分钟，
// 内存吃紧时用 VBOX_JVM_IDLE_SECS 调小。
const DEFAULT_IDLE_SECS: u64 = 1800;
/// 浏览类调用上限。
const BROWSE_TIMEOUT: Duration = Duration::from_secs(30);
/// 播放类调用上限（蜘蛛要抓取真实播放地址，慢站常见）。
const PLAY_TIMEOUT: Duration = Duration::from_secs(120);
/// 播放会话空闲回收阈值。
const SESSION_IDLE: Duration = Duration::from_secs(15 * 60);
/// 宿主池已满时的兜底会话回收阈值：停播后没有回调的旧会话会一直占着租约，
/// 池满时按这个更短的年龄回收一次再重试（可用 `VBOX_JVM_SESSION_PRESSURE_SECS` 覆盖）。
const DEFAULT_SESSION_PRESSURE_SECS: u64 = 120;

/// JVM 车道的执行优先级。
///
/// - `Primary`（默认）：带 jar 的站点**先**走真 JRE；失败后回退描述/规则/脚本车道。
/// - `Fallback`：只在其它路径都失败后才走 JVM（旧行为，保留用于排查与回滚）。
/// - `Off`：完全关闭（不加载 JRE，不做任何尝试）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Primary,
    Fallback,
    Off,
}

/// 从 `VBOX_JVM_MODE` 读执行模式（`primary`/`fallback`/`off`，大小写不敏感）。
pub fn mode() -> Mode {
    match std::env::var("VBOX_JVM_MODE") {
        Ok(v) => match v.trim().to_ascii_lowercase().as_str() {
            "fallback" => Mode::Fallback,
            "off" | "0" | "false" => Mode::Off,
            _ => Mode::Primary,
        },
        Err(_) => Mode::Primary,
    }
}

/// 该站点是否应该由 JVM 车道**先**执行（主力模式 + 带 jar + 能解析入口类）。
pub fn should_lead(site: &Site) -> bool {
    mode() == Mode::Primary && can_handle(site)
}

pub fn available() -> bool {
    Runtime::locate().is_some()
}

/// 该站点能否交给 JVM 车道：有 jar 且能解析出入口类。
pub fn can_handle(site: &Site) -> bool {
    !site.jar.trim().is_empty() && class_of(site).is_some()
}

/// 站点入口类：按 TVBox 约定 `csp_Foo` → `com.github.catvod.spider.Foo`。
///
/// 只有 jar 已给出才会走到这里，因此类名猜错只会得到一条
/// `catvod.host.class_not_found`，比笼统 site_error 更有用。
fn class_of(site: &Site) -> Option<String> {
    let api = site.api.trim();
    let suffix = api.strip_prefix("csp_")?;
    if suffix.is_empty() || !suffix.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    Some(format!("com.github.catvod.spider.{suffix}"))
}

fn env_u64(key: &str, default: u64) -> u64 {
    std::env::var(key).ok().and_then(|v| v.trim().parse().ok()).unwrap_or(default)
}

/// 依次尝试多个环境变量名（新名字优先），用于兼容旧变量名。
fn env_usize_any(keys: &[&str], default: usize) -> usize {
    keys.iter()
        .find_map(|key| std::env::var(key).ok().and_then(|v| v.trim().parse().ok()))
        .unwrap_or(default)
}

/// 全局宿主池（按 `(jar 路径, ext hash)` 分片）。
fn host_pool() -> &'static Arc<Pool<HostProcess>> {
    static POOL: OnceLock<Arc<Pool<HostProcess>>> = OnceLock::new();
    POOL.get_or_init(|| {
        Pool::new(PoolConfig {
            max_hosts: env_usize_any(
                &["VBOX_JVM_POOL_MAX", "VBOX_JVM_MAX_HOSTS"],
                DEFAULT_MAX_HOSTS,
            ),
            idle_ttl: Duration::from_secs(env_u64("VBOX_JVM_IDLE_SECS", DEFAULT_IDLE_SECS)),
            sweep_every: Duration::from_secs(30),
        })
    })
}

fn map_err(site: &Site, err: JvmError) -> CatvodError {
    // 缺类诊断：class_not_found 的类名记入全局清单，设置页/诊断命令汇总展示。
    if let JvmError::Spider { code, detail } = &err {
        vbox_jvm::note_missing_class(code, detail);
    }
    let class = match &err {
        JvmError::Spider { code, .. } => match code.as_str() {
            "class_not_found" => ErrorClass::JvmClassNotFound,
            "init_failed" => ErrorClass::JvmInitFailed,
            "method_missing" => ErrorClass::JvmMethodMissing,
            "bad_args" => ErrorClass::JvmBadArgs,
            "crashed" => ErrorClass::JvmCrashed,
            _ => ErrorClass::JvmSpiderThrew,
        },
        JvmError::DexConvert { .. } => ErrorClass::JvmDex2Jar,
        JvmError::MissingRuntime { .. } | JvmError::Io(_) | JvmError::BadManifest { .. } => {
            ErrorClass::JvmUnavailable
        }
        JvmError::Timeout { .. } | JvmError::Exit { .. } | JvmError::Protocol { .. } => {
            ErrorClass::JvmCrashed
        }
        JvmError::Json(_) => ErrorClass::Parse,
    };
    // 加固壳 / native 依赖的统一判定：只要错误链里出现 UnsatisfiedLinkError，
    // 就说明这条站点路径需要执行 native（ARM so、System.load、native 方法），
    // 纯 JVM 车道无法满足 —— 统一归到 catvod.host.shell_unsupported，
    // 而不是笼统的「蜘蛛抛异常」，用户才知道该换源或走原生。
    let detail = err.to_string();
    let class = if detail.contains("UnsatisfiedLinkError")
        || (class == ErrorClass::JvmInitFailed
            && (detail.contains("machine code=0x28") || detail.contains("machine code=0x34")))
    {
        ErrorClass::JvmShellUnsupported
    } else {
        class
    };
    // 兼容性遥测（L1）：记错误码 + 脱敏后的详情开头，用于统计「新壳卡在哪一步」；本机 spool，不上传。
    vbox_jvm::telemetry::note_failure(class.code(), &detail);
    CatvodError::new(class, site, detail)
}

/// jar 缓存根目录：`VBOX_JAR_CACHE` → 平台缓存目录 → 系统临时目录。
///
/// P2 接 Tauri 时改由 `app_data_dir()` 注入（计划 §6.6 缓存布局）。
pub fn default_jar_root() -> PathBuf {
    if let Ok(v) = std::env::var("VBOX_JAR_CACHE") {
        if !v.trim().is_empty() {
            return PathBuf::from(v);
        }
    }
    let base = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("VBox"))
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|p| PathBuf::from(p).join("Library/Caches/VBox"))
    } else {
        std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".cache")))
            .map(|p| p.join("vbox"))
    };
    base.unwrap_or_else(|| std::env::temp_dir().join("vbox"))
}

fn jar_store(_cfg: &TvConfig) -> JarStore {
    JarStore::new(default_jar_root().join("jars"))
}

fn load_jar(cfg: &TvConfig, site: &Site) -> Result<LoadedJar, CatvodError> {
    let store = jar_store(cfg);
    let client = crate::http::client_for(&cfg.http)
        .map_err(|e| CatvodError::new(ErrorClass::Network, site, e.to_string()))?;
    store
        .load(&site.jar, site, &client)
        .map_err(|e| CatvodError::new(ErrorClass::JarFetch, site, e.to_string()))
}

/// 浏览类调用的超时：站点 timeout（0 视为默认 15s）再加 5s 余量，上限 30s。
fn browse_timeout(site: &Site) -> Duration {
    let secs = if site.timeout == 0 { 15 } else { site.timeout.min(25) };
    Duration::from_secs(secs as u64 + 5).min(BROWSE_TIMEOUT)
}

/// 拉起一个新的常驻宿主并预热目标类。
/// 加固壳载荷：按 jar 的 sha256 在 `<dex 缓存>/payloads/<sha>/index.json` 里找。
fn payload_shims(jar: &Path, class: &str) -> Vec<PathBuf> {
    let cache = vbox_jvm::DexOptions::default_cache();
    let Ok(sha) = vbox_jvm::sha256_file(jar) else { return Vec::new() };
    let Some(payload) = vbox_jvm::resolve_payload(&cache, &sha, Some(class)) else {
        return Vec::new();
    };
    // 载荷里带 native 库（.so/.bin）时必须走原生桥：壳会在进程内解密 dex 并交给
    // DexClassLoader。此时若把载荷 jar 挂到 classpath 最前，MyCrypto 等类会绕过桥接
    // 直接加载，native 方法没有实现 → UnsatisfiedLinkError。
    if payload
        .paths
        .iter()
        .any(|p| vbox_jvm::shell::payload_needs_native(p))
    {
        tracing::info!("载荷含 native 库，不挂载 classpath shim（改走原生桥）");
        return Vec::new();
    }
    payload.paths
}

fn spawn_host(jar: &Path, class: &str, ext: &str) -> Result<HostProcess, JvmError> {
    let rt = Runtime::locate().ok_or_else(|| JvmError::MissingRuntime {
        path: PathBuf::from("<resources>/jvm"),
    })?;
    let mut opts = HostOptions::new(vec![jar.to_path_buf()]);
    // 诊断/调优逃生门：VBOX_JVM_HEAP_MB 改堆上限；VBOX_JVM_ARGS 追加 JVM 参数（空格分隔）。
    if let Ok(v) = std::env::var("VBOX_JVM_HEAP_MB") {
        if let Ok(mb) = v.trim().parse::<u32>() {
            if (128..=2048).contains(&mb) {
                opts.heap_mb = mb;
            }
        }
    }
    if let Ok(v) = std::env::var("VBOX_JVM_ARGS") {
        opts.extra_jvm_args.extend(v.split_whitespace().map(|s| s.to_string()));
    }
    let shims = payload_shims(jar, class);
    if !shims.is_empty() {
        tracing::info!(jar = jar.display().to_string(), shims = shims.len(), "加固壳载荷已挂载");
        opts = opts.with_shims(shims);
    }
    // 启动耗时拆解（`VBOX_JVM_TRACE_START=1` 时打印）：回答「是不是每次都在重新转换 jar」。
    // 实测：转换产物/内层载荷/原生库都已落盘复用（payloads/<jar sha>/inner.jar、
    // jvm-cache/*.dex、work/spider/cache），二次启动仍要 8~12s，因为每只宿主都要重新跑
    // 「壳解密 → 载荷进 32 位模拟器 → 载荷 init」，这部分只能靠宿主常驻省掉。
    let trace = std::env::var("VBOX_JVM_TRACE_START")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);
    let t_spawn = std::time::Instant::now();
    let process = HostProcess::spawn(&rt, &opts)?;
    let d_spawn = t_spawn.elapsed();
    let t_hs = std::time::Instant::now();
    process.handshake(Duration::from_secs(20))?;
    let d_hs = t_hs.elapsed();
    let t_warm = std::time::Instant::now();
    let warm = process.warm(class, ext, Duration::from_secs(30));
    let d_warm = t_warm.elapsed();
    if trace {
        tracing::info!(
            class = class,
            spawn_ms = d_spawn.as_millis() as u64,
            handshake_ms = d_hs.as_millis() as u64,
            warm_ms = d_warm.as_millis() as u64,
            "宿主启动耗时"
        );
    }
    warm?;
    Ok(process)
}

/// 把池错误翻译成对用户/探针有意义的分类。
///
/// 「池满」不是宿主崩溃：它是容量/会话占用问题，归到 `catvod.host.unavailable`
/// （`JvmUnavailable`），避免探针把它统计成 `catvod.host.crashed`。
fn pool_spawn_error(
    site: &Site,
    err: PoolSpawnError<()>,
    spawn_err: &mut Option<JvmError>,
) -> CatvodError {
    match err {
        PoolSpawnError::Full { max } => CatvodError::new(
            ErrorClass::JvmUnavailable,
            site,
            format!(
                "JVM 宿主池已满（上限 {max} 个宿主全部被播放会话占用）；本次先回退其它车道，稍后重试或结束部分播放"
            ),
        ),
        PoolSpawnError::Spawn(()) => map_err(
            site,
            spawn_err.take().unwrap_or_else(|| JvmError::Protocol {
                line: "spawn host".to_string(),
            }),
        ),
    }
}

/// 从池里取（或新建）该站点的宿主，并返回一个租约（Drop 时归还）。
fn host_for(
    cfg: &TvConfig,
    site: &Site,
    class: &str,
) -> Result<(Arc<Slot<HostProcess>>, Lease<HostProcess>, PoolKey), CatvodError> {
    let loaded = load_jar(cfg, site)?;
    let ext = site.ext_string();
    let key = PoolKey::new(loaded.path.display().to_string(), &ext);
    let pool = host_pool();

    let mut spawn_err: Option<JvmError> = None;
    let key_for_spawn = key.clone();
    let get = |spawn_err: &mut Option<JvmError>| {
        pool.get_or_spawn(key_for_spawn.clone(), || {
            match spawn_host(&loaded.path, class, &ext) {
                Ok(process) => Ok(process),
                Err(err) => {
                    *spawn_err = Some(err);
                    Err(())
                }
            }
        })
    };

    let slot = match get(&mut spawn_err) {
        Ok(slot) => slot,
        Err(PoolSpawnError::Full { .. }) => {
            // 池满 = 上限个宿主全被播放会话的租约钉住。旧实现没有「播放结束」回调，
            // 停播后的会话会一直占着租约，把整条 JVM 车道永久堵死（84 站探针里从第
            // 14 个站点起全体 catvod.host.crashed 就是这条路径）。
            // 压力兜底：回收比阈值更老的会话（多数是早已停播的）后再重试一次。
            let ttl = Duration::from_secs(
                env_u64("VBOX_JVM_SESSION_PRESSURE_SECS", DEFAULT_SESSION_PRESSURE_SECS).max(1),
            );
            let released = reap_sessions(ttl);
            if released > 0 {
                tracing::warn!(
                    site = site.key.as_str(),
                    released,
                    ttl_secs = ttl.as_secs(),
                    "JVM 宿主池已满，回收过期播放会话后重试"
                );
            }
            match get(&mut spawn_err) {
                Ok(slot) => slot,
                Err(err) => return Err(pool_spawn_error(site, err, &mut spawn_err)),
            }
        }
        Err(err) => return Err(pool_spawn_error(site, err, &mut spawn_err)),
    };

    let lease = pool.lease(&slot);
    Ok((slot, lease, key))
}

/// 一次调用（含崩溃重试一次）。
fn invoke(cfg: &TvConfig, site: &Site, call: &Call, play: bool) -> Result<Value, CatvodError> {
    let class = class_of(site)
        .ok_or_else(|| CatvodError::new(ErrorClass::JvmClassNotFound, site, "无法从 api 推断入口类"))?;
    let timeout = if play { PLAY_TIMEOUT } else { browse_timeout(site) };

    let mut last: Option<JvmError> = None;
    for attempt in 0..2 {
        let (slot, lease, key) = host_for(cfg, site, &class)?;
        let outcome = slot.with(|process| process.call(call, timeout));
        match outcome {
            Ok(reply) => {
                host_pool().record_call(reply.ok);
                // 加固壳首次解密成功后：把 Java 侧导出的内层载荷自动安装成 payload。
                // 只有「载荷能走纯 Java shim（不含 native）」时才淘汰旧宿主，下一次请求
                // 才会真正改走 shim 快路径。载荷含 native 时淘汰后仍要重新启 unidbg 原生桥，
                // 反而丢掉已经热好的宿主 —— 实测「搜索后点详情」要等 1 分钟的主要来源。
                if let Some(payload) = (!play).then(|| slot.with(|process| process.harvest_payload())).flatten() {
                    drop(lease);
                    if !vbox_jvm::shell::payload_needs_native(&payload) {
                        host_pool().evict(&key);
                    }
                    return reply.data_json().map_err(|e| map_err(site, e));
                }
                if std::env::var("VBOX_JVM_TRACE").is_ok() {
                    let head: String = reply.data.chars().take(300).collect();
                    eprintln!(
                        "[jvm] {} {} ok={} pp={:?} data[{}]={}",
                        site.key,
                        call.method,
                        reply.ok,
                        reply.pp,
                        reply.data.len(),
                        head
                    );
                }
                return reply.data_json().map_err(|e| map_err(site, e));
            }
            Err(err) => {
                host_pool().record_call(false);
                // 详情/播放是用户直接等待的请求：超时后再自动重试一次只会把 1 次 30s
                // 拖成 2 次（60s），且第二次通常还是同一个慢站。让用户手动刷新更可控。
                let user_visible_slow = call.method == "detailContent" || call.method == "playerContent";
                let retryable = match &err {
                    JvmError::Timeout { .. } => !user_visible_slow,
                    JvmError::Exit { .. } | JvmError::Protocol { .. } => true,
                    _ => false,
                };
                // 进程退出/协议错 = 宿主已经不可用，必须淘汰重建；超时只放弃本次调用，
                // **不整体淘汰**（池默认按 jar 共享，一个慢站不能连累同 jar 的其它站点）。
                let must_evict = matches!(
                    &err,
                    JvmError::Exit { .. } | JvmError::Protocol { .. }
                );
                // 先归还租约再淘汰，避免把正在使用的宿主拔掉。
                drop(lease);
                if attempt == 0 && retryable {
                    if must_evict {
                        host_pool().evict(&key);
                    }
                    last = Some(err);
                    continue;
                }
                return Err(map_err(site, err));
            }
        }
    }
    Err(map_err(
        site,
        last.unwrap_or_else(|| JvmError::Protocol {
            line: "retry exhausted".to_string(),
        }),
    ))
}

// ---- 播放会话：宿主必须活到播放器停止，靠租约钉住 ----

struct Session {
    _lease: Lease<HostProcess>,
    touched: Instant,
    /// 宿主自报的本地代理端口（`-Dtvbox.proxy.port` 生效时才有）。
    pp: Option<u16>,
}

fn sessions() -> &'static Mutex<HashMap<String, Session>> {
    static SESSIONS: OnceLock<Mutex<HashMap<String, Session>>> = OnceLock::new();
    SESSIONS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn session_key(site: &Site, id: &str) -> String {
    format!("{}#{}", site.key, id)
}

/// 停掉一个播放会话（切源/停止时调用）。
pub fn release_session(site: &Site, id: &str) -> bool {
    sessions()
        .lock()
        .map(|mut map| map.remove(&session_key(site, id)).is_some())
        .unwrap_or(false)
}

/// 停掉某站点的全部会话。
pub fn release_site_sessions(site_key: &str) -> usize {
    let Ok(mut map) = sessions().lock() else { return 0 };
    let prefix = format!("{site_key}#");
    let keys: Vec<String> = map.keys().filter(|k| k.starts_with(&prefix)).cloned().collect();
    for key in &keys {
        map.remove(key);
    }
    keys.len()
}

/// 预热 JVM 宿主：把站点宿主的冷启动藏到用户操作之前。
///
/// 池默认**按 jar 共享**（一个 jar 一个宿主，站点的 `ext` 只在宿主内做实例隔离），所以这里
/// 按 `site.jar` 去重，最多拉起 `VBOX_JVM_PREWARM_HOSTS`（默认 8，实际数量 = 订阅里不同 jar 数）
/// 个宿主；并发度 `VBOX_JVM_PREWARM_PARALLEL`（默认 2，避免同时冷启多个 32 位模拟器把磁盘/CPU
/// 打满），总预算 `VBOX_JVM_PREWARM_BUDGET_SECS`（默认 150s）。
///
/// 预热成功后会顺手 `harvest_payload()`：加固壳第一次解密出的内层载荷要落进
/// `payloads/<sha>/inner.jar`，否则每个宿主都会重新解密 + 导出 4.9MB（历史上 work 目录因此
/// 堆过 550 个文件 / 2.6GB）。
///
/// 失败静默（单站失败不影响其它站点）；返回预热成功的站点 key（按配置顺序）。
pub fn prewarm(cfg: &TvConfig) -> Result<Vec<String>, CatvodError> {
    // 配置加载后的 `prepare` 已经在做同一件事（下载/转换/预热），别重复付冷启动成本。
    if prepare_running() {
        tracing::info!("订阅准备进行中，跳过本次预热");
        return Ok(Vec::new());
    }
    let budget = Duration::from_secs(env_u64("VBOX_JVM_PREWARM_BUDGET_SECS", 150).max(5));
    let target = env_u64("VBOX_JVM_PREWARM_HOSTS", 8).max(1) as usize;
    let parallel = env_u64("VBOX_JVM_PREWARM_PARALLEL", 2).clamp(1, 4) as usize;
    let started = Instant::now();

    // 先按 jar 去重选出候选（不下载、不启 JVM），保持配置顺序输出。
    let mut candidates: Vec<&Site> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for site in cfg.sites.iter().filter(|site| site.searchable() && can_handle(site)) {
        if candidates.len() >= target {
            break;
        }
        if !seen.insert(site.jar.trim().to_string()) {
            continue;
        }
        candidates.push(site);
    }
    if candidates.is_empty() {
        return Ok(Vec::new());
    }

    let queue = Mutex::new(candidates.iter().copied());
    let warmed = Mutex::new(Vec::<String>::new());
    let workers = parallel.min(candidates.len());
    let trace = std::env::var("VBOX_JVM_TRACE_START")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);
    if trace {
        eprintln!(
            "[jvm-prewarm] 站点 {} 个 → 候选 jar {} 个，并发 {}，预算 {}s",
            cfg.sites.len(),
            candidates.len(),
            workers,
            budget.as_secs()
        );
    }
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| loop {
                if started.elapsed() >= budget {
                    break;
                }
                let Some(site) = queue.lock().map(|mut q| q.next()).unwrap_or(None) else {
                    break;
                };
                let Some(class) = class_of(site) else { continue };
                let t0 = Instant::now();
                match host_for(cfg, site, &class) {
                    Ok((slot, lease, _key)) => {
                        let harvested = slot.with(|process| process.harvest_payload()).is_some();
                        drop(lease);
                        if trace {
                            eprintln!(
                                "[jvm-prewarm] {} 就绪：{} ms（载荷{}）",
                                site.key,
                                t0.elapsed().as_millis(),
                                if harvested { "已安装" } else { "复用/无需" }
                            );
                        }
                        tracing::info!(
                            site = site.key.as_str(),
                            elapsed_ms = t0.elapsed().as_millis() as u64,
                            total_elapsed_ms = started.elapsed().as_millis() as u64,
                            payload_installed = harvested,
                            "JVM 宿主预热完成"
                        );
                        if let Ok(mut out) = warmed.lock() {
                            out.push(site.key.clone());
                        }
                    }
                    Err(err) => {
                        if trace {
                            eprintln!("[jvm-prewarm] {} 失败：{err:?}", site.key);
                        }
                        tracing::warn!(
                            site = site.key.as_str(),
                            error = ?err,
                            "JVM 宿主预热失败（跳过，等首次搜索再拉起）"
                        );
                    }
                }
            });
        }
    });

    let mut warmed = warmed.into_inner().unwrap_or_default();
    // 并发完成顺序不稳定：按配置顺序还原，输出可复现。
    let order: Vec<&str> = candidates.iter().map(|s| s.key.as_str()).collect();
    warmed.sort_by_key(|key| order.iter().position(|k| k == key).unwrap_or(usize::MAX));
    tracing::info!(
        hosts = warmed.len(),
        elapsed_ms = started.elapsed().as_millis() as u64,
        "JVM 宿主预热结束"
    );
    Ok(warmed)
}

/// 「订阅准备」的单个 jar 结果（设置页/日志用）。
#[derive(Debug, Clone, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrepareJar {
    /// 配置里的 jar 字段（去掉 `;md5;` 之后的查询参数，避免把 token 打进 UI/日志）。
    pub jar: String,
    /// 这只 jar 覆盖多少个配置站点（同一只 jar 的站点共用一个宿主）。
    pub sites: usize,
    /// 转换产物是否直接命中缓存（命中不代表没预热宿主）。
    pub cached: bool,
    /// 转换后的 class jar（`jvm-cache/<sha>.v4.jar`）或原 jar。
    pub product: String,
    /// 已安装的加固壳载荷（`payloads/<sha>/inner.jar`）。
    pub payload: Option<String>,
    pub ok: bool,
    pub elapsed_ms: u64,
    pub error: Option<String>,
}

/// 一次「订阅准备」的汇总。
#[derive(Debug, Clone, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrepareReport {
    pub jars: Vec<PrepareJar>,
    pub elapsed_ms: u64,
    /// 已有准备任务在跑（本次直接跳过，不算失败）。
    pub skipped: bool,
    pub error: Option<String>,
}

/// 同一时刻只允许一个准备任务：配置加载/切换线路/手动按钮可能同时触发。
static PREPARE_BUSY: AtomicBool = AtomicBool::new(false);

/// 是否已有「订阅准备」在跑（预热据此让路，避免同一只 jar 被并发冷启动两次）。
pub fn prepare_running() -> bool {
    PREPARE_BUSY.load(Ordering::SeqCst)
}

/// 单个 jar 的准备阶段（设置页轮询用）。
///
/// `stage` 取值：`pending` 排队 / `download` 下载 / `convert` 转换 / `warm` 预热宿主 /
/// `payload` 安装载荷 / `done` 完成 / `error` 失败。
#[derive(Debug, Clone, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrepareProgress {
    pub jar: String,
    /// 这只 jar 覆盖多少个配置站点（同一只 jar 的站点共用一个宿主，只准备一次）。
    pub sites: usize,
    /// 转换产物是否直接命中缓存（命中就不用再转换）。
    pub cached: bool,
    pub stage: String,
    pub done: bool,
    pub ok: bool,
    pub elapsed_ms: u64,
    pub error: Option<String>,
}

/// 一次准备的整体进度快照。
#[derive(Debug, Clone, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrepareSnapshot {
    pub running: bool,
    /// 不同的 jar 数量。
    pub total: usize,
    /// 这些 jar 一共覆盖多少个站点。
    pub sites: usize,
    pub finished: usize,
    /// 本次真正做了 dex→jar 转换的 jar 数。
    pub converted: usize,
    /// 转换产物直接命中缓存的 jar 数。
    pub reused: usize,
    pub elapsed_ms: u64,
    pub jars: Vec<PrepareProgress>,
    pub error: Option<String>,
}

struct PrepareState {
    running: bool,
    started_ms: u128,
    jars: Vec<PrepareProgress>,
    error: Option<String>,
}

fn prepare_state() -> &'static Mutex<PrepareState> {
    static S: OnceLock<Mutex<PrepareState>> = OnceLock::new();
    S.get_or_init(|| {
        Mutex::new(PrepareState {
            running: false,
            started_ms: 0,
            jars: Vec::new(),
            error: None,
        })
    })
}

fn now_ms() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

fn prepare_begin(jars: Vec<(String, usize)>) {
    let mut st = prepare_state().lock().unwrap_or_else(|e| e.into_inner());
    st.running = true;
    st.started_ms = now_ms();
    st.error = None;
    st.jars = jars
        .into_iter()
        .map(|(jar, sites)| PrepareProgress {
            jar,
            sites,
            cached: false,
            stage: "pending".to_string(),
            ..PrepareProgress::default()
        })
        .collect();
}

fn prepare_stage(index: usize, stage: &str) {
    let mut st = prepare_state().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(item) = st.jars.get_mut(index) {
        item.stage = stage.to_string();
    }
}

/// 记录这只 jar 是否命中转换缓存（命中时阶段显示为 `convert-cached`）。
fn prepare_cached(index: usize, cached: bool) {
    let mut st = prepare_state().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(item) = st.jars.get_mut(index) {
        item.cached = cached;
        item.stage = if cached { "convert-cached" } else { "convert" }.to_string();
    }
}

fn prepare_finish(index: usize, ok: bool, error: Option<String>, elapsed_ms: u64) {
    let mut st = prepare_state().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(item) = st.jars.get_mut(index) {
        item.stage = if ok { "done" } else { "error" }.to_string();
        item.done = true;
        item.ok = ok;
        item.error = error;
        item.elapsed_ms = elapsed_ms;
    }
}

fn prepare_end(error: Option<String>) {
    let mut st = prepare_state().lock().unwrap_or_else(|e| e.into_inner());
    st.running = false;
    if error.is_some() {
        st.error = error;
    }
}

/// 当前「订阅准备」进度（设置页 500ms 轮询；没有任务时返回上次结果）。
pub fn prepare_progress() -> PrepareSnapshot {
    let st = prepare_state().lock().unwrap_or_else(|e| e.into_inner());
    let now = now_ms();
    PrepareSnapshot {
        running: st.running,
        total: st.jars.len(),
        sites: st.jars.iter().map(|j| j.sites).sum(),
        finished: st.jars.iter().filter(|j| j.done).count(),
        converted: st.jars.iter().filter(|j| j.done && j.ok && !j.cached).count(),
        reused: st.jars.iter().filter(|j| j.cached).count(),
        elapsed_ms: if st.running {
            now.saturating_sub(st.started_ms) as u64
        } else {
            st.jars.iter().map(|j| j.elapsed_ms).max().unwrap_or(0)
        },
        jars: st.jars.clone(),
        error: st.error.clone(),
    }
}

struct PrepareGuard;

impl Drop for PrepareGuard {
    fn drop(&mut self) {
        PREPARE_BUSY.store(false, Ordering::SeqCst);
        // 异常退出（panic/提前 return）也要让前端停止轮询。
        prepare_state().lock().unwrap_or_else(|e| e.into_inner()).running = false;
    }
}

/// jar 字段的短标签：去掉 `;md5;`/query 后取「主机 + 末尾文件名」，太长则中间省略。
fn jar_label(raw: &str) -> String {
    let head = raw.split(';').next().unwrap_or(raw);
    let no_query = head.split('?').next().unwrap_or(head);
    let text = no_query.trim();
    if text.chars().count() <= 72 {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let head: String = chars.iter().take(48).collect();
    let tail: String = chars.iter().skip(chars.len().saturating_sub(20)).collect();
    format!("{head}…{tail}")
}

/// 这个失败是否像「已安装载荷不可用」（而不是站点改版/风控导致的业务异常）。
///
/// 只看加固壳/原生桥的固定错误串：误判的代价只是一次重新解密（~十几秒），
/// 但能避免一只坏载荷（或坏的解密变体）把这个 jar 的所有站点永久钉死。
fn payload_looks_broken(err: &CatvodError) -> bool {
    let detail = &err.detail;
    detail.contains("没有可用的 ARM .so")
        || detail.contains("UnsatisfiedLinkError")
        || detail.contains("无真实实现可加载")
        || detail.contains("载荷桥")
        || detail.contains("EXCEPTION_ACCESS_VIOLATION")
        // 壳的守卫类没拿到真实实现：`this.l1lIl1l1... is null` → Spider.init NPE。
        || (detail.contains("com.github.catvod.crawler.Spider.init") && detail.contains("is null"))
}

/// 重置某只 jar 的「一次性解密产物」，让它下次重新解密。
///
/// - 第一次只删 `payloads/<sha>/`（已安装载荷）；
/// - 第二次再清 `work/runtime-dex/`（缓存的运行时转换产物；可能是坏变体，但清掉会波及其它 jar，
///   所以只在重试一次仍失败时才动）。
fn reset_jar_caches(cache_dir: &Path, jar_sha: &str, deep: bool) -> bool {
    let mut reset = vbox_jvm::reset_payload(cache_dir, jar_sha);
    if deep {
        let runtime_dex = cache_dir.join("work").join("runtime-dex");
        if runtime_dex.is_dir() && std::fs::remove_dir_all(&runtime_dex).is_ok() {
            reset = true;
        }
    }
    reset
}

/// 为一组同 jar 站点预热宿主，返回 `(是否成功, 已安装载荷, 最后一次错误)`。
///
/// 逐个站点试（最多 3 个）：壳 jar 的首个站点可能恰好是坏站（分类/风控），
/// 换一个站点通常就能把同一个宿主拉起来；宿主是按 jar 共享的，谁先 warm 不影响别的站。
fn warm_jar(
    cfg: &TvConfig,
    jar_sha: &str,
    dex_cache: &Path,
    sites: &[&Site],
) -> (bool, Option<String>, Option<String>) {
    let mut last_error: Option<String> = None;
    for site in sites {
        let Some(class) = class_of(site) else { continue };
        let mut heals = 0u8;
        loop {
            match host_for(cfg, site, &class) {
                Ok((slot, lease, _key)) => {
                    // 加固壳首轮解密出的内层载荷落盘：之后所有宿主都直接复用，不再重复解密/导出。
                    let payload = slot
                        .with(|process| process.harvest_payload())
                        .map(|path| path.display().to_string());
                    drop(lease);
                    return (true, payload, None);
                }
                Err(err) => {
                    // 已安装载荷/运行时产物可能是坏变体（同 jar 不同次解密出的内层 dex 不一样）：
                    // 只在「载荷/原生桥」类失败时重置，最多三次（第二次起顺手清运行时转换缓存）。
                    if heals < 3 && payload_looks_broken(&err) && !jar_sha.is_empty()
                        && reset_jar_caches(dex_cache, jar_sha, heals >= 1)
                    {
                        heals += 1;
                        eprintln!(
                            "[jvm-prepare] {} 的解密产物不可用，已重置（第 {} 次）并重新解密：{}",
                            site.key, heals, err.detail
                        );
                        continue;
                    }
                    last_error = Some(format!("宿主预热失败：{err:?}"));
                    break;
                }
            }
        }
    }
    (false, None, last_error)
}

/// 订阅准备：把「第一次进源才付」的一次性成本挪到配置加载后的后台。
///
/// 对配置里**每个不同的 jar**（按 `site.jar` 去重）做：
/// 1. `JarStore` 下载/校验（已有 TTL + md5 缓存）；
/// 2. `ensure_loadable` 的 dex → jar 转换（已有 sha256 产物缓存）；
/// 3. 起一个宿主 `__warm__` 首个蜘蛛类 + `harvest_payload()` 安装内层载荷，宿主留在池里。
///
/// 效果：导入/切换订阅后第一次搜索不再遇到 18.7s 的「首次解密 + 转换」（实测 aowu 壳 jar）；
/// 之后每次启动只剩 8.6s/jar，且被 `prewarm` 的并行预热进一步挪到用户操作之前。
///
/// 失败静默：单个 jar 失败只记在报告里，不影响其它 jar，也不影响用户搜索。
pub fn prepare(cfg: &TvConfig) -> PrepareReport {
    let started = Instant::now();
    let mut report = PrepareReport::default();
    if PREPARE_BUSY.swap(true, Ordering::SeqCst) {
        report.skipped = true;
        return report;
    }
    let _guard = PrepareGuard;

    let Some(rt) = Runtime::locate() else {
        report.error = Some("没有找到 JVM 运行时".to_string());
        prepare_end(report.error.clone());
        return report;
    };
    let client = match crate::http::client_for(&cfg.http) {
        Ok(client) => client,
        Err(err) => {
            report.error = Some(format!("HTTP 客户端初始化失败：{err}"));
            prepare_end(report.error.clone());
            return report;
        }
    };
    let store = jar_store(cfg);
    let dex = vbox_jvm::DexOptions::new(vbox_jvm::DexOptions::default_cache());

    // 先按 jar 分组：同 jar 的站点共用宿主，预热只需成功一个（最多试 3 个，避开个别坏站）。
    // `counts` 记录每组真实的站点数（不受「只试 3 个」限制），用于 UI 展示覆盖范围。
    let mut groups: Vec<Vec<&Site>> = Vec::new();
    let mut counts: Vec<usize> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for site in cfg.sites.iter().filter(|site| can_handle(site)) {
        // 去重键用 JarSpec 的缓存键（`;md5;` 优先，其次 URL 哈希）：
        // 订阅链接更新后只要 spider 地址没变，就是同一只 jar，不会重复转换。
        let key = JarSpec::parse(&site.jar)
            .ok()
            .flatten()
            .map(|spec| spec.cache_key())
            .unwrap_or_else(|| site.jar.trim().to_string());
        match index.get(&key) {
            Some(&idx) => {
                counts[idx] += 1;
                if groups[idx].len() < 3 {
                    groups[idx].push(site);
                }
            }
            None => {
                index.insert(key, groups.len());
                groups.push(vec![site]);
                counts.push(1);
            }
        }
    }

    // 进度面板先列出所有 jar（pending），准备过程中逐个推进阶段。
    prepare_begin(
        groups
            .iter()
            .enumerate()
            .map(|(idx, group)| (jar_label(&group[0].jar), counts[idx]))
            .collect(),
    );

    for (idx, group) in groups.into_iter().enumerate() {
        let site = group[0];
        let t0 = Instant::now();
        let mut item = PrepareJar {
            jar: jar_label(&site.jar),
            sites: counts[idx],
            ..PrepareJar::default()
        };
        prepare_stage(idx, "download");
        let loaded = match store.load(&site.jar, site, &client) {
            Ok(loaded) => loaded,
            Err(err) => {
                item.error = Some(format!("下载失败：{err}"));
                item.elapsed_ms = t0.elapsed().as_millis() as u64;
                prepare_finish(idx, false, item.error.clone(), item.elapsed_ms);
                report.jars.push(item);
                continue;
            }
        };
        let cached = vbox_jvm::cached_product(&loaded.path, &dex).is_some();
        item.cached = cached;
        prepare_cached(idx, cached);
        let product = match vbox_jvm::ensure_loadable(&rt, &loaded.path, &dex) {
            Ok(product) => product,
            Err(err) => {
                item.error = Some(format!("转换失败：{err}"));
                item.elapsed_ms = t0.elapsed().as_millis() as u64;
                prepare_finish(idx, false, item.error.clone(), item.elapsed_ms);
                report.jars.push(item);
                continue;
            }
        };
        item.product = product.display().to_string();
        // 载荷键用的是源 jar 的 sha256（与 HostProcess::spawn 完全一致）。
        let jar_sha = vbox_jvm::sha256_file(&loaded.path).unwrap_or_default();
        prepare_stage(idx, "warm");
        let (ok, payload, error) = warm_jar(cfg, &jar_sha, &dex.cache_dir, &group);
        if ok && payload.is_some() {
            prepare_stage(idx, "payload");
        }
        item.ok = ok;
        item.payload = payload;
        item.error = error;
        item.elapsed_ms = t0.elapsed().as_millis() as u64;
        prepare_finish(idx, ok, item.error.clone(), item.elapsed_ms);
        report.jars.push(item);
    }

    report.elapsed_ms = started.elapsed().as_millis() as u64;
    prepare_end(report.error.clone());
    tracing::info!(
        jars = report.jars.len(),
        failed = report.jars.iter().filter(|j| !j.ok).count(),
        elapsed_ms = report.elapsed_ms,
        "订阅准备结束"
    );
    report
}

/// 回收空闲超过 `max_idle` 的会话。
pub fn reap_sessions(max_idle: Duration) -> usize {
    let Ok(mut map) = sessions().lock() else { return 0 };
    let now = Instant::now();
    let keys: Vec<String> = map
        .iter()
        .filter(|(_, s)| now.duration_since(s.touched) >= max_idle)
        .map(|(k, _)| k.clone())
        .collect();
    for key in &keys {
        map.remove(key);
    }
    keys.len()
}

/// 当前播放会话数（诊断）。
pub fn session_count() -> usize {
    sessions().lock().map(|m| m.len()).unwrap_or(0)
}

// ---- 五个入口：签名与 `sources/spider.rs` 的 `*_dispatch` 对齐 ----

pub fn list_categories(cfg: &TvConfig, site: &Site) -> Result<Vec<Category>, CatvodError> {
    let class = class_of(site).unwrap_or_default();
    let ext = site.ext_string();
    let call = Call::home_content(class, &ext);
    let value = invoke(cfg, site, &call, false)?;
    let cats = normalize::categories(&value);
    if std::env::var("VBOX_JVM_TRACE").is_ok() {
        eprintln!("[jvm] categories(len={})", cats.len());
    }
    Ok(cats)
}

pub fn list_videos(cfg: &TvConfig, site: &Site, cat: &str, page: u32) -> Result<Vec<VideoItem>, CatvodError> {
    let class = class_of(site).unwrap_or_default();
    let ext = site.ext_string();
    let call = Call::category_content(class, &ext, cat, &page.to_string(), "");
    let value = invoke(cfg, site, &call, false)?;
    let items = normalize::videos(&value);
    // 配置中心类站点（AAConfig 等）：按钮条目的封面/动作对排查图片与交互很关键，
    // 条目量很小（≤10）；用 VBOX_JVM_TRACE 打开，避免平时刷日志。
    if std::env::var("VBOX_JVM_TRACE").is_ok() {
        for item in items.iter().filter(|item| item.action.is_some()) {
            eprintln!(
                "[jvm-action-item] {} name={:?} cover={:?} action={:?} tag={:?}",
                site.key, item.name, item.cover, item.action, item.tag
            );
        }
    }
    Ok(items)
}

pub fn get_detail(cfg: &TvConfig, site: &Site, id: &str) -> Result<VideoDetail, CatvodError> {
    let class = class_of(site).unwrap_or_default();
    let ext = site.ext_string();
    let ids = vec![id.to_string()];
    let call = Call::detail_content(class, &ext, &ids);
    let value = invoke(cfg, site, &call, false)?;
    normalize::detail(&value, id)
        .map_err(|e| CatvodError::new(ErrorClass::Parse, site, e.to_string()))
}

pub fn search(cfg: &TvConfig, site: &Site, keyword: &str, quick: bool) -> Result<Vec<VideoItem>, CatvodError> {
    let class = class_of(site).unwrap_or_default();
    let ext = site.ext_string();
    let call = Call::search_content(class, &ext, keyword, if quick { "1" } else { "" });
    let value = invoke(cfg, site, &call, false)?;
    Ok(normalize::videos(&value))
}

/// 触发列表项按钮动作（TVBox `GridFragment`：`video.action != null` → `spider.action(action)`）。
///
/// 返回蜘蛛给的 JSON 文本（可能为空串）。TVBox 只关心其中的 `msg`：
/// 非空时 Toast 提示并刷新当前列表（`SourceViewModel.action` + `GridFragment.actionResult`）。
/// 注意 `action()` 在载荷里通常是「弹配置对话框」的入口，调用可能很慢，
/// 所以用站点浏览超时而不是播放超时。
pub fn action(cfg: &TvConfig, site: &Site, action: &str) -> Result<Option<String>, CatvodError> {
    let class = class_of(site).unwrap_or_default();
    let ext = site.ext_string();
    let call = Call::action(class.clone(), &ext, action);
    let timeout = browse_timeout(site);

    let mut last: Option<JvmError> = None;
    for attempt in 0..2 {
        let (slot, lease, key) = host_for(cfg, site, &class)?;
        match slot.with(|process| process.call(&call, timeout)) {
            Ok(reply) => {
                host_pool().record_call(reply.ok);
                drop(lease);
                if !reply.ok {
                    let err = JvmError::Spider {
                        code: reply
                            .code
                            .clone()
                            .unwrap_or_else(|| "spider_threw".to_string()),
                        detail: reply.data.clone(),
                    };
                    return Err(map_err(site, err));
                }
                let text = reply.data.trim().to_string();
                if std::env::var("VBOX_JVM_TRACE").is_ok() {
                    eprintln!("[jvm] {} action ok len={}", site.key, text.len());
                }
                return Ok(if text.is_empty() { None } else { Some(text) });
            }
            Err(err) => {
                host_pool().record_call(false);
                let retryable = matches!(
                    err,
                    JvmError::Timeout { .. } | JvmError::Exit { .. } | JvmError::Protocol { .. }
                );
                let must_evict = matches!(
                    err,
                    JvmError::Exit { .. } | JvmError::Protocol { .. }
                );
                drop(lease);
                if attempt == 0 && retryable {
                    if must_evict {
                        host_pool().evict(&key);
                    }
                    last = Some(err);
                    continue;
                }
                return Err(map_err(site, err));
            }
        }
    }
    Err(map_err(
        site,
        last.unwrap_or_else(|| JvmError::Protocol {
            line: "retry exhausted".to_string(),
        }),
    ))
}

// ---- 配置中心 UI 会话：复用浏览车道已存在的池宿主 ----

/// 绑定到池宿主的 UI 会话（站点配置中心 / 网盘登录）。
///
/// 与「为弹窗单独拉一个 JVM」不同：这里复用列表/搜索已经用过的 `(jar, ext)` 宿主，
/// 弹窗事件记录在同一个 `UiEvents` 表里，打开面板通常不再付 9~14s 冷启动；
/// 持有租约期间宿主不会被空闲回收，会话关闭时租约释放、进程留给浏览继续复用。
pub struct UiHost {
    slot: Arc<Slot<HostProcess>>,
    _lease: Lease<HostProcess>,
    class: String,
    ext: String,
    site_key: String,
}

impl UiHost {
    /// 调宿主方法（配置中心约定：args[0] 永远是 ext）。
    pub fn call(
        &mut self,
        method: &str,
        extra: Vec<String>,
        timeout: Duration,
    ) -> Result<Reply, JvmError> {
        let mut args = Vec::with_capacity(extra.len() + 1);
        args.push(self.ext.clone());
        args.extend(extra);
        let call = Call::new(self.class.clone(), method, args);
        self.slot.with(|process| process.call(&call, timeout))
    }

    pub fn is_dead(&self) -> bool {
        self.slot.with(|process| process.is_dead())
    }

    pub fn site_key(&self) -> &str {
        &self.site_key
    }
}

/// 把站点绑定到池宿主，作为配置中心 UI 会话（站点带 jar + `csp_Xxx` 才有意义）。
pub fn open_ui_host(cfg: &TvConfig, site: &Site) -> Result<UiHost, CatvodError> {
    let class = class_of(site).ok_or_else(|| {
        CatvodError::new(
            ErrorClass::JvmClassNotFound,
            site,
            "无法从 api 推断入口类",
        )
    })?;
    let ext = site.ext_string();
    let (slot, lease, _key) = host_for(cfg, site, &class)?;
    Ok(UiHost {
        slot,
        _lease: lease,
        class,
        ext,
        site_key: site.key.clone(),
    })
}

/// 播放地址是否包含本机回环地址。
///
/// 只有这类地址（宿主内取流代理 `http://127.0.0.1:<pp>/proxy...`、桌面侧代理入口）
/// 依赖宿主进程活着；直链播放器可以自己取流，宿主租约应当立即归还。
fn play_needs_local_host(value: &Value) -> bool {
    let text = value.to_string().to_ascii_lowercase();
    text.contains("127.0.0.1") || text.contains("localhost") || text.contains("[::1]")
}

/// 播放：返回原始 catvod JSON。
///
/// 只有播放地址仍指向本机代理时才用租约把宿主钉到播放结束；直链播放立即归还租约，
/// 避免每次播放都永久占用一个池槽（池上限 8 用满后任何新 `(jar, ext)` 站点都会
/// 报「宿主池已满」）。
pub fn player_content(
    cfg: &TvConfig,
    site: &Site,
    flag: &str,
    id: &str,
    vip_flags: &[String],
) -> Result<Value, CatvodError> {
    let class = class_of(site).unwrap_or_default();
    let ext = site.ext_string();
    let call = Call::player_content(class, &ext, flag, id, vip_flags);

    // 换源/重播：先把该站点的旧会话释放掉，免得宿主被历史会话钉住。
    release_site_sessions(&site.key);
    reap_sessions(SESSION_IDLE);

    // 播放要拿住租约，不能像浏览那样用完就还。
    let (slot, lease, _key) = host_for(cfg, site, &class_of(site).unwrap_or_default())?;
    let reply = slot
        .with(|process| process.call(&call, PLAY_TIMEOUT))
        .map_err(|e| {
            host_pool().record_call(false);
            map_err(site, e)
        })?;
    host_pool().record_call(reply.ok);
    let pp = reply.pp;
    let value = reply.data_json().map_err(|e| map_err(site, e))?;
    if reply.ok && play_needs_local_host(&value) {
        if let Ok(mut map) = sessions().lock() {
            map.insert(
                session_key(site, id),
                Session {
                    _lease: lease,
                    touched: Instant::now(),
                    pp,
                },
            );
        }
    } else {
        // 直链或蜘蛛失败：播放器不依赖这个宿主，立即把租约还回池子（宿主仍留在池里复用）。
        if std::env::var("VBOX_JVM_TRACE").is_ok() {
            eprintln!(
                "[jvm] {} player_content ok={} 无需本地代理，归还宿主租约",
                site.key, reply.ok
            );
        }
        drop(lease);
    }
    Ok(value)
}

/// 播放会话的代理端口（端口自报，供播放器地址改写/诊断）。
pub fn session_proxy_port(site: &Site, id: &str) -> Option<u16> {
    sessions().lock().ok()?.get(&session_key(site, id))?.pp
}

/// 当前池统计（诊断面板）。
pub fn stats() -> PoolStats {
    host_pool().stats()
}

/// 当前存活宿主数（调试/日志用）。
pub fn live_hosts() -> usize {
    stats().hosts
}

/// 关闭所有宿主与会话（应用退出时调用）。
pub fn shutdown_all() {
    if let Ok(mut map) = sessions().lock() {
        map.clear();
    }
    host_pool().shutdown_all();
}

/// 诊断：当前 jar 是否已缓存、宿主是否存活（`vbox_cli jvm-status` 用）。
pub fn describe(cfg: &TvConfig, site: &Site) -> Value {
    let class = class_of(site).unwrap_or_default();
    let mut out = serde_json::json!({
        "available": available(),
        "can_handle": can_handle(site),
        "class": class,
        "jar": site.jar,
        "mode": format!("{:?}", mode()),
        "pool": {
            "hosts": live_hosts(),
            "sessions": session_count(),
        },
    });
    if can_handle(site) {
        if let Ok(loaded) = load_jar(cfg, site) {
            let key = PoolKey::new(loaded.path.display().to_string(), &site.ext_string());
            out["cached"] = Value::Bool(true);
            out["path"] = Value::String(loaded.path.display().to_string());
            out["key"] = Value::String(format!("{}#{}", key.jar, key.ext_hash));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 全局清单是进程级单例，两个断言必须放在同一个测试里，否则并行测试会互相污染。
    #[test]
    fn diag_records_only_class_not_found() {
        vbox_jvm::diag::reset();
        let site = Site::default();

        let missing = JvmError::Spider {
            code: "class_not_found".to_string(),
            detail: "java.lang.ClassNotFoundException: android.util.SomeMissingThing".to_string(),
        };
        let mapped = map_err(&site, missing);
        assert_eq!(mapped.class, ErrorClass::JvmClassNotFound);

        let other = JvmError::Spider {
            code: "spider_threw".to_string(),
            detail: "java.lang.ClassNotFoundException: ignored.Cls".to_string(),
        };
        let _ = map_err(&site, other);

        let rows = vbox_jvm::missing_classes();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].class, "android.util.SomeMissingThing");
        assert_eq!(rows[0].hits, 1);
        vbox_jvm::diag::reset();
    }

    /// 加固壳的 shim 失败（native 方法缺实现、System.load 解不了加密 so）统一归 shell_unsupported。
    #[test]
    fn unsatisfied_link_maps_to_shell_unsupported() {
        let site = Site::default();
        let cases = [
            (
                "spider_threw",
                "java.lang.UnsatisfiedLinkError: 'byte[] com.github.catvod.spider.MyCrypto.extDe(java.lang.String)'",
            ),
            (
                "init_failed",
                "java.lang.ExceptionInInitializerError: java.lang.UnsatisfiedLinkError: ...\\.aowuc: Can't load this .dll (machine code=0x34)",
            ),
        ];
        for (code, detail) in cases {
            let err = JvmError::Spider {
                code: code.to_string(),
                detail: detail.to_string(),
            };
            let mapped = map_err(&site, err);
            assert_eq!(
                mapped.class,
                ErrorClass::JvmShellUnsupported,
                "detail={detail}"
            );
        }
    }
}
