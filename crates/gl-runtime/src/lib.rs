//! GhostLoom firmware runtime (docs/04 S1–S2 skeleton, P0-08).
//!
//! Scope: arch entry, early console (R0 banner), DTB memory discovery (R1),
//! bump heap, panic handler (INV-5). The session machinery (S3–S7) lands with
//! gl-core/gl-guard in later phases.
//!
//! Entry contract (docs/04 §2): interrupts masked, other cores parked, DTB in
//! x0 (profile `entry.dtb_in_x0`), MMU/cache state not assumed.

#![no_std]
#![allow(dead_code)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]
extern crate alloc;

pub mod arch;
#[cfg(feature = "board-qemu")]
pub mod boot_qemu;
pub mod bump;
#[cfg(feature = "board-qemu")]
pub mod ghost_qemu;
#[cfg(feature = "board-qemu")]
pub mod grm_qemu;
pub mod handoff;
#[cfg(feature = "board-qemu")]
pub mod handoff_qemu;
#[cfg(feature = "board-qemu")]
pub mod link_qemu;
pub mod link_session;
pub mod mmu;
pub mod panic;
#[cfg(feature = "board-qemu")]
pub mod stage2_qemu;

use bump::GlobalBump;
use core::cell::UnsafeCell;
use gl_hal::Console as _;

/// The global heap (docs/03 §5). `init_heap` runs in S2 once the memory map
/// is known; allocations before it return null and callers surface the error.
///
/// The bump becomes the global allocator only in firmware builds (the
/// `firmware` feature, which every xtask firmware build passes) — the
/// previous `not(test)` gate still made it the allocator inside *integration
/// tests* (the lib compiles there without `cfg(test)`), so any test binary
/// linking gl-runtime aborted on the first allocation from the uninit bump.
/// Found by the first gl-runtime integration test (P0-13, mmu_tables).
#[cfg_attr(all(not(test), feature = "firmware"), global_allocator)]
static HEAP: GlobalBump = GlobalBump::uninit();

pub fn init_heap(base: u64, size: u64) {
    HEAP.init(base, size);
}

/// S2 heap window: the first non-empty RAM region, above the heap floor —
/// which is the linker script's `__stack_top` (the stack section lives
/// between `__payload_end` and `__stack_top`, so a floor at `payload_end`
/// would put the heap ON the live stack: a large allocation wrote straight
/// through the stack and jumped into a garbage MMIO address — measured by
/// the first MMU bench run, P0-13). Pure so the payload and the bench bin
/// size their heap identically, and host tests can pin the math.
// spec: 04-boot §3 (memory discovery → heap placement)
pub fn heap_window(regions: &[(u64, u64)], heap_floor: u64) -> Option<(u64, u64)> {
    let &(base, size) = regions.iter().find(|&&(b, s)| b != 0 || s != 0)?;
    let heap_base = heap_floor.max(base);
    let heap_size = base.saturating_add(size).saturating_sub(heap_base);
    (heap_size > 0).then_some((heap_base, heap_size))
}

/// Bootstrap heap (S2): a static payload region backing the FIRST
/// allocations, before the real heap window is known — the DTB parse itself
/// allocates (gl-fdt builds an owned tree), and the parse is what tells us
/// where the real heap goes. `init_heap` later replaces this region (bump
/// semantics: fresh start, no per-allocation free — allocations from the
/// bootstrap stay valid because the static is never unmapped).
pub const BOOTSTRAP_HEAP_SIZE: usize = 256 * 1024;

#[repr(align(8))]
struct BootstrapHeap([u64; BOOTSTRAP_HEAP_SIZE / 8]);

static mut BOOTSTRAP_HEAP: BootstrapHeap = BootstrapHeap([0; BOOTSTRAP_HEAP_SIZE / 8]);

/// Install the bootstrap heap (S2 entry, before any allocation — e.g.
/// before the DTB parse). Later `init_heap` replaces it.
pub fn init_bootstrap_heap() {
    // Single core, pre-handoff (AP-7); the region is payload-static RAM and
    // only the allocator touches it after this. (Creating the raw pointer is
    // safe; the allocator's own writes are the documented bump contract.)
    let base = core::ptr::addr_of_mut!(BOOTSTRAP_HEAP) as u64;
    HEAP.init(base, BOOTSTRAP_HEAP_SIZE as u64);
}

/// In-image Black Box region (docs/09 §2): survives warm reset only where
/// `dram_retention` holds; otherwise it is the session log until handoff.
static mut BB_REGION: [u8; 8192] = [0; 8192];

/// Sync wrapper: the Black Box is touched only pre-handoff on a single core.
struct BbCell(UnsafeCell<Option<gl_diag::BlackBox>>);
unsafe impl Sync for BbCell {}
static BB: BbCell = BbCell(UnsafeCell::new(None));

/// Initialize the Black Box at S1 (survival check + recover or fresh).
/// Later calls are no-ops: the boot path calls this once.
pub fn init_blackbox(session_id: [u8; 16]) {
    // SAFETY: single core, pre-handoff (AP-7); BB_REGION is payload-reserved
    // RAM and BB is only touched here and in the panic handler.
    let region = unsafe { &mut *core::ptr::addr_of_mut!(BB_REGION) };
    if let Ok(bb) = gl_diag::BlackBox::attach_or_init(region, session_id) {
        unsafe {
            (*BB.0.get()) = Some(bb);
        }
    }
}

/// Black Box access for the panic handler (None before init).
pub fn blackbox() -> Option<&'static mut gl_diag::BlackBox> {
    // SAFETY: single core, pre-handoff; no re-entrancy (panic handler halts).
    unsafe { (*BB.0.get()).as_mut() }
}

/// Boot banner required by bring-up degree R0 (docs/08 §6).
pub const BANNER: &str = "GhostLoom payload up (P0-08) — inherit, don't init\r\n";

/// The firmware entry point, called by boot.S with x0 = DTB pointer.
/// SAFETY: called once from boot.S per the profile `entry` contract;
/// interrupts masked; other cores parked; DTB pointer valid or zero.
/// # Safety
///
/// Called once from boot.S; see the entry contract above.
pub unsafe extern "C" fn gl_runtime_kmain(dtb_ptr: u64) -> ! {
    unsafe {
        // S2/R0: console first, then the Black Box (docs/09 §2: starts at S1).
        let mut console = arch::early_console();
        console.write(BANNER.as_bytes());
        init_blackbox([0; 16]);
        if let Some(bb) = blackbox() {
            let _ = bb.push(
                0,
                gl_diag::Stage::S1ArchEntry,
                gl_diag::LogLevel::Info,
                "S1.entry",
            );
        }

        // R1: parse the previous stage's DTB for the memory map. The parse
        // allocates (gl-fdt's owned tree), so the bootstrap heap goes up
        // FIRST and the real window replaces it once the DTB told us where.
        init_bootstrap_heap();
        if dtb_ptr != 0 {
            match gl_fdt::DeviceTree::parse(arch::slice_at(dtb_ptr, 1 << 20)) {
                Ok(tree) => {
                    let regions = arch::ram_regions(&tree);
                    let count = regions
                        .iter()
                        .filter(|&&(base, size)| base != 0 || size != 0)
                        .count();
                    // Heap FIRST (any allocation before init_heap panics — the
                    // bump is uninit until here), then the alloc-based log line.
                    // install the heap above the linker's stack top inside the
                    // first region (the stack section is NOT heap — see
                    // heap_window's doc).
                    let syms = arch::symbols();
                    if let Some((heap_base, heap_size)) = heap_window(&regions, syms.stack_top) {
                        init_heap(heap_base, heap_size);
                    }
                    // G3/GRM (docs/06 §4): EL2h entry → stage-2 identity map
                    // + drop to EL1h. No-op at EL1; runs before any session
                    // state so the whole boot + guest run translated.
                    #[cfg(feature = "board-qemu")]
                    stage2_qemu::install_if_el2(&mut console, &regions);
                    let mut line = alloc::vec::Vec::new();
                    {
                        use core::fmt::Write as _;
                        let _ = core::write!(
                            panic::FmtWriter(&mut line),
                            "S2.dtb ok, ram_regions={}\r\n",
                            count
                        );
                    }
                    console.write(&line);
                    if let Some(bb) = blackbox() {
                        let text = core::str::from_utf8(&line).unwrap_or("S2.dtb ok");
                        let _ = bb.push(
                            100,
                            gl_diag::Stage::S2EarlyInit,
                            gl_diag::LogLevel::Info,
                            text,
                        );
                    }
                }
                Err(_e) => {
                    console.write(b"S2.dtb parse failed - continuing headless\r\n");
                }
            }
        } else {
            console.write(b"S2: no DTB pointer (entry.dtb_in_x0=false?)\r\n");
        }

        // S5–S7 prep on QEMU: guest images sit at the profile image_addrs
        // (loader devices); run preflight + DTB prep and print the BootPlan.
        // Then the GL-Link device session (S3 on the wire): handshake,
        // SESSION_OPEN, FILE_* staging into the same image slots, console —
        // it runs even without loader images because the host uploads them.
        #[cfg(feature = "board-qemu")]
        {
            let plan = boot_qemu::try_guest_boot(&mut console);
            link_qemu::run_link_session(&mut console, plan.as_ref());
        }

        // The main session loop (S3–S7) arrives with gl-core; for P0-08 the
        // payload parks safely after R0 (docs/08 §6: banner printed = R0 pass).
        handoff::safe_halt()
    }
}
