//! Black Box ring (docs/02-components.md): a crash-surviving log in reserved memory.
//!
//! Record layout per spec: `ts_us` (8), `stage` (1), `level` (1), `len` (2),
//! then text and CRC32C per record, one record per fixed 128-byte slot in a
//! textbook ring (head plus count). No variable-length wrap math: a torn
//! record corrupts exactly its own slot and every other slot survives.
//!
//! Header carries magic/version/sizes/head/count/session_id/CRC. On
//! corruption: fail-safe wipe. Written by the payload only, before
//! handoff (docs/02-components.md).

use crate::{LogLevel, Stage};
use alloc::string::String;
use alloc::vec::Vec;

/// Header magic ("GLBBX01" + NUL pad to 8).
pub const BB_MAGIC: [u8; 8] = *b"GLBBX01\0";
/// Fixed header size.
pub const BB_HEADER_SIZE: usize = 64;
/// Fixed slot size (one record per slot).
pub const BB_SLOT_SIZE: usize = 128;
/// Max text bytes per record (slot-bounded).
pub const MAX_TEXT: usize = BB_SLOT_SIZE - 18; // 110

const BB_VERSION: u32 = 1;
const REC_FIXED: usize = 12; // ts(8) + stage(1) + level(1) + len(2)
const REC_CRC: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BbError {
    TooSmall,
    Corrupt,
    Full,
}

/// One decoded log record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogRecord {
    pub ts_us: u64,
    pub stage: Stage,
    pub level: LogLevel,
    pub text: String,
}

// CRC-32C (in-tree per docs/04-development.md — the algorithm is small and standard).
// Slice-by-8 tables: records are small but the code path is shared with the
// verify hot loop shape — same implementation everywhere by design.
const POLY: u32 = 0x82F6_3B78;
const CRC_INIT: u32 = 0xFFFF_FFFF;

const fn build_tables() -> [[u32; 256]; 8] {
    let mut tables = [[0u32; 256]; 8];
    let mut i = 0usize;
    while i < 256 {
        let mut crc = i as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ POLY
            } else {
                crc >> 1
            };
            bit += 1;
        }
        tables[0][i] = crc;
        i += 1;
    }
    // tables[k][i] = CRC of byte `i` followed by k zero bytes.
    let mut k = 1usize;
    while k < 8 {
        let mut i = 0usize;
        while i < 256 {
            let prev = tables[k - 1][i];
            tables[k][i] = (prev >> 8) ^ tables[0][(prev & 0xFF) as usize];
            i += 1;
        }
        k += 1;
    }
    tables
}

static TABLES: [[u32; 256]; 8] = build_tables();

fn crc32c(data: &[u8]) -> u32 {
    let mut crc = CRC_INIT;
    let (chunks, rem) = data.as_chunks::<8>();
    for c in chunks {
        let y = (crc as u64) ^ u64::from_le_bytes(*c);
        crc = TABLES[7][(y & 0xFF) as usize]
            ^ TABLES[6][((y >> 8) & 0xFF) as usize]
            ^ TABLES[5][((y >> 16) & 0xFF) as usize]
            ^ TABLES[4][((y >> 24) & 0xFF) as usize]
            ^ TABLES[3][((y >> 32) & 0xFF) as usize]
            ^ TABLES[2][((y >> 40) & 0xFF) as usize]
            ^ TABLES[1][((y >> 48) & 0xFF) as usize]
            ^ TABLES[0][(y >> 56) as usize];
    }
    for &b in rem {
        crc = TABLES[0][((crc ^ b as u32) & 0xFF) as usize] ^ (crc >> 8);
    }
    crc ^ CRC_INIT
}

/// The ring writer/reader over a caller-owned memory region.
pub struct BlackBox {
    base: *mut u8,
    region_len: usize,
    slots_off: usize,
}

// SAFETY: the region is owned by the caller (payload-reserved memory); the
// BlackBox is the single writer (single core, AP-7) and never aliases.
unsafe impl Send for BlackBox {}

/// Header offsets: magic(0) version(8) region_size(12) slots_off(16)
/// slot_count(20) head(24) count(28) session(32..48) reserved(48..60) crc(60).
const F_VERSION: usize = 8;
const F_REGION_SIZE: usize = 12;
const F_SLOTS_OFF: usize = 16;
const F_SLOT_COUNT: usize = 20;
const F_HEAD: usize = 24;
const F_COUNT: usize = 28;
const F_SESSION: usize = 32;

impl BlackBox {
    /// Attach to `region` and validate an existing box; on corruption or a
    /// foreign/absent box, wipe it fresh (fail-safe).
    pub fn attach_or_init(region: &mut [u8], session_id: [u8; 16]) -> Result<Self, BbError> {
        if region.len() < BB_HEADER_SIZE + BB_SLOT_SIZE {
            return Err(BbError::TooSmall);
        }
        match Self::validate_header(region) {
            Ok(()) => Ok(Self {
                base: region.as_mut_ptr(),
                region_len: region.len(),
                slots_off: BB_HEADER_SIZE,
            }),
            Err(_) => {
                let mut bb = Self {
                    base: region.as_mut_ptr(),
                    region_len: region.len(),
                    slots_off: BB_HEADER_SIZE,
                };
                bb.fresh(session_id);
                Ok(bb)
            }
        }
    }

    fn hdr_field(region: &[u8], off: usize) -> u32 {
        u32::from_le_bytes(<[u8; 4]>::try_from(&region[off..off + 4]).unwrap_or([0; 4]))
    }

    /// Wipe and start a fresh box (fail-safe path).
    pub fn fresh(&mut self, session_id: [u8; 16]) {
        let n = self.region_len;
        // SAFETY: `base..base+region_len` is the caller-owned reserved
        // region passed to attach_or_init; BlackBox is the single writer
        // (single core) and the slice covers exactly that region.
        let region = unsafe { core::slice::from_raw_parts_mut(self.base, n) };
        region.fill(0);
        region[0..8].copy_from_slice(&BB_MAGIC);
        region[F_VERSION..F_VERSION + 4].copy_from_slice(&BB_VERSION.to_le_bytes());
        region[F_REGION_SIZE..F_REGION_SIZE + 4].copy_from_slice(&(n as u32).to_le_bytes());
        region[F_SLOTS_OFF..F_SLOTS_OFF + 4]
            .copy_from_slice(&(self.slots_off as u32).to_le_bytes());
        let slots = (n - self.slots_off) / BB_SLOT_SIZE;
        region[F_SLOT_COUNT..F_SLOT_COUNT + 4].copy_from_slice(&(slots as u32).to_le_bytes());
        // head = count = 0 (already zeroed)
        region[F_SESSION..F_SESSION + 16].copy_from_slice(&session_id);
        let crc = crc32c(&region[0..60]);
        region[60..64].copy_from_slice(&crc.to_le_bytes());
    }

    fn validate_header(region: &[u8]) -> Result<(), BbError> {
        if region.len() < BB_HEADER_SIZE {
            return Err(BbError::TooSmall);
        }
        if region[0..8] != BB_MAGIC {
            return Err(BbError::Corrupt);
        }
        let stored =
            u32::from_le_bytes(<[u8; 4]>::try_from(&region[60..64]).map_err(|_| BbError::Corrupt)?);
        if stored != crc32c(&region[0..60]) {
            return Err(BbError::Corrupt);
        }
        if Self::hdr_field(region, F_VERSION) != BB_VERSION {
            return Err(BbError::Corrupt);
        }
        if Self::hdr_field(region, F_REGION_SIZE) as usize != region.len() {
            return Err(BbError::Corrupt);
        }
        let slots = Self::hdr_field(region, F_SLOT_COUNT) as usize;
        if slots == 0
            || Self::hdr_field(region, F_SLOTS_OFF) as usize + slots * BB_SLOT_SIZE > region.len()
        {
            return Err(BbError::Corrupt);
        }
        if Self::hdr_field(region, F_HEAD) as usize >= slots
            || Self::hdr_field(region, F_COUNT) as usize > slots
        {
            return Err(BbError::Corrupt);
        }
        Ok(())
    }

    fn hdr_set(&mut self, off: usize, v: u32) {
        // SAFETY: `base..base+region_len` is the caller-owned reserved
        // region; single writer, slice covers exactly that region.
        let region = unsafe { core::slice::from_raw_parts_mut(self.base, self.region_len) };
        region[off..off + 4].copy_from_slice(&v.to_le_bytes());
        let crc = crc32c(&region[0..60]);
        region[60..64].copy_from_slice(&crc.to_le_bytes());
    }

    fn head(&self) -> usize {
        // SAFETY: `base..base+region_len` is the caller-owned reserved
        // region; read-only view, slice covers exactly that region.
        let region = unsafe { core::slice::from_raw_parts(self.base, self.region_len) };
        Self::hdr_field(region, F_HEAD) as usize
    }

    fn count(&self) -> usize {
        // SAFETY: `base..base+region_len` is the caller-owned reserved
        // region; read-only view, slice covers exactly that region.
        let region = unsafe { core::slice::from_raw_parts(self.base, self.region_len) };
        Self::hdr_field(region, F_COUNT) as usize
    }

    fn slots(&self) -> usize {
        (self.region_len - self.slots_off) / BB_SLOT_SIZE
    }

    /// Append one record (text truncated to the slot). No allocation — safe in
    /// the panic handler.
    pub fn push(
        &mut self,
        ts_us: u64,
        stage: Stage,
        level: LogLevel,
        text: &str,
    ) -> Result<(), BbError> {
        // SAFETY: `base..base+region_len` is the caller-owned reserved
        // region; single writer, slice covers exactly that region.
        let region = unsafe { core::slice::from_raw_parts_mut(self.base, self.region_len) };
        let text_b = text.as_bytes();
        let len = text_b.len().min(MAX_TEXT);
        let head = self.head();
        let slots = self.slots();
        let at = self.slots_off + head * BB_SLOT_SIZE;

        region[at..at + 8].copy_from_slice(&ts_us.to_le_bytes());
        region[at + 8] = stage.as_u8();
        region[at + 9] = level.as_u8();
        region[at + 10..at + 12].copy_from_slice(&(len as u16).to_le_bytes());
        region[at + 12..at + 12 + len].copy_from_slice(&text_b[..len]);
        // zero the unused text tail for byte-determinism, then the CRC
        for b in &mut region[at + REC_FIXED + len..at + REC_FIXED + MAX_TEXT] {
            *b = 0;
        }
        let crc = crc32c(&region[at..at + REC_FIXED + MAX_TEXT]);
        region[at + REC_FIXED + MAX_TEXT..at + REC_FIXED + MAX_TEXT + REC_CRC]
            .copy_from_slice(&crc.to_le_bytes());

        let new_head = (head + 1) % slots;
        let count = (self.count() + 1).min(slots);
        self.hdr_set(F_HEAD, new_head as u32);
        self.hdr_set(F_COUNT, count as u32);
        Ok(())
    }

    /// Recover all valid records (oldest first). A slot with a bad CRC is
    /// skipped — a torn record never hides the rest.
    pub fn read_all(&mut self) -> Vec<LogRecord> {
        // SAFETY: `base..base+region_len` is the caller-owned reserved
        // region; read-only view, slice covers exactly that region.
        let region = unsafe { core::slice::from_raw_parts(self.base, self.region_len) };
        let slots = self.slots();
        let head = self.head();
        let count = self.count().min(slots);
        let mut out = Vec::new();
        for i in 0..count {
            let slot = (head + slots - count + i) % slots;
            let at = self.slots_off + slot * BB_SLOT_SIZE;
            let len = u16::from_le_bytes(
                <[u8; 2]>::try_from(&region[at + 10..at + 12]).unwrap_or([0; 2]),
            ) as usize;
            if len > MAX_TEXT {
                continue;
            }
            let stored = u32::from_le_bytes(
                <[u8; 4]>::try_from(
                    &region[at + REC_FIXED + MAX_TEXT..at + REC_FIXED + MAX_TEXT + REC_CRC],
                )
                .unwrap_or([0; 4]),
            );
            if stored != crc32c(&region[at..at + REC_FIXED + MAX_TEXT]) {
                continue; // torn slot: skip, others survive
            }
            let ts = u64::from_le_bytes(<[u8; 8]>::try_from(&region[at..at + 8]).unwrap_or([0; 8]));
            let stage = Stage::from_u8(region[at + 8]);
            let level = LogLevel::from_u8(region[at + 9]);
            let text =
                String::from_utf8_lossy(&region[at + REC_FIXED..at + REC_FIXED + len]).into_owned();
            out.push(LogRecord {
                ts_us: ts,
                stage,
                level,
                text,
            });
        }
        out
    }

    /// Explicit wipe (post-Verify CLEAN + export, session end).
    pub fn wipe(&mut self) {
        let session = {
            // SAFETY: `base..base+region_len` is the caller-owned reserved
            // region; read-only view, slice covers exactly that region.
            let region = unsafe { core::slice::from_raw_parts(self.base, self.region_len) };
            let mut s = [0u8; 16];
            s.copy_from_slice(&region[F_SESSION..F_SESSION + 16]);
            s
        };
        self.fresh(session);
    }
}
