//! Boot Timeline (docs/01-architecture.md + docs/02-components.md): stage events with
//! timestamps, durations, and baseline regression comparison for
//! `gl ci --baseline` (phase 3 integration; the format is `key=value` text).

use crate::Stage;
use alloc::string::String;
use alloc::vec::Vec;

/// One timeline event: `S2.console_up t=1203`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelineEntry {
    pub stage: Stage,
    pub event: String,
    pub t_us: u64,
}

/// A regression against the baseline: an event whose cumulative time from
/// session start exceeded the baseline by more than the tolerance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Regression {
    pub event: String,
    pub now_us: u64,
    pub baseline_us: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Timeline {
    pub entries: Vec<TimelineEntry>,
}

impl Timeline {
    pub fn new() -> Self {
        Self::default()
    }

    /// Record an event (e.g. `S1.entry`, `S2.console_up`, `S7.handoff`).
    // spec: docs/01-architecture.md (timeline event names) + docs/02-components.md
    pub fn mark(&mut self, stage: Stage, event: &str, t_us: u64) {
        self.entries.push(TimelineEntry {
            stage,
            event: String::from(event),
            t_us,
        });
    }

    /// Total elapsed time from the first event.
    pub fn total_us(&self) -> Option<u64> {
        let first = self.entries.first()?.t_us;
        let last = self.entries.last()?.t_us;
        Some(last.saturating_sub(first))
    }

    /// Cumulative time of each event from session start (t0 = first entry).
    pub fn cumulative(&self) -> Vec<(String, u64)> {
        let Some(t0) = self.entries.first().map(|e| e.t_us) else {
            return Vec::new();
        };
        self.entries
            .iter()
            .map(|e| (e.event.clone(), e.t_us.saturating_sub(t0)))
            .collect()
    }

    /// Events slower than the baseline by more than `tolerance_pct`.
    // spec: docs/02-components.md (تنبيه الانحدار عن الخط المرجعي)
    pub fn regressions(&self, baseline: &Timeline, tolerance_pct: u32) -> Vec<Regression> {
        let mut out = Vec::new();
        let base: Vec<(String, u64)> = baseline.cumulative();
        for (event, now) in self.cumulative() {
            if let Some((_, base_us)) = base.iter().find(|(e, _)| *e == event) {
                let limit = base_us.saturating_mul(100 + tolerance_pct as u64) / 100;
                if now > limit {
                    out.push(Regression {
                        event,
                        now_us: now,
                        baseline_us: *base_us,
                    });
                }
            }
        }
        out
    }

    /// Serialize as `ev=<name> t=<us> st=<stage>` lines (the baseline format).
    pub fn to_lines(&self) -> Vec<String> {
        self.entries
            .iter()
            .map(|e| alloc::format!("ev={} t={} st={}", e.event, e.t_us, e.stage.name()))
            .collect()
    }

    /// Parse back the `to_lines` format (baseline files).
    pub fn from_lines(lines: &[&str]) -> Self {
        let mut t = Self::new();
        for line in lines {
            let mut ev = None;
            let mut ts = None;
            let mut st = Stage::Unknown;
            for tok in line.split_whitespace() {
                if let Some(v) = tok.strip_prefix("ev=") {
                    ev = Some(String::from(v));
                } else if let Some(v) = tok.strip_prefix("t=") {
                    ts = v.parse::<u64>().ok();
                } else if let Some(v) = tok.strip_prefix("st=") {
                    st = (0..=255u8)
                        .find(|&n| Stage::from_u8(n).name() == v)
                        .map(Stage::from_u8)
                        .unwrap_or(Stage::Unknown);
                }
            }
            if let (Some(ev), Some(ts)) = (ev, ts) {
                t.entries.push(TimelineEntry {
                    stage: st,
                    event: ev,
                    t_us: ts,
                });
            }
        }
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cumulative_and_regressions() {
        let mut base = Timeline::new();
        base.mark(Stage::S1ArchEntry, "S1.entry", 0);
        base.mark(Stage::S2EarlyInit, "S2.console_up", 100);
        base.mark(Stage::S7Handoff, "S7.handoff", 900);

        let mut now = Timeline::new();
        now.mark(Stage::S1ArchEntry, "S1.entry", 0);
        now.mark(Stage::S2EarlyInit, "S2.console_up", 110);
        now.mark(Stage::S7Handoff, "S7.handoff", 2000); // regression

        let regs = now.regressions(&base, 20);
        assert_eq!(regs.len(), 1);
        assert_eq!(regs[0].event, "S7.handoff");
        assert_eq!(regs[0].now_us, 2000);
        assert_eq!(now.total_us(), Some(2000));
    }

    #[test]
    fn lines_roundtrip() {
        let mut t = Timeline::new();
        t.mark(Stage::S1ArchEntry, "S1.entry", 0);
        t.mark(Stage::S6Load, "S6.images_loaded", 500);
        let lines = t.to_lines();
        let back = Timeline::from_lines(&lines.iter().map(String::as_str).collect::<Vec<&str>>());
        assert_eq!(back, t);
    }
}
