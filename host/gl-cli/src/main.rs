//! `gl` — GhostLoom host CLI (docs/11 §1).
//!
//! Implemented now: `gl profile-lint` / `gl profile-build` (P0-07),
//! `gl image-info` (P0-15/F-060), `gl explain` (F-082), `gl new-board`
//! (F-039 pulled forward by owner request), `gl chaos-check` (F-080 tooling).
//! Session/patch/install commands land with their phases.
//!
//! Presentation (docs/11 §6) lives in `ui`: colored banners/rules/kv rows
//! with symbol+word status; colors drop to plain text on pipes, CI and
//! `NO_COLOR`. Exit codes and message semantics are unchanged.

use std::process::ExitCode;

mod chaos_cmd;
mod explain;
mod new_board;
mod ui;

use ui::{Palette, SYM_BULLET, SYM_ERR, SYM_OK, SYM_WARN, Sev};

/// The implemented command set (docs/11 §1) shown by `usage`: syntax line
/// plus a dim description line beneath it.
const COMMANDS: &[(&str, &str)] = &[
    (
        "gl profile-lint <profile.yaml>",
        "يتحقق من الـ Profile مقابل قواعد L-001…L-020 (docs/07)",
    ),
    (
        "gl profile-build <profile.yaml> --out <profile.glp>",
        "يولّد profile.glp الثنائي بعد لين ناجح (ADR-0015)",
    ),
    (
        "gl image-info <boot.img> [--vendor-boot <vendor_boot.img>]",
        "يفكّك صورة الإقلاع ويعرض حقولها",
    ),
    (
        "gl explain [<code>]",
        "شرح أكواد الأخطاء وقواعد الـ lint (docs/11 §6)",
    ),
    (
        "gl new-board <vendor>-<board>",
        "يهيكل Board Package جديد من القالب (docs/08 §5)",
    ),
    (
        "gl chaos-check <chaos.yaml>",
        "يتحقق من خطة حقن الأعطال قبل الجلسة (05 §13)",
    ),
    (
        "gl blackbox <region.bin>",
        "يستخرج ويعرض سجلات Black Box (docs/09 §2)",
    ),
    (
        "gl patterns <log.txt> [--patterns <dir>]",
        "يطابق السجل مع مكتبة أنماط الفشل (F-023, docs/09 §5)",
    ),
];

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("profile-lint") if args.len() == 2 => profile_lint(&args[1]),
        Some("profile-build") => {
            let out = args
                .iter()
                .position(|a| a == "--out")
                .and_then(|i| args.get(i + 1));
            match (args.get(1), out) {
                (Some(path), Some(out)) => profile_build(path, out),
                _ => usage(),
            }
        }
        Some("image-info") if args.len() >= 2 => image_info(&args[1]),
        Some("explain") => cmd_explain(args.get(1).map(String::as_str)),
        Some("new-board") if args.len() == 2 => cmd_new_board(&args[1]),
        Some("chaos-check") if args.len() == 2 => cmd_chaos_check(&args[1]),
        Some("blackbox") if args.len() == 2 => cmd_blackbox(&args[1]),
        Some("patterns") => cmd_patterns(&args[1..]),
        _ => usage(),
    }
}

/// The usage screen: banner, command table, pointer to the docs. Printed to
/// stderr (invalid or missing invocation), exit FAILURE — unchanged.
fn usage() -> ExitCode {
    let p = Palette::stderr();
    let mut out = String::new();
    out.push_str(&ui::banner(&p, "host CLI · docs/11 §1"));
    out.push('\n');
    for (cmd, desc) in COMMANDS {
        out.push_str(&format!("  {}\n", p.accent(cmd)));
        out.push_str(&format!("    {}\n", p.dim(desc)));
    }
    out.push('\n');
    out.push_str(
        &p.dim("الشرح التفصيلي: gl explain [<code>] — المرجع: docs/docs/11-host-tools.md\n"),
    );
    eprint!("{out}");
    ExitCode::FAILURE
}

/// One-line stderr failure: `✗ gl <cmd>: <message>` (docs/11 §6: the message
/// names the cause; commands add the next step themselves).
fn fail(cmd: &str, msg: &str) -> ExitCode {
    eprintln!("{}", ui::err_line(&Palette::stderr(), cmd, msg));
    ExitCode::FAILURE
}

fn load(path: &str) -> Result<gl_profile::Profile, String> {
    gl_profile::Profile::from_yaml_file(path).map_err(|e| format!("{e}"))
}

fn profile_lint(path: &str) -> ExitCode {
    let prof = match load(path) {
        Ok(p) => p,
        Err(e) => return fail("profile-lint", &format!("{path}: {e}")),
    };
    let p = Palette::stdout();
    let findings = gl_profile::lint_profile(&prof);
    let errors = findings
        .iter()
        .filter(|f| f.severity == gl_profile::LintSeverity::Error)
        .count();
    let warnings = findings.len() - errors;

    let mut out = String::new();
    out.push_str(&ui::banner(&p, &format!("profile-lint · {path}")));
    out.push('\n');
    out.push_str(&ui::kv(
        &p,
        "device",
        &format!(
            "{} · {} · {}",
            prof.device.name,
            prof.device.soc,
            prof.device.arch.as_str()
        ),
    ));
    out.push('\n');
    for f in &findings {
        let sev = match f.severity {
            gl_profile::LintSeverity::Error => Sev::Error,
            gl_profile::LintSeverity::Warning => Sev::Warn,
        };
        out.push_str(&format!(
            "  {} {} {}\n",
            ui::tag(&p, sev),
            p.dim(f.rule),
            f.message
        ));
    }
    out.push('\n');
    if errors > 0 {
        out.push_str(&p.err(&format!(
            "{SYM_ERR} FAILED — {path}: {errors} error(s), {warnings} warning(s)"
        )));
    } else if warnings > 0 {
        out.push_str(&p.warn(&format!(
            "{SYM_WARN} OK — {path}: {errors} error(s), {warnings} warning(s)"
        )));
    } else {
        out.push_str(&p.ok_bold(&format!("{SYM_OK} OK — {path}: lint clean")));
    }
    println!("{out}");
    if errors == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn profile_build(path: &str, out: &str) -> ExitCode {
    let prof = match load(path) {
        Ok(p) => p,
        Err(e) => return fail("profile-build", &format!("{path}: {e}")),
    };
    let findings = gl_profile::lint_profile(&prof);
    if !gl_profile::is_clean(&findings) {
        let ps = Palette::stderr();
        eprintln!(
            "{}",
            ui::err_line(
                &ps,
                "profile-build",
                "lint errors block building (run `gl profile-lint`)"
            )
        );
        for f in findings
            .iter()
            .filter(|f| f.severity == gl_profile::LintSeverity::Error)
        {
            eprintln!(
                "  {} {}: {}",
                ui::tag(&ps, Sev::Error),
                ps.dim(f.rule),
                f.message
            );
        }
        return ExitCode::FAILURE;
    }
    match gl_profile::glp::encode(&prof) {
        Ok(blob) => match std::fs::write(out, &blob) {
            Ok(()) => {
                let p = Palette::stdout();
                let mut o = String::new();
                o.push_str(&ui::rule(&p, &format!("profile-build · {path}")));
                o.push('\n');
                o.push_str(&ui::step(&p, Sev::Ok, "lint", &p.ok("clean")));
                o.push('\n');
                o.push_str(&ui::step(
                    &p,
                    Sev::Ok,
                    "encode",
                    &format!("{} bytes", blob.len()),
                ));
                o.push('\n');
                o.push_str(&ui::step(&p, Sev::Ok, "wrote", &p.accent(out)));
                println!("{o}");
                ExitCode::SUCCESS
            }
            Err(e) => fail("profile-build", &format!("write {out}: {e}")),
        },
        Err(e) => fail("profile-build", &format!("encode: {e}")),
    }
}

fn image_info(path: &str) -> ExitCode {
    let blob = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => return fail("image-info", &format!("read {path}: {e}")),
    };
    match gl_bootimg::parse(&blob) {
        Ok(img) => {
            let p = Palette::stdout();
            let inf = gl_bootimg::info(&img);
            let mut out = String::new();
            out.push_str(&ui::rule(&p, &format!("image-info · {path}")));
            out.push('\n');
            out.push_str(&ui::kv(
                &p,
                "header version",
                &p.accent(&inf.header_version.to_string()),
            ));
            out.push('\n');
            out.push_str(&ui::kv(&p, "page size", &inf.page_size.to_string()));
            out.push('\n');
            out.push_str(&ui::kv(&p, "kernel", &ui::human_size(inf.kernel_size)));
            out.push('\n');
            out.push_str(&ui::kv(&p, "ramdisk", &ui::human_size(inf.ramdisk_size)));
            out.push('\n');
            out.push_str(&ui::kv(&p, "second", &ui::present(&p, inf.has_second)));
            out.push('\n');
            out.push_str(&ui::kv(
                &p,
                "recovery dtbo",
                &ui::present(&p, inf.has_recovery_dtbo),
            ));
            out.push('\n');
            out.push_str(&ui::kv(&p, "dtb", &ui::present(&p, inf.has_dtb)));
            out.push('\n');
            out.push_str(&ui::kv(
                &p,
                "vendor boot",
                &ui::present(&p, inf.has_vendor_boot),
            ));
            out.push('\n');
            out.push_str(&ui::kv(&p, "cmdline", &format!("\"{}\"", inf.cmdline)));
            out.push('\n');
            out.push('\n');
            out.push_str(&p.ok_bold(&format!("{SYM_OK} parsed OK")));
            println!("{out}");
            ExitCode::SUCCESS
        }
        Err(e) => fail("image-info", &format!("{path}: {e}")),
    }
}

/// The `explain` category listing, shared by the no-argument form (stdout)
/// and the unknown-code error path (stderr).
fn categories_block(p: &Palette) -> String {
    let mut out = String::new();
    out.push_str(&ui::rule(p, "explain — فئات الأكواد"));
    out.push('\n');
    let width = explain::CATEGORY_ROWS
        .iter()
        .map(|(range, _)| range.chars().count())
        .max()
        .unwrap_or(0);
    for (range, desc) in explain::CATEGORY_ROWS {
        out.push_str(&format!(
            "  {} {}\n",
            p.accent(&format!("{range:<width$}")),
            desc
        ));
    }
    out
}

fn cmd_explain(code: Option<&str>) -> ExitCode {
    match code {
        None => {
            println!("{}", categories_block(&Palette::stdout()));
            ExitCode::SUCCESS
        }
        Some(code) => match explain::lookup(code) {
            Some(text) => {
                let p = Palette::stdout();
                let mut out = String::new();
                out.push_str(&ui::rule(&p, &format!("explain · {code}")));
                out.push('\n');
                out.push_str(&format!("  {text}\n"));
                println!("{out}");
                ExitCode::SUCCESS
            }
            None => {
                let ps = Palette::stderr();
                eprintln!(
                    "{}",
                    ui::err_line(&ps, "explain", &format!("unknown code '{code}'"))
                );
                eprintln!("{}", categories_block(&ps));
                ExitCode::FAILURE
            }
        },
    }
}

fn cmd_new_board(name: &str) -> ExitCode {
    match new_board::create(name) {
        Ok(created) => {
            let p = Palette::stdout();
            let mut out = String::new();
            out.push_str(&ui::rule(&p, &format!("new-board · {name}")));
            out.push('\n');
            out.push_str(&ui::step(
                &p,
                Sev::Ok,
                "created",
                &format!("{} file(s)", created.len()),
            ));
            out.push('\n');
            let last = created.len().saturating_sub(1);
            for (i, path) in created.iter().enumerate() {
                let branch = if i == last { "└──" } else { "├──" };
                out.push_str(&format!("    {} {}\n", p.dim(branch), p.accent(path)));
            }
            out.push('\n');
            out.push_str(&ui::kv(
                &p,
                "suggested repo",
                &p.accent(&new_board::suggested_repo_name(name)),
            ));
            out.push('\n');
            out.push('\n');
            out.push_str(&ui::rule(&p, "الخطوات التالية (docs/08 §5)"));
            out.push('\n');
            for (i, step) in new_board::NEXT_STEPS.iter().enumerate() {
                out.push_str(&ui::numbered(&p, i + 1, step));
                out.push('\n');
            }
            println!("{out}");
            ExitCode::SUCCESS
        }
        Err(e) => fail("new-board", &e),
    }
}

fn cmd_chaos_check(path: &str) -> ExitCode {
    let src = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => return fail("chaos-check", &format!("read {path}: {e}")),
    };
    match chaos_cmd::load_plan(&src) {
        Ok(cfg) => {
            let p = Palette::stdout();
            let mut out = String::new();
            out.push_str(&ui::rule(&p, &format!("chaos-check · {path}")));
            out.push('\n');
            for (label, value) in chaos_cmd::rows(&cfg) {
                let painted = match label {
                    "safety" => p.dim(&value),
                    _ if value == "off" => p.dim(&value),
                    _ => p.accent(&value),
                };
                out.push_str(&ui::kv(&p, label, &painted));
                out.push('\n');
            }
            println!("{out}");
            ExitCode::SUCCESS
        }
        Err(e) => fail("chaos-check", &format!("{path}: {e}")),
    }
}

/// Color for a Black Box log level name — never the only signal, the word
/// itself stays in place.
fn level_paint(p: &Palette, name: &str) -> String {
    match name {
        "error" => p.err(name),
        "warn" => p.warn(name),
        _ => p.dim(name),
    }
}

/// `gl blackbox <region.bin>` — recover and pretty-print a Black Box dump
/// (what S2 on the next boot would read, docs/09 §2).
fn cmd_blackbox(path: &str) -> ExitCode {
    let blob = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => return fail("blackbox", &format!("read {path}: {e}")),
    };
    if blob.len() < gl_diag::BB_HEADER_SIZE {
        return fail(
            "blackbox",
            &format!("{path}: too small for a Black Box region"),
        );
    }
    let mut region = blob;
    let mut bb = match gl_diag::BlackBox::attach_or_init(&mut region, [0; 16]) {
        Ok(bb) => bb,
        Err(e) => return fail("blackbox", &format!("{path}: {e:?}")),
    };
    let records = bb.read_all();
    let p = Palette::stdout();
    let mut out = String::new();
    out.push_str(&ui::rule(&p, &format!("blackbox · {path}")));
    out.push('\n');
    if records.is_empty() {
        out.push_str(&format!(
            "  {} {}\n",
            ui::badge(&p, Sev::Warn),
            p.dim("empty (or wiped fail-safe after corruption)")
        ));
    } else {
        for r in &records {
            out.push_str(&format!(
                "  {} {} {}\n",
                p.dim(&format!("t={}", r.ts_us)),
                level_paint(&p, r.level.name()),
                p.dim(r.stage.name())
            ));
            out.push_str(&format!("    {}\n", r.text));
        }
    }
    out.push('\n');
    out.push_str(&p.dim(&format!("{SYM_BULLET} {} record(s)", records.len())));
    println!("{out}");
    ExitCode::SUCCESS
}

/// `gl patterns <log.txt> [--patterns <dir>]` — match a log against the
/// failure-pattern library (F-023, docs/09 §5); defaults to `patterns/`.
fn cmd_patterns(args: &[String]) -> ExitCode {
    let log_path = match args.first() {
        Some(p) => p,
        None => return fail("patterns", "<log.txt> is required"),
    };
    let dir_pos = args.iter().position(|a| a == "--patterns");
    let dir = dir_pos
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
        .unwrap_or("patterns");

    let mut patterns = Vec::new();
    match std::fs::read_dir(dir) {
        Ok(entries) => {
            for entry in entries.flatten() {
                let path = entry.path();
                if path
                    .extension()
                    .map(|e| e == "yaml" || e == "yml")
                    .unwrap_or(false)
                {
                    match std::fs::read_to_string(&path) {
                        Ok(src) => match gl_diag::patterns::load_yaml(&src) {
                            Ok(mut ps) => patterns.append(&mut ps),
                            Err(e) => {
                                let ps = Palette::stderr();
                                eprintln!(
                                    "{}",
                                    ui::err_line(
                                        &ps,
                                        "patterns",
                                        &format!("{}: {e}", path.display())
                                    )
                                );
                            }
                        },
                        Err(e) => {
                            let ps = Palette::stderr();
                            eprintln!(
                                "{}",
                                ui::err_line(
                                    &ps,
                                    "patterns",
                                    &format!("read {}: {e}", path.display())
                                )
                            );
                        }
                    }
                }
            }
        }
        Err(e) => {
            return fail(
                "patterns",
                &format!("patterns dir '{dir}': {e} (pass --patterns <dir>)"),
            );
        }
    }
    if patterns.is_empty() {
        let p = Palette::stdout();
        println!(
            "{}",
            p.dim(&format!(
                "{SYM_BULLET} no pattern files under '{dir}' — nothing to match"
            ))
        );
        return ExitCode::SUCCESS;
    }

    let log = match std::fs::read_to_string(log_path) {
        Ok(s) => s,
        Err(e) => return fail("patterns", &format!("read {log_path}: {e}")),
    };
    let lines: Vec<String> = log.lines().map(String::from).collect();
    let matched = gl_diag::match_patterns(&patterns, &lines);
    let p = Palette::stdout();
    if matched.is_empty() {
        println!(
            "{}",
            p.ok_bold(&format!("{SYM_OK} no patterns matched ({log_path})"))
        );
        return ExitCode::SUCCESS;
    }
    let mut out = String::new();
    out.push_str(&ui::rule(&p, &format!("patterns · {log_path}")));
    out.push('\n');
    for m in &matched {
        let (sev, word) = match m.severity.as_str() {
            "fatal" => (Sev::Error, "FATAL"),
            "warn" => (Sev::Warn, "WARN"),
            _ => (Sev::Info, "INFO"),
        };
        out.push_str(&format!(
            "  {} {} {}\n",
            p.dim(&format!("[{}]", m.id)),
            ui::badge_of(&p, sev, word),
            p.bold(&m.title)
        ));
        for cause in &m.causes {
            out.push_str(&ui::bullet(&p, cause));
            out.push('\n');
        }
        for (i, step) in m.suggestions.iter().enumerate() {
            out.push_str(&ui::numbered(&p, i + 1, step));
            out.push('\n');
        }
        out.push('\n');
    }
    out.push_str(&p.err(&format!(
        "{SYM_ERR} {} match(es) in {log_path}",
        matched.len()
    )));
    println!("{out}");
    ExitCode::FAILURE // matches found = developer attention needed
}
