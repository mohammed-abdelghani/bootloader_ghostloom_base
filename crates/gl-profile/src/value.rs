//! Profile document IR — the value tree shared by the YAML loader (std) and
//! the .glp codec (no_std). The firmware never sees YAML: it decodes .glp
//! straight into this IR and then into [`Profile`](crate::Profile).

use alloc::string::String;
use alloc::vec::Vec;

/// A profile document value.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Str(String),
    Int(u64),
    Bool(bool),
    /// `25%` — used by `ram_budget`.
    Percent(u8),
    /// `1GiB`/`512KiB`/`4096B` — byte count.
    Size(u64),
    Map(Vec<(String, Value)>),
    Seq(Vec<Value>),
}

impl Value {
    pub fn as_map(&self) -> Option<&Vec<(String, Value)>> {
        match self {
            Value::Map(m) => Some(m),
            _ => None,
        }
    }

    pub fn as_seq(&self) -> Option<&Vec<Value>> {
        match self {
            Value::Seq(s) => Some(s),
            _ => None,
        }
    }
}
