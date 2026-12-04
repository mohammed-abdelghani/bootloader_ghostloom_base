//! GhostLoom core: sessions, manifest, state machine.
//!
//! First increment implements the docs/01-architecture.md session lifecycle and the
//! docs/07-gl-link-and-host-tools.md session manifest (`.ghost` package) as host-testable logic.
//! GL-Link command handling, boot-path integration, and `.ghost` archive
//! packaging land in later batches.
//!
//! spec: docs/01-architecture.md + docs/07-gl-link-and-host-tools.md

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
// re-export so existing host-tool imports keep working (docs/10-design-decisions.md).
pub use gl_link::sha256::{Sha256, sha256, sha256_hex};
pub use state::{SessionEvent, SessionState};
