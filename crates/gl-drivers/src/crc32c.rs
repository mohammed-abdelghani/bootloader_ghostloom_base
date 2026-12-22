//! AArch64 hardware CRC-32C provider (docs/10-design-decisions.md D-13):
//! the `crc32c*` instructions (FEAT_CRC32, mandatory from Armv8.1) replace
//! the slice-by-8 table walk on the verify path — one instruction per
//! 8-byte chunk.
//!
//! gl-drivers is one of the crates allowed `asm!`/`unsafe` (INV-7); the
//! instruction requires FEAT_CRC32, so callers must gate on
//! [`ArmCrc32c::supported`] or use [`platform_crc32c`], which falls back to
//! [`gl_hal::SoftCrc32c`] when the feature is absent (Armv8.0 parts where
//! CRC32 is optional, e.g. some Cortex-A53/A57 revisions).

#[cfg(all(target_arch = "aarch64", target_endian = "little"))]
use gl_hal::CRC32C_INIT;
use gl_hal::{Crc32c, SOFT_CRC32C};

/// Hardware CRC-32C via `crc32cx`/`crc32cw`/`crc32ch`/`crc32cb`.
///
/// Only construct after [`ArmCrc32c::supported`] returns true — the
/// instructions are UNDEFINED on parts without FEAT_CRC32.
#[cfg(all(target_arch = "aarch64", target_endian = "little"))]
pub struct ArmCrc32c;

#[cfg(all(target_arch = "aarch64", target_endian = "little"))]
static ARM_CRC32C: ArmCrc32c = ArmCrc32c;

#[cfg(all(target_arch = "aarch64", target_endian = "little"))]
impl ArmCrc32c {
    /// FEAT_CRC32 present? `ID_AA64ISAR0_EL1.CRC32` (bits [19:16]) == 0b0001.
    /// The ID register is readable at EL1+; the payload runs at EL1/EL2.
    pub fn supported() -> bool {
        let id: u64;
        // SAFETY: `mrs` from an ID register has no side effects and is
        // readable at the exception levels the firmware runs at.
        unsafe { core::arch::asm!("mrs {}, id_aa64isar0_el1", out(reg) id) };
        (id >> 16) & 0xF == 1
    }
}

/// CRC-32C over `data` using the `crc32c*` instructions.
///
/// The `crc32c*` family consumes the register least-significant-byte-first,
/// so 8-byte chunks are fed as little-endian `u64`s; the accumulator starts
/// and ends XORed with [`CRC32C_INIT`], matching the software reference
/// bit-for-bit.
///
/// # Safety
///
/// FEAT_CRC32 must be present — the instructions are UNDEFINED otherwise.
/// Callers must gate on [`ArmCrc32c::supported`] (which
/// [`platform_crc32c`] does).
#[cfg(all(target_arch = "aarch64", target_endian = "little"))]
#[target_feature(enable = "crc")]
unsafe fn crc32c_hw(data: &[u8]) -> u32 {
    let mut acc = CRC32C_INIT;
    let (chunks, rem) = data.as_chunks::<8>();
    for c in chunks {
        let v = u64::from_le_bytes(*c);
        // SAFETY: FEAT_CRC32 guaranteed by the caller contract above.
        unsafe {
            core::arch::asm!(
                "crc32cx {acc:w}, {acc:w}, {v:x}",
                acc = inout(reg) acc,
                v = in(reg) v,
            );
        }
    }
    // Tail (<8 bytes): the 4/2/1-byte variants consume it exactly.
    let mut t = rem;
    if t.len() >= 4 {
        let v = u32::from_le_bytes([t[0], t[1], t[2], t[3]]);
        // SAFETY: same FEAT_CRC32 contract as above.
        unsafe {
            core::arch::asm!(
                "crc32cw {acc:w}, {acc:w}, {v:w}",
                acc = inout(reg) acc,
                v = in(reg) v,
            );
        }
        t = &t[4..];
    }
    if t.len() >= 2 {
        let v = u16::from_le_bytes([t[0], t[1]]) as u32;
        // SAFETY: same FEAT_CRC32 contract as above.
        unsafe {
            core::arch::asm!(
                "crc32ch {acc:w}, {acc:w}, {v:w}",
                acc = inout(reg) acc,
                v = in(reg) v,
            );
        }
        t = &t[2..];
    }
    if let Some(&b) = t.first() {
        let v = u32::from(b);
        // SAFETY: same FEAT_CRC32 contract as above.
        unsafe {
            core::arch::asm!(
                "crc32cb {acc:w}, {acc:w}, {v:w}",
                acc = inout(reg) acc,
                v = in(reg) v,
            );
        }
    }
    acc ^ CRC32C_INIT
}

#[cfg(all(target_arch = "aarch64", target_endian = "little"))]
impl Crc32c for ArmCrc32c {
    fn crc32c(&self, data: &[u8]) -> u32 {
        // SAFETY: ArmCrc32c is only reachable through platform_crc32c(),
        // which returns it solely when ArmCrc32c::supported() is true.
        unsafe { crc32c_hw(data) }
    }
}

/// The platform CRC-32C provider: AArch64 hardware when FEAT_CRC32 is
/// present, the portable slice-by-8 reference everywhere else (including
/// non-aarch64 targets and Armv8.0 parts without the extension).
pub fn platform_crc32c() -> &'static dyn Crc32c {
    #[cfg(all(target_arch = "aarch64", target_endian = "little"))]
    {
        if ArmCrc32c::supported() {
            return &ARM_CRC32C;
        }
    }
    &SOFT_CRC32C
}
