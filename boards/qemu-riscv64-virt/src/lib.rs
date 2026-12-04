//! qemu-riscv64-virt Board Package (docs/10-design-decisions.md): Device B — RISC-V 64 on the
//! QEMU `virt` machine, ns16550 console (not PL011), different memory map.
//!
//! The device description is DATA: `profile.yaml` compiles to `profile.glp`
//! (embedded below) which the firmware decodes at boot. `FACTS` carries only
//! BSP glue with no schema field. All addresses UNVERIFIED until the first
//! measured boot — see profile.yaml tags.

#![no_std]

use gl_hal::device::{BspFacts, DeviceDesc, GhostFacts};

/// Embedded device profile (`.glp` generated from `profile.yaml` by
/// `cargo xtask build` / `gl profile-build`). Regenerate — never hand-edit.
pub const PROFILE_GLP: &[u8] = include_bytes!("../profile.glp");

/// Console base for PRE-PROFILE tools only (kept for parity with the
/// aarch64 board; no stub exists for this device yet). Must match
/// `profile.yaml` `console.primary.base`.
pub const EARLY_CONSOLE_BASE: u64 = 0x1000_0000;

/// BSP facts with no Device Profile schema field (docs/10-design-decisions.md). No staged DTB
/// fallback is needed: the RISC-V boot flow passes the FDT pointer in a1
/// and QEMU's `-kernel` ELF path does provide it (UNVERIFIED until first
/// boot — if x0/a1 handover differs, this is where the fix lands).
pub const FACTS: BspFacts = BspFacts {
    staged_dtb: 0,
    guest_cmdline: "",
    ghost: GhostFacts::NONE,
    grm_protected: &[],
};

/// FFI-safe device description for the firmware entry (repr(C), raw
/// pointer+len pairs — gl_hal::device::DeviceDesc). Derived from
/// `PROFILE_GLP` + `FACTS`; the runtime converts it back with
/// `DeviceDesc::into_rust`.
pub const DEVICE_DESC: DeviceDesc = DeviceDesc::new(PROFILE_GLP, FACTS);
