//! CRC-32C (Castagnoli, reflected) — used by the shadow header, block-map
//! groups and GL-Link framing. Implemented in-tree: no dependency, no_std,
//! compile-time table (docs/04-development.md keeps candidate deps out until vetted).

/// Reversed CRC-32C polynomial.
const POLY: u32 = 0x82F6_3B78;

/// Initial CRC value before feeding bytes (spec: docs/01-architecture.md `crc32c` field).
pub const CRC_INIT: u32 = 0xFFFF_FFFF;

const fn build_table() -> [u32; 256] {
    let mut table = [0u32; 256];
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
        table[i] = crc;
        i += 1;
    }
    table
}

static TABLE: [u32; 256] = build_table();

/// Push bytes into a running (raw, un-finalized) CRC-32C.
pub fn crc32c_push(crc: u32, data: &[u8]) -> u32 {
    let mut crc = crc;
    for &b in data {
        let idx = ((crc ^ b as u32) & 0xFF) as usize;
        crc = TABLE[idx] ^ (crc >> 8);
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
}
