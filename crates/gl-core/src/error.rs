//! Typed errors for gl-core (CONTRIBUTING.md: no unwrap/expect).

use crate::state::SessionState;

/// Errors raised by session id parsing and lifecycle transitions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoreError {
    /// Session id is not a hyphenated UUIDv4 string.
    InvalidSessionId,
    /// Lifecycle event is not allowed from the current state (docs/01-architecture.md).
    BadTransition {
        /// State the session was in.
        from: SessionState,
        /// State the event would have produced.
        to: SessionState,
    },
}

impl core::fmt::Display for CoreError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::InvalidSessionId => f.write_str("invalid session id (expected UUIDv4)"),
            Self::BadTransition { from, to } => {
                core::write!(
                    f,
                    "bad session transition: {} -> {}",
                    from.as_str(),
                    to.as_str()
                )
            }
        }
    }
}
