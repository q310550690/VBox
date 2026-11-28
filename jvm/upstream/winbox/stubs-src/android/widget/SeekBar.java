package android.widget;

import android.content.Context;

/** SeekBar stub —— 拖动条（自绘 UI 音量/进度）。 */
public class SeekBar extends ProgressBar {

    public interface OnSeekBarChangeListener {
        void onProgressChanged(SeekBar seekBar, int progress, boolean fromUser);

        void onStartTrackingTouch(SeekBar seekBar);

        void onStopTrackingTouch(SeekBar seekBar);
    }

    private OnSeekBarChangeListener listener;

    public SeekBar(Context context) { super(context); }

    public SeekBar(Context context, android.util.AttributeSet attrs) { super(context, attrs); }

    public void setOnSeekBarChangeListener(OnSeekBarChangeListener listener) { this.listener = listener; }

    public void setThumb(android.graphics.drawable.Drawable thumb) { }

    public void setThumbOffset(int thumbOffset) { }
}
