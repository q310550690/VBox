package android.graphics;

/** RectF stub —— 浮点矩形（绘制/圆角半径/命中区域）。 */
public class RectF {

    public float left;
    public float top;
    public float right;
    public float bottom;

    public RectF() { }

    public RectF(float left, float top, float right, float bottom) {
        this.left = left;
        this.top = top;
        this.right = right;
        this.bottom = bottom;
    }

    public RectF(RectF r) {
        if (r != null) {
            this.left = r.left;
            this.top = r.top;
            this.right = r.right;
            this.bottom = r.bottom;
        }
    }

    public RectF(Rect r) {
        if (r != null) {
            this.left = r.left;
            this.top = r.top;
            this.right = r.right;
            this.bottom = r.bottom;
        }
    }

    public static RectF copyOf(RectF r) { return r == null ? null : new RectF(r); }

    public final boolean isEmpty() { return left >= right || top >= bottom; }
    public final float width() { return right - left; }
    public final float height() { return bottom - top; }
    public final float centerX() { return (left + right) * 0.5f; }
    public final float centerY() { return (top + bottom) * 0.5f; }

    public void setEmpty() { left = top = right = bottom = 0f; }

    public void set(float left, float top, float right, float bottom) {
        this.left = left;
        this.top = top;
        this.right = right;
        this.bottom = bottom;
    }

    public void set(RectF src) {
        if (src != null) set(src.left, src.top, src.right, src.bottom);
    }

    public void set(Rect src) {
        if (src != null) set(src.left, src.top, src.right, src.bottom);
    }

    public void offset(float dx, float dy) {
        left += dx; top += dy; right += dx; bottom += dy;
    }

    public void offsetTo(float newLeft, float newTop) {
        right += newLeft - left; bottom += newTop - top; left = newLeft; top = newTop;
    }

    public void inset(float dx, float dy) {
        left += dx; top += dy; right -= dx; bottom -= dy;
    }

    public void inset(float left, float top, float right, float bottom) {
        this.left += left; this.top += top; this.right -= right; this.bottom -= bottom;
    }

    public boolean contains(float x, float y) { return x >= left && x < right && y >= top && y < bottom; }
    public boolean contains(float l, float t, float r, float b) { return l >= left && t >= top && r <= right && b <= bottom; }
    public boolean contains(RectF r) { return r != null && contains(r.left, r.top, r.right, r.bottom); }
    public boolean intersect(float l, float t, float r, float b) { return false; }
    public boolean intersect(RectF r) { return false; }
    public void union(float l, float t, float r, float b) { }
    public void union(RectF r) { }
    public void sort() { }
    public void round(Rect dst) { if (dst != null) dst.set(Math.round(left), Math.round(top), Math.round(right), Math.round(bottom)); }
    public void roundOut(Rect dst) { round(dst); }
    public int hashCode() { return Float.floatToIntBits(left) + Float.floatToIntBits(top) * 31; }
    public boolean equals(Object o) { return o instanceof RectF && ((RectF) o).left == left && ((RectF) o).top == top && ((RectF) o).right == right && ((RectF) o).bottom == bottom; }
    public String toString() { return "RectF(" + left + ", " + top + ", " + right + ", " + bottom + ")"; }
}
