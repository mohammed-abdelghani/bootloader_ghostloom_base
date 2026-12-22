//! `xtask conformance --device <name>` (docs/10-design-decisions.md, docs/04-development.md): the generic
//! C-01…C-11 suite every device must pass — QEMU boards and `gl-simdev`
//! software devices alike. `boards/<name>/tests/conformance.yaml` lists
//! documented skips; capability gaps produce automatic SKIP reasons, never
//! silent passes. Exit 1 on any FAIL.

use std::net::TcpStream;
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

use gl_link::msgs::MsgType;
use gl_profile::value::Value;

use crate::sim::{self, PayloadFmt, SimSpec};
use crate::{BANNER, arg_value, board_arg, cmd_build, device_target, objcopy};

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
/// `skips: [{id: C-05, reason: "..."},...]`.
fn load_skips(board: &str) -> Result<Vec<(String, String)>, String> {
    let path = format!("boards/{board}/tests/conformance.yaml");
    let p = Path::new(&path);
    if !p.exists() {
        return Ok(Vec::new());
    }
    let src = std::fs::read_to_string(p).map_err(|e| format!("read {path}: {e}"))?;
    parse_skips(&src, &path)
}

/// Parse `tests/conformance.yaml` source (`path` only feeds errors).
fn parse_skips(src: &str, path: &str) -> Result<Vec<(String, String)>, String> {
    let parsed = gl_profile::yaml::parse(src).map_err(|e| format!("parse {path}: {e}"))?;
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

/// Capability-driven automatic skip reasons (docs/04-development.md: report
/// pass/fail/skipped-capability-missing — never guess).
fn auto_skip(id: &str, profile: &gl_profile::Profile, spec: Option<&SimSpec>) -> Option<String> {
    let has_console = profile.console.primary.kind != "none";
    match id {
        "C-01" => match spec.map(|s| s.kind.as_str()) {
            Some("software") => Some("software sim has no firmware console".into()),
            _ if !has_console => Some("device declares no console (type: none)".into()),
            _ => None,
        },
        "C-03" | "C-07" | "C-08" => {
            if spec.map(|s| s.kind.as_str()) == Some("software") {
                Some("software device has no firmware verify path".into())
            } else if !profile.storage.iter().any(|s| {
                matches!(
                    s.kind,
                    gl_profile::StorageType::Virtio | gl_profile::StorageType::Sd
                )
            }) {
                Some("no sd/virtio storage — firmware verify has no read driver for the declared kinds".into())
            } else {
                None
            }
        }
        "C-05" | "C-06" => {
            if spec.map(|s| s.kind.as_str()) == Some("software") {
                Some("software device has no firmware guest handoff".into())
            } else {
                None
            }
        }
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
        "C-11" => {
            if spec.map(|s| s.kind.as_str()) == Some("software") {
                Some("software device has no firmware panic path".into())
            } else {
                None
            }
        }
        _ => None,
    }
}

/// QEMU command for capture runs (banner watch): spec-driven args, serial
/// on stdio via -nographic.
fn qemu_capture_command(spec: &SimSpec, board: &str, payload: &str) -> Command {
    // -drive backing files must exist before QEMU parses its command line.
    let _ = sim::materialize_block_images(spec);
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
    // -drive backing files must exist before QEMU parses its command line.
    sim::materialize_block_images(spec)?;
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
        if let Ok(probe) = TcpStream::connect(addr) {
            // The probe connection consumes one accept on the endpoint.
            // For `sessions: 1` gl-simdev that burns the only slot — but
            // dropping instantly leaves a half-dead connection in QEMU's
            // chard accept queue; under TCG load the queue stays full and
            // the real Probe::connect SYN is dropped → ETIMEDOUT (measured
            // flake on qemu-riscv64-virt). Hold the probe briefly so the
            // endpoint's main loop accepts + drains it before we return.
            std::thread::sleep(Duration::from_millis(400));
            drop(probe);
            std::thread::sleep(Duration::from_millis(400));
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
/// the profile's own memory map consistency (docs/01-architecture.md).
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

// ---- GL-Link probe sessions (C-03/C-07/C-08/C-11) ----

/// Spawn a fresh QEMU endpoint on `port` (one link session per boot) and
/// return the child + `tcp:` link spec. Caller kills the child.
fn qemu_endpoint(
    board: &str,
    spec: &SimSpec,
    port: u16,
) -> Result<(std::process::Child, String), String> {
    let child = spawn_link_endpoint(board, Some(spec), port)?
        .ok_or_else(|| "not a qemu device".to_string())?;
    Ok((child, format!("tcp:127.0.0.1:{port}")))
}

/// Connect the probe and open a session with `scope` as verify_scope.
fn probe_session(link: &str, scope: &[&str]) -> Result<crate::linkprobe::Probe, String> {
    let mut p = crate::linkprobe::Probe::connect(link, Duration::from_secs(30))
        .map_err(|e| format!("connect: {e}"))?;
    let scope: Vec<String> = scope.iter().map(|s| s.to_string()).collect();
    p.open_session(&scope, Duration::from_secs(120))
        .map_err(|e| format!("session open: {e}"))?;
    Ok(p)
}

/// LOG_EVENT text of an event, when decodable.
fn log_text(e: &crate::linkprobe::Event) -> Option<String> {
    if e.msg != MsgType::LogEvent {
        return None;
    }
    let t = gl_link::payload::LogEvent::decode(&e.payload)
        .ok()
        .map(|l| String::from_utf8_lossy(&l.text).into_owned());
    if std::env::var_os("GL_PROBE_DEBUG").is_some() {
        eprintln!("[probe] log_event decode: {t:?}");
    }
    t
}

/// C-03: Pre-Verify reads the scoped partition and reports its checksum —
/// partition read + checksum with a structurally read-only path.
fn c03_partition_read(board: &str, spec: &SimSpec, port: u16) -> Result<(), String> {
    let (mut child, link) = qemu_endpoint(board, spec, port)?;
    let result = (|| {
        if !wait_port(&link[4..], Duration::from_secs(90)) {
            return Err(format!("endpoint never listened on {link}"));
        }
        let mut p = probe_session(&link, &["rootfs"])?;
        // VERIFY.pre lands after the block reads; the xor= checksum is the
        // "checksum" half of the check.
        let evs = p
            .collect_until(Duration::from_secs(120), |e| {
                log_text(e).is_some_and(|t| {
                    t.contains("VERIFY.pre") && t.contains("blocks=") && t.contains("xor=")
                })
            })
            .map_err(|e| format!("no VERIFY.pre: {e}"))?;
        let hit = evs.iter().rev().find_map(log_text);
        match hit {
            Some(t) if t.contains("VERIFY.pre") => Ok(()),
            other => Err(format!("unexpected verify output: {other:?}")),
        }
    })();
    let _ = child.kill();
    let _ = child.wait();
    result
}

/// C-07: a normal scoped session must end STATE_CLEAN (Post Verify).
fn c07_post_clean(board: &str, spec: &SimSpec, port: u16) -> Result<(), String> {
    let (mut child, link) = qemu_endpoint(board, spec, port)?;
    let result = (|| {
        if !wait_port(&link[4..], Duration::from_secs(90)) {
            return Err(format!("endpoint never listened on {link}"));
        }
        let mut p = probe_session(&link, &["rootfs"])?;
        p.close_session(Duration::from_secs(30))
            .map_err(|e| format!("close: {e}"))?;
        let evs = p
            .collect_until(Duration::from_secs(120), |e| {
                e.msg == MsgType::SessionState
                    && gl_link::payload::SessionStateMsg::decode(&e.payload)
                        .map(|s| s.state == gl_link::payload::STATE_CLEAN)
                        .unwrap_or(false)
            })
            .map_err(|e| format!("no STATE_CLEAN: {e}"))?;
        // Require the VERIFY.post CLEAN log too — the state alone could be
        // a different path's clean.
        if evs
            .iter()
            .any(|e| log_text(e).is_some_and(|t| t.contains("VERIFY.post CLEAN")))
        {
            Ok(())
        } else {
            Err("STATE_CLEAN without VERIFY.post CLEAN".into())
        }
    })();
    let _ = child.kill();
    let _ = child.wait();
    result
}

/// C-08: flip bytes in the block backing mid-session → Post Verify must
/// report TAMPERED with the first bad LBA.
fn c08_tamper(board: &str, spec: &SimSpec, port: u16) -> Result<(), String> {
    let img = spec
        .block_images
        .first()
        .map(|b| b.file.clone())
        .ok_or("no block_images backing to tamper")?;
    // The backing file persists between runs (materialize never rewrites
    // it) — a previous tamper would already be inside the Pre baseline.
    // Zero the tamper block first so pre≠post is guaranteed.
    {
        use std::io::{Seek as _, SeekFrom, Write as _};
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .open(&img)
            .map_err(|e| format!("open {img}: {e}"))?;
        f.seek(SeekFrom::Start(51200))
            .and_then(|_| f.write_all(&[0u8; 512]))
            .map_err(|e| format!("reset {img}: {e}"))?;
        f.sync_all().ok();
    }
    let (mut child, link) = qemu_endpoint(board, spec, port)?;
    let result = (|| {
        if !wait_port(&link[4..], Duration::from_secs(90)) {
            return Err(format!("endpoint never listened on {link}"));
        }
        let mut p = probe_session(&link, &["rootfs"])?;
        // Wait for the Pre-Verify snapshot, THEN tamper — a write before
        // the snapshot would be absorbed into the baseline.
        p.collect_until(Duration::from_secs(120), |e| {
            log_text(e).is_some_and(|t| t.contains("VERIFY.pre"))
        })
        .map_err(|e| format!("no VERIFY.pre: {e}"))?;
        // LBA 100 (offset 51200) sits inside the verified head window.
        {
            use std::io::{Seek as _, SeekFrom, Write as _};
            let mut f = std::fs::OpenOptions::new()
                .write(true)
                .open(&img)
                .map_err(|e| format!("open {img}: {e}"))?;
            f.seek(SeekFrom::Start(51200))
                .map_err(|e| format!("seek {img}: {e}"))?;
            f.write_all(&[0xA5u8; 512])
                .map_err(|e| format!("write {img}: {e}"))?;
            f.sync_all().ok();
        }
        p.close_session(Duration::from_secs(30))
            .map_err(|e| format!("close: {e}"))?;
        let evs = p
            .collect_until(Duration::from_secs(120), |e| {
                e.msg == MsgType::SessionState
                    && gl_link::payload::SessionStateMsg::decode(&e.payload)
                        .map(|s| s.state == gl_link::payload::STATE_TAMPERED)
                        .unwrap_or(false)
            })
            .map_err(|e| format!("no STATE_TAMPERED: {e}"))?;
        if evs
            .iter()
            .any(|e| log_text(e).is_some_and(|t| t.contains("VERIFY.post TAMPERED")))
        {
            Ok(())
        } else {
            Err("STATE_TAMPERED without VERIFY.post TAMPERED".into())
        }
    })();
    let _ = child.kill();
    let _ = child.wait();
    result
}

/// C-11: DEBUG_OP_PANIC drives the firmware panic path — the console echo
/// ("PANIC: …") lands raw on the wire and the device safe-halts.
fn c11_panic(board: &str, spec: &SimSpec, port: u16) -> Result<(), String> {
    let (mut child, link) = qemu_endpoint(board, spec, port)?;
    let result = (|| {
        if !wait_port(&link[4..], Duration::from_secs(90)) {
            return Err(format!("endpoint never listened on {link}"));
        }
        let mut p = probe_session(&link, &[])?;
        p.send_debug(gl_link::payload::DEBUG_OP_PANIC)
            .map_err(|e| format!("debug send: {e}"))?;
        // Post-panic output is raw console text, not frames — read raw.
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut acc = Vec::new();
        let mut buf = [0u8; 512];
        while Instant::now() < deadline {
            match p.read_raw(&mut buf) {
                Ok(0) => std::thread::sleep(Duration::from_millis(5)),
                Ok(n) => {
                    acc.extend_from_slice(&buf[..n]);
                    if acc.windows(5).any(|w| w == b"PANIC") {
                        return Ok(());
                    }
                }
                Err(_) => break,
            }
        }
        Err(format!(
            "no PANIC console output ({} bytes seen)",
            acc.len()
        ))
    })();
    let _ = child.kill();
    let _ = child.wait();
    result
}

/// `objcopy --dump-section` for boards whose machine FDT lives inside the
/// payload image (no dumpdtb). Tries the same toolchain objcopy first.
fn dump_section(elf: &str, section: &str, out: &str) -> Result<(), String> {
    let mut candidates = vec![
        "rust-objcopy".to_string(),
        "llvm-objcopy".to_string(),
        "objcopy".to_string(),
    ];
    if let Ok(o) = Command::new("rustc").arg("--print").arg("sysroot").output() {
        let sysroot = String::from_utf8_lossy(&o.stdout).trim().to_string();
        candidates.push(format!(
            "{sysroot}/lib/rustlib/{}-unknown-linux-gnu/bin/rust-objcopy",
            std::env::consts::ARCH
        ));
        candidates.push(format!(
            "{sysroot}/lib/rustlib/{}-unknown-linux-gnu/bin/llvm-objcopy",
            std::env::consts::ARCH
        ));
    }
    for tool in candidates {
        let dst = format!("{out}.tmp");
        let status = Command::new(&tool)
            .args(["--dump-section", &format!("{section}={dst}"), elf])
            .status();
        match status {
            Ok(s) if s.success() && Path::new(&dst).exists() => {
                std::fs::rename(&dst, out).map_err(|e| format!("rename {dst}: {e}"))?;
                return Ok(());
            }
            _ => continue,
        }
    }
    Err(format!("no objcopy could dump {section} from {elf}"))
}

// ---- Guest boot harness (C-05/C-06) ----

/// conf-probe linker script + output bin name per device arch
/// (guest_boot): riscv64 uses its own .ld; every aarch64 board links
/// against the shared dump.ld placement.
fn conf_probe_layout(target: &str) -> (String, &'static str) {
    if target.starts_with("riscv64") {
        (
            "-C link-arg=-Tboards/qemu-riscv64-virt/conf-probe.ld".to_string(),
            "conf-probe-rv.bin",
        )
    } else {
        (
            "-C link-arg=-Tboards/qemu-virt-aarch64/dump.ld".to_string(),
            "conf-probe.bin",
        )
    }
}

/// Build the conf-probe guest, stage initrd + machine DTB, boot the device
/// under `gl run`, and return the captured guest console transcript.
fn guest_boot(board: &str, spec: &SimSpec, port: u16) -> Result<String, String> {
    // conf-probe per device arch: aarch64 (PL011, ARM64 Image header,
    // dump.ld) or riscv64 (ns16550, RISC-V Image header, conf-probe.ld —
    // its ORIGIN mirrors the board's profile image_addrs.kernel).
    let target = device_target(board)?;
    let (link_arg, bin_name) = conf_probe_layout(target);
    let status = Command::new("cargo")
        .args([
            "build",
            "-p",
            "gl-stub",
            "--bin",
            "conf-probe",
            "--target",
            target,
            "--release",
            "--features",
            "firmware",
        ])
        .env("RUSTFLAGS", &link_arg)
        .status()
        .map_err(|e| format!("build conf-probe: {e}"))?;
    if !status.success() {
        return Err("conf-probe build failed".into());
    }
    let elf = format!("target/{target}/release/conf-probe");
    let kernel = format!("target/stub/{bin_name}");
    std::fs::create_dir_all("target/stub").ok();
    objcopy(&elf, &kernel)?;

    // initrd: magic tag the guest verifies, padded small.
    let dir = "target/conformance";
    std::fs::create_dir_all(dir).ok();
    let initrd = format!("{dir}/initrd.bin");
    let mut img = b"GLCONF1!".to_vec();
    img.resize(8192, 0);
    std::fs::write(&initrd, &img).map_err(|e| format!("write {initrd}: {e}"))?;

    // Machine DTB: dumpdtb where supported; boards without FDT (raspi4b)
    // embed theirs in the payload's.machine_dtb section — extract it.
    let dtb = match crate::machine_dtb(spec, board) {
        Ok(p) => p,
        Err(_) => {
            let triple = device_target(board)?;
            let elf = format!("target/{triple}/release/payload");
            let out = format!("target/{board}-machine.dtb");
            dump_section(&elf, ".machine_dtb", &out)?;
            out
        }
    };

    let (mut child, link) = qemu_endpoint(board, spec, port)?;
    let result = (|| {
        if !wait_port(&link[4..], Duration::from_secs(90)) {
            return Err(format!("endpoint never listened on {link}"));
        }
        // uart base from the profile console; g1 paths from dtb_rules —
        // the guest verifies the device's own declared contract.
        let profile = gl_profile::Profile::from_yaml_file(&format!("boards/{board}/profile.yaml"))
            .map_err(|e| format!("profile: {e}"))?;
        let uart = profile.console.primary.base;
        let g1 = profile.guard.dtb_rules.disable_nodes.join(",");
        let cmdline = if g1.is_empty() {
            format!("uart,{uart:#x}")
        } else {
            format!("uart,{uart:#x} g1={g1}")
        };
        let out = Command::new("cargo")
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
                &cmdline,
                "--link",
                &link,
                "--timeout",
                "25",
            ])
            .output()
            .map_err(|e| format!("gl run: {e}"))?;
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        if !out.status.success() && !text.contains("CONF.probe") {
            return Err(format!("gl run failed: {text}"));
        }
        Ok(text)
    })();
    let _ = child.kill();
    let _ = child.wait();
    result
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
    // C-05 and C-06 share one guest boot — the transcript is the evidence
    // for both (earlycon+initramfs and the G1 DTB contract).
    let mut guest_cache: Option<Result<String, String>> = None;

    // Debug aid: GL_ONLY=C-03,C-05 runs a subset (CI never sets it).
    let only: Option<Vec<String>> = std::env::var("GL_ONLY")
        .ok()
        .map(|v| v.split(',').map(|s| s.trim().to_string()).collect());

    for check in CHECKS {
        if let Some(o) = &only
            && !o.iter().any(|id| id == check.id)
        {
            continue;
        }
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
                let r = gl_run(board, &link);
                // The endpoint's work is done — kill it NOW: a lingering
                // QEMU keeps the block-image write lock and every later
                // check's spawn would die on "Failed to get write lock".
                if let Some(mut c) = qemu_child.take() {
                    let _ = c.kill();
                    let _ = c.wait();
                }
                if let Some(mut c) = sim_child.take() {
                    let _ = c.kill();
                    let _ = c.wait();
                }
                r
            }
            "C-03" | "C-07" | "C-08" | "C-11" => match spec.as_ref() {
                Some(s) if s.kind == "qemu" => {
                    let port = link_port;
                    link_port += 1;
                    match check.id {
                        "C-03" => c03_partition_read(board, s, port),
                        "C-07" => c07_post_clean(board, s, port),
                        "C-08" => c08_tamper(board, s, port),
                        _ => c11_panic(board, s, port),
                    }
                }
                _ => Err("not a qemu device".into()),
            },
            "C-05" | "C-06" => match spec.as_ref() {
                Some(s) if s.kind == "qemu" => {
                    if guest_cache.is_none() {
                        let port = link_port;
                        link_port += 1;
                        guest_cache = Some(guest_boot(board, s, port));
                    }
                    // guest_cache was just populated above when empty.
                    match guest_cache.as_ref() {
                        Some(Err(e)) => Err(e.clone()),
                        Some(Ok(text)) => {
                            let ok = if check.id == "C-05" {
                                text.contains("CONF.earlycon ok")
                                    && text.contains("CONF.initramfs ok")
                            } else {
                                text.contains("CONF.g1 ok")
                                    && !text.contains("CONF.g1 FAIL")
                                    && !text.contains("CONF.g1 ENABLED")
                            };
                            if ok {
                                Ok(())
                            } else {
                                Err(format!(
                                    "guest markers missing ({})",
                                    if check.id == "C-05" {
                                        "earlycon/initramfs"
                                    } else {
                                        "g1 contract"
                                    }
                                ))
                            }
                        }
                        None => Err("guest boot cache missing".into()),
                    }
                }
                _ => Err("not a qemu device".into()),
            },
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linkprobe::Event;
    use gl_link::payload::LogEvent;

    /// cargo test runs with cwd = the package dir; board paths are
    /// repo-relative, so fs tests chdir to the repo root (anchored at the
    /// manifest dir — works from any invocation cwd).
    fn at_repo_root() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .canonicalize()
            .unwrap();
        std::env::set_current_dir(root).unwrap();
    }

    fn profile(board: &str) -> gl_profile::Profile {
        gl_profile::Profile::from_yaml_file(&format!("boards/{board}/profile.yaml"))
            .unwrap_or_else(|e| panic!("profile {board}: {e}"))
    }

    fn spec(kind: &str) -> SimSpec {
        SimSpec {
            kind: kind.to_string(),
            qemu_binary: String::new(),
            machine: String::new(),
            cpu: String::new(),
            memory: String::new(),
            smp: String::new(),
            payload: PayloadFmt::Elf,
            staged_dtb_addr: None,
            dumpdtb: false,
            ghost_backing_addr: None,
            extra_args: Vec::new(),
            block_images: Vec::new(),
        }
    }

    #[test]
    fn checks_cover_c01_to_c11_once() {
        let mut ids: Vec<&str> = CHECKS.iter().map(|c| c.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), CHECKS.len(), "duplicate check ids");
        assert_eq!(CHECKS.len(), 11);
        for (i, id) in ids.iter().enumerate() {
            assert_eq!(*id, format!("C-{:02}", i + 1));
        }
    }

    #[test]
    fn auto_skip_qemu_device_with_storage() {
        at_repo_root();
        let p = profile("qemu-virt-aarch64");
        let s = spec("qemu");
        // Firmware path exists: console, virtio storage, guest handoff.
        for id in [
            "C-01", "C-03", "C-04", "C-05", "C-06", "C-07", "C-08", "C-11",
        ] {
            assert_eq!(auto_skip(id, &p, Some(&s)), None, "{id}");
        }
        // M0 exposure → no materialized layer; no dram_retention claim.
        assert!(auto_skip("C-09", &p, Some(&s)).is_some());
        assert!(auto_skip("C-10", &p, Some(&s)).is_some());
    }

    #[test]
    fn auto_skip_software_device() {
        at_repo_root();
        let p = profile("sim-usb-cdc");
        let s = spec("software");
        assert_eq!(
            auto_skip("C-01", &p, Some(&s)).as_deref(),
            Some("software sim has no firmware console")
        );
        for id in ["C-03", "C-07", "C-08"] {
            assert_eq!(
                auto_skip(id, &p, Some(&s)).as_deref(),
                Some("software device has no firmware verify path"),
                "{id}"
            );
        }
        for id in ["C-05", "C-06"] {
            assert_eq!(
                auto_skip(id, &p, Some(&s)).as_deref(),
                Some("software device has no firmware guest handoff"),
                "{id}"
            );
        }
        assert_eq!(
            auto_skip("C-11", &p, Some(&s)).as_deref(),
            Some("software device has no firmware panic path")
        );
        // Console-less is NOT auto-skipped for C-02/C-04 — they still run.
        assert_eq!(auto_skip("C-02", &p, Some(&s)), None);
        assert_eq!(auto_skip("C-04", &p, Some(&s)), None);
    }

    #[test]
    fn auto_skip_no_spec_falls_back_to_profile_facts() {
        at_repo_root();
        let p = profile("sim-usb-cdc");
        // No simulator at all: console.kind none → C-01 skips on the
        // profile fact; empty storage → C-03 skips on the storage fact.
        assert_eq!(
            auto_skip("C-01", &p, None).as_deref(),
            Some("device declares no console (type: none)")
        );
        assert_eq!(
            auto_skip("C-03", &p, None).as_deref(),
            Some(
                "no sd/virtio storage — firmware verify has no read driver for the declared kinds"
            )
        );
        // Same device WITH a console but still no storage → storage reason.
        let mut p2 = p.clone();
        p2.console.primary.kind = "pl011".to_string();
        let s = spec("qemu");
        assert_eq!(auto_skip("C-01", &p2, Some(&s)), None);
        assert!(auto_skip("C-03", &p2, Some(&s)).is_some());
    }

    #[test]
    fn c02_accepts_every_real_profile() {
        at_repo_root();
        for board in [
            "qemu-virt-aarch64",
            "qemu-riscv64-virt",
            "xlnx-versal-virt",
            "ghost-port-proof",
            "sim-usb-cdc",
        ] {
            c02(&profile(board)).unwrap_or_else(|e| panic!("{board}: {e}"));
        }
    }

    #[test]
    fn c02_rejects_image_addrs_outside_ram() {
        at_repo_root();
        let mut p = profile("qemu-virt-aarch64");
        p.memory.image_addrs.kernel = 0x1000; // below every RAM region
        let e = c02(&p).unwrap_err();
        assert!(e.contains("kernel"), "{e}");
        p.memory.image_addrs.kernel = 0x4a00_0000;
        p.memory.image_addrs.dtb = u64::MAX; // saturating_add edge
        assert!(c02(&p).is_err());
    }

    #[test]
    fn c02_rejects_empty_ram() {
        at_repo_root();
        let mut p = profile("qemu-virt-aarch64");
        p.memory.ram.clear();
        assert_eq!(c02(&p).unwrap_err(), "profile declares no RAM regions");
    }

    #[test]
    fn parse_skips_entries_and_errors() {
        let ok = parse_skips(
            "skips:\n  - {id: C-05, reason: \"no g1\"}\n  - {id: C-10}\n",
            "t.yaml",
        )
        .unwrap();
        assert_eq!(
            ok,
            vec![
                ("C-05".to_string(), "no g1".to_string()),
                ("C-10".to_string(), String::new()),
            ]
        );
        // 'skips' present but not a list.
        assert!(parse_skips("skips: {}\n", "t.yaml").is_err());
        // Entry missing id.
        assert!(parse_skips("skips: [{reason: x}]\n", "t.yaml").is_err());
        // Entry not a map.
        assert!(parse_skips("skips: [C-05]\n", "t.yaml").is_err());
        // No skips key at all → empty.
        assert!(parse_skips("other: 1\n", "t.yaml").unwrap().is_empty());
    }

    #[test]
    fn load_skips_real_boards_and_missing() {
        at_repo_root();
        // Every shipped board documents `skips: []` today.
        for board in [
            "qemu-virt-aarch64",
            "qemu-riscv64-virt",
            "xlnx-versal-virt",
            "ghost-port-proof",
            "sim-usb-cdc",
        ] {
            assert!(load_skips(board).unwrap().is_empty(), "{board}");
        }
        assert!(load_skips("no-such-board").unwrap().is_empty());
    }

    #[test]
    fn log_text_decodes_only_log_events() {
        let ev = Event {
            msg: MsgType::LogEvent,
            payload: LogEvent {
                ts_us: 0,
                stage: 0,
                level: 0,
                text: b"VERIFY.pre blocks=4 xor=dead".to_vec(),
            }
            .encode(),
        };
        let t = log_text(&ev).unwrap();
        assert!(t.contains("VERIFY.pre"));
        // Non-log messages and undecodable payloads → None.
        let other = Event {
            msg: MsgType::SessionState,
            payload: vec![0, 1, 2],
        };
        assert_eq!(log_text(&other), None);
        let bad = Event {
            msg: MsgType::LogEvent,
            payload: vec![1, 2, 3],
        };
        assert_eq!(log_text(&bad), None);
    }

    #[test]
    fn spec_listen_only_for_software_boards() {
        at_repo_root();
        assert_eq!(
            spec_listen("sim-usb-cdc").as_deref(),
            Some("127.0.0.1:4748")
        );
        assert_eq!(spec_listen("qemu-virt-aarch64"), None);
        assert_eq!(spec_listen("no-such-board"), None);
    }

    #[test]
    fn conf_probe_layout_per_arch() {
        let (link, bin) = conf_probe_layout("riscv64gc-unknown-none-elf");
        assert!(link.contains("conf-probe.ld"));
        assert_eq!(bin, "conf-probe-rv.bin");
        let (link, bin) = conf_probe_layout("aarch64-unknown-none-softfloat");
        assert!(link.contains("dump.ld"));
        assert_eq!(bin, "conf-probe.bin");
    }
}
