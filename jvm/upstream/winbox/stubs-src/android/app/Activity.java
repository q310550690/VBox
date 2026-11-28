package android.app;

import android.content.ComponentName;
import android.view.Window;

/**
 * Activity stub —— 前台活动。
 *
 * 桌面 TVBox 无真实 Activity，但 某第三方源系蜘蛛的弹幕初始化（ProxyOrigin.getan）会先
 * InitOrigin.getActivity() 拿 Activity，再 Activity.getWindow().getDecorView() 查找视图。
 * 若 getWindow() 返回 null（历史实现），则 getDecorView() 直接 NPE。
 * 这里返回一个非 null 空 Window，让视图遍历安全地走到"无结果"分支。
 */
public class Activity extends android.content.Context {

    private final Window window = new Window();
    private final Application application = new Application();

    public Application getApplication() {
        return application;
    }

    public Activity() {
        super();
    }

    public void runOnUiThread(Runnable action) {
    }

    public void finish() {
    }

    public Window getWindow() {
        return window;
    }

    /**
     * InitOrigin.getActivity() 会调用 {@code activity.getComponentName().getClassName()}
     * 打日志。需返回非 null ComponentName（否则 .getClassName() NPE）。
     */
    public ComponentName getComponentName() {
        return new ComponentName("com.github.tvbox.osc", "com.github.tvbox.osc.Main");
    }

    /**
     * 
     * 盘搜/网盘族蜘蛛（实测 小米订阅 `csp_MiSou`）在 detailContent 的**类初始化**里调用
     * `Activity.requestPermissions(String[], int)`（写外部存储前向系统申请权限，API 23+）；
     * 桩里缺这个方法 → `NoSuchMethodError` → `ExceptionInInitializerError` → 详情整体失败
     * （现象：搜索结果能出来、点进去详情空/自动跳全源搜索）。
     * 桌面版无运行时权限模型（也不是 Activity）→ 空实现即可（等价于"已授权"）。
     */
    public void requestPermissions(String[] permissions, int requestCode) {
    }

    /**
     * 配置中心（嗷呜 AAConfig）的弹窗前置检查：DialogX 风格的自绘弹窗在 show 前会判断
     * {@code activity.isFinishing() || activity.isDestroyed()}，两者缺一即
     * {@code NoSuchMethodError}，而载荷把它 catch 成一行 Toast 后静默返回 →
     * 表现为「配置中心点了没反应、没有任何弹窗」。
     *
     * 桌面没有 Activity 生命周期，永远处于"可用"状态：返回 false。
     */
    public boolean isFinishing() {
        return false;
    }

    /** 同上；桌面 Activity 永不销毁。 */
    public boolean isDestroyed() {
        return false;
    }

    /**
     * 弹窗框架会先 findViewById 找宿主视图（用于定位/取背景）；桌面桩没有真实视图树，
     * 返回 null（框架内部对 null 有分支，等价"找不到"）。
     */
    public android.view.View findViewById(int id) {
        return null;
    }

    /** 部分蜘蛛会 startActivity 拉系统页面（如网盘授权）；桌面无 Activity 栈，no-op。 */
    public void startActivity(android.content.Intent intent) {
    }

    /** 运行时权限查询：桌面等价"全部已授予"（PackageManager.PERMISSION_GRANTED = 0）。 */
    public int checkSelfPermission(String permission) {
        return 0;
    }
}
