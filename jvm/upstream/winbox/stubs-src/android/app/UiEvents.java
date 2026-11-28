package android.app;

import android.content.DialogInterface;

import java.util.ArrayList;
import java.util.List;

/**
 * 桌面 UI 事件桥：把蜘蛛在「无 Android 窗口」的桌面宿主里弹出的 AlertDialog / Dialog
 * 记录成结构化事件，交给 VBox 前端渲染成等价弹窗；用户在桌面输入后回填，
 * 再回调蜘蛛注册的 listener —— 让「配置中心 / 网盘登录」这类交互在桌面闭环。
 *
 * 协议（宿主侧，见 jvm/host/src/SpiderHost.java 的 __ui__ 分支）：
 *   __ui__        取事件 JSON（数组，不清空；含 id 供回填）
 *   __uiClear__   清空事件
 *   __uiInput__   r[0]=id, r[1]=输入文本（可空）, r[2]=which（-1 确定 / -2 取消 / -3 其他 / >=0 列表项）
 *
 * 事件形如：
 *   {"id":1,"type":"dialog","title":"...","message":"...","hint":"...","text":"...",
 *    "items":["a","b"],"checked":-1,"positive":"确定","negative":"取消","neutral":null}
 *
 * 说明：Android 的真实 UI 线程模型这里不存在，show() 同步记录后即返回；
 *       蜘蛛若在 show() 之后立刻读结果（极少数），读到的是空——目前 aowu 的配置中心
 *       全部是「listener 回调」模式，可正常工作。
 */
public final class UiEvents {

    /** 一条待回填的 UI 事件（dialog 目前只有这一种）。 */
    public static final class Pending {
        public int id;
        public String type = "dialog";
        public String title;
        public String message;
        public CharSequence[] items;
        public int checked = -1;
        public boolean multi;
        public String posText, negText, neuText;
        public android.view.View view;
        /** 创建该弹窗的类（自绘 Dialog 子类时便于前端/调试定位）。 */
        public String viewClass;
        /** 视图树里可读的文本摘要（TextView 文本 / EditText hint，自绘弹窗靠它展示内容）。 */
        public String viewText;
        public DialogInterface.OnClickListener positiveListener;
        public DialogInterface.OnClickListener negativeListener;
        public DialogInterface.OnClickListener neutralListener;
        public DialogInterface.OnClickListener itemListener;
        public DialogInterface.OnDismissListener dismissListener;
        public DialogInterface.OnCancelListener cancelListener;
        public Dialog dialog;
        public boolean submitted;
        /** 视图树快照 JSON（按需给前端渲染自绘弹窗；节点下标用于 __uiClick__/__uiFill__）。 */
        public String viewTree;
        /** 与 viewTree 下标一一对应的 View 引用（仅内存，不序列化）。 */
        public final List<android.view.View> nodes = new ArrayList<android.view.View>();
        /** 与 nodes 一一对应的深度（0 = 弹窗根），前端据此重建嵌套结构。 */
        public final List<Integer> depths = new ArrayList<Integer>();
        /** 弹窗 Window 背景色（ARGB；0 = 未设置） */
        public int windowBg = 0;
        /** measure/layout 结果：每个 View 的最终 [x,y,w,h]（相对父容器） */
        public java.util.Map<android.view.View, int[]> positions =
                new java.util.IdentityHashMap<android.view.View, int[]>();
    }

    private static final List<Pending> PENDING = new ArrayList<Pending>();
    private static int SEQ = 0;

    private UiEvents() { }

    /** 弹窗被 dismiss/cancel：从待处理列表移除，前端据此收起对应层。 */
    public static synchronized void onDismissed(android.app.Dialog dialog) {
        if (dialog == null) return;
        for (int i = PENDING.size() - 1; i >= 0; i--) {
            if (PENDING.get(i).dialog == dialog) {
                Pending p = PENDING.get(i);
                PENDING.remove(i);
                if (p.dismissListener != null) {
                    try { p.dismissListener.onDismiss(dialog); } catch (Throwable ignored) { }
                }
                System.err.println("[ui] dialog#" + p.id + " dismissed");
            }
        }
    }

    /** 关闭指定 id 的弹窗（桌面点遮罩层时只关最上层）。 */
    public static synchronized String dismissById(int id) {
        for (int i = 0; i < PENDING.size(); i++) {
            Pending p = PENDING.get(i);
            if (p.id != id) continue;
            if (p.dialog != null) {
                p.dialog.dismiss();
            } else {
                PENDING.remove(i);
            }
            return "{\"ok\":true,\"id\":" + id + "}";
        }
        return "{\"ok\":false,\"err\":\"unknown id " + id + "\"}";
    }

    public static synchronized Pending record(Pending p) {        SEQ += 1;
        p.id = SEQ;
        p.windowBg = windowBackgroundColor(p.dialog);
        if (p.viewText == null) p.viewText = describeView(p.view);
        p.nodes.clear();
        p.depths.clear();
        collectNodes(p.view, p.nodes, p.depths, 0);
        p.positions = UiLayout.run(p.view);
        p.viewTree = treeJson(p.nodes, p.depths, p.positions);
        PENDING.add(p);
        System.err.println("[ui] dialog#" + p.id + " title=" + p.title + " message=" + p.message
                + (p.items != null ? " items=" + p.items.length : "")
                + (p.view instanceof android.widget.EditText ? " edit" : ""));
        return p;
    }

    /** 弹窗 Window 背景色：自绘二维码弹窗会把整窗背景设成深色，文字才是白色。 */
    private static int windowBackgroundColor(android.app.Dialog dialog) {
        try {
            if (dialog == null || dialog.getWindow() == null) return 0;
            android.graphics.drawable.Drawable bg = dialog.getWindow().getBackground();
            if (bg instanceof android.graphics.drawable.ColorDrawable) {
                return ((android.graphics.drawable.ColorDrawable) bg).getColor();
            }
            if (bg instanceof android.graphics.drawable.GradientDrawable) {
                return ((android.graphics.drawable.GradientDrawable) bg).getColor();
            }
        } catch (Throwable ignored) { }
        return 0;
    }

    /** 记录 Toast：载荷常用 Toast 反馈登录结果/错误（如「夸克 cookie 无效」），桌面端把它作为事件交给前端显示。 */
    public static synchronized Pending recordToast(String text) {
        Pending p = new Pending();
        SEQ += 1;
        p.id = SEQ;
        p.type = "toast";
        p.message = text == null ? "" : text;
        PENDING.add(p);
        System.err.println("[ui] toast#" + p.id + " " + p.message);
        return p;
    }

    /** 事件 JSON（不清空；前端可按 id 去重）。 */
    public static synchronized String takeJson() {
        StringBuilder sb = new StringBuilder("[");
        for (int i = 0; i < PENDING.size(); i++) {
            if (i > 0) sb.append(',');
            Pending p = PENDING.get(i);
            refresh(p);
            sb.append(jsonOf(p));
        }
        sb.append(']');
        return sb.toString();
    }

    /**
     * 等待弹窗事件出现（蜘蛛常把「弹窗」丢到 Handler/线程池里异步执行，
     * 调用方 action() 返回时事件可能还没产生）：最多等 ms 毫秒，返回当前全量事件 JSON。
     */
    public static String waitJson(long ms) {
        long deadline = System.currentTimeMillis() + Math.max(0L, ms);
        while (true) {
            synchronized (UiEvents.class) {
                if (!PENDING.isEmpty()) break;
            }
            if (System.currentTimeMillis() >= deadline) break;
            try { Thread.sleep(20L); } catch (InterruptedException ie) { Thread.currentThread().interrupt(); break; }
        }
        return takeJson();
    }

    /**
     * 等待「比 afterId 更新」的弹窗事件（点击按钮后载荷会异步再弹一个对话框，例如
     * 网盘列表 → 扫码登录/Cookie 方式选择）。与 waitJson 的区别：PENDING 非空不算数，
     * 必须出现 id > afterId 的新事件，否则等到超时再返回全量事件。
     */
    public static String waitJsonAfter(long afterId, long ms) {
        long deadline = System.currentTimeMillis() + Math.max(0L, ms);
        while (true) {
            synchronized (UiEvents.class) {
                for (int i = 0; i < PENDING.size(); i++) {
                    if (PENDING.get(i).id > afterId) return takeJson();
                }
                if (System.currentTimeMillis() >= deadline) break;
            }
            try { Thread.sleep(20L); } catch (InterruptedException ie) { Thread.currentThread().interrupt(); break; }
        }
        return takeJson();
    }

    public static synchronized String clearAll() {
        int n = PENDING.size();
        PENDING.clear();
        return "{\"cleared\":" + n + "}";
    }

    /** 回填：可选设置输入框文本，然后按 which 触发对应 listener。 */
    public static synchronized String submit(int id, String text, int which) {
        Pending p = find(id);
        if (p == null) return "{\"ok\":false,\"err\":\"unknown id " + id + "\"}";
        refresh(p);
        try {
            if (text != null) {
                android.widget.EditText edit = findEditText(p.view);
                if (edit != null) edit.setText(text);
            }
            p.submitted = true;
            DialogInterface d = p.dialog;
            if (which >= 0) {
                if (p.itemListener != null) p.itemListener.onClick(d, which);
            } else if (which == -1) {
                if (p.positiveListener != null) p.positiveListener.onClick(d, DialogInterface.BUTTON_POSITIVE);
                else if (p.itemListener != null) p.itemListener.onClick(d, DialogInterface.BUTTON_POSITIVE);
            } else if (which == -2) {
                if (p.negativeListener != null) p.negativeListener.onClick(d, DialogInterface.BUTTON_NEGATIVE);
                if (p.cancelListener != null) p.cancelListener.onCancel(d);
            } else if (which == -3) {
                if (p.neutralListener != null) p.neutralListener.onClick(d, DialogInterface.BUTTON_NEUTRAL);
            }
            return "{\"ok\":true,\"id\":" + id + "}";
        } catch (Throwable t) {
            return "{\"ok\":false,\"err\":" + q(String.valueOf(t)) + "}";
        }
    }

    private static synchronized Pending find(int id) {
        for (Pending p : PENDING) if (p.id == id) return p;
        return null;
    }

    private static void collectNodes(android.view.View v, List<android.view.View> out, List<Integer> depths, int depth) {
        if (v == null || depth > 12 || out.size() > 200) return;
        out.add(v);
        depths.add(depth);
        if (v instanceof android.view.ViewGroup) {
            android.view.ViewGroup g = (android.view.ViewGroup) v;
            int n = g.getChildCount();
            for (int i = 0; i < n; i++) collectNodes(g.getChildAt(i), out, depths, depth + 1);
        }
    }

    private static String treeJson(List<android.view.View> nodes, List<Integer> depths,
                                   java.util.Map<android.view.View, int[]> positions) {
        StringBuilder sb = new StringBuilder("[");
        for (int i = 0; i < nodes.size(); i++) {
            android.view.View v = nodes.get(i);
            if (i > 0) sb.append(',');
            sb.append('{').append("\"i\":").append(i);
            sb.append(",\"depth\":").append(depths.get(i));
            sb.append(",\"cls\":").append(q(v.getClass().getName()));
            String text = null, hint = null;
            boolean editable = v instanceof android.widget.EditText;
            if (v instanceof android.widget.TextView) {
                android.widget.TextView tv = (android.widget.TextView) v;
                CharSequence t = tv.getText();
                CharSequence h = tv.getHint();
                text = t == null ? null : t.toString();
                hint = h == null ? null : h.toString();
            }
            sb.append(",\"text\":").append(q(text));
            sb.append(",\"hint\":").append(q(hint));
            // 整棵子树的文本（自绘弹窗的可点击行通常是 LinearLayout + 两个 TextView，
            // 自身没有文本；前端靠 label 把「夸夸网盘 未登录」这样的行还原成按钮）。
            sb.append(",\"label\":").append(q(subtreeText(v, 0)));
            sb.append(",\"editable\":").append(editable);
            sb.append(",\"clickable\":").append(v.isClickable());
            sb.append(",\"touchable\":").append(v.hasTouchListener());
            sb.append(",\"listener\":").append(q(v.getClickListenerClass()));
            sb.append(",\"visibility\":").append(v.getVisibility());

            // ---- 布局 / 样式：让前端按「jar 里画的样子」还原 ----
            int[] pad = new int[]{v.getPaddingLeft(), v.getPaddingTop(),
                    v.getPaddingRight(), v.getPaddingBottom()};
            sb.append(",\"padding\":[").append(UiLayout.dp(pad[0])).append(',')
                    .append(UiLayout.dp(pad[1])).append(',')
                    .append(UiLayout.dp(pad[2])).append(',')
                    .append(UiLayout.dp(pad[3])).append(']');
            if (v instanceof android.widget.TextView) {
                android.widget.TextView tv = (android.widget.TextView) v;
                sb.append(",\"textSize\":").append(tv.getTextSize());
                sb.append(",\"textColor\":").append(tv.getCurrentTextColor());
                sb.append(",\"gravity\":").append(tv.getGravity());
                sb.append(",\"bold\":").append(tv.isBold());
                sb.append(",\"maxLines\":").append(tv.getMaxLines());
            }
            if (v instanceof android.widget.LinearLayout) {
                android.widget.LinearLayout ll = (android.widget.LinearLayout) v;
                sb.append(",\"orientation\":").append(ll.getOrientation());
                sb.append(",\"gravity\":").append(ll.getGravity());
            }
            if (v instanceof android.widget.CompoundButton) {
                sb.append(",\"checked\":").append(((android.widget.CompoundButton) v).isChecked());
            }
            if (v instanceof android.widget.ProgressBar) {
                android.widget.ProgressBar pb = (android.widget.ProgressBar) v;
                sb.append(",\"progress\":").append(pb.getProgress());
                sb.append(",\"progressMax\":").append(pb.getMax());
            }
            android.graphics.drawable.Drawable bg = v.getBackground();
            int bgColor = 0;
            float radius = 0f;
            int strokeWidth = 0, strokeColor = 0;
            if (bg instanceof android.graphics.drawable.StateListDrawable) {
                android.graphics.drawable.Drawable inner =
                        ((android.graphics.drawable.StateListDrawable) bg).getCurrent();
                if (inner != null) bg = inner;
            }
            if (bg instanceof android.graphics.drawable.LayerDrawable) {
                // RippleDrawable / LayerDrawable：取 content 层（层 0）的填充色
                android.graphics.drawable.Drawable layer =
                        ((android.graphics.drawable.LayerDrawable) bg).getDrawable(0);
                if (layer != null) bg = layer;
            }
            if (bg instanceof android.graphics.drawable.ColorDrawable) {
                bgColor = ((android.graphics.drawable.ColorDrawable) bg).getColor();
            } else if (bg instanceof android.graphics.drawable.GradientDrawable) {
                android.graphics.drawable.GradientDrawable gd = (android.graphics.drawable.GradientDrawable) bg;
                bgColor = gd.getColor();
                radius = gd.getCornerRadius();
                strokeWidth = gd.getStrokeWidth();
                strokeColor = gd.getStrokeColor();
            }
            if (bgColor == 0) bgColor = v.getBackgroundColorInt();
            sb.append(",\"bg\":").append(bgColor);
            if (radius != 0f) sb.append(",\"corner\":").append(UiLayout.dpf(radius));
            if (strokeWidth > 0) {
                sb.append(",\"stroke\":[").append(UiLayout.dp(strokeWidth)).append(',')
                        .append(strokeColor).append(']');
            }
            android.view.ViewGroup.LayoutParams lp = v.getLayoutParams();
            sb.append(",\"lp\":{");
            sb.append("\"w\":").append(lpDim(lp == null ? -2 : lp.width));
            sb.append(",\"h\":").append(lpDim(lp == null ? -2 : lp.height));
            if (lp instanceof android.view.ViewGroup.MarginLayoutParams) {
                android.view.ViewGroup.MarginLayoutParams mp = (android.view.ViewGroup.MarginLayoutParams) lp;
                sb.append(",\"ml\":").append(UiLayout.dp(mp.leftMargin));
                sb.append(",\"mt\":").append(UiLayout.dp(mp.topMargin));
                sb.append(",\"mr\":").append(UiLayout.dp(mp.rightMargin));
                sb.append(",\"mb\":").append(UiLayout.dp(mp.bottomMargin));
            }
            if (lp instanceof android.widget.LinearLayout.LayoutParams) {
                android.widget.LinearLayout.LayoutParams llp = (android.widget.LinearLayout.LayoutParams) lp;
                sb.append(",\"weight\":").append(llp.weight);
                sb.append(",\"gravity\":").append(llp.gravity);
            }
            sb.append('}');

            int[] box = positions == null ? null : positions.get(v);
            if (box != null) {
                sb.append(",\"bounds\":[").append(UiLayout.dp(box[0])).append(',')
                        .append(UiLayout.dp(box[1])).append(',')
                        .append(UiLayout.dp(box[2])).append(',')
                        .append(UiLayout.dp(box[3])).append(']');
            }
            sb.append(",\"scroll\":").append(
                    v instanceof android.widget.ScrollView
                            || v instanceof android.widget.HorizontalScrollView);
            if (v instanceof android.widget.ImageView) {
                sb.append(",\"scale\":").append(q(((android.widget.ImageView) v).getScaleType().name()));
            }

            // ---- 图片：二维码等 ImageView 位图编码成 data URL ----
            String image = null;
            if (v instanceof android.widget.ImageView) {
                image = pngDataUrl(((android.widget.ImageView) v).getBitmap());
            }
            sb.append(",\"image\":").append(q(image));
            sb.append('}');
        }
        sb.append(']');
        return sb.toString();
    }

    /** 固定尺寸从 Android px 换算到 CSS px（match_parent/wrap_content 保持 -1/-2）。 */
    private static int lpDim(int value) {
        return value > 0 ? UiLayout.dp(value) : value;
    }

    /** 位图 → `data:image/png;base64,...`（超过 512KB 的图不传，避免事件 JSON 过大）。 */    private static String pngDataUrl(android.graphics.Bitmap bitmap) {
        if (bitmap == null || bitmap.getWidth() <= 0 || bitmap.getHeight() <= 0) return null;
        try {
            java.io.ByteArrayOutputStream bos = new java.io.ByteArrayOutputStream();
            if (!bitmap.compress(android.graphics.Bitmap.CompressFormat.PNG, 100, bos)) return null;
            byte[] bytes = bos.toByteArray();
            if (bytes.length == 0 || bytes.length > 512 * 1024) return null;
            return "data:image/png;base64,"
                    + android.util.Base64.encodeToString(bytes, android.util.Base64.NO_WRAP);
        } catch (Throwable t) {
            return null;
        }
    }

    /** 子树文本摘要（深度上限 8）：行容器 / 自定义按钮的可读文案。 */
    private static String subtreeText(android.view.View v, int depth) {
        StringBuilder sb = new StringBuilder();
        appendSubtreeText(v, sb, depth);
        String text = sb.toString().trim();
        return text.isEmpty() ? null : text;
    }

    private static void appendSubtreeText(android.view.View v, StringBuilder sb, int depth) {
        if (v == null || depth > 8) return;
        if (v instanceof android.widget.TextView) {
            CharSequence t = ((android.widget.TextView) v).getText();
            if (t != null && t.length() > 0) {
                if (sb.length() > 0) sb.append(' ');
                sb.append(t);
            }
            return;
        }
        if (v instanceof android.view.ViewGroup) {
            android.view.ViewGroup g = (android.view.ViewGroup) v;
            int n = g.getChildCount();
            for (int i = 0; i < n; i++) appendSubtreeText(g.getChildAt(i), sb, depth + 1);
        }
    }

    /** 点击某个事件里视图树的第 index 个节点（可选 label：索引漂移时按文本重新定位）。 */
    public static synchronized String click(int id, int index, String label) {
        Pending p = find(id);
        if (p == null) return "{\"ok\":false,\"err\":\"unknown id " + id + "\"}";
        // 载荷会原地改写同一个弹窗（例如网盘登录 → 手动输入 Cookie 切换内容），
        // 节点列表必须重新抓，否则下标指向旧视图树。
        refresh(p);
        if (index < 0 || index >= p.nodes.size())
            return "{\"ok\":false,\"err\":\"index out of range " + index + "/" + p.nodes.size() + "\"}";
        android.view.View v = p.nodes.get(index);
        // 索引漂移兜底：请求下标的节点文本与点击时的 label 不一致时，按 label 找可点击节点
        if (label != null && !label.trim().isEmpty()) {
            String want = label.trim();
            String got = subtreeText(v, 0);
            if (got == null || !got.contains(want)) {
                for (int i = 0; i < p.nodes.size(); i++) {
                    android.view.View n = p.nodes.get(i);
                    if (!n.isClickable() && !n.hasTouchListener()) continue;
                    String text = subtreeText(n, 0);
                    if (text == null) continue;
                    if (text.equals(want)) {
                        System.err.println("[ui-click] label fallback " + index + " -> " + i + " (" + want + ")");
                        v = n;
                        break;
                    }
                }
            }
        }
        try {
            boolean ok = v.performClick();
            // 自绘按钮常用 OnTouchListener（未设 click）：桌面端补一次 DOWN/UP
            if (!ok && v.hasTouchListener()) ok = v.performTouchClick();
            return "{\"ok\":" + ok + ",\"id\":" + id + ",\"index\":" + index + "}";
        } catch (Throwable t) {
            return "{\"ok\":false,\"err\":" + q(String.valueOf(t)) + "}";
        }
    }

    /** 给某个事件里第 index 个可编辑节点填文本（不触发提交）。 */
    public static synchronized String fill(int id, int index, String text) {
        Pending p = find(id);
        if (p == null) return "{\"ok\":false,\"err\":\"unknown id " + id + "\"}";
        refresh(p);
        if (index < 0 || index >= p.nodes.size())
            return "{\"ok\":false,\"err\":\"index out of range " + index + "\"}";
        android.view.View v = p.nodes.get(index);
        if (!(v instanceof android.widget.EditText))
            return "{\"ok\":false,\"err\":\"node " + index + " is not editable\"}";
        try {
            ((android.widget.EditText) v).setText(text);
            return "{\"ok\":true,\"id\":" + id + ",\"index\":" + index + "}";
        } catch (Throwable t) {
            return "{\"ok\":false,\"err\":" + q(String.valueOf(t)) + "}";
        }
    }

    /** 递归找视图树里的第一个 EditText（自绘弹窗的输入框嵌在线性布局里）。 */
    public static android.widget.EditText findEditText(android.view.View v) {
        if (v == null) return null;
        if (v instanceof android.widget.EditText) return (android.widget.EditText) v;
        if (v instanceof android.view.ViewGroup) {
            android.view.ViewGroup g = (android.view.ViewGroup) v;
            int n = g.getChildCount();
            for (int i = 0; i < n; i++) {
                android.widget.EditText e = findEditText(g.getChildAt(i));
                if (e != null) return e;
            }
        }
        return null;
    }

    /**
     * 把视图树里的文本节点拼成摘要：自绘 Dialog 子类通常 setContentView(线性布局(TextView/EditText...))，
     * 提示语、标题、按钮文字都在这里；前端据此渲染等价弹窗。
     */
    public static String describeView(android.view.View v) {
        if (v == null) return null;
        StringBuilder sb = new StringBuilder();
        describeInto(v, sb, 0);
        String s = sb.toString().trim();
        return s.isEmpty() ? null : s;
    }

    private static void describeInto(android.view.View v, StringBuilder sb, int depth) {
        if (v == null || depth > 10 || sb.length() > 4000) return;
        if (v instanceof android.widget.EditText) {
            android.widget.EditText e = (android.widget.EditText) v;
            CharSequence t = e.getText();
            CharSequence h = e.getHint();
            sb.append("[输入:").append(t != null && t.length() > 0 ? t : (h == null ? "" : h)).append("]\n");
        } else if (v instanceof android.widget.TextView) {
            android.widget.TextView tv = (android.widget.TextView) v;
            CharSequence t = tv.getText();
            CharSequence h = tv.getHint();
            if (t != null && t.length() > 0) sb.append(t).append('\n');
            else if (h != null && h.length() > 0) sb.append('[').append(h).append(']').append('\n');
        }
        if (v instanceof android.view.ViewGroup) {
            android.view.ViewGroup g = (android.view.ViewGroup) v;
            int n = g.getChildCount();
            for (int i = 0; i < n; i++) describeInto(g.getChildAt(i), sb, depth + 1);
        }
    }

    /**
     * 重新抓取视图树：载荷常见做法是 show() 之后在 Handler / 线程池里异步 addView 填充列表，
     * 因此记录时的快照会过期 —— 每次取事件前都从当前 view 重新计算。
     */
    private static void refresh(Pending p) {
        android.view.View root = p.view;
        if (root == null && p.dialog != null) {
            try {
                if (p.dialog.getWindow() != null) root = p.dialog.getWindow().getDecorView();
            } catch (Throwable ignored) { }
        }
        if (root == null) return;
        p.viewText = describeView(root);
        p.nodes.clear();
        p.depths.clear();
        collectNodes(root, p.nodes, p.depths, 0);
        p.positions = UiLayout.run(root);
        p.viewTree = treeJson(p.nodes, p.depths, p.positions);
    }

    static String jsonOf(Pending p) {
        StringBuilder sb = new StringBuilder("{");
        sb.append("\"id\":").append(p.id);
        sb.append(",\"type\":").append(q(p.type));
        sb.append(",\"title\":").append(q(p.title));
        sb.append(",\"message\":").append(q(p.message));
        String hint = null, text = null;
        android.widget.EditText edit = findEditText(p.view);
        if (edit != null) {
            CharSequence h = edit.getHint();
            hint = h == null ? null : h.toString();
            CharSequence t = edit.getText();
            text = t == null ? null : t.toString();
        }
        sb.append(",\"hint\":").append(q(hint));
        sb.append(",\"text\":").append(q(text));
        sb.append(",\"items\":[");
        if (p.items != null) {
            for (int i = 0; i < p.items.length; i++) {
                if (i > 0) sb.append(',');
                sb.append(q(p.items[i] == null ? null : p.items[i].toString()));
            }
        }
        sb.append("],\"checked\":").append(p.checked);
        sb.append(",\"multi\":").append(p.multi);
        sb.append(",\"positive\":").append(q(p.posText));
        sb.append(",\"negative\":").append(q(p.negText));
        sb.append(",\"neutral\":").append(q(p.neuText));
        sb.append(",\"viewClass\":").append(q(p.viewClass));
        sb.append(",\"viewText\":").append(q(p.viewText));
        sb.append(",\"windowBg\":").append(p.windowBg);
        sb.append(",\"nodes\":").append(p.nodes.size());
        sb.append(",\"viewTree\":").append(p.viewTree == null ? "null" : p.viewTree);
        sb.append(",\"submitted\":").append(p.submitted);
        sb.append('}');
        return sb.toString();
    }

    static String q(String s) {
        if (s == null) return "null";
        StringBuilder sb = new StringBuilder("\"");
        for (int i = 0; i < s.length(); i++) {
            char c = s.charAt(i);
            switch (c) {
                case '"': sb.append("\\\""); break;
                case '\\': sb.append("\\\\"); break;
                case '\n': sb.append("\\n"); break;
                case '\r': sb.append("\\r"); break;
                case '\t': sb.append("\\t"); break;
                default:
                    if (c < 0x20) sb.append(String.format("\\u%04x", (int) c));
                    else sb.append(c);
            }
        }
        sb.append('"');
        return sb.toString();
    }
}
