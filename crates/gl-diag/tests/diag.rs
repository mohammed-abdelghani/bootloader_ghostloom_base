//! gl-diag nucleus tests: Black Box ring/survival/corruption, logger levels,
//! failure patterns (examples fixture), crash card shape.
//! spec: docs/02-components.md + docs/01-architecture.md

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::vec::Vec;

use gl_diag::blackbox::BlackBox;
use gl_diag::crash::{CrashContext, Outcome, build};
use gl_diag::patterns::{load_yaml, match_patterns};
use gl_diag::{BB_HEADER_SIZE, LogLevel, Logger, Stage};

fn ok<T, E: std::fmt::Debug>(r: Result<T, E>, what: &str) -> T {
    match r {
        Ok(v) => v,
        Err(e) => panic!("{what}: {e:?}"),
    }
}

fn push(bb: &mut BlackBox, ts: u64, stage: Stage, level: LogLevel, text: &str) {
    ok(bb.push(ts, stage, level, text), "push");
}

const BS: usize = 4096;

#[test]
fn blackbox_push_read_and_fields() {
    let mut region = vec![0u8; BS];
    let mut bb = ok(BlackBox::attach_or_init(&mut region, [7; 16]), "attach");
    push(
        &mut bb,
        100,
        Stage::S1ArchEntry,
        LogLevel::Info,
        "S1.entry done",
    );
    push(
        &mut bb,
        200,
        Stage::S2EarlyInit,
        LogLevel::Warn,
        "S2 dtb missing /memory",
    );
    let records = bb.read_all();
    assert_eq!(records.len(), 2);
    assert_eq!(records[0].ts_us, 100);
    assert_eq!(records[0].stage, Stage::S1ArchEntry);
    assert_eq!(records[0].level, LogLevel::Info);
    assert_eq!(records[1].level, LogLevel::Warn);
}

#[test]
fn blackbox_wraps_and_keeps_newest() {
    let mut region = vec![0u8; BS];
    let mut bb = ok(BlackBox::attach_or_init(&mut region, [1; 16]), "attach");
    // entry area = 4096-64 = 4032; records ~ 12+12+4 = 28 B → wrap forces trim
    for i in 0..400u64 {
        push(
            &mut bb,
            i * 10,
            Stage::S2EarlyInit,
            LogLevel::Info,
            "evt ABCDEFGH",
        );
    }
    let records = bb.read_all();
    assert!(records.len() < 400, "wrap must drop the oldest");
    assert_eq!(
        records.last().unwrap_or_else(|| panic!("empty")).ts_us,
        3990
    );
    let mut prev = 0u64;
    for r in &records {
        assert!(r.ts_us >= prev, "records must be time-ordered");
        prev = r.ts_us;
    }
}

#[test]
fn blackbox_survives_reset_simulation() {
    let mut region = vec![0u8; BS];
    {
        let mut bb = ok(BlackBox::attach_or_init(&mut region, [9; 16]), "attach");
        push(&mut bb, 1, Stage::S5Arm, LogLevel::Info, "guard armed");
        push(
            &mut bb,
            2,
            Stage::S7Handoff,
            LogLevel::Info,
            "handoff at t=2",
        );
    }
    // "warm reset": the region bytes persist; re-attach on the next boot
    let mut region2 = Vec::from(&region[..]);
    let mut bb = ok(BlackBox::attach_or_init(&mut region2, [9; 16]), "re-attach");
    let records = bb.read_all();
    assert_eq!(records.len(), 2);
    assert_eq!(records[1].text, "handoff at t=2");
}

#[test]
fn blackbox_corruption_is_wiped_fail_safe() {
    let mut region = vec![0u8; BS];
    {
        let mut bb = ok(BlackBox::attach_or_init(&mut region, [3; 16]), "attach");
        push(&mut bb, 5, Stage::S6Load, LogLevel::Error, "image bad");
    }
    // corrupt the header CRC
    region[61] ^= 0xFF;
    let mut bb = ok(
        BlackBox::attach_or_init(&mut region, [3; 16]),
        "attach after corrupt",
    );
    assert!(
        bb.read_all().is_empty(),
        "corrupt box must be wiped, not trusted"
    );
    // and the box works again afterwards
    push(
        &mut bb,
        6,
        Stage::S1ArchEntry,
        LogLevel::Info,
        "fresh after wipe",
    );
    assert_eq!(bb.read_all().len(), 1);
}

#[test]
fn blackbox_torn_record_does_not_hide_the_rest() {
    let mut region = vec![0u8; BS];
    let mut bb = ok(BlackBox::attach_or_init(&mut region, [4; 16]), "attach");
    for i in 0..10u64 {
        push(
            &mut bb,
            i,
            Stage::S2EarlyInit,
            LogLevel::Info,
            "payload AAAAAAAAAA",
        );
    }
    // tear one byte inside the middle record's text
    let mid = BB_HEADER_SIZE + 40;
    region[mid] ^= 0xFF;
    let mut bb = ok(BlackBox::attach_or_init(&mut region, [4; 16]), "re-attach");
    let records = bb.read_all();
    assert!(
        records.len() >= 8,
        "most records must survive a torn frame, got {}",
        records.len()
    );
}

#[test]
fn logger_filters_levels_and_feeds_blackbox() {
    let mut region = vec![0u8; BS];
    let bb = ok(BlackBox::attach_or_init(&mut region, [2; 16]), "attach");
    let mut logger = Logger::new(LogLevel::Warn).with_blackbox(bb);
    logger.info(1, Stage::S2EarlyInit, "quiet", &[("k", "v")]);
    logger.warn(2, Stage::S5Arm, "full_warning", &[("used_pct", "92")]);
    logger.error(3, Stage::S6Load, "preflight_fail", &[("code", "PF-002")]);
    let bb = match logger.blackbox() {
        Some(bb) => bb,
        None => panic!("bb missing"),
    };
    let records = bb.read_all();
    assert_eq!(records.len(), 2, "info filtered below Warn minimum");
    assert!(records[0].text.contains("ev=full_warning used_pct=92"));
}

#[test]
fn patterns_match_contains_absent_and_stage() {
    // the documented fixture (examples/failure-pattern.yaml)
    let yaml = r#"
- id: FP-012
  title: root device not found
  match:
    contains: ["VFS: Cannot open root device"]
  severity: fatal
  causes: ["initrd not declared"]
  suggestions: ["check linux,initrd-start/end"]
  applies_to: all
- id: FP-031
  title: no kernel output
  match:
    contains: ["S7.handoff"]
    absent: ["Booting Linux"]
  severity: warn
  causes: ["earlycon mismatch"]
  suggestions: ["add earlycon to cmdline"]
  applies_to: all
"#;
    let patterns = ok(load_yaml(yaml), "load");
    assert_eq!(patterns.len(), 2);

    // FP-012 fires
    let lines: Vec<String> = vec![String::from(
        "t=1 lvl=error st=S8 ev=guest VFS: Cannot open root device",
    )];
    let m = match_patterns(&patterns, &lines);
    assert_eq!(
        m.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
        vec!["FP-012"]
    );

    // FP-031: contains S7.handoff AND absent Booting Linux
    let lines: Vec<String> = vec![
        String::from("t=9 lvl=info st=S7 ev=S7.handoff"),
        String::from("t=10 lvl=info st=S8 ev=guest (silence)"),
    ];
    let m = match_patterns(&patterns, &lines);
    assert_eq!(
        m.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
        vec!["FP-031"]
    );

    // Booting Linux present → FP-031 must NOT fire
    let lines: Vec<String> = vec![
        String::from("t=9 lvl=info st=S7 ev=S7.handoff"),
        String::from("Booting Linux on physical CPU 0x0"),
    ];
    let m = match_patterns(&patterns, &lines);
    assert!(m.is_empty());
}

#[test]
fn crash_card_renders_documented_shape() {
    let yaml = r#"
- id: FP-012
  title: لم يُعثر على root device
  match:
    contains: ["VFS: Cannot open root device"]
  severity: fatal
  causes: ["initrd غير معلن في /chosen أو لم يُحمَّل"]
  suggestions: ["تأكد من linux,initrd-start/end"]
  applies_to: all
"#;
    let patterns = ok(load_yaml(yaml), "load");
    let bb_lines: Vec<String> = vec![
        String::from("t=912 lvl=info st=S8 ev=guest Booting Linux on physical CPU 0x0"),
        String::from("t=1402 lvl=error st=S8 ev=guest VFS: Cannot open root device \"(null)\""),
    ];
    let guest: Vec<String> = vec![String::from(
        "[    1.403] Kernel panic - not syncing: VFS: Unable to mount root fs",
    )];
    let ctx = CrashContext {
        board: "qemu-virt-aarch64",
        profile_hash: "sha256:abcd",
        maturity: "experimental",
        last_good: Some(("S7.handoff", 910)),
        verify: "CLEAN (rootfs)",
        guard_levels: "G0, G1",
        exposure: "M0",
        cmdline: "console=ttyAMA0 earlycon root=/dev/ram0",
        guest_lines: &guest,
        tail_lines: 20,
    };
    let card = build(
        &[0x3f, 0x2a, 0x9c, 0x1e, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        Outcome::Crashed,
        &ctx,
        &bb_lines,
        &patterns,
    );
    assert!(
        card.text
            .contains("Crash Card — session 3f2a9c1e  outcome=CRASHED")
    );
    assert!(
        card.text
            .contains("Last good stage: S7.handoff  (t=910 ms)")
    );
    assert!(card.text.contains("[FP-012]"));
    assert!(card.text.contains("تأكد من linux,initrd-start/end"));
    assert_eq!(card.matched_patterns, vec![String::from("FP-012")]);
}
