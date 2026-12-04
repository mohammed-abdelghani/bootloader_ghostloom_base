//! COBS (Consistent Overhead Byte Stuffing) — docs/07-gl-link-and-host-tools.md: every frame is COBS
//! encoded and terminated by a `0x00` delimiter, so synchronization is
//! recovered after any error by skipping to the next `0x00`.

use alloc::vec::Vec;

/// Append the COBS encoding of `data` to `out` (no delimiter added here).
/// Empty data appends nothing — an empty wire frame is a bare delimiter.
pub fn encode(data: &[u8], out: &mut Vec<u8>) {
    if data.is_empty() {
        return;
    }
    let mut block_pos = out.len();
    out.push(0); // block-length placeholder
    let mut code: u8 = 1;
    for &byte in data {
        if byte != 0 {
            out.push(byte);
            code += 1;
            if code == 0xFF {
                // block full: 0xFF header means 254 literal bytes follow
                out[block_pos] = 0xFF;
                block_pos = out.len();
                out.push(0);
                code = 1;
            }
        } else {
            out[block_pos] = code;
            block_pos = out.len();
            out.push(0);
            code = 1;
        }
    }
    out[block_pos] = code;
}

/// Append `data` COBS-encoded plus the `0x00` frame delimiter.
pub fn encode_delimited(data: &[u8], out: &mut Vec<u8>) {
    encode(data, out);
    out.push(0x00);
}

/// Streaming decoder: feed wire bytes, receive complete decoded frames.
/// Garbage between frames is ignored until the next `0x00` (resync).
///
/// Key subtlety: the last block of a frame may encode the *delimiter zero* as
/// its implicit zero — the decoder can't know until it sees the next byte, so
/// the zero is kept PENDING and dropped when the delimiter arrives.
pub struct Decoder {
    out: Vec<u8>,
    code: u8,
    left: u8,
    pending_zero: bool,
    max_frame: usize,
}

impl Decoder {
    /// `max_frame` caps the decoded frame size (memory safety on garbage).
    pub fn new(max_frame: usize) -> Self {
        Self {
            out: Vec::new(),
            code: 0,
            left: 0,
            pending_zero: false,
            max_frame,
        }
    }

    fn reset(&mut self) {
        self.out.clear();
        self.code = 0;
        self.left = 0;
        self.pending_zero = false;
    }

    /// Feed one wire byte; returns a completed frame if the byte closed one.
    pub fn feed(&mut self, byte: u8) -> Option<Vec<u8>> {
        if byte == 0x00 {
            // delimiter: valid only at a block boundary — a delimiter landing
            // mid-block means the frame is torn/garbage: drop it and resync
            // (docs/07-gl-link-and-host-tools.md: skip until the next 0x00)
            let at_boundary = self.left == 0;
            if at_boundary && !self.out.is_empty() {
                let frame = core::mem::take(&mut self.out);
                self.reset();
                return Some(frame);
            }
            self.reset();
            return None;
        }
        // a pending implicit zero becomes real only if this byte is not the delimiter
        if self.pending_zero {
            if !self.push_literal(0x00) {
                return None;
            }
            self.pending_zero = false;
        }
        if self.left == 0 {
            // this byte is a block header
            let code = byte;
            self.code = code;
            if code == 0x01 {
                // empty block: implicit zero immediately (pending until we know
                // it is not the delimiter)
                self.pending_zero = true;
                return None;
            }
            self.left = code - 1;
            return None;
        }
        // literal byte inside a block
        self.left -= 1;
        if !self.push_literal(byte) {
            return None;
        }
        if self.left == 0 && self.code != 0xFF {
            // block ended without a 0xFF header: implicit zero follows
            self.pending_zero = true;
        }
        None
    }

    /// Push one decoded byte; resets on frame-size overflow.
    fn push_literal(&mut self, b: u8) -> bool {
        if self.out.len() >= self.max_frame {
            self.reset();
            return false;
        }
        self.out.push(b);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn roundtrip(data: &[u8]) {
        let mut enc = Vec::new();
        encode(data, &mut enc);
        // encoded bytes must contain no zero (delimiter must be unambiguous)
        assert!(!enc.contains(&0), "COBS output must be zero-free");
        let mut dec = Decoder::new(4096);
        let mut frames = Vec::new();
        for &b in &enc {
            if let Some(f) = dec.feed(b) {
                frames.push(f);
            }
        }
        if let Some(f) = dec.feed(0x00) {
            frames.push(f);
        }
        if data.is_empty() {
            // empty payload: the wire is a bare delimiter — no frame emitted
            assert!(frames.is_empty());
        } else {
            assert_eq!(frames.len(), 1);
            assert_eq!(frames[0], data);
        }
    }

    #[test]
    fn roundtrip_cases() {
        roundtrip(b"");
        roundtrip(b"a");
        roundtrip(b"hello world");
        roundtrip(&[0x00]); // single zero
        roundtrip(&[0x00, 0x00, 0x00]);
        roundtrip(&[0xFF; 300]); // long block with 0xFF continuation
        roundtrip(&(0..1000u32).map(|i| (i % 256) as u8).collect::<Vec<u8>>());
        roundtrip(
            &(0..600u32)
                .map(|i| {
                    if i % 97 == 0 {
                        0
                    } else {
                        (i * 7 % 255 + 1) as u8
                    }
                })
                .collect::<Vec<u8>>(),
        );
    }

    #[test]
    fn multiple_frames_in_stream() {
        let mut wire = Vec::new();
        encode_delimited(b"first", &mut wire);
        encode_delimited(b"", &mut wire); // empty frame (delimiter only) — dropped
        encode_delimited(b"second frame!", &mut wire);
        wire.extend_from_slice(&[0x00, 0x00]); // idle delimiters ignored
        let mut dec = Decoder::new(4096);
        let mut frames = Vec::new();
        for &b in &wire {
            if let Some(f) = dec.feed(b) {
                frames.push(f);
            }
        }
        assert_eq!(frames, vec![b"first".to_vec(), b"second frame!".to_vec()]);
    }

    #[test]
    fn resync_after_garbage() {
        // spec: docs/07-gl-link-and-host-tools.md — a torn frame (delimiter mid-block) is dropped,
        // and the next delimited frame decodes normally
        let mut wire = Vec::new();
        wire.extend_from_slice(&[0x07, 0x33, 0x11, 0x00]); // torn garbage segment
        encode_delimited(b"recovered", &mut wire);
        let mut dec = Decoder::new(4096);
        let mut frames = Vec::new();
        for &b in &wire {
            if let Some(f) = dec.feed(b) {
                frames.push(f);
            }
        }
        assert_eq!(frames, vec![b"recovered".to_vec()]);
    }

    #[test]
    fn oversized_frame_is_dropped_not_panicking() {
        let mut dec = Decoder::new(8);
        for b in [0xFFu8, 0x11, 0x22] {
            let _ = dec.feed(b);
        }
        for i in 0..64u8 {
            let _ = dec.feed(i.wrapping_add(1));
        }
        let _ = dec.feed(0x00);
        // decoder survives; next valid frame decodes normally
        let mut wire = Vec::new();
        encode_delimited(b"ok", &mut wire);
        let mut got = Vec::new();
        for &b in &wire {
            if let Some(f) = dec.feed(b) {
                got.push(f);
            }
        }
        assert_eq!(got, vec![b"ok".to_vec()]);
    }
}
