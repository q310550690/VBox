package com.github.catvod.spider;

import java.lang.reflect.Method;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.util.Base64;
import java.util.Map;

/**
 * 桌面替身：载荷内的 {@code com.github.catvod.spider.Proxy}。
 *
 * <p>为什么需要它：aowu 这类加固种 jar 的载荷里，站点（Xfdh / 玩偶 等 12 个）通过
 * {@code Proxy.getProxyUrlDo(url)} 生成 {@code http://127.0.0.1:2626/proxyurl/<token>}，
 * Android 上该地址由 jar 内 Go 管理器（GoManager / MyProxy）解析回真实 CDN 地址。
 * 桌面没有可执行的 Go 运行时（Go 库是 32 位 ARM ELF，unidbg 无法承载 Go runtime），
 * 因此这里把 token 改成「URL 的 URL-safe base64」，由宿主进程内的 Rust 服务
 * （见 {@code crates/vbox_jvm/src/proxyurl.rs}）直接 302 到原始 CDN 地址。
 *
 * <p>类加载顺序：本类在 {@code stubs.jar}（框架加载器）里，载荷的 DexClassLoader
 * parent-first 解析时会命中本类，从而覆盖载荷自带的同名实现；shell 的 mini Proxy
 * 也会被覆盖，但它的 {@code proxy(Map)} 语义（站点级本地代理分发）由下面的
 * {@link #proxy(Map)} 转发到宿主 {@code SpiderHost.siteProxy} 保持可用。
 *
 * <p>可调参数（宿主 spawn 时注入 / 诊断用）：
 * <ul>
 *   <li>{@code -Dtvbox.proxyurl.port}：代理端口（默认 2626，由 Rust 服务实际监听端口决定）；</li>
 *   <li>{@code -Dtvbox.proxyurl.enabled=false}：关闭（地址仍按旧格式给出，播放会 404）；</li>
 *   <li>{@code -Dtvbox.proxyurl.token=md5}：回退旧的 32 位 hex token（仅排查用）。</li>
 * </ul>
 */
public final class Proxy {

    /** 与载荷同名同类型的字段：保持类形态兼容（载荷内部只引用自身，这里留作防御）。 */
    public int oOo0Oo0oO0oOoO0O0oO;
    public Method o0OoO0oO0oOoO0O0oO;
    public int O0OoO0OoOoOo0oO0oO;

    private static volatile boolean initialized;
    private static volatile int port = 2626;
    private static final boolean ENABLED =
            !"false".equalsIgnoreCase(System.getProperty("tvbox.proxyurl.enabled", "true"));
    private static final boolean BASE64_TOKEN =
            !"md5".equalsIgnoreCase(System.getProperty("tvbox.proxyurl.token", "base64"));

    static {
        // 诊断：当载荷代码解析到桌面替身时打印一次（用于确认 parent-first shadow 生效）。
        System.err.println("[catvod-proxy] 桌面替身已加载 classloader=" + Proxy.class.getClassLoader());
    }

    private Proxy() {}

    /** 初始化：读取宿主注入的端口（幂等，JS/Java 侧都可能重复调用）。 */
    public static void init() {
        if (initialized) {
            return;
        }
        synchronized (Proxy.class) {
            if (initialized) {
                return;
            }
            int value = 2626;
            try {
                String raw = System.getProperty("tvbox.proxyurl.port");
                if (raw != null && !raw.trim().isEmpty()) {
                    value = Integer.parseInt(raw.trim());
                }
            } catch (Throwable ignored) {
                // 保持默认端口
            }
            port = value;
            initialized = true;
            System.err.println("[catvod-proxy] 桌面 Go 兼容服务端口: " + port
                    + (ENABLED ? "" : "（已关闭）"));
        }
    }

    public static int getPort() {
        init();
        return port;
    }

    public static String getUrl() {
        return getUrl(false);
    }

    /** 宿主 Java 代理（com.github.catvod.Proxy）已注册时优先返回它的端口。 */
    private static int hostProxyPort() {
        try {
            Class<?> hostProxy = Class.forName("com.github.catvod.Proxy");
            Object value = hostProxy.getMethod("getPort").invoke(null);
            if (value instanceof Integer) {
                int port = (Integer) value;
                if (port > 0) {
                    return port;
                }
            }
        } catch (Throwable ignored) {
            // 宿主代理不可用（如仅做静态反编译分析），退回 Go 兼容服务端口
        }
        return -1;
    }

    /**
     * @param local true 表示本机地址（Android 上 false 会给局域网 IP）；桌面只有本机，两者一致。
     */
    public static String getUrl(boolean local) {
        init();
        int hostPort = hostProxyPort();
        return "http://127.0.0.1:" + (hostPort > 0 ? hostPort : getPort());
    }

    /**
     * 生成站点播放地址：{@code <base>/proxy?do=<key>}。
     *
     * <p>Android 原实现返回 2626 上的 {@code /proxyurl/<token>}，由 Go 管理器解析；
     * 桌面没有 Go 运行时时改为宿主 Java 代理（{@code com.github.catvod.Proxy}）的 {@code /proxy}
     * 路由，由 {@code SpiderHost.siteProxy} 调站点静态 {@code proxy(Map)} 处理。
     * 载荷会在返回串后直接追加 {@code &id=...&type=...}，因此必须带查询参数而不能是路径 token。
     *
     * <p>如需恢复 {@code /proxyurl/<token>} 形式（配合设置页的 Go 兼容服务），可设置
     * {@code -Dtvbox.proxyurl.mode=token}。
     */
    public static String getProxyUrlDo(String key) {
        init();
        String target = key == null ? "" : key.trim();
        if ("token".equalsIgnoreCase(System.getProperty("tvbox.proxyurl.mode", "host"))) {
            String token = BASE64_TOKEN ? base64Url(target) : md5Hex(target);
            System.err.println("[catvod-proxy] getProxyUrlDo mode=" + (BASE64_TOKEN ? "base64" : "md5")
                    + " urlLen=" + target.length() + " tokenLen=" + token.length());
            return getUrl(true) + "/proxyurl/" + token;
        }
        System.err.println("[catvod-proxy] getProxyUrlDo host-proxy do=" + target);
        return getUrl(true) + "/proxy?do=" + urlEncode(target);
    }

    private static String urlEncode(String text) {
        try {
            return java.net.URLEncoder.encode(text, "UTF-8");
        } catch (Throwable t) {
            return text;
        }
    }

    /**
     * 站点级本地代理分发（壳 native 通过 DexNative.proxyInvoke 反射调用本方法）。
     *
     * <p>桌面链路：反射宿主 {@code SpiderHost.siteProxy(params)}，由它按 {@code do}/{@code siteKey}
     * 找到已加载的真实蜘蛛，调用其静态 {@code proxy(Map)}（Xxxg/Xfdh/Hxq 等播放代理的真实实现）。
     */
    public static Object[] proxy(Map<String, String> params) {
        try {
            Class<?> host = Class.forName("SpiderHost");
            Method method = host.getMethod("siteProxy", Map.class);
            Object result = method.invoke(null, params);
            return result instanceof Object[] ? (Object[]) result : null;
        } catch (Throwable t) {
            System.err.println("[catvod-proxy] 站点代理分发失败: " + t);
            return null;
        }
    }

    /** 载荷里可能存在的方法引用（无实际语义，保留签名避免 NoSuchMethodError）。 */
    public void o0OoO0oO0oOoO0O0oO() {
        // no-op
    }

    private static String base64Url(String text) {
        return Base64.getUrlEncoder()
                .withoutPadding()
                .encodeToString(text.getBytes(StandardCharsets.UTF_8));
    }

    private static String md5Hex(String text) {
        try {
            MessageDigest digest = MessageDigest.getInstance("MD5");
            byte[] bytes = digest.digest(text.getBytes(StandardCharsets.UTF_8));
            StringBuilder sb = new StringBuilder(bytes.length * 2);
            for (byte b : bytes) {
                sb.append(Character.forDigit((b >> 4) & 0xf, 16));
                sb.append(Character.forDigit(b & 0xf, 16));
            }
            return sb.toString();
        } catch (Throwable t) {
            return text.hashCode() == 0 ? "" : Integer.toHexString(text.hashCode());
        }
    }
}
