package android.content;

import android.content.pm.ProviderInfo;
import android.net.Uri;

/**
 * ContentProvider 桩：仅为 class 常量解析（checkcast/instanceof）保底。
 * 桌面宿主不加载真 provider，方法一律宽容 no-op。
 */
public class ContentProvider {

    protected Context mContext;

    public ContentProvider() {
    }

    public final void attachInfo(Context context, ProviderInfo info) {
        this.mContext = context;
    }

    public final Context getContext() {
        return mContext;
    }

    public boolean onCreate() {
        return true;
    }

    public Object query(Uri uri, String[] projection, String selection,
            String[] selectionArgs, String sortOrder) {
        return null;
    }

    public Uri insert(Uri uri, ContentValues values) {
        return null;
    }

    public int delete(Uri uri, String selection, String[] selectionArgs) {
        return 0;
    }

    public int update(Uri uri, ContentValues values, String selection, String[] selectionArgs) {
        return 0;
    }

    public String getType(Uri uri) {
        return null;
    }

    public String getCallingPackage() {
        return null;
    }

    public void shutdown() {
    }
}
