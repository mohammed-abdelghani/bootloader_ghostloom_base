//! CRC-32C provider abstraction (docs/10-design-decisions.md D-13).
//!
//! CRC-32C (Castagnoli, reflected, init/xorout [`CRC32C_INIT`]) protects the
//! GL-Link wire format, the `.glp`/`.ghost` integrity trailers, the black box,
//! and the G0 verify path. One trait lets firmware select a hardware
//! implementation (e.g. AArch64 `crc32cx` in `gl-drivers`) while
//! [`SoftCrc32c`] remains the portable slice-by-8 reference — the same
//! algorithm the in-tree copies implemented before this trait existed.

/// Initial/xorout value of the reflected CRC-32C used across the project
/// (GL-Link frames, `.glp`, `.ghost` headers, black box, G0 verify).
pub const CRC32C_INIT: u32 = 0xFFFF_FFFF;

/// CRC-32C provider. Object-safe so callers can hold `&dyn Crc32c`.
pub trait Crc32c {
    /// One-shot CRC-32C over `data` — bit-identical to the GL-Link frame CRC
    /// (`"123456789"` → `0xE306_9283`).
    fn crc32c(&self, data: &[u8]) -> u32;
}

/// Reversed CRC-32C polynomial.
const POLY: u32 = 0x82F6_3B78;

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

/// Portable slice-by-8 CRC-32C — the reference implementation. Eight
/// 256-entry tables (8 KiB .rodata) advance the CRC eight bytes per step.
pub struct SoftCrc32c;

/// Shared instance for `&'static dyn Crc32c` providers.
pub const SOFT_CRC32C: SoftCrc32c = SoftCrc32c;

impl SoftCrc32c {
    /// Push bytes into a running (raw, un-finalized) CRC-32C state.
    pub fn push(crc: u32, data: &[u8]) -> u32 {
        let mut crc = crc;
        let (chunks, rem) = data.as_chunks::<8>();
        for c in chunks {
            // Window: crc's four bytes XOR the first four data bytes, then
            // the last four — LSB-first matches the reflected bit order.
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
}

impl Crc32c for SoftCrc32c {
    fn crc32c(&self, data: &[u8]) -> u32 {
        Self::push(CRC32C_INIT, data) ^ CRC32C_INIT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_check_value() {
        // spec: docs/07-gl-link-and-host-tools.md (GL-Link frame CRC32C)
        assert_eq!(SoftCrc32c.crc32c(b"123456789"), 0xE306_9283);
    }

    #[test]
    fn slice_by_8_matches_every_length() {
        for len in 0..=17usize {
            let data: &[u8] = &[0xA5; 17][..len];
            let one = SoftCrc32c.crc32c(data);
            for split in 0..=len {
                let streamed = SoftCrc32c::push(
                    SoftCrc32c::push(CRC32C_INIT, &data[..split]),
                    &data[split..],
                ) ^ CRC32C_INIT;
                assert_eq!(one, streamed, "len={len} split={split}");
            }
        }
    }
}
