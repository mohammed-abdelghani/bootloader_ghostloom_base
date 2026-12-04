//! Boot-key window state machine (docs/02-components.md): the *only* interaction the
//! stub has with the world before pass-through. Read-only key polling (T0)
//! against a bounded deadline — every wait terminates, and every
//! outcome other than an explicit key press leads to pass-through (
//!).

use crate::config::StubConfig;
use gl_hal::Timer;
use gl_hal::stub::StubKeyInput;

/// Poll cadence inside the window. A 1 ms tick is far below any human key
/// press and bounds the window loop to `timeout_ms` iterations.
const POLL_INTERVAL_US: u64 = 1000;

/// Outcome of the boot-key window (docs/02-components.md flow).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowOutcome {
    /// Key pressed inside the window → enter GLB mode.
    GlbMode,
    /// Window elapsed (or disabled) without a press → transparent pass-through.
    PassThrough,
}

/// Run the boot-key window (docs/02-components.md semantics):
///
/// - `timeout_ms > 0`: poll keys for the configured duration; a *press edge*
///   of `cfg.key` opens GLB mode. With `detect_held` the key counts even if
///   it was already held before the window started (device-specific, baked).
/// - `timeout_ms == 0`: no window — one held-key check, then pass-through.
///
/// The loop has no error path: polling is read-only (T0) and the deadline is
/// derived from the timer, so it always ends in one of the two outcomes.
// spec: docs/02-components.md (window table)
pub fn run<K: StubKeyInput, T: Timer>(key: &mut K, timer: &T, cfg: &StubConfig) -> WindowOutcome {
    // timeout 0 (docs/02-components.md): "بلا رسالة، يفحص المفتاح المضغوط فقط".
    let first = key.poll();
    if cfg.timeout_ms == 0 {
        return if first.contains(cfg.key) {
            WindowOutcome::GlbMode
        } else {
            WindowOutcome::PassThrough
        };
    }

    let deadline_us = timer
        .now_us()
        .saturating_add(u64::from(cfg.timeout_ms) * 1000);
    let mut prev = first;
    if cfg.detect_held && first.contains(cfg.key) {
        return WindowOutcome::GlbMode;
    }
    loop {
        timer.delay_us(POLL_INTERVAL_US as u32);
        let now = key.poll();
        // GLB opens on a press of the configured key/combination (docs/02-components.md).
        let held = now.contains(cfg.key);
        let was_held = prev.contains(cfg.key);
        if held && (cfg.detect_held || !was_held) {
            return WindowOutcome::GlbMode;
        }
        prev = now;
        if timer.now_us() >= deadline_us {
            return WindowOutcome::PassThrough;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{POLL_INTERVAL_US, WindowOutcome};
    use crate::config::StubConfig;
    use gl_hal::stub::StubKeyInput;
    use gl_hal::{Keys, Timer};
    use std::{vec, vec::Vec};

    /// Timer advancing its clock on every `delay_us` (interior mutability,
    /// because the `Timer` trait takes `&self`).
    struct FakeTimer {
        now: core::cell::Cell<u64>,
        waits: core::cell::Cell<u32>,
    }

    impl FakeTimer {
        fn new() -> Self {
            Self {
                now: core::cell::Cell::new(0),
                waits: core::cell::Cell::new(0),
            }
        }

        fn waits(&self) -> u32 {
            self.waits.get()
        }
    }

    impl Timer for FakeTimer {
        fn now_us(&self) -> u64 {
            self.now.get()
        }
        fn delay_us(&self, us: u32) {
            self.waits.set(self.waits.get() + 1);
            self.now.set(self.now.get() + u64::from(us));
        }
    }

    /// Key source with a scripted schedule: `schedule[i]` = keys held at the
    /// i-th poll; the last entry repeats for all subsequent polls.
    struct FakeKey {
        schedule: Vec<Keys>,
        polls: usize,
    }

    impl FakeKey {
        fn new(schedule: Vec<Keys>) -> Self {
            Self { schedule, polls: 0 }
        }

        fn polls(&self) -> usize {
            self.polls
        }
    }

    impl StubKeyInput for FakeKey {
        fn poll(&mut self) -> Keys {
            let held = if self.schedule.is_empty() {
                Keys::default()
            } else {
                let i = self.polls.min(self.schedule.len() - 1);
                self.schedule[i]
            };
            self.polls += 1;
            held
        }
    }

    const NONE: Keys = Keys::from_bits(0);
    const VOL_UP: Keys = Keys::VOL_UP;

    #[test]
    fn no_press_leads_to_pass_through_within_bounded_waits() {
        // spec: docs/02-components.md / (no press → pass through; bounded wait)
        let cfg = StubConfig::default(); // 2000 ms
        let mut key = FakeKey::new(vec![NONE]);
        let timer = FakeTimer::new();
        assert_eq!(
            super::run(&mut key, &timer, &cfg),
            WindowOutcome::PassThrough
        );
        // 2000 ms / 1 ms cadence → exactly 2000 waits, not a single one more.
        assert_eq!(timer.waits(), 2000);
        assert!(key.polls() <= 2001);
    }

    #[test]
    fn press_during_window_opens_glb() {
        // spec: docs/02-components.md (key pressed → GLB main)
        let cfg = StubConfig::default();
        let mut key = FakeKey::new(vec![NONE, NONE, VOL_UP]);
        let timer = FakeTimer::new();
        assert_eq!(super::run(&mut key, &timer, &cfg), WindowOutcome::GlbMode);
        assert!(timer.waits() < 2000, "GLB opens immediately on the press");
    }

    #[test]
    fn key_held_before_window_is_ignored_unless_detect_held() {
        // spec: docs/02-components.md (detect_held row)
        let cfg = StubConfig::default(); // detect_held = false
        let mut key = FakeKey::new(vec![VOL_UP]);
        let timer = FakeTimer::new();
        assert_eq!(
            super::run(&mut key, &timer, &cfg),
            WindowOutcome::PassThrough
        );

        let cfg_held = StubConfig {
            detect_held: true,
            ..StubConfig::default()
        };
        let mut key = FakeKey::new(vec![VOL_UP]);
        let timer = FakeTimer::new();
        assert_eq!(
            super::run(&mut key, &timer, &cfg_held),
            WindowOutcome::GlbMode
        );
        assert_eq!(timer.waits(), 0, "held key fires before any wait");
    }

    #[test]
    fn release_then_press_counts_as_a_fresh_press() {
        // detect_held=false still allows a genuine press during the window.
        let cfg = StubConfig::default();
        let mut key = FakeKey::new(vec![VOL_UP, NONE, VOL_UP]);
        let timer = FakeTimer::new();
        assert_eq!(super::run(&mut key, &timer, &cfg), WindowOutcome::GlbMode);
    }

    #[test]
    fn timeout_zero_means_single_held_check() {
        // spec: docs/02-components.md (timeout_ms = 0: "يفحص المفتاح المضغوط فقط")
        let cfg = StubConfig {
            timeout_ms: 0,
            ..StubConfig::default()
        };
        let mut key = FakeKey::new(vec![VOL_UP]);
        let timer = FakeTimer::new();
        assert_eq!(super::run(&mut key, &timer, &cfg), WindowOutcome::GlbMode);
        assert_eq!(key.polls(), 1);

        let mut key = FakeKey::new(vec![NONE]);
        let timer = FakeTimer::new();
        assert_eq!(
            super::run(&mut key, &timer, &cfg),
            WindowOutcome::PassThrough
        );
        assert_eq!(key.polls(), 1);
        assert_eq!(timer.waits(), 0, "no window loop at timeout 0");
    }

    #[test]
    fn combination_requires_the_full_mask() {
        // spec: docs/02-components.md (key can be a combination, e.g. vol_up+vol_down)
        let both = Keys::VOL_UP.union(Keys::VOL_DOWN);
        let cfg = StubConfig {
            key: both,
            ..StubConfig::default()
        };
        let mut key = FakeKey::new(vec![Keys::VOL_UP, both]);
        let timer = FakeTimer::new();
        assert_eq!(super::run(&mut key, &timer, &cfg), WindowOutcome::GlbMode);

        let mut key = FakeKey::new(vec![Keys::VOL_UP, Keys::VOL_DOWN]);
        let timer = FakeTimer::new();
        assert_eq!(
            super::run(&mut key, &timer, &cfg),
            WindowOutcome::PassThrough
        );
    }

    #[test]
    fn poll_cadence_is_one_millisecond() {
        // The cadence is a documented constant of the bounded window.
        assert_eq!(POLL_INTERVAL_US, 1000);
    }
}
