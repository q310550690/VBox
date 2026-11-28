package android.content.res;

/** ColorStateList stub —— 状态色（文字/背景按下态）。 */
public class ColorStateList {

    private final int defaultColor;

    public ColorStateList(int[][] states, int[] colors) {
        int def = 0;
        if (colors != null && colors.length > 0) def = colors[colors.length - 1];
        this.defaultColor = def;
    }

    public ColorStateList(int color) { this.defaultColor = color; }

    public static ColorStateList valueOf(int color) { return new ColorStateList(color); }

    public static ColorStateList valueOf(int[][] states, int[] colors) {
        return new ColorStateList(states, colors);
    }

    public int getDefaultColor() { return defaultColor; }

    public int getColorForState(int[] stateSet, int defaultColor) {
        return this.defaultColor != 0 ? this.defaultColor : defaultColor;
    }

    public boolean isStateful() { return false; }
    public boolean isOpaque() { return (defaultColor >>> 24) == 0xFF; }

    public ColorStateList withAlpha(int alpha) {
        return new ColorStateList((defaultColor & 0x00FFFFFF) | ((alpha & 0xFF) << 24));
    }
}
