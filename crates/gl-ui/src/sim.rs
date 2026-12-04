//! Host simulator core: renders `gl-ui` screens into PNG
//! screenshots and injects keys (as volume/power buttons) and mouse events
//! (as touch) — the developer pack for UI work without a device.
//! spec: docs/02-components.md + docs/04-development.md (screenshot tests)

use crate::input::{FocusList, InputEvent};
use crate::screen::{self, home_layout};
use crate::surface::{Rect, Surface};
use crate::theme::Theme;
use alloc::string::String;
use alloc::vec::Vec;
use gl_hal::{Keys, TouchAction, TouchEvent};
use std::vec;

// ------------------------------------------------------------ PNG writer

const CRC_TABLE_INIT: u32 = 0xFFFF_FFFF;

fn crc32_push(crc: u32, data: &[u8]) -> u32 {
    let mut crc = crc;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    crc
}

fn crc32(data: &[u8]) -> u32 {
    crc32_push(CRC_TABLE_INIT, data) ^ CRC_TABLE_INIT
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in data {
        a = (a + byte as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    out.extend_from_slice(&crc32(&[kind.as_slice(), data].concat()).to_be_bytes());
}

/// Write the surface as a PNG (RGBA8, filter 0, stored zlib blocks).
/// Deterministic bytes — the screenshot tests compare with tolerance on
/// content, and byte-exactness is preserved for identical frames.
pub fn save_png(s: &Surface, path: &str) -> std::io::Result<()> {
    let mut out = Vec::new();
    out.extend_from_slice(&[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]);
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&s.width.to_be_bytes());
    ihdr.extend_from_slice(&s.height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // depth 8, RGBA, deflate, filter 0, no interlace
    chunk(&mut out, b"IHDR", &ihdr);

    // raw scanlines, one filter byte (0) per row
    let mut raw = Vec::with_capacity(s.height as usize * (1 + s.width as usize * 4));
    for y in 0..s.height as usize {
        raw.push(0u8);
        let start = y * s.width as usize * 4;
        raw.extend_from_slice(&s.buf[start..start + s.width as usize * 4]);
    }

    // zlib stream: stored (uncompressed) deflate blocks — simple and valid
    let mut idat = vec![0x78u8, 0x01];
    let blocks = raw.chunks(65535);
    let total = raw.len();
    let mut written = 0usize;
    for block in blocks {
        let last = written + block.len() >= total;
        idat.push(if last { 0x01 } else { 0x00 });
        idat.extend_from_slice(&(block.len() as u16).to_le_bytes());
        idat.extend_from_slice(&(!(block.len() as u16)).to_le_bytes());
        idat.extend_from_slice(block);
        written += block.len();
    }
    idat.extend_from_slice(&adler32(&raw).to_be_bytes());
    chunk(&mut out, b"IDAT", &idat);
    chunk(&mut out, b"IEND", &[]);
    std::fs::write(path, &out)
}

// ------------------------------------------------------------ sim session

/// Interactive simulator session: render → inject → re-render → screenshot.
pub struct SimSession {
    pub surface: Surface,
    pub theme: Theme,
    pub rtl: bool,
    pub lang: &'static str,
    pub device: String,
    pub manufacturer: String,
    /// Whether the boot-key banner row is drawn (atlas present). Kept as a
    /// field so `tiles_area` matches `render` exactly.
    pub show_banner: bool,
    pub focus: FocusList,
}

impl SimSession {
    /// `device`/`manufacturer` come from the board's `build.prop` (
    /// docs/03-building.md) through `cargo xtask ui-sim`.
    pub fn new(
        width: u32,
        height: u32,
        theme: Theme,
        rtl: bool,
        lang: &'static str,
        device: &str,
        manufacturer: &str,
    ) -> Self {
        Self {
            surface: Surface::new(width, height, theme.bg),
            theme,
            rtl,
            lang,
            device: String::from(device),
            manufacturer: String::from(manufacturer),
            show_banner: crate::text::builtin_atlas().is_some(),
            focus: FocusList::new(screen::HOME_TILES.len()),
        }
    }

    /// Tiles area (shared by render and hit-testing).
    pub fn tiles_area(&self) -> Rect {
        home_layout(self.surface.width, self.show_banner).tiles
    }

    /// The boot-key banner text for the session language.
    fn banner_text(&self) -> Option<&'static str> {
        if !self.show_banner {
            return None;
        }
        Some(match self.lang {
            "ar" => "اضغط Volume Up للدخول إلى وضع GLB",
            _ => "Press Volume Up to enter GLB mode",
        })
    }

    /// Redraw the current frame.
    pub fn render(&mut self) {
        let theme = self.theme;
        let rtl = self.rtl;
        let focus = self.focus.clone();
        let device = self.device.clone();
        let manufacturer = self.manufacturer.clone();
        let banner = self.banner_text();
        screen::draw_home(
            &mut self.surface,
            &theme,
            rtl,
            &focus,
            &device,
            &manufacturer,
            banner,
            "MAT: EXPERIMENTAL",
            "GUARD OK",
            "EXPOSURE M0",
            "LINK: NONE",
        );
    }

    /// Apply an input event; returns the selected tile index if selection.
    pub fn handle(&mut self, ev: InputEvent) -> Option<usize> {
        let area = self.tiles_area();
        let rtl = self.rtl;
        let picked = self
            .focus
            .handle(&ev, |x, y| screen::home_hit_test(x, y, area, rtl));
        self.render();
        picked
    }

    /// Mouse → touch: left button down/move/up at pixel coords.
    pub fn mouse(&mut self, x: u32, y: u32, down: bool, moved: bool) -> Option<usize> {
        let action = if down {
            TouchAction::Down
        } else if moved {
            TouchAction::Move
        } else {
            TouchAction::Up
        };
        self.handle(InputEvent::Touch(TouchEvent {
            x: x as u16,
            y: y as u16,
            action,
            contact: 0,
        }))
    }

    /// Button name → key event (`vol_up`, `vol_down`, `power`).
    pub fn key(&mut self, name: &str) -> Option<usize> {
        let k = match name {
            "vol_up" => Keys::VOL_UP,
            "vol_down" => Keys::VOL_DOWN,
            "power" => Keys::POWER,
            _ => return None,
        };
        self.handle(InputEvent::Key(k))
    }

    pub fn screenshot(&self, path: &str) -> std::io::Result<()> {
        save_png(&self.surface, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_signature_and_size() {
        let s = Surface::new(8, 8, 0x112233);
        save_png(&s, "/tmp/gl-ui-test.png")
            .map_err(|_| ())
            .unwrap_or_else(|_| panic!("write"));
        let bytes = std::fs::read("/tmp/gl-ui-test.png")
            .map_err(|_| ())
            .unwrap_or_else(|_| panic!("read"));
        assert_eq!(
            &bytes[0..8],
            &[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]
        );
        // IHDR width/height
        assert_eq!(&bytes[16..20], &8u32.to_be_bytes());
        assert_eq!(&bytes[20..24], &8u32.to_be_bytes());
    }

    #[test]
    fn touch_selects_tile_via_mouse() {
        let mut sim = SimSession::new(320, 480, Theme::DARK, false, "en", "SIM-DEVICE", "sim");
        let area = sim.tiles_area();
        let x = area.x + 5;
        let y = area.y + 5;
        assert_eq!(sim.mouse(x, y, true, false), None);
        assert_eq!(sim.mouse(x + 2, y + 2, false, false), Some(0));
        assert_eq!(sim.key("vol_down"), None);
        assert_eq!(sim.key("power"), Some(1));
    }

    #[test]
    fn banner_follows_session_language() {
        // spec: docs/02-components.md — the boot-key hint is Arabic for ar, English for en
        let ar = SimSession::new(320, 480, Theme::DARK, true, "ar", "virt", "qemu");
        assert_eq!(ar.banner_text(), Some("اضغط Volume Up للدخول إلى وضع GLB"));
        assert_eq!(ar.device, "virt");
        assert_eq!(ar.manufacturer, "qemu");
        let en = SimSession::new(320, 480, Theme::DARK, false, "en", "virt", "qemu");
        assert_eq!(en.banner_text(), Some("Press Volume Up to enter GLB mode"));
    }
}
