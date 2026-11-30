//! Alloc-free light variants of the display/key traits for the GLB stub
//! (docs/08 §8): the stub runs before any allocator (PT-1) and does not load
//! full drivers, so the board package provides `stub_hw()` implementations of
//! these traits instead of `BoardServices`.

use crate::error::FbError;
use crate::hal::{FbInfo, Keys, Rect};

/// Inherited-framebuffer access with no allocator and no driver init.
/// Only writing pixels into the inherited framebuffer RAM is allowed (INV-2).
// spec: 08-hal §8 (stub variant) + 18-install PT-1
pub trait StubFramebuffer {
    fn info(&self) -> FbInfo;
    /// Inherited framebuffer memory; writes are pixel writes only.
    fn buffer(&mut self) -> &mut [u8];
    /// No-op for direct panels; register-driven panels require an allowlisted
    /// T2 entry (06 §12) — implemented by the board package.
    fn flush(&mut self, rect: Rect) -> Result<(), FbError>;
}

/// Read-only key polling with no allocator and no driver init.
// spec: 08-hal §8 (stub variant) + 18-install §4/PT-6
pub trait StubKeyInput {
    fn poll(&mut self) -> Keys;
}
