//! Chaos nucleus (docs/01-architecture.md): deterministic fault injection at the
//! *served-data* boundary only. Corruption flips bytes in the copied buffer
//! (host memory) — the backing device is never written and never modified
//!. Full session-level chaos (torn writes, power-cut simulation)
//! lands in phase 3 on top of this nucleus.

use gl_hal::{BlkError, BlockRead};

/// Deterministic chaos plan. Every knob is deterministic: same plan + same
/// op sequence → same behavior (reproducible sessions, docs/01-architecture.md).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ChaosConfig {
    /// Fail every Nth read (1 = fail all; None = disabled).
    pub fail_read_every: Option<u64>,
    /// Fail reads whose LBA lies in `[a, b]` (inclusive).
    pub fail_reads_between: Option<(u64, u64)>,
    /// Flip one bit per served page (in the served copy only) at byte
    /// `(lba * page + flip_bits) % page`, bit 0x40.
    pub flip_bits: Option<u64>,
    /// Busy-spin N iterations per read — simulated latency for timeline tests.
    pub spin_per_read: u32,
}

/// Wrapper injecting faults into a `BlockRead` stream.
pub struct FaultyBlockRead<B: BlockRead> {
    inner: B,
    cfg: ChaosConfig,
    read_counter: u64,
}

impl<B: BlockRead> FaultyBlockRead<B> {
    pub fn new(inner: B, cfg: ChaosConfig) -> Self {
        Self {
            inner,
            cfg,
            read_counter: 0,
        }
    }

    pub fn inner(&self) -> &B {
        &self.inner
    }

    pub fn config(&self) -> &ChaosConfig {
        &self.cfg
    }
}

impl<B: BlockRead> BlockRead for FaultyBlockRead<B> {
    fn block_size(&self) -> u32 {
        self.inner.block_size()
    }

    fn num_blocks(&self) -> u64 {
        self.inner.num_blocks()
    }

    fn read_blocks(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), BlkError> {
        self.read_counter += 1;
        // simulated latency (bounded spin — never an unbounded wait, style)
        for _ in 0..self.cfg.spin_per_read {
            core::hint::spin_loop();
        }
        // planned range failures
        if let Some((a, b)) = self.cfg.fail_reads_between
            && lba >= a
            && lba <= b
        {
            return Err(BlkError::Io);
        }
        // periodic failures
        if let Some(n) = self.cfg.fail_read_every
            && n > 0
            && self.read_counter.is_multiple_of(n)
        {
            return Err(BlkError::Io);
        }
        self.inner.read_blocks(lba, buf)?;
        // bit flips apply to the served copy only (docs/01-architecture.md: داخل الذاكرة فقط)
        if let Some(off) = self.cfg.flip_bits {
            let bs = self.inner.block_size() as u64;
            if bs > 0 {
                let idx = ((lba * bs + off) % buf.len() as u64) as usize;
                buf[idx] ^= 0x40;
            }
        }
        Ok(())
    }
}
