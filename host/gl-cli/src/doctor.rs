//! `gl doctor` — device check + Profile suggestions + maturity report
//! (docs/07-gl-link-and-host-tools.md, bring-up ladder).
//!
//! Two halves, both host-side and testable:
//! - [`assess`]: pure — folds a parsed Profile + lint findings + an
//!   optional link probe into a [`DoctorReport`] (which conformance
//!   checks are applicable, what the device claimed, suggested next
//!   step). No I/O.
//! - `cmd_doctor` in main.rs: loads the profile, runs
//!   `gl_profile::lint_profile`, optionally probes the GL-Link
//!   handshake (`LinkClient::connect` — read-only, no session), renders.

use gl_profile::{Exposure, LintSeverity, Profile, StorageType};

/// What the link probe learned (HELLO/HELLO_ACK/LINK_PARAM handshake).
#[derive(Debug, Clone)]
pub struct ProbeInfo {
    pub mtu: u16,
    pub window: u16,
    pub caps: u32,
    pub device_maturity: u8,
    pub protocol_ver: u8,
}

/// One conformance check's predicted applicability for this device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckRow {
    pub id: &'static str,
    pub title: &'static str,
    /// `None` = expected to run; `Some(reason)` = predicted skip.
    pub skip_reason: Option<String>,
}

/// The doctor verdict: lint state + probe + per-check forecast.
#[derive(Debug)]
pub struct DoctorReport {
    pub lint_errors: usize,
    pub lint_warnings: usize,
    pub probe: Option<ProbeInfo>,
    pub checks: Vec<CheckRow>,
    /// Human-readable suggested next step (docs/07-gl-link-and-host-tools.md: name cause + step).
    pub next_step: String,
}

const CHECKS: &[(&str, &str)] = &[
    ("C-01", "console prints the boot banner (R0)"),
    ("C-02", "memory map consistent with profile (R1)"),
    ("C-03", "partition read + checksum, no writes (R3)"),
    ("C-04", "GL-Link file transfer + sha256 verify (R4)"),
    ("C-05", "guest kernel boots to earlycon + initramfs (R5)"),
    ("C-06", "G1 storage contract disabled in guest (R6)"),
    ("C-07", "Post Verify CLEAN after a normal session"),
    ("C-08", "negative: deliberate write → TAMPERED"),
    ("C-09", "layer-full follows on_full policy"),
    ("C-10", "dram_retention claim: Black Box survives reset"),
    ("C-11", "panic → Black Box + safe stop"),
];

/// Sim-device kind string ("qemu" | "software") — mirrors xtask's
/// `sim::SimSpec::kind`; doctor reads it from sim-device.yaml the same
/// way `spec_listen` does.
pub fn sim_kind(yaml_src: Option<&str>) -> Option<String> {
    let src = yaml_src?;
    let parsed = gl_profile::yaml::parse(src).ok()?;
    let root = parsed.root.as_map()?;
    root.iter().find(|(k, _)| k == "kind").and_then(|(_, v)| {
        if let gl_profile::yaml::Value::Str(s) = v {
            Some(s.clone())
        } else {
            None
        }
    })
}

fn has_block_storage(p: &Profile) -> bool {
    p.storage
        .iter()
        .any(|s| matches!(s.kind, StorageType::Virtio | StorageType::Sd))
}

/// Predict one check's skip reason — same capability rules as
/// `xtask conformance::auto_skip` (kept in sync by hand; the conformance
/// suite remains the authority, this is only a forecast).
fn forecast(id: &str, p: &Profile, sim_kind: Option<&str>) -> Option<String> {
    let software = sim_kind == Some("software");
    match id {
        "C-01" => {
            if software {
                Some("software sim has no firmware console".into())
            } else if p.console.primary.kind == "none" {
                Some("device declares no console (type: none)".into())
            } else {
                None
            }
        }
        "C-03" | "C-07" | "C-08" => {
            if software {
                Some("software device has no firmware verify path".into())
            } else if !has_block_storage(p) {
                Some(
                    "no sd/virtio storage — firmware verify has no read driver for the declared kinds"
                        .into(),
                )
            } else {
                None
            }
        }
        "C-05" | "C-06" => {
            if software {
                Some("software device has no firmware guest handoff".into())
            } else {
                None
            }
        }
        "C-09" => {
            if p.ghost.exposure == Exposure::M0 {
                Some("ghost exposure M0 — no materialized layer to fill".into())
            } else {
                Some("layer-full fault injection not implemented".into())
            }
        }
        "C-10" => {
            if p.capabilities.dram_retention {
                Some("retention test needs reset injection — phase 3".into())
            } else {
                Some("device does not claim dram_retention".into())
            }
        }
        "C-11" => {
            if software {
                Some("software device has no firmware panic path".into())
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Pure assessment: lint counts + optional probe + per-check forecast.
pub fn assess(
    profile: &Profile,
    findings: &[gl_profile::LintFinding],
    probe: Option<ProbeInfo>,
    sim_kind: Option<&str>,
) -> DoctorReport {
    let lint_errors = findings
        .iter()
        .filter(|f| f.severity == LintSeverity::Error)
        .count();
    let lint_warnings = findings.len() - lint_errors;
    let checks: Vec<CheckRow> = CHECKS
        .iter()
        .map(|(id, title)| CheckRow {
            id,
            title,
            skip_reason: forecast(id, profile, sim_kind),
        })
        .collect();
    let runnable = checks.iter().filter(|c| c.skip_reason.is_none()).count();
    let next_step = if lint_errors > 0 {
        "fix profile-lint errors, then re-run gl doctor".to_string()
    } else if probe.is_none() {
        format!(
            "link probe skipped/failed — verify the device is up, then: \
             cargo xtask conformance --device {} ({} checks forecast runnable)",
            profile.device.name, runnable
        )
    } else {
        format!(
            "device answered the handshake — run: \
             cargo xtask conformance --device {} ({} checks forecast runnable)",
            profile.device.name, runnable
        )
    };
    DoctorReport {
        lint_errors,
        lint_warnings,
        probe,
        checks,
        next_step,
    }
}

/// Suggested Profile values from the probe (docs/07-gl-link-and-host-tools.md «يقترح قيم
/// Profile»): the negotiated MTU/window are the only device-claimed
/// transport numbers the handshake exposes.
pub fn suggestions(probe: Option<&ProbeInfo>) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(p) = probe {
        out.push(format!(
            "link.mtu: device negotiated {} (profile may lower, never raise)",
            p.mtu
        ));
        out.push(format!(
            "link.window: device negotiated {} frames in flight",
            p.window
        ));
        if p.device_maturity == 0 {
            out.push("device maturity=0 — expect bring-up gaps; run conformance first".into());
        }
    }
    out
}

/// Board Passport markdown (docs/07-gl-link-and-host-tools.md): generated from the
/// Profile + lint findings + the same capability forecast conformance
/// uses — one file a reviewer can diff between board revisions.
pub fn passport_markdown(
    board: &str,
    profile: &Profile,
    findings: &[gl_profile::LintFinding],
    sim_kind: Option<&str>,
) -> String {
    let lint_errors = findings
        .iter()
        .filter(|f| f.severity == LintSeverity::Error)
        .count();
    let lint_warnings = findings.len() - lint_errors;
    let report = assess(profile, findings, None, sim_kind);
    let mut md = String::new();
    md.push_str(&format!("# Board Passport — {board}\n\n"));
    md.push_str(&format!(
        "- device: {} · soc: {} · arch: {}\n",
        profile.device.name,
        profile.device.soc,
        profile.device.arch.as_str()
    ));
    md.push_str(&format!("- maturity: {}\n", profile.maturity.as_str()));
    md.push_str(&format!(
        "- lint: {lint_errors} error(s), {lint_warnings} warning(s)\n\n"
    ));
    md.push_str("## Conformance forecast (C-01…C-11)\n\n");
    md.push_str("| check | forecast |\n|---|---|\n");
    for c in &report.checks {
        let cell = c.skip_reason.clone().unwrap_or_else(|| "runnable".into());
        md.push_str(&format!("| {} | {} |\n", c.id, cell));
    }
    md.push('\n');
    if !findings.is_empty() {
        md.push_str("## Lint findings\n\n");
        for f in findings {
            let sev = match f.severity {
                LintSeverity::Error => "error",
                LintSeverity::Warning => "warning",
            };
            md.push_str(&format!("- {} {}: {}\n", f.rule, sev, f.message));
        }
        md.push('\n');
    }
    md
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(path: &str) -> Profile {
        Profile::from_yaml_file(path).expect("profile")
    }

    #[test]
    fn forecast_marks_software_and_missing_caps() {
        // Real board profiles keep the test honest against the schema.
        let p = profile("../../boards/qemu-riscv64-virt/profile.yaml");
        let checks = CHECKS
            .iter()
            .map(|(id, _)| forecast(id, &p, Some("qemu")))
            .collect::<Vec<_>>();
        // Device B: C-05/C-06 now runnable (riscv64 handoff implemented).
        assert_eq!(
            checks[4], None,
            "C-05 must be runnable on qemu-riscv64-virt"
        );
        assert_eq!(
            checks[5], None,
            "C-06 must be runnable on qemu-riscv64-virt"
        );
        assert!(checks[8].is_some(), "C-09 stays skipped (M0)");
        assert!(checks[9].is_some(), "C-10 skipped (no dram_retention)");
    }

    #[test]
    fn forecast_software_device_skips_firmware_paths() {
        let p = profile("../../boards/sim-usb-cdc/profile.yaml");
        assert!(forecast("C-01", &p, Some("software")).is_some());
        assert!(forecast("C-05", &p, Some("software")).is_some());
        assert!(forecast("C-04", &p, Some("software")).is_none());
        assert!(forecast("C-02", &p, Some("software")).is_none());
    }

    #[test]
    fn sim_kind_parses_top_level_string() {
        assert_eq!(
            sim_kind(Some("kind: qemu\nqemu: {}\n")),
            Some("qemu".to_string())
        );
        assert_eq!(
            sim_kind(Some("kind: software\n")),
            Some("software".to_string())
        );
        assert_eq!(sim_kind(Some("not yaml: [")), None);
        assert_eq!(sim_kind(Some("")), None);
        assert_eq!(sim_kind(None), None);
    }

    #[test]
    fn assess_counts_lint_and_orders_next_step() {
        let p = profile("../../boards/qemu-virt-aarch64/profile.yaml");
        let findings = gl_profile::lint_profile(&p);
        let report = assess(&p, &findings, None, Some("qemu"));
        assert_eq!(report.checks.len(), CHECKS.len());
        assert!(report.next_step.contains("conformance"));
        assert!(!report.checks.is_empty());
    }

    #[test]
    fn passport_markdown_covers_forecast_and_lint() {
        let p = profile("../../boards/qemu-virt-aarch64/profile.yaml");
        let findings = gl_profile::lint_profile(&p);
        let md = passport_markdown("qemu-virt-aarch64", &p, &findings, Some("qemu"));
        assert!(md.contains("# Board Passport — qemu-virt-aarch64"));
        assert!(md.contains("| C-01 |"));
        assert!(md.contains("runnable"));
        assert!(md.contains("maturity:"));
    }

    #[test]
    fn suggestions_mention_negotiated_values() {
        let s = suggestions(Some(&ProbeInfo {
            mtu: 1400,
            window: 4,
            caps: 7,
            device_maturity: 1,
            protocol_ver: 1,
        }));
        assert!(s.iter().any(|l| l.contains("1400")));
        assert!(suggestions(None).is_empty());
    }
}
