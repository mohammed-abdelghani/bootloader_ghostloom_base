//! Handoff primitives (docs/04 §4): linker symbols, safe halt, and the
//! kernel-jump plan. The cache-clean + jump sequence is validated on QEMU
//! with the stub work (P0-17, PT-8) before being trusted on hardware.

use gl_profile::El;

/// Addresses from the board's linker script (never hard-coded, INV-6).
#[derive(Debug, Clone, Copy)]
pub struct LinkerSymbols {
    pub bss_start: u64,
    pub bss_end: u64,
    pub stack_top: u64,
    pub payload_start: u64,
    pub payload_end: u64,
}

/// Fail-safe termination: mask interrupts and spin on WFE forever.
// spec: 06-guard §8 (panic = Black Box + safe halt) + 04-boot §7
#[cfg(target_arch = "aarch64")]
pub fn safe_halt() -> ! {
    loop {
        // SAFETY: daifset + wfe is the documented safe-halt sequence; no
        // state is modified and execution never returns.
        unsafe {
            core::arch::asm!("msr daifset, #0xf", "wfe");
        }
    }
}

/// Host-check fallback (never runs): spin forever like the device path.
#[cfg(not(target_arch = "aarch64"))]
pub fn safe_halt() -> ! {
    loop {
        core::hint::spin_loop();
    }
}

/// What S7 must set up before jumping to the kernel (docs/04 §4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HandoffPlan {
    /// Kernel placement: 2 MiB-aligned base + text_offset (docs/04 §4.1).
    pub kernel_addr: u64,
    pub dtb_addr: u64,
    pub initrd_start: u64,
    pub initrd_end: u64,
    /// EL the kernel is entered at (profile `handoff.el_for_guest`).
    pub enter_el: El,
}

impl HandoffPlan {
    pub fn enter_el_name(&self) -> &'static str {
        self.enter_el.as_str()
    }
}
