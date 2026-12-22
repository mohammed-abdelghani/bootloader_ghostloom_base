//! `gl session ls|show|export|replay` + `gl duel` — session-package
//! management and the command entry points (docs/07-gl-link-and-host-tools.md).
//! The manifest is parsed host-side with the profile YAML-subset parser
//! (`gl_profile::yaml`, std only — the firmware never sees YAML).

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use gl_profile::value::Value;

use crate::ui::{self, Palette, SYM_BULLET, SYM_OK, Sev};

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

/// Parse `manifest.yaml` (docs/07-gl-link-and-host-tools.md subset emitted by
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

// ---------------------------------------------------------------------------
// Session recording + replay (docs/07-gl-link-and-host-tools.md `.ghost` subset, host-side).
//
// A recording is a directory with `manifest.yaml` + `images/<name>` — the
// replayable content of a `gl run` session. Device-side Black Box / Timeline
// capture is Phase-2 firmware work; until then the recording holds exactly
// what the host uploaded, which is what replay needs.
// ---------------------------------------------------------------------------

/// Write a replayable recording into `dir`: `manifest.yaml` plus each image
/// under `images/<name>`. `manifest_yaml` is produced by the caller via
/// `gl_core::SessionManifest::to_yaml`.
pub fn write_recording(
    dir: &Path,
    manifest_yaml: &str,
    images: &[(&str, &[u8])],
) -> Result<(), String> {
    let img_dir = dir.join("images");
    std::fs::create_dir_all(&img_dir).map_err(|e| format!("create {}: {e}", img_dir.display()))?;
    for (name, data) in images {
        let p = img_dir.join(name);
        std::fs::write(&p, data).map_err(|e| format!("write {}: {e}", p.display()))?;
    }
    let mpath = manifest_in(dir);
    std::fs::write(&mpath, manifest_yaml).map_err(|e| format!("write {}: {e}", mpath.display()))?;
    Ok(())
}

/// Build the `manifest.yaml` text for a just-run session.
pub fn manifest_for_run(
    session_id: [u8; 16],
    board: &str,
    exposure: &str,
    images: &[(&str, &[u8])],
    cmdline: &str,
) -> String {
    use std::collections::BTreeMap;
    let sid = gl_core::SessionId::from_entropy(session_id);
    let exp = match exposure.to_ascii_lowercase().as_str() {
        "m1" => gl_profile::Exposure::M1,
        "m2" => gl_profile::Exposure::M2,
        _ => gl_profile::Exposure::M0,
    };
    let mut m = gl_core::SessionManifest::new(sid, exp);
    m.created = std::process::Command::new("date")
        .args(["-u", "+%Y-%m-%dT%H:%M:%SZ"])
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    m.board = board.to_string();
    m.guard_levels = vec![gl_profile::GuardLevel::G0, gl_profile::GuardLevel::G1];
    m.cmdline = cmdline.to_string();
    let mut digests = BTreeMap::new();
    for (name, data) in images {
        digests.insert(
            (*name).to_string(),
            gl_core::manifest::ImageDigest {
                sha256: gl_core::sha256_hex(data),
                size: data.len() as u64,
            },
        );
    }
    m.images = digests;
    m.to_yaml()
}

/// Role for a recorded image name (`kernel`/`dtb`/`initrd`).
fn role_of(name: &str) -> Option<u8> {
    match name {
        "kernel" => Some(gl_link::payload::ROLE_KERNEL),
        "dtb" => Some(gl_link::payload::ROLE_DTB),
        "initrd" => Some(gl_link::payload::ROLE_INITRD),
        _ => None,
    }
}

/// Replay a recorded session onto a device: handshake → SESSION_OPEN →
/// upload the recorded images → SESSION_CLOSE. Returns a summary line.
pub fn replay_session(dir: &Path, link: &str, timeout_secs: u64) -> Result<String, String> {
    let info = load_manifest(&manifest_in(dir))?;
    let t = std::time::Duration::from_secs(30);
    let caps =
        gl_link::payload::CAP_CONSOLE | gl_link::payload::CAP_SESSION | gl_link::payload::CAP_FILE;
    let mut client = crate::link_client::LinkClient::connect(link, caps, t)
        .map_err(|e| format!("{link}: {e}"))?;

    let exposure = match info.exposure.to_ascii_lowercase().as_str() {
        "m1" => gl_link::payload::EXP_M1,
        "m2" => gl_link::payload::EXP_M2,
        _ => gl_link::payload::EXP_M0,
    };
    let guards: Vec<u8> = info
        .guard_levels
        .iter()
        .filter_map(|g| match g.to_ascii_uppercase().as_str() {
            "G0" => Some(gl_link::payload::GUARD_G0),
            "G1" => Some(gl_link::payload::GUARD_G1),
            "G2" => Some(gl_link::payload::GUARD_G2),
            "G3" => Some(gl_link::payload::GUARD_G3),
            _ => None,
        })
        .collect();
    let guards = if guards.is_empty() {
        vec![gl_link::payload::GUARD_G0, gl_link::payload::GUARD_G1]
    } else {
        guards
    };
    client
        .open_session(
            &gl_link::payload::SessionOpen {
                // A replay is a NEW session — fresh UUIDv4, not the recorded
                // one (docs/01-architecture.md: ids are unique per session).
                session_id: crate::link_client::session_id_entropy(),
                exposure,
                on_full: gl_link::payload::ONFULL_SNAPSHOT_ABORT,
                guard_levels: guards,
                verify_scope: vec![b"boot".to_vec()],
                cmdline: info.cmdline.clone().into_bytes(),
            },
            t,
        )
        .map_err(|e| format!("SESSION_OPEN: {e}"))?;

    // Upload in canonical role order; only names the manifest recorded.
    let mut uploaded = 0usize;
    for name in ["kernel", "dtb", "initrd"] {
        let Some(role) = role_of(name) else { continue };
        let path = dir.join("images").join(name);
        if !path.exists() {
            continue;
        }
        let data = std::fs::read(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
        client
            .upload_file(uploaded as u32 + 1, role, &data, t)
            .map_err(|e| format!("upload {name}: {e}"))?;
        uploaded += 1;
    }
    client
        .close_session(gl_link::payload::CLOSE_NORMAL, "replay")
        .map_err(|e| format!("SESSION_CLOSE: {e}"))?;
    let _ = timeout_secs; // replay is upload-only; console streaming is `gl run`'s job
    Ok(format!(
        "replayed {} image(s) from {}",
        uploaded,
        dir.display()
    ))
}

/// `gl duel A B` — compare two recorded sessions field-by-field plus a
/// line-level diff of their `events.log` captures (docs/07-gl-link-and-host-tools.md).
pub fn duel_sessions(a: &Path, b: &Path) -> Result<String, String> {
    fn cmp_line(out: &mut String, k: &str, va: &str, vb: &str) {
        if va == vb {
            out.push_str(&format!("  = {k}: {va}\n"));
        } else {
            out.push_str(&format!("  ! {k}:\n      A: {va}\n      B: {vb}\n"));
        }
    }
    let ia = load_manifest(&manifest_in(a))?;
    let ib = load_manifest(&manifest_in(b))?;
    let mut out = String::new();
    cmp_line(&mut out, "board", &ia.board, &ib.board);
    cmp_line(&mut out, "exposure", &ia.exposure, &ib.exposure);
    cmp_line(
        &mut out,
        "guard_levels",
        &ia.guard_levels.join(","),
        &ib.guard_levels.join(","),
    );
    cmp_line(&mut out, "cmdline", &ia.cmdline, &ib.cmdline);
    cmp_line(
        &mut out,
        "outcome",
        ia.outcome.as_deref().unwrap_or("-"),
        ib.outcome.as_deref().unwrap_or("-"),
    );
    // Images: union of names, sha256 compared.
    let mut names: Vec<&str> = ia.images.iter().map(|i| i.0.as_str()).collect();
    for (n, _, _) in &ib.images {
        if !names.contains(&n.as_str()) {
            names.push(n);
        }
    }
    names.sort_unstable();
    for n in names {
        let fa = ia.images.iter().find(|i| i.0 == n);
        let fb = ib.images.iter().find(|i| i.0 == n);
        match (fa, fb) {
            (Some(x), Some(y)) => cmp_line(
                &mut out,
                &format!("image {n}"),
                &format!("{}B sha256 {}", x.1, &x.2[..12.min(x.2.len())]),
                &format!("{}B sha256 {}", y.1, &y.2[..12.min(y.2.len())]),
            ),
            (Some(x), None) => out.push_str(&format!("  ! image {n}: only in A ({}B)\n", x.1)),
            (None, Some(y)) => out.push_str(&format!("  ! image {n}: only in B ({}B)\n", y.1)),
            (None, None) => {}
        }
    }
    // events.log: counts + first differing lines.
    let ea = std::fs::read_to_string(a.join("events.log")).unwrap_or_default();
    let eb = std::fs::read_to_string(b.join("events.log")).unwrap_or_default();
    let la: Vec<&str> = ea.lines().collect();
    let lb: Vec<&str> = eb.lines().collect();
    out.push_str(&format!(
        "  = events.log lines: A={} B={}\n",
        la.len(),
        lb.len()
    ));
    let mut shown = 0;
    for (i, (x, y)) in la.iter().zip(lb.iter()).enumerate() {
        if x != y && shown < 5 {
            out.push_str(&format!(
                "  ! events.log:{}:\n      A: {}\n      B: {}\n",
                i + 1,
                x,
                y
            ));
            shown += 1;
        }
    }
    if la.len() != lb.len() {
        out.push_str(&format!(
            "  ! events.log length differs ({} vs {})\n",
            la.len(),
            lb.len()
        ));
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// `--json` output (docs/07-gl-link-and-host-tools.md): machine-readable forms of ls/show.
// ---------------------------------------------------------------------------

pub fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// JSON array of session rows for `gl session ls --json`.
pub fn rows_json(rows: &[SessionRow]) -> String {
    let items: Vec<String> = rows
        .iter()
        .map(|r| {
            format!(
                "{{\"name\":\"{}\",\"session_id\":\"{}\",\"board\":\"{}\",\
                 \"exposure\":\"{}\",\"outcome\":\"{}\",\"created\":\"{}\",\"error\":{}}}",
                json_escape(&r.name),
                json_escape(&r.session_id),
                json_escape(&r.board),
                json_escape(&r.exposure),
                json_escape(&r.outcome),
                json_escape(&r.created),
                match &r.error {
                    Some(e) => format!("\"{}\"", json_escape(e)),
                    None => "null".to_string(),
                }
            )
        })
        .collect();
    format!("[{}]", items.join(","))
}

/// JSON object for `gl session show --json`.
pub fn info_json(info: &ManifestInfo) -> String {
    let images: Vec<String> = info
        .images
        .iter()
        .map(|(n, s, h)| {
            format!(
                "{{\"name\":\"{}\",\"size\":{},\"sha256\":\"{}\"}}",
                json_escape(n),
                s,
                json_escape(h)
            )
        })
        .collect();
    let pv: Vec<String> = info
        .pre_verify
        .iter()
        .map(|(p, c)| {
            format!(
                "{{\"partition\":\"{}\",\"crc32c\":\"{}\"}}",
                json_escape(p),
                json_escape(c)
            )
        })
        .collect();
    let tl: Vec<String> = info
        .timeline
        .iter()
        .map(|(k, v)| format!("{{\"event\":\"{}\",\"ms\":{}}}", json_escape(k), v))
        .collect();
    let post = match &info.post_verify {
        Some((r, d)) => format!(
            "{{\"result\":\"{}\",\"details\":[{}]}}",
            json_escape(r),
            d.iter()
                .map(|x| format!("\"{}\"", json_escape(x)))
                .collect::<Vec<_>>()
                .join(",")
        ),
        None => "null".to_string(),
    };
    format!(
        "{{\"session_id\":\"{}\",\"created\":\"{}\",\"board\":\"{}\",\
         \"profile_hash\":\"{}\",\"ghostloom_version\":\"{}\",\"guard_levels\":[{}],\
         \"exposure\":\"{}\",\"images\":[{}],\"cmdline\":\"{}\",\"pre_verify\":[{}],\
         \"post_verify\":{},\"outcome\":{},\"timeline_ms\":[{}]}}",
        json_escape(&info.session_id),
        json_escape(&info.created),
        json_escape(&info.board),
        json_escape(&info.profile_hash),
        json_escape(&info.ghostloom_version),
        info.guard_levels
            .iter()
            .map(|g| format!("\"{}\"", json_escape(g)))
            .collect::<Vec<_>>()
            .join(","),
        json_escape(&info.exposure),
        images.join(","),
        json_escape(&info.cmdline),
        pv.join(","),
        post,
        match &info.outcome {
            Some(o) => format!("\"{}\"", json_escape(o)),
            None => "null".to_string(),
        },
        tl.join(",")
    )
}

// ---------------------------------------------------------------------------
// Command entry points (`gl session …`, `gl duel …`) — UI wrappers over the
// helpers above; dispatched from main.rs.
// ---------------------------------------------------------------------------

/// `gl session ls|show|export` — local `.ghost` package management
/// (docs/07-gl-link-and-host-tools.md).
pub fn cmd_session(args: &[String]) -> ExitCode {
    const CMD: &str = "session";
    // Positional args only: skip"--session-dir" and its value.
    let mut pos: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--session-dir" {
            i += 2;
            continue;
        }
        if args[i].starts_with("--") {
            i += 1;
            continue;
        }
        pos.push(args[i].as_str());
        i += 1;
    }
    let flag_dir = crate::arg_value(args, "--session-dir");
    let json = args.iter().any(|a| a == "--json");
    match pos.first().copied() {
        Some("ls") => {
            let dir = pos.get(1).copied().or(flag_dir).unwrap_or("sessions");
            cmd_session_ls(dir, json)
        }
        Some("show") => match pos.get(1) {
            Some(t) => cmd_session_show(t, json),
            None => crate::fail(CMD, "show needs a session dir or manifest.yaml"),
        },
        Some("export") => match (pos.get(1), pos.get(2)) {
            (Some(s), Some(d)) => cmd_session_export(s, d),
            _ => crate::fail(CMD, "export needs <src> <dst>"),
        },
        Some("replay") => match pos.get(1) {
            Some(dir) => cmd_session_replay(dir, args),
            None => crate::fail(CMD, "replay needs a recorded session dir"),
        },
        _ => crate::fail(
            CMD,
            "usage: gl session ls|show|export|replay [dir] [--link SPEC]",
        ),
    }
}

fn cmd_session_ls(dir: &str, json: bool) -> ExitCode {
    const CMD: &str = "session";
    let rows = match list_sessions(std::path::Path::new(dir)) {
        Ok(r) => r,
        Err(e) => return crate::fail(CMD, &e),
    };
    if json {
        println!("{}", rows_json(&rows));
        return ExitCode::SUCCESS;
    }
    let p = Palette::stdout();
    let mut out = String::new();
    out.push_str(&ui::rule(&p, &format!("session ls · {dir}")));
    out.push('\n');
    if rows.is_empty() {
        out.push_str(&p.dim(&format!("{SYM_BULLET} no sessions under '{dir}'\n")));
    }
    for r in &rows {
        if let Some(e) = &r.error {
            out.push_str(&format!(
                "  {} {} {}\n",
                ui::badge(&p, Sev::Warn),
                p.accent(&r.name),
                p.dim(&format!("— manifest error: {e}"))
            ));
            continue;
        }
        let id8: String = r.session_id.chars().take(8).collect();
        out.push_str(&format!(
            "  {:<28} {:<10} {:<10} {:<8} {}\n",
            p.accent(&r.name),
            p.dim(if id8.is_empty() { "-" } else { &id8 }),
            p.accent(&r.board),
            p.dim(&r.exposure),
            p.dim(&r.created)
        ));
        out.push_str(&format!(
            "      {} {}\n",
            p.dim("outcome"),
            if r.outcome.is_empty() {
                p.dim("—")
            } else {
                p.accent(&r.outcome)
            }
        ));
    }
    println!("{out}");
    ExitCode::SUCCESS
}

fn cmd_session_show(target: &str, json: bool) -> ExitCode {
    const CMD: &str = "session";
    let dir = session_dir(target);
    let info = match load_manifest(&manifest_in(&dir)) {
        Ok(i) => i,
        Err(e) => {
            return crate::fail(CMD, &format!("{}: {e}", manifest_in(&dir).display()));
        }
    };
    if json {
        println!("{}", info_json(&info));
        return ExitCode::SUCCESS;
    }
    let p = Palette::stdout();
    let mut out = String::new();
    out.push_str(&ui::rule(&p, &format!("session show · {}", dir.display())));
    out.push('\n');
    let kv = |out: &mut String, k: &str, v: &str| {
        out.push_str(&ui::kv(&p, k, &p.accent(v)));
        out.push('\n');
    };
    kv(&mut out, "session_id", &info.session_id);
    kv(&mut out, "created", &info.created);
    kv(&mut out, "board", &info.board);
    kv(&mut out, "profile_hash", &info.profile_hash);
    kv(&mut out, "ghostloom_version", &info.ghostloom_version);
    kv(&mut out, "guard.levels", &info.guard_levels.join(","));
    kv(&mut out, "exposure", &info.exposure);
    kv(&mut out, "cmdline", &info.cmdline);
    if let Some(o) = &info.outcome {
        kv(&mut out, "outcome", o);
    }
    if !info.images.is_empty() {
        out.push_str(&ui::kv(&p, "images", ""));
        out.push('\n');
        for (name, size, sha) in &info.images {
            out.push_str(&format!(
                "    {} {} ({} B, sha256 {})\n",
                p.dim("-"),
                p.accent(name),
                size,
                p.dim(sha)
            ));
        }
    }
    if !info.pre_verify.is_empty() {
        out.push_str(&ui::kv(&p, "pre_verify", ""));
        out.push('\n');
        for (part, crc) in &info.pre_verify {
            out.push_str(&format!(
                "    {} {} {}\n",
                p.dim("-"),
                p.accent(part),
                p.dim(crc)
            ));
        }
    }
    if let Some((result, details)) = &info.post_verify {
        out.push_str(&ui::kv(&p, "post_verify", &p.accent(result)));
        out.push('\n');
        for d in details {
            out.push_str(&ui::bullet(&p, d));
            out.push('\n');
        }
    }
    if !info.timeline.is_empty() {
        out.push_str(&ui::kv(&p, "timeline_ms", ""));
        out.push('\n');
        for (ev, ms) in &info.timeline {
            out.push_str(&format!(
                "    {} {}\n",
                p.accent(ev),
                p.dim(&ms.to_string())
            ));
        }
    }
    println!("{out}");
    ExitCode::SUCCESS
}

fn cmd_session_export(src: &str, dst: &str) -> ExitCode {
    const CMD: &str = "session";
    match export_session(std::path::Path::new(src), std::path::Path::new(dst)) {
        Ok(n) => {
            let p = Palette::stdout();
            let mut out = String::new();
            out.push_str(&ui::rule(&p, &format!("session export · {src} → {dst}")));
            out.push('\n');
            out.push_str(&ui::step(&p, Sev::Ok, "files", &n.to_string()));
            out.push('\n');
            out.push_str(&p.ok_bold(&format!("{SYM_OK} exported {n} file(s)")));
            println!("{out}");
            ExitCode::SUCCESS
        }
        Err(e) => crate::fail(CMD, &e),
    }
}

/// `gl session replay <dir> --link <spec> [--timeout SECS]` — re-run a
/// recorded session (`gl run --record DIR`) on a device: handshake,
/// SESSION_OPEN with the manifest's cmdline/exposure/guards, upload the
/// recorded images, SESSION_CLOSE (docs/07-gl-link-and-host-tools.md).
fn cmd_session_replay(dir: &str, args: &[String]) -> ExitCode {
    const CMD: &str = "session";
    let Some(link) = crate::arg_value(args, "--link") else {
        return crate::fail(
            CMD,
            "replay needs --link <tcp:host:port|uart:...|usb[:path]>",
        );
    };
    let secs = crate::arg_value(args, "--timeout")
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(30);
    let d = session_dir(dir);
    match replay_session(&d, link, secs) {
        Ok(msg) => {
            let p = Palette::stdout();
            println!("{}", p.ok_bold(&format!("{SYM_OK} {msg}")));
            ExitCode::SUCCESS
        }
        Err(e) => crate::fail(CMD, &e),
    }
}

/// `gl duel <dirA> <dirB>` — field-by-field comparison of two recorded
/// sessions plus an events.log diff (docs/07-gl-link-and-host-tools.md, phase 3).
pub fn cmd_duel(args: &[String]) -> ExitCode {
    const CMD: &str = "duel";
    let (Some(a), Some(b)) = (args.first(), args.get(1)) else {
        return crate::fail(CMD, "duel needs two session dirs: gl duel <A> <B>");
    };
    let da = session_dir(a);
    let db = session_dir(b);
    match duel_sessions(&da, &db) {
        Ok(diff) => {
            let p = Palette::stdout();
            let mut out = String::new();
            out.push_str(&ui::rule(
                &p,
                &format!("duel · {} vs {}", da.display(), db.display()),
            ));
            out.push('\n');
            out.push_str(&diff);
            println!("{out}");
            ExitCode::SUCCESS
        }
        Err(e) => crate::fail(CMD, &e),
    }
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

    #[test]
    fn json_escape_covers_control_chars_and_quotes() {
        assert_eq!(json_escape("plain"), "plain");
        assert_eq!(json_escape("a\"b\\c\nd\te"), "a\\\"b\\\\c\\nd\\te");
        assert_eq!(json_escape("\u{1}"), "\\u0001");
    }

    #[test]
    fn rows_json_is_array_of_objects_with_null_error() {
        let rows = vec![
            SessionRow {
                name: "s1".into(),
                session_id: "id-1".into(),
                board: "b".into(),
                exposure: "M0".into(),
                outcome: "EXITED".into(),
                created: "2026-01-01".into(),
                error: None,
            },
            SessionRow {
                name: "s\"2".into(),
                session_id: "id-2".into(),
                board: "b".into(),
                exposure: "M1".into(),
                outcome: String::new(),
                created: "2026-01-02".into(),
                error: Some("boom".into()),
            },
        ];
        let j = rows_json(&rows);
        assert!(j.starts_with('[') && j.ends_with(']'));
        assert!(j.contains("\"name\":\"s1\""));
        assert!(j.contains("\"error\":null"));
        assert!(j.contains("\"name\":\"s\\\"2\""));
        assert!(j.contains("\"error\":\"boom\""));
    }

    #[test]
    fn info_json_carries_manifest_fields() {
        let info = load_manifest(&{
            let d = tmp_dir("json-info");
            let p = manifest_in(&d);
            std::fs::write(&p, sample_manifest().to_yaml()).unwrap();
            p
        })
        .unwrap();
        let j = info_json(&info);
        assert!(j.contains("\"session_id\":"));
        assert!(j.contains("\"board\":\"qemu-virt-aarch64\""));
        assert!(j.contains("\"post_verify\":{\"result\":\"CLEAN\""));
        assert!(j.contains("\"outcome\":\"EXITED\""));
        assert!(j.contains("\"images\":[{\"name\":\"dtb\""));
    }

    #[test]
    fn replay_fails_cleanly_on_dead_link() {
        // A manifest-backed dir + an unresolvable usb path must return Err,
        // not panic or hang — the link layer rejects the spec up front.
        let dir = tmp_dir("replay-dead");
        std::fs::write(manifest_in(&dir), sample_manifest().to_yaml()).unwrap();
        let err = replay_session(&dir, "usb:/nonexistent-tty", 1).unwrap_err();
        assert!(!err.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn replay_success_uploads_recorded_images() {
        use gl_link::handshake::DeviceInfo;
        use gl_link::payload;
        use std::collections::BTreeMap;
        use std::net::TcpListener;
        use std::sync::mpsc;

        // Recorded session: manifest + images/<name> with known bytes —
        // the `.ghost` directory layout replay consumes (docs/07-gl-link-and-host-tools.md).
        let dir = tmp_dir("replay-ok");
        std::fs::create_dir_all(dir.join("images")).unwrap();
        std::fs::write(manifest_in(&dir), sample_manifest().to_yaml()).unwrap();
        let payloads: [(&str, &[u8]); 3] = [
            ("kernel", b"fake kernel image bytes"),
            ("dtb", b"fake dtb bytes"),
            ("initrd", b"fake initrd bytes"),
        ];
        for (name, bytes) in &payloads {
            std::fs::write(dir.join("images").join(name), bytes).unwrap();
        }

        // Fake device: the real DeviceSession state machine on a loopback
        // TCP link, recording what lands in its ImageSink.
        #[derive(Default)]
        struct RecSink {
            files: BTreeMap<u32, (u8, Vec<u8>)>,
        }
        impl gl_link::ImageSink for RecSink {
            fn begin(&mut self, id: u32, role: u8, _size: u64) -> Result<(), (u8, &'static str)> {
                self.files.insert(id, (role, Vec::new()));
                Ok(())
            }
            fn write(
                &mut self,
                id: u32,
                offset: u64,
                data: &[u8],
            ) -> Result<u64, (u8, &'static str)> {
                let Some((_, buf)) = self.files.get_mut(&id) else {
                    return Err((gl_link::NAK_BAD_OFFSET, "unknown id"));
                };
                if offset as usize != buf.len() {
                    return Err((gl_link::NAK_BAD_OFFSET, "gap"));
                }
                buf.extend_from_slice(data);
                Ok(offset + data.len() as u64)
            }
            fn end(&mut self, id: u32) -> Result<(), (u8, &'static str)> {
                if self.files.contains_key(&id) {
                    Ok(())
                } else {
                    Err((gl_link::NAK_BAD_OFFSET, "unknown id"))
                }
            }
        }
        struct NullConsole;
        impl gl_link::Console for NullConsole {
            fn write(&mut self, _b: &[u8]) {}
            fn read(&mut self, _b: &mut [u8]) -> usize {
                0
            }
        }

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut link = gl_link::TcpLink::from_stream(stream).unwrap();
            let digest = gl_link::sha256(b"test-profile");
            let mut device_id = [0u8; 16];
            device_id.copy_from_slice(&digest[..16]);
            let info = DeviceInfo {
                device_id,
                profile_hash: digest,
                maturity: payload::MATURITY_TESTED,
                caps: payload::CAP_CONSOLE | payload::CAP_FILE | payload::CAP_SESSION,
            };
            let mut session = gl_link::DeviceSession::new(info, RecSink::default());
            let mut console = NullConsole;
            while !session.is_done() {
                if session.poll(&mut link, &mut console).is_err() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            // Flush the SESSION_CLOSE reply like gl-simdev does.
            let _ = session.poll(&mut link, &mut console);
            let files = session
                .sink()
                .files
                .iter()
                .map(|(id, (role, bytes))| (*id, *role, bytes.clone()))
                .collect::<Vec<_>>();
            let _ = tx.send(files);
        });

        let out = replay_session(&dir, &format!("tcp:127.0.0.1:{port}"), 10).unwrap();
        assert!(out.contains("replayed 3 image(s)"), "unexpected: {out}");

        let got = rx
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("device thread did not report");
        assert_eq!(got.len(), 3, "expected 3 uploaded images: {got:?}");
        for (name, bytes) in &payloads {
            let role = role_of(name).unwrap();
            let entry = got.iter().find(|(_, r, _)| *r == role).unwrap();
            assert_eq!(&entry.2[..], *bytes, "image {name} content mismatch");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
