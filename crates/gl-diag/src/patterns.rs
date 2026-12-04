//! Failure Pattern matching (docs/02-components.md): rules with `contains` and
//! `absent` conditions — the on-device engine is contains/absent only to stay
//! small; regex matching stays a host-only extension (not built here yet).

use alloc::string::String;
use alloc::vec::Vec;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Severity {
    #[default]
    Info,
    Warn,
    Fatal,
}

impl Severity {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Warn => "warn",
            Self::Fatal => "fatal",
        }
    }

    pub fn from_word(s: &str) -> Option<Self> {
        match s {
            "info" => Some(Self::Info),
            "warn" => Some(Self::Warn),
            "fatal" => Some(Self::Fatal),
            _ => None,
        }
    }
}

/// One failure-pattern rule (fields per docs/02-components.md table).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FailurePattern {
    pub id: String,
    pub title: String,
    pub contains: Vec<String>,
    pub absent: Vec<String>,
    /// Optional stage filter (`st=<stage>` in the line).
    pub stage: Option<String>,
    pub severity: Severity,
    pub causes: Vec<String>,
    pub suggestions: Vec<String>,
    pub applies_to: String,
}

/// Match all patterns against the log lines: a pattern fires when every
/// `contains` string appears, no `absent` string appears, and (when set) the
/// required stage marker `st=<stage>` is present.
// spec: docs/02-components.md (match conditions)
pub fn match_patterns<'a>(
    patterns: &'a [FailurePattern],
    lines: &[String],
) -> Vec<&'a FailurePattern> {
    let joined = {
        let mut j = String::new();
        for l in lines {
            j.push_str(l);
            j.push('\n');
        }
        j
    };
    let mut out = Vec::new();
    for p in patterns {
        let all_contains = p.contains.iter().all(|c| joined.contains(c.as_str()));
        let none_absent = p.absent.iter().all(|a| !joined.contains(a.as_str()));
        let stage_ok = match &p.stage {
            Some(s) => joined.contains(&alloc::format!("st={s}")),
            None => true,
        };
        if all_contains && none_absent && stage_ok {
            out.push(p);
        }
    }
    out
}

/// Load patterns from YAML text (host tools; examples/failure-pattern.yaml
/// shape). Requires the `std` feature (uses the shared YAML-subset parser).
#[cfg(feature = "std")]
pub fn load_yaml(src: &str) -> Result<Vec<FailurePattern>, String> {
    let parsed = gl_profile::yaml::parse(src).map_err(|e| format!("{e}"))?;
    let seq = parsed.root.as_seq().ok_or("patterns root must be a list")?;
    let mut out = Vec::with_capacity(seq.len());
    for (i, item) in seq.iter().enumerate() {
        let m = item
            .as_map()
            .ok_or_else(|| format!("pattern[{i}] must be a mapping"))?;
        let get = |k: &str| m.iter().find(|(n, _)| n == k).map(|(_, v)| v);
        let str_list = |k: &str| -> Result<Vec<String>, String> {
            match get(k) {
                None => Ok(Vec::new()),
                Some(gl_profile::yaml::Value::Seq(s)) => {
                    let mut v = Vec::with_capacity(s.len());
                    for item in s {
                        match item {
                            gl_profile::yaml::Value::Str(t) => v.push(t.clone()),
                            _ => return Err(format!("pattern[{i}].{k}: must be a string list")),
                        }
                    }
                    Ok(v)
                }
                Some(_) => Err(format!("pattern[{i}].{k}: must be a list")),
            }
        };
        let mut contains = Vec::new();
        let mut absent = Vec::new();
        let mut stage = None;
        if let Some(mv) = get("match").and_then(|v| v.as_map()) {
            for (k, v) in mv {
                match k.as_str() {
                    "contains" => match v {
                        gl_profile::yaml::Value::Seq(s) => {
                            for it in s {
                                match it {
                                    gl_profile::yaml::Value::Str(t) => contains.push(t.clone()),
                                    _ => {
                                        return Err(format!(
                                            "pattern[{i}].match.contains: strings only"
                                        ));
                                    }
                                }
                            }
                        }
                        _ => return Err(format!("pattern[{i}].match.contains: must be a list")),
                    },
                    "absent" => match v {
                        gl_profile::yaml::Value::Seq(s) => {
                            for it in s {
                                match it {
                                    gl_profile::yaml::Value::Str(t) => absent.push(t.clone()),
                                    _ => {
                                        return Err(format!(
                                            "pattern[{i}].match.absent: strings only"
                                        ));
                                    }
                                }
                            }
                        }
                        _ => return Err(format!("pattern[{i}].match.absent: must be a list")),
                    },
                    "stage" => match v {
                        gl_profile::yaml::Value::Str(t) => stage = Some(t.clone()),
                        _ => return Err(format!("pattern[{i}].match.stage: must be a string")),
                    },
                    other => return Err(format!("pattern[{i}].match: unknown key '{other}'")),
                }
            }
        }
        let severity = match get("severity") {
            Some(gl_profile::yaml::Value::Str(s)) => Severity::from_word(s)
                .ok_or_else(|| format!("pattern[{i}].severity: info|warn|fatal"))?,
            _ => return Err(format!("pattern[{i}].severity: required")),
        };
        let id = match get("id") {
            Some(gl_profile::yaml::Value::Str(s)) => s.clone(),
            _ => return Err(format!("pattern[{i}].id: required")),
        };
        let title = match get("title") {
            Some(gl_profile::yaml::Value::Str(s)) => s.clone(),
            _ => return Err(format!("pattern[{i}].title: required")),
        };
        out.push(FailurePattern {
            id,
            title,
            contains,
            absent,
            stage,
            severity,
            causes: str_list("causes")?,
            suggestions: str_list("suggestions")?,
            applies_to: match get("applies_to") {
                Some(gl_profile::yaml::Value::Str(s)) => s.clone(),
                _ => String::from("all"),
            },
        });
    }
    Ok(out)
}
