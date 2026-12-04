//! Per-device `build.prop` parser (docs/04-development.md + docs/03-building.md): the
//! host-side metadata file of a board — display dimensions for host rendering
//! (`gl.display.*`) and device identity (`ro.product.*`) in the familiar
//! Android Java-properties format. This is NOT the firmware configuration:
//! the Device Profile (docs/06-device-profile-reference.md) stays the firmware authority; the
//! host tools read this file only (docs/10-design-decisions.md).
//!
//! Grammar (subset): `key=value` lines, `#` comment lines and blank lines are
//! skipped, surrounding whitespace is trimmed, the first `=` splits key from
//! value. Duplicate keys are rejected (a device file must be unambiguous).

use alloc::string::String;
use alloc::vec::Vec;

/// Parse failure with the offending line number (1-based).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildPropError {
    /// A line without `=` (comments and blanks are skipped before this).
    MissingEquals(usize),
    /// An empty key or a key containing whitespace.
    InvalidKey(usize),
    /// The same key appears twice — a device file must be unambiguous.
    DuplicateKey { key: String, line: usize },
}

/// Parsed `build.prop`: ordered key/value entries.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BuildProp {
    entries: Vec<(String, String)>,
}

impl BuildProp {
    /// Value of `key`, if present.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    /// Value of `key` parsed as a `u32` (decimal), if present and valid.
    pub fn get_u32(&self, key: &str) -> Option<u32> {
        self.get(key).and_then(|v| v.parse().ok())
    }

    /// All entries in file order (for display/inspection).
    pub fn entries(&self) -> &[(String, String)] {
        &self.entries
    }
}

/// Parse a `build.prop` source (docs/04-development.md per-device file, docs/03-building.md …).
// spec: docs/04-development.md (per-device tree) + docs/06-device-profile-reference.md (display facts stay in the profile)
pub fn parse(src: &str) -> Result<BuildProp, BuildPropError> {
    let mut prop = BuildProp::default();
    for (idx, raw) in src.lines().enumerate() {
        let line_no = idx + 1;
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(BuildPropError::MissingEquals(line_no));
        };
        let key = key.trim();
        if key.is_empty() || key.split_whitespace().count() != 1 {
            return Err(BuildPropError::InvalidKey(line_no));
        }
        if prop.get(key).is_some() {
            return Err(BuildPropError::DuplicateKey {
                key: String::from(key),
                line: line_no,
            });
        }
        prop.entries
            .push((String::from(key), String::from(value.trim())));
    }
    Ok(prop)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;

    #[test]
    fn parses_keys_values_and_skips_comments() {
        // spec: docs/04-development.md — build.prop is the per-device host metadata file
        let src = "# comment\n\nro.product.manufacturer = qemu\nro.product.device=virt\n";
        let p = parse(src).unwrap_or_else(|_| BuildProp::default());
        assert_eq!(p.get("ro.product.manufacturer"), Some("qemu"));
        assert_eq!(p.get("ro.product.device"), Some("virt"));
        assert_eq!(p.get("missing"), None);
        assert_eq!(p.entries().len(), 2);
    }

    #[test]
    fn reads_display_dimensions_as_u32() {
        let src = "gl.display.width=720\ngl.display.height=1600\n";
        let p = parse(src).unwrap_or_else(|_| BuildProp::default());
        assert_eq!(p.get_u32("gl.display.width"), Some(720));
        assert_eq!(p.get_u32("gl.display.height"), Some(1600));
        assert_eq!(p.get_u32("gl.display.depth"), None);
        // non-numeric value parses as absent dimension
        let bad = parse("gl.display.width=auto\n").unwrap_or_else(|_| BuildProp::default());
        assert_eq!(bad.get_u32("gl.display.width"), None);
    }

    #[test]
    fn first_equals_sign_splits_value() {
        let p = parse("ro.product.model=QEMU virt=fast\n").unwrap_or_else(|_| BuildProp::default());
        assert_eq!(p.get("ro.product.model"), Some("QEMU virt=fast"));
    }

    #[test]
    fn rejects_missing_equals_and_bad_keys() {
        assert_eq!(
            parse("just a line\n"),
            Err(BuildPropError::MissingEquals(1))
        );
        assert_eq!(parse("=value\n"), Err(BuildPropError::InvalidKey(1)));
        assert_eq!(parse("two words=1\n"), Err(BuildPropError::InvalidKey(1)));
    }

    #[test]
    fn rejects_duplicate_keys_with_line_number() {
        let err = parse("a=1\n# c\na=2\n").unwrap_err();
        assert_eq!(
            err,
            BuildPropError::DuplicateKey {
                key: String::from("a"),
                line: 3
            }
        );
    }
}
