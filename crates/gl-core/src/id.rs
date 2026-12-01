//! Session id: UUIDv4 (agent-docs/docs/AGENTS.md §4: session ids are UUIDv4).

use crate::error::CoreError;

/// 16-byte session identifier rendered as hyphenated lowercase UUIDv4.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionId([u8; 16]);

impl SessionId {
    /// Build a UUIDv4 from 16 bytes of entropy (version/variant bits are set here).
    ///
    /// The entropy source is platform-provided (timer/host/GRM); gl-core does not
    /// invent one (INV-9/INV-6).
    pub fn from_entropy(mut bytes: [u8; 16]) -> Self {
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        Self(bytes)
    }

    /// Raw 16 bytes.
    pub const fn to_bytes(self) -> [u8; 16] {
        self.0
    }

    /// Parse a hyphenated UUIDv4 string (`8-4-4-4-12` lowercase/uppercase hex).
    pub fn parse(s: &str) -> Result<Self, CoreError> {
        let b = s.as_bytes();
        if b.len() != 36 {
            return Err(CoreError::InvalidSessionId);
        }
        for (i, &c) in b.iter().enumerate() {
            let ok = match i {
                8 | 13 | 18 | 23 => c == b'-',
                _ => c.is_ascii_hexdigit(),
            };
            if !ok {
                return Err(CoreError::InvalidSessionId);
            }
        }
        let mut bytes = [0u8; 16];
        let mut digit = 0usize;
        for &c in b {
            if c == b'-' {
                continue;
            }
            let v = hex_val(c).ok_or(CoreError::InvalidSessionId)?;
            let slot = digit / 2;
            if digit.is_multiple_of(2) {
                bytes[slot] = v << 4;
            } else {
                bytes[slot] |= v;
            }
            digit += 1;
        }
        if digit != 32 || bytes[6] & 0xf0 != 0x40 || bytes[8] & 0xc0 != 0x80 {
            return Err(CoreError::InvalidSessionId);
        }
        Ok(Self(bytes))
    }
}

fn hex_val(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

impl core::fmt::Display for SessionId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        use core::fmt::Write as _;
        const HEX: [u8; 16] = *b"0123456789abcdef";
        for (i, b) in self.0.iter().enumerate() {
            if matches!(i, 4 | 6 | 8 | 10) {
                f.write_char('-')?;
            }
            f.write_char(char::from(HEX[(b >> 4) as usize]))?;
            f.write_char(char::from(HEX[(b & 0x0f) as usize]))?;
        }
        Ok(())
    }
}
