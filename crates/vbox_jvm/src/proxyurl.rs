//! 「Go 兼容服务」：桌面替代 jar 内 Go 管理器（GoManager / MyProxy）提供的 proxyurl 代理端口。
//!
//! 背景：aowu 这类加固种 jar 的载荷里，`com.github.catvod.spider.Proxy.getProxyUrlDo(url)`
//! 会返回 `http://127.0.0.1:2626/proxyurl/<token>`；Android 上由载荷自带的 Go 管理器负责把
//! token 还原成真实 CDN 地址并回源（它还会处理弹幕/网盘等路由）。桌面没有可执行的 Go 运行时
//! （Go 库是 32 位 ARM ELF，unidbg 也带不动 Go runtime），所以这里在 Rust 进程内起一个最小
//! HTTP 服务，把「URL-safe base64 的原始地址」直接 302 给播放器 —— 播放器跟随重定向后
//! Range/分片全部由 CDN 处理，不必在本地做流代理。
//!
//! 与 Java 侧的约定（见 `stubs-src/com/github/catvod/spider/Proxy.java`）：
//! - 端口：宿主 JVM 由 `HostProcess::spawn` 注入 `-Dtvbox.proxyurl.port=<port>`；
//! - token：`Base64.getUrlEncoder().withoutPadding()` 编码的 URL 字节；
//! - 路由：`GET|HEAD /proxyurl/<token>` → `302 Location: <url>`；
//! - 另外提供 `GET /healthz` 便于设置页展示与排查。
//!
//! 开关 / 端口：
//! - `VBOX_PROXYURL_SERVICE=1|true|on` 开启（默认关闭，避免与载荷自带的 2626 MyProxy 抢端口）；
//! - `VBOX_PROXYURL_PORT` 指定端口（默认 2626，与 Android 一致）；
//! - 端口被占用（比如载荷自己的 MyProxy 已先绑定）时自动退到系统分配的临时端口，
//!   仍通过同一个全局服务对当前进程内所有宿主生效。
//!
//! 生命周期：服务线程随「启用了 JVM 车道的进程」存活；Tauri 应用与 CLI/探针都复用本模块，
//! 因此 probe 里的 play 探测、应用内播放器拿到的 proxyurl 都由同一服务应答。

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use base64::Engine as _;
use serde::Serialize;

/// 默认端口：与 Android 侧 `com.github.catvod.spider.Proxy` 使用的 2626 保持一致。
const DEFAULT_PORT: u16 = 2626;
/// 单次请求最多读多少头字节（正常 GET 几百字节内）。
const MAX_HEAD: usize = 8 * 1024;

/// 设置页 / 诊断用的服务状态快照。
#[derive(Debug, Clone, Serialize)]
pub struct ProxyUrlStatus {
    /// 用户是否启用（`VBOX_PROXYURL_SERVICE` / 设置页开关）。
    pub enabled: bool,
    /// 服务线程当前是否在监听。
    pub running: bool,
    /// 实际监听端口（未运行时为 None）。
    pub port: Option<u16>,
    /// 已处理的 proxyurl 请求数。
    pub requests: u64,
    /// 最近一次 302 的目标地址（便于确认 token 解出来的 URL）。
    pub last_target: Option<String>,
    /// 最近一次启动失败 / 请求异常（便于排查）。
    pub last_error: Option<String>,
    /// 服务已运行秒数。
    pub uptime_secs: u64,
}

struct Running {
    port: u16,
    stop: Arc<AtomicBool>,
    requests: Arc<AtomicU64>,
    last_target: Arc<Mutex<Option<String>>>,
    last_error: Arc<Mutex<Option<String>>>,
    started: Instant,
    join: Option<JoinHandle<()>>,
}

struct State {
    enabled: bool,
    default_port: u16,
    running: Option<Running>,
}

fn state() -> &'static Mutex<State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(|| {
        Mutex::new(State {
            enabled: env_enabled(),
            default_port: env_port(),
            running: None,
        })
    })
}

fn env_enabled() -> bool {
    match std::env::var("VBOX_PROXYURL_SERVICE") {
        Ok(v) => !matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "0" | "false" | "off" | "no"
        ),
        Err(_) => false,
    }
}

fn env_port() -> u16 {
    std::env::var("VBOX_PROXYURL_PORT")
        .ok()
        .and_then(|v| v.trim().parse::<u16>().ok())
        .filter(|p| *p >= 1024)
        .unwrap_or(DEFAULT_PORT)
}

/// 服务是否启用（设置页开关会经 `set_enabled` 覆盖环境变量）。
pub fn is_enabled() -> bool {
    state().lock().map(|s| s.enabled).unwrap_or(false)
}

/// 默认监听端口（设置页可改；`VBOX_PROXYURL_PORT` 优先）。
pub fn default_port() -> u16 {
    state().lock().map(|s| s.default_port).unwrap_or(DEFAULT_PORT)
}

/// 打开 / 关闭服务（设置页「安装 / 卸载」按钮）。开启时立即尝试监听默认端口。
pub fn set_enabled(enabled: bool) {
    if let Ok(mut guard) = state().lock() {
        guard.enabled = enabled;
        if !enabled {
            stop_locked(&mut guard);
        } else {
            let port = guard.default_port;
            let _ = ensure_with(&mut guard, port);
        }
    }
}

/// 修改默认端口：启用状态下会重启服务（旧端口释放，新端口生效）。
pub fn set_default_port(port: u16) {
    let port = port.clamp(1024, u16::MAX);
    if let Ok(mut guard) = state().lock() {
        guard.default_port = port;
        if guard.enabled {
            stop_locked(&mut guard);
            let _ = ensure_with(&mut guard, port);
        }
    }
}

/// 确保服务在监听：已在监听且端口一致则直接复用；调用方拿返回值注入 JVM。
///
/// 返回实际端口；服务被禁用或启动失败时返回 None（宿主仍按旧逻辑工作，只是 proxyurl
/// 地址会 404 —— 与没有 Go 管理器时的行为一致）。
pub fn ensure(port: u16) -> Option<u16> {
    let mut guard = state().lock().ok()?;
    if !guard.enabled {
        return None;
    }
    ensure_with(&mut guard, port).ok()
}

fn ensure_with(guard: &mut State, port: u16) -> Result<u16, String> {
    if let Some(running) = guard.running.as_ref() {
        // 端口一致且线程还活着：直接复用。
        if running.port == port || port == 0 {
            if let Some(join) = running.join.as_ref() {
                if !join.is_finished() {
                    return Ok(running.port);
                }
            }
        }
    }
    stop_locked(guard);
    match start_locked(guard, port) {
        Ok(p) => Ok(p),
        Err(first) => {
            // 端口被占（常见：载荷自己的 MyProxy 已绑定 2626）→ 退到临时端口。
            if port != 0 {
                match start_locked(guard, 0) {
                    Ok(p) => {
                        if let Some(running) = guard.running.as_ref() {
                            set_last_error(
                                running,
                                format!("端口 {port} 被占用，已改用 127.0.0.1:{p}（{first}）"),
                            );
                        }
                        eprintln!("[proxyurl] 端口 {port} 被占用，已改用 127.0.0.1:{p}");
                        Ok(p)
                    }
                    Err(second) => Err(second),
                }
            } else {
                Err(first)
            }
        }
    }
}

fn start_locked(guard: &mut State, port: u16) -> Result<u16, String> {
    let listener = TcpListener::bind(("127.0.0.1", port))
        .map_err(|e| format!("监听 127.0.0.1:{port} 失败：{e}"))?;
    let _ = listener.set_nonblocking(true);
    let actual = listener
        .local_addr()
        .map_err(|e| format!("读取本地端口失败：{e}"))?
        .port();
    let stop = Arc::new(AtomicBool::new(false));
    let requests = Arc::new(AtomicU64::new(0));
    let last_target = Arc::new(Mutex::new(None));
    let last_error = Arc::new(Mutex::new(None));
    let started = Instant::now();

    let accept_stop = Arc::clone(&stop);
    let accept_requests = Arc::clone(&requests);
    let accept_target = Arc::clone(&last_target);
    let accept_error = Arc::clone(&last_error);
    let join = thread::Builder::new()
        .name("vbox-proxyurl".into())
        .spawn(move || {
            accept_loop(
                listener,
                accept_stop,
                accept_requests,
                accept_target,
                accept_error,
            )
        })
        .map_err(|e| format!("启动 proxyurl 服务线程失败：{e}"))?;

    guard.running = Some(Running {
        port: actual,
        stop,
        requests,
        last_target,
        last_error,
        started,
        join: Some(join),
    });
    eprintln!("[proxyurl] 桌面 Go 兼容服务已监听 127.0.0.1:{actual}（/proxyurl/<base64url> → 302 CDN；/healthz）");
    Ok(actual)
}

fn stop_locked(guard: &mut State) {
    if let Some(mut running) = guard.running.take() {
        running.stop.store(true, Ordering::Relaxed);
        if let Some(join) = running.join.take() {
            let _ = join.join();
        }
        eprintln!("[proxyurl] 服务已停止（端口 {}）", running.port);
    }
}

/// 停止服务（设置页「卸载 / 关闭」按钮；服务线程退出后端口释放）。
pub fn stop() {
    if let Ok(mut guard) = state().lock() {
        stop_locked(&mut guard);
    }
}

/// 当前状态（设置页轮询）。
pub fn status() -> ProxyUrlStatus {
    match state().lock() {
        Ok(guard) => {
            let enabled = guard.enabled;
            match guard.running.as_ref() {
                Some(running) => ProxyUrlStatus {
                    enabled,
                    running: !running.stop.load(Ordering::Relaxed),
                    port: Some(running.port),
                    requests: running.requests.load(Ordering::Relaxed),
                    last_target: running.last_target.lock().ok().and_then(|g| g.clone()),
                    last_error: running.last_error.lock().ok().and_then(|g| g.clone()),
                    uptime_secs: running.started.elapsed().as_secs(),
                },
                None => ProxyUrlStatus {
                    enabled,
                    running: false,
                    port: None,
                    requests: 0,
                    last_target: None,
                    last_error: None,
                    uptime_secs: 0,
                },
            }
        }
        Err(_) => ProxyUrlStatus {
            enabled: false,
            running: false,
            port: None,
            requests: 0,
            last_target: None,
            last_error: Some("服务状态锁不可用".into()),
            uptime_secs: 0,
        },
    }
}

fn set_last_error(running: &Running, msg: String) {
    if let Ok(mut guard) = running.last_error.lock() {
        *guard = Some(msg);
    }
}

/// 把真实地址编码成 proxyurl token（URL-safe base64、无 padding；与 Java 侧一致）。
pub fn encode_target(url: &str) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(url.as_bytes())
}

/// 把 proxyurl token 还原成地址；非法 base64 / 非 http(s) 返回 None。
pub fn decode_target(token: &str) -> Option<String> {
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(token.as_bytes())
        .ok()?;
    let url = String::from_utf8(bytes).ok()?;
    let lower = url.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        Some(url)
    } else {
        None
    }
}

fn accept_loop(
    listener: TcpListener,
    stop: Arc<AtomicBool>,
    requests: Arc<AtomicU64>,
    last_target: Arc<Mutex<Option<String>>>,
    last_error: Arc<Mutex<Option<String>>>,
) {
    while !stop.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((stream, _)) => {
                let requests = Arc::clone(&requests);
                let last_target = Arc::clone(&last_target);
                let last_error = Arc::clone(&last_error);
                let _ = thread::Builder::new()
                    .name("vbox-proxyurl-conn".into())
                    .spawn(move || handle_conn(stream, requests, last_target, last_error));
            }
            Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(40));
            }
            Err(e) => {
                if let Ok(mut guard) = last_error.lock() {
                    *guard = Some(format!("accept 失败：{e}"));
                }
                thread::sleep(Duration::from_millis(200));
            }
        }
    }
}

fn handle_conn(
    mut stream: TcpStream,
    requests: Arc<AtomicU64>,
    last_target: Arc<Mutex<Option<String>>>,
    last_error: Arc<Mutex<Option<String>>>,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let head = match read_head(&mut stream) {
        Ok(head) => head,
        Err(e) => {
            if let Ok(mut guard) = last_error.lock() {
                *guard = Some(format!("读取请求失败：{e}"));
            }
            return;
        }
    };
    let mut lines = head.lines();
    let request_line = lines.next().unwrap_or("");
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("/");
    let path = target.split('?').next().unwrap_or(target);

    // 诊断：`VBOX_PROXYURL_TRACE=1` 时把每个请求打到 stderr，便于确认载荷是否真的来
    // 注册/查询 token（例如 GoManager 的 register 请求），以及 token 的实际形态。
    if std::env::var_os("VBOX_PROXYURL_TRACE").is_some() {
        eprintln!("[proxyurl] 请求 {} {}", method, target);
        for line in head.lines().skip(1) {
            if line.is_empty() {
                break;
            }
            eprintln!("[proxyurl]   {line}");
        }
    }

    if method == "OPTIONS" {
        let _ = write_response(&mut stream, 204, "No Content", &[], b"");
        return;
    }
    if path == "/healthz" {
        let body = format!(
            "{{\"ok\":true,\"service\":\"vbox-proxyurl\",\"requests\":{}}}",
            requests.load(Ordering::Relaxed)
        );
        let _ = write_response(
            &mut stream,
            200,
            "OK",
            &[("Content-Type", "application/json; charset=utf-8")],
            body.as_bytes(),
        );
        return;
    }
    // GoManager 控制端点：载荷会用 okhttp 调 `/stop`（播放结束后请求关闭代理会话）。
    // 桌面实现没有需要停止的 Go 作业，回 200 让调用方安静通过；`/start` 同理
    // （不同站点的协议版本会先 start 再 /proxyurl，缺了会看到 404 / 重试噪音）。
    if path == "/stop" || path == "/start" {
        let _ = write_response(
            &mut stream,
            200,
            "OK",
            &[("Content-Type", "application/json; charset=utf-8")],
            b"{\"ok\":true}",
        );
        return;
    }

    if let Some(token) = path.strip_prefix("/proxyurl/") {
        match decode_target(token) {
            Some(url) => {
                requests.fetch_add(1, Ordering::Relaxed);
                if let Ok(mut guard) = last_target.lock() {
                    *guard = Some(url.clone());
                }
                let headers = [
                    ("Location", url.as_str()),
                    ("Cache-Control", "no-store"),
                    ("Access-Control-Allow-Origin", "*"),
                ];
                let _ = write_response(&mut stream, 302, "Found", &headers, b"");
            }
            None => {
                let _ = write_response(
                    &mut stream,
                    404,
                    "Not Found",
                    &[("Content-Type", "text/plain; charset=utf-8")],
                    "unknown proxyurl token".as_bytes(),
                );
            }
        }
        return;
    }
    let _ = write_response(
        &mut stream,
        404,
        "Not Found",
        &[("Content-Type", "text/plain; charset=utf-8")],
        "not found".as_bytes(),
    );
}

fn read_head(stream: &mut TcpStream) -> std::io::Result<String> {
    let mut buf = Vec::with_capacity(512);
    let mut chunk = [0u8; 512];
    loop {
        if buf.len() > MAX_HEAD {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "请求头过长",
            ));
        }
        let n = stream.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        if buf.windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
    }
    String::from_utf8(buf)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()))
}

fn write_response(
    stream: &mut TcpStream,
    code: u16,
    reason: &str,
    headers: &[(&str, &str)],
    body: &[u8],
) -> std::io::Result<()> {
    let mut out = format!("HTTP/1.1 {code} {reason}\r\n");
    for (name, value) in headers {
        out.push_str(&format!("{name}: {value}\r\n"));
    }
    out.push_str(&format!(
        "Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    ));
    stream.write_all(out.as_bytes())?;
    if !body.is_empty() {
        stream.write_all(body)?;
    }
    let _ = stream.flush();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_and_decodes_targets() {
        let url = "https://v26-l.bdxiguavod.com/media-video-hvc1/?a=32&ch=1&sign=a+b/c==";
        let token = encode_target(url);
        assert!(!token.contains('='));
        assert_eq!(decode_target(&token).as_deref(), Some(url));
        assert!(decode_target("not-base64!!").is_none());
        // 非 http(s) 的载荷拒绝
        let bad = encode_target("file:///etc/passwd");
        assert!(decode_target(&bad).is_none());
    }

    #[test]
    fn service_answers_proxyurl_with_302() {
        set_enabled(true);
        let port = ensure(0).expect("服务应能监听临时端口");
        assert!(port > 0);
        let token = encode_target("https://example.com/video.m3u8");
        let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("连接服务");
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        write!(
            stream,
            "GET /proxyurl/{token} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        let mut response = String::new();
        let _ = stream.read_to_string(&mut response);
        assert!(
            response.contains("302 Found"),
            "应返回 302，实际：{response}"
        );
        assert!(
            response.contains("Location: https://example.com/video.m3u8"),
            "应带上原始地址，实际：{response}"
        );
        let status = status();
        assert!(status.running);
        assert!(status.requests >= 1);
        stop();
    }
}
