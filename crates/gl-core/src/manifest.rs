//! Session manifest (docs/07-gl-link-and-host-tools.md): the `manifest.yaml` written for every `.ghost`
//! session package. Rendering is YAML-subset text; parsing lives host-side.

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use gl_profile::{Exposure, GuardLevel};

use crate::id::SessionId;

/// sha256+size of one boot image (kernel/dtb/initrd).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageDigest {
    /// Lowercase hex sha256 (`<hash>` in examples/session-manifest.yaml).
    pub sha256: String,
    /// Image size in bytes.
    pub size: u64,
}

/// One Pre/Post Verify partition entry (docs/01-architecture.md).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreVerifyEntry {
    /// Partition name from the Device Profile.
    pub partition: String,
    /// CRC32C of the protected range taken before the session.
    pub crc32c: u32,
    /// Optional sha256 of the same range.
    pub sha256: Option<String>,
}

/// Post-verify verdict (docs/01-architecture.md: CLEAN or TAMPERED).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerifyResult {
    /// No protected block changed.
    Clean,
    /// At least one protected block changed.
    Tampered,
}

impl VerifyResult {
    /// Spec spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Clean => "CLEAN",
            Self::Tampered => "TAMPERED",
        }
    }
}

/// Post-verify details stored in the manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostVerify {
    /// CLEAN or TAMPERED.
    pub result: VerifyResult,
    /// Human-readable detail lines (for TAMPERED the first entry is
    /// `first_diff_block=<lba>` — docs/01-architecture.md requires the first differing block).
    pub details: Vec<String>,
}

/// Guest/session outcome recorded in the manifest (docs/01-architecture.md EXITED/CRASHED/FULL/ABORT).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionOutcome {
    /// Guest exited cleanly.
    Exited,
    /// Guest crashed or watchdog fired.
    Crashed,
    /// Ghost Layer filled before guest exit.
    Full,
    /// Session aborted.
    Aborted,
}

impl SessionOutcome {
    /// Spec spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Exited => "EXITED",
            Self::Crashed => "CRASHED",
            Self::Full => "FULL",
            Self::Aborted => "ABORT",
        }
    }
}

/// The complete session manifest (docs/07-gl-link-and-host-tools.md, examples/session-manifest.yaml).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionManifest {
    /// UUIDv4 session id.
    pub session_id: SessionId,
    /// Creation timestamp as supplied by the caller (ISO-8601 preferred).
    pub created: String,
    /// Board id from the Device Profile.
    pub board: String,
    /// `sha256:<hex>` of the `.glp` profile used.
    pub profile_hash: String,
    /// GhostLoom version that ran the session.
    pub ghostloom_version: String,
    /// Guard levels active during the session.
    pub guard_levels: Vec<GuardLevel>,
    /// Exposure mode selected for the session.
    pub exposure: Exposure,
    /// Boot images used (kernel/dtb/initrd).
    pub images: BTreeMap<String, ImageDigest>,
    /// Guest cmdline after session patches.
    pub cmdline: String,
    /// Pre-verify checksums captured before the session.
    pub pre_verify: Vec<PreVerifyEntry>,
    /// Post-verify verdict; `None` until VERIFY completes.
    pub post_verify: Option<PostVerify>,
    /// Guest/session outcome; `None` until the session leaves RUNNING/arm.
    pub outcome: Option<SessionOutcome>,
    /// Boot timeline in milliseconds keyed by event name (docs/01-architecture.md).
    pub timeline_ms: BTreeMap<String, u64>,
}

impl SessionManifest {
    /// Empty manifest for a new session; caller fills board/profile/images/etc.
    pub fn new(session_id: SessionId, exposure: Exposure) -> Self {
        Self {
            session_id,
            created: String::new(),
            board: String::new(),
            profile_hash: String::new(),
            ghostloom_version: String::from(env!("CARGO_PKG_VERSION")),
            guard_levels: Vec::new(),
            exposure,
            images: BTreeMap::new(),
            cmdline: String::new(),
            pre_verify: Vec::new(),
            post_verify: None,
            outcome: None,
            timeline_ms: BTreeMap::new(),
        }
    }

    /// Render as `manifest.yaml` YAML-subset text (docs/07-gl-link-and-host-tools.md).
    // spec: docs/07-gl-link-and-host-tools.md + examples/session-manifest.yaml
    pub fn to_yaml(&self) -> String {
        let mut out = String::new();
        out.push_str("# Written by gl-core for every session (docs/01-architecture.md, docs/07-gl-link-and-host-tools.md).\n");
        out.push_str(&format!("session_id: {}\n", self.session_id));
        out.push_str(&format!("created: {}\n", yaml_scalar(&self.created)));
        out.push_str(&format!("board: {}\n", yaml_scalar(&self.board)));
        out.push_str(&format!(
            "profile_hash: {}\n",
            yaml_scalar(&self.profile_hash)
        ));
        out.push_str(&format!(
            "ghostloom_version: {}\n",
            yaml_scalar(&self.ghostloom_version)
        ));
        out.push_str("guard_levels: [");
        for (i, g) in self.guard_levels.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            out.push_str(g.as_str());
        }
        out.push_str("]\n");
        out.push_str(&format!("exposure: {}\n", self.exposure.as_str()));
        if self.images.is_empty() {
            out.push_str("images: {}\n");
        } else {
            out.push_str("images:\n");
            for (name, img) in &self.images {
                out.push_str(&format!(
                    "  {}: {{sha256: {}, size: {}}}\n",
                    yaml_scalar(name),
                    yaml_scalar(&img.sha256),
                    img.size
                ));
            }
        }
        out.push_str(&format!("cmdline: {}\n", yaml_scalar(&self.cmdline)));
        if self.pre_verify.is_empty() {
            out.push_str("pre_verify: []\n");
        } else {
            out.push_str("pre_verify:\n");
            for e in &self.pre_verify {
                out.push_str(&format!(
                    "  - {{partition: {}, crc32c: \"0x{:08x}\"",
                    yaml_scalar(&e.partition),
                    e.crc32c
                ));
                if let Some(h) = &e.sha256 {
                    out.push_str(&format!(", sha256: {}", yaml_scalar(h)));
                }
                out.push_str("}\n");
            }
        }
        match &self.post_verify {
            None => out.push_str("post_verify: null\n"),
            Some(pv) => {
                out.push_str("post_verify: {result: ");
                out.push_str(pv.result.as_str());
                out.push_str(", details: [");
                for (i, d) in pv.details.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    out.push_str(&yaml_scalar(d));
                }
                out.push_str("]}\n");
            }
        }
        match self.outcome {
            None => out.push_str("outcome: null\n"),
            Some(o) => out.push_str(&format!("outcome: {}\n", o.as_str())),
        }
        if self.timeline_ms.is_empty() {
            out.push_str("timeline_ms: {}\n");
        } else {
            out.push_str("timeline_ms: {");
            for (i, (k, v)) in self.timeline_ms.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                out.push_str(&yaml_scalar(k));
                out.push_str(": ");
                out.push_str(&v.to_string());
            }
            out.push_str("}\n");
        }
        out
    }
}

fn needs_quote(s: &str) -> bool {
    s.is_empty()
        || s.trim() != s
        || s.chars().any(|c| {
            c.is_control()
                || c.is_whitespace()
                || matches!(
                    c,
                    ':' | '#'
                        | '{'
                        | '}'
                        | '['
                        | ']'
                        | ','
                        | '&'
                        | '*'
                        | '?'
                        | '|'
                        | '<'
                        | '>'
                        | '='
                        | '!'
                        | '%'
                        | '@'
                        | '`'
                        | '"'
                        | '\''
                )
        })
}

fn yaml_scalar(s: &str) -> String {
    if !needs_quote(s) {
        return String::from(s);
    }
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
