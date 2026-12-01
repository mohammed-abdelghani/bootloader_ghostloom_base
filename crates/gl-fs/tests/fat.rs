//! Host tests for read-only FAT over `BlockRead` (docs/03 §5).

use gl_fs::FatFs;
use gl_hal::{BlkError, BlockRead};

const BS: usize = 512;
const SECTORS: usize = 22;

struct MemBlk {
    data: Vec<u8>,
}

impl BlockRead for MemBlk {
    fn block_size(&self) -> u32 {
        BS as u32
    }
    fn num_blocks(&self) -> u64 {
        (self.data.len() / BS) as u64
    }
    fn read_blocks(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), BlkError> {
        if !buf.len().is_multiple_of(BS) {
            return Err(BlkError::BadBuffer);
        }
        let n = buf.len() / BS;
        let start = lba as usize * BS;
        let end = start + n * BS;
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
    MemBlk { data: d }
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
