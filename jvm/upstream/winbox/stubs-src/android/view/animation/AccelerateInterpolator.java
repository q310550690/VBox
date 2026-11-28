package android.view.animation;

/** AccelerateInterpolator stub —— 加速插值（绘制进度动画常用）。 */
public class AccelerateInterpolator implements Interpolator {

    private final float factor;

    public AccelerateInterpolator() { this(1f); }

    public AccelerateInterpolator(float factor) { this.factor = factor; }

    public AccelerateInterpolator(android.content.Context context, android.util.AttributeSet attrs) {
        this.factor = 1f;
    }

    @Override
    public float getInterpolation(float input) {
        float f = factor;
        return f == 1f ? input * input : (float) Math.pow(input, 2 * f);
    }
}
