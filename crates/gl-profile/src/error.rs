//! Typed errors for profile loading (agent-docs/docs/AGENTS.md §4).

use alloc::string::String;
use core::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfileError {
    Yaml(String),
    /// Key not present in the schema (additionalProperties: false).
    UnknownKey {
        path: String,
    },
    /// Required field/section missing.
    MissingField {
        path: String,
    },
    /// Value has the wrong scalar/structure type.
    TypeMismatch {
        path: String,
        expected: &'static str,
    },
    /// Value is not a known enum member.
    BadEnum {
        path: String,
        value: String,
    },
    /// Value parsed but rejected by a semantic rule.
    BadValue {
        path: String,
        message: String,
    },
}

impl fmt::Display for ProfileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Yaml(m) => core::write!(f, "yaml: {m}"),
            Self::UnknownKey { path } => core::write!(f, "unknown key: {path}"),
            Self::MissingField { path } => core::write!(f, "missing field: {path}"),
            Self::TypeMismatch { path, expected } => {
                core::write!(f, "type mismatch at {path}: expected {expected}")
            }
            Self::BadEnum { path, value } => core::write!(f, "bad enum value at {path}: {value}"),
            Self::BadValue { path, message } => core::write!(f, "bad value at {path}: {message}"),
        }
    }
}
