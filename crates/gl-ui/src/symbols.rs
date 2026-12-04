//! Pixel symbols for the terminal visual language (docs/02-components.md +
//! docs/10-design-decisions.md): ✓ ✗ ⚠ • ◆ drawn as fixed 9×9 bitmaps instead of font glyphs —
//! the Arabic/Latin `.glf` atlas has no symbol coverage and a bitmap stays
//! pixel-deterministic in both atlas and debug-font modes. Status is never
//! color-only: a symbol is always paired with a text label (docs/02-components.md).

use crate::surface::{Rect, Surface};

/// Symbol cell size (square, 9×9 px).
pub const SYM_SIZE: u32 = 9;

/// The symbols the GLB UI uses, mirroring the CLI palette (`ui.rs` in
/// gl-cli): check = ok, cross = error, warn = warning, dot = neutral,
/// diamond = brand mark.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sym {
    Check,
    Cross,
    Warn,
    Dot,
    Diamond,
}

/// 9-bit rows, MSB = leftmost column (`0b<col0..col8>`).
const CHECK: [u16; 9] = [
    0b000_000_000,
    0b000_000_110,
    0b000_011_000,
    0b000_110_000,
    0b110_011_000,
    0b011_110_000,
    0b001_100_000,
    0b000_000_000,
    0b000_000_000,
];

const CROSS: [u16; 9] = [
    0b000_000_000,
    0b100_000_001,
    0b010_000_010,
    0b001_000_100,
    0b000_101_000,
    0b001_000_100,
    0b010_000_010,
    0b100_000_001,
    0b000_000_000,
];

const WARN_TRIANGLE: [u16; 9] = [
    0b000_000_000,
    0b000_010_000,
    0b000_010_000,
    0b000_111_000,
    0b001_111_100,
    0b011_111_110,
    0b111_111_111,
    0b111_111_111,
    0b111_111_111,
];

const DOT: [u16; 9] = [
    0b000_000_000,
    0b000_000_000,
    0b000_000_000,
    0b000_011_100,
    0b001_111_000,
    0b001_111_000,
    0b000_011_100,
    0b000_000_000,
    0b000_000_000,
];

const DIAMOND: [u16; 9] = [
    0b000_010_000,
    0b000_111_000,
    0b001_111_100,
    0b011_111_110,
    0b111_111_111,
    0b011_111_110,
    0b001_111_100,
    0b000_111_000,
    0b000_010_000,
];

/// Draw `sym` with its top-left at `(x, y)`. `punch` is the color used for
/// the ⚠ exclamation cut-out (pass the badge's own fill color there).
pub fn draw_symbol(s: &mut Surface, x: u32, y: u32, sym: Sym, color: u32, punch: u32) {
    let rows: [u16; 9] = match sym {
        Sym::Check => CHECK,
        Sym::Cross => CROSS,
        Sym::Warn => WARN_TRIANGLE,
        Sym::Dot => DOT,
        Sym::Diamond => DIAMOND,
    };
    for (r, bits) in rows.iter().enumerate() {
        for c in 0..SYM_SIZE {
            if bits >> (8 - c) & 1 == 1 {
                s.fill_rect(Rect::new(x + c, y + r as u32, 1, 1), color);
            }
        }
    }
    if sym == Sym::Warn {
        // exclamation mark punched out of the filled triangle
        s.fill_rect(Rect::new(x + 4, y + 3, 1, 3), punch);
        s.fill_rect(Rect::new(x + 4, y + 7, 1, 1), punch);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count_color(s: &Surface, color: u32) -> usize {
        let want = crate::surface::bg_bytes(color);
        s.buf
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| **px == want)
            .count()
    }

    #[test]
    fn diamond_fills_center_and_edges() {
        let mut s = Surface::new(9, 9, 0);
        draw_symbol(&mut s, 0, 0, Sym::Diamond, 0xFFFFFF, 0);
        assert_eq!(count_color(&s, 0xFFFFFF), 41); // 1+3+5+7+9+7+5+3+1
        let want = crate::surface::bg_bytes(0xFFFFFF);
        assert_eq!(&s.buf[(4 * 9 + 4) * 4..(4 * 9 + 4) * 4 + 4], &want);
    }

    #[test]
    fn warn_punches_exclamation() {
        let mut s = Surface::new(9, 9, 0);
        draw_symbol(&mut s, 0, 0, Sym::Warn, 0x00FF00, 0x123456);
        // the punched column and dot carry the punch color, not the fill
        assert_eq!(count_color(&s, 0x123456), 4);
        // solid triangle rows remain green (row 6 is full width)
        assert_eq!(count_color(&s, 0x00FF00), 1 + 1 + 3 + 5 + 7 + 9 * 3 - 4);
    }

    #[test]
    fn symbols_clip_without_panic() {
        let mut s = Surface::new(4, 4, 0);
        for sym in [Sym::Check, Sym::Cross, Sym::Warn, Sym::Dot, Sym::Diamond] {
            draw_symbol(&mut s, 0, 0, sym, 0xFFFFFF, 0);
        }
    }
}
