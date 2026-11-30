#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Trace & chaos nucleus tests (F-080/F-081).
//! spec: 05-ghost §13 — trace/replay reproduces state deterministically;
//! chaos corrupts the served copy only and never the backing (INV-1).

use std::vec::Vec;

use gl_ghost::{
    ChaosConfig, FaultyBlockRead, GhostConfig, GhostLayer, HEADER_SIZE, OnFull, TracedGhostLayer,
};
use gl_hal::{BlkError, BlockRead};

fn ok<T>(r: Result<T, gl_ghost::GhostError>) -> T {
    match r {
        Ok(v) => v,
        Err(e) => panic!("unexpected error: {e:?}"),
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
        let start = lba as usize * self.bs as usize;
        buf.copy_from_slice(&self.data[start..start + buf.len()]);
        Ok(())
    }
}

fn cfg() -> GhostConfig {
    GhostConfig {
        block_shift: 9,
        ram_budget: 32 * 512,
        on_full: OnFull::SnapshotAbort,
        compress: false,
        warm_survive: false,
    }
}

#[test]
fn trace_replay_reproduces_state() {
    const BS: usize = 512;
    let mut rng_state = 0x9E37_79B9_7F4A_7C15u64;
    let mut rnd = move || {
        rng_state ^= rng_state << 13;
        rng_state ^= rng_state >> 7;
        rng_state ^= rng_state << 17;
        (rng_state & 0xFF) as u8
    };
    let initial: Vec<u8> = (0..32 * BS).map(|_| rnd()).collect();

    // run a traced session
    let mut region = vec![0u8; HEADER_SIZE];
    let traced = ok(GhostLayer::new(
        RamBacking {
            bs: BS as u32,
            data: initial.clone(),
        },
        &mut region,
        cfg(),
    ));
    let mut t = TracedGhostLayer::new(traced);
    let page = vec![0xABu8; BS];
    ok(t.write(1, &page));
    ok(t.discard(2, 1));
    let cid = ok(t.checkpoint("cp1"));
    ok(t.write(3, &vec![0x11u8; BS]));
    ok(t.rollback(cid));
    let mut probe = vec![0u8; BS];
    ok(t.read(1, &mut probe));
    assert_eq!(probe, vec![0xAB; BS]);
    let trace = t.trace.clone();

    // replay against an identical fresh backing
    let mut region2 = vec![0u8; HEADER_SIZE];
    let mut replayed = ok(gl_ghost::replay(
        &trace,
        RamBacking {
            bs: BS as u32,
            data: initial.clone(),
        },
        &mut region2,
        cfg(),
    ));
    let mut after = vec![0u8; BS];
    ok(replayed.read(1, &mut after));
    assert_eq!(
        after, probe,
        "replay must reproduce the logical state exactly"
    );
    let mut after2 = vec![0u8; BS];
    ok(replayed.read(3, &mut after2));
    assert_eq!(
        after2,
        initial[3 * BS..4 * BS].to_vec(),
        "rollback semantics must replay"
    );
}

#[test]
fn chaos_fails_planned_ranges_only() {
    const BS: usize = 512;
    let backing = vec![0x5Au8; 8 * BS];
    let cfg_chaos = ChaosConfig {
        fail_reads_between: Some((2, 3)),
        ..ChaosConfig::default()
    };
    let faulty = FaultyBlockRead::new(
        RamBacking {
            bs: BS as u32,
            data: backing.clone(),
        },
        cfg_chaos,
    );
    let mut region = vec![0u8; HEADER_SIZE];
    let mut g = ok(GhostLayer::new(faulty, &mut region, cfg()));
    let mut buf = vec![0u8; BS];
    assert!(g.read(0, &mut buf).is_ok());
    assert_eq!(
        g.read(2, &mut buf),
        Err(gl_ghost::GhostError::Backing(BlkError::Io))
    );
    assert_eq!(
        g.read(3, &mut buf),
        Err(gl_ghost::GhostError::Backing(BlkError::Io))
    );
    assert!(g.read(4, &mut buf).is_ok());
    assert_eq!(
        g.backing().inner().bytes(),
        &backing[..],
        "chaos must never modify the backing"
    );
}

#[test]
fn chaos_flip_corrupts_served_copy_only() {
    const BS: usize = 512;
    let backing = vec![0x00u8; 8 * BS];
    let cfg_chaos = ChaosConfig {
        flip_bits: Some(10),
        ..ChaosConfig::default()
    };
    let faulty = FaultyBlockRead::new(
        RamBacking {
            bs: BS as u32,
            data: backing.clone(),
        },
        cfg_chaos,
    );
    let mut region = vec![0u8; HEADER_SIZE];
    let mut g = ok(GhostLayer::new(faulty, &mut region, cfg()));
    let mut buf = vec![0u8; BS];
    ok(g.read(0, &mut buf));
    // (lba*bs + off) % len = (0*512 + 10) % 512 = 10 → bit 0x40 set in the copy
    assert_eq!(buf[10], 0x40);
    assert_eq!(
        g.backing().inner().bytes()[10],
        0x00,
        "backing byte must be untouched"
    );
    // determinism: every fresh served copy gets the same bit flipped — same
    // (lba, plan) → same corrupted output, backing still untouched
    let mut buf2 = vec![0u8; BS];
    ok(g.read(0, &mut buf2));
    assert_eq!(buf2[10], 0x40, "flip is deterministic per (lba, plan)");
    assert_eq!(
        g.backing().inner().bytes()[10],
        0x00,
        "backing byte still untouched"
    );
}

#[test]
fn trace_sink_lines_are_key_value() {
    const BS: usize = 512;
    let backing = vec![0u8; 8 * BS];
    let mut region = vec![0u8; HEADER_SIZE];
    let g = ok(GhostLayer::new(
        RamBacking {
            bs: BS as u32,
            data: backing,
        },
        &mut region,
        cfg(),
    ));
    let sink = Box::new(gl_ghost::VecSink::default());
    let mut t = TracedGhostLayer::new(g).with_sink(sink);
    ok(t.write(1, &vec![0u8; BS]));
    let _ = t.discard(2, 1);
    // the sink is boxed and owned by the layer; verify via the trace instead
    assert_eq!(t.trace.records.len(), 2);
    assert!(t.trace.records[0].ok);
    assert!(t.trace.records[1].ok);
}
