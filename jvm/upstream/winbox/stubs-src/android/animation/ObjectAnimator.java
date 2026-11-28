package android.animation;

/** ObjectAnimator stub —— 属性动画（自绘 UI 平移/淡入淡出）。 */
public class ObjectAnimator extends Animator {

    private Object target;
    private String propertyName;
    private float[] floatValues;
    private int repeatCount;
    private int repeatMode;

    public ObjectAnimator() { }

    public static ObjectAnimator ofFloat(Object target, String propertyName, float... values) {
        ObjectAnimator a = new ObjectAnimator();
        a.target = target;
        a.propertyName = propertyName;
        a.floatValues = values;
        return a;
    }

    public static ObjectAnimator ofInt(Object target, String propertyName, int... values) {
        ObjectAnimator a = new ObjectAnimator();
        a.target = target;
        a.propertyName = propertyName;
        return a;
    }

    public static ObjectAnimator ofArgb(Object target, String propertyName, int... values) {
        ObjectAnimator a = new ObjectAnimator();
        a.target = target;
        a.propertyName = propertyName;
        return a;
    }

    public Object getTarget() { return target; }

    public void setTarget(Object target) { this.target = target; }

    public void setPropertyName(String propertyName) { this.propertyName = propertyName; }

    public String getPropertyName() { return propertyName; }

    public void setFloatValues(float... values) { this.floatValues = values; }

    public void setIntValues(int... values) { }

    @Override
    public ObjectAnimator setDuration(long duration) {
        super.setDuration(duration);
        return this;
    }

    public void setRepeatCount(int repeatCount) { this.repeatCount = repeatCount; }

    public int getRepeatCount() { return repeatCount; }

    public void setRepeatMode(int repeatMode) { this.repeatMode = repeatMode; }

    public int getRepeatMode() { return repeatMode; }

    @Override
    public void start() { super.start(); }

    @Override
    public void cancel() { super.cancel(); }

    @Override
    public void end() { super.end(); }
}
