//! ghost-kernel — bring-up guest kernel (docs/01-architecture.md, docs/09-security-model.md G3).
//!
//! Plays the role the spec's `guest/` ghost-blk module plays on phones:
//! a block-device driver over the GRM-resident Ghost Layer (HVC mailbox
//! ABI v0) with a read-only FAT filesystem (gl-fs) mounted on top. The
//! backing store is the FAT12 image `xtask qemu --el2` generates at
//! GHOST_BACKING_BASE — COW writes land in the EL2 shadow, reads fall
//! through to backing until shadowed.
//!
//! spec: docs/01-architecture.md (M2), (I/O semantics) + docs/09-security-model.md (G3 GRM)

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
const F_CHECKPOINT: u32 = 6;
const F_ROLLBACK: u32 = 7;
const F_PUMP: u32 = 9; // ring doorbell (docs/01-architecture.md shared ring + notify)
const F_PROMOTE: u32 = 10; // checkpoint→backing write-back
const PROMOTE_TOKEN: u64 = 0x5052_4F4D; // "PROM" — explicit-confirm analog

// Ring layout — offsets within the mailbox, mirrors ghost_qemu.rs
// (meta page tail + slots at +0x2000).
const RBX_HEAD: usize = 0x20;
const RBX_TAIL: usize = 0x28;
const RBX_LASTERR: usize = 0x38;
const RBX_BASE: usize = 0x2000;
const RBX_STRIDE: usize = 0x2000;
const RING_MAX: usize = 32;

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
// ghost-blk driver — the guest-side half of the M2 device (docs/01-architecture.md).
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

#[inline]
fn mbx_read_u32(off: usize) -> u32 {
    // SAFETY: mailbox is reserved guest-visible RAM; aligned offsets.
    unsafe { ((MBX + off) as *const u32).read_volatile() }
}

#[inline]
fn mbx_read_u64(off: usize) -> u64 {
    // SAFETY: mailbox is reserved guest-visible RAM; aligned offsets.
    unsafe { ((MBX + off) as *const u64).read_volatile() }
}

fn set_lba(lba: u64) {
    mbx_write_u64(0x08, lba);
}
fn set_aux(aux: u64) {
    mbx_write_u64(0x18, aux);
}

/// Ring slot base for producer index `i` (slots wrap mod 32).
#[inline]
fn slot_addr(i: u64) -> usize {
    MBX + RBX_BASE + ((i % RING_MAX as u64) as usize) * RBX_STRIDE
}

#[inline]
fn slot_read_u32(addr: usize, off: usize) -> u32 {
    // SAFETY: slot area is reserved guest-visible RAM; constant offsets.
    unsafe { ((addr + off) as *const u32).read_volatile() }
}

/// Mailbox handshake: the monitor rejects every func except HELLO until
/// the meta page carries 'GHMB' + version 1 (ghost_qemu::handle).
fn mbx_init() {
    mbx_write_u32(0x00, 0x4748_4D42); // 'GHMB'
    mbx_write_u32(0x04, 1);
}

/// The ghost-blk block device: 4 KiB blocks over the GRM Ghost Layer.
/// Reads go through the shadow→backing chain inside EL2; writes land in
/// the COW shadow (backing is never written — it can't be, the
/// stage-2 map denies it).
struct GhostBlk;

impl GhostBlk {
    /// Enqueue one ring slot: func/lba/aux + optional 4 KiB payload.
    /// The caller commits by bumping RBX_HEAD after a fence.
    fn ring_enqueue(&mut self, idx: u64, func: u32, lba: u64, aux: u64, payload: Option<&[u8]>) {
        let s = slot_addr(idx);
        // SAFETY: slot area is reserved guest-visible RAM; the monitor is
        // not running (it only runs inside hvc), so no concurrent writer.
        unsafe {
            (s as *mut u32).write_volatile(func);
            ((s + 0x04) as *mut u32).write_volatile(0);
            ((s + 0x08) as *mut u64).write_volatile(lba);
            ((s + 0x10) as *mut u64).write_volatile(aux);
            ((s + 0x18) as *mut u64).write_volatile(0);
            if let Some(p) = payload {
                debug_assert_eq!(p.len(), BLOCK);
                core::ptr::copy_nonoverlapping(p.as_ptr(), (s + 0x1000) as *mut u8, BLOCK);
            }
        }
    }

    /// Pump the ring once and verify every enqueued slot completed OK.
    /// Returns the base producer index the batch started at.
    fn ring_pump(&mut self, head: u64, count: usize) -> Result<(), BlkError> {
        core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
        mbx_write_u64(RBX_HEAD, head + count as u64);
        let st = ghost_hvc(F_PUMP);
        if st != 0 || mbx_read_u64(RBX_TAIL) != head + count as u64 {
            return Err(BlkError::Io);
        }
        if mbx_read_u32(RBX_LASTERR) != 0 {
            return Err(BlkError::Io);
        }
        Ok(())
    }
}

impl BlockRead for GhostBlk {
    fn block_size(&self) -> u32 {
        BLOCK as u32
    }
    fn num_blocks(&self) -> u64 {
        NBLOCKS
    }
    fn read_blocks(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), BlkError> {
        if !buf.len().is_multiple_of(BLOCK) || buf.is_empty() {
            return Err(BlkError::BadBuffer);
        }
        let n = buf.len() / BLOCK;
        if lba + n as u64 > NBLOCKS {
            return Err(BlkError::BadLba);
        }
        // Ring path (docs/01-architecture.md): enqueue ≤32 READ ops, ONE hvc doorbell,
        // then harvest each slot's status + data page.
        let mut done = 0usize;
        while done < n {
            let chunk = core::cmp::min(n - done, RING_MAX);
            let head = mbx_read_u64(RBX_HEAD);
            for j in 0..chunk {
                self.ring_enqueue(head + j as u64, F_READ, lba + (done + j) as u64, 0, None);
            }
            self.ring_pump(head, chunk)?;
            for j in 0..chunk {
                let s = slot_addr(head + j as u64);
                if slot_read_u32(s, 0x04) != 0 {
                    return Err(BlkError::Io);
                }
                // SAFETY: slot data page is reserved mailbox RAM; the buf
                // chunk is exactly BLOCK and non-overlapping.
                unsafe {
                    core::ptr::copy_nonoverlapping(
                        (s + 0x1000) as *const u8,
                        buf[(done + j) * BLOCK..].as_mut_ptr(),
                        BLOCK,
                    );
                }
            }
            done += chunk;
        }
        Ok(())
    }
}

impl GhostBlk {
    /// Block write through the COW engine — ring path (F_WRITE slot).
    /// Returns the slot status (0 = OK).
    fn write_block(&mut self, lba: u64, data: &[u8]) -> u64 {
        debug_assert_eq!(data.len(), BLOCK);
        let head = mbx_read_u64(RBX_HEAD);
        self.ring_enqueue(head, F_WRITE, lba, 0, Some(data));
        if self.ring_pump(head, 1).is_err() {
            return 1;
        }
        slot_read_u32(slot_addr(head), 0x04) as u64
    }

    /// Checkpoint via the single-slot ABI (name in the meta data page).
    /// Returns the CheckpointId (or ST_ERR=1 on failure).
    fn checkpoint(&mut self, name: &str) -> u64 {
        // SAFETY: MBX_DATA is the reserved 4 KiB mailbox data page.
        unsafe {
            core::ptr::write_bytes(MBX_DATA as *mut u8, 0, BLOCK);
            let n = name.len().min(24);
            core::ptr::copy_nonoverlapping(name.as_ptr(), MBX_DATA as *mut u8, n);
        }
        ghost_hvc(F_CHECKPOINT)
    }

    /// Rollback to a checkpoint id via the single-slot ABI.
    fn rollback(&mut self, id: u64) -> u64 {
        set_lba(id);
        ghost_hvc(F_ROLLBACK)
    }

    /// Promote the merged overlay to backing — `upto` = checkpoint id or
    /// u64::MAX for the whole chain. Requires the PROMOTE token (aux).
    /// Returns the promoted block count (or ST_ERR=1).
    fn promote(&mut self, upto: u64) -> u64 {
        set_lba(upto);
        set_aux(PROMOTE_TOKEN);
        ghost_hvc(F_PROMOTE)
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

    // --- Bigger FS scenario: subdirectory + multi-cluster file ---------
    // xtask places SUBDIR/INNER.TXT (12 KiB = clusters 4-6) and NOTES.TXT.
    match fs.list_dir("/SUBDIR") {
        Ok(entries) => {
            let mut found = false;
            for e in &entries {
                if e.name == "INNER.TXT" {
                    found = true;
                    print_str("GK.subdir INNER.TXT size=");
                    print_hex(e.size);
                    line("");
                }
            }
            if found {
                line("GK.subdir ok");
            } else {
                line("GK.subdir MISSING");
            }
        }
        Err(_) => line("GK.subdir FAIL"),
    }
    // Offset read inside the 3-cluster chain — exercises fat_next walks.
    let mut mid = alloc::vec![0u8; 256];
    match fs.read_file("/SUBDIR/INNER.TXT", 5000, &mut mid) {
        Ok(n) => {
            print_str("GK.bigread n=");
            print_hex(n as u64);
            line("");
            let mut good = n == mid.len();
            for (i, &b) in mid.iter().enumerate() {
                if b != ((5000 + i) % 251) as u8 {
                    good = false;
                    break;
                }
            }
            line(if good {
                "GK.bigfile ok"
            } else {
                "GK.bigfile MISMATCH"
            });
        }
        Err(_) => line("GK.bigfile FAIL"),
    }

    // fs's &mut blk borrow ends at its last use above (NLL) — raw driver
    // calls below are free to take blk again.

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

    // --- Ring batch proof: 3-block read in ONE pump --------------------
    // lba 400..402 sit in unallocated FS data area — backing pattern
    // u32=lba → first qword of block i = i | i<<32.
    let mut rbuf = alloc::vec![0u8; BLOCK * 3];
    match blk.read_blocks(400, &mut rbuf) {
        Ok(()) => {
            let mut good = true;
            for j in 0..3u64 {
                let want = j + 400;
                let got = u64::from_le_bytes(
                    rbuf[j as usize * BLOCK..j as usize * BLOCK + 8]
                        .try_into()
                        .unwrap_or([0; 8]),
                );
                if got != want | (want << 32) {
                    good = false;
                }
            }
            line(if good {
                "GK.ring ok"
            } else {
                "GK.ring MISMATCH"
            });
        }
        Err(_) => line("GK.ring FAIL"),
    }

    // --- Rollback demo (xtask demo): write → rollback → data returns --------
    // checkpoint → COW-write lba 420 → read-back shows the new bytes →
    // rollback → read-back shows the original backing bytes again. The
    // backing content at 420 is the u32=lba pattern (unallocated FS data).
    let dck = blk.checkpoint("demo-pre-write");
    print_str("GK.demo.ck=");
    print_hex(dck);
    line("");
    let mut before = alloc::vec![0u8; BLOCK];
    let _ = blk.read_blocks(420, &mut before);
    let mut demo_page = alloc::vec![0u8; BLOCK];
    for (i, b) in demo_page.iter_mut().enumerate() {
        *b = (0x5A ^ (i % 0x40)) as u8;
    }
    let dw = blk.write_block(420, &demo_page);
    print_str("GK.demo.write st=");
    print_hex(dw);
    line("");
    let mut mid = alloc::vec![0u8; BLOCK];
    let _ = blk.read_blocks(420, &mut mid);
    line(if mid == demo_page && mid != before {
        "GK.demo.changed ok"
    } else {
        "GK.demo.changed MISMATCH"
    });
    let drb = blk.rollback(dck);
    print_str("GK.demo.rollback st=");
    print_hex(drb);
    line("");
    let mut after = alloc::vec![0u8; BLOCK];
    let _ = blk.read_blocks(420, &mut after);
    line(if after == before {
        "GK.demo.restored ok"
    } else {
        "GK.demo.restored MISMATCH"
    });

    // --- Promote proof (docs/01-architecture.md) -------------------------------------
    // checkpoint → COW-write lba 401 → promote(current view) writes the
    // overlay into backing → rollback drops the shadow entry → the read
    // now falls through to backing and must return the promoted bytes.
    let ck = blk.checkpoint("pre-promo");
    print_str("GK.ck=");
    print_hex(ck);
    line("");
    let mut p2 = alloc::vec![0u8; BLOCK];
    for (i, b) in p2.iter_mut().enumerate() {
        *b = (0xA0 + (i % 0x50)) as u8;
    }
    let _wst2 = blk.write_block(401, &p2);
    let pr = blk.promote(u64::MAX);
    print_str("GK.promote n=");
    print_hex(pr);
    line("");
    let rb = blk.rollback(ck);
    print_str("GK.rb=");
    print_hex(rb);
    line("");
    let mut pback = alloc::vec![0u8; BLOCK];
    let _ = blk.read_blocks(401, &mut pback);
    if pback == p2 {
        line("GK.promote ok");
    } else {
        line("GK.promote MISMATCH");
    }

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
