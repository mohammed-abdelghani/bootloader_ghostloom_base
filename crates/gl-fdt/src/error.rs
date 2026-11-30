//! Typed errors for DTB parsing/serialization (agent-docs/docs/AGENTS.md §4).

use core::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FdtError {
    /// Blob shorter than the FDT header, or truncated blocks.
    TooShort,
    /// Magic is not 0xd00dfeed.
    BadMagic,
    /// Structure block contains an unknown token or unbalanced nodes.
    BadStructure,
    /// Property name offset lies outside the strings block.
    BadStrings,
    /// Version below the last compatible version we accept.
    UnsupportedVersion,
    /// Path does not exist for the requested edit.
    NoSuchPath,
}

impl fmt::Display for FdtError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooShort => f.write_str("dtb too short"),
            Self::BadMagic => f.write_str("dtb bad magic"),
            Self::BadStructure => f.write_str("dtb structure block invalid"),
            Self::BadStrings => f.write_str("dtb strings block invalid"),
            Self::UnsupportedVersion => f.write_str("dtb version unsupported"),
            Self::NoSuchPath => f.write_str("dtb path not found"),
        }
    }
}
