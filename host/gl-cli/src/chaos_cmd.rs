//! `gl chaos-check <chaos.yaml>` (F-080 tooling): validate a chaos plan file
//! against the `gl-ghost` `ChaosConfig` knobs before a session uses it.
//! Parsing uses the shared YAML-subset module (gl-profile); the plan itself
//! is deterministic — same file + same op sequence → same faults (05 §13).

use gl_ghost::ChaosConfig;
use gl_profile::yaml::Value;

type R = Result<ChaosConfig, String>;

pub fn load_plan(src: &str) -> R {
    let parsed = gl_profile::yaml::parse(src).map_err(|e| format!("{e}"))?;
    let m = parsed
        .root
        .as_map()
        .ok_or_else(|| String::from("chaos.yaml root must be a mapping"))?;
    for (k, _) in m {
        if !matches!(
            k.as_str(),
            "fail_read_every" | "fail_reads_between" | "flip_bits" | "spin_per_read"
        ) {
            return Err(format!("unknown chaos knob: {k}"));
        }
    }
    let int_of = |key: &str| -> Result<Option<u64>, String> {
        match m.iter().find(|(k, _)| k == key) {
            None => Ok(None),
            Some((_, Value::Int(n))) => Ok(Some(*n)),
            Some((k, _)) => Err(format!("{k} must be a non-negative integer")),
        }
    };
    let fail_read_every = int_of("fail_read_every")?;
    if let Some(0) = fail_read_every {
        return Err(String::from(
            "fail_read_every must be >= 1 (0 would mean 'disabled' — omit it)",
        ));
    }
    let fail_reads_between = match m.iter().find(|(k, _)| k == "fail_reads_between") {
        None => None,
        Some((_, Value::Seq(s))) => {
            if s.len() != 2 {
                return Err(String::from("fail_reads_between must be [from, to]"));
            }
            let mut vals = [0u64; 2];
            for (i, v) in s.iter().enumerate() {
                match v {
                    Value::Int(n) => vals[i] = *n,
                    _ => return Err(String::from("fail_reads_between items must be integers")),
                }
            }
            if vals[0] > vals[1] {
                return Err(format!("fail_reads_between: {} > {}", vals[0], vals[1]));
            }
            Some((vals[0], vals[1]))
        }
        Some((k, _)) => return Err(format!("{k} must be [from, to]")),
    };
    let spin_per_read = int_of("spin_per_read")?;
    if let Some(v) = spin_per_read
        && v > 1_000_000
    {
        return Err(String::from(
            "spin_per_read too large (bounded spins only, PT-6 style)",
        ));
    }
    Ok(ChaosConfig {
        fail_read_every,
        fail_reads_between,
        flip_bits: int_of("flip_bits")?,
        spin_per_read: spin_per_read.unwrap_or(0) as u32,
    })
}

/// (knob, value) rows for display; values are plain words — the caller
/// paints them (`off` dimmed, active values accented, `safety` dim).
pub fn rows(cfg: &ChaosConfig) -> Vec<(&'static str, String)> {
    let mut rows: Vec<(&'static str, String)> = Vec::new();
    rows.push((
        "fail_read_every",
        match cfg.fail_read_every {
            Some(n) => format!("every {n}th read"),
            None => String::from("off"),
        },
    ));
    rows.push((
        "fail_reads_between",
        match cfg.fail_reads_between {
            Some((a, b)) => format!("[{a}, {b}]"),
            None => String::from("off"),
        },
    ));
    rows.push((
        "flip_bits",
        match cfg.flip_bits {
            Some(n) => format!("byte offset {n} (served copy only)"),
            None => String::from("off"),
        },
    ));
    rows.push(("spin_per_read", cfg.spin_per_read.to_string()));
    rows.push((
        "safety",
        String::from("backing device is never written (INV-1); corruption stays in served memory"),
    ));
    rows
}
