//! Session: lifecycle state machine + manifest (docs/01-architecture.md, docs/07-gl-link-and-host-tools.md).

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use crate::error::CoreError;
use crate::id::SessionId;
use crate::manifest::{PostVerify, SessionManifest, SessionOutcome, VerifyResult};
use crate::state::{SessionEvent, SessionState};

/// A GhostLoom session: state machine plus the manifest being accumulated.
pub struct Session {
    state: SessionState,
    manifest: SessionManifest,
}

impl Session {
    /// New session in INIT with an empty manifest shell.
    pub fn new(manifest: SessionManifest) -> Self {
        Self {
            state: SessionState::Init,
            manifest,
        }
    }

    /// Current lifecycle state.
    pub const fn state(&self) -> SessionState {
        self.state
    }

    /// Manifest under construction.
    pub fn manifest(&self) -> &SessionManifest {
        &self.manifest
    }

    /// Mutable manifest access (fill board/profile/images before ARM).
    pub fn manifest_mut(&mut self) -> &mut SessionManifest {
        &mut self.manifest
    }

    /// INIT -> ARMED.
    pub fn arm(&mut self) -> Result<(), CoreError> {
        self.go(SessionEvent::Arm)
    }

    /// INIT/ARMED -> ABORT.
    pub fn abort(&mut self) -> Result<(), CoreError> {
        self.go(SessionEvent::Abort)
    }

    /// ARMED -> RUNNING.
    pub fn start(&mut self) -> Result<(), CoreError> {
        self.go(SessionEvent::Start)
    }

    /// RUNNING -> EXITED.
    pub fn guest_exit(&mut self) -> Result<(), CoreError> {
        self.go(SessionEvent::GuestExit)
    }

    /// RUNNING -> CRASHED.
    pub fn guest_crash(&mut self) -> Result<(), CoreError> {
        self.go(SessionEvent::GuestCrash)
    }

    /// RUNNING -> FULL (Ghost Layer filled; `on_full` policy resolves before verify).
    pub fn layer_full(&mut self) -> Result<(), CoreError> {
        self.go(SessionEvent::LayerFull)
    }

    /// EXITED/CRASHED/FULL -> VERIFY.
    pub fn begin_verify(&mut self) -> Result<(), CoreError> {
        self.go(SessionEvent::BeginVerify)
    }

    /// VERIFY -> CLEAN and record `post_verify.result = CLEAN`.
    pub fn verify_clean(&mut self) -> Result<(), CoreError> {
        self.go(SessionEvent::VerifyClean)?;
        self.manifest.post_verify = Some(PostVerify {
            result: VerifyResult::Clean,
            details: Vec::new(),
        });
        Ok(())
    }

    /// VERIFY -> TAMPERED and record the first differing block (docs/01-architecture.md).
    pub fn verify_tampered(
        &mut self,
        first_diff_block: u64,
        mut details: Vec<String>,
    ) -> Result<(), CoreError> {
        self.go(SessionEvent::VerifyTampered)?;
        details.insert(0, format!("first_diff_block={first_diff_block}"));
        self.manifest.post_verify = Some(PostVerify {
            result: VerifyResult::Tampered,
            details,
        });
        Ok(())
    }

    /// True when the session reached a terminal state.
    pub const fn is_terminal(&self) -> bool {
        self.state.is_terminal()
    }

    fn go(&mut self, event: SessionEvent) -> Result<(), CoreError> {
        let from = self.state;
        let to = event.target();
        match from.next_on(event) {
            Some(next) => {
                self.state = next;
                self.apply_outcome(event);
                Ok(())
            }
            None => Err(CoreError::BadTransition { from, to }),
        }
    }

    fn apply_outcome(&mut self, event: SessionEvent) {
        self.manifest.outcome = match event {
            SessionEvent::Abort => Some(SessionOutcome::Aborted),
            SessionEvent::GuestExit => Some(SessionOutcome::Exited),
            SessionEvent::GuestCrash => Some(SessionOutcome::Crashed),
            SessionEvent::LayerFull => Some(SessionOutcome::Full),
            _ => self.manifest.outcome,
        };
    }
}

impl core::fmt::Debug for Session {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Session")
            .field("state", &self.state)
            .field("manifest", &self.manifest)
            .finish()
    }
}

/// Re-export for convenience: build a session id from caller entropy.
pub fn new_session_id(entropy: [u8; 16]) -> SessionId {
    SessionId::from_entropy(entropy)
}
