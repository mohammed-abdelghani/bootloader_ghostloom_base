//! `gl` — GhostLoom host CLI (docs/07-gl-link-and-host-tools.md).
//!
//! Implemented now: `gl profile-lint` / `gl profile-build`,
//! `gl image-info`, `gl explain`, `gl new-board`
//! ( pulled forward by owner request), `gl chaos-check` ( tooling).
//! Session/patch/install commands land with their phases.
//!
//! Presentation (docs/07-gl-link-and-host-tools.md) lives in `ui`: colored banners/rules/kv rows
//! with symbol+word status; colors drop to plain text on pipes, CI and
//! `NO_COLOR`. Exit codes and message semantics are unchanged.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

use std::process::ExitCode;

mod advise;
mod chaos_cmd;
mod companion;
mod device_new;
mod doctor;
mod explain;
mod gdb;
mod gltoml;
mod link_client;
mod new_board;
mod policy;
mod session_cmd;
mod ui;
mod wear;
mod webconsole;

use ui::{Palette, SYM_BULLET, SYM_ERR, SYM_OK, SYM_WARN, Sev};

/// The implemented command set (docs/07-gl-link-and-host-tools.md) shown by `usage`: syntax line
/// plus a dim description line beneath it.
const COMMANDS: &[(&str, &str)] = &[
    (
        "gl profile-lint <profile.yaml>",
        "يتحقق من الـ Profile مقابل قواعد L-001…L-020 (docs/06-device-profile-reference.md)",
    ),
    (
        "gl profile-build <profile.yaml> --out <profile.glp>",
        "يولّد profile.glp الثنائي بعد لين ناجح (docs/10-design-decisions.md)",
    ),
    (
        "gl image-info <boot.img> [--vendor-boot <vendor_boot.img>]",
        "يفكّك صورة الإقلاع ويعرض حقولها",
    ),
    (
        "gl explain [<code>]",
        "شرح أكواد الأخطاء وقواعد الـ lint (docs/07-gl-link-and-host-tools.md)",
    ),
    (
        "gl new-board <vendor>-<board>",
        "يهيكل Board Package جديد من القالب (docs/02-components.md)",
    ),
    (
        "gl device new <name> [--kind software|qemu]",
        "يهيكل جهاز جديد: profile + sim-device + conformance (docs/10-design-decisions.md)",
    ),
    (
        "gl chaos-check <chaos.yaml>",
        "يتحقق من خطة حقن الأعطال قبل الجلسة (docs/01-architecture.md)",
    ),
    (
        "gl blackbox <region.bin>",
        "يستخرج ويعرض سجلات Black Box (docs/02-components.md)",
    ),
    (
        "gl patterns <log.txt> [--patterns <dir>]",
        "يطابق السجل مع مكتبة أنماط الفشل (docs/02-components.md)",
    ),
    (
        "gl boot-prep <profile.yaml> --kernel K --dtb D --initrd I --out DIR --cmdline \"...\" [--session HEX]",
        "يجهّز DTB الضيف وخطة الإقلاع (docs/01-architecture.md S5–S7)",
    ),
    (
        "gl dry-run <profile.yaml> --kernel K --dtb D --initrd I --cmdline \"...\" [--session HEX]",
        "يعرض ما سيُفعَّل بلا إقلاع (docs/07-gl-link-and-host-tools.md)",
    ),
    (
        "gl session ls|show|export <dir>",
        "إدارة حزم جلسات.ghost محليًا (docs/07-gl-link-and-host-tools.md)",
    ),
    (
        "gl console --link <spec> [--timeout SECS]",
        "يربط بـ GL-Link ويعرض الكونسول والسجلات (docs/07-gl-link-and-host-tools.md)",
    ),
    (
        "gl run <board> --kernel K --dtb D --initrd I --cmdline \"...\" --link <spec>",
        "يفتح جلسة GL-Link ويرسل الصور ثم يتابع الكونسول",
    ),
    (
        "gl doctor <board> [--link <spec>] [--json]",
        "يفحص الجهاز ويقترح قيم Profile ويعرض النضج (docs/07-gl-link-and-host-tools.md)",
    ),
    (
        "gl policy list|show|check [args]",
        "حزم السياسة الجاهزة: عرض واختبار Profile ضد سياسات",
    ),
    (
        "gl companion <session-dir> [--watch SECS]",
        "عرض مرافق محلي لجلسة.ghost: manifest + آخر الأحداث",
    ),
    (
        "gl gdb <host:port> read|write|regs|step|cont|break|status...",
        "عميل gdb-remote (RSP) لأمر واحد: ذاكرة/سجلات/تنفيذ",
    ),
    (
        "gl wear [--partition GB] [--erase MB] [--pe N] [--wa F] [--rate MB/day]",
        "تقدير بلى الفلاش لثلاثة سيناريوهات",
    ),
    (
        "gl bisect --build \"<cmd>\" [خيارات ci]",
        "بحث git-bisect: يبني المرشح ويقيسه بأنماط ci (docs/07-gl-link-and-host-tools.md)",
    ),
    (
        "gl webconsole --link <spec> [--kernel K --dtb D --initrd I] [--port N]",
        "كونسول ويب على localhost: صفحة + SSE + إدخال للضيف (docs/07-gl-link-and-host-tools.md)",
    ),
    (
        "gl advise <kernel> [--dtb D] [--cmdline C] [--profile P]",
        "مستشار إعداد الكيرنال: earlycon/initramfs/pstore (docs/02-components.md)",
    ),
    (
        "gl passport <board> [--out PASSPORT.md]",
        "يولّد Board Passport من الـ Profile واللين وconformance",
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
        Some("device") if args.len() >= 3 && args[1] == "new" => cmd_device_new(&args[2..]),
        Some("chaos-check") if args.len() == 2 => cmd_chaos_check(&args[1]),
        Some("blackbox") if args.len() == 2 => cmd_blackbox(&args[1]),
        Some("patterns") => cmd_patterns(&args[1..]),
        Some("boot-prep") => cmd_boot_prep(&args[1..]),
        Some("dry-run") => cmd_dry_run(&args[1..]),
        Some("session") => cmd_session(&args[1..]),
        Some("console") => cmd_console(&args[1..]),
        Some("run") => cmd_run(&args[1..]),
        Some("duel") => cmd_duel(&args[1..]),
        Some("doctor") => cmd_doctor(&args[1..]),
        Some("policy") => cmd_policy(&args[1..]),
        Some("companion") => cmd_companion(&args[1..]),
        Some("gdb") => cmd_gdb(&args[1..]),
        Some("wear") => cmd_wear(&args[1..]),
        Some("advise") => cmd_advise(&args[1..]),
        Some("passport") => cmd_passport(&args[1..]),
        Some("webconsole") => cmd_webconsole(&args[1..]),
        Some("ci") => cmd_ci(&args[1..]),
        Some("bisect") => cmd_bisect(&args[1..]),
        Some("install-plan") => cmd_install_plan(&args[1..]),
        Some("patch") => cmd_patch(&args[1..]),
        _ => usage(),
    }
}

/// The usage screen: banner, command table, pointer to the docs. Printed to
/// stderr (invalid or missing invocation), exit FAILURE — unchanged.
fn usage() -> ExitCode {
    let p = Palette::stderr();
    let mut out = String::new();
    out.push_str(&ui::banner(
        &p,
        "host CLI · docs/07-gl-link-and-host-tools.md",
    ));
    out.push('\n');
    for (cmd, desc) in COMMANDS {
        out.push_str(&format!("  {}\n", p.accent(cmd)));
        out.push_str(&format!("    {}\n", p.dim(desc)));
    }
    out.push('\n');
    out.push_str(
        &p.dim("الشرح التفصيلي: gl explain [<code>] — المرجع: docs/07-gl-link-and-host-tools.md\n"),
    );
    eprint!("{out}");
    ExitCode::FAILURE
}

/// One-line stderr failure: `✗ gl <cmd>: <message>` (docs/07-gl-link-and-host-tools.md: the message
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
            out.push_str(&ui::rule(&p, "الخطوات التالية (docs/02-components.md)"));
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

/// `gl device new <name> [--kind software|qemu]` (docs/10-design-decisions.md): scaffold a
/// device — profile + simulator description + conformance overrides, and
/// for `--kind qemu` the firmware BSP skeleton too.
fn cmd_device_new(args: &[String]) -> ExitCode {
    const CMD: &str = "device new";
    let Some(name) = args.first() else {
        return fail(CMD, "device new needs a name: gl device new <name>");
    };
    let kind = args
        .windows(2)
        .find(|w| w[0] == "--kind")
        .map(|w| w[1].as_str())
        .unwrap_or("software");
    match device_new::create(name, kind) {
        Ok(created) => {
            let p = Palette::stdout();
            let mut out = String::new();
            out.push_str(&ui::rule(&p, &format!("device new · {name} ({kind})")));
            out.push('\n');
            out.push_str(&ui::step(
                &p,
                Sev::Ok,
                "created",
                &format!("{} file(s)", created.len()),
            ));
            out.push('\n');
            for path in &created {
                out.push_str(&format!("    {} {}\n", p.dim("├──"), p.accent(path)));
            }
            out.push('\n');
            out.push_str(&ui::rule(&p, "الخطوات التالية"));
            out.push('\n');
            for (i, step) in device_new::DEVICE_NEXT_STEPS.iter().enumerate() {
                out.push_str(&ui::numbered(&p, i + 1, step));
                out.push('\n');
            }
            println!("{out}");
            ExitCode::SUCCESS
        }
        Err(e) => fail(CMD, &e),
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
/// (what S2 on the next boot would read, docs/02-components.md).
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
/// failure-pattern library (docs/02-components.md); defaults to `patterns/`.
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

fn arg_value<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}

fn read_file(path: &str, cmd: &str) -> Result<Vec<u8>, ExitCode> {
    std::fs::read(path).map_err(|e| fail(cmd, &format!("read {path}: {e}")))
}

/// Write log lines to stderr and, when `--record` is active, to
/// `events.log` inside the session package (docs/07-gl-link-and-host-tools.md).
struct LogTee<'a> {
    err: &'a mut dyn std::io::Write,
    file: Option<std::fs::File>,
}

impl std::io::Write for LogTee<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let n = self.err.write(buf)?;
        if let Some(f) = &mut self.file {
            let _ = f.write_all(&buf[..n]);
        }
        Ok(n)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.err.flush()?;
        if let Some(f) = &mut self.file {
            let _ = f.flush();
        }
        Ok(())
    }
}

/// Write wrapper that flags when the device's `S8.handoff` LOG_EVENT text
/// passes through (docs/07-gl-link-and-host-tools.md): the device emits it as a GL-Link frame right
/// before handoff prep, so switching to raw UART mode on it guarantees no
/// guest byte is ever fed to the frame decoder.
struct HandoffMarker<'a> {
    inner: &'a mut dyn std::io::Write,
    tail: [u8; 16],
    tail_len: usize,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl std::io::Write for HandoffMarker<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        const MARK: &[u8] = b"S8.handoff";
        // Window = tail + buf covers a marker split across writes.
        let mut hay = Vec::with_capacity(self.tail_len + buf.len());
        hay.extend_from_slice(&self.tail[..self.tail_len]);
        hay.extend_from_slice(buf);
        if hay.windows(MARK.len()).any(|w| w == MARK) {
            self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        let keep = hay.len().min(self.tail.len());
        self.tail[..keep].copy_from_slice(&hay[hay.len() - keep..]);
        self.tail_len = keep;
        self.inner.write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

fn parse_session(s: &str) -> Result<[u8; 16], String> {
    if s.len() != 32 {
        return Err("--session must be 32 hex chars".to_string());
    }
    let mut out = [0u8; 16];
    for i in 0..16 {
        out[i] = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16)
            .map_err(|_| "--session must be hex".to_string())?;
    }
    Ok(out)
}

fn cmd_boot_prep(args: &[String]) -> ExitCode {
    const CMD: &str = "boot-prep";
    let path = match args.first() {
        Some(p) => p.as_str(),
        None => return fail(CMD, "<profile.yaml> is required"),
    };
    let need = |flag: &str| -> Result<&str, ExitCode> {
        arg_value(args, flag).ok_or_else(|| fail(CMD, &format!("{flag} is required")))
    };
    let (kernel_path, dtb_path, initrd_path, out_dir, cmdline) = match (
        need("--kernel"),
        need("--dtb"),
        need("--initrd"),
        need("--out"),
        need("--cmdline"),
    ) {
        (Ok(k), Ok(d), Ok(i), Ok(o), Ok(c)) => (k, d, i, o, c),
        _ => return ExitCode::FAILURE,
    };
    let session_id = match arg_value(args, "--session") {
        Some(s) => match parse_session(s) {
            Ok(id) => id,
            Err(e) => return fail(CMD, &e),
        },
        // Prep placeholder: a real session id arrives with the GL-Link session.
        None => [0; 16],
    };
    let prof = match load(path) {
        Ok(p) => p,
        Err(e) => return fail(CMD, &format!("{path}: {e}")),
    };
    let kernel = match read_file(kernel_path, CMD) {
        Ok(b) => b,
        Err(e) => return e,
    };
    let dtb = match read_file(dtb_path, CMD) {
        Ok(b) => b,
        Err(e) => return e,
    };
    let initrd = match read_file(initrd_path, CMD) {
        Ok(b) => b,
        Err(e) => return e,
    };
    let req = gl_core::BootRequest {
        kernel,
        dtb,
        initrd,
        cmdline: cmdline.to_string(),
        session_id,
        ghost_region: None,
    };
    let plan = match gl_core::prepare_boot_profile(&prof, req) {
        Ok(p) => p,
        Err(e) => return fail(CMD, &format!("boot prep: {e}")),
    };
    if let Err(e) = std::fs::create_dir_all(out_dir) {
        return fail(CMD, &format!("create {out_dir}: {e}"));
    }
    let dtb_out = format!("{out_dir}/guest.dtb");
    let plan_out = format!("{out_dir}/boot-plan.txt");
    if let Err(e) = std::fs::write(&dtb_out, &plan.prepared_dtb) {
        return fail(CMD, &format!("write {dtb_out}: {e}"));
    }
    let plan_text = format!(
        "kernel_addr={:#x}\ndtb_addr={:#x}\ninitrd={:#x}..{:#x}\nenter_el={}\ncmdline={}\nsession={}\nkernel_len={}\ninitrd_len={}\n",
        plan.kernel_addr,
        plan.dtb_addr,
        plan.initrd_start,
        plan.initrd_end,
        plan.enter_el.as_str(),
        plan.cmdline,
        plan.session_id
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>(),
        plan.kernel_len,
        plan.initrd_len,
    );
    if let Err(e) = std::fs::write(&plan_out, plan_text) {
        return fail(CMD, &format!("write {plan_out}: {e}"));
    }
    let p = Palette::stdout();
    let mut out = String::new();
    out.push_str(&ui::rule(&p, &format!("boot-prep · {path}")));
    out.push('\n');
    out.push_str(&ui::step(&p, Sev::Ok, "profile", &p.accent(path)));
    out.push('\n');
    out.push_str(&ui::step(
        &p,
        Sev::Ok,
        "kernel",
        &format!("{kernel_path} @ {:#x}", plan.kernel_addr),
    ));
    out.push('\n');
    out.push_str(&ui::step(
        &p,
        Sev::Ok,
        "dtb",
        &format!("{dtb_out} ({} bytes)", plan.prepared_dtb.len()),
    ));
    out.push('\n');
    out.push_str(&ui::step(&p, Sev::Ok, "plan", &p.accent(&plan_out)));
    out.push('\n');
    out.push_str(&p.ok_bold(&format!("{SYM_OK} S5–S7 prep ready — halt before handoff")));
    println!("{out}");
    ExitCode::SUCCESS
}

fn cmd_dry_run(args: &[String]) -> ExitCode {
    const CMD: &str = "dry-run";
    let path = match args.first() {
        Some(p) => p.as_str(),
        None => return fail(CMD, "<profile.yaml> is required"),
    };
    let need = |flag: &str| -> Result<&str, ExitCode> {
        arg_value(args, flag).ok_or_else(|| fail(CMD, &format!("{flag} is required")))
    };
    let (kernel_path, dtb_path, initrd_path, cmdline) = match (
        need("--kernel"),
        need("--dtb"),
        need("--initrd"),
        need("--cmdline"),
    ) {
        (Ok(k), Ok(d), Ok(i), Ok(c)) => (k, d, i, c),
        _ => return ExitCode::FAILURE,
    };
    let session_id = match arg_value(args, "--session") {
        Some(s) => match parse_session(s) {
            Ok(id) => id,
            Err(e) => return fail(CMD, &e),
        },
        None => [0; 16],
    };
    let prof = match load(path) {
        Ok(p) => p,
        Err(e) => return fail(CMD, &format!("{path}: {e}")),
    };
    let kernel = match read_file(kernel_path, CMD) {
        Ok(b) => b,
        Err(e) => return e,
    };
    let dtb = match read_file(dtb_path, CMD) {
        Ok(b) => b,
        Err(e) => return e,
    };
    let initrd = match read_file(initrd_path, CMD) {
        Ok(b) => b,
        Err(e) => return e,
    };
    let req = gl_core::BootRequest {
        kernel,
        dtb,
        initrd,
        cmdline: cmdline.to_string(),
        session_id,
        ghost_region: None,
    };
    let plan = match gl_core::prepare_boot_profile(&prof, req) {
        Ok(p) => p,
        Err(e) => return fail(CMD, &format!("boot prep: {e}")),
    };
    let join =
        |v: &[gl_profile::GuardLevel]| v.iter().map(|l| l.as_str()).collect::<Vec<_>>().join(",");
    let p = Palette::stdout();
    let mut out = String::new();
    out.push_str(&ui::rule(&p, &format!("dry-run · {path}")));
    out.push('\n');
    out.push_str(&ui::kv(
        &p,
        "exposure",
        &p.accent(prof.ghost.exposure.as_str()),
    ));
    out.push('\n');
    out.push_str(&ui::kv(
        &p,
        "guard.levels",
        &p.accent(&join(&prof.guard.levels)),
    ));
    out.push('\n');
    out.push_str(&ui::kv(
        &p,
        "ghost.guard_levels",
        &p.accent(&join(&prof.ghost.guard_levels)),
    ));
    out.push('\n');
    out.push_str(&ui::kv(
        &p,
        "on_full",
        &p.accent(prof.ghost.on_full.as_str()),
    ));
    out.push('\n');
    out.push_str(&ui::kv(
        &p,
        "ram_budget",
        &format!("{}%", prof.ghost.ram_budget_percent),
    ));
    out.push('\n');
    out.push_str(&ui::kv(
        &p,
        "verify_scope",
        &p.dim(&prof.ghost.verify_scope.join(",")),
    ));
    out.push('\n');
    out.push_str(&ui::kv(
        &p,
        "kernel",
        &format!(
            "{kernel_path} → {:#x} ({} B)",
            plan.kernel_addr, plan.kernel_len
        ),
    ));
    out.push('\n');
    out.push_str(&ui::kv(
        &p,
        "dtb",
        &format!(
            "{dtb_path} → {:#x} ({} B prepared)",
            plan.dtb_addr,
            plan.prepared_dtb.len()
        ),
    ));
    out.push('\n');
    out.push_str(&ui::kv(
        &p,
        "initrd",
        &format!(
            "{initrd_path} → {:#x}..{:#x}",
            plan.initrd_start, plan.initrd_end
        ),
    ));
    out.push('\n');
    out.push_str(&ui::kv(&p, "enter_el", &p.accent(plan.enter_el.as_str())));
    out.push('\n');
    out.push_str(&ui::kv(&p, "cmdline", &p.dim(&plan.cmdline)));
    out.push('\n');
    out.push_str(&p.ok_bold(&format!("{SYM_OK} dry-run — no boot performed")));
    println!("{out}");
    ExitCode::SUCCESS
}

/// `gl session ls|show|export` — local `.ghost` package management
/// (docs/07-gl-link-and-host-tools.md). `replay` is refused loudly until the GL-Link device
/// session loop exists.
fn cmd_session(args: &[String]) -> ExitCode {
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
    let flag_dir = arg_value(args, "--session-dir");
    let json = args.iter().any(|a| a == "--json");
    match pos.first().copied() {
        Some("ls") => {
            let dir = pos.get(1).copied().or(flag_dir).unwrap_or("sessions");
            cmd_session_ls(dir, json)
        }
        Some("show") => match pos.get(1) {
            Some(t) => cmd_session_show(t, json),
            None => fail(CMD, "show needs a session dir or manifest.yaml"),
        },
        Some("export") => match (pos.get(1), pos.get(2)) {
            (Some(s), Some(d)) => cmd_session_export(s, d),
            _ => fail(CMD, "export needs <src> <dst>"),
        },
        Some("replay") => match pos.get(1) {
            Some(dir) => cmd_session_replay(dir, args),
            None => fail(CMD, "replay needs a recorded session dir"),
        },
        _ => fail(
            CMD,
            "usage: gl session ls|show|export|replay [dir] [--link SPEC]",
        ),
    }
}

fn cmd_session_ls(dir: &str, json: bool) -> ExitCode {
    const CMD: &str = "session";
    let rows = match session_cmd::list_sessions(std::path::Path::new(dir)) {
        Ok(r) => r,
        Err(e) => return fail(CMD, &e),
    };
    if json {
        println!("{}", session_cmd::rows_json(&rows));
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
    let dir = session_cmd::session_dir(target);
    let info = match session_cmd::load_manifest(&session_cmd::manifest_in(&dir)) {
        Ok(i) => i,
        Err(e) => {
            return fail(
                CMD,
                &format!("{}: {e}", session_cmd::manifest_in(&dir).display()),
            );
        }
    };
    if json {
        println!("{}", session_cmd::info_json(&info));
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
    match session_cmd::export_session(std::path::Path::new(src), std::path::Path::new(dst)) {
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
        Err(e) => fail(CMD, &e),
    }
}

/// `gl session replay <dir> --link <spec> [--timeout SECS]` — re-run a
/// recorded session (`gl run --record DIR`) on a device: handshake,
/// SESSION_OPEN with the manifest's cmdline/exposure/guards, upload the
/// recorded images, SESSION_CLOSE (docs/07-gl-link-and-host-tools.md).
fn cmd_session_replay(dir: &str, args: &[String]) -> ExitCode {
    const CMD: &str = "session";
    let Some(link) = arg_value(args, "--link") else {
        return fail(
            CMD,
            "replay needs --link <tcp:host:port|uart:...|usb[:path]>",
        );
    };
    let secs = arg_value(args, "--timeout")
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(30);
    let d = session_cmd::session_dir(dir);
    match session_cmd::replay_session(&d, link, secs) {
        Ok(msg) => {
            let p = Palette::stdout();
            println!("{}", p.ok_bold(&format!("{SYM_OK} {msg}")));
            ExitCode::SUCCESS
        }
        Err(e) => fail(CMD, &e),
    }
}

/// `gl ci` — CI mode (docs/07-gl-link-and-host-tools.md): run a session, watch the guest console
/// for success/fail patterns, exit with the spec's code. Exit codes:
/// 0 success+clean, 1 guest failure, 2 TAMPERED, 3 device/link error,
/// 4 profile/pre-flight error, 5 overall timeout.
fn cmd_ci(args: &[String]) -> ExitCode {
    ExitCode::from(ci_exec(args) as u8)
}

/// The `gl ci` body as a numeric exit code — shared with `gl bisect`,
/// which maps it onto git-bisect's 0/1/125 vocabulary (docs/07-gl-link-and-host-tools.md).
fn ci_exec(args: &[String]) -> i32 {
    const CMD: &str = "ci";
    let toml = gltoml::defaults(arg_value(args, "--config"));
    let link = arg_value(args, "--link")
        .map(str::to_string)
        .or_else(|| toml.get("link").cloned());
    let Some(link) = link else {
        return ci_exit(
            CMD,
            4,
            "ci needs --link <spec> (or gl.toml)",
            args.iter().any(|a| a == "--json"),
            None,
        );
    };
    let kernel_path = arg_value(args, "--kernel")
        .map(str::to_string)
        .or_else(|| toml.get("kernel").cloned());
    let Some(kernel_path) = kernel_path else {
        return ci_exit(
            CMD,
            4,
            "ci needs --kernel <Image>",
            args.iter().any(|a| a == "--json"),
            None,
        );
    };
    let cmdline = arg_value(args, "--cmdline")
        .map(str::to_string)
        .or_else(|| toml.get("cmdline").cloned())
        .unwrap_or_default();
    let secs = arg_value(args, "--timeout")
        .and_then(|s| s.parse::<u64>().ok())
        .or_else(|| toml.get("timeout").and_then(|s| s.parse().ok()))
        .unwrap_or(120);
    let success = arg_value(args, "--success-pattern")
        .unwrap_or("")
        .to_string();
    let failpat = arg_value(args, "--fail-pattern").unwrap_or("").to_string();
    let junit = arg_value(args, "--junit").map(str::to_string);
    let json = args.iter().any(|a| a == "--json");

    let kernel = match read_file(&kernel_path, CMD) {
        Ok(b) => b,
        // read_file already printed the cause; missing inputs are a
        // usage/profile-class failure (ci exit 4).
        Err(_) => return 4,
    };
    let opt = |flag: &str, key: &str| -> Result<Option<Vec<u8>>, i32> {
        match arg_value(args, flag)
            .map(str::to_string)
            .or_else(|| toml.get(key).cloned())
        {
            Some(p) => read_file(&p, CMD).map(Some).map_err(|_| 4),
            None => Ok(None),
        }
    };
    let dtb = match opt("--dtb", "dtb") {
        Ok(b) => b,
        Err(c) => return c,
    };
    let initrd = match opt("--initrd", "initrd") {
        Ok(b) => b,
        Err(c) => return c,
    };

    let caps =
        gl_link::payload::CAP_CONSOLE | gl_link::payload::CAP_SESSION | gl_link::payload::CAP_FILE;
    let mut client =
        match link_client::LinkClient::connect(&link, caps, std::time::Duration::from_secs(10)) {
            Ok(c) => c,
            Err(e) => {
                return ci_exit(CMD, 3, &format!("{link}: {e}"), json, junit.as_deref());
            }
        };
    let t = std::time::Duration::from_secs(30);
    let sid = gl_core::SessionId::from_entropy(link_client::session_id_entropy()).to_bytes();
    let st = match client.open_session(
        &gl_link::payload::SessionOpen {
            session_id: sid,
            exposure: gl_link::payload::EXP_M0,
            on_full: gl_link::payload::ONFULL_SNAPSHOT_ABORT,
            guard_levels: vec![gl_link::payload::GUARD_G0, gl_link::payload::GUARD_G1],
            verify_scope: vec![b"boot".to_vec()],
            cmdline: cmdline.clone().into_bytes(),
        },
        t,
    ) {
        Ok(s) => s,
        // Pre-flight/profile rejection surfaces as open/session errors.
        Err(e) => {
            return ci_exit(
                CMD,
                4,
                &format!("SESSION_OPEN: {e}"),
                json,
                junit.as_deref(),
            );
        }
    };
    let mut upload = |id: u32, role: u8, data: &[u8]| client.upload_file(id, role, data, t);
    if let Err(e) = upload(1, gl_link::payload::ROLE_KERNEL, &kernel)
        .and_then(|_| match &dtb {
            Some(d) => upload(2, gl_link::payload::ROLE_DTB, d),
            None => Ok(()),
        })
        .and_then(|_| match &initrd {
            Some(i) => upload(3, gl_link::payload::ROLE_INITRD, i),
            None => Ok(()),
        })
    {
        return ci_exit(CMD, 3, &format!("upload: {e}"), json, junit.as_deref());
    }
    if let Err(e) = client.close_session(gl_link::payload::CLOSE_NORMAL, "ci run") {
        return ci_exit(
            CMD,
            3,
            &format!("SESSION_CLOSE: {e}"),
            json,
            junit.as_deref(),
        );
    }
    // Drain close reply + device telemetry, then capture the guest console.
    let mut sink = Vec::new();
    let mut logsink = std::io::sink();
    let _ = client.pump_events(std::time::Duration::from_secs(2), &mut sink, &mut logsink);
    let _ = client.pump_events(
        std::time::Duration::from_millis(800),
        &mut sink,
        &mut logsink,
    );

    let wire = std::sync::Arc::new(std::sync::Mutex::new(client.into_link()));
    {
        let wire = std::sync::Arc::clone(&wire);
        std::thread::spawn(move || {
            use std::io::Read as _;
            std::thread::sleep(std::time::Duration::from_millis(300));
            let mut stdin = std::io::stdin();
            let mut b = [0u8; 256];
            loop {
                match stdin.read(&mut b) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let Ok(mut g) = wire.lock() else { break };
                        let mut off = 0;
                        while off < n {
                            match g.send(&b[off..n]) {
                                Ok(0) => break,
                                Ok(w) => off += w,
                                Err(gl_link::LinkError::WouldBlock) => {
                                    std::thread::sleep(std::time::Duration::from_millis(2));
                                }
                                Err(_) => break,
                            }
                        }
                    }
                }
            }
        });
    }
    // Capture guest console until --timeout (docs/07-gl-link-and-host-tools.md: the guest's own
    // output is the verdict source — patterns are matched on it).
    let deadline = std::time::Instant::now()
        + if secs == 0 {
            std::time::Duration::from_secs(u64::MAX / 4)
        } else {
            std::time::Duration::from_secs(secs)
        };
    let mut buf = [0u8; 512];
    loop {
        if std::time::Instant::now() >= deadline {
            break;
        }
        let res = wire.lock().map(|mut g| g.recv(&mut buf));
        match res {
            Ok(Ok(n)) if n > 0 => sink.extend_from_slice(&buf[..n]),
            Ok(Ok(_)) => break,
            Ok(Err(gl_link::LinkError::WouldBlock)) => {
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            _ => break,
        }
    }

    let text = String::from_utf8_lossy(&sink).into_owned();
    let saw_fail = !failpat.is_empty() && text.contains(&failpat);
    let saw_ok = !success.is_empty() && text.contains(&success);
    let saw_tampered = text.contains("TAMPERED") || text.contains("state 8");
    let (code, verdict) = if saw_tampered {
        (2, "TAMPERED")
    } else if saw_fail {
        (1, "FAIL")
    } else if saw_ok {
        (0, "PASS")
    } else {
        (5, "TIMEOUT")
    };
    if json {
        println!(
            "{{\"verdict\":\"{verdict}\",\"exit\":{code},\"bytes\":{},\"session_state\":{}}}",
            sink.len(),
            st.state
        );
    } else {
        let p = Palette::stdout();
        let mark = if code == 0 {
            p.ok_bold(&format!("{SYM_OK} PASS"))
        } else {
            format!("{SYM_ERR} {verdict}")
        };
        println!("{mark} gl ci · {link} · {} bytes captured", sink.len());
    }
    ci_junit(junit.as_deref(), verdict, code, &text);
    code
}

/// Emit the CI verdict: JSON summary already printed; JUnit XML on request.
fn ci_junit(path: Option<&str>, verdict: &str, code: i32, _output: &str) {
    let Some(p) = path else { return };
    let body = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <testsuite name=\"gl-ci\" tests=\"1\" failures=\"{}\">\n  \
         <testcase name=\"ghostloom-session\" classname=\"gl.ci\">\n    \
         {}\n  </testcase>\n</testsuite>\n",
        if code == 0 { 0 } else { 1 },
        if code == 0 {
            String::new()
        } else {
            format!("<failure message=\"{verdict}\"/>")
        }
    );
    let _ = std::fs::write(p, body);
}

/// Shared CI exit path: optional JSON line + JUnit, then the code.
fn ci_exit(cmd: &str, code: i32, msg: &str, json: bool, junit: Option<&str>) -> i32 {
    if json {
        println!(
            "{{\"verdict\":\"ERROR\",\"exit\":{code},\"error\":\"{}\"}}",
            session_cmd::json_escape(msg)
        );
    } else {
        eprintln!("{SYM_ERR} gl {cmd}: {msg}");
    }
    ci_junit(junit, "ERROR", code, msg);
    code
}

/// git-bisect exit-code mapping (docs/07-gl-link-and-host-tools.md): the session verdict comes
/// from the same pattern judgement as `gl ci` — 0 good, 1 bad, and every
/// infrastructure outcome (build failure, link/device error, pre-flight
/// rejection, timeout) is 125"skip" so bisect keeps looking instead of
/// pinning the blame on an untestable revision.
fn bisect_map(ci_code: i32) -> i32 {
    match ci_code {
        0 => 0,
        1 => 1,
        _ => 125,
    }
}

/// `gl bisect` — automated search driver for `git bisect run`
/// (docs/07-gl-link-and-host-tools.md): `--build"<cmd>"` produces the candidate kernel,
/// then the ci session judges it by the success/fail patterns. Sessions
/// never write protected storage, so dozens of boots cost nothing.
fn cmd_bisect(args: &[String]) -> ExitCode {
    const CMD: &str = "bisect";
    if let Some(build) = arg_value(args, "--build") {
        match std::process::Command::new("sh")
            .args(["-c", build])
            .status()
        {
            Ok(s) if s.success() => {}
            Ok(s) => {
                eprintln!("{SYM_ERR} gl {CMD}: --build exited {s} — cannot test this revision");
                return ExitCode::from(125);
            }
            Err(e) => {
                eprintln!("{SYM_ERR} gl {CMD}: --build: {e}");
                return ExitCode::from(125);
            }
        }
    }
    // Forward every flag except --build <cmd> to the ci session.
    let mut fwd: Vec<String> = Vec::with_capacity(args.len());
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--build" {
            i += 2;
            continue;
        }
        fwd.push(args[i].clone());
        i += 1;
    }
    let ci_code = ci_exec(&fwd);
    let code = bisect_map(ci_code);
    eprintln!("gl {CMD}: ci exit {ci_code} → bisect {code}");
    ExitCode::from(code as u8)
}

/// `gl doctor <board> [--profile PATH] [--link SPEC] [--json]` — device
/// check + Profile suggestions + maturity forecast (docs/07-gl-link-and-host-tools.md,
/// /). Lint is always run; the GL-Link handshake probe is
/// read-only (HELLO/HELLO_ACK/LINK_PARAM — no session opened).
fn cmd_doctor(args: &[String]) -> ExitCode {
    const CMD: &str = "doctor";
    let board = args.iter().find(|a| !a.starts_with("--")).cloned();
    let profile_path = arg_value(args, "--profile")
        .map(str::to_string)
        .or_else(|| board.as_ref().map(|b| format!("boards/{b}/profile.yaml")));
    let Some(path) = profile_path else {
        return fail(CMD, "doctor needs <board> or --profile <path>");
    };
    let prof = match load(&path) {
        Ok(p) => p,
        Err(e) => return fail(CMD, &format!("{path}: {e}")),
    };
    let findings = gl_profile::lint_profile(&prof);

    // sim-device kind for the conformance forecast (same file xtask reads).
    let board_dir = std::path::Path::new(&path)
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let sim_yaml = std::fs::read_to_string(format!("{board_dir}/sim-device.yaml")).ok();
    let sim_kind = doctor::sim_kind(sim_yaml.as_deref());

    // Optional read-only link probe.
    let probe = arg_value(args, "--link").and_then(|spec| {
        link_client::LinkClient::connect(
            spec,
            gl_link::payload::CAP_CONSOLE,
            std::time::Duration::from_secs(5),
        )
        .ok()
        .map(|c| doctor::ProbeInfo {
            mtu: c.link_param.mtu,
            window: c.link_param.window,
            caps: c.hello_ack.caps,
            device_maturity: c.hello_ack.maturity,
            protocol_ver: c.hello_ack.ver,
        })
    });
    let probe_failed = arg_value(args, "--link").is_some() && probe.is_none();

    let report = doctor::assess(&prof, &findings, probe.clone(), sim_kind.as_deref());
    if args.iter().any(|a| a == "--json") {
        let runnable = report
            .checks
            .iter()
            .filter(|c| c.skip_reason.is_none())
            .count();
        println!(
            "{{\"device\":\"{}\",\"lint_errors\":{},\"lint_warnings\":{},\"probe\":{},\"checks_runnable\":{runnable}}}",
            prof.device.name,
            report.lint_errors,
            report.lint_warnings,
            if probe.is_some() { "ok" } else { "none" },
        );
        return if report.lint_errors == 0 {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }

    let p = Palette::stdout();
    let mut out = String::new();
    out.push_str(&ui::banner(
        &p,
        &format!("doctor · {} · {}", prof.device.name, path),
    ));
    out.push('\n');
    out.push_str(&ui::kv(
        &p,
        "lint",
        &format!(
            "{} error(s), {} warning(s)",
            report.lint_errors, report.lint_warnings
        ),
    ));
    out.push('\n');
    match &report.probe {
        Some(pr) => {
            out.push_str(&ui::kv(
                &p,
                "link",
                &format!(
                    "ver={} mtu={} window={} caps={:#x} device_maturity={}",
                    pr.protocol_ver, pr.mtu, pr.window, pr.caps, pr.device_maturity
                ),
            ));
            out.push('\n');
            for s in doctor::suggestions(Some(pr)) {
                out.push_str(&format!("  {} {}\n", ui::tag(&p, Sev::Warn), p.dim(&s)));
            }
        }
        None if probe_failed => {
            out.push_str(&ui::kv(&p, "link", "probe FAILED — device unreachable"));
            out.push('\n');
        }
        None => {
            out.push_str(&ui::kv(&p, "link", "no --link given (skipped)"));
            out.push('\n');
        }
    }
    out.push_str(&ui::kv(&p, "sim", sim_kind.as_deref().unwrap_or("?")));
    out.push('\n');
    out.push_str(&format!("  {} {}\n", p.dim("check"), p.dim("forecast")));
    for c in &report.checks {
        match &c.skip_reason {
            None => out.push_str(&format!(
                "  {} {:<5} {}\n",
                ui::tag(&p, Sev::Ok),
                c.id,
                c.title
            )),
            Some(why) => out.push_str(&format!(
                "  {} {:<5} {} — {}\n",
                ui::tag(&p, Sev::Warn),
                c.id,
                c.title,
                p.dim(why)
            )),
        }
    }
    out.push('\n');
    out.push_str(&p.accent("next:"));
    out.push_str(&report.next_step);
    out.push('\n');
    println!("{out}");
    if report.lint_errors == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// `gl webconsole --link SPEC [--kernel K --dtb D --initrd I --cmdline C]
///  [--bind 127.0.0.1] [--port 8080]` — browser console (docs/07-gl-link-and-host-tools.md):
/// boots the guest like `gl run` when images are given, then serves the
/// page/SSE/input endpoints until Ctrl-C. Without --kernel it bridges
/// the framed GL-Link console (ConsoleData/LOG_EVENT) instead.
fn cmd_webconsole(args: &[String]) -> ExitCode {
    const CMD: &str = "webconsole";
    let toml = gltoml::defaults(arg_value(args, "--config"));
    let link = arg_value(args, "--link")
        .map(str::to_string)
        .or_else(|| toml.get("link").cloned());
    let Some(link) = link else {
        return fail(CMD, "webconsole needs --link <spec> (or gl.toml)");
    };
    let bind = arg_value(args, "--bind").unwrap_or("127.0.0.1").to_string();
    let port: u16 = arg_value(args, "--port")
        .and_then(|s| s.parse().ok())
        .unwrap_or(8080);
    let kernel_path = arg_value(args, "--kernel")
        .map(str::to_string)
        .or_else(|| toml.get("kernel").cloned());
    let cmdline = arg_value(args, "--cmdline")
        .map(str::to_string)
        .or_else(|| toml.get("cmdline").cloned())
        .unwrap_or_default();

    let caps =
        gl_link::payload::CAP_CONSOLE | gl_link::payload::CAP_SESSION | gl_link::payload::CAP_FILE;
    let mut client =
        match link_client::LinkClient::connect(&link, caps, std::time::Duration::from_secs(10)) {
            Ok(c) => c,
            Err(e) => return fail(CMD, &format!("{link}: {e}")),
        };

    let shared = std::sync::Arc::new(webconsole::Shared::new());

    // Boot path (same contract as `gl run`): session + images + close →
    // the UART turns into the guest's raw console at S8.
    if let Some(kpath) = &kernel_path {
        let kernel = match read_file(kpath, CMD) {
            Ok(b) => b,
            Err(c) => return c,
        };
        let opt = |flag: &str, key: &str| -> Option<Vec<u8>> {
            arg_value(args, flag)
                .map(str::to_string)
                .or_else(|| toml.get(key).cloned())
                .and_then(|p| std::fs::read(&p).ok())
        };
        let sid = gl_core::SessionId::from_entropy(link_client::session_id_entropy()).to_bytes();
        let st = match client.open_session(
            &gl_link::payload::SessionOpen {
                session_id: sid,
                exposure: gl_link::payload::EXP_M0,
                on_full: gl_link::payload::ONFULL_SNAPSHOT_ABORT,
                guard_levels: vec![gl_link::payload::GUARD_G0, gl_link::payload::GUARD_G1],
                verify_scope: vec![b"boot".to_vec()],
                cmdline: cmdline.clone().into_bytes(),
            },
            std::time::Duration::from_secs(30),
        ) {
            Ok(s) => s,
            Err(e) => return fail(CMD, &format!("SESSION_OPEN: {e}")),
        };
        let _ = st;
        let t = std::time::Duration::from_secs(60);
        let mut up = |id: u32, role: u8, data: &[u8]| client.upload_file(id, role, data, t);
        if let Err(e) = up(1, gl_link::payload::ROLE_KERNEL, &kernel)
            .and_then(|_| match opt("--dtb", "dtb") {
                Some(d) => up(2, gl_link::payload::ROLE_DTB, &d),
                None => Ok(()),
            })
            .and_then(|_| match opt("--initrd", "initrd") {
                Some(i) => up(3, gl_link::payload::ROLE_INITRD, &i),
                None => Ok(()),
            })
        {
            return fail(CMD, &format!("upload: {e}"));
        }
        if let Err(e) = client.close_session(gl_link::payload::CLOSE_NORMAL, "webconsole") {
            return fail(CMD, &format!("SESSION_CLOSE: {e}"));
        }
    }

    // Raw link both ways: rx thread broadcasts guest bytes to SSE
    // subscribers; /input writes go through the shared sink.
    let wire = std::sync::Arc::new(std::sync::Mutex::new(client.into_link()));
    {
        let wire = std::sync::Arc::clone(&wire);
        let shared = std::sync::Arc::clone(&shared);
        std::thread::spawn(move || {
            let mut buf = [0u8; 1024];
            loop {
                if shared.stop.load(std::sync::atomic::Ordering::Relaxed) {
                    break;
                }
                let got = wire.lock().map(|mut l| l.recv(&mut buf));
                match got {
                    Ok(Ok(n)) if n > 0 => shared.broadcast(&buf[..n]),
                    Ok(Ok(_)) => break,
                    Ok(Err(gl_link::LinkError::WouldBlock)) => {
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                    _ => break,
                }
            }
        });
    }
    let sink: webconsole::InputSink =
        std::sync::Arc::new(std::sync::Mutex::new(Box::new(move |bytes: &[u8]| {
            let mut off = 0;
            while off < bytes.len() {
                match wire.lock().map(|mut l| l.send(&bytes[off..])) {
                    Ok(Ok(0)) | Err(_) => break,
                    Ok(Ok(w)) => off += w,
                    Ok(Err(gl_link::LinkError::WouldBlock)) => {
                        std::thread::sleep(std::time::Duration::from_millis(2));
                    }
                    Ok(Err(_)) => break,
                }
            }
        })));

    let p = Palette::stdout();
    println!(
        "{} webconsole · {} · http://{}:{}",
        p.ok_bold(&format!("{SYM_OK} serving")),
        link,
        bind,
        port
    );
    println!("{} Ctrl-C to stop", p.dim("press"));
    let shared_srv = std::sync::Arc::clone(&shared);
    // : remote binds must carry a shared token — the UI is a debug
    // surface and must never be open to the LAN by accident.
    let loopback = matches!(bind.as_str(), "127.0.0.1" | "localhost" | "::1");
    let token = arg_value(args, "--token").map(str::to_string);
    if !loopback && token.is_none() {
        return fail(CMD, "remote --bind requires --token <secret>");
    }
    let res = webconsole::serve(&bind, port, shared_srv, sink, token);
    shared
        .stop
        .store(true, std::sync::atomic::Ordering::Relaxed);
    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fail(CMD, &e),
    }
}
///  [--locked] [--part-size BYTES] [--stock-sha256 HEX] [--backup PATH]
///  [--battery N] [--yes] [--json]` — the seven mandatory pre-install
///  safety checks of docs/02-components.md, evaluated host-side against the Profile
///  plus device facts supplied as flags (real device probing lands with
///  the install transport). Exit 0 = all checks pass, 1 = any refusal.
/// `gl advise <kernel> [--dtb D] [--cmdline C] [--profile P]` — Kernel
/// Config Advisor (docs/02-components.md): warns on missing earlycon,
/// initramfs and a ramoops/pstore capture path; reports IKCONFIG presence.
fn cmd_advise(args: &[String]) -> ExitCode {
    const CMD: &str = "advise";
    let path = match args.first() {
        Some(p) if !p.starts_with("--") => p.clone(),
        _ => return fail(CMD, "advise needs <kernel Image>"),
    };
    let kernel = match read_file(&path, CMD) {
        Ok(b) => b,
        Err(c) => return c,
    };
    let opt = |flag: &str| -> Option<Vec<u8>> {
        arg_value(args, flag).and_then(|p| std::fs::read(p).ok())
    };
    let dtb = opt("--dtb");
    let cmdline = arg_value(args, "--cmdline").map(str::to_string);
    let console_hint = arg_value(args, "--profile")
        .and_then(|p| load(p).ok().map(|prof| prof.console.primary.kind));
    let findings = advise::advise(
        &kernel,
        dtb.as_deref(),
        cmdline.as_deref(),
        console_hint.as_deref(),
    );
    let p = Palette::stdout();
    let mut out = String::new();
    out.push_str(&ui::banner(&p, &format!("advise · {path}")));
    out.push('\n');
    let mut warns = 0;
    for f in &findings {
        let sev = match f.level {
            "WARN" => Sev::Warn,
            "OK" => Sev::Ok,
            _ => Sev::Info,
        };
        if f.level == "WARN" {
            warns += 1;
        }
        out.push_str(&format!(
            "  {} {} — {}\n",
            ui::tag(&p, sev),
            p.dim(f.check),
            f.detail
        ));
    }
    out.push('\n');
    let summary = if warns == 0 {
        p.ok_bold(&format!("{SYM_OK} no contract gaps found"))
    } else {
        p.warn(&format!(
            "{SYM_WARN} {warns} warning(s) — see docs/02-components.md"
        ))
    };
    out.push_str(&summary);
    out.push('\n');
    println!("{out}");
    if warns == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// `gl passport <board> [--out PASSPORT.md]` — Board Passport generator
/// Profile + lint + conformance forecast → markdown.
fn cmd_passport(args: &[String]) -> ExitCode {
    const CMD: &str = "passport";
    let board = match args.first() {
        Some(b) if !b.starts_with("--") => b.clone(),
        _ => return fail(CMD, "passport needs <board>"),
    };
    let path = format!("boards/{board}/profile.yaml");
    let prof = match load(&path) {
        Ok(p) => p,
        Err(e) => return fail(CMD, &format!("{path}: {e}")),
    };
    let findings = gl_profile::lint_profile(&prof);
    let board_dir = format!("boards/{board}");
    let sim_yaml = std::fs::read_to_string(format!("{board_dir}/sim-device.yaml")).ok();
    let sim_kind = doctor::sim_kind(sim_yaml.as_deref());
    let md = doctor::passport_markdown(&board, &prof, &findings, sim_kind.as_deref());
    let out = arg_value(args, "--out")
        .map(str::to_string)
        .unwrap_or_else(|| format!("{board_dir}/PASSPORT.md"));
    match std::fs::write(&out, &md) {
        Ok(()) => {
            let p = Palette::stdout();
            println!("{} {}", p.ok_bold(&format!("{SYM_OK} passport")), out);
            ExitCode::SUCCESS
        }
        Err(e) => fail(CMD, &format!("write {out}: {e}")),
    }
}

fn cmd_install_plan(args: &[String]) -> ExitCode {
    const CMD: &str = "install-plan";
    let path = match args.first() {
        Some(p) if !p.starts_with("--") => p.as_str(),
        _ => return fail(CMD, "install-plan needs <profile.yaml>"),
    };
    let image = match arg_value(args, "--image") {
        Some(p) => match read_file(p, CMD) {
            Ok(b) => b,
            Err(c) => return c,
        },
        None => return fail(CMD, "install-plan needs --image <file>"),
    };
    let prof = match load(path) {
        Ok(p) => p,
        Err(e) => return fail(CMD, &format!("{path}: {e}")),
    };
    // /: install pattern letter (docs/02-components.md). S = Standalone
    // (GLB image replaces boot content — full boot manager), R = Recovery
    // (GLB in the recovery partition only). The mode must be declared in
    // profile.install.modes; it also picks the default target partition.
    let mode = arg_value(args, "--mode").map(str::to_string);
    let mut part = arg_value(args, "--partition").unwrap_or("boot").to_string();
    if let Some(m) = &mode {
        let parsed = gl_profile::InstallMode::from_word(m);
        let declared = prof
            .install
            .as_ref()
            .map(|i| {
                i.modes
                    .contains(&parsed.unwrap_or(gl_profile::InstallMode::T))
            })
            .unwrap_or(false);
        if parsed.is_none() {
            return fail(CMD, &format!("--mode '{m}': unknown (T|I|S|R)"));
        }
        if !declared {
            return fail(
                CMD,
                &format!("--mode '{m}' not declared in profile.install.modes"),
            );
        }
        // R targets the recovery partition; S/T/I target boot-class slots.
        if parsed == Some(gl_profile::InstallMode::R) && !args.iter().any(|a| a == "--partition") {
            part = "recovery".to_string();
        }
    }
    let locked = args.iter().any(|a| a == "--locked");
    let part_size = arg_value(args, "--part-size").and_then(|s| s.parse::<u64>().ok());
    let stock_sha = arg_value(args, "--stock-sha256").map(str::to_string);
    let backup = arg_value(args, "--backup").map(str::to_string);
    let battery = arg_value(args, "--battery").and_then(|s| s.parse::<u8>().ok());
    let confirmed = args.iter().any(|a| a == "--yes");
    let json = args.iter().any(|a| a == "--json");

    // Built-in deny list (docs/02-components.md) merged with the profile's.
    const DENIED: &[&str] = &[
        "xbl",
        "abl",
        "aboot",
        "lk",
        "preloader",
        "modem",
        "persist",
        "efs",
    ];
    let allowed: Vec<String> = prof
        .install
        .as_ref()
        .map(|i| i.allowed_partitions.clone())
        .unwrap_or_default();
    let allowed = if allowed.is_empty() {
        vec!["boot".into(), "init_boot".into(), "recovery".into()]
    } else {
        allowed
    };
    let mut denied: Vec<String> = DENIED.iter().map(|s| s.to_string()).collect();
    if let Some(i) = &prof.install {
        denied.extend(i.forbidden_partitions.clone());
    }

    let mut checks: Vec<(&'static str, &'static str, String)> = Vec::new();
    // 1. unlocked bootloader
    checks.push((
        "unlocked",
        if locked { "FAIL" } else { "PASS" },
        if locked {
            "device is locked — install refused (docs/02-components.md)".into()
        } else {
            "bootloader unlocked".into()
        },
    ));
    // 2. partition allow/deny
    let in_deny = denied.iter().any(|d| d == &part);
    let in_allow = allowed.iter().any(|a| a == &part);
    checks.push((
        "partition-scope",
        if in_deny || !in_allow { "FAIL" } else { "PASS" },
        format!(
            "{part}: {}",
            if in_deny {
                "deny-listed"
            } else if in_allow {
                "allowed"
            } else {
                "not in allowed_partitions"
            }
        ),
    ));
    // 3. size fits (needs --part-size from the device)
    match part_size {
        Some(sz) if image.len() as u64 <= sz => checks.push((
            "image-size",
            "PASS",
            format!("{} B <= partition {} B", image.len(), sz),
        )),
        Some(sz) => checks.push((
            "image-size",
            "FAIL",
            format!("{} B > partition {} B", image.len(), sz),
        )),
        None => checks.push((
            "image-size",
            "SKIP",
            "no --part-size: partition size is a device fact (docs/02-components.md)".into(),
        )),
    }
    // 4. stock hash (only when the profile pins known_stock_hashes)
    let known = prof
        .install
        .as_ref()
        .map(|i| i.known_stock_hashes.clone())
        .unwrap_or_default();
    if known.is_empty() {
        checks.push((
            "stock-hash",
            "SKIP",
            "no known_stock_hashes in profile".into(),
        ));
    } else {
        match stock_sha {
            Some(h) if known.iter().any(|k| k.eq_ignore_ascii_case(&h)) => checks.push((
                "stock-hash",
                "PASS",
                format!("stock sha256 {h} matches known_stock_hashes"),
            )),
            Some(h) => checks.push((
                "stock-hash",
                "FAIL",
                format!("stock sha256 {h} not in known_stock_hashes"),
            )),
            None => checks.push((
                "stock-hash",
                "FAIL",
                "profile pins known_stock_hashes — --stock-sha256 required".into(),
            )),
        }
    }
    // 5. backup ready
    let backup_ok = backup
        .as_ref()
        .map(|p| std::path::Path::new(p).exists())
        .unwrap_or(false);
    checks.push((
        "backup",
        if backup_ok {"PASS" } else {"FAIL" },
        if backup_ok {
            format!("backup present: {}", backup.as_deref().unwrap_or(""))
        } else {
            "no --backup <existing file> — original image must be restorable (docs/02-components.md)".into()
        },
    ));
    // 6. battery
    let min_batt = prof.install.as_ref().and_then(|i| i.min_battery_percent);
    match (min_batt, battery) {
        (Some(min), Some(b)) if b >= min => {
            checks.push(("battery", "PASS", format!("{b}% >= required {min}%")))
        }
        (Some(min), Some(b)) => checks.push(("battery", "FAIL", format!("{b}% < required {min}%"))),
        (Some(min), None) => checks.push((
            "battery",
            "SKIP",
            format!("profile requires >= {min}% — pass --battery from the device"),
        )),
        (None, _) => checks.push((
            "battery",
            "SKIP",
            "no min_battery_percent in profile".into(),
        )),
    }
    // 7. explicit confirmation
    checks.push((
        "confirm",
        if confirmed { "PASS" } else { "FAIL" },
        if confirmed {
            "--yes given".into()
        } else {
            "explicit --yes required (docs/02-components.md)".into()
        },
    ));

    let failed = checks.iter().any(|(_, s, _)| *s == "FAIL");
    if json {
        let items: Vec<String> = checks
            .iter()
            .map(|(n, s, d)| {
                format!(
                    "{{\"check\":\"{n}\",\"status\":\"{s}\",\"detail\":\"{}\"}}",
                    session_cmd::json_escape(d)
                )
            })
            .collect();
        println!(
            "{{\"verdict\":\"{}\",\"partition\":\"{}\",\"checks\":[{}]}}",
            if failed { "REFUSE" } else { "PASS" },
            part,
            items.join(",")
        );
    } else {
        let p = Palette::stdout();
        let mut out = String::new();
        out.push_str(&ui::rule(&p, "install-plan · docs/02-components.md"));
        out.push('\n');
        if let Some(m) = &mode {
            let pname = match gl_profile::InstallMode::from_word(m) {
                Some(gl_profile::InstallMode::S) => "S — Standalone (GLB = boot manager)",
                Some(gl_profile::InstallMode::R) => "R — Recovery (recovery partition only)",
                Some(gl_profile::InstallMode::T) => "T — Transplant/inject",
                Some(gl_profile::InstallMode::I) => "I — Inject",
                None => m.as_str(),
            };
            out.push_str(&format!("  {} pattern {pname}\n", ui::badge(&p, Sev::Info)));
        }
        for (n, s, d) in &checks {
            let mark = match *s {
                "PASS" => ui::badge(&p, Sev::Ok),
                "FAIL" => ui::badge(&p, Sev::Error),
                _ => ui::badge(&p, Sev::Warn),
            };
            out.push_str(&format!("  {mark} {n:<15} {d}\n"));
        }
        out.push('\n');
        let verdict = if failed {
            p.bold(&format!(
                "{SYM_ERR} REFUSE — resolve FAIL checks before install"
            ))
        } else {
            p.ok_bold(&format!("{SYM_OK} PASS — all mandatory checks green"))
        };
        out.push_str(&verdict);
        println!("{out}");
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// `gl patch <stock.img> --out out.img [--stub F] [--main F] [--assets F]
///  [--profile P] [--json]` — deterministic injection (docs/02-components.md):
/// prepends stub+main+assets to the kernel field and recomputes the
/// mkbootimg SHA-1 id (gl-bootimg::patch). v0–v2 headers; v3/v4 need the
/// vendor_boot layout which is real-device phase work.
fn cmd_patch(args: &[String]) -> ExitCode {
    const CMD: &str = "patch";
    let stock_path = match args.first() {
        Some(p) if !p.starts_with("--") => p.as_str(),
        _ => return fail(CMD, "patch needs <stock.img>"),
    };
    let out_path = match arg_value(args, "--out") {
        Some(p) => p.to_string(),
        None => return fail(CMD, "patch needs --out <img>"),
    };
    let blob = match std::fs::read(stock_path) {
        Ok(b) => b,
        Err(e) => return fail(CMD, &format!("read {stock_path}: {e}")),
    };
    let img = match gl_bootimg::parse(&blob) {
        Ok(i) => i,
        Err(e) => return fail(CMD, &format!("{stock_path}: {e:?}")),
    };
    if img.header_version >= 3 {
        return fail(
            CMD,
            "boot header v3+ keeps the kernel in vendor_boot — injection there \
             is real-device phase work (docs/02-components.md)",
        );
    }
    // Optional --profile is accepted for forward-compat (boot_key/timeout
    // live inside the stub assets, not the image header).
    let _ = arg_value(args, "--profile");
    let comp = |flag: &str| -> Result<Vec<u8>, ExitCode> {
        match arg_value(args, flag) {
            Some(p) => read_file(p, CMD),
            None => Ok(Vec::new()),
        }
    };
    let (stub, main, assets) = match (comp("--stub"), comp("--main"), comp("--assets")) {
        (Ok(s), Ok(m), Ok(a)) => (s, m, a),
        _ => return ExitCode::FAILURE,
    };
    if stub.is_empty() && main.is_empty() && assets.is_empty() {
        return fail(CMD, "nothing to inject — pass --stub/--main/--assets");
    }
    let patched = match gl_bootimg::patch(
        &img,
        &gl_bootimg::InjectionComponents { stub, main, assets },
    ) {
        Ok(p) => p,
        Err(e) => return fail(CMD, &format!("patch: {e:?}")),
    };
    let out = match gl_bootimg::build(&patched) {
        Ok(b) => b,
        Err(e) => return fail(CMD, &format!("build: {e:?}")),
    };
    // Determinism check: rebuild must reproduce identical bytes.
    let out2 = match gl_bootimg::build(&patched) {
        Ok(b) => b,
        Err(e) => return fail(CMD, &format!("rebuild: {e:?}")),
    };
    if out != out2 {
        return fail(CMD, "non-deterministic build — refusing to write");
    }
    if let Err(e) = std::fs::write(&out_path, &out) {
        return fail(CMD, &format!("write {out_path}: {e}"));
    }
    let json = args.iter().any(|a| a == "--json");
    if json {
        println!(
            "{{\"out\":\"{}\",\"bytes\":{},\"header_version\":{},\"kernel_bytes\":{}}}",
            session_cmd::json_escape(&out_path),
            out.len(),
            img.header_version,
            patched.kernel.len()
        );
    } else {
        let p = Palette::stdout();
        let mut o = String::new();
        o.push_str(&ui::rule(&p, &format!("patch · {stock_path} → {out_path}")));
        o.push('\n');
        o.push_str(&ui::kv(&p, "header", &img.header_version.to_string()));
        o.push('\n');
        o.push_str(&ui::kv(&p, "kernel", &ui::human_size(patched.kernel.len())));
        o.push('\n');
        o.push_str(&ui::kv(&p, "out", &ui::human_size(out.len())));
        o.push('\n');
        o.push_str(&p.ok_bold(&format!("{SYM_OK} patched (sha1 id recomputed)")));
        println!("{o}");
    }
    ExitCode::SUCCESS
}

/// `gl duel <dirA> <dirB>` — field-by-field comparison of two recorded
/// sessions plus an events.log diff (docs/07-gl-link-and-host-tools.md, phase 3).
fn cmd_duel(args: &[String]) -> ExitCode {
    const CMD: &str = "duel";
    let (Some(a), Some(b)) = (args.first(), args.get(1)) else {
        return fail(CMD, "duel needs two session dirs: gl duel <A> <B>");
    };
    let da = session_cmd::session_dir(a);
    let db = session_cmd::session_dir(b);
    match session_cmd::duel_sessions(&da, &db) {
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
        Err(e) => fail(CMD, &e),
    }
}

/// `gl console --link <spec> [--timeout SECS]` — handshake then stream
/// CONSOLE_DATA/LOG_EVENT/SESSION_* until timeout or remote close
/// (docs/07-gl-link-and-host-tools.md). Default timeout 30 s; `--timeout 0` waits forever.
fn cmd_console(args: &[String]) -> ExitCode {
    const CMD: &str = "console";
    // gl.toml supplies defaults; explicit flags win (docs/07-gl-link-and-host-tools.md).
    let toml = gltoml::defaults(arg_value(args, "--config"));
    let link = arg_value(args, "--link")
        .map(str::to_string)
        .or_else(|| toml.get("link").cloned());
    let Some(link) = link else {
        return fail(
            CMD,
            "console needs --link <tcp:host:port|uart:/dev/ttyX@baud|usb[:path]>",
        );
    };
    let secs = arg_value(args, "--timeout")
        .and_then(|s| s.parse::<u64>().ok())
        .or_else(|| toml.get("timeout").and_then(|s| s.parse().ok()))
        .unwrap_or(30);
    let caps =
        gl_link::payload::CAP_CONSOLE | gl_link::payload::CAP_SESSION | gl_link::payload::CAP_FILE;
    let mut client =
        match link_client::LinkClient::connect(&link, caps, std::time::Duration::from_secs(10)) {
            Ok(c) => c,
            Err(e) => return fail(CMD, &format!("{link}: {e}")),
        };
    let dur = if secs == 0 {
        std::time::Duration::from_secs(u64::MAX / 4)
    } else {
        std::time::Duration::from_secs(secs)
    };
    let mut con = std::io::stdout();
    let mut log = std::io::stderr();
    match client.pump_events(dur, &mut con, &mut log) {
        Ok(_) => ExitCode::SUCCESS,
        Err(e) => fail(CMD, &format!("link lost: {e}")),
    }
}

/// `gl run <board> --kernel K [--dtb D] [--initrd I] --cmdline"..."
///  --link <spec> [--exposure m0|m1|m2] [--timeout SECS]`
/// — handshake, SESSION_OPEN, upload the boot images (FILE_*), then stream
/// console/log until SESSION_CLOSE or timeout (docs/07-gl-link-and-host-tools.md, docs/07-gl-link-and-host-tools.md).
fn cmd_run(args: &[String]) -> ExitCode {
    const CMD: &str = "run";
    // gl.toml supplies defaults; explicit flags win (docs/07-gl-link-and-host-tools.md).
    let toml = gltoml::defaults(arg_value(args, "--config"));
    let json = args.iter().any(|a| a == "--json");
    // `--record DIR`: manifest.yaml + images/ are written after the uploads
    // verify; events.log captures the device's Black Box LOG_EVENT stream.
    let record_dir = arg_value(args, "--record").map(str::to_string);
    let board = match args.first() {
        Some(b) if !b.starts_with("--") => b.clone(),
        _ => match toml.get("board") {
            Some(b) => b.clone(),
            None => return fail(CMD, "run needs a board name: gl run <board>..."),
        },
    };
    let link = arg_value(args, "--link")
        .map(str::to_string)
        .or_else(|| toml.get("link").cloned());
    let Some(link) = link else {
        return fail(
            CMD,
            "run needs --link <tcp:host:port|uart:/dev/ttyX@baud|usb[:path]>",
        );
    };
    let kernel_path = arg_value(args, "--kernel")
        .map(str::to_string)
        .or_else(|| toml.get("kernel").cloned());
    let Some(kernel_path) = kernel_path else {
        return fail(CMD, "run needs --kernel <Image>");
    };
    let cmdline = arg_value(args, "--cmdline")
        .map(str::to_string)
        .or_else(|| toml.get("cmdline").cloned())
        .unwrap_or_default();
    let exposure_s = arg_value(args, "--exposure")
        .map(str::to_string)
        .or_else(|| toml.get("exposure").cloned())
        .unwrap_or_else(|| "m0".to_string());
    let exposure = match exposure_s.to_ascii_lowercase().as_str() {
        "m0" => gl_link::payload::EXP_M0,
        "m1" => gl_link::payload::EXP_M1,
        "m2" => gl_link::payload::EXP_M2,
        other => return fail(CMD, &format!("bad --exposure '{other}' (want m0|m1|m2)")),
    };
    let secs = arg_value(args, "--timeout")
        .and_then(|s| s.parse::<u64>().ok())
        .or_else(|| toml.get("timeout").and_then(|s| s.parse().ok()))
        .unwrap_or(120);

    let kernel = match read_file(&kernel_path, CMD) {
        Ok(b) => b,
        Err(c) => return c,
    };
    let opt_file = |flag: &str, key: &str| -> Result<Option<Vec<u8>>, ExitCode> {
        match arg_value(args, flag)
            .map(str::to_string)
            .or_else(|| toml.get(key).cloned())
        {
            Some(p) => read_file(&p, CMD).map(Some),
            None => Ok(None),
        }
    };
    let dtb = match opt_file("--dtb", "dtb") {
        Ok(b) => b,
        Err(c) => return c,
    };
    let initrd = match opt_file("--initrd", "initrd") {
        Ok(b) => b,
        Err(c) => return c,
    };

    let caps =
        gl_link::payload::CAP_CONSOLE | gl_link::payload::CAP_SESSION | gl_link::payload::CAP_FILE;
    let mut client =
        match link_client::LinkClient::connect(&link, caps, std::time::Duration::from_secs(10)) {
            Ok(c) => c,
            Err(e) => return fail(CMD, &format!("{link}: {e}")),
        };
    if json {
        eprintln!(
            "{{\"event\":\"link_up\",\"mtu\":{},\"window\":{},\"device\":\"{:02x?}\"}}",
            client.link_param.mtu, client.link_param.window, client.hello_ack.device_id
        );
    } else {
        eprintln!(
            "link up: mtu={} window={} device={:02x?}",
            client.link_param.mtu, client.link_param.window, client.hello_ack.device_id
        );
    }

    let p = Palette::stdout();
    let mut out = String::new();
    out.push_str(&ui::banner(&p, &format!("gl run · {board} · {link}")));
    out.push('\n');
    out.push_str(&ui::kv(&p, "kernel", &format!("{} B", kernel.len())));
    if let Some(d) = &dtb {
        out.push_str(&ui::kv(&p, "dtb", &format!("{} B", d.len())));
    }
    if let Some(i) = &initrd {
        out.push_str(&ui::kv(&p, "initrd", &format!("{} B", i.len())));
    }
    out.push_str(&ui::kv(&p, "cmdline", &cmdline));
    println!("{out}");

    let t = std::time::Duration::from_secs(30);
    // UUIDv4 with version/variant bits — the same bytes go on the wire
    // (SESSION_OPEN.session_id → ghostloom,session DTB node) and into any
    // --record manifest, so wire id == recorded id.
    let sid = gl_core::SessionId::from_entropy(link_client::session_id_entropy()).to_bytes();
    let st = match client.open_session(
        &gl_link::payload::SessionOpen {
            session_id: sid,
            exposure,
            // docs/01-architecture.md defaults (examples/session-manifest.yaml)
            on_full: gl_link::payload::ONFULL_SNAPSHOT_ABORT,
            guard_levels: vec![gl_link::payload::GUARD_G0, gl_link::payload::GUARD_G1],
            verify_scope: vec![b"boot".to_vec()],
            cmdline: cmdline.as_bytes().to_vec(),
        },
        t,
    ) {
        Ok(s) => s,
        Err(e) => return fail(CMD, &format!("SESSION_OPEN: {e}")),
    };
    if json {
        eprintln!(
            "{{\"event\":\"session_open\",\"state\":{},\"stage\":{}}}",
            st.state, st.stage
        );
    } else {
        eprintln!(
            "{} session state={} stage={}",
            ui::SYM_OK,
            st.state,
            st.stage
        );
    }

    let mut upload = |id: u32, role: u8, data: &[u8]| -> Result<(), link_client::ClientError> {
        client.upload_file(id, role, data, t)
    };
    let mut uploaded_names: Vec<(&str, &[u8])> = Vec::new();
    if let Err(e) = upload(1, gl_link::payload::ROLE_KERNEL, &kernel) {
        return fail(CMD, &format!("upload kernel: {e}"));
    }
    uploaded_names.push(("kernel", kernel.as_slice()));
    if json {
        eprintln!(
            "{{\"event\":\"upload\",\"name\":\"kernel\",\"bytes\":{}}}",
            kernel.len()
        );
    }
    if let Some(d) = &dtb
        && let Err(e) = upload(2, gl_link::payload::ROLE_DTB, d)
    {
        return fail(CMD, &format!("upload dtb: {e}"));
    }
    if let Some(d) = &dtb {
        uploaded_names.push(("dtb", d.as_slice()));
        if json {
            eprintln!(
                "{{\"event\":\"upload\",\"name\":\"dtb\",\"bytes\":{}}}",
                d.len()
            );
        }
    }
    if let Some(i) = &initrd
        && let Err(e) = upload(3, gl_link::payload::ROLE_INITRD, i)
    {
        return fail(CMD, &format!("upload initrd: {e}"));
    }
    if let Some(i) = &initrd {
        uploaded_names.push(("initrd", i.as_slice()));
        if json {
            eprintln!(
                "{{\"event\":\"upload\",\"name\":\"initrd\",\"bytes\":{}}}",
                i.len()
            );
        }
    }

    // `--record DIR` manifest+images are written by write_recording below.
    if let Some(dir) = &record_dir {
        let manifest =
            session_cmd::manifest_for_run(sid, &board, &exposure_s, &uploaded_names, &cmdline);
        if let Err(e) =
            session_cmd::write_recording(std::path::Path::new(dir), &manifest, &uploaded_names)
        {
            eprintln!("{} record {dir}: {e}", ui::SYM_WARN);
        } else if json {
            eprintln!(
                "{{\"event\":\"record\",\"dir\":\"{}\"}}",
                session_cmd::json_escape(dir)
            );
        } else {
            eprintln!("{} recorded session → {dir}", ui::SYM_OK);
        }
    }

    // Create the package dir up front so events.log can capture the device's
    // Black Box LOG_EVENT stream (docs/02-components.md, docs/07-gl-link-and-host-tools.md).
    let evlog = record_dir.as_ref().and_then(|d| {
        let dir = std::path::Path::new(d);
        std::fs::create_dir_all(dir).ok()?;
        std::fs::File::create(dir.join("events.log")).ok()
    });

    let dur = if secs == 0 {
        std::time::Duration::from_secs(u64::MAX / 4)
    } else {
        std::time::Duration::from_secs(secs)
    };
    let mut con = std::io::stdout();
    let mut stderr = std::io::stderr();
    // LOG_EVENT lines go to stderr AND events.log when recording.
    let mut log = LogTee {
        err: &mut stderr,
        file: evlog,
    };
    // Close right after the uploads: the device hands off to the guest on
    // SESSION_CLOSE (docs/01-architecture.md S8), so the session's job is done — the UART
    // now carries the kernel's raw console, not GL-Link frames.
    if let Err(e) = client.close_session(gl_link::payload::CLOSE_NORMAL, "images staged") {
        return fail(CMD, &format!("SESSION_CLOSE: {e}"));
    }
    if json {
        eprintln!(
            "{{\"event\":\"session_close\",\"reason\":{}}}",
            gl_link::payload::CLOSE_NORMAL
        );
    }
    // Drain the device's SESSION_CLOSE reply + telemetry, then wait for the
    // S8.handoff marker LOG_EVENT — the device's last GL-Link frame before
    // the guest jump. Switching to raw mode on it guarantees no guest byte
    // is fed to the frame decoder (measured: guest prints landing inside
    // the old fixed drain were silently dropped).
    // One pump for the whole post-close window: close reply → telemetry →
    // S8.handoff marker. `close_ends=false` keeps the drain alive past the
    // close reply, and HandoffMarker's stop flag kills the decoder the
    // instant the marker lands — before the device finishes handoff prep,
    // so no guest byte is ever fed to the frame decoder.
    {
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let mut marker = HandoffMarker {
            inner: &mut log,
            tail: [0; 16],
            tail_len: 0,
            stop: std::sync::Arc::clone(&stop),
        };
        let _ = client.pump_events_stop(
            std::time::Duration::from_secs(120),
            &mut con,
            &mut marker,
            Some(&stop),
            false,
        );
    }
    // Bytes that shared the marker's recv chunk bypassed the decoder into
    // rx_raw — they are guest UART already; write them before passthrough.
    {
        use std::io::Write as _;
        let raw = client.take_rx_raw();
        if !raw.is_empty() {
            let _ = con.write_all(&raw);
            let _ = con.flush();
        }
    }
    // Raw passthrough until --timeout: post-handoff bytes are guest UART.
    // stdin forwards too — the kernel's console=ttyAMA0 reads the same UART.
    let link = std::sync::Arc::new(std::sync::Mutex::new(client.into_link()));
    {
        let link = std::sync::Arc::clone(&link);
        std::thread::spawn(move || {
            use std::io::Read as _;
            // Give the device a moment to finish the handoff jump — bytes
            // sent earlier are eaten by the session's final poll, not the
            // guest.
            std::thread::sleep(std::time::Duration::from_millis(300));
            let mut stdin = std::io::stdin();
            let mut b = [0u8; 256];
            loop {
                match stdin.read(&mut b) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let Ok(mut g) = link.lock() else { break };
                        let mut off = 0;
                        while off < n {
                            match g.send(&b[off..n]) {
                                Ok(0) => break,
                                Ok(w) => off += w,
                                Err(gl_link::LinkError::WouldBlock) => {
                                    std::thread::sleep(std::time::Duration::from_millis(2));
                                }
                                Err(_) => break,
                            }
                        }
                    }
                }
            }
        });
    }
    let deadline = std::time::Instant::now() + dur;
    let mut buf = [0u8; 512];
    loop {
        if std::time::Instant::now() >= deadline {
            break;
        }
        let res = link.lock().map(|mut g| g.recv(&mut buf));
        match res {
            Ok(Ok(n)) if n > 0 => {
                use std::io::Write as _;
                if con.write_all(&buf[..n]).is_err() || con.flush().is_err() {
                    break;
                }
            }
            Ok(Ok(_)) => break, // EOF
            Ok(Err(gl_link::LinkError::WouldBlock)) => {
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            _ => break, // lock poisoned / link dead
        }
    }
    ExitCode::SUCCESS
}

/// `gl policy list|show|check` — Policy Packs. Packs live in
/// `policies/` at the repo root; `--dir` overrides for tests/other checkouts.
fn cmd_policy(args: &[String]) -> ExitCode {
    let dir_arg = args
        .iter()
        .position(|a| a == "--dir")
        .and_then(|i| args.get(i + 1))
        .map(std::path::PathBuf::from);
    // --dir consumes its value; rebuild positional list properly.
    let mut pos: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--dir" {
            i += 2;
            continue;
        }
        if !args[i].starts_with("--") {
            pos.push(&args[i]);
        }
        i += 1;
    }
    let dir = dir_arg.unwrap_or_else(|| std::path::PathBuf::from("policies"));
    let packs = policy::list_packs(&dir);
    let sub = pos.first().copied().unwrap_or("list");
    match sub {
        "list" => {
            let p = Palette::stdout();
            if packs.is_empty() {
                println!(
                    "{}",
                    p.dim(&format!("no policy packs in {}", dir.display()))
                );
                return ExitCode::SUCCESS;
            }
            for path in &packs {
                match policy::load_pack(path) {
                    Ok(pack) => println!(
                        "{}  {}  {}",
                        p.accent(&pack.name),
                        p.dim(&format!("v{}", pack.version)),
                        p.dim(&pack.description)
                    ),
                    Err(e) => println!("{}  {}", p.err(&path.display().to_string()), p.dim(&e)),
                }
            }
            ExitCode::SUCCESS
        }
        "show" => {
            let Some(name) = pos.get(1) else {
                return usage();
            };
            let path = resolve_pack(&dir, &packs, name);
            let Some(path) = path else {
                return fail(
                    "policy",
                    &format!("pack '{name}' not found in {}", dir.display()),
                );
            };
            match policy::load_pack(&path) {
                Ok(pack) => {
                    println!("name: {}", pack.name);
                    println!("version: {}", pack.version);
                    println!("description: {}", pack.description);
                    println!(
                        "guard_levels_min: {:?}",
                        pack.guard_levels_min
                            .iter()
                            .map(|g| g.as_str())
                            .collect::<Vec<_>>()
                    );
                    if let Some(m) = pack.ghost_exposure_max {
                        println!("ghost_exposure_max: {}", m.as_str());
                    }
                    for (k, v) in &pack.capabilities {
                        println!("capability: {k} = {v}");
                    }
                    for m in &pack.forbid_install_modes {
                        println!("forbid_install_mode: {m}");
                    }
                    if pack.forbid_headless {
                        println!("forbid_headless: true");
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => fail("policy", &e),
            }
        }
        "check" => {
            let Some(profile_path) = pos.get(1) else {
                return usage();
            };
            let prof = match load(profile_path) {
                Ok(p) => p,
                Err(e) => return fail("policy", &format!("{profile_path}: {e}")),
            };
            let selected: Vec<std::path::PathBuf> = if pos.len() > 2 {
                pos[2..]
                    .iter()
                    .filter_map(|n| resolve_pack(&dir, &packs, n))
                    .collect()
            } else {
                packs.clone()
            };
            if selected.is_empty() {
                return fail("policy", "no packs to check against");
            }
            let p = Palette::stdout();
            let mut all_ok = true;
            for path in &selected {
                let pack = match policy::load_pack(path) {
                    Ok(pk) => pk,
                    Err(e) => {
                        all_ok = false;
                        println!(
                            "{} {}: {}",
                            p.err("pack"),
                            p.dim(&path.display().to_string()),
                            e
                        );
                        continue;
                    }
                };
                let results = policy::check(&prof, &pack);
                let fails = results.iter().filter(|r| !r.ok).count();
                println!(
                    "{} {} — {} rule(s), {} failed",
                    if fails == 0 {
                        p.ok("PASS")
                    } else {
                        p.err("FAIL")
                    },
                    p.accent(&pack.name),
                    results.len(),
                    fails
                );
                for r in &results {
                    let mark = if r.ok { p.ok("ok") } else { p.err("XX") };
                    println!("    {} {} — {}", mark, p.dim(&r.rule), r.detail);
                }
                if fails > 0 {
                    all_ok = false;
                }
            }
            if all_ok {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        _ => usage(),
    }
}

fn resolve_pack(
    dir: &std::path::Path,
    packs: &[std::path::PathBuf],
    name: &str,
) -> Option<std::path::PathBuf> {
    use std::path::PathBuf;
    // Accept a bare pack name (matched against file stem or pack `name`)
    // or an explicit path.
    let direct = PathBuf::from(name);
    if direct.is_file() {
        return Some(direct);
    }
    for path in packs {
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        if stem == name {
            return Some(path.clone());
        }
        if let Ok(pack) = policy::load_pack(path)
            && pack.name == name
        {
            return Some(path.clone());
        }
    }
    let _ = dir;
    None
}

/// `gl companion <session-dir> [--watch SECS]` — local companion view of a
/// `.ghost` session. `--watch N` re-renders every N seconds until
/// interrupted; default is a single snapshot.
fn cmd_companion(args: &[String]) -> ExitCode {
    let mut watch: Option<u64> = None;
    let mut target: Option<&str> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--watch" => {
                watch = args.get(i + 1).and_then(|s| s.parse().ok());
                i += 2;
            }
            s if !s.starts_with("--") && target.is_none() => {
                target = Some(s);
                i += 1;
            }
            _ => i += 1,
        }
    }
    let Some(t) = target else { return usage() };
    let dir = session_cmd::session_dir(t);
    if !dir.is_dir() {
        return fail(
            "companion",
            &format!("not a session dir: {}", dir.display()),
        );
    }
    loop {
        let view = companion::snapshot(&dir);
        print!("{}", companion::render(&view));
        match watch {
            Some(secs) => {
                std::thread::sleep(std::time::Duration::from_secs(secs.max(1)));
            }
            None => break,
        }
    }
    ExitCode::SUCCESS
}

/// `gl gdb <host:port> <cmd>` — one-shot gdb-remote (RSP) commands.
/// Works against QEMU `-s`/`-gdb tcp::1234` and any conforming stub.
fn cmd_gdb(args: &[String]) -> ExitCode {
    use std::net::TcpStream;
    use std::time::Duration;
    let (Some(addr), Some(sub)) = (args.first(), args.get(1)) else {
        return usage();
    };
    let mut stream = match TcpStream::connect(addr) {
        Ok(s) => s,
        Err(e) => return fail("gdb", &format!("connect {addr}: {e}")),
    };
    let t = Duration::from_secs(5);
    gdb::negotiate(&mut stream, t);
    let hex_addr = |s: Option<&String>| -> Result<u64, String> {
        let s = s.ok_or("missing address")?;
        u64::from_str_radix(s.trim_start_matches("0x"), 16).map_err(|e| e.to_string())
    };
    let result: Result<String, String> = (|| match sub.as_str() {
        "read" => {
            let a = hex_addr(args.get(2))?;
            let len = usize::from_str_radix(
                args.get(3)
                    .map(|s| s.as_str())
                    .unwrap_or("10")
                    .trim_start_matches("0x"),
                16,
            )
            .map_err(|e| e.to_string())?;
            let mem = gdb::read_mem(&mut stream, a, len, t)?;
            Ok(format!("{a:#x}: {}", gdb::tohex(&mem)))
        }
        "write" => {
            let a = hex_addr(args.get(2))?;
            let data = gdb::unhex(args.get(3).map(|s| s.as_str()).unwrap_or(""))?;
            let resp = gdb::roundtrip(
                &mut stream,
                &format!("M{a:x},{:x}:{}", data.len(), gdb::tohex(&data)),
                t,
            )?;
            Ok(format!("write {a:#x} {}B → {resp}", data.len()))
        }
        "regs" => {
            let resp = gdb::roundtrip(&mut stream, "g", t)?;
            if resp.starts_with('E') {
                Err(format!("stub error {resp}"))
            } else {
                Ok(format!("regs: {}", &resp[..resp.len().min(128)]))
            }
        }
        "step" => gdb::roundtrip(&mut stream, "s", t),
        "cont" => gdb::roundtrip(&mut stream, "c", t),
        "break" => {
            let a = hex_addr(args.get(2))?;
            gdb::roundtrip(&mut stream, &format!("Z0,{a:x},4"), t)
        }
        "status" => gdb::roundtrip(&mut stream, "?", t),
        other => Err(format!("unknown gdb subcommand '{other}'")),
    })();
    match result {
        Ok(out) => {
            println!("{out}");
            ExitCode::SUCCESS
        }
        Err(e) => fail("gdb", &e),
    }
}

/// `gl wear` — flash wear estimator. Defaults model an 8 GiB
/// partition / 4 MiB erase / 3000 P/E / WA 4 — all UNVERIFIED until
/// datasheets land; every flag overrides one input.
fn cmd_wear(args: &[String]) -> ExitCode {
    let mut i = wear::WearInput {
        partition_bytes: 8 << 30,
        erase_block: 4 << 20,
        pe_cycles: 3000,
        wa: 4.0,
        bytes_per_day: 0,
    };
    let mut j = 0;
    while j < args.len() {
        let val = |k: usize| args.get(k).and_then(|s| s.parse::<f64>().ok());
        match args[j].as_str() {
            "--partition" => {
                i.partition_bytes = (val(j + 1).unwrap_or(8.0) * (1u64 << 30) as f64) as u64
            }
            "--erase" => i.erase_block = (val(j + 1).unwrap_or(4.0) * (1u64 << 20) as f64) as u64,
            "--pe" => i.pe_cycles = val(j + 1).unwrap_or(3000.0) as u32,
            "--wa" => i.wa = val(j + 1).unwrap_or(4.0),
            "--rate" => i.bytes_per_day = (val(j + 1).unwrap_or(0.0) * (1u64 << 20) as f64) as u64,
            _ => {}
        }
        j += 1;
    }
    println!(
        "wear model: partition={}MiB erase={}KiB pe={} wa={} (UNVERIFIED params)",
        i.partition_bytes >> 20,
        i.erase_block >> 10,
        i.pe_cycles,
        i.wa
    );
    for (name, mib) in wear::SCENARIOS {
        let mut inp = i.clone();
        inp.bytes_per_day = *mib;
        let e = wear::estimate(&inp);
        let days = if e.days_to_wear.is_infinite() {
            "∞".to_string()
        } else {
            format!(
                "{:.0} days ({:.1} years)",
                e.days_to_wear,
                e.days_to_wear / 365.25
            )
        };
        println!("  {name:<24} {:>6} MiB/day flash → {}", mib >> 20, days);
    }
    ExitCode::SUCCESS
}
