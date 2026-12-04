#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Property tests: `GhostLayer` vs a byte-matrix reference model (docs/04-development.md).
//! spec: docs/01-architecture.md — roundtrip, RMW, discard/zero, on_full, flush no-op,
//! read-your-writes, discard idempotence, rollback exact restore. The backing
//! fake must never change by even one byte.

use std::collections::{BTreeMap, BTreeSet};
use std::vec::Vec;

use gl_ghost::{
    BranchId, CheckpointId, GhostConfig, GhostError, GhostLayer, HEADER_SIZE, OnFull, PageState,
};
use gl_hal::{BlkError, BlockRead};

// ------------------------------------------------------------------ helpers

fn ok<T>(r: Result<T, GhostError>) -> T {
    match r {
        Ok(v) => v,
        Err(e) => panic!("unexpected error: {e:?}"),
    }
}

/// Deterministic xorshift64 PRNG (no external deps: docs/04-development.md).
struct Xorshift(u64);

impl Xorshift {
    fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next_u64() % n.max(1)
    }
}

struct RamBacking {
    bs: u32,
    data: Vec<u8>,
}

impl RamBacking {
    fn bytes(&self) -> &[u8] {
        &self.data
    }
}

impl BlockRead for RamBacking {
    fn block_size(&self) -> u32 {
        self.bs
    }
    fn num_blocks(&self) -> u64 {
        (self.data.len() / self.bs as usize) as u64
    }
    fn read_blocks(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), BlkError> {
        let bs = self.bs as usize;
        if !buf.len().is_multiple_of(bs) {
            return Err(BlkError::BadBuffer);
        }
        if lba.saturating_add((buf.len() / bs) as u64) > self.num_blocks() {
            return Err(BlkError::BadLba);
        }
        let start = lba as usize * bs;
        buf.copy_from_slice(&self.data[start..start + buf.len()]);
        Ok(())
    }
}

// ------------------------------------------------------- reference model
// spec: docs/04-development.md — simple byte-matrix model executing the same operations.

#[derive(Clone, Debug)]
enum MPage {
    Data(Vec<u8>),
    Zero,
    Discarded,
}

struct Model {
    bs: usize,
    budget: usize,
    backing: Vec<u8>,
    layers: Vec<BTreeMap<u64, MPage>>,
    /// Dedup pool mirror (docs/01-architecture.md): unique non-zero page contents ever
    /// interned. Like `GhostLayer::pool` it never shrinks — rollback drops
    /// entries but the pool keeps its high-water mark.
    pool: BTreeSet<Vec<u8>>,
}

impl Model {
    fn new(bs: usize, budget: usize, backing: Vec<u8>) -> Self {
        Self {
            bs,
            budget,
            backing,
            layers: vec![BTreeMap::new()],
            pool: BTreeSet::new(),
        }
    }

    fn read_block(&self, lba: u64) -> Vec<u8> {
        for layer in self.layers.iter().rev() {
            if let Some(st) = layer.get(&lba) {
                return match st {
                    MPage::Data(v) => v.clone(),
                    MPage::Zero | MPage::Discarded => vec![0u8; self.bs],
                };
            }
        }
        let s = lba as usize * self.bs;
        self.backing[s..s + self.bs].to_vec()
    }

    /// Mirror of `GhostLayer` budget semantics: the RAM budget bounds the
    /// dedup pool's unique page bytes (docs/01-architecture.md), not per-LBA entries.
    fn insert(&mut self, cur: u64, st: MPage) -> Result<(), ()> {
        if let MPage::Data(v) = &st
            && !self.pool.contains(v)
        {
            if (self.pool.len() + 1) * self.bs > self.budget {
                return Err(());
            }
            self.pool.insert(v.clone());
        }
        let top = match self.layers.last_mut() {
            Some(l) => l,
            None => panic!("model has no layers"),
        };
        top.insert(cur, st);
        Ok(())
    }

    fn write(&mut self, lba: u64, data: &[u8]) -> Result<(), ()> {
        let bs = self.bs;
        let n = data.len().div_ceil(bs);
        for i in 0..n {
            let cur = lba + i as u64;
            let off = i * bs;
            let take = core::cmp::min(bs, data.len() - off);
            let page = if take == bs {
                data[off..off + bs].to_vec()
            } else {
                let mut tmp = self.read_block(cur);
                tmp[..take].copy_from_slice(&data[off..off + take]);
                tmp
            };
            let st = if page.iter().all(|&b| b == 0) {
                MPage::Zero
            } else {
                MPage::Data(page)
            };
            self.insert(cur, st)?;
        }
        Ok(())
    }

    fn discard(&mut self, lba: u64, n: u64) {
        for cur in lba..lba + n {
            // through insert: replacing Data with Discarded releases budget
            self.insert(cur, MPage::Discarded)
                .unwrap_or_else(|_| panic!("discard never exceeds budget"));
        }
    }

    fn checkpoint(&mut self) -> usize {
        let frozen = self.layers.len() - 1;
        self.layers.push(BTreeMap::new());
        frozen
    }

    fn rollback(&mut self, idx: usize) {
        // Dropped layers release their entries, but the dedup pool keeps its
        // pages — the model's pool is untouched, mirroring GhostLayer.
        self.layers.truncate(idx + 1);
    }
}

// -------------------------------------------------------------- property

fn run_property(seed: u64, steps: usize) {
    const BS: usize = 512;
    const NBLOCKS: u64 = 64;
    let mut rng = Xorshift::new(seed);
    let backing_init: Vec<u8> = (0..NBLOCKS as usize * BS)
        .map(|_| (rng.next_u64() & 0xFF) as u8)
        .collect();

    let cfg = GhostConfig {
        block_shift: 9,
        ram_budget: 24 * BS,
        on_full: OnFull::SnapshotAbort,
        compress: false,
        warm_survive: false,
    };
    let mut region = vec![0u8; HEADER_SIZE];
    let mut ghost = ok(GhostLayer::new(
        RamBacking {
            bs: BS as u32,
            data: backing_init.clone(),
        },
        &mut region,
        cfg,
    ));
    let mut model = Model::new(BS, 24 * BS, backing_init.clone());
    let mut checkpoints: Vec<(CheckpointId, usize)> = Vec::new();

    for _ in 0..steps {
        match rng.below(10) {
            0..=4 => {
                // write: block-aligned start, arbitrary length, in-range
                let lba = rng.below(NBLOCKS);
                let max_len = ((NBLOCKS - lba) as usize) * BS;
                let len = 1 + rng.below(max_len as u64) as usize;
                let zeros = rng.below(4) == 0;
                let data: Vec<u8> = (0..len)
                    .map(|_| {
                        if zeros {
                            0
                        } else {
                            (rng.next_u64() & 0xFF) as u8
                        }
                    })
                    .collect();
                let g = ghost.write(lba, &data);
                let m = model.write(lba, &data);
                match (g, m) {
                    (Ok(()), Ok(())) => {}
                    (Err(GhostError::Full), Err(())) => { /* budget abort on both */ }
                    (Err(e), _) => panic!("ghost failed where model accepted: {e:?}"),
                    (_, Err(())) => panic!("model aborted where ghost accepted"),
                }
            }
            5 => {
                // discard (never budget-limited), in range
                let lba = rng.below(NBLOCKS - 3);
                let n = 1 + rng.below(4);
                ok(ghost.discard(lba, n));
                model.discard(lba, n);
            }
            6 => {
                let cid = ok(ghost.checkpoint("cp"));
                let midx = model.checkpoint();
                checkpoints.push((cid, midx));
            }
            7 => {
                if !checkpoints.is_empty() {
                    let k = rng.below(checkpoints.len() as u64) as usize;
                    let (cid, midx) = checkpoints[k];
                    ok(ghost.rollback(cid));
                    model.rollback(midx);
                    let keep = cid.0;
                    checkpoints.retain(|(c, _)| c.0 <= keep);
                }
            }
            8 => {
                // branch from a random checkpoint (independent snapshot)
                if !checkpoints.is_empty() {
                    let k = rng.below(checkpoints.len() as u64) as usize;
                    let (cid, _midx) = checkpoints[k];
                    let _bid: BranchId = ok(ghost.branch(cid));
                }
            }
            _ => {
                ok(ghost.flush());
            }
        }

        // read-your-writes: ghost logical view must equal the model view
        let lba = rng.below(NBLOCKS - 3);
        let n = 1 + rng.below(4);
        let mut buf = vec![0u8; n as usize * BS];
        ok(ghost.read(lba, &mut buf));
        for i in 0..n {
            let expect = model.read_block(lba + i);
            assert_eq!(
                &buf[i as usize * BS..(i as usize + 1) * BS],
                &expect[..],
                "seed {seed}: logical view diverged at lba {}",
                lba + i
            );
        }
        // the backing fake must not have changed by even one byte
        assert_eq!(
            ghost.backing().bytes(),
            &backing_init[..],
            "seed {seed}: backing modified"
        );
    }
}

#[test]
fn property_ghost_matches_model() {
    for seed in [1u64, 0xDEAD_BEEF, 0x00C0_FFEE, 987_654_321] {
        run_property(seed, 400);
    }
}

#[test]
fn discard_is_idempotent_and_reads_zeros() {
    const BS: usize = 512;
    let mut rng = Xorshift::new(7);
    let backing: Vec<u8> = (0..16 * BS)
        .map(|_| (rng.next_u64() & 0xFF) as u8)
        .collect();
    let cfg = GhostConfig {
        block_shift: 9,
        ram_budget: 8 * BS,
        on_full: OnFull::SnapshotAbort,
        compress: false,
        warm_survive: false,
    };
    let mut region = vec![0u8; HEADER_SIZE];
    let mut g = ok(GhostLayer::new(
        RamBacking {
            bs: BS as u32,
            data: backing.clone(),
        },
        &mut region,
        cfg,
    ));
    ok(g.discard(3, 2));
    ok(g.discard(3, 2));
    let mut buf = vec![0u8; 2 * BS];
    ok(g.read(3, &mut buf));
    assert!(buf.iter().all(|&b| b == 0));
    assert_eq!(g.backing().bytes(), &backing[..]);
}

#[test]
fn zero_write_costs_no_page() {
    const BS: usize = 512;
    let backing = vec![0x5Au8; 8 * BS];
    let cfg = GhostConfig {
        block_shift: 9,
        ram_budget: 4 * BS,
        on_full: OnFull::SnapshotAbort,
        compress: false,
        warm_survive: false,
    };
    let mut region = vec![0u8; HEADER_SIZE];
    let mut g = ok(GhostLayer::new(
        RamBacking {
            bs: BS as u32,
            data: backing,
        },
        &mut region,
        cfg,
    ));
    let zeros = vec![0u8; BS];
    ok(g.write(2, &zeros));
    let mut buf = vec![0u8; BS];
    ok(g.read(2, &mut buf));
    assert!(buf.iter().all(|&b| b == 0));
    assert_eq!(g.stats().pages_used, 0, "zero page must not occupy shadow");
    // overwriting the zero with data stores normally
    let data = vec![1u8; BS];
    ok(g.write(2, &data));
    assert_eq!(g.stats().pages_used, 1);
}

#[test]
fn dedup_shares_identical_pages() {
    // spec: docs/01-architecture.md (Page Elision: dedup by content hash)
    // (measured memory saving). N identical non-zero pages occupy ONE
    // pool entry — pages_used stays 1 and reads still return the data.
    const BS: usize = 512;
    let backing = vec![0x5Au8; 8 * BS];
    let cfg = GhostConfig {
        block_shift: 9,
        // Budget fits exactly ONE unique page: without dedup the second
        // identical write would already fail.
        ram_budget: BS,
        on_full: OnFull::SnapshotAbort,
        compress: false,
        warm_survive: false,
    };
    let mut region = vec![0u8; HEADER_SIZE];
    let mut g = ok(GhostLayer::new(
        RamBacking {
            bs: BS as u32,
            data: backing,
        },
        &mut region,
        cfg,
    ));
    let page = vec![0xC3u8; BS];
    for lba in 0..4u64 {
        ok(g.write(lba, &page));
    }
    assert_eq!(g.stats().pages_used, 1, "4 identical pages → 1 stored page");
    let mut buf = vec![0u8; BS];
    ok(g.read(3, &mut buf));
    assert!(
        buf.iter().all(|&b| b == 0xC3),
        "dedup must not corrupt reads"
    );

    // A different page is a second unique entry → budget exhausted.
    let other = vec![0x5Eu8; BS];
    assert_eq!(g.write(4, &other), Err(GhostError::Full));
}

#[test]
fn dedup_pool_survives_rollback() {
    // spec: docs/01-architecture.md +: the pool is a session high-water mark —
    // rollback frees entries, not the shared page bytes (bounded by
    // ram_budget, so this can never exceed the configured cap).
    const BS: usize = 512;
    let backing = vec![0x11u8; 8 * BS];
    let cfg = GhostConfig {
        block_shift: 9,
        ram_budget: 2 * BS,
        on_full: OnFull::SnapshotAbort,
        compress: false,
        warm_survive: false,
    };
    let mut region = vec![0u8; HEADER_SIZE];
    let mut g = ok(GhostLayer::new(
        RamBacking {
            bs: BS as u32,
            data: backing,
        },
        &mut region,
        cfg,
    ));
    let a = vec![0xAAu8; BS];
    let b = vec![0xBBu8; BS];
    ok(g.write(0, &a));
    ok(g.write(1, &b));
    assert_eq!(g.stats().pages_used, 2);
    let cid = ok(g.checkpoint("cp"));
    ok(g.rollback(cid));
    // The two pages remain pooled: a *third* distinct page still overflows.
    let c = vec![0xCCu8; BS];
    assert_eq!(g.write(2, &c), Err(GhostError::Full));
    // …but rewriting a known page is free again.
    ok(g.write(2, &a));
    assert_eq!(g.stats().pages_used, 2);
}

#[test]
fn rollback_restores_exact_state() {
    const BS: usize = 512;
    let mut rng = Xorshift::new(11);
    let backing: Vec<u8> = (0..16 * BS)
        .map(|_| (rng.next_u64() & 0xFF) as u8)
        .collect();
    let cfg = GhostConfig {
        block_shift: 9,
        ram_budget: 16 * BS,
        on_full: OnFull::SnapshotAbort,
        compress: false,
        warm_survive: false,
    };
    let mut region = vec![0u8; HEADER_SIZE];
    let mut g = ok(GhostLayer::new(
        RamBacking {
            bs: BS as u32,
            data: backing.clone(),
        },
        &mut region,
        cfg,
    ));

    let mut data = vec![0x11u8; 2 * BS];
    data[5] = 0x22;
    ok(g.write(4, &data));
    let cid = ok(g.checkpoint("after-write"));
    ok(g.write(4, &vec![0x33u8; BS]));
    ok(g.rollback(cid));

    let mut after = vec![0u8; 2 * BS];
    ok(g.read(4, &mut after));
    assert_eq!(
        after, data,
        "rollback must restore the checkpoint state exactly"
    );
    // untouched blocks still read from backing
    let mut tail = vec![0u8; BS];
    ok(g.read(6, &mut tail));
    assert_eq!(tail, &backing[6 * BS..7 * BS]);
}

#[test]
fn on_full_policies_block_or_report_unsupported() {
    const BS: usize = 512;
    let backing = vec![0x5Au8; 8 * BS];
    let mut region = vec![0u8; HEADER_SIZE];

    // snapshot-abort: writes fail once the budget is exhausted
    let cfg = GhostConfig {
        block_shift: 9,
        ram_budget: 2 * BS,
        on_full: OnFull::SnapshotAbort,
        compress: false,
        warm_survive: false,
    };
    let mut g = ok(GhostLayer::new(
        RamBacking {
            bs: BS as u32,
            data: backing.clone(),
        },
        &mut region,
        cfg,
    ));
    // Distinct page contents per LBA — identical pages dedup to one pool
    // entry (docs/01-architecture.md) and would never exhaust the budget.
    let mut page = vec![0u8; BS];
    page[0] = 1;
    ok(g.write(0, &page));
    let mut page2 = vec![0u8; BS];
    page2[0] = 2;
    ok(g.write(1, &page2));
    let mut page3 = vec![0u8; BS];
    page3[0] = 3;
    assert_eq!(g.write(2, &page3), Err(GhostError::Full));
    assert_eq!(g.stats().blocked_write_attempts, 1);
    assert_eq!(g.backing().bytes(), &backing[..]);

    // compress / spill-remote are not built in this phase — fail safe
    let mut region2 = vec![0u8; HEADER_SIZE];
    let cfg2 = GhostConfig {
        block_shift: 9,
        ram_budget: BS,
        on_full: OnFull::Compress,
        compress: false,
        warm_survive: false,
    };
    let mut g2 = ok(GhostLayer::new(
        RamBacking {
            bs: BS as u32,
            data: backing.clone(),
        },
        &mut region2,
        cfg2,
    ));
    ok(g2.write(0, &page));
    // A *different* page must overflow the 1-page budget (dedup would
    // otherwise share the identical content for free).
    assert_eq!(g2.write(1, &page2), Err(GhostError::PolicyUnsupported));

    let mut region3 = vec![0u8; HEADER_SIZE];
    let cfg3 = GhostConfig {
        block_shift: 9,
        ram_budget: BS,
        on_full: OnFull::SpillRemote,
        compress: false,
        warm_survive: false,
    };
    let mut g3 = ok(GhostLayer::new(
        RamBacking {
            bs: BS as u32,
            data: backing,
        },
        &mut region3,
        cfg3,
    ));
    ok(g3.write(0, &page));
    assert_eq!(g3.write(1, &page2), Err(GhostError::PolicyUnsupported));
}

#[test]
fn flush_never_touches_backing() {
    // spec: docs/01-architecture.md + docs/04-development.md ("Flush لا يغيّر Backing الوهمي")
    const BS: usize = 512;
    let mut rng = Xorshift::new(23);
    let backing: Vec<u8> = (0..8 * BS).map(|_| (rng.next_u64() & 0xFF) as u8).collect();
    let cfg = GhostConfig {
        block_shift: 9,
        ram_budget: 4 * BS,
        on_full: OnFull::SnapshotAbort,
        compress: false,
        warm_survive: false,
    };
    let mut region = vec![0u8; HEADER_SIZE];
    let mut g = ok(GhostLayer::new(
        RamBacking {
            bs: BS as u32,
            data: backing.clone(),
        },
        &mut region,
        cfg,
    ));
    ok(g.write(0, &vec![9u8; BS]));
    for _ in 0..10 {
        ok(g.flush());
        assert_eq!(g.backing().bytes(), &backing[..]);
    }
}

#[test]
fn branch_is_independent_snapshot() {
    // spec: docs/01-architecture.md (branch from checkpoint)
    const BS: usize = 512;
    let backing = vec![0u8; 8 * BS];
    let cfg = GhostConfig {
        block_shift: 9,
        ram_budget: 16 * BS,
        on_full: OnFull::SnapshotAbort,
        compress: false,
        warm_survive: false,
    };
    let mut region = vec![0u8; HEADER_SIZE];
    let mut g = ok(GhostLayer::new(
        RamBacking {
            bs: BS as u32,
            data: backing,
        },
        &mut region,
        cfg,
    ));
    let page = vec![1u8; BS];
    ok(g.write(1, &page));
    let cid = ok(g.checkpoint("base"));
    let bid: BranchId = ok(g.branch(cid));
    ok(g.write(2, &page));

    let b = match g.branches().get(&bid.0) {
        Some(b) => b,
        None => panic!("branch missing"),
    };
    assert!(b.entries.contains_key(&1));
    assert!(
        !b.entries.contains_key(&2),
        "branch snapshot is frozen at its checkpoint"
    );
}

#[test]
fn branches_can_be_compared() {
    // spec: docs/01-architecture.md (branch "للمقارنة أو تجربة بدائل") — the acceptance
    // for needs branch *comparison*, not just creation: diff the
    // frozen entry maps of two branches taken at different checkpoints.
    const BS: usize = 512;
    let backing = vec![0u8; 8 * BS];
    let cfg = GhostConfig {
        block_shift: 9,
        ram_budget: 16 * BS,
        on_full: OnFull::SnapshotAbort,
        compress: false,
        warm_survive: false,
    };
    let mut region = vec![0u8; HEADER_SIZE];
    let mut g = ok(GhostLayer::new(
        RamBacking {
            bs: BS as u32,
            data: backing,
        },
        &mut region,
        cfg,
    ));
    let a = vec![0xAAu8; BS];
    let b = vec![0xBBu8; BS];
    ok(g.write(1, &a));
    let c1 = ok(g.checkpoint("c1"));
    let br_a = ok(g.branch(c1));
    ok(g.write(1, &b)); // same LBA, different content after c1
    ok(g.write(2, &b)); // new LBA after c1
    let c2 = ok(g.checkpoint("c2"));
    let br_b = ok(g.branch(c2));

    let ea = &g.branches()[&br_a.0].entries;
    let eb = &g.branches()[&br_b.0].entries;
    // LBA 1 differs between the snapshots; LBA 2 exists only in br_b.
    let differ: Vec<u64> = ea
        .keys()
        .chain(eb.keys())
        .copied()
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .filter(|l| ea.get(l) != eb.get(l))
        .collect();
    assert_eq!(differ, vec![1, 2], "branch diff must isolate changed LBAs");
    // And the logical reads still serve each snapshot's own content:
    // br_a froze LBA1 = 0xAA, br_b froze LBA1 = 0xBB.
    match ea.get(&1) {
        Some(PageState::Data(p)) => assert!(p.iter().all(|&x| x == 0xAA)),
        other => panic!("br_a lba1 unexpected: {other:?}"),
    }
    match eb.get(&1) {
        Some(PageState::Data(p)) => assert!(p.iter().all(|&x| x == 0xBB)),
        other => panic!("br_b lba1 unexpected: {other:?}"),
    }
}

#[test]
fn partial_write_is_rmw_and_does_not_clobber() {
    const BS: usize = 512;
    let mut rng = Xorshift::new(31);
    let mut backing: Vec<u8> = (0..8 * BS).map(|_| (rng.next_u64() & 0xFF) as u8).collect();
    // known content in block 2
    for (i, b) in backing[2 * BS..3 * BS].iter_mut().enumerate() {
        *b = (i % 251) as u8;
    }
    let cfg = GhostConfig {
        block_shift: 9,
        ram_budget: 8 * BS,
        on_full: OnFull::SnapshotAbort,
        compress: false,
        warm_survive: false,
    };
    let mut region = vec![0u8; HEADER_SIZE];
    let mut g = ok(GhostLayer::new(
        RamBacking {
            bs: BS as u32,
            data: backing.clone(),
        },
        &mut region,
        cfg,
    ));
    // write only the first 10 bytes of block 2
    let patch = vec![0xFFu8; 10];
    ok(g.write(2, &patch));
    let mut buf = vec![0u8; BS];
    ok(g.read(2, &mut buf));
    assert_eq!(&buf[..10], &patch[..]);
    assert_eq!(
        &buf[10..],
        &backing[2 * BS + 10..3 * BS],
        "rest of block must survive RMW"
    );
}

#[test]
fn out_of_range_requests_are_rejected() {
    const BS: usize = 512;
    let backing = vec![0u8; 4 * BS];
    let cfg = GhostConfig {
        block_shift: 9,
        ram_budget: 4 * BS,
        on_full: OnFull::SnapshotAbort,
        compress: false,
        warm_survive: false,
    };
    let mut region = vec![0u8; HEADER_SIZE];
    let mut g = ok(GhostLayer::new(
        RamBacking {
            bs: BS as u32,
            data: backing,
        },
        &mut region,
        cfg,
    ));
    assert_eq!(g.read(3, &mut vec![0u8; 2 * BS]), Err(GhostError::BadLba));
    assert_eq!(g.write(4, &vec![1u8; BS]), Err(GhostError::BadLba));
    assert_eq!(g.discard(3, 2), Err(GhostError::BadLba));
    assert_eq!(
        g.read(0, &mut vec![0u8; BS + 1]),
        Err(GhostError::BadBuffer)
    );
    assert_eq!(
        g.rollback(CheckpointId(5)),
        Err(GhostError::UnknownCheckpoint)
    );
}

#[test]
fn bad_configs_are_rejected() {
    const BS: usize = 512;
    let backing = vec![0u8; 4 * BS];
    let mut region = vec![0u8; HEADER_SIZE];
    let cfg = GhostConfig {
        block_shift: 3, // too small (must be 9..=16)
        ram_budget: 4 * BS,
        on_full: OnFull::SnapshotAbort,
        compress: false,
        warm_survive: false,
    };
    assert!(matches!(
        GhostLayer::new(
            RamBacking {
                bs: BS as u32,
                data: backing.clone()
            },
            &mut region,
            cfg
        ),
        Err(GhostError::BadConfig)
    ));
    let cfg = GhostConfig {
        block_shift: 9,
        ram_budget: 100, // smaller than one block
        on_full: OnFull::SnapshotAbort,
        compress: false,
        warm_survive: false,
    };
    let mut region2 = vec![0u8; HEADER_SIZE];
    assert!(matches!(
        GhostLayer::new(
            RamBacking {
                bs: BS as u32,
                data: backing.clone()
            },
            &mut region2,
            cfg
        ),
        Err(GhostError::BadConfig)
    ));
    let cfg = GhostConfig {
        block_shift: 9,
        ram_budget: 4 * BS,
        on_full: OnFull::SnapshotAbort,
        compress: false,
        warm_survive: false,
    };
    let mut tiny = vec![0u8; 16];
    assert!(matches!(
        GhostLayer::new(
            RamBacking {
                bs: BS as u32,
                data: backing
            },
            &mut tiny,
            cfg
        ),
        Err(GhostError::BadConfig)
    ));
}

#[test]
fn promote_view_merges_layers_and_validates_checkpoint() {
    const BS: usize = 512;
    let backing = vec![0x5Au8; 8 * BS];
    let mut region = vec![0u8; HEADER_SIZE];
    let cfg = GhostConfig {
        block_shift: 9,
        ram_budget: 16 * BS,
        on_full: OnFull::SnapshotAbort,
        compress: false,
        warm_survive: false,
    };
    let mut g = ok(GhostLayer::new(
        RamBacking {
            bs: BS as u32,
            data: backing.clone(),
        },
        &mut region,
        cfg,
    ));

    // base layer write, checkpoint, then a second write on top.
    ok(g.write(1, &vec![0x11u8; BS]));
    let cid = ok(g.checkpoint("cp"));
    ok(g.write(2, &vec![0x22u8; BS]));

    // upto=ckpt: only the frozen state (lba1), not the top write (lba2).
    let v = ok(g.promote_view(Some(cid)));
    assert!(v.contains_key(&1));
    assert!(!v.contains_key(&2));

    // None: the whole chain (lba1 + lba2).
    let v = ok(g.promote_view(None));
    assert!(v.contains_key(&1) && v.contains_key(&2));

    // unknown checkpoint id is rejected, not silently empty.
    assert_eq!(
        g.promote_view(Some(CheckpointId(99))),
        Err(GhostError::UnknownCheckpoint)
    );

    // Data page content round-trips for the backing writer.
    if let Some(PageState::Data(p)) = v.get(&2) {
        assert!(p.iter().all(|&b| b == 0x22));
    } else {
        panic!("expected Data page at lba2");
    }
}
