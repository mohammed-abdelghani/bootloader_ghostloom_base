//! Device-side GL-Link session (`DeviceSession`, `ImageSink`) — moved to
//! `gl-link::device` so host and firmware share one implementation
//! (ADR-0024). This module stays as a compatibility re-export.

pub use gl_link::device::*;
