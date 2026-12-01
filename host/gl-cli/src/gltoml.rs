//! Minimal `gl.toml` reader (docs/11 §1): flat `key = "value"` pairs with
//! `#` comments and `[section]` headers (skipped). Covers the documented
//! defaults — `board`, `link`, `kernel`, `dtb`, `initrd`, `cmdline`,
//! `exposure`, `timeout` — without pulling a TOML crate into the host tool.
//! Values containing `#` or newlines are out of scope for this subset.

use std::collections::BTreeMap;
use std::path::Path;

/// Parse a `gl.toml` file into key → value. Missing file is an error;
/// callers treat "no gl.toml" as "no defaults".
pub fn load(path: &Path) -> Result<BTreeMap<String, String>, String> {
    let src = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut out = BTreeMap::new();
    for (ln, raw) in src.lines().enumerate() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() || line.starts_with('[') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            return Err(format!(
                "{}:{}: expected `key = value`",
                path.display(),
                ln + 1
            ));
        };
        let key = k.trim().to_string();
        if key.is_empty() {
            return Err(format!("{}:{}: empty key", path.display(), ln + 1));
        }
        // Strip one layer of matching quotes; bare values pass through.
        let val = v.trim();
        let val = if val.len() >= 2
            && ((val.starts_with('"') && val.ends_with('"'))
                || (val.starts_with('\'') && val.ends_with('\'')))
        {
            &val[1..val.len() - 1]
        } else {
            val
        };
        out.insert(key, val.to_string());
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
        // [section] headers are skipped but their keys still parse flat —
        // documented subset: sections carry no semantics.
        assert_eq!(m["cmdline"], "console=ttyAMA0");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_garbage() {
        let dir = std::env::temp_dir().join(format!("gltoml-bad-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("bad.toml");
        std::fs::write(&p, "not a pair\n").unwrap();
        assert!(load(&p).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
