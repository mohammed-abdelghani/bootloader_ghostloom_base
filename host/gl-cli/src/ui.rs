//! Terminal presentation layer for the `gl` CLI (docs/07-gl-link-and-host-tools.md: developer
//! experience). Hand-rolled ANSI SGR sequences — zero new dependencies
//! (docs/10-design-decisions.md dependency policy). Colors are enabled only when the target
//! stream is a TTY; `NO_COLOR` (no-color.org) or `TERM=dumb` force plain
//! text so piped and CI output stays machine-clean. Status is never
//! color-only ( spirit): every state also carries a symbol (✓/✗/⚠)
//! and a word.
//!
//! Alignment note: banner/rule widths assume every char renders one cell
//! wide (box-drawing, `·`, `—`, Arabic letters). Closed boxes are only
//! drawn around short banner lines; free-flowing Arabic prose uses open
//! rules and hanging indents instead, so bidi shaping cannot break the
//! border alignment.

use std::io::IsTerminal;

/// Status symbols — the non-color half of every status signal.
pub const SYM_OK: &str = "✓";
pub const SYM_ERR: &str = "✗";
pub const SYM_WARN: &str = "⚠";
pub const SYM_BULLET: &str = "•";

/// Banner title mark and name, shown once per command. The mark is `◆` —
/// present in common monospace fonts (unlike `⬢`), so the closed banner box
/// stays aligned.
const BANNER_TITLE: &str = "◆ gl — GhostLoom CLI";

/// Total display width of a `rule` line (title fills part of it).
const RULE_WIDTH: usize = 64;

/// Label column width for `kv` rows.
const LABEL_WIDTH: usize = 18;

/// Severity tag width for `badge` (fixed so messages align).
const BADGE_WIDTH: usize = 5;

/// A color decision for one output stream. `enabled: false` returns every
/// string unchanged — the plain-mode used by pipes, CI and tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub enabled: bool,
}

impl Palette {
    /// Palette for the data stream (stdout): TTY detection + `NO_COLOR`.
    pub fn stdout() -> Self {
        Self {
            enabled: colors_enabled(std::io::stdout().is_terminal()),
        }
    }

    /// Palette for the diagnostics stream (stderr): same rules, its own TTY.
    pub fn stderr() -> Self {
        Self {
            enabled: colors_enabled(std::io::stderr().is_terminal()),
        }
    }

    /// Always-colored palette (tests, explicit opt-in).
    #[cfg(test)]
    pub fn styled() -> Self {
        Self { enabled: true }
    }

    /// Never-colored palette (tests, plain output).
    #[cfg(test)]
    pub fn plain() -> Self {
        Self { enabled: false }
    }

    fn wrap(&self, code: &str, s: &str) -> String {
        if self.enabled {
            format!("\x1b[{code}m{s}\x1b[0m")
        } else {
            s.to_string()
        }
    }

    /// Bold cyan — command titles and accents.
    pub fn header(&self, s: &str) -> String {
        self.wrap("1;36", s)
    }

    /// Cyan — inline accents (active values, command syntax).
    pub fn accent(&self, s: &str) -> String {
        self.wrap("36", s)
    }

    /// Green — success state.
    pub fn ok(&self, s: &str) -> String {
        self.wrap("32", s)
    }

    /// Bold green — success footers.
    pub fn ok_bold(&self, s: &str) -> String {
        self.wrap("1;32", s)
    }

    /// Yellow — warnings.
    pub fn warn(&self, s: &str) -> String {
        self.wrap("33", s)
    }

    /// Bold red — errors.
    pub fn err(&self, s: &str) -> String {
        self.wrap("1;31", s)
    }

    /// Dim — labels, secondary metadata, hints.
    pub fn dim(&self, s: &str) -> String {
        self.wrap("2", s)
    }

    /// Bold — emphasis inside a line.
    pub fn bold(&self, s: &str) -> String {
        self.wrap("1", s)
    }
}

fn colors_enabled(is_tty: bool) -> bool {
    // no-color.org: a non-empty NO_COLOR disables color regardless of TTY.
    if std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty()) {
        return false;
    }
    if std::env::var_os("TERM").is_some_and(|t| t == *"dumb") {
        return false;
    }
    is_tty
}

/// Severity class for badges and pattern matches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sev {
    Error,
    Warn,
    Ok,
    Info,
}

impl Sev {
    /// The word shown in the badge — status is never color-only.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Error => "ERROR",
            Self::Warn => "WARN",
            Self::Ok => "OK",
            Self::Info => "INFO",
        }
    }

    /// The symbol accompanying the word.
    pub const fn sym(self) -> &'static str {
        match self {
            Self::Error => SYM_ERR,
            Self::Warn => SYM_WARN,
            Self::Ok => SYM_OK,
            Self::Info => SYM_BULLET,
        }
    }

    fn paint(&self, p: &Palette, s: &str) -> String {
        match self {
            Self::Error => p.err(s),
            Self::Warn => p.warn(s),
            Self::Ok => p.ok(s),
            Self::Info => p.accent(s),
        }
    }
}

/// Fixed-width severity tag, e.g. `ERROR`, `WARN ` — aligns message columns.
pub fn badge(p: &Palette, sev: Sev) -> String {
    badge_of(p, sev, sev.word())
}

/// A fixed-width tag with a caller-supplied word (e.g. the pattern
/// library's own `fatal` wording) painted in the severity's color.
pub fn badge_of(p: &Palette, sev: Sev, word: &str) -> String {
    let padded = format!("{word:<BADGE_WIDTH$}");
    sev.paint(p, &padded)
}

/// A full finding/status row prefix: symbol + badge, e.g. `✗ ERROR`.
pub fn tag(p: &Palette, sev: Sev) -> String {
    format!("{} {}", sev.paint(p, sev.sym()), badge(p, sev))
}

/// The closed three-line banner box: fixed title over a per-command subtitle.
pub fn banner(p: &Palette, subtitle: &str) -> String {
    let lines = [
        (BANNER_TITLE, p.header(BANNER_TITLE)),
        (subtitle, p.dim(subtitle)),
    ];
    let width = lines
        .iter()
        .map(|(plain, _)| plain.chars().count())
        .max()
        .unwrap_or(0);
    let top: String = format!("╭{}╮", "─".repeat(width + 4));
    let bottom: String = format!("╰{}╯", "─".repeat(width + 4));
    let mut out = top;
    out.push('\n');
    for (plain, painted) in lines {
        let pad = " ".repeat(width - plain.chars().count());
        out.push_str(&format!("│  {painted}{pad}  │\n"));
    }
    out.push_str(&bottom);
    out
}

/// An open section rule: `── title ──────────…` sized to [`RULE_WIDTH`].
pub fn rule(p: &Palette, title: &str) -> String {
    let head = format!("── {title} ");
    let fill = RULE_WIDTH.saturating_sub(head.chars().count());
    p.dim(&format!("{head}{}", "─".repeat(fill)))
}

/// An aligned key-value row: dim label, padded to [`LABEL_WIDTH`].
pub fn kv(p: &Palette, label: &str, value: &str) -> String {
    format!("  {} {}", p.dim(&format!("{label:<LABEL_WIDTH$}")), value)
}

/// A step row like `✓ lint clean` — ok/warn/error step in a sequence.
pub fn step(p: &Palette, sev: Sev, label: &str, detail: &str) -> String {
    let head = format!(
        "{} {}",
        sev.paint(p, sev.sym()),
        p.dim(&format!("{label:<8}"))
    );
    format!("  {head} {detail}")
}

/// A hanging-indent bullet row.
pub fn bullet(p: &Palette, text: &str) -> String {
    format!("    {} {text}", p.accent(SYM_BULLET))
}

/// A hanging-indent numbered row.
pub fn numbered(p: &Palette, n: usize, text: &str) -> String {
    format!("    {} {text}", p.dim(&format!("{n}.")))
}

/// Human-readable byte size: `512 B`, `1.5 KiB`, `8.0 MiB`, `3.00 GiB`.
pub fn human_size(bytes: usize) -> String {
    const KIB: f64 = 1024.0;
    let n = bytes as f64;
    if n < KIB {
        format!("{bytes} B")
    } else if n < KIB * KIB {
        format!("{:.1} KiB", n / KIB)
    } else if n < KIB * KIB * KIB {
        format!("{:.1} MiB", n / (KIB * KIB))
    } else {
        format!("{:.2} GiB", n / (KIB * KIB * KIB))
    }
}

/// A present/absent row value: `✓ present` / `✗ absent`.
pub fn present(p: &Palette, has: bool) -> String {
    if has {
        p.ok(&format!("{SYM_OK} present"))
    } else {
        p.dim(&format!("{SYM_ERR} absent"))
    }
}

/// The one-line stderr error prefix: `✗ gl <cmd>: <message>`.
pub fn err_line(p: &Palette, cmd: &str, msg: &str) -> String {
    format!("{} {}", p.err(SYM_ERR), p.bold(&format!("gl {cmd}: {msg}")))
}

#[cfg(test)]
mod tests {
    // spec: docs/07-gl-link-and-host-tools.md — presentation layer only; plain text when
    // colors are disabled (pipes/CI) and every state is symbol+word, not
    // color alone.
    use super::*;

    #[test]
    fn plain_palette_returns_text_unchanged() {
        let p = Palette::plain();
        assert_eq!(p.ok("x"), "x");
        assert_eq!(p.err("x"), "x");
        assert_eq!(p.dim("x"), "x");
        assert_eq!(p.header("x"), "x");
        assert_eq!(badge(&p, Sev::Error), "ERROR");
    }

    #[test]
    fn styled_palette_wraps_ansi() {
        let p = Palette::styled();
        assert!(p.ok("x").contains("\x1b["));
        assert!(p.err("x").contains("\x1b[1;31m"));
        assert!(p.dim("x").contains("\x1b[2m"));
        assert!(p.ok("x").ends_with("\x1b[0m"));
    }

    #[test]
    fn badge_is_fixed_width() {
        let p = Palette::plain();
        assert_eq!(badge(&p, Sev::Error).chars().count(), BADGE_WIDTH);
        assert_eq!(badge(&p, Sev::Warn).chars().count(), BADGE_WIDTH);
        assert_eq!(badge(&p, Sev::Ok).chars().count(), BADGE_WIDTH);
        assert_eq!(badge(&p, Sev::Info).chars().count(), BADGE_WIDTH);
    }

    #[test]
    fn tag_pairs_symbol_and_word() {
        let t = tag(&Palette::plain(), Sev::Error);
        assert_eq!(t, format!("{SYM_ERR} ERROR"));
    }

    #[test]
    fn banner_lines_share_one_display_width() {
        let out = banner(&Palette::plain(), "profile-lint · boards/x/profile.yaml");
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 4);
        let widths: Vec<usize> = lines.iter().map(|l| l.chars().count()).collect();
        assert!(widths.iter().all(|w| *w == widths[0]));
        assert!(lines[0].starts_with('╭') && lines[0].ends_with('╮'));
        assert!(lines[3].starts_with('╰') && lines[3].ends_with('╯'));
        assert!(out.contains(BANNER_TITLE));
    }

    #[test]
    fn rule_fills_to_constant_width() {
        let out = rule(&Palette::plain(), "image-info · boot.img");
        assert_eq!(out.chars().count(), RULE_WIDTH);
        assert!(out.contains("image-info · boot.img"));
    }

    #[test]
    fn kv_pads_label_column() {
        let out = kv(&Palette::plain(), "kernel", "8.4 MiB");
        assert!(out.starts_with("  kernel"));
        assert!(out.contains(" 8.4 MiB"));
        let label_end = out.find('8').unwrap_or(0);
        assert!(label_end > 2 + LABEL_WIDTH - 1);
    }

    #[test]
    fn step_aligns_label_column() {
        let a = step(&Palette::plain(), Sev::Ok, "lint", "clean");
        let b = step(&Palette::plain(), Sev::Ok, "encode", "64 bytes");
        assert!(a.contains("lint     clean"));
        assert!(b.contains("encode   64 bytes"));
    }

    #[test]
    fn human_size_units() {
        assert_eq!(human_size(0), "0 B");
        assert_eq!(human_size(512), "512 B");
        assert_eq!(human_size(1024), "1.0 KiB");
        assert_eq!(human_size(1536), "1.5 KiB");
        assert_eq!(human_size(8_400_000), "8.0 MiB");
        assert_eq!(human_size(3_221_225_472), "3.00 GiB");
    }

    #[test]
    fn present_pairs_symbol_and_word() {
        assert_eq!(
            present(&Palette::plain(), true),
            format!("{SYM_OK} present")
        );
        assert_eq!(
            present(&Palette::plain(), false),
            format!("{SYM_ERR} absent")
        );
    }

    #[test]
    fn err_line_keeps_message_text() {
        let out = err_line(&Palette::plain(), "profile-lint", "x.yaml: bad key");
        assert_eq!(out, format!("{SYM_ERR} gl profile-lint: x.yaml: bad key"));
    }
}
