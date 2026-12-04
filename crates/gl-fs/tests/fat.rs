//! Host tests for read-only FAT over `BlockRead` (docs/01-architecture.md).

use gl_fs::FatFs;
use gl_hal::{BlkError, BlockRead};

const BS: usize = 512;
const SECTORS: usize = 22;

struct MemBlk {
    data: Vec<u8>,
    bs: usize,
}

impl BlockRead for MemBlk {
    fn block_size(&self) -> u32 {
        self.bs as u32
    }
    fn num_blocks(&self) -> u64 {
        (self.data.len() / self.bs) as u64
    }
    fn read_blocks(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), BlkError> {
        if !buf.len().is_multiple_of(self.bs) {
            return Err(BlkError::BadBuffer);
        }
        let n = buf.len() / self.bs;
        let start = lba as usize * self.bs;
        let end = start + n * self.bs;
        let src = self.data.get(start..end).ok_or(BlkError::BadLba)?;
        buf.copy_from_slice(src);
        Ok(())
    }
}

fn w8(d: &mut [u8], off: usize, v: u8) {
    d[off] = v;
}
fn w16(d: &mut [u8], off: usize, v: u16) {
    d[off..off + 2].copy_from_slice(&v.to_le_bytes());
}
fn w32(d: &mut [u8], off: usize, v: u32) {
    d[off..off + 4].copy_from_slice(&v.to_le_bytes());
}
fn sector(d: &mut [u8], s: usize) -> &mut [u8] {
    &mut d[s * BS..(s + 1) * BS]
}
fn dirent(
    d: &mut [u8],
    slot: usize,
    name: &[u8; 8],
    ext: &[u8; 3],
    attr: u8,
    clus: u32,
    size: u32,
) {
    let e = &mut d[slot * 32..slot * 32 + 32];
    e[0..8].copy_from_slice(name);
    e[8..11].copy_from_slice(ext);
    e[11] = attr;
    w16(e, 20, (clus >> 16) as u16);
    w16(e, 26, clus as u16);
    w32(e, 28, size);
}
fn blk() -> MemBlk {
    let mut d = vec![0u8; SECTORS * BS];
    // BPB (FAT32 shape: root_entries == 0).
    w16(&mut d, 11, BS as u16);
    w8(&mut d, 13, 1);
    w16(&mut d, 14, 1);
    w8(&mut d, 16, 1);
    w16(&mut d, 17, 0);
    w16(&mut d, 19, 0);
    w8(&mut d, 21, 0xF8);
    w16(&mut d, 22, 0);
    w32(&mut d, 32, SECTORS as u32);
    w32(&mut d, 36, 1);
    w32(&mut d, 44, 2);
    d[BS - 2] = 0x55;
    d[BS - 1] = 0xAA;
    // FAT (sector 1): clusters 2..5 -> EOC.
    for c in 2u32..=5 {
        w32(sector(&mut d, 1), (c * 4) as usize, 0x0FFF_FFFF);
    }
    // Root dir = cluster 2 = sector 2.
    dirent(sector(&mut d, 2), 0, b"A       ", b"TXT", 0x20, 3, 2);
    dirent(sector(&mut d, 2), 1, b"SUB     ", b"   ", 0x10, 4, 0);
    // cluster 3 = sector 3: A.TXT data; cluster 4 = sector 4: SUB dir; cluster 5 = sector 5: B.TXT data.
    sector(&mut d, 3)[..2].copy_from_slice(b"xy");
    dirent(sector(&mut d, 4), 0, b"B       ", b"TXT", 0x20, 5, 2);
    sector(&mut d, 5)[..2].copy_from_slice(b"zz");
    MemBlk { data: d, bs: BS }
}

fn ok<T, E: core::fmt::Debug>(r: Result<T, E>) -> T {
    match r {
        Ok(v) => v,
        Err(e) => panic!("unexpected error: {e:?}"),
    }
}

#[test]
fn fat32_mount_list_and_read() {
    let mut b = blk();
    let mut fs = ok(FatFs::mount(&mut b, 0, 0));
    let root = ok(fs.list_dir("/"));
    assert!(
        root.iter()
            .any(|e| e.name == "A.TXT" && !e.is_dir && e.size == 2)
    );
    assert!(root.iter().any(|e| e.name == "SUB" && e.is_dir));
    let sub = ok(fs.list_dir("/SUB"));
    assert!(sub.iter().any(|e| e.name == "B.TXT" && e.size == 2));
    let mut buf = [0u8; 8];
    assert_eq!(ok(fs.read_file("/A.TXT", 0, &mut buf)), 2);
    assert_eq!(&buf[..2], b"xy");
    assert_eq!(ok(fs.read_file("/SUB/B.TXT", 1, &mut buf)), 1);
    assert_eq!(&buf[..1], b"z");
    assert!(fs.read_file("/NOPE.TXT", 0, &mut buf).is_err());
}

// ---------------------------------------------------------------------------
// FAT12 / 4 KiB-sector image — mirrors xtask `ghost_backing` exactly
// (subdir + 3-cluster chain + second root file). Guards the fat12 packing
// the generator writes against the decoder in lib.rs.
// ---------------------------------------------------------------------------

const BS4: usize = 4096;
const SECTORS4: usize = 20;

fn fat12_set(fat: &mut [u8], idx: u16, val: u16) {
    let i = idx as usize;
    let off = i + i / 2;
    let v = val & 0x0FFF;
    if i.is_multiple_of(2) {
        fat[off] = (fat[off] & 0xF0) | (v & 0xFF) as u8;
        fat[off + 1] = (fat[off + 1] & 0xF0) | ((v >> 8) as u8 & 0x0F);
    } else {
        fat[off] = (fat[off] & 0x0F) | (((v & 0x0F) as u8) << 4);
        fat[off + 1] = (v >> 4) as u8;
    }
}

fn sector4(d: &mut [u8], i: usize) -> &mut [u8] {
    &mut d[i * BS4..(i + 1) * BS4]
}

fn blk4() -> MemBlk {
    let mut d = vec![0u8; SECTORS4 * BS4];
    let s = sector4;
    // BPB — FAT12 shape (root_entries != 0, small cluster count).
    {
        let b = s(&mut d, 0);
        b[0] = 0xEB;
        b[1] = 0x3C;
        b[2] = 0x90;
        w16(b, 11, BS4 as u16);
        w8(b, 13, 1); // spc
        w16(b, 14, 1); // reserved
        w8(b, 16, 1); // fats
        w16(b, 17, 16); // root entries
        w16(b, 19, SECTORS4 as u16); // total16
        w8(b, 21, 0xF8);
        w16(b, 22, 1); // fat sectors
        b[BS4 - 2] = 0x55;
        b[BS4 - 1] = 0xAA;
    }
    // FAT (sector 1): 2→EOC hello, 3→EOC subdir, 4→5→6→EOC inner, 7→EOC notes.
    {
        let f = s(&mut d, 1);
        fat12_set(f, 0, 0x0FF8);
        fat12_set(f, 1, 0x0FFF);
        fat12_set(f, 2, 0x0FFF);
        fat12_set(f, 3, 0x0FFF);
        fat12_set(f, 4, 5);
        fat12_set(f, 5, 6);
        fat12_set(f, 6, 0x0FFF);
        fat12_set(f, 7, 0x0FFF);
    }
    // Root dir (sector 2).
    {
        let d = s(&mut d, 2);
        dirent(d, 0, b"HELLO   ", b"TXT", 0x20, 2, 58);
        dirent(d, 1, b"SUBDIR  ", b"   ", 0x10, 3, 0);
        dirent(d, 2, b"NOTES   ", b"TXT", 0x20, 7, 39);
    }
    // cluster2 (sector 3): HELLO content.
    s(&mut d, 3)[..58]
        .copy_from_slice(b"GHOSTLoom M2: ghost-blk over the HVC mailbox. FAT on COW.\n");
    // cluster3 (sector 4): SUBDIR — ".", "..", INNER.TXT chain at cluster 4.
    {
        let d = s(&mut d, 4);
        dirent(d, 0, b".       ", b"   ", 0x10, 3, 0);
        dirent(d, 1, b"..      ", b"   ", 0x10, 0, 0);
        dirent(d, 2, b"INNER   ", b"TXT", 0x20, 4, 3 * BS4 as u32);
    }
    // clusters 4..6 (sectors 5..7): INNER.TXT data, byte i = i % 251.
    for c in 0..3usize {
        let data = s(&mut d, 5 + c);
        for (i, b) in data.iter_mut().enumerate() {
            *b = ((c * BS4 + i) % 251) as u8;
        }
    }
    // cluster7 (sector 8): NOTES.TXT.
    s(&mut d, 8)[..39].copy_from_slice(b"notes: ring + promote + subdir fs live\n");
    MemBlk { data: d, bs: BS4 }
}

#[test]
fn fat12_subdir_chain_and_offset_read() {
    let mut b = blk4();
    let mut fs = ok(FatFs::mount(&mut b, 0, 0));
    let root = ok(fs.list_dir("/"));
    assert!(root.iter().any(|e| e.name == "HELLO.TXT" && e.size == 58));
    assert!(root.iter().any(|e| e.name == "SUBDIR" && e.is_dir));
    assert!(root.iter().any(|e| e.name == "NOTES.TXT" && e.size == 39));

    let sub = ok(fs.list_dir("/SUBDIR"));
    assert!(
        sub.iter()
            .any(|e| e.name == "INNER.TXT" && !e.is_dir && e.size == (3 * BS4) as u64)
    );

    // Multi-cluster read with a nonzero offset — exercises fat_next walk.
    let mut buf = vec![0u8; 100];
    let n = ok(fs.read_file("/SUBDIR/INNER.TXT", 5000, &mut buf));
    assert_eq!(n, 100);
    for (i, &byte) in buf.iter().enumerate() {
        assert_eq!(byte, ((5000 + i) % 251) as u8, "byte {i}");
    }

    // Tail-of-file read across the last chain link.
    let mut tail = vec![0u8; 288]; // 12288 - 12000
    let n = ok(fs.read_file("/SUBDIR/INNER.TXT", 12000, &mut tail));
    assert_eq!(n, 288);
    assert_eq!(tail[0], (12000 % 251) as u8);

    let mut hello = vec![0u8; 58];
    assert_eq!(ok(fs.read_file("/HELLO.TXT", 0, &mut hello)), 58);
    assert!(hello.starts_with(b"GHOSTLoom"));
}
