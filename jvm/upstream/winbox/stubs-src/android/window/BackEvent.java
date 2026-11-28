package android.window;

/** BackEvent stub —— 返回手势进度事件（桌面无手势，进度恒 0）。 */
public class BackEvent {

    public BackEvent() { }

    public float getProgress() { return 0f; }

    public float getTouchX() { return 0f; }

    public float getTouchY() { return 0f; }

    public int getSwipeEdge() { return 0; }
}
