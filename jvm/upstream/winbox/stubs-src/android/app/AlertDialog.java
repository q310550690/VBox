package android.app;

import android.content.Context;
import android.content.DialogInterface;
import android.view.View;

/**
 * AlertDialog stub（含 Builder）。
 *
 * 桌面无 Android 窗口，但「配置中心 / 网盘登录」等交互全靠 AlertDialog + EditText：
 * 这里不再一律 no-op，而是把 Builder 的配置收集成 {@link UiEvents.Pending}，
 * show() 时登记事件（由 VBox 前端渲染等价弹窗，用户输入后经 __uiInput__ 回调 listener）。
 * 详见 UiEvents 的类注释。
 */
public class AlertDialog extends Dialog {

    /** 由 Builder 构造时携带的 UI 规格；show() 时登记（单次）。 */
    UiEvents.Pending spec;

    public AlertDialog(Context context) {
        super(context);
    }

    @Override
    public void show() {
        uiRecorded = true;
        if (spec != null) {
            spec.dialog = this;
            spec.viewClass = getClass().getName();
            UiEvents.record(spec);
            spec = null;
        } else {
            UiEvents.Pending p = new UiEvents.Pending();
            p.dialog = this;
            p.title = mTitle == null ? null : mTitle.toString();
            p.message = mMessage == null ? null : mMessage.toString();
            p.view = mContentView;
            UiEvents.record(p);
        }
        super.show();
    }

    public static class Builder {
        private final Context mContext;
        private CharSequence mTitle;
        private CharSequence mMessage;
        private View mView;
        private CharSequence mPosText, mNegText, mNeuText;
        private DialogInterface.OnClickListener mPos, mNeg, mNeu, mItem;
        private CharSequence[] mItems;
        private int mChecked = -1;
        private boolean mMulti;
        private DialogInterface.OnDismissListener mDismiss;
        private DialogInterface.OnCancelListener mCancel;

        public Builder(Context context) {
            this.mContext = context;
        }

        public Builder setTitle(CharSequence title) { this.mTitle = title; return this; }
        public Builder setTitle(int titleId) { this.mTitle = mContext.getText(titleId); return this; }
        public Builder setMessage(CharSequence message) { this.mMessage = message; return this; }
        public Builder setMessage(int messageId) { this.mMessage = mContext.getText(messageId); return this; }
        public Builder setView(View view) { this.mView = view; return this; }
        public Builder setIcon(int iconId) { return this; }
        public Builder setCancelable(boolean cancelable) { return this; }
        public Builder setPositiveButton(CharSequence text, DialogInterface.OnClickListener listener) {
            this.mPosText = text; this.mPos = listener; return this;
        }
        public Builder setPositiveButton(int textId, DialogInterface.OnClickListener listener) {
            this.mPosText = mContext.getText(textId); this.mPos = listener; return this;
        }
        public Builder setNegativeButton(CharSequence text, DialogInterface.OnClickListener listener) {
            this.mNegText = text; this.mNeg = listener; return this;
        }
        public Builder setNegativeButton(int textId, DialogInterface.OnClickListener listener) {
            this.mNegText = mContext.getText(textId); this.mNeg = listener; return this;
        }
        public Builder setNeutralButton(CharSequence text, DialogInterface.OnClickListener listener) {
            this.mNeuText = text; this.mNeu = listener; return this;
        }
        public Builder setNeutralButton(int textId, DialogInterface.OnClickListener listener) {
            this.mNeuText = mContext.getText(textId); this.mNeu = listener; return this;
        }
        public Builder setItems(CharSequence[] items, DialogInterface.OnClickListener listener) {
            this.mItems = items; this.mItem = listener; return this;
        }
        public Builder setSingleChoiceItems(CharSequence[] items, int checkedItem, DialogInterface.OnClickListener listener) {
            this.mItems = items; this.mChecked = checkedItem; this.mItem = listener; return this;
        }
        public Builder setMultiChoiceItems(CharSequence[] items, boolean[] checkedItems, DialogInterface.OnMultiChoiceClickListener listener) {
            this.mItems = items; this.mMulti = true; return this;
        }
        public Builder setAdapter(android.widget.ListAdapter adapter, DialogInterface.OnClickListener listener) {
            this.mItem = listener; return this;
        }
        public Builder setOnDismissListener(DialogInterface.OnDismissListener listener) { this.mDismiss = listener; return this; }
        public Builder setOnCancelListener(DialogInterface.OnCancelListener listener) { this.mCancel = listener; return this; }

        private UiEvents.Pending build() {
            UiEvents.Pending p = new UiEvents.Pending();
            p.title = mTitle == null ? null : mTitle.toString();
            p.message = mMessage == null ? null : mMessage.toString();
            p.view = mView;
            p.items = mItems;
            p.checked = mChecked;
            p.multi = mMulti;
            p.posText = mPosText == null ? null : mPosText.toString();
            p.negText = mNegText == null ? null : mNegText.toString();
            p.neuText = mNeuText == null ? null : mNeuText.toString();
            p.positiveListener = mPos;
            p.negativeListener = mNeg;
            p.neutralListener = mNeu;
            p.itemListener = mItem;
            p.dismissListener = mDismiss;
            p.cancelListener = mCancel;
            return p;
        }

        public AlertDialog create() {
            AlertDialog d = new AlertDialog(mContext);
            d.spec = build();
            return d;
        }

        public AlertDialog show() {
            AlertDialog d = create();
            d.show();
            return d;
        }
    }
}
