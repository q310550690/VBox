package android.widget;

import android.content.Context;

/**
 * CompoundButton stub —— 复选/单选/开关的公共基类。
 * 自绘设置面板会用 isChecked/setChecked/toggle 维持开关状态。
 */
public class CompoundButton extends Button {

    public interface OnCheckedChangeListener {
        void onCheckedChanged(CompoundButton buttonView, boolean isChecked);
    }

    private boolean checked;
    private OnCheckedChangeListener listener;

    public CompoundButton(Context context) { super(context); }

    public CompoundButton(Context context, android.util.AttributeSet attrs) { super(context); }

    public CompoundButton(Context context, android.util.AttributeSet attrs, int defStyleAttr) {
        super(context);
    }

    public boolean isChecked() { return checked; }

    public void setChecked(boolean checked) {
        if (this.checked == checked) return;
        this.checked = checked;
        if (listener != null) listener.onCheckedChanged(this, checked);
    }

    public void toggle() { setChecked(!checked); }

    public void setOnCheckedChangeListener(OnCheckedChangeListener listener) { this.listener = listener; }

    public void setButtonDrawable(android.graphics.drawable.Drawable drawable) { }

    public void setButtonDrawable(int resId) { }
}
