package android.view;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Rect;
import android.util.AttributeSet;

/**
 * View stub —— Android 视图基类。
 *
 * 修复：补齐常用常量与 set/get 方法。
 *   蜘蛛/Room 在非 UI 链路也会引用 View 的常量（如 VISIBLE/GONE）与
 *   getContext/getWidth 等方法，缺一个就抛 NoSuchFieldError/NoSuchMethodError。
 *
 * 桌面版无 UI 树：所有几何量返回 0，setter 只记录不生效。
 */
public class View {

    // 可见性
    public static final int VISIBLE = 0x00000000;
    public static final int INVISIBLE = 0x00000004;
    public static final int GONE = 0x00000008;

    // 测量
    public static final int MEASURED_SIZE_MASK = 0x00ffffff;
    public static final int MEASURED_STATE_MASK = 0xff000000;
    public static final int MEASURE_SPEC_UNSPECIFIED = 0;
    public static final int MEASURE_SPEC_EXACTLY = 0x40000000;
    public static final int MEASURE_SPEC_AT_MOST = 0x80000000;

    public static final int FOCUSABLE = 0x00000001;
    public static final int CLICKABLE = 0x00000004;
    public static final int ENABLED = 0x00000020;
    public static final int FOCUSED = 0x00000002;
    public static final int SELECTED = 0x00000008;

    public static final int SCROLLBAR_POSITION_DEFAULT = 0;
    public static final int TEXT_ALIGNMENT_INHERIT = 0;
    public static final int TEXT_ALIGNMENT_GRAVITY = 1;
    public static final int TEXT_ALIGNMENT_TEXT_START = 2;
    public static final int TEXT_ALIGNMENT_TEXT_END = 3;
    public static final int TEXT_ALIGNMENT_CENTER = 4;
    public static final int TEXT_ALIGNMENT_VIEW_START = 5;
    public static final int TEXT_ALIGNMENT_VIEW_END = 6;

    private Context context;
    private int visibility = VISIBLE;
    private int id = NO_ID;
    private Object tag;
    private OnClickListener clickListener;
    private OnLongClickListener longClickListener;
    private OnFocusChangeListener focusChangeListener;
    private OnTouchListener touchListener;
    private int width;
    private int height;
    private int paddingLeft, paddingTop, paddingRight, paddingBottom;
    private int backgroundColor = 0;
    private android.graphics.drawable.Drawable background;
    private float alpha = 1f;
    private boolean enabled = true;
    private boolean clickable = false;
    private boolean focusable = false;
    private boolean selected = false;
    private ViewParent parent;
    private ViewGroup.LayoutParams layoutParams;
    private final ViewTreeObserver viewTreeObserver = new ViewTreeObserver();

    public ViewTreeObserver getViewTreeObserver() { return viewTreeObserver; }

    public static final int NO_ID = -1;

    /** 无参构造器 —— 真实 Android 中为 protected，供子类/序列化使用 */
    protected View() {
        this.context = null;
    }

    public View(Context context) {
        this.context = context;
    }

    public View(Context context, AttributeSet attrs) {
        this.context = context;
    }

    public View(Context context, AttributeSet attrs, int defStyleAttr) {
        this.context = context;
    }

    // ---------------- context / 标识 ----------------

    public Context getContext() {
        return context;
    }

    public int getId() {
        return id;
    }

    public void setId(int id) {
        this.id = id;
    }

    public Object getTag() {
        return tag;
    }

    public void setTag(Object tag) {
        this.tag = tag;
    }

    public Object getTag(int key) {
        return null;
    }

    public void setTag(int key, Object tag) {
    }

    // ---------------- 可见性 ----------------

    public int getVisibility() {
        return visibility;
    }

    public void setVisibility(int visibility) {
        this.visibility = visibility;
    }

    public boolean isShown() {
        return visibility == VISIBLE;
    }

    // ---------------- 几何 ----------------

    public int getWidth() {
        return width;
    }

    public int getHeight() {
        return height;
    }

    public int getMeasuredWidth() {
        return width;
    }

    public int getMeasuredHeight() {
        return height;
    }

    public void setMinimumWidth(int minWidth) {
    }

    public void setMinimumHeight(int minHeight) {
    }

    public void getLocationOnScreen(int[] outLocation) {
        if (outLocation != null && outLocation.length >= 2) {
            outLocation[0] = 0;
            outLocation[1] = 0;
        }
    }

    public void getLocationInWindow(int[] outLocation) {
        getLocationOnScreen(outLocation);
    }

    public void getHitRect(Rect outRect) {
        if (outRect != null) {
            outRect.set(0, 0, width, height);
        }
    }

    public void getDrawingRect(Rect outRect) {
        getHitRect(outRect);
    }

    // ---------------- padding ----------------

    public int getPaddingLeft() { return paddingLeft; }
    public int getPaddingTop() { return paddingTop; }
    public int getPaddingRight() { return paddingRight; }
    public int getPaddingBottom() { return paddingBottom; }

    public void setPadding(int left, int top, int right, int bottom) {
        this.paddingLeft = left;
        this.paddingTop = top;
        this.paddingRight = right;
        this.paddingBottom = bottom;
    }

    // ---------------- 属性 ----------------

    public float getAlpha() {
        return alpha;
    }

    public void setAlpha(float alpha) {
        this.alpha = alpha;
    }

    public boolean isEnabled() {
        return enabled;
    }

    public void setEnabled(boolean enabled) {
        this.enabled = enabled;
    }

    public boolean isClickable() {
        return clickable;
    }

    public void setClickable(boolean clickable) {
        this.clickable = clickable;
    }

    public boolean isFocusable() {
        return focusable;
    }

    public void setFocusable(boolean focusable) {
        this.focusable = focusable;
    }

    public boolean isSelected() {
        return selected;
    }

    public void setSelected(boolean selected) {
        this.selected = selected;
    }

    public boolean isFocused() {
        return false;
    }

    public boolean requestFocus() {
        return false;
    }

    public void setBackgroundColor(int color) {
        this.backgroundColor = color;
        this.background = new android.graphics.drawable.ColorDrawable(color);
    }

    public void setBackground(android.graphics.drawable.Drawable background) {
        // 自绘 UI 常用 StateListDrawable / RippleDrawable 包一层；落到具体层才好取色
        if (background instanceof android.graphics.drawable.StateListDrawable) {
            android.graphics.drawable.Drawable inner =
                    ((android.graphics.drawable.StateListDrawable) background).getCurrent();
            if (inner != null) background = inner;
        }
        if (background instanceof android.graphics.drawable.LayerDrawable) {
            android.graphics.drawable.Drawable inner =
                    ((android.graphics.drawable.LayerDrawable) background).getDrawable(0);
            if (inner != null) background = inner;
        }
        this.background = background;
        if (background instanceof android.graphics.drawable.ColorDrawable) {
            this.backgroundColor = ((android.graphics.drawable.ColorDrawable) background).getColor();
        } else if (background instanceof android.graphics.drawable.GradientDrawable) {
            this.backgroundColor = ((android.graphics.drawable.GradientDrawable) background).getColor();
        }
    }

    public void setBackgroundDrawable(android.graphics.drawable.Drawable background) {
        setBackground(background);
    }

    public android.graphics.drawable.Drawable getBackground() {
        return background;
    }

    /** 背景 ARGB（供 UiEvents 序列化；0 = 透明）。 */
    public int getBackgroundColorInt() {
        return backgroundColor;
    }

    public void setBackgroundResource(int resid) {
    }

    public ViewGroup.LayoutParams getLayoutParams() {
        return layoutParams;
    }

    public void setLayoutParams(ViewGroup.LayoutParams params) {
        this.layoutParams = params;
    }

    public ViewParent getParent() {
        return parent;
    }

    public void setOnClickListener(OnClickListener l) {
        this.clickListener = l;
        this.clickable = l != null;
    }

    public void setOnLongClickListener(OnLongClickListener l) {
        this.longClickListener = l;
    }

    public void setOnFocusChangeListener(OnFocusChangeListener l) {
        this.focusChangeListener = l;
    }

    public void setOnTouchListener(OnTouchListener l) {
        this.touchListener = l;
    }

    public boolean performClick() {
        if (Boolean.getBoolean("tvbox.ui.trace")) {
            System.err.println("[ui-trace] View.performClick " + getClass().getName()
                    + " text=" + this
                    + " listener=" + (clickListener == null ? "null" : clickListener.getClass().getName()));
        }
        if (clickListener != null) {
            clickListener.onClick(this);
            return true;
        }
        return false;
    }

    /** 是否注册了 OnTouchListener（部分自绘 UI 的按钮只监听 touch，不设 click）。 */
    public boolean hasTouchListener() {
        return touchListener != null;
    }

    /** 点击监听器的类名（桌面端诊断/映射用）。 */
    public String getClickListenerClass() {
        return clickListener == null ? null : clickListener.getClass().getName();
    }

    /** 桌面点击模拟：只有 touch 监听的按钮，依次派发 DOWN/UP。 */
    public boolean performTouchClick() {
        if (touchListener == null) return false;
        try {
            MotionEvent down = MotionEvent.obtain(0L, 0L, MotionEvent.ACTION_DOWN, 0f, 0f, 0);
            MotionEvent up = MotionEvent.obtain(0L, 0L, MotionEvent.ACTION_UP, 0f, 0f, 0);
            boolean handled = touchListener.onTouch(this, down);
            handled |= touchListener.onTouch(this, up);
            return handled;
        } catch (Throwable t) {
            return false;
        }
    }

    public boolean performLongClick() {
        if (longClickListener != null) {
            return longClickListener.onLongClick(this);
        }
        return false;
    }

    // ---------------- 绘制 / 布局（空实现） ----------------

    public void layout(int l, int t, int r, int b) {
    }

    public final void measure(int widthMeasureSpec, int heightMeasureSpec) {
    }

    public void draw(Canvas canvas) {
    }

    public void invalidate() {
    }

    public void postInvalidate() {
    }

    public boolean post(Runnable action) {
        action.run();
        return true;
    }

    public boolean postDelayed(Runnable action, long delayMillis) {
        action.run();
        return true;
    }

    public void setOnKeyListener(OnKeyListener l) {
    }

    public void bringToFront() {
    }

    public void requestLayout() {
    }

    public void setFocusableInTouchMode(boolean focusableInTouchMode) {
    }

    public void setDescendantFocusability(int focusability) {
    }

    public void setSoundEffectsEnabled(boolean soundEffectsEnabled) {
    }

    public void setContentDescription(CharSequence contentDescription) {
    }

    public CharSequence getContentDescription() {
        return null;
    }

    public void sendAccessibilityEvent(int eventType) {
    }

    // ---------------- 接口 ----------------

    public interface OnClickListener {
        void onClick(View v);
    }

    public interface OnLongClickListener {
        boolean onLongClick(View v);
    }

    public interface OnFocusChangeListener {
        void onFocusChange(View v, boolean hasFocus);
    }

    public interface OnTouchListener {
        boolean onTouch(View v, MotionEvent event);
    }

    public interface OnKeyListener {
        boolean onKey(View v, int keyCode, KeyEvent event);
    }

    public interface OnLayoutChangeListener {
        void onLayoutChange(View v, int left, int top, int right, int bottom,
                            int oldLeft, int oldTop, int oldRight, int oldBottom);
    }

    /** 布局参数基类 */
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
    }

    // ---------------- 桌面补件：自绘 UI 常用属性/几何（apigap 扫描确认调用面） ----------------

    public static final int OVER_SCROLL_ALWAYS = 0;
    public static final int OVER_SCROLL_IF_CONTENT_SCROLLS = 1;
    public static final int OVER_SCROLL_NEVER = 2;
    public static final int LAYER_TYPE_NONE = 0;
    public static final int LAYER_TYPE_SOFTWARE = 1;
    public static final int LAYER_TYPE_HARDWARE = 2;
    public static final int SYSTEM_UI_FLAG_VISIBLE = 0;
    public static final int SYSTEM_UI_FLAG_LOW_PROFILE = 1;
    public static final int SYSTEM_UI_FLAG_HIDE_NAVIGATION = 2;
    public static final int SYSTEM_UI_FLAG_FULLSCREEN = 4;
    public static final int SYSTEM_UI_FLAG_LAYOUT_STABLE = 0x00000100;
    public static final int SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN = 0x00000400;
    public static final int SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION = 0x00000200;
    public static final int SYSTEM_UI_FLAG_IMMERSIVE = 0x00000800;
    public static final int SYSTEM_UI_FLAG_IMMERSIVE_STICKY = 0x00001000;

    private boolean focusableInTouchMode;
    private boolean fitsSystemWindows;
    private float scaleX = 1f;
    private float scaleY = 1f;
    private float pivotX;
    private float pivotY;
    private float elevation;
    private float translationX;
    private float translationY;
    private int scrollX;
    private int scrollY;
    private int systemUiVisibility;
    private int overScrollMode = OVER_SCROLL_ALWAYS;
    private int layerType = LAYER_TYPE_NONE;
    private boolean horizontalScrollBarEnabled = true;
    private boolean verticalScrollBarEnabled = true;

    public void clearFocus() {
    }

    public View findViewWithTag(Object tag) {
        return this.tag != null && this.tag.equals(tag) ? this : null;
    }

    public int getLeft() {
        return 0;
    }

    public int getTop() {
        return 0;
    }

    public int getRight() {
        return getWidth();
    }

    public int getBottom() {
        return getHeight();
    }

    public WindowInsets getRootWindowInsets() {
        return null;
    }

    public float getScaleX() {
        return scaleX;
    }

    public void setScaleX(float scaleX) {
        this.scaleX = scaleX;
    }

    public float getScaleY() {
        return scaleY;
    }

    public void setScaleY(float scaleY) {
        this.scaleY = scaleY;
    }

    public float getPivotX() {
        return pivotX;
    }

    public void setPivotX(float pivotX) {
        this.pivotX = pivotX;
    }

    public float getPivotY() {
        return pivotY;
    }

    public void setPivotY(float pivotY) {
        this.pivotY = pivotY;
    }

    public int getScrollX() {
        return scrollX;
    }

    public int getScrollY() {
        return scrollY;
    }

    public int getSystemUiVisibility() {
        return systemUiVisibility;
    }

    public void setSystemUiVisibility(int visibility) {
        this.systemUiVisibility = visibility;
    }

    public float getTranslationX() {
        return translationX;
    }

    public void setTranslationX(float translationX) {
        this.translationX = translationX;
    }

    public float getTranslationY() {
        return translationY;
    }

    public void setTranslationY(float translationY) {
        this.translationY = translationY;
    }

    public float getElevation() {
        return elevation;
    }

    public void setElevation(float elevation) {
        this.elevation = elevation;
    }

    public boolean isFocusableInTouchMode() {
        return focusableInTouchMode;
    }

    public void setFitsSystemWindows(boolean fitSystemWindows) {
        this.fitsSystemWindows = fitSystemWindows;
    }

    public boolean getFitsSystemWindows() {
        return fitsSystemWindows;
    }

    public void setHorizontalScrollBarEnabled(boolean enabled) {
        this.horizontalScrollBarEnabled = enabled;
    }

    public boolean isHorizontalScrollBarEnabled() {
        return horizontalScrollBarEnabled;
    }

    public void setVerticalScrollBarEnabled(boolean enabled) {
        this.verticalScrollBarEnabled = enabled;
    }

    public boolean isVerticalScrollBarEnabled() {
        return verticalScrollBarEnabled;
    }

    public void setLayerType(int layerType, android.graphics.Paint paint) {
        this.layerType = layerType;
    }

    public int getLayerType() {
        return layerType;
    }

    public void setOverScrollMode(int overScrollMode) {
        this.overScrollMode = overScrollMode;
    }

    public int getOverScrollMode() {
        return overScrollMode;
    }

    public android.os.IBinder getWindowToken() {
        return null;
    }

    public android.os.IBinder getApplicationWindowToken() {
        return null;
    }

    public void getWindowVisibleDisplayFrame(Rect outRect) {
        if (outRect != null) {
            outRect.set(0, 0, 1920, 1080);
        }
    }

    public void getGlobalVisibleRect(Rect r) {
        if (r != null) r.set(0, 0, getWidth(), getHeight());
    }

    public boolean getGlobalVisibleRect(Rect r, android.graphics.Point globalOffset) {
        getGlobalVisibleRect(r);
        if (globalOffset != null) {
            globalOffset.x = 0;
            globalOffset.y = 0;
        }
        return true;
    }

    public boolean isAttachedToWindow() {
        return true;
    }

    public void setAccessibilityDelegate(Object delegate) {
    }

    public void setImportantForAccessibility(int mode) {
    }

    public void setWillNotDraw(boolean willNotDraw) {
    }

    public void setWillNotCacheDrawing(boolean willNotCacheDrawing) {
    }

    public void setDrawingCacheEnabled(boolean enabled) {
    }

    public void buildDrawingCache() {
    }

    public void destroyDrawingCache() {
    }

    public android.graphics.Bitmap getDrawingCache() {
        return null;
    }

    public boolean isHardwareAccelerated() {
        return false;
    }

    public void setAnimation(Object animation) {
    }

    public void startAnimation(Object animation) {
    }

    public void clearAnimation() {
    }

    public void setOnGenericMotionListener(Object listener) {
    }

    public void setOnDragListener(Object listener) {
    }

    public void setOnHoverListener(Object listener) {
    }

    public void setOnScrollChangeListener(Object listener) {
    }

    public void setBackgroundTintList(android.content.res.ColorStateList tint) {
    }

    public int getMinimumWidth() {
        return 0;
    }

    public int getMinimumHeight() {
        return 0;
    }


    public boolean callOnClick() {
        return performClick();
    }

    public void setPressed(boolean pressed) {
    }

    public boolean isPressed() {
        return false;
    }

    public boolean isInTouchMode() {
        return true;
    }

    public void setKeepScreenOn(boolean keepScreenOn) {
    }

    /** 测量模式（真实 Android 位于 View.MeasureSpec）。 */
    public static class MeasureSpec {

        private static final int MODE_SHIFT = 30;
        private static final int MODE_MASK = 0x3 << MODE_SHIFT;

        public static final int UNSPECIFIED = 0 << MODE_SHIFT;
        public static final int EXACTLY = 1 << MODE_SHIFT;
        public static final int AT_MOST = 2 << MODE_SHIFT;

        public static int makeMeasureSpec(int size, int mode) {
            return (size & ~MODE_MASK) | (mode & MODE_MASK);
        }

        public static int makeSafeMeasureSpec(int size, int mode) {
            return makeMeasureSpec(size, mode);
        }

        public static int getMode(int measureSpec) {
            return measureSpec & MODE_MASK;
        }

        public static int getSize(int measureSpec) {
            return measureSpec & ~MODE_MASK;
        }

        public static String toString(int measureSpec) {
            return "MeasureSpec[" + getSize(measureSpec) + ", " + getMode(measureSpec) + "]";
        }
    }

}
