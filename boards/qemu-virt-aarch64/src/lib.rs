//! qemu-virt-aarch64 Board Package (docs/08 §4).
//!
//! The board declares its own hardware facts next to its profile
//! (`profile.yaml`, docs/13 §3). Everything here is UNVERIFIED until measured
//! against QEMU's generated DTB (P0-09) — see profile.yaml tags.
//!
//! spec: 08-hal §4 (Board builds services from the profile)

#![no_std]

/// Profile console base (profile.yaml `console.primary.base`).
/// MEASURED on QEMU 10.0.13 (first P0-17 run): both the dump guest and the
/// payload print through this base.
pub const EARLY_CONSOLE_BASE: u64 = 0x0900_0000;

/// QEMU's generated DTB address (`-machine virt`, MEASURED on QEMU 10.0.13,
/// P0-17: the PT-2 dump saw `x0 = 0x48000000` on the raw/Image path).
/// MEASURED AGAIN (2026-11-14, P0-13): booting an ELF directly via `-kernel`
/// does NOT hand the DTB over in x0 (the payload read x0 = 0) — QEMU still
/// places the DTB at this address, so firmware bins that need it on the ELF
/// path fall back to it. Board fact on purpose (INV-6): the DTB placement is
/// a property of this machine, declared here and in profile.yaml, never in
/// core crates.
pub const MEASURED_DTB_ADDR: u64 = 0x4800_0000;

const PL011_RANGE: gl_drivers::AllowedRange = gl_drivers::AllowedRange {
    base: 0x0900_0000, // MEASURED (QEMU 10.0.13)
    size: 0x1000,
};
const VIRTIO_RANGE: gl_drivers::AllowedRange = gl_drivers::AllowedRange {
    base: 0x0a00_3e00, // UNVERIFIED
    size: 0x200,
};

/// Allowlist for drivers built by this board (inline: usable pre-heap).
pub fn allowlist() -> gl_drivers::Allowlist {
    gl_drivers::Allowlist::two(PL011_RANGE, VIRTIO_RANGE)
}

/// RAM base/size mirrors profile memory.ram (UNVERIFIED until DTB measurement);
/// R1 verification compares the DTB against these values (docs/08 §6 R1).
pub const RAM_BASE: u64 = 0x4000_0000; // MEASURED (QEMU 10.0.13)
pub const RAM_SIZE: u64 = 0x4000_0000; // 1 GiB
