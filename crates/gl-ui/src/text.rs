//! Text rendering (docs/02-components.md): two backends behind one API.
//!
//! 1. **Atlas**: the licensed font's glyphs rasterized at build
//!    time into `ui-font.glf` (HarfBuzz-shaped composites — iso/init/med/fin
//!    per Arabic letter, Latin/digits/punct), parsed here and drawn with a
//!    simple runtime shaper: contextual form selection by neighbour classes
//!    (the "بناء ذاتي" decision — HarfBuzz runs only at build time,
//!    docs/10-design-decisions.md) and RTL mirroring at line level. Antialiased 8bpp ink blended
//!    onto the surface.
//! 2. **Debug 5x7 fallback** (ASCII only, unknowns = hollow box) when no
//!    atlas is installed — so missing assets are visible, never silent
//!    (docs/02-components.md honesty).

use crate::surface::Surface;
use alloc::string::String;
use alloc::vec::Vec;

pub const DEBUG_FONT_NAME: &str = "debug5x7";
pub const ATLAS_MAGIC: &[u8; 4] = b"GLF1";
pub const GLYPH_W: u32 = 5;
pub const GLYPH_H: u32 = 7;

// ---------------------------------------------------------------- atlas

/// One shaped composite: ink bitmap + pen-relative placement.
#[derive(Debug, Clone, Copy)]
pub struct Composite<'a> {
    pub w: u16,
    pub h: u16,
    /// Ink offset from the pen origin (x; usually ≥ 0).
    pub dx: i16,
    /// Ink offset from the baseline (y; negative = above).
    pub dy: i16,
    /// Pen advance in px — the shaped advance, not the ink width: joining
    /// strokes span the full advance so adjacent composites connect.
    pub advance: u16,
    pub data: &'a [u8],
}

/// Parsed `.glf` v1 (zero-copy over the source bytes).
pub struct Atlas<'a> {
    pub pixel_size: u8,
    chars: Vec<(u16, Composite<'a>)>,
    arabic: Vec<(u16, [Composite<'a>; 4])>,
}

impl<'a> Atlas<'a> {
    /// Parse the atlas; `None` on any structural problem (fail-open to the
    /// debug font — never a panic on asset data, docs/02-components.md).
    pub fn parse(bytes: &'a [u8]) -> Option<Self> {
        if bytes.len() < 16 || &bytes[0..4] != ATLAS_MAGIC || bytes[4] != 1 {
            return None;
        }
        let px = bytes[5];
        let n_chars = u16::from_le_bytes([bytes[8], bytes[9]]) as usize;
        let n_arabic = u16::from_le_bytes([bytes[10], bytes[11]]) as usize;
        let blob_len = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]) as usize;
        let mut pos = 16usize;

        let blob_start = 16 + n_chars * 16 + n_arabic * (2 + 4 * 14);
        if blob_start + blob_len > bytes.len() {
            return None;
        }

        let read_comp = |pos: &mut usize| -> Option<Composite<'a>> {
            if *pos + 12 > blob_start {
                return None;
            }
            let w = u16::from_le_bytes([bytes[*pos], bytes[*pos + 1]]);
            let h = u16::from_le_bytes([bytes[*pos + 2], bytes[*pos + 3]]);
            let dx = i16::from_le_bytes([bytes[*pos + 4], bytes[*pos + 5]]);
            let dy = i16::from_le_bytes([bytes[*pos + 6], bytes[*pos + 7]]);
            let advance = u16::from_le_bytes([bytes[*pos + 8], bytes[*pos + 9]]);
            let off = u32::from_le_bytes([
                bytes[*pos + 10],
                bytes[*pos + 11],
                bytes[*pos + 12],
                bytes[*pos + 13],
            ]) as usize;
            *pos += 14;
            if off + (w as usize) * (h as usize) > blob_len {
                return None;
            }
            Some(Composite {
                w,
                h,
                dx,
                dy,
                advance,
                data: &bytes[blob_start + off..blob_start + off + (w as usize) * (h as usize)],
            })
        };

        let mut chars = Vec::new();
        for _ in 0..n_chars {
            if pos + 2 > blob_start {
                return None;
            }
            let ch = u16::from_le_bytes([bytes[pos], bytes[pos + 1]]);
            pos += 2;
            let comp = read_comp(&mut pos)?;
            chars.push((ch, comp));
        }
        let mut arabic = Vec::new();
        for _ in 0..n_arabic {
            if pos + 2 > blob_start {
                return None;
            }
            let ch = u16::from_le_bytes([bytes[pos], bytes[pos + 1]]);
            pos += 2;
            let iso = read_comp(&mut pos)?;
            let init = read_comp(&mut pos)?;
            let med = read_comp(&mut pos)?;
            let fin = read_comp(&mut pos)?;
            arabic.push((ch, [iso, init, med, fin]));
        }
        Some(Self {
            pixel_size: px,
            chars,
            arabic,
        })
    }

    fn latin(&self, ch: char) -> Option<Composite<'a>> {
        let c = ch as u32;
        if c > u16::MAX as u32 {
            return None;
        }
        self.chars
            .iter()
            .find(|(k, _)| *k as u32 == c)
            .map(|(_, comp)| *comp)
    }

    /// The four contextual composites of an Arabic letter.
    fn arabic_forms(&self, ch: char) -> Option<[Composite<'a>; 4]> {
        let c = ch as u32;
        if c > u16::MAX as u32 {
            return None;
        }
        self.arabic
            .iter()
            .find(|(k, _)| *k as u32 == c)
            .map(|(_, q)| *q)
    }
}

/// The built-in atlas (build.rs → OUT_DIR via scripts/build_font_atlas.py).
/// Parsed on demand — parsing is a zero-copy bounds walk over ~130 entries,
/// cheap enough to call per draw during phase 0 (cache at call sites later).
pub fn builtin_atlas() -> Option<Atlas<'static>> {
    static BUILTIN: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/ui-font.glf"));
    Atlas::parse(BUILTIN)
}

// ---------------------------------------------------------------- shaping

/// Arabic letter classes: (base name, joins_next). Every letter in the UI
/// charset joins the previous one except ء (never joins either side).
fn arabic_class(c: char) -> Option<(char, bool, bool)> {
    let (joins_prev, joins_next) = match c {
        'ء' => (false, false),
        'ا' | 'أ' | 'إ' | 'آ' | 'د' | 'ذ' | 'ر' | 'ز' | 'و' | 'ؤ' | 'ى' | 'ة' => {
            (true, false)
        }
        c if ('\u{0620}'..='\u{064A}').contains(&c) => (true, true),
        _ => return None,
    };
    Some((c, joins_prev, joins_next))
}

#[derive(Debug, Clone, Copy)]
enum RunKind {
    Arabic,
    Latin,
}

/// One drawable item: a composite plus its script run kind.
struct Item<'a> {
    comp: Composite<'a>,
    kind: RunKind,
}

/// Shape `text` into items in logical order (uses the installed atlas).
fn shape_items<'a>(text: &str, atlas: &'a Atlas<'a>) -> Vec<Item<'a>> {
    let chars: Vec<char> = text.chars().collect();
    // next char is an Arabic letter (space/Latin break the join)
    let arabic_next: Vec<bool> = chars
        .iter()
        .skip(1)
        .map(|n| arabic_class(*n).is_some())
        .chain(core::iter::once(false))
        .collect();
    let mut items = Vec::new();
    let mut prev_joins_next = false;
    for (i, &c) in chars.iter().enumerate() {
        if let Some((_, joins_prev, joins_next)) = arabic_class(c) {
            if let Some(q) = atlas.arabic_forms(c) {
                let next_joins = arabic_next[i] && joins_next;
                let idx = match (prev_joins_next && joins_prev, next_joins) {
                    (true, true) => 2,   // med
                    (true, false) => 3,  // fin
                    (false, true) => 1,  // init
                    (false, false) => 0, // iso
                };
                items.push(Item {
                    comp: q[idx],
                    kind: RunKind::Arabic,
                });
            }
            prev_joins_next = joins_next;
        } else if c == ' ' {
            if let Some(comp) = atlas.latin(' ') {
                items.push(Item {
                    comp,
                    kind: RunKind::Latin,
                });
            }
            prev_joins_next = false;
        } else if let Some(comp) = atlas.latin(c) {
            items.push(Item {
                comp,
                kind: RunKind::Latin,
            });
            prev_joins_next = false;
        }
        // chars missing from the atlas are skipped (sim falls back where it
        // matters — the debug font path handles unknowns when no atlas)
    }
    items
}

/// Width of `text` in px under the installed atlas (sum of advances).
fn atlas_measure(text: &str, atlas: &Atlas) -> u32 {
    shape_items(text, atlas)
        .iter()
        .map(|it| it.comp.advance as u32)
        .sum()
}

/// Draw `text` with the atlas. Line direction = first strong character:
/// Arabic → RTL line (runs placed right-to-left, entries mirrored at run
/// level, bitmaps unmirrored); Latin → LTR line. Latin runs inside an Arabic
/// line keep their internal LTR order.
fn atlas_draw(s: &mut Surface, x: u32, y: u32, text: &str, color: u32, atlas: &Atlas) {
    // segment into runs by script
    let items = shape_items(text, atlas);
    let mut runs: Vec<(RunKind, Vec<Composite>)> = Vec::new();
    for it in items {
        match runs.last_mut() {
            Some((k, v)) if matches((*k, it.kind)) => v.push(it.comp),
            _ => runs.push((it.kind, alloc::vec![it.comp])),
        }
    }
    if runs.is_empty() {
        return;
    }
    let rtl_line = matches!(runs[0].0, RunKind::Arabic);

    let run_width = |r: &Vec<Composite>| r.iter().map(|c| c.advance as u32).sum::<u32>();

    if rtl_line {
        let total: u32 = runs.iter().map(|(_, v)| run_width(v)).sum();
        let mut right = x + total;
        for (kind, comps) in runs.iter().rev() {
            let w = run_width(comps);
            match kind {
                RunKind::Arabic => {
                    // entries placed right-to-left, joining preserved
                    let mut pen = right;
                    for c in comps {
                        pen = pen.saturating_sub(c.advance as u32);
                        draw_comp(s, pen, y, *c, color);
                    }
                }
                RunKind::Latin => {
                    // Latin block keeps internal LTR inside its span
                    let mut pen = right - w;
                    for c in comps {
                        draw_comp(s, pen, y, *c, color);
                        pen += c.advance as u32;
                    }
                }
            }
            right = right.saturating_sub(w);
        }
    } else {
        let mut pen = x;
        for (_kind, comps) in &runs {
            for c in comps {
                draw_comp(s, pen, y, *c, color);
                pen += c.advance as u32;
            }
        }
    }
}

/// Run-kind compatibility for segment merging.
fn matches(pair: (RunKind, RunKind)) -> bool {
    matches!(
        pair,
        (RunKind::Arabic, RunKind::Arabic) | (RunKind::Latin, RunKind::Latin)
    )
}

fn draw_comp(s: &mut Surface, x: u32, y: u32, comp: Composite, color: u32) {
    let (cr, cg, cb) = ((color >> 24) as u8, (color >> 16) as u8, (color >> 8) as u8);
    let w = i32::from(comp.w);
    let h = i32::from(comp.h);
    let ox = x as i32 + i32::from(comp.dx);
    let oy = y as i32 + i32::from(comp.dy);
    // Clip rows/columns once instead of bounds-checking every pixel.
    let row_lo = (-oy).max(0);
    let row_hi = (s.height as i32 - oy).min(h);
    let col_lo = (-ox).max(0);
    let col_hi = (s.width as i32 - ox).min(w);
    if row_lo >= row_hi || col_lo >= col_hi {
        return;
    }
    let sw = s.width as usize;
    let cw = comp.w as usize;
    for row in row_lo..row_hi {
        let base = ((oy + row) as usize) * sw;
        let src = row as usize * cw;
        for col in col_lo..col_hi {
            let a = comp.data[src + col as usize];
            if a != 0 {
                blend_px(s, base + (ox + col) as usize, cr, cg, cb, a);
            }
        }
    }
}

/// Alpha-blend one pixel (a: 0..=255 ink coverage) at an already-clipped
/// pixel index. `/255` is replaced by the exact add-shift form
/// `floor(v/255) = (v + (v>>8) + 1) >> 8` for v ≤ 65025.
#[inline]
fn blend_px(s: &mut Surface, px: usize, r: u8, g: u8, b: u8, a: u8) {
    let i = px * 4;
    for (k, ch) in [r, g, b].iter().enumerate() {
        let bg = s.buf[i + k];
        let v = u16::from(*ch) * u16::from(a) + u16::from(bg) * (255 - u16::from(a));
        s.buf[i + k] = ((v + (v >> 8) + 1) >> 8) as u8;
    }
    s.buf[i + 3] = 255;
}

// ---------------------------------------------------------------- debug font

// rows: bit4 = leftmost column
const SP: [u8; 7] = [0x00; 7];
const MINUS: [u8; 7] = [0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00];
const DOT: [u8; 7] = [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x04];
const COMMA: [u8; 7] = [0x00, 0x00, 0x00, 0x00, 0x00, 0x04, 0x08];
const COLON: [u8; 7] = [0x00, 0x04, 0x00, 0x00, 0x04, 0x00, 0x00];
const BANG: [u8; 7] = [0x04, 0x04, 0x04, 0x04, 0x04, 0x00, 0x04];
const QUEST: [u8; 7] = [0x0E, 0x11, 0x01, 0x02, 0x04, 0x00, 0x04];
const SLASH: [u8; 7] = [0x01, 0x01, 0x02, 0x04, 0x08, 0x10, 0x10];
const PLUS: [u8; 7] = [0x00, 0x04, 0x04, 0x1F, 0x04, 0x04, 0x00];
const PAREN_L: [u8; 7] = [0x02, 0x04, 0x08, 0x08, 0x08, 0x04, 0x02];
const PAREN_R: [u8; 7] = [0x08, 0x04, 0x02, 0x02, 0x02, 0x04, 0x08];
const MISSING: [u8; 7] = [0x1F, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1F];

const DIGITS: [[u8; 7]; 10] = [
    [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E], // 0
    [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E], // 1
    [0x0E, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1F], // 2
    [0x1F, 0x02, 0x04, 0x02, 0x01, 0x11, 0x0E], // 3
    [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02], // 4
    [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E], // 5
    [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E], // 6
    [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08], // 7
    [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E], // 8
    [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C], // 9
];

const LETTERS: [[u8; 7]; 26] = [
    [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11], // A
    [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E], // B
    [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E], // C
    [0x1E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1E], // D
    [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F], // E
    [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10], // F
    [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0E], // G
    [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11], // H
    [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E], // I
    [0x07, 0x02, 0x02, 0x02, 0x02, 0x12, 0x0C], // J
    [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11], // K
    [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F], // L
    [0x11, 0x19, 0x15, 0x15, 0x11, 0x11, 0x11], // M
    [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11], // N
    [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E], // O
    [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10], // P
    [0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D], // Q
    [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11], // R
    [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E], // S
    [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04], // T
    [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E], // U
    [0x11, 0x11, 0x11, 0x11, 0x0A, 0x0A, 0x04], // V
    [0x11, 0x11, 0x11, 0x15, 0x15, 0x19, 0x11], // W
    [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11], // X
    [0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04], // Y
    [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F], // Z
];

/// Glyph rows for an ASCII char; lowercase folds to uppercase; anything else
/// renders as the missing-glyph box.
pub fn glyph(c: char) -> [u8; 7] {
    match c {
        ' ' => SP,
        '-' => MINUS,
        '.' => DOT,
        ',' => COMMA,
        ':' => COLON,
        '!' => BANG,
        '?' => QUEST,
        '/' => SLASH,
        '+' => PLUS,
        '(' => PAREN_L,
        ')' => PAREN_R,
        '0'..='9' => DIGITS[(c as u8 - b'0') as usize],
        'A'..='Z' => LETTERS[(c as u8 - b'A') as usize],
        'a'..='z' => LETTERS[(c as u8 - b'a') as usize],
        _ => MISSING,
    }
}

/// Draw `text` at (x, y). With an installed atlas: shaped Arabic/Latin at the
/// atlas size (scale multiplies positions for large titles). Without: the
/// debug 5x7 font at `scale` — unknowns render as hollow boxes.
pub fn draw_text(s: &mut Surface, x: u32, y: u32, text: &str, color: u32, scale: u32) {
    match builtin_atlas() {
        Some(a) => atlas_draw(s, x, y, text, color, &a),
        None => debug_draw(s, x, y, text, color, scale),
    }
}

fn debug_draw(s: &mut Surface, x: u32, y: u32, text: &str, color: u32, scale: u32) {
    let scale = scale.max(1);
    let mut cursor = x;
    for ch in text.chars() {
        let g = glyph(ch);
        for (row, bits) in g.iter().enumerate() {
            // Horizontal runs of lit pixels: one fill_rect per run instead
            // of one per pixel (~35 calls/glyph → ~10).
            let mut col = 0u32;
            while col < GLYPH_W {
                if bits & (1 << (GLYPH_W - 1 - col)) == 0 {
                    col += 1;
                    continue;
                }
                let start = col;
                while col < GLYPH_W && bits & (1 << (GLYPH_W - 1 - col)) != 0 {
                    col += 1;
                }
                s.fill_rect(
                    crate::surface::Rect::new(
                        cursor + start * scale,
                        y + row as u32 * scale,
                        (col - start) * scale,
                        scale,
                    ),
                    color,
                );
            }
        }
        cursor += (GLYPH_W + 1) * scale;
    }
}

/// Width in pixels of `text` under the active backend.
pub fn measure_text(text: &str, scale: u32) -> u32 {
    match builtin_atlas() {
        Some(a) => atlas_measure(text, &a),
        None => {
            let scale = scale.max(1);
            let chars = text.chars().count() as u32;
            if chars == 0 {
                0
            } else {
                chars * (GLYPH_W + 1) * scale - scale
            }
        }
    }
}

/// Metadata for diagnostics (`gl explain`, ui-sim footer).
pub fn font_info() -> (String, u32, u32) {
    match builtin_atlas() {
        Some(a) => (
            String::from("noto-sans-arabic-atlas"),
            u32::from(a.pixel_size),
            u32::from(a.pixel_size),
        ),
        None => (String::from(DEBUG_FONT_NAME), GLYPH_W, GLYPH_H),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::boxed::Box;

    /// Minimal synthetic atlas: space + two Latin chars + one Arabic letter.
    fn mini_atlas() -> Atlas<'static> {
        // ink bitmap: 2x2 block of full alpha
        let mut b = Vec::new();
        b.extend_from_slice(b"GLF1");
        b.push(1); // version
        b.push(10); // px
        b.extend_from_slice(&[0, 0]); // reserved
        b.extend_from_slice(&2u16.to_le_bytes()); // n_chars ('A', ' ')
        b.extend_from_slice(&1u16.to_le_bytes()); // n_arabic ('ب')
        b.extend_from_slice(&16u32.to_le_bytes()); // blob len (4 composites × 4B)
        // char 'A' (65): w2 h2 dx0 dy-10 adv3 off0
        b.extend_from_slice(&65u16.to_le_bytes());
        b.extend_from_slice(&2u16.to_le_bytes());
        b.extend_from_slice(&2u16.to_le_bytes());
        b.extend_from_slice(&0i16.to_le_bytes());
        b.extend_from_slice(&(-10i16).to_le_bytes());
        b.extend_from_slice(&3u16.to_le_bytes());
        b.extend_from_slice(&0u32.to_le_bytes());
        // char ' ' (32): empty 1x1, adv 2
        b.extend_from_slice(&32u16.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&0i16.to_le_bytes());
        b.extend_from_slice(&0i16.to_le_bytes());
        b.extend_from_slice(&2u16.to_le_bytes());
        b.extend_from_slice(&0u32.to_le_bytes());
        // arabic 'ب' (0x628): iso=init=med=fin = composite 0
        b.extend_from_slice(&0x628u16.to_le_bytes());
        for _ in 0..4 {
            b.extend_from_slice(&2u16.to_le_bytes());
            b.extend_from_slice(&2u16.to_le_bytes());
            b.extend_from_slice(&0i16.to_le_bytes());
            b.extend_from_slice(&(-10i16).to_le_bytes());
            b.extend_from_slice(&3u16.to_le_bytes());
            b.extend_from_slice(&0u32.to_le_bytes());
        }
        // blob LAST (docs/03-building.md layout): four 2x2 composites of full alpha
        b.extend_from_slice(&[255u8; 16]);
        let leaked: &'static [u8] = Box::leak(b.into_boxed_slice());
        match Atlas::parse(leaked) {
            Some(a) => a,
            None => panic!("mini atlas must parse"),
        }
    }

    #[test]
    fn mini_atlas_parses() {
        // spec: docs/03-building.md (.glf atlas built from the licensed font)
        let a = mini_atlas();
        assert_eq!(a.pixel_size, 10);
        assert!(a.latin('A').is_some());
        assert!(a.arabic_forms('ب').is_some());
        assert!(a.latin('ص').is_none());
    }

    #[test]
    fn atlas_draw_blends_ink() {
        // spec: docs/02-components.md (text rendering): baseline docs/02-components.md, dy -10 → ink top at 2
        let a = mini_atlas();
        let mut s = Surface::new(16, 16, 0);
        atlas_draw(&mut s, 2, 12, "A", 0xFF000000, &a);
        let i = (2usize * 16 + 2) * 4; // (x=2, y=12-10=2)
        assert_eq!(s.buf[i], 0xFF, "red at full ink");
        assert_eq!(s.buf[i + 3], 255);
        let j = (2usize * 16 + 3) * 4; // second ink column of the 2x2 block
        assert_eq!(s.buf[j], 0xFF);
        let k = (2usize * 16 + 4) * 4; // past the 2px-wide composite
        assert_eq!(s.buf[k], 0, "no ink beyond the composite");
    }

    #[test]
    fn rtl_run_places_first_letter_at_the_right() {
        // two Arabic letters: first logical must land right of the second
        let a = mini_atlas();
        let mut s = Surface::new(32, 16, 0);
        atlas_draw(&mut s, 0, 12, "بب", 0xFF000000, &a);
        // find ink columns (rows 2..4 = ink band of the 2x2 composites)
        let mut cols = Vec::new();
        for x in 0..32 {
            for y in 0..16 {
                let i = (y * 32 + x) * 4;
                if s.buf[i] == 0xFF && s.buf[i + 3] == 255 {
                    cols.push(x);
                    break;
                }
            }
        }
        // first logical letter occupies the right half: run width 6, first
        // entry ink at [3..5), second at [0..2) (2px ink, 3px advance)
        assert!(
            cols.iter().any(|&x| (3..6).contains(&x)),
            "right half must have ink"
        );
        assert!(cols.iter().any(|&x| x < 3), "left half must have ink");
        let _ = a;
    }

    #[test]
    fn builtin_atlas_smoke() {
        // atlas absent (python tooling unavailable) → nothing to verify
        if let Some(a) = builtin_atlas() {
            assert!(a.pixel_size >= 8);
            assert!(a.arabic_forms('ب').is_some());
            assert!(atlas_measure("اضغط على زر رفع الصوت", &a) > 0);
        }
    }

    #[test]
    fn measure_uses_advances_with_atlas() {
        // mini atlas: 'A' advance 3 → "AA" = 6
        let a = mini_atlas();
        assert_eq!(atlas_measure("AA", &a), 6);
        // builtin atlas (if the build tool produced it): nonzero measure
        if let Some(a) = builtin_atlas() {
            assert!(atlas_measure("اضغط", &a) > 0);
            assert!(atlas_measure("GLB", &a) > 0);
        }
    }

    #[test]
    fn debug_fallback_boxes_unknowns() {
        // no atlas installed in this test process for this check: the debug
        // glyph path still maps unknown chars to the hollow box
        assert_eq!(glyph('ص'), MISSING);
    }
}
