//! Core HAL traits — exact signatures from docs/02-components.md.
//!
//! ABI contract: changing any signature below requires an ADR and an ABI
//! version bump (docs/02-components.md, docs/04-development.md).

use crate::error::{BlkError, FbError, LinkError, SensorError};

// spec: docs/02-components.md (Console: non-blocking read returns what is available)
pub trait Console {
    fn write(&mut self, bytes: &[u8]);
    fn read(&mut self, buf: &mut [u8]) -> usize;
}

// spec: docs/02-components.md (Timer)
pub trait Timer {
    fn now_us(&self) -> u64;
    fn delay_us(&self, us: u32);
}

// spec: docs/01-architecture.md (BlockRead; buffer must be a multiple of block_size)
pub trait BlockRead {
    fn block_size(&self) -> u32;
    fn num_blocks(&self) -> u64;
    fn read_blocks(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), BlkError>;
}

// spec: docs/01-architecture.md (write path exists only behind the `write`
// feature; only gl-promote may depend on it, only drivers/boards may impl it).
#[cfg(feature = "write")]
pub trait BlockWrite: BlockRead {
    fn write_blocks(&mut self, lba: u64, data: &[u8]) -> Result<(), BlkError>;
    fn flush(&mut self) -> Result<(), BlkError>;
}

/// One memory region as reported by the previous stage / DTB.
/// spec: docs/01-architecture.md (memory discovery from DTB; profile adds forbidden ranges)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemRegion {
    pub base: u64,
    pub size: u64,
    pub kind: MemRegionKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemRegionKind {
    /// Usable RAM.
    Ram,
    /// Reserved by firmware/previous stage; not usable.
    Reserved,
    /// Forbidden by the profile (`memory.forbidden_ranges`).
    Forbidden,
}

// spec: docs/02-components.md (MemoryMap)
pub trait MemoryMap {
    fn regions(&self) -> &[MemRegion];
    fn reserve(&mut self, base: u64, size: u64, why: &'static str);
}

/// Sensor reading unit is encoded by [`SensorKind`] (°C×1000 or mV).
// spec: docs/02-components.md + docs/09-security-model.md (monitoring only; never T3 control)
pub trait Sensor {
    fn read_milli(&mut self) -> Result<i32, SensorError>;
    fn kind(&self) -> SensorKind;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SensorKind {
    Temperature,
    Voltage,
}

/// Fail-safe termination primitives. Never a "fall back" path.
// spec: docs/02-components.md + CONTRIBUTING.md
pub trait Reset {
    fn warm_reset(&self) -> !;
    fn halt(&self) -> !;
}

/// Byte-stream transport carrying GL-Link frames (UART/USB CDC/TCP).
// spec: docs/02-components.md (ByteLink) + docs/07-gl-link-and-host-tools.md (framing runs over any byte stream)
pub trait ByteLink {
    /// Send bytes; returns how many were accepted (may be partial).
    fn send(&mut self, bytes: &[u8]) -> Result<usize, LinkError>;
    /// Receive into `buf`; returns 0 with `LinkError::WouldBlock` if nothing.
    fn recv(&mut self, buf: &mut [u8]) -> Result<usize, LinkError>;
    fn mtu(&self) -> usize;
}

/// Pixel formats accepted from the profile `display.framebuffer.format`.
// spec: docs/06-device-profile-reference.md (display) — values mirrored from schemas/profile.schema.json
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PixelFormat {
    Xrgb8888,
    Argb8888,
    Bgrx8888,
    Rgb565,
}

/// Inherited framebuffer description (inherited, never reconfigured).
// spec: docs/02-components.md (FbInfo)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FbInfo {
    pub base: u64,
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub format: PixelFormat,
}

/// Rectangle in framebuffer pixel coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

// spec: docs/02-components.md (Framebuffer: buffer is inherited display memory; flush is a
// no-op for direct panels and a T2 register write only where allowlisted — docs/09-security-model.md)
pub trait Framebuffer {
    fn info(&self) -> FbInfo;
    fn buffer(&mut self) -> &mut [u8];
    fn flush(&mut self, rect: Rect) -> Result<(), FbError>;
}

/// Boot-key / UI keys. Read-only input (T0/T1) — never written.
// spec: docs/02-components.md (Keys bitfield) + docs/09-security-model.md
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Keys(u8);

impl Keys {
    pub const VOL_UP: Self = Self(1);
    pub const VOL_DOWN: Self = Self(2);
    pub const POWER: Self = Self(4);

    pub const fn bits(self) -> u8 {
        self.0
    }

    pub const fn from_bits(bits: u8) -> Self {
        Self(bits & (Self::VOL_UP.0 | Self::VOL_DOWN.0 | Self::POWER.0))
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

impl core::ops::BitOr for Keys {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self {
        self.union(rhs)
    }
}

impl core::ops::BitOrAssign for Keys {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

// spec: docs/02-components.md (KeyInput: poll-based, read-only)
pub trait KeyInput {
    fn poll(&mut self) -> Keys;
}

/// Watchdog keep-alive (T0): the core pets it while a session is healthy;
/// expiry must reset the device, never corrupt state.
// spec: docs/02-components.md + docs/10-design-decisions.md (capability-gated; absent → core skips petting)
pub trait Watchdog {
    /// Arm the watchdog with the given timeout.
    fn enable(&mut self, timeout_ms: u32);
    /// Reload the counter (call periodically while healthy).
    fn pet(&mut self);
}

/// Cryptographic/random entropy source (T0 read-only). Used for session
/// nonces and any future key material — never for secrets at rest.
// spec: docs/02-components.md + docs/10-design-decisions.md
pub trait Rng {
    /// Fill `buf` with entropy; implementations must not return predictable
    /// data when `DeviceCaps::RNG` is declared.
    fn fill(&mut self, buf: &mut [u8]);
}

/// Clock-frequency query (T0 read-only). Clock *control* is out of scope —
/// reconfiguring PLLs/clocks is forbidden.
// spec: docs/02-components.md + docs/10-design-decisions.md
pub trait Clock {
    /// Nominal CPU/bus frequency in Hz, or 0 when unknown.
    fn cpu_hz(&self) -> u64;
}

/// Interrupt controller mask/ack surface (T0). The base boot flow runs with
/// interrupts masked (docs/01-architecture.md); this trait exists for drivers that need
/// a managed IRQ line later — no in-tree consumer yet.
// spec: docs/02-components.md + docs/10-design-decisions.md
pub trait IrqController {
    /// Unmask IRQ `n`.
    fn enable(&mut self, n: u32);
    /// Mask IRQ `n`.
    fn disable(&mut self, n: u32);
    /// Acknowledge a handled IRQ `n`.
    fn ack(&mut self, n: u32);
}
