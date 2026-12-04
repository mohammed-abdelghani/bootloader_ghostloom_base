//! Leveled logger (docs/01-architecture.md: internal log with levels, fanned out to the
//! console, Black Box, and later GL-Link). Events are `key=value` lines
//! (docs/01-architecture.md) so they are greppable on the host and compact on device.

use crate::blackbox::BlackBox;
use crate::{LogLevel, Stage, format_event};
use alloc::boxed::Box;
use alloc::vec::Vec;
use gl_hal::Console;

/// One log output. Lines arrive pre-formatted, newline-free.
pub trait LogSink {
    fn write_line(&mut self, line: &str);
}

/// Console sink (write + CRLF; console write is blocking — acceptable for
/// bring-up volumes, docs/02-components.md).
pub struct ConsoleSink {
    console: Box<dyn Console>,
}

impl ConsoleSink {
    pub fn new(console: Box<dyn Console>) -> Self {
        Self { console }
    }
}

impl LogSink for ConsoleSink {
    fn write_line(&mut self, line: &str) {
        let mut out = Vec::with_capacity(line.len() + 2);
        out.extend_from_slice(line.as_bytes());
        out.extend_from_slice(b"\r\n");
        self.console.write(&out);
    }
}

/// Fan-out logger with a minimum level filter. The Black Box receives a
/// structured record (ts/stage/level preserved, docs/02-components.md record layout);
/// the console receives the formatted `key=value` line (docs/01-architecture.md).
pub struct Logger {
    min_level: LogLevel,
    console: Option<Box<dyn LogSink>>,
    bb: Option<BlackBox>,
}

impl Logger {
    pub fn new(min_level: LogLevel) -> Self {
        Self {
            min_level,
            console: None,
            bb: None,
        }
    }

    pub fn with_console(mut self, sink: ConsoleSink) -> Self {
        self.console = Some(Box::new(sink));
        self
    }

    pub fn with_blackbox(mut self, bb: BlackBox) -> Self {
        self.bb = Some(bb);
        self
    }

    pub fn blackbox(&mut self) -> Option<&mut BlackBox> {
        self.bb.as_mut()
    }

    /// Log one event at `level` if it passes the filter.
    pub fn log(
        &mut self,
        ts_us: u64,
        stage: Stage,
        level: LogLevel,
        event: &str,
        pairs: &[(&str, &str)],
    ) {
        if level < self.min_level {
            return;
        }
        let line = format_event(ts_us, stage, level, event, pairs);
        if let Some(console) = &mut self.console {
            console.write_line(&line);
        }
        if let Some(bb) = &mut self.bb {
            let _ = bb.push(ts_us, stage, level, &line);
        }
    }

    pub fn info(&mut self, ts_us: u64, stage: Stage, event: &str, pairs: &[(&str, &str)]) {
        self.log(ts_us, stage, LogLevel::Info, event, pairs);
    }

    pub fn warn(&mut self, ts_us: u64, stage: Stage, event: &str, pairs: &[(&str, &str)]) {
        self.log(ts_us, stage, LogLevel::Warn, event, pairs);
    }

    pub fn error(&mut self, ts_us: u64, stage: Stage, event: &str, pairs: &[(&str, &str)]) {
        self.log(ts_us, stage, LogLevel::Error, event, pairs);
    }
}
