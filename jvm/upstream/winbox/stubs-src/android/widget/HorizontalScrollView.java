package android.widget;

import android.content.Context;
import android.util.AttributeSet;
import android.view.View;
import android.view.ViewGroup;

/** HorizontalScrollView stub —— 横向滚动容器（自绘 tab 条/线路条）。 */
public class HorizontalScrollView extends FrameLayout {

    private boolean fillViewport;
    private boolean smoothScrollingEnabled = true;

    public HorizontalScrollView(Context context) { super(context); }

    public HorizontalScrollView(Context context, AttributeSet attrs) { super(context, attrs); }

    @Override
    public void addView(View child) { }

    @Override
    public void addView(View child, int index) { }

    @Override
    public void addView(View child, ViewGroup.LayoutParams params) { }

    @Override
    public void addView(View child, int index, ViewGroup.LayoutParams params) { }

    public void scrollTo(int x, int y) { }

    public void scrollBy(int x, int y) { }

    public boolean fullScroll(int direction) { return false; }

    public boolean pageScroll(int direction) { return false; }

    public boolean arrowScroll(int direction) { return false; }

    public void setFillViewport(boolean fillViewport) { this.fillViewport = fillViewport; }

    public boolean isFillViewport() { return fillViewport; }

    public void setSmoothScrollingEnabled(boolean smoothScrollingEnabled) {
        this.smoothScrollingEnabled = smoothScrollingEnabled;
    }

    public boolean isSmoothScrollingEnabled() { return smoothScrollingEnabled; }

    public void smoothScrollTo(int x, int y) { }

    public void smoothScrollBy(int dx, int dy) { }
}
