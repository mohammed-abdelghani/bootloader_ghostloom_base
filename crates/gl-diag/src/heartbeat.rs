//! Heartbeat dead-man switch nucleus (docs/01-architecture.md): the host sends
//! periodic heartbeats over GL-Link; if none arrive within `deadline_us`, the
//! session must end automatically — a lost host must never leave an
//! unsupervised experiment running.
//!
//! spec: docs/01-architecture.md (Heartbeat Dead-man Switch)

/// Dead-man switch state: `beat` refreshes, `expired` decides.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heartbeat {
    deadline_us: u64,
    last_beat_us: u64,
}

impl Heartbeat {
    /// `deadline_us` is the silence window after which the session ends.
    pub fn new(deadline_us: u64) -> Self {
        Self {
            deadline_us,
            last_beat_us: 0,
        }
    }

    /// Host heartbeat at `now_us` (monotonic µs).
    pub fn beat(&mut self, now_us: u64) {
        self.last_beat_us = now_us;
    }

    /// True when no heartbeat arrived within the deadline. A deadline of 0
    /// disables the switch (docs/01-architecture.md: optional feature, off by default).
    pub fn expired(&self, now_us: u64) -> bool {
        if self.deadline_us == 0 {
            return false;
        }
        now_us.saturating_sub(self.last_beat_us) > self.deadline_us
    }

    /// µs of silence so far.
    pub fn silence_us(&self, now_us: u64) -> u64 {
        now_us.saturating_sub(self.last_beat_us)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expires_after_deadline_and_beats_reset() {
        let mut hb = Heartbeat::new(1_000_000);
        hb.beat(0);
        assert!(!hb.expired(999_999));
        assert!(hb.expired(1_000_001));
        hb.beat(1_000_002);
        assert!(!hb.expired(2_000_000));
        assert_eq!(hb.silence_us(1_500_000), 499_998);
    }

    #[test]
    fn zero_deadline_disables() {
        let hb = Heartbeat::new(0);
        assert!(!hb.expired(u64::MAX));
    }
}
