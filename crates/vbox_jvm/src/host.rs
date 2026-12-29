//! 常驻宿主进程（`SpiderHost --serve`）。
//!
//! 协议（每行一个 JSON）：
//! ```text
//! → {"id":"7","className":"com.foo.Spider","method":"homeContent","args":["<ext>"]}
//! ← {"id":"7","ok":true,"data":"{\"class\":[...]}","pp":45231}
//! ```
//!
//! 约定：蜘蛛 jar 走**命令行参数**（`--serve <jar1;jar2>`），不进 classpath —— 宿主内部用
//! `URLClassLoader` 隔离加载；`args[0]` 固定是 `ext`（`init(Context, ext)` 消费），真实参数从
//! `args[1]` 开始。
//!
//! 并发模型（P2 后续改造）：宿主侧本来就是 24 线程池 + 实例池，回信信封按 `id` 对应；
//! 本 crate 也不再串行化 —— 一个读线程按 `id` 把信封派发给各自的等待者，多个站点可以
//! **同时**调用同一个常驻宿主（共享 `(jar)` 分片后，冷启动只付一次，并行度不丢）。

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use crate::errors::{JvmError, Result};
use crate::proto::Envelope;
use crate::runtime::{default_jvm_args, Runtime};

/// Windows 作业对象（Job Object）：App 进程消失时（含被强杀、重编译、崩溃），
/// 内核关闭作业句柄，作业内所有子宿主随 `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`
/// 一起终止。
///
/// 为什么不能只靠 `HostProcess::drop`：Drop 只在正常析构时执行；`TerminateProcess`
/// 或调试器强杀时根本不会跑，宿主就成了孤儿。实测一次开发重启留下 15 个孤儿宿主，
/// 每个约 2.3GB 提交内存，系统提交内存被吃到只剩 978MB，后续宿主连 Unicorn2 的
/// 翻译缓冲区都 mmap 不出来（stderr: `Could not allocate dynamic translator buffer`
/// → 宿主 exit -1，表现为「分类加载失败」）。
///
/// 句柄故意泄漏到进程结束（`OnceLock` 持有一辈子）：句柄关闭 = 杀作业，提前关会误杀。
#[cfg(windows)]
mod kill_job {
    use std::os::windows::io::AsRawHandle;
    use std::process::Child;
    use std::sync::OnceLock;

    const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;
    const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION: i32 = 9;

    #[repr(C)]
    #[derive(Default)]
    struct BasicLimitInformation {
        per_process_user_time_limit: i64,
        per_job_user_time_limit: i64,
        limit_flags: u32,
        minimum_working_set_size: usize,
        maximum_working_set_size: usize,
        active_process_limit: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct IoCounters {
        read_operation_count: u64,
        write_operation_count: u64,
        other_operation_count: u64,
        read_transfer_count: u64,
        write_transfer_count: u64,
        other_transfer_count: u64,
    }

    #[repr(C)]
    #[derive(Default)]
    struct ExtendedLimitInformation {
        basic_limit_information: BasicLimitInformation,
        io_info: IoCounters,
        process_memory_limit: usize,
        job_memory_limit: usize,
        peak_process_memory_used: usize,
        peak_job_memory_used: usize,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateJobObjectW(
            attributes: *mut core::ffi::c_void,
            name: *const u16,
        ) -> *mut core::ffi::c_void;
        fn SetInformationJobObject(
            job: *mut core::ffi::c_void,
            class: i32,
            info: *mut core::ffi::c_void,
            len: u32,
        ) -> i32;
        fn AssignProcessToJobObject(
            job: *mut core::ffi::c_void,
            process: *mut core::ffi::c_void,
        ) -> i32;
    }

    fn create() -> Option<usize> {
        unsafe {
            let job = CreateJobObjectW(std::ptr::null_mut(), std::ptr::null());
            if job.is_null() {
                return None;
            }
            let mut info = ExtendedLimitInformation::default();
            info.basic_limit_information.limit_flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let ok = SetInformationJobObject(
                job,
                JOB_OBJECT_EXTENDED_LIMIT_INFORMATION,
                &mut info as *mut _ as *mut core::ffi::c_void,
                std::mem::size_of::<ExtendedLimitInformation>() as u32,
            );
            if ok == 0 {
                return None;
            }
            Some(job as usize)
        }
    }

    fn job() -> Option<usize> {
        static JOB: OnceLock<Option<usize>> = OnceLock::new();
        *JOB.get_or_init(create)
    }

    /// 把子宿主挂进「随 App 一起死」的作业。
    ///
    /// 失败不致命：外层启动器（IDE/终端）可能已经把 App 放进不允许嵌套的作业；
    /// 此时仍有 JVM 侧 stdin EOF 自退（SpiderHost `halt(0)`）兜底。
    pub fn adopt(child: &Child) {
        let Some(job) = job() else { return };
        unsafe {
            let _ = AssignProcessToJobObject(
                job as *mut core::ffi::c_void,
                child.as_raw_handle() as *mut core::ffi::c_void,
            );
        }
    }
}

#[cfg(not(windows))]
mod kill_job {
    pub fn adopt(_child: &std::process::Child) {}
}

/// 拉起宿主的参数。
#[derive(Debug, Clone)]
pub struct HostOptions {
    pub jars: Vec<PathBuf>,
    /// shim（加固壳影子 jar / 解密载荷目录），按顺序排 classpath 最前。
    pub shims: Vec<PathBuf>,
    pub heap_mb: u32,
    pub extra_jvm_args: Vec<String>,
    /// 单次调用超时（蜘蛛在做网络 IO，给足）。
    pub call_timeout: Duration,
    /// 等 `setupEnv` 完成（类加载 + Init/App 初始化）的上限。
    pub start_timeout: Duration,
    /// dex→jar 转换参数（None 时用默认缓存目录 + 5 分钟超时）。
    pub dex: Option<crate::DexOptions>,
    /// 宿主进程的 CWD（蜘蛛会往里写 cookie/缓存）；`None` = `<dex 缓存>/work`。
    pub work_dir: Option<PathBuf>,
}

impl HostOptions {
    pub fn new(jars: Vec<PathBuf>) -> Self {
        // 冷启动（首次解密 / dex 转换 / 补资源）可能远慢于常规 10s：
        // 用环境变量放宽等待，避免 Rust 侧在 shell 转换阶段把宿主 kill 掉（表现为 exit -1 截断）。
        let start_timeout = match std::env::var("VBOX_JVM_START_TIMEOUT_SECS") {
            Ok(v) => v
                .trim()
                .parse::<u64>()
                .ok()
                .map(Duration::from_secs)
                .unwrap_or(Duration::from_secs(300)),
            Err(_) => Duration::from_secs(300),
        };
        HostOptions {
            jars,
            shims: Vec::new(),
            heap_mb: crate::runtime::DEFAULT_HEAP_MB,
            extra_jvm_args: Vec::new(),
            call_timeout: Duration::from_secs(30),
            start_timeout,
            dex: None,
            work_dir: None,
        }
    }

    /// 追加 classpath 最前的 shim / 载荷目录。
    pub fn with_shims(mut self, shims: Vec<PathBuf>) -> Self {
        self.shims = shims;
        self
    }

    /// 指定 dex 转换缓存目录（测试/多实例隔离用）。
    pub fn with_dex_cache(mut self, dir: impl Into<PathBuf>) -> Self {
        self.dex = Some(crate::DexOptions::new(dir));
        self
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.call_timeout = timeout;
        self
    }
}

/// 一次方法调用。`args[0]` 是 ext（`init` 消费），真实参数从下标 1 开始。
#[derive(Debug, Clone)]
pub struct Call {
    pub class: String,
    pub method: String,
    pub args: Vec<String>,
}

impl Call {
    pub fn new(class: impl Into<String>, method: impl Into<String>, args: Vec<String>) -> Self {
        Call {
            class: class.into(),
            method: method.into(),
            args,
        }
    }

    pub fn home_content(class: impl Into<String>, ext: &str) -> Self {
        Call::new(class, "homeContent", vec![ext.to_string()])
    }

    pub fn category_content(
        class: impl Into<String>,
        ext: &str,
        filter: &str,
        page: &str,
        extend: &str,
    ) -> Self {
        Call::new(
            class,
            "categoryContent",
            vec![
                ext.to_string(),
                filter.to_string(),
                page.to_string(),
                extend.to_string(),
            ],
        )
    }

    pub fn detail_content(class: impl Into<String>, ext: &str, ids: &[String]) -> Self {
        Call::new(class, "detailContent", vec![ext.to_string(), ids.join(",")])
    }

    pub fn search_content(class: impl Into<String>, ext: &str, keyword: &str, quick: &str) -> Self {
        Call::new(
            class,
            "searchContent",
            vec![ext.to_string(), keyword.to_string(), quick.to_string()],
        )
    }

    /// 列表项按钮动作（TVBox `GridFragment`：`video.action != null` → `spider.action(action)`）。
    ///
    /// dispatchMethod 先丢掉 `rest[0]`（ext），`action` 分支读 `r[0]`；
    /// 所以这里传 `[ext, action]`。
    pub fn action(class: impl Into<String>, ext: &str, action: &str) -> Self {
        Call::new(class, "action", vec![ext.to_string(), action.to_string()])
    }

    pub fn player_content(
        class: impl Into<String>,
        ext: &str,
        flag: &str,
        id: &str,
        vip_flags: &[String],
    ) -> Self {
        // dispatchMethod 先丢掉 rest[0]（ext），之后 r[0]=flag、r[1]=id、r[2]=vipFlags
        // （见 SpiderRunner.dispatchMethod 的 playerContent 分支）。
        // 顺序反了会把「线路名」当播放 id、把「播放 id」当线路名传给蜘蛛，
        // 典型表现是 playerContent 里 split/数组下标越界（AIOOBE）或 JSON 解析异常。
        Call::new(
            class,
            "playerContent",
            vec![
                ext.to_string(),
                flag.to_string(),
                id.to_string(),
                vip_flags.join(","),
            ],
        )
    }
}

/// 一次调用的结果。
#[derive(Debug, Clone)]
pub struct Reply {
    pub ok: bool,
    /// 成功时是蜘蛛返回的 catvod JSON 文本；失败时是 `异常类: 消息`。
    pub data: String,
    /// 宿主内代理端口（`-Dtvbox.proxy.port` 生效或自绑成功时才有）。
    pub pp: Option<u16>,
    pub elapsed: Duration,
    /// 宿主给出的稳定错误码（成功时为 `None`）。
    pub code: Option<String>,
    /// 本次调用命中过的兼容层替代值（空 = 完整路径）。
    pub missing: Vec<String>,
}

impl Reply {
    pub fn data_json(&self) -> Result<serde_json::Value> {
        if !self.ok {
            return Err(JvmError::Spider {
                code: self.code.clone().unwrap_or_else(|| "spider_threw".into()),
                detail: self.data.clone(),
            });
        }
        if self.data.is_empty() {
            return Ok(serde_json::Value::Null);
        }
        Ok(serde_json::from_str(&self.data)?)
    }
}

/// 从 `VBOX_JVM_PROXY_URL`（由 `vbox_core::net` 同步）解析 JVM 代理 `-D` 参数。
///
/// 仅支持 HTTP(S) 代理；`user:pass@` 认证信息不转给 JVM（Java 标准代理属性不含凭据）。
fn proxy_jvm_args() -> Vec<String> {
    let Ok(raw) = std::env::var("VBOX_JVM_PROXY_URL") else {
        return Vec::new();
    };
    let raw = raw.trim();
    let rest = raw
        .strip_prefix("http://")
        .or_else(|| raw.strip_prefix("https://"))
        .unwrap_or(raw);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    let (host, port) = if let Some(inner) = host_port.strip_prefix('[') {
        let Some((host, tail)) = inner.split_once(']') else {
            return Vec::new();
        };
        let port = tail.strip_prefix(':').unwrap_or("80");
        (host, port)
    } else {
        match host_port.rsplit_once(':') {
            Some((host, port)) => (host, port),
            None => (host_port, "80"),
        }
    };
    let (host, port) = (host.trim(), port.trim());
    if host.is_empty() || port.parse::<u16>().is_err() {
        return Vec::new();
    }
    vec![
        format!("-Dhttp.proxyHost={host}"),
        format!("-Dhttp.proxyPort={port}"),
        format!("-Dhttps.proxyHost={host}"),
        format!("-Dhttps.proxyPort={port}"),
        "-Dhttp.nonProxyHosts=localhost|127.0.0.1".to_string(),
    ]
}

/// 常驻宿主：一个 JVM 对应一个 jar 集合。
///
/// 所有字段都做了内部可变性：`call`/`warm`/`harvest_payload` 只用 `&self`，因此池里的宿主
/// 可以**同时**服务同一只 jar 的多个站点（协议信封按 `id` 派发，见 `request`）。
pub struct HostProcess {
    /// 子进程句柄：`quit`/`Drop` 需要 `kill`/`wait`（只在生命周期操作里短暂持锁）。
    child: Mutex<Child>,
    stdin: Mutex<ChildStdin>,
    /// 等待中的请求：`id → 回信通道`。宿主是线程池，回信顺序与请求顺序无关。
    pending: Arc<Mutex<HashMap<String, Sender<Envelope>>>>,
    stderr: Arc<Mutex<VecDeque<String>>>,
    /// 本次宿主 stderr 的落盘文件（`<cache>/logs/host-*.log`）；创建失败则为 None。
    log_path: Option<PathBuf>,
    next_id: AtomicU64,
    dead: Arc<AtomicBool>,
    /// 宿主自报的本地代理端口（0 表示未知）。
    pp: AtomicU32,
    /// jar 内容 sha256（payloads/<sha>/ 的键；空表示取不到，不做自动安装）。
    jar_sha: String,
    /// dex/payload 缓存根目录（安装载荷用）。
    cache_dir: PathBuf,
    /// 本宿主是否已启用 shell-shim（启用时不会再产出内层载荷）。
    shim_enabled: bool,
    /// 本次宿主专属的内层载荷导出路径（`<work>/inner-payload-<token>.jar`）。
    ///
    /// 以前固定用 `<work>/inner-payload.jar`，同目录下另一个 jar/上一次运行的旧产物会让
    /// Java 侧 `renameTo` 在 Windows 上失败，Rust 侧又把旧文件当成新载荷安装 —— 必须唯一化。
    payload_out: Option<PathBuf>,
}

/// 本次运行的唯一后缀：内层载荷导出文件名必须跨宿主/跨进程唯一。
fn payload_run_token() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    format!("{}-{}-{}", std::process::id(), millis, seq)
}

/// 每个 JVM 宿主独立的 work 子目录（native / native-patch / tmp / spider）：
/// - 加固壳 `Init.init` 会写死 `<spiderCacheDir>/files/aowu/woshinidie.jar(.tmp)`；
/// - 原生桥会在 `native/` 下落 `.awenso*`、解压 rootfs、登记载荷库；
/// - 壳/蜘蛛也会往 `java.io.tmpdir` 写临时文件。
/// 多宿主共享同一目录时，这些固定文件名会互相覆盖/删除，症状是随机
/// `md5 mismatch` / `delete temp failed` / `InputStream == null` /
/// `载荷桥未就绪或未登记方法`，最终表现为站点随机 `init_failed`。
/// `runtime-dex` 仍共享（产物按内容寻址 + 原子改名，不需要隔离）。
fn host_work_dir(work: &Path) -> std::io::Result<PathBuf> {
    let root = work.join("hosts");
    std::fs::create_dir_all(&root)?;
    // 宿主是常驻的：只清理 24h 前的旧目录，避免误删仍在播放的宿主。
    let now = SystemTime::now();
    if let Ok(rd) = std::fs::read_dir(&root) {
        for entry in rd.flatten() {
            let name = entry.file_name();
            if !name.to_string_lossy().starts_with("host-") {
                continue;
            }
            let stale = entry
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| now.duration_since(t).ok())
                .map(|age| age > Duration::from_secs(24 * 60 * 60))
                .unwrap_or(false);
            if stale {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
    }
    let dir = root.join(format!("host-{}", payload_run_token()));
    for sub in ["native", "native-patch", "tmp", "spider"] {
        std::fs::create_dir_all(dir.join(sub))?;
    }
    Ok(dir)
}

/// 把 jar 列表拼成宿主 `--serve` 的单个参数（`;` 分隔）。
/// 选一个真的能写的宿主工作目录：缓存目录 → 系统临时目录 → 当前目录下的 `.vbox-jvm-work`。
///
/// Windows 上受限进程（沙箱/安全软件）可能拒绝在 `%LOCALAPPDATA%` 建目录，
/// 这里逐个尝试而不是直接失败。
fn pick_work_dir(preferred: &std::path::Path) -> std::io::Result<(PathBuf, PathBuf)> {
    // 「父目录能建」不代表「子目录能建」：安全软件/沙箱会按路径白名单放行。
    // 直接用 `spider/` 子目录能否建出来当判据，失败就换下一个候选。
    let mut candidates: Vec<PathBuf> = vec![preferred.to_path_buf()];
    if let Some(dir) = std::env::var_os("VBOX_JVM_WORK") {
        candidates.push(PathBuf::from(dir));
    }
    // 开发态：`cargo test` 的进程树常常只能写 workspace（沙箱把 %LOCALAPPDATA%/TEMP
    // 一律判否），所以把仓库 target/tmp 也列进候选。
    if let Some(manifest) = option_env!("CARGO_MANIFEST_DIR") {
        candidates.push(
            PathBuf::from(manifest)
                .join("..")
                .join("..")
                .join("target")
                .join("tmp")
                .join("vbox-jvm-work"),
        );
    }
    candidates.push(std::env::temp_dir().join("vbox-jvm-work"));
    candidates.push(PathBuf::from(".vbox-jvm-work"));
    let mut last: Option<std::io::Error> = None;
    for dir in candidates {
        let spider = dir.join("spider");
        match std::fs::create_dir_all(&spider) {
            Ok(()) => return Ok((dir, spider)),
            Err(err) => last = Some(err),
        }
    }
    Err(last.unwrap_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "没有可写的宿主工作目录",
        )
    }))
}

/// Windows `canonicalize` 会带 `\\?\` verbatim 前缀；宿主 `--serve` 拿到这种路径时
/// URLClassLoader 解不开（表现为 ClassNotFoundException），这里统一剥掉。
fn host_plain_path(path: PathBuf) -> PathBuf {
    let s = path.to_string_lossy();
    if let Some(rest) = s.strip_prefix("\\\\?\\") {
        PathBuf::from(rest)
    } else {
        path
    }
}

fn jars_arg_for(jars: &[PathBuf]) -> String {
    jars.iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join(";")
}

impl HostProcess {
    /// 拉起宿主并等 `__ping__` 通过（`setupEnv` 已完成）。
    pub fn spawn(rt: &Runtime, opts: &HostOptions) -> Result<HostProcess> {
        if opts.jars.is_empty() {
            return Err(JvmError::Protocol {
                line: "HostOptions.jars 为空".into(),
            });
        }
        rt.validate()?;
        // dex 样本先转成 class（按 sha256 缓存，二次进源零等待）。
        let dex_opts = match &opts.dex {
            Some(o) => o.clone(),
            None => crate::DexOptions::new(crate::DexOptions::default_cache()),
        };
        let mut jars = Vec::with_capacity(opts.jars.len());
        for jar in &opts.jars {
            // 相对路径必须先绝对化：宿主的 CWD 是 work 目录，`--serve` 收到相对路径会解析错，
            // 表现为 ClassNotFoundException（类其实在 jar 里）。
            let abs = host_plain_path(std::fs::canonicalize(jar).unwrap_or_else(|_| jar.clone()));
            jars.push(crate::ensure_loadable(rt, &abs, &dex_opts)?);
        }
        // 内层载荷导出/自动安装需要：jar 内容 sha256（`payloads/<sha>/` 的键）+ 缓存目录。
        let jar_sha = crate::sha256_file(&opts.jars[0]).unwrap_or_default();
        // 兼容性遥测（L1，本地 spool）：每只 jar 只记录一次「是什么家族/什么结构」，
        // 用于后续按家族排适配优先级。默认不上传，见 `crate::telemetry`。
        if !jar_sha.is_empty() {
            if let Ok(fp) = crate::shell_fingerprint(&opts.jars[0]) {
                let _ = crate::telemetry::note_jar_once(&opts.jars[0], &jar_sha, &fp);
            }
        }
        // B4：shell-shim（纯 Java 影子 DexNative）。加固壳先用原生桥解出内层 dex（一次性，
        // `vbox_cli jvm-shell --jar … --payload …` 安装到 payloads/<sha>/），之后同一只 jar 的宿主
        // 自动改走「影子 DexNative + 载荷 jar」的纯 Java 快路径，不再启动 unidbg。
        // 关闭方式：VBOX_SHELL_SHIM=0。
        let shim_off = std::env::var("VBOX_SHELL_SHIM")
            .map(|v| v == "0" || v.eq_ignore_ascii_case("false") || v.eq_ignore_ascii_case("off"))
            .unwrap_or(false);
        let mut shim_classes: Option<String> = std::env::var("VBOX_SHELL_SHIM_CLASSES")
            .ok()
            .filter(|v| !v.trim().is_empty());
        // 已安装载荷的路径（`payloads/<jar_sha>/inner.jar`）：既用于纯 Java shim 的类，也作为
        // 「导出产物的可信来源」传给宿主 JVM（`-Dtvbox.payload.trusted`），避免每次启动重新解密
        // 出的载荷变体漂移（2026-11-28 实测同 jar 的两个变体中有一个会让 JVM 硬崩）。
        let mut trusted_payload: Option<PathBuf> = None;
        if shim_classes.is_none() && !shim_off {
            // 自动发现：`<cache>/payloads/<jar_sha>/inner.jar` 存在就用它（见 shell::install_payload）。
            if !jar_sha.is_empty() {
                if let Some(payload) = crate::shell::resolve(&dex_opts.cache_dir, &jar_sha, None) {
                    if let Some(first) = payload.paths.into_iter().next() {
                        trusted_payload = Some(first.clone());
                        // 载荷自带 native 库时纯 Java shim 绑定不了 native 方法
                        // （实测 aowu 内层 assets/awenc-*.so → UnsatisfiedLinkError: MyCrypto.extDe），
                        // 继续走原生桥（P0.5 原生载荷桥接补齐后再启用快路径）。
                        if crate::shell::payload_needs_native(&first) {
                            tracing::info!(payload = %first.display(), "载荷含 native 库，跳过纯 Java shim，继续走原生桥");
                        } else {
                            shim_classes = Some(first.to_string_lossy().into_owned());
                        }
                    }
                }
            }
        }
        let shim_enabled = !shim_off && shim_classes.is_some() && rt.shell_shim_jar().is_file();
        let mut shim_paths: Vec<PathBuf> = Vec::new();
        if shim_enabled {
            // 影子类必须排在 stubs.jar 之前（类加载顺序覆盖壳里的 native DexNative）。
            shim_paths.push(rt.shell_shim_jar());
        }
        shim_paths.extend(opts.shims.iter().cloned());
        let classpath =
            rt.classpath_with_shims(shim_paths.iter().map(|p| p.as_path()).collect())?;
        let mut args = default_jvm_args(opts.heap_mb);
        args.extend(opts.extra_jvm_args.iter().cloned());
        args.push("-cp".into());
        args.push(classpath);
        args.push("SpiderHost".into());
        args.push("--serve".into());
        args.push(jars_arg_for(&jars));

        // 「Go 兼容服务」：aowu 这类 jar 的载荷会生成 http://127.0.0.1:2626/proxyurl/<token>，
        // Android 上由 jar 内 Go 管理器还原成真实 CDN 地址；桌面在 Rust 进程内起等价服务，
        // 把端口注入宿主，供 stubs 的 com.github.catvod.spider.Proxy 拼出可播放地址。
        // 关闭方式：VBOX_PROXYURL_SERVICE=0。
        if crate::proxyurl::is_enabled() {
            let wanted = crate::proxyurl::default_port();
            match crate::proxyurl::ensure(wanted) {
                Some(port) => args.insert(0, format!("-Dtvbox.proxyurl.port={port}")),
                None => eprintln!(
                    "[jvm] proxyurl 服务未就绪（端口 {wanted} 不可用或已关闭），proxyurl 地址将无法播放"
                ),
            }
        }

        // 蜘蛛（Push/PikPak 一类）会往 CWD 和 Context 目录写 cookie/缓存；给每个运行时
        // 一个固定工作目录，既不污染安装目录，也避免只读目录在 init 阶段直接失败。
        let (work, _spider_root) = match opts.work_dir.clone() {
            Some(dir) => {
                let spider = dir.join("spider");
                std::fs::create_dir_all(&spider).map_err(|e| {
                    JvmError::Io(std::io::Error::new(
                        e.kind(),
                        format!("创建宿主工作目录失败 {}：{e}", spider.display()),
                    ))
                })?;
                (dir, spider)
            }
            None => pick_work_dir(&dex_opts.cache_dir.join("work")).map_err(|e| {
                JvmError::Io(std::io::Error::new(
                    e.kind(),
                    format!(
                        "没有可写的宿主工作目录（候选起点 {}）：{e}",
                        dex_opts.cache_dir.join("work").display()
                    ),
                ))
            })?,
        };
        // 每个宿主独立 native/patch/tmp/spider：加固壳与原生桥都写固定文件名，
        // 共享目录会跨 JVM 互相覆盖/删除（详见 `host_work_dir` 注释）。
        // 创建失败时沿用共享目录（JVM 侧 `isolateHostDirs` 还会再兜底一次），
        // 不能让受限环境直接把整条 JVM 车道判死。
        let host_root = match host_work_dir(&work) {
            Ok(dir) => dir,
            Err(e) => {
                eprintln!("[jvm] 创建宿主独立工作目录失败，沿用共享目录（JVM 侧兜底）：{e}");
                work.clone()
            }
        };
        let spider_cache = host_root.join("spider");
        // 自动清理历史宿主在 work 目录累积的 native 库（.awenso*/.pvideo-load*）与内层载荷 jar。
        // 每宿主启动最多跑一次；规则/环境变量见 `crate::cleanup`。best-effort：任何失败都只提示
        // 一行，绝不阻断宿主启动。
        let prune = crate::cleanup::prune_work_dir(&work);
        if !prune.is_noop() {
            eprintln!(
                "[jvm-cleanup] {}：清理 {} 个文件 / {} B{}",
                work.display(),
                prune.removed_files,
                prune.removed_bytes,
                if prune.errors > 0 {
                    format!("；{} 个条目读取/删除失败已跳过", prune.errors)
                } else {
                    String::new()
                }
            );
        }
        args.insert(
            0,
            format!("-Dtvbox.spiderCacheDir={}", spider_cache.to_string_lossy()),
        );
        // 原生桥（加固壳）：载荷改写产物落 dex 缓存，桥工作目录独立；显式钉 unicorn2
        // 后端（dynarmic jar 不随包分发，缺类时桥会自己回退，但先钉住省一次异常探测）。
        args.insert(
            0,
            format!(
                "-Dtvbox.d2j.cache={}",
                work.join("runtime-dex").to_string_lossy()
            ),
        );
        // 壳内的 dalvik.system.BaseDexClassLoader 需要「自带 dex2jar」才能转换解密出来的裸 dex。
        if let Ok(java_rt) = rt.java_runtime() {
            if let Some(java) = java_rt.java.to_str() {
                args.insert(0, format!("-Dtvbox.d2j.java={java}"));
            }
        }
        let d2j: Vec<String> = rt
            .dex2jar_dir()
            .read_dir()
            .map(|it| {
                it.filter_map(|e| e.ok())
                    .map(|e| e.path())
                    .filter(|p| p.extension().map(|x| x == "jar").unwrap_or(false))
                    .map(|p| p.to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        if !d2j.is_empty() {
            args.insert(0, format!("-Dtvbox.d2j.cp={}", d2j.join(";")));
        }
        if shim_enabled {
            if let Some(classes) = shim_classes.as_deref() {
                args.insert(0, format!("-Dtvbox.shellShimClasses={classes}"));
            }
            // 告诉宿主：影子 DexNative 已接管，别再启 unidbg 桥（否则会继续装载加密 .so 并崩宿主）。
            args.insert(0, "-Dtvbox.shellShim.enabled=true".to_string());
            // 壳内层代码会 System.exit(0)（防调试/配置为空路径）；常驻宿主必须拦下来。
            args.insert(0, "-Dtvbox.blockExit=true".to_string());
            args.insert(0, "-Djava.security.manager=allow".to_string());
            if std::env::var("VBOX_SHELL_SHIM_DEBUG")
                .map(|v| v == "1")
                .unwrap_or(false)
            {
                args.insert(0, "-Dtvbox.shellShim.debug=true".to_string());
            }
        }
        // unidbg 通过 scijava nativelib 落地 native 库；受限环境下默认 java.io.tmpdir 不可写。
        let _ = std::fs::create_dir_all(host_root.join("tmp"));
        args.insert(
            0,
            format!(
                "-Djava.io.tmpdir={}",
                host_root.join("tmp").to_string_lossy()
            ),
        );
        args.insert(
            0,
            format!(
                "-Dtvbox.native.work={}",
                host_root.join("native").to_string_lossy()
            ),
        );
        // 加固壳 jar 内自带 ARM .so 时，SpiderHost 走「静态改写」路径（nativeJarOf →
        // prepareNativeBridge）；这条路径要求 tvbox.native.patch 指向可写目录，
        // 否则改写产物不生成、classpath 里没有覆盖目录 → 仍走原始 DexNative（加载 ARM .so 失败）。
        args.insert(
            0,
            format!(
                "-Dtvbox.native.patch={}",
                host_root.join("native-patch").to_string_lossy()
            ),
        );
        // 加固壳首次解密成功后：Java 侧（BaseDexClassLoader）把内层 jar 导出到
        // `<work>/inner-payload-*.jar`，Rust 侧 `harvest_payload()` 自动安装成
        // `payloads/<sha>/inner.jar`；此后同一只 jar 的宿主改走纯 Java shim / 可信载荷，不再重复解密。
        //
        // 已安装载荷存在时**不再导出**：每个宿主重新导出 4.9MB 既浪费启动时间，又会在 work
        // 目录堆积（实测 550 个文件 / 2.6GB，清理规则覆盖不到）。首轮仍导出一次供安装。
        let payload_installed = !jar_sha.is_empty()
            && crate::shell::resolve(&dex_opts.cache_dir, &jar_sha, None).is_some();
        let payload_out = if shim_enabled || payload_installed {
            None
        } else {
            let path = work.join(format!("inner-payload-{}.jar", payload_run_token()));
            let _ = std::fs::remove_file(&path);
            Some(path)
        };
        if let Some(out) = payload_out.as_ref() {
            args.insert(0, format!("-Dtvbox.payload.out={}", out.to_string_lossy()));
        }
        if let Some(trusted) = trusted_payload.as_ref() {
            args.insert(
                0,
                format!("-Dtvbox.payload.trusted={}", trusted.to_string_lossy()),
            );
        }
        // 模拟后端：默认 dynarmic（JIT，随包分发 unidbg-dynarmic.jar）；架包/平台不支持时桥内自动回退 Unicorn2。
        // 可用 `VBOX_NATIVE_BACKEND=unicorn2` 强制旧后端排查。
        let backend = std::env::var("VBOX_NATIVE_BACKEND")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "dynarmic".to_string());
        args.insert(0, format!("-Dtvbox.native.backend={backend}"));
        // 全局网络代理（系统 / 自定义）：由 vbox_core::net 同步的专用环境变量传入，
        // 转成 JVM 标准代理属性，让 jar 蜘蛛里的 HTTP 客户端也走代理。
        args.extend(proxy_jvm_args());
        if std::env::var("VBOX_JVM_DEBUG_CMD")
            .map(|v| v == "1")
            .unwrap_or(false)
        {
            eprintln!(
                "[jvm-debug] cwd={} java={} args={:?}",
                work.display(),
                rt.java_bin().display(),
                args
            );
        }
        let java = rt.java_runtime()?.java;
        let java_display = java.display().to_string();
        let mut command = Command::new(&java);
        crate::hide_console(&mut command);
        let mut child = command
            .args(&args)
            .current_dir(&work)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| {
                JvmError::Io(std::io::Error::new(
                    e.kind(),
                    format!("拉起 {} 失败（cwd={}）：{e}", java_display, work.display()),
                ))
            })?;
        // 挂进「随 App 一起死」的作业对象（必须在 take(stdin) 之前，句柄仍可用）。
        kill_job::adopt(&child);
        let stdin = child.stdin.take().ok_or_else(|| JvmError::Protocol {
            line: "stdin 未捕获".into(),
        })?;
        let stdout = child.stdout.take().ok_or_else(|| JvmError::Protocol {
            line: "stdout 未捕获".into(),
        })?;
        let stderr_pipe = child.stderr.take().ok_or_else(|| JvmError::Protocol {
            line: "stderr 未捕获".into(),
        })?;

        // 信封派发线程：宿主是 24 线程池，回信乱序；这里按 `id` 找到各自的等待者。
        // 顺序/串行假设一旦成立，多个站点就能共用同一个常驻宿主（冷启动只付一次）。
        let pending: Arc<Mutex<HashMap<String, Sender<Envelope>>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let pending_reader = Arc::clone(&pending);
        let dead = Arc::new(AtomicBool::new(false));
        let dead_reader = Arc::clone(&dead);
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(|l| l.ok()) {
                let Some(env) = crate::proto::parse_envelope(&line) else {
                    continue;
                };
                let Some(id) = env.id.clone() else { continue };
                let waiter = pending_reader
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&id);
                if let Some(tx) = waiter {
                    let _ = tx.send(env);
                }
            }
            // stdout 关闭 = 子进程退出：标记死亡并唤醒所有等待者（丢弃 sender → recv 立刻失败）。
            dead_reader.store(true, Ordering::SeqCst);
            pending_reader
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clear();
        });
        let stderr = Arc::new(Mutex::new(VecDeque::<String>::new()));
        let stderr_writer = Arc::clone(&stderr);
        // stderr 落盘（计划 §7 C 项）：蜘蛛的 `Log.e`、壳的调试输出都在 stderr，
        // 崩溃后只有 tail 不够定位；这里按「启动时刻 + jar 指纹」落一个文件，
        // 并只保留最近 20 个，避免长期使用把缓存目录撑爆。
        let log_dir = opts
            .dex
            .clone()
            .map(|d| d.cache_dir)
            .unwrap_or_else(crate::dex::DexOptions::default_cache)
            .join("logs");
        let log_path = prepare_host_log(&log_dir, &opts.jars);
        let log_writer = log_path.as_ref().and_then(|p| {
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(p)
                .ok()
                .map(|f| Arc::new(Mutex::new(f)))
        });
        std::thread::spawn(move || {
            use std::io::Write;
            for line in BufReader::new(stderr_pipe).lines().map_while(|l| l.ok()) {
                if let Some(file) = &log_writer {
                    let mut f = file.lock().unwrap();
                    let _ = writeln!(f, "{line}");
                    let _ = f.flush();
                }
                let mut buf = stderr_writer.lock().unwrap();
                if buf.len() >= 400 {
                    buf.pop_front();
                }
                buf.push_back(line);
            }
        });

        let host = HostProcess {
            child: Mutex::new(child),
            stdin: Mutex::new(stdin),
            pending,
            stderr,
            log_path,
            next_id: AtomicU64::new(1),
            dead,
            pp: AtomicU32::new(0),
            jar_sha,
            cache_dir: dex_opts.cache_dir.clone(),
            shim_enabled,
            payload_out,
        };
        host.handshake(opts.start_timeout)?;
        Ok(host)
    }

    /// `__ping__`：确认 `setupEnv` 完成（类加载器等已就绪）。
    pub fn handshake(&self, timeout: Duration) -> Result<()> {
        let id = self.next_id_string();
        let req = serde_json::json!({"id": id, "className": "", "method": "__ping__", "args": []});
        let env = self.request(&id, &req.to_string(), timeout)?;
        if !env.ok {
            return Err(JvmError::Protocol {
                line: format!("__ping__ 失败：{}", env.data),
            });
        }
        if let Some(pp) = env.pp {
            self.pp.store(u32::from(pp), Ordering::Relaxed);
        }
        Ok(())
    }

    /// 预热：加载蜘蛛类并预建实例（`args[0]` = ext）。
    pub fn warm(&self, class: &str, ext: &str, timeout: Duration) -> Result<()> {
        let id = self.next_id_string();
        let req =
            serde_json::json!({"id": id, "className": class, "method": "__warm__", "args": [ext]});
        let env = self.request(&id, &req.to_string(), timeout)?;
        if !env.ok {
            return Err(JvmError::Spider {
                code: env
                    .err
                    .as_ref()
                    .map(|e| e.code.clone())
                    .unwrap_or_else(|| "spider_threw".into()),
                detail: env.data,
            });
        }
        Ok(())
    }

    /// 一次调用。`&self`：同一个宿主可以并发服务多个站点（信封按 id 派发）。
    pub fn call(&self, call: &Call, timeout: Duration) -> Result<Reply> {
        let started = Instant::now();
        let id = self.next_id_string();
        let req = serde_json::json!({
            "id": id,
            "className": call.class,
            "method": call.method,
            "args": call.args,
        });
        let env = match self.request(&id, &req.to_string(), timeout) {
            Ok(env) => env,
            Err(err) => {
                crate::telemetry::note_outcome(&self.jar_sha, false, None, &[]);
                return Err(err);
            }
        };
        let elapsed = started.elapsed();
        if let Some(pp) = env.pp {
            self.pp.store(u32::from(pp), Ordering::Relaxed);
        }
        let code = env.err.as_ref().map(|e| e.code.clone());
        // 兼容性结果在这里统一落账：CLI 与 vbox_core 都走 `call`，不会漏记降级/缺口。
        crate::telemetry::note_outcome(&self.jar_sha, env.ok, code.as_deref(), &env.missing);
        Ok(Reply {
            ok: env.ok,
            data: env.data,
            pp: env.pp,
            elapsed,
            code,
            missing: env.missing,
        })
    }

    pub fn pp(&self) -> Option<u16> {
        match self.pp.load(Ordering::Relaxed) {
            0 => None,
            port => Some(port as u16),
        }
    }

    /// 这只宿主的 jar 内容 sha256（空 = 启动时取不到）。
    pub fn jar_sha(&self) -> &str {
        &self.jar_sha
    }

    pub fn is_dead(&self) -> bool {
        self.dead.load(Ordering::SeqCst)
    }

    /// 本次宿主的 stderr 落盘路径（诊断用）。
    pub fn log_path(&self) -> Option<&Path> {
        self.log_path.as_deref()
    }

    /// 加固壳首次解密成功后，把 Java 侧导出的内层载荷自动安装成 payload。
    ///
    /// 返回安装后的 `payloads/<jar sha>/inner.jar` 路径；没有可导出产物（非壳 / 已启用 shim /
    /// 还没解密）时返回 `None`。只在走原生桥（`shim_enabled == false`）的宿主上生效。
    pub fn harvest_payload(&self) -> Option<PathBuf> {
        if self.shim_enabled || self.jar_sha.is_empty() {
            return None;
        }
        // 同 jar 已有载荷时不再重复拷贝（载荷内容按 jar sha 命名，稳定复用），
        // 但本次宿主导出的临时载荷仍要删掉：加固壳每个宿主进程都会重新解密并写一份
        // `inner-payload-*.jar`（约 4.9MB），不清理会无限累积（曾攒到 1.2GB）。
        if crate::shell::resolve(&self.cache_dir, &self.jar_sha, None).is_some() {
            if let Some(out) = self.payload_out.as_ref() {
                let _ = std::fs::remove_file(out);
            }
            return None;
        }
        let src = self.payload_out.clone()?;
        let meta = match std::fs::metadata(&src) {
            Ok(meta) => meta,
            Err(_) => return None,
        };
        if !meta.is_file() || meta.len() < 1024 {
            // 空文件/半截文件（导出失败）同样不留垃圾。
            let _ = std::fs::remove_file(&src);
            return None;
        }
        match crate::shell::install_payload(&self.cache_dir, &self.jar_sha, &src) {
            Ok(inner) => {
                // 已装进 payloads/<sha>/inner.jar，宿主专属导出文件不再需要。
                let _ = std::fs::remove_file(&src);
                if crate::shell::payload_needs_native(&inner) {
                    eprintln!(
                        "[payload] 已自动安装内层载荷（{} B）→ {}；载荷含 native 库，后续仍走原生桥",
                        meta.len(),
                        inner.display()
                    );
                } else {
                    eprintln!(
                        "[payload] 已自动安装内层载荷（{} B）→ {}；下次进源走纯 Java shim",
                        meta.len(),
                        inner.display()
                    );
                }
                Some(inner)
            }
            Err(err) => {
                eprintln!("[payload] 自动安装载荷失败: {err}");
                let _ = std::fs::remove_file(&src);
                None
            }
        }
    }

    /// 最近 N 行 stderr（诊断用）。
    pub fn stderr_tail(&self, n: usize) -> Vec<String> {
        let buf = self.stderr.lock().unwrap();
        buf.iter().rev().take(n).rev().cloned().collect()
    }

    fn next_id_string(&self) -> String {
        self.next_id.fetch_add(1, Ordering::Relaxed).to_string()
    }

    /// 发一行请求，等 `id` 匹配的信封。并发安全：每个请求各自注册一个回信通道，
    /// 读线程按 `id` 派发（宿主是线程池，回信顺序与请求顺序无关）。
    fn request(&self, id: &str, line: &str, timeout: Duration) -> Result<Envelope> {
        if self.is_dead() {
            return Err(JvmError::Protocol {
                line: "宿主已标记死亡".into(),
            });
        }
        let (tx, rx) = mpsc::channel();
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id.to_string(), tx);
        let written = {
            let mut stdin = self.stdin.lock().unwrap_or_else(|e| e.into_inner());
            writeln!(stdin, "{line}").and_then(|_| stdin.flush())
        };
        if let Err(err) = written {
            self.pending
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(id);
            self.dead.store(true, Ordering::SeqCst);
            return Err(JvmError::Exit {
                code: -1,
                stderr: format!("stdin 写入失败：{err}"),
            });
        }
        let deadline = Instant::now() + timeout;
        let env = loop {
            let now = Instant::now();
            if now >= deadline {
                break None;
            }
            match rx.recv_timeout(deadline - now) {
                Ok(env) => break Some(env),
                Err(RecvTimeoutError::Timeout) => break None,
                Err(RecvTimeoutError::Disconnected) => {
                    // 读线程退出（stdout 关闭）或宿主死亡：不再等，按退出处理。
                    self.pending
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .remove(id);
                    let status = self
                        .child
                        .lock()
                        .ok()
                        .and_then(|mut c| c.try_wait().ok().flatten())
                        .and_then(|s| s.code());
                    return Err(JvmError::Exit {
                        code: status.unwrap_or(-1),
                        stderr: self.stderr_tail(20).join("\n"),
                    });
                }
            }
        };
        // 无论成功/超时都要摘掉注册表项：超时后迟到的回信由读线程直接丢弃。
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(id);
        match env {
            Some(env) => Ok(env),
            // 超时：不在这里判死宿主 —— 共享宿主上别的站点可能正正常常。
            // 是否淘汰由调用方按错误类型决定（超时/退出会走 evict + 重试）。
            None => Err(JvmError::Timeout {
                ms: timeout.as_millis() as u64,
                stderr: self.stderr_tail(20).join("\n"),
            }),
        }
    }

    /// 让宿主退出（可重复调用；`self` 仍保留，供池化句柄使用）。
    pub fn quit(&self, grace: Duration) {
        self.dead.store(true, Ordering::SeqCst);
        // 已经退出的进程不用再写 quit；`try_wait` 出错时按「还在跑」处理。
        let running = self
            .child
            .lock()
            .ok()
            .and_then(|mut child| child.try_wait().ok().flatten())
            .is_none();
        if running {
            if let Ok(mut stdin) = self.stdin.lock() {
                let _ = stdin.write_all(b"quit\n");
                let _ = stdin.flush();
            }
        }
        let deadline = Instant::now() + grace;
        loop {
            let exited = self
                .child
                .lock()
                .ok()
                .and_then(|mut child| child.try_wait().ok().flatten())
                .is_some();
            if exited {
                return;
            }
            if Instant::now() >= deadline {
                if let Ok(mut child) = self.child.lock() {
                    let _ = child.kill();
                    let _ = child.wait();
                }
                return;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
    }

    pub fn shutdown(self, grace: Duration) {
        self.quit(grace);
    }
}

impl Drop for HostProcess {
    fn drop(&mut self) {
        // 无论 dead 标记如何（stdin 写失败/读线程 EOF 都会置位），都要确保子进程被回收，
        // 否则池里淘汰的宿主可能留下一个孤儿 JVM。
        if let Ok(mut child) = self.child.lock() {
            if child.try_wait().ok().flatten().is_none() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::Runtime;

    fn ext_of(class: &str) -> String {
        format!("{{\"class\":\"{class}\"}}")
    }

    /// 真实样本的 ext：部分壳（如 aowu 配置中心）要求 ext 是 JSON 对象 `{}`。
    fn sample_ext() -> String {
        std::env::var("VBOX_JVM_SAMPLE_EXT").unwrap_or_else(|_| ext_of(""))
    }

    /// 需要真实运行时 + 真实 jar；用环境变量给样本，缺就跳过。
    #[test]
    fn serve_home_content_against_sample_jar() {
        let Ok(jar) = std::env::var("VBOX_JVM_SAMPLE_JAR") else {
            eprintln!("跳过：未设置 VBOX_JVM_SAMPLE_JAR");
            return;
        };
        let Ok(class) = std::env::var("VBOX_JVM_SAMPLE_CLASS") else {
            eprintln!("跳过：未设置 VBOX_JVM_SAMPLE_CLASS");
            return;
        };
        let Some(rt) = Runtime::locate() else {
            eprintln!("跳过：没有找到 JVM 运行时");
            return;
        };
        let opts = HostOptions::new(vec![PathBuf::from(jar)]).with_timeout(Duration::from_secs(20));
        let host = HostProcess::spawn(&rt, &opts).expect("拉起宿主失败");
        let reply = host
            .call(
                &Call::home_content(class, &sample_ext()),
                Duration::from_secs(20),
            )
            .expect("调用失败");
        assert!(
            reply.ok,
            "homeContent 失败：{}；stderr：{:?}",
            reply.data,
            host.stderr_tail(10)
        );
        assert!(reply.data_json().is_ok(), "返回不是 JSON：{}", reply.data);
        host.shutdown(Duration::from_secs(5));
    }

    /// 同一个宿主并发服务多个站点：回信乱序也必须按 id 各归各位（一个 jar 一个宿主的并发前提）。
    #[test]
    fn serve_handles_concurrent_calls() {
        let Ok(jar) = std::env::var("VBOX_JVM_SAMPLE_JAR") else {
            eprintln!("跳过：未设置 VBOX_JVM_SAMPLE_JAR");
            return;
        };
        let Ok(class) = std::env::var("VBOX_JVM_SAMPLE_CLASS") else {
            eprintln!("跳过：未设置 VBOX_JVM_SAMPLE_CLASS");
            return;
        };
        let Some(rt) = Runtime::locate() else {
            eprintln!("跳过：没有找到 JVM 运行时");
            return;
        };
        let opts = HostOptions::new(vec![PathBuf::from(jar)]).with_timeout(Duration::from_secs(30));
        let host = Arc::new(HostProcess::spawn(&rt, &opts).expect("拉起宿主失败"));
        let mut handles = Vec::new();
        for _ in 0..6 {
            let h = Arc::clone(&host);
            let class = class.clone();
            let ext = sample_ext();
            handles.push(std::thread::spawn(move || {
                h.call(&Call::home_content(class, &ext), Duration::from_secs(30))
                    .map(|r| r.ok)
            }));
        }
        for handle in handles {
            let ok = handle
                .join()
                .expect("并发线程 panic")
                .expect("并发调用失败");
            assert!(ok, "并发 homeContent 返回失败");
        }
        host.quit(Duration::from_secs(5));
    }
}

impl crate::pool::HostItem for HostProcess {
    fn is_dead(&self) -> bool {
        HostProcess::is_dead(self)
    }

    fn shutdown(&self) {
        self.quit(Duration::from_secs(2));
    }
}

/// 为一次宿主启动准备 stderr 日志文件：`<dir>/host-<epoch_ms>-<jar sha 前 8 位>.log`。
///
/// 同时做保留策略：只看 `host-*.log`，按文件名（含时间戳）排序后删掉最旧的，
/// 只留 `KEEP_HOST_LOGS` 个。目录建不出来就返回 `None`（日志落盘是诊断增强，
/// 不能在沙箱/只读环境下把宿主拖死）。
fn prepare_host_log(dir: &Path, jars: &[PathBuf]) -> Option<PathBuf> {
    const KEEP_HOST_LOGS: usize = 20;
    std::fs::create_dir_all(dir).ok()?;
    let sha = jars
        .first()
        .and_then(|j| crate::dex::sha256_file(j).ok())
        .unwrap_or_default();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let short = sha.chars().take(8).collect::<String>();
    let path = dir.join(format!("host-{stamp}-{short}.log"));
    if let Ok(rd) = std::fs::read_dir(dir) {
        let mut logs: Vec<PathBuf> = rd
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| n.starts_with("host-") && n.ends_with(".log"))
                    .unwrap_or(false)
            })
            .collect();
        logs.sort();
        while logs.len() >= KEEP_HOST_LOGS {
            let oldest = logs.remove(0);
            let _ = std::fs::remove_file(oldest);
        }
    }
    Some(path)
}
