//! Guard levels (docs/09-security-model.md). This nucleus implements **G0**: Pre/Post Verify
//! over the protected partition ranges (docs/01-architecture.md) — CRC32C of every
//! protected range before the session, re-computed after, with the first
//! differing block reported on TAMPERED (docs/09-security-model.md).
//!
//! Type-level safety: verification reads through `BlockRead` only —
//! no write path exists in this crate.
//!
//! spec: docs/01-architecture.md + docs/09-security-model.md (G0), (TAMPERED reporting)

#![no_std]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]
extern crate alloc;

pub mod dtb;
pub mod stage2;
pub mod verify;

pub use dtb::{DtbRulesError, apply_dtb_rules};
pub use verify::{Verifier, VerifyOutcome, VerifyPlan, VerifyRange};
