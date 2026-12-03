//! `gl companion` — local companion view over a `.ghost` session dir
//! (P5-14). Host-side only: reads `manifest.yaml` + `events.log` and
//! renders a live status board; `--watch` re-polls until interrupted.
//!
//! No device link required — this is the "local/CLI" companion tier.

use crate::session_cmd::{load_manifest, manifest_in};
use std::path::Path;

/// One rendered snapshot of a session directory.
#[derive(Debug, Default)]
pub struct CompanionView {
    pub session_id: String,
    pub board: String,
    pub created: String,
    pub images: usize,
    pub events: usize,
    pub post_verify: Option<String>,
    pub outcome: Option<String>,
    /// Last few `events.log` lines (already trimmed).
    pub tail: Vec<String>,
}

/// Read a session dir into a view. Missing files degrade to empty fields —
/// a partially-written session still renders.
pub fn snapshot(dir: &Path) -> CompanionView {
    let mut v = CompanionView::default();
    if let Ok(info) = load_manifest(&manifest_in(dir)) {
        v.session_id = info.session_id;
        v.board = info.board;
        v.created = info.created;
        v.images = info.images.len();
        v.post_verify = info
            .post_verify
            .map(|(r, _)| r)
            .or_else(|| info.outcome.clone());
        v.outcome = info.outcome;
    }
    if let Ok(log) = std::fs::read_to_string(dir.join("events.log")) {
        let lines: Vec<&str> = log.lines().filter(|l| !l.trim().is_empty()).collect();
        v.events = lines.len();
        v.tail = lines
            .iter()
            .rev()
            .take(5)
            .rev()
            .map(|s| s.to_string())
            .collect();
    }
    v
}

/// Render the view as plain text lines (caller adds color).
pub fn render(v: &CompanionView) -> String {
    let mut o = String::new();
    o.push_str(&format!(
        "session: {}\n",
        if v.session_id.is_empty() {
            "?"
        } else {
            &v.session_id
        }
    ));
    o.push_str(&format!(
        "board:   {}\n",
        if v.board.is_empty() { "?" } else { &v.board }
    ));
    o.push_str(&format!(
        "created: {}\n",
        if v.created.is_empty() {
            "?"
        } else {
            &v.created
        }
    ));
    o.push_str(&format!("images:  {}   events: {}\n", v.images, v.events));
    if let Some(pv) = &v.post_verify {
        o.push_str(&format!("verify:  {pv}\n"));
    }
    if let Some(oc) = &v.outcome {
        o.push_str(&format!("outcome: {oc}\n"));
    }
    for l in &v.tail {
        o.push_str(&format!("  | {l}\n"));
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_reads_manifest_and_events() {
        let dir = std::env::temp_dir().join(format!("gl-companion-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("manifest.yaml"),
            "session_id: s1\ncreated: 2026-01-01T00:00:00Z\nboard: test-board\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("events.log"),
            "boot\nlink-up\nsend-kernel\nverify-ok\n",
        )
        .unwrap();
        let v = snapshot(&dir);
        assert_eq!(v.session_id, "s1");
        assert_eq!(v.board, "test-board");
        assert_eq!(v.events, 4);
        assert_eq!(v.tail.last().map(String::as_str), Some("verify-ok"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn snapshot_tolerates_empty_dir() {
        let dir = std::env::temp_dir().join(format!("gl-companion-empty-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let v = snapshot(&dir);
        assert!(v.session_id.is_empty());
        assert_eq!(v.events, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
