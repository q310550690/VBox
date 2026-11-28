package android.content.pm;

/** ResolveInfo stub —— Intent 解析结果（桌面无组件解析，字段默认 null/0）。 */
public class ResolveInfo {

    public ActivityInfo activityInfo;
    public ServiceInfo serviceInfo;
    public ProviderInfo providerInfo;
    public CharSequence nonLocalizedLabel;
    public int labelRes;
    public int icon;
    public int priority;
    public int preferredOrder;
    public int match;
    public int specificIndex = -1;
    public boolean isDefault;
    public String resolvePackageName;

    public ResolveInfo() { }

    public CharSequence loadLabel(PackageManager pm) {
        if (nonLocalizedLabel != null) return nonLocalizedLabel;
        return resolvePackageName == null ? "" : resolvePackageName;
    }

    public android.graphics.drawable.Drawable loadIcon(PackageManager pm) { return null; }

    @Override
    public String toString() { return "ResolveInfo{" + resolvePackageName + "}"; }
}
