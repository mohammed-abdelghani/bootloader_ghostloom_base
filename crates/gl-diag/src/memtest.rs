//! Fast memory test (F-085, docs/09 §10): walking-bits and pattern sweeps on
//! the heap region ONLY (never guest memory after reservation — R2 scope).
//! Runs in kmain before the allocator is installed; a failure is fatal for
//! boot (fail-safe, INV-5) and lands in the Black Box.
//!
//! spec: 09-diag §10 + 08-hal §6 R2

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemTestError {
    /// Cell failed the walking-bits pass (offset in bytes).
    WalkingBits(usize),
    /// Cell failed the pattern sweep (offset in bytes).
    PatternSweep(usize),
}

/// Test `region` (a scratch area to become the heap): every cell must hold
/// and read back walking single-bit patterns, then the AA/55 pattern pairs.
/// The region is restored to zeros on success.
pub fn test_region(region: &mut [u8]) -> Result<(), MemTestError> {
    if region.len() < 8 {
        return Ok(()); // nothing meaningful to test
    }
    walking_bits(region)?;
    pattern_sweep(region)?;
    region.fill(0);
    Ok(())
}

/// Pass 1: for each byte offset, try 0x01, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40, 0x80.
fn walking_bits(region: &mut [u8]) -> Result<(), MemTestError> {
    for bit in 0..8u8 {
        let pattern = 1u8 << bit;
        for b in region.iter_mut() {
            *b = pattern;
        }
        // fence-equivalent: a full pass over the region is the barrier here
        for (i, b) in region.iter().enumerate() {
            if *b != pattern {
                return Err(MemTestError::WalkingBits(i));
            }
        }
    }
    Ok(())
}

/// Pass 2: alternating AA/55 word patterns (bus-line coverage).
fn pattern_sweep(region: &mut [u8]) -> Result<(), MemTestError> {
    for phase in [0u8, 1] {
        for (i, chunk) in region.chunks_mut(2).enumerate() {
            for (j, b) in chunk.iter_mut().enumerate() {
                *b = if (i + j + phase as usize).is_multiple_of(2) {
                    0xAA
                } else {
                    0x55
                };
            }
        }
        for (i, chunk) in region.chunks(2).enumerate() {
            for (j, b) in chunk.iter().enumerate() {
                let expected_b = if (i + j + phase as usize).is_multiple_of(2) {
                    0xAA
                } else {
                    0x55
                };
                if *b != expected_b {
                    return Err(MemTestError::PatternSweep(i * 2 + j));
                }
            }
        }
    }
    Ok(())
}
