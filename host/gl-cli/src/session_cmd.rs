//! `gl session ls|show|export` — local session-package management
//! (docs/11 §1, §5). The manifest is parsed host-side with the profile
//! YAML-subset parser (`gl_profile::yaml`, std only — the firmware never
//! sees YAML). `replay` needs the GL-Link device session and is refused in
//! `main.rs` until that loop lands.

use std::path::{Path, PathBuf};

use gl_profile::value::Value;

/// One row of `gl session ls`.
#[derive(Debug)]
pub struct SessionRow {
    pub name: String,
    /// `manifest.yaml` fields; empty when `error` is set.
    pub session_id: String,
    pub board: String,
    pub exposure: String,
    pub outcome: String,
    pub created: String,
    /// Parse/read failure — the row stays listed so corruption is visible.
    pub error: Option<String>,
}

/// Flattened manifest fields for `gl session show`.
#[derive(Debug, Default)]
pub struct ManifestInfo {
    pub session_id: String,
    pub created: String,
    pub board: String,
    pub profile_hash: String,
    pub ghostloom_version: String,
    pub guard_levels: Vec<String>,
    pub exposure: String,
    /// (name, size, sha256) per boot image.
    pub images: Vec<(String, u64, String)>,
    pub cmdline: String,
    /// (partition, crc32c) per pre-verify entry.
    pub pre_verify: Vec<(String, String)>,
    /// (result, details) when post-verify ran.
    pub post_verify: Option<(String, Vec<String>)>,
    pub outcome: Option<String>,
    /// (event, ms) boot timeline.
    pub timeline: Vec<(String, u64)>,
}

fn scalar(v: &Value) -> String {
    match v {
        Value::Str(s) => s.clone(),
        Value::Int(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Percent(n) => format!("{n}%"),
        Value::Size(n) => n.to_string(),
        Value::Map(_) | Value::Seq(_) => String::new(),
    }
}

fn map_get<'a>(m: &'a [(String, Value)], key: &str) -> Option<&'a Value> {
    m.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

fn as_map(v: &Value) -> &[(String, Value)] {
    match v {
        Value::Map(m) => m,
        _ => &[],
    }
}

fn as_seq(v: &Value) -> &[Value] {
    match v {
        Value::Seq(s) => s,
        _ => &[],
    }
}

/// `manifest.yaml` inside a session directory.
pub fn manifest_in(dir: &Path) -> PathBuf {
    dir.join("manifest.yaml")
}

/// Resolve a user argument to the session directory: a directory (with or
/// without `manifest.yaml`), or a direct `manifest.yaml` path.
pub fn session_dir(arg: &str) -> PathBuf {
    let p = PathBuf::from(arg);
    if p.is_dir() {
        p
    } else if p.file_name().map(|n| n == "manifest.yaml").unwrap_or(false) {
        p.parent().map(Path::to_path_buf).unwrap_or(p)
    } else {
        p
    }
}

/// Parse `manifest.yaml` (docs/11 §5 subset emitted by
/// `gl_core::SessionManifest::to_yaml`) into display fields.
#[allow(clippy::field_reassign_with_default)] // conditional manifest fields
pub fn load_manifest(path: &Path) -> Result<ManifestInfo, String> {
    let src = std::fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let parsed = gl_profile::yaml::parse(&src).map_err(|e| format!("{e}"))?;
    let root = as_map(&parsed.root);
    let mut info = ManifestInfo::default();
    info.session_id = map_get(root, "session_id").map(scalar).unwrap_or_default();
    info.created = map_get(root, "created").map(scalar).unwrap_or_default();
    info.board = map_get(root, "board").map(scalar).unwrap_or_default();
    info.profile_hash = map_get(root, "profile_hash")
        .map(scalar)
        .unwrap_or_default();
    info.ghostloom_version = map_get(root, "ghostloom_version")
        .map(scalar)
        .unwrap_or_default();
    info.guard_levels = map_get(root, "guard_levels")
        .map(|v| as_seq(v).iter().map(scalar).collect())
        .unwrap_or_default();
    info.exposure = map_get(root, "exposure").map(scalar).unwrap_or_default();
    if let Some(images) = map_get(root, "images") {
        for (name, v) in as_map(images) {
            let m = as_map(v);
            let sha = map_get(m, "sha256").map(scalar).unwrap_or_default();
            let size = map_get(m, "size").map(|v| match v {
                Value::Int(n) => *n,
                _ => 0,
            });
            info.images.push((name.clone(), size.unwrap_or(0), sha));
        }
    }
    info.cmdline = map_get(root, "cmdline").map(scalar).unwrap_or_default();
    if let Some(pv) = map_get(root, "pre_verify") {
        for item in as_seq(pv) {
            let m = as_map(item);
            let partition = map_get(m, "partition").map(scalar).unwrap_or_default();
            let crc = map_get(m, "crc32c").map(scalar).unwrap_or_default();
            info.pre_verify.push((partition, crc));
        }
    }
    if let Some(Value::Map(m)) = map_get(root, "post_verify") {
        let result = map_get(m, "result").map(scalar).unwrap_or_default();
        let details = map_get(m, "details")
            .map(|v| as_seq(v).iter().map(scalar).collect())
            .unwrap_or_default();
        info.post_verify = Some((result, details));
    }
    if let Some(s) = map_get(root, "outcome")
        .map(scalar)
        .filter(|s| s != "null" && !s.is_empty())
    {
        info.outcome = Some(s);
    }
    if let Some(tl) = map_get(root, "timeline_ms") {
        for (k, v) in as_map(tl) {
            if let Value::Int(n) = v {
                info.timeline.push((k.clone(), *n));
            }
        }
    }
    Ok(info)
}

/// List session directories under `dir`: every immediate subdirectory that
/// contains `manifest.yaml`. The dir itself is also accepted when it holds
/// one (single-session export).
pub fn list_sessions(dir: &Path) -> Result<Vec<SessionRow>, String> {
    if !dir.is_dir() {
        return Err(format!("{}: not a directory", dir.display()));
    }
    let mut rows = Vec::new();
    let mut push = |path: PathBuf, name: String| {
        let mpath = manifest_in(&path);
        match load_manifest(&mpath) {
            Ok(info) => rows.push(SessionRow {
                name,
                session_id: info.session_id,
                board: info.board,
                exposure: info.exposure,
                outcome: info.outcome.unwrap_or_default(),
                created: info.created,
                error: None,
            }),
            Err(e) => rows.push(SessionRow {
                name,
                session_id: String::new(),
                board: String::new(),
                exposure: String::new(),
                outcome: String::new(),
                created: String::new(),
                error: Some(e),
            }),
        }
    };
    if manifest_in(dir).exists() {
        let name = dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| dir.display().to_string());
        push(dir.to_path_buf(), name);
        return Ok(rows);
    }
    let entries = std::fs::read_dir(dir).map_err(|e| format!("read {}: {e}", dir.display()))?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() && manifest_in(&path).exists() {
            let name = entry.file_name().to_string_lossy().into_owned();
            push(path, name);
        }
    }
    rows.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(rows)
}

/// Recursively copy `src` into `dst`; returns the number of files copied.
pub fn export_session(src: &Path, dst: &Path) -> Result<usize, String> {
    let src = session_dir(&src.to_string_lossy());
    if !src.is_dir() {
        return Err(format!("{}: not a session directory", src.display()));
    }
    copy_dir_all(&src, dst)
}

fn copy_dir_all(src: &Path, dst: &Path) -> Result<usize, String> {
    std::fs::create_dir_all(dst).map_err(|e| format!("create {}: {e}", dst.display()))?;
    let mut count = 0usize;
    for entry in std::fs::read_dir(src).map_err(|e| format!("read {}: {e}", src.display()))? {
        let entry = entry.map_err(|e| format!("read {}: {e}", src.display()))?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if from.is_dir() {
            count += copy_dir_all(&from, &to)?;
        } else {
            std::fs::copy(&from, &to).map_err(|e| format!("copy {}: {e}", from.display()))?;
            count += 1;
        }
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gl_core::{
        ImageDigest, PostVerify, PreVerifyEntry, SessionId, SessionManifest, SessionOutcome,
        VerifyResult,
    };
    use gl_profile::{Exposure, GuardLevel};
    use std::collections::BTreeMap;

    fn tmp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("gl-cli-{}-{}", std::process::id(), tag));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn sample_manifest() -> SessionManifest {
        let mut m = SessionManifest::new(SessionId::from_entropy([7; 16]), Exposure::M0);
        m.created = String::from("2026-12-01T00:00:00Z");
        m.board = String::from("qemu-virt-aarch64");
        m.profile_hash = String::from("sha256:abc");
        m.guard_levels = vec![GuardLevel::G0, GuardLevel::G1];
        m.images.insert(
            String::from("kernel"),
            ImageDigest {
                sha256: String::from("h1"),
                size: 1024,
            },
        );
        m.images.insert(
            String::from("dtb"),
            ImageDigest {
                sha256: String::from("h2"),
                size: 64,
            },
        );
        m.cmdline = String::from("console=ttyAMA0");
        m.pre_verify = vec![PreVerifyEntry {
            partition: String::from("rootfs"),
            crc32c: 0x1a2b_3c4d,
            sha256: None,
        }];
        m.post_verify = Some(PostVerify {
            result: VerifyResult::Clean,
            details: Vec::new(),
        });
        m.outcome = Some(SessionOutcome::Exited);
        m.timeline_ms = BTreeMap::from([
            (String::from("S2.console_up"), 12u64),
            (String::from("S7.handoff"), 910u64),
        ]);
        m
    }

    #[test]
    fn manifest_yaml_roundtrips_through_loader() {
        let dir = tmp_dir("roundtrip");
        let mpath = dir.join("manifest.yaml");
        std::fs::write(&mpath, sample_manifest().to_yaml()).unwrap();
        let info = load_manifest(&mpath).unwrap();
        assert_eq!(info.session_id, sample_manifest().session_id.to_string());
        assert_eq!(info.board, "qemu-virt-aarch64");
        assert_eq!(info.exposure, "M0");
        assert_eq!(info.outcome.as_deref(), Some("EXITED"));
        assert_eq!(info.guard_levels, vec!["G0", "G1"]);
        assert_eq!(info.images.len(), 2);
        let kernel = info.images.iter().find(|(n, _, _)| n == "kernel").unwrap();
        assert_eq!(kernel.1, 1024);
        assert_eq!(kernel.2, "h1");
        assert_eq!(info.pre_verify.len(), 1);
        assert_eq!(info.pre_verify[0].0, "rootfs");
        assert_eq!(info.post_verify.as_ref().unwrap().0, "CLEAN");
        assert_eq!(info.timeline.len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn list_sessions_marks_broken_manifest() {
        let dir = tmp_dir("list");
        let good = dir.join("sess-a");
        std::fs::create_dir_all(&good).unwrap();
        std::fs::write(manifest_in(&good), sample_manifest().to_yaml()).unwrap();
        let bad = dir.join("sess-b");
        std::fs::create_dir_all(&bad).unwrap();
        std::fs::write(manifest_in(&bad), "not yaml at all\n").unwrap();
        let rows = list_sessions(&dir).unwrap();
        assert_eq!(rows.len(), 2);
        let a = rows.iter().find(|r| r.name == "sess-a").unwrap();
        assert!(a.error.is_none());
        assert_eq!(a.outcome, "EXITED");
        let b = rows.iter().find(|r| r.name == "sess-b").unwrap();
        assert!(b.error.is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn export_copies_session_tree() {
        let src = tmp_dir("export-src");
        std::fs::write(manifest_in(&src), sample_manifest().to_yaml()).unwrap();
        std::fs::write(src.join("blackbox.bin"), b"bb").unwrap();
        let dst = tmp_dir("export-dst");
        let n = export_session(&src, &dst).unwrap();
        assert_eq!(n, 2);
        assert!(dst.join("manifest.yaml").exists());
        assert!(dst.join("blackbox.bin").exists());
        let _ = std::fs::remove_dir_all(&src);
        let _ = std::fs::remove_dir_all(&dst);
    }
}
