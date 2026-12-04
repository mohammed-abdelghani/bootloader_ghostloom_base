//! `gl.toml` defaults reader (docs/07-gl-link-and-host-tools.md, docs/10-design-decisions.md): a real TOML parser
//! (`toml` crate) replacing the old hand-rolled subset. Semantics stay
//! flat: top-level `key = "value"` string pairs become defaults; sections
//! and non-string values are ignored (with a stderr note for sections,
//! since docs/07-gl-link-and-host-tools.md defines only the flat keys).

use std::collections::BTreeMap;
use std::path::Path;

/// Parse a `gl.toml` file into key → value. Missing file is an error;
/// callers treat "no gl.toml" as "no defaults".
pub fn load(path: &Path) -> Result<BTreeMap<String, String>, String> {
    let src = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let doc: toml::Table = toml::from_str(&src).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut out = BTreeMap::new();
    for (k, v) in &doc {
        match v {
            toml::Value::String(s) => {
                out.insert(k.clone(), s.clone());
            }
            toml::Value::Table(_) => {
                eprintln!("gl: gl.toml [{k}] section ignored — only flat keys are read");
            }
            other => {
                eprintln!("gl: gl.toml '{k}' has non-string value {other:?} — ignored");
            }
        }
    }
    Ok(out)
}

/// Load defaults: explicit `--config PATH`, else `./gl.toml` when present.
pub fn defaults(config_arg: Option<&str>) -> BTreeMap<String, String> {
    let path = match config_arg {
        Some(p) => std::path::PathBuf::from(p),
        None => Path::new("gl.toml").to_path_buf(),
    };
    if config_arg.is_none() && !path.exists() {
        return BTreeMap::new();
    }
    match load(&path) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("gl: ignoring {e}");
            BTreeMap::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_flat_keys() {
        let dir = std::env::temp_dir().join(format!("gltoml-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("gl.toml");
        std::fs::write(
            &p,
            "# comment\nboard = \"qemu-virt-aarch64\"\nlink = 'tcp:127.0.0.1:4444'\n\
             [run]\ncmdline = \"console=ttyAMA0\"\nignored_under_section = 1\n",
        )
        .unwrap();
        let m = load(&p).unwrap();
        assert_eq!(m["board"], "qemu-virt-aarch64");
        assert_eq!(m["link"], "tcp:127.0.0.1:4444");
        // Section contents must NOT leak into the flat map.
        assert!(!m.contains_key("cmdline"));
        assert!(!m.contains_key("ignored_under_section"));
        assert!(!m.contains_key("run"));
    }

    #[test]
    fn rejects_invalid_toml() {
        let dir = std::env::temp_dir().join(format!("gltoml-bad-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("gl.toml");
        std::fs::write(&p, "board = \"unterminated\n").unwrap();
        assert!(load(&p).is_err());
    }
}
