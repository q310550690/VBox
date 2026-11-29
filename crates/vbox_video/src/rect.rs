//! 像素矩形与边距比例换算。
//!
//! 这里的坐标全部是宿主窗口客户区坐标系（原点左上、y 轴向下）。
//! `Margins` 是给 mpv 的 `video-margin-ratio-*` 用的 0.0..=1.0 比例。

/// 以像素为单位的矩形（窗口坐标系，原点左上）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RectPx {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

impl RectPx {
    /// 构造一个矩形。
    pub const fn new(x: i32, y: i32, w: u32, h: u32) -> Self {
        Self { x, y, w, h }
    }

    /// 从左上角 (0, 0) 开始的整块区域。
    pub const fn from_size(w: u32, h: u32) -> Self {
        Self {
            x: 0,
            y: 0,
            w,
            h,
        }
    }
}

/// 视频可见区域相对窗口的四边比例（0.0..=1.0）。
///
/// 对应 mpv 的 `video-margin-ratio-left/top/right/bottom`：
/// 每一侧被留空的宽度占窗口宽/高的比例。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Margins {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

impl Margins {
    /// 四边都不留（视频铺满整窗）。
    pub const ZERO: Self = Self {
        left: 0.0,
        top: 0.0,
        right: 0.0,
        bottom: 0.0,
    };
}

/// 把矩形裁剪进 `window_w * window_h` 的窗口内。
///
/// - 负坐标归 0（按交集裁剪，宽度随之缩小）；
/// - 超出右/下边界的部分被裁掉；
/// - 结果 `w`/`h` 至少为 1（窗口尺寸为 0 时按 1 处理），
///   这样上层除以窗口尺寸做比例换算时不会出现 0 宽高。
pub fn clamp_rect(r: RectPx, window_w: u32, window_h: u32) -> RectPx {
    let ww = window_w.max(1) as i64;
    let wh = window_h.max(1) as i64;

    let x = r.x as i64;
    let y = r.y as i64;
    // w/h 是 u32，转 i64 不会溢出；x + w 也在 i64 范围内。
    let w = r.w as i64;
    let h = r.h as i64;

    let x0 = x.clamp(0, ww - 1);
    let y0 = y.clamp(0, wh - 1);
    let x1 = (x + w).clamp(0, ww);
    let y1 = (y + h).clamp(0, wh);

    RectPx {
        x: x0 as i32,
        y: y0 as i32,
        w: (x1 - x0).max(1) as u32,
        h: (y1 - y0).max(1) as u32,
    }
}

/// 先把 `r` 裁剪进窗口，再换算成 mpv 需要的四边比例。
pub fn margins_for(r: RectPx, window_w: u32, window_h: u32) -> Margins {
    let ww = window_w.max(1) as f64;
    let wh = window_h.max(1) as f64;
    let c = clamp_rect(r, window_w, window_h);

    let left = c.x as f64 / ww;
    let top = c.y as f64 / wh;
    let right = 1.0 - (c.x as f64 + c.w as f64) / ww;
    let bottom = 1.0 - (c.y as f64 + c.h as f64) / wh;

    Margins {
        left: left.clamp(0.0, 1.0),
        top: top.clamp(0.0, 1.0),
        right: right.clamp(0.0, 1.0),
        bottom: bottom.clamp(0.0, 1.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    fn assert_margins(m: Margins, l: f64, t: f64, r: f64, b: f64) {
        assert!(
            approx(m.left, l) && approx(m.top, t) && approx(m.right, r) && approx(m.bottom, b),
            "got {m:?}, want left={l} top={t} right={r} bottom={b}"
        );
    }

    #[test]
    fn margins_full_window_is_zero() {
        let r = RectPx::from_size(1000, 500);
        assert_margins(margins_for(r, 1000, 500), 0.0, 0.0, 0.0, 0.0);
    }

    #[test]
    fn margins_offset_100x50() {
        // 100×50 的 hole 位于 (100, 50)：左右留白 0.1 / 0.8，上下 0.1 / 0.8。
        let r = RectPx::new(100, 50, 100, 50);
        assert_margins(margins_for(r, 1000, 500), 0.1, 0.1, 0.8, 0.8);
    }

    #[test]
    fn margins_at_true_top_left_corner() {
        // 真正贴在左上角时左边/上边没有留白。
        let r = RectPx::new(0, 0, 100, 50);
        assert_margins(margins_for(r, 1000, 500), 0.0, 0.0, 0.9, 0.9);
    }

    #[test]
    fn margins_follow_offset() {
        // 居中 400×200 的 hole：左右各 0.3，上下各 0.3。
        let r = RectPx::new(300, 150, 400, 200);
        assert_margins(margins_for(r, 1000, 500), 0.3, 0.3, 0.3, 0.3);
    }

    #[test]
    fn margins_clamp_before_converting() {
        // 超出窗口的 rect 会先被裁剪，比例不会超过 0..=1。
        let r = RectPx::new(-100, -100, 1200, 700);
        let m = margins_for(r, 1000, 500);
        assert_margins(m, 0.0, 0.0, 0.0, 0.0);
    }

    #[test]
    fn clamp_clips_oversize_rect() {
        let r = RectPx::new(900, 450, 500, 500);
        let c = clamp_rect(r, 1000, 500);
        assert_eq!(c, RectPx::new(900, 450, 100, 50));
    }

    #[test]
    fn clamp_negative_origin_to_zero() {
        let r = RectPx::new(-50, -20, 200, 120);
        let c = clamp_rect(r, 1000, 500);
        // 交集 [0,150) × [0,100)。
        assert_eq!(c, RectPx::new(0, 0, 150, 100));
    }

    #[test]
    fn clamp_keeps_min_one_pixel() {
        // 完全在窗口外（右侧/下方）。
        let c = clamp_rect(RectPx::new(5000, 5000, 10, 10), 1000, 500);
        assert_eq!(c, RectPx::new(999, 499, 1, 1));

        // 零尺寸输入。
        let c = clamp_rect(RectPx::new(10, 10, 0, 0), 1000, 500);
        assert_eq!(c, RectPx::new(10, 10, 1, 1));

        // 完全在窗口左侧/上方。
        let c = clamp_rect(RectPx::new(-100, -100, 50, 50), 1000, 500);
        assert_eq!(c, RectPx::new(0, 0, 1, 1));
    }

    #[test]
    fn clamp_zero_window_size_does_not_divide_by_zero() {
        let c = clamp_rect(RectPx::new(0, 0, 100, 100), 0, 0);
        assert_eq!(c, RectPx::new(0, 0, 1, 1));
        assert_margins(margins_for(RectPx::new(0, 0, 100, 100), 0, 0), 0.0, 0.0, 0.0, 0.0);
    }
}
