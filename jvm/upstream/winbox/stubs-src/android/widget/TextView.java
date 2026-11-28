package android.widget;

import android.content.Context;
import android.text.Editable;
import android.view.View;
import android.view.ViewGroup;

/** TextView stub（蜘蛛用于弹窗/提示文案，无 UI 宿主故全部 no-op）。 */
public class TextView extends View {
    private CharSequence mText = "";
    private CharSequence mHint;

    public TextView(Context context) { super(); }

    public void setText(CharSequence text) { this.mText = text; }
    public void setText(int resId) { }
    public CharSequence getText() { return mText; }
    public Editable getEditableText() { return null; }
    public void setHint(CharSequence hint) { this.mHint = hint; }
    public void setHint(int resId) { }
    public CharSequence getHint() { return mHint; }
    public void setSingleLine(boolean singleLine) { this.mMaxLines = singleLine ? 1 : Integer.MAX_VALUE; }
    public void setMaxLines(int maxLines) { this.mMaxLines = maxLines <= 0 ? Integer.MAX_VALUE : maxLines; }
    public void setTextSize(float size) { this.mTextSize = size; }
    public void setTextColor(int color) { this.mTextColor = color; this.mCurrentTextColor = color; }
    public void setTypeface(android.graphics.Typeface tf) { if (tf != null) this.mTypeface = tf; }
    public void setTypeface(android.graphics.Typeface tf, int style) {
        if (tf != null) this.mTypeface = tf;
        this.mBold = (style & android.graphics.Typeface.BOLD) != 0;
    }
    public void setGravity(int gravity) { this.mGravity = gravity; }
    @Override public void setPadding(int l, int t, int r, int b) { super.setPadding(l, t, r, b); }
    @Override public void setLayoutParams(ViewGroup.LayoutParams params) { super.setLayoutParams(params); }

    // ---------------- 自绘 UI 补齐（apigap 扫描确认调用面） ----------------

    private int mTextColor = 0xFF000000;
    private int mHintTextColor = 0xFF808080;
    private int mCurrentTextColor = 0xFF000000;
    private float mTextSize = 16f;
    private int mGravity = 0;
    private boolean mBold = false;
    private int mMaxLines = Integer.MAX_VALUE;
    private android.graphics.Typeface mTypeface = android.graphics.Typeface.DEFAULT;
    private final android.text.TextPaint mTextPaint = new android.text.TextPaint();
    private android.text.TextUtils.TruncateAt mEllipsize;
    private boolean mHorizontallyScrolling;
    private int mImeOptions;
    private int mInputType;
    private int mMarqueeRepeatLimit;
    private int mMinHeight;
    private int mMinWidth;
    private int mMinLines;
    private boolean mTextEnabled = true;
    private OnEditorActionListener mEditorActionListener;

    public int getCurrentTextColor() { return mCurrentTextColor; }

    public int getGravity() { return mGravity; }

    public android.text.TextPaint getPaint() { return mTextPaint; }

    public int getSelectionStart() { return 0; }

    public int getSelectionEnd() { return 0; }

    public android.content.res.ColorStateList getTextColors() {
        return android.content.res.ColorStateList.valueOf(mTextColor);
    }

    public float getTextSize() { return mTextSize; }

    public android.graphics.Typeface getTypeface() { return mTypeface; }

    public boolean isBold() {
        return mBold || (mTypeface != null && mTypeface.isBold());
    }

    public int getMaxLines() { return mMaxLines; }

    public int length() {
        return mText == null ? 0 : mText.length();
    }

    public void setEllipsize(android.text.TextUtils.TruncateAt where) { mEllipsize = where; }

    @Override
    public void setEnabled(boolean enabled) { mTextEnabled = enabled; }

    public boolean isTextEnabled() { return mTextEnabled; }

    public void setHintTextColor(int color) { mHintTextColor = color; }

    public void setHorizontallyScrolling(boolean whether) { mHorizontallyScrolling = whether; }

    public void setImeOptions(int imeOptions) { mImeOptions = imeOptions; }

    public int getImeOptions() { return mImeOptions; }

    public void setInputType(int type) { mInputType = type; }

    public int getInputType() { return mInputType; }

    public void setMarqueeRepeatLimit(int marqueeLimit) { mMarqueeRepeatLimit = marqueeLimit; }

    public void setMinHeight(int minHeight) { mMinHeight = minHeight; }

    public int getMinHeight() { return mMinHeight; }

    public void setMinWidth(int minWidth) { mMinWidth = minWidth; }

    public int getMinWidth() { return mMinWidth; }

    public void setMinLines(int minLines) { mMinLines = minLines; }

    public int getMinLines() { return mMinLines; }

    public void setOnEditorActionListener(OnEditorActionListener l) { mEditorActionListener = l; }

    @Override
    public void setSelected(boolean selected) { super.setSelected(selected); }

    public void setTextColor(android.content.res.ColorStateList colors) {
        if (colors != null) mTextColor = colors.getDefaultColor();
    }

    public void setTextSize(int unit, float size) { mTextSize = size; }

    public void setLineSpacing(float add, float mult) { }

    public void setLines(int lines) { }

    public void setMaxHeight(int maxHeight) { }

    public void setMaxWidth(int maxWidth) { }

    public void setMaxEms(int maxEms) { }

    public void setEms(int ems) { }

    public void setSingleLine() { }

    public void setAllCaps(boolean allCaps) { }

    public void setLetterSpacing(float letterSpacing) { }

    public void setTextAppearance(int resId) { }

    public void setTextIsSelectable(boolean selectable) { }

    public android.text.Editable getEditableText2() { return null; }

    public interface OnEditorActionListener {
        boolean onEditorAction(TextView v, int actionId, android.view.KeyEvent event);
    }

}
