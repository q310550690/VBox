package android.graphics.drawable;

/** LayerDrawable stub —— 叠加图层（自绘 UI 描边 + 填充）。 */
public class LayerDrawable extends Drawable {

    private final Drawable[] layers;

    public LayerDrawable(Drawable[] layers) {
        this.layers = layers == null ? new Drawable[0] : layers;
    }

    public int getNumberOfLayers() { return layers.length; }

    public Drawable getDrawable(int index) {
        return index >= 0 && index < layers.length ? layers[index] : null;
    }

    public int getId(int index) { return index; }

    public Drawable setDrawable(int index, Drawable drawable) { return drawable; }

    public void setLayerInset(int index, int l, int t, int r, int b) { }
    public void setLayerGravity(int index, int gravity) { }
    public void setOpacity(int opacity) { }
    public void setPadding(int left, int top, int right, int bottom) { }
    public void draw(android.graphics.Canvas canvas) { }
}
