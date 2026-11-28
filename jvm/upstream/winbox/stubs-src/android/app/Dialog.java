package android.app;

import android.content.Context;
import android.content.DialogInterface;
import android.view.View;
import android.view.Window;

/**
 * Dialog stub：蜘蛛用 AlertDialog.Builder / 自绘 Dialog 子类搭「输入框 + 确定/取消」交互 UI。
 * 桌面无 Android 窗口，这里保留完整可编译签名；show() 时把对话框登记为 UI 事件（见 UiEvents），
 * 由 VBox 前端渲染等价弹窗并在用户操作后回调 listener。
 *
 * 关键点：配置中心 / 网盘登录的弹窗是 payload 内部 merge.* 混淆类实例化的
 * **Dialog 子类**（不是 android.app.AlertDialog），因此这里对任何子类的 show() 都登记事件
 * （用 uiRecorded 去重，避免 AlertDialog.show() 的精细 spec 与基类兜底记录重复）。
 */
public class Dialog implements DialogInterface {
    protected Context mContext;
    protected CharSequence mTitle;
    protected CharSequence mMessage;
    protected View mContentView;
    protected Window mWindow;
    /** 该 Dialog 是否已登记过 UI 事件（子类重写 show() 调 super.show() 时防重复）。 */
    public boolean uiRecorded;
    /**
     * 是否处于 showing 状态。桌面无窗口，但载荷的异步 UI 逻辑会先判 `dialog.isShowing()`
     * 再继续（例如配置中心登录弹窗：show() 之后 post 一个 Runnable，里面
     * `if (!dialog.isShowing()) return;` 才继续填充网盘列表 / 弹下一级对话框），
     * 所以这里必须真实记录 show/dismiss，否则异步链路整条静默中断。
     */
    private boolean mShowing;

    public Dialog(Context context) {
        this.mContext = context;
    }

    public Dialog(Context context, int themeResId) {
        this.mContext = context;
    }

    public void setTitle(CharSequence title) { this.mTitle = title; }
    public void setTitle(int titleId) { }
    public void setMessage(CharSequence message) { this.mMessage = message; }
    public void setContentView(View view) { this.mContentView = view; }
    public void setContentView(int layoutResID) { }
    public void addContentView(View view, android.view.ViewGroup.LayoutParams params) { }

    /** 自绘弹窗常用 dialog.getWindow().xxx() 配置窗口；给一个非 null 的 Window 桩。 */
    public Window getWindow() {
        if (mWindow == null) mWindow = new Window();
        return mWindow;
    }

    public View getCurrentFocus() {
        Window w = getWindow();
        return w == null ? null : w.getDecorView();
    }

    public void setCanceledOnTouchOutside(boolean cancel) { }
    public void setOnKeyListener(DialogInterface.OnKeyListener onKeyListener) { }
    public void setOwnerActivity(Activity activity) { }

    public void show() {
        mShowing = true;
        if (Boolean.getBoolean("tvbox.ui.trace")) {
            System.err.println("[ui-trace] Dialog.show " + getClass().getName()
                    + " content=" + (mContentView == null ? "null" : mContentView.getClass().getName()));
        }
        if (!uiRecorded) {
            uiRecorded = true;
            UiEvents.Pending p = new UiEvents.Pending();
            p.dialog = this;
            p.type = "dialog";
            p.title = mTitle == null ? null : mTitle.toString();
            p.message = mMessage == null ? null : mMessage.toString();
            p.view = mContentView;
            p.viewClass = getClass().getName();
            UiEvents.record(p);
        }
    }

    public void hide() { mShowing = false; }
    @Override public void dismiss() {
        mShowing = false;
        android.app.UiEvents.onDismissed(this);
        if (Boolean.getBoolean("tvbox.ui.trace")) {
            System.err.println("[ui-trace] Dialog.dismiss " + getClass().getName());
        }
    }
    @Override public void cancel() { dismiss(); }
    public boolean isShowing() { return mShowing; }
    public void setOnDismissListener(OnDismissListener listener) { }
    public void setOnCancelListener(OnCancelListener listener) { }
    public void setCancelable(boolean flag) { }
    public Context getContext() { return mContext; }
}
