package android.content.res;

/** Configuration stub —— 设备配置（蜘蛛只用 orientation/screen 尺寸做分支）。 */
public class Configuration {

    public static final int ORIENTATION_UNDEFINED = 0;
    public static final int ORIENTATION_PORTRAIT = 1;
    public static final int ORIENTATION_LANDSCAPE = 2;
    public static final int ORIENTATION_SQUARE = 3;

    public static final int UI_MODE_NIGHT_NO = 1;
    public static final int UI_MODE_NIGHT_YES = 32;

    public int orientation = ORIENTATION_UNDEFINED;
    public int screenWidthDp;
    public int screenHeightDp;
    public int densityDpi;
    public float fontScale = 1f;
    public int uiMode;
    public int keyboard;
    public int keyboardHidden;
    public int hardKeyboardHidden;
    public int navigation;
    public int navigationHidden;
    public int touchscreen;
    public int mcc;
    public int mnc;
    public int screenLayout;
    public int smallestScreenWidthDp;
    public java.util.Locale locale = java.util.Locale.getDefault();

    public Configuration() { }
    public Configuration(Configuration o) { setTo(o); }

    public void setTo(Configuration o) {
        if (o == null) return;
        orientation = o.orientation;
        screenWidthDp = o.screenWidthDp;
        screenHeightDp = o.screenHeightDp;
        densityDpi = o.densityDpi;
        fontScale = o.fontScale;
        uiMode = o.uiMode;
        keyboard = o.keyboard;
        keyboardHidden = o.keyboardHidden;
        hardKeyboardHidden = o.hardKeyboardHidden;
        navigation = o.navigation;
        navigationHidden = o.navigationHidden;
        touchscreen = o.touchscreen;
        mcc = o.mcc;
        mnc = o.mnc;
        screenLayout = o.screenLayout;
        smallestScreenWidthDp = o.smallestScreenWidthDp;
        locale = o.locale;
    }

    public static boolean needNewResources(int configChanges, int interestingChanges) {
        return (configChanges & interestingChanges) != 0;
    }

    @Override
    public String toString() { return "Configuration{orientation=" + orientation + "}"; }
}
