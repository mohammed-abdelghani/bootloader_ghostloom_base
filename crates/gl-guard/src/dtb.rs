//! Guard G1 DTB rules (docs/09-security-model.md): apply the profile's `guard.dtb_rules` to
//! the guest DTB before handoff — disable storage nodes and drop their aliases.
//!
//! `add_reserved` entries in the profile carry names only; concrete base/size
//! come from the handoff/ghost-region path (gl-loader `HandoffParams`), never
//! invented here. This nucleus therefore rejects them loudly instead
//! of guessing.
//!
//! spec: docs/09-security-model.md + docs/06-device-profile-reference.md (guard.dtb_rules)

use gl_fdt::{DeviceTree, FdtError};
use gl_profile::DtbRules;

/// Why a `dtb_rules` set could not be applied.
#[derive(Debug)]
pub enum DtbRulesError {
    /// `add_reserved` needs base/size that the profile schema does not carry.
    UnsupportedReserved,
    /// Underlying FDT edit failure (missing node/alias, bad path).
    Fdt(FdtError),
}

impl core::fmt::Display for DtbRulesError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::UnsupportedReserved => {
                f.write_str("dtb_rules.add_reserved needs base/size from the handoff path")
            }
            Self::Fdt(e) => write!(f, "dtb edit failed: {e}"),
        }
    }
}

impl From<FdtError> for DtbRulesError {
    fn from(e: FdtError) -> Self {
        Self::Fdt(e)
    }
}

/// Apply G1 rules to `tree`. Fails before mutating when `add_reserved` is
/// present (see [`DtbRulesError::UnsupportedReserved`]).
pub fn apply_dtb_rules(tree: &mut DeviceTree, rules: &DtbRules) -> Result<(), DtbRulesError> {
    if !rules.add_reserved.is_empty() {
        return Err(DtbRulesError::UnsupportedReserved);
    }
    for node in &rules.disable_nodes {
        tree.disable_node(node)?;
    }
    for alias in &rules.remove_aliases {
        tree.remove_alias(alias)?;
    }
    Ok(())
}
