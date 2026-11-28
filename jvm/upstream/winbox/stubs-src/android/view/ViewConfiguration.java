package android.view;

import android.content.Context;

/** ViewConfiguration stub —— 手势阈值。桌面无触摸设备，返回 Android 默认量级。 */
public class ViewConfiguration {

    public ViewConfiguration() { }

    public static ViewConfiguration get(Context context) { return HOLDER; }

    private static final ViewConfiguration HOLDER = new ViewConfiguration();

    public int getScaledTouchSlop() { return 8; }

    public int getScaledDoubleTapSlop() { return 100; }

    public int getScaledMinimumFlingVelocity() { return 50; }

    public int getScaledMaximumFlingVelocity() { return 8000; }

    public int getScaledEdgeSlop() { return 16; }

    public int getScaledPagingTouchSlop() { return 16; }

    public int getScaledWindowTouchSlop() { return 16; }

    public int getScaledHoverSlop() { return 4; }

    public static int getTouchSlop() { return 8; }

    public static int getLongPressTimeout() { return 500; }

    public static int getTapTimeout() { return 100; }

    public static int getDoubleTapTimeout() { return 300; }

    public boolean hasPermanentMenuKey() { return false; }

    public boolean shouldShowMenuShortcutsWhenKeyboardPresent() { return false; }
}
