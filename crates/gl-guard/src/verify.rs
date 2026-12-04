//! Pre/Post Verify (docs/01-architecture.md): per-block CRC32C of every protected range,
//! recorded before the session (Pre), re-computed after (Post); the first
//! differing LBA is reported exactly (docs/09-security-model.md). Per-block baselines cost
//! 4 bytes per 512-byte block (0.8%) — exact reporting for free.

use alloc::vec;
use alloc::vec::Vec;
use gl_hal::BlockRead;

// CRC-32C (in-tree per docs/04-development.md — small, standard, fully specified).
const POLY: u32 = 0x82F6_3B78;
const CRC_INIT: u32 = 0xFFFF_FFFF;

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

fn crc32c_block(block: &[u8]) -> u32 {
    let mut crc = CRC_INIT;
    for &b in block {
        let idx = ((crc ^ b as u32) & 0xFF) as usize;
        crc = TABLE[idx] ^ (crc >> 8);
    }
    crc ^ CRC_INIT
}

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
    fn read_range<B: BlockRead>(
        backing: &mut B,
        r: &VerifyRange,
    ) -> Result<Vec<u32>, gl_hal::BlkError> {
        let mut crcs = Vec::with_capacity(r.blocks as usize);
        let mut buf = vec![0u8; 512];
        for lba in r.start_lba..r.start_lba + r.blocks {
            backing.read_blocks(lba, &mut buf)?;
            crcs.push(crc32c_block(&buf));
        }
        Ok(crcs)
    }

    /// Pre-Verify: snapshot per-block CRCs of every range.
    pub fn pre_verify<B: BlockRead>(
        backing: &mut B,
        ranges: &[VerifyRange],
    ) -> Result<VerifyPlan, gl_hal::BlkError> {
        let mut plan = VerifyPlan::default();
        for r in ranges {
            let crcs = Self::read_range(backing, r)?;
            plan.block_crcs.extend_from_slice(&crcs);
            plan.ranges.push(*r);
        }
        Ok(plan)
    }

    /// Post-Verify: re-compute and compare per block; the first differing LBA
    /// is reported exactly (docs/09-security-model.md).
    pub fn post_verify<B: BlockRead>(
        backing: &mut B,
        plan: &VerifyPlan,
    ) -> Result<VerifyOutcome, gl_hal::BlkError> {
        let mut base = 0usize;
        for (idx, r) in plan.ranges.iter().enumerate() {
            let crcs = Self::read_range(backing, r)?;
            for (i, crc) in crcs.iter().enumerate() {
                let pre = plan
                    .block_crcs
                    .get(base + i)
                    .ok_or(gl_hal::BlkError::BadBuffer)?;
                if *crc != *pre {
                    return Ok(VerifyOutcome::Tampered {
                        range: idx,
                        first_bad_lba: r.start_lba + i as u64,
                    });
                }
            }
            base += crcs.len();
        }
        Ok(VerifyOutcome::Clean)
    }
}
