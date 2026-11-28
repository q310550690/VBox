package android.graphics;

/**
 * Canvas stub —— 绘制入口。
 * 自绘对话框 UI 在 attach 后会调用 draw 系列；桌面无渲染后端，
 * 这里保留与 Android SDK 一致的签名（参数类型必须真实存在，否则 Verifier 失败）。
 */
public class Canvas {

    private Bitmap bitmap;
    private int density = 0;

    public Canvas() { }

    public Canvas(Bitmap bitmap) { this.bitmap = bitmap; }

    public Canvas(Bitmap bitmap, boolean hasAlpha) { this.bitmap = bitmap; }

    public void setBitmap(Bitmap bitmap) { this.bitmap = bitmap; }

    public Bitmap getBitmap() { return bitmap; }

    public int getWidth() { return bitmap == null ? 0 : bitmap.getWidth(); }

    public int getHeight() { return bitmap == null ? 0 : bitmap.getHeight(); }

    public int getDensity() { return density; }

    public void setDensity(int density) { this.density = density; }

    public int save() { return 1; }

    public int saveLayer(RectF bounds, Paint paint, int saveFlags) { return 1; }

    public int saveLayer(float left, float top, float right, float bottom, Paint paint, int saveFlags) {
        return 1;
    }

    public int saveLayerAlpha(RectF bounds, int alpha, int saveFlags) { return 1; }

    public int saveLayerAlpha(float left, float top, float right, float bottom, int alpha, int saveFlags) {
        return 1;
    }

    public void restore() { }

    public void restoreToCount(int saveCount) { }

    public int getSaveCount() { return 1; }

    public void translate(float dx, float dy) { }

    public void scale(float sx, float sy) { }

    public void scale(float sx, float sy, float px, float py) { }

    public void rotate(float degrees) { }

    public void rotate(float degrees, float px, float py) { }

    public void skew(float sx, float sy) { }

    public void concat(Matrix matrix) { }

    public void setMatrix(Matrix matrix) { }

    public void getMatrix(Matrix ctm) { }

    public boolean clipRect(Rect rect) { return true; }

    public boolean clipRect(RectF rect) { return true; }

    public boolean clipRect(float left, float top, float right, float bottom) { return true; }

    public boolean clipRect(int left, int top, int right, int bottom) { return true; }

    public boolean clipPath(Path path) { return true; }

    public boolean clipRegion(Object region) { return true; }

    public void drawColor(int color) { }

    public void drawARGB(int a, int r, int g, int b) { }

    public void drawRGB(int r, int g, int b) { }

    public void drawPaint(Paint paint) { }

    public void drawPoint(float x, float y, Paint paint) { }

    public void drawPoints(float[] pts, Paint paint) { }

    public void drawLine(float startX, float startY, float stopX, float stopY, Paint paint) { }

    public void drawLines(float[] pts, Paint paint) { }

    public void drawRect(RectF rect, Paint paint) { }

    public void drawRect(Rect rect, Paint paint) { }

    public void drawRect(float left, float top, float right, float bottom, Paint paint) { }

    public void drawRoundRect(RectF rect, float rx, float ry, Paint paint) { }

    public void drawRoundRect(float left, float top, float right, float bottom, float rx, float ry, Paint paint) { }

    public void drawOval(RectF oval, Paint paint) { }

    public void drawOval(float left, float top, float right, float bottom, Paint paint) { }

    public void drawCircle(float cx, float cy, float radius, Paint paint) { }

    public void drawArc(RectF oval, float startAngle, float sweepAngle, boolean useCenter, Paint paint) { }

    public void drawArc(float left, float top, float right, float bottom, float startAngle, float sweepAngle,
                        boolean useCenter, Paint paint) { }

    public void drawPath(Path path, Paint paint) { }

    public void drawBitmap(Bitmap bitmap, float left, float top, Paint paint) { }

    public void drawBitmap(Bitmap bitmap, Rect src, Rect dst, Paint paint) { }

    public void drawBitmap(Bitmap bitmap, Rect src, RectF dst, Paint paint) { }

    public void drawBitmap(Bitmap bitmap, Matrix matrix, Paint paint) { }

    public void drawBitmap(int[] colors, int offset, int stride, float x, float y, int width, int height,
                           boolean hasAlpha, Paint paint) { }

    public void drawText(String text, float x, float y, Paint paint) { }

    public void drawText(String text, int start, int end, float x, float y, Paint paint) { }

    public void drawText(char[] text, int index, int count, float x, float y, Paint paint) { }

    public void drawText(CharSequence text, int start, int end, float x, float y, Paint paint) { }

    public void drawTextOnPath(String text, Path path, float hOffset, float vOffset, Paint paint) { }

    public void drawTextRun(String text, int start, int end, int contextStart, int contextEnd,
                            float x, float y, boolean isRtl, Paint paint) { }

    public void drawVertices(Object vertexMode, int vertexCount, float[] verts, int vertOffset,
                             float[] texs, int texOffset, int[] colors, int colorOffset,
                             short[] indices, int indexOffset, int indexCount, Paint paint) { }
}
