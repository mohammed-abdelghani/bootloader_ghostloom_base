//! Pre/Post Verify (docs/01-architecture.md): per-block CRC32C of every protected range,
//! recorded before the session (Pre), re-computed after (Post); the first
//! differing LBA is reported exactly (docs/09-security-model.md). Per-block baselines cost
//! 4 bytes per 512-byte block (0.8%) — exact reporting for free.

use alloc::vec::Vec;
use gl_hal::{BlkError, BlockRead};

// CRC-32C (in-tree per docs/04-development.md — small, standard, fully specified).
// Slice-by-8: the verify path CRCs every protected 512-byte block, so the
// byte-at-a-time loop was the hot path.
const POLY: u32 = 0x82F6_3B78;
const CRC_INIT: u32 = 0xFFFF_FFFF;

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

fn crc32c_block(block: &[u8]) -> u32 {
    let mut crc = CRC_INIT;
    let (chunks, rem) = block.as_chunks::<8>();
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
    crc ^ CRC_INIT
}

const BLOCK: usize = 512;
/// Blocks per `BlockRead` call: 8 × 512 B = 4 KiB — one device round-trip
/// covers eight CRCs, cutting per-call overhead on polled drivers (SDHCI)
/// without a large stack buffer.
const CHUNK_BLOCKS: usize = 8;
const CHUNK: usize = BLOCK * CHUNK_BLOCKS;

/// One protected range: `[start_lba, start_lba + blocks)` in 512-byte blocks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VerifyRange {
    pub start_lba: u64,
    pub blocks: u64,
}

impl VerifyRange {
    pub const fn new(start_lba: u64, blocks: u64) -> Self {
        Self { start_lba, blocks }
    }
}

/// The Pre-Verify snapshot: one CRC32C per block, per range.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VerifyPlan {
    pub ranges: Vec<VerifyRange>,
    /// Flat per-block CRCs, ranges concatenated in plan order.
    pub block_crcs: Vec<u32>,
}

/// Post-Verify outcome (docs/09-security-model.md).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerifyOutcome {
    /// Every block matches its Pre-Verify CRC.
    Clean,
    /// Range index + first differing LBA.
    Tampered { range: usize, first_bad_lba: u64 },
}

/// G0 verifier over a `BlockRead` backing (read-only by type).
pub struct Verifier;

impl Verifier {
    /// CRC every block of `r`, appending to `out` (Pre-Verify half —
    /// chunked reads, no per-range temporary).
    fn crc_range<B: BlockRead>(
        backing: &mut B,
        r: &VerifyRange,
        out: &mut Vec<u32>,
    ) -> Result<(), BlkError> {
        let mut buf = [0u8; CHUNK];
        let end = r.start_lba + r.blocks;
        let mut lba = r.start_lba;
        while lba < end {
            let n = ((end - lba) as usize).min(CHUNK_BLOCKS);
            backing.read_blocks(lba, &mut buf[..n * BLOCK])?;
            for block in buf[..n * BLOCK].as_chunks::<BLOCK>().0 {
                out.push(crc32c_block(block));
            }
            lba += n as u64;
        }
        Ok(())
    }

    /// Re-read `r` and compare each block CRC against `expected`
    /// (Post-Verify half — streaming, early exit on the first mismatch,
    /// no allocation). Returns the first differing block index.
    fn check_range<B: BlockRead>(
        backing: &mut B,
        r: &VerifyRange,
        expected: &[u32],
    ) -> Result<Option<usize>, BlkError> {
        if expected.len() < r.blocks as usize {
            return Err(BlkError::BadBuffer);
        }
        let mut buf = [0u8; CHUNK];
        let end = r.start_lba + r.blocks;
        let mut lba = r.start_lba;
        while lba < end {
            let n = ((end - lba) as usize).min(CHUNK_BLOCKS);
            backing.read_blocks(lba, &mut buf[..n * BLOCK])?;
            for (i, block) in buf[..n * BLOCK].as_chunks::<BLOCK>().0.iter().enumerate() {
                let idx = (lba - r.start_lba) as usize + i;
                if crc32c_block(block) != expected[idx] {
                    return Ok(Some(idx));
                }
            }
            lba += n as u64;
        }
        Ok(None)
    }

    /// Pre-Verify: snapshot per-block CRCs of every range.
    pub fn pre_verify<B: BlockRead>(
        backing: &mut B,
        ranges: &[VerifyRange],
    ) -> Result<VerifyPlan, BlkError> {
        let mut plan = VerifyPlan::default();
        for r in ranges {
            Self::crc_range(backing, r, &mut plan.block_crcs)?;
            plan.ranges.push(*r);
        }
        Ok(plan)
    }

    /// Post-Verify: re-compute and compare per block; the first differing LBA
    /// is reported exactly (docs/09-security-model.md). Streaming compare —
    /// exits at the first bad block without materializing a second plan.
    pub fn post_verify<B: BlockRead>(
        backing: &mut B,
        plan: &VerifyPlan,
    ) -> Result<VerifyOutcome, BlkError> {
        let mut base = 0usize;
        for (idx, r) in plan.ranges.iter().enumerate() {
            let want = plan
                .block_crcs
                .get(base..base + r.blocks as usize)
                .ok_or(BlkError::BadBuffer)?;
            if let Some(bad) = Self::check_range(backing, r, want)? {
                return Ok(VerifyOutcome::Tampered {
                    range: idx,
                    first_bad_lba: r.start_lba + bad as u64,
                });
            }
            base += r.blocks as usize;
        }
        Ok(VerifyOutcome::Clean)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    /// spec: docs/09-security-model.md (Post Verify reports TAMPERED with
    // the first differing LBA; Clean when every block matches)
    struct FakeBlk {
        data: Vec<u8>,
        reads: usize,
    }

    impl FakeBlk {
        fn new(blocks: u64) -> Self {
            let mut data = vec![0u8; (blocks as usize) * BLOCK];
            for (i, b) in data.iter_mut().enumerate() {
                *b = (i % 251) as u8;
            }
            Self { data, reads: 0 }
        }
        fn corrupt(&mut self, lba: u64) {
            let off = (lba * BLOCK as u64) as usize;
            self.data[off] ^= 0xFF;
        }
    }

    impl BlockRead for FakeBlk {
        fn block_size(&self) -> u32 {
            BLOCK as u32
        }
        fn num_blocks(&self) -> u64 {
            (self.data.len() / BLOCK) as u64
        }
        fn read_blocks(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), BlkError> {
            self.reads += 1;
            let off = (lba * BLOCK as u64) as usize;
            buf.copy_from_slice(&self.data[off..off + buf.len()]);
            Ok(())
        }
    }

    #[test]
    fn crc32c_block_known_vector() {
        // spec: docs/07-gl-link-and-host-tools.md (same CRC-32C polynomial
        // as the wire format — "123456789" is the standard check value)
        let mut block = [0u8; BLOCK];
        block[..9].copy_from_slice(b"123456789");
        assert_eq!(crc32c_block(&block[..9]), 0xE306_9283);
    }

    #[test]
    fn verify_clean_then_tampered_reports_first_bad_lba() {
        // spec: docs/09-security-model.md (first differing LBA is exact)
        let mut blk = FakeBlk::new(20);
        let ranges = [VerifyRange::new(0, 20)];
        let plan = Verifier::pre_verify(&mut blk, &ranges).unwrap();
        assert_eq!(plan.block_crcs.len(), 20);
        assert_eq!(
            Verifier::post_verify(&mut blk, &plan).unwrap(),
            VerifyOutcome::Clean
        );
        blk.corrupt(7);
        assert_eq!(
            Verifier::post_verify(&mut blk, &plan).unwrap(),
            VerifyOutcome::Tampered {
                range: 0,
                first_bad_lba: 7
            }
        );
    }

    #[test]
    fn verify_reads_in_chunks() {
        // 20 blocks → ceil(20/8) = 3 read calls per pass, not 20.
        let mut blk = FakeBlk::new(20);
        let ranges = [VerifyRange::new(0, 20)];
        let _ = Verifier::pre_verify(&mut blk, &ranges).unwrap();
        assert_eq!(blk.reads, 3, "chunked reads, not per-block");
    }

    #[test]
    fn verify_multi_range_offsets_baseline() {
        // spec: docs/09-security-model.md (per-range baselines concatenate
        // in plan order; tamper in range 1 reports its own LBA)
        let mut blk = FakeBlk::new(30);
        let ranges = [VerifyRange::new(0, 10), VerifyRange::new(10, 20)];
        let plan = Verifier::pre_verify(&mut blk, &ranges).unwrap();
        assert_eq!(plan.block_crcs.len(), 30);
        blk.corrupt(25);
        assert_eq!(
            Verifier::post_verify(&mut blk, &plan).unwrap(),
            VerifyOutcome::Tampered {
                range: 1,
                first_bad_lba: 25
            }
        );
    }
}
