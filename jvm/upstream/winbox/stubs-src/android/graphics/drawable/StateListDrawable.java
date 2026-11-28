package android.graphics.drawable;

/** StateListDrawable stub —— 按状态切换背景（按下/选中态）。 */
public class StateListDrawable extends Drawable {

    private final java.util.List<Drawable> items = new java.util.ArrayList<Drawable>();
    private Drawable normal;

    public StateListDrawable() { }

    public StateListDrawable(Drawable[] drawables, int[][] stateSets) {
        if (drawables != null) {
            for (Drawable d : drawables) items.add(d);
        }
    }

    public void addState(int[] stateSet, Drawable drawable) {
        if (drawable == null) return;
        items.add(drawable);
        if (stateSet == null || stateSet.length == 0) normal = drawable;
    }

    /** 桌面渲染取「默认态」的颜色/圆角（非 Android 公开 API）。 */
    public Drawable getCurrent() {
        if (normal != null) return normal;
        return items.isEmpty() ? null : items.get(items.size() - 1);
    }

    public int getStateCount() { return items.size(); }

    public boolean isStateful() { return true; }

    public void setEnterFadeDuration(int ms) { }
    public void setExitFadeDuration(int ms) { }
}
