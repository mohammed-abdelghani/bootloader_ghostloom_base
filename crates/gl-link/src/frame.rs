//! Frame codec (docs/07-gl-link-and-host-tools.md): `ver/type/chan/flags/seq/len/payload/crc32c`,
//! COBS-encoded and terminated by `0x00` on the wire.

use crate::cobs;
use crate::crc32c::crc32c;
use alloc::vec::Vec;

/// Protocol version carried in every frame `ver` field.
/// v2 (docs/10-design-decisions.md rev): `SESSION_OPEN` carries the host-assigned `session_id`.
pub const PROTOCOL_VERSION: u8 = 2;

/// Default payload MTU before negotiation (docs/07-gl-link-and-host-tools.md).
pub const MTU_DEFAULT: usize = 1024;

/// Frame flags (docs/07-gl-link-and-host-tools.md): bit0 ack_req, bit1 auth, bit2 compressed.
pub const FLAG_ACK_REQ: u8 = 1 << 0;
pub const FLAG_AUTH: u8 = 1 << 1;
pub const FLAG_COMPRESSED: u8 = 1 << 2;

/// Fixed header size before the payload.
pub const HEADER_SIZE: usize = 8;
/// Trailing CRC32C size.
pub const CRC_SIZE: usize = 4;

/// One decoded GL-Link frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub ver: u8,
    /// [`MsgType`](crate::msgs::MsgType) id.
    pub type_: u8,
    /// [`Channel`](crate::msgs::Channel) id.
    pub chan: u8,
    pub flags: u8,
    pub seq: u16,
    pub payload: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameError {
    TooShort,
    BadVersion,
    BadLength,
    BadCrc,
    TooLarge,
}

impl core::fmt::Display for FrameError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::TooShort => f.write_str("frame too short"),
            Self::BadVersion => f.write_str("unsupported protocol version"),
            Self::BadLength => f.write_str("length field mismatch"),
            Self::BadCrc => f.write_str("crc32c mismatch"),
            Self::TooLarge => f.write_str("payload exceeds MTU"),
        }
    }
}

impl Frame {
    pub fn new(type_: u8, chan: u8, seq: u16, payload: Vec<u8>) -> Self {
        Self {
            ver: PROTOCOL_VERSION,
            type_,
            chan,
            flags: 0,
            seq,
            payload,
        }
    }

    /// Append the full wire form (COBS-encoded + `0x00` delimiter) to `out`.
    pub fn encode(&self, out: &mut Vec<u8>) -> Result<(), FrameError> {
        if self.payload.len() > MTU_DEFAULT {
            return Err(FrameError::TooLarge);
        }
        let mut raw = Vec::with_capacity(HEADER_SIZE + self.payload.len() + CRC_SIZE);
        raw.push(self.ver);
        raw.push(self.type_);
        raw.push(self.chan);
        raw.push(self.flags);
        raw.extend_from_slice(&self.seq.to_le_bytes());
        raw.extend_from_slice(&(self.payload.len() as u16).to_le_bytes());
        raw.extend_from_slice(&self.payload);
        let crc = crc32c(&raw);
        raw.extend_from_slice(&crc.to_le_bytes());
        cobs::encode_delimited(&raw, out);
        Ok(())
    }

    /// Decode a COBS-decoded frame content (what [`cobs::Decoder`] emits).
    pub fn decode(raw: &[u8]) -> Result<Self, FrameError> {
        if raw.len() < HEADER_SIZE + CRC_SIZE {
            return Err(FrameError::TooShort);
        }
        let ver = raw[0];
        if ver != PROTOCOL_VERSION {
            return Err(FrameError::BadVersion);
        }
        let type_ = raw[1];
        let chan = raw[2];
        let flags = raw[3];
        let seq =
            u16::from_le_bytes(<[u8; 2]>::try_from(&raw[4..6]).map_err(|_| FrameError::TooShort)?);
        let len =
            u16::from_le_bytes(<[u8; 2]>::try_from(&raw[6..8]).map_err(|_| FrameError::TooShort)?)
                as usize;
        if raw.len() != HEADER_SIZE + len + CRC_SIZE {
            return Err(FrameError::BadLength);
        }
        let body_len = raw.len() - CRC_SIZE;
        let crc_stored = u32::from_le_bytes(
            <[u8; 4]>::try_from(&raw[body_len..]).map_err(|_| FrameError::TooShort)?,
        );
        if crc_stored != crc32c(&raw[..body_len]) {
            return Err(FrameError::BadCrc);
        }
        Ok(Self {
            ver,
            type_,
            chan,
            flags,
            seq,
            payload: raw[HEADER_SIZE..body_len].to_vec(),
        })
    }
}

/// Wire-byte decoder: bytes in, complete frames out (bad frames are reported,
/// the stream keeps resynchronizing — docs/07-gl-link-and-host-tools.md).
pub struct Decoder {
    inner: cobs::Decoder,
}

impl Decoder {
    /// `max_wire_frame` caps the decoded raw size (memory safety).
    pub fn new(max_wire_frame: usize) -> Self {
        Self {
            inner: cobs::Decoder::new(max_wire_frame),
        }
    }

    pub fn feed(&mut self, byte: u8) -> Option<Result<Frame, FrameError>> {
        self.inner.feed(byte).map(|raw| Frame::decode(&raw))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn decode_wire(wire: &[u8]) -> Vec<Result<Frame, FrameError>> {
        let mut dec = Decoder::new(4096);
        let mut out = Vec::new();
        for &b in wire {
            if let Some(r) = dec.feed(b) {
                out.push(r);
            }
        }
        out
    }

    #[test]
    fn roundtrip_empty_and_full_payloads() {
        for payload_len in [0usize, 1, 8, MTU_DEFAULT] {
            let f = Frame::new(0x03, 0, 42, vec![0xA5; payload_len]);
            let mut wire = Vec::new();
            f.encode(&mut wire)
                .map_err(|_| ())
                .unwrap_or_else(|_| panic!("encode"));
            let frames = decode_wire(&wire);
            assert_eq!(frames.len(), 1);
            match &frames[0] {
                Ok(got) => {
                    assert_eq!(got.type_, 0x03);
                    assert_eq!(got.seq, 42);
                    assert_eq!(got.payload, vec![0xA5; payload_len]);
                }
                Err(e) => panic!("decode failed: {e:?}"),
            }
        }
    }

    #[test]
    fn corrupted_crc_is_rejected() {
        let f = Frame::new(0x03, 0, 1, b"ping".to_vec());
        let mut wire = Vec::new();
        f.encode(&mut wire)
            .map_err(|_| ())
            .unwrap_or_else(|_| panic!("encode"));
        // flip a payload byte on the wire (survives COBS re-encode? flip inside
        // the encoded body — may alter block lengths, still a valid wire form)
        let mid = wire.len() / 2;
        if wire[mid] == 0 {
            wire[mid] = 0x01;
        } else {
            wire[mid] ^= 0x01;
        }
        let frames = decode_wire(&wire);
        assert!(
            frames
                .iter()
                .any(|r| matches!(r, Err(FrameError::BadCrc) | Err(FrameError::BadLength)))
        );
    }

    #[test]
    fn garbage_then_valid_frame_resyncs() {
        let mut wire = Vec::new();
        wire.extend_from_slice(&[0x05, 0x99, 0x13, 0x00]); // garbage frame
        let f = Frame::new(0x04, 0, 7, b"pong".to_vec());
        f.encode(&mut wire)
            .map_err(|_| ())
            .unwrap_or_else(|_| panic!("encode"));
        let frames = decode_wire(&wire);
        let valid = frames.iter().filter_map(|r| r.as_ref().ok()).count();
        assert_eq!(valid, 1, "exactly the valid frame must be recovered");
    }

    #[test]
    fn oversized_payload_rejected_at_encode() {
        let f = Frame::new(0x03, 0, 0, vec![0u8; MTU_DEFAULT + 1]);
        let mut wire = Vec::new();
        assert_eq!(f.encode(&mut wire), Err(FrameError::TooLarge));
    }
}
