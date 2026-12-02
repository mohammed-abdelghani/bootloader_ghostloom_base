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

/// Machine-DTB staging address for the ELF `-kernel` path. MEASURED on the
/// raw/Image path (P0-17: the PT-2 dump saw `x0 = 0x48000000`); MEASURED
/// AGAIN (2026-12-01): the ELF path passes x0 = 0 AND writes no DTB, so
/// `cargo xtask qemu` stages the machine DTB here via a loader device and
/// firmware bins fall back to it for S2. Board fact on purpose (INV-6): the
/// DTB placement is a property of this machine, declared here and in
/// profile.yaml, never in core crates.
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

/// Guest image placement mirrors profile.yaml `memory.image_addrs` (docs/04
/// §4): the firmware boot prep reads the images the QEMU `loader` devices
/// wrote here, and `cargo xtask qemu --kernel/--dtb/--initrd` writes them at
/// exactly these addresses.
pub const IMAGE_KERNEL_ADDR: u64 = 0x4a00_0000;
pub const IMAGE_DTB_ADDR: u64 = 0x4f00_0000;
pub const IMAGE_INITRD_ADDR: u64 = 0x5000_0000;

/// Default guest cmdline for base bring-up: the QEMU profile has no
/// `handoff.cmdline_presets` yet, so the board carries the console preset the
/// dump guest already uses. The GL-Link session supplies the real one (S5).
pub const GUEST_CMDLINE: &str = "console=ttyAMA0";

/// Guard G1 `disable_nodes` mirror of profile.yaml `guard.dtb_rules`: the
/// firmware cannot parse YAML before the session is up, so the board package
/// carries the same hardware fact. Empty on the base machine — no
/// virtio-mmio device is instantiated, so the DTB has no storage node to
/// disable. Keep in sync with profile.yaml.
pub const G1_DISABLE_NODES: &[&str] = &[];

/// GRM stage-2 protected windows (docs/06 §4 G3) — mirror of profile.yaml
/// `guard.mmio_ranges`, page-rounded for the 4 KiB stage-2 granule: the
/// vblk0 virtio-mmio registers at 0x0a003e00 (UNVERIFIED device order) sit
/// inside the 0x0a003000 page; guest access faults to EL2 and is logged by
/// the GRM monitor (`GRM.blk`). Only applied on the `--el2` QEMU path.
/// Keep in sync with profile.yaml.
pub const GRM_PROTECTED: &[(u64, u64)] = &[(0x0a00_3000, 0x1000)];

/// Ghost-blk addresses (docs/05 M2, docs/06 §4 G3): the GRM-resident Ghost
/// Layer serves block I/O to the guest over an HVC mailbox. All three live
/// inside the DTB RAM region but are carved out of the guest stage-2 map:
/// the backing store is a hidden read-only device image (stage-2 NoAccess —
/// guest writes are logged by the GRM monitor), the shadow store is
/// firmware-private (unmapped for the guest), and the mailbox stays ordinary
/// RW RAM both sides share.
///
/// UNVERIFIED placement: chosen inside the 1 GiB RAM window, clear of the
/// image_addrs slots (kernel 0x4a000000, dtb 0x4f000000, initrd 0x50000000)
/// and far above the bump heap's growth path. A production profile reserves
/// them via reserved-memory/no-map instead.
pub const GHOST_MAILBOX: u64 = 0x6800_0000; // ~272 KiB: meta+data page, ring control, 32×8KiB slots
pub const GHOST_BACKING_BASE: u64 = 0x6000_0000; // 2 MiB = 512 × 4 KiB LBAs
pub const GHOST_BACKING_SIZE: u64 = 0x20_0000;
pub const GHOST_SHADOW_BASE: u64 = 0x7800_0000; // 8 MiB shadow-store region
pub const GHOST_SHADOW_SIZE: u64 = 0x80_0000;
/// M1 Materialized (docs/05 §3): the session's selected backing range is
/// copied block-by-block through the ghost mailbox into this guest-visible
/// window during S7 prep, then announced as `/reserved-memory` no-map — the
/// guest sees a plain RAM copy while the backing stays hidden. 1 MiB =
/// 256 × 4 KiB blocks starting at backing LBA 0 (the bring-up "partition").
pub const GHOST_MAT_BASE: u64 = 0x7000_0000;
pub const GHOST_MAT_SIZE: u64 = 0x10_0000;
pub const GHOST_MAT_LBA: u64 = 0;
pub const GHOST_MAT_BLOCKS: u64 = GHOST_MAT_SIZE / 4096;
