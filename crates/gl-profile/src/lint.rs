//! profile-lint rules L-001…L-020 (docs/06-device-profile-reference.md).
//! L-001 structural validity is enforced by the loader (schema + types);
//! L-003 (no T3) and L-010/L-016 are guaranteed by the type system — noted
//! where they apply. The rest run here over the typed profile.

use crate::types::*;
use alloc::string::String;
use alloc::vec::Vec;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LintSeverity {
    Error,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LintFinding {
    pub rule: &'static str,
    pub severity: LintSeverity,
    pub message: String,
}

impl LintFinding {
    fn err(rule: &'static str, message: String) -> Self {
        Self {
            rule,
            severity: LintSeverity::Error,
            message,
        }
    }
    fn warn(rule: &'static str, message: String) -> Self {
        Self {
            rule,
            severity: LintSeverity::Warning,
            message,
        }
    }
}

/// Run every rule; findings with `Error` block `profile-build`.
pub fn lint_profile(p: &Profile) -> Vec<LintFinding> {
    let mut f = Vec::new();
    l001(p, &mut f);
    l002(p, &mut f);
    // L-003: TouchClass has no T3 variant — enforced by the type system.
    l004(p, &mut f);
    l005(p, &mut f);
    l006(p, &mut f);
    l007(p, &mut f);
    l008(p, &mut f);
    l009(p, &mut f);
    // L-010: dtb_in_x0 is a required field — enforced by the loader.
    l011(p, &mut f);
    l012(p, &mut f);
    l013(p, &mut f);
    l014(p, &mut f);
    l015(p, &mut f);
    // L-016: input.keys carry no write fields — enforced by the type system.
    l017(p, &mut f);
    l018(p, &mut f);
    l019(p, &mut f);
    l020(p, &mut f);
    f
}

/// `profile-build` may only run when no Error-severity findings exist.
pub fn is_clean(findings: &[LintFinding]) -> bool {
    findings.iter().all(|f| f.severity != LintSeverity::Error)
}

fn l001(p: &Profile, f: &mut Vec<LintFinding>) {
    if p.profile_version != 1 {
        f.push(LintFinding::err(
            "L-001",
            alloc::format!("unsupported profile_version {}", p.profile_version),
        ));
    }
}

fn l002(p: &Profile, f: &mut Vec<LintFinding>) {
    if p.risk_map.forbidden.is_empty() && p.risk_map.forbidden_none_reason.is_none() {
        f.push(LintFinding::err(
            "L-002",
            String::from("risk_map.forbidden is empty without forbidden_none_reason"),
        ));
    }
}

fn l004(p: &Profile, f: &mut Vec<LintFinding>) {
    for s in &p.storage {
        if s.internal {
            for part in &s.partitions {
                if !part.protected {
                    f.push(LintFinding::err(
                        "L-004",
                        alloc::format!(
                            "internal partition {}.{} is not protected",
                            s.id,
                            part.name
                        ),
                    ));
                }
            }
        }
    }
}

fn l005(p: &Profile, f: &mut Vec<LintFinding>) {
    if p.maturity >= Maturity::Tested {
        let has_g0 = p.guard.levels.contains(&GuardLevel::G0);
        let has_g1 = p.guard.levels.contains(&GuardLevel::G1);
        if !has_g0 || !has_g1 {
            f.push(LintFinding::err(
                "L-005",
                String::from("maturity tested+ requires at least [G0, G1] in guard.levels"),
            ));
        }
    }
}

fn l006(p: &Profile, f: &mut Vec<LintFinding>) {
    if p.ghost.warm_reboot_survive && !p.capabilities.dram_retention {
        f.push(LintFinding::err(
            "L-006",
            String::from("ghost.warm_reboot_survive requires capabilities.dram_retention"),
        ));
    }
}

fn l007(p: &Profile, f: &mut Vec<LintFinding>) {
    if p.guard.levels.contains(&GuardLevel::G2) {
        let ok_wp = p.capabilities.wp_temporary
            && matches!(
                p.guard.write_protect,
                Some(WpType::EmmcTemporary) | Some(WpType::SdLock)
            );
        if !ok_wp {
            f.push(LintFinding::err(
                "L-007",
                String::from(
                    "G2 requires capabilities.wp_temporary and a temporary write-protect type",
                ),
            ));
        }
    }
}

fn l008(p: &Profile, f: &mut Vec<LintFinding>) {
    if p.guard.levels.contains(&GuardLevel::G3)
        && (!p.capabilities.el2_available || p.guard.mmio_ranges.is_empty())
    {
        f.push(LintFinding::err(
            "L-008",
            String::from("G3 requires capabilities.el2_available and guard.mmio_ranges"),
        ));
    }
}

fn l009(p: &Profile, f: &mut Vec<LintFinding>) {
    let images: [(u64, &str); 4] = [
        (p.entry.load_addr, "entry.load_addr"),
        (p.memory.image_addrs.kernel, "image_addrs.kernel"),
        (p.memory.image_addrs.dtb, "image_addrs.dtb"),
        (p.memory.image_addrs.initrd, "image_addrs.initrd"),
    ];
    // every image address must live inside a RAM region
    for (addr, name) in images {
        let in_ram = p
            .memory
            .ram
            .iter()
            .any(|r| addr >= r.base && addr < r.base.saturating_add(r.size));
        if !in_ram {
            f.push(LintFinding::err(
                "L-009",
                alloc::format!("{name} is outside RAM"),
            ));
        }
        // and must not fall into a forbidden range
        for fr in &p.memory.forbidden_ranges {
            if addr >= fr.base && addr < fr.base.saturating_add(fr.size) {
                f.push(LintFinding::err(
                    "L-009",
                    alloc::format!("{name} overlaps a forbidden memory range"),
                ));
            }
        }
    }
    // pairwise disjoint
    for i in 0..images.len() {
        for j in i + 1..images.len() {
            // one page (4 KiB) granularity — addresses must not share a page
            let (a, an) = images[i];
            let (b, bn) = images[j];
            if a / 4096 == b / 4096 {
                f.push(LintFinding::err(
                    "L-009",
                    alloc::format!("{an} and {bn} share a page"),
                ));
            }
        }
    }
    // ghost region sits at the top of the largest RAM region (runtime layout)
    if let Some(largest) = p.memory.ram.iter().max_by_key(|r| r.size) {
        let budget = (largest.size as u128 * p.ghost.ram_budget_percent as u128 / 100) as u64;
        let ghost_base = largest
            .base
            .saturating_add(largest.size)
            .saturating_sub(budget);
        for (addr, name) in images {
            if addr >= ghost_base && addr < largest.base.saturating_add(largest.size) {
                f.push(LintFinding::warn(
                    "L-009",
                    alloc::format!("{name} may overlap the estimated Ghost region at top of RAM"),
                ));
            }
        }
    }
}

fn l011(p: &Profile, f: &mut Vec<LintFinding>) {
    if p.ghost.ram_budget_percent > 50 {
        f.push(LintFinding::warn(
            "L-011",
            alloc::format!(
                "ram_budget {}% exceeds the 50% guidance",
                p.ghost.ram_budget_percent
            ),
        ));
    }
}

fn allowlist_covers(p: &Profile, base: u64, size: u64, class: Option<TouchClass>) -> bool {
    p.hw_touch_allowlist.iter().any(|r| {
        let class_ok = match class {
            Some(c) => r.class == c,
            None => true,
        };
        class_ok && base >= r.base && base.saturating_add(size) <= r.base.saturating_add(r.size)
    })
}

fn l012(p: &Profile, f: &mut Vec<LintFinding>) {
    // Headless devices (docs/10-design-decisions.md capability fallback): `type: none` declares
    // no console MMIO at all — there is no range to cover.
    if p.console.primary.kind == "none" {
        return;
    }
    if !allowlist_covers(p, p.console.primary.base, 0x1000, None) {
        f.push(LintFinding::err(
            "L-012",
            alloc::format!(
                "console.primary base 0x{:x} is not covered by hw_touch_allowlist",
                p.console.primary.base
            ),
        ));
    }
}

fn l013(p: &Profile, f: &mut Vec<LintFinding>) {
    if !p.unverified.is_empty() {
        f.push(LintFinding::warn(
            "L-013",
            alloc::format!("{} value(s) marked UNVERIFIED", p.unverified.len()),
        ));
        if p.maturity >= Maturity::Tested {
            f.push(LintFinding::err(
                "L-013",
                String::from("UNVERIFIED values prevent maturity tested+"),
            ));
        }
    }
}

fn is_phone_profile(p: &Profile) -> bool {
    p.install.is_some() || p.boot_key.is_some()
}

fn l014(p: &Profile, f: &mut Vec<LintFinding>) {
    if !is_phone_profile(p) {
        return;
    }
    let headless = p.headless.unwrap_or(false);
    let has_display = p.display.is_some();
    let has_keys = p
        .input
        .as_ref()
        .map(|i| i.keys.vol_up.is_some() || i.keys.vol_down.is_some() || i.keys.power.is_some())
        .unwrap_or(false);
    if !(headless || (has_display && has_keys)) {
        f.push(LintFinding::err(
            "L-014",
            String::from("phone profile requires display + input.keys, or headless: true"),
        ));
    }
}

fn l015(p: &Profile, f: &mut Vec<LintFinding>) {
    if let Some(d) = &p.display
        && d.flush.kind == FlushType::Register
    {
        let base = d.flush.base.unwrap_or(d.framebuffer.base);
        let size = d.flush.size.unwrap_or(0x1000);
        if !allowlist_covers(p, base, size, Some(TouchClass::T2)) {
            f.push(LintFinding::err(
                "L-015",
                String::from("display.flush register requires a T2 allowlist entry"),
            ));
        }
    }
}

fn l017(p: &Profile, f: &mut Vec<LintFinding>) {
    if let Some(inst) = &p.install {
        // spec: docs/06-device-profile-reference.md L-017 + docs/09-security-model.md default deny list
        const DEFAULT_FORBIDDEN: [&str; 8] = [
            "xbl",
            "abl",
            "aboot",
            "lk",
            "preloader",
            "modem",
            "persist",
            "efs",
        ];
        if inst.forbidden_partitions.is_empty() {
            f.push(LintFinding::err(
                "L-017",
                String::from("install.forbidden_partitions is empty"),
            ));
        }
        for d in DEFAULT_FORBIDDEN {
            if !inst.forbidden_partitions.iter().any(|s| s == d) {
                f.push(LintFinding::err(
                    "L-017",
                    alloc::format!("install.forbidden_partitions must include '{d}'"),
                ));
            }
        }
    }
}

fn l018(p: &Profile, f: &mut Vec<LintFinding>) {
    if let Some(inst) = &p.install {
        // boot-class partitions only; vbmeta is flags-only and handled
        // by a separate explicit step, never by install
        const ALLOWED: [&str; 3] = ["boot", "init_boot", "recovery"];
        for part in &inst.allowed_partitions {
            if !ALLOWED.contains(&part.as_str()) {
                f.push(LintFinding::err(
                    "L-018",
                    alloc::format!(
                        "install.allowed_partitions may only contain {ALLOWED:?}, found '{part}'"
                    ),
                ));
            }
        }
    }
}

fn l019(p: &Profile, f: &mut Vec<LintFinding>) {
    if let Some(bk) = &p.boot_key {
        if bk.timeout_ms > 10_000 {
            f.push(LintFinding::err(
                "L-019",
                alloc::format!("boot_key.timeout_ms {} exceeds 10000", bk.timeout_ms),
            ));
        }
        for part in bk.key.split('+') {
            if !BOOT_KEY_NAMES.contains(&part) {
                f.push(LintFinding::err(
                    "L-019",
                    alloc::format!("boot_key.key has unknown key '{part}'"),
                ));
            }
            let defined = match part {
                "vol_up" => p.input.as_ref().and_then(|i| i.keys.vol_up.as_ref()),
                "vol_down" => p.input.as_ref().and_then(|i| i.keys.vol_down.as_ref()),
                "power" => p.input.as_ref().and_then(|i| i.keys.power.as_ref()),
                _ => None,
            };
            if defined.is_none() {
                f.push(LintFinding::err(
                    "L-019",
                    alloc::format!("boot_key.key uses '{part}' which is not defined in input.keys"),
                ));
            }
        }
    }
}

fn l020(p: &Profile, f: &mut Vec<LintFinding>) {
    if let Some(ui) = &p.ui {
        const SUPPORTED: [&str; 2] = ["ar", "en"];
        if !SUPPORTED.contains(&ui.default_language.as_str()) {
            f.push(LintFinding::err(
                "L-020",
                alloc::format!(
                    "ui.default_language '{}' is not supported yet",
                    ui.default_language
                ),
            ));
        }
        let is_ar = ui.default_language == "ar";
        if is_ar != ui.rtl {
            f.push(LintFinding::err(
                "L-020",
                String::from("ui.rtl must match the default_language direction"),
            ));
        }
    }
}
