package android.view;

import android.graphics.Insets;

/**
 * WindowInsets stub —— 系统栏/刘海/IME 边距。桌面无系统栏，一律返回 NONE。
 * 嵌套类 Type 是 API 30+ 的静态入口（payload 以 android/view/WindowInsets$Type.statusBars() 引用）。
 */
public class WindowInsets {

    public static final WindowInsets CONSUMED = new WindowInsets();

    public WindowInsets() { }

    public Insets getInsets(int typeMask) { return Insets.NONE; }

    public Insets getInsetsIgnoringVisibility(int typeMask) { return Insets.NONE; }

    public boolean isVisible(int typeMask) { return true; }

    public WindowInsets consumeSystemWindowInsets() { return this; }

    public boolean isConsumed() { return false; }

    public WindowInsets replaceSystemWindowInsets(int left, int top, int right, int bottom) { return this; }

    public static final class Type {

        private Type() { }

        public static int statusBars() { return 1; }

        public static int navigationBars() { return 2; }

        public static int captionBar() { return 4; }

        public static int systemBars() { return 7; }

        public static int ime() { return 8; }

        public static int displayCutout() { return 16; }

        public static int mandatorySystemGestures() { return 32; }

        public static int systemGestures() { return 64; }

        public static int tappableElement() { return 128; }

        public static int all() { return -1; }
    }
}
