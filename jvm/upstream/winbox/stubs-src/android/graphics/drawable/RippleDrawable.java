package android.graphics.drawable;

/** RippleDrawable stub —— 水波纹点击反馈（自绘 UI 按钮背景）。 */
public class RippleDrawable extends LayerDrawable {

    public RippleDrawable(android.content.res.ColorStateList color, Drawable content, Drawable mask) {
        super(new Drawable[]{content});
    }

    public void setColor(android.content.res.ColorStateList color) { }
    public void setRadius(float radius) { }
}
