//! Shadow region header (docs/01-architecture.md): fixed 4 KiB page describing the regions,
//! protected by CRC32C. Index numbers (not pointers) keep the map valid across
//! warm resets where `dram_retention` is claimed and measured.

use crate::crc32c::crc32c;
use crate::error::GhostError;

/// Total size of the header page (docs/01-architecture.md).
pub const HEADER_SIZE: usize = 4096;

/// Fixed magic identifying the shadow region ("GLSHDW01").
pub const MAGIC: [u8; 8] = *b"GLSHDW01";

/// On-shadow format version.
pub const FORMAT_VERSION: u32 = 1;

/// Header flags: layer survives warm reset (needs `dram_retention` measured).
pub const FLAG_WARM_SURVIVE: u32 = 1 << 0;
/// Header flags: pages are LZ4-compressed (docs/10-design-decisions.md).
pub const FLAG_COMPRESSED: u32 = 1 << 1;
/// Header flags: previous session ended abnormally (crash/reset).
pub const FLAG_DIRTY_SHUTDOWN: u32 = 1 << 2;

/// Byte offsets inside the header page (little-endian fields).
const OFF_VERSION: usize = 8;
const OFF_FLAGS: usize = 12;
const OFF_BLOCK_SHIFT: usize = 16;
const OFF_MAP: usize = 24;
const OFF_LOG: usize = 32;
const OFF_DATA: usize = 40;
const OFF_REGION_SIZE: usize = 48;
const OFF_SESSION: usize = 56;
const OFF_GENERATION: usize = 72;
const OFF_CRC: usize = HEADER_SIZE - 4;

/// Parsed shadow region header.
// spec: docs/01-architecture.md (header field table)
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShadowHeader {
    pub version: u32,
    pub flags: u32,
    /// Block size = 2^block_shift (default 12 = 4 KiB; allowed 9..=16).
    pub block_shift: u32,
    pub map_off: u64,
    pub log_off: u64,
    pub data_off: u64,
    pub region_size: u64,
    pub session_id: [u8; 16],
    /// Increments with every header commit.
    pub generation: u64,
}

impl ShadowHeader {
    /// New header with sane defaults for a freshly built region.
    pub fn new(block_shift: u32, flags: u32, region_size: u64) -> Self {
        Self {
            version: FORMAT_VERSION,
            flags,
            block_shift,
            map_off: HEADER_SIZE as u64,
            log_off: 0,
            data_off: HEADER_SIZE as u64,
            region_size,
            session_id: [0; 16],
            generation: 0,
        }
    }

    /// Encode into `out` (must be at least [`HEADER_SIZE`]); fills with zeros,
    /// writes fields little-endian and the CRC32C over the whole page.
    pub fn encode(&self, out: &mut [u8]) -> Result<(), GhostError> {
        if out.len() < HEADER_SIZE {
            return Err(GhostError::BadConfig);
        }
        let page = &mut out[..HEADER_SIZE];
        page.fill(0);
        page[0..8].copy_from_slice(&MAGIC);
        page[OFF_VERSION..OFF_VERSION + 4].copy_from_slice(&self.version.to_le_bytes());
        page[OFF_FLAGS..OFF_FLAGS + 4].copy_from_slice(&self.flags.to_le_bytes());
        page[OFF_BLOCK_SHIFT..OFF_BLOCK_SHIFT + 4].copy_from_slice(&self.block_shift.to_le_bytes());
        page[OFF_MAP..OFF_MAP + 8].copy_from_slice(&self.map_off.to_le_bytes());
        page[OFF_LOG..OFF_LOG + 8].copy_from_slice(&self.log_off.to_le_bytes());
        page[OFF_DATA..OFF_DATA + 8].copy_from_slice(&self.data_off.to_le_bytes());
        page[OFF_REGION_SIZE..OFF_REGION_SIZE + 8].copy_from_slice(&self.region_size.to_le_bytes());
        page[OFF_SESSION..OFF_SESSION + 16].copy_from_slice(&self.session_id);
        page[OFF_GENERATION..OFF_GENERATION + 8].copy_from_slice(&self.generation.to_le_bytes());
        let crc = crc32c(&page[..OFF_CRC]);
        page[OFF_CRC..].copy_from_slice(&crc.to_le_bytes());
        Ok(())
    }

    /// Decode and validate: magic + CRC32C must match, else
    /// [`GhostError::HeaderCorrupt`] (fail-safe: caller wipes the region).
    pub fn decode(buf: &[u8]) -> Result<Self, GhostError> {
        if buf.len() < HEADER_SIZE {
            return Err(GhostError::HeaderCorrupt);
        }
        let page = &buf[..HEADER_SIZE];
        let magic = <[u8; 8]>::try_from(&page[0..8]).map_err(|_| GhostError::HeaderCorrupt)?;
        if magic != MAGIC {
            return Err(GhostError::HeaderCorrupt);
        }
        let stored = u32::from_le_bytes(
            <[u8; 4]>::try_from(&page[OFF_CRC..]).map_err(|_| GhostError::HeaderCorrupt)?,
        );
        if stored != crc32c(&page[..OFF_CRC]) {
            return Err(GhostError::HeaderCorrupt);
        }
        Ok(Self {
            version: rd_u32(page, OFF_VERSION)?,
            flags: rd_u32(page, OFF_FLAGS)?,
            block_shift: rd_u32(page, OFF_BLOCK_SHIFT)?,
            map_off: rd_u64(page, OFF_MAP)?,
            log_off: rd_u64(page, OFF_LOG)?,
            data_off: rd_u64(page, OFF_DATA)?,
            region_size: rd_u64(page, OFF_REGION_SIZE)?,
            session_id: <[u8; 16]>::try_from(&page[OFF_SESSION..OFF_SESSION + 16])
                .map_err(|_| GhostError::HeaderCorrupt)?,
            generation: rd_u64(page, OFF_GENERATION)?,
        })
    }
}

fn rd_u32(page: &[u8], off: usize) -> Result<u32, GhostError> {
    Ok(u32::from_le_bytes(
        <[u8; 4]>::try_from(&page[off..off + 4]).map_err(|_| GhostError::HeaderCorrupt)?,
    ))
}

fn rd_u64(page: &[u8], off: usize) -> Result<u64, GhostError> {
    Ok(u64::from_le_bytes(
        <[u8; 8]>::try_from(&page[off..off + 8]).map_err(|_| GhostError::HeaderCorrupt)?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn must<T>(r: Result<T, GhostError>) -> T {
        match r {
            Ok(v) => v,
            Err(e) => panic!("unexpected error: {e:?}"),
        }
    }

    #[test]
    fn roundtrip() {
        let mut buf = vec![0xAA; 8192];
        let hdr = ShadowHeader {
            version: FORMAT_VERSION,
            flags: FLAG_WARM_SURVIVE | FLAG_COMPRESSED,
            block_shift: 12,
            map_off: 4096,
            log_off: 8192,
            data_off: 16384,
            region_size: 1 << 20,
            session_id: [7; 16],
            generation: 42,
        };
        must(hdr.encode(&mut buf));
        let back = must(ShadowHeader::decode(&buf));
        assert_eq!(hdr, back);
        // bytes beyond the header are untouched
        assert_eq!(buf[4096], 0xAA);
    }

    #[test]
    fn corrupt_magic_detected() {
        let mut buf = vec![0u8; HEADER_SIZE];
        must(ShadowHeader::new(12, 0, 1 << 16).encode(&mut buf));
        buf[0] = b'X';
        assert_eq!(ShadowHeader::decode(&buf), Err(GhostError::HeaderCorrupt));
    }

    #[test]
    fn corrupt_crc_detected() {
        let mut buf = vec![0u8; HEADER_SIZE];
        must(ShadowHeader::new(12, 0, 1 << 16).encode(&mut buf));
        buf[100] ^= 0xFF;
        assert_eq!(ShadowHeader::decode(&buf), Err(GhostError::HeaderCorrupt));
    }

    #[test]
    fn short_buffer_rejected() {
        assert_eq!(
            ShadowHeader::decode(&[0u8; 64]),
            Err(GhostError::HeaderCorrupt)
        );
    }
}
