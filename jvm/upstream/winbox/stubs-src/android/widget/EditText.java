package android.widget;

import android.content.Context;
import android.text.Editable;
import android.text.EditableImpl;

/**
 * EditText stub：蜘蛛用它做「输入 Cookie/Token/账号」等交互。
 * 桌面版没有真实控件，但文本状态要保真：
 *  - getText() 返回可写 Editable（payload 常 getText().toString()，返回 null 会 NPE）；
 *  - UiEvents 回填用户输入时调用 setText，listener 里再 getText 就能读到；
 *  - getHint() 供前端显示占位提示。
 */
public class EditText extends TextView {
    private final EditableImpl mEditable = new EditableImpl();

    public EditText(Context context) { super(context); }

    @Override public void setText(CharSequence text) {
        mEditable.clear();
        if (text != null) mEditable.replace(0, 0, text);
    }
    @Override public Editable getText() { return mEditable; }
    public Editable getEditableText() { return mEditable; }
    public Editable getEditableTextNonNull() { return mEditable; }
    public void setInputType(int type) { }
    public void setSelection(int index) { }
    public int getSelectionStart() { return mEditable.length(); }
    public int getSelectionEnd() { return mEditable.length(); }
    public void setSingleLine(boolean singleLine) { }
}
