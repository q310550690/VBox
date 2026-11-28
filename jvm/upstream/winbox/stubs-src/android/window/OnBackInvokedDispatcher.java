package android.window;

/**
 * OnBackInvokedDispatcher stub —— API 33 back 回调注册器。
 * Window.getOnBackInvokedDispatcher() 返回它；桌面立即吞掉注册。
 */
public interface OnBackInvokedDispatcher {

    int PRIORITY_DEFAULT = 0;
    int PRIORITY_OVERLAY = 10;
    int PRIORITY_SYSTEM = -10;

    void registerOnBackInvokedCallback(int priority, OnBackInvokedCallback callback);

    void unregisterOnBackInvokedCallback(OnBackInvokedCallback callback);
}
