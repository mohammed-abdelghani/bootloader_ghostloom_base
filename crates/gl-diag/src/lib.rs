//! Developer logger nucleus (docs/02-components.md + docs/01-architecture.md).
//!
//! Everything a developer needs to see *why* an experiment failed:
//! - [`blackbox::BlackBox`]: the crash-surviving ring log in reserved memory
//!   (docs/02-components.md exact record layout: ts_us + stage + level + len + text +
//!   CRC), attach/recover on the next boot, fail-safe wipe on corruption.
//! - [`logger::Logger`]: leveled events as `key=value` lines (docs/01-architecture.md)
//!   fanned out to sinks (console, Black Box).
//! - [`timeline::Timeline`]: boot stage events (docs/01-architecture.md) with durations
//!   and baseline regression comparison.
//! - [`crash::CrashCard`]: the one-page failure summary (docs/02-components.md).
//! - [`patterns`]: failure-pattern matching (contains/absent — the on-device
//!   engine per docs/02-components.md; regex stays host-only later).
//!
//! spec: docs/02-components.md + docs/01-architecture.md

#![cfg_attr(not(feature = "std"), no_std)]
extern crate alloc;

pub mod blackbox;
pub mod bounded;
pub mod crash;
pub mod heartbeat;
pub mod logger;
pub mod memtest;
pub mod patterns;
pub mod timeline;

pub use blackbox::{BB_HEADER_SIZE, BB_MAGIC, BbError, BlackBox, LogRecord};
pub use crash::CrashCard;
pub use logger::{ConsoleSink, LogSink, Logger};
pub use patterns::{FailurePattern, Severity, match_patterns};
pub use timeline::{Regression, Timeline, TimelineEntry};

/// Boot stages carried in every log record (docs/01-architecture.md, one byte on wire).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Unknown,
    S0iStub,
    S1ArchEntry,
    S2EarlyInit,
    S3Profile,
    S4Link,
    S5Arm,
    S6Load,
    S7Handoff,
    S8Guest,
    S9Return,
}

impl Stage {
    pub const fn as_u8(self) -> u8 {
        match self {
            Self::Unknown => 0,
            Self::S0iStub => 1,
            Self::S1ArchEntry => 2,
            Self::S2EarlyInit => 3,
            Self::S3Profile => 4,
            Self::S4Link => 5,
            Self::S5Arm => 6,
            Self::S6Load => 7,
            Self::S7Handoff => 8,
            Self::S8Guest => 9,
            Self::S9Return => 10,
        }
    }

    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::S0iStub,
            2 => Self::S1ArchEntry,
            3 => Self::S2EarlyInit,
            4 => Self::S3Profile,
            5 => Self::S4Link,
            6 => Self::S5Arm,
            7 => Self::S6Load,
            8 => Self::S7Handoff,
            9 => Self::S8Guest,
            10 => Self::S9Return,
            _ => Self::Unknown,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::S0iStub => "S0i",
            Self::S1ArchEntry => "S1",
            Self::S2EarlyInit => "S2",
            Self::S3Profile => "S3",
            Self::S4Link => "S4",
            Self::S5Arm => "S5",
            Self::S6Load => "S6",
            Self::S7Handoff => "S7",
            Self::S8Guest => "S8",
            Self::S9Return => "S9",
        }
    }
}

/// Log verbosity levels (docs/01-architecture.md: internal log with levels).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LogLevel {
    Debug = 0,
    Info = 1,
    Warn = 2,
    Error = 3,
}

impl LogLevel {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::Debug,
            1 => Self::Info,
            2 => Self::Warn,
            _ => Self::Error,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Debug => "debug",
            Self::Info => "info",
            Self::Warn => "warn",
            Self::Error => "error",
        }
    }
}

/// Format one event as a `key=value` line (docs/01-architecture.md style):
/// `t=<us> lvl=<level> st=<stage> ev=<event> k=v …`
pub fn format_event(
    ts_us: u64,
    stage: Stage,
    level: LogLevel,
    event: &str,
    pairs: &[(&str, &str)],
) -> alloc::string::String {
    let mut line = alloc::format!(
        "t={} lvl={} st={} ev={}",
        ts_us,
        level.name(),
        stage.name(),
        event
    );
    for (k, v) in pairs {
        line.push(' ');
        line.push_str(k);
        line.push('=');
        line.push_str(v);
    }
    line
}
