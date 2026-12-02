//! `gl-simdev --device <name>` (ADR-0025): run a software-simulated GhostLoom
//! device on the host. The device side of GL-Link is the *real*
//! [`gl_link::DeviceSession`] — the same code the firmware runs — driven by
//! a `ByteLink` over TCP and an in-memory [`ImageSink`]. Everything that
//! differs per device lives in `boards/<name>/sim-device.yaml` (data-only):
//! listen address, console sink, session/fault knobs.
//!
//! Usage:
//!   gl-simdev --device <name> [--listen ADDR:PORT]
//!   gl run <name> --link tcp:127.0.0.1:PORT ...   (from another terminal)
//!
//! `sim-device.yaml` (kind: software):
//!   listen:   "127.0.0.1:4747"   — bind address (gl-simdev listens; the
//!                                  host CLI connects, like QEMU -serial tcp)
//!   console:  stderr|none        — where device Console output goes
//!   sessions: 1                  — max accepted sessions (default: unlimited)
//!   faults.drop_after_rx_bytes: N — close the link after N received bytes
//!                                  (disconnect-mid-upload scenario)

use std::collections::BTreeMap;
use std::io::Write as _;
use std::net::TcpListener;
use std::path::Path;
use std::time::{Duration, Instant};

use gl_hal::{ByteLink, Console, LinkError};
use gl_link::payload;
use gl_link::{DeviceSession, ImageSink, TcpLink, sha256};
use gl_profile::value::Value;

fn get<'a>(m: &'a [(String, Value)], key: &str) -> Option<&'a Value> {
    m.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

fn as_str(v: &Value) -> Option<&str> {
    match v {
        Value::Str(s) => Some(s.as_str()),
        _ => None,
    }
}

fn as_u64(v: &Value) -> Option<u64> {
    match v {
        Value::Int(n) => Some(*n),
        Value::Size(n) => Some(*n),
        _ => None,
    }
}

/// Parsed `sim-device.yaml` for `kind: software` devices.
struct SimDev {
    listen: String,
    console_stderr: bool,
    sessions: Option<u64>,
    drop_after_rx_bytes: Option<u64>,
}

fn load_spec(board: &str) -> Result<SimDev, String> {
    let path = format!("boards/{board}/sim-device.yaml");
    let p = Path::new(&path);
    if !p.exists() {
        return Err(format!("{path}: missing — software devices need one"));
    }
    let src = std::fs::read_to_string(p).map_err(|e| format!("read {path}: {e}"))?;
    let parsed = gl_profile::yaml::parse(&src).map_err(|e| format!("parse {path}: {e}"))?;
    let root = parsed
        .root
        .as_map()
        .ok_or_else(|| format!("{path}: root is not a map"))?;
    let kind = get(root, "kind")
        .and_then(as_str)
        .ok_or_else(|| format!("{path}: missing 'kind'"))?;
    if kind != "software" {
        return Err(format!(
            "{path}: kind '{kind}' — gl-simdev runs 'software' devices (QEMU devices use xtask qemu)"
        ));
    }
    let listen = get(root, "listen")
        .and_then(as_str)
        .map(str::to_string)
        .or_else(|| {
            get(root, "link")
                .and_then(Value::as_map)
                .and_then(|m| get(m, "listen"))
                .and_then(as_str)
                .map(str::to_string)
        })
        .unwrap_or_else(|| "127.0.0.1:4747".to_string());
    let console_stderr = get(root, "console")
        .and_then(as_str)
        .map(|c| c != "none")
        .unwrap_or(true);
    let sessions = get(root, "sessions").and_then(as_u64);
    let drop_after_rx_bytes = get(root, "faults")
        .and_then(Value::as_map)
        .and_then(|m| get(m, "drop_after_rx_bytes"))
        .and_then(as_u64);
    Ok(SimDev {
        listen,
        console_stderr,
        sessions,
        drop_after_rx_bytes,
    })
}

/// In-memory image sink: uploaded files land in a map keyed by file id —
/// the "storage" of the simulated device. `end` records completion so a
/// post-session report can list verified images.
#[derive(Default)]
struct MemSink {
    files: BTreeMap<u32, MemFile>,
    done: Vec<(u8, &'static str, u64)>,
}

struct MemFile {
    role: u8,
    size: u64,
    buf: Vec<u8>,
}

fn role_name(role: u8) -> &'static str {
    match role {
        r if r == payload::ROLE_KERNEL => "kernel",
        r if r == payload::ROLE_DTB => "dtb",
        r if r == payload::ROLE_INITRD => "initrd",
        r if r == payload::ROLE_PROFILE => "profile",
        r if r == payload::ROLE_OVERLAY => "overlay",
        r if r == payload::ROLE_BUNDLE => "bundle",
        _ => "unknown",
    }
}

/// Per-role caps mirror the firmware RamSink policy (kernel/dtb/initrd
/// only) with software bounds — a simulated device is not bound by board
/// RAM, but the *protocol* surface stays identical to real firmware.
fn slot_cap(role: u8) -> Option<u64> {
    match role {
        r if r == payload::ROLE_KERNEL => Some(64 * 1024 * 1024),
        r if r == payload::ROLE_DTB => Some(16 * 1024 * 1024),
        r if r == payload::ROLE_INITRD => Some(256 * 1024 * 1024),
        _ => None,
    }
}

impl ImageSink for MemSink {
    fn begin(&mut self, id: u32, role: u8, size: u64) -> Result<(), (u8, &'static str)> {
        let Some(cap) = slot_cap(role) else {
            return Err((gl_link::NAK_BAD_ROLE, "unsupported role"));
        };
        if size > cap {
            return Err((gl_link::NAK_TOO_BIG, "image exceeds slot"));
        }
        self.files.insert(
            id,
            MemFile {
                role,
                size,
                buf: Vec::new(),
            },
        );
        Ok(())
    }

    fn write(&mut self, id: u32, offset: u64, data: &[u8]) -> Result<u64, (u8, &'static str)> {
        let Some(f) = self.files.get_mut(&id) else {
            return Err((gl_link::NAK_BAD_OFFSET, "unknown file id"));
        };
        let end = offset + data.len() as u64;
        if end > f.size {
            return Err((gl_link::NAK_BAD_OFFSET, "write past declared size"));
        }
        if offset > f.buf.len() as u64 {
            f.buf.resize(offset as usize, 0);
        }
        let start = offset as usize;
        if f.buf.len() < end as usize {
            f.buf.resize(end as usize, 0);
        }
        f.buf[start..end as usize].copy_from_slice(data);
        Ok(end)
    }

    fn end(&mut self, id: u32) -> Result<(), (u8, &'static str)> {
        let Some(f) = self.files.remove(&id) else {
            return Err((gl_link::NAK_BAD_OFFSET, "unknown file id"));
        };
        self.done.push((f.role, role_name(f.role), f.size));
        Ok(())
    }
}

/// `ByteLink` wrapper that closes the transport after `limit` received
/// bytes — the `drop_after_rx_bytes` disconnect fault (ADR-0025).
struct DropLink {
    inner: TcpLink,
    rx: u64,
    limit: Option<u64>,
}

impl ByteLink for DropLink {
    fn send(&mut self, bytes: &[u8]) -> Result<usize, LinkError> {
        self.inner.send(bytes)
    }

    fn recv(&mut self, buf: &mut [u8]) -> Result<usize, LinkError> {
        if self.limit.is_some_and(|l| self.rx >= l) {
            return Err(LinkError::Closed);
        }
        let n = self.inner.recv(buf)?;
        self.rx += n as u64;
        Ok(n)
    }

    fn mtu(&self) -> usize {
        self.inner.mtu()
    }
}

/// Device Console sink: pass-through to stderr (the simulated device's
/// debug port), or discard when `console: none`.
struct SimConsole {
    stderr: bool,
}

impl Console for SimConsole {
    fn write(&mut self, bytes: &[u8]) {
        if self.stderr {
            let _ = std::io::stderr().write_all(bytes);
            let _ = std::io::stderr().flush();
        }
    }

    fn read(&mut self, _buf: &mut [u8]) -> usize {
        0
    }
}

/// Real device identity from the profile bytes — same construction as the
/// firmware (`link.rs::device_info`): sha256(profile bytes) → ids.
fn device_info(profile_src: &[u8]) -> gl_link::handshake::DeviceInfo {
    let digest = sha256(profile_src);
    let mut device_id = [0u8; 16];
    device_id.copy_from_slice(&digest[..16]);
    gl_link::handshake::DeviceInfo {
        device_id,
        profile_hash: digest,
        maturity: payload::MATURITY_TESTED,
        caps: payload::CAP_CONSOLE | payload::CAP_FILE | payload::CAP_SESSION,
    }
}

/// One accepted session: drive the real DeviceSession until close/error.
fn run_session(
    stream: std::net::TcpStream,
    info: gl_link::handshake::DeviceInfo,
    spec: &SimDev,
) -> Result<(), String> {
    let tcp = TcpLink::from_stream(stream).map_err(|e| format!("link setup: {e}"))?;
    let mut link = DropLink {
        inner: tcp,
        rx: 0,
        limit: spec.drop_after_rx_bytes,
    };
    let mut console = SimConsole {
        stderr: spec.console_stderr,
    };
    let mut session = DeviceSession::new(info, MemSink::default());
    let started = Instant::now();
    loop {
        if session.is_done() {
            // Flush the SESSION_CLOSE reply before reporting.
            let _ = session.poll(&mut link, &mut console);
            break;
        }
        match session.poll(&mut link, &mut console) {
            Ok(()) => {}
            Err(e) => {
                eprintln!("gl-simdev: session ended: {e}");
                break;
            }
        }
        if started.elapsed() > Duration::from_secs(3600) {
            return Err("session exceeded 1h — aborting".to_string());
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let reason = session
        .close_reason()
        .map(|r| format!("reason={r}"))
        .unwrap_or_else(|| "no-close".to_string());
    let files = &session.sink().done;
    eprintln!(
        "gl-simdev: session closed ({reason}); verified images: {}",
        if files.is_empty() {
            "none".to_string()
        } else {
            files
                .iter()
                .map(|(r, n, s)| format!("{n}#{r} ({s} B)"))
                .collect::<Vec<_>>()
                .join(", ")
        }
    );
    Ok(())
}

fn arg_value(args: &[String], flag: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == flag).map(|w| w[1].clone())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(board) = arg_value(&args, "--device") else {
        eprintln!("usage: gl-simdev --device <name> [--listen ADDR:PORT]");
        std::process::exit(2);
    };
    let spec = match load_spec(&board) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("gl-simdev: {e}");
            std::process::exit(1);
        }
    };
    let listen = arg_value(&args, "--listen").unwrap_or(spec.listen.clone());
    let profile_path = format!("boards/{board}/profile.yaml");
    let profile_src = match std::fs::read(&profile_path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("gl-simdev: read {profile_path}: {e}");
            std::process::exit(1);
        }
    };
    // Validate the profile parses (device identity comes from its bytes).
    if let Err(e) = gl_profile::Profile::from_yaml_file(&profile_path) {
        eprintln!("gl-simdev: {profile_path}: {e}");
        std::process::exit(1);
    }
    let info = device_info(&profile_src);
    let listener = match TcpListener::bind(&listen) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("gl-simdev: bind {listen}: {e}");
            std::process::exit(1);
        }
    };
    eprintln!(
        "gl-simdev: device '{board}' listening on {listen} — attach with:\n  \
         gl console --link tcp:{listen}\n  \
         gl run {board} --link tcp:{listen} --kernel K --dtb D --initrd I --cmdline \"...\""
    );
    let mut served = 0u64;
    loop {
        if spec.sessions.is_some_and(|max| served >= max) {
            eprintln!("gl-simdev: session limit reached — exiting");
            break;
        }
        let (stream, peer) = match listener.accept() {
            Ok(x) => x,
            Err(e) => {
                eprintln!("gl-simdev: accept: {e}");
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
        };
        eprintln!("gl-simdev: session from {peer}");
        served += 1;
        // Sequential sessions: DeviceSession is !Sync state; one host link
        // at a time is the documented sim model (docs/10 §1).
        if let Err(e) = run_session(stream, info, &spec) {
            eprintln!("gl-simdev: {e}");
        }
    }
}
