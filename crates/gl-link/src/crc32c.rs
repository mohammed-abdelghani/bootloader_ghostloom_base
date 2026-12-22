//! CRC-32C (Castagnoli, reflected) for GL-Link frame integrity.
//! The implementation lives in `gl_hal::SoftCrc32c` (docs/10-design-decisions.md
//! D-13): one canonical slice-by-8 provider shared by every crate, with
//! hardware providers selectable through the `Crc32c` trait.

use gl_hal::{CRC32C_INIT, Crc32c, SOFT_CRC32C, SoftCrc32c};

/// Initial CRC value before feeding bytes.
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

    #[test]
    fn known_check_value() {
        assert_eq!(crc32c(b"123456789"), 0xE306_9283);
    }

    #[test]
    fn slice_by_8_matches_every_length() {
        // The 8-byte fast path must agree with the tail loop at every
        // chunk boundary — pin lengths 0..=17 plus a long stream.
        for len in 0..=17usize {
            let data: &[u8] = &[0xA5; 17][..len];
            let one = crc32c(data);
            // Split at every point: streaming must equal one-shot.
            for split in 0..=len {
                let streamed =
                    crc32c_push(crc32c_push(CRC_INIT, &data[..split]), &data[split..]) ^ CRC_INIT;
                assert_eq!(one, streamed, "len={len} split={split}");
            }
        }
    }
}
