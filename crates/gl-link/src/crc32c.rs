//! CRC-32C (Castagnoli, reflected) for GL-Link frame integrity.
//! Duplicated from gl-ghost by design: logic crates may not depend on each
//! other (docs/04-development.md) and the algorithm is small and fully specified.
//!
//! Slice-by-8: eight 256-entry tables (8 KiB .rodata) advance the CRC eight
//! bytes per step — ~5-8x the byte-at-a-time loop on the verify path
//! (docs/01-architecture.md Pre/Post Verify reads every protected block).

/// Reversed CRC-32C polynomial.
const POLY: u32 = 0x82F6_3B78;

/// Initial CRC value before feeding bytes.
pub const CRC_INIT: u32 = 0xFFFF_FFFF;

const fn build_tables() -> [[u32; 256]; 8] {
    let mut tables = [[0u32; 256]; 8];
    let mut i = 0usize;
    while i < 256 {
        let mut crc = i as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ POLY
            } else {
                crc >> 1
            };
            bit += 1;
        }
        tables[0][i] = crc;
        i += 1;
    }
    // tables[k][i] = CRC of byte `i` followed by k zero bytes: each level is
    // the previous table advanced one more byte-step.
    let mut k = 1usize;
    while k < 8 {
        let mut i = 0usize;
        while i < 256 {
            let prev = tables[k - 1][i];
            tables[k][i] = (prev >> 8) ^ tables[0][(prev & 0xFF) as usize];
            i += 1;
        }
        k += 1;
    }
    tables
}

static TABLES: [[u32; 256]; 8] = build_tables();

/// Push bytes into a running (raw, un-finalized) CRC-32C.
pub fn crc32c_push(crc: u32, data: &[u8]) -> u32 {
    let mut crc = crc;
    let (chunks, rem) = data.as_chunks::<8>();
    for c in chunks {
        // Window: crc's four bytes XOR the first four data bytes, then the
        // last four data bytes — LSB-first matches the reflected bit order.
        let y = (crc as u64) ^ u64::from_le_bytes(*c);
        crc = TABLES[7][(y & 0xFF) as usize]
            ^ TABLES[6][((y >> 8) & 0xFF) as usize]
            ^ TABLES[5][((y >> 16) & 0xFF) as usize]
            ^ TABLES[4][((y >> 24) & 0xFF) as usize]
            ^ TABLES[3][((y >> 32) & 0xFF) as usize]
            ^ TABLES[2][((y >> 40) & 0xFF) as usize]
            ^ TABLES[1][((y >> 48) & 0xFF) as usize]
            ^ TABLES[0][(y >> 56) as usize];
    }
    for &b in rem {
        crc = TABLES[0][((crc ^ b as u32) & 0xFF) as usize] ^ (crc >> 8);
    }
    crc
}

/// One-shot CRC-32C over `data` (init + finalize).
pub fn crc32c(data: &[u8]) -> u32 {
    crc32c_push(CRC_INIT, data) ^ CRC_INIT
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    #[test]
    fn known_check_value() {
        assert_eq!(crc32c(b"123456789"), 0xE306_9283);
    }

    #[test]
    fn slice_by_8_matches_every_length() {
        // The 8-byte fast path must agree with the tail loop at every
        // chunk boundary — pin lengths 0..=17 plus a long stream.
        for len in 0..=17usize {
            let data: Vec<u8> = (0..len).map(|i| (i * 37 + 11) as u8).collect();
            let one = crc32c(&data);
            // Split at every point: streaming must equal one-shot.
            for split in 0..=len {
                let streamed =
                    crc32c_push(crc32c_push(CRC_INIT, &data[..split]), &data[split..]) ^ CRC_INIT;
                assert_eq!(one, streamed, "len={len} split={split}");
            }
        }
        let long: Vec<u8> = (0..4096u32).map(|i| (i % 251) as u8).collect();
        assert_eq!(crc32c(&long), crc32c_push(CRC_INIT, &long) ^ CRC_INIT);
    }
}
