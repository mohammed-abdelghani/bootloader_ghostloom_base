//! GhostLoom HAL — device-agnostic hardware abstraction traits.
//!
//! The core knows no device (INV-6): logic crates depend only on these traits;
//! `gl-drivers` and board packages implement them. Board services glue lives in
//! [`board`]. The GLB stub uses the alloc-free light variants in [`stub`]
//! (docs/08 §8) instead of the `Box<dyn …>` services.
//!
//! Reference: docs/08-hal-and-board-porting.md §2 (core traits), §4 (board
//! package), §8 (phone traits v0.4), docs/05-ghost-layer-spec.md §10 (block).

#![no_std]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]
#![allow(clippy::module_name_repetitions)]

// The alloc-based board-services glue ([`board`]) is behind the `alloc`
// feature (docs/13 §11: the GLB stub links a "no_alloc" light version —
// PT-1 forbids an allocator in the stub). Alloc-free consumers (gl-stub,
// gl-drivers, boards) depend on gl-hal with `default-features = false`;
// everything else gets `alloc` via the default features.
#[cfg(feature = "alloc")]
extern crate alloc;

#[cfg(feature = "alloc")]
pub mod board;
pub mod device;
pub mod error;
pub mod hal;
pub mod stub;
pub mod touch;

#[cfg(feature = "alloc")]
pub use board::{BoardError, BoardServices, StorageId};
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
