//! GL-Link handshake + `LINK_PARAM` negotiation (docs/07-gl-link-and-host-tools.md, docs/10-design-decisions.md).
//!
//! Host side sends `HELLO`, waits for `HELLO_ACK`, then proposes `LINK_PARAM`;
//! device side answers `HELLO` with `HELLO_ACK` and `LINK_PARAM` with the
//! negotiated values. Both sides are poll-driven over [`ByteLink`] (no_std):
//! the caller supplies `now_ms` for retransmission (docs/07-gl-link-and-host-tools.md, 200 ms).

use crate::frame::{Decoder, Frame, FrameError, MTU_DEFAULT, PROTOCOL_VERSION};
use crate::msgs::{ErrorCode, MsgType};
use crate::payload::{self, ErrorMsg, Hello, HelloAck, LinkParam, PayloadError};
use alloc::vec::Vec;
use gl_hal::{ByteLink, LinkError};

/// Retransmission period for unanswered control requests (docs/07-gl-link-and-host-tools.md).
pub const HANDSHAKE_TIMEOUT_MS: u64 = 200;
/// Default sliding-window size before negotiation (docs/07-gl-link-and-host-tools.md).
pub const LINK_WINDOW_DEFAULT: u16 = 4;

/// Device-side link parameters before negotiation (baud kept from transport).
pub fn device_link() -> LinkParam {
    LinkParam {
        baud: payload::LINK_KEEP,
        mtu: MTU_DEFAULT as u16,
        window: LINK_WINDOW_DEFAULT,
    }
}

/// Why a handshake step failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandshakeError {
    Link(LinkError),
    Frame(FrameError),
    Payload(PayloadError),
    Remote(ErrorCode),
    Negotiation,
    Timeout,
}

impl core::fmt::Display for HandshakeError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Link(e) => core::write!(f, "link: {e}"),
            Self::Frame(e) => core::write!(f, "frame: {e}"),
            Self::Payload(e) => core::write!(f, "payload: {e}"),
            Self::Remote(c) => core::write!(f, "remote ERROR {}", c.name()),
            Self::Negotiation => f.write_str("LINK_PARAM negotiation failed"),
            Self::Timeout => f.write_str("handshake timeout"),
        }
    }
}

impl From<LinkError> for HandshakeError {
    fn from(e: LinkError) -> Self {
        Self::Link(e)
    }
}
impl From<FrameError> for HandshakeError {
    fn from(e: FrameError) -> Self {
        Self::Frame(e)
    }
}
impl From<PayloadError> for HandshakeError {
    fn from(e: PayloadError) -> Self {
        Self::Payload(e)
    }
}

type R<T> = Result<T, HandshakeError>;

fn channel_id(m: MsgType) -> u8 {
    m.channel().id()
}

/// Host-side result once `Done`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandshakeResult {
    pub hello_ack: HelloAck,
    pub link: LinkParam,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HostState {
    AwaitHelloAck,
    AwaitLinkParam,
    Done,
}

/// Host side of the handshake (docs/07-gl-link-and-host-tools.md).
pub struct HostHandshake {
    state: HostState,
    hello: Hello,
    link_param: LinkParam,
    link: LinkParam,
    hello_ack: Option<HelloAck>,
    out: Vec<u8>,
    dec: Decoder,
    seq: u16,
    last_tx_ms: u64,
}

impl HostHandshake {
    /// Start a handshake: queues `HELLO` for the first [`Self::poll`].
    pub fn new(hello: Hello, link_param: LinkParam, now_ms: u64) -> R<Self> {
        let mut h = Self {
            state: HostState::AwaitHelloAck,
            hello,
            link_param,
            link: link_param,
            hello_ack: None,
            out: Vec::new(),
            dec: Decoder::new(MTU_DEFAULT * 2),
            seq: 0,
            last_tx_ms: now_ms,
        };
        let p = h.hello.encode();
        h.queue(MsgType::Hello, p)?;
        Ok(h)
    }

    /// Drive one poll step: flush pending bytes, pump the decoder, handle one
    /// batch of incoming frames, and retransmit the outstanding request when
    /// the 200 ms window elapsed (docs/07-gl-link-and-host-tools.md).
    pub fn poll(&mut self, link: &mut dyn ByteLink, now_ms: u64) -> R<()> {
        if now_ms.saturating_sub(self.last_tx_ms) > HANDSHAKE_TIMEOUT_MS {
            match self.state {
                HostState::AwaitHelloAck => {
                    let p = self.hello.encode();
                    self.queue(MsgType::Hello, p)?;
                    self.last_tx_ms = now_ms;
                }
                HostState::AwaitLinkParam => {
                    let p = self.link_param.encode();
                    self.queue(MsgType::LinkParam, p)?;
                    self.last_tx_ms = now_ms;
                }
                HostState::Done => {}
            }
        }
        self.flush(link)?;
        self.pump(link, now_ms)
    }

    /// The negotiated result once [`HostState::Done`].
    pub fn result(&self) -> Option<HandshakeResult> {
        if self.state == HostState::Done {
            self.hello_ack.map(|hello_ack| HandshakeResult {
                hello_ack,
                link: self.link,
            })
        } else {
            None
        }
    }

    fn handle(&mut self, msg: MsgType, payload: &[u8], now_ms: u64) -> R<()> {
        match msg {
            MsgType::HelloAck if self.state == HostState::AwaitHelloAck => {
                let ack = HelloAck::decode(payload).map_err(HandshakeError::Payload)?;
                self.hello_ack = Some(ack);
                let p = self.link_param.encode();
                self.queue(MsgType::LinkParam, p)?;
                self.state = HostState::AwaitLinkParam;
                self.last_tx_ms = now_ms;
            }
            MsgType::LinkParam if self.state == HostState::AwaitLinkParam => {
                let got = LinkParam::decode(payload).map_err(HandshakeError::Payload)?;
                self.link = self
                    .link_param
                    .negotiate(got)
                    .ok_or(HandshakeError::Negotiation)?;
                self.state = HostState::Done;
            }
            MsgType::Error => {
                let e = ErrorMsg::decode(payload).map_err(HandshakeError::Payload)?;
                return Err(HandshakeError::Remote(e.code));
            }
            _ => {}
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DeviceState {
    AwaitHello,
    AwaitLinkParam,
    Done,
}

/// Static identity the device reports in `HELLO_ACK`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeviceInfo {
    pub device_id: [u8; 16],
    pub profile_hash: [u8; 32],
    pub maturity: u8,
    pub caps: u32,
}

/// Device side of the handshake (docs/07-gl-link-and-host-tools.md).
pub struct DeviceHandshake {
    info: DeviceInfo,
    link: LinkParam,
    state: DeviceState,
    out: Vec<u8>,
    dec: Decoder,
    seq: u16,
}

impl DeviceHandshake {
    /// `link` = device-supported parameters ([`device_link`] for the base).
    pub fn new(info: DeviceInfo, link: LinkParam) -> Self {
        Self {
            info,
            link,
            state: DeviceState::AwaitHello,
            out: Vec::new(),
            dec: Decoder::new(MTU_DEFAULT * 2),
            seq: 0,
        }
    }

    /// Poll step: flush + pump. The device only answers requests, so there is
    /// no retransmission timer here (`now_ms` kept for symmetry).
    pub fn poll(&mut self, link: &mut dyn ByteLink, _now_ms: u64) -> R<()> {
        self.flush(link)?;
        self.pump(link, _now_ms)
    }

    /// Negotiated link parameters once [`DeviceState::Done`].
    pub fn result(&self) -> Option<LinkParam> {
        (self.state == DeviceState::Done).then_some(self.link)
    }

    /// Flush queued reply bytes without pumping incoming frames. Needed
    /// because [`Self::result`] reports `Done` the moment the `LINK_PARAM`
    /// reply is *queued* — the bytes only hit the wire on a later `poll`'s
    /// flush. A device that switches to its session decoder right after
    /// `Done` must call this first or the reply is never sent.
    pub fn flush_pending(&mut self, link: &mut dyn ByteLink) -> R<()> {
        self.flush(link)
    }

    /// Restart for a NEW peer `HELLO` whose frame the caller's session
    /// decoder already consumed — [`Self::poll`] never sees those bytes, so
    /// the session layer forwards the decoded hello here. Resets the
    /// negotiation state, queues `HELLO_ACK`, and awaits `LINK_PARAM`.
    /// Used for `gl console` reconnects before `SESSION_OPEN` (docs/07-gl-link-and-host-tools.md).
    pub fn accept_hello(&mut self, hello: &Hello) -> R<()> {
        let info = self.info;
        *self = Self::new(info, device_link());
        let ack = HelloAck {
            ver: hello.max_ver.min(PROTOCOL_VERSION),
            device_id: self.info.device_id,
            profile_hash: self.info.profile_hash,
            maturity: self.info.maturity,
            caps: self.info.caps & hello.caps,
            mtu: self.link.mtu,
        };
        self.queue(MsgType::HelloAck, ack.encode())?;
        self.state = DeviceState::AwaitLinkParam;
        Ok(())
    }

    fn handle(&mut self, msg: MsgType, payload: &[u8]) -> R<()> {
        match msg {
            MsgType::Hello => {
                let h = Hello::decode(payload).map_err(HandshakeError::Payload)?;
                let ack = HelloAck {
                    ver: h.max_ver.min(PROTOCOL_VERSION),
                    device_id: self.info.device_id,
                    profile_hash: self.info.profile_hash,
                    maturity: self.info.maturity,
                    caps: self.info.caps & h.caps,
                    mtu: self.link.mtu,
                };
                self.queue(MsgType::HelloAck, ack.encode())?;
                self.state = DeviceState::AwaitLinkParam;
            }
            MsgType::LinkParam if self.state == DeviceState::AwaitLinkParam => {
                let proposal = LinkParam::decode(payload).map_err(HandshakeError::Payload)?;
                match proposal.negotiate(self.link) {
                    Some(eff) => {
                        self.link = eff;
                        self.queue(MsgType::LinkParam, eff.encode())?;
                        self.state = DeviceState::Done;
                    }
                    None => {
                        let e = payload::ErrorMsg {
                            code: ErrorCode::ENotSup,
                            text: b"link param clash".to_vec(),
                        };
                        self.queue(MsgType::Error, e.encode())?;
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
}

impl HostHandshake {
    fn queue(&mut self, msg: MsgType, payload: Vec<u8>) -> R<()> {
        let frame = Frame::new(msg.id(), channel_id(msg), self.seq, payload);
        let mut tmp = Vec::new();
        frame.encode(&mut tmp)?;
        self.out.extend_from_slice(&tmp);
        self.seq = self.seq.wrapping_add(1);
        Ok(())
    }

    fn flush(&mut self, link: &mut dyn ByteLink) -> R<()> {
        while !self.out.is_empty() {
            match link.send(&self.out) {
                Ok(0) => break,
                Ok(n) => self.out.drain(..n),
                Err(LinkError::WouldBlock) => break,
                Err(e) => return Err(e.into()),
            };
        }
        Ok(())
    }

    fn pump(&mut self, link: &mut dyn ByteLink, now_ms: u64) -> R<()> {
        let mut buf = [0u8; 256];
        loop {
            match link.recv(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    for &b in &buf[..n] {
                        if let Some(res) = self.dec.feed(b) {
                            let frame = res?;
                            let msg = MsgType::from_id(frame.type_)
                                .filter(|m| channel_id(*m) == frame.chan);
                            if let Some(m) = msg {
                                self.handle(m, &frame.payload, now_ms)?;
                            }
                        }
                    }
                }
                Err(LinkError::WouldBlock) => break,
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }
}

impl DeviceHandshake {
    fn queue(&mut self, msg: MsgType, payload: Vec<u8>) -> R<()> {
        let frame = Frame::new(msg.id(), channel_id(msg), self.seq, payload);
        let mut tmp = Vec::new();
        frame.encode(&mut tmp)?;
        self.out.extend_from_slice(&tmp);
        self.seq = self.seq.wrapping_add(1);
        Ok(())
    }

    fn flush(&mut self, link: &mut dyn ByteLink) -> R<()> {
        while !self.out.is_empty() {
            match link.send(&self.out) {
                Ok(0) => break,
                Ok(n) => self.out.drain(..n),
                Err(LinkError::WouldBlock) => break,
                Err(e) => return Err(e.into()),
            };
        }
        Ok(())
    }

    fn pump(&mut self, link: &mut dyn ByteLink, now_ms: u64) -> R<()> {
        let _ = now_ms;
        let mut buf = [0u8; 256];
        loop {
            match link.recv(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    for &b in &buf[..n] {
                        if let Some(res) = self.dec.feed(b) {
                            let frame = res?;
                            let msg = MsgType::from_id(frame.type_)
                                .filter(|m| channel_id(*m) == frame.chan);
                            if let Some(m) = msg {
                                self.handle(m, &frame.payload)?;
                            }
                        }
                    }
                }
                Err(LinkError::WouldBlock) => break,
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::payload::{CAP_CONSOLE, CAP_FILE, CAP_SESSION, MATURITY_TESTED};
    use alloc::collections::VecDeque;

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
        fn send(&mut self, bytes: &[u8]) -> Result<usize, LinkError> {
            self.tx.extend(bytes.iter().copied());
            Ok(bytes.len())
        }
        fn recv(&mut self, buf: &mut [u8]) -> Result<usize, LinkError> {
            if self.rx.is_empty() {
                return Err(LinkError::WouldBlock);
            }
            let n = buf.len().min(self.rx.len());
            for slot in &mut buf[..n] {
                *slot = self.rx.pop_front().unwrap_or(0);
            }
            Ok(n)
        }
        fn mtu(&self) -> usize {
            MTU_DEFAULT
        }
    }

    fn move_bytes(a: &mut QueueLink, b: &mut QueueLink) {
        b.rx.append(&mut a.tx);
    }

    fn info() -> DeviceInfo {
        DeviceInfo {
            device_id: [9; 16],
            profile_hash: [3; 32],
            maturity: MATURITY_TESTED,
            caps: CAP_CONSOLE | CAP_FILE | CAP_SESSION,
        }
    }

    fn host(link_param: LinkParam) -> HostHandshake {
        let hello = Hello {
            max_ver: PROTOCOL_VERSION,
            caps: CAP_CONSOLE | CAP_FILE | CAP_SESSION,
            nonce: [1; 16],
        };
        HostHandshake::new(hello, link_param, 0).expect("host new")
    }

    // spec: docs/07-gl-link-and-host-tools.md (HELLO→HELLO_ACK→LINK_PARAM negotiation)
    #[test]
    fn handshake_completes_and_negotiates_min() {
        let mut host = host(LinkParam {
            baud: 115200,
            mtu: 2048,
            window: 0,
        });
        let mut dev = DeviceHandshake::new(info(), device_link());
        let mut hl = QueueLink::new();
        let mut dl = QueueLink::new();
        let mut now = 0u64;
        let mut done = false;
        for _ in 0..64 {
            host.poll(&mut hl, now).expect("host poll");
            dev.poll(&mut dl, now).expect("dev poll");
            move_bytes(&mut hl, &mut dl);
            move_bytes(&mut dl, &mut hl);
            if host.result().is_some() && dev.result().is_some() {
                done = true;
                break;
            }
            now += 10;
        }
        assert!(done, "handshake did not complete");
        let res = host.result().expect("host result");
        assert_eq!(res.hello_ack.device_id, [9; 16]);
        assert_eq!(res.link.baud, 115200);
        assert_eq!(res.link.mtu, MTU_DEFAULT as u16);
        assert_eq!(res.link.window, LINK_WINDOW_DEFAULT);
        assert_eq!(dev.result(), Some(res.link));
    }

    #[test]
    fn baud_clash_surfaces_remote_error() {
        let mut host = host(LinkParam {
            baud: 115200,
            mtu: 0,
            window: 0,
        });
        // Device supports a fixed non-zero baud → clash with the host proposal.
        let mut dev = DeviceHandshake::new(
            info(),
            LinkParam {
                baud: 921600,
                mtu: MTU_DEFAULT as u16,
                window: LINK_WINDOW_DEFAULT,
            },
        );
        let mut hl = QueueLink::new();
        let mut dl = QueueLink::new();
        let mut now = 0u64;
        let mut err = None;
        for _ in 0..64 {
            match host.poll(&mut hl, now) {
                Ok(()) => {}
                Err(e) => {
                    err = Some(e);
                    break;
                }
            }
            let _ = dev.poll(&mut dl, now);
            move_bytes(&mut hl, &mut dl);
            move_bytes(&mut dl, &mut hl);
            now += 10;
        }
        assert_eq!(err, Some(HandshakeError::Remote(ErrorCode::ENotSup)));
        assert!(dev.result().is_none());
    }
}
