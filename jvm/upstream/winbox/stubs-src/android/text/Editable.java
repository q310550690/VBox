package android.text;

/** Editable stub：桌面输入框的文本容器（EditText.getText() 返回它的实例）。 */
public interface Editable extends CharSequence {
    Editable replace(int st, int en, CharSequence text);
    Editable clear();
    boolean isEmpty();
}
