#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Snapshot export layout tests (docs/01-architecture.md header + block map + pages).
//! spec: docs/01-architecture.md — map entries are (lba, slot, flags, gen) with index
//! numbers, not pointers; header protected by CRC32C.

use std::vec::Vec;

use gl_ghost::layer::{MAP_DIRTY, MAP_DISCARDED, MAP_ZERO};
use gl_ghost::{
    ExportSink, GhostConfig, GhostError, GhostLayer, HEADER_SIZE, OnFull, ShadowHeader,
};
use gl_hal::{BlkError, BlockRead};

fn ok<T>(r: Result<T, GhostError>) -> T {
    match r {
        Ok(v) => v,
        Err(e) => panic!("unexpected error: {e:?}"),
    }
}

struct RamBacking {
    bs: u32,
    data: Vec<u8>,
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
        let start = lba as usize * bs;
        buf.copy_from_slice(&self.data[start..start + buf.len()]);
        Ok(())
    }
}

struct VecSink {
    out: Vec<u8>,
}

impl ExportSink for VecSink {
    fn write_bytes(&mut self, bytes: &[u8]) -> Result<(), GhostError> {
        self.out.extend_from_slice(bytes);
        Ok(())
    }
}

#[test]
fn export_layout_matches_spec() {
    const BS: usize = 512;
    let backing = vec![0x5Au8; 8 * BS];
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
            data: backing,
        },
        &mut region,
        cfg,
    ));

    let mut pattern = vec![0u8; BS];
    for (i, b) in pattern.iter_mut().enumerate() {
        *b = (i % 253) as u8;
    }
    ok(g.write(1, &pattern));
    ok(g.write(2, &vec![0u8; BS])); // ZERO
    ok(g.discard(3, 1)); // DISCARDED

    let mut sink = VecSink { out: Vec::new() };
    ok(g.export(&mut sink));
    let out = sink.out;

    // header
    let header = ok(ShadowHeader::decode(&out));
    let n_entries = 3usize;
    assert_eq!(header.map_off as usize, HEADER_SIZE);
    assert_eq!(header.data_off as usize, HEADER_SIZE + n_entries * 16);
    assert_eq!(
        header.region_size as usize,
        HEADER_SIZE + n_entries * 16 + BS
    );
    assert_eq!(header.block_shift, 9);

    // block map: sorted by lba (Data 1, Zero 2, Discarded 3)
    let map = &out[HEADER_SIZE..HEADER_SIZE + n_entries * 16];
    let read_entry = |i: usize| -> (u64, u32, u16) {
        let e = &map[i * 16..i * 16 + 16];
        let lba = u64::from_le_bytes(
            e[0..8]
                .try_into()
                .map_err(|_| ())
                .unwrap_or_else(|_| panic!("lba")),
        );
        let slot = u32::from_le_bytes(
            e[8..12]
                .try_into()
                .map_err(|_| ())
                .unwrap_or_else(|_| panic!("slot")),
        );
        let flags = u16::from_le_bytes(
            e[12..14]
                .try_into()
                .map_err(|_| ())
                .unwrap_or_else(|_| panic!("flags")),
        );
        (lba, slot, flags)
    };
    assert_eq!(read_entry(0), (1, 0, MAP_DIRTY));
    assert_eq!(read_entry(1), (2, 0, MAP_ZERO));
    assert_eq!(read_entry(2), (3, 0, MAP_DISCARDED));

    // pages: single Data page right after the map
    let data_off = header.data_off as usize;
    assert_eq!(&out[data_off..data_off + BS], &pattern[..]);
}

#[test]
fn export_of_empty_layer_is_header_only_map() {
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
    let g = ok(GhostLayer::new(
        RamBacking {
            bs: BS as u32,
            data: backing,
        },
        &mut region,
        cfg,
    ));
    let mut sink = VecSink { out: Vec::new() };
    ok(g.export(&mut sink));
    let header = ok(ShadowHeader::decode(&sink.out));
    assert_eq!(
        header.data_off as usize, HEADER_SIZE,
        "no entries -> pages start after map"
    );
}
