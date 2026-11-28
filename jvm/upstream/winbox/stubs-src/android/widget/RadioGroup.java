package android.widget;

import android.content.Context;

/**
 * RadioGroup stub —— 单选容器。
 * 自绘 UI 用它维护 mode 选择（如解析线路/画质），check() 会同步内部 id。
 */
public class RadioGroup extends LinearLayout {

    public interface OnCheckedChangeListener {
        void onCheckedChanged(RadioGroup group, int checkedId);
    }

    private int checkedId = -1;
    private OnCheckedChangeListener listener;

    public RadioGroup(Context context) { super(context); }

    public RadioGroup(Context context, android.util.AttributeSet attrs) { super(context, attrs); }

    public int getCheckedRadioButtonId() { return checkedId; }

    public void check(int id) {
        if (checkedId == id) return;
        checkedId = id;
        if (listener != null) listener.onCheckedChanged(this, id);
    }

    public void clearCheck() { checkedId = -1; }

    public void setOnCheckedChangeListener(OnCheckedChangeListener listener) { this.listener = listener; }

    public void setOnCheckedStateChangeListener(Object listener) { }
}
