//! GLB home screen in the terminal visual language (docs/02-components.md +
//! docs/10-design-decisions.md): closed header box (brand line, device line, status chips),
//! boot-key banner on its own row, section rule, quick tiles as terminal
//! boxes, footer. Direction-aware (RTL) per docs/02-components.md; status is always
//! symbol + text + color (docs/02-components.md).

use crate::input::FocusList;
use crate::surface::{Rect, Surface};
use crate::symbols::{SYM_SIZE, Sym, draw_symbol};
use crate::text::measure_text;
use crate::theme::Theme;
use crate::widgets::{BADGE_H, badge, badge_w, rule, tiles_grid};
use alloc::vec::Vec;

/// Quick-tile labels (docs/02-components.md tree top actions).
pub const HOME_TILES: [(&str, &str); 4] = [
    ("NORMAL BOOT", "Android as-is"),
    ("SAFE TEST", "Ghost layer on"),
    ("SESSIONS", "Logs and results"),
    ("DIAGNOSTICS", "Console and trace"),
];

/// Tile grid geometry (rows of 2, 48 px tall, 8 px gaps) — shared by the
/// renderer and hit-testing so touch taps map exactly onto drawn tiles.
pub const TILE_W_DIV: u32 = 2;
pub const TILE_H: u32 = 48;
pub const TILE_GAP: u32 = 8;

/// Screen margin and closed header box height (brand + device + chips).
pub const MARGIN: u32 = 16;
pub const HEADER_H: u32 = 104;

/// Computed home-screen geometry — the single source shared by rendering,
/// the simulator's `tiles_area` and hit-testing (no duplicated constants).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HomeLayout {
    pub header: Rect,
    /// Baseline of the boot-key banner row (below the header, never inside
    /// it — fixes the old banner/chips overlap).
    pub banner_baseline: u32,
    /// Top of the section rule row.
    pub rule_y: u32,
    pub tiles: Rect,
}

/// Compute the layout for a surface `w` wide, with (`banner = true`) or
/// without the boot-key banner row.
// spec: docs/02-components.md (home composition), (status visible on the screen)
pub fn home_layout(w: u32, banner: bool) -> HomeLayout {
    let header = Rect::new(MARGIN, 16, w.saturating_sub(MARGIN * 2), HEADER_H);
    let header_bottom = header.y + HEADER_H;
    let banner_baseline = header_bottom + 24;
    let rule_y = if banner {
        banner_baseline + 16
    } else {
        header_bottom + 16
    };
    let tiles = Rect::new(
        MARGIN,
        rule_y + 26,
        w.saturating_sub(MARGIN * 2),
        TILE_H * 2 + TILE_GAP,
    );
    HomeLayout {
        header,
        banner_baseline,
        rule_y,
        tiles,
    }
}

fn tile_rect(x: u32, y: u32, w: u32, idx: usize, rtl: bool) -> Rect {
    let col = idx % TILE_W_DIV as usize;
    let row = idx / TILE_W_DIV as usize;
    let child_w = (w.saturating_sub(TILE_GAP)) / TILE_W_DIV;
    let rx = if rtl {
        x + w - child_w - (child_w + TILE_GAP) * col as u32
    } else {
        x + (child_w + TILE_GAP) * col as u32
    };
    Rect::new(rx, y + (TILE_H + TILE_GAP) * row as u32, child_w, TILE_H)
}

/// Hit-test for home tiles (shared by touch input and the simulator mouse).
pub fn home_hit_test(x: u32, y: u32, area: Rect, rtl: bool) -> Option<usize> {
    for idx in 0..HOME_TILES.len() {
        let r = tile_rect(area.x, area.y, area.w, idx, rtl);
        if r.contains(x, y) {
            return Some(idx);
        }
    }
    None
}

/// Chip pill rectangles for the status row, flowing from the leading edge —
/// the right inner edge in RTL (fixes the old left-anchored stacking) — and
/// clipped to `[x0, x1)`. Pure geometry so tests assert layout directly.
// spec: docs/02-components.md (RTL mirroring), (symbol+text+color chips)
pub fn chips_layout(x0: u32, x1: u32, y: u32, items: &[(Sym, &str)], rtl: bool) -> Vec<Rect> {
    let mut rects = Vec::new();
    let mut cursor = if rtl { x1 } else { x0 };
    for (sym, label) in items {
        let w = badge_w(*sym, label);
        let rect = if rtl {
            if cursor.saturating_sub(w) < x0 {
                break;
            }
            let r = Rect::new(cursor - w, y, w, BADGE_H);
            cursor = r.x.saturating_sub(8);
            r
        } else {
            if cursor + w > x1 {
                break;
            }
            let r = Rect::new(cursor, y, w, BADGE_H);
            cursor = r.x + r.w + 8;
            r
        };
        rects.push(rect);
    }
    rects
}

/// Render the home screen into `s`. `banner` is the boot-key hint text (its
/// own row below the header box; `None` skips the row).
// spec: docs/02-components.md (home: device card, status badges, quick tiles), (RTL)
#[allow(clippy::too_many_arguments)]
pub fn draw_home(
    s: &mut Surface,
    theme: &Theme,
    rtl: bool,
    focus: &FocusList,
    device_name: &str,
    manufacturer: &str,
    banner: Option<&str>,
    maturity: &str,
    guard_label: &str,
    exposure_label: &str,
    link_label: &str,
) {
    s.clear(theme.bg);
    let layout = home_layout(s.width, banner.is_some());

    // closed header box: brand line, device line, status chips
    s.frame_rect(layout.header, theme.text_dim);
    let inner_l = layout.header.x + 14;
    let inner_r = layout.header.x + layout.header.w.saturating_sub(14);
    let title = "gl - GhostLoom GLB";
    let title_tw = measure_text(title, 1);
    let title_baseline = layout.header.y + 26;
    if rtl {
        let tx = inner_r.saturating_sub(title_tw);
        draw_symbol(
            s,
            tx.saturating_sub(SYM_SIZE + 4),
            title_baseline.saturating_sub(8),
            Sym::Diamond,
            theme.accent,
            theme.bg,
        );
        crate::text::draw_text(s, tx, title_baseline, title, theme.text, 1);
    } else {
        draw_symbol(
            s,
            inner_l,
            title_baseline.saturating_sub(8),
            Sym::Diamond,
            theme.accent,
            theme.bg,
        );
        crate::text::draw_text(
            s,
            inner_l + SYM_SIZE + 4,
            title_baseline,
            title,
            theme.text,
            1,
        );
    }

    let dev_line = alloc::format!("{device_name} - {manufacturer}");
    let dev_baseline = title_baseline + 26;
    let dev_x = if rtl {
        inner_r.saturating_sub(measure_text(&dev_line, 1))
    } else {
        inner_l
    };
    crate::text::draw_text(s, dev_x, dev_baseline, &dev_line, theme.text_dim, 1);

    // status chips inside the header box (symbol + text + color)
    let chips_y = layout.header.y + layout.header.h.saturating_sub(BADGE_H + 10);
    let chip_items = [
        (Sym::Check, guard_label),
        (Sym::Dot, exposure_label),
        (Sym::Warn, maturity),
        (Sym::Dot, link_label),
    ];
    let chip_colors = [theme.ok, theme.accent, theme.warn, theme.text_dim];
    for (i, r) in chips_layout(inner_l, inner_r, chips_y, &chip_items, rtl)
        .iter()
        .enumerate()
    {
        badge(
            s,
            (r.x, r.y),
            chip_items[i].0,
            chip_items[i].1,
            chip_colors[i],
            theme,
            rtl,
        );
    }

    // boot-key banner: its own row below the header box
    if let Some(msg) = banner {
        let bw = measure_text(msg, 1);
        let bx = if rtl {
            s.width.saturating_sub(MARGIN + bw)
        } else {
            MARGIN
        };
        crate::text::draw_text(s, bx, layout.banner_baseline, msg, theme.text, 1);
    }

    // section rule + quick tiles as terminal boxes
    rule(
        s,
        layout.rule_y,
        "QUICK ACTIONS",
        theme,
        rtl,
        MARGIN,
        s.width.saturating_sub(MARGIN),
    );
    tiles_grid(s, layout.tiles, &HOME_TILES, theme, rtl, focus.selected);

    // footer
    let footer = "GLB PHASE-0 SIM";
    let fx = if rtl {
        s.width.saturating_sub(MARGIN + measure_text(footer, 1))
    } else {
        MARGIN
    };
    crate::text::draw_text(
        s,
        fx,
        s.height.saturating_sub(20),
        footer,
        theme.text_dim,
        1,
    );
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;
    use crate::input::FocusList;
    use alloc::vec;

    #[test]
    fn hit_test_matches_tile_geometry_ltr_and_rtl() {
        let area = home_layout(1080, false).tiles;
        let ltr0 = tile_rect(area.x, area.y, area.w, 0, false);
        assert_eq!(home_hit_test(ltr0.x + 5, ltr0.y + 5, area, false), Some(0));
        let rtl0 = tile_rect(area.x, area.y, area.w, 0, true);
        assert_eq!(home_hit_test(rtl0.x + 5, rtl0.y + 5, area, true), Some(0));
        assert_eq!(
            home_hit_test(area.x, area.y.saturating_sub(10), area, false),
            None,
            "a point above the tiles is not a tile"
        );
    }

    #[test]
    fn home_renders_all_themes_and_directions() {
        for theme in [Theme::DARK, Theme::LIGHT] {
            for rtl in [false, true] {
                let mut s = Surface::new(240, 400, theme.bg);
                let f = FocusList::new(HOME_TILES.len());
                draw_home(
                    &mut s,
                    &theme,
                    rtl,
                    &f,
                    "SIM-DEVICE",
                    "sim",
                    Some("Press Volume Up to enter GLB mode"),
                    "EXPERIMENTAL",
                    "GUARD OK",
                    "M0",
                    "LINK: NONE",
                );
            }
        }
    }

    #[test]
    fn banner_row_is_below_header_box() {
        // spec: docs/02-components.md — the boot-key banner never overlaps the header
        for banner in [true, false] {
            let l = home_layout(720, banner);
            assert!(l.banner_baseline.saturating_sub(16) >= l.header.y + l.header.h);
            assert!(l.rule_y > l.header.y + l.header.h);
            assert!(l.tiles.y > l.rule_y);
        }
    }

    #[test]
    fn chips_flow_from_leading_edge() {
        // spec: docs/02-components.md — RTL chips start at the right inner edge (the old
        // code anchored them left and stacked them); LTR starts at the left.
        let items = [(Sym::Check, "GUARD OK"), (Sym::Dot, "EXPOSURE M0")];
        let (x0, x1, y) = (14, 600, 80);
        let ltr = chips_layout(x0, x1, y, &items, false);
        assert_eq!(ltr.len(), 2);
        assert_eq!(ltr[0].x, x0);
        assert!(ltr[1].x > ltr[0].x + ltr[0].w);
        let rtl = chips_layout(x0, x1, y, &items, true);
        assert_eq!(rtl.len(), 2);
        assert_eq!(rtl[0].x + rtl[0].w, x1, "first chip hugs the right edge");
        assert!(rtl[1].x + rtl[1].w < rtl[0].x, "second chip flows leftward");
    }

    #[test]
    fn chips_clip_to_the_row() {
        let items = vec![
            (Sym::Check, "GUARD OK"),
            (Sym::Dot, "EXPOSURE M0"),
            (Sym::Warn, "MAT: EXPERIMENTAL"),
            (Sym::Dot, "LINK: NONE"),
        ];
        // a narrow row cannot fit all four chips
        let rects = chips_layout(14, 200, 80, &items, false);
        let empty = Rect::new(0, 0, 0, 0);
        let last = rects.last().unwrap_or(&empty);
        assert!(last.x + last.w <= 200);
        assert!(rects.len() < 4);
    }
}
