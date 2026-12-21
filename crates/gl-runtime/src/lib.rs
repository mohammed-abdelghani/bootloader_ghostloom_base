//! GhostLoom firmware runtime (docs/01-architecture.md, docs/10-design-decisions.md).
//!
//! Device-agnostic core: the boot flow, session machinery and console are
//! driven entirely by the Device Profile (`.glp`, embedded by the board
//! package) plus `BspFacts` — no board constants in this crate.
//! Arch- and machine-specific services (aarch64 stage-2/GRM/Ghost-blk,
//! guest handoff) are `cfg`-gated and read the same context, so a device
//! without those capabilities simply never runs them.
//!
//! Entry contract (docs/01-architecture.md): interrupts masked, other cores parked, DTB
//! pointer in the arch register (`entry.dtb_in_x0`), MMU/cache state not
//! assumed.

#![no_std]
#![allow(dead_code)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]
extern crate alloc;

pub mod arch;
pub mod boot;
pub mod bump;
// aarch64-only services: stage-2 translation, GRM monitor, Ghost-blk and
// the guest jump. Other architectures get graceful degradation — the boot
// flow simply parks after the link session (DeviceCaps has no EL2/ghost).
#[cfg(target_arch = "aarch64")]
pub mod ghost;
#[cfg(all(target_arch = "aarch64", feature = "guard"))]
pub mod grm;
#[cfg(any(target_arch = "aarch64", target_arch = "riscv64"))]
pub mod guest_handoff;
pub mod handoff;
pub mod link;
pub mod link_session;
pub mod mmu;
pub mod panic;
#[cfg(all(target_arch = "aarch64", feature = "guard"))]
pub mod stage2;
pub mod verify;

use bump::GlobalBump;
use core::cell::UnsafeCell;
use gl_hal::Console as _;

/// The global heap (docs/01-architecture.md). `init_heap` runs in S2 once the memory map
/// is known; allocations before it return null and callers surface the error.
///
/// The bump becomes the global allocator only in firmware builds (the
/// `firmware` feature, which every xtask firmware build passes) — the
/// previous `not(test)` gate still made it the allocator inside *integration
/// tests* (the lib compiles there without `cfg(test)`), so any test binary
/// linking gl-runtime aborted on the first allocation from the uninit bump.
/// Found by the first gl-runtime integration test ( mmu_tables).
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
/// the first MMU bench run). Pure so the payload and the bench bin
/// size their heap identically, and host tests can pin the math.
// spec: docs/01-architecture.md (memory discovery → heap placement)
pub fn heap_window(regions: &[(u64, u64)], heap_floor: u64) -> Option<(u64, u64)> {
    let &(base, size) = regions.iter().find(|&&(b, s)| b != 0 || s != 0)?;
    let heap_base = heap_floor.max(base);
    let heap_size = base.saturating_add(size).saturating_sub(heap_base);
    (heap_size > 0).then_some((heap_base, heap_size))
}

/// Bootstrap heap (S2): a static payload region backing the FIRST
/// allocations, before the real heap window is known — the device-profile
/// decode and the DTB parse itself allocate (gl-fdt builds an owned tree),
/// and both run before the memory map tells us where the real heap goes.
/// `init_heap` later replaces this region (bump semantics: fresh start, no
/// per-allocation free — allocations from the bootstrap stay valid because
/// the static is never unmapped).
pub const BOOTSTRAP_HEAP_SIZE: usize = 256 * 1024;

#[repr(align(8))]
struct BootstrapHeap([u64; BOOTSTRAP_HEAP_SIZE / 8]);

static mut BOOTSTRAP_HEAP: BootstrapHeap = BootstrapHeap([0; BOOTSTRAP_HEAP_SIZE / 8]);

/// Install the bootstrap heap (S2 entry, before any allocation — e.g.
/// before the profile decode and the DTB parse). Later `init_heap` replaces
/// it.
pub fn init_bootstrap_heap() {
    // Single core, pre-handoff (AP-7); the region is payload-static RAM and
    // only the allocator touches it after this. (Creating the raw pointer is
    // safe; the allocator's own writes are the documented bump contract.)
    let base = core::ptr::addr_of_mut!(BOOTSTRAP_HEAP) as u64;
    HEAP.init(base, BOOTSTRAP_HEAP_SIZE as u64);
}

/// In-image Black Box region (docs/02-components.md): survives warm reset only where
/// `dram_retention` holds; otherwise it is the session log until handoff.
static mut BB_REGION: [u8; 8192] = [0; 8192];

/// Sync wrapper: the Black Box is touched only pre-handoff on a single core.
struct BbCell(UnsafeCell<Option<gl_diag::BlackBox>>);
// SAFETY: BB is touched only single-core pre-handoff (AP-7) and inside the
// panic handler, which cannot race normal execution.
unsafe impl Sync for BbCell {}
static BB: BbCell = BbCell(UnsafeCell::new(None));

/// Initialize the Black Box at S1 (survival check + recover or fresh).
/// Later calls are no-ops: the boot path calls this once.
pub fn init_blackbox(session_id: [u8; 16]) {
    // SAFETY: single core, pre-handoff (AP-7); BB_REGION is payload-reserved
    // RAM and BB is only touched here and in the panic handler.
    let region = unsafe { &mut *core::ptr::addr_of_mut!(BB_REGION) };
    if let Ok(bb) = gl_diag::BlackBox::attach_or_init(region, session_id) {
        // SAFETY: single core, pre-handoff; BB is written once here before
        // any reader (panic handler) can run.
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

/// Boot banner required by bring-up degree R0 (docs/02-components.md).
pub const BANNER: &str = "GhostLoom payload up — inherit, don't init\r\n";

/// The decoded Device Profile + BSP facts for this firmware build — the
/// single source of device description the whole runtime reads (docs/10-design-decisions.md).
/// Installed once by [`gl_runtime_kmain`] after the bootstrap heap is up
/// (profile decode allocates) and before any device service runs.
pub struct DeviceCtx {
    /// Decoded `.glp` profile embedded by the board package.
    pub profile: gl_profile::Profile,
    /// BSP-declared facts with no profile schema field (staged DTB, guest
    /// cmdline fallback, ghost/GRM windows).
    pub facts: gl_hal::BspFacts,
    /// The raw `.glp` bytes — hashed for the GL-Link `DeviceInfo` identity.
    pub profile_glb: &'static [u8],
}

static mut CTX: Option<DeviceCtx> = None;

/// The device context. Panics before [`init_device`] installs it — every
/// caller runs strictly after S2 init (single core, AP-7).
pub fn ctx() -> &'static DeviceCtx {
    match try_ctx() {
        Some(c) => c,
        None => panic!("gl-runtime: device context used before init"),
    }
}

/// `None` before the context is installed (panic path, host tests).
pub fn try_ctx() -> Option<&'static DeviceCtx> {
    // SAFETY: CTX is written exactly once in gl_runtime_kmain before any
    // ctx caller exists; single core, pre-handoff (AP-7) — no concurrent
    // access is possible.
    unsafe { (*core::ptr::addr_of_mut!(CTX)).as_ref() }
}

/// Decode the board package's `#[repr(C)]` [`gl_hal::DeviceDesc`] back into
/// the Rust-side `(profile_glb, BspFacts)` pair.
///
/// # Safety
///
/// `desc` must be a [`gl_hal::DeviceDesc::new`] product (or an equivalent
/// producer): every pointer/len pair must reference valid 'static data for
/// the firmware's lifetime. `guest_cmdline` UTF-8 is verified (falls back
/// to `""`) rather than trusted blindly.
unsafe fn desc_parts(desc: gl_hal::DeviceDesc) -> (&'static [u8], gl_hal::BspFacts) {
    // SAFETY: forwarded from the caller's contract — the pointers reference
    // 'static const data owned by the board package.
    let profile_glb = unsafe { core::slice::from_raw_parts(desc.profile_ptr, desc.profile_len) };
    // SAFETY: same contract.
    let cmd_bytes =
        unsafe { core::slice::from_raw_parts(desc.guest_cmdline_ptr, desc.guest_cmdline_len) };
    let guest_cmdline = core::str::from_utf8(cmd_bytes).unwrap_or("");
    // SAFETY: same contract — grm_ptr/grm_len describe the 'static
    // `grm_protected` slice the producer pointed at.
    let grm_protected = unsafe { core::slice::from_raw_parts(desc.grm_ptr, desc.grm_len) };
    (
        profile_glb,
        gl_hal::BspFacts {
            staged_dtb: desc.staged_dtb,
            guest_cmdline,
            ghost: desc.ghost,
            grm_protected,
        },
    )
}

/// S2 device init shared by every firmware entry (payload, benches):
/// bootstrap heap → `.glp` decode → publish [`DeviceCtx`]. A decode failure
/// means a corrupted build artifact (the.glp is CRC-checked) — fail safe.
///
/// # Panics
/// On profile decode failure (no console exists yet — it is built FROM the
/// profile — so the panic is silent on the wire by design; the Black Box
/// still records it for the next boot).
///
/// # Safety
///
/// `desc` must be the board package's `DEVICE_DESC` const (see
/// [`desc_parts`]).
pub unsafe fn init_device(desc: gl_hal::DeviceDesc) {
    init_bootstrap_heap();
    // SAFETY: forwarded from the caller's contract.
    let (profile_glb, facts) = unsafe { desc_parts(desc) };
    let profile = match gl_profile::glp::decode(profile_glb) {
        Ok(p) => p,
        Err(_e) => panic!("gl-runtime: device profile decode failed"),
    };
    // SAFETY: single core, pre-handoff; CTX is written once, here, before
    // any code path can call ctx.
    unsafe {
        *core::ptr::addr_of_mut!(CTX) = Some(DeviceCtx {
            profile,
            facts,
            profile_glb,
        });
    }
}

/// The firmware entry point. Called by the arch boot assembly with the DTB
/// pointer per the profile `entry` contract; `dev` is the board package's
/// `#[repr(C)]` [`gl_hal::DeviceDesc`] selected at build time
/// (`--device <name>`).
///
/// Called once from the firmware bin's asm-called `gl_runtime_kmain` wrapper
/// (the bin is the `extern "C"` entry; this is the Rust-side body — plain
/// `fn`, deliberately NOT `extern "C"` to avoid a duplicate `gl_runtime_kmain`
/// symbol). `dev` carries raw pointer+len pairs, not Rust slices, so the FFI
/// layout is pinned by static assertions in gl-hal.
///
/// # Safety
///
/// Called exactly once from the board's asm entry before any Rust code
/// runs; `dev` must be the board package's `DEVICE_DESC` const built from
/// the embedded `.glp` blob and its matching `BspFacts` (docs/10-design-decisions.md).
pub unsafe fn gl_runtime_kmain(dtb_ptr: u64, dev: gl_hal::DeviceDesc) -> ! {
    // SAFETY: forwarded from the caller's contract — single asm-called
    // entry, `dev` is the board's DEVICE_DESC, and every fallible step
    // below either succeeds or parks via safe_halt/panic.
    unsafe {
        init_device(dev);

        // S2/R0: console first (built from the decoded profile — console
        // kind/base/allowlist are all profile data), then the Black Box.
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
        // allocates (gl-fdt's owned tree), so the bootstrap heap went up
        // FIRST and the real window replaces it once the DTB told us where.
        // ELF-style handovers pass x0 = 0: fall back to the BSP's staged
        // machine DTB (ctx facts.staged_dtb, 0 = none).
        let mut dtb_ptr = dtb_ptr;
        if dtb_ptr == 0 {
            dtb_ptr = ctx().facts.staged_dtb;
        }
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
                    // G3/GRM (docs/09-security-model.md): EL2h entry → stage-2 identity map
                    // + drop to EL1h. aarch64 + `guard` feature only; reads
                    // the ghost/GRM windows from the device context. No-op at
                    // EL1; runs before any session state so the whole boot +
                    // guest run translated.
                    #[cfg(all(target_arch = "aarch64", feature = "guard"))]
                    stage2::install_if_el2(&mut console, &regions);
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
            console.write(b"S2: no DTB pointer (entry.dtb_in_x0=false, no staged DTB)\r\n");
        }

        // S5–S7 prep: guest images sit at the profile image_addrs (loader
        // devices); run preflight + DTB prep and print the BootPlan.
        // Then the GL-Link device session (S3 on the wire): handshake,
        // SESSION_OPEN, FILE_* staging into the same image slots, console —
        // it runs even without loader images because the host uploads them.
        // Both steps are fully profile-driven (docs/10-design-decisions.md).
        let plan = boot::try_guest_boot(&mut console);
        link::run_link_session(&mut console, plan.as_ref());

        // The main session loop (S3–S7) arrives with gl-core; for now the
        // payload parks safely after the link session (docs/02-components.md).
        handoff::safe_halt()
    }
}
