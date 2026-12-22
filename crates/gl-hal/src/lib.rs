//! GhostLoom HAL — device-agnostic hardware abstraction traits.
//!
//! The core knows no device: logic crates depend only on these traits;
//! `gl-drivers` and board packages implement them. Board services glue lives in
//! [`board`]. The GLB stub uses the alloc-free light variants in [`stub`]
//! (docs/02-components.md) instead of the `Box<dyn …>` services.
//!
//! Reference: docs/02-components.md (core traits), (board
//! package), (phone traits v0.4), docs/01-architecture.md (block).

#![no_std]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]
#![allow(clippy::module_name_repetitions)]

// The alloc-based board-services glue ([`board`]) is behind the `alloc`
// feature (docs/04-development.md: the GLB stub links a "no_alloc" light version —
//  forbids an allocator in the stub). Alloc-free consumers (gl-stub,
// gl-drivers, boards) depend on gl-hal with `default-features = false`;
// everything else gets `alloc` via the default features.
#[cfg(feature = "alloc")]
extern crate alloc;

#[cfg(feature = "alloc")]
pub mod board;
pub mod crc;
pub mod device;
pub mod error;
pub mod hal;
pub mod stub;
pub mod touch;

#[cfg(feature = "alloc")]
pub use board::{BoardError, BoardServices, StorageId};
pub use crc::{CRC32C_INIT, Crc32c, SOFT_CRC32C, SoftCrc32c};
pub use device::{BspFacts, DeviceCaps, DeviceDesc, GhostFacts, RamDesc};
pub use error::{BlkError, FbError, LinkError, SensorError};
pub use hal::{
    ByteLink, Clock, Console, FbInfo, Framebuffer, IrqController, KeyInput, Keys, MemRegion,
    MemRegionKind, MemoryMap, PixelFormat, Rect, Reset, Rng, Sensor, SensorKind, Timer, Watchdog,
};
pub use stub::{StubFramebuffer, StubKeyInput};
pub use touch::{TouchAction, TouchEvent, TouchInput};

#[cfg(feature = "write")]
pub use hal::BlockWrite;

pub use hal::BlockRead;
