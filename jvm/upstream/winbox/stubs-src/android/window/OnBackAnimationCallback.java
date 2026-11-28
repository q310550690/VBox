package android.window;

/** API 34 回退动画回调桩：接口类常量解析保底，默认空实现。 */
public interface OnBackAnimationCallback extends OnBackInvokedCallback {

    default void onBackStarted(BackEvent backEvent) {
    }

    default void onBackProgressed(BackEvent backEvent) {
    }

    default void onBackCancelled() {
    }
}
