//! Host tests for gl-core sessions/manifest/state machine.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use gl_core::{
    CoreError, ImageDigest, PreVerifyEntry, Session, SessionId, SessionManifest, SessionOutcome,
    SessionState, VerifyResult,
};
use gl_profile::{Exposure, GuardLevel};

fn manifest() -> SessionManifest {
    let mut m = SessionManifest::new(SessionId::from_entropy([0x00; 16]), Exposure::M0);
    m.created = String::from("2026-12-01T00:00:00Z");
    m.board = String::from("qemu-virt-aarch64");
    m.profile_hash = String::from("sha256:deadbeef");
    m.guard_levels = vec![GuardLevel::G0, GuardLevel::G1];
    m.images.insert(
        String::from("kernel"),
        ImageDigest {
            sha256: String::from("aa"),
            size: 24,
        },
    );
    m.cmdline = String::from("console=ttyAMA0 root=/dev/ram0");
    m.pre_verify.push(PreVerifyEntry {
        partition: String::from("rootfs"),
        crc32c: 0x1a2b_3c4d,
        sha256: None,
    });
    m.timeline_ms.insert(String::from("S7.handoff"), 910);
    m
}

// spec: docs/01-architecture.md + docs/07-gl-link-and-host-tools.md (session manifest fields)
#[test]
fn session_id_is_uuidv4_and_roundtrips() {
    let id = SessionId::from_entropy([0x00; 16]);
    assert_eq!(id.to_string(), "00000000-0000-4000-8000-000000000000");
    assert_eq!(SessionId::parse(&id.to_string()), Ok(id));
    assert!(SessionId::parse("00000000-0000-0000-8000-000000000000").is_err());
    assert!(SessionId::parse("not-a-uuid").is_err());
}

// spec: docs/01-architecture.md (INIT->ARMED->RUNNING->EXITED->VERIFY->CLEAN)
#[test]
fn clean_session_lifecycle_and_manifest() {
    let mut s = Session::new(manifest());
    assert_eq!(s.state(), SessionState::Init);
    s.arm().unwrap();
    assert_eq!(s.state(), SessionState::Armed);
    s.start().unwrap();
    assert_eq!(s.state(), SessionState::Running);
    s.guest_exit().unwrap();
    assert_eq!(s.state(), SessionState::Exited);
    s.begin_verify().unwrap();
    assert_eq!(s.state(), SessionState::Verify);
    s.verify_clean().unwrap();
    assert_eq!(s.state(), SessionState::Clean);
    assert!(s.is_terminal());

    let m = s.manifest();
    assert_eq!(m.outcome, Some(SessionOutcome::Exited));
    let pv = m.post_verify.as_ref().unwrap();
    assert_eq!(pv.result, VerifyResult::Clean);

    let yaml = m.to_yaml();
    assert!(yaml.contains("session_id: 00000000-0000-4000-8000-000000000000"));
    assert!(yaml.contains("board: qemu-virt-aarch64"));
    assert!(yaml.contains("guard_levels: [G0, G1]"));
    assert!(yaml.contains("exposure: M0"));
    assert!(yaml.contains("cmdline: \"console=ttyAMA0 root=/dev/ram0\""));
    assert!(yaml.contains("crc32c: \"0x1a2b3c4d\""));
    assert!(yaml.contains("result: CLEAN"));
    assert!(yaml.contains("outcome: EXITED"));
    assert!(yaml.contains("timeline_ms: {S7.handoff: 910}"));
}

// spec: docs/01-architecture.md (invalid transitions are rejected)
#[test]
fn invalid_transition_is_typed_error() {
    let mut s = Session::new(manifest());
    s.arm().unwrap();
    s.start().unwrap();
    let err = s.verify_clean().unwrap_err();
    assert_eq!(
        err,
        CoreError::BadTransition {
            from: SessionState::Running,
            to: SessionState::Clean,
        }
    );
}

// spec: docs/01-architecture.md (CRASHED -> VERIFY -> TAMPERED with first diff block)
#[test]
fn tampered_session_records_first_diff_block() {
    let mut s = Session::new(manifest());
    s.arm().unwrap();
    s.start().unwrap();
    s.guest_crash().unwrap();
    s.begin_verify().unwrap();
    s.verify_tampered(0x1234, vec![String::from("boot changed")])
        .unwrap();
    assert_eq!(s.state(), SessionState::Tampered);
    let pv = s.manifest().post_verify.as_ref().unwrap();
    assert_eq!(pv.result, VerifyResult::Tampered);
    assert_eq!(pv.details[0], "first_diff_block=4660");
    assert_eq!(s.manifest().outcome, Some(SessionOutcome::Crashed));
}

// spec: docs/01-architecture.md (FULL resolves through on_full before VERIFY)
#[test]
fn full_session_can_still_verify() {
    let mut s = Session::new(manifest());
    s.arm().unwrap();
    s.start().unwrap();
    s.layer_full().unwrap();
    assert_eq!(s.state(), SessionState::Full);
    s.begin_verify().unwrap();
    s.verify_clean().unwrap();
    assert_eq!(s.state(), SessionState::Clean);
    assert_eq!(s.manifest().outcome, Some(SessionOutcome::Full));
}

// spec: docs/01-architecture.md (INIT -> ABORT terminal)
#[test]
fn abort_is_terminal() {
    let mut s = Session::new(manifest());
    s.abort().unwrap();
    assert_eq!(s.state(), SessionState::Aborted);
    assert!(s.is_terminal());
    assert_eq!(s.manifest().outcome, Some(SessionOutcome::Aborted));
    assert!(s.arm().is_err());
}
