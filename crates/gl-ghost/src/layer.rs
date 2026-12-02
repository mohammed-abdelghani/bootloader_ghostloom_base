//! Layer chain implementation (docs/05 §5–§8, §10).

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use gl_hal::BlockRead;

use crate::error::GhostError;
use crate::header::{FLAG_COMPRESSED, FLAG_WARM_SURVIVE, HEADER_SIZE, ShadowHeader};

/// Block-map entry flags (docs/05 §4: DIRTY, ZERO, DISCARDED, COMPRESSED).
pub const MAP_DIRTY: u16 = 1 << 0;
pub const MAP_ZERO: u16 = 1 << 1;
pub const MAP_DISCARDED: u16 = 1 << 2;
pub const MAP_COMPRESSED: u16 = 1 << 3;

/// State of one block inside a layer.
// spec: 05-ghost §5 (write/discard/zero semantics)
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PageState {
    /// Full block contents held in the shadow store (DIRTY).
    Data(Vec<u8>),
    /// Reads as zeros; no page is stored (docs/05 §4 ZERO flag).
    Zero,
    /// Reads as zeros; deallocated in the guest view (docs/05 §5 Discard).
    Discarded,
}

/// One frozen layer of the chain. Reads walk top → bottom → backing.
// spec: 05-ghost §6
#[derive(Debug, Clone, Default)]
struct Layer {
    // checkpoint name — surfaced in session logs (F-013); read there, not here
    #[allow(dead_code)]
    name: Option<String>,
    entries: BTreeMap<u64, PageState>,
    bytes_used: usize,
    data_pages: usize,
}

/// Handle to a checkpoint boundary (the frozen layer id).
// spec: 05-ghost §6 (checkpoint/rollback)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CheckpointId(pub u64);

/// Handle to an independent branch snapshot.
// spec: 05-ghost §6 (branch from a checkpoint for comparison experiments)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BranchId(pub u64);

/// Materialized state of a branch: the merged overlay at its checkpoint.
#[derive(Debug, Clone)]
pub struct Branch {
    pub from: CheckpointId,
    pub entries: BTreeMap<u64, PageState>,
}

/// On-full policy (docs/05 §8). None of them may spill to the internal
/// backing device — enforced by construction (no write path exists).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnFull {
    /// Default: safe stop; the session layer saves a snapshot to an external
    /// medium if one exists and records the cause.
    SnapshotAbort,
    /// Report ENOSPC to the guest.
    Enospc,
    /// Compress older pages (needs vetted LZ4 — ADR-0008; not built yet).
    Compress,
    /// Spill excess to Remote Ghost (phase 4; not built yet).
    SpillRemote,
}

/// Layer configuration (profile `ghost.*`, docs/05 §10–11).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GhostConfig {
    /// log2(block size): 9 = 512 B … 16 = 64 KiB (default 12 = 4 KiB).
    pub block_shift: u8,
    /// Total shadow byte budget across all layers.
    pub ram_budget: usize,
    pub on_full: OnFull,
    pub compress: bool,
    pub warm_survive: bool,
}

/// Observable counters (docs/05 §12).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GhostStats {
    pub reads: u64,
    pub writes: u64,
    pub read_hits_shadow: u64,
    pub read_misses: u64,
    pub pages_used: usize,
    pub map_entries: usize,
    /// 1000 = no compression (compression is not built in this phase).
    pub compress_ratio_permille: u32,
    pub blocked_write_attempts: u64,
    pub layers: usize,
}

/// Destination for snapshot export (docs/05 §9: usb / network / serial only —
/// the session layer rejects `internal: true` devices before calling this).
pub trait ExportSink {
    fn write_bytes(&mut self, bytes: &[u8]) -> Result<(), GhostError>;
}

/// The copy-on-write layer chain in front of a read-only backing device.
// spec: 05-ghost §10 (Rust interface — signatures mirrored exactly)
pub struct GhostLayer<B: BlockRead> {
    backing: B,
    cfg: GhostConfig,
    layers: Vec<Layer>,
    branches: BTreeMap<u64, Branch>,
    next_branch_id: u64,
    generation: u64,
    total_data_bytes: usize,
    stats_reads: u64,
    stats_writes: u64,
    stats_read_hits_shadow: u64,
    stats_read_misses: u64,
    stats_blocked: u64,
}

impl<B: BlockRead> GhostLayer<B> {
    /// Build a layer chain over `backing`. `region` is the shadow memory slice
    /// reserved by gl-runtime; the header page is encoded into its start now
    /// (warm-survive layout lands with dram_retention support, docs/05 §4).
    pub fn new(backing: B, region: &mut [u8], cfg: GhostConfig) -> Result<Self, GhostError> {
        validate_cfg(&cfg)?;
        if region.len() < HEADER_SIZE {
            return Err(GhostError::BadConfig);
        }
        let mut flags = 0u32;
        if cfg.warm_survive {
            flags |= FLAG_WARM_SURVIVE;
        }
        if cfg.compress {
            flags |= FLAG_COMPRESSED;
        }
        let header = ShadowHeader::new(cfg.block_shift as u32, flags, region.len() as u64);
        header.encode(region)?;

        Ok(Self {
            backing,
            cfg,
            layers: vec![Layer::default()],
            branches: BTreeMap::new(),
            next_branch_id: 1,
            generation: 0,
            total_data_bytes: 0,
            stats_reads: 0,
            stats_writes: 0,
            stats_read_hits_shadow: 0,
            stats_read_misses: 0,
            stats_blocked: 0,
        })
    }

    /// Immutable access to the backing device (tests verify it never changes).
    pub fn backing(&self) -> &B {
        &self.backing
    }

    /// Configured block size in bytes.
    pub fn block_size(&self) -> usize {
        1usize << self.cfg.block_shift
    }

    /// Logical read of `buf.len()` bytes starting at block `lba`.
    // spec: 05-ghost §5 (Read: shadow hit / zero / discarded / backing miss)
    pub fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), GhostError> {
        let bs = self.block_size();
        if !buf.len().is_multiple_of(bs) {
            return Err(GhostError::BadBuffer);
        }
        let n = (buf.len() / bs) as u64;
        self.check_range(lba, n)?;
        let mut pos = 0usize;
        for cur in lba..lba + n {
            let out = &mut buf[pos..pos + bs];
            if self.fill_from_layers(cur, out).is_some() {
                self.stats_read_hits_shadow += 1;
            } else {
                self.stats_read_misses += 1;
                self.backing.read_blocks(cur, out)?;
            }
            self.stats_reads += 1;
            pos += bs;
        }
        Ok(())
    }

    /// Logical write of `data` starting at block `lba`. Single-block writes are
    /// atomic; multi-block writes are ordered but not atomic (docs/05 §5).
    pub fn write(&mut self, lba: u64, data: &[u8]) -> Result<(), GhostError> {
        let bs = self.block_size();
        if data.is_empty() {
            return Ok(());
        }
        let n = data.len().div_ceil(bs) as u64;
        self.check_range(lba, n)?;
        for i in 0..n {
            let off = i as usize * bs;
            let take = core::cmp::min(bs, data.len() - off);
            let cur = lba + i;
            let page: Vec<u8> = if take == bs {
                data[off..off + bs].to_vec()
            } else {
                // Partial block: read-modify-write on the full logical block.
                let mut tmp = vec![0u8; bs];
                if self.fill_from_layers(cur, &mut tmp).is_none() {
                    self.backing.read_blocks(cur, &mut tmp)?;
                }
                tmp[..take].copy_from_slice(&data[off..off + take]);
                tmp
            };
            // Page elision for full-zero blocks (docs/05 §4 ZERO flag).
            let state = if page.iter().all(|&b| b == 0) {
                PageState::Zero
            } else {
                PageState::Data(page)
            };
            self.insert_top(cur, state)?;
            self.generation = self.generation.wrapping_add(1);
        }
        self.stats_writes += n;
        Ok(())
    }

    /// Discard a range: reads as zeros, no page stored, backing untouched.
    // spec: 05-ghost §5 (Discard) + §14 (idempotence)
    pub fn discard(&mut self, lba: u64, nblk: u64) -> Result<(), GhostError> {
        if nblk == 0 {
            return Ok(());
        }
        self.check_range(lba, nblk)?;
        for cur in lba..lba + nblk {
            self.insert_top(cur, PageState::Discarded)?;
            self.generation = self.generation.wrapping_add(1);
        }
        Ok(())
    }

    /// Memory is already coherent — succeeds without touching the backing.
    // spec: 05-ghost §5 (Flush/FUA: "لا يُمرَّر لـ Backing أبدًا")
    pub fn flush(&mut self) -> Result<(), GhostError> {
        Ok(())
    }

    /// Freeze the current top layer and start a fresh one above it.
    // spec: 05-ghost §6 (Checkpoint)
    pub fn checkpoint(&mut self, name: &str) -> Result<CheckpointId, GhostError> {
        let frozen = (self.layers.len() - 1) as u64;
        self.layers.push(Layer {
            name: Some(String::from(name)),
            ..Layer::default()
        });
        Ok(CheckpointId(frozen))
    }

    /// Drop every layer above `id` (inclusive of nothing above it) — restores
    /// the exact logical state at the checkpoint.
    // spec: 05-ghost §6 (rollback) + §14 (exact restore)
    pub fn rollback(&mut self, id: CheckpointId) -> Result<(), GhostError> {
        let idx = id.0 as usize;
        if idx >= self.layers.len() {
            return Err(GhostError::UnknownCheckpoint);
        }
        while self.layers.len() > idx + 1 {
            if let Some(dropped) = self.layers.pop() {
                self.total_data_bytes = self.total_data_bytes.saturating_sub(dropped.bytes_used);
            }
        }
        self.generation = self.generation.wrapping_add(1);
        Ok(())
    }

    /// Branch from a checkpoint: an independent merged snapshot for comparison
    /// experiments (memory cost grows with branches — visible in `stats`).
    // spec: 05-ghost §6 (Branch)
    pub fn branch(&mut self, from: CheckpointId) -> Result<BranchId, GhostError> {
        if from.0 as usize >= self.layers.len() {
            return Err(GhostError::UnknownCheckpoint);
        }
        let mut entries = BTreeMap::new();
        for layer in &self.layers[..=from.0 as usize] {
            for (lba, state) in &layer.entries {
                entries.insert(*lba, state.clone());
            }
        }
        let id = BranchId(self.next_branch_id);
        self.next_branch_id += 1;
        self.branches.insert(id.0, Branch { from, entries });
        Ok(id)
    }

    /// Branch registry (read-only view for tests/UI).
    pub fn branches(&self) -> &BTreeMap<u64, Branch> {
        &self.branches
    }

    /// Merged logical overlay for promote (docs/05 §9 promote path): the
    /// effective per-LBA state a backing write must reproduce. `upto` limits
    /// the view to layers `0..=id` — the state frozen at that checkpoint;
    /// `None` merges the whole chain (current logical view). Entries absent
    /// from the map mean "backing unchanged".
    // spec: 05-ghost §6 (checkpoint boundaries) + §9 (promote semantics)
    pub fn promote_view(
        &self,
        upto: Option<CheckpointId>,
    ) -> Result<BTreeMap<u64, PageState>, GhostError> {
        let end = match upto {
            Some(id) => {
                let idx = id.0 as usize;
                if idx >= self.layers.len() {
                    return Err(GhostError::UnknownCheckpoint);
                }
                idx + 1
            }
            None => self.layers.len(),
        };
        let mut merged = BTreeMap::new();
        for layer in &self.layers[..end] {
            for (lba, state) in &layer.entries {
                merged.insert(*lba, state.clone());
            }
        }
        Ok(merged)
    }

    /// Stream the full shadow-store layout (header + block map + pages) to an
    /// external sink. The session layer is responsible for rejecting internal
    /// destinations (docs/05 §9).
    pub fn export<S: ExportSink>(&self, sink: &mut S) -> Result<(), GhostError> {
        let bs = self.block_size();
        let merged = self.merged_overlay();
        let n_data = merged
            .values()
            .filter(|s| matches!(s, PageState::Data(_)))
            .count();
        let data_off = (HEADER_SIZE + merged.len() * 16) as u64;
        let region_size = data_off + (n_data as u64) * bs as u64;
        let mut flags = 0u32;
        if self.cfg.warm_survive {
            flags |= FLAG_WARM_SURVIVE;
        }
        if self.cfg.compress {
            flags |= FLAG_COMPRESSED;
        }
        let header = ShadowHeader {
            generation: self.generation,
            map_off: HEADER_SIZE as u64,
            data_off,
            region_size,
            ..ShadowHeader::new(self.cfg.block_shift as u32, flags, region_size)
        };
        let mut hdr_buf = vec![0u8; HEADER_SIZE];
        header.encode(&mut hdr_buf)?;
        sink.write_bytes(&hdr_buf)?;

        let mut slot: u32 = 0;
        for (lba, state) in &merged {
            let (slot_field, flag) = match state {
                PageState::Data(_) => (slot, MAP_DIRTY),
                PageState::Zero => (0, MAP_ZERO),
                PageState::Discarded => (0, MAP_DISCARDED),
            };
            let mut entry = [0u8; 16];
            entry[0..8].copy_from_slice(&lba.to_le_bytes());
            entry[8..12].copy_from_slice(&slot_field.to_le_bytes());
            entry[12..14].copy_from_slice(&flag.to_le_bytes());
            entry[14..16].copy_from_slice(&(self.generation as u16).to_le_bytes());
            sink.write_bytes(&entry)?;
            if matches!(state, PageState::Data(_)) {
                slot += 1;
            }
        }
        for state in merged.values() {
            if let PageState::Data(page) = state {
                sink.write_bytes(page)?;
            }
        }
        Ok(())
    }

    /// Observable counters (docs/05 §12).
    pub fn stats(&self) -> GhostStats {
        GhostStats {
            reads: self.stats_reads,
            writes: self.stats_writes,
            read_hits_shadow: self.stats_read_hits_shadow,
            read_misses: self.stats_read_misses,
            pages_used: self.total_data_bytes / self.block_size(),
            map_entries: self.merged_overlay().len(),
            compress_ratio_permille: 1000,
            blocked_write_attempts: self.stats_blocked,
            layers: self.layers.len(),
        }
    }

    // ---------------------------------------------------------------- internal

    /// Reject an out-of-range LBA request.
    fn check_range(&self, lba: u64, n: u64) -> Result<(), GhostError> {
        let end = lba.saturating_add(n);
        if end > self.backing.num_blocks() {
            return Err(GhostError::BadLba);
        }
        Ok(())
    }

    /// Top-most shadow state for `lba`, copied into `out` (len == block size).
    fn fill_from_layers(&self, lba: u64, out: &mut [u8]) -> Option<()> {
        for layer in self.layers.iter().rev() {
            if let Some(state) = layer.entries.get(&lba) {
                match state {
                    PageState::Data(page) => out.copy_from_slice(page),
                    PageState::Zero | PageState::Discarded => out.fill(0),
                }
                return Some(());
            }
        }
        None
    }

    /// Insert/replace one block in the top layer under the RAM budget.
    fn insert_top(&mut self, lba: u64, state: PageState) -> Result<(), GhostError> {
        let bs = self.block_size();
        let prev_data = self
            .layers
            .last()
            .and_then(|l| l.entries.get(&lba))
            .map(|s| matches!(s, PageState::Data(_)))
            .unwrap_or(false);
        let new_data = matches!(state, PageState::Data(_));
        let delta: isize = match (prev_data, new_data) {
            (false, true) => bs as isize,
            (true, false) => -(bs as isize),
            _ => 0,
        };
        let projected = self.total_data_bytes as isize + delta;
        if projected > self.cfg.ram_budget as isize {
            self.stats_blocked += 1;
            // Fail-safe: abort the write; the session layer snapshots and
            // stops (docs/05 §8). Enospc reports ENOSPC to the guest.
            // Compress/SpillRemote need vetted LZ4 (ADR-0008) / phase 4.
            return Err(match self.cfg.on_full {
                OnFull::SnapshotAbort | OnFull::Enospc => GhostError::Full,
                OnFull::Compress | OnFull::SpillRemote => GhostError::PolicyUnsupported,
            });
        }
        let page_delta: isize = match (prev_data, new_data) {
            (false, true) => 1,
            (true, false) => -1,
            _ => 0,
        };
        let top = self.layers.last_mut().ok_or(GhostError::BadConfig)?;
        top.entries.insert(lba, state);
        top.bytes_used = (top.bytes_used as isize + delta) as usize;
        top.data_pages = (top.data_pages as isize + page_delta) as usize;
        self.total_data_bytes = projected as usize;
        Ok(())
    }

    /// Merged overlay of the whole chain (upper layers win).
    fn merged_overlay(&self) -> BTreeMap<u64, PageState> {
        let mut merged = BTreeMap::new();
        for layer in &self.layers {
            for (lba, state) in &layer.entries {
                merged.insert(*lba, state.clone());
            }
        }
        merged
    }
}

fn validate_cfg(cfg: &GhostConfig) -> Result<(), GhostError> {
    // Block size: power of two between 512 B and 64 KiB (docs/05 §11).
    if !(9..=16).contains(&cfg.block_shift) {
        return Err(GhostError::BadConfig);
    }
    let bs = 1usize << cfg.block_shift;
    if cfg.ram_budget < bs {
        return Err(GhostError::BadConfig);
    }
    Ok(())
}
