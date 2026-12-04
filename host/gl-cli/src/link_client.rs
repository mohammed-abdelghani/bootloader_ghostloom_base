//! Host-side GL-Link session client (docs/07-gl-link-and-host-tools.md, docs/07-gl-link-and-host-tools.md): handshake,
//! `SESSION_OPEN`, `FILE_*` upload and the console/log event pump. Built on
//! `gl-link` (std transports) — the device peer is gl-runtime's session loop.
//!
//! Wire discipline: every request is a `transact` (send + flush, then wait
//! for one of `expect`); `FILE_CHUNK` uses stop-and-wait `FILE_ACK` per
//! chunk, a safe subset of the negotiated window (docs/07-gl-link-and-host-tools.md).

use std::collections::VecDeque;
use std::io::Write;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use gl_link::handshake::{HandshakeError, HostHandshake};
use gl_link::msgs::{ErrorCode, MsgType};
use gl_link::payload::{
    self, ErrorMsg, FileAck, FileBegin, FileChunk, FileChunkZ, FileEnd, FileNak, Hello, LINK_KEEP,
    LinkParam, LogEvent, PayloadError, SessionClose, SessionOpen, SessionStateMsg,
};
use gl_link::{ByteLink, Decoder, Frame, FrameError, LinkError, MTU_DEFAULT, PROTOCOL_VERSION};

/// Everything that can go wrong on the host side of a session.
#[derive(Debug)]
pub enum ClientError {
    Io(String),
    Handshake(HandshakeError),
    Frame(FrameError),
    Payload(PayloadError),
    /// Peer answered `ERROR` (docs/07-gl-link-and-host-tools.md).
    Remote(ErrorCode),
    /// Peer answered `FILE_NAK`.
    Nak {
        id: u32,
        reason: u8,
        text: String,
    },
    /// Expected reply did not arrive in time.
    Timeout,
    /// Frame/payload shape the protocol does not allow here.
    Protocol(&'static str),
}

impl core::fmt::Display for ClientError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "link i/o: {e}"),
            Self::Handshake(e) => write!(f, "handshake: {e}"),
            Self::Frame(e) => write!(f, "frame: {e}"),
            Self::Payload(e) => write!(f, "payload: {e}"),
            Self::Remote(c) => write!(f, "device ERROR {}", c.name()),
            Self::Nak { id, reason, text } => {
                write!(f, "FILE_NAK id={id} reason={reason}: {text}")
            }
            Self::Timeout => f.write_str("timed out waiting for device"),
            Self::Protocol(m) => write!(f, "protocol: {m}"),
        }
    }
}

impl std::error::Error for ClientError {}

/// 16 bytes of host entropy for the session id (UUIDv4 via
/// `gl_core::SessionId::from_entropy` semantics — version/variant bits are
/// set by the caller path that needs a `SessionId`; the wire carries raw
/// bytes). `/dev/urandom` first, time+pid hash as fallback.
pub fn session_id_entropy() -> [u8; 16] {
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        use std::io::Read;
        let mut b = [0u8; 16];
        if f.read_exact(&mut b).is_ok() {
            return b;
        }
    }
    let mut h = gl_core::Sha256::new();
    h.update(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
            .to_le_bytes()
            .as_slice(),
    );
    h.update(std::process::id().to_le_bytes().as_slice());
    let d = h.finalize();
    let mut b = [0u8; 16];
    b.copy_from_slice(&d[..16]);
    gl_core::SessionId::from_entropy(b).to_bytes()
}

type R<T> = Result<T, ClientError>;

fn now_ms() -> u64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

fn nonce() -> [u8; 16] {
    let t = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let pid = u64::from(std::process::id());
    let mut n = [0u8; 16];
    n[..8].copy_from_slice(&t.to_le_bytes());
    n[8..].copy_from_slice(&pid.to_le_bytes());
    n
}

fn level_name(level: u8) -> &'static str {
    match level {
        payload::LOG_TRACE => "TRACE",
        payload::LOG_DEBUG => "DEBUG",
        payload::LOG_INFO => "INFO",
        payload::LOG_WARN => "WARN",
        payload::LOG_ERROR => "ERROR",
        _ => "?",
    }
}

/// A connected, handshaken GL-Link session (docs/07-gl-link-and-host-tools.md).
pub struct LinkClient {
    link: Box<dyn ByteLink + Send>,
    dec: Decoder,
    /// Frames decoded but not yet consumed by `transact`/`pump_events`.
    ready: VecDeque<Frame>,
    /// Raw bytes captured after the S8 handoff marker — guest UART, never
    /// frame-decoded (docs/07-gl-link-and-host-tools.md). Drained by `gl run` before passthrough.
    rx_raw: Vec<u8>,
    /// Non-request frames deferred by `transact`, replayed by `pump_events`.
    deferred: VecDeque<Frame>,
    /// Encoded bytes not yet accepted by the transport.
    pending: Vec<u8>,
    seq: u16,
    mtu: usize,
    /// Negotiated parameters + device identity from the handshake.
    pub hello_ack: payload::HelloAck,
    pub link_param: LinkParam,
}

impl LinkClient {
    /// Open `spec` (`tcp:host:port`, `uart:/dev/ttyX@baud`) and run the
    /// HELLO/HELLO_ACK/LINK_PARAM handshake (docs/07-gl-link-and-host-tools.md).
    pub fn connect(spec: &str, caps: u32, timeout: Duration) -> R<Self> {
        let mut link = gl_link::open_link(spec).map_err(ClientError::Io)?;
        let hello = Hello {
            max_ver: PROTOCOL_VERSION,
            caps,
            nonce: nonce(),
        };
        // baud/mtu/window = LINK_KEEP/0 → the device's supported values win
        // (docs/07-gl-link-and-host-tools.md: negotiation takes the min / exact-match rules).
        let lp = LinkParam {
            baud: LINK_KEEP,
            mtu: 0,
            window: 0,
        };
        let mut hs = HostHandshake::new(hello, lp, now_ms()).map_err(ClientError::Handshake)?;
        let deadline = Instant::now() + timeout;
        let res = loop {
            hs.poll(&mut *link, now_ms())
                .map_err(ClientError::Handshake)?;
            if let Some(r) = hs.result() {
                break r;
            }
            if Instant::now() >= deadline {
                return Err(ClientError::Timeout);
            }
            std::thread::sleep(Duration::from_millis(2));
        };
        Ok(Self {
            link,
            dec: Decoder::new(MTU_DEFAULT * 2),
            ready: VecDeque::new(),
            deferred: VecDeque::new(),
            rx_raw: Vec::new(),
            pending: Vec::new(),
            seq: 0,
            mtu: usize::from(res.link.mtu).max(1),
            hello_ack: res.hello_ack,
            link_param: res.link,
        })
    }

    /// Queue one frame for transmission.
    fn send(&mut self, msg: MsgType, payload: Vec<u8>) -> R<()> {
        let f = Frame::new(msg.id(), msg.channel().id(), self.seq, payload);
        self.seq = self.seq.wrapping_add(1);
        f.encode(&mut self.pending).map_err(ClientError::Frame)
    }

    fn flush(&mut self) -> R<()> {
        while !self.pending.is_empty() {
            match self.link.send(&self.pending) {
                Ok(0) => break,
                Ok(n) => {
                    self.pending.drain(..n);
                }
                Err(LinkError::WouldBlock) => std::thread::sleep(Duration::from_millis(1)),
                Err(e) => return Err(ClientError::Io(e.to_string())),
            }
        }
        Ok(())
    }

    /// One non-blocking receive batch → decoded frames into `ready`.
    /// With `watch_marker`, the S8.handoff LOG_EVENT ends frame decoding
    /// mid-chunk: the device emits it as its last GL-Link frame before the
    /// guest jump, so every byte after it is raw guest UART — saved to
    /// `rx_raw` instead of being fed to the frame decoder (docs/07-gl-link-and-host-tools.md).
    fn pump(&mut self, watch_marker: bool) -> R<()> {
        let mut buf = [0u8; 1024];
        match self.link.recv(&mut buf) {
            Ok(0) | Err(LinkError::WouldBlock) => Ok(()),
            Ok(n) => {
                for (i, &b) in buf[..n].iter().enumerate() {
                    // Skip undecodable frames — UART noise resyncs on the
                    // next 0x00 (docs/07-gl-link-and-host-tools.md); it must not kill the session.
                    if let Some(Ok(f)) = self.dec.feed(b) {
                        let marker = watch_marker && Self::is_handoff_marker(&f);
                        if marker {
                            self.rx_raw.extend_from_slice(&buf[i + 1..n]);
                        }
                        self.ready.push_back(f);
                        if marker {
                            return Ok(());
                        }
                    }
                }
                Ok(())
            }
            Err(e) => Err(ClientError::Io(e.to_string())),
        }
    }

    /// True when `f` is the device's S8 handoff marker LOG_EVENT.
    fn is_handoff_marker(f: &Frame) -> bool {
        MsgType::from_id(f.type_)
            .filter(|m| *m == MsgType::LogEvent && m.channel().id() == f.chan)
            .and_then(|_| LogEvent::decode(&f.payload).ok())
            .is_some_and(|e| e.text.windows(10).any(|w| w == b"S8.handoff"))
    }

    fn is_nak(f: &Frame) -> bool {
        f.type_ == MsgType::FileNak.id() && f.chan == MsgType::FileNak.channel().id()
    }

    fn nak_error(f: &Frame) -> ClientError {
        match FileNak::decode(&f.payload) {
            Ok(n) => ClientError::Nak {
                id: n.id,
                reason: n.reason,
                text: String::from_utf8_lossy(&n.text).into_owned(),
            },
            Err(_) => ClientError::Protocol("bad FILE_NAK payload"),
        }
    }

    /// Send `msg`/`payload`, then wait up to `timeout` for a frame whose type
    /// is in `expect`. `ERROR` replies surface as [`ClientError::Remote`];
    /// unrelated frames are deferred for [`Self::pump_events`].
    pub fn transact(
        &mut self,
        msg: MsgType,
        payload: Vec<u8>,
        expect: &[MsgType],
        timeout: Duration,
    ) -> R<Frame> {
        self.send(msg, payload)?;
        self.flush()?;
        let deadline = Instant::now() + timeout;
        loop {
            while let Some(f) = self.ready.pop_front() {
                let known = MsgType::from_id(f.type_).filter(|m| m.channel().id() == f.chan);
                match known {
                    Some(MsgType::Error) => {
                        let e = ErrorMsg::decode(&f.payload).map_err(ClientError::Payload)?;
                        return Err(ClientError::Remote(e.code));
                    }
                    Some(m) if expect.contains(&m) => return Ok(f),
                    _ => self.deferred.push_back(f),
                }
            }
            if Instant::now() >= deadline {
                return Err(ClientError::Timeout);
            }
            self.pump(false)?;
            if self.ready.is_empty() {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }

    /// `SESSION_OPEN` → first `SESSION_STATE` (docs/07-gl-link-and-host-tools.md).
    pub fn open_session(&mut self, req: &SessionOpen, timeout: Duration) -> R<SessionStateMsg> {
        let f = self.transact(
            MsgType::SessionOpen,
            req.encode(),
            &[MsgType::SessionState],
            timeout,
        )?;
        SessionStateMsg::decode(&f.payload).map_err(ClientError::Payload)
    }

    /// `SESSION_CLOSE` (both directions — docs/07-gl-link-and-host-tools.md).
    pub fn close_session(&mut self, reason: u8, text: &str) -> R<()> {
        let c = SessionClose {
            reason,
            text: text.as_bytes().to_vec(),
        };
        self.send(MsgType::SessionClose, c.encode())?;
        self.flush()
    }

    /// Consume the client and return the raw transport. Used after
    /// `SESSION_CLOSE`: the device hands off to the guest (docs/01-architecture.md S8) and
    /// the UART carries the kernel's raw console — no longer GL-Link frames.
    /// Raw bytes captured after the S8 handoff marker (guest UART).
    pub fn take_rx_raw(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.rx_raw)
    }

    pub fn into_link(self) -> Box<dyn ByteLink + Send> {
        self.link
    }

    /// Upload `data` as GL-Link file `id`/`role`: `FILE_BEGIN` (with the
    /// SHA-256 digest, docs/07-gl-link-and-host-tools.md) → stop-and-wait `FILE_CHUNK`s sized to
    /// the negotiated MTU → `FILE_END`. Any `FILE_NAK` aborts with
    /// [`ClientError::Nak`].
    pub fn upload_file(&mut self, id: u32, role: u8, data: &[u8], timeout: Duration) -> R<()> {
        let begin = FileBegin {
            id,
            role,
            size: data.len() as u64,
            sha256: gl_core::sha256(data),
        };
        let f = self.transact(
            MsgType::FileBegin,
            begin.encode(),
            &[MsgType::FileAck, MsgType::FileNak, MsgType::FileSkip],
            timeout,
        )?;
        if Self::is_nak(&f) {
            return Err(Self::nak_error(&f));
        }
        //  hash-skip: the device already staged this exact file.
        if f.type_ == MsgType::FileSkip.id() {
            return Ok(());
        }
        let ack = FileAck::decode(&f.payload).map_err(ClientError::Payload)?;
        if ack.id != id {
            return Err(ClientError::Protocol("FILE_ACK id mismatch after BEGIN"));
        }

        // FILE_CHUNK payload = u32 id + u64 offset + data → keep the whole
        // frame under the negotiated MTU.
        let chunk_cap = self.mtu.saturating_sub(12).max(1);
        let mut offset = 0u64;
        while offset < data.len() as u64 {
            let start = offset as usize;
            let end = (start + chunk_cap).min(data.len());
            // : try an LZ4 block per chunk; send FILE_CHUNK_Z only when
            // it actually shrinks the payload, else plain FILE_CHUNK.
            let raw = &data[start..end];
            let z = gl_link::lz4::compress_block(raw);
            // FILE_CHUNK_Z header is 16 B (vs 12 for FILE_CHUNK) — only use
            // it when the compressed frame still fits the negotiated MTU.
            let z_fits = z.len() + 16 <= self.mtu;
            let (mtype, payload) = if z.len() < raw.len() && z_fits {
                (
                    MsgType::FileChunkZ,
                    FileChunkZ {
                        id,
                        offset,
                        raw_len: raw.len() as u32,
                        data: z,
                    }
                    .encode(),
                )
            } else {
                (
                    MsgType::FileChunk,
                    FileChunk {
                        id,
                        offset,
                        data: raw.to_vec(),
                    }
                    .encode(),
                )
            };
            let f = self.transact(
                mtype,
                payload,
                &[MsgType::FileAck, MsgType::FileNak],
                timeout,
            )?;
            if Self::is_nak(&f) {
                return Err(Self::nak_error(&f));
            }
            let ack = FileAck::decode(&f.payload).map_err(ClientError::Payload)?;
            let want = offset + (end - start) as u64;
            if ack.id != id || ack.next_offset != want {
                return Err(ClientError::Protocol("FILE_ACK offset mismatch"));
            }
            offset = want;
        }

        let f = self.transact(
            MsgType::FileEnd,
            FileEnd { id }.encode(),
            &[MsgType::FileAck, MsgType::FileNak],
            timeout,
        )?;
        if Self::is_nak(&f) {
            return Err(Self::nak_error(&f));
        }
        Ok(())
    }

    /// Console/log/state pump (docs/07-gl-link-and-host-tools.md `gl console`): raw `CONSOLE_DATA`
    /// bytes go to `console`, decoded `LOG_EVENT`/`SESSION_STATE` lines to
    /// `log`. Returns `Ok(true)` when the peer sent `SESSION_CLOSE`.
    pub fn pump_events(
        &mut self,
        dur: Duration,
        console: &mut dyn Write,
        log: &mut dyn Write,
    ) -> R<bool> {
        self.pump_events_stop(dur, console, log, None, true)
    }

    /// [`Self::pump_events`] with two post-close knobs for `gl run`:
    /// - `stop`: early-exit flag, checked between receive batches — at most
    ///   the bytes sharing the marker's own recv chunk can be frame-decoded.
    /// - `close_ends=false`: a received `SESSION_CLOSE` is logged but does
    ///   NOT end the pump — `gl run` already sent its close, so the reply
    ///   must not cut the telemetry/marker drain short.
    pub fn pump_events_stop(
        &mut self,
        dur: Duration,
        console: &mut dyn Write,
        log: &mut dyn Write,
        stop: Option<&std::sync::atomic::AtomicBool>,
        close_ends: bool,
    ) -> R<bool> {
        let deadline = Instant::now() + dur;
        loop {
            while let Some(f) = self.deferred.pop_front() {
                if self.handle_event(&f, console, log)? && close_ends {
                    return Ok(true);
                }
            }
            self.pump(stop.is_some())?;
            while let Some(f) = self.ready.pop_front() {
                if self.handle_event(&f, console, log)? && close_ends {
                    return Ok(true);
                }
            }
            if stop.is_some_and(|s| s.load(std::sync::atomic::Ordering::Relaxed)) {
                return Ok(false);
            }
            if Instant::now() >= deadline {
                return Ok(false);
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Dispatch one event frame; `Ok(true)` = session closed remotely.
    fn handle_event(&self, f: &Frame, console: &mut dyn Write, log: &mut dyn Write) -> R<bool> {
        let io = |e: std::io::Error| ClientError::Io(e.to_string());
        match MsgType::from_id(f.type_).filter(|m| m.channel().id() == f.chan) {
            Some(MsgType::ConsoleData) => {
                console.write_all(&f.payload).map_err(io)?;
                console.flush().map_err(io)?;
            }
            Some(MsgType::LogEvent) => {
                let e = LogEvent::decode(&f.payload).map_err(ClientError::Payload)?;
                writeln!(
                    log,
                    "[{:>9}us s{} {}] {}",
                    e.ts_us,
                    e.stage,
                    level_name(e.level),
                    String::from_utf8_lossy(&e.text)
                )
                .map_err(io)?;
            }
            Some(MsgType::SessionState) => {
                let s = SessionStateMsg::decode(&f.payload).map_err(ClientError::Payload)?;
                writeln!(
                    log,
                    "[state {} stage {} @{}ms] {}",
                    s.state,
                    s.stage,
                    s.ts_ms,
                    String::from_utf8_lossy(&s.detail)
                )
                .map_err(io)?;
            }
            Some(MsgType::SessionClose) => {
                let c = SessionClose::decode(&f.payload).map_err(ClientError::Payload)?;
                writeln!(
                    log,
                    "[session close reason {}] {}",
                    c.reason,
                    String::from_utf8_lossy(&c.text)
                )
                .map_err(io)?;
                return Ok(true);
            }
            Some(MsgType::Error) => {
                let e = ErrorMsg::decode(&f.payload).map_err(ClientError::Payload)?;
                return Err(ClientError::Remote(e.code));
            }
            _ => {}
        }
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gl_link::handshake::{DeviceHandshake, DeviceInfo, device_link};
    use gl_link::payload::{
        CAP_CONSOLE, CAP_FILE, CAP_SESSION, CLOSE_NORMAL, MATURITY_TESTED, ROLE_KERNEL, STAGE_S7,
        STATE_RUNNING,
    };
    use std::io::Read;
    use std::net::{TcpListener, TcpStream};
    use std::sync::mpsc;

    /// Test-side `ByteLink` over an accepted TCP socket.
    struct SockLink(TcpStream);
    impl ByteLink for SockLink {
        fn send(&mut self, b: &[u8]) -> Result<usize, LinkError> {
            self.0.write(b).map_err(|_| LinkError::Io)
        }
        fn recv(&mut self, b: &mut [u8]) -> Result<usize, LinkError> {
            match self.0.read(b) {
                Ok(0) => Err(LinkError::Closed),
                Ok(n) => Ok(n),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => Err(LinkError::WouldBlock),
                Err(_) => Err(LinkError::Io),
            }
        }
        fn mtu(&self) -> usize {
            MTU_DEFAULT
        }
    }

    fn dev_send(link: &mut SockLink, seq: &mut u16, msg: MsgType, payload: Vec<u8>) {
        let f = Frame::new(msg.id(), msg.channel().id(), *seq, payload);
        *seq = seq.wrapping_add(1);
        let mut wire = Vec::new();
        f.encode(&mut wire).unwrap();
        link.0.write_all(&wire).unwrap();
    }

    /// Minimal conforming device: handshake, then answers SESSION_OPEN
    /// FILE_* and emits one console + one log line.
    fn fake_device(listener: TcpListener, done: mpsc::Sender<()>) {
        let (stream, _) = listener.accept().unwrap();
        stream.set_nonblocking(true).unwrap();
        let mut link = SockLink(stream);
        let mut hs = DeviceHandshake::new(
            DeviceInfo {
                device_id: [7; 16],
                profile_hash: [3; 32],
                maturity: MATURITY_TESTED,
                caps: CAP_CONSOLE | CAP_FILE | CAP_SESSION,
            },
            device_link(),
        );
        let mut dec = Decoder::new(MTU_DEFAULT * 2);
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut seq = 0u16;
        // Phase 1: handshake. Once Done, STOP polling it — its decoder would
        // otherwise keep eating session frames it doesn't understand.
        while hs.result().is_none() && Instant::now() < deadline {
            let _ = hs.poll(&mut link, now_ms());
            std::thread::sleep(Duration::from_millis(1));
        }
        // The Done transition queues the LINK_PARAM reply but only a later
        // poll flushes it — flush explicitly before phase 2 takes the stream.
        for _ in 0..3 {
            let _ = hs.flush_pending(&mut link);
            std::thread::sleep(Duration::from_millis(1));
        }
        // Phase 2: session frames.
        while Instant::now() < deadline {
            let mut buf = [0u8; 512];
            if let Ok(n) = link.recv(&mut buf) {
                for &b in &buf[..n] {
                    if let Some(Ok(f)) = dec.feed(b) {
                        let m = MsgType::from_id(f.type_).unwrap_or(MsgType::Error);
                        match m {
                            MsgType::SessionOpen => {
                                let s = SessionStateMsg {
                                    state: STATE_RUNNING,
                                    stage: STAGE_S7,
                                    ts_ms: 1,
                                    detail: b"guest up".to_vec(),
                                };
                                dev_send(&mut link, &mut seq, MsgType::SessionState, s.encode());
                                dev_send(
                                    &mut link,
                                    &mut seq,
                                    MsgType::ConsoleData,
                                    b"hello-console\n".to_vec(),
                                );
                                let l = LogEvent {
                                    ts_us: 5,
                                    stage: STAGE_S7,
                                    level: payload::LOG_INFO,
                                    text: b"boot ok".to_vec(),
                                };
                                dev_send(&mut link, &mut seq, MsgType::LogEvent, l.encode());
                            }
                            MsgType::FileBegin => {
                                let b = FileBegin::decode(&f.payload).unwrap();
                                dev_send(
                                    &mut link,
                                    &mut seq,
                                    MsgType::FileAck,
                                    FileAck {
                                        id: b.id,
                                        next_offset: 0,
                                    }
                                    .encode(),
                                );
                            }
                            MsgType::FileChunk => {
                                let c = FileChunk::decode(&f.payload).unwrap();
                                dev_send(
                                    &mut link,
                                    &mut seq,
                                    MsgType::FileAck,
                                    FileAck {
                                        id: c.id,
                                        next_offset: c.offset + c.data.len() as u64,
                                    }
                                    .encode(),
                                );
                            }
                            MsgType::FileChunkZ => {
                                let c = FileChunkZ::decode(&f.payload).unwrap();
                                // Verify the LZ4 payload actually decodes.
                                assert_eq!(
                                    gl_link::lz4::decompress_block(&c.data, c.raw_len as usize)
                                        .unwrap()
                                        .len(),
                                    c.raw_len as usize
                                );
                                dev_send(
                                    &mut link,
                                    &mut seq,
                                    MsgType::FileAck,
                                    FileAck {
                                        id: c.id,
                                        next_offset: c.offset + c.raw_len as u64,
                                    }
                                    .encode(),
                                );
                            }
                            MsgType::FileEnd => {
                                let e = FileEnd::decode(&f.payload).unwrap();
                                dev_send(
                                    &mut link,
                                    &mut seq,
                                    MsgType::FileAck,
                                    FileAck {
                                        id: e.id,
                                        next_offset: u64::MAX,
                                    }
                                    .encode(),
                                );
                            }
                            MsgType::SessionClose => {
                                let c = SessionClose {
                                    reason: CLOSE_NORMAL,
                                    text: b"bye".to_vec(),
                                };
                                dev_send(&mut link, &mut seq, MsgType::SessionClose, c.encode());
                                let _ = done.send(());
                                return;
                            }
                            _ => {}
                        }
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn session_open_upload_and_console() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (done_tx, done_rx) = mpsc::channel();
        let dev = std::thread::spawn(move || fake_device(listener, done_tx));

        let mut client = LinkClient::connect(
            &format!("tcp:127.0.0.1:{port}"),
            CAP_CONSOLE | CAP_FILE | CAP_SESSION,
            Duration::from_secs(10),
        )
        .expect("connect+handshake");
        assert_eq!(client.hello_ack.device_id, [7; 16]);

        let st = client
            .open_session(
                &SessionOpen {
                    session_id: [0x33; 16],
                    exposure: payload::EXP_M1,
                    on_full: payload::ONFULL_ENOSPC,
                    guard_levels: vec![payload::GUARD_G1],
                    verify_scope: vec![b"boot".to_vec()],
                    cmdline: b"console=ttyAMA0".to_vec(),
                },
                Duration::from_secs(5),
            )
            .expect("session open");
        assert_eq!(st.state, STATE_RUNNING);

        // >1 chunk to exercise the stop-and-wait loop.
        let data = vec![0xABu8; 3000];
        client
            .upload_file(1, ROLE_KERNEL, &data, Duration::from_secs(10))
            .expect("upload");

        let mut con = Vec::new();
        let mut log = Vec::new();
        let closed = client
            .pump_events(Duration::from_millis(800), &mut con, &mut log)
            .expect("pump");
        assert!(String::from_utf8_lossy(&con).contains("hello-console"));
        assert!(String::from_utf8_lossy(&log).contains("boot ok"));
        assert!(!closed);

        client
            .close_session(CLOSE_NORMAL, "test done")
            .expect("close");
        done_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("device saw close");
        dev.join().unwrap();
    }
}
