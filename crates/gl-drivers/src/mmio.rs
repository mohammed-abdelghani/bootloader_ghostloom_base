//! Allowlist-checked volatile MMIO access (docs/09-security-model.md). Every driver register
//! touch goes through these helpers; a violation logs and panics —
//! there is no "continue anyway" path.

use crate::allowlist::{Allowlist, MmioViolation};
use core::ptr::{read_volatile, write_volatile};

/// Panic message context is captured here so the panic handler logs it.
fn on_violation(v: MmioViolation) -> ! {
    // Safe panic: the Black Box/console logging happens in the panic handler;
    // here we only carry the violation facts (fail safe, never proceed).
    panic!(
        "MMIO allowlist violation at 0x{:x} width {} — hardware touch policy",
        v.addr, v.width
    );
}

/// Volatile u32 read through the allowlist.
// SAFETY: caller guarantees `addr` points at a memory-mapped register of the
// device that owns this Allowlist entry; the allowlist check enforces the
// hardware-touch policy before the volatile read executes.
/// # Safety
///
/// Caller must hold the device's allowlist for `addr` (see [`crate::allowlist`]).
pub unsafe fn read_u32(addr: u64, allow: &Allowlist) -> u32 {
    // SAFETY: `addr` is a valid MMIO register per the caller's `# Safety`
    // contract; the allowlist check below enforces the touch policy before
    // the volatile access executes.
    unsafe {
        if let Err(v) = allow.check(addr, 4) {
            on_violation(v);
        }
        read_volatile(addr as *const u32)
    }
}

/// Volatile u32 write through the allowlist.
// SAFETY: caller guarantees `addr` points at a memory-mapped register of the
// device that owns this Allowlist entry; the allowlist check enforces the
// hardware-touch policy before the volatile write executes.
/// # Safety
///
/// Caller must hold the device's allowlist for `addr` (see [`crate::allowlist`]).
pub unsafe fn write_u32(addr: u64, value: u32, allow: &Allowlist) {
    // SAFETY: `addr` is a valid MMIO register per the caller's `# Safety`
    // contract; the allowlist check below enforces the touch policy before
    // the volatile access executes.
    unsafe {
        if let Err(v) = allow.check(addr, 4) {
            on_violation(v);
        }
        write_volatile(addr as *mut u32, value);
    }
}

/// Volatile u8 read — byte-wide registers (e.g. NS16550: its registers are
/// one byte each; a 32-bit access at offset 5 is unaligned and faults on
/// RISC-V, and reads neighbouring registers on real hardware).
// SAFETY: see read_u32; the allowlist check enforces the touch policy.
/// # Safety
///
/// Caller must hold the device's allowlist for `addr` (see [`crate::allowlist`]).
pub unsafe fn read_u8(addr: u64, allow: &Allowlist) -> u8 {
    // SAFETY: `addr` is a valid MMIO register per the caller's `# Safety`
    // contract; the allowlist check below enforces the touch policy before
    // the volatile access executes.
    unsafe {
        if let Err(v) = allow.check(addr, 1) {
            on_violation(v);
        }
        read_volatile(addr as *const u8)
    }
}

/// Volatile u8 write — see [`read_u8`].
// SAFETY: see read_u32; the allowlist check enforces the touch policy.
/// # Safety
///
/// Caller must hold the device's allowlist for `addr` (see [`crate::allowlist`]).
pub unsafe fn write_u8(addr: u64, value: u8, allow: &Allowlist) {
    // SAFETY: `addr` is a valid MMIO register per the caller's `# Safety`
    // contract; the allowlist check below enforces the touch policy before
    // the volatile access executes.
    unsafe {
        if let Err(v) = allow.check(addr, 1) {
            on_violation(v);
        }
        write_volatile(addr as *mut u8, value);
    }
}

/// Volatile u64 read (64-bit registers, e.g. virtio queue addresses).
// SAFETY: see read_u32; the same allowlist rule applies (width 8).
/// # Safety
///
/// Caller must hold the device's allowlist for `addr` (see [`crate::allowlist`]).
pub unsafe fn read_u64(addr: u64, allow: &Allowlist) -> u64 {
    // SAFETY: `addr` is a valid MMIO register per the caller's `# Safety`
    // contract; the allowlist check below enforces the touch policy before
    // the volatile access executes.
    unsafe {
        if let Err(v) = allow.check(addr, 8) {
            on_violation(v);
        }
        read_volatile(addr as *const u64)
    }
}

/// Volatile u64 write.
// SAFETY: see write_u32; the same allowlist rule applies (width 8).
/// # Safety
///
/// Caller must hold the device's allowlist for `addr` (see [`crate::allowlist`]).
pub unsafe fn write_u64(addr: u64, value: u64, allow: &Allowlist) {
    // SAFETY: `addr` is a valid MMIO register per the caller's `# Safety`
    // contract; the allowlist check below enforces the touch policy before
    // the volatile access executes.
    unsafe {
        if let Err(v) = allow.check(addr, 8) {
            on_violation(v);
        }
        write_volatile(addr as *mut u64, value);
    }
}
