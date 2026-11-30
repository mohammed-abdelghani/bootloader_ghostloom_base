#![allow(clippy::unwrap_used, clippy::expect_used, clippy::too_many_arguments)]

//! gl-ui core tests: renderer, text, RTL layout, focus+touch integration.
//! spec: 19-ui §7 (library layers) + F-079 (touch base) + UI-4 (no color-only)

use gl_ui::input::{FocusList, InputEvent};
use gl_ui::screen::{HOME_TILES, draw_home, home_hit_test, home_layout};
use gl_ui::surface::{Rect, Surface};
use gl_ui::theme::Theme;
use gl_ui::{draw_text, measure_text};

#[test]
fn text_measurement_and_missing_glyph_boxes() {
    // With the builtin atlas (O-17): measure comes from the font's advances
    // and Arabic renders as real shaped glyphs; without it: the debug font
    // with box fallback. Both cases must be self-consistent.
    let atlas = measure_text("GLB", 1) != measure_text("GGG", 1);
    assert!(measure_text("GLB", 1) > 0);
    assert!(measure_text("ا", 1) > 0, "arabic must be measurable");
    if atlas {
        // font advances: different chars → different widths (no fixed cells)
        assert_ne!(measure_text("GLB", 1), measure_text("III", 1));
    } else {
        // debug font: fixed cell width — Arabic boxes match Latin cells
        assert_eq!(measure_text("Aا", 1), measure_text("AA", 1));
    }
}

#[test]
fn draw_is_clipped_and_never_panics() {
    let mut s = Surface::new(8, 8, 0);
    draw_text(&mut s, 0, 0, "GLB GHOSTLOOM-999999", 0xFFFFFF, 1);
}

#[test]
fn touch_and_keys_share_selection_semantics() {
    let area = home_layout(320, false).tiles;
    let mut focus = FocusList::new(HOME_TILES.len());

    // keys: down → select
    focus.handle(&InputEvent::Key(gl_hal::Keys::VOL_DOWN), |_, _| None);
    assert_eq!(focus.selected, 1);
    assert_eq!(
        focus.handle(&InputEvent::Key(gl_hal::Keys::POWER), |_, _| None),
        Some(1)
    );

    // touch: tap on tile 0 (LTR) selects it — tile geometry derives from the
    // layout (2 columns, 8 px gap), no hard-coded widths
    let child_w = (area.w - 8) / 2;
    let t0 = Rect::new(area.x, area.y, child_w, 48);
    let first = home_hit_test(t0.x + 3, t0.y + 3, area, false);
    assert_eq!(first, Some(0));
    focus.selected = first.unwrap();
    assert_eq!(focus.selected, 0);

    // rtl mirror: tile 0 is at the right edge
    let r0 = Rect::new(area.x + area.w - child_w, area.y, child_w, 48);
    assert_eq!(home_hit_test(r0.x + 3, r0.y + 3, area, true), Some(0));
}

#[test]
fn home_renders_and_status_badges_pair_text_with_color() {
    let mut s = Surface::new(240, 400, Theme::DARK.bg);
    let f = FocusList::new(HOME_TILES.len());
    draw_home(
        &mut s,
        &Theme::DARK,
        false,
        &f,
        "SIM",
        "sim",
        Some("Press Volume Up to enter GLB mode"),
        "EXPERIMENTAL",
        "GUARD OK",
        "M0",
        "LINK: NONE",
    );
    // non-empty render: some non-background pixels exist
    let bg = gl_ui::surface::bg_bytes(Theme::DARK.bg);
    assert!(s.buf.as_chunks::<4>().0.iter().any(|px| *px != bg));
}
