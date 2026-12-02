//! ghost-kernel — bring-up guest kernel (docs/05 M2, docs/06 §4 G3).
//!
//! Plays the role the spec's `guest/` ghost-blk module plays on phones:
//! a block-device driver over the GRM-resident Ghost Layer (HVC mailbox
//! ABI v0) with a read-only FAT filesystem (gl-fs) mounted on top. The
//! backing store is the FAT12 image `xtask qemu --el2` generates at
//! GHOST_BACKING_BASE — COW writes land in the EL2 shadow, reads fall
//! through to backing until shadowed.
//!
//! spec: 05-ghost §3 (M2) + §5 (I/O semantics) + 06-guard §4 (G3 GRM)

#![no_std]
#![no_main]

extern crate alloc;

use core::alloc::{GlobalAlloc, Layout};
use core::sync::atomic::{AtomicUsize, Ordering};
use gl_hal::{BlkError, BlockRead};

#[cfg(target_arch = "aarch64")]
core::arch::global_asm!(include_str!("ghost_kernel.S"));

// ---------------------------------------------------------------------------
// Board facts (QEMU virt, MEASURED — same source as the board package).
// ---------------------------------------------------------------------------

const PL011: usize = 0x0900_0000;
const MBX: usize = 0x6800_0000; // meta page
const MBX_DATA: usize = 0x6800_1000; // one 4 KiB block page
const BLOCK: usize = 4096;
const NBLOCKS: u64 = 512; // 2 MiB backing / 4 KiB
const FS_BASE: u32 = 256; // FAT partition LBA — see xtask ghost_backing()

const GHOST_MAGIC: u64 = 0x4748_4F53; // "GHOS"<<32 selector
const F_READ: u32 = 1;
const F_WRITE: u32 = 2;
const F_STATUS: u32 = 5;

const HEAP_BASE: usize = 0x5800_0000; // guest RAM, clear of images+reserved
const HEAP_SIZE: usize = 8 * 1024 * 1024;

// ---------------------------------------------------------------------------
// Console (PL011, polled — same contract as the firmware early console).
// ---------------------------------------------------------------------------

fn putc(c: u8) {
    // SAFETY: PL011 registers at the MEASURED QEMU virt base; polling FR
    // bit5 (TXFF) then writing DR is the standard polled path.
    unsafe {
        let fr = (PL011 + 0x18) as *const u32;
        let dr = PL011 as *mut u32;
        let mut spins = 0u32;
        while core::ptr::read_volatile(fr) & 0x20 != 0 && spins < 1_000_000 {
            spins += 1;
            core::arch::asm!("nop", options(nomem, nostack));
        }
        core::ptr::write_volatile(dr, c as u32);
    }
}

fn print_str(s: &str) {
    for &b in s.as_bytes() {
        putc(b);
    }
}

fn print_hex(v: u64) {
    putc(b'0');
    putc(b'x');
    for i in (0..16).rev() {
        let nib = ((v >> (i * 4)) & 0xf) as u8;
        putc(if nib < 10 {
            b'0' + nib
        } else {
            b'a' + nib - 10
        });
    }
}

fn line(s: &str) {
    print_str(s);
    putc(b'\r');
    putc(b'\n');
}

// ---------------------------------------------------------------------------
// Heap — bump allocator over guest RAM (post-handoff the firmware heap is
// gone; this window is plain guest RAM inside the stage-2 map).
// ---------------------------------------------------------------------------

struct Bump {
    next: AtomicUsize,
}

// SAFETY: single-core guest; fetch_add gives each allocation a disjoint
// range. No free — bump only, matching the firmware allocator's contract.
unsafe impl GlobalAlloc for Bump {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let align = layout.align().max(8);
        let size = layout.size();
        loop {
            let cur = self.next.load(Ordering::Relaxed);
            let aligned = (cur + align - 1) & !(align - 1);
            let end = aligned + size;
            if end > HEAP_BASE + HEAP_SIZE {
                return core::ptr::null_mut();
            }
            match self
                .next
                .compare_exchange_weak(cur, end, Ordering::Relaxed, Ordering::Relaxed)
            {
                Ok(_) => return aligned as *mut u8,
                Err(_) => continue,
            }
        }
    }
    unsafe fn dealloc(&self, _ptr: *mut u8, _layout: Layout) {}
}

#[global_allocator]
static ALLOC: Bump = Bump {
    next: AtomicUsize::new(HEAP_BASE),
};

// ---------------------------------------------------------------------------
// ghost-blk driver — the guest-side half of the M2 device (docs/05 §3).
// ---------------------------------------------------------------------------

/// One ghost-blk HVC: x0 = "GHOS"<<32 | func; mailbox meta fields are
/// written by the caller. Returns guest-x0 (status or data).
fn ghost_hvc(func: u32) -> u64 {
    let req = (GHOST_MAGIC << 32) | u64::from(func);
    let ret: u64;
    // SAFETY: hvc #0 at EL1h traps to the resident EL2 GRM monitor which
    // services the mailbox and resumes — the same path ghost-probe uses.
    unsafe {
        core::arch::asm!("hvc #0", inout("x0") req => ret, options(nomem, nostack));
    }
    ret
}

#[inline]
fn mbx_write_u64(off: usize, v: u64) {
    // SAFETY: mailbox is reserved guest-visible RAM; aligned offsets.
    unsafe { ((MBX + off) as *mut u64).write_volatile(v) }
}

#[inline]
fn mbx_write_u32(off: usize, v: u32) {
    // SAFETY: mailbox is reserved guest-visible RAM; aligned offsets.
    unsafe { ((MBX + off) as *mut u32).write_volatile(v) }
}

fn set_lba(lba: u64) {
    mbx_write_u64(0x08, lba);
}

/// Mailbox handshake: the monitor rejects every func except HELLO until
/// the meta page carries 'GHMB' + version 1 (ghost_qemu::handle).
fn mbx_init() {
    mbx_write_u32(0x00, 0x4748_4D42); // 'GHMB'
    mbx_write_u32(0x04, 1);
}

/// The ghost-blk block device: 4 KiB blocks over the GRM Ghost Layer.
/// Reads go through the shadow→backing chain inside EL2; writes land in
/// the COW shadow (INV-1: backing is never written — it can't be, the
/// stage-2 map denies it).
struct GhostBlk;

impl BlockRead for GhostBlk {
    fn block_size(&self) -> u32 {
        BLOCK as u32
    }
    fn num_blocks(&self) -> u64 {
        NBLOCKS
    }
    fn read_blocks(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), BlkError> {
        if buf.len() % BLOCK != 0 || buf.is_empty() {
            return Err(BlkError::BadBuffer);
        }
        let n = buf.len() / BLOCK;
        if lba + n as u64 > NBLOCKS {
            return Err(BlkError::BadLba);
        }
        for i in 0..n {
            set_lba(lba + i as u64);
            let st = ghost_hvc(F_READ);
            if st != 0 {
                return Err(BlkError::Io);
            }
            // SAFETY: MBX_DATA is the reserved 4 KiB data page; `buf` chunk
            // is exactly BLOCK bytes and non-overlapping with the mailbox.
            unsafe {
                core::ptr::copy_nonoverlapping(
                    MBX_DATA as *const u8,
                    buf[i * BLOCK..].as_mut_ptr(),
                    BLOCK,
                );
            }
        }
        Ok(())
    }
}

impl GhostBlk {
    /// Raw block write through the COW engine (F_WRITE). Returns status.
    fn write_block(&mut self, lba: u64, data: &[u8]) -> u64 {
        debug_assert_eq!(data.len(), BLOCK);
        set_lba(lba);
        // SAFETY: MBX_DATA is the reserved mailbox data page.
        unsafe {
            core::ptr::copy_nonoverlapping(data.as_ptr(), MBX_DATA as *mut u8, BLOCK);
        }
        ghost_hvc(F_WRITE)
    }

    fn status(&mut self) -> u64 {
        ghost_hvc(F_STATUS)
    }
}

// ---------------------------------------------------------------------------
// kmain — the guest "kernel" proper.
// ---------------------------------------------------------------------------

const EXPECT_FILE: &[u8] = b"GHOSTLoom M2: ghost-blk over the HVC mailbox. FAT on COW.\n";

#[unsafe(no_mangle)]
pub extern "C" fn kmain() {
    line("GK1 ghost-kernel alive");
    mbx_init();

    let mut blk = GhostBlk;

    // Mount the FAT12 filesystem at backing LBA FS_BASE (xtask places it
    // past the first 256 pattern blocks so M1 materialization + ghost-probe
    // fallthrough checks stay on the u32=lba pattern).
    let mut fs = match gl_fs::FatFs::mount(&mut blk, FS_BASE as u64, 0) {
        Ok(f) => {
            line("GK.mount ok");
            f
        }
        Err(_) => {
            line("GK.mount FAIL");
            park();
        }
    };

    // List the root directory — expect HELLO.TXT from the generated image.
    line("GK.pre-list");
    match fs.list_dir("/") {
        Ok(entries) => {
            for e in &entries {
                print_str("GK.dir ");
                print_str(&e.name);
                print_str(" size=");
                print_hex(e.size);
                line("");
            }
        }
        Err(_) => line("GK.dir FAIL"),
    }
    line("GK.post-list");

    // Look up the file by path.
    line("GK.pre-lookup");
    match fs.lookup("/HELLO.TXT") {
        Ok(e) => {
            print_str("GK.lookup ");
            print_str(&e.name);
            print_str(" size=");
            print_hex(e.size);
            line("");
        }
        Err(_) => line("GK.lookup FAIL"),
    }
    line("GK.post-lookup");

    // Read the file back through the COW chain and verify content.
    let mut buf = alloc::vec![0u8; EXPECT_FILE.len()];
    match fs.read_file("/HELLO.TXT", 0, &mut buf) {
        Ok(n) => {
            print_str("GK.read n=");
            print_hex(n as u64);
            line("");
            if n == EXPECT_FILE.len() && &buf[..n] == EXPECT_FILE {
                line("GK.file ok");
            } else {
                line("GK.file MISMATCH");
            }
        }
        Err(_) => line("GK.file FAIL"),
    }

    // COW write proof: pattern to a free-cluster LBA (500 — inside the FS
    // data area but unallocated), read back through the driver. The write
    // lands in the EL2 shadow; backing is unreachable by construction.
    let mut page = alloc::vec![0u8; BLOCK];
    for (i, b) in page.iter_mut().enumerate() {
        *b = (i % 251) as u8;
    }
    let wst = blk.write_block(500, &page);
    print_str("GK.write lba=500 st=");
    print_hex(wst);
    line("");
    let mut back = alloc::vec![0u8; BLOCK];
    let _ = blk.read_blocks(500, &mut back);
    if back == page {
        line("GK.cow ok");
    } else {
        line("GK.cow MISMATCH");
    }

    // Layer stats: pages_used proves COW allocations happened.
    print_str("GK.pages_used=");
    print_hex(blk.status());
    line("");

    line("GK-END");
    park();
}

fn park() -> ! {
    loop {
        // SAFETY: wfe parks the core forever.
        unsafe {
            core::arch::asm!("wfe", options(nomem, nostack));
        }
    }
}

#[panic_handler]
fn panic(_info: &core::panic::PanicInfo<'_>) -> ! {
    line("GK-PANIC");
    park()
}
