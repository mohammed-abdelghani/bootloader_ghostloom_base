//! ARM generic timer (system counter) — T0 read-only access, no MMIO, no
//! configuration (the counter runs from the previous stage).
//! The register read is aarch64-only; host builds get a monotonic-fake timer
//! so tests compile (timing values on host are not meaningful).

use gl_hal::Timer;

/// AArch64 generic timer reading `CNTVCT_EL0` (virtual counter).
/// Frequency comes from `CNTFRQ_EL0` (read-only).
#[cfg(target_arch = "aarch64")]
pub struct GenericTimer {
    freq_hz: u64,
}

#[cfg(target_arch = "aarch64")]
impl GenericTimer {
    pub fn new() -> Self {
        let freq: u64;
        // SAFETY: CNTFRQ_EL0 is a read-only system register (T0); no state
        // is modified and no MMIO is touched.
        unsafe { core::arch::asm!("mrs {}, cntfrq_el0", out(reg) freq) };
        Self {
            freq_hz: if freq == 0 { 1 } else { freq },
        }
    }

    fn ticks(&self) -> u64 {
        let t: u64;
        // SAFETY: CNTVCT_EL0 is a read-only system counter (T0).
        unsafe { core::arch::asm!("mrs {}, cntvct_el0", out(reg) t) };
        t
    }
}

#[cfg(target_arch = "aarch64")]
impl Default for GenericTimer {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(target_arch = "aarch64")]
impl Timer for GenericTimer {
    // spec: docs/02-components.md (Timer::now_us)
    fn now_us(&self) -> u64 {
        let t = self.ticks();
        ((t as u128 * 1_000_000) / self.freq_hz.max(1) as u128) as u64
    }

    fn delay_us(&self, us: u32) {
        let target = self.now_us().saturating_add(us as u64);
        while self.now_us() < target {
            core::hint::spin_loop();
        }
    }
}

/// Host-build fallback: a fake monotonic counter (never wraps in practice).
/// Timing values on host builds are placeholders for compilation only.
#[cfg(not(target_arch = "aarch64"))]
pub struct GenericTimer;

#[cfg(not(target_arch = "aarch64"))]
impl GenericTimer {
    pub fn new() -> Self {
        Self
    }
}

#[cfg(not(target_arch = "aarch64"))]
impl Default for GenericTimer {
    fn default() -> Self {
        Self
    }
}

#[cfg(not(target_arch = "aarch64"))]
impl Timer for GenericTimer {
    fn now_us(&self) -> u64 {
        0
    }

    fn delay_us(&self, _us: u32) {}
}
