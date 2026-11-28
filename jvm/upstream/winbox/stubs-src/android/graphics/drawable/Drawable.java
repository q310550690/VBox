package android.graphics.drawable;

import android.graphics.Canvas;

/** Drawable stub。 */
public class Drawable {

    /** 常量状态（供 getConstantState/mutate 链路使用）。 */
    public static abstract class ConstantState {
        public abstract Drawable newDrawable();

        public Drawable newDrawable(android.content.res.Resources res) {
            return newDrawable();
        }

        public int getChangingConfigurations() {
            return 0;
        }
    }

    public int mChangingConfigurations;

    public void setBounds(int left, int top, int right, int bottom) { }
    public void setBounds(android.graphics.Rect bounds) { }
    public void setAlpha(int alpha) { }
    public int getAlpha() { return 255; }
    public int getIntrinsicWidth() { return -1; }
    public int getIntrinsicHeight() { return -1; }
    public void draw(Canvas canvas) { }
    public Drawable getCurrent() { return this; }

    public ConstantState getConstantState() { return null; }

    public Drawable mutate() { return this; }

    public boolean isStateful() { return false; }
    public boolean setState(int[] stateSet) { return false; }
    public int[] getState() { return new int[0]; }
    public boolean setVisible(boolean visible, boolean restart) { return false; }
    public boolean isVisible() { return true; }
    public int getOpacity() { return -1; }
    public void setColorFilter(android.graphics.ColorFilter filter) { }
    public void setTint(int tintColor) { }
    public void setTintList(android.content.res.ColorStateList tint) { }
    public void setTintMode(Object tintMode) { }
    public android.graphics.Rect getBounds() { return new android.graphics.Rect(); }
    public android.graphics.Rect copyBounds() { return new android.graphics.Rect(); }
    public int getLevel() { return 0; }
    public boolean setLevel(int level) { return false; }
    public void invalidateSelf() { }
    public void setDither(boolean dither) { }
    public void setFilterBitmap(boolean filter) { }
    /** 供 ColorDrawable/GradientDrawable 兼容：带参数 mutate 重载。 */
    public Drawable mutateDrawable() { return mutate(); }
}
