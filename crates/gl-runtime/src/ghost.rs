//! Ghost-blk runtime service (docs/01-architecture.md, docs/09-security-model.md G3): the GRM-resident
//! half of the virtual block device. The guest issues `hvc #0` with
//! `x0 = GHOST_MAGIC<<32 | func`; this module serves the request through a
//! real [`gl_ghost::GhostLayer`] — the spec'd copy-on-write engine — over a
//! RAM-backed read-only "backing device" and a shared mailbox page.
//!
//! Transport v2 (docs/01-architecture.md): a shared ring of 32 slots + one HVC doorbell
//! (`F_PUMP`) beside the degenerate single-slot mailbox kept for probes and
//! monitor-side prep work. The guest fills slot meta + data pages, bumps
//! head, issues one `hvc`; the monitor drains tail→head inside that
//! exception and writes per-slot status/return. `F_PROMOTE` (token-gated)
//! writes the merged ghost overlay back to the backing RAM — the bring-up
//! analog of the Level-2 promote op (docs/01-architecture.md; the backing is RAM here,
//! real storage promote lands with gl-promote + a storage transport).
//!
//! Memory model (QEMU bring-up, UNVERIFIED for production):
//! - backing store: phys RAM loaded from a file by a QEMU `loader` device,
//!   hidden from the guest by the stage-2 map (NoAccess protected window).
//! - shadow store: phys region excluded from the guest stage-2 map; the
//!   gl-ghost header is encoded at its base. Page data lives in the session
//!   heap in this bring-up — the reserved region is real, warm-survive
//!   persistence is not (docs/01-architecture.md requires dram_retention).
//! - mailbox: ordinary RW RAM shared by guest and monitor.
//!
//! spec: docs/01-architecture.md (M2 mechanism), (I/O semantics), docs/09-security-model.md (G3).

use core::cell::UnsafeCell;
use gl_ghost::{CheckpointId, GhostConfig, GhostError, GhostLayer, OnFull, PageState};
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
const F_PUMP: u32 = 9; // ring doorbell: drain slots tail..head
const F_PROMOTE: u32 = 10; // checkpoint→backing write-back (token-gated)

/// Protocol version returned by F_HELLO. v2 adds the request ring + promote.
const GHOST_VERSION: u64 = 2;

/// Promote requires this aux value — the bring-up stand-in for the Level-2
/// explicit-confirm the spec puts between a guest request and a backing
/// write (docs/01-architecture.md, exception path).
const PROMOTE_TOKEN: u64 = 0x5052_4F4D; // "PROM"

// Mailbox meta page layout (base = crate::ctx.facts.ghost.mailbox):
const MBX_MAGIC: usize = 0x00; // u32 'GHMB'
const MBX_VERSION: usize = 0x04; // u32 = 1
const MBX_LBA: usize = 0x08; // u64
const MBX_STATUS: usize = 0x10; // u32 written by the monitor
const MBX_AUX: usize = 0x18; // u64 (nblocks for DISCARD)
const MBX_DATA: usize = 0x1000; // second page: one 4 KiB block
const MBX_BLOCK: usize = 4096;
const MBX_MAGIC_VAL: u32 = 0x4748_4D42; // 'GHMB'

// Request ring (docs/01-architecture.md shared ring + HVC notify). Control fields live in
// the meta page's unused tail; slots start at +0x2000 so the single-slot
// data page at +0x1000 never collides. Each slot is 8 KiB: 64 B meta then a
// 4 KiB data page at +0x1000. 32 slots → ring ends at +0x42000.
const RBX_HEAD: usize = 0x20; // u64 producer index (guest-written)
const RBX_TAIL: usize = 0x28; // u64 consumer index (monitor-written)
const RBX_NSLOTS: usize = 0x30; // u32 capacity (=32)
const RBX_LASTERR: usize = 0x38; // u32 last pump error (0 = none)
const RBX_BASE: usize = 0x2000;
const RBX_STRIDE: usize = 0x2000;
const RBX_NSLOTS_VAL: u64 = 32;

// Slot meta layout (offsets inside the 8 KiB slot).
const SLOT_FUNC: usize = 0x00; // u32
const SLOT_STATUS: usize = 0x04; // u32 written by the monitor
const SLOT_LBA: usize = 0x08; // u64
const SLOT_AUX: usize = 0x10; // u64
const SLOT_RET: usize = 0x18; // u64 data return (id/count/version)
const SLOT_DATA: usize = 0x1000; // 4 KiB payload page

/// Status codes mirrored into meta.status and returned in guest x0.
const ST_OK: u64 = 0;
const ST_ERR: u64 = 1;
const ST_ENOSPC: u64 = 2;
const ST_BADFUNC: u64 = 3;

/// Read-only backing device: a flat phys RAM region (the QEMU loader image).
/// `BlockRead` only — keeps every write path inside gl-ghost's shadow.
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
        if off + buf.len() as u64 > self.size || !buf.len().is_multiple_of(MBX_BLOCK) {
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

impl RamBacking {
    /// Direct phys write — the ONLY backing write path in the system, reached
    /// exclusively through F_PROMOTE (docs/01-architecture.md Level-2 promote analog).
    /// Deliberately not a `BlockWrite` impl: gl-hal keeps write capability
    /// out of the read trait surface, and this method is monitor-
    /// internal, never exposed through the ghost-blk ABI except promote.
    fn write_phys(&self, lba: u64, buf: &[u8]) -> Result<(), BlkError> {
        let off = lba.checked_mul(MBX_BLOCK as u64).ok_or(BlkError::BadLba)?;
        if off + buf.len() as u64 > self.size || !buf.len().is_multiple_of(MBX_BLOCK) {
            return Err(BlkError::BadLba);
        }
        // SAFETY: same phys==VA contract as read_blocks; the caller is the
        // EL2 monitor inside F_PROMOTE after the PROMOTE_TOKEN gate.
        unsafe {
            core::ptr::copy_nonoverlapping(buf.as_ptr(), (self.base + off) as *mut u8, buf.len());
        }
        Ok(())
    }
}

type Ghost = GhostLayer<RamBacking>;

/// Sync wrapper: the Ghost Layer is touched only by the EL2 monitor on the
/// single boot core, pre- and post-handoff (the payload parks after S8).
struct GhostCell(UnsafeCell<Option<Ghost>>);
// SAFETY: the Ghost Layer is touched only by the EL2 monitor on the single
// boot core (AP-7) — no concurrent access is possible.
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
        base: crate::ctx().facts.ghost.backing_base,
        size: crate::ctx().facts.ghost.backing_size,
    };
    // SAFETY: the shadow region is reserved RAM inside /memory, excluded
    // from the guest stage-2 map; only this function and the EL2 monitor
    // ever touch it. header.encode writes the first HEADER_SIZE bytes.
    let region = unsafe {
        core::slice::from_raw_parts_mut(
            crate::ctx().facts.ghost.shadow_base as *mut u8,
            crate::ctx().facts.ghost.shadow_size as usize,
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
    // Reset the request ring: RAM contents are not guaranteed zero across
    // warm boots, and a stale head would make the first pump drain garbage.
    mbx_write_u64(RBX_HEAD, 0);
    mbx_write_u64(RBX_TAIL, 0);
    mbx_write_u32(RBX_NSLOTS, RBX_NSLOTS_VAL as u32);
    mbx_write_u32(RBX_LASTERR, 0);
    Ok(())
}

/// Mailbox meta accessors — phys == VA at EL2 (MMU off). The guest wrote
/// these bytes before the HVC; reads are volatile by contract.
#[inline]
fn mbx() -> *mut u8 {
    crate::ctx().facts.ghost.mailbox as *mut u8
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

/// Execute one ghost-blk op against `data` (the 4 KiB payload page —
/// guest-filled for WRITE, monitor-filled for READ, name bytes for
/// CHECKPOINT). Returns `(status, ret)`: status is ST_* for pollers; ret is
/// the guest-x0 value (version / pages_used / checkpoint id / branch id
/// promote block count). Status funcs return ret=0.
fn exec_op(func: u32, lba: u64, aux: u64, data: &mut [u8]) -> (u64, u64) {
    match func {
        F_HELLO => (ST_OK, GHOST_VERSION),
        F_READ => {
            let r = match ghost() {
                Some(g) => g.read(lba, data),
                None => Err(GhostError::BadConfig),
            };
            (status_of(r), 0)
        }
        F_WRITE => {
            let r = match ghost() {
                Some(g) => g.write(lba, data),
                None => Err(GhostError::BadConfig),
            };
            (status_of(r), 0)
        }
        F_FLUSH => (
            match ghost() {
                Some(g) => status_of(g.flush()),
                None => ST_ERR,
            },
            0,
        ),
        F_DISCARD => (
            match ghost() {
                Some(g) => status_of(g.discard(lba, aux)),
                None => ST_ERR,
            },
            0,
        ),
        F_STATUS => (
            ST_OK,
            ghost().map_or(ST_ERR, |g| g.stats().pages_used as u64),
        ),
        // Checkpoint/branch return their ids in guest x0 (data, like
        // F_STATUS); rollback is a pure status op. lba carries the
        // checkpoint id for rollback/branch; the checkpoint name is a
        // NUL-terminated string in the data page (max 24 bytes).
        F_CHECKPOINT => match ghost() {
            Some(g) => {
                let name = checkpoint_name(data);
                match g.checkpoint(&name) {
                    Ok(id) => (ST_OK, id.0),
                    Err(_) => (ST_ERR, ST_ERR),
                }
            }
            None => (ST_ERR, ST_ERR),
        },
        F_ROLLBACK => (
            match ghost() {
                Some(g) => status_of(g.rollback(CheckpointId(lba))),
                None => ST_ERR,
            },
            0,
        ),
        F_BRANCH => match ghost() {
            Some(g) => match g.branch(CheckpointId(lba)) {
                Ok(id) => (ST_OK, id.0),
                Err(_) => (ST_ERR, ST_ERR),
            },
            None => (ST_ERR, ST_ERR),
        },
        // Promote (docs/01-architecture.md): aux must carry PROMOTE_TOKEN — the explicit-
        // confirm analog; lba = checkpoint id to promote the frozen state
        // at, or u64::MAX for the current merged view. Writes every overlay
        // entry to the backing RAM (Data→page, Zero/Discarded→zero block);
        // entries absent from the view leave backing untouched. Returns the
        // promoted block count in ret. The layer chain is NOT reset —
        // promoted shadow entries stay valid (idempotent; layer compaction
        // is future work).
        F_PROMOTE => {
            if aux != PROMOTE_TOKEN {
                return (ST_ERR, ST_ERR);
            }
            match ghost() {
                Some(g) => {
                    let upto = if lba == u64::MAX {
                        None
                    } else {
                        Some(CheckpointId(lba))
                    };
                    match g.promote_view(upto) {
                        Ok(view) => {
                            let backing = *g.backing();
                            let zeros = [0u8; MBX_BLOCK];
                            let mut n = 0u64;
                            let mut failed = false;
                            for (blba, state) in &view {
                                let page: &[u8] = match state {
                                    PageState::Data(p) => p,
                                    PageState::Zero | PageState::Discarded => &zeros,
                                };
                                if backing.write_phys(*blba, page).is_err() {
                                    failed = true;
                                    break;
                                }
                                n += 1;
                            }
                            if failed { (ST_ERR, ST_ERR) } else { (ST_OK, n) }
                        }
                        Err(_) => (ST_ERR, ST_ERR),
                    }
                }
                None => (ST_ERR, ST_ERR),
            }
        }
        _ => (ST_BADFUNC, ST_BADFUNC),
    }
}

/// Checkpoint name from a 4 KiB payload page: bytes up to the first NUL,
/// capped at 24. Invalid UTF-8 falls back to a fixed tag. Owned String —
/// the page borrow can't be 'static for ring slots.
fn checkpoint_name(page: &[u8]) -> alloc::string::String {
    let end = page[..24]
        .iter()
        .position(|&b| b == 0)
        .unwrap_or(24)
        .min(24);
    match core::str::from_utf8(&page[..end]) {
        Ok(s) if !s.is_empty() => alloc::string::String::from(s),
        _ => alloc::string::String::from("ck"),
    }
}

/// Dispatch one single-slot ghost-blk HVC (meta page + MBX_DATA page).
/// Returns the value placed in guest x0; also mirrors status into
/// meta.status for polled guests.
pub fn handle(func: u32) -> u64 {
    // A guest that never wrote the mailbox magic gets BADFUNC, not service.
    if func != F_HELLO && func != F_PUMP && mbx_read_u32(MBX_MAGIC) != MBX_MAGIC_VAL {
        return set_status(ST_ERR);
    }
    if func == F_PUMP {
        return pump_ring();
    }
    let (status, ret) = exec_op(func, mbx_lba(), mbx_aux(), data_page());
    set_status(status);
    // Data-returning funcs hand ret to guest x0; status funcs hand status.
    if matches!(
        func,
        F_STATUS | F_CHECKPOINT | F_BRANCH | F_PROMOTE | F_HELLO
    ) {
        ret
    } else {
        status
    }
}

/// Ring slot accessors. Slot index i lives at RBX_BASE + (i % NSLOTS)*STRIDE.
#[inline]
fn slot_off(i: u64) -> usize {
    RBX_BASE + ((i % RBX_NSLOTS_VAL) as usize) * RBX_STRIDE
}

#[inline]
fn slot_read_u32(i: u64, off: usize) -> u32 {
    // SAFETY: slot area is reserved guest-visible RAM inside the mailbox
    // region; offsets are constants within the 8 KiB stride.
    unsafe { (mbx().add(slot_off(i) + off) as *const u32).read_volatile() }
}
#[inline]
fn slot_read_u64(i: u64, off: usize) -> u64 {
    // SAFETY: same reservation; 8-byte aligned offsets only.
    unsafe { (mbx().add(slot_off(i) + off) as *const u64).read_volatile() }
}
#[inline]
fn slot_write_u32(i: u64, off: usize, v: u32) {
    // SAFETY: same reservation; monitor is the only writer of status/ret.
    unsafe { (mbx().add(slot_off(i) + off) as *mut u32).write_volatile(v) }
}
#[inline]
fn slot_write_u64(i: u64, off: usize, v: u64) {
    // SAFETY: same reservation.
    unsafe { (mbx().add(slot_off(i) + off) as *mut u64).write_volatile(v) }
}

/// The slot's 4 KiB payload page.
fn slot_data(i: u64) -> &'static mut [u8] {
    // SAFETY: reserved guest-visible RAM; one EL2 consumer per slot, and
    // slots are disjoint by stride.
    unsafe { core::slice::from_raw_parts_mut(mbx().add(slot_off(i) + SLOT_DATA), MBX_BLOCK) }
}

/// F_PUMP: drain ring slots tail..head inside this one exception. Each slot
/// carries func/lba/aux (payload page for WRITE/READ/CHECKPOINT-name);
/// the monitor writes slot.status + slot.ret per op. Contract: the guest
/// never lets head-tail exceed NSLOTS (it batches ≤32 ops per pump). An
/// overflow sets RBX_LASTERR and refuses the pump — the guest resets
/// head=tail=0 and retries.
fn pump_ring() -> u64 {
    let head = mbx_read_u64(RBX_HEAD);
    let tail = mbx_read_u64(RBX_TAIL);
    let pending = head.wrapping_sub(tail);
    if pending > RBX_NSLOTS_VAL {
        mbx_write_u32(RBX_LASTERR, 1);
        return set_status(ST_ERR);
    }
    mbx_write_u32(RBX_LASTERR, 0);
    for i in tail..head {
        let func = slot_read_u32(i, SLOT_FUNC);
        let lba = slot_read_u64(i, SLOT_LBA);
        let aux = slot_read_u64(i, SLOT_AUX);
        let (status, ret) = exec_op(func, lba, aux, slot_data(i));
        slot_write_u32(i, SLOT_STATUS, status as u32);
        slot_write_u64(i, SLOT_RET, ret);
    }
    mbx_write_u64(RBX_TAIL, head);
    // Ensure slot writes are visible to the guest before it reads them
    // post-eret (same-CPU ordering is architectural, but be explicit for
    // future multi-context reuse).
    core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
    set_status(ST_OK);
    ST_OK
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
/// prep work, docs/01-architecture.md). Writes meta, issues `hvc #0` — the EL2 GRM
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

/// M1 Materialized (docs/01-architecture.md): copy `nblocks` starting at `lba0` from the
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
