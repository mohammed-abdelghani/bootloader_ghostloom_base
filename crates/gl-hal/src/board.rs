//! Board package glue types (docs/02-components.md). The `Board` trait itself lives in
//! board packages (they take `&gl_profile::Profile`), so `gl-hal` stays
//! dependency-free (docs/01-architecture.md). Board packages depend on `gl-hal` and
//! `gl-drivers` only (docs/04-development.md) and must not touch T3 hardware.

use crate::hal::{
    BlockRead, ByteLink, Console, Framebuffer, KeyInput, MemoryMap, Reset, Sensor, Timer,
};
use crate::touch::TouchInput;

/// Identifies a storage instance produced by the board (matches profile
/// `storage[].id`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageId(pub alloc::string::String);

/// Device error surfaced by a board's init.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BoardError {
    /// Profile requires capabilities the board cannot provide — ABORT, never
    /// silently downgrade (docs/01-architecture.md).
    ProfileMismatch,
    /// A required service could not be built.
    ServiceUnavailable(&'static str),
    /// Allowlist violation or other board misconfiguration.
    Misconfigured(&'static str),
}

impl core::fmt::Display for BoardError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::ProfileMismatch => f.write_str("profile requires unavailable capability"),
            Self::ServiceUnavailable(name) => core::write!(f, "service unavailable: {name}"),
            Self::Misconfigured(name) => core::write!(f, "board misconfigured: {name}"),
        }
    }
}

/// Services a board exposes to the runtime. `None` options mean the device
/// does not provide that capability in this boot (e.g. headless boards).
// spec: docs/02-components.md (framebuffer/keys added by v0.4), (touch base,
// docs/10-design-decisions.md: additive TouchInput slot — device drivers stay phase 4)
pub struct BoardServices {
    pub console: alloc::boxed::Box<dyn Console>,
    pub timer: alloc::boxed::Box<dyn Timer>,
    pub memory: alloc::boxed::Box<dyn MemoryMap>,
    pub backing: alloc::vec::Vec<(StorageId, alloc::boxed::Box<dyn BlockRead>)>,
    pub links: alloc::vec::Vec<alloc::boxed::Box<dyn ByteLink>>,
    pub sensors: alloc::vec::Vec<alloc::boxed::Box<dyn Sensor>>,
    pub reset: alloc::boxed::Box<dyn Reset>,
    pub framebuffer: Option<alloc::boxed::Box<dyn Framebuffer>>,
    pub keys: Option<alloc::boxed::Box<dyn KeyInput>>,
    pub touch: Option<alloc::boxed::Box<dyn TouchInput>>,
}
