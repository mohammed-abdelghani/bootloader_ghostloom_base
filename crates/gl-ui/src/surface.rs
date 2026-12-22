//! Software renderer surface (docs/02-components.md): RGBA8888 back buffer in RAM with
//! clipped primitives. Writes here are plain RAM writes (the display
//! controller is never touched; flush to the inherited framebuffer happens in
//! the compositor with dirty rects only).

/// Rectangle in surface coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl Rect {
    pub const fn new(x: u32, y: u32, w: u32, h: u32) -> Self {
        Self { x, y, w, h }
    }

    pub const fn contains(&self, x: u32, y: u32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }

    pub fn intersection(&self, other: &Rect) -> Option<Rect> {
        let x1 = self.x.max(other.x);
        let y1 = self.y.max(other.y);
        let x2 = (self.x + self.w).min(other.x + other.w);
        let y2 = (self.y + self.h).min(other.y + other.h);
        if x2 > x1 && y2 > y1 {
            Some(Rect::new(x1, y1, x2 - x1, y2 - y1))
        } else {
            None
        }
    }
}

/// RGBA8888 (bytes: R, G, B, A) back buffer.
pub struct Surface {
    pub width: u32,
    pub height: u32,
    pub buf: alloc::vec::Vec<u8>,
}

impl Surface {
    /// New surface filled with `bg`.
    pub fn new(width: u32, height: u32, bg: u32) -> Self {
        let px = (width as usize) * (height as usize);
        let mut buf = alloc::vec![0u8; px * 4];
        fill_px(&mut buf, bg_bytes(bg));
        Self { width, height, buf }
    }

    /// Fill the whole surface with a color.
    pub fn clear(&mut self, color: u32) {
        fill_px(&mut self.buf, bg_bytes(color));
    }

    fn clip(&self, r: Rect) -> Option<Rect> {
        let bounds = Rect::new(0, 0, self.width, self.height);
        bounds.intersection(&r)
    }

    /// Fill the clipped pixel span `c` (already inside bounds) row by row.
    fn fill_clipped(&mut self, c: Rect, px: [u8; 4]) {
        let w = self.width as usize;
        for y in c.y..c.y + c.h {
            let start = ((y as usize) * w + c.x as usize) * 4;
            let end = start + c.w as usize * 4;
            fill_px(&mut self.buf[start..end], px);
        }
    }

    /// Fill a rectangle (clipped).
    pub fn fill_rect(&mut self, r: Rect, color: u32) {
        let Some(c) = self.clip(r) else { return };
        self.fill_clipped(c, bg_bytes(color));
    }

    /// Frame (outline) of a rectangle.
    pub fn frame_rect(&mut self, r: Rect, color: u32) {
        if r.w == 0 || r.h == 0 {
            return;
        }
        self.fill_rect(Rect::new(r.x, r.y, r.w, 1), color);
        self.fill_rect(Rect::new(r.x, r.y + r.h - 1, r.w, 1), color);
        self.fill_rect(Rect::new(r.x, r.y, 1, r.h), color);
        self.fill_rect(Rect::new(r.x + r.w - 1, r.y, 1, r.h), color);
    }

    /// Filled rectangle with rounded corners (integer circle spans).
    /// Radius is clamped to half the shorter side.
    pub fn fill_rounded(&mut self, r: Rect, radius: u32, color: u32) {
        let Some(c) = self.clip(r) else { return };
        let rad = radius.min(r.w / 2).min(r.h / 2);
        if rad == 0 {
            self.fill_rect(c, color);
            return;
        }
        let px = bg_bytes(color);
        for y in c.y..c.y + c.h {
            // distance of this row from the nearest horizontal edge
            let dy_top = y.saturating_sub(r.y);
            let dy_bot = (r.y + r.h - 1).saturating_sub(y);
            let dy = dy_top.min(dy_bot);
            let inset = if dy < rad {
                let dx_sq = rad * rad - (rad - dy) * (rad - dy);
                rad - isqrt(dx_sq)
            } else {
                0
            };
            let x0 = (r.x + inset).max(c.x);
            let x1 = (r.x + r.w - inset).min(c.x + c.w);
            if x1 > x0 {
                self.fill_clipped(Rect::new(x0, y, x1 - x0, 1), px);
            }
        }
    }

    /// Vertical or horizontal line (2 px thick for visibility at HiDPI).
    pub fn hline(&mut self, x: u32, y: u32, len: u32, color: u32) {
        self.fill_rect(Rect::new(x, y, len, 2), color);
    }

    /// Blit an RGBA source into this surface (used by the compositor to push
    /// dirty rects into the inherited framebuffer later). Row-wise copy;
    /// destination alpha is forced opaque exactly like the old per-pixel
    /// path (the surface invariant is a fully opaque back buffer).
    pub fn blit(&mut self, src: &Surface, at: (u32, u32)) {
        let dst_rect = Rect::new(at.0, at.1, src.width, src.height);
        let Some(c) = self.clip(dst_rect) else { return };
        let sx0 = c.x - at.0;
        let sy0 = c.y - at.1;
        let w = c.w as usize;
        let sw = src.width as usize;
        let dw = self.width as usize;
        for y in 0..c.h {
            let src_row = ((sy0 + y) as usize * sw + sx0 as usize) * 4;
            let dst_row = (((c.y + y) as usize) * dw + c.x as usize) * 4;
            let n = w * 4;
            self.buf[dst_row..dst_row + n].copy_from_slice(&src.buf[src_row..src_row + n]);
            // Force opaque alpha (per-pixel path wrote bg_bytes → 0xFF).
            for px in self.buf[dst_row..dst_row + n].as_chunks_mut::<4>().0 {
                px[3] = 0xFF;
            }
        }
    }
}

/// Fill `buf` (len multiple of 4) with the repeating 4-byte pixel `px`.
/// First pixel + doubling `copy_within` — memcpy speed instead of a
/// per-pixel loop (Surface::new/clear/fill_rect all funnel here).
fn fill_px(buf: &mut [u8], px: [u8; 4]) {
    if buf.len() < 4 {
        return;
    }
    buf[..4].copy_from_slice(&px);
    let mut filled = 4usize;
    while filled < buf.len() {
        let n = filled.min(buf.len() - filled);
        buf.copy_within(0..n, filled);
        filled += n;
    }
}

/// 0xRRGGBB → RGBA bytes (opaque).
pub fn bg_bytes(color: u32) -> [u8; 4] {
    [(color >> 16) as u8, (color >> 8) as u8, color as u8, 0xFF]
}

/// Integer square root (no_std: no libm). Newton's method, saturating.
pub fn isqrt(v: u32) -> u32 {
    if v == 0 {
        return 0;
    }
    let mut x = v;
    let mut y = x.div_ceil(2);
    while y < x {
        x = y;
        y = (x + v / x) / 2;
    }
    x
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rect_intersections() {
        let a = Rect::new(0, 0, 10, 10);
        assert!(a.intersection(&Rect::new(5, 5, 10, 10)).is_some());
        assert!(a.intersection(&Rect::new(20, 20, 5, 5)).is_none());
        assert!(a.contains(9, 9));
        assert!(!a.contains(10, 9));
    }

    #[test]
    fn fill_respects_clip() {
        let mut s = Surface::new(4, 4, 0x000000);
        s.fill_rect(Rect::new(0, 0, 100, 100), 0xFF0000);
        // every pixel is red, none out of bounds panics
        assert_eq!(s.buf.len(), 4 * 4 * 4);
        assert_eq!(s.buf[0], 0xFF);
    }

    #[test]
    fn rounded_corners_cut_pixels() {
        let mut s = Surface::new(10, 10, 0x000000);
        s.fill_rounded(Rect::new(0, 0, 10, 10), 4, 0xFFFFFF);
        // corner pixel must be cut away by the radius
        assert_eq!(s.buf[0], 0x00);
        // center must be filled
        let i = (5 * 10 + 5) * 4;
        assert_eq!(s.buf[i], 0xFF);
    }
}
