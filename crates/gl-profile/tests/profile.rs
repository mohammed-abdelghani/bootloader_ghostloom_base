#![allow(clippy::unwrap_used, clippy::expect_used)]

//! gl-profile tests: loader, lint rules L-001…L-020,.glp roundtrip.
//! spec: docs/06-device-profile-reference.md

use std::vec::Vec;

use gl_profile::{LintSeverity, Profile, ProfileError, glp, lint_profile};

const PHONE: &str = r##"
profile_version: 1
device: {name: acme-phone-x1, vendor: acme, soc: xyz1000, arch: aarch64}
maturity: experimental
entry: {load_addr: 0x80000000, el: EL2, dtb_in_x0: true, mmu_on_entry: unknown}
memory:
  ram: [{base: 0x80000000, size: 2GiB}]
  image_addrs: {kernel: 0x80200000, dtb: 0x8f000000, initrd: 0x88000000}
console:
  primary: {type: pl011, base: 0x10090000, baud: 115200, inherited: true}
storage:
  - id: emmc0
    type: mmc
    base: 0x1000f000
    internal: true
    partitions:
      - {name: boot, role: boot, protected: true}
      - {name: system, role: system, protected: true}
      - {name: data, role: data, protected: true}
ghost: {exposure: M0, guard_levels: [G0, G1], ram_budget: 25%, on_full: snapshot-abort, verify_scope: [boot, system], export_snapshot: [serial]}
guard:
  levels: [G0, G1]
  dtb_rules: {disable_nodes: ["/soc/mmc@1000f000"]}
risk_map:
  forbidden: [efuse, otp, rpmb, bootloader, calibration]
  watch: [pmic, clock-ctrl]
  safe: [uart0]
hw_touch_allowlist:
  - {base: 0x10090000, size: 0x1000, class: T1, owner: uart0}
link: {order: [uart, usb-cdc]}
capabilities: {dram_retention: false, el2_available: true, wp_temporary: false, usb_gadget: true, iommu: false}
display:
  framebuffer: {base: 0x90000000, width: 1080, height: 2400, stride: 4320, format: xrgb8888}   # UNVERIFIED: panel mode from datasheet
  flush: {type: none}
input:
  keys:
    vol_up: {type: gpio, base: 0x10010000, pin: 5, active_low: true}   # UNVERIFIED: GPIO map
    vol_down: {type: gpio, base: 0x10010000, pin: 6, active_low: true}
    power: {type: pmic-read, sid: 0, addr: 0x1014}                     # UNVERIFIED: PMIC register
boot_key: {key: vol_up, timeout_ms: 2000, detect_held: false, show_message: true, language: ar}
install:
  modes: [T, I]
  allowed_partitions: [boot]
  forbidden_partitions: [xbl, abl, aboot, lk, preloader, modem, persist, efs]
  max_extra_size: 8MiB
  min_battery_percent: 50
boot_image: {header_versions: [4], kernel_in: boot, dtb_in: vendor_boot, ramdisk_in: init_boot}
ui: {default_language: ar, rtl: true, theme: dark, accent: "#7C5CFF", reduced_motion: false}
"##;

/// Strip every `# UNVERIFIED …` comment so the roundtrip fixture has no tags.
fn strip_unverified(src: &str) -> String {
    src.lines()
        .map(|l| match l.find('#') {
            Some(i) if l[i..].contains("UNVERIFIED") => l[..i].trim_end().to_string(),
            _ => l.to_string(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn load(src: &str) -> Profile {
    match Profile::from_yaml_str(src) {
        Ok(p) => p,
        Err(e) => panic!("failed to load: {e}"),
    }
}

fn load_err(src: &str) -> ProfileError {
    match Profile::from_yaml_str(src) {
        Ok(_) => panic!("expected load failure"),
        Err(e) => e,
    }
}

fn must<T, E: std::fmt::Debug>(r: Result<T, E>, what: &str) -> T {
    match r {
        Ok(v) => v,
        Err(e) => panic!("{what}: {e:?}"),
    }
}

fn errors_of(p: &Profile) -> Vec<String> {
    lint_profile(p)
        .into_iter()
        .filter(|f| f.severity == LintSeverity::Error)
        .map(|f| format!("{}: {}", f.rule, f.message))
        .collect()
}

#[test]
fn phone_profile_lints_clean_with_unverified_warnings() {
    let p = load(PHONE);
    let findings = lint_profile(&p);
    assert!(
        errors_of(&p).is_empty(),
        "unexpected errors: {:?}",
        errors_of(&p)
    );
    assert!(
        findings
            .iter()
            .any(|f| f.rule == "L-013" && f.severity == LintSeverity::Warning),
        "UNVERIFIED values must produce an L-013 warning"
    );
    assert_eq!(p.unverified.len(), 3);
    assert_eq!(p.device.name, "acme-phone-x1");
    assert_eq!(
        p.memory.ram[0].size,
        2 * (1 << 30),
        "2GiB must parse to bytes"
    );
    assert_eq!(p.install.as_ref().unwrap().max_extra_size, Some(8 << 20));
    assert_eq!(p.boot_key.as_ref().unwrap().timeout_ms, 2000);
}

#[test]
fn glp_roundtrip_is_lossless() {
    let src = strip_unverified(PHONE);
    let p = load(&src);
    let blob = must(glp::encode(&p), "encode");
    // magic + format version
    assert_eq!(&blob[0..3], b"GLP");
    assert_eq!(blob[3], 1);
    let back = must(glp::decode(&blob), "decode");
    assert_eq!(back, p, ".glp roundtrip must be lossless");
    // flip a payload byte → CRC must fail
    let mut corrupt = blob.clone();
    let mid = corrupt.len() / 2;
    corrupt[mid] ^= 0x01;
    assert!(glp::decode(&corrupt).is_err());
}

#[test]
fn bare_boolean_words_are_rejected() {
    // docs/06-device-profile-reference.md: no bare on/off/yes/no (YAML 1.1 pitfall)
    let err = load_err("profile_version: 1\nentry_only: {x: on}\n");
    assert!(err.to_string().contains("forbidden"), "got: {err}");
}

#[test]
fn unknown_keys_are_rejected() {
    let src = PHONE.replace("quirks_marker", "").replace(
        "capabilities: {dram_retention: false, el2_available: true, wp_temporary: false, usb_gadget: true, iommu: false}",
        "capabilities: {dram_retention: false, el2_available: true, wp_temporary: false, usb_gadget: true, iommu: false}\nbogus_section: 1",
    );
    match load_err(&src) {
        ProfileError::UnknownKey { path } => assert_eq!(path, "/bogus_section"),
        e => panic!("expected UnknownKey, got: {e}"),
    }
}

#[test]
fn owned_regions_nonempty_rejected_per_adr_0027() {
    // docs/10-design-decisions.md: the key is schema-visible but any non-empty value is
    // refused in 1.x — runtime never writes storage.
    let src = format!("{PHONE}\nowned_regions: [{{base: 0x1000, size: 4KiB}}]\n");
    let err = load_err(&src);
    assert!(
        err.to_string().contains("docs/10-design-decisions.md"),
        "got: {err}"
    );
    // An explicitly empty declaration stays legal.
    let ok_src = format!("{PHONE}\nowned_regions: []\n");
    load(&ok_src);
}

fn l(into: &str, with: &str) -> Vec<String> {
    let src = PHONE.replace(into, with);
    let p = load(&src);
    errors_of(&p)
}

#[test]
fn l002_forbidden_requires_reason() {
    let errs = l(
        "forbidden: [efuse, otp, rpmb, bootloader, calibration]",
        "forbidden: []",
    );
    assert!(errs.iter().any(|e| e.starts_with("L-002")), "{errs:?}");
}

#[test]
fn l004_internal_partitions_must_be_protected() {
    let errs = l(
        "- {name: data, role: data, protected: true}",
        "- {name: data, role: data, protected: false}",
    );
    assert!(errs.iter().any(|e| e.starts_with("L-004")), "{errs:?}");
}

#[test]
fn l005_tested_requires_g0_g1() {
    // maturity tested WITH levels emptied → L-005 must fire
    let src = PHONE
        .replace("maturity: experimental", "maturity: tested")
        .replace("levels: [G0, G1]\n  dtb_rules", "levels: []\n  dtb_rules");
    let p = load(&src);
    let errs = errors_of(&p);
    assert!(errs.iter().any(|e| e.starts_with("L-005")), "{errs:?}");
    // the untouched fixture (experimental, G0+G1) must pass
    let p = load(PHONE);
    assert!(errors_of(&p).iter().all(|e| !e.starts_with("L-005")));
}

#[test]
fn l006_warm_survive_requires_dram_retention() {
    // stays on one line inside the flow map (docs/06-device-profile-reference.md flow style)
    let errs = l(
        "verify_scope: [boot, system]",
        "verify_scope: [boot, system], warm_reboot_survive: true",
    );
    assert!(errs.iter().any(|e| e.starts_with("L-006")), "{errs:?}");
}

#[test]
fn l007_g2_requires_wp_capability() {
    let errs = l(
        "levels: [G0, G1]\n  dtb_rules",
        "levels: [G0, G1, G2]\n  dtb_rules",
    );
    assert!(errs.iter().any(|e| e.starts_with("L-007")), "{errs:?}");
}

#[test]
fn l008_g3_requires_el2_and_mmio() {
    let errs = l(
        "levels: [G0, G1]\n  dtb_rules",
        "levels: [G0, G1, G3]\n  dtb_rules",
    );
    assert!(errs.iter().any(|e| e.starts_with("L-008")), "{errs:?}");
}

#[test]
fn l009_image_addrs_must_not_share_pages_or_leave_ram() {
    let errs = l(
        "image_addrs: {kernel: 0x80200000, dtb: 0x8f000000, initrd: 0x88000000}",
        "image_addrs: {kernel: 0x80200000, dtb: 0x80200FFF, initrd: 0x88000000}",
    );
    assert!(errs.iter().any(|e| e.starts_with("L-009")), "{errs:?}");
    let errs = l(
        "image_addrs: {kernel: 0x80200000, dtb: 0x8f000000, initrd: 0x88000000}",
        "image_addrs: {kernel: 0x30200000, dtb: 0x8f000000, initrd: 0x88000000}",
    );
    assert!(errs.iter().any(|e| e.starts_with("L-009")), "{errs:?}");
}

#[test]
fn l012_console_base_must_be_allowlisted() {
    let errs = l(
        "primary: {type: pl011, base: 0x10090000",
        "primary: {type: pl011, base: 0x10099000",
    );
    assert!(errs.iter().any(|e| e.starts_with("L-012")), "{errs:?}");
}

#[test]
fn l013_unverified_blocks_tested() {
    let errs = l("maturity: experimental", "maturity: tested");
    assert!(errs.iter().any(|e| e.starts_with("L-013")), "{errs:?}");
    // L-005 must NOT fire here: the fixture already carries [G0, G1]
    assert!(errs.iter().all(|e| !e.starts_with("L-005")));
}

#[test]
fn l014_phone_requires_display_and_keys() {
    let display_block = "display:\n  framebuffer: {base: 0x90000000, width: 1080, height: 2400, stride: 4320, format: xrgb8888}   # UNVERIFIED: panel mode from datasheet\n  flush: {type: none}\n";
    let src = PHONE.replace(display_block, "");
    let p = load(&src);
    let errs = errors_of(&p);
    assert!(errs.iter().any(|e| e.starts_with("L-014")), "{errs:?}");
}

#[test]
fn l015_flush_register_needs_t2() {
    let errs = l(
        "flush: {type: none}",
        "flush: {type: register, base: 0x90001000, size: 0x100}",
    );
    assert!(errs.iter().any(|e| e.starts_with("L-015")), "{errs:?}");
}

#[test]
fn l017_forbidden_partitions_need_defaults() {
    let errs = l(
        "forbidden_partitions: [xbl, abl, aboot, lk, preloader, modem, persist, efs]",
        "forbidden_partitions: [xbl]",
    );
    assert!(errs.iter().any(|e| e.starts_with("L-017")), "{errs:?}");
}

#[test]
fn l018_allowed_partitions_are_boot_class_only() {
    let errs = l(
        "allowed_partitions: [boot]",
        "allowed_partitions: [boot, modem]",
    );
    assert!(errs.iter().any(|e| e.starts_with("L-018")), "{errs:?}");
}

#[test]
fn l019_boot_key_bounds_and_definition() {
    let errs = l("timeout_ms: 2000", "timeout_ms: 20000");
    assert!(errs.iter().any(|e| e.starts_with("L-019")), "{errs:?}");
    let errs = l("key: vol_up", "key: vol_up+vol_down");
    assert!(
        errs.is_empty(),
        "vol_down is defined so the combo passes: {errs:?}"
    );
    let errs = l("key: vol_up", "key: vol_up+side_key");
    assert!(errs.iter().any(|e| e.starts_with("L-019")), "{errs:?}");
}

#[test]
fn l020_rtl_must_match_language() {
    let errs = l(
        "default_language: ar, rtl: true",
        "default_language: ar, rtl: false",
    );
    assert!(errs.iter().any(|e| e.starts_with("L-020")), "{errs:?}");
    let errs = l(
        "default_language: ar, rtl: true",
        "default_language: fr, rtl: false",
    );
    assert!(errs.iter().any(|e| e.starts_with("L-020")), "{errs:?}");
}

#[test]
fn unsupported_enum_words_are_rejected() {
    // T3 must have no representation (L-003) — parsing rejects it
    let src = PHONE.replace("class: T1", "class: T3");
    match load_err(&src) {
        ProfileError::BadEnum { path, value } => {
            assert!(path.contains("hw_touch_allowlist"));
            assert_eq!(value, "T3");
        }
        e => panic!("expected BadEnum, got: {e}"),
    }
}
