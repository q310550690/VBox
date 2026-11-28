package android.widget;

import android.content.Context;
import android.util.AttributeSet;
import android.view.ViewGroup;

/**
 * LinearLayout stub —— 消除 某第三方源后台线程加载 android.widget.LinearLayout 的
 * NoClassDefFoundError 噪声。继承既有 ViewGroup stub；方法默认返回。
 */
public class LinearLayout extends ViewGroup {

    public static final int HORIZONTAL = 0;
    public static final int VERTICAL = 1;

    private int orientation = VERTICAL;
    private int gravity = 0;

    public LinearLayout(Context context) { super(context); }
    public LinearLayout(Context context, AttributeSet attrs) { super(context, attrs); }

    public void setOrientation(int orientation) { this.orientation = orientation; }
    public int getOrientation() { return orientation; }
    public void setGravity(int gravity) { this.gravity = gravity; }
    public int getGravity() { return gravity; }
    public void setBaselineAligned(boolean baselineAligned) { }
    public boolean isBaselineAligned() { return true; }
    public void setWeightSum(float weightSum) { }
    public float getWeightSum() { return 0f; }
    public void setDividerSoundsEnabled(boolean enabled) { }

    /** LayoutParams stub：与 Android SDK 契约一致，含 weight/gravity 与布局尺寸常量。 */
    public static class LayoutParams extends android.view.ViewGroup.MarginLayoutParams {
        public static final int WRAP_CONTENT = -2;
        public static final int MATCH_PARENT = -1;
        public float weight;
        public int gravity;

        public LayoutParams(int width, int height) { super(width, height); }

        public LayoutParams(int width, int height, float weight) {
            super(width, height);
            this.weight = weight;
        }

        public LayoutParams(LayoutParams source) {
            super(source);
            if (source != null) {
                this.weight = source.weight;
                this.gravity = source.gravity;
            }
        }
        public LayoutParams(android.content.Context c, android.util.AttributeSet attrs) { super(c, attrs); }
        public LayoutParams(android.view.ViewGroup.LayoutParams p) { super(p); }
        public LayoutParams(android.view.ViewGroup.MarginLayoutParams p) { super(p); }
        public void setMargins(int l, int t, int r, int b) { }
        public int getMarginStart() { return 0; }
        public int getMarginEnd() { return 0; }
    }

    public void onMeasure(int widthMeasureSpec, int heightMeasureSpec) {
        setMeasuredDimension(android.view.View.MeasureSpec.getSize(widthMeasureSpec),
                android.view.View.MeasureSpec.getSize(heightMeasureSpec));
    }

    /** 供子类 FrameLayout 等复用的测量占位。 */
    protected void setMeasuredDimension(int measuredWidth, int measuredHeight) {
    }

    public void setShowDividers(int showDividers) { }

    public void setDividerDrawable(android.graphics.drawable.Drawable divider) { }

    public void setDividerPadding(int padding) { }

    public void setGravity2(int gravity) { }

}
