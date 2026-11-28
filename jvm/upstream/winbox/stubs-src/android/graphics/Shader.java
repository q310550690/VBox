package android.graphics;

/**
 * Shader stub —— 渐变画刷基类。
 * 子类（LinearGradient/RadialGradient/SweepGradient）的构造器描述符引用
 * {@code Shader$TileMode}，因此这里必须提供真正的嵌套 enum（含 CLAMP 等常量）。
 */
public class Shader {

    public enum TileMode { CLAMP, REPEAT, MIRROR, DECAL }

    public Shader() { }

    public boolean getLocalMatrix(Matrix localM) { return false; }

    public void setLocalMatrix(Matrix localM) { }
}
