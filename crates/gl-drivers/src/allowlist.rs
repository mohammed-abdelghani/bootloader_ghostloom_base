//! The hardware-touch allowlist (docs/09-security-model.md): ranges of T1/T2 peripherals the
//! profile permits GhostLoom to own. Out-of-range access is a safe panic.
//! Storage is inline (Copy) so drivers can exist before the heap is up (S2).

/// One allowed range from `hw_touch_allowlist` (base, size).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AllowedRange {
    pub base: u64,
    pub size: u64,
}

impl AllowedRange {
    pub const fn contains(&self, addr: u64, width: usize) -> bool {
        addr >= self.base
            && addr.saturating_add(width as u64) <= self.base.saturating_add(self.size)
    }
}

/// Allowlist over up to eight inline ranges (no allocation: usable pre-heap).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Allowlist {
    slots: [Option<AllowedRange>; 8],
}

impl Allowlist {
    /// Empty allowlist: no MMIO access is permitted (headless boots).
    pub const fn empty() -> Self {
        Self { slots: [None; 8] }
    }

    /// Build from a slice (profile `hw_touch_allowlist` + console range).
    /// Extra ranges beyond the inline capacity are dropped — an dropped
    /// range fails *safe* (the access panics), never open.
    pub fn from_ranges(ranges: &[AllowedRange]) -> Self {
        let mut slots = [None; 8];
        for (slot, r) in slots.iter_mut().zip(ranges.iter()) {
            *slot = Some(*r);
        }
        Self { slots }
    }

    /// One allowed range (console-only boots).
    pub const fn single(r: AllowedRange) -> Self {
        Self {
            slots: [Some(r), None, None, None, None, None, None, None],
        }
    }

    /// Two ranges (console + one device, e.g. the QEMU board).
    pub const fn two(r1: AllowedRange, r2: AllowedRange) -> Self {
        Self {
            slots: [Some(r1), Some(r2), None, None, None, None, None, None],
        }
    }

    /// Check one access; `Err` means the access must not happen (the mmio
    /// helpers panic on Err — fail safe).
    pub fn check(&self, addr: u64, width: usize) -> Result<(), MmioViolation> {
        if self.slots.iter().flatten().any(|r| r.contains(addr, width)) {
            Ok(())
        } else {
            Err(MmioViolation { addr, width })
        }
    }

    /// Iterate the allowed ranges (for diagnostics/dry-run).
    pub fn ranges(&self) -> impl Iterator<Item = &AllowedRange> {
        self.slots.iter().flatten()
    }
}

/// An allowlist violation — always fatal (docs/09-security-model.md rule 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MmioViolation {
    pub addr: u64,
    pub width: usize,
}
