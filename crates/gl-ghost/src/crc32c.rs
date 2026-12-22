//! CRC-32C (Castagnoli, reflected) — used by the shadow header, block-map
//! groups and GL-Link framing. Implemented in-tree: no dependency, no_std,
//! compile-time table (docs/04-development.md keeps candidate deps out until vetted).
//!
//! Slice-by-8: eight 256-entry tables (8 KiB .rodata) advance the CRC eight
//! bytes per step — the shadow header / block-map CRCs run over every
//! protected block, so the byte-at-a-time loop was the hot path.

/// Reversed CRC-32C polynomial.
const POLY: u32 = 0x82F6_3B78;

/// Initial CRC value before feeding bytes (spec: docs/01-architecture.md `crc32c` field).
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
    // tables[k][i] = CRC of byte `i` followed by k zero bytes.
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
