package android.widget;

import android.content.Context;
import android.util.AttributeSet;
import android.view.View;
import android.view.ViewGroup;

/** FrameLayout stub —— 层叠布局（自绘对话框的主容器）。 */
public class FrameLayout extends ViewGroup {

    public FrameLayout(Context context) { super(context); }

    public FrameLayout(Context context, AttributeSet attrs) { super(context, attrs); }

    public FrameLayout(Context context, AttributeSet attrs, int defStyleAttr) {
        super(context, attrs, defStyleAttr);
    }

    public static class LayoutParams extends ViewGroup.MarginLayoutParams {

        public static final int UNSPECIFIED_GRAVITY = -1;
        public int gravity = UNSPECIFIED_GRAVITY;

        public LayoutParams(int width, int height) { super(width, height); }

        public LayoutParams(Context c, AttributeSet attrs) { super(c, attrs); }

        public LayoutParams(ViewGroup.LayoutParams source) { super(source); }

        public LayoutParams(ViewGroup.MarginLayoutParams source) { super(source); }

        public LayoutParams(LayoutParams source) { super(source); }
    }

    public void setForegroundGravity(int foregroundGravity) { }

    public void setMeasureAllChildren(boolean measureAll) { }

    public boolean getMeasureAllChildren() { return false; }
}
