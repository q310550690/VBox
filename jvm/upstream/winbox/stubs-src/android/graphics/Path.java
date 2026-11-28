package android.graphics;

/** Path stub —— 矢量路径（自绘 UI 用圆角/箭头/图标轮廓）。 */
public class Path {

    public enum FillType { WINDING, EVEN_ODD, INVERSE_WINDING, INVERSE_EVEN_ODD }

    public enum Direction { CW, CCW }

    private FillType fillType = FillType.WINDING;

    public Path() { }
    public Path(Path src) { if (src != null) this.fillType = src.fillType; }

    public void reset() { }
    public void rewind() { }
    public void set(Path src) { }
    public void setFillType(FillType ft) { this.fillType = ft == null ? FillType.WINDING : ft; }
    public FillType getFillType() { return fillType; }
    public boolean isEmpty() { return false; }
    public boolean isConvex() { return false; }
    public boolean isInverseFillType() { return false; }
    public boolean isRect(RectF rect) { return false; }

    public void moveTo(float x, float y) { }
    public void rMoveTo(float dx, float dy) { }
    public void lineTo(float x, float y) { }
    public void rLineTo(float dx, float dy) { }
    public void quadTo(float x1, float y1, float x2, float y2) { }
    public void rQuadTo(float dx1, float dy1, float dx2, float dy2) { }
    public void cubicTo(float x1, float y1, float x2, float y2, float x3, float y3) { }
    public void rCubicTo(float x1, float y1, float x2, float y2, float x3, float y3) { }
    public void arcTo(RectF oval, float startAngle, float sweepAngle) { }
    public void arcTo(RectF oval, float startAngle, float sweepAngle, boolean forceMoveTo) { }
    public void addArc(RectF oval, float startAngle, float sweepAngle) { }
    public void addRect(RectF rect, Direction dir) { }
    public void addRect(float left, float top, float right, float bottom, Direction dir) { }
    public void addRoundRect(RectF rect, float rx, float ry, Direction dir) { }
    public void addCircle(float x, float y, float radius, Direction dir) { }
    public void addOval(RectF oval, Direction dir) { }
    public void addPath(Path src) { }
    public void addPath(Path src, float dx, float dy) { }
    public void close() { }
    public void offset(float dx, float dy) { }
    public void transform(Matrix matrix) { }
    public void transform(Matrix matrix, Path dst) { }

    public void computeBounds(RectF bounds, boolean exact) {
        if (bounds != null) bounds.set(0, 0, 0, 0);
    }

    public boolean op(Path path, Path.Op op) { return false; }

    public enum Op { DIFFERENCE, INTERSECT, UNION, XOR, REVERSE_DIFFERENCE }
}
