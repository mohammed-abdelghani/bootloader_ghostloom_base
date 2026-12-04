//! GhostLoom GLB stub — the smallest code that runs on every injected boot
//! (docs/02-components.md). Key window + transparent pass-through, nothing else
//! (CONTRIBUTING.md).
//!
//! Layering (docs/03-building.md: [asm] stub trampoline ◄── [Rust] gl-stub decisions):
//! - `arch/aarch64/stub_tramp.S`: entry, register save, cache clean, jump.
//! - This lib: config parsing, key window, placement validation — all pure,
//!   host-tested, `#![no_std]` with **no allocator**.
//! - `bin/glb-stub.rs`: firmware wiring (board features, T0-only MMIO).
//! - `bin/assemble-stub.rs`: host assembler used by `cargo xtask build-stub`.
//!
//! Safety posture (docs/02-components.md): any detected problem in the window
//! fails **open** (pass-through); only a structurally impossible placement
//! halts — normal boot can never hang or reboot because of the stub.

#![no_std]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

// Host-side assembler + tests link std; the firmware build (aarch64) never does.
#[cfg(not(any(target_arch = "aarch64", target_arch = "riscv64")))]
extern crate std;

pub mod config;
pub mod crc32c;
pub mod draw;
pub mod layout;
pub mod passthrough;
pub mod window;

// Host-side asset builder (glyph table, shaping, PNG preview) — the firmware
// never links this: the stub receives the message as a baked 1bpp bitmap.
#[cfg(not(any(target_arch = "aarch64", target_arch = "riscv64")))]
pub mod message;

use config::StubConfig;
use passthrough::PassThroughPlan;

/// What the stub does after the key window (docs/02-components.md flow).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StubAction {
    /// Transparent pass-through to the embedded original kernel (…).
    PassThrough { target: u64 },
    /// Boot key pressed → GLB mode (menus/sessions arrive in later phases).
    GlbMode,
    /// Placement is structurally impossible: best-effort marker, then the
    /// fail-safe halt. Normal boot cannot be served, so fail-open
    /// does not apply — never a silent write path.
    FatalHalt(passthrough::PlacementError),
}

/// The stub's one decision: run the key window, then pass through or stop.
///
/// `plan` is the validated copy plan built from the structural image fields;
/// a `Err` here means the image itself is broken (never a config issue —
/// corrupt configs already fell back to defaults and keep booting).
// spec: docs/02-components.md (flow), (fail-open)
pub fn decide<K: gl_hal::stub::StubKeyInput, T: gl_hal::Timer>(
    key: &mut K,
    timer: &T,
    cfg: &StubConfig,
    plan: Result<PassThroughPlan, passthrough::PlacementError>,
) -> StubAction {
    match window::run(key, timer, cfg) {
        window::WindowOutcome::GlbMode => StubAction::GlbMode,
        window::WindowOutcome::PassThrough => match plan {
            Ok(p) => StubAction::PassThrough { target: p.target },
            Err(e) => StubAction::FatalHalt(e),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::{StubAction, StubConfig};
    use crate::passthrough::{PlacementError, plan};
    use gl_hal::stub::StubKeyInput;
    use gl_hal::{Keys, Timer};
    use std::{vec, vec::Vec};

    struct FakeKey(Vec<Keys>, usize);

    impl StubKeyInput for FakeKey {
        fn poll(&mut self) -> Keys {
            let k = self.0.get(self.1).copied().unwrap_or_default();
            self.1 += 1;
            k
        }
    }

    struct FakeTimer(core::cell::Cell<u64>);

    impl Timer for FakeTimer {
        fn now_us(&self) -> u64 {
            self.0.get()
        }
        fn delay_us(&self, us: u32) {
            self.0.set(self.0.get() + u64::from(us));
        }
    }

    #[test]
    fn happy_path_passes_through_to_the_baked_target() {
        // spec: docs/02-components.md (no key → pass-through to the original kernel)
        let cfg = StubConfig::default();
        let mut key = FakeKey(vec![Keys::default()], 0);
        let timer = FakeTimer(core::cell::Cell::new(0));
        let p = plan(0, 0x4008_0000, 64 * 1024, 0x4800_0000, 0x1000);
        assert_eq!(
            super::decide(&mut key, &timer, &cfg, p),
            StubAction::PassThrough {
                target: 0x4800_0000
            }
        );
    }

    #[test]
    fn key_press_beats_a_broken_placement() {
        // The window runs first: a press *inside* the window reaches GLB mode
        // even when the image is structurally broken (docs/02-components.md — the branch
        // happens at the window, not after placement checks).
        let cfg = StubConfig::default();
        let mut key = FakeKey(vec![Keys::default(), Keys::VOL_UP], 0);
        let timer = FakeTimer(core::cell::Cell::new(0));
        let p = Err(PlacementError::NotBaked);
        assert_eq!(
            super::decide(&mut key, &timer, &cfg, p),
            StubAction::GlbMode
        );
    }

    #[test]
    fn broken_placement_without_key_halts_failsafe() {
        // spec: docs/02-components.md ( boundary: the placement is structural —
        // booting a non-placed kernel would be worse than the safe halt of
        // docs/09-security-model.md)
        let cfg = StubConfig::default();
        let mut key = FakeKey(vec![Keys::default()], 0);
        let timer = FakeTimer(core::cell::Cell::new(0));
        let p = Err(PlacementError::OverlapsImage);
        assert_eq!(
            super::decide(&mut key, &timer, &cfg, p),
            StubAction::FatalHalt(PlacementError::OverlapsImage)
        );
    }
}
