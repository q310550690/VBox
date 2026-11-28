package android.content.pm;

import android.content.res.XmlResourceParser;
import android.os.Bundle;

/**
 * PackageItemInfo stub —— 包内条目信息基类（API 文档里的 loadXmlMetaData 归它）。
 * ProviderInfo/ApplicationInfo 等继承它，payload 会用 resolveContentProvider 拿到的
 * ProviderInfo 当 PackageItemInfo 用（javac 编译期已按真实继承关系生成字节码），
 * 因此这里的继承链必须与 Android 一致，否则 Verifier 报类型不兼容。
 */
public class PackageItemInfo {

    public String name;
    public String packageName;
    public String sourceDir;
    public int labelRes;
    public int icon;
    public int logo;
    public int banner;
    public CharSequence nonLocalizedLabel;
    public Bundle metaData;
    public int showUser = -1;

    public PackageItemInfo() { }

    public PackageItemInfo(PackageItemInfo orig) {
        if (orig != null) {
            name = orig.name;
            packageName = orig.packageName;
            sourceDir = orig.sourceDir;
            labelRes = orig.labelRes;
            icon = orig.icon;
            logo = orig.logo;
            banner = orig.banner;
            nonLocalizedLabel = orig.nonLocalizedLabel;
            metaData = orig.metaData;
            showUser = orig.showUser;
        }
    }

    protected PackageItemInfo(String name, String packageName) {
        this.name = name;
        this.packageName = packageName;
    }

    /** 桌面无资源包：返回空串（非 null，避免调用方 NPE）。 */
    public CharSequence loadLabel(PackageManager pm) {
        if (nonLocalizedLabel != null) return nonLocalizedLabel;
        return name == null ? "" : name;
    }

    public android.graphics.drawable.Drawable loadIcon(PackageManager pm) { return null; }

    public android.graphics.drawable.Drawable loadLogo(PackageManager pm) { return null; }

    public android.graphics.drawable.Drawable loadBanner(PackageManager pm) { return null; }

    public XmlResourceParser loadXmlMetaData(PackageManager pm, String name) {
        return null;
    }

    public String loadSafeLabel(PackageManager pm, int ellipsizeDip, int flags) {
        CharSequence label = loadLabel(pm);
        return label == null ? "" : label.toString();
    }
}
