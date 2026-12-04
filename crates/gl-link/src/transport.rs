//! Host-side `ByteLink` transports (docs/07-gl-link-and-host-tools.md, docs/07-gl-link-and-host-tools.md `--link`):
//! `tcp:host:port` for QEMU `-serial tcp:` and USB-serial adapters, and
//! `uart:/dev/ttyX@baud` for real UARTs. std-only — firmware keeps using its
//! own `ByteLink` impls (PL011 etc.).

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use gl_hal::{ByteLink, LinkError};

use crate::frame::MTU_DEFAULT;

fn link_err(e: std::io::Error) -> LinkError {
    match e.kind() {
        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => LinkError::WouldBlock,
        std::io::ErrorKind::UnexpectedEof => LinkError::Closed,
        _ => LinkError::Io,
    }
}

/// GL-Link over TCP (`--link tcp:host:port`): nonblocking so `recv` polls.
pub struct TcpLink {
    stream: TcpStream,
}

impl TcpLink {
    /// Connect to `host:port` (e.g. `127.0.0.1:4444` from QEMU
    /// `-serial tcp:127.0.0.1:4444,server,nowait`).
    pub fn connect(addr: &str) -> std::io::Result<Self> {
        let stream = TcpStream::connect(addr)?;
        stream.set_nonblocking(true)?;
        Ok(Self { stream })
    }

    /// Wrap an accepted/connected stream (device side: `gl-simdev` accepts
    /// the host's `tcp:` link the same way QEMU's `-serial tcp:...,server`
    /// does — docs/07-gl-link-and-host-tools.md).
    pub fn from_stream(stream: TcpStream) -> std::io::Result<Self> {
        stream.set_nonblocking(true)?;
        Ok(Self { stream })
    }
}

impl ByteLink for TcpLink {
    fn send(&mut self, bytes: &[u8]) -> Result<usize, LinkError> {
        self.stream.write(bytes).map_err(link_err)
    }

    fn recv(&mut self, buf: &mut [u8]) -> Result<usize, LinkError> {
        match self.stream.read(buf) {
            Ok(0) => Err(LinkError::Closed),
            Ok(n) => Ok(n),
            Err(e) => Err(link_err(e)),
        }
    }

    fn mtu(&self) -> usize {
        MTU_DEFAULT
    }
}

/// GL-Link over a host UART (`--link uart:/dev/ttyUSB0@921600`).
///
/// The termios is configured with `stty` (raw, no echo) and a reader thread
/// feeds a shared queue, so `recv` is poll-friendly. The thread blocks on
/// `read` after `Drop` until the process exits — acceptable for CLI
/// sessions, documented here rather than hidden.
pub struct UartLink {
    tx: std::fs::File,
    rx: Arc<Mutex<VecDeque<u8>>>,
    _reader: JoinHandle<()>,
}

impl UartLink {
    /// Open `path` at `baud` (e.g. `/dev/ttyUSB0`, `115200`).
    pub fn open(path: &str, baud: u32) -> Result<Self, String> {
        let stty = std::process::Command::new("stty")
            .args([
                "-F",
                path,
                &baud.to_string(),
                "raw",
                "-echo",
                "-icanon",
                "min",
                "0",
                "time",
                "0",
            ])
            .status()
            .map_err(|e| format!("stty spawn: {e}"))?;
        if !stty.success() {
            return Err(format!("stty -F {path} {baud} failed"));
        }
        let rx_file = std::fs::File::open(path).map_err(|e| format!("open {path}: {e}"))?;
        let tx_file = std::fs::OpenOptions::new()
            .write(true)
            .open(path)
            .map_err(|e| format!("open {path} for write: {e}"))?;
        let queue = Arc::new(Mutex::new(VecDeque::new()));
        let sink = Arc::clone(&queue);
        let reader = std::thread::spawn(move || {
            let mut f = rx_file;
            let mut buf = [0u8; 256];
            loop {
                match f.read(&mut buf) {
                    // VMIN=0/VTIME=0 (stty above) makes read poll: Ok(0)
                    // means "no data yet", NOT eof — keep polling or the
                    // queue starves and every handshake times out.
                    Ok(0) => std::thread::sleep(std::time::Duration::from_millis(1)),
                    Err(_) => break,
                    Ok(n) => {
                        if let Ok(mut q) = sink.lock() {
                            q.extend(&buf[..n]);
                        }
                    }
                }
            }
        });
        Ok(Self {
            tx: tx_file,
            rx: queue,
            _reader: reader,
        })
    }
}

impl ByteLink for UartLink {
    fn send(&mut self, bytes: &[u8]) -> Result<usize, LinkError> {
        self.tx.write(bytes).map_err(link_err)
    }

    fn recv(&mut self, buf: &mut [u8]) -> Result<usize, LinkError> {
        let mut q = self.rx.lock().map_err(|_| LinkError::Io)?;
        let n = q.len().min(buf.len());
        if n == 0 {
            return Err(LinkError::WouldBlock);
        }
        for slot in &mut buf[..n] {
            *slot = q.pop_front().unwrap_or(0);
        }
        Ok(n)
    }

    fn mtu(&self) -> usize {
        MTU_DEFAULT
    }
}

/// Resolve a `usb` spec to a tty path (docs/07-gl-link-and-host-tools.md, docs/07-gl-link-and-host-tools.md):
/// `usb` → first `/dev/ttyACM*` (CDC-ACM); `usb:/dev/ttyACM0` (or any explicit
/// path, e.g. `/dev/pts/N`) → that device. A PTY is electrically identical
/// to a USB-serial cable, which is how the QEMU simulation works
/// (`-serial pty` + `usb:/dev/pts/N`).
fn usb_path(spec: &str) -> Result<String, String> {
    if let Some(path) = spec.strip_prefix("usb:") {
        if Path::new(path).exists() {
            return Ok(path.to_string());
        }
        return Err(format!("usb device not found: {path}"));
    }
    let mut candidates: Vec<String> = std::fs::read_dir("/dev")
        .map_err(|e| format!("read /dev: {e}"))?
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("ttyACM"))
        .collect();
    candidates.sort();
    candidates
        .first()
        .map(|n| format!("/dev/{n}"))
        .ok_or_else(|| "usb: no /dev/ttyACM* device found".to_string())
}

/// Parse a `--link` spec (docs/07-gl-link-and-host-tools.md): `tcp:host:port`,
/// `uart:/dev/ttyX@baud`, or `usb[:/dev/ttyACM0|/dev/pts/N]`.
pub fn open_link(spec: &str) -> Result<Box<dyn ByteLink + Send>, String> {
    if let Some(addr) = spec.strip_prefix("tcp:") {
        return TcpLink::connect(addr)
            .map(|l| Box::new(l) as Box<dyn ByteLink + Send>)
            .map_err(|e| format!("tcp:{addr}: {e}"));
    }
    if spec == "usb" || spec.starts_with("usb:") {
        // CDC-ACM is a fixed-function byte stream — the baud is ignored by
        // the device class; 115200 is only the termios placeholder.
        let path = usb_path(spec)?;
        return UartLink::open(&path, 115200).map(|l| Box::new(l) as Box<dyn ByteLink + Send>);
    }
    if let Some(rest) = spec.strip_prefix("uart:") {
        let (path, baud) = rest
            .rsplit_once('@')
            .ok_or_else(|| format!("uart spec needs @baud: {spec}"))?;
        let baud: u32 = baud.parse().map_err(|_| format!("bad baud in {spec}"))?;
        if Path::new(path).exists() {
            return UartLink::open(path, baud).map(|l| Box::new(l) as Box<dyn ByteLink + Send>);
        }
        return Err(format!("uart device not found: {path}"));
    }
    Err(format!(
        "unknown --link spec: {spec} (want tcp:host:port|uart:/dev/ttyX@baud|usb[:path])"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tcp_link_loopback() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut buf = [0u8; 4];
            s.read_exact(&mut buf).unwrap();
            s.write_all(b"pong").unwrap();
        });
        let mut link = TcpLink::connect(&addr.to_string()).unwrap();
        assert_eq!(link.send(b"ping").unwrap(), 4);
        let mut buf = [0u8; 4];
        let n = loop {
            match link.recv(&mut buf) {
                Ok(n) => break n,
                Err(LinkError::WouldBlock) => std::thread::yield_now(),
                Err(e) => panic!("recv: {e}"),
            }
        };
        assert_eq!(&buf[..n], b"pong");
        server.join().unwrap();
    }

    #[test]
    fn tcp_link_would_block_when_empty() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let mut link = TcpLink::connect(&addr.to_string()).unwrap();
        let _server = listener.accept().unwrap();
        let mut buf = [0u8; 8];
        assert_eq!(link.recv(&mut buf), Err(LinkError::WouldBlock));
    }

    #[test]
    fn open_link_rejects_unknown() {
        assert!(open_link("bogus").is_err());
        assert!(open_link("usb:/nonexistent").is_err());
        assert!(open_link("uart:/nonexistent@115200").is_err());
    }

    #[test]
    fn usb_path_explicit() {
        // Explicit path must exist; bare `usb` resolves only when a
        // /dev/ttyACM* device is present (host-dependent, not asserted).
        assert!(usb_path("usb:/nonexistent").is_err());
    }
}
