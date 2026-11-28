package android.widget;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.drawable.Drawable;
import android.view.View;

/** ImageView stub —— 图片控件（自绘 UI 图标/封面）。 */
public class ImageView extends View {

    public enum ScaleType {
        MATRIX, FIT_XY, FIT_START, FIT_CENTER, FIT_END, CENTER, CENTER_CROP, CENTER_INSIDE
    }

    private Drawable drawable;
    private Bitmap bitmap;
    private ScaleType scaleType = ScaleType.FIT_CENTER;
    private boolean adjustViewBounds;
    private boolean cropToPadding;

    public ImageView(Context context) { super(context); }

    public ImageView(Context context, android.util.AttributeSet attrs) { super(context, attrs); }

    public ImageView(Context context, android.util.AttributeSet attrs, int defStyleAttr) {
        super(context, attrs, defStyleAttr);
    }

    public Drawable getDrawable() { return drawable; }

    public void setImageDrawable(Drawable drawable) {
        this.drawable = drawable;
        if (drawable instanceof android.graphics.drawable.BitmapDrawable) {
            this.bitmap = ((android.graphics.drawable.BitmapDrawable) drawable).getBitmap();
        }
    }

    public void setImageBitmap(Bitmap bitmap) {
        this.bitmap = bitmap;
        this.drawable = bitmap == null ? null : new android.graphics.drawable.BitmapDrawable(bitmap);
    }

    /** 当前位图（UiEvents 取出来编码成 data URL 给桌面渲染）。 */
    public Bitmap getBitmap() { return bitmap; }

    public void setImageResource(int resId) { }

    public void setImageURI(android.net.Uri uri) { }

    public ScaleType getScaleType() { return scaleType; }

    public void setScaleType(ScaleType scaleType) {
        if (scaleType != null) this.scaleType = scaleType;
    }

    public boolean getAdjustViewBounds() { return adjustViewBounds; }

    public void setAdjustViewBounds(boolean adjustViewBounds) { this.adjustViewBounds = adjustViewBounds; }

    public boolean getCropToPadding() { return cropToPadding; }

    public void setCropToPadding(boolean cropToPadding) { this.cropToPadding = cropToPadding; }

    public void setMaxWidth(int maxWidth) { }

    public void setMaxHeight(int maxHeight) { }

    public void setColorFilter(android.graphics.ColorFilter cf) { }

    public void setAlpha(int alpha) { super.setAlpha(alpha); }

    @Override
    public void setVisibility(int visibility) { super.setVisibility(visibility); }
}
