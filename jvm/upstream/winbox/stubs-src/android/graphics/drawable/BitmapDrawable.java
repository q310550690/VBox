package android.graphics.drawable;

import android.content.res.Resources;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Paint;

/** BitmapDrawable stub —— 位图背景/图片（自绘 UI 加载图标）。 */
public class BitmapDrawable extends Drawable {

    private Bitmap bitmap;
    private int alpha = 255;

    public BitmapDrawable() { }

    public BitmapDrawable(Bitmap bitmap) {
        this.bitmap = bitmap;
    }

    public BitmapDrawable(Resources res, Bitmap bitmap) {
        this.bitmap = bitmap;
    }

    public BitmapDrawable(Resources res) { }

    public BitmapDrawable(Resources res, String filepath) { }

    public BitmapDrawable(Resources res, java.io.InputStream is) { }

    public final Bitmap getBitmap() { return bitmap; }
    public void setBitmap(Bitmap bitmap) { this.bitmap = bitmap; }

    public void setTargetDensity(int density) { }

    public int getIntrinsicWidth() { return bitmap == null ? -1 : bitmap.getWidth(); }
    public int getIntrinsicHeight() { return bitmap == null ? -1 : bitmap.getHeight(); }
    public void setAlpha(int alpha) { this.alpha = alpha; }
    public int getAlpha() { return alpha; }
    public int getOpacity() { return -1; }
    public void setColorFilter(android.graphics.ColorFilter filter) { }
    public void draw(Canvas canvas) { }
    public void setTintList(android.content.res.ColorStateList tint) { }
    public void setFilterBitmap(boolean filter) { }
    public void setAntiAlias(boolean aa) { }
    public void setDither(boolean dither) { }
    public void setGravity(int gravity) { }
    public int getGravity() { return 0; }
    public Paint getPaint() { return new Paint(); }
}
