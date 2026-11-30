//! Crash Card (F-022, docs/09 §4): the one-page failure summary rendered in
//! the exact documented shape (examples/crash-card.txt) — session, outcome,
//! last good stage, verify result, guards, cmdline, last log lines, probable
//! causes from failure patterns, next steps.

use crate::patterns::{FailurePattern, match_patterns};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Crashed,
    Abort,
    PreflightFailed,
    Tampered,
}

impl Outcome {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Crashed => "CRASHED",
            Self::Abort => "ABORT",
            Self::PreflightFailed => "PREFLIGHT-FAIL",
            Self::Tampered => "TAMPERED",
        }
    }
}

/// Session facts supplied by the caller (gl-core owns them; the card renders).
#[derive(Debug, Clone, Default)]
pub struct CrashContext<'a> {
    pub board: &'a str,
    pub profile_hash: &'a str,
    pub maturity: &'a str,
    /// Last successfully reached stage event + its timestamp (ms display).
    pub last_good: Option<(&'a str, u64)>,
    /// e.g. `CLEAN (boot, system)`.
    pub verify: &'a str,
    pub guard_levels: &'a str,
    pub exposure: &'a str,
    pub cmdline: &'a str,
    /// Guest-side captured lines (ramoops/UART) merged after the Black Box tail.
    pub guest_lines: &'a [String],
    /// How many log lines to include (spec: last 20).
    pub tail_lines: usize,
}

/// The rendered one-pager (matches docs/examples/crash-card.txt shape).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrashCard {
    pub text: String,
    pub matched_patterns: Vec<String>,
}

/// Build the card: match patterns over Black Box + guest lines, take the tail,
/// render.
// spec: 09-diag §4 (fields) + §5 (probable causes from patterns)
pub fn build(
    session_id: &[u8; 16],
    outcome: Outcome,
    ctx: &CrashContext<'_>,
    bb_lines: &[String],
    patterns: &[FailurePattern],
) -> CrashCard {
    let session_hex: String = session_id
        .iter()
        .take(4)
        .map(|b| format!("{b:02x}"))
        .collect();

    let mut all_lines: Vec<&String> = bb_lines.iter().chain(ctx.guest_lines.iter()).collect();
    let tail_n = if ctx.tail_lines == 0 {
        20
    } else {
        ctx.tail_lines
    };
    let start = all_lines.len().saturating_sub(tail_n);
    let tail: Vec<String> = all_lines.drain(start..).cloned().collect();

    let refs: Vec<String> = tail.clone();
    let matched = match_patterns(patterns, &refs);

    let mut text = String::new();
    text.push_str(&format!(
        "Crash Card — session {session_hex}  outcome={}\n",
        outcome.as_str()
    ));
    text.push_str(&format!(
        "Board           : {}   profile={}   maturity={}\n",
        ctx.board, ctx.profile_hash, ctx.maturity
    ));
    match ctx.last_good {
        Some((stage, t_ms)) => {
            text.push_str(&format!("Last good stage : {stage}  (t={t_ms} ms)\n"))
        }
        None => text.push_str("Last good stage : none\n"),
    }
    text.push_str(&format!("Verify          : {}\n", ctx.verify));
    text.push_str(&format!(
        "Guard levels    : {}   exposure={}\n",
        ctx.guard_levels, ctx.exposure
    ));
    text.push_str(&format!("cmdline         : {}\n", ctx.cmdline));
    text.push('\n');
    text.push_str("Last log lines:\n");
    for l in &tail {
        text.push_str("  ");
        text.push_str(l);
        text.push('\n');
    }
    text.push('\n');

    let mut ids = Vec::new();
    if matched.is_empty() {
        text.push_str("Probable causes: (none matched — attach the log to the session)\n");
    } else {
        text.push_str("Probable causes:\n");
        for (i, p) in matched.iter().enumerate() {
            text.push_str(&format!("  {}. [{}] {}\n", i + 1, p.id, p.title));
            for c in &p.causes {
                text.push_str(&format!("     - {c}\n"));
            }
            ids.push(p.id.clone());
        }
        text.push('\n');
        text.push_str("Next steps:\n");
        for p in &matched {
            for s in &p.suggestions {
                text.push_str(&format!("  - {s}\n"));
            }
        }
    }
    CrashCard {
        text,
        matched_patterns: ids,
    }
}
