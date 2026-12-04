//! Layer chain implementation (docs/01-architecture.md–).

use alloc::collections::BTreeMap;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use gl_hal::BlockRead;

use crate::error::GhostError;
use crate::header::{FLAG_COMPRESSED, FLAG_WARM_SURVIVE, HEADER_SIZE, ShadowHeader};

/// Block-map entry flags (docs/01-architecture.md: DIRTY, ZERO, DISCARDED, COMPRESSED).
pub const MAP_DIRTY: u16 = 1 << 0;
pub const MAP_ZERO: u16 = 1 << 1;
pub const MAP_DISCARDED: u16 = 1 << 2;
pub const MAP_COMPRESSED: u16 = 1 << 3;

/// State of one block inside a layer.
// spec: docs/01-architecture.md (write/discard/zero semantics)
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PageState {
    /// Full block contents held in the shadow store (DIRTY). The bytes are
    /// shared through the layer's content-addressed dedup pool (docs/01-architecture.md
    ///  Page Elision): identical pages across LBAs cost one allocation.
    Data(Rc<[u8]>),
    /// Reads as zeros; no page is stored (docs/01-architecture.md ZERO flag).
    Zero,
    /// Reads as zeros; deallocated in the guest view (docs/01-architecture.md Discard).
    Discarded,
}

/// One frozen layer of the chain. Reads walk top → bottom → backing.
// spec: docs/01-architecture.md
#[derive(Debug, Clone, Default)]
struct Layer {
    // checkpoint name — surfaced in session logs; read there, not here
    #[allow(dead_code)]
    name: Option<String>,
    entries: BTreeMap<u64, PageState>,
}

/// Handle to a checkpoint boundary (the frozen layer id).
// spec: docs/01-architecture.md (checkpoint/rollback)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CheckpointId(pub u64);

/// Handle to an independent branch snapshot.
// spec: docs/01-architecture.md (branch from a checkpoint for comparison experiments)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BranchId(pub u64);

/// Materialized state of a branch: the merged overlay at its checkpoint.
#[derive(Debug, Clone)]
pub struct Branch {
    pub from: CheckpointId,
    pub entries: BTreeMap<u64, PageState>,
}

/// On-full policy (docs/01-architecture.md). None of them may spill to the internal
/// backing device — enforced by construction (no write path exists).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnFull {
    /// Default: safe stop; the session layer saves a snapshot to an external
    /// medium if one exists and records the cause.
    SnapshotAbort,
    /// Report ENOSPC to the guest.
    Enospc,
    /// Compress older pages (needs vetted LZ4 — docs/10-design-decisions.md; not built yet).
    Compress,
    /// Spill excess to Remote Ghost (phase 4; not built yet).
    SpillRemote,
}

/// Layer configuration (profile `ghost.*`, docs/01-architecture.md).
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

/// Observable counters (docs/01-architecture.md).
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

/// Destination for snapshot export (docs/01-architecture.md: usb / network / serial only —
/// the session layer rejects `internal: true` devices before calling this).
pub trait ExportSink {
    fn write_bytes(&mut self, bytes: &[u8]) -> Result<(), GhostError>;
}

/// The copy-on-write layer chain in front of a read-only backing device.
// spec: docs/01-architecture.md (Rust interface — signatures mirrored exactly)
pub struct GhostLayer<B: BlockRead> {
    backing: B,
    cfg: GhostConfig,
    layers: Vec<Layer>,
    branches: BTreeMap<u64, Branch>,
    next_branch_id: u64,
    generation: u64,
    /// Content-addressed dedup pool (docs/01-architecture.md Page Elision): content hash
    /// → shared page bytes. Entries hold `Rc` clones, so identical pages
    /// across LBAs (or layers) occupy one allocation. The pool retains its
    /// pages for the session — the RAM budget bounds the high-water mark.
    pool: BTreeMap<u64, Rc<[u8]>>,
    pool_bytes: usize,
    stats_reads: u64,
    stats_writes: u64,
    stats_read_hits_shadow: u64,
    stats_read_misses: u64,
    stats_blocked: u64,
}

impl<B: BlockRead> GhostLayer<B> {
    /// Build a layer chain over `backing`. `region` is the shadow memory slice
    /// reserved by gl-runtime; the header page is encoded into its start now
    /// (warm-survive layout lands with dram_retention support, docs/01-architecture.md).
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
            pool: BTreeMap::new(),
            pool_bytes: 0,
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

    /// Logical read of `buf.len` bytes starting at block `lba`.
    // spec: docs/01-architecture.md (Read: shadow hit / zero / discarded / backing miss)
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
    /// atomic; multi-block writes are ordered but not atomic (docs/01-architecture.md).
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
            // Page elision for full-zero blocks (docs/01-architecture.md ZERO flag) and
            // content-hash dedup for identical pages (docs/01-architecture.md).
            let state = if page.iter().all(|&b| b == 0) {
                PageState::Zero
            } else {
                PageState::Data(self.intern(&page)?)
            };
            self.insert_top(cur, state)?;
            self.generation = self.generation.wrapping_add(1);
        }
        self.stats_writes += n;
        Ok(())
    }

    /// Discard a range: reads as zeros, no page stored, backing untouched.
    // spec: docs/01-architecture.md (Discard), (idempotence)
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
    // spec: docs/01-architecture.md (Flush/FUA: "لا يُمرَّر لـ Backing أبدًا")
    pub fn flush(&mut self) -> Result<(), GhostError> {
        Ok(())
    }

    /// Freeze the current top layer and start a fresh one above it.
    // spec: docs/01-architecture.md (Checkpoint)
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
    // spec: docs/01-architecture.md (rollback), (exact restore)
    pub fn rollback(&mut self, id: CheckpointId) -> Result<(), GhostError> {
        let idx = id.0 as usize;
        if idx >= self.layers.len() {
            return Err(GhostError::UnknownCheckpoint);
        }
        while self.layers.len() > idx + 1 {
            self.layers.pop();
        }
        self.generation = self.generation.wrapping_add(1);
        Ok(())
    }

    /// Branch from a checkpoint: an independent merged snapshot for comparison
    /// experiments (memory cost grows with branches — visible in `stats`).
    // spec: docs/01-architecture.md (Branch)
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

    /// Merged logical overlay for promote (docs/01-architecture.md promote path): the
    /// effective per-LBA state a backing write must reproduce. `upto` limits
    /// the view to layers `0..=id` — the state frozen at that checkpoint;
    /// `None` merges the whole chain (current logical view). Entries absent
    /// from the map mean "backing unchanged".
    // spec: docs/01-architecture.md (checkpoint boundaries), (promote semantics)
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
    /// destinations (docs/01-architecture.md).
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

    /// Observable counters (docs/01-architecture.md).
    pub fn stats(&self) -> GhostStats {
        GhostStats {
            reads: self.stats_reads,
            writes: self.stats_writes,
            read_hits_shadow: self.stats_read_hits_shadow,
            read_misses: self.stats_read_misses,
            pages_used: self.pool.len(),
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

    /// Insert/replace one block in the top layer. The RAM budget is enforced
    /// by [`Self::intern`] on unique page bytes — dedup hits cost nothing.
    fn insert_top(&mut self, lba: u64, state: PageState) -> Result<(), GhostError> {
        let top = self.layers.last_mut().ok_or(GhostError::BadConfig)?;
        top.entries.insert(lba, state);
        Ok(())
    }

    /// The `on_full` error for a budget overflow (docs/01-architecture.md).
    fn on_full_err(&self) -> GhostError {
        match self.cfg.on_full {
            OnFull::SnapshotAbort | OnFull::Enospc => GhostError::Full,
            OnFull::Compress | OnFull::SpillRemote => GhostError::PolicyUnsupported,
        }
    }

    /// Return the shared bytes for `page`, storing them in the dedup pool on
    /// first sight. Identical content hashes to the same slot (verified by a
    /// full compare — a hash collision can never alias different bytes).
    /// `ram_budget` bounds the pool's unique bytes.
    fn intern(&mut self, page: &[u8]) -> Result<Rc<[u8]>, GhostError> {
        let mut h = content_hash(page);
        loop {
            match self.pool.get(&h) {
                Some(rc) if &**rc == page => return Ok(rc.clone()),
                Some(_) => h = h.wrapping_add(0x9e37_79b9_7f4a_7c15),
                None => break,
            }
        }
        if self.pool_bytes + page.len() > self.cfg.ram_budget {
            self.stats_blocked += 1;
            return Err(self.on_full_err());
        }
        let rc: Rc<[u8]> = Rc::from(page);
        self.pool_bytes += page.len();
        self.pool.insert(h, rc.clone());
        Ok(rc)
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

/// FNV-1a 64-bit content hash for the dedup pool key. Not a security hash —
/// collisions are harmless because `intern` verifies full contents before
/// sharing (docs/01-architecture.md dedup by content hash).
fn content_hash(page: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &b in page {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

fn validate_cfg(cfg: &GhostConfig) -> Result<(), GhostError> {
    // Block size: power of two between 512 B and 64 KiB (docs/01-architecture.md).
    if !(9..=16).contains(&cfg.block_shift) {
        return Err(GhostError::BadConfig);
    }
    let bs = 1usize << cfg.block_shift;
    if cfg.ram_budget < bs {
        return Err(GhostError::BadConfig);
    }
    Ok(())
}
