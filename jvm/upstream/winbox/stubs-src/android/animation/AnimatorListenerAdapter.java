package android.animation;

/**
 * AnimatorListenerAdapter stub —— 顶层适配器类（payload 以
 * android/animation/AnimatorListenerAdapter 引用；Animator 内部另有一个同名嵌套类，
 * 两者二进制名不同，需同时存在）。
 * 同时提供 Android 公共 API 的 1 参回调与本地 Animator$AnimatorListener 的 2 参回调。
 */
public class AnimatorListenerAdapter implements Animator.AnimatorListener {

    public AnimatorListenerAdapter() { }

    public AnimatorListenerAdapter(boolean unused) { }

    @Override
    public void onAnimationStart(Animator animation, boolean isReverse) { }

    @Override
    public void onAnimationEnd(Animator animation, boolean isReverse) { }

    @Override
    public void onAnimationCancel(Animator animation) { }

    @Override
    public void onAnimationRepeat(Animator animation) { }

    public void onAnimationStart(Animator animation) { }

    public void onAnimationEnd(Animator animation) { }

    public void onAnimationPause(Animator animation) { }

    public void onAnimationResume(Animator animation) { }
}
