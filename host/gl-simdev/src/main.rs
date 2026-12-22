//! `gl-simdev --device <name>` (docs/10-design-decisions.md): run a software-simulated GhostLoom
//! device on the host. The device side of GL-Link is the *real*
//! [`gl_link::DeviceSession`] — the same code the firmware runs — driven by
//! a `ByteLink` over TCP and an in-memory [`ImageSink`]. Everything that
//! differs per device lives in `boards/<name>/sim-device.yaml` (data-only):
//! listen address, console sink, session/fault knobs.
//!
//! Usage:
//! gl-simdev --device <name> [--listen ADDR:PORT]
//! gl run <name> --link tcp:127.0.0.1:PORT... (from another terminal)
//!
//! `sim-device.yaml` (kind: software):
//! listen: "127.0.0.1:4747" — bind address (gl-simdev listens; the
//! host CLI connects, like QEMU -serial tcp)
//! console: stderr|none — where device Console output goes
//! sessions: 1 — max accepted sessions (default: unlimited)
//! faults.drop_after_rx_bytes: N — close the link after N received bytes
//! (disconnect-mid-upload scenario)

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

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
    parse_spec(&src, &path)
}

/// Parse `sim-device.yaml` source for a `kind: software` device.
fn parse_spec(src: &str, path: &str) -> Result<SimDev, String> {
    let parsed = gl_profile::yaml::parse(src).map_err(|e| format!("parse {path}: {e}"))?;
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
/// bytes — the `drop_after_rx_bytes` disconnect fault (docs/10-design-decisions.md).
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
        // at a time is the documented sim model (docs/07-gl-link-and-host-tools.md).
        if let Err(e) = run_session(stream, info, &spec) {
            eprintln!("gl-simdev: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicU64, Ordering};

    /// cargo test runs with cwd = the package dir; the spec/profile paths
    /// are repo-relative, so fs-touching tests chdir to the repo root
    /// (computed from the manifest dir — works from any invocation cwd).
    fn at_repo_root() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .canonicalize()
            .unwrap();
        std::env::set_current_dir(root).unwrap();
    }

    fn tmpdir(tag: &str) -> std::path::PathBuf {
        static N: AtomicU64 = AtomicU64::new(0);
        let d = std::env::temp_dir().join(format!(
            "gl-simdev-test-{}-{tag}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn arg_value_finds_flag_pair() {
        let args = vec!["--device".to_string(), "sim-usb-cdc".to_string()];
        assert_eq!(arg_value(&args, "--device").as_deref(), Some("sim-usb-cdc"));
        assert_eq!(arg_value(&args, "--listen"), None);
        // Flag with no following value → None, not a panic.
        let tail = vec!["--device".to_string()];
        assert_eq!(arg_value(&tail, "--device"), None);
    }

    #[test]
    fn role_name_maps_all_payload_roles() {
        assert_eq!(role_name(payload::ROLE_KERNEL), "kernel");
        assert_eq!(role_name(payload::ROLE_DTB), "dtb");
        assert_eq!(role_name(payload::ROLE_INITRD), "initrd");
        assert_eq!(role_name(payload::ROLE_PROFILE), "profile");
        assert_eq!(role_name(payload::ROLE_OVERLAY), "overlay");
        assert_eq!(role_name(payload::ROLE_BUNDLE), "bundle");
        assert_eq!(role_name(0xEE), "unknown");
    }

    #[test]
    fn slot_cap_mirrors_firmware_policy() {
        assert_eq!(slot_cap(payload::ROLE_KERNEL), Some(64 << 20));
        assert_eq!(slot_cap(payload::ROLE_DTB), Some(16 << 20));
        assert_eq!(slot_cap(payload::ROLE_INITRD), Some(256 << 20));
        // Roles the firmware RamSink rejects stay rejected here.
        for role in [
            payload::ROLE_PROFILE,
            payload::ROLE_OVERLAY,
            payload::ROLE_BUNDLE,
            0xEE,
        ] {
            assert_eq!(slot_cap(role), None, "role {role}");
        }
    }

    #[test]
    fn mem_sink_begin_rejects_bad_role_and_oversize() {
        let mut sink = MemSink::default();
        assert_eq!(
            sink.begin(1, 0xEE, 16),
            Err((gl_link::NAK_BAD_ROLE, "unsupported role"))
        );
        // profile/overlay/bundle have no slot — same rejection.
        assert!(matches!(
            sink.begin(1, payload::ROLE_PROFILE, 16),
            Err((gl_link::NAK_BAD_ROLE, _))
        ));
        let cap = slot_cap(payload::ROLE_KERNEL).unwrap();
        assert_eq!(
            sink.begin(1, payload::ROLE_KERNEL, cap + 1),
            Err((gl_link::NAK_TOO_BIG, "image exceeds slot"))
        );
        assert!(sink.begin(1, payload::ROLE_KERNEL, cap).is_ok());
    }

    #[test]
    fn mem_sink_write_bounds_and_gap_fill() {
        let mut sink = MemSink::default();
        sink.begin(7, payload::ROLE_DTB, 64).unwrap();
        // Unknown file id.
        assert_eq!(
            sink.write(9, 0, b"x"),
            Err((gl_link::NAK_BAD_OFFSET, "unknown file id"))
        );
        // Write past the declared size.
        assert_eq!(
            sink.write(7, 60, b"12345"),
            Err((gl_link::NAK_BAD_OFFSET, "write past declared size"))
        );
        // Sparse write at offset 32: bytes 0..32 zero-fill, ack = end.
        assert_eq!(sink.write(7, 32, b"AB").unwrap(), 34);
        let f = sink.files.get(&7).unwrap();
        assert_eq!(f.buf.len(), 34);
        assert!(f.buf[..32].iter().all(|b| *b == 0));
        assert_eq!(&f.buf[32..34], b"AB");
        // Back-fill the gap.
        assert_eq!(sink.write(7, 0, b"cd").unwrap(), 2);
        assert_eq!(&sink.files.get(&7).unwrap().buf[0..2], b"cd");
    }

    #[test]
    fn mem_sink_end_records_done_once() {
        let mut sink = MemSink::default();
        sink.begin(3, payload::ROLE_INITRD, 11).unwrap();
        sink.write(3, 0, b"hello").unwrap();
        sink.end(3).unwrap();
        assert_eq!(sink.done.len(), 1);
        assert_eq!(sink.done[0], (payload::ROLE_INITRD, "initrd", 11));
        assert!(!sink.files.contains_key(&3));
        // Second end on the same id → unknown file.
        assert!(matches!(sink.end(3), Err((gl_link::NAK_BAD_OFFSET, _))));
    }

    #[test]
    fn device_info_is_deterministic_from_profile_bytes() {
        let a = device_info(b"profile-a");
        let b = device_info(b"profile-a");
        let c = device_info(b"profile-b");
        assert_eq!(a.device_id, b.device_id);
        assert_eq!(a.profile_hash, b.profile_hash);
        assert_ne!(a.device_id, c.device_id);
        assert_eq!(a.profile_hash, sha256(b"profile-a"));
        assert_eq!(a.maturity, payload::MATURITY_TESTED);
        assert_eq!(
            a.caps,
            payload::CAP_CONSOLE | payload::CAP_FILE | payload::CAP_SESSION
        );
        // device_id is the leading 16 bytes of the profile digest.
        assert_eq!(&a.profile_hash[..16], &a.device_id[..]);
    }

    #[test]
    fn parse_spec_full_and_defaults() {
        let full = r#"
kind: software
listen: "127.0.0.1:9999"
console: none
sessions: 2
faults: {drop_after_rx_bytes: 4096}
"#;
        let s = parse_spec(full, "test.yaml").unwrap();
        assert_eq!(s.listen, "127.0.0.1:9999");
        assert!(!s.console_stderr);
        assert_eq!(s.sessions, Some(2));
        assert_eq!(s.drop_after_rx_bytes, Some(4096));

        // Minimal spec → documented defaults.
        let min = parse_spec("kind: software\n", "test.yaml").unwrap();
        assert_eq!(min.listen, "127.0.0.1:4747");
        assert!(min.console_stderr);
        assert_eq!(min.sessions, None);
        assert_eq!(min.drop_after_rx_bytes, None);

        // link.listen is the nested fallback for listen.
        let nested = parse_spec(
            "kind: software\nlink: {listen: \"127.0.0.1:1\"}\n",
            "test.yaml",
        )
        .unwrap();
        assert_eq!(nested.listen, "127.0.0.1:1");
    }

    #[test]
    fn parse_spec_rejects_non_software_and_bad_docs() {
        assert!(parse_spec("kind: qemu\n", "t.yaml").is_err());
        assert!(parse_spec("listen: \"127.0.0.1:1\"\n", "t.yaml").is_err());
        assert!(parse_spec("- just\n- a\n- seq\n", "t.yaml").is_err());
        assert!(parse_spec("kind: [unclosed\n", "t.yaml").is_err());
    }

    #[test]
    fn load_spec_reads_real_software_board() {
        at_repo_root();
        let s = load_spec("sim-usb-cdc").unwrap();
        assert_eq!(s.listen, "127.0.0.1:4748");
        assert!(!s.console_stderr); // console: none
        assert_eq!(s.sessions, Some(4));
        // A QEMU-kind device is refused by gl-simdev.
        assert!(load_spec("qemu-virt-aarch64").is_err());
        assert!(load_spec("no-such-board").is_err());
    }

    /// Loopback pair: server writes `bytes`, client wraps the accepted
    /// direction in DropLink. Returns (client link, server stream).
    fn drop_pair(limit: Option<u64>) -> (DropLink, std::net::TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let client = std::net::TcpStream::connect(addr).unwrap();
        let (server, _) = listener.accept().unwrap();
        let link = DropLink {
            inner: TcpLink::from_stream(client).unwrap(),
            rx: 0,
            limit,
        };
        (link, server)
    }

    #[test]
    fn drop_link_closes_after_rx_limit() {
        let (mut link, mut server) = drop_pair(Some(10));
        server.write_all(&[0xAB; 100]).unwrap();
        let mut buf = [0u8; 64];
        // Receive until the injected fault fires.
        let mut saw_closed = false;
        for _ in 0..1000 {
            match link.recv(&mut buf) {
                Ok(_) | Err(LinkError::WouldBlock) => {}
                Err(LinkError::Closed) => {
                    saw_closed = true;
                    break;
                }
                Err(e) => panic!("unexpected link error: {e}"),
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(saw_closed, "drop_after_rx_bytes never fired");
        assert!(link.rx >= 10);
    }

    #[test]
    fn drop_link_without_limit_passes_bytes_then_would_block() {
        let (mut link, mut server) = drop_pair(None);
        server.write_all(b"ping").unwrap();
        let mut buf = [0u8; 16];
        let mut got = Vec::new();
        for _ in 0..1000 {
            match link.recv(&mut buf) {
                Ok(n) => got.extend_from_slice(&buf[..n]),
                Err(LinkError::WouldBlock) if got.len() == 4 => break,
                Err(LinkError::WouldBlock) => {}
                Err(e) => panic!("unexpected link error: {e}"),
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(got, b"ping");
        // No data left and no limit → WouldBlock, never Closed.
        assert_eq!(link.recv(&mut buf), Err(LinkError::WouldBlock));
        // `server` stays alive until here so the stream never closes.
        drop(server);
    }

    #[test]
    fn sim_console_read_is_empty() {
        let mut c = SimConsole { stderr: false };
        let mut buf = [0u8; 8];
        assert_eq!(c.read(&mut buf), 0);
        // write() with stderr=false must not panic or write anywhere.
        c.write(b"discarded");
    }

    #[test]
    fn tmpdir_helper_is_unique() {
        let a = tmpdir("x");
        let b = tmpdir("x");
        assert_ne!(a, b);
        assert!(a.exists());
    }
}
