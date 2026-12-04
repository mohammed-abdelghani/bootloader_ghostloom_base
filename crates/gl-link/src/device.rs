//! GL-Link device session (docs/07-gl-link-and-host-tools.md, docs/01-architecture.md S3–S5 on the wire).
//!
//! Poll-driven state machine over any [`ByteLink`]: `DeviceHandshake` until
//! `LINK_PARAM` is agreed, then `SESSION_OPEN` → `FILE_*` staging into a
//! caller-supplied [`ImageSink`] → `SESSION_CLOSE`. Generic so host tests can
//! drive it with in-memory links; the board wires a RAM sink at the profile
//! `image_addrs`.
//!
//! `CONSOLE_DATA` from the host is echoed to the early console for now —
//! guest stdin plumbing lands with the S8 handoff.

use crate::frame::{Decoder, Frame, FrameError, MTU_DEFAULT};
use crate::handshake::{DeviceHandshake, DeviceInfo, HandshakeError, device_link};
use crate::msgs::MsgType;
use crate::payload::{
    self, Counter, FileAck, FileBegin, FileChunk, FileChunkZ, FileEnd, FileNak, FileSkip, Hello,
    PayloadError, SessionClose, SessionOpen, SessionStateMsg,
};
use alloc::vec::Vec;
use gl_hal::{ByteLink, Console, LinkError};

/// `FILE_NAK` reason codes (docs/07-gl-link-and-host-tools.md leaves `reason` implementation-
/// defined; these are the provisional assignment).
pub const NAK_BAD_ROLE: u8 = 1;
pub const NAK_TOO_BIG: u8 = 2;
pub const NAK_BAD_OFFSET: u8 = 3;
pub const NAK_BUSY: u8 = 4;
pub const NAK_SHA: u8 = 5;

/// Where received images land. The firmware impl writes guest RAM at the
/// profile `image_addrs`; tests use an in-memory sink.
pub trait ImageSink {
    /// Accept a new file; reject with a `FILE_NAK` reason + text.
    fn begin(&mut self, id: u32, role: u8, size: u64) -> Result<(), (u8, &'static str)>;
    /// Write `data` at `offset`; must return the next expected offset.
    fn write(&mut self, id: u32, offset: u64, data: &[u8]) -> Result<u64, (u8, &'static str)>;
    /// All bytes received; the session has already verified the sha256.
    fn end(&mut self, id: u32) -> Result<(), (u8, &'static str)>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Handshake,
    AwaitOpen,
    Open,
    Done,
}

struct RxFile {
    id: u32,
    // Kept for the session manifest (docs/07-gl-link-and-host-tools.md): role distinguishes kernel
    // DTB / initrd payloads when the manifest is emitted after the session.
    #[allow(dead_code)]
    role: u8,
    size: u64,
    sha256: [u8; 32],
    next: u64,
    hasher: crate::sha256::Sha256,
}

/// The device-side session. One per boot; `poll` until [`Self::is_done`].
pub struct DeviceSession<S: ImageSink> {
    hs: DeviceHandshake,
    dec: Decoder,
    out: Vec<u8>,
    seq: u16,
    phase: Phase,
    sink: S,
    files: Vec<RxFile>,
    /// The accepted SESSION_OPEN (cmdline/exposure/guards for S5–S7).
    pub session: Option<SessionOpen>,
    /// SESSION_CLOSE reason (docs/07-gl-link-and-host-tools.md); `None` until the peer closes.
    close_reason: Option<u8>,
    /// Debug-channel payloads received while `Open` (docs/07-gl-link-and-host-tools.md channel
    /// 5). Drained by the firmware link runner — debug opcodes are
    /// device-side policy, not session protocol.
    pub debug_rx: Vec<Vec<u8>>,
    /// Completed files this session: id → sha256 ( hash-skip). A
    /// repeated FILE_BEGIN with the same pair gets FILE_SKIP.
    done_files: alloc::collections::BTreeMap<u32, [u8; 32]>,
}

/// Why `poll` failed (transport/decode only — protocol naks are replies).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionError {
    Link(LinkError),
    Frame(FrameError),
    Payload(PayloadError),
    Handshake(HandshakeError),
}

impl core::fmt::Display for SessionError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Link(e) => write!(f, "link: {e}"),
            Self::Frame(e) => write!(f, "frame: {e}"),
            Self::Payload(e) => write!(f, "payload: {e}"),
            Self::Handshake(e) => write!(f, "handshake: {e}"),
        }
    }
}

impl From<LinkError> for SessionError {
    fn from(e: LinkError) -> Self {
        Self::Link(e)
    }
}
impl From<FrameError> for SessionError {
    fn from(e: FrameError) -> Self {
        Self::Frame(e)
    }
}
impl From<PayloadError> for SessionError {
    fn from(e: PayloadError) -> Self {
        Self::Payload(e)
    }
}
impl From<HandshakeError> for SessionError {
    fn from(e: HandshakeError) -> Self {
        Self::Handshake(e)
    }
}

type R<T> = Result<T, SessionError>;

impl<S: ImageSink> DeviceSession<S> {
    pub fn new(info: DeviceInfo, sink: S) -> Self {
        Self {
            hs: DeviceHandshake::new(info, device_link()),
            dec: Decoder::new(MTU_DEFAULT * 2),
            out: Vec::new(),
            seq: 0,
            phase: Phase::Handshake,
            sink,
            files: Vec::new(),
            session: None,
            close_reason: None,
            debug_rx: Vec::new(),
            done_files: alloc::collections::BTreeMap::new(),
        }
    }

    pub fn is_done(&self) -> bool {
        self.phase == Phase::Done
    }

    /// The SESSION_CLOSE reason once the session ended; `None` while open.
    pub fn close_reason(&self) -> Option<u8> {
        self.close_reason
    }

    /// The image sink (staged files) for post-session handoff prep.
    pub fn sink(&self) -> &S {
        &self.sink
    }

    /// One poll step: flush queued frames, drive the handshake or the
    /// session decoder, dispatch complete frames. Never blocks.
    pub fn poll(&mut self, link: &mut dyn ByteLink, console: &mut dyn Console) -> R<()> {
        self.flush(link)?;
        match self.phase {
            Phase::Handshake => {
                self.hs.poll(link, 0)?;
                if self.hs.result().is_some() {
                    // The LINK_PARAM reply was only queued on the Done
                    // transition — push it out before our decoder takes over.
                    self.hs.flush_pending(link)?;
                    self.phase = Phase::AwaitOpen;
                    // No emit_log here: a frame sent in the same instant as
                    // the handshake completion is consumed by the peer's
                    // handshake decoder — session traffic starts at
                    // SESSION_OPEN (SESSION_STATE reply).
                }
            }
            _ => self.pump(link, console)?,
        }
        Ok(())
    }

    /// Queue a device→host frame (session state, acks, console, logs).
    fn queue(&mut self, msg: MsgType, payload: Vec<u8>) -> R<()> {
        let f = Frame::new(msg.id(), msg.channel().id(), self.seq, payload);
        self.seq = self.seq.wrapping_add(1);
        f.encode(&mut self.out)?;
        Ok(())
    }

    fn flush(&mut self, link: &mut dyn ByteLink) -> R<()> {
        while !self.out.is_empty() {
            match link.send(&self.out) {
                Ok(0) => break,
                Ok(n) => {
                    self.out.drain(..n);
                }
                Err(LinkError::WouldBlock) => break,
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }

    fn pump(&mut self, link: &mut dyn ByteLink, console: &mut dyn Console) -> R<()> {
        let mut buf = [0u8; 512];
        loop {
            match link.recv(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    for &b in &buf[..n] {
                        // Skip undecodable frames — UART noise resyncs on the
                        // next 0x00 (docs/07-gl-link-and-host-tools.md); it must not kill the session.
                        if let Some(Ok(f)) = self.dec.feed(b) {
                            self.dispatch(&f, console)?;
                        }
                    }
                }
                Err(LinkError::WouldBlock) => break,
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }

    fn emit_state(&mut self, state: u8, stage: u8, detail: &[u8]) -> R<()> {
        let s = SessionStateMsg {
            state,
            stage,
            ts_ms: 0,
            detail: detail.to_vec(),
        };
        self.queue(MsgType::SessionState, s.encode())
    }

    #[allow(dead_code)]
    fn emit_log(&mut self, stage: u8, level: u8, text: &[u8]) -> R<()> {
        self.push_log(0, stage, level, text)
    }

    /// Queue one LOG_EVENT frame (docs/07-gl-link-and-host-tools.md). Public so the board link
    /// runner can stream the Black Box ring after the session ends but
    /// before the UART becomes the guest's (docs/02-components.md, docs/07-gl-link-and-host-tools.md).
    pub fn push_log(&mut self, ts_us: u64, stage: u8, level: u8, text: &[u8]) -> R<()> {
        let l = payload::LogEvent {
            ts_us,
            stage,
            level,
            text: text.to_vec(),
        };
        self.queue(MsgType::LogEvent, l.encode())
    }

    /// Queue one SESSION_STATE frame (docs/07-gl-link-and-host-tools.md). Public so the board
    /// link runner can report session states the dispatcher does not own —
    /// VERIFY/CLEAN/TAMPERED from the storage verify path (docs/01-architecture.md).
    pub fn push_state(&mut self, state: u8, stage: u8, detail: &[u8]) -> R<()> {
        let s = SessionStateMsg {
            state,
            stage,
            ts_ms: 0,
            detail: detail.to_vec(),
        };
        self.queue(MsgType::SessionState, s.encode())
    }

    fn nak(&mut self, id: u32, reason: u8, text: &str) -> R<()> {
        let n = FileNak {
            id,
            reason,
            text: text.as_bytes().to_vec(),
        };
        self.queue(MsgType::FileNak, n.encode())
    }

    fn dispatch(&mut self, f: &Frame, _console: &mut dyn Console) -> R<()> {
        let msg = match MsgType::from_id(f.type_).filter(|m| m.channel().id() == f.chan) {
            Some(m) => m,
            None => return Ok(()),
        };
        match (self.phase, msg) {
            (Phase::AwaitOpen, MsgType::Hello) => {
                // Reconnect before SESSION_OPEN (e.g. a dropped `gl
                // console`): the session decoder ate the frame, so feed the
                // decoded hello to a fresh handshake and go back to
                // Handshake (docs/07-gl-link-and-host-tools.md resync).
                let h = Hello::decode(&f.payload)?;
                self.hs.accept_hello(&h)?;
                self.phase = Phase::Handshake;
                self.session = None;
                self.files.clear();
                self.done_files.clear();
                self.close_reason = None;
            }
            (Phase::AwaitOpen, MsgType::SessionOpen) => {
                let req = SessionOpen::decode(&f.payload)?;
                self.session = Some(req);
                self.phase = Phase::Open;
                self.emit_state(payload::STATE_ARMED, payload::STAGE_S3, b"session open")?;
            }
            (Phase::Open, MsgType::FileBegin) => self.on_file_begin(&f.payload)?,
            (Phase::Open, MsgType::FileChunk) => self.on_file_chunk(&f.payload)?,
            (Phase::Open, MsgType::FileChunkZ) => self.on_file_chunk_z(&f.payload)?,
            (Phase::Open, MsgType::FileEnd) => self.on_file_end(&f.payload)?,
            (Phase::Open, MsgType::Ping) => {
                let c = Counter::decode(&f.payload)?;
                self.queue(MsgType::Pong, c.encode())?;
            }
            // Host console input is NOT echoed to the wire — raw bytes would
            // corrupt COBS framing; guest stdin plumbing lands with S8.
            (Phase::Open, MsgType::ConsoleData) => {}
            // Debug channel (docs/07-gl-link-and-host-tools.md ch.5): payloads are opaque here —
            // the firmware runner drains `debug_rx` and applies device-side
            // policy (e.g. panic injection for conformance C-11).
            (Phase::Open, MsgType::DebugPacket) => {
                self.debug_rx.push(f.payload.clone());
            }
            (_, MsgType::SessionClose) => {
                let c = SessionClose::decode(&f.payload)?;
                self.close_reason = Some(c.reason);
                let reply = SessionClose {
                    reason: payload::CLOSE_NORMAL,
                    text: c.text.clone(),
                };
                self.queue(MsgType::SessionClose, reply.encode())?;
                self.phase = Phase::Done;
            }
            _ => {}
        }
        Ok(())
    }

    fn on_file_begin(&mut self, payload: &[u8]) -> R<()> {
        let b = FileBegin::decode(payload)?;
        //  hash-skip: identical id+sha256 already staged this session.
        if self.done_files.get(&b.id) == Some(&b.sha256) {
            let skip = FileSkip { id: b.id };
            return self.queue(MsgType::FileSkip, skip.encode());
        }
        match self.sink.begin(b.id, b.role, b.size) {
            Ok(()) => {
                self.files.push(RxFile {
                    id: b.id,
                    role: b.role,
                    size: b.size,
                    sha256: b.sha256,
                    next: 0,
                    hasher: crate::sha256::Sha256::new(),
                });
                let ack = FileAck {
                    id: b.id,
                    next_offset: 0,
                };
                self.queue(MsgType::FileAck, ack.encode())
            }
            Err((reason, text)) => self.nak(b.id, reason, text),
        }
    }

    fn file_mut(&mut self, id: u32) -> Option<&mut RxFile> {
        self.files.iter_mut().find(|f| f.id == id)
    }

    fn on_file_chunk(&mut self, payload: &[u8]) -> R<()> {
        let c = FileChunk::decode(payload)?;
        // Validate against the tracked offset first (immutable borrow), then
        // release it before touching the sink.
        let bad = match self.files.iter().find(|f| f.id == c.id) {
            Some(f) if c.offset == f.next && f.next + c.data.len() as u64 <= f.size => None,
            Some(_) => Some("offset out of order"),
            None => Some("unknown file id"),
        };
        if let Some(text) = bad {
            return self.nak(c.id, NAK_BAD_OFFSET, text);
        }
        match self.sink.write(c.id, c.offset, &c.data) {
            Ok(next) => {
                if let Some(f) = self.file_mut(c.id) {
                    f.hasher.update(&c.data);
                    f.next = next;
                }
                let ack = FileAck {
                    id: c.id,
                    next_offset: next,
                };
                self.queue(MsgType::FileAck, ack.encode())
            }
            Err((reason, text)) => self.nak(c.id, reason, text),
        }
    }

    fn on_file_end(&mut self, payload: &[u8]) -> R<()> {
        let e = FileEnd::decode(payload)?;
        let Some(pos) = self.files.iter().position(|f| f.id == e.id) else {
            return self.nak(e.id, NAK_BAD_OFFSET, "unknown file id");
        };
        let (sha256, size, complete) = {
            let f = &self.files[pos];
            (f.sha256, f.size, f.next == f.size)
        };
        if !complete {
            return self.nak(e.id, NAK_BAD_OFFSET, "short file");
        }
        let file = self.files.remove(pos);
        if file.hasher.finalize() != sha256 {
            return self.nak(e.id, NAK_SHA, "sha256 mismatch");
        }
        match self.sink.end(e.id) {
            Ok(()) => {
                self.done_files.insert(e.id, sha256);
                let ack = FileAck {
                    id: e.id,
                    next_offset: size,
                };
                self.queue(MsgType::FileAck, ack.encode())
            }
            Err((reason, text)) => self.nak(e.id, reason, text),
        }
    }

    /// : `FILE_CHUNK_Z` — LZ4-block payload covering `raw_len` bytes at
    /// `offset`. Decompressed then fed through the same offset-checked write
    /// path as `FILE_CHUNK`.
    fn on_file_chunk_z(&mut self, payload: &[u8]) -> R<()> {
        let c = FileChunkZ::decode(payload)?;
        let raw = match crate::lz4::decompress_block(&c.data, c.raw_len as usize) {
            Ok(v) if v.len() == c.raw_len as usize => v,
            _ => return self.nak(c.id, NAK_BAD_OFFSET, "bad compressed chunk"),
        };
        // Same offset/order validation as on_file_chunk.
        let bad = match self.files.iter().find(|f| f.id == c.id) {
            Some(f) if c.offset == f.next && f.next + raw.len() as u64 <= f.size => None,
            Some(_) => Some("offset out of order"),
            None => Some("unknown file id"),
        };
        if let Some(text) = bad {
            return self.nak(c.id, NAK_BAD_OFFSET, text);
        }
        match self.sink.write(c.id, c.offset, &raw) {
            Ok(next) => {
                if let Some(f) = self.file_mut(c.id) {
                    f.hasher.update(&raw);
                    f.next = next;
                }
                let ack = FileAck {
                    id: c.id,
                    next_offset: next,
                };
                self.queue(MsgType::FileAck, ack.encode())
            }
            Err((reason, text)) => self.nak(c.id, reason, text),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::handshake::HostHandshake;
    use crate::payload::{CAP_CONSOLE, CAP_FILE, CAP_SESSION, MATURITY_TESTED};
    use alloc::collections::BTreeMap;
    use alloc::collections::VecDeque;
    use alloc::vec;

    struct QueueLink {
        rx: VecDeque<u8>,
        tx: VecDeque<u8>,
    }
    impl QueueLink {
        fn new() -> Self {
            Self {
                rx: VecDeque::new(),
                tx: VecDeque::new(),
            }
        }
    }
    impl ByteLink for QueueLink {
        fn send(&mut self, b: &[u8]) -> Result<usize, LinkError> {
            self.tx.extend(b.iter().copied());
            Ok(b.len())
        }
        fn recv(&mut self, b: &mut [u8]) -> Result<usize, LinkError> {
            if self.rx.is_empty() {
                return Err(LinkError::WouldBlock);
            }
            let n = b.len().min(self.rx.len());
            for s in &mut b[..n] {
                *s = self.rx.pop_front().unwrap_or(0);
            }
            Ok(n)
        }
        fn mtu(&self) -> usize {
            MTU_DEFAULT
        }
    }
    struct NullConsole;
    impl Console for NullConsole {
        fn write(&mut self, _b: &[u8]) {}
        fn read(&mut self, _b: &mut [u8]) -> usize {
            0
        }
    }

    #[derive(Default)]
    struct VecSink {
        files: BTreeMap<u32, (u8, Vec<u8>)>,
    }
    impl ImageSink for VecSink {
        fn begin(&mut self, id: u32, role: u8, _size: u64) -> Result<(), (u8, &'static str)> {
            self.files.insert(id, (role, Vec::new()));
            Ok(())
        }
        fn write(&mut self, id: u32, offset: u64, data: &[u8]) -> Result<u64, (u8, &'static str)> {
            let Some((_, buf)) = self.files.get_mut(&id) else {
                return Err((NAK_BAD_OFFSET, "unknown id"));
            };
            if offset as usize != buf.len() {
                return Err((NAK_BAD_OFFSET, "gap"));
            }
            buf.extend_from_slice(data);
            Ok(offset + data.len() as u64)
        }
        fn end(&mut self, id: u32) -> Result<(), (u8, &'static str)> {
            if self.files.contains_key(&id) {
                Ok(())
            } else {
                Err((NAK_BAD_OFFSET, "unknown id"))
            }
        }
    }

    fn info() -> DeviceInfo {
        DeviceInfo {
            device_id: [9; 16],
            profile_hash: [3; 32],
            maturity: MATURITY_TESTED,
            caps: CAP_CONSOLE | CAP_FILE | CAP_SESSION,
        }
    }

    fn pump_pair(
        dev: &mut DeviceSession<VecSink>,
        host: &mut HostHandshake,
        dl: &mut QueueLink,
        hl: &mut QueueLink,
        console: &mut NullConsole,
    ) {
        dev.poll(dl, console).unwrap();
        host.poll(hl, 0).unwrap();
        hl.rx.append(&mut dl.tx);
        dl.rx.append(&mut hl.tx);
    }

    /// Host-side helpers mirroring the client: encode + send one frame.
    fn host_send(hl: &mut QueueLink, seq: &mut u16, msg: MsgType, payload: Vec<u8>) {
        let f = Frame::new(msg.id(), msg.channel().id(), *seq, payload);
        *seq = seq.wrapping_add(1);
        let mut w = Vec::new();
        f.encode(&mut w).unwrap();
        hl.tx.extend(w);
    }

    /// Drain every complete frame currently queued on the host side.
    fn take_frames(hl: &mut QueueLink, dec: &mut Decoder) -> Vec<Frame> {
        let mut buf = [0u8; 4096];
        let n = hl.rx.len().min(buf.len());
        for (slot, b) in buf[..n].iter_mut().zip(hl.rx.drain(..n)) {
            *slot = b;
        }
        let mut out = Vec::new();
        for &b in &buf[..n] {
            if let Some(r) = dec.feed(b) {
                out.push(r.unwrap());
            }
        }
        out
    }

    #[test]
    fn handshake_open_file_close() {
        let mut dev = DeviceSession::new(info(), VecSink::default());
        let hello = payload::Hello {
            max_ver: crate::PROTOCOL_VERSION,
            caps: CAP_CONSOLE | CAP_FILE | CAP_SESSION,
            nonce: [1; 16],
        };
        let mut host = HostHandshake::new(
            hello,
            payload::LinkParam {
                baud: payload::LINK_KEEP,
                mtu: 0,
                window: 0,
            },
            0,
        )
        .unwrap();
        let mut dl = QueueLink::new();
        let mut hl = QueueLink::new();
        let mut con = NullConsole;
        let mut host_seq = 100u16;
        let mut host_dec = Decoder::new(MTU_DEFAULT * 2);

        // handshake until both sides done
        for _ in 0..32 {
            pump_pair(&mut dev, &mut host, &mut dl, &mut hl, &mut con);
            if host.result().is_some() && !matches!(dev.phase, Phase::Handshake) {
                break;
            }
        }
        assert!(host.result().is_some());
        assert_eq!(dev.phase, Phase::AwaitOpen);

        // SESSION_OPEN (two polls: dispatch queues, second flushes)
        host_send(
            &mut hl,
            &mut host_seq,
            MsgType::SessionOpen,
            SessionOpen {
                session_id: [0x22; 16],
                exposure: payload::EXP_M1,
                on_full: payload::ONFULL_ENOSPC,
                guard_levels: vec![payload::GUARD_G1],
                verify_scope: vec![b"boot".to_vec()],
                cmdline: b"console=ttyAMA0".to_vec(),
            }
            .encode(),
        );
        dl.rx.append(&mut hl.tx);
        dev.poll(&mut dl, &mut con).unwrap();
        dev.poll(&mut dl, &mut con).unwrap();
        hl.rx.append(&mut dl.tx);
        let frames = take_frames(&mut hl, &mut host_dec);
        assert!(frames.iter().any(|f| f.type_ == MsgType::SessionState.id()));
        assert_eq!(dev.phase, Phase::Open);

        // FILE_BEGIN + one chunk + END
        let data = b"kernel-image-bytes".to_vec();
        let sha = crate::sha256::sha256(&data);
        host_send(
            &mut hl,
            &mut host_seq,
            MsgType::FileBegin,
            FileBegin {
                id: 1,
                role: payload::ROLE_KERNEL,
                size: data.len() as u64,
                sha256: sha,
            }
            .encode(),
        );
        host_send(
            &mut hl,
            &mut host_seq,
            MsgType::FileChunk,
            FileChunk {
                id: 1,
                offset: 0,
                data: data.clone(),
            }
            .encode(),
        );
        host_send(
            &mut hl,
            &mut host_seq,
            MsgType::FileEnd,
            FileEnd { id: 1 }.encode(),
        );
        dl.rx.append(&mut hl.tx);
        dev.poll(&mut dl, &mut con).unwrap();
        dev.poll(&mut dl, &mut con).unwrap();
        hl.rx.append(&mut dl.tx);

        // Expect FileAck x3 (BEGIN, CHUNK, END).
        let frames = take_frames(&mut hl, &mut host_dec);
        let acks = frames
            .iter()
            .filter(|f| f.type_ == MsgType::FileAck.id())
            .count();
        assert_eq!(acks, 3, "expected BEGIN/CHUNK/END acks");
        assert_eq!(dev.sink.files.get(&1).map(|(_, b)| b.clone()), Some(data));

        // sha mismatch → FILE_NAK
        let bad = b"tampered".to_vec();
        host_send(
            &mut hl,
            &mut host_seq,
            MsgType::FileBegin,
            FileBegin {
                id: 2,
                role: payload::ROLE_DTB,
                size: bad.len() as u64,
                sha256: [0; 32], // wrong digest
            }
            .encode(),
        );
        host_send(
            &mut hl,
            &mut host_seq,
            MsgType::FileChunk,
            FileChunk {
                id: 2,
                offset: 0,
                data: bad,
            }
            .encode(),
        );
        host_send(
            &mut hl,
            &mut host_seq,
            MsgType::FileEnd,
            FileEnd { id: 2 }.encode(),
        );
        dl.rx.append(&mut hl.tx);
        dev.poll(&mut dl, &mut con).unwrap();
        dev.poll(&mut dl, &mut con).unwrap();
        hl.rx.append(&mut dl.tx);
        let frames = take_frames(&mut hl, &mut host_dec);
        assert!(
            frames.iter().any(|f| f.type_ == MsgType::FileNak.id()),
            "sha mismatch must produce FILE_NAK"
        );

        // SESSION_CLOSE → device Done
        host_send(
            &mut hl,
            &mut host_seq,
            MsgType::SessionClose,
            SessionClose {
                reason: payload::CLOSE_NORMAL,
                text: b"done".to_vec(),
            }
            .encode(),
        );
        dl.rx.append(&mut hl.tx);
        dev.poll(&mut dl, &mut con).unwrap();
        dev.poll(&mut dl, &mut con).unwrap();
        assert!(dev.is_done());
        hl.rx.append(&mut dl.tx);
        let frames = take_frames(&mut hl, &mut host_dec);
        assert!(frames.iter().any(|f| f.type_ == MsgType::SessionClose.id()));
    }

    /// : FILE_CHUNK_Z (LZ4 block) lands byte-exact, and a repeated
    /// FILE_BEGIN with the same id+sha256 gets FILE_SKIP with no chunks.
    #[test]
    fn compressed_chunk_and_hash_skip() {
        let mut dev = DeviceSession::new(info(), VecSink::default());
        let hello = payload::Hello {
            max_ver: crate::PROTOCOL_VERSION,
            caps: CAP_CONSOLE | CAP_FILE | CAP_SESSION,
            nonce: [9; 16],
        };
        let mut host = HostHandshake::new(
            hello,
            payload::LinkParam {
                baud: payload::LINK_KEEP,
                mtu: 0,
                window: 0,
            },
            0,
        )
        .unwrap();
        let mut dl = QueueLink::new();
        let mut hl = QueueLink::new();
        let mut con = NullConsole;
        let mut host_seq = 100u16;
        let mut host_dec = Decoder::new(MTU_DEFAULT * 2);

        for _ in 0..32 {
            pump_pair(&mut dev, &mut host, &mut dl, &mut hl, &mut con);
            if host.result().is_some() && !matches!(dev.phase, Phase::Handshake) {
                break;
            }
        }
        host_send(
            &mut hl,
            &mut host_seq,
            MsgType::SessionOpen,
            SessionOpen {
                session_id: [0x44; 16],
                exposure: payload::EXP_M1,
                on_full: payload::ONFULL_ENOSPC,
                guard_levels: vec![payload::GUARD_G1],
                verify_scope: vec![b"boot".to_vec()],
                cmdline: b"".to_vec(),
            }
            .encode(),
        );
        dl.rx.append(&mut hl.tx);
        dev.poll(&mut dl, &mut con).unwrap();
        dev.poll(&mut dl, &mut con).unwrap();
        hl.rx.append(&mut dl.tx);
        let _ = take_frames(&mut hl, &mut host_dec);
        assert_eq!(dev.phase, Phase::Open);

        // Compressible payload → FILE_CHUNK_Z path.
        let mut data = Vec::new();
        for i in 0..5000u32 {
            data.push((i % 7) as u8);
        }
        let sha = crate::sha256::sha256(&data);
        host_send(
            &mut hl,
            &mut host_seq,
            MsgType::FileBegin,
            FileBegin {
                id: 7,
                role: payload::ROLE_KERNEL,
                size: data.len() as u64,
                sha256: sha,
            }
            .encode(),
        );
        // Two compressed chunks covering the file.
        let mid = data.len() / 2;
        for (off, slice) in [(0usize, &data[..mid]), (mid, &data[mid..])] {
            let z = crate::lz4::compress_block(slice);
            assert!(z.len() < slice.len(), "test data must compress");
            host_send(
                &mut hl,
                &mut host_seq,
                MsgType::FileChunkZ,
                FileChunkZ {
                    id: 7,
                    offset: off as u64,
                    raw_len: slice.len() as u32,
                    data: z,
                }
                .encode(),
            );
        }
        host_send(
            &mut hl,
            &mut host_seq,
            MsgType::FileEnd,
            FileEnd { id: 7 }.encode(),
        );
        dl.rx.append(&mut hl.tx);
        dev.poll(&mut dl, &mut con).unwrap();
        dev.poll(&mut dl, &mut con).unwrap();
        hl.rx.append(&mut dl.tx);
        let frames = take_frames(&mut hl, &mut host_dec);
        assert_eq!(
            frames
                .iter()
                .filter(|f| f.type_ == MsgType::FileAck.id())
                .count(),
            4,
            "BEGIN + 2×CHUNK_Z + END acks"
        );
        assert_eq!(dev.sink.files.get(&7).map(|(_, b)| b.clone()), Some(data));

        // Hash-skip: same id + same sha256 → FILE_SKIP, no transfer.
        host_send(
            &mut hl,
            &mut host_seq,
            MsgType::FileBegin,
            FileBegin {
                id: 7,
                role: payload::ROLE_KERNEL,
                size: 5000,
                sha256: sha,
            }
            .encode(),
        );
        dl.rx.append(&mut hl.tx);
        dev.poll(&mut dl, &mut con).unwrap();
        dev.poll(&mut dl, &mut con).unwrap();
        hl.rx.append(&mut dl.tx);
        let frames = take_frames(&mut hl, &mut host_dec);
        assert!(
            frames.iter().any(|f| f.type_ == MsgType::FileSkip.id()),
            "repeat upload must produce FILE_SKIP"
        );
        assert!(
            !frames.iter().any(|f| f.type_ == MsgType::FileAck.id()),
            "skipped file must not be re-acked as transferred"
        );
    }

    /// A fresh HELLO before SESSION_OPEN restarts the handshake so a dropped
    /// `gl console` can reconnect (docs/07-gl-link-and-host-tools.md resync).
    #[test]
    fn reconnect_before_session_open() {
        let mut dev = DeviceSession::new(info(), VecSink::default());
        let hello = payload::Hello {
            max_ver: crate::PROTOCOL_VERSION,
            caps: CAP_CONSOLE | CAP_FILE | CAP_SESSION,
            nonce: [5; 16],
        };
        let mut host = HostHandshake::new(
            hello.clone(),
            payload::LinkParam {
                baud: payload::LINK_KEEP,
                mtu: 0,
                window: 0,
            },
            0,
        )
        .unwrap();
        let mut dl = QueueLink::new();
        let mut hl = QueueLink::new();
        let mut con = NullConsole;
        let mut host_seq = 100u16;
        let mut host_dec = Decoder::new(MTU_DEFAULT * 2);

        for _ in 0..32 {
            pump_pair(&mut dev, &mut host, &mut dl, &mut hl, &mut con);
            if host.result().is_some() && dev.phase == Phase::AwaitOpen {
                break;
            }
        }
        assert_eq!(dev.phase, Phase::AwaitOpen);

        // New client: raw HELLO frame (session decoder consumes it).
        host_send(&mut hl, &mut host_seq, MsgType::Hello, hello.encode());
        dl.rx.append(&mut hl.tx);
        dev.poll(&mut dl, &mut con).unwrap();
        dev.poll(&mut dl, &mut con).unwrap();
        assert_eq!(dev.phase, Phase::Handshake);
        hl.rx.append(&mut dl.tx);
        let frames = take_frames(&mut hl, &mut host_dec);
        assert!(frames.iter().any(|f| f.type_ == MsgType::HelloAck.id()));

        // LINK_PARAM completes the new handshake → AwaitOpen again.
        host_send(
            &mut hl,
            &mut host_seq,
            MsgType::LinkParam,
            payload::LinkParam {
                baud: payload::LINK_KEEP,
                mtu: 0,
                window: 0,
            }
            .encode(),
        );
        dl.rx.append(&mut hl.tx);
        dev.poll(&mut dl, &mut con).unwrap();
        dev.poll(&mut dl, &mut con).unwrap();
        dev.poll(&mut dl, &mut con).unwrap();
        assert_eq!(dev.phase, Phase::AwaitOpen);

        // And the session still opens normally afterwards.
        host_send(
            &mut hl,
            &mut host_seq,
            MsgType::SessionOpen,
            SessionOpen {
                session_id: [9; 16],
                exposure: payload::EXP_M0,
                on_full: payload::ONFULL_SNAPSHOT_ABORT,
                guard_levels: vec![],
                verify_scope: vec![],
                cmdline: b"".to_vec(),
            }
            .encode(),
        );
        dl.rx.append(&mut hl.tx);
        dev.poll(&mut dl, &mut con).unwrap();
        dev.poll(&mut dl, &mut con).unwrap();
        assert_eq!(dev.phase, Phase::Open);
    }
}
