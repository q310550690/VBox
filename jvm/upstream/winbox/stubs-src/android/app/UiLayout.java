package android.app;

import android.graphics.Bitmap;
import android.view.View;
import android.view.ViewGroup;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

import java.awt.Font;
import java.awt.FontMetrics;
import java.awt.Graphics2D;
import java.awt.image.BufferedImage;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.IdentityHashMap;
import java.util.List;
import java.util.Map;

/**
 * 迷你 Android measure/layout：把 View 树的最终像素位置算出来，供桌面端绝对定位渲染。
 *
 * 覆盖配置中心/扫码登录这些自绘弹窗实际用到的控件：
 * LinearLayout（方向/weight/gravity/margin）、FrameLayout、ScrollView、
 * TextView（字号/粗体/换行）、ImageView（位图尺寸/scaleType）、View（背景/padding）。
 * 不追求 Android 的完整测量协议（RelativeLayout 按 FrameLayout 处理）。
 */
final class UiLayout {

    static final int UNSPEC = 0;
    static final int EXACT = 1;
    static final int ATMOST = 2;

    /** 桌面弹窗可用的内容区尺寸（dp；实际 px = dp × DENSITY）。 */
    static final float DENSITY = new android.util.DisplayMetrics().density;
    static final int MAX_W = Math.round(680 * DENSITY);
    static final int MAX_H = Math.round(520 * DENSITY);

    /** Android px → 桌面 CSS px（1dp = 1px）。 */
    static int dp(int px) { return Math.round(px / DENSITY); }
    static int dpf(float px) { return Math.round(px / DENSITY); }

    private final Map<View, Sz> measured = new IdentityHashMap<View, Sz>();
    private final Map<View, Integer> extraW = new IdentityHashMap<View, Integer>();
    private final Map<View, Integer> extraH = new IdentityHashMap<View, Integer>();
    private final Map<View, int[]> bounds = new IdentityHashMap<View, int[]>();
    private final Map<String, FontMetrics> fonts = new HashMap<String, FontMetrics>();

    private static final class Sz {
        int w, h;
        Sz(int w, int h) { this.w = w; this.h = h; }
    }

    static Map<View, int[]> run(View root) {
        UiLayout layout = new UiLayout();
        if (root == null) return layout.bounds;
        // 列表型弹窗（含 ScrollView）按窗口宽度铺满；二维码/提示这类小弹窗按内容收缩，
        // 避免外面套一层巨大的透明背景。
        boolean fillWidth = containsScroll(root);
        Sz wrap = fillWidth
                ? layout.measure(root, EXACT, MAX_W, ATMOST, MAX_H)
                : layout.measure(root, ATMOST, MAX_W, ATMOST, MAX_H);
        Sz size = wrap;
        if (wrap.h > MAX_H) {
            layout.reset();
            size = layout.measure(root, fillWidth ? EXACT : ATMOST, MAX_W, EXACT, MAX_H);
        }
        layout.layoutView(root, 0, 0, size.w, size.h);
        return layout.bounds;
    }

    private static boolean containsScroll(View v) {
        if (v instanceof ScrollView) return true;
        if (v instanceof ViewGroup) {
            ViewGroup g = (ViewGroup) v;
            for (int i = 0; i < g.getChildCount(); i++) {
                if (containsScroll(g.getChildAt(i))) return true;
            }
        }
        return false;
    }

    private void reset() {
        measured.clear();
        extraW.clear();
        extraH.clear();
    }

    /* ------------------------------------------------------------------ measure */

    private Sz measure(View v, int wm, int wv, int hm, int hv) {
        Sz cached = measured.get(v);
        if (cached != null) return cached;
        Sz size = new Sz(0, 0);
        if (v == null || v.getVisibility() == View.GONE) {
            measured.put(v, size);
            return size;
        }
        ViewGroup.LayoutParams lp = v.getLayoutParams();
        int lw = lp == null ? ViewGroup.LayoutParams.WRAP_CONTENT : lp.width;
        int lh = lp == null ? ViewGroup.LayoutParams.WRAP_CONTENT : lp.height;

        int cwMode = wm, cwVal = wv, chMode = hm, chVal = hv;
        if (lw > 0) { cwMode = EXACT; cwVal = lw; }
        else if (lw == ViewGroup.LayoutParams.MATCH_PARENT) {
            if (wm == EXACT) { cwMode = EXACT; cwVal = wv; } else { cwMode = ATMOST; cwVal = wv; }
        }
        if (lh > 0) { chMode = EXACT; chVal = lh; }
        else if (lh == ViewGroup.LayoutParams.MATCH_PARENT) {
            if (hm == EXACT) { chMode = EXACT; chVal = hv; } else { chMode = ATMOST; chVal = hv; }
        }

        if (v instanceof android.widget.Switch) {
            int w = Math.round(48 * DENSITY);
            int h = Math.round(28 * DENSITY);
            size = new Sz(cwMode == EXACT ? cwVal : w, chMode == EXACT ? chVal : h);
        } else if (v instanceof android.widget.CompoundButton) {
            int w = Math.round(24 * DENSITY);
            int h = Math.round(24 * DENSITY);
            size = new Sz(cwMode == EXACT ? cwVal : w, chMode == EXACT ? chVal : h);
        } else if (v instanceof android.widget.SeekBar) {
            int h = Math.round(28 * DENSITY);
            size = new Sz(cwMode == EXACT ? cwVal : (cwMode == ATMOST ? cwVal : 0),
                    chMode == EXACT ? chVal : h);
        } else if (v instanceof TextView) {
            size = measureText((TextView) v, cwMode, cwVal, chMode, chVal);
        } else if (v instanceof ImageView) {
            size = measureImage((ImageView) v, cwMode, cwVal, chMode, chVal);
        } else if (v instanceof ViewGroup) {
            size = measureGroup((ViewGroup) v, cwMode, cwVal, chMode, chVal);
        } else {
            size = new Sz(cwMode == EXACT ? cwVal : 0, chMode == EXACT ? chVal : 0);
        }

        if (lw > 0) size.w = lw;
        if (lh > 0) size.h = lh;
        if (wm == EXACT) size.w = wv;
        if (hm == EXACT) size.h = hv;
        measured.put(v, size);
        return size;
    }

    private Sz measureText(TextView tv, int wm, int wv, int hm, int hv) {
        int pL = tv.getPaddingLeft(), pT = tv.getPaddingTop();
        int pR = tv.getPaddingRight(), pB = tv.getPaddingBottom();
        FontMetrics fm = metrics(tv.getTextSize() * DENSITY, tv.isBold());
        CharSequence text = tv.getText();
        String value = text == null ? "" : text.toString();

        int innerW = Integer.MAX_VALUE;
        if (wm == EXACT || wm == ATMOST) innerW = Math.max(0, wv - pL - pR);
        List<String> lines = wrap(value, fm, innerW, tv.getMaxLines());

        int textW = 0;
        for (String line : lines) textW = Math.max(textW, fm.stringWidth(line));
        // 浏览器字体与 AWT 有 1~2px 差异，给文字盒留一点余量，避免最后一个字被折行
        textW += 2;
        int textH = Math.max(1, lines.size()) * fm.getHeight();

        int w = wm == EXACT ? wv : textW + pL + pR;
        if (wm == ATMOST) w = Math.min(w, wv);
        int h = hm == EXACT ? hv : textH + pT + pB;
        if (hm == ATMOST && hv > 0) h = Math.min(h, hv);
        return new Sz(Math.max(0, w), Math.max(0, h));
    }

    private Sz measureImage(ImageView iv, int wm, int wv, int hm, int hv) {
        int pL = iv.getPaddingLeft(), pT = iv.getPaddingTop();
        int pR = iv.getPaddingRight(), pB = iv.getPaddingBottom();
        Bitmap bmp = iv.getBitmap();
        int iw = bmp == null ? -1 : bmp.getWidth();
        int ih = bmp == null ? -1 : bmp.getHeight();

        int w = wm == EXACT ? wv : (iw > 0 ? iw : 0);
        int h = hm == EXACT ? hv : (ih > 0 ? ih : 0);

        // 等比缩放：宽度受父容器限制时，高度同比例缩小
        if (wm == ATMOST && iw > 0 && w > wv && wv > 0) {
            h = Math.max(1, (int) Math.round((double) h * wv / w));
            w = wv;
        }
        if (hm == ATMOST && ih > 0 && h > hv && hv > 0) {
            w = Math.max(1, (int) Math.round((double) w * hv / h));
            h = hv;
        }
        w = Math.min(w, MAX_W);
        h = Math.min(h, MAX_H);
        return new Sz(w + pL + pR, h + pT + pB);
    }

    private Sz measureGroup(ViewGroup g, int wm, int wv, int hm, int hv) {
        int pL = g.getPaddingLeft(), pT = g.getPaddingTop();
        int pR = g.getPaddingRight(), pB = g.getPaddingBottom();
        int innerW = (wm == UNSPEC) ? Integer.MAX_VALUE : Math.max(0, wv - pL - pR);
        int innerH = (hm == UNSPEC) ? Integer.MAX_VALUE : Math.max(0, hv - pT - pB);

        if (g instanceof ScrollView) {
            View child = g.getChildCount() > 0 ? g.getChildAt(0) : null;
            int cw = 0, ch = 0;
            if (child != null) {
                // ScrollView 的子 View 宽度跟随视口（Android 用 EXACTLY 测量），
                // 否则 wrap_content 的列表会缩成「文字宽度」。
                int childWMode = (innerW > 0 && innerW != Integer.MAX_VALUE) ? EXACT : UNSPEC;
                Sz cs = measure(child, childWMode, innerW, UNSPEC, 0);
                cw = cs.w;
                ch = cs.h;
            }
            int w = wm == EXACT ? wv : (wm == ATMOST ? Math.min(cw + pL + pR, wv) : cw + pL + pR);
            int h = hm == EXACT ? hv : (hm == ATMOST ? Math.min(ch + pT + pB, hv) : ch + pT + pB);
            return new Sz(Math.max(0, w), Math.max(0, h));
        }

        boolean linear = g instanceof LinearLayout;
        boolean vertical = !linear || ((LinearLayout) g).getOrientation() == LinearLayout.VERTICAL;

        int totalMain = 0;
        int maxCross = 0;
        float totalWeight = 0f;

        for (int i = 0; i < g.getChildCount(); i++) {
            View child = g.getChildAt(i);
            if (child == null || child.getVisibility() == View.GONE) continue;
            ViewGroup.LayoutParams lp = child.getLayoutParams();
            int lw = lp == null ? ViewGroup.LayoutParams.WRAP_CONTENT : lp.width;
            int lh = lp == null ? ViewGroup.LayoutParams.WRAP_CONTENT : lp.height;
            float weight = 0f;
            int gravity = 0;
            int ml = 0, mt = 0, mr = 0, mb = 0;
            if (lp instanceof android.view.ViewGroup.MarginLayoutParams) {
                android.view.ViewGroup.MarginLayoutParams mp = (android.view.ViewGroup.MarginLayoutParams) lp;
                ml = mp.leftMargin; mt = mp.topMargin; mr = mp.rightMargin; mb = mp.bottomMargin;
            }
            if (lp instanceof LinearLayout.LayoutParams) {
                LinearLayout.LayoutParams llp = (LinearLayout.LayoutParams) lp;
                weight = llp.weight;
                gravity = llp.gravity;
            }

            int cwMode, cwVal, chMode, chVal;
            if (vertical) {
                cwMode = lw > 0 ? EXACT : (lw == ViewGroup.LayoutParams.MATCH_PARENT && wm == EXACT ? EXACT : ATMOST);
                cwVal = lw > 0 ? lw : innerW;
                chMode = lh > 0 ? EXACT : ATMOST;
                chVal = lh > 0 ? lh : innerH;
            } else {
                cwMode = lw > 0 ? EXACT : ATMOST;
                cwVal = lw > 0 ? lw : innerW;
                chMode = lh > 0 ? EXACT : (lh == ViewGroup.LayoutParams.MATCH_PARENT && hm == EXACT ? EXACT : ATMOST);
                chVal = lh > 0 ? lh : innerH;
            }

            Sz cs = measure(child, cwMode, cwVal, chMode, chVal);
            if (vertical) {
                totalMain += cs.h + mt + mb;
                maxCross = Math.max(maxCross, cs.w + ml + mr);
            } else {
                totalMain += cs.w + ml + mr;
                maxCross = Math.max(maxCross, cs.h + mt + mb);
            }
            if (weight > 0f) totalWeight += weight;
        }

        int mainSize = vertical ? innerH : innerW;
        boolean mainExact = vertical ? (hm == EXACT) : (wm == EXACT);
        if (linear && mainExact && totalWeight > 0f) {
            int remain = mainSize - totalMain;
            if (remain > 0) {
                for (int i = 0; i < g.getChildCount(); i++) {
                    View child = g.getChildAt(i);
                    if (child == null || child.getVisibility() == View.GONE) continue;
                    ViewGroup.LayoutParams lp = child.getLayoutParams();
                    if (!(lp instanceof LinearLayout.LayoutParams)) continue;
                    float weight = ((LinearLayout.LayoutParams) lp).weight;
                    if (weight <= 0f) continue;
                    int extra = (int) (remain * weight / totalWeight);
                    if (vertical) extraH.put(child, extra); else extraW.put(child, extra);
                    totalMain += extra;
                }
            }
        }

        int w, h;
        if (wm == EXACT) w = wv;
        else if (vertical) w = maxCross + pL + pR;
        else w = totalMain + pL + pR;
        if (hm == EXACT) h = hv;
        else if (vertical) h = totalMain + pT + pB;
        else h = maxCross + pT + pB;
        return new Sz(Math.max(0, w), Math.max(0, h));
    }

    /* -------------------------------------------------------------------- layout */

    private void layoutView(View v, int x, int y, int w, int h) {
        if (v == null || v.getVisibility() == View.GONE) return;
        bounds.put(v, new int[]{x, y, Math.max(0, w), Math.max(0, h)});
        if (!(v instanceof ViewGroup)) return;

        ViewGroup g = (ViewGroup) v;
        int pL = g.getPaddingLeft(), pT = g.getPaddingTop();
        int innerW = Math.max(0, w - pL - g.getPaddingRight());
        int innerH = Math.max(0, h - pT - g.getPaddingBottom());

        if (g instanceof ScrollView) {
            View child = g.getChildCount() > 0 ? g.getChildAt(0) : null;
            if (child != null) {
                Sz cs = measured.get(child);
                layoutView(child, pL, pT, innerW, cs == null ? innerH : cs.h);
            }
            return;
        }

        boolean linear = g instanceof LinearLayout;
        boolean vertical = !linear || ((LinearLayout) g).getOrientation() == LinearLayout.VERTICAL;
        int parentGravity = g instanceof LinearLayout ? ((LinearLayout) g).getGravity() : 0;

        if (linear && vertical) {
            int fixedH = 0;
            int weightMargins = 0;
            float weightTotal = 0f;
            int matchCount = 0;
            for (int i = 0; i < g.getChildCount(); i++) {
                View child = g.getChildAt(i);
                if (child == null || child.getVisibility() == View.GONE) continue;
                ViewGroup.LayoutParams lp = child.getLayoutParams();
                int mt = 0, mb = 0;
                float weight = 0f;
                if (lp instanceof android.view.ViewGroup.MarginLayoutParams) {
                    mt = ((android.view.ViewGroup.MarginLayoutParams) lp).topMargin;
                    mb = ((android.view.ViewGroup.MarginLayoutParams) lp).bottomMargin;
                }
                if (lp instanceof LinearLayout.LayoutParams) {
                    weight = ((LinearLayout.LayoutParams) lp).weight;
                }
                if (weight > 0f) {
                    weightTotal += weight;
                    weightMargins += mt + mb;
                    continue;
                }
                if (lp != null && lp.height == ViewGroup.LayoutParams.MATCH_PARENT) {
                    matchCount++;
                    continue;
                }
                fixedH += sizeH(child) + mt + mb;
            }
            int weightSpace = Math.max(0, innerH - fixedH - weightMargins);
            int matchSpace = Math.max(0, innerH - fixedH - weightSpace);
            int matchH = matchCount > 0 ? matchSpace / matchCount : 0;
            int free = innerH - fixedH - weightSpace - matchH * matchCount;
            int gv = parentGravity & 0x70;
            int offsetY = 0;
            if (free > 0 && gv == 16) offsetY = free / 2;
            else if (free > 0 && gv == 0x50) offsetY = free;
            int cy = pT + offsetY;

            for (int i = 0; i < g.getChildCount(); i++) {
                View child = g.getChildAt(i);
                if (child == null || child.getVisibility() == View.GONE) continue;
                Sz cs = measured.get(child);
                if (cs == null) continue;
                ViewGroup.LayoutParams lp = child.getLayoutParams();
                int lw = lp == null ? ViewGroup.LayoutParams.WRAP_CONTENT : lp.width;
                int lh = lp == null ? ViewGroup.LayoutParams.WRAP_CONTENT : lp.height;
                float weight = 0f;
                int ml = 0, mt = 0, mr = 0, mb = 0, cg = 0;
                if (lp instanceof android.view.ViewGroup.MarginLayoutParams) {
                    android.view.ViewGroup.MarginLayoutParams mp = (android.view.ViewGroup.MarginLayoutParams) lp;
                    ml = mp.leftMargin; mt = mp.topMargin; mr = mp.rightMargin; mb = mp.bottomMargin;
                }
                if (lp instanceof LinearLayout.LayoutParams) {
                    LinearLayout.LayoutParams llp = (LinearLayout.LayoutParams) lp;
                    weight = llp.weight;
                    cg = llp.gravity;
                }

                int cw = sizeW(child);
                int ch;
                if (weight > 0f && weightTotal > 0f) {
                    // weight 子 View 占剩余空间（Android LinearLayout 语义），
                    // ScrollView 会因此收缩，底部「确定」不会被挤出弹窗。
                    ch = Math.max(0, (int) (weightSpace * weight / weightTotal) - mt - mb);
                } else if (lh == ViewGroup.LayoutParams.MATCH_PARENT) {
                    ch = Math.max(0, matchH - mt - mb);
                } else {
                    ch = sizeH(child);
                }
                int gh = cg != 0 ? (cg & 7) : (parentGravity & 7);
                int cx;
                if (lw == ViewGroup.LayoutParams.MATCH_PARENT) {
                    cw = Math.max(0, innerW - ml - mr);
                    cx = pL + ml;
                } else if (gh == 1) {
                    cx = pL + ml + (innerW - ml - mr - cw) / 2;
                } else if (gh == 3 || gh == 5) {
                    cx = pL + innerW - mr - cw;
                } else {
                    cx = pL + ml;
                }
                cy += mt;
                layoutView(child, cx, cy, cw, ch);
                cy += ch + mb;
            }
            return;
        }

        if (linear) {
            // horizontal
            int fixedW = 0;
            int weightMargins = 0;
            float weightTotal = 0f;
            int matchCount = 0;
            for (int i = 0; i < g.getChildCount(); i++) {
                View child = g.getChildAt(i);
                if (child == null || child.getVisibility() == View.GONE) continue;
                ViewGroup.LayoutParams lp = child.getLayoutParams();
                int ml = 0, mr = 0;
                float weight = 0f;
                if (lp instanceof android.view.ViewGroup.MarginLayoutParams) {
                    ml = ((android.view.ViewGroup.MarginLayoutParams) lp).leftMargin;
                    mr = ((android.view.ViewGroup.MarginLayoutParams) lp).rightMargin;
                }
                if (lp instanceof LinearLayout.LayoutParams) {
                    weight = ((LinearLayout.LayoutParams) lp).weight;
                }
                if (weight > 0f) {
                    weightTotal += weight;
                    weightMargins += ml + mr;
                    continue;
                }
                if (lp != null && lp.width == ViewGroup.LayoutParams.MATCH_PARENT) {
                    matchCount++;
                    continue;
                }
                fixedW += sizeW(child) + ml + mr;
            }
            int weightSpace = Math.max(0, innerW - fixedW - weightMargins);
            int matchSpace = Math.max(0, innerW - fixedW - weightSpace);
            int matchW = matchCount > 0 ? matchSpace / matchCount : 0;
            int free = innerW - fixedW - weightSpace - matchW * matchCount;
            int ghParent = parentGravity & 7;
            int offsetX = 0;
            if (free > 0 && ghParent == 1) offsetX = free / 2;
            else if (free > 0 && (ghParent == 3 || ghParent == 5)) offsetX = free;
            int cx = pL + offsetX;

            for (int i = 0; i < g.getChildCount(); i++) {
                View child = g.getChildAt(i);
                if (child == null || child.getVisibility() == View.GONE) continue;
                Sz cs = measured.get(child);
                if (cs == null) continue;
                ViewGroup.LayoutParams lp = child.getLayoutParams();
                int lw = lp == null ? ViewGroup.LayoutParams.WRAP_CONTENT : lp.width;
                int lh = lp == null ? ViewGroup.LayoutParams.WRAP_CONTENT : lp.height;
                float weight = 0f;
                int ml = 0, mt = 0, mr = 0, mb = 0, cg = 0;
                if (lp instanceof android.view.ViewGroup.MarginLayoutParams) {
                    android.view.ViewGroup.MarginLayoutParams mp = (android.view.ViewGroup.MarginLayoutParams) lp;
                    ml = mp.leftMargin; mt = mp.topMargin; mr = mp.rightMargin; mb = mp.bottomMargin;
                }
                if (lp instanceof LinearLayout.LayoutParams) {
                    LinearLayout.LayoutParams llp = (LinearLayout.LayoutParams) lp;
                    weight = llp.weight;
                    cg = llp.gravity;
                }

                int cw;
                if (weight > 0f && weightTotal > 0f) {
                    cw = Math.max(0, (int) (weightSpace * weight / weightTotal) - ml - mr);
                } else if (lw == ViewGroup.LayoutParams.MATCH_PARENT) {
                    cw = Math.max(0, matchW - ml - mr);
                } else {
                    cw = sizeW(child);
                }
                int ch = sizeH(child);
                int gv = cg != 0 ? (cg & 0x70) : (parentGravity & 0x70);
                int cy;
                if (lh == ViewGroup.LayoutParams.MATCH_PARENT) {
                    ch = Math.max(0, innerH - mt - mb);
                    cy = pT + mt;
                } else if (gv == 16) {
                    cy = pT + mt + (innerH - mt - mb - ch) / 2;
                } else if (gv == 0x50) {
                    cy = pT + innerH - mb - ch;
                } else {
                    cy = pT + mt;
                }
                cx += ml;
                layoutView(child, cx, cy, cw, ch);
                cx += cw + mr;
            }
            return;
        }

        // FrameLayout / RelativeLayout：按 gravity 摆放
        for (int i = 0; i < g.getChildCount(); i++) {
            View child = g.getChildAt(i);
            if (child == null || child.getVisibility() == View.GONE) continue;
            Sz cs = measured.get(child);
            if (cs == null) continue;
            ViewGroup.LayoutParams lp = child.getLayoutParams();
            int gravity = parentGravity;
            if (lp instanceof LinearLayout.LayoutParams) gravity = ((LinearLayout.LayoutParams) lp).gravity;
            int cw = sizeW(child), ch = sizeH(child);
            int cx = pL, cy = pT;
            if ((gravity & 7) == 1) cx = pL + (innerW - cw) / 2;
            else if ((gravity & 7) == 3 || (gravity & 7) == 5) cx = pL + innerW - cw;
            if ((gravity & 0x70) == 16) cy = pT + (innerH - ch) / 2;
            else if ((gravity & 0x70) == 0x50) cy = pT + innerH - ch;
            layoutView(child, cx, cy, cw, ch);
        }
    }

    private int sizeW(View v) {
        Sz s = measured.get(v);
        Integer extra = extraW.get(v);
        return (s == null ? 0 : s.w) + (extra == null ? 0 : extra);
    }

    private int sizeH(View v) {
        Sz s = measured.get(v);
        Integer extra = extraH.get(v);
        return (s == null ? 0 : s.h) + (extra == null ? 0 : extra);
    }

    /* --------------------------------------------------------------- text utilities */

    private FontMetrics metrics(float size, boolean bold) {
        int px = Math.max(1, Math.round(size));
        String key = px + (bold ? "b" : "n");
        FontMetrics cached = fonts.get(key);
        if (cached != null) return cached;
        BufferedImage image = new BufferedImage(1, 1, BufferedImage.TYPE_INT_ARGB);
        Graphics2D g = image.createGraphics();
        Font font = new Font("SansSerif", bold ? Font.BOLD : Font.PLAIN, px);
        FontMetrics fm = g.getFontMetrics(font);
        g.dispose();
        fonts.put(key, fm);
        return fm;
    }

    private List<String> wrap(String text, FontMetrics fm, int maxW, int maxLines) {
        List<String> out = new ArrayList<String>();
        if (maxLines <= 0) maxLines = Integer.MAX_VALUE;
        String value = text == null ? "" : text;
        for (String para : value.split("\n", -1)) {
            if (maxW <= 0 || maxW == Integer.MAX_VALUE) {
                out.add(para);
                continue;
            }
            if (para.isEmpty()) {
                out.add("");
                continue;
            }
            StringBuilder line = new StringBuilder();
            int lineW = 0;
            for (int i = 0; i < para.length(); i++) {
                char c = para.charAt(i);
                int cw = fm.charWidth(c);
                if (lineW + cw > maxW && line.length() > 0) {
                    out.add(line.toString());
                    line.setLength(0);
                    lineW = 0;
                }
                line.append(c);
                lineW += cw;
            }
            if (line.length() > 0) out.add(line.toString());
            if (out.size() >= maxLines) break;
        }
        if (out.isEmpty()) out.add("");
        if (out.size() > maxLines) return out.subList(0, maxLines);
        return out;
    }
}
