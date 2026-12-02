//! Ghost-blk runtime service (docs/05 M2, docs/06 §4 G3): the GRM-resident
//! half of the virtual block device. The guest issues `hvc #0` with
//! `x0 = GHOST_MAGIC<<32 | func`; this module serves the request through a
//! real [`gl_ghost::GhostLayer`] — the spec'd copy-on-write engine — over a
//! RAM-backed read-only "backing device" and a shared mailbox page.
//!
//! Transport is the v0 single-slot mailbox (docs/05 §3 calls for a shared
//! ring + HVC notify; a one-slot mailbox is the degenerate synchronous
//! case): the guest fills the meta page + data page, executes HVC, and reads
//! the status back. Batched ring ops land with the ghost-blk kernel module.
//!
//! Memory model (QEMU bring-up, UNVERIFIED for production):
//! - backing store: phys RAM loaded from a file by a QEMU `loader` device,
//!   hidden from the guest by the stage-2 map (NoAccess protected window).
//! - shadow store: phys region excluded from the guest stage-2 map; the
//!   gl-ghost header is encoded at its base. Page data lives in the session
//!   heap in this bring-up — the reserved region is real, warm-survive
//!   persistence is not (docs/05 §4 requires dram_retention).
//! - mailbox: ordinary RW RAM shared by guest and monitor.
//!
//! spec: 05-ghost §3 (M2 mechanism), §5 (I/O semantics), 06-guard §4 (G3).

use core::cell::UnsafeCell;
use gl_ghost::{CheckpointId, GhostConfig, GhostError, GhostLayer, OnFull};
use gl_hal::BlkError;
use gl_hal::BlockRead;

/// HVC selector: high 32 bits of guest x0 identify a ghost-blk call.
const GHOST_MAGIC: u64 = 0x4748_4F53; // "GHOS"

/// Mailbox function ids (low 32 bits of x0).
const F_HELLO: u32 = 0;
const F_READ: u32 = 1;
const F_WRITE: u32 = 2;
const F_FLUSH: u32 = 3;
const F_DISCARD: u32 = 4;
const F_STATUS: u32 = 5;
const F_CHECKPOINT: u32 = 6;
const F_ROLLBACK: u32 = 7;
const F_BRANCH: u32 = 8;

/// Protocol version returned by F_HELLO.
const GHOST_VERSION: u64 = 1;

// Mailbox meta page layout (base = board_qemu::GHOST_MAILBOX):
const MBX_MAGIC: usize = 0x00; // u32 'GHMB'
const MBX_VERSION: usize = 0x04; // u32 = 1
const MBX_LBA: usize = 0x08; // u64
const MBX_STATUS: usize = 0x10; // u32 written by the monitor
const MBX_AUX: usize = 0x18; // u64 (nblocks for DISCARD)
const MBX_DATA: usize = 0x1000; // second page: one 4 KiB block
const MBX_BLOCK: usize = 4096;
const MBX_MAGIC_VAL: u32 = 0x4748_4D42; // 'GHMB'

/// Status codes mirrored into meta.status and returned in guest x0.
const ST_OK: u64 = 0;
const ST_ERR: u64 = 1;
const ST_ENOSPC: u64 = 2;
const ST_BADFUNC: u64 = 3;

/// Read-only backing device: a flat phys RAM region (the QEMU loader image).
/// `BlockRead` only — INV-1 keeps every write path inside gl-ghost's shadow.
#[derive(Clone, Copy)]
pub struct RamBacking {
    base: u64,
    size: u64,
}

impl BlockRead for RamBacking {
    fn block_size(&self) -> u32 {
        MBX_BLOCK as u32
    }
    fn num_blocks(&self) -> u64 {
        self.size / MBX_BLOCK as u64
    }
    fn read_blocks(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), BlkError> {
        let off = lba.checked_mul(MBX_BLOCK as u64).ok_or(BlkError::BadLba)?;
        if off + buf.len() as u64 > self.size || buf.len() % MBX_BLOCK != 0 {
            return Err(BlkError::BadLba);
        }
        // SAFETY: phys == VA (firmware MMU off); the backing region is
        // reserved RAM inside the DTB /memory map, never written by anyone.
        unsafe {
            core::ptr::copy_nonoverlapping(
                (self.base + off) as *const u8,
                buf.as_mut_ptr(),
                buf.len(),
            );
        }
        Ok(())
    }
}

type Ghost = GhostLayer<RamBacking>;

/// Sync wrapper: the Ghost Layer is touched only by the EL2 monitor on the
/// single boot core, pre- and post-handoff (the payload parks after S8).
struct GhostCell(UnsafeCell<Option<Ghost>>);
unsafe impl Sync for GhostCell {}
static GHOST: GhostCell = GhostCell(UnsafeCell::new(None));

/// Arm the Ghost Layer: backing over the loader image, shadow header at the
/// reserved region base, heap-backed pages under `ram_budget`.
///
/// Called from `stage2_qemu::install_if_el2` after the heap exists and
/// before the EL2→EL1 drop. Fail-open: a build/init error leaves GHOST empty
/// and HVC ghost calls return ST_ERR (never a silent wrong answer).
pub fn init() -> Result<(), &'static str> {
    let backing = RamBacking {
        base: board_qemu::GHOST_BACKING_BASE,
        size: board_qemu::GHOST_BACKING_SIZE,
    };
    // SAFETY: the shadow region is reserved RAM inside /memory, excluded
    // from the guest stage-2 map; only this function and the EL2 monitor
    // ever touch it. header.encode writes the first HEADER_SIZE bytes.
    let region = unsafe {
        core::slice::from_raw_parts_mut(
            board_qemu::GHOST_SHADOW_BASE as *mut u8,
            board_qemu::GHOST_SHADOW_SIZE as usize,
        )
    };
    let cfg = GhostConfig {
        block_shift: 12,
        ram_budget: 4 * 1024 * 1024,
        on_full: OnFull::Enospc,
        compress: false,
        warm_survive: false,
    };
    let ghost = GhostLayer::new(backing, region, cfg).map_err(|_| "ghost init")?;
    // SAFETY: single core, pre-handoff; GHOST is only written here.
    unsafe {
        *GHOST.0.get() = Some(ghost);
    }
    Ok(())
}

/// Mailbox meta accessors — phys == VA at EL2 (MMU off). The guest wrote
/// these bytes before the HVC; reads are volatile by contract.
#[inline]
fn mbx() -> *mut u8 {
    board_qemu::GHOST_MAILBOX as *mut u8
}

#[inline]
fn mbx_read_u32(off: usize) -> u32 {
    // SAFETY: mailbox is reserved guest-visible RAM; aligned offsets only.
    unsafe { (mbx().add(off) as *const u32).read_volatile() }
}
#[inline]
fn mbx_write_u32(off: usize, v: u32) {
    // SAFETY: same reservation; monitor is the only writer of status.
    unsafe { (mbx().add(off) as *mut u32).write_volatile(v) }
}
#[inline]
fn mbx_read_u64(off: usize) -> u64 {
    // SAFETY: same reservation; 8-byte aligned offsets (0x08, 0x18).
    unsafe { (mbx().add(off) as *const u64).read_volatile() }
}
#[inline]
fn mbx_write_u64(off: usize, v: u64) {
    // SAFETY: same reservation.
    unsafe { (mbx().add(off) as *mut u64).write_volatile(v) }
}

fn mbx_lba() -> u64 {
    mbx_read_u64(MBX_LBA)
}
fn mbx_aux() -> u64 {
    mbx_read_u64(MBX_AUX)
}
fn set_status(st: u64) -> u64 {
    mbx_write_u32(MBX_STATUS, st as u32);
    st
}

/// The data page as a 4 KiB block buffer (guest-filled for WRITE, monitor-
/// filled for READ).
fn data_page() -> &'static mut [u8] {
    // SAFETY: reserved guest-visible RAM; single EL2 consumer at a time.
    unsafe { core::slice::from_raw_parts_mut(mbx().add(MBX_DATA), MBX_BLOCK) }
}

fn ghost() -> Option<&'static mut Ghost> {
    // SAFETY: single core; only the EL2 monitor calls this, never re-entrant
    // (the handler never triggers another stage-2 fault on these paths —
    // monitor-stack accesses are outside guest translation).
    unsafe { (*GHOST.0.get()).as_mut() }
}

fn status_of(r: Result<(), GhostError>) -> u64 {
    match r {
        Ok(()) => ST_OK,
        Err(GhostError::Full) => ST_ENOSPC,
        Err(_) => ST_ERR,
    }
}

/// Dispatch one ghost-blk HVC. Returns the value placed in guest x0; also
/// mirrors it into meta.status for polled guests.
pub fn handle(func: u32) -> u64 {
    // A guest that never wrote the mailbox magic gets BADFUNC, not service.
    if func != F_HELLO && mbx_read_u32(MBX_MAGIC) != MBX_MAGIC_VAL {
        return set_status(ST_ERR);
    }
    let st = match func {
        F_HELLO => {
            if mbx_read_u32(MBX_VERSION) != 1 {
                mbx_write_u32(MBX_VERSION, 1);
            }
            GHOST_VERSION
        }
        F_READ => {
            let r = match ghost() {
                Some(g) => g.read(mbx_lba(), data_page()),
                None => Err(GhostError::BadConfig),
            };
            status_of(r)
        }
        F_WRITE => {
            let r = match ghost() {
                Some(g) => g.write(mbx_lba(), data_page()),
                None => Err(GhostError::BadConfig),
            };
            status_of(r)
        }
        F_FLUSH => match ghost() {
            Some(g) => status_of(g.flush()),
            None => ST_ERR,
        },
        F_DISCARD => match ghost() {
            Some(g) => status_of(g.discard(mbx_lba(), mbx_aux())),
            None => ST_ERR,
        },
        F_STATUS => ghost().map_or(ST_ERR, |g| g.stats().pages_used as u64),
        // Checkpoint/branch return their ids in guest x0 (data, like
        // F_STATUS); rollback is a pure status op. lba carries the
        // checkpoint id for rollback/branch; the checkpoint name is a
        // NUL-terminated string in the data page (max 24 bytes).
        F_CHECKPOINT => match ghost() {
            Some(g) => {
                let name = checkpoint_name();
                match g.checkpoint(name) {
                    Ok(id) => id.0,
                    Err(_) => ST_ERR,
                }
            }
            None => ST_ERR,
        },
        F_ROLLBACK => match ghost() {
            Some(g) => status_of(g.rollback(CheckpointId(mbx_lba()))),
            None => ST_ERR,
        },
        F_BRANCH => match ghost() {
            Some(g) => match g.branch(CheckpointId(mbx_lba())) {
                Ok(id) => id.0,
                Err(_) => ST_ERR,
            },
            None => ST_ERR,
        },
        _ => ST_BADFUNC,
    };
    // Data-returning funcs mirror ST_OK into meta.status for pollers.
    let mirrored = if matches!(func, F_STATUS | F_CHECKPOINT | F_BRANCH) {
        ST_OK
    } else {
        st
    };
    set_status(mirrored);
    st
}

/// Checkpoint name from the mailbox data page: bytes up to the first NUL,
/// capped at 24 (fits the layer's `name` field; longer names truncate).
fn checkpoint_name() -> &'static str {
    let page = data_page();
    let end = page[..24]
        .iter()
        .position(|&b| b == 0)
        .unwrap_or(24)
        .min(24);
    // SAFETY: the slice is mailbox RAM; bytes are guest-written and may be
    // arbitrary — str::from_utf8 is not required, layer stores String::from
    // a &str, so sanitize via from_utf8_lossy into a bounded copy is overkill:
    // use core::str::from_utf8 and fall back to a fixed tag on bad UTF-8.
    match core::str::from_utf8(&page[..end]) {
        Ok(s) if !s.is_empty() => s,
        _ => "ck",
    }
}

/// True when guest x0 selects a ghost-blk call.
#[inline]
pub fn is_ghost_x0(x0: u64) -> bool {
    (x0 >> 32) == GHOST_MAGIC
}

/// True once `init` armed the Ghost Layer (stage-2 install succeeded).
pub fn is_active() -> bool {
    // SAFETY: reads the option discriminant only — never touches Ghost
    // state, so it is safe from any context including EL1.
    unsafe { (*GHOST.0.get()).is_some() }
}

/// One mailbox round-trip from the monitor's own EL1 context (post-drop
/// prep work, docs/05 M1). Writes meta, issues `hvc #0` — the EL2 GRM
/// handler services it exactly like a guest call — and returns guest-x0.
fn hvc_call(func: u32, lba: u64, aux: u64) -> u64 {
    mbx_write_u32(MBX_MAGIC, MBX_MAGIC_VAL);
    mbx_write_u32(MBX_VERSION, 1);
    mbx_write_u64(MBX_LBA, lba);
    mbx_write_u64(MBX_AUX, aux);
    let req = (GHOST_MAGIC << 32) | u64::from(func);
    let ret: u64;
    // SAFETY: hvc #0 at EL1h traps to EL2 (VBAR_EL2 vectors); the monitor
    // services the mailbox and resumes — same path the guest probe uses.
    unsafe {
        core::arch::asm!("hvc #0", inout("x0") req => ret, options(nomem, nostack));
    }
    ret
}

/// M1 Materialized (docs/05 §3): copy `nblocks` starting at `lba0` from the
/// hidden backing into guest-visible RAM at `dst`. Each block goes through
/// the mailbox (F_READ fills the shared data page at EL2) because the
/// GhostLayer state lives in the shadow region — carved out of the EL1
/// stage-2 map — so the engine itself can only run inside the monitor.
/// `dst` must be inside the guest RAM map and NOT overlap the mailbox.
pub fn materialize(dst: u64, lba0: u64, nblocks: u64) -> Result<(), &'static str> {
    if !is_active() {
        return Err("ghost not armed");
    }
    for i in 0..nblocks {
        let st = hvc_call(F_READ, lba0 + i, 0);
        if st != ST_OK {
            return Err("materialize read");
        }
        // SAFETY: dst+i*4K is the board's guest-visible materialized window
        // (plain stage-2 RAM); the source is the reserved mailbox page.
        // Ranges are 4 KiB-aligned and non-overlapping by construction.
        unsafe {
            core::ptr::copy_nonoverlapping(
                mbx().add(MBX_DATA),
                (dst + i * MBX_BLOCK as u64) as *mut u8,
                MBX_BLOCK,
            );
        }
    }
    Ok(())
}
