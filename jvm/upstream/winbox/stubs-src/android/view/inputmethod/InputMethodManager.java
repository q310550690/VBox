package android.view.inputmethod;

import android.os.IBinder;
import android.view.View;

/**
 * InputMethodManager stub —— 自绘搜索框在 EditText 聚焦时会请求软键盘；
 * 桌面无 IME，所有请求返回 false（调用方通常忽略）。
 */
public class InputMethodManager {

    public static final int SHOW_IMPLICIT = 1;
    public static final int SHOW_FORCED = 2;
    public static final int HIDE_IMPLICIT_ONLY = 1;
    public static final int HIDE_NOT_ALWAYS = 2;

    public InputMethodManager() { }

    public boolean hideSoftInputFromWindow(IBinder windowToken, int flags) { return false; }

    public boolean showSoftInput(View view, int flags) { return false; }

    public boolean isActive() { return false; }

    public boolean isActive(View view) { return false; }

    public boolean isAcceptingText() { return false; }

    public void toggleSoftInput(int showFlags, int hideFlags) { }

    public void restartInput(View view) { }

    public void hideSoftInputFromInputMethod(IBinder token, int flags) { }
}
