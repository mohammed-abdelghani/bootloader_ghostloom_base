//! Stub config block (docs/02-components.md): the boot-key window settings baked into
//! the image at inject time (`gl patch --boot-key … --timeout …`, docs/10-design-decisions.md —
//! no runtime config writes in v1).
//!
//! 64 bytes, CRC32C over bytes 0..0x3C. A corrupt/missing block **fails
//! open**: the defaults are used and the boot still passes
//! through to the original kernel — placement (target/size) is structural,
//! outside this block, so a corrupt config can never break normal boot.

use crate::crc32c::crc32c;
use crate::layout::CONFIG_MAGIC;
use gl_hal::Keys;

/// Block version (bump on layout change, docs/02-components.md).
pub const CONFIG_VERSION: u16 = 1;
/// CRC field offset: everything before it is covered by the CRC32C.
const CRC_OFFSET: usize = 0x3C;

/// Language of the baked window message (docs/02-components.md `language`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Lang {
    #[default]
    Ar,
    En,
}

impl Lang {
    const fn to_u8(self) -> u8 {
        match self {
            Lang::Ar => 0,
            Lang::En => 1,
        }
    }

    const fn from_u8(v: u8) -> Self {
        match v {
            1 => Lang::En,
            _ => Lang::Ar,
        }
    }
}

/// Baked boot-key window configuration (docs/02-components.md table).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StubConfig {
    /// Key (or combination mask) that opens GLB mode; default `vol_up`.
    pub key: Keys,
    /// Window duration in ms; 0 = no message, held-key check only.
    pub timeout_ms: u32,
    /// Draw the baked message bitmap (silent mode when false).
    pub show_message: bool,
    /// Message language.
    pub language: Lang,
    /// Whether a key held before the window counts as a press.
    pub detect_held: bool,
    /// Message bitmap offset from image start (0 = none; bakes these).
    pub msg_offset: u32,
    /// Message bitmap size in bytes (0 = none).
    pub msg_len: u32,
    /// Message bitmap width in pixels.
    pub msg_width: u32,
    /// Message bitmap height in pixels.
    pub msg_height: u32,
}

impl Default for StubConfig {
    fn default() -> Self {
        Self {
            key: Keys::VOL_UP,  // docs/02-components.md: key = vol_up
            timeout_ms: 2000,   // docs/02-components.md: timeout_ms = 2000
            show_message: true, // docs/02-components.md: show_message = true
            language: Lang::Ar, // docs/02-components.md: language = ar
            detect_held: false, // per-device; conservative default
            msg_offset: 0,      // bitmaps land with
            msg_len: 0,
            msg_width: 0,
            msg_height: 0,
        }
    }
}

impl StubConfig {
    /// Encode into the fixed 64-byte block (little-endian, CRC32C @ 0x3C).
    #[must_use]
    pub fn encode(&self) -> [u8; 64] {
        let mut b = [0u8; 64];
        b[..8].copy_from_slice(CONFIG_MAGIC);
        b[8..10].copy_from_slice(&CONFIG_VERSION.to_le_bytes());
        b[10..12].copy_from_slice(&64u16.to_le_bytes()); // hdr_len
        b[0x0C] = self.key.bits();
        b[0x0D] = u8::from(self.show_message);
        b[0x0E] = self.language.to_u8();
        b[0x0F] = u8::from(self.detect_held);
        b[0x10..0x14].copy_from_slice(&self.timeout_ms.to_le_bytes());
        b[0x14..0x18].copy_from_slice(&self.msg_offset.to_le_bytes());
        b[0x18..0x1C].copy_from_slice(&self.msg_len.to_le_bytes());
        b[0x1C..0x20].copy_from_slice(&self.msg_width.to_le_bytes());
        b[0x20..0x24].copy_from_slice(&self.msg_height.to_le_bytes());
        let crc = crc32c(&b[..CRC_OFFSET]);
        b[CRC_OFFSET..CRC_OFFSET + 4].copy_from_slice(&crc.to_le_bytes());
        b
    }

    /// Decode a block read from the image. Unknown version or bad CRC returns
    /// the defaults (fail-open): the boot must proceed normally.
    // spec: docs/02-components.md (fail-open), (baked settings)
    #[must_use]
    pub fn decode(bytes: &[u8]) -> Self {
        if bytes.len() != 64 || &bytes[..8] != CONFIG_MAGIC {
            return Self::default();
        }
        let version = u16::from_le_bytes([bytes[8], bytes[9]]);
        if version != CONFIG_VERSION {
            return Self::default();
        }
        let stored = u32::from_le_bytes([
            bytes[CRC_OFFSET],
            bytes[CRC_OFFSET + 1],
            bytes[CRC_OFFSET + 2],
            bytes[CRC_OFFSET + 3],
        ]);
        if crc32c(&bytes[..CRC_OFFSET]) != stored {
            return Self::default();
        }
        let key = Keys::from_bits(bytes[0x0C]);
        Self {
            key: if key.is_empty() { Keys::VOL_UP } else { key },
            timeout_ms: u32::from_le_bytes([bytes[0x10], bytes[0x11], bytes[0x12], bytes[0x13]]),
            show_message: bytes[0x0D] == 1,
            language: Lang::from_u8(bytes[0x0E]),
            detect_held: bytes[0x0F] == 1,
            msg_offset: u32::from_le_bytes([bytes[0x14], bytes[0x15], bytes[0x16], bytes[0x17]]),
            msg_len: u32::from_le_bytes([bytes[0x18], bytes[0x19], bytes[0x1A], bytes[0x1B]]),
            msg_width: u32::from_le_bytes([bytes[0x1C], bytes[0x1D], bytes[0x1E], bytes[0x1F]]),
            msg_height: u32::from_le_bytes([bytes[0x20], bytes[0x21], bytes[0x22], bytes[0x23]]),
        }
    }

    /// `true` when a baked message bitmap should be drawn this boot
    /// (docs/02-components.md: no message when the window is disabled via timeout 0).
    #[must_use]
    pub fn wants_message(&self, fb_present: bool) -> bool {
        self.show_message && fb_present && self.timeout_ms > 0 && self.msg_len > 0
    }
}

#[cfg(test)]
mod tests {
    use super::{CONFIG_VERSION, Lang, StubConfig};
    use gl_hal::Keys;

    #[test]
    fn encode_decode_roundtrip() {
        // spec: docs/02-components.md (baked window settings)
        let cfg = StubConfig {
            key: Keys::VOL_UP.union(Keys::VOL_DOWN),
            timeout_ms: 3500,
            show_message: false,
            language: Lang::En,
            detect_held: true,
            msg_offset: 0x1234,
            msg_len: 0x2000,
            msg_width: 320,
            msg_height: 64,
        };
        let block = cfg.encode();
        assert_eq!(block.len(), 64);
        assert_eq!(StubConfig::decode(&block), cfg);
    }

    #[test]
    fn defaults_match_docs_18_section4() {
        let cfg = StubConfig::default();
        assert_eq!(cfg.key, Keys::VOL_UP);
        assert_eq!(cfg.timeout_ms, 2000);
        assert!(cfg.show_message);
        assert_eq!(cfg.language, Lang::Ar);
    }

    #[test]
    fn corrupt_block_fails_open_to_defaults() {
        // spec: docs/02-components.md (any stub error passes through)
        let mut block = StubConfig {
            timeout_ms: 7777,
            ..StubConfig::default()
        }
        .encode();
        block[0x11] ^= 0xFF; // corrupt a timeout byte → CRC mismatch
        assert_eq!(StubConfig::decode(&block), StubConfig::default());
        // also: wrong size, wrong magic, wrong version
        assert_eq!(StubConfig::decode(&[]), StubConfig::default());
        let mut bad_magic = StubConfig::default().encode();
        bad_magic[0] = b'X';
        assert_eq!(StubConfig::decode(&bad_magic), StubConfig::default());
        let mut bad_ver = StubConfig::default().encode();
        bad_ver[8..10].copy_from_slice(&(CONFIG_VERSION + 1).to_le_bytes());
        assert_eq!(StubConfig::decode(&bad_ver), StubConfig::default());
    }

    #[test]
    fn empty_key_mask_falls_back_to_vol_up() {
        // A config with key=0 (no key would open GLB) is treated as corrupt
        // intent: fall back to the documented default instead of a dead UI.
        let mut block = StubConfig::default().encode();
        block[0x0C] = 0;
        // keep CRC consistent so only the key fallback is exercised
        let fixed = {
            let mut b = block;
            let crc = crate::crc32c::crc32c(&b[..0x3C]);
            b[0x3C..0x40].copy_from_slice(&crc.to_le_bytes());
            b
        };
        assert_eq!(StubConfig::decode(&fixed).key, Keys::VOL_UP);
        let _ = block;
    }

    #[test]
    fn message_only_when_window_and_bitmap_exist() {
        let cfg = StubConfig::default(); // msg_len = 0 → no draw until 
        assert!(!cfg.wants_message(true));
        let with_msg = StubConfig {
            msg_len: 100,
            ..StubConfig::default()
        };
        assert!(with_msg.wants_message(true));
        assert!(!with_msg.wants_message(false), "no framebuffer → skip draw");
        assert!(with_msg.timeout_ms > 0);
        let zero_window = StubConfig {
            timeout_ms: 0,
            ..with_msg
        };
        assert!(!zero_window.wants_message(true), "timeout 0 = no message");
    }
}
