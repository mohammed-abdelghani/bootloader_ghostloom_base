//! `xtask conformance --device <name>` (ADR-0025, docs/14 §4): the generic
//! C-01…C-11 suite every device must pass — QEMU boards and `gl-simdev`
//! software devices alike. `boards/<name>/tests/conformance.yaml` lists
//! documented skips; capability gaps produce automatic SKIP reasons, never
//! silent passes. Exit 1 on any FAIL.

use std::net::TcpStream;
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

use gl_profile::value::Value;

use crate::sim::{self, PayloadFmt, SimSpec};
use crate::{BANNER, arg_value, board_arg, cmd_build, device_target};

/// One conformance row.
struct Check {
    id: &'static str,
    title: &'static str,
}

const CHECKS: &[Check] = &[
    Check {
        id: "C-01",
        title: "console prints the boot banner (R0)",
    },
    Check {
        id: "C-02",
        title: "memory map consistent with profile (R1)",
    },
    Check {
        id: "C-03",
        title: "partition read + checksum, no writes (R3)",
    },
    Check {
        id: "C-04",
        title: "GL-Link file transfer + sha256 verify (R4)",
    },
    Check {
        id: "C-05",
        title: "guest kernel boots to earlycon + initramfs (R5)",
    },
    Check {
        id: "C-06",
        title: "G1 storage contract disabled in guest (R6)",
    },
    Check {
        id: "C-07",
        title: "Post Verify CLEAN after a normal session",
    },
    Check {
        id: "C-08",
        title: "negative: deliberate write → TAMPERED",
    },
    Check {
        id: "C-09",
        title: "layer-full follows on_full policy",
    },
    Check {
        id: "C-10",
        title: "dram_retention claim: Black Box survives reset",
    },
    Check {
        id: "C-11",
        title: "panic → Black Box + safe stop",
    },
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    Pass,
    Fail,
    Skip,
}

struct Row {
    id: &'static str,
    title: &'static str,
    verdict: Verdict,
    detail: String,
}

/// Documented skips from `boards/<name>/tests/conformance.yaml`:
/// `skips: [{id: C-05, reason: "..."}, ...]`.
fn load_skips(board: &str) -> Result<Vec<(String, String)>, String> {
    let path = format!("boards/{board}/tests/conformance.yaml");
    let p = Path::new(&path);
    if !p.exists() {
        return Ok(Vec::new());
    }
    let src = std::fs::read_to_string(p).map_err(|e| format!("read {path}: {e}"))?;
    let parsed = gl_profile::yaml::parse(&src).map_err(|e| format!("parse {path}: {e}"))?;
    let root = parsed
        .root
        .as_map()
        .ok_or_else(|| format!("{path}: root is not a map"))?;
    let mut out = Vec::new();
    for (k, v) in root {
        if k != "skips" {
            continue;
        }
        let Some(seq) = v.as_seq() else {
            return Err(format!("{path}: 'skips' is not a list"));
        };
        for item in seq {
            let Some(m) = item.as_map() else {
                return Err(format!("{path}: skip entry is not a map"));
            };
            let get = |key: &str| -> Option<String> {
                m.iter().find(|(k, _)| k == key).and_then(|(_, v)| {
                    if let Value::Str(s) = v {
                        Some(s.clone())
                    } else {
                        None
                    }
                })
            };
            let (Some(id), reason) = (get("id"), get("reason")) else {
                return Err(format!("{path}: skip entry needs id + reason"));
            };
            out.push((id, reason.unwrap_or_default()));
        }
    }
    Ok(out)
}

/// Capability-driven automatic skip reasons (docs/14 §4: report
/// pass/fail/skipped-capability-missing — never guess).
fn auto_skip(id: &str, profile: &gl_profile::Profile, spec: Option<&SimSpec>) -> Option<String> {
    let has_console = profile.console.primary.kind != "none";
    match id {
        "C-01" => match spec.map(|s| s.kind.as_str()) {
            Some("software") => Some("software sim has no firmware console".into()),
            _ if !has_console => Some("device declares no console (type: none)".into()),
            _ => None,
        },
        "C-03" | "C-06" => {
            if profile.storage.is_empty() {
                Some("no storage declared in profile".into())
            } else {
                Some("block-device conformance harness not implemented (phase 3)".into())
            }
        }
        "C-05" => Some("needs a bootable guest image — covered by docs/14 §6 e2e suites".into()),
        "C-07" | "C-08" => Some("requires a guard-armed session (--exposure) harness".into()),
        "C-09" => {
            if profile.ghost.exposure == gl_profile::Exposure::M0 {
                Some("ghost exposure M0 — no materialized layer to fill".into())
            } else {
                Some("layer-full fault injection not implemented".into())
            }
        }
        "C-10" => {
            if profile.capabilities.dram_retention {
                Some("retention test needs reset injection — phase 3".into())
            } else {
                Some("device does not claim dram_retention".into())
            }
        }
        "C-11" => Some("panic injection harness not implemented".into()),
        _ => None,
    }
}

/// QEMU command for capture runs (banner watch): spec-driven args, serial
/// on stdio via -nographic.
fn qemu_capture_command(spec: &SimSpec, board: &str, payload: &str) -> Command {
    let mut q = Command::new(&spec.qemu_binary);
    q.args([
        "-M".to_string(),
        spec.machine.clone(),
        "-cpu".to_string(),
        spec.cpu.clone(),
        "-m".to_string(),
        spec.memory.clone(),
        "-smp".to_string(),
        spec.smp.clone(),
        "-nographic".to_string(),
    ]);
    q.args(spec.extra_args.iter().cloned());
    match spec.payload {
        PayloadFmt::Elf => {
            q.arg("-kernel").arg(payload);
        }
        PayloadFmt::Bin => {
            let load = crate::entry_load_addr(board).unwrap_or(0);
            q.arg("-device")
                .arg(format!("loader,file={payload},addr={load:#x}"));
        }
    }
    if let (Some(dtb_addr), true) = (spec.staged_dtb_addr, spec.dumpdtb) {
        let _ = crate::machine_dtb(spec, board);
        q.arg("-device")
            .arg(format!("loader,file=target/{board}.dtb,addr={dtb_addr:#x}"));
    }
    q
}

/// Spawn the device's link endpoint for C-04 and return the child (QEMU
/// only — software devices run their own gl-simdev listener).
fn spawn_link_endpoint(
    board: &str,
    spec: Option<&SimSpec>,
    port: u16,
) -> Result<Option<std::process::Child>, String> {
    let Some(spec) = spec else {
        return Err(format!("{board}: no sim-device.yaml"));
    };
    if spec.kind != "qemu" {
        return Ok(None);
    }
    let target = device_target(board)?;
    let payload = format!("target/{target}/release/payload");
    // -display none + -monitor none + -serial tcp:… — the same shape
    // cmd_qemu uses for `--link <port>` (serial is NOT stdio here).
    let mut q = Command::new(&spec.qemu_binary);
    q.args([
        "-M".to_string(),
        spec.machine.clone(),
        "-cpu".to_string(),
        spec.cpu.clone(),
        "-m".to_string(),
        spec.memory.clone(),
        "-smp".to_string(),
        spec.smp.clone(),
        "-display".to_string(),
        "none".to_string(),
        "-monitor".to_string(),
        "none".to_string(),
    ]);
    q.args(spec.extra_args.iter().cloned());
    match spec.payload {
        PayloadFmt::Elf => {
            q.arg("-kernel").arg(&payload);
        }
        PayloadFmt::Bin => {
            let load = crate::entry_load_addr(board).unwrap_or(0);
            q.arg("-device")
                .arg(format!("loader,file={payload},addr={load:#x}"));
        }
    }
    if let (Some(dtb_addr), true) = (spec.staged_dtb_addr, spec.dumpdtb) {
        let _ = crate::machine_dtb(spec, board);
        q.arg("-device")
            .arg(format!("loader,file=target/{board}.dtb,addr={dtb_addr:#x}"));
    }
    q.arg("-serial")
        .arg(format!("tcp:127.0.0.1:{port},server,nowait"));
    q.stdout(Stdio::null()).stderr(Stdio::null());
    let child = q
        .spawn()
        .map_err(|e| format!("spawn {}: {e}", spec.qemu_binary))?;
    Ok(Some(child))
}

/// Wait until the link endpoint accepts TCP (QEMU binds at startup;
/// gl-simdev binds before printing its banner).
fn wait_port(addr: &str, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if TcpStream::connect(addr).is_ok() {
            // The probe connection consumes one accept on gl-simdev — that
            // is harmless (it becomes a session that closes immediately),
            // but for `sessions: 1` devices it would burn the only slot.
            // Drop it quickly; DeviceSession tolerates an instant close.
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

/// `gl run` with tiny dummy images — exercises handshake + FILE_* +
/// sha256 + SESSION_CLOSE, the C-04 contract. Images need not be bootable.
fn gl_run(board: &str, link: &str) -> Result<(), String> {
    let dir = "target/conformance";
    std::fs::create_dir_all(dir).map_err(|e| format!("mkdir {dir}: {e}"))?;
    let kernel = format!("{dir}/kernel.bin");
    let dtb = format!("{dir}/dtb.bin");
    let initrd = format!("{dir}/initrd.bin");
    for f in [&kernel, &dtb, &initrd] {
        if !Path::new(f).exists() {
            std::fs::write(f, b"gl-conformance").map_err(|e| format!("write {f}: {e}"))?;
        }
    }
    let status = Command::new("cargo")
        .args([
            "run",
            "-q",
            "-p",
            "gl-cli",
            "--bin",
            "gl",
            "--",
            "run",
            board,
            "--kernel",
            &kernel,
            "--dtb",
            &dtb,
            "--initrd",
            &initrd,
            "--cmdline",
            "conformance=1",
            "--link",
            link,
            "--timeout",
            "60",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .status()
        .map_err(|e| format!("spawn gl run: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("gl run exited {status}"))
    }
}

/// C-01 for QEMU devices: boot the payload and watch for the banner.
fn c01_qemu(spec: &SimSpec, board: &str) -> Result<(), String> {
    crate::cmd_build(&["--board".into(), board.into()])
        .eq(&ExitCode::SUCCESS)
        .then_some(())
        .ok_or_else(|| "payload build failed".to_string())?;
    let target = device_target(board)?;
    let payload = format!("target/{target}/release/payload");
    let mut q = qemu_capture_command(spec, board, &payload);
    q.stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = q
        .spawn()
        .map_err(|e| format!("spawn {}: {e}", spec.qemu_binary))?;
    let stdout = child.stdout.take().ok_or("qemu stdout unavailable")?;
    let out = std::sync::Arc::new(std::sync::Mutex::new(Vec::<u8>::new()));
    let sink = std::sync::Arc::clone(&out);
    let reader = std::thread::spawn(move || {
        use std::io::Read as _;
        let mut r = stdout;
        let mut buf = [0u8; 512];
        loop {
            match r.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if let Ok(mut g) = sink.lock() {
                        g.extend_from_slice(&buf[..n]);
                    }
                }
            }
        }
    });
    let deadline = Instant::now() + Duration::from_secs(30);
    let found = loop {
        if Instant::now() > deadline {
            break false;
        }
        let hit = out
            .lock()
            .map(|g| g.windows(BANNER.len()).any(|w| w == BANNER.as_bytes()))
            .unwrap_or(false);
        if hit || child.try_wait().map(|s| s.is_some()).unwrap_or(true) {
            break hit;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let _ = child.kill();
    let _ = child.wait();
    let _ = reader.join();
    if found {
        Ok(())
    } else {
        Err("banner not observed within 30s".to_string())
    }
}

/// C-02: every image_addrs slot must sit inside a declared RAM region —
/// the profile's own memory map consistency (docs/04 §4, PT-3).
fn c02(profile: &gl_profile::Profile) -> Result<(), String> {
    if profile.memory.ram.is_empty() {
        return Err("profile declares no RAM regions".to_string());
    }
    let ia = profile.memory.image_addrs;
    for (name, addr) in [
        ("kernel", ia.kernel),
        ("dtb", ia.dtb),
        ("initrd", ia.initrd),
    ] {
        let inside = profile
            .memory
            .ram
            .iter()
            .any(|r| addr >= r.base && addr < r.base.saturating_add(r.size));
        if !inside {
            return Err(format!(
                "image_addrs.{name} 0x{addr:x} outside all RAM regions"
            ));
        }
    }
    Ok(())
}

/// Run the whole suite for one device.
pub fn run_device(board: &str) -> ExitCode {
    let profile = match gl_profile::Profile::from_yaml_file(&format!("boards/{board}/profile.yaml"))
    {
        Ok(p) => p,
        Err(e) => {
            eprintln!("conformance {board}: load profile: {e}");
            return ExitCode::FAILURE;
        }
    };
    let spec = match sim::load(board) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("conformance {board}: sim-device.yaml: {e}");
            return ExitCode::FAILURE;
        }
    };
    let skips = match load_skips(board) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("conformance {board}: {e}");
            return ExitCode::FAILURE;
        }
    };

    let mut rows: Vec<Row> = Vec::new();
    let mut qemu_child: Option<std::process::Child> = None;
    let mut sim_child: Option<std::process::Child> = None;
    let mut link_port: u16 = 4790;

    for check in CHECKS {
        // Documented skip wins over everything.
        if let Some((_, reason)) = skips.iter().find(|(id, _)| id == check.id) {
            rows.push(Row {
                id: check.id,
                title: check.title,
                verdict: Verdict::Skip,
                detail: format!("documented: {reason}"),
            });
            continue;
        }
        if let Some(reason) = auto_skip(check.id, &profile, spec.as_ref()) {
            rows.push(Row {
                id: check.id,
                title: check.title,
                verdict: Verdict::Skip,
                detail: reason,
            });
            continue;
        }
        let result = match check.id {
            "C-01" => match spec.as_ref() {
                Some(s) if s.kind == "qemu" => c01_qemu(s, board),
                _ => Err("no console runner for this device kind".into()),
            },
            "C-02" => c02(&profile),
            "C-04" => {
                // Ensure the device endpoint is up, then run `gl run`.
                let link = match spec.as_ref().map(|s| s.kind.as_str()) {
                    Some("qemu") => {
                        // Build first so the payload exists.
                        if cmd_build(&["--board".into(), board.into()]) != ExitCode::SUCCESS {
                            rows.push(Row {
                                id: check.id,
                                title: check.title,
                                verdict: Verdict::Fail,
                                detail: "payload build failed".into(),
                            });
                            continue;
                        }
                        match spawn_link_endpoint(board, spec.as_ref(), link_port) {
                            Ok(c) => {
                                qemu_child = c;
                                let l = format!("tcp:127.0.0.1:{link_port}");
                                link_port += 1;
                                l
                            }
                            Err(e) => {
                                rows.push(Row {
                                    id: check.id,
                                    title: check.title,
                                    verdict: Verdict::Fail,
                                    detail: e,
                                });
                                continue;
                            }
                        }
                    }
                    Some("software") => {
                        // gl-simdev binary must exist; spawn it on its
                        // spec listen address.
                        if Command::new("cargo")
                            .args(["build", "-q", "-p", "gl-simdev"])
                            .status()
                            .map(|s| !s.success())
                            .unwrap_or(true)
                        {
                            rows.push(Row {
                                id: check.id,
                                title: check.title,
                                verdict: Verdict::Fail,
                                detail: "build gl-simdev failed".into(),
                            });
                            continue;
                        }
                        let listen =
                            spec_listen(board).unwrap_or_else(|| "127.0.0.1:4747".to_string());
                        match Command::new("target/debug/gl-simdev")
                            .args(["--device", board])
                            .stdout(Stdio::null())
                            .stderr(Stdio::null())
                            .spawn()
                        {
                            Ok(c) => {
                                sim_child = Some(c);
                                format!("tcp:{listen}")
                            }
                            Err(e) => {
                                rows.push(Row {
                                    id: check.id,
                                    title: check.title,
                                    verdict: Verdict::Fail,
                                    detail: format!("spawn gl-simdev: {e}"),
                                });
                                continue;
                            }
                        }
                    }
                    _ => {
                        rows.push(Row {
                            id: check.id,
                            title: check.title,
                            verdict: Verdict::Skip,
                            detail: "no runnable simulator".into(),
                        });
                        continue;
                    }
                };
                let addr = link.strip_prefix("tcp:").unwrap_or(&link);
                if !wait_port(addr, Duration::from_secs(90)) {
                    rows.push(Row {
                        id: check.id,
                        title: check.title,
                        verdict: Verdict::Fail,
                        detail: format!("link endpoint never listened on {addr}"),
                    });
                    continue;
                }
                gl_run(board, &link)
            }
            _ => unreachable!("auto_skip covers every remaining id"),
        };
        rows.push(Row {
            id: check.id,
            title: check.title,
            verdict: match &result {
                Ok(()) => Verdict::Pass,
                Err(_) => Verdict::Fail,
            },
            detail: result.err().unwrap_or_default(),
        });
    }

    // Teardown spawned endpoints.
    if let Some(mut c) = qemu_child.take() {
        let _ = c.kill();
        let _ = c.wait();
    }
    if let Some(mut c) = sim_child.take() {
        let _ = c.kill();
        let _ = c.wait();
    }

    let mut fails = 0;
    println!("conformance {board} — {} checks", CHECKS.len());
    for row in &rows {
        let mark = match row.verdict {
            Verdict::Pass => "PASS",
            Verdict::Fail => {
                fails += 1;
                "FAIL"
            }
            Verdict::Skip => "SKIP",
        };
        println!("  {mark} {:<5} {}", row.id, row.title);
        if !row.detail.is_empty() {
            println!("        {}", row.detail);
        }
    }
    if fails > 0 {
        eprintln!("conformance {board}: {fails} FAIL");
        ExitCode::FAILURE
    } else {
        println!("conformance {board}: OK");
        ExitCode::SUCCESS
    }
}

/// Listen address from sim-device.yaml for software devices.
fn spec_listen(board: &str) -> Option<String> {
    let path = format!("boards/{board}/sim-device.yaml");
    let src = std::fs::read_to_string(path).ok()?;
    let parsed = gl_profile::yaml::parse(&src).ok()?;
    let root = parsed.root.as_map()?;
    root.iter().find(|(k, _)| k == "listen").and_then(|(_, v)| {
        if let Value::Str(s) = v {
            Some(s.clone())
        } else {
            None
        }
    })
}

/// `xtask conformance [--device|--board <name>]` — one device, or every
/// `boards/*/profile.yaml` when no device is named.
pub fn run(args: &[String]) -> ExitCode {
    let board = arg_value(args, "--device")
        .or_else(|| arg_value(args, "--board"))
        .map(str::to_string)
        .or_else(|| board_arg(args).ok());
    match board {
        Some(b) => run_device(&b),
        None => {
            // All devices: every boards/<name>/profile.yaml.
            let mut names: Vec<String> = std::fs::read_dir("boards")
                .map(|d| {
                    d.filter_map(|e| e.ok())
                        .map(|e| e.file_name().to_string_lossy().into_owned())
                        .filter(|n| {
                            n != "_template"
                                && Path::new(&format!("boards/{n}/profile.yaml")).exists()
                        })
                        .collect()
                })
                .unwrap_or_default();
            names.sort();
            if names.is_empty() {
                eprintln!("conformance: no boards found");
                return ExitCode::FAILURE;
            }
            let mut failed = false;
            for name in names {
                if run_device(&name) != ExitCode::SUCCESS {
                    failed = true;
                }
            }
            if failed {
                ExitCode::FAILURE
            } else {
                ExitCode::SUCCESS
            }
        }
    }
}
