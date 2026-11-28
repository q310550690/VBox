package android.content.res;

/**
 * Resources stub（蜘蛛读 getString/getIdentifier；桌面版返回中性值）。
 * 自绘 UI 会拿 getConfiguration/getTheme 做深色模式与尺寸分支，
 * 这里给非 null 的默认配置（横屏 1920x1080/160dpi）与空 Theme。
 */
public class Resources {

    /** 主题（Resources$Theme）：自绘 UI resolveAttribute 取不到值就走默认分支。 */
    public static class Theme {
        public Theme() { }

        public boolean resolveAttribute(int resid, android.util.TypedValue outValue, boolean resolveRefs) {
            return false;
        }

        public void applyStyle(int resId, boolean force) { }

        public void setTo(Theme other) { }

        public Theme getTheme() { return this; }

        public int getChangingConfigurations() { return 0; }

        public android.graphics.drawable.Drawable getDrawable(int id) { return null; }

        public int getColor(int id, int defValue) { return defValue; }
    }

    private final Theme theme = new Theme();

    public Resources() { }

    public Theme newTheme() { return theme; }

    public void updateConfiguration(Configuration config, android.util.DisplayMetrics metrics) { }

    public static Resources getSystem() { return new Resources(); }

    public Configuration getConfiguration() {
        Configuration c = new Configuration();
        c.orientation = Configuration.ORIENTATION_LANDSCAPE;
        c.screenWidthDp = 1920;
        c.screenHeightDp = 1080;
        c.smallestScreenWidthDp = 1080;
        c.densityDpi = 160;
        c.fontScale = 1f;
        return c;
    }

    public String getString(int id) { return ""; }

    public String getString(int id, Object... formatArgs) { return ""; }

    public String[] getStringArray(int id) { return new String[0]; }

    public CharSequence getText(int id) { return ""; }

    public CharSequence getText(int id, CharSequence def) { return def == null ? "" : def; }

    public int getIdentifier(String name, String defType, String defPackage) { return 0; }

    public String getResourceName(int resid) { return ""; }

    public String getResourcePackageName(int resid) { return ""; }

    public String getResourceTypeName(int resid) { return ""; }

    public String getResourceEntryName(int resid) { return ""; }

    public android.util.DisplayMetrics getDisplayMetrics() { return new android.util.DisplayMetrics(); }

    public float getDimension(int id) { return 0f; }

    public int getDimensionPixelSize(int id) { return 0; }

    public int getDimensionPixelOffset(int id) { return 0; }

    public int getColor(int id) { return 0; }

    public int getColor(int id, Theme theme) { return 0; }

    public ColorStateList getColorStateList(int id) { return null; }

    public ColorStateList getColorStateList(int id, Theme theme) { return null; }

    public int getInteger(int id) { return 0; }

    public boolean getBoolean(int id) { return false; }

    public android.graphics.drawable.Drawable getDrawable(int id) { return null; }

    public android.graphics.drawable.Drawable getDrawable(int id, Theme theme) { return null; }

    public android.graphics.drawable.Drawable getDrawableForDensity(int id, int density) { return null; }

    public android.util.TypedValue resolveValue() { return null; }

    public String getQuantityString(int id, int quantity) { return ""; }

    public String getQuantityString(int id, int quantity, Object... formatArgs) { return ""; }
}
