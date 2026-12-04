//! Bounded wait (docs/02-components.md): every wait loop in the payload is
//! time-limited and fails loudly on timeout — there is no unbounded spin
//! anywhere. Built over the HAL Timer (docs/02-components.md), so it works on the device
//! (generic counter) and in host tests (auto-advancing fake timer).

use gl_hal::Timer;

/// Outcome of a bounded wait.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitResult<T> {
    /// The predicate returned true.
    Done(T),
    /// Deadline passed without the predicate becoming true.
    Timeout,
}

/// Spin until `pred` returns `Some(value)` or `timeout_us` passes.
/// The timer provides monotonic µs (device: CNTVCT; host: injected fake).
pub fn wait_until<T, F>(timer: &dyn Timer, timeout_us: u64, mut pred: F) -> WaitResult<T>
where
    F: FnMut() -> Option<T>,
{
    let start = timer.now_us();
    loop {
        if let Some(v) = pred() {
            return WaitResult::Done(v);
        }
        let now = timer.now_us();
        if now.saturating_sub(start) > timeout_us {
            return WaitResult::Timeout;
        }
        core::hint::spin_loop();
    }
}

/// Auto-advancing fake clock for tests: every `now_us` call moves the clock
/// forward by `step` µs, so bounded waits terminate deterministically.
#[derive(Debug)]
pub struct FakeTimer {
    now: core::cell::Cell<u64>,
    step: u64,
}

impl FakeTimer {
    /// Each timer read advances the clock by `step` µs.
    pub fn new(step: u64) -> Self {
        Self {
            now: core::cell::Cell::new(0),
            step,
        }
    }

    /// Current reading WITHOUT advancing (test introspection).
    pub fn peek(&self) -> u64 {
        self.now.get()
    }
}

impl Default for FakeTimer {
    fn default() -> Self {
        Self::new(100)
    }
}

impl Timer for FakeTimer {
    fn now_us(&self) -> u64 {
        let next = self.now.get() + self.step;
        self.now.set(next);
        next
    }

    fn delay_us(&self, _us: u32) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn done_when_predicate_true_immediately() {
        let t = FakeTimer::new(100);
        let r = wait_until(&t, 1000, || Some(42));
        assert_eq!(r, WaitResult::Done(42));
    }

    #[test]
    fn timeout_when_predicate_never_true() {
        let t = FakeTimer::new(100);
        let r = wait_until(&t, 1000, || -> Option<u8> { None });
        assert_eq!(r, WaitResult::Timeout);
        assert!(
            t.peek() > 1000,
            "clock must have advanced past the deadline"
        );
    }

    #[test]
    fn predicate_becomes_true_before_deadline() {
        let t = FakeTimer::new(100);
        let r = wait_until(&t, 1000, || if t.peek() >= 500 { Some(true) } else { None });
        assert_eq!(r, WaitResult::Done(true));
    }

    #[test]
    fn deadline_is_respected() {
        let t = FakeTimer::new(50);
        let r = wait_until(&t, 100, || -> Option<()> { None });
        assert_eq!(r, WaitResult::Timeout);
        assert!(t.peek() > 100);
    }
}
