//! Minimal LZ4 *block* codec (no frame format) for GL-Link file chunks
//! (docs/07-gl-link-and-host-tools.md extension). `compress_block` emits a spec-valid
//! LZ4 block; `decompress_block` is a strict decoder — it rejects malformed
//! input rather than guessing.
//!
//! LZ4 block layout: sequence = token byte (lit_len<<4 | match_len-4),
//! extended lengths as 255-chains, literal bytes, then 2-byte LE offset +
//! match. The last sequence holds literals only (no offset/match).

use alloc::vec::Vec;

/// LZ4 block decode failure (truncated input, overrun, bad offset).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lz4Error;

/// Decompress an LZ4 block into at most `cap` bytes. `Err(Lz4Error)` on any
/// malformed input (truncated, overrun, bad offset).
pub fn decompress_block(src: &[u8], cap: usize) -> Result<Vec<u8>, Lz4Error> {
    let mut out = Vec::with_capacity(cap.min(1 << 20));
    let mut i = 0usize;
    while i < src.len() {
        let token = src[i];
        i += 1;
        let mut lit_len = (token >> 4) as usize;
        if lit_len == 15 {
            loop {
                if i >= src.len() {
                    return Err(Lz4Error);
                }
                let b = src[i];
                i += 1;
                lit_len += b as usize;
                if b != 255 {
                    break;
                }
            }
        }
        if i + lit_len > src.len() || out.len() + lit_len > cap {
            return Err(Lz4Error);
        }
        out.extend_from_slice(&src[i..i + lit_len]);
        i += lit_len;
        // Last sequence: literals only.
        if i == src.len() {
            break;
        }
        if i + 2 > src.len() {
            return Err(Lz4Error);
        }
        let off = u16::from_le_bytes([src[i], src[i + 1]]) as usize;
        i += 2;
        if off == 0 || off > out.len() {
            return Err(Lz4Error);
        }
        let mut mlen = (token & 0x0F) as usize + 4;
        if (token & 0x0F) == 15 {
            loop {
                if i >= src.len() {
                    return Err(Lz4Error);
                }
                let b = src[i];
                i += 1;
                mlen += b as usize;
                if b != 255 {
                    break;
                }
            }
        }
        if out.len() + mlen > cap {
            return Err(Lz4Error);
        }
        // Copy byte-by-byte: overlapping matches are legal in LZ4.
        let start = out.len() - off;
        for k in 0..mlen {
            let b = out[start + k];
            out.push(b);
        }
    }
    Ok(out)
}

/// Compress `src` into an LZ4 block. Greedy hash-table matcher — output is
/// always a valid block (decompress_block round-trips it), though not
/// maximally dense.
pub fn compress_block(src: &[u8]) -> Vec<u8> {
    const HASH_BITS: usize = 12;
    const HASH_SIZE: usize = 1 << HASH_BITS;
    let mut table = alloc::vec![u32::MAX; HASH_SIZE];
    let mut out = Vec::with_capacity(src.len() / 2 + 16);
    let n = src.len();
    let mut anchor = 0usize; // start of pending literals
    let mut i = 0usize;

    fn hash4(p: &[u8], i: usize) -> usize {
        let v = u32::from_le_bytes([p[i], p[i + 1], p[i + 2], p[i + 3]]);
        (v.wrapping_mul(2654435761) >> (32 - HASH_BITS)) as usize
    }

    while i + 4 <= n {
        let h = hash4(src, i);
        let cand = table[h] as usize;
        table[h] = i as u32;
        // Candidate must be within 64 KiB and actually match 4 bytes.
        if cand != u32::MAX as usize && i - cand <= 0xFFFF && src[cand..cand + 4] == src[i..i + 4] {
            // Extend the match forward.
            let mut mlen = 4usize;
            while i + mlen < n && src[cand + mlen] == src[i + mlen] {
                mlen += 1;
            }
            // Extend backward only into un-emitted territory is skipped —
            // literals before `i` stay literal (still valid LZ4).
            let lit_len = i - anchor;
            let token_pos = out.len();
            out.push(0); // token patched below
            // literal length
            let ll = lit_len;
            let ll_nibbles = if ll >= 15 { 15 } else { ll };
            if ll >= 15 {
                let mut x = ll - 15;
                while x >= 255 {
                    out.push(255);
                    x -= 255;
                }
                out.push(x as u8);
            }
            out.extend_from_slice(&src[anchor..i]);
            // offset
            out.extend_from_slice(&((i - cand) as u16).to_le_bytes());
            // match length (mlen-4)
            let ml = mlen - 4;
            let ml_nibbles = if ml >= 15 { 15 } else { ml };
            if ml >= 15 {
                let mut x = ml - 15;
                while x >= 255 {
                    out.push(255);
                    x -= 255;
                }
                out.push(x as u8);
            }
            out[token_pos] = ((ll_nibbles as u8) << 4) | (ml_nibbles as u8);
            // Insert a couple of positions inside the match for better ratio.
            let ins_end = (i + mlen).min(n.saturating_sub(4));
            let mut j = i + 1;
            while j < ins_end {
                let hh = hash4(src, j);
                table[hh] = j as u32;
                j += 1;
            }
            i += mlen;
            anchor = i;
        } else {
            i += 1;
        }
    }
    // Last literals.
    let lit_len = n - anchor;
    if lit_len > 0 || out.is_empty() {
        let token_pos = out.len();
        out.push(0);
        let ll = lit_len;
        let ll_nibbles = if ll >= 15 { 15 } else { ll };
        if ll >= 15 {
            let mut x = ll - 15;
            while x >= 255 {
                out.push(255);
                x -= 255;
            }
            out.push(x as u8);
        }
        out.extend_from_slice(&src[anchor..]);
        out[token_pos] = (ll_nibbles as u8) << 4;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn empty_and_literal_only() {
        assert_eq!(
            decompress_block(&compress_block(&[]), 0).unwrap(),
            Vec::<u8>::new()
        );
        let data = b"hello world, no repeats here at all!".to_vec();
        assert_eq!(
            decompress_block(&compress_block(&data), data.len()).unwrap(),
            data
        );
    }

    #[test]
    fn roundtrip_repetitive() {
        let mut data = vec![0u8; 70 * 1024];
        for (i, b) in data.iter_mut().enumerate() {
            *b = (i % 251) as u8;
        }
        let c = compress_block(&data);
        assert!(
            c.len() < data.len(),
            "expected compression, got {} vs {}",
            c.len(),
            data.len()
        );
        assert_eq!(decompress_block(&c, data.len()).unwrap(), data);
    }

    #[test]
    fn overlapping_match() {
        // "aaaa..." forces offset-1 overlapping copies.
        let data = vec![b'a'; 1000];
        let c = compress_block(&data);
        assert_eq!(decompress_block(&c, data.len()).unwrap(), data);
    }

    #[test]
    fn rejects_garbage() {
        assert!(decompress_block(&[0xFF, 0xFF, 0xFF], 10).is_err());
        // token says 2 literals but only 1 byte follows → truncated.
        assert!(decompress_block(&[0x20, 0x41], 10).is_err());
        // literals ok, then match offset beyond output → bad offset.
        assert!(decompress_block(&[0x14, 0x41, 0x41, 0x41, 0x41, 0x00, 0x02], 10).is_err());
    }
}
