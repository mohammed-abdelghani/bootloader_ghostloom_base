//! Session lifecycle state machine (docs/01-architecture.md).

/// Session lifecycle states. Names match the spec table exactly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionState {
    /// Profile loaded and pre-flight running.
    Init,
    /// Guards armed and pre-verify done, ready to run.
    Armed,
    /// Guest is executing under the Ghost Layer.
    Running,
    /// Guest crashed or watchdog fired; log and crash card are saved.
    Crashed,
    /// Guest exited cleanly.
    Exited,
    /// Ghost Layer filled; resolution follows the configured `on_full` policy.
    Full,
    /// Post-verify in progress.
    Verify,
    /// Post-verify passed.
    Clean,
    /// Post-verify found a difference; blocks promote and alerts the developer.
    Tampered,
    /// Session aborted before or during arm/run.
    Aborted,
}

impl SessionState {
    /// Spec spelling (uppercase) used in manifests and logs.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Init => "INIT",
            Self::Armed => "ARMED",
            Self::Running => "RUNNING",
            Self::Crashed => "CRASHED",
            Self::Exited => "EXITED",
            Self::Full => "FULL",
            Self::Verify => "VERIFY",
            Self::Clean => "CLEAN",
            Self::Tampered => "TAMPERED",
            Self::Aborted => "ABORT",
        }
    }

    /// Parse a spec-spelled state name.
    pub fn from_word(s: &str) -> Option<Self> {
        match s {
            "INIT" => Some(Self::Init),
            "ARMED" => Some(Self::Armed),
            "RUNNING" => Some(Self::Running),
            "CRASHED" => Some(Self::Crashed),
            "EXITED" => Some(Self::Exited),
            "FULL" => Some(Self::Full),
            "VERIFY" => Some(Self::Verify),
            "CLEAN" => Some(Self::Clean),
            "TAMPERED" => Some(Self::Tampered),
            "ABORT" => Some(Self::Aborted),
            _ => None,
        }
    }

    /// Terminal states have no outgoing transitions.
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Clean | Self::Tampered | Self::Aborted)
    }

    /// Allowed next state for `event`, or `None` when the transition is invalid.
    // spec: docs/01-architecture.md (session lifecycle table)
    pub const fn next_on(self, event: SessionEvent) -> Option<Self> {
        match (self, event) {
            (Self::Init, SessionEvent::Arm) => Some(Self::Armed),
            (Self::Init, SessionEvent::Abort) => Some(Self::Aborted),
            (Self::Armed, SessionEvent::Start) => Some(Self::Running),
            (Self::Armed, SessionEvent::Abort) => Some(Self::Aborted),
            (Self::Running, SessionEvent::GuestExit) => Some(Self::Exited),
            (Self::Running, SessionEvent::GuestCrash) => Some(Self::Crashed),
            (Self::Running, SessionEvent::LayerFull) => Some(Self::Full),
            (Self::Exited | Self::Crashed | Self::Full, SessionEvent::BeginVerify) => {
                Some(Self::Verify)
            }
            (Self::Verify, SessionEvent::VerifyClean) => Some(Self::Clean),
            (Self::Verify, SessionEvent::VerifyTampered) => Some(Self::Tampered),
            _ => None,
        }
    }
}

/// Lifecycle events accepted by [`SessionState::next_on`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionEvent {
    /// INIT -> ARMED (guards armed, pre-verify done).
    Arm,
    /// INIT/ARMED -> ABORT.
    Abort,
    /// ARMED -> RUNNING (guest started).
    Start,
    /// RUNNING -> EXITED.
    GuestExit,
    /// RUNNING -> CRASHED.
    GuestCrash,
    /// RUNNING -> FULL (Ghost Layer filled; `on_full` policy resolves before verify).
    LayerFull,
    /// EXITED/CRASHED/FULL -> VERIFY.
    BeginVerify,
    /// VERIFY -> CLEAN.
    VerifyClean,
    /// VERIFY -> TAMPERED.
    VerifyTampered,
}

impl SessionEvent {
    /// State this event produces when the transition is valid.
    pub const fn target(self) -> SessionState {
        match self {
            Self::Arm => SessionState::Armed,
            Self::Abort => SessionState::Aborted,
            Self::Start => SessionState::Running,
            Self::GuestExit => SessionState::Exited,
            Self::GuestCrash => SessionState::Crashed,
            Self::LayerFull => SessionState::Full,
            Self::BeginVerify => SessionState::Verify,
            Self::VerifyClean => SessionState::Clean,
            Self::VerifyTampered => SessionState::Tampered,
        }
    }
}
