//! Direction-aware linear layout (docs/02-components.md): RTL mirrors the order so the
//! Arabic UI reads right-to-left. Vertical stacks are direction-neutral.

use crate::surface::Rect;

/// Horizontal linear layout with direction awareness.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinearLayout {
    pub rtl: bool,
    /// Gap between children in pixels.
    pub gap: u32,
}

impl LinearLayout {
    pub const fn new(rtl: bool) -> Self {
        Self { rtl, gap: 8 }
    }

    /// Assign each child an equal share of `width` (minus gaps) inside `area`,
    /// ordered left-to-right for LTR and mirrored for RTL. Returns per-child
    /// rects in visual order.
    pub fn split_equal(&self, area: Rect, n: usize) -> alloc::vec::Vec<Rect> {
        let mut out = alloc::vec::Vec::with_capacity(n);
        if n == 0 {
            return out;
        }
        let gaps = self.gap * (n as u32 - 1);
        let child_w = area.w.saturating_sub(gaps) / n as u32;
        let mut cursor = area.x;
        for i in 0..n {
            let x = if self.rtl {
                // mirror: first child at the right edge
                area.x + area.w - child_w - (child_w + self.gap) * i as u32
            } else {
                cursor
            };
            out.push(Rect::new(x, area.y, child_w, area.h));
            cursor += child_w + self.gap;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ltr_orders_left_to_right() {
        let l = LinearLayout::new(false);
        let rects = l.split_equal(Rect::new(0, 0, 100, 40), 2);
        assert_eq!(rects.len(), 2);
        assert_eq!(rects[0].x, 0);
        assert_eq!(rects[1].x, 54, "child_w=46 + gap=8");
    }

    #[test]
    fn rtl_mirrors_visual_order() {
        let l = LinearLayout::new(true);
        let rects = l.split_equal(Rect::new(0, 0, 100, 40), 2);
        assert_eq!(rects[0].x, 54, "first child sits at the right in RTL");
        assert_eq!(rects[1].x, 0);
    }
}
