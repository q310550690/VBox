package android.widget;

import android.content.Context;

/** Switch stub —— 开关控件（自绘设置面板）。 */
public class Switch extends CompoundButton {

    private boolean showText = true;

    public Switch(Context context) { super(context); }

    public Switch(Context context, android.util.AttributeSet attrs) { super(context); }

    @Override
    public void setChecked(boolean checked) { super.setChecked(checked); }

    public void setShowText(boolean showText) { this.showText = showText; }

    public boolean getShowText() { return showText; }

    public void setTextOn(CharSequence textOn) { }

    public void setTextOff(CharSequence textOff) { }

    public void setThumbTextPadding(int pixels) { }
}
