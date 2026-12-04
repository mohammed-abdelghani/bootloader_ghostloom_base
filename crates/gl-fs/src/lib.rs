//! gl-fs — read-only FAT filesystem over [`BlockRead`] (docs/01-architecture.md).
//!
//! Scope (Phase-0 base batch): FAT12/16/32 BPB parsing, FAT chain walking,
//! 8.3 short-name directory lookup, and cluster-streamed file reads. Long
//! File Name entries are skipped (short names only); ext4 is a later batch
//! (docs/08-hardware-bring-up.md). All logic is host-testable (AP-5).
//!
//! spec: docs/01-architecture.md (gl-fs) + docs/02-components.md (BlockRead)

#![no_std]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]
extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;
use gl_hal::{BlkError, BlockRead};

/// Filesystem errors (typed enum per crate, AGENTS.md).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FsError {
    Io(BlkError),
    BadBpb,
    Unsupported(&'static str),
    BadFat,
    BadChain,
    NotFound,
    NotDir,
    IsDir,
    BadPath,
}

impl core::fmt::Display for FsError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "block i/o: {e}"),
            Self::BadBpb => f.write_str("bad FAT boot sector"),
            Self::Unsupported(what) => write!(f, "unsupported FAT feature: {what}"),
            Self::BadFat => f.write_str("corrupt FAT table"),
            Self::BadChain => f.write_str("broken cluster chain"),
            Self::NotFound => f.write_str("path not found"),
            Self::NotDir => f.write_str("not a directory"),
            Self::IsDir => f.write_str("is a directory"),
            Self::BadPath => f.write_str("bad path"),
        }
    }
}

impl From<BlkError> for FsError {
    fn from(e: BlkError) -> Self {
        Self::Io(e)
    }
}

type R<T> = Result<T, FsError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FatKind {
    Fat12,
    Fat16,
    Fat32,
}

#[derive(Debug, Clone, Copy)]
struct Bpb {
    sector_size: usize,
    spc: usize,
    reserved: u64,
    fats: u64,
    root_entries: u32,
    total_sectors: u64,
    fat_sectors16: u64,
    fat_sectors32: u64,
    root_cluster: u32,
}

fn u16le(b: &[u8], off: usize) -> R<u16> {
    let s = b.get(off..off + 2).ok_or(FsError::BadBpb)?;
    Ok(u16::from_le_bytes([s[0], s[1]]))
}
fn u32le(b: &[u8], off: usize) -> R<u32> {
    let s = b.get(off..off + 4).ok_or(FsError::BadBpb)?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}
impl Bpb {
    fn parse(b: &[u8], device_sectors: u64) -> R<Self> {
        if b.len() < 512 {
            return Err(FsError::BadBpb);
        }
        let sector_size = usize::from(u16le(b, 11)?);
        if sector_size < 512 || !sector_size.is_power_of_two() {
            return Err(FsError::BadBpb);
        }
        if b.get(sector_size - 2) != Some(&0x55) || b.get(sector_size - 1) != Some(&0xAA) {
            return Err(FsError::BadBpb);
        }
        let spc = usize::from(b[13]);
        if spc == 0 || !spc.is_power_of_two() {
            return Err(FsError::BadBpb);
        }
        let reserved = u64::from(u16le(b, 14)?);
        let fats = u64::from(b[16]);
        let root_entries = u32::from(u16le(b, 17)?);
        let total16 = u64::from(u16le(b, 19)?);
        let total32 = u64::from(u32le(b, 32)?);
        let total_sectors = if total16 != 0 { total16 } else { total32 };
        let total_sectors = if total_sectors == 0 {
            device_sectors
        } else {
            total_sectors
        };
        if reserved == 0 || fats == 0 || total_sectors == 0 {
            return Err(FsError::BadBpb);
        }
        Ok(Self {
            sector_size,
            spc,
            reserved,
            fats,
            root_entries,
            total_sectors,
            fat_sectors16: u64::from(u16le(b, 22)?),
            fat_sectors32: u64::from(u32le(b, 36)?),
            root_cluster: u32le(b, 44)?,
        })
    }
}

/// One directory entry (8.3 short name only).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirEntry {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub cluster: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DirRef {
    Root,
    Cluster(u32),
}

/// Read-only FAT filesystem mounted on a partition of a [`BlockRead`] device.
pub struct FatFs<'a, B: BlockRead + ?Sized> {
    dev: &'a mut B,
    start_lba: u64,
    bs: usize,
    bpb: Bpb,
    kind: FatKind,
    root_lba: u64,
    root_dir_sectors: u64,
    data_lba: u64,
    cluster_bytes: u64,
    cluster_count: u64,
    root_cluster: u32,
}

impl<'a, B: BlockRead + ?Sized> FatFs<'a, B> {
    /// Mount the FAT partition starting at device LBA `start_lba` spanning
    /// `blocks` device blocks. `blocks == 0` uses the rest of the device.
    pub fn mount(dev: &'a mut B, start_lba: u64, blocks: u64) -> R<Self> {
        let bs32 = dev.block_size();
        if bs32 == 0 || !bs32.is_power_of_two() {
            return Err(FsError::BadBpb);
        }
        let bs = bs32 as usize;
        let avail = dev.num_blocks().saturating_sub(start_lba);
        if avail == 0 {
            return Err(FsError::BadBpb);
        }
        let blocks = if blocks == 0 {
            avail
        } else {
            blocks.min(avail)
        };
        let mut boot = alloc::vec![0u8; bs];
        dev.read_blocks(start_lba, &mut boot)?;
        let bpb = Bpb::parse(&boot, blocks)?;
        if bpb.sector_size != bs {
            return Err(FsError::Unsupported("sector size != block size"));
        }

        let root_dir_sectors = if bpb.root_entries == 0 {
            0
        } else {
            (u64::from(bpb.root_entries) * 32).div_ceil(bs as u64)
        };
        // FAT kind: FAT32 always has root_entries == 0; otherwise use the
        // cluster-count thresholds (FAT12 < 4085 <= FAT16).
        let (kind, fat_sectors, data_rel) = if bpb.root_entries == 0 && bpb.fat_sectors32 != 0 {
            let fs = bpb.fat_sectors32;
            let data = bpb
                .reserved
                .checked_add(bpb.fats.checked_mul(fs).ok_or(FsError::BadBpb)?)
                .ok_or(FsError::BadBpb)?;
            (FatKind::Fat32, fs, data)
        } else {
            let fs = bpb.fat_sectors16;
            let data = bpb
                .reserved
                .checked_add(bpb.fats.checked_mul(fs).ok_or(FsError::BadBpb)?)
                .and_then(|v| v.checked_add(root_dir_sectors))
                .ok_or(FsError::BadBpb)?;
            let data_sectors = bpb.total_sectors.checked_sub(data).ok_or(FsError::BadBpb)?;
            let clusters = data_sectors / bpb.spc as u64;
            let kind = if clusters < 4085 {
                FatKind::Fat12
            } else {
                FatKind::Fat16
            };
            (kind, fs, data)
        };
        if fat_sectors == 0 {
            return Err(FsError::BadBpb);
        }
        let data_sectors = bpb
            .total_sectors
            .checked_sub(data_rel)
            .ok_or(FsError::BadBpb)?;
        let cluster_count = data_sectors / bpb.spc as u64;
        if cluster_count == 0 {
            return Err(FsError::BadBpb);
        }
        let root_cluster = if kind == FatKind::Fat32 {
            bpb.root_cluster
        } else {
            0
        };
        if kind == FatKind::Fat32 && root_cluster < 2 {
            return Err(FsError::BadBpb);
        }
        let root_lba = start_lba + bpb.reserved + bpb.fats * fat_sectors;
        let data_lba = start_lba + data_rel;
        let cluster_bytes = bpb.spc as u64 * bs as u64;
        Ok(Self {
            dev,
            start_lba,
            bs,
            bpb,
            kind,
            root_lba,
            root_dir_sectors,
            data_lba,
            cluster_bytes,
            cluster_count,
            root_cluster,
        })
    }

    fn read_abs(&mut self, lba: u64, buf: &mut [u8]) -> R<()> {
        if !buf.len().is_multiple_of(self.bs) {
            return Err(FsError::Unsupported("unaligned buffer"));
        }
        self.dev.read_blocks(lba, buf)?;
        Ok(())
    }

    /// Read `len` bytes at partition-relative byte offset `off`.
    fn read_part(&mut self, off: u64, len: usize) -> R<Vec<u8>> {
        let bs = self.bs as u64;
        let sector = off / bs;
        let skip = (off % bs) as usize;
        let need = skip + len;
        let sectors = (need as u64).div_ceil(bs) as usize;
        let mut buf = alloc::vec![0u8; sectors * self.bs];
        self.read_abs(self.start_lba + sector, &mut buf)?;
        Ok(buf[skip..skip + len].to_vec())
    }

    fn cluster_lba(&self, cluster: u32) -> u64 {
        debug_assert!(cluster >= 2);
        self.data_lba + u64::from(cluster - 2) * (self.bpb.spc as u64)
    }

    fn read_cluster(&mut self, cluster: u32) -> R<Vec<u8>> {
        if cluster < 2 || cluster as u64 > self.cluster_count + 1 {
            return Err(FsError::BadFat);
        }
        let mut buf = alloc::vec![0u8; self.cluster_bytes as usize];
        self.read_abs(self.cluster_lba(cluster), &mut buf)?;
        Ok(buf)
    }

    fn fat_next(&mut self, cluster: u32) -> R<Option<u32>> {
        let fat_rel = self.bpb.reserved * self.bs as u64;
        let (val, eoc) = match self.kind {
            FatKind::Fat12 => {
                let off = fat_rel + u64::from(cluster) + u64::from(cluster / 2);
                let b = self.read_part(off, 2)?;
                let raw = u16::from_le_bytes([b[0], b[1]]);
                let v = if cluster.is_multiple_of(2) {
                    raw & 0x0FFF
                } else {
                    raw >> 4
                };
                (u32::from(v), 0x0FF8)
            }
            FatKind::Fat16 => {
                let off = fat_rel + u64::from(cluster) * 2;
                let b = self.read_part(off, 2)?;
                let v = u16::from_le_bytes([b[0], b[1]]);
                (u32::from(v), 0xFFF8)
            }
            FatKind::Fat32 => {
                let off = fat_rel + u64::from(cluster) * 4;
                let b = self.read_part(off, 4)?;
                let v = u32::from_le_bytes([b[0], b[1], b[2], b[3]]) & 0x0FFF_FFFF;
                (v, 0x0FFF_FFF8)
            }
        };
        if val == 0 {
            return Err(FsError::BadFat);
        }
        if val >= eoc {
            return Ok(None);
        }
        if val < 2 || val as u64 > self.cluster_count + 1 {
            return Err(FsError::BadFat);
        }
        Ok(Some(val))
    }

    fn read_chain(&mut self, start: u32) -> R<Vec<u8>> {
        let mut out = Vec::new();
        let mut c = start;
        let mut guard = 0u64;
        loop {
            if c < 2 {
                return Err(FsError::BadFat);
            }
            guard += 1;
            if guard > self.cluster_count + 2 {
                return Err(FsError::BadChain);
            }
            out.extend_from_slice(&self.read_cluster(c)?);
            match self.fat_next(c)? {
                Some(n) => c = n,
                None => return Ok(out),
            }
        }
    }

    fn root_bytes(&mut self) -> R<Vec<u8>> {
        if self.kind == FatKind::Fat32 {
            return self.read_chain(self.root_cluster);
        }
        let bytes = self.root_dir_sectors * self.bs as u64;
        let mut buf = alloc::vec![0u8; bytes as usize];
        self.read_abs(self.root_lba, &mut buf)?;
        Ok(buf)
    }

    fn dir_bytes(&mut self, dir: DirRef) -> R<Vec<u8>> {
        match dir {
            DirRef::Root => self.root_bytes(),
            DirRef::Cluster(c) => self.read_chain(c),
        }
    }

    fn components(path: &str) -> R<Vec<String>> {
        let mut out = Vec::new();
        for part in path.split('/') {
            if part.is_empty() || part == "." {
                continue;
            }
            if part == ".." {
                if out.pop().is_none() {
                    return Err(FsError::BadPath);
                }
                continue;
            }
            if out.len() >= 32 {
                return Err(FsError::BadPath);
            }
            out.push(String::from(part));
        }
        Ok(out)
    }

    fn to_short(comp: &str) -> Option<String> {
        let up: String = comp
            .bytes()
            .map(|b| b.to_ascii_uppercase() as char)
            .collect();
        let (base, ext) = match up.find('.') {
            Some(i) => (&up[..i], &up[i + 1..]),
            None => (up.as_str(), ""),
        };
        if base.len() > 8
            || ext.len() > 3
            || ext.contains('.')
            || (base.is_empty() && !ext.is_empty())
        {
            return None;
        }
        if ext.is_empty() {
            Some(String::from(base))
        } else {
            // Manual concat — `format!` with a runtime &str arg hangs on the
            // bare-metal aarch64-none guest (fmt::rt machinery); keep the FS
            // path fmt-free. Output is identical: "BASE.EXT".
            let mut name = String::with_capacity(base.len() + ext.len() + 1);
            name.push_str(base);
            name.push('.');
            name.push_str(ext);
            Some(name)
        }
    }

    fn trim_field(b: &[u8]) -> String {
        let mut s = String::new();
        for &c in b {
            if c == 0x20 {
                s.push(' ');
            } else if (0x21..=0x7E).contains(&c) {
                s.push(c as char);
            } else {
                s.push('?');
            }
        }
        while s.ends_with(' ') {
            s.pop();
        }
        s
    }

    fn parse_entries(kind: FatKind, bytes: &[u8]) -> Vec<DirEntry> {
        let mut out = Vec::new();
        for e in bytes.as_chunks::<32>().0 {
            if e[0] == 0x00 {
                break;
            }
            if e[0] == 0xE5 {
                continue;
            }
            let attr = e[11];
            if attr == 0x0F || attr & 0x08 != 0 {
                continue;
            }
            let base = Self::trim_field(&e[0..8]);
            let ext = Self::trim_field(&e[8..11]);
            let name = if ext.is_empty() {
                base
            } else {
                // Same fmt-free concat as to_short (see comment there).
                let mut n = String::with_capacity(base.len() + ext.len() + 1);
                n.push_str(&base);
                n.push('.');
                n.push_str(&ext);
                n
            };
            if name == "." || name == ".." {
                continue;
            }
            let cluster_low = u16::from_le_bytes([e[26], e[27]]);
            let cluster = if kind == FatKind::Fat32 {
                (u32::from(u16::from_le_bytes([e[20], e[21]])) << 16) | u32::from(cluster_low)
            } else {
                u32::from(cluster_low)
            };
            let size = u32::from_le_bytes([e[28], e[29], e[30], e[31]]);
            out.push(DirEntry {
                name,
                is_dir: attr & 0x10 != 0,
                size: u64::from(size),
                cluster,
            });
        }
        out
    }

    fn find_in(entries: &[DirEntry], short: &str) -> Option<DirEntry> {
        entries
            .iter()
            .find(|e| e.name.eq_ignore_ascii_case(short))
            .cloned()
    }

    /// Look up `path` ("/" or "" = root) and return its directory entry.
    /// The root pseudo-entry has `cluster == 0` and `is_dir == true`.
    pub fn lookup(&mut self, path: &str) -> R<DirEntry> {
        let comps = Self::components(path)?;
        if comps.is_empty() {
            return Ok(DirEntry {
                name: String::from("/"),
                is_dir: true,
                size: 0,
                cluster: 0,
            });
        }
        let mut dir = DirRef::Root;
        let mut entry: Option<DirEntry> = None;
        for (i, comp) in comps.iter().enumerate() {
            let short = Self::to_short(comp).ok_or(FsError::BadPath)?;
            let bytes = self.dir_bytes(dir)?;
            let entries = Self::parse_entries(self.kind, &bytes);
            let e = Self::find_in(&entries, &short).ok_or(FsError::NotFound)?;
            if i + 1 == comps.len() {
                entry = Some(e);
                break;
            }
            if !e.is_dir {
                return Err(FsError::NotDir);
            }
            dir = DirRef::Cluster(e.cluster);
        }
        entry.ok_or(FsError::NotFound)
    }

    /// List a directory (`""` or `"/"` for root). Skips "."/".." and LFN.
    pub fn list_dir(&mut self, path: &str) -> R<Vec<DirEntry>> {
        let comps = Self::components(path)?;
        let bytes = if comps.is_empty() {
            self.root_bytes()?
        } else {
            let e = self.lookup(path)?;
            if !e.is_dir {
                return Err(FsError::NotDir);
            }
            self.read_chain(e.cluster)?
        };
        Ok(Self::parse_entries(self.kind, &bytes))
    }

    /// Read `buf.len` bytes (up to EOF) from `path` starting at `offset`.
    /// Returns the number of bytes read (0 at/past EOF).
    pub fn read_file(&mut self, path: &str, offset: u64, buf: &mut [u8]) -> R<usize> {
        let e = self.lookup(path)?;
        if e.is_dir {
            return Err(FsError::IsDir);
        }
        if offset >= e.size || buf.is_empty() {
            return Ok(0);
        }
        let want = (e.size - offset).min(buf.len() as u64) as usize;
        let cluster_bytes = self.cluster_bytes;
        let skip = offset / cluster_bytes;
        let mut within = (offset % cluster_bytes) as usize;
        let mut cluster = e.cluster;
        let mut idx = 0u64;
        while idx < skip {
            cluster = match self.fat_next(cluster)? {
                Some(n) => n,
                None => return Err(FsError::BadChain),
            };
            idx += 1;
        }
        let mut written = 0usize;
        let mut remaining = want;
        let mut first = true;
        let mut guard = 0u64;
        while remaining > 0 {
            guard += 1;
            if guard > self.cluster_count + 2 {
                return Err(FsError::BadChain);
            }
            if cluster < 2 {
                return Err(FsError::BadFat);
            }
            let data = self.read_cluster(cluster)?;
            let valid = cluster_bytes.min(e.size.saturating_sub(idx * cluster_bytes)) as usize;
            let start = if first { within } else { 0 };
            first = false;
            if start < valid {
                let take = (valid - start).min(remaining);
                buf[written..written + take].copy_from_slice(&data[start..start + take]);
                written += take;
                remaining -= take;
            }
            if remaining == 0 {
                break;
            }
            match self.fat_next(cluster)? {
                Some(n) => {
                    cluster = n;
                    idx += 1;
                    within = 0;
                }
                None => break,
            }
        }
        if remaining > 0 {
            return Err(FsError::BadChain);
        }
        Ok(written)
    }
}
