//! Minimal GL-Link host probe for conformance harnesses (C-03/C-07/C-08/C-11):
//! handshake → SESSION_OPEN → collect SESSION_STATE/LOG_EVENT → SESSION_CLOSE.
//! No file uploads — verify/panic sessions need none. Built on `gl-link`
//! primitives (`open_link`, `HostHandshake`, `Frame`, `Decoder`).

use std::time::{Duration, Instant};

use gl_link::handshake::{HandshakeError, HostHandshake};
use gl_link::msgs::MsgType;
use gl_link::payload::{self, Hello, LinkParam, SessionClose, SessionOpen};
use gl_link::{ByteLink, Decoder, Frame, FrameError, LinkError, MTU_DEFAULT, PROTOCOL_VERSION};

#[derive(Debug)]
pub enum ProbeError {
    Io(String),
    Handshake(HandshakeError),
    Frame(FrameError),
    Timeout,
}

impl std::fmt::Display for ProbeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "io: {e}"),
            Self::Handshake(e) => write!(f, "handshake: {e}"),
            Self::Frame(e) => write!(f, "frame: {e}"),
            Self::Timeout => f.write_str("timeout"),
        }
    }
}

type R<T> = Result<T, ProbeError>;

/// One decoded device→host frame of interest.
#[derive(Debug)]
pub struct Event {
    pub msg: MsgType,
    pub payload: Vec<u8>,
}

/// Connected, handshaken probe session.
pub struct Probe {
    link: Box<dyn ByteLink + Send>,
    dec: Decoder,
    seq: u16,
    pending: Vec<u8>,
    /// Decoded events not yet consumed by `collect_until` — preserved
    /// across calls so a LogEvent trailing the match in one TCP segment
    /// is not silently dropped (C-03 lost VERIFY.pre to this).
    carry: Vec<Event>,
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

impl Probe {
    /// Connect + handshake (HELLO/HELLO_ACK/LINK_PARAM). Retries the whole
    /// connect: the endpoint's single serial slot can still be settling
    /// after the wait_port probe dropped (measured flake on riscv64).
    pub fn connect(spec: &str, timeout: Duration) -> R<Self> {
        let mut last = ProbeError::Timeout;
        for _ in 0..4 {
            match Self::connect_once(spec, timeout) {
                Ok(p) => return Ok(p),
                Err(e) => {
                    last = e;
                    std::thread::sleep(Duration::from_millis(400));
                }
            }
        }
        Err(last)
    }

    fn connect_once(spec: &str, timeout: Duration) -> R<Self> {
        let mut link = gl_link::open_link(spec).map_err(ProbeError::Io)?;
        let hello = Hello {
            max_ver: PROTOCOL_VERSION,
            caps: payload::CAP_CONSOLE | payload::CAP_FILE | payload::CAP_SESSION,
            nonce: [0xC0; 16],
        };
        let lp = LinkParam {
            baud: payload::LINK_KEEP,
            mtu: 0,
            window: 0,
        };
        let mut hs = HostHandshake::new(hello, lp, now_ms()).map_err(ProbeError::Handshake)?;
        let deadline = Instant::now() + timeout;
        loop {
            hs.poll(&mut *link, now_ms())
                .map_err(ProbeError::Handshake)?;
            if hs.result().is_some() {
                break;
            }
            if Instant::now() >= deadline {
                return Err(ProbeError::Timeout);
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        Ok(Self {
            link,
            dec: Decoder::new(MTU_DEFAULT * 2),
            seq: 0,
            pending: Vec::new(),
            carry: Vec::new(),
        })
    }

    fn send(&mut self, msg: MsgType, payload_bytes: Vec<u8>) -> R<()> {
        let f = Frame::new(msg.id(), msg.channel().id(), self.seq, payload_bytes);
        self.seq = self.seq.wrapping_add(1);
        f.encode(&mut self.pending).map_err(ProbeError::Frame)
    }

    fn flush(&mut self) -> R<()> {
        while !self.pending.is_empty() {
            match self.link.send(&self.pending) {
                Ok(0) => break,
                Ok(n) => {
                    self.pending.drain(..n);
                }
                Err(LinkError::WouldBlock) => std::thread::sleep(Duration::from_millis(1)),
                Err(e) => return Err(ProbeError::Io(e.to_string())),
            }
        }
        Ok(())
    }

    /// Non-blocking receive batch → decoded frames appended to `carry`.
    fn pump(&mut self) -> R<()> {
        let mut buf = [0u8; 2048];
        match self.link.recv(&mut buf) {
            Ok(0) | Err(LinkError::WouldBlock) => Ok(()),
            Ok(n) => {
                if std::env::var_os("GL_PROBE_DEBUG").is_some() {
                    eprintln!("[probe] raw {} bytes: {:02x?}", n, &buf[..n.min(64)]);
                }
                for &b in &buf[..n] {
                    if let Some(Ok(f)) = self.dec.feed(b) {
                        if std::env::var_os("GL_PROBE_DEBUG").is_some() {
                            eprintln!(
                                "[probe] frame type={:#x} chan={} seq={} len={}",
                                f.type_,
                                f.chan,
                                f.seq,
                                f.payload.len()
                            );
                        }
                        if let Some(m) =
                            MsgType::from_id(f.type_).filter(|m| m.channel().id() == f.chan)
                        {
                            self.carry.push(Event {
                                msg: m,
                                payload: f.payload,
                            });
                        }
                    } else if std::env::var_os("GL_PROBE_DEBUG").is_some() {
                        eprintln!("[probe] undecodable byte {b:#x}");
                    }
                }
                Ok(())
            }
            Err(e) => Err(ProbeError::Io(e.to_string())),
        }
    }

    /// Drain events until `pred` accepts one or timeout. Events past the
    /// match stay in `carry` for the next call — nothing is dropped.
    pub fn collect_until(
        &mut self,
        timeout: Duration,
        mut pred: impl FnMut(&Event) -> bool,
    ) -> R<Vec<Event>> {
        let mut events = Vec::new();
        let deadline = Instant::now() + timeout;
        loop {
            self.pump()?;
            while !self.carry.is_empty() {
                let e = self.carry.remove(0);
                let hit = pred(&e);
                events.push(e);
                if hit {
                    return Ok(events);
                }
            }
            if Instant::now() >= deadline {
                return Err(ProbeError::Timeout);
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// SESSION_OPEN with the given verify_scope partition names.
    pub fn open_session(&mut self, scope: &[String], timeout: Duration) -> R<Vec<Event>> {
        let req = SessionOpen {
            session_id: [
                0x5E, 0x55, 0x00, 0x01, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xA5,
            ],
            exposure: payload::EXP_M0,
            on_full: payload::ONFULL_SNAPSHOT_ABORT,
            guard_levels: vec![payload::GUARD_G0, payload::GUARD_G1],
            verify_scope: scope.iter().map(|s| s.as_bytes().to_vec()).collect(),
            cmdline: b"conformance=1".to_vec(),
        };
        self.send(MsgType::SessionOpen, req.encode())?;
        self.flush()?;
        self.collect_until(timeout, |e| {
            e.msg == MsgType::SessionState
                && payload::SessionStateMsg::decode(&e.payload)
                    .map(|s| s.state == payload::STATE_ARMED || s.state == payload::STATE_RUNNING)
                    .unwrap_or(false)
        })
    }

    /// Send a DebugPacket (channel 5) — panic injection for C-11.
    pub fn send_debug(&mut self, opcode: u8) -> R<()> {
        self.send(MsgType::DebugPacket, vec![opcode])?;
        self.flush()
    }

    /// SESSION_CLOSE (normal) then collect until the close reply lands.
    pub fn close_session(&mut self, timeout: Duration) -> R<Vec<Event>> {
        let c = SessionClose {
            reason: payload::CLOSE_NORMAL,
            text: b"conformance done".to_vec(),
        };
        self.send(MsgType::SessionClose, c.encode())?;
        self.flush()?;
        self.collect_until(timeout, |e| e.msg == MsgType::SessionClose)
    }

    /// Read raw bytes from the link (post-panic console echo is NOT framed —
    /// it bypasses the decoder, so C-11 watches the raw stream).
    pub fn read_raw(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        // ByteLink::recv returns LinkError not io::Error — adapt.
        match self.link.recv(buf) {
            Ok(n) => Ok(n),
            Err(LinkError::WouldBlock) => Ok(0),
            Err(e) => Err(std::io::Error::other(e.to_string())),
        }
    }
}
