package android.graphics.drawable;

/**
 * GradientDrawable stub —— 消除 某第三方源后台线程（merge/A → cn）加载该 class 时的
 * NoClassDefFoundError 噪声。方法与 Android SDK 签名对齐，全部 no-op 默认返回。
 */
public class GradientDrawable extends Drawable {

    public enum Orientation {
        TOP_BOTTOM, TR_BL, RIGHT_LEFT, BR_TL, BOTTOM_TOP, BL_TR, LEFT_RIGHT, TL_BR
    }

    private int solidColor = 0;
    private int[] gradientColors;
    private float cornerRadius = 0f;
    private int strokeWidth = 0;
    private int strokeColor = 0;

    public GradientDrawable() { }
    public GradientDrawable(Orientation orientation, int[] colors) { this.gradientColors = colors; }

    public int getShape() { return 0; }
    public void setShape(int shape) { }
    public void setGradientType(int gradient) { }
    public void setColor(int color) { this.solidColor = color; }
    public void setColors(int[] colors) { this.gradientColors = colors; }
    public void setStroke(int width, int color) { this.strokeWidth = width; this.strokeColor = color; }
    public void setStroke(int width, int color, float dashWidth, float dashGap) {
        this.strokeWidth = width;
        this.strokeColor = color;
    }
    public void setSize(int width, int height) { }
    public void setCornerRadius(float radius) { this.cornerRadius = radius; }
    public void setCornerRadii(float[] radii) {
        if (radii != null && radii.length > 0) this.cornerRadius = radii[0];
    }
    public void setOrientation(Orientation orientation) { }
    public void setUseLevel(boolean useLevel) { }

    /** 供 UiEvents 序列化（非 Android 公开 API）。 */
    public int getColor() { return solidColor; }
    public int[] getColors() { return gradientColors; }
    public float getCornerRadius() { return cornerRadius; }
    public int getStrokeWidth() { return strokeWidth; }
    public int getStrokeColor() { return strokeColor; }

    @Override public android.graphics.drawable.Drawable mutate() { return this; }
    public android.graphics.drawable.Drawable getCurrent() { return this; }
}