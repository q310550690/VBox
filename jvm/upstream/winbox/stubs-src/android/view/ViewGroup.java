package android.view;

import android.content.Context;
import android.util.AttributeSet;

/**
 * ViewGroup stub —— 视图容器 + 布局参数。
 *
 * 修复：新增 `MarginLayoutParams`（此前缺失导致
 *   `ClassNotFoundException: android.view.ViewGroup$MarginLayoutParams`）。
 *   MarginLayoutParams 是 LinearLayout/RelativeLayout 等的 LayoutParams 基类，
 *   混淆工具库会 Class.forName 它。
 */
public class ViewGroup extends View implements ViewParent {

    // 桌面渲染层需要真实维护子视图（原本全 no-op，导致 UiEvents 抓不到弹窗内容）。
    private final java.util.ArrayList<View> mChildren = new java.util.ArrayList<View>();

    public static final int FOCUS_BEFORE_DESCENDANTS = 0x20000;
    public static final int FOCUS_AFTER_DESCENDANTS = 0x40000;
    public static final int FOCUS_BLOCK_DESCENDANTS = 0x60000;
    public static final int PERSISTENT_NO_CACHE = 0;
    public static final int PERSISTENT_ANIMATION_CACHE = 1;
    public static final int PERSISTENT_SCROLLING_CACHE = 2;
    public static final int PERSISTENT_ALL_CACHES = 3;

    public ViewGroup(Context context) {
        super(context);
    }

    public ViewGroup(Context context, AttributeSet attrs) {
        super(context, attrs);
    }

    public ViewGroup(Context context, AttributeSet attrs, int defStyleAttr) {
        super(context, attrs, defStyleAttr);
    }


    // 诊断：`-Dtvbox.ui.trace=true` 时打印每次 addView（用于排查配置中心弹窗列表为何为空）。
    private void traceAdd(View child) {
        if (!Boolean.getBoolean("tvbox.ui.trace")) return;
        String text = null;
        if (child instanceof android.widget.TextView) {
            CharSequence cs = ((android.widget.TextView) child).getText();
            text = cs == null ? null : cs.toString();
        }
        System.err.println("[ui-trace] ViewGroup.addView " + getClass().getName()
                + " <- " + (child == null ? "null" : child.getClass().getName())
                + " text=" + text);
    }

    public void addView(View child) {
        traceAdd(child);
        if (child != null) mChildren.add(child);
    }

    public void addView(View child, int index) {
        traceAdd(child);
        if (child == null) return;
        if (index >= 0 && index <= mChildren.size()) mChildren.add(index, child); else mChildren.add(child);
    }

    public void addView(View child, int width, int height) {
        traceAdd(child);
        if (child != null) mChildren.add(child);
    }

    public void addView(View child, LayoutParams params) {
        traceAdd(child);
        if (child == null) return;
        if (params != null) child.setLayoutParams(params);
        mChildren.add(child);
    }

    public void addView(View child, int index, LayoutParams params) {
        traceAdd(child);
        if (child == null) return;
        if (params != null) child.setLayoutParams(params);
        if (index >= 0 && index <= mChildren.size()) mChildren.add(index, child); else mChildren.add(child);
    }

    public void removeView(View view) {
        mChildren.remove(view);
    }

    public void removeViewAt(int index) {
        if (index >= 0 && index < mChildren.size()) mChildren.remove(index);
    }

    public void removeAllViews() {
        mChildren.clear();
    }

    public void removeAllViewsInLayout() {
        mChildren.clear();
    }

    public void removeViews(int start, int count) {
        for (int i = start + count - 1; i >= start; i--) {
            if (i >= 0 && i < mChildren.size()) mChildren.remove(i);
        }
    }

    public View getChildAt(int index) {
        return index >= 0 && index < mChildren.size() ? mChildren.get(index) : null;
    }

    public int getChildCount() {
        return mChildren.size();
    }

    public int indexOfChild(View child) {
        return mChildren.indexOf(child);
    }

    public void removeViewInLayout(View view) {
        mChildren.remove(view);
    }

    public void setClipChildren(boolean clipChildren) {
    }

    public void setClipToPadding(boolean clipToPadding) {
    }

    public void setDescendantFocusability(int focusability) {
    }

    public void setOnHierarchyChangeListener(OnHierarchyChangeListener listener) {
    }

    public void setLayoutTransition(android.animation.LayoutTransition transition) {
    }

    @Override
    public ViewParent getParent() {
        return null;
    }

    public boolean isLayoutRequested() {
        return false;
    }

    public void requestDisallowInterceptTouchEvent(boolean disallowIntercept) {
    }

    public void invalidateChild(View child, android.graphics.Rect dirty) {
    }

    public ViewParent invalidateChildInParent(int[] location, android.graphics.Rect dirty) {
        return null;
    }

    public boolean getChildVisibleRect(View child, android.graphics.Rect r, android.graphics.Point offset) {
        return false;
    }

    public void bringChildToFront(View child) {
    }

    public boolean showContextMenuForChild(View originalView) {
        return false;
    }

    public void createContextMenu(ContextMenu menu) {
    }

    public void focusableViewAvailable(View v) {
    }

    public boolean canResolveLayoutDirection() {
        return false;
    }

    public void requestChildFocus(View child, View focused) {
    }

    public void clearChildFocus(View child) {
    }

    public View focusSearch(View v, int direction) {
        return null;
    }

    public void childHasTransientStateChanged(View child, boolean hasTransientState) {
    }

    public void measureChild(View child, int parentWidthMeasureSpec, int parentHeightMeasureSpec) {
    }

    public void measureChildren(int widthMeasureSpec, int heightMeasureSpec) {
    }

    public void setPadding(int left, int top, int right, int bottom) {
        super.setPadding(left, top, right, bottom);
    }

    /** 层级变更监听 */
    public interface OnHierarchyChangeListener {
        void onChildViewAdded(View parent, View child);

        void onChildViewRemoved(View parent, View child);
    }

    /** 布局参数基类（真实 Android 定义在 ViewGroup，View.getLayoutParams 也返回它）。 */
    public static class LayoutParams {

        public static final int MATCH_PARENT = -1;
        public static final int FILL_PARENT = -1;
        public static final int WRAP_CONTENT = -2;

        public int width;
        public int height;

        public LayoutParams(int width, int height) {
            this.width = width;
            this.height = height;
        }

        public LayoutParams(Context c, AttributeSet attrs) {
            this.width = WRAP_CONTENT;
            this.height = WRAP_CONTENT;
        }

        public LayoutParams(LayoutParams source) {
            if (source != null) {
                this.width = source.width;
                this.height = source.height;
            }
        }

        public void setBaseAttributes(Object a, int widthAttr, int heightAttr) {
        }

        public String debug(String output) {
            return output;
        }

        @Override
        public String toString() {
            return "LayoutParams{w=" + width + ", h=" + height + "}";
        }
    }

    /**
     * 带边距的布局参数 —— 此前缺失，是本次 ClassNotFoundException 的直接原因。
     */
    public static class MarginLayoutParams extends LayoutParams {

        public int leftMargin;
        public int topMargin;
        public int rightMargin;
        public int bottomMargin;

        private int startMargin = UNDEFINED_MARGIN;
        private int endMargin = UNDEFINED_MARGIN;

        private static final int UNDEFINED_MARGIN = Integer.MIN_VALUE;

        public MarginLayoutParams(Context c, AttributeSet attrs) {
            super(c, attrs);
        }

        public MarginLayoutParams(int width, int height) {
            super(width, height);
        }

        public MarginLayoutParams(MarginLayoutParams source) {
            super(source);
            if (source != null) {
                this.leftMargin = source.leftMargin;
                this.topMargin = source.topMargin;
                this.rightMargin = source.rightMargin;
                this.bottomMargin = source.bottomMargin;
            }
        }

        public MarginLayoutParams(LayoutParams source) {
            super(source);
        }

        public void setMargins(int left, int top, int right, int bottom) {
            this.leftMargin = left;
            this.topMargin = top;
            this.rightMargin = right;
            this.bottomMargin = bottom;
        }

        public void setMarginStart(int start) {
            this.startMargin = start;
        }

        public int getMarginStart() {
            return startMargin;
        }

        public void setMarginEnd(int end) {
            this.endMargin = end;
        }

        public int getMarginEnd() {
            return endMargin;
        }

        public boolean isMarginRelative() {
            return startMargin != UNDEFINED_MARGIN || endMargin != UNDEFINED_MARGIN;
        }

        public void resolveLayoutDirection(int layoutDirection) {
        }

        @Override
        public String toString() {
            return "MarginLayoutParams{w=" + width + ", h=" + height
                    + ", l=" + leftMargin + ", t=" + topMargin
                    + ", r=" + rightMargin + ", b=" + bottomMargin + "}";
        }
    }
}
