package android.view;

/**
 * Window stub —— 窗口对象。
 *
 * 桌面 TVBox 无 UI 窗口，但 某第三方源系蜘蛛的弹幕初始化（ProxyOrigin.getan）会走
 * Activity.getWindow().getDecorView() 遍历视图树查找 TextView。为让这条链不 NPE，
 * 这里给 getDecorView() 一个空 View（非 null、非 ViewGroup 非 TextView）——
 * 递归查找会直接返回空结果，等价"桌面上没有弹幕 UI"。
 */
public class Window {

    private android.graphics.drawable.Drawable background;

    public Window() {
    }

    public void setFlags(int flags, int mask) {
    }

    public void setFormat(int format) {
    }

    public void addFlags(int flags) {
    }

    /**
     * 根视图。返回非 null 的空 View：蜘蛛的 findView 遍历会因"既非 ViewGroup
     * 也非 TextView"而立即返回空列表，不会递归也不会 NPE。
     */
    public View getDecorView() {
        return new View();
    }

    private WindowManager.LayoutParams attributes = new WindowManager.LayoutParams();
    private final android.window.OnBackInvokedDispatcher backDispatcher =
            new android.window.OnBackInvokedDispatcher() {
                @Override
                public void registerOnBackInvokedCallback(int priority,
                        android.window.OnBackInvokedCallback callback) {
                }

                @Override
                public void unregisterOnBackInvokedCallback(android.window.OnBackInvokedCallback callback) {
                }
            };

    public void clearFlags(int flags) { }

    public WindowManager.LayoutParams getAttributes() { return attributes; }

    public void setAttributes(WindowManager.LayoutParams params) {
        if (params != null) attributes = params;
    }

    public android.window.OnBackInvokedDispatcher getOnBackInvokedDispatcher() {
        return backDispatcher;
    }

    public void setBackgroundDrawable(android.graphics.drawable.Drawable drawable) { this.background = drawable; }

    public android.graphics.drawable.Drawable getBackground() { return background; }

    public void setLayout(int width, int height) { }

    public void setNavigationBarColor(int color) { }

    public void setNavigationBarContrastEnforced(boolean enforceContrast) { }

    public void setSoftInputMode(int mode) { }

    public void setStatusBarColor(int color) { }

    public void setStatusBarContrastEnforced(boolean enforceContrast) { }

    public void setDimAmount(float amount) { }

    public void setGravity(int gravity) { }

    public void setWindowAnimations(int resId) { }


}
