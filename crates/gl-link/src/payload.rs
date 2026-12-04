//! Control-message payload codecs (docs/07-gl-link-and-host-tools.md): the byte layout of `HELLO`,
//! `HELLO_ACK`, `PING`/`PONG`, `LINK_PARAM` and `ERROR`. Multi-byte fields are
//! little-endian, matching the frame header (docs/07-gl-link-and-host-tools.md). Session/file/trace
//! payloads keep their own layouts and land with their phases.

use crate::msgs::ErrorCode;
use alloc::vec::Vec;

/// Capability bits carried in `HELLO`/`HELLO_ACK` (docs/07-gl-link-and-host-tools.md, docs/10-design-decisions.md).
pub const CAP_CONSOLE: u32 = 1 << 0;
pub const CAP_FILE: u32 = 1 << 1;
pub const CAP_TRACE: u32 = 1 << 2;
pub const CAP_DEBUG: u32 = 1 << 3;
pub const CAP_AUTH: u32 = 1 << 4;
pub const CAP_SESSION: u32 = 1 << 5;

/// `maturity` codes in `HELLO_ACK` — same order as `gl_profile::Maturity`.
pub const MATURITY_EXPERIMENTAL: u8 = 0;
pub const MATURITY_TESTED: u8 = 1;
pub const MATURITY_VERIFIED: u8 = 2;

/// `LINK_PARAM` field value meaning "keep the current setting".
pub const LINK_KEEP: u32 = 0;

/// Payload decode failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PayloadError {
    TooShort,
    TrailingBytes,
    BadUtf8,
    UnknownErrorCode(u8),
}

impl core::fmt::Display for PayloadError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::TooShort => f.write_str("payload too short"),
            Self::TrailingBytes => f.write_str("trailing payload bytes"),
            Self::BadUtf8 => f.write_str("payload text is not UTF-8"),
            Self::UnknownErrorCode(c) => core::write!(f, "unknown ERROR code {c}"),
        }
    }
}

type R<T> = Result<T, PayloadError>;

fn take(buf: &[u8], n: usize) -> R<&[u8]> {
    buf.get(..n).ok_or(PayloadError::TooShort)
}

fn u32le(buf: &[u8]) -> R<u32> {
    let b = take(buf, 4)?;
    Ok(u32::from_le_bytes(
        <[u8; 4]>::try_from(b).map_err(|_| PayloadError::TooShort)?,
    ))
}

fn u16le(buf: &[u8]) -> R<u16> {
    let b = take(buf, 2)?;
    Ok(u16::from_le_bytes(
        <[u8; 2]>::try_from(b).map_err(|_| PayloadError::TooShort)?,
    ))
}

fn push_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn push_u16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn exact(buf: &[u8], used: usize) -> R<()> {
    if buf.len() == used {
        Ok(())
    } else if buf.len() > used {
        Err(PayloadError::TrailingBytes)
    } else {
        Err(PayloadError::TooShort)
    }
}

/// `HELLO` (host→device): max protocol version, capability bits, nonce.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hello {
    pub max_ver: u8,
    pub caps: u32,
    pub nonce: [u8; 16],
}

// spec: docs/07-gl-link-and-host-tools.md (HELLO payload: الإصدار الأقصى، قدرات المضيف، nonce)
impl Hello {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(21);
        out.push(self.max_ver);
        push_u32(&mut out, self.caps);
        out.extend_from_slice(&self.nonce);
        out
    }

    pub fn decode(buf: &[u8]) -> R<Self> {
        if buf.len() != 21 {
            return Err(if buf.len() < 21 {
                PayloadError::TooShort
            } else {
                PayloadError::TrailingBytes
            });
        }
        let caps = u32le(&buf[1..])?;
        let nonce: [u8; 16] = buf[5..21].try_into().map_err(|_| PayloadError::TooShort)?;
        Ok(Self {
            max_ver: buf[0],
            caps,
            nonce,
        })
    }
}

/// `HELLO_ACK` (device→host): agreed version, device id, profile hash,
/// maturity, capabilities, MTU.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HelloAck {
    pub ver: u8,
    pub device_id: [u8; 16],
    pub profile_hash: [u8; 32],
    pub maturity: u8,
    pub caps: u32,
    pub mtu: u16,
}

// spec: docs/07-gl-link-and-host-tools.md (HELLO_ACK payload: الإصدار المتفق عليه، معرّف الجهاز، hash الـ Profile، النضج، القدرات، MTU)
impl HelloAck {
    pub const LEN: usize = 56;

    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(Self::LEN);
        out.push(self.ver);
        out.extend_from_slice(&self.device_id);
        out.extend_from_slice(&self.profile_hash);
        out.push(self.maturity);
        push_u32(&mut out, self.caps);
        push_u16(&mut out, self.mtu);
        out
    }

    pub fn decode(buf: &[u8]) -> R<Self> {
        if buf.len() != Self::LEN {
            return Err(if buf.len() < Self::LEN {
                PayloadError::TooShort
            } else {
                PayloadError::TrailingBytes
            });
        }
        let device_id: [u8; 16] = buf[1..17].try_into().map_err(|_| PayloadError::TooShort)?;
        let profile_hash: [u8; 32] = buf[17..49].try_into().map_err(|_| PayloadError::TooShort)?;
        let caps = u32le(&buf[50..])?;
        let mtu = u16le(&buf[54..])?;
        Ok(Self {
            ver: buf[0],
            device_id,
            profile_hash,
            maturity: buf[49],
            caps,
            mtu,
        })
    }
}

/// `PING`/`PONG` payload: a 32-bit counter echoed back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Counter {
    pub counter: u32,
}

// spec: docs/07-gl-link-and-host-tools.md (PING/PONG payload: عدّاد)
impl Counter {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(4);
        push_u32(&mut out, self.counter);
        out
    }

    pub fn decode(buf: &[u8]) -> R<Self> {
        exact(buf, 4)?;
        Ok(Self {
            counter: u32le(buf)?,
        })
    }
}

/// `LINK_PARAM` payload (both directions): proposed baud/MTU/window.
/// `LINK_KEEP` (0) leaves that parameter unchanged; MTU/window negotiation
/// takes the minimum of both sides, baud must match exactly when non-zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkParam {
    pub baud: u32,
    pub mtu: u16,
    pub window: u16,
}

// spec: docs/07-gl-link-and-host-tools.md (LINK_PARAM: تفاوض baud/MTU/نافذة)
impl LinkParam {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(8);
        push_u32(&mut out, self.baud);
        push_u16(&mut out, self.mtu);
        push_u16(&mut out, self.window);
        out
    }

    pub fn decode(buf: &[u8]) -> R<Self> {
        exact(buf, 8)?;
        Ok(Self {
            baud: u32le(buf)?,
            mtu: u16le(&buf[4..])?,
            window: u16le(&buf[6..])?,
        })
    }

    /// Effective parameters after both sides exchanged `LINK_PARAM`:
    /// baud must match when both propose one, MTU/window take the minimum.
    pub fn negotiate(self, other: Self) -> Option<Self> {
        let baud = match (self.baud, other.baud) {
            (LINK_KEEP, b) | (b, LINK_KEEP) => b,
            (a, b) if a == b => a,
            _ => return None,
        };
        let mtu = match (self.mtu, other.mtu) {
            (0, m) | (m, 0) => m,
            (a, b) => a.min(b),
        };
        let window = match (self.window, other.window) {
            (0, w) | (w, 0) => w,
            (a, b) => a.min(b),
        };
        Some(Self { baud, mtu, window })
    }
}

/// `ERROR` payload: `code` (docs/07-gl-link-and-host-tools.md) + UTF-8 detail text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorMsg {
    pub code: ErrorCode,
    pub text: Vec<u8>,
}

// spec: docs/07-gl-link-and-host-tools.md (ERROR payload: كود + نص)
impl ErrorMsg {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(1 + self.text.len());
        out.push(self.code.code());
        out.extend_from_slice(&self.text);
        out
    }

    pub fn decode(buf: &[u8]) -> R<Self> {
        if buf.is_empty() {
            return Err(PayloadError::TooShort);
        }
        let code = ErrorCode::from_code(buf[0]).ok_or(PayloadError::UnknownErrorCode(buf[0]))?;
        let text = buf[1..].to_vec();
        if core::str::from_utf8(&text).is_err() {
            return Err(PayloadError::BadUtf8);
        }
        Ok(Self { code, text })
    }

    pub fn text_str(&self) -> R<&str> {
        core::str::from_utf8(&self.text).map_err(|_| PayloadError::BadUtf8)
    }
}

// ---------------------------------------------------------------- session/file
// docs/07-gl-link-and-host-tools.md — SESSION_*/FILE_*/LOG_EVENT payload layouts (docs/10-design-decisions.md).

fn push_u64(out: &mut Vec<u8>, v: u64) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn push_str16(out: &mut Vec<u8>, s: &[u8]) {
    push_u16(out, s.len() as u16);
    out.extend_from_slice(s);
}

fn push_str8(out: &mut Vec<u8>, s: &[u8]) {
    out.push(s.len() as u8);
    out.extend_from_slice(s);
}

struct Cur<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> Cur<'a> {
    fn new(b: &'a [u8]) -> Self {
        Self { b, i: 0 }
    }
    fn u8(&mut self) -> R<u8> {
        let v = *self.b.get(self.i).ok_or(PayloadError::TooShort)?;
        self.i += 1;
        Ok(v)
    }
    fn u16(&mut self) -> R<u16> {
        let s = take(&self.b[self.i..], 2)?;
        self.i += 2;
        Ok(u16::from_le_bytes(
            <[u8; 2]>::try_from(s).map_err(|_| PayloadError::TooShort)?,
        ))
    }
    fn u32(&mut self) -> R<u32> {
        let s = take(&self.b[self.i..], 4)?;
        self.i += 4;
        Ok(u32::from_le_bytes(
            <[u8; 4]>::try_from(s).map_err(|_| PayloadError::TooShort)?,
        ))
    }
    fn u64(&mut self) -> R<u64> {
        let s = take(&self.b[self.i..], 8)?;
        self.i += 8;
        Ok(u64::from_le_bytes(
            <[u8; 8]>::try_from(s).map_err(|_| PayloadError::TooShort)?,
        ))
    }
    fn bytes(&mut self, n: usize) -> R<&'a [u8]> {
        let s = take(&self.b[self.i..], n)?;
        self.i += n;
        Ok(s)
    }
    fn str16(&mut self) -> R<&'a [u8]> {
        let n = self.u16()? as usize;
        let s = self.bytes(n)?;
        if core::str::from_utf8(s).is_err() {
            return Err(PayloadError::BadUtf8);
        }
        Ok(s)
    }
    fn str8(&mut self) -> R<&'a [u8]> {
        let n = self.u8()? as usize;
        let s = self.bytes(n)?;
        if core::str::from_utf8(s).is_err() {
            return Err(PayloadError::BadUtf8);
        }
        Ok(s)
    }
    fn done(&self) -> R<()> {
        if self.i == self.b.len() {
            Ok(())
        } else {
            Err(PayloadError::TrailingBytes)
        }
    }
}

// ---- SESSION_OPEN codes (docs/07-gl-link-and-host-tools.md)
pub const EXP_M0: u8 = 0;
pub const EXP_M1: u8 = 1;
pub const EXP_M2: u8 = 2;
pub const ONFULL_SNAPSHOT_ABORT: u8 = 0;
pub const ONFULL_ENOSPC: u8 = 1;
pub const ONFULL_COMPRESS: u8 = 2;
pub const ONFULL_SPILL_REMOTE: u8 = 3;
pub const GUARD_G0: u8 = 0;
pub const GUARD_G1: u8 = 1;
pub const GUARD_G2: u8 = 2;
pub const GUARD_G3: u8 = 3;

/// `SESSION_OPEN` (host→device): session_id/exposure/on_full/guard_levels/
/// verify_scope/cmdline. `session_id` is the host-assigned UUIDv4 (docs/01-architecture.md)
/// — the device echoes it into the `ghostloom,session` DTB node at handoff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionOpen {
    pub session_id: [u8; 16],
    pub exposure: u8,
    pub on_full: u8,
    pub guard_levels: Vec<u8>,
    pub verify_scope: Vec<Vec<u8>>,
    pub cmdline: Vec<u8>,
}

// spec: docs/07-gl-link-and-host-tools.md (SESSION_OPEN payload, protocol v2)
impl SessionOpen {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(
            21 + self.cmdline.len()
                + self.guard_levels.len()
                + self.verify_scope.iter().map(|s| s.len() + 1).sum::<usize>(),
        );
        out.push(self.exposure);
        out.push(self.on_full);
        out.push(0); // reserved
        out.push(self.guard_levels.len() as u8);
        out.push(self.verify_scope.len() as u8);
        out.extend_from_slice(&self.session_id);
        push_str16(&mut out, &self.cmdline);
        out.extend_from_slice(&self.guard_levels);
        for s in &self.verify_scope {
            push_str8(&mut out, s);
        }
        out
    }

    pub fn decode(buf: &[u8]) -> R<Self> {
        let mut c = Cur::new(buf);
        let exposure = c.u8()?;
        let on_full = c.u8()?;
        let _reserved = c.u8()?;
        let guard_count = c.u8()? as usize;
        let verify_count = c.u8()? as usize;
        let mut session_id = [0u8; 16];
        session_id.copy_from_slice(c.bytes(16)?);
        let cmdline = c.str16()?.to_vec();
        let guard_levels = c.bytes(guard_count)?.to_vec();
        let mut verify_scope = Vec::with_capacity(verify_count);
        for _ in 0..verify_count {
            verify_scope.push(c.str8()?.to_vec());
        }
        c.done()?;
        Ok(Self {
            session_id,
            exposure,
            on_full,
            guard_levels,
            verify_scope,
            cmdline,
        })
    }
}

// ---- SESSION_STATE codes (docs/07-gl-link-and-host-tools.md)
pub const STATE_INIT: u8 = 0;
pub const STATE_ARMED: u8 = 1;
pub const STATE_RUNNING: u8 = 2;
pub const STATE_CRASHED: u8 = 3;
pub const STATE_EXITED: u8 = 4;
pub const STATE_FULL: u8 = 5;
pub const STATE_VERIFY: u8 = 6;
pub const STATE_CLEAN: u8 = 7;
pub const STATE_TAMPERED: u8 = 8;
pub const STATE_ABORT: u8 = 9;
pub const STAGE_NONE: u8 = 0;
pub const STAGE_S1: u8 = 1;
pub const STAGE_S2: u8 = 2;
pub const STAGE_S3: u8 = 3;
pub const STAGE_S4: u8 = 4;
pub const STAGE_S5: u8 = 5;
pub const STAGE_S6: u8 = 6;
pub const STAGE_S7: u8 = 7;

/// `SESSION_STATE` (device→host): state, boot stage, timestamp, detail text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionStateMsg {
    pub state: u8,
    pub stage: u8,
    pub ts_ms: u64,
    pub detail: Vec<u8>,
}

// spec: docs/07-gl-link-and-host-tools.md (SESSION_STATE payload)
impl SessionStateMsg {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(12 + self.detail.len());
        out.push(self.state);
        out.push(self.stage);
        push_u64(&mut out, self.ts_ms);
        push_str16(&mut out, &self.detail);
        out
    }

    pub fn decode(buf: &[u8]) -> R<Self> {
        let mut c = Cur::new(buf);
        let state = c.u8()?;
        let stage = c.u8()?;
        let ts_ms = c.u64()?;
        let detail = c.str16()?.to_vec();
        c.done()?;
        Ok(Self {
            state,
            stage,
            ts_ms,
            detail,
        })
    }
}

// ---- SESSION_CLOSE codes (docs/07-gl-link-and-host-tools.md)
pub const CLOSE_NORMAL: u8 = 0;
pub const CLOSE_ABORT: u8 = 1;
pub const CLOSE_ERROR: u8 = 2;
pub const CLOSE_TIMEOUT: u8 = 3;

/// `SESSION_CLOSE` (both): reason code + UTF-8 text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionClose {
    pub reason: u8,
    pub text: Vec<u8>,
}

// spec: docs/07-gl-link-and-host-tools.md (SESSION_CLOSE payload)
impl SessionClose {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(3 + self.text.len());
        out.push(self.reason);
        push_str16(&mut out, &self.text);
        out
    }

    pub fn decode(buf: &[u8]) -> R<Self> {
        let mut c = Cur::new(buf);
        let reason = c.u8()?;
        let text = c.str16()?.to_vec();
        c.done()?;
        Ok(Self { reason, text })
    }
}

// ---- FILE role codes (docs/07-gl-link-and-host-tools.md)
pub const ROLE_KERNEL: u8 = 0;
pub const ROLE_DTB: u8 = 1;
pub const ROLE_INITRD: u8 = 2;
pub const ROLE_PROFILE: u8 = 3;
pub const ROLE_OVERLAY: u8 = 4;
pub const ROLE_BUNDLE: u8 = 5;

/// `FILE_BEGIN` (host→device): id, role, total size, sha256.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileBegin {
    pub id: u32,
    pub role: u8,
    pub size: u64,
    pub sha256: [u8; 32],
}

// spec: docs/07-gl-link-and-host-tools.md (FILE_BEGIN payload)
impl FileBegin {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(45);
        push_u32(&mut out, self.id);
        out.push(self.role);
        push_u64(&mut out, self.size);
        out.extend_from_slice(&self.sha256);
        out
    }

    pub fn decode(buf: &[u8]) -> R<Self> {
        let mut c = Cur::new(buf);
        let id = c.u32()?;
        let role = c.u8()?;
        let size = c.u64()?;
        let sha = c.bytes(32)?;
        let sha256: [u8; 32] = sha.try_into().map_err(|_| PayloadError::TooShort)?;
        c.done()?;
        Ok(Self {
            id,
            role,
            size,
            sha256,
        })
    }
}

/// `FILE_CHUNK` (host→device): id, offset, raw data to end of payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChunk {
    pub id: u32,
    pub offset: u64,
    pub data: Vec<u8>,
}

// spec: docs/07-gl-link-and-host-tools.md (FILE_CHUNK payload)
impl FileChunk {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(12 + self.data.len());
        push_u32(&mut out, self.id);
        push_u64(&mut out, self.offset);
        out.extend_from_slice(&self.data);
        out
    }

    pub fn decode(buf: &[u8]) -> R<Self> {
        let mut c = Cur::new(buf);
        let id = c.u32()?;
        let offset = c.u64()?;
        let data = c.bytes(c.b.len() - c.i)?.to_vec();
        Ok(Self { id, offset, data })
    }
}

/// `FILE_END` (host→device): id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileEnd {
    pub id: u32,
}

// spec: docs/07-gl-link-and-host-tools.md (FILE_END payload)
impl FileEnd {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(4);
        push_u32(&mut out, self.id);
        out
    }

    pub fn decode(buf: &[u8]) -> R<Self> {
        let mut c = Cur::new(buf);
        let id = c.u32()?;
        c.done()?;
        Ok(Self { id })
    }
}

/// `FILE_ACK` (device→host): id + next expected offset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileAck {
    pub id: u32,
    pub next_offset: u64,
}

// spec: docs/07-gl-link-and-host-tools.md (FILE_ACK payload)
impl FileAck {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(12);
        push_u32(&mut out, self.id);
        push_u64(&mut out, self.next_offset);
        out
    }

    pub fn decode(buf: &[u8]) -> R<Self> {
        let mut c = Cur::new(buf);
        let id = c.u32()?;
        let next_offset = c.u64()?;
        c.done()?;
        Ok(Self { id, next_offset })
    }
}

/// `FILE_NAK` (device→host): id, reason code, UTF-8 text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileNak {
    pub id: u32,
    pub reason: u8,
    pub text: Vec<u8>,
}

// spec: docs/07-gl-link-and-host-tools.md (FILE_NAK payload)
impl FileNak {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(7 + self.text.len());
        push_u32(&mut out, self.id);
        out.push(self.reason);
        push_str16(&mut out, &self.text);
        out
    }

    pub fn decode(buf: &[u8]) -> R<Self> {
        let mut c = Cur::new(buf);
        let id = c.u32()?;
        let reason = c.u8()?;
        let text = c.str16()?.to_vec();
        c.done()?;
        Ok(Self { id, reason, text })
    }
}

/// `FILE_CHUNK_Z` (host→device): id, offset, raw_len u32, then an
/// LZ4 *block* (not frame) covering `raw_len` uncompressed bytes at `offset`.
/// Mix freely with `FILE_CHUNK` — the device decompresses per message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChunkZ {
    pub id: u32,
    pub offset: u64,
    pub raw_len: u32,
    pub data: Vec<u8>,
}

// spec: docs/07-gl-link-and-host-tools.md (FILE_CHUNK_Z payload — extension)
impl FileChunkZ {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(16 + self.data.len());
        push_u32(&mut out, self.id);
        push_u64(&mut out, self.offset);
        push_u32(&mut out, self.raw_len);
        out.extend_from_slice(&self.data);
        out
    }

    pub fn decode(buf: &[u8]) -> R<Self> {
        let mut c = Cur::new(buf);
        let id = c.u32()?;
        let offset = c.u64()?;
        let raw_len = c.u32()?;
        let data = c.bytes(c.b.len() - c.i)?.to_vec();
        Ok(Self {
            id,
            offset,
            raw_len,
            data,
        })
    }
}

/// `FILE_SKIP` (device→host): the device already holds a completed
/// file with this id and the same sha256 announced in `FILE_BEGIN` — the
/// host must not send chunks for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileSkip {
    pub id: u32,
}

// spec: docs/07-gl-link-and-host-tools.md (FILE_SKIP payload — extension)
impl FileSkip {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(4);
        push_u32(&mut out, self.id);
        out
    }

    pub fn decode(buf: &[u8]) -> R<Self> {
        let mut c = Cur::new(buf);
        let id = c.u32()?;
        c.done()?;
        Ok(Self { id })
    }
}

// ---- DEBUG_PACKET opcodes (docs/07-gl-link-and-host-tools.md channel 5, payload[0])
/// Payload[0] = 1: request the device panic path (conformance C-11 —
/// Black Box record + safe halt). Payload is otherwise ignored.
pub const DEBUG_OP_PANIC: u8 = 1;

// ---- LOG_EVENT codes (docs/07-gl-link-and-host-tools.md)
pub const LOG_TRACE: u8 = 0;
pub const LOG_DEBUG: u8 = 1;
pub const LOG_INFO: u8 = 2;
pub const LOG_WARN: u8 = 3;
pub const LOG_ERROR: u8 = 4;

/// `LOG_EVENT` (device→host): timestamp, stage, level, UTF-8 text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogEvent {
    pub ts_us: u64,
    pub stage: u8,
    pub level: u8,
    pub text: Vec<u8>,
}

// spec: docs/07-gl-link-and-host-tools.md (LOG_EVENT payload)
impl LogEvent {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(12 + self.text.len());
        push_u64(&mut out, self.ts_us);
        out.push(self.stage);
        out.push(self.level);
        push_str16(&mut out, &self.text);
        out
    }

    pub fn decode(buf: &[u8]) -> R<Self> {
        let mut c = Cur::new(buf);
        let ts_us = c.u64()?;
        let stage = c.u8()?;
        let level = c.u8()?;
        let text = c.str16()?.to_vec();
        c.done()?;
        Ok(Self {
            ts_us,
            stage,
            level,
            text,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    // spec: docs/07-gl-link-and-host-tools.md (HELLO/HELLO_ACK/LINK_PARAM payload layouts)
    #[test]
    fn hello_roundtrip() {
        let h = Hello {
            max_ver: 1,
            caps: CAP_CONSOLE | CAP_FILE,
            nonce: [7; 16],
        };
        let buf = h.encode();
        assert_eq!(buf.len(), 21);
        assert_eq!(Hello::decode(&buf), Ok(h));
        assert_eq!(Hello::decode(&buf[..20]), Err(PayloadError::TooShort));
        assert_eq!(Hello::decode(&[0u8; 22]), Err(PayloadError::TrailingBytes));
    }

    #[test]
    fn hello_ack_roundtrip() {
        let a = HelloAck {
            ver: 1,
            device_id: [1; 16],
            profile_hash: [2; 32],
            maturity: MATURITY_TESTED,
            caps: CAP_SESSION,
            mtu: 2048,
        };
        let buf = a.encode();
        assert_eq!(buf.len(), HelloAck::LEN);
        assert_eq!(HelloAck::decode(&buf), Ok(a));
    }

    #[test]
    fn link_param_negotiates_min_and_keep() {
        let host = LinkParam {
            baud: 921600,
            mtu: 2048,
            window: 0,
        };
        let dev = LinkParam {
            baud: 921600,
            mtu: 1024,
            window: 8,
        };
        let buf = host.encode();
        assert_eq!(LinkParam::decode(&buf), Ok(host));
        assert_eq!(
            host.negotiate(dev),
            Some(LinkParam {
                baud: 921600,
                mtu: 1024,
                window: 8,
            })
        );
        let keep = LinkParam {
            baud: LINK_KEEP,
            mtu: 0,
            window: 0,
        };
        assert_eq!(keep.negotiate(dev), Some(dev));
        let clash = LinkParam {
            baud: 115200,
            mtu: 0,
            window: 0,
        };
        assert_eq!(clash.negotiate(dev), None);
    }

    #[test]
    fn error_msg_roundtrip_and_code_check() {
        let e = ErrorMsg {
            code: ErrorCode::Eproto,
            text: b"bad frame".to_vec(),
        };
        let buf = e.encode();
        let got = ErrorMsg::decode(&buf).unwrap();
        assert_eq!(got.code, ErrorCode::Eproto);
        assert_eq!(got.text_str().unwrap(), "bad frame");
        assert_eq!(
            ErrorMsg::decode(&[200, 1]),
            Err(PayloadError::UnknownErrorCode(200))
        );
        assert_eq!(ErrorMsg::decode(&[]), Err(PayloadError::TooShort));
    }

    // spec: docs/07-gl-link-and-host-tools.md (SESSION_OPEN/STATE/CLOSE payload layouts)
    #[test]
    fn session_open_roundtrip() {
        let m = SessionOpen {
            session_id: [0x11; 16],
            exposure: EXP_M1,
            on_full: ONFULL_COMPRESS,
            guard_levels: [GUARD_G1, GUARD_G3].to_vec(),
            verify_scope: vec![b"boot".to_vec(), b"system".to_vec()],
            cmdline: b"console=ttyAMA0".to_vec(),
        };
        assert_eq!(SessionOpen::decode(&m.encode()), Ok(m));
    }

    #[test]
    fn session_state_and_close_roundtrip() {
        let s = SessionStateMsg {
            state: STATE_RUNNING,
            stage: STAGE_S6,
            ts_ms: 1234,
            detail: b"guest up".to_vec(),
        };
        assert_eq!(SessionStateMsg::decode(&s.encode()), Ok(s));
        let c = SessionClose {
            reason: CLOSE_NORMAL,
            text: b"done".to_vec(),
        };
        assert_eq!(SessionClose::decode(&c.encode()), Ok(c));
    }

    // spec: docs/07-gl-link-and-host-tools.md (FILE_*/LOG_EVENT payload layouts)
    #[test]
    fn file_and_log_messages_roundtrip() {
        let begin = FileBegin {
            id: 7,
            role: ROLE_KERNEL,
            size: 0x1000,
            sha256: [5; 32],
        };
        assert_eq!(FileBegin::decode(&begin.encode()), Ok(begin));
        let chunk = FileChunk {
            id: 7,
            offset: 0,
            data: [1u8, 2, 3].to_vec(),
        };
        assert_eq!(FileChunk::decode(&chunk.encode()), Ok(chunk));
        let end = FileEnd { id: 7 };
        assert_eq!(FileEnd::decode(&end.encode()), Ok(end));
        let ack = FileAck {
            id: 7,
            next_offset: 3,
        };
        assert_eq!(FileAck::decode(&ack.encode()), Ok(ack));
        let nak = FileNak {
            id: 7,
            reason: 1,
            text: b"short".to_vec(),
        };
        assert_eq!(FileNak::decode(&nak.encode()), Ok(nak));
        let log = LogEvent {
            ts_us: 42,
            stage: STAGE_S2,
            level: LOG_INFO,
            text: b"dtb ok".to_vec(),
        };
        assert_eq!(LogEvent::decode(&log.encode()), Ok(log));
    }
}
