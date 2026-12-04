//! GLB UI library (docs/02-components.md + touch base).
//!
//! Software renderer over an RGBA back buffer (no GPU, no display-controller
//! reconfiguration); dirty-rect flushing is the compositor's job.
//! Layout is direction-aware (RTL for Arabic, docs/02-components.md) and input unifies
//! keys + touch (docs/10-design-decisions.md: click selects, vertical drag scrolls, keys stay
//! primary per).
//!
//! Text today uses the built-in debug 5x7 font (ASCII, lowercase folded to
//! uppercase). Real Arabic/Latin rendering arrives with the licensed font +
//! `.glf` glyph atlas — the text API is atlas-ready.

#![no_std]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]
extern crate alloc;
// The host simulator (sim feature) is std tooling; the no_std core never
// links it (found broken on the first ui-sim build, session).
#[cfg(feature = "sim")]
extern crate std;

pub mod input;
pub mod layout;
pub mod screen;
#[cfg(feature = "sim")]
pub mod sim;
pub mod surface;
pub mod symbols;
pub mod text;
pub mod theme;
pub mod widgets;

pub use input::{FocusList, InputEvent};
pub use layout::LinearLayout;
pub use surface::{Rect, Surface};
pub use symbols::{SYM_SIZE, Sym, draw_symbol};
pub use text::{DEBUG_FONT_NAME, draw_text, font_info, measure_text};
pub use theme::{Theme, ThemeName};
pub use widgets::{badge, card, progress_bar, tile};

/// Pixels per font cell of the built-in debug font.
pub const FONT_W: u32 = 5;
pub const FONT_H: u32 = 7;
