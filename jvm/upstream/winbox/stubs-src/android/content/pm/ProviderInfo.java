package android.content.pm;

/**
 * ProviderInfo stub（TVBox 蜘蛛极少真正使用，仅为 PackageInfo 字段类型完整性而存在）。
 * 真实 Android 中继承 PackageItemInfo —— payload 用 resolveContentProvider 拿到本类型后
 * 会当 PackageItemInfo 调 loadXmlMetaData，继承链断裂会 VerifyError。
 */
public class ProviderInfo extends PackageItemInfo {

    public String name = "";
    public String packageName = "com.github.tvbox.osc";
    public String authority;
    public boolean grantUriPermissions;
    public int flags = 0;
    public boolean enabled = true;
    public boolean exported = false;

    public ProviderInfo() { }
}
