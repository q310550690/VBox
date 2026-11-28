package android.media;

import android.graphics.Bitmap;

/** ThumbnailUtils stub —— 视频缩略图（列表页封面；桌面返回 null 走占位图）。 */
public class ThumbnailUtils {

    public static final int OPTIONS_RECYCLE_INPUT = 0x2;

    public ThumbnailUtils() { }

    public static Bitmap createVideoThumbnail(String filePath, int kind) { return null; }

    public static Bitmap extractThumbnail(Bitmap source, int width, int height) { return null; }

    public static Bitmap extractThumbnail(Bitmap source, int width, int height, int options) { return null; }
}
