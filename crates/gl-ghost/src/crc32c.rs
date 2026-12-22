//! CRC-32C (Castagnoli, reflected) — used by the shadow header, block-map
//! groups and GL-Link framing. The implementation lives in
//! `gl_hal::SoftCrc32c` (docs/10-design-decisions.md D-13): one canonical
//! slice-by-8 provider shared by every crate, with hardware providers
//! selectable through the `Crc32c` trait.

use gl_hal::{CRC32C_INIT, Crc32c, SOFT_CRC32C, SoftCrc32c};

/// Initial CRC value before feeding bytes (spec: docs/01-architecture.md `crc32c` field).
pub const CRC_INIT: u32 = CRC32C_INIT;

/// Push bytes into a running (raw, un-finalized) CRC-32C.
pub fn crc32c_push(crc: u32, data: &[u8]) -> u32 {
    SoftCrc32c::push(crc, data)
}

/// One-shot CRC-32C over `data` (init + finalize).
pub fn crc32c(data: &[u8]) -> u32 {
    SOFT_CRC32C.crc32c(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    /// Standard CRC-32C check value for the ASCII string "123456789".
    #[test]
    fn known_check_value() {
        assert_eq!(crc32c(b"123456789"), 0xE306_9283);
    }

    #[test]
    fn empty_input() {
        assert_eq!(crc32c(b""), 0x0000_0000);
    }

    #[test]
    fn streaming_matches_one_shot() {
        let data = b"ghostloom shadow store header";
        let split = data.len() / 2;
        let one = crc32c(data);
        let streamed =
            crc32c_push(crc32c_push(CRC_INIT, &data[..split]), &data[split..]) ^ CRC_INIT;
        assert_eq!(one, streamed);
    }

    #[test]
    fn slice_by_8_matches_every_length() {
        // spec: docs/01-architecture.md (`crc32c` field — same polynomial
        // everywhere; the 8-byte path must agree at every chunk boundary)
        for len in 0..=17usize {
            let data: Vec<u8> = (0..len).map(|i| (i * 37 + 11) as u8).collect();
            let one = crc32c(&data);
            for split in 0..=len {
                let streamed =
                    crc32c_push(crc32c_push(CRC_INIT, &data[..split]), &data[split..]) ^ CRC_INIT;
                assert_eq!(one, streamed, "len={len} split={split}");
            }
        }
    }
}
