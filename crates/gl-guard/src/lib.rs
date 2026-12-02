//! Guard levels (docs/06 §4). This nucleus implements **G0**: Pre/Post Verify
//! over the protected partition ranges (docs/05 §9) — CRC32C of every
//! protected range before the session, re-computed after, with the first
//! differing block reported on TAMPERED (docs/06 §8).
//!
//! Type-level safety (INV-1): verification reads through `BlockRead` only —
//! no write path exists in this crate.
//!
//! spec: 05-ghost §9 + 06-guard §4 (G0) + §8 (TAMPERED reporting)

#![no_std]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]
extern crate alloc;

pub mod dtb;
pub mod stage2;
pub mod verify;

pub use dtb::{DtbRulesError, apply_dtb_rules};
pub use verify::{Verifier, VerifyOutcome, VerifyPlan, VerifyRange};
