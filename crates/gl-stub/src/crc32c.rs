//! CRC-32C (Castagnoli) for the stub config block.
//!
//! The stub depends only on `gl-hal` (docs/04-development.md), so it carries its own
//! minimal table-free CRC-32C instead of pulling `gl-link`/`gl-ghost`
//! framing code into the smallest image that runs on every boot (R-21).
//! It is the deliberate exception to the D-13 `gl_hal::Crc32c` provider
//! consolidation: the config block is a few hundred bytes, so the
//! bitwise loop costs nothing measurable and avoids linking the 8 KiB
//! slice-by-8 tables into the stub image.
//! Interop with the other crates is pinned by the standard test vector
//! below (`"123456789"` → `0xE3069283`), the same polynomial everywhere.

const POLY: u32 = 0x82F6_3B78; // reversed Castagnoli 0x1EDC6F41

/// Table-free bitwise CRC-32C — ~30 instructions, no 1 KiB table in the stub.
#[must_use]
pub fn crc32c(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let lsb = crc & 1;
            crc >>= 1;
            if lsb == 1 {
                crc ^= POLY;
            }
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::crc32c;

    #[test]
    fn standard_test_vector() {
        // spec: docs/07-gl-link-and-host-tools.md (same CRC-32C as the wire format)
        assert_eq!(crc32c(b"123456789"), 0xE306_9283);
    }

    #[test]
    fn empty_and_regression_vectors() {
        // spec: docs/07-gl-link-and-host-tools.md (same CRC-32C as the wire format)
        assert_eq!(crc32c(b""), 0x0000_0000);
        // Regression pin for this implementation (the standard vector above is
        // the interop anchor with gl-link/gl-ghost CRC-32C).
        assert_eq!(crc32c(b"hello"), 0x9A71_BB4C);
    }
}
