//! Device drivers (docs/08 §3).
//!
//! Safety model (INV-3/INV-7, docs/06 §3): every MMIO access passes through
//! [`mmio`] helpers that verify the register range against the profile's
//! `hw_touch_allowlist`; a violation is a safe panic with a log entry, never a
//! silent access. PMIC has no write path here at all (T3). Drivers inherit
//! configuration where the profile says `inherited: true` (INV-2).
//!
//! Concrete addresses come from the Device Profile / Board Package — none are
//! hard-coded (INV-6). Values observed on QEMU virt remain UNVERIFIED until
//! measured against QEMU's generated DTB (P0-09).

#![no_std]
#![allow(dead_code)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

pub mod allowlist;
pub mod mmio;
pub mod ns16550;
pub mod pl011;
pub mod sdhci;
pub mod timer;
pub mod virtio_blk;

pub use allowlist::{AllowedRange, Allowlist};
pub use ns16550::Ns16550Uart;
pub use pl011::Pl011Uart;
pub use sdhci::SdhciBlk;
pub use timer::GenericTimer;
pub use virtio_blk::VirtioBlk;
