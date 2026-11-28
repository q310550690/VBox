package android.view.animation;

/** DecelerateInterpolator stub —— 减速插值。 */
public class DecelerateInterpolator implements Interpolator {

    private final float factor;

    public DecelerateInterpolator() { this(1f); }

    public DecelerateInterpolator(float factor) { this.factor = factor; }

    public DecelerateInterpolator(android.content.Context context, android.util.AttributeSet attrs) {
        this.factor = 1f;
    }

    @Override
    public float getInterpolation(float input) {
        float f = factor;
        if (f == 1f) return 1f - (1f - input) * (1f - input);
        return 1f - (float) Math.pow(1f - input, 2 * f);
    }
}
