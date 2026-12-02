//! GhostLoom core: sessions, manifest, state machine.
//!
//! First increment implements the docs/05 §7 session lifecycle and the
//! docs/11 §5 session manifest (`.ghost` package) as host-testable logic.
//! GL-Link command handling, boot-path integration, and `.ghost` archive
//! packaging land in later batches.
//!
//! spec: 05-ghost §7 §9 + 11-host-tools §5 + 04-boot §6

#![no_std]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]
extern crate alloc;

pub mod boot;
pub mod error;
pub mod id;
pub mod manifest;
pub mod session;
pub mod state;

pub use boot::{
    BootInputs, BootPlan, BootPrepError, BootRequest, prepare_boot, prepare_boot_profile,
    prepare_boot_ram, prepare_guest_dtb,
};
pub use error::CoreError;
pub use id::SessionId;
pub use manifest::{
    ImageDigest, PostVerify, PreVerifyEntry, SessionManifest, SessionOutcome, VerifyResult,
};
pub use session::Session;
// SHA-256 moved to gl-link (device session hashing lives there); kept as a
// re-export so existing host-tool imports keep working (ADR-0024).
pub use gl_link::sha256::{Sha256, sha256, sha256_hex};
pub use state::{SessionEvent, SessionState};
