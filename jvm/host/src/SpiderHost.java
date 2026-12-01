import java.io.BufferedReader;
import java.io.File;
import java.io.InputStreamReader;
import java.io.PrintStream;
import java.lang.reflect.Method;
import java.net.URL;
import java.net.URLClassLoader;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.List;
import java.util.LinkedHashMap;

/**
 * 桌面版 Spider 运行器 —— 等效 DexClassLoader 的宿主侧。
 * 用法:
 *   一次性: SpiderHost <spiderJar>[;<jar2>...] <className> <method> [args...]
 *   常驻:   SpiderHost --serve <spiderJar>[;<jar2>...]
 * 结果 JSON 打到 stdout；错误/日志走 stderr。
 *
 * 常驻(--serve)协议（进程池复用核心）：环境只初始化一次（URLClassLoader + Init/App 单例），
 *   然后循环从 stdin 读 JSON 行请求：
 *     {"id": "...", "className": "com.github.catvod.spider.Xxx", "method": "homeContent", "args": ["ext", ...]}
 *   每请求 new 一个蜘蛛实例（复用 JVM、不复用实例，避免跨请求状态串扰），
 *   结果以**单行 JSON 信封**写 stdout 并 flush：
 *     {"id":"...", "ok":true|false, "data":"结果JSON字符串"}
 *   data 经 Gson 序列化（内嵌 \n 被转义为 \\n），物理单行，行协议不被结果内容打穿。
 *   读到 EOF 或 "quit" 行退出。
 */
public class SpiderHost {

  /** 宿主代理实际绑定端口（ensureHostProxy 后生效；信封 `pp` 字段上报给宿主） */
  private static int hostProxyPort = -1;

  /** 桌面回环中继已监听的端口（见 ensureLoopbackRelay） */
  private static final java.util.List<Integer> loopbackRelayPorts = new java.util.ArrayList<Integer>();

  /**
   * 存活蜘蛛实例登记表（桌面版 `jarLoader` 的等价物之一）。
   *
   * <p>安卓侧 `/proxy?do=<siteKey>` 的 type3 路由是三步：`spider.proxy()` → `jarLoader.proxyInvoke()`
   * （反射 jar 内 `com.github.catvod.spider.Proxy.proxy(Map)`）→ `proxyDirect()`。壳 jar 里第一步
   * 与第二步都落到壳 native（awdm `DexNative.proxyInvoke`），桌面 unidbg 下实测**返回 null**
   * （见 docs/… 与 host-proxy 日志）。但真实蜘蛛类就在本 JVM 里：壳的守卫链
   * `DexNative.getSpider` 已按需加载过它，而 AowuShinidie 之类的包装类把它放在
   * `l1lIl1l1IlIlIl1l1I` 字段。于是这里保留一份**弱语义登记**（按创建顺序，超过容量丢最早），
   * 供 `siteProxy` 反查「哪个实例内层蜘蛛类名 == do 值」，再调用它的静态 `proxy(Map)` ——
   * 与安卓 native 的最终效果一致（同一份真实 spider 字节码，同参数）。
   */
  private static final java.util.List<Object> LIVE_SPIDERS = new java.util.concurrent.CopyOnWriteArrayList<Object>();

  /** 登记表容量（站点数上限的宽松倍数；超限丢最早，避免常驻进程长期积累）。 */
  private static final int LIVE_SPIDERS_MAX = 512;

  /**
   * （jar 自解链前置，勿删）：**启动即拉起 JVM 内宿主代理**。
   *   背景：jar 里的 `com.github.catvod.spider.Proxy.a()` 自己探 9978~9999 的 `/proxy?do=ck`
   *   （桌面端已应答 ok）来决定播放地址端口——它**不会**经 `Class.forName("com.github.catvod.Proxy")`
   *   触发本 JVM 宿主代理（`com.github.catvod.Proxy.ensure()`）启动 ⇒ 宿主代理端口（-Dtvbox.proxy.port）
   *   无人监听，播放器打 `/proxy/<port>` 必 ECONNREFUSED（1.20.0 第三出实测）。
   *   反射调一次 getPort() 即完成 ensure()（绑 -Dtvbox.proxy.port，失败退化临时端口），与旧行为兼容。
   *   端口经信封 `pp` 上报：多 JVM 并存时，宿主把播放地址改写到**真正服务过调用的这一只**，
   *     `Pan.proxy` 的 shareid/BDCLND 状态就在它内存里（实测 19973 被无状态 JVM 占有的错位）。
   */
  private static void ensureHostProxy() {
    try {
      Object p = Class.forName("com.github.catvod.Proxy").getMethod("getPort").invoke(null);
      if (p instanceof Number) hostProxyPort = ((Number) p).intValue();
    } catch (Throwable t) {
      System.err.println("[host-proxy] 预启动失败: " + t);
    }
  }

  /**
   * （实测修复，勿删）：把**蜘蛛 jar 的类加载器**绑定给宿主代理。
   *   预启动发生在 setupEnv 之前（栈上只有应用加载器），captureCallerLoader 捕获不到
   *   jar 加载器且只捕获一次 ⇒ dispatch 反射 `com.github.catvod.spider.Proxy` 时
   *   `ClassNotFoundException` → `/proxy/<port>` 全部 500。
   *   必须在 setupEnv 之后调用本方法（serve 与一次性两条路都调）。
   */
  private static void bindHostProxyLoader(ClassLoader cl) {
    try {
      Class.forName("com.github.catvod.Proxy").getMethod("bindLoader", ClassLoader.class).invoke(null, cl);
    } catch (Throwable t) {
      System.err.println("[host-proxy] 绑定类加载器失败: " + t);
    }
  }

  /**
   * 桌面回环中继：拦截 jar 内嵌的 `http://127.0.0.1:2525/...` 本地服务地址。
   *
   * 背景（aowu v8 实测）：Xxxg 等源的详情/播放会把媒体地址交给 jar 自带的 **Go 服务**
   * （`.pvideo-load-*`，16.8MB Go 运行时 + quic-go），桌面 unidbg 无法执行 Go 运行时
   * （见 NativeBridge.payloadLoad 的 Go 跳过），于是 2525 无人监听：DASH 清单里的
   * `<BaseURL>http://127.0.0.1:2525/hongguo?s=…&url=<编码后的 CDN 直链></BaseURL>` 播放必失败。
   * 实测「内层 url= 参数里的 CDN 直链本身可直连」（HTTP 200 video/mp4，172MB）。
   * 这里在 127.0.0.1:2525 起一个最小中继：任何带 `url=` 查询参数且值为 http(s) 的请求，
   * 302 到该直链（播放器/ffmpeg 默认跟随重定向，Range 由 CDN 处理）；其它请求 404。
   * 端口可用 `-Dtvbox.loopback.relayPorts=2525,...` 覆盖，设为空串可关闭。
   */
  private static void ensureLoopbackRelay() {
    String spec = System.getProperty("tvbox.loopback.relayPorts", "2525");
    if (spec == null || spec.trim().isEmpty()) return;
    for (String part : spec.split(",")) {
      final int port;
      try {
        port = Integer.parseInt(part.trim());
      } catch (Throwable ignored) {
        continue;
      }
      if (port <= 0) continue;
      try {
        final java.net.ServerSocket ss = new java.net.ServerSocket();
        ss.setReuseAddress(true);
        ss.bind(new java.net.InetSocketAddress(java.net.InetAddress.getByName("127.0.0.1"), port), 50);
        Thread t = new Thread(new Runnable() {
          public void run() { loopbackRelayLoop(ss); }
        }, "loopback-relay-" + port);
        t.setDaemon(true);
        t.start();
        loopbackRelayPorts.add(port);
        System.err.println("[loopback-relay] 监听 127.0.0.1:" + port
            + "（桌面替代 jar 内 Go 服务：带 url= 的请求 302 到内层直链）");
      } catch (Throwable t) {
        System.err.println("[loopback-relay] 跳过 127.0.0.1:" + port + "（" + t + "）");
      }
    }
  }

  private static void loopbackRelayLoop(java.net.ServerSocket ss) {
    while (true) {
      java.net.Socket s = null;
      try {
        s = ss.accept();
        handleRelayRequest(s);
      } catch (Throwable t) {
        // 端口被外部关闭/单请求失败都不影响后续
      } finally {
        if (s != null) try { s.close(); } catch (Throwable ignored) {}
      }
    }
  }

  private static void handleRelayRequest(java.net.Socket s) throws Exception {
    s.setSoTimeout(15000);
    java.io.InputStream in = s.getInputStream();
    java.io.OutputStream out = s.getOutputStream();
    java.io.BufferedReader br = new java.io.BufferedReader(new java.io.InputStreamReader(in, "UTF-8"));
    String requestLine = br.readLine();
    if (requestLine == null) return;
    while (true) {
      String h = br.readLine();
      if (h == null || h.isEmpty()) break;
    }
    String target = null;
    String line = requestLine;
    int sp1 = line.indexOf(' ');
    if (sp1 > 0) {
      int sp2 = line.indexOf(' ', sp1 + 1);
      if (sp2 > sp1) target = line.substring(sp1 + 1, sp2);
    }
    if (target == null) { writeRelay(out, 400, "Bad Request", null); return; }
    int q = target.indexOf('?');
    String query = q >= 0 ? target.substring(q + 1) : "";
    String url = null;
    for (String kv : query.split("&")) {
      int eq = kv.indexOf('=');
      if (eq <= 0) continue;
      String k = java.net.URLDecoder.decode(kv.substring(0, eq), "UTF-8");
      if (!"url".equals(k)) continue;
      url = java.net.URLDecoder.decode(kv.substring(eq + 1), "UTF-8");
      break;
    }
    if (url != null && (url.startsWith("http://") || url.startsWith("https://"))) {
      writeRelay(out, 302, "Found", url);
    } else {
      writeRelay(out, 404, "Not Found", null);
    }
  }

  private static void writeRelay(java.io.OutputStream out, int status, String reason, String location) throws Exception {
    StringBuilder sb = new StringBuilder();
    sb.append("HTTP/1.1 ").append(status).append(' ').append(reason).append("\r\n");
    if (location != null) sb.append("Location: ").append(location).append("\r\n");
    sb.append("Content-Length: 0\r\n");
    sb.append("Access-Control-Allow-Origin: *\r\n");
    sb.append("Connection: close\r\n\r\n");
    out.write(sb.toString().getBytes("UTF-8"));
    out.flush();
  }

  /**
   * 多宿主隔离（JVM 侧兜底，老启动器也生效）：
   * 加固壳 `Init.init` 会把内层 jar 写死到 `<spiderCacheDir>/files/aowu/woshinidie.jar(.tmp)`；
   * 原生桥/壳也会往 `native/`、`native-patch/`、`java.io.tmpdir` 写固定文件名。
   * 多个宿主共享同一目录会互相覆盖/删除 → 随机 `md5 mismatch` / `delete temp failed` /
   * `InputStream == null` / `载荷桥未就绪` → 站点随机 init_failed。
   * 每个宿主进程用自己的子目录；统一放 `<work>/hosts/`，避开 Rust 侧清理规则。
   */
  private static void isolateHostDirs() {
    String token = "host-" + ProcessHandle.current().pid() + "-" + System.currentTimeMillis();
    String[] keys = {
        "tvbox.spiderCacheDir", "tvbox.native.work", "tvbox.native.patch", "java.io.tmpdir"
    };
    for (String key : keys) {
      String raw = System.getProperty(key);
      if (raw == null || raw.trim().isEmpty()) continue;
      File rawDir = new File(raw.trim());
      File parent = rawDir.getParentFile();
      // 原始布局是 <work>/spider、<work>/native…；统一挂到 <work>/hosts/ 下。
      File dir = parent == null
          ? new File(rawDir, token)
          : new File(new File(parent, "hosts"), token + "-" + rawDir.getName());
      try {
        if (!dir.isDirectory() && !dir.mkdirs()) {
          // 受限环境（安全软件/沙箱）可能拒绝在 work/hosts 下建目录：
          // 退到 java.io.tmpdir 下的同名隔离目录（仍然每个宿主独立）。
          File alt = new File(System.getProperty("java.io.tmpdir", "."), token + "-" + rawDir.getName());
          if (alt.isDirectory() || alt.mkdirs()) dir = alt;
        }
        if (dir.isDirectory()) {
          System.setProperty(key, dir.getAbsolutePath());
        } else {
          System.err.println("[host-dirs] 创建失败（沿用共享目录）: " + dir);
        }
      } catch (Throwable t) {
        System.err.println("[host-dirs] 创建失败（沿用共享目录）: " + dir + "（" + t + "）");
      }
      cleanupOldHostDirs(dir.getParentFile());
    }
  }

  /** 清理 24h 前的宿主隔离目录（<work>/hosts/host-*）；常驻宿主留足时间，不误删。 */
  private static void cleanupOldHostDirs(File hostsRoot) {
    if (hostsRoot == null || !hostsRoot.isDirectory()) return;
    File[] list = hostsRoot.listFiles();
    if (list == null) return;
    long cutoff = System.currentTimeMillis() - 24L * 60 * 60 * 1000;
    for (File f : list) {
      if (f.getName().startsWith("host-") && f.lastModified() < cutoff) {
        deleteTree(f);
      }
    }
  }

  private static void deleteTree(File f) {
    File[] kids = f.listFiles();
    if (kids != null) for (File k : kids) deleteTree(k);
    //noinspection ResultOfMethodCallIgnored
    f.delete();
  }

  public static void main(String[] args) {
    // stdout 专供「结果/信封」：蜘蛛自己的 System.out.println 会与结果/信封共用同一管道，
    //   打印碎片（不带换行的半行）+ 信封 → 整行 JSON 解析失败 → 常驻池侧挂起到超时
    // （表现「半天搜不出来」）。这里把 System.out 重定向到 stderr，
    //   结果与信封一律走 realOut（stderr 由宿主消费，既防管道写满也保留 SpiderLog 诊断）。
    PrintStream realOut = System.out;
    System.setOut(System.err);

    // 多宿主隔离（JVM 侧兜底，老启动器也生效）：加固壳 `Init.init` 会把内层 jar 写死到
    // `<spiderCacheDir>/files/aowu/woshinidie.jar(.tmp)`；原生桥/壳也会往
    // `native/`、`native-patch/`、`java.io.tmpdir` 写固定文件名。多个宿主共享同一目录
    // 会互相覆盖/删除 → 随机 `md5 mismatch` / `delete temp failed` / `InputStream == null`
    // / `载荷桥未就绪` → 站点随机 init_failed。每个宿主进程用自己的子目录。
    isolateHostDirs();

    // P0 探针：只验证 JRE / class 版本 / stubs / libs 可见性。
    // 必须排在 ensureHostProxy() 之前——探针不该顺手 bind 一个代理端口，
    // 否则冷启动耗时不纯，还可能撞上别的实例占用的端口。
    if (args.length >= 1 && "--probe".equals(args[0])) {
      probe(realOut);
      return;
    }

    // B4 保护：加固壳的内层代码在「配置为空/防调试」时常见 `android.os.Process.killProcess(
    //   myPid()) + System.exit(0)`（实测 aowu 的 merge.* 辅助类）。桌面宿主是常驻进程，
    //   放行等于自杀 → 用 SecurityManager 拦下退出，让调用方返回错误而不是杀掉宿主。
    if (Boolean.getBoolean("tvbox.blockExit")) {
      try {
        System.setSecurityManager(new ExitBlocker());
        System.err.println("[SpiderHost] 已拦截 System.exit（-Dtvbox.blockExit=true）");
      } catch (Throwable t) {
        System.err.println("[SpiderHost] 安装 exit 拦截失败（需要 -Djava.security.manager=allow）: " + t);
      }
    }
    ensureHostProxy();
    ensureLoopbackRelay();
    int code = 0;
    try {
      // 常驻模式：--serve <jars;...>（环境只初始化一次，服务多请求）
      if (args.length >= 2 && "--serve".equals(args[0])) {
        serve(args[1].split(";"), realOut);
        // EOF（父进程已退出/强杀）或 quit：宿主使命结束，必须硬退出。
        // 不能靠自然返回：catvod Proxy(2626)、壳载荷等会留下非 daemon 线程，
        // 主进程一旦被强杀，这些宿主就变成孤儿常驻 —— 实测 15 个孤儿 × ~2.3GB 提交内存，
        // 把系统提交内存吃到只剩 978MB，新宿主直接 `Could not allocate dynamic translator buffer`。
        // halt 绕过 -Dtvbox.blockExit 的 SecurityManager 拦截，也不跑可能卡住的 shutdown hook。
        Runtime.getRuntime().halt(0);
        return;
      }
      if (args.length < 3) throw new IllegalArgumentException("usage: SpiderHost <jars;...> <className> <method> [args...]");
      String[] jars = args[0].split(";");
      Env env = setupEnv(jars);
      bindHostProxyLoader(env.app.getClassLoader());
      String result = dispatch(env, args[1], args[2],
          args.length > 3 ? Arrays.copyOfRange(args, 3, args.length) : new String[0], null);
      realOut.println(result == null ? "" : result);
    } catch (Throwable t) {
      Throwable cause = unwrap(t);
      System.err.println("[SpiderHost.ERROR] " + cause.getClass().getName() + ": " + cause.getMessage());
      StackTraceElement[] st = cause.getStackTrace();
      for (int i = 0; i < Math.min(6, st.length); i++) System.err.println("    at " + st[i]);
      code = 1;
    }
    System.exit(code);
  }

  /**
   * 常驻服务：读 stdin JSON 行 → **提交到线程池并发执行** → 单行 JSON 信封应答（realOut 专用）。
   *
   * 重做
   *   旧实现两个致命点：
   *     ① **串行**：一个 JVM 同时只处理一个请求 → 33 个源要么排队（慢），要么靠多开 JVM 换并行度
   *        （每个 JVM 冷启动 1~3s + 84MB，且首次搜索要同时冷启 6 个 → 磁盘/CPU/杀软齐打，越搜越慢）；
   *     ② **每请求 new 实例 + init(ext) + initApi**：绝大数 某第三方源蜘蛛的 init 会解析/解密 ext、
   *        建 HTTP 客户端甚至预取站点数据 —— 每次调用都重付一遍，进源/搜索自然慢。
   *   现在：线程池（24 线程并发，蜘蛛调用绝大多数时间在等网络）+ **实例池复用**
   *   （同一「类名+ext」最多 2 个实例：init 只做一次，并发调用各取一个；池满则临时实例兜底）。
   *   对齐安卓 TVBox 的 SpiderManager（那里就是一个站点一个长期存活的实例）。
   */
  private static void serve(String[] jars, PrintStream realOut) throws Exception {
    final Env env = setupEnv(jars);
    bindHostProxyLoader(env.app.getClassLoader());
    final com.google.gson.Gson gson = new com.google.gson.Gson();
    BufferedReader in = new BufferedReader(new InputStreamReader(System.in, "UTF-8"));
    String line;
    while ((line = in.readLine()) != null) {
      String t = line.trim();
      if (t.isEmpty()) continue;
      if ("quit".equals(t)) break;
      String reqId = "";
      String cls = "";
      String method = "";
      String[] args = new String[0];
      try {
        com.google.gson.JsonObject req = gson.fromJson(t, com.google.gson.JsonObject.class);
        reqId = req.has("id") ? req.get("id").getAsString() : "";
        cls = req.get("className").getAsString();
        method = req.get("method").getAsString();
        List<String> argList = new ArrayList<String>();
        com.google.gson.JsonArray arr = req.has("args") && req.get("args").isJsonArray() ? req.getAsJsonArray("args") : null;
        if (arr != null) for (int i = 0; i < arr.size(); i++) argList.add(arr.get(i).isJsonNull() ? "" : arr.get(i).getAsString());
        args = argList.toArray(new String[0]);
      } catch (Throwable t0) {
        writeEnvelope(realOut, gson, reqId, false, "bad request: " + t0);
        continue;
      }
      // 预热探针（池 warm）：
      //   __ping__ → 只确认 env 就绪（setupEnv 已在 serve 入口完成）；
      //   __warm__ → 进一步**加载蜘蛛类并预建实例（含 init(ext)/initApi）放入实例池**，
      //              于是用户第一次进源/搜索时连类加载与 init 都不用付（args[0] = ext）。
      if ("__ping__".equals(method)) {
        writeEnvelope(realOut, gson, reqId, true, "");
        continue;
      }
      if ("__warm__".equals(method)) {
        String err = "";
        String errCode = null;
        try {
          Object sp = SpiderPool.acquire(env, cls, args);
          SpiderPool.release(cls, args, sp, false);
        } catch (Throwable t0) {
          err = errData(t0);
          errCode = classify(t0);
        }
        writeEnvelope(realOut, gson, reqId, err.isEmpty(), err, errCode);
        continue;
      }
      // UI 事件桥：__ui__/__uiClear__/__uiInput__ 不创建蜘蛛实例（配置中心交互走这里，避免每步都付 init 成本）；
      // __build__ 是设备模拟探针，同样不需要蜘蛛实例。
      if (method.startsWith("__ui") || "__build__".equals(method)) {
        String ui = uiBridge(method, args);
        if (ui != null) {
          writeEnvelope(realOut, gson, reqId, true, ui, null);
          continue;
        }
      }
      final String fId = reqId;
      final String fCls = cls;
      final String fMethod = method;
      final String[] fArgs = args;
      WORKERS.submit(new Runnable() {
        @Override public void run() {
          Thread.currentThread().setContextClassLoader(env.app.getClassLoader());
          boolean ok = false;
          String data = "";
          String errCode = null;
          Object sp = null;
          long tCall = System.currentTimeMillis();
          try {
            sp = SpiderPool.acquire(env, fCls, fArgs);
            data = dispatchMethod(sp, fMethod, fArgs);
            ok = true;
          } catch (Throwable t0) {
            Throwable cause = unwrap(t0);
            errCode = classify(cause);
            data = errData(t0);
            StackTraceElement[] st = cause.getStackTrace();
            for (int i = 0; i < Math.min(4, st.length); i++) System.err.println("    at " + st[i]);
          } finally {
            // 复用实例（异常时丢弃：可能已被打断到不可用状态，下次重建更稳）
            if (sp != null) SpiderPool.release(fCls, fArgs, sp, !ok);
          }
          // 单次调用耗时：详情慢时先看这里，区分「蜘蛛本身慢」还是前端/网络/池排队。
          System.err.println("[jvm-call] " + fMethod + " " + (ok ? "ok" : "fail")
              + " " + (System.currentTimeMillis() - tCall) + "ms"
              + (fArgs.length > 0 ? " ext=" + fArgs[0] : ""));
          writeEnvelope(realOut, gson, fId, ok, data, errCode);
        }
      });
    }
    WORKERS.shutdown();
  }

  /** P0 探针：输出单行 JSON，供宿主侧验证运行时装配是否正确。 */
  private static void probe(PrintStream stdout) {
    LinkedHashMap<String, Object> out = new LinkedHashMap<String, Object>();
    try {
      out.put("ok", true);
      out.put("java", System.getProperty("java.version", ""));
      out.put("vm", System.getProperty("java.vm.name", "") + " " + System.getProperty("java.vm.version", ""));
      out.put("os", System.getProperty("os.arch", "") + "/" + System.getProperty("os.name", ""));
      out.put("classVersion", classFileVersion(SpiderHost.class));
      try { out.put("pid", ProcessHandle.current().pid()); } catch (Throwable t) { out.put("pid", -1L); }
      out.put("stubs", hasClass("android.content.Context"));
      LinkedHashMap<String, Boolean> libs = new LinkedHashMap<String, Boolean>();
      libs.put("gson", hasClass("com.google.gson.Gson"));
      libs.put("okhttp", hasClass("okhttp3.OkHttpClient"));
      libs.put("jsoup", hasClass("org.jsoup.Jsoup"));
      libs.put("json", hasClass("org.json.JSONObject"));
      libs.put("sqlite", hasClass("org.sqlite.JDBC"));
      libs.put("bc", hasClass("org.bouncycastle.jce.provider.BouncyCastleProvider"));
      out.put("libs", libs);
      out.put("bridge", hasClass("com.winbox.nativebridge.NativeBridgeMain"));
      out.put("unidbg", hasClass("com.github.unidbg.Emulator"));
      out.put("proxyPort", hostProxyPort);
      out.put("hostJar", codeSourceOf(SpiderHost.class));
    } catch (Throwable t) {
      out.put("ok", false);
      out.put("err", t.getClass().getName() + ": " + t.getMessage());
    }
    stdout.println(new com.google.gson.Gson().toJson(out));
    stdout.flush();
  }

  private static boolean hasClass(String name) {
    try {
      Class.forName(name, false, SpiderHost.class.getClassLoader());
      return true;
    } catch (Throwable t) {
      return false;
    }
  }

  private static int classFileVersion(Class<?> c) {
    try (java.io.InputStream in = c.getResourceAsStream(c.getSimpleName() + ".class")) {
      if (in == null) return -1;
      byte[] head = new byte[8];
      int n = 0;
      while (n < 8) {
        int r = in.read(head, n, 8 - n);
        if (r < 0) break;
        n += r;
      }
      if (n < 8) return -1;
      return ((head[6] & 0xff) << 8) | (head[7] & 0xff);
    } catch (Throwable t) {
      return -1;
    }
  }

  private static String codeSourceOf(Class<?> c) {
    try {
      java.security.CodeSource cs = c.getProtectionDomain().getCodeSource();
      return cs == null || cs.getLocation() == null ? "" : new File(cs.getLocation().toURI()).getAbsolutePath();
    } catch (Throwable t) {
      return "";
    }
  }

  /** 并发工作线程池（蜘蛛调用是「等网络」，线程数给足；守护线程不阻塞 JVM 退出） */
  private static final java.util.concurrent.ExecutorService WORKERS =
      java.util.concurrent.Executors.newFixedThreadPool(24, new java.util.concurrent.ThreadFactory() {
        @Override public Thread newThread(Runnable r) {
          Thread th = new Thread(r, "spider-call");
          th.setDaemon(true);
          return th;
        }
      });

  /** 把异常归类成稳定错误码（附录 B 的 JVM `err.code` 列）。 */
  private static String classify(Throwable t) {
    Throwable c = unwrap(t);
    if (c instanceof ClassNotFoundException) return "class_not_found";
    if (c instanceof NoSuchMethodException) return "method_missing";
    if (c instanceof InstantiationException || c instanceof ExceptionInInitializerError) return "init_failed";
    if (c instanceof OutOfMemoryError) return "crashed";
    String m = c.getMessage() == null ? "" : c.getMessage();
    if (m.startsWith("unknown method")) return "method_missing";
    if (m.startsWith("bad args")) return "bad_args";
    return "spider_threw";
  }

  /** 单行信封（多线程并发写同一 stdout → 必须同步，避免两行交错成半个 JSON） */
  private static void writeEnvelope(PrintStream realOut, com.google.gson.Gson gson, String id, boolean ok, String data) {
    writeEnvelope(realOut, gson, id, ok, data, null);
  }

  /** 带稳定错误码的单行信封：Rust 侧按 err.code 映射 catvod.host.* 子码（见计划附录 B）。 */
  private static void writeEnvelope(PrintStream realOut, com.google.gson.Gson gson, String id, boolean ok,
                                    String data, String errCode) {
    LinkedHashMap<String, Object> out = new LinkedHashMap<String, Object>();
    out.put("id", id);
    out.put("ok", ok);
    out.put("data", data == null ? "" : data);
    if (!ok && errCode != null) {
      LinkedHashMap<String, Object> err = new LinkedHashMap<String, Object>();
      err.put("code", errCode);
      err.put("detail", data == null ? "" : data);
      out.put("err", err);
    }
    if (hostProxyPort > 0) out.put("pp", hostProxyPort); // 宿主代理实际端口（jar 自解链改写用）
    String s = gson.toJson(out);
    synchronized (realOut) {
      realOut.println(s);
      realOut.flush();
    }
  }

  /**
   * 实例池：键 = 类名 + ext（ext 变 = 网盘 token/配置变了 → 必须换实例）。
   * 每键最多 MAX 个实例常驻；都被占用时新建「临时实例」（用完即弃，不干扰池内状态）。
   */
  private static final class SpiderPool {
    static final int MAX = 2;
    static final java.util.concurrent.ConcurrentHashMap<String, Entry> MAP =
        new java.util.concurrent.ConcurrentHashMap<String, Entry>();

    static final class Entry {
      final java.util.ArrayDeque<Object> free = new java.util.ArrayDeque<Object>();
      int made;
    }

    static String keyOf(String cls, String[] rest) {
      return cls + '\u0001' + (rest.length > 0 && rest[0] != null ? rest[0] : "");
    }

    static Object acquire(Env env, String cls, String[] rest) throws Exception {
      String key = keyOf(cls, rest);
      Entry e = MAP.get(key);
      if (e == null) {
        // 键里含 ext（可能带网盘 token，会随绑定刷新而变化）→ 给池一个上限，防长期运行积累死实例
        if (MAP.size() > 64) MAP.clear();
        Entry created = new Entry();
        Entry prev = MAP.putIfAbsent(key, created);
        e = prev != null ? prev : created;
      }
      synchronized (e) {
        if (!e.free.isEmpty()) return e.free.pollLast();
        if (e.made < MAX) {
          e.made++;
          return newSpider(env, cls, rest);
        }
      }
      return newSpider(env, cls, rest); // 池内都在忙 → 临时实例（不进池）
    }

    static void release(String cls, String[] rest, Object sp, boolean broken) {
      Entry e = MAP.get(keyOf(cls, rest));
      if (e == null) return;
      synchronized (e) {
        if (broken) {
          e.made = Math.max(0, e.made - 1); // 丢弃并允许下次重建
          return;
        }
        if (e.free.size() < MAX) e.free.addLast(sp);
      }
    }
  }

  /**
   * 新建蜘蛛实例（类加载 + new + init(Context,ext) + initApi）——**一次性路径与实例池共用**。
   * 顺序契约：宿主上下文（setupEnv）必须早于本方法。
   */
  private static Object newSpider(Env env, String cls, String[] rest) throws Exception {
    Class<?> c = Class.forName(cls, true, env.cl);
    Object sp = c.getDeclaredConstructor().newInstance();

    // init(Context, ext)
    try {
      c.getMethod("init", android.content.Context.class, String.class)
          .invoke(sp, env.app, rest.length > 0 ? rest[0] : "");
    } catch (NoSuchMethodException e) {
      try { c.getMethod("init", android.content.Context.class).invoke(sp, env.app); }
      catch (NoSuchMethodException ig) { }
    }

    // initApi(SpiderApi)
    try {
      Class<?> apiCls = Class.forName("com.github.catvod.crawler.SpiderApi", true, env.cl);
      Object api = apiCls.getDeclaredConstructor().newInstance();
      c.getMethod("initApi", apiCls).invoke(sp, api);
    } catch (ClassNotFoundException ig) {
    } catch (NoSuchMethodException ig) {
    } catch (Throwable ig) {
      System.err.println("[SpiderHost.initApi] " + ig);
    }
    LIVE_SPIDERS.add(sp);
    if (LIVE_SPIDERS.size() > LIVE_SPIDERS_MAX) LIVE_SPIDERS.remove(0);
    return sp;
  }

  // ---------------------------------------------------------------- 桌面版 jarLoader.proxyInvoke

  /**
   * 桌面等价于安卓 `JarLoader.proxyInvoke(Map)` / 壳 `DexNative.proxyInvoke`：
   * 按 `siteKey`（没有则 `do`）找到内层真实蜘蛛类，调用它的 `public static Object[] proxy(Map)`。
   *
   * <p>由 `com.github.catvod.Proxy.dispatch` 在壳 Proxy 返回 null 时反射调用（见 stubs Proxy.java）。
   * 匹配规则与安卓 JarLoader 一致：先精确 siteKey，再整体遍历（安卓也是 siteKey → recent → 全部 jar）。
   * 真实蜘蛛类是**载荷/动态 dex** 里的类（如 `com.github.catvod.spider.Xxxg`），其静态 `proxy`
   * 在安卓上同样由 native 反射调用，行为等价。
   *
   * @param params 本地代理 query/头合并后的参数（`do`/`siteKey`/`id`/`type`…）
   * @return 安卓同款 `Object[]{status(Integer), contentType(String), body(InputStream)}`；无匹配返回 null
   */
  public static Object[] siteProxy(java.util.Map<String, String> params) {
    if (params == null || params.isEmpty()) return null;
    String key = params.get("siteKey");
    if (key == null || key.isEmpty()) key = params.get("do");
    if (key == null || key.isEmpty()) return null;
    java.util.List<Object> snapshot = new ArrayList<Object>(LIVE_SPIDERS);
    // ① siteKey 精确匹配内层类名（com.github.catvod.spider.<siteKey>）
    for (Object sp : snapshot) {
      Object inner = innerSpider(sp);
      if (inner == null) continue;
      if (!matchesSite(inner.getClass(), key)) continue;
      Object[] r = invokeStaticProxy(inner.getClass(), params);
      if (r != null) {
        System.err.println("[SpiderHost.siteProxy] 命中内层蜘蛛: " + inner.getClass().getName() + " do=" + key);
        return r;
      }
    }
    // ② 安卓兜底：遍历所有 jar（这里=所有已登记实例），谁先返回非 null 用谁
    for (Object sp : snapshot) {
      Object inner = innerSpider(sp);
      if (inner == null) continue;
      Object[] r = invokeStaticProxy(inner.getClass(), params);
      if (r != null) {
        System.err.println("[SpiderHost.siteProxy] 兜底命中: " + inner.getClass().getName() + " do=" + key);
        return r;
      }
    }
    System.err.println("[SpiderHost.siteProxy] 无站点代理处理器 do=" + key + "（登记实例 " + snapshot.size() + " 个）");
    return null;
  }

  /** 壳包装类 → 内层真实蜘蛛实例：优先已知字段名，其次任意 Spider 类型公开字段。 */
  private static Object innerSpider(Object sp) {
    if (sp == null) return null;
    Class<?> c = sp.getClass();
    try {
      java.lang.reflect.Field f = c.getField("l1lIl1l1IlIlIl1l1I");
      Object v = f.get(sp);
      if (v != null) return v;
    } catch (Throwable ignored) {
    }
    for (java.lang.reflect.Field f : c.getFields()) {
      if (f.getType() == c) continue;
      if (!com.github.catvod.crawler.Spider.class.isAssignableFrom(f.getType())) continue;
      try {
        Object v = f.get(sp);
        if (v != null) return v;
      } catch (Throwable ignored) {
      }
    }
    return null;
  }

  /** 内层类名是否对应 do/siteKey（`Xxxg` → `com.github.catvod.spider.Xxxg`）。 */
  private static boolean matchesSite(Class<?> c, String key) {
    String name = c.getName();
    if (name.endsWith("." + key)) return true;
    return key.equals(c.getSimpleName());
  }

  /** 反射调用真实蜘蛛类的静态 `proxy(Map)`；非静态/异常/返回非 Object[] 都视为未命中。 */
  private static Object[] invokeStaticProxy(Class<?> c, java.util.Map<String, String> params) {
    try {
      Method m = c.getMethod("proxy", java.util.Map.class);
      if (!java.lang.reflect.Modifier.isStatic(m.getModifiers())) return null;
      Object r = m.invoke(null, params);
      return r instanceof Object[] ? (Object[]) r : null;
    } catch (NoSuchMethodException ignored) {
      return null;
    } catch (Throwable t) {
      System.err.println("[SpiderHost.siteProxy] " + c.getName() + "#proxy 失败: " + t);
      return null;
    }
  }

  /**
   * 运行期类加载诊断（`__diag__`）：对给定类名，用多个候选 ClassLoader 分别 `Class.forName(..., false, loader)`，
   * 输出「哪个 loader 能加载、加载到哪个 loader、codeSource 路径、是否声明 getProxyUrlDo」。
   *
   * 动机：桌面替身 `com.github.catvod.spider.Proxy`（stubs.jar）应被 parent-first 命中，但实测载荷仍用
   * 自己的实现生成 32-hex token —— 需要用真实 loader 归属判断是「替身未加载」还是「加载到了别的副本」，
   * 再决定修正 loader 链还是提前定义同名类。仅诊断，不改变任何行为。
   */
  private static String diagClassLoaders(Object sp, String[] r) {
    String name = (r.length > 0 && r[0] != null && !r[0].trim().isEmpty())
        ? r[0].trim() : "com.github.catvod.spider.Proxy";
    Object inner = innerSpider(sp);
    ClassLoader spLoader = sp == null ? null : sp.getClass().getClassLoader();
    ClassLoader innerLoader = inner == null ? null : inner.getClass().getClassLoader();
    StringBuilder sb = new StringBuilder(768);
    sb.append("{\"name\":\"").append(escJson(name)).append('"');
    sb.append(",\"spClass\":\"").append(escJson(sp == null ? null : sp.getClass().getName())).append('"');
    sb.append(",\"innerClass\":\"").append(escJson(inner == null ? null : inner.getClass().getName())).append('"');
    sb.append(",\"threadContext\":\"").append(escJson(Thread.currentThread().getContextClassLoader())).append('"');
    sb.append(",\"spLoader\":\"").append(escJson(spLoader)).append('"');
    sb.append(",\"innerLoader\":\"").append(escJson(innerLoader)).append('"');
    sb.append(",\"probes\":[");
    appendLoaderProbe(sb, "sp", name, spLoader, true);
    appendLoaderProbe(sb, "inner", name, innerLoader, true);
    appendLoaderProbe(sb, "host", name, SpiderHost.class.getClassLoader(), true);
    appendLoaderProbe(sb, "app", name, ClassLoader.getSystemClassLoader(), false);
    if (inner != null) appendLoaderProbe(sb, "inner-self", inner.getClass().getName(), innerLoader, false);
    sb.append("]}");
    return sb.toString();
  }

  private static void appendLoaderProbe(StringBuilder sb, String by, String name, ClassLoader cl, boolean leadingComma) {
    if (sb.charAt(sb.length() - 1) != '[') sb.append(',');
    sb.append("{\"by\":\"").append(escJson(by)).append("\",\"loader\":\"").append(escJson(cl)).append('"');
    if (cl == null) {
      sb.append(",\"ok\":false,\"err\":\"loader is null\"}");
      return;
    }
    try {
      Class<?> c = Class.forName(name, false, cl);
      String code = null;
      try {
        java.security.CodeSource cs = c.getProtectionDomain().getCodeSource();
        if (cs != null && cs.getLocation() != null) code = cs.getLocation().toString();
      } catch (Throwable ignored) {
      }
      boolean has = false;
      try { c.getMethod("getProxyUrlDo", String.class); has = true; } catch (Throwable ignored) { }
      sb.append(",\"ok\":true,\"definedLoader\":\"").append(escJson(c.getClassLoader()))
        .append("\",\"codeSource\":\"").append(escJson(code))
        .append("\",\"hasGetProxyUrlDo\":").append(has).append('}');
    } catch (Throwable t) {
      sb.append(",\"ok\":false,\"err\":\"").append(escJson(String.valueOf(t))).append("\"}");
    }
  }

  /** 诊断：用 AppV7 的 key 字段尝试解 NBY-XMYAES 令牌（MyCrypto.aesCbcDecrypt）。 */
  private static String v7dec(Object sp, String token) throws Exception {
    Object inner = innerSpider(sp);
    if (inner == null) return "{\"err\":\"no inner spider\"}";
    ClassLoader cl = inner.getClass().getClassLoader();
    Class<?> cls = inner.getClass();
    byte[] k1 = null;
    byte[] k2 = null;
    try { k1 = (byte[]) cls.getField("oO0o0O0O0o0o0oOo0o").get(inner); } catch (Throwable ignored) { }
    try { k2 = (byte[]) cls.getField("o0o0oO0o0O0O0OoOo0").get(inner); } catch (Throwable ignored) { }
    String s = token == null ? "" : token.trim();
    if (s.startsWith("NBY-")) s = s.substring(4);
    if (s.startsWith("XMYAES")) s = s.substring(6);
    int bar = s.indexOf('|');
    String ctHex = bar >= 0 ? s.substring(0, bar) : s;
    String ivHex = bar >= 0 ? s.substring(bar + 1) : "";
    byte[] ct = hexToBytes(ctHex);
    byte[] iv = hexToBytes(ivHex);
    StringBuilder sb = new StringBuilder(1024);
    sb.append("{\"inner\":\"").append(escJson(cls.getName())).append('"');
    sb.append(",\"k1\":\"").append(k1 == null ? "" : toHex(k1)).append('"');
    sb.append(",\"k2\":\"").append(k2 == null ? "" : toHex(k2)).append('"');
    sb.append(",\"ct\":\"").append(ct == null ? "" : toHex(ct)).append('"');
    sb.append(",\"iv\":\"").append(iv == null ? "" : toHex(iv)).append('"');
    String nonce = "";
    try {
      Class<?> nc = Class.forName("com.github.catvod.spider.merge.oOo0o0oO0O0O0oO0oO.oO0o0o0O0O0oOoOo0o", true, cl);
      Object n = nc.getMethod("o0o0oO0o0O0O0OoOo0").invoke(null);
      if (n != null) nonce = String.valueOf(n);
    } catch (Throwable ignored) { }
    sb.append(",\"nonce\":\"").append(escJson(nonce)).append('"');
    sb.append(",\"tries\":[");
    boolean first = true;
    try {
      Class<?> mc = Class.forName("com.github.catvod.spider.MyCrypto", true, cl);
      Object rr = mc.getMethod("v7d", byte[].class, byte[].class, String.class, String.class, String.class)
          .invoke(null, k1, k2, ctHex, ivHex, nonce);
      System.err.println("[v7dec] v7d direct -> " + (rr instanceof byte[] ? ((byte[]) rr).length : rr));
    } catch (Throwable t) {
      System.err.println("[v7dec] v7d direct err: " + t);
    }
    if (ct != null && iv != null) {
      first = appendAesTry(sb, first, cl, "aes(k1,iv)", ct, k1, iv);
      first = appendAesTry(sb, first, cl, "aes(k2,iv)", ct, k2, iv);
      first = appendAesTry(sb, first, cl, "aes(k1,zero)", ct, k1, new byte[16]);
      first = appendAesTry(sb, first, cl, "aes(k2,zero)", ct, k2, new byte[16]);
      // 站点真实的 v7d 自定义解密：两把 key + data 串 + IV/header + nonce。
      String[] p2s = new String[] {
          ctHex,
          ctHex + "|" + ivHex,
          "XMYAES" + ctHex + "|" + ivHex,
          s,
          token == null ? "" : token.trim(),
          java.util.Base64.getEncoder().encodeToString(ct),
          new String(ct, java.nio.charset.StandardCharsets.ISO_8859_1),
      };
      String[] p3s = new String[] { ivHex, nonce, "" };
      String[] p4s = new String[] { nonce, ivHex, "" };
      for (String p2 : p2s) {
        for (String p3 : p3s) {
          for (String p4 : p4s) {
            first = appendV7dTry(sb, first, cl, k1, k2, p2, p3, p4);
          }
        }
      }
    }
    sb.append("]}");
    return sb.toString();
  }

  private static boolean appendAesTry(StringBuilder sb, boolean first, ClassLoader cl, String name,
                                      byte[] data, byte[] key, byte[] iv) {
    if (key == null || data == null || iv == null) return first;
    try {
      Class<?> mc = Class.forName("com.github.catvod.spider.MyCrypto", true, cl);
      Object r = mc.getMethod("aesCbcDecrypt", byte[].class, byte[].class, byte[].class)
          .invoke(null, data, key, iv);
      if (!(r instanceof byte[])) return first;
      byte[] out = (byte[]) r;
      if (!first) sb.append(',');
      sb.append("{\"name\":\"").append(name).append("\",\"len\":").append(out.length)
          .append(",\"hex\":\"").append(toHex(out)).append('"')
          .append(",\"text\":\"").append(escJson(printable(out))).append("\"}");
      return false;
    } catch (Throwable ignored) {
      return first;
    }
  }

  private static boolean appendV7dTry(StringBuilder sb, boolean first, ClassLoader cl,
                                      byte[] k1, byte[] k2, String p2, String p3, String p4) {
    try {
      Class<?> mc = Class.forName("com.github.catvod.spider.MyCrypto", true, cl);
      Object r = mc.getMethod("v7d", byte[].class, byte[].class, String.class, String.class, String.class)
          .invoke(null, k1, k2, p2, p3, p4);
      if (!(r instanceof byte[])) return first;
      byte[] out = (byte[]) r;
      if (!first) sb.append(',');
      sb.append("{\"name\":\"v7d\",\"p2\":\"").append(escJson(printable(p2.getBytes())))
          .append("\",\"p3\":\"").append(escJson(printable(p3.getBytes())))
          .append("\",\"p4\":\"").append(escJson(printable(p4.getBytes())))
          .append("\",\"len\":").append(out.length)
          .append(",\"text\":\"").append(escJson(printable(out))).append("\"}");
      return false;
    } catch (Throwable t) {
      if (first) {
        sb.append("{\"name\":\"v7d-err\",\"err\":\"").append(escJson(String.valueOf(t))).append("\"}");
        return false;
      }
      return first;
    }
  }

  private static byte[] hexToBytes(String hex) {
    if (hex == null || hex.isEmpty() || (hex.length() & 1) != 0) return null;
    byte[] out = new byte[hex.length() / 2];
    for (int i = 0; i < out.length; i++) {
      int hi = Character.digit(hex.charAt(i * 2), 16);
      int lo = Character.digit(hex.charAt(i * 2 + 1), 16);
      if (hi < 0 || lo < 0) return null;
      out[i] = (byte) ((hi << 4) | lo);
    }
    return out;
  }

  private static String toHex(byte[] data) {
    if (data == null) return "";
    StringBuilder sb = new StringBuilder(data.length * 2);
    for (byte b : data) {
      sb.append(Character.forDigit((b >> 4) & 0xf, 16));
      sb.append(Character.forDigit(b & 0xf, 16));
    }
    return sb.toString();
  }

  private static String printable(byte[] data) {
    if (data == null) return "";
    StringBuilder sb = new StringBuilder(data.length);
    for (byte b : data) {
      int v = b & 0xff;
      sb.append(v >= 32 && v < 127 ? (char) v : '.');
    }
    return sb.toString();
  }

  /** 极简 JSON 字符串转义（诊断输出用，不引入额外依赖）。 */
  private static String escJson(Object v) {
    if (v == null) return "null";
    String s = String.valueOf(v);
    StringBuilder b = new StringBuilder(s.length() + 8);
    for (int i = 0; i < s.length(); i++) {
      char ch = s.charAt(i);
      switch (ch) {
        case '"': b.append("\\\""); break;
        case '\\': b.append("\\\\"); break;
        case '\n': b.append("\\n"); break;
        case '\r': b.append("\\r"); break;
        case '\t': b.append("\\t"); break;
        default:
          if (ch < 0x20) b.append(String.format("\\u%04x", (int) ch));
          else b.append(ch);
      }
    }
    return b.toString();
  }

  private static Throwable unwrap(Throwable t) {
    Throwable c = t;
    while (c.getCause() != null) c = c.getCause();
    return c;
  }

  /** P1：异常链 + 前 6 帧栈拼进错误明细，回传 Rust（定位宿主内才看得到的 new/NoSuch/NPE 等错误）。 */
  private static String errData(Throwable t) {
    Throwable c = unwrap(t);
    StringBuilder sb = new StringBuilder();
    sb.append(c.getClass().getName());
    if (c.getMessage() != null) sb.append(": ").append(c.getMessage());
    int frames = 0;
    for (StackTraceElement e : c.getStackTrace()) {
      String s = e.toString();
      if (s.startsWith("java.lang.reflect.") || s.startsWith("jdk.internal.reflect.")) continue;
      sb.append("\n    at ").append(s);
      if (++frames >= 6) break;
    }
    Throwable cause = c.getCause();
    for (int depth = 0; cause != null && cause != c && depth < 3; depth++) {
      sb.append("\n  caused by ").append(cause.getClass().getName());
      if (cause.getMessage() != null) sb.append(": ").append(cause.getMessage());
      cause = cause.getCause();
    }
    if (sb.length() > 1400) sb.setLength(1400);
    return sb.toString();
  }

  /** 运行环境（classloader + Application 单例 + 初始化后的 Init 钩子状态）。 */
  private static class Env {
    final URLClassLoader cl;
    final android.app.Application app;
    Env(URLClassLoader cl, android.app.Application app) { this.cl = cl; this.app = app; }
  }

  /**
   * 一次性环境初始化（classloader + 宿主上下文 + Init/InitOrigin/yq 开关）。
   * 顺序契约：宿主上下文必须早于「加载/实例化蜘蛛类」——蜘蛛构造函数里
   *   就可能用到宿主 Context（Guard 系 BaseSpiderGuard.<init>() → Init.context()）。
   */
  private static Env setupEnv(String[] jars) throws Exception {
    android.security.keystore.DesktopKeyStoreProvider.install();
    // BouncyCastle provider（AES/CBC/PKCS7Padding，ft y 蜘蛛依赖）
    try {
      java.security.Security.addProvider(new org.bouncycastle.jce.provider.BouncyCastleProvider());
    } catch (Throwable ig) {
      System.err.println("[SpiderHost] BouncyCastle provider unavailable: " + ig);
    }

    List<URL> urls = new ArrayList<URL>();
    // 原生桥（ARM .so，见 resources/jvm/native-bridge/）：
    //   jar 内带 ARM/AArch64 .so 时，先把「native 方法改写产物目录」占位在 URL **最前**
    //   （类加载顺序覆盖原类），再建 URLClassLoader，随后用**同一个 cl** 反射调用桥门面生成改写类。
    //   必须同一个 cl：改写类引用的 NativeBridge 与桥的静态状态（unidbg 会话）要落在同一个类上，
    //   否则状态为空、所有 native 调用都会失败。
    // 修正（实测「第一次进源必空」）：URLClassLoader 对**目录 URL** 的查找
    //   **不是**每次直读磁盘（早期注释说反了）——空目录被查过一次后列表会缓存，
    //   之后写进去的 .class 在同一 JVM 内**查不到**。因此顺序必须是：
    //   先用临时 loader 做改写 → 再建正式 loader（含改写目录）。见下方实现。
    //   目录要先 mkdirs —— File.toURI() 只有对已存在目录才会带结尾斜杠（否则 URL 指向父目录）。
    // B4：shell-shim 纯 Java 快路径启用时，壳的 native DexNative 已被影子类覆盖，
    //   不需要（也不应该）再启动 unidbg 桥 —— 否则桥会在运行时继续装载加密 .so，
    //   在部分壳上直接崩掉宿主（实测 aowu：JNI_OnLoad 返回 0 → 后续 Exit -1）。
    boolean shellShim = Boolean.getBoolean("tvbox.shellShim.enabled");
    File nativeJar = shellShim ? null : nativeJarOf(jars);
    File dynamicJar = shellShim || nativeJar != null ? null : dynamicNativeJarOf(jars);
    File patchedDir = null;
    if (nativeJar != null) {
      String patchRoot = System.getProperty("tvbox.native.patch");
      if (patchRoot != null && !patchRoot.trim().isEmpty()) {
        patchedDir = new File(patchRoot.trim(), nativeJar.getName() + ".patched");
        try {
          if (!patchedDir.exists() && !patchedDir.mkdirs()) throw new java.io.IOException("mkdirs failed: " + patchedDir);
          // （实测「第一次进源必空」修复，勿回退）
          //   改写产物必须**先写好、再建正式 URLClassLoader**：反序（先建 loader 再写）时，
          //   patch 期间用 loader 解析 jar 里的类会让 URLClassLoader 对「目录 URL」缓存一次
          //   （当时还是空目录的）列表 → 改写类「写好了却加载不到」→ 同一 JVM 的首次调用
          //   落到原始 DexNative（`System.load(ARM .so)` → UnsatisfiedLinkError → 该源空结果），
          // 第二次调用（新进程，产物已在盘上）才正常 —— 就是「第一次进源必空」。
          //   这里先用「临时 loader（只含蜘蛛 jar）」做改写，随后再建正式 loader 并把
          //   正式 loader 重新 arm 给桥（见下方 armNativeBridge）。
          URLClassLoader patchLoader = new URLClassLoader(
              new URL[]{nativeJar.toURI().toURL()}, SpiderHost.class.getClassLoader());
          try {
            prepareNativeBridge(nativeJar, patchedDir, patchLoader);
          } finally {
            try { patchLoader.close(); } catch (Throwable ignored) { }
          }
        } catch (Throwable t) {
          System.err.println("[native-bridge] 准备失败，按无原生桥降级: " + t);
          // 关键：只有在「状态戳缺失/不属于当前 jar」时才清产物 —— 戳存在且 jar 匹配说明
          //   这是**别的进程**刚写好的有效产物（同一只 jar 会被池并行拉起多个 JVM）；
          //   失败方一律清掉会让桥在整机永久失效（实测踩过）。陈旧戳由桥自己按状态键重写。
          if (stampMatchesJar(patchedDir, nativeJar)) {
            System.err.println("[native-bridge] 保留其它进程已写好的改写产物（状态戳匹配当前 jar）");
          } else {
            clearDirQuietly(patchedDir);
            deleteQuietly(new File(patchedDir.getAbsolutePath() + ".ok"));
            patchedDir = null;
          }
        }
      }
    }
    if (dynamicJar != null) {
      try {
        Class<?> facade = Class.forName("com.winbox.nativebridge.NativeBridgeMain");
        String workRoot = System.getProperty("tvbox.native.work", "");
        if (!workRoot.trim().isEmpty()) {
          URLClassLoader resolver = new URLClassLoader(
              new URL[]{dynamicJar.toURI().toURL()}, SpiderHost.class.getClassLoader());
          try {
            patchedDir = (File) facade.getMethod("prepareDynamic", File.class, File.class, ClassLoader.class)
                .invoke(null, dynamicJar, new File(workRoot, dynamicJar.getName()), resolver);
          } finally { resolver.close(); }
          if (patchedDir != null) System.err.println("[native-bridge] 动态原生库桥接已启用（库在运行时装载）");
        }
      } catch (Throwable t) {
        System.err.println("[native-bridge] 动态原生库桥接准备失败: " + unwrap(t));
      }
    }
    if (patchedDir != null) {
      urls.add(patchedDir.toURI().toURL());
    }
    for (String j : jars) urls.add(new File(j).toURI().toURL());
    URLClassLoader cl = new URLClassLoader(urls.toArray(new URL[0]), SpiderHost.class.getClassLoader());
    // 反射/ServiceLoader/蜘蛛后台线程都需要看到私有 jar，而非仅 stubs/libs。
    Thread.currentThread().setContextClassLoader(cl);
    if (nativeJar != null && patchedDir != null) {
      // 正式 loader 建好后再 arm 一次：桥的惰性初始化/类工厂要用**最终**加载器解析壳类
      armNativeBridge(nativeJar, cl);
    }
    if (dynamicJar != null && patchedDir != null) {
      Class<?> facade = Class.forName("com.winbox.nativebridge.NativeBridgeMain");
      facade.getMethod("arm", File.class, File.class, ClassLoader.class).invoke(null, dynamicJar,
          new File(System.getProperty("tvbox.native.work"), dynamicJar.getName()), cl);
    }

    // 沙箱数据根（防蜘蛛清理缓存目录）
    try {
      String base = System.getProperty("tvbox.spiderCacheDir");
      if (base != null && base.trim().length() > 0) {
        android.content.Context.setBaseDir(new File(base.trim()));
      }
    } catch (Throwable ig) { }

    // Application 单例（ActivityThread.currentApplication() 反查宿主）
    android.app.Application app = new android.app.Application();
    app.setClassLoader(cl);
    try { android.app.ActivityThread.setCurrentApplication(app); } catch (Throwable ig) { }

    // Init 钩子（须在加载蜘蛛类之前）
    try {
      Class<?> ic = Class.forName("com.github.catvod.spider.Init", true, cl);
      try { ic.getMethod("init", android.content.Context.class).invoke(null, app); }
      catch (Throwable ig) {
        Throwable cause = unwrap(ig);
        System.err.println("[Init] " + cause);
        StackTraceElement[] trace = cause.getStackTrace();
        for (int i = 0; i < Math.min(6, trace.length); i++) System.err.println("    at " + trace[i]);
      }
    } catch (ClassNotFoundException ig) { }
    try {
      Class<?> ic = Class.forName("com.github.catvod.spider.Init", true, cl);
      Object ctx = ic.getMethod("context").invoke(null);
      if (ctx == null) System.err.println("[SpiderHost] 警告: Init.context() 为 null —— Init.init(Context) 未生效");
    } catch (Throwable ig) { /* 老版本无 context() 正常 */ }

    // InitOrigin 单例（ft y 真实实现宿主上下文）
    try {
      Class<?> ic = Class.forName("com.github.catvod.spider.InitOrigin", true, cl);
      try { ic.getMethod("init", android.content.Context.class).invoke(null, app); }
      catch (NoSuchMethodException ig) { }
      catch (Throwable ig) { System.err.println("[InitOrigin.init] " + ig); }
    } catch (ClassNotFoundException ig) { }

    // 载荷上下文单例：不写死类名。Init.init(Context) 已经建好内层 DexClassLoader
    // （Init.loader()）；BaseDexClassLoader 构造时已自动扫描并 init 它（AwInit / BwInit /
    // 任意 `*Init`，只要提供 static init(Context)+context()）。这里再显式触发一次，
    // 兼容「DexClassLoader 在旧路径提前建好」或加载器实现不同的情况。
    if (!shellShim) {
      try {
        Class<?> ic = Class.forName("com.github.catvod.spider.Init", true, cl);
        Object inner = ic.getMethod("loader").invoke(null);
        if (inner instanceof ClassLoader) {
          try {
            inner.getClass().getMethod("ensurePayloadContext").invoke(inner);
          } catch (NoSuchMethodException ig) {
            // 非 BaseDexClassLoader（普通 jar）：没有上下文单例可初始化
          } catch (Throwable ig) {
            System.err.println("[payload-init] " + unwrap(ig));
          }
        }
      } catch (ClassNotFoundException ig) {
      } catch (NoSuchMethodException ig) {
      } catch (Throwable ig) {
        System.err.println("[payload-init] 触发失败: " + unwrap(ig));
      }
    }

    // 某第三方源壳 Rc 加密分支开关：merge.cn.yq 默认推翻为 true（HideUtils 占位）
    try {
      Class<?> cnCls = Class.forName("com.github.catvod.spider.merge.cn", true, cl);
      try {
        java.lang.reflect.Field yqF = cnCls.getField("yq");
        if (yqF.getType() == boolean.class) yqF.setBoolean(null, true);
      } catch (Throwable ig) { }
    } catch (ClassNotFoundException ig) { }

    return new Env(cl, app);
  }

  /**
   * 正式加载器建好后把桥的整套绑定**重绑**到它（`NativeBridgeMain.rebind`）。
   * 为什么必须（实测，勿回退）：改写产物「先写后建 loader」⇒ prepare 拿到的是临时加载器，
   * 而 init 把 resolver 捕获进壳类工厂 / EnvJni host loader / `Context.getClassLoader()`；
   * 不重绑时原生侧 `Context.getClassLoader()` 与 `Init.classLoader()` 不是同一个加载器，
   * jmethodID 对不上 → `Init->classLoader()` 仿真异常 → getLoader 崩 → 该源全空。
   * 桥不在/属性缺失 → 静默跳过（该 jar 按无桥方式运行）。
   */
  private static void armNativeBridge(File jar, ClassLoader cl) {
    try {
      Class<?> facade = Class.forName("com.winbox.nativebridge.NativeBridgeMain", true, cl);
      String workRoot = System.getProperty("tvbox.native.work");
      if (workRoot == null || workRoot.trim().isEmpty()) return;
      File workDir = new File(workRoot.trim(), jar.getName());
      facade.getMethod("rebind", File.class, File.class, ClassLoader.class).invoke(null, jar, workDir, cl);
    } catch (Throwable t) {
      System.err.println("[native-bridge] 正式加载器重绑失败（按已初始化状态继续）: " + t);
    }
  }

  /**
   * 反射调用原生桥门面（com.winbox.nativebridge.NativeBridgeMain）生成 native 方法改写类。
   * 桥实现与原生运行时（unidbg）都在 cl 的 URL 里；缺任何一样都静默跳过（该 jar 按无桥方式运行）。
   * @param jar        含 ARM .so 的蜘蛛 jar（转换产物）
   * @param patchedDir 改写产物目录（**正式加载器须在改写完成后创建**，见 setupEnv 注释）
   */
  private static void prepareNativeBridge(File jar, File patchedDir, ClassLoader cl) throws Exception {
    Class<?> facade;
    try {
      facade = Class.forName("com.winbox.nativebridge.NativeBridgeMain", true, cl);
    } catch (ClassNotFoundException e) {
      return; // 未安装原生运行时 → 原样运行
    }
    String workRoot = System.getProperty("tvbox.native.work");
    if (workRoot == null || workRoot.trim().isEmpty()) return;
    File workDir = new File(workRoot.trim(), jar.getName());
    if (!workDir.exists() && !workDir.mkdirs()) throw new java.io.IOException("mkdirs failed: " + workDir);
    Object report = facade
        .getMethod("prepare", File.class, File.class, File.class, ClassLoader.class)
        .invoke(null, jar, workDir, patchedDir, cl);
    if (report != null) System.err.println("[SpiderHost] " + report);
  }

  /**
   * 改写产物的状态戳（`<outDir>.ok`，落在 outDir 之外）里是否含当前 jar 的体积/时间。
   * 状态键形如 `<BRIDGE_REV>/<jarLength>/<jarMtime>/<soName>/<soSize>/<planHash>` —— 只比对 jar 段。
   */
  private static boolean stampMatchesJar(File outDir, File jar) {
    try {
      File stamp = new File(outDir.getAbsolutePath() + ".ok");
      if (!stamp.isFile()) return false;
      String s = new String(java.nio.file.Files.readAllBytes(stamp.toPath()), java.nio.charset.StandardCharsets.UTF_8);
      return s.contains("/" + jar.length() + "/" + jar.lastModified() + "/");
    } catch (Throwable t) {
      return false;
    }
  }

  /** 找第一个「内含 ARM/AArch64 .so」的 jar（只读 zip 条目头 20 字节判 ELF，不解压整包） */
  private static File nativeJarOf(String[] jars) {
    for (String j : jars) {
      File f = new File(j);
      if (!f.isFile()) continue;
      try (java.util.jar.JarFile jf = new java.util.jar.JarFile(f)) {
        java.util.Enumeration<java.util.jar.JarEntry> it = jf.entries();
        while (it.hasMoreElements()) {
          java.util.jar.JarEntry e = it.nextElement();
          if (e.isDirectory() || !e.getName().endsWith(".so")) continue;
          byte[] head = new byte[20];
          try (java.io.InputStream is = jf.getInputStream(e)) {
            int n = 0;
            while (n < head.length) {
              int r = is.read(head, n, head.length - n);
              if (r < 0) break;
              n += r;
            }
          }
          if (isArmElf(head)) return f;
        }
      } catch (Throwable ignore) { /* 非 zip / 读失败 → 跳过 */ }
    }
    return null;
  }

  /** JARs whose ARM library is downloaded by Java rather than embedded in assets. */
  private static File dynamicNativeJarOf(String[] jars) {
    // Use ASM reflectively; ordinary sources do not require the native runtime on their classpath.
    try {
      Class<?> bridge = Class.forName("com.winbox.nativebridge.NativeBridgeMain");
      Method detector = bridge.getMethod("hasNativeMethods", File.class);
      for (String j : jars) {
        File f = new File(j);
        if (f.isFile() && Boolean.TRUE.equals(detector.invoke(null, f))) return f;
      }
    } catch (Throwable ignored) { }
    return null;
  }

  /** ELF 头：AArch64(0xb7, ELF64) 或 ARM32(0x28, ELF32) */
  private static boolean isArmElf(byte[] d) {
    if (d.length < 20 || d[0] != 0x7f || d[1] != 'E' || d[2] != 'L' || d[3] != 'F') return false;
    int machine = (d[18] & 0xff) | ((d[19] & 0xff) << 8);
    return (d[4] == 2 && machine == 0xb7) || (d[4] == 1 && machine == 0x28);
  }

  /** 清空目录内容（保留目录），失败只打日志 */
  private static void clearDirQuietly(File dir) {
    try {
      File[] kids = dir.listFiles();
      if (kids == null) return;
      for (File k : kids) {
        if (k.isDirectory()) clearDirQuietly(k);
        if (!k.delete()) System.err.println("[native-bridge] 删除失败: " + k);
      }
    } catch (Throwable t) {
      System.err.println("[native-bridge] 清目录失败: " + t);
    }
  }

  private static void deleteQuietly(File f) {
    try {
      if (f.exists() && !f.delete()) System.err.println("[native-bridge] 删除失败: " + f);
    } catch (Throwable t) {
      System.err.println("[native-bridge] 删除失败: " + t);
    }
  }

  /**
   * 单次请求分发（一次性路径）：new 蜘蛛实例 → init → initApi → 调用方法。
   * 常驻路径走 SpiderPool（实例复用，见 serve）。
   * @param reason 失败原因容器（一次性路径传 null；serve 的失败由信封承载）
   */
  private static String dispatch(Env env, String cls, String method, String[] rest, StringBuilder reason) throws Exception {
    String ui = uiBridge(method, rest);
    if (ui != null) return ui;
    Object sp = newSpider(env, cls, rest);
    String result = dispatchMethod(sp, method, rest);
    return result == null ? "" : result;
  }


  /**
   * 桌面 UI 事件桥（配置中心 / 网盘登录等交互）：不创建蜘蛛实例，直接回宿主内存里的弹窗事件。
   *   __ui__       → 当前累积事件 JSON 数组（不清空；含 id 供 __uiInput__ 回填）
   *   __uiClear__  → 清空事件，返回 {"cleared":N}
   *   __uiClick__  → rest[1]=id、rest[2]=视图树节点下标（点击自绘弹窗按钮）
   *   __uiFill__   → rest[1]=id、rest[2]=节点下标、rest[3]=文本（给 EditText 填值，不提交）
   *   __uiInput__  → rest[1]=id、rest[2]=输入文本、rest[3]=which（-1 确定/-2 取消/-3 其他/>=0 列表项），
   *                  回填 EditText 并回调蜘蛛注册的 listener（见 android.app.UiEvents）
   * 与 android.app.UiEvents 的协议一一对应；事件列表在宿主 JVM 内是静态的，
   * 因此必须同一个常驻宿主内先 action、再 __ui__、再 __uiInput__（vbox_cli jvm-script 即为此设计）。
   */
  private static String uiBridge(String method, String[] rest) {
    try {
      if ("__build__".equals(method)) {
        // 设备模拟探针：不创建蜘蛛，直接回显 Build 指纹与默认 UA，便于验证 `-Dtvbox.device.*` / VBOX_HTTP_AGENT。
        return "{\"MODEL\":\"" + android.os.Build.MODEL
            + "\",\"BRAND\":\"" + android.os.Build.BRAND
            + "\",\"MANUFACTURER\":\"" + android.os.Build.MANUFACTURER
            + "\",\"DEVICE\":\"" + android.os.Build.DEVICE
            + "\",\"PRODUCT\":\"" + android.os.Build.PRODUCT
            + "\",\"HARDWARE\":\"" + android.os.Build.HARDWARE
            + "\",\"BOARD\":\"" + android.os.Build.BOARD
            + "\",\"FINGERPRINT\":\"" + android.os.Build.FINGERPRINT
            + "\",\"CPU_ABI\":\"" + android.os.Build.CPU_ABI
            + "\",\"SERIAL\":\"" + android.os.Build.SERIAL
            + "\",\"SDK_INT\":" + android.os.Build.VERSION.SDK_INT
            + ",\"RELEASE\":\"" + android.os.Build.VERSION.RELEASE
            + "\",\"httpAgent\":\"" + String.valueOf(System.getProperty("http.agent", ""))
            + "\"}";
      }
      if ("__ui__".equals(method)) {
        long waitMs = 0L;
        if (rest.length > 1 && rest[1] != null && !rest[1].trim().isEmpty()) {
          try { waitMs = Long.parseLong(rest[1].trim()); } catch (Throwable t) { waitMs = 0L; }
        }
        return waitMs > 0L ? android.app.UiEvents.waitJson(waitMs) : android.app.UiEvents.takeJson();
      }
      if ("__uiWait__".equals(method)) {
        String msS = rest.length > 1 ? rest[1] : "3000";
        String afterS = rest.length > 2 ? rest[2] : "0";
        long ms, after;
        try { ms = Long.parseLong(msS.trim()); } catch (Throwable t) { ms = 3000L; }
        try { after = Long.parseLong(afterS.trim()); } catch (Throwable t) { after = 0L; }
        return android.app.UiEvents.waitJsonAfter(after, ms);
      }
      if ("__uiClear__".equals(method)) return android.app.UiEvents.clearAll();
      if ("__uiDismiss__".equals(method)) {
        int id = 0;
        if (rest.length > 1 && rest[1] != null) {
          try { id = Integer.parseInt(rest[1].trim()); } catch (Throwable ignored) { }
        }
        return android.app.UiEvents.dismissById(id);
      }
      if ("__uiClick__".equals(method)) {
        String idS = rest.length > 1 ? rest[1] : "0";
        String idxS = rest.length > 2 ? rest[2] : "0";
        String label = rest.length > 3 ? rest[3] : null;
        int id, idx;
        try { id = Integer.parseInt(idS.trim()); } catch (Throwable t) { id = 0; }
        try { idx = Integer.parseInt(idxS.trim()); } catch (Throwable t) { idx = 0; }
        return android.app.UiEvents.click(id, idx, label);
      }
      if ("__uiFill__".equals(method)) {
        String idS = rest.length > 1 ? rest[1] : "0";
        String idxS = rest.length > 2 ? rest[2] : "0";
        String text = rest.length > 3 ? rest[3] : "";
        int id, idx;
        try { id = Integer.parseInt(idS.trim()); } catch (Throwable t) { id = 0; }
        try { idx = Integer.parseInt(idxS.trim()); } catch (Throwable t) { idx = 0; }
        return android.app.UiEvents.fill(id, idx, text);
      }
      if ("__uiInput__".equals(method)) {
        String idS = rest.length > 1 ? rest[1] : "0";
        String text = rest.length > 2 ? rest[2] : "";
        String whichS = rest.length > 3 ? rest[3] : "-1";
        int id, which;
        try { id = Integer.parseInt(idS.trim()); } catch (Throwable t) { id = 0; }
        try { which = Integer.parseInt(whichS.trim()); } catch (Throwable t) { which = -1; }
        return android.app.UiEvents.submit(id, text, which);
      }
    } catch (Throwable t) {
      return "{\"ok\":false,\"err\":\"" + String.valueOf(t).replace("\"", "'") + "\"}";
    }
    return null;
  }

  /** 方法分发（一次性/常驻共用）。rest[0]=ext(init 已消费)，real args 从 rest[1:] 取值。 */
  private static String dispatchMethod(Object sp, String method, String[] rest) throws Exception {
    String[] r = rest.length > 0 ? Arrays.copyOfRange(rest, 1, rest.length) : new String[0];
    if ("__diag__".equals(method)) {
      // 运行期类加载诊断：r[0]=类名（默认探测载荷的 com.github.catvod.spider.Proxy）。
      // 用于回答「同名类到底由哪个 ClassLoader 定义」——例如桌面替身为何没生效。
      return diagClassLoaders(sp, r);
    }
    if ("__proxydo__".equals(method)) {
      // 直接调用 com.github.catvod.spider.Proxy.getProxyUrlDo(url)，回显「哪个类的实现 + 生成什么 token」。
      // 与 Xfdh playerContent 对比，用来判断站点是否真的调用替身、以及替身返回的令牌格式。
      String url = (r.length > 0 && r[0] != null && !r[0].trim().isEmpty())
          ? r[0].trim() : "https://example.com/v/test.m3u8";
      Object inner = innerSpider(sp);
      ClassLoader cl = inner != null ? inner.getClass().getClassLoader() : SpiderHost.class.getClassLoader();
      Class<?> c = Class.forName("com.github.catvod.spider.Proxy", true, cl);
      Method m = c.getMethod("getProxyUrlDo", String.class);
      Object token = m.invoke(null, url);
      return "{\"declaringClass\":\"" + escJson(m.getDeclaringClass().getName())
          + "\",\"declaringLoader\":\"" + escJson(m.getDeclaringClass().getClassLoader())
          + "\",\"input\":\"" + escJson(url)
          + "\",\"token\":\"" + escJson(token) + "\"}";
    }
    if ("__v7dec__".equals(method)) {
      return v7dec(sp, r.length > 0 ? r[0] : "");
    }
    if ("__o0o0__".equals(method)) {
      Object inner = innerSpider(sp);
      if (inner == null) return "{\"err\":\"no inner spider\"}";
      Object out = inner.getClass()
          .getMethod("o0OoO0oO0oOoO0O0oO", String.class, org.json.JSONObject.class)
          .invoke(inner, r.length > 0 ? r[0] : "", new org.json.JSONObject());
      return String.valueOf(out);
    }
    if ("homeContent".equals(method)) {
      return (String) sp.getClass().getMethod("homeContent", boolean.class).invoke(sp, true);
    }
    if ("homeVideoContent".equals(method)) {
      return (String) sp.getClass().getMethod("homeVideoContent").invoke(sp);
    }
    if ("categoryContent".equals(method)) {
      HashMap<String, String> extend = new HashMap<String, String>();
      if (r.length > 2 && !r[2].isEmpty()) {
        for (String kv : r[2].split("&")) {
          int eq = kv.indexOf('=');
          if (eq > 0) {
            String k = kv.substring(0, eq);
            String v = kv.substring(eq + 1);
            try { k = java.net.URLDecoder.decode(k, "UTF-8"); } catch (Throwable ig) { }
            try { v = java.net.URLDecoder.decode(v, "UTF-8"); } catch (Throwable ig) { }
            extend.put(k, v);
          }
        }
      }
      return (String) sp.getClass().getMethod("categoryContent", String.class, String.class, boolean.class, HashMap.class)
          .invoke(sp, r.length > 0 ? r[0] : "", r.length > 1 ? r[1] : "1", true, extend);
    }
    if ("detailContent".equals(method)) {
      return (String) sp.getClass().getMethod("detailContent", List.class)
          .invoke(sp, Arrays.asList((r.length > 0 ? r[0] : "").split(",")));
    }
    if ("searchContent".equals(method)) {
      String wd = r.length > 0 ? r[0] : "";
      try {
        return (String) sp.getClass().getMethod("searchContent", String.class, boolean.class, String.class)
            .invoke(sp, wd, false, r.length > 1 ? r[1] : "1");
      } catch (NoSuchMethodException e) {
        return (String) sp.getClass().getMethod("searchContent", String.class, boolean.class).invoke(sp, wd, false);
      }
    }
    if ("playerContent".equals(method)) {
      List<String> vips = new ArrayList<String>();
      if (r.length > 2 && r[2] != null && !r[2].isEmpty()) {
        for (String v : r[2].split(",")) if (!v.trim().isEmpty()) vips.add(v.trim());
      }
      return (String) sp.getClass().getMethod("playerContent", String.class, String.class, List.class)
          .invoke(sp, r.length > 0 ? r[0] : "", r.length > 1 ? r[1] : "", vips);
    }
    if ("action".equals(method)) {
      Object ret = sp.getClass().getMethod("action", String.class).invoke(sp, r.length > 0 ? r[0] : "");
      return ret == null ? "" : String.valueOf(ret);
    }
    if ("liveContent".equals(method)) {
      return (String) sp.getClass().getMethod("liveContent", String.class).invoke(sp, r.length > 0 ? r[0] : "");
    }
    if ("proxy".equals(method)) {
      HashMap<String, String> params = new HashMap<String, String>();
      if (r.length > 0 && !r[0].isEmpty()) {
        try {
          Object ret0 = new com.google.gson.Gson().fromJson(r[0], new com.google.gson.reflect.TypeToken<java.util.Map<String, String>>() {}.getType());
          if (ret0 instanceof java.util.Map) params.putAll((java.util.Map<String, String>) ret0);
        } catch (Throwable ig) { }
      }
      Object ret = sp.getClass().getMethod("proxy", java.util.Map.class).invoke(sp, params);
      if (ret instanceof Object[]) {
        Object[] arr = (Object[]) ret;
        for (int k = 0; k < arr.length; k++) {
          if (arr[k] instanceof java.io.InputStream) {
            java.io.ByteArrayOutputStream bos = new java.io.ByteArrayOutputStream();
            try {
              byte[] buf = new byte[8192];
              int n;
              java.io.InputStream is = (java.io.InputStream) arr[k];
              while ((n = is.read(buf)) > 0) bos.write(buf, 0, n);
            } catch (Throwable ig) { }
            arr[k] = new String(bos.toByteArray(), java.nio.charset.StandardCharsets.UTF_8);
          }
        }
        ret = arr;
      }
      return ret == null ? "" : new com.google.gson.Gson().toJson(ret);
    }
    throw new IllegalArgumentException("unknown method: " + method);
  }

  /** 见 main 里的 `tvbox.blockExit` 说明。 */
  static final class ExitBlocker extends SecurityManager {
    @Override public void checkPermission(java.security.Permission perm) {
      // 加固壳除了 System.exit 还会调 `Process.killProcess(myPid())` 自杀（防调试），
      // 那条路径检查的是 RuntimePermission("manageProcess")；放行它就等于白拦，必须一并拒绝。
      if (perm instanceof RuntimePermission && "manageProcess".equals(perm.getName())) {
        throw new SecurityException("宿主拦截了 Process.killProcess（加固壳防调试路径）");
      }
      /* 其余权限检查一律放行 */
    }
    @Override public void checkPermission(java.security.Permission perm, Object context) {
      checkPermission(perm);
    }
    @Override public void checkExit(int status) {
      throw new SecurityException("宿主拦截了 System.exit(" + status + ")（加固壳防调试路径）");
    }
  }
}
