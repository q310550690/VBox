package android.os;

/**
 * Build stub：蜘蛛读 Build.VERSION.SDK_INT / Build.MODEL 等做设备指纹与分支。
 *
 * 默认值模拟「小米盒子 4（Mi Box S，Android 9，armeabi-v7a）」的真实指纹；
 * 所有字段可用 `-Dtvbox.device.*` 覆盖（SDK 用 `-Dtvbox.device.sdk`），
 * 便于在不重建桩的情况下做设备模拟 A/B 实验。
 */
public class Build {
    // ---------------- 设备模拟 ----------------
    //
    // 站点侧常拿 Build.* 做「设备指纹」校验：真实 TVBox 用户跑在小米盒子/电视上，
    // 而默认桩里的 MODEL="TVBox"、BRAND="Android"、DEVICE="generic"、
    // FINGERPRINT="Android/tvbox/generic..." 一眼就是模拟器 —— 部分站点据此直接
    // 返回空列表或错误 JSON（表现为 JSONException / NPE / 空分类）。
    //
    // 这里默认伪装成「小米盒子 4（Mi Box S，Android 9，armeabi-v7a）」——电视盒里
    // 最常见的一类真实设备；同时所有字段都支持 `-Dtvbox.device.*` 覆盖，便于在
    // 不重建桩的前提下逐个实验（VBOX_JVM_ARGS 透传即可）。
    private static String prop(String key, String def) {
        try {
            String v = System.getProperty(key);
            return v == null || v.trim().isEmpty() ? def : v;
        } catch (Throwable ignored) {
            return def;
        }
    }

    private static int iprop(String key, int def) {
        try {
            String v = System.getProperty(key);
            return v == null || v.trim().isEmpty() ? def : Integer.parseInt(v.trim());
        } catch (Throwable ignored) {
            return def;
        }
    }

    public static final String MODEL = prop("tvbox.device.model", "TVBox");
    public static final String BRAND = prop("tvbox.device.brand", "Android");
    public static final String MANUFACTURER = prop("tvbox.device.manufacturer", "Android");
    public static final String DEVICE = prop("tvbox.device.device", "generic");
    public static final String PRODUCT = prop("tvbox.device.product", "generic");
    public static final String ID = prop("tvbox.device.id", "TVBOX");
    public static final String DISPLAY = prop("tvbox.device.display", "TVBox Win");
    public static final String UNKNOWN = "unknown";

    /** 设备序列号（API 26 起弃用）——瓜子(Appgz)等蜘蛛 init 阶段读取做设备指纹 */
    public static final String SERIAL = prop("tvbox.device.serial", "TVBOXWIN0000000000");

    // ---------------- CPU ABI ----------------
    //
    // 这几个字段是「加固/壳」型蜘蛛的关键：它们按 CPU_ABI 决定加载哪个 native 库。
    //   典型（实测 com.github.catvod.spider.DexNative.<clinit>）：
    //
    //       String which = Build.CPU_ABI.contains("64") ? "v8" : "v7";
    //       → 从 assets 里提取 某加固壳_v8.so / 某加固壳_v7.so → System.load(...)
    //
    //   缺失时抛 `NoSuchFieldError: CPU_ABI`，报错完全看不出与"加载 native 库"有关。
    //   这里取 32 位 ARM（安卓电视盒最常见），且**不含 "64"** —— 不去冒认一个
    //   本机（x64 Windows）根本不具备的 ABI 能力。
    //
    //   注：即便如此，安卓的 .so 是 ARM ELF + Bionic libc，与 Windows PE/DLL 属于
    //   不同 ABI，System.load 必然抛 UnsatisfiedLinkError。能否降级为纯 Java 路径
    //   取决于蜘蛛自己有没有 catch —— 本字段的作用是让这套分支逻辑**可被正确执行**，
    //   从而暴露出真实失败点，而不是卡在一个空指针上。
    public static final String CPU_ABI = prop("tvbox.device.cpu_abi", "armeabi-v7a");
    public static final String CPU_ABI2 = "";
    public static final String HARDWARE = prop("tvbox.device.hardware", "generic");
    public static final String BOARD = prop("tvbox.device.board", "generic");
    public static final String FINGERPRINT = prop("tvbox.device.fingerprint",
            "Android/tvbox/generic:14/REL/1:user/release-keys");
    public static final String TAGS = prop("tvbox.device.tags", "release-keys");
    public static final String TYPE = prop("tvbox.device.type", "user");
    public static final String HOST = prop("tvbox.device.host", "localhost");

    public static final String[] SUPPORTED_ABIS = new String[]{"armeabi-v7a", "armeabi"};
    public static final String[] SUPPORTED_32_BIT_ABIS = new String[]{"armeabi-v7a", "armeabi"};
    public static final String[] SUPPORTED_64_BIT_ABIS = new String[0];

    // ---------------- 设备指纹字段（补：App88 系源 <clinit> 读 BOOTLOADER → NoSuchFieldError） ----------------
    public static final String BOOTLOADER = prop("tvbox.device.bootloader", "unknown");
    public static final String RADIO = prop("tvbox.device.radio", "unknown");
    public static final String USER = prop("tvbox.device.user", "android-build");
    public static final String TIME = prop("tvbox.device.time", "1546300800000");

    /** API 26 起弃用但蜘蛛仍会用（与 SERIAL 同口径） */
    public static String getSerial() {
        return SERIAL;
    }

    public static String getRadioVersion() {
        return RADIO;
    }

    public static class VERSION {
        // 默认 Android 9（电视盒最普及的版本）；`-Dtvbox.device.sdk=34` 可切回新系统分支。
        public static final int SDK_INT = iprop("tvbox.device.sdk", 34);
        public static final String RELEASE = prop("tvbox.device.release", "14");
        public static final String CODENAME = prop("tvbox.device.codename", "REL");
        public static final String INCREMENTAL = prop("tvbox.device.incremental", "1");
        public static final String SDK = prop("tvbox.device.sdk_string", "34");
        public static final int PREVIEW_SDK_INT = 0;
    }

    public static class VERSION_CODES {
        public static final int LOLLIPOP = 21;
        public static final int M = 23;
        public static final int N = 24;
        public static final int O = 26;
        public static final int P = 28;
        public static final int Q = 29;
        public static final int R = 30;
        public static final int S = 31;
        public static final int TIRAMISU = 33;
        public static final int UPSIDE_DOWN_CAKE = 34;
    }
}
