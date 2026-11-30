//! GhostLoom Device Profile (docs/07): typed document, YAML-subset loader
//! (host), lint rules L-001…L-020, and the `.glp` binary codec (ADR-0015
//! draft). Host tools load YAML → lint → build `.glp`; the firmware decodes
//! `.glp` only (no YAML parsing, no std).

#![cfg_attr(not(feature = "std"), no_std)]
extern crate alloc;

pub mod build_prop;
pub mod error;
pub mod glp;
pub mod lint;
pub mod loader;
pub mod types;
pub mod value;
#[cfg(feature = "std")]
pub mod yaml;

pub use error::ProfileError;
pub use lint::{LintFinding, LintSeverity, is_clean, lint_profile};
pub use types::*;

/// YAML source loading (host tools only — needs std).
#[cfg(feature = "std")]
impl Profile {
    /// Parse and load a profile from a YAML string.
    pub fn from_yaml_str(src: &str) -> Result<Profile, ProfileError> {
        let parsed = yaml::parse(src).map_err(|e| ProfileError::Yaml(e.to_string()))?;
        Profile::from_value(&parsed.root, parsed.unverified)
    }

    /// Parse and load a profile from a YAML file.
    pub fn from_yaml_file(path: &str) -> Result<Profile, ProfileError> {
        let src = std::fs::read_to_string(path)
            .map_err(|e| ProfileError::Yaml(alloc::format!("read {path}: {e}")))?;
        Self::from_yaml_str(&src)
    }
}
