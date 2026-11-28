package android.text;

/** Editable 的可变文本实现：桌面 EditText 的输入容器（UiEvents 回填时 setText 生效）。 */
public class EditableImpl implements Editable {
    private final StringBuilder mText = new StringBuilder();

    public EditableImpl() { }
    public EditableImpl(CharSequence init) { if (init != null) mText.append(init); }

    @Override public int length() { return mText.length(); }
    @Override public char charAt(int index) { return mText.charAt(index); }
    @Override public CharSequence subSequence(int start, int end) { return mText.subSequence(start, end); }
    @Override public Editable replace(int st, int en, CharSequence text) {
        mText.replace(st, en, text == null ? "" : text.toString());
        return this;
    }
    @Override public Editable clear() { mText.setLength(0); return this; }
    @Override public boolean isEmpty() { return mText.length() == 0; }
    @Override public String toString() { return mText.toString(); }
}
