//! `gl policy` — Policy Packs (P5-08, docs/12 F-042).
//!
//! A policy pack is a small YAML document declaring the guard/ghost/
//! capability constraints a device profile must satisfy for a given
//! deployment context (auditor-strict, dev-friendly, ...). Packs ship in
//! `policies/` and are checked host-side against a parsed
//! [`gl_profile::Profile`] — no firmware involvement.
//!
//! Pack schema (all sections optional):
//! ```yaml
//! name: strict-guard
//! version: 1
//! description: "..."
//! requires:
//!   guard_levels_min: [G1, G2]      # every level must be in profile.guard.levels
//!   ghost_exposure_max: M1          # profile.ghost.exposure must be <= this
//!   capabilities: {dram_retention: false, usb_gadget: true}
//!   forbid_install_modes: [I]       # none may appear in profile.install.modes
//!   forbid_headless: true           # profile.headless must not be true
//! ```

use gl_profile::value::Value;
use gl_profile::{Exposure, GuardLevel, Profile};
use std::path::{Path, PathBuf};

/// One evaluated rule inside a pack check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleResult {
    pub rule: String,
    pub ok: bool,
    pub detail: String,
}

/// A parsed policy pack.
#[derive(Debug, Clone)]
pub struct PolicyPack {
    pub name: String,
    pub version: u64,
    pub description: String,
    pub guard_levels_min: Vec<GuardLevel>,
    /// Highest allowed ghost exposure (M0 < M1 < M2).
    pub ghost_exposure_max: Option<Exposure>,
    /// capability name → required value.
    pub capabilities: Vec<(String, bool)>,
    pub forbid_install_modes: Vec<String>,
    pub forbid_headless: bool,
}

fn as_map<'a>(v: &'a Value, what: &str) -> Result<&'a Vec<(String, Value)>, String> {
    v.as_map()
        .ok_or_else(|| format!("{what}: expected a mapping"))
}

fn get<'a>(m: &'a [(String, Value)], key: &str) -> Option<&'a Value> {
    m.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

fn req_str(m: &[(String, Value)], key: &str) -> Result<String, String> {
    match get(m, key) {
        Some(Value::Str(s)) => Ok(s.clone()),
        _ => Err(format!("missing/invalid '{key}'")),
    }
}

fn str_list(v: Option<&Value>) -> Vec<String> {
    v.and_then(|v| v.as_seq())
        .map(|s| {
            s.iter()
                .filter_map(|x| match x {
                    Value::Str(t) => Some(t.clone()),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Parse a policy pack from YAML source.
pub fn parse_pack(src: &str) -> Result<PolicyPack, String> {
    let parsed = gl_profile::yaml::parse(src).map_err(|e| e.to_string())?;
    let m = as_map(&parsed.root, "pack")?;
    let name = req_str(m, "name")?;
    let version = match get(m, "version") {
        Some(Value::Int(n)) => *n,
        _ => 1,
    };
    let description = match get(m, "description") {
        Some(Value::Str(s)) => s.clone(),
        _ => String::new(),
    };
    let mut pack = PolicyPack {
        name,
        version,
        description,
        guard_levels_min: Vec::new(),
        ghost_exposure_max: None,
        capabilities: Vec::new(),
        forbid_install_modes: Vec::new(),
        forbid_headless: false,
    };
    let Some(req) = get(m, "requires") else {
        return Ok(pack);
    };
    let rm = as_map(req, "requires")?;
    for w in str_list(get(rm, "guard_levels_min")) {
        pack.guard_levels_min
            .push(GuardLevel::from_word(&w).ok_or_else(|| format!("bad guard level '{w}'"))?);
    }
    if let Some(Value::Str(s)) = get(rm, "ghost_exposure_max") {
        pack.ghost_exposure_max =
            Some(Exposure::from_word(s).ok_or_else(|| format!("bad exposure '{s}'"))?);
    }
    if let Some(Value::Map(cm)) = get(rm, "capabilities") {
        for (k, v) in cm {
            if let Value::Bool(b) = v {
                pack.capabilities.push((k.clone(), *b));
            }
        }
    }
    pack.forbid_install_modes = str_list(get(rm, "forbid_install_modes"));
    if let Some(Value::Bool(b)) = get(rm, "forbid_headless") {
        pack.forbid_headless = *b;
    }
    Ok(pack)
}

/// Load a pack from a file path.
pub fn load_pack(path: &Path) -> Result<PolicyPack, String> {
    let src = std::fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    parse_pack(&src)
}

/// Evaluate a profile against a pack — one result per declared rule.
pub fn check(profile: &Profile, pack: &PolicyPack) -> Vec<RuleResult> {
    let mut out = Vec::new();
    for need in &pack.guard_levels_min {
        let ok = profile.guard.levels.contains(need);
        out.push(RuleResult {
            rule: format!("guard_levels_min:{}", need.as_str()),
            ok,
            detail: if ok {
                format!("profile has {}", need.as_str())
            } else {
                format!("profile.guard.levels lacks {}", need.as_str())
            },
        });
    }
    if let Some(max) = pack.ghost_exposure_max {
        let ok = (profile.ghost.exposure as u8) <= (max as u8);
        out.push(RuleResult {
            rule: format!("ghost_exposure_max:{}", max.as_str()),
            ok,
            detail: format!("profile exposure {}", profile.ghost.exposure.as_str()),
        });
    }
    for (cap, want) in &pack.capabilities {
        let got = profile_capability(profile, cap);
        let ok = got == Some(*want);
        out.push(RuleResult {
            rule: format!("capability:{cap}={want}"),
            ok,
            detail: match got {
                Some(g) => format!("profile has {cap}={g}"),
                None => format!("unknown capability '{cap}'"),
            },
        });
    }
    for mode in &pack.forbid_install_modes {
        let letter = mode.chars().next().unwrap_or('?').to_ascii_uppercase();
        let forbidden = profile
            .install
            .as_ref()
            .map(|i| i.modes.iter().any(|m| m.as_str() == mode))
            .unwrap_or(false);
        let _ = letter;
        out.push(RuleResult {
            rule: format!("forbid_install_mode:{mode}"),
            ok: !forbidden,
            detail: if forbidden {
                format!("install.modes contains {mode}")
            } else {
                "mode not used".into()
            },
        });
    }
    if pack.forbid_headless {
        let bad = profile.headless.unwrap_or(false);
        out.push(RuleResult {
            rule: "forbid_headless".into(),
            ok: !bad,
            detail: if bad {
                "headless: true".into()
            } else {
                "not headless".into()
            },
        });
    }
    out
}

/// capability name → bool, mirroring docs/07 §capabilities.
fn profile_capability(p: &Profile, name: &str) -> Option<bool> {
    let c = &p.capabilities;
    Some(match name {
        "dram_retention" => c.dram_retention,
        "el2_available" => c.el2_available,
        "wp_temporary" => c.wp_temporary,
        "usb_gadget" => c.usb_gadget,
        "iommu" => c.iommu,
        "rng" => c.rng,
        "clock" => c.clock,
        "irq" => c.irq,
        _ => return None,
    })
}

/// All `*.yaml` policy packs under `dir` (sorted by file name).
pub fn list_packs(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == "yaml"))
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    const PACK: &str = r#"
name: strict-guard
version: 1
description: "test pack"
requires:
  guard_levels_min: [G1]
  ghost_exposure_max: M1
  capabilities: {usb_gadget: true}
  forbid_install_modes: [I]
  forbid_headless: true
"#;

    fn profile_yaml(guard: &str, exposure: &str, usb: &str, modes: &str, headless: &str) -> String {
        // Minimal profile exercising only the fields `check` reads would be
        // ideal, but Profile::from_yaml_str needs the full schema — reuse the
        // test fixture style: build via gl_profile on a trimmed doc is not
        // possible, so tests construct through YAML with all required keys.
        format!(
            r#"profile_version: 1
device: {{name: t, vendor: t, soc: t, arch: aarch64}}
maturity: experimental
entry: {{load_addr: 0x80000000, el: EL1, dtb_in_x0: true, mmu_on_entry: unknown}}
memory:
  ram: [{{base: 0x80000000, size: 1GiB}}]
  image_addrs: {{kernel: 0x80080000, dtb: 0x8f000000, initrd: 0x88000000}}
console:
  primary: {{type: pl011, base: 0x10090000, baud: 115200, inherited: true}}
storage: []
ghost: {{exposure: {exposure}, guard_levels: [G0], ram_budget: 10%, on_full: snapshot-abort, verify_scope: [boot], export_snapshot: [serial]}}
guard:
  levels: [{guard}]
  dtb_rules: {{disable_nodes: [], remove_aliases: [], add_reserved: []}}
risk_map:
  forbidden: [efuse]
  watch: []
  safe: []
link: {{order: [uart]}}
capabilities: {{dram_retention: false, el2_available: false, wp_temporary: false, usb_gadget: {usb}, iommu: false}}
{headless}install:
  modes: [{modes}]
  allowed_partitions: [boot]
  forbidden_partitions: [xbl]
  max_extra_size: 1MiB
  min_battery_percent: 0
boot_image: {{header_versions: [4]}}
ui: {{default_language: en, rtl: false, theme: dark}}
"#
        )
    }

    #[test]
    fn pack_parses() {
        let p = parse_pack(PACK).unwrap();
        assert_eq!(p.name, "strict-guard");
        assert_eq!(p.guard_levels_min, vec![GuardLevel::G1]);
        assert_eq!(p.ghost_exposure_max, Some(Exposure::M1));
        assert!(p.forbid_headless);
    }

    #[test]
    fn check_passes_and_fails() {
        let pack = parse_pack(PACK).unwrap();
        let good =
            gl_profile::Profile::from_yaml_str(&profile_yaml("G1", "M0", "true", "T", "")).unwrap();
        assert!(check(&good, &pack).iter().all(|r| r.ok));

        let bad = gl_profile::Profile::from_yaml_str(&profile_yaml(
            "G0",
            "M2",
            "false",
            "I",
            "headless: true\n",
        ))
        .unwrap();
        let fails: Vec<_> = check(&bad, &pack).into_iter().filter(|r| !r.ok).collect();
        assert!(fails.len() >= 5, "expected multiple violations: {fails:?}");
    }
}
