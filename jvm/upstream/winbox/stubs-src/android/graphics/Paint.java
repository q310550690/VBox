package android.graphics;

/**
 * Paint stub —— 画笔属性容器（桌面无 GPU，属性仅记录不生效）。
 * 自绘对话框 UI 大量使用：题字排版、圆角矩形/路径/文字绘制。
 */
public class Paint {

    public static final int ANTI_ALIAS_FLAG = 0x01;
    public static final int FILTER_BITMAP_FLAG = 0x02;
    public static final int DITHER_FLAG = 0x04;
    public static final int UNDERLINE_TEXT_FLAG = 0x08;
    public static final int STRIKE_THRU_TEXT_FLAG = 0x10;
    public static final int FAKE_BOLD_TEXT_FLAG = 0x20;
    public static final int LINEAR_TEXT_FLAG = 0x40;
    public static final int SUBPIXEL_TEXT_FLAG = 0x80;
    public static final int HINTING_OFF = 0x00;
    public static final int HINTING_ON = 0x01;

    public enum Style { FILL, STROKE, FILL_AND_STROKE }

    public enum Cap { BUTT, ROUND, SQUARE }

    public enum Join { MITER, ROUND, BEVEL }

    public enum Align { LEFT, CENTER, RIGHT }

    /** 字体度量（真实 Android 中为 Paint 的内部类，public 字段）。 */
    public static class FontMetrics {
        public float top;
        public float ascent;
        public float descent;
        public float bottom;
        public float leading;
    }

    public static class FontMetricsInt {
        public int top;
        public int ascent;
        public int descent;
        public int bottom;
        public int leading;
    }

    private int flags;
    private int color = 0xFF000000;
    private float textSize = 16f;
    private float strokeWidth = 0f;
    private float textScaleX = 1f;
    private float textSkewX = 0f;
    private float letterSpacing = 0f;
    private Style style = Style.FILL;
    private Cap strokeCap = Cap.BUTT;
    private Join strokeJoin = Join.MITER;
    private Align textAlign = Align.LEFT;
    private Typeface typeface = Typeface.DEFAULT;
    private Shader shader;

    public Paint() { }

    public Paint(int flags) { this.flags = flags; }

    public Paint(Paint src) {
        if (src != null) {
            this.flags = src.flags;
            this.color = src.color;
            this.textSize = src.textSize;
            this.strokeWidth = src.strokeWidth;
            this.style = src.style;
            this.strokeCap = src.strokeCap;
            this.strokeJoin = src.strokeJoin;
            this.textAlign = src.textAlign;
            this.typeface = src.typeface;
            this.shader = src.shader;
        }
    }

    public void reset() {
        this.flags = 0;
        this.color = 0xFF000000;
        this.textSize = 16f;
        this.strokeWidth = 0f;
        this.style = Style.FILL;
        this.strokeCap = Cap.BUTT;
        this.strokeJoin = Join.MITER;
        this.textAlign = Align.LEFT;
        this.typeface = Typeface.DEFAULT;
        this.shader = null;
    }

    public void set(Paint src) {
        if (src == null) return;
        new Paint(src).copyInto(this);
    }

    private void copyInto(Paint dst) {
        dst.flags = flags;
        dst.color = color;
        dst.textSize = textSize;
        dst.strokeWidth = strokeWidth;
        dst.style = style;
        dst.strokeCap = strokeCap;
        dst.strokeJoin = strokeJoin;
        dst.textAlign = textAlign;
        dst.typeface = typeface;
        dst.shader = shader;
    }

    public int getFlags() { return flags; }
    public void setFlags(int flags) { this.flags = flags; }

    public void setAntiAlias(boolean aa) { flags = aa ? (flags | ANTI_ALIAS_FLAG) : (flags & ~ANTI_ALIAS_FLAG); }
    public boolean isAntiAlias() { return (flags & ANTI_ALIAS_FLAG) != 0; }
    public void setDither(boolean dither) { flags = dither ? (flags | DITHER_FLAG) : (flags & ~DITHER_FLAG); }
    public void setFilterBitmap(boolean filter) { flags = filter ? (flags | FILTER_BITMAP_FLAG) : (flags & ~FILTER_BITMAP_FLAG); }
    public void setSubpixelText(boolean subpixelText) { flags = subpixelText ? (flags | SUBPIXEL_TEXT_FLAG) : (flags & ~SUBPIXEL_TEXT_FLAG); }
    public void setLinearText(boolean linearText) { flags = linearText ? (flags | LINEAR_TEXT_FLAG) : (flags & ~LINEAR_TEXT_FLAG); }
    public void setFakeBoldText(boolean fakeBoldText) { flags = fakeBoldText ? (flags | FAKE_BOLD_TEXT_FLAG) : (flags & ~FAKE_BOLD_TEXT_FLAG); }
    public void setUnderlineText(boolean underlineText) { flags = underlineText ? (flags | UNDERLINE_TEXT_FLAG) : (flags & ~UNDERLINE_TEXT_FLAG); }
    public void setStrikeThruText(boolean strikeThruText) { flags = strikeThruText ? (flags | STRIKE_THRU_TEXT_FLAG) : (flags & ~STRIKE_THRU_TEXT_FLAG); }

    public int getColor() { return color; }
    public void setColor(int color) { this.color = color; }
    public int getAlpha() { return (color >>> 24) & 0xFF; }
    public void setAlpha(int a) { this.color = (color & 0x00FFFFFF) | ((a & 0xFF) << 24); }

    public Shader getShader() { return shader; }
    public Shader setShader(Shader shader) { Shader old = this.shader; this.shader = shader; return old; }

    public void setStrokeCap(Cap cap) { this.strokeCap = cap == null ? Cap.BUTT : cap; }
    public Cap getStrokeCap() { return strokeCap; }
    public void setStrokeJoin(Join join) { this.strokeJoin = join == null ? Join.MITER : join; }
    public Join getStrokeJoin() { return strokeJoin; }
    public void setStrokeMiter(float miter) { }
    public void setStrokeWidth(float width) { this.strokeWidth = width; }
    public float getStrokeWidth() { return strokeWidth; }

    public Style getStyle() { return style; }
    public void setStyle(Style style) { this.style = style == null ? Style.FILL : style; }

    public void setTextAlign(Align align) { this.textAlign = align == null ? Align.LEFT : align; }
    public Align getTextAlign() { return textAlign; }

    public Typeface getTypeface() { return typeface; }
    public Typeface setTypeface(Typeface typeface) { Typeface old = this.typeface; this.typeface = typeface; return old; }

    public void setTextSize(float textSize) { this.textSize = textSize; }
    public float getTextSize() { return textSize; }
    public void setTextScaleX(float scaleX) { this.textScaleX = scaleX; }
    public float getTextScaleX() { return textScaleX; }
    public void setTextSkewX(float skewX) { this.textSkewX = skewX; }
    public float getTextSkewX() { return textSkewX; }
    public void setLetterSpacing(float letterSpacing) { this.letterSpacing = letterSpacing; }
    public float getLetterSpacing() { return letterSpacing; }
    public void setShadowLayer(float radius, float dx, float dy, int shadowColor) { }
    public void clearShadowLayer() { }
    public void setHinting(int mode) { }
    public void setElegantTextHeight(boolean elegant) { }
    public void setFontFeatureSettings(String settings) { }
    public String getFontFeatureSettings() { return null; }
    public void setTextLocale(java.util.Locale locale) { }
    public java.util.Locale getTextLocale() { return java.util.Locale.getDefault(); }

    /** 桌面端无字体引擎：按 0.6em/字符估算，保证非零且与 TextPaint 口径一致。 */
    public float measureText(String text) { return text == null ? 0f : text.length() * textSize * 0.6f; }
    public float measureText(CharSequence text) { return text == null ? 0f : text.length() * textSize * 0.6f; }
    public float measureText(CharSequence text, int start, int end) {
        if (text == null) return 0f;
        return Math.max(0, end - start) * textSize * 0.6f;
    }
    public float measureText(char[] text, int index, int count) { return Math.max(0, count) * textSize * 0.6f; }

    public int breakText(String text, boolean measureForwards, float maxWidth, float[] measuredWidth) {
        if (text == null || maxWidth <= 0) {
            if (measuredWidth != null && measuredWidth.length > 0) measuredWidth[0] = 0f;
            return 0;
        }
        float per = Math.max(1f, textSize * 0.6f);
        int n = Math.min(text.length(), (int) (maxWidth / per));
        if (measuredWidth != null && measuredWidth.length > 0) measuredWidth[0] = n * per;
        return n;
    }

    public void getTextBounds(String text, int start, int end, Rect bounds) {
        if (bounds == null) return;
        float w = (text == null ? 0f : Math.max(0, end - start) * textSize * 0.6f);
        bounds.set(0, (int) -textSize, (int) w, 0);
    }

    public void getTextBounds(char[] text, int index, int count, Rect bounds) {
        if (bounds == null) return;
        bounds.set(0, (int) -textSize, (int) (Math.max(0, count) * textSize * 0.6f), 0);
    }

    public FontMetrics getFontMetrics() { return getFontMetrics(new FontMetrics()); }

    public FontMetrics getFontMetrics(FontMetrics fm) {
        if (fm == null) fm = new FontMetrics();
        fm.ascent = -textSize * 0.8f;
        fm.descent = textSize * 0.2f;
        fm.top = -textSize;
        fm.bottom = textSize * 0.25f;
        fm.leading = 0f;
        return fm;
    }

    public FontMetricsInt getFontMetricsInt() { return getFontMetricsInt(new FontMetricsInt()); }

    public FontMetricsInt getFontMetricsInt(FontMetricsInt fm) {
        if (fm == null) fm = new FontMetricsInt();
        fm.ascent = (int) (-textSize * 0.8f);
        fm.descent = (int) (textSize * 0.2f);
        fm.top = (int) (-textSize);
        fm.bottom = (int) (textSize * 0.25f);
        fm.leading = 0;
        return fm;
    }

    public void setXfermode(Object xfermode) { }
    public Object getXfermode() { return null; }
    public void setMaskFilter(Object maskfilter) { }
    public void setColorFilter(Object filter) { }
    public int getTextWidths(String text, float[] widths) { return (int) measureText(text); }
    public boolean getFillPath(Path src, Path dst) { return false; }
    public int getHashCode() { return System.identityHashCode(this); }
}
