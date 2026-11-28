package android.widget;

import android.content.Context;
import android.util.AttributeSet;
import android.view.View;

/** ProgressBar stub —— 进度/加载圈（自绘 UI 缓冲提示）。 */
public class ProgressBar extends View {

    private int progress;
    private int max = 100;
    private boolean indeterminate;

    public ProgressBar(Context context) { super(context); }

    public ProgressBar(Context context, AttributeSet attrs) { super(context, attrs); }

    public ProgressBar(Context context, AttributeSet attrs, int defStyleAttr) {
        super(context, attrs, defStyleAttr);
    }

    public void setIndeterminate(boolean indeterminate) { this.indeterminate = indeterminate; }

    public boolean isIndeterminate() { return indeterminate; }

    public void setMax(int max) { this.max = max; }

    public int getMax() { return max; }

    public void setProgress(int progress) { this.progress = progress; }

    public int getProgress() { return progress; }

    public void setSecondaryProgress(int secondaryProgress) { }

    public void setProgressDrawable(android.graphics.drawable.Drawable d) { }

    public void setIndeterminateDrawable(android.graphics.drawable.Drawable d) { }

    public void setVisibility(int visibility) { super.setVisibility(visibility); }
}
