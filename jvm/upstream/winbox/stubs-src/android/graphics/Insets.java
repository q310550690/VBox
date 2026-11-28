package android.graphics;

/** Insets stub —— WindowInsets 的边距值（自绘 UI 避让状态栏）。 */
public class Insets {

    public static final Insets NONE = new Insets(0, 0, 0, 0);

    public final int left;
    public final int top;
    public final int right;
    public final int bottom;

    private Insets(int left, int top, int right, int bottom) {
        this.left = left;
        this.top = top;
        this.right = right;
        this.bottom = bottom;
    }

    public static Insets of(int left, int top, int right, int bottom) {
        if (left == 0 && top == 0 && right == 0 && bottom == 0) return NONE;
        return new Insets(left, top, right, bottom);
    }

    public static Insets copyOf(Insets insets) {
        return insets == null ? NONE : of(insets.left, insets.top, insets.right, insets.bottom);
    }

    public static Insets max(Insets a, Insets b) {
        if (a == null) return b == null ? NONE : b;
        if (b == null) return a;
        return of(Math.max(a.left, b.left), Math.max(a.top, b.top),
                Math.max(a.right, b.right), Math.max(a.bottom, b.bottom));
    }

    public int hashCode() { return left * 31 + top * 17 + right * 7 + bottom; }

    public boolean equals(Object o) {
        return o instanceof Insets && ((Insets) o).left == left && ((Insets) o).top == top
                && ((Insets) o).right == right && ((Insets) o).bottom == bottom;
    }

    public String toString() { return "Insets(" + left + ", " + top + ", " + right + ", " + bottom + ")"; }
}
