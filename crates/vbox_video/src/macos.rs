//! macOS 实现：只包一层已存在的 `NSView*`。
//!
//! NSView 由 src-tauri 侧用 objc2 创建并加入窗口视图树；这里只持有指针、
//! 记录尺寸和 hole。真正的 frame 布局（按 hole 摆放子视图）也在
//! src-tauri 的 objc2 代码里完成，因此 [`Surface::needs_margins`] 为 `false`。

use std::sync::Mutex;

use crate::lock;
use crate::rect::{clamp_rect, RectPx};
use crate::surface::{HostKind, NativeHandle, Surface, SurfaceError};

/// macOS 宿主表面（NSView 指针的薄包装）。
#[derive(Debug)]
pub(crate) struct MacosSurface {
    kind: HostKind,
    view: usize,
    size: Mutex<(u32, u32)>,
    hole: Mutex<RectPx>,
}

impl MacosSurface {
    fn new(kind: HostKind, view: usize, size: (u32, u32)) -> Self {
        let size = (size.0.max(1), size.1.max(1));
        Self {
            kind,
            view,
            size: Mutex::new(size),
            hole: Mutex::new(RectPx::from_size(size.0, size.1)),
        }
    }

    /// 只做状态测试用的构造器。
    #[cfg(test)]
    pub(crate) fn for_test(kind: HostKind, size: (u32, u32)) -> Self {
        Self::new(kind, 0, size)
    }

    fn window_size(&self) -> (u32, u32) {
        *lock(&self.size)
    }
}

impl Surface for MacosSurface {
    fn kind(&self) -> HostKind {
        self.kind
    }

    fn handle(&self) -> usize {
        self.view
    }

    fn size(&self) -> (u32, u32) {
        self.window_size()
    }

    fn set_size(&self, w: u32, h: u32) {
        let size = (w.max(1), h.max(1));
        *lock(&self.size) = size;
        let mut hole = lock(&self.hole);
        *hole = clamp_rect(*hole, size.0, size.1);
    }

    fn set_hole(&self, rect: RectPx) {
        let (w, h) = self.window_size();
        // 真正的 NSView frame 由 src-tauri 的 objc2 代码设置，这里只记录。
        *lock(&self.hole) = clamp_rect(rect, w, h);
    }

    fn hole(&self) -> RectPx {
        *lock(&self.hole)
    }

    fn clear_hole(&self) {
        let (w, h) = self.window_size();
        *lock(&self.hole) = RectPx::from_size(w, h);
    }

    fn set_visible(&self, _visible: bool) {
        // 视图可见性由 src-tauri 管理。
    }

    fn needs_margins(&self) -> bool {
        false
    }
}

/// 包一层已有 NSView*。
pub(crate) fn open(
    native: NativeHandle,
    size: (u32, u32),
) -> Result<Box<dyn Surface>, SurfaceError> {
    Ok(Box::new(MacosSurface::new(
        native.kind,
        native.window,
        size,
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hole_state_roundtrip() {
        let s = MacosSurface::for_test(HostKind::Main, (1000, 500));
        assert_eq!(s.hole(), RectPx::new(0, 0, 1000, 500));
        assert!(!s.needs_margins());
        assert_eq!(s.handle(), 0);

        s.set_hole(RectPx::new(-10, 480, 100, 100));
        assert_eq!(s.hole(), RectPx::new(0, 480, 90, 20));

        s.clear_hole();
        assert_eq!(s.hole(), RectPx::new(0, 0, 1000, 500));
    }
}
