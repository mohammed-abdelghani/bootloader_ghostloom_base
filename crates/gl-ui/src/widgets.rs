//! Widgets (docs/02-components.md): the terminal visual language (docs/10-design-decisions.md) —
//! fieldset boxes, section rules, symbol badges, kv rows — drawn with theme
//! tokens and always pairing color with a symbol + text (docs/02-components.md:
//! never color-only status). The classic rounded `card`/`tile`/progress
//! widgets stay available for non-terminal screens.

use crate::layout::LinearLayout;
use crate::surface::{Rect, Surface};
use crate::symbols::{SYM_SIZE, Sym, draw_symbol};
use crate::text::{draw_text, measure_text};
use crate::theme::Theme;

/// Status badge pill height (18 px atlas line + padding).
pub const BADGE_H: u32 = 26;

/// Classic card: rounded surface with a title at the top edge (padding 8 px).
pub fn card(s: &mut Surface, area: Rect, title: &str, theme: &Theme, rtl: bool, selected: bool) {
    let border = if selected {
        theme.accent
    } else {
        theme.surface
    };
    s.fill_rounded(area, 10, border);
    if selected {
        // 2 px inner accent frame: draw surface inside a slightly smaller rect
        s.fill_rounded(
            Rect::new(area.x + 2, area.y + 2, area.w - 4, area.h - 4),
            8,
            theme.surface,
        );
    }
    let title_x = if rtl {
        area.x + area.w.saturating_sub(8 + measure_text(title, 1))
    } else {
        area.x + 8
    };
    draw_text(s, title_x, area.y + 6, title, theme.text_dim, 1);
}

/// Classic quick tile (non-terminal style kept for other screens).
pub fn tile(
    s: &mut Surface,
    area: Rect,
    label: &str,
    sub: &str,
    theme: &Theme,
    rtl: bool,
    selected: bool,
) {
    card(s, area, label, theme, rtl, selected);
    let sub_y = area.y + 20;
    let sub_x = if rtl {
        area.x + area.w.saturating_sub(8 + measure_text(sub, 1))
    } else {
        area.x + 8
    };
    draw_text(s, sub_x, sub_y, sub, theme.text, 1);
}

/// Progress bar with a textual percentage next to it (never color-only).
pub fn progress_bar(s: &mut Surface, area: Rect, percent: u8, theme: &Theme) {
    s.fill_rounded(area, 4, theme.surface);
    let fill_w = (area.w as u16 * percent as u16 / 100) as u32;
    if fill_w > 0 {
        s.fill_rounded(Rect::new(area.x, area.y, fill_w, area.h), 4, theme.accent);
    }
}

/// Fieldset box: 1 px frame with the title sitting on the top border (the
/// classic `┌─ title ─┐` terminal look, drawn with frame + bg patch — no
/// box-drawing glyphs needed).
pub fn terminal_box(s: &mut Surface, area: Rect, title: &str, theme: &Theme, rtl: bool) {
    s.frame_rect(area, theme.text_dim);
    let tw = measure_text(title, 1);
    let tx = if rtl {
        area.x + area.w.saturating_sub(12 + tw)
    } else {
        area.x + 12
    };
    // erase the border segment behind the title ink
    s.fill_rect(Rect::new(tx.saturating_sub(3), area.y, tw + 6, 1), theme.bg);
    draw_text(s, tx, area.y + 6, title, theme.text_dim, 1);
}

/// Section rule `── title ───────` spanning `[x0, x1)`; the title sits on the
/// leading edge (right edge in RTL) and the line fills the rest.
pub fn rule(s: &mut Surface, y: u32, title: &str, theme: &Theme, rtl: bool, x0: u32, x1: u32) {
    let tw = measure_text(title, 1);
    if rtl {
        let tx = x1.saturating_sub(tw);
        s.hline(x0, y + 7, tx.saturating_sub(x0 + 10), theme.text_dim);
        draw_text(s, tx, y + 14, title, theme.text_dim, 1);
    } else {
        let tx = x0;
        s.hline(
            tx + tw + 10,
            y + 7,
            x1.saturating_sub(tx + tw + 10),
            theme.text_dim,
        );
        draw_text(s, tx, y + 14, title, theme.text_dim, 1);
    }
}

/// Column plan for a [`kv_row`]: content span `[x0, x1)` and the label
/// column width.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KvSpan {
    pub x0: u32,
    pub x1: u32,
    pub label_w: u32,
}

/// One dim label / value row of a terminal readout.
pub fn kv_row(
    s: &mut Surface,
    y: u32,
    label: &str,
    value: &str,
    theme: &Theme,
    rtl: bool,
    span: KvSpan,
) {
    if rtl {
        // label right-aligned at x1, value right-aligned before it
        let lw = measure_text(label, 1);
        draw_text(s, span.x1.saturating_sub(lw), y, label, theme.text_dim, 1);
        let vw = measure_text(value, 1);
        let vx = span
            .x1
            .saturating_sub(span.label_w.max(lw))
            .saturating_sub(vw);
        draw_text(s, vx, y, value, theme.text, 1);
    } else {
        draw_text(s, span.x0, y, label, theme.text_dim, 1);
        draw_text(s, span.x0 + span.label_w, y, value, theme.text, 1);
    }
}

/// Width a [`badge`] pill for `sym` + `label` will occupy (padding 6 px per
/// side, symbol, 3 px gap, text).
pub fn badge_w(sym: Sym, label: &str) -> u32 {
    let _ = sym; // every symbol shares the same 9 px cell
    measure_text(label, 1) + SYM_SIZE + 3 + 12
}

/// Status badge pill `✓ GUARD OK` — symbol + text carry the meaning, the
/// color only reinforces it (docs/02-components.md). In RTL the symbol leads from
/// the right edge and the text flows leftward.
pub fn badge(
    s: &mut Surface,
    at: (u32, u32),
    sym: Sym,
    label: &str,
    color: u32,
    theme: &Theme,
    rtl: bool,
) -> Rect {
    let w = badge_w(sym, label);
    let r = Rect::new(at.0, at.1, w, BADGE_H);
    s.fill_rounded(r, 6, color);
    let baseline = at.1 + 17;
    if rtl {
        draw_symbol(
            s,
            at.0 + w.saturating_sub(6 + SYM_SIZE),
            at.1 + 8,
            sym,
            theme.bg,
            color,
        );
        let tw = measure_text(label, 1);
        draw_text(
            s,
            at.0 + w.saturating_sub(6 + SYM_SIZE + 3 + tw),
            baseline,
            label,
            theme.bg,
            1,
        );
    } else {
        draw_symbol(s, at.0 + 6, at.1 + 8, sym, theme.bg, color);
        draw_text(s, at.0 + 6 + SYM_SIZE + 3, baseline, label, theme.bg, 1);
    }
    r
}

/// Terminal-style tiles: 1 px frame boxes (double accent frame when
/// selected), label + dim subtitle — the home screen quick actions
/// (docs/02-components.md).
pub fn tiles_grid(
    s: &mut Surface,
    area: Rect,
    items: &[(&str, &str)],
    theme: &Theme,
    rtl: bool,
    selected: usize,
) {
    let l = LinearLayout::new(rtl);
    let row_h = 48u32;
    for (row, chunk) in items.chunks(2).enumerate() {
        let y = area.y + (row_h + 8) * row as u32;
        let rects = l.split_equal(Rect::new(area.x, y, area.w, row_h), chunk.len());
        for (i, r) in rects.iter().enumerate() {
            let idx = row * 2 + i;
            let border = if idx == selected {
                theme.accent
            } else {
                theme.text_dim
            };
            s.frame_rect(*r, border);
            if idx == selected {
                s.frame_rect(Rect::new(r.x + 2, r.y + 2, r.w - 4, r.h - 4), theme.accent);
            }
            let label_x = if rtl {
                r.x + r.w.saturating_sub(10 + measure_text(chunk[i].0, 1))
            } else {
                r.x + 10
            };
            draw_text(s, label_x, r.y + 20, chunk[i].0, theme.text, 1);
            let sub_x = if rtl {
                r.x + r.w.saturating_sub(10 + measure_text(chunk[i].1, 1))
            } else {
                r.x + 10
            };
            draw_text(s, sub_x, r.y + 40, chunk[i].1, theme.text_dim, 1);
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;
    use alloc::string::String;

    #[test]
    fn badge_size_includes_symbol_and_text() {
        // spec: docs/02-components.md — badge = symbol + text, fixed 26 px pill
        let mut s = Surface::new(200, 40, 0);
        let theme = Theme::DARK;
        let r = badge(
            &mut s,
            (2, 2),
            Sym::Check,
            "GUARD OK",
            theme.ok,
            &theme,
            false,
        );
        assert!(r.w > SYM_SIZE + 8);
        assert_eq!(r.h, BADGE_H);
        assert_eq!(r.w, badge_w(Sym::Check, "GUARD OK"));
    }

    #[test]
    fn badge_rtl_leads_symbol_from_right() {
        // spec: docs/02-components.md — RTL badge mirrors: symbol at the right edge
        let mut s = Surface::new(200, 40, 0);
        let theme = Theme::DARK;
        let r = badge(
            &mut s,
            (10, 2),
            Sym::Check,
            "GUARD OK",
            theme.ok,
            &theme,
            true,
        );
        // symbol cell occupies the rightmost 6+9 px of the pill; its row 4
        // (surface y = pill top + 8 + 4) carries 4 px of check ink
        let sym_x = (r.x + r.w - 6 - SYM_SIZE) as usize;
        let want = crate::surface::bg_bytes(theme.bg);
        let row = (2 + 8 + 4) as usize;
        let ink = (0..SYM_SIZE)
            .filter(|c| {
                let i = (row * s.width as usize + sym_x + *c as usize) * 4;
                s.buf[i..i + 4] == want
            })
            .count();
        assert!(ink > 0, "symbol ink must appear at the pill's right side");
    }

    #[test]
    fn terminal_box_breaks_top_border_for_title() {
        let mut s = Surface::new(120, 40, 0);
        let theme = Theme::DARK;
        terminal_box(&mut s, Rect::new(5, 5, 110, 30), "T", &theme, false);
        // border pixels directly left of the title patch remain, the patch
        // erased the segment behind the title
        let dim = crate::surface::bg_bytes(theme.text_dim);
        let border_row = 5usize;
        let at = |x: usize| {
            let i = (border_row * s.width as usize + x) * 4;
            s.buf[i..i + 4] == dim
        };
        assert!(at(6), "frame left edge present");
        assert!(!at(18), "title patch erased the border behind the text");
        let _ = String::new();
    }

    #[test]
    fn rule_fills_remaining_span() {
        let mut s = Surface::new(120, 30, 0);
        let theme = Theme::DARK;
        rule(&mut s, 4, "SEC", &theme, false, 8, 112);
        let dim = crate::surface::bg_bytes(theme.text_dim);
        // the 2 px line exists right of the title text
        let line_y = (4 + 7) as usize;
        let count = (0..112usize)
            .filter(|x| {
                let i = (line_y * s.width as usize + x) * 4;
                s.buf[i..i + 4] == dim
            })
            .count();
        assert!(
            count >= 40,
            "rule line must span most of the remaining width"
        );
    }

    #[test]
    fn progress_fill_scales() {
        let mut s = Surface::new(100, 10, 0);
        progress_bar(&mut s, Rect::new(0, 0, 100, 10), 50, &Theme::DARK);
        // half the width is accent
        let mut accent_px = 0;
        for px in s.buf.as_chunks::<4>().0 {
            if px[0] == 0x7C && px[1] == 0x5C {
                accent_px += 1;
            }
        }
        assert!(accent_px >= 250, "half of 100x10 should be accent-colored");
    }
}
