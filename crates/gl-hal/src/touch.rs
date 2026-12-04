//! Touch input traits: the touch *base* lands in phase 0 (HAL + UI +
//! simulator) per the owner's 2026-11-14 reprioritization; actual device
//! touch drivers remain phase 4 (docs/02-components.md) and stay UNVERIFIED per device.
//! Read-only input only — never written to (T0/T1).

/// Touch point action within a gesture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TouchAction {
    /// Finger made contact.
    Down,
    /// Contact moved (drag).
    Move,
    /// Contact lifted.
    Up,
}

/// One touch sample: position in framebuffer pixel coordinates + action.
// spec: docs/02-components.md (اللمس) — coordinates match the inherited framebuffer
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TouchEvent {
    pub x: u16,
    pub y: u16,
    pub action: TouchAction,
    /// Contact identifier for multi-touch (0 for single-touch panels).
    pub contact: u8,
}

/// Touch controller input, polled (no interrupts in v1, AP-7). Read-only
/// (T0/T1); a driver that writes to the controller is out of scope forever.
// spec: docs/02-components.md + docs/09-security-model.md (قراءة حالة فقط)
pub trait TouchInput {
    /// Poll one pending event; `None` when no sample is available.
    fn poll_touch(&mut self) -> Option<TouchEvent>;
}
