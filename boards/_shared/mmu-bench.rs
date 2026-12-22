// MMU measurement payload (the docs/10-design-decisions.md acceptance measurement).
//
// Runs on the QEMU CI reference board via `cargo xtask qemu --mmu-bench`
// (docs/04-development.md) and executes the three-part plan written into docs/10-design-decisions.md:
//
// 1. Post Verify over a 32 MiB section — the real gl-guard `Verifier`
// (per-block CRC32C, docs/01-architecture.md) — with the MMU off, then with the
// identity map + caches on (cold and warm passes).
// 2. First-frame render into a synthetic phone-class back buffer — the
// model's memory pattern (Surface clear/fills/glyphs, docs/02-components.md)
// — in both states.
// 3. The / state match: after `mmu::disable_and_clean` (the S7
// sequence, docs/01-architecture.md) the observable state must equal the state at
// entry — printed as `PT8-MATCH yes/no`.
//
// Decision rule (docs/10-design-decisions.md, verbatim): no ≥ 20% delta in either workload →
// Phase 1 is built *without* the MMU. The numbers below are the measured
// inputs to that rule; the bench itself asserts correctness markers only
// (`MMU-BENCH-OK`, `PT8-MATCH yes`) — performance stays an ADR decision.
//
// The back-buffer size (1080×2340) is a synthetic phone-class value, NOT a
// hardware fact (the reference phones are;).

use alloc::vec::Vec;
use core::fmt::Write as _;
use gl_drivers::GenericTimer;
use gl_guard::{Verifier, VerifyOutcome, VerifyPlan, VerifyRange};
use gl_hal::{BlkError, BlockRead, Console as _, Crc32c, Timer as _};
use gl_runtime::handoff::safe_halt;
use gl_runtime::mmu::MmuState;
use gl_runtime::{arch, heap_window, mmu};

/// docs/10-design-decisions.md (1): the 32 MiB protected section for the Post-Verify workload.
const VERIFY_BYTES: usize = 32 << 20;
/// Synthetic phone-class back buffer for docs/10-design-decisions.md (2) — not a hardware claim.
const FB_W: u32 = 1080;
const FB_H: u32 = 2340;

const BANNER: &str = "GhostLoom MMU bench (docs/10-design-decisions.md) - inherit, don't init\r\n";

/// Board wiring (mirrors `payload.rs`): install the device context (profile
/// decode → console/allowlist), then the bench main. The bench needs a RAM
/// map (it sizes the heap from the RAM regions), so where the handover left
/// x0 = 0 it falls back to the BSP's staged DTB address — the ELF `-kernel`
/// path passes x0 = 0 (profile.yaml entry notes).
#[unsafe(no_mangle)]
pub extern "C" fn gl_runtime_kmain(dtb: u64) -> ! {
    // SAFETY: DEVICE_DESC is the board package's repr(C) const built from
    // its embedded.glp + FACTS ('static const data).
    unsafe { gl_runtime::init_device(board::DEVICE_DESC) };
    #[allow(unused_mut)]
    let mut dtb = dtb;
    if dtb == 0 {
        dtb = gl_runtime::ctx().facts.staged_dtb;
    }
    // Board RAM constants as the announced fallback when no DTB is usable.
    let fallback_ram = gl_runtime::ctx()
        .profile
        .memory
        .ram
        .first()
        .map(|r| (r.base, r.size));

    // SAFETY: called once from boot.S per the profile entry contract.
    unsafe { run_bench(dtb, fallback_ram) }
}

/// Firmware panic handler (aarch64 only — host checks use std's).
#[cfg(target_arch = "aarch64")]
#[panic_handler]
fn firmware_panic(info: &core::panic::PanicInfo<'_>) -> ! {
    gl_runtime::panic::report_and_halt(info)
}

/// Fixed-capacity console-line writer (mirrors panic.rs `Fixed`): bench
/// output must never allocate — the first lines are printed BEFORE the heap
/// exists (S2 ordering: any allocation before `init_heap` panics on the
/// uninit bump — the same defect class the first QEMU run of found,
/// and this bench found again on its own first run).
struct LineBuf {
    buf: [u8; 256],
    used: usize,
}

impl core::fmt::Write for LineBuf {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let space = self.buf.len() - self.used;
        let n = s.len().min(space);
        self.buf[self.used..self.used + n].copy_from_slice(s.as_bytes());
        self.used += n;
        Ok(())
    }
}

/// One console line, allocation-free.
fn line(console: &mut arch::EarlyConsole, args: core::fmt::Arguments<'_>) {
    let mut w = LineBuf {
        buf: [0; 256],
        used: 0,
    };
    let _ = core::write!(w, "{args}\r\n");
    console.write(&w.buf[..w.used]);
}

/// Fail-safe exit: a refused or failed bench prints the FAIL marker
/// and halts — it never limps on with partially valid results.
fn bail(console: &mut arch::EarlyConsole, args: core::fmt::Arguments<'_>) -> ! {
    let mut w = LineBuf {
        buf: [0; 256],
        used: 0,
    };
    let _ = core::write!(w, "MMU-BENCH-FAIL: {args}\r\n");
    console.write(&w.buf[..w.used]);
    console.write(b"MMU-BENCH-END\r\n");
    safe_halt()
}

fn print_state(console: &mut arch::EarlyConsole, tag: &str, s: &MmuState) {
    line(
        console,
        format_args!("{tag}: sctlr={:#x} daif={:#x} el={}", s.sctlr, s.daif, s.el),
    );
}

/// Wall-clock one workload with the generic timer (T0 read-only).
fn time_us(timer: &GenericTimer, work: impl FnOnce()) -> u64 {
    let t0 = timer.now_us();
    work();
    timer.now_us().saturating_sub(t0)
}

/// Deterministic pattern fill (xorshift64*): identical bytes across runs so
/// the CRC workload is real work and the bench is reproducible.
fn xorshift_fill(buf: &mut [u8]) {
    let mut s: u64 = 0x9E37_79B9_7F4A_7C15;
    let (chunks, rem) = buf.as_chunks_mut::<8>();
    for chunk in chunks {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        *chunk = s.to_le_bytes();
    }
    for b in rem {
        *b = 0;
    }
}

/// RAM-backed pseudo-block device for the verify workload: 512-byte blocks
/// read straight out of the bench buffer (docs/01-architecture.md contract). Read-only
/// by type: no `BlockWrite` impl exists anywhere in this bin.
struct RamBlock {
    data: *mut u8,
    len: usize,
}

impl BlockRead for RamBlock {
    fn block_size(&self) -> u32 {
        512
    }
    fn num_blocks(&self) -> u64 {
        (self.len / 512) as u64
    }
    fn read_blocks(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), BlkError> {
        // BlockRead contract (docs/01-architecture.md): buf is a multiple of
        // the block size — the verifier reads in multi-block chunks.
        if buf.is_empty() || !buf.len().is_multiple_of(512) {
            return Err(BlkError::BadBuffer);
        }
        let off = lba.checked_mul(512).ok_or(BlkError::BadLba)? as usize;
        if off + buf.len() > self.len {
            return Err(BlkError::BadLba);
        }
        // SAFETY: off..off+buf.len() is inside the buffer that owns `data`
        // (the owning Vec outlives this value in the bench scope); reads only.
        unsafe {
            core::ptr::copy_nonoverlapping(self.data.add(off), buf.as_mut_ptr(), buf.len());
        }
        Ok(())
    }
}

/// First-frame render workload (model, docs/02-components.md): the exact memory
/// pattern of gl-ui's Surface — full-buffer clear (4-byte RGBA writes per
/// pixel), clipped per-pixel rect fills, frame edges, and 5×7 debug-font
/// glyph dots. gl-ui cannot be linked here (docs/04-development.md: gl-runtime must not
/// depend on gl-ui), so this mirrors its per-pixel loops for the
/// measurement; the write volume is dominated by the back-buffer clear,
/// which is precisely what docs/02-components.md says the MMU/cache decision governs.
// spec: docs/02-components.md (back buffer + the MMU dependency) + docs/10-design-decisions.md
struct Frame {
    buf: Vec<u8>,
    w: u32,
    h: u32,
}

impl Frame {
    fn new(w: u32, h: u32) -> Self {
        Self {
            buf: alloc::vec![0u8; (w as usize) * (h as usize) * 4],
            w,
            h,
        }
    }

    /// Per-pixel write with clip — gl-ui `Surface::put`'s loop.
    fn put(&mut self, x: u32, y: u32, rgba: [u8; 4]) {
        if x < self.w && y < self.h {
            let i = ((y as usize) * self.w as usize + x as usize) * 4;
            self.buf[i..i + 4].copy_from_slice(&rgba);
        }
    }

    /// Full-buffer clear — gl-ui `Surface::clear` (the dominant cost).
    fn clear(&mut self, rgba: [u8; 4]) {
        for px in self.buf.as_chunks_mut::<4>().0 {
            px.copy_from_slice(&rgba);
        }
    }

    /// Clipped rect fill — gl-ui `Surface::fill_rect`.
    fn fill_rect(&mut self, x: u32, y: u32, w: u32, h: u32, rgba: [u8; 4]) {
        for yy in y..y + h {
            for xx in x..x + w {
                self.put(xx, yy, rgba);
            }
        }
    }

    /// Frame edges — gl-ui `Surface::frame_rect` (four thin fills).
    fn frame_rect(&mut self, x: u32, y: u32, w: u32, h: u32, rgba: [u8; 4]) {
        self.fill_rect(x, y, w, 1, rgba);
        self.fill_rect(x, y + h - 1, w, 1, rgba);
        self.fill_rect(x, y, 1, h, rgba);
        self.fill_rect(x + w - 1, y, 1, h, rgba);
    }

    /// 5×7 debug-font glyph dots at text scale 2 (gl-ui `draw_text`'s
    /// per-set-bit writes) — two alternating glyph shapes.
    fn glyph_row(&mut self, x: u32, y: u32, count: u32, fg: [u8; 4]) {
        const GLYPHS: [[u8; 7]; 2] = [
            [
                0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
            ], // 'G'-ish
            [
                0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110,
            ], // 'B'-ish
        ];
        for g in 0..count {
            let shape = &GLYPHS[(g % 2) as usize];
            let gx = x + g * 12;
            for (row, bits) in shape.iter().enumerate() {
                for col in 0..5u32 {
                    if bits & (1 << (4 - col)) != 0 {
                        for s in 0..2u32 {
                            for t in 0..2u32 {
                                self.put(gx + col * 2 + s, y + (row as u32) * 2 + t, fg);
                            }
                        }
                    }
                }
            }
        }
    }
}

/// One home-screen frame (docs/02-components.md op mix: device card, badges, tiles,
/// footer — screen.rs's geometry at the synthetic resolution).
fn render_first_frame(f: &mut Frame) {
    const BG: [u8; 4] = [0x10, 0x12, 0x16, 0xFF];
    const CARD: [u8; 4] = [0x1C, 0x20, 0x27, 0xFF];
    const TILE: [u8; 4] = [0x2A, 0x30, 0x39, 0xFF];
    const INK: [u8; 4] = [0xE6, 0xE6, 0xE6, 0xFF];
    const ACCENT: [u8; 4] = [0x53, 0xB7, 0x6F, 0xFF];

    f.clear(BG);
    // device card (HEADER_H=88 at y=16, screen.rs)
    f.fill_rect(16, 16, f.w.saturating_sub(32), 72, CARD);
    f.frame_rect(16, 16, f.w.saturating_sub(32), 72, ACCENT);
    f.glyph_row(24, 24, 8, INK);
    // 4 quick tiles (2 per row, 48 px tall, 8 px gap — TILE_H/TILE_GAP)
    let tile_w = f.w.saturating_sub(32 + 8) / 2;
    for idx in 0..4u32 {
        let col = idx % 2;
        let row = idx / 2;
        let tx = 16 + col * (tile_w + 8);
        let ty = 96 + row * (48 + 8);
        f.fill_rect(tx, ty, tile_w, 48, TILE);
        f.frame_rect(tx, ty, tile_w, 48, INK);
        f.glyph_row(tx + 8, ty + 8, 6, INK);
    }
    // footer separator + text row
    f.fill_rect(
        16,
        f.h.saturating_sub(40),
        f.w.saturating_sub(32),
        2,
        ACCENT,
    );
    f.glyph_row(16, f.h.saturating_sub(32), 12, INK);
}

/// Post Verify once; the outcome must be Clean — a Tampered result across
/// the MMU toggle would mean the identity map corrupted memory (fail hard).
fn verify_once(
    console: &mut arch::EarlyConsole,
    backing: &mut RamBlock,
    plan: &VerifyPlan,
    crc: &'static dyn Crc32c,
) -> u64 {
    let timer = GenericTimer::new();
    let t0 = timer.now_us();
    let outcome = Verifier::post_verify(backing, plan, crc);
    let dt = timer.now_us().saturating_sub(t0);
    match outcome {
        Ok(VerifyOutcome::Clean) => dt,
        Ok(VerifyOutcome::Tampered {
            range,
            first_bad_lba,
        }) => bail(
            console,
            format_args!("post_verify tampered range={range} lba={first_bad_lba}"),
        ),
        Err(e) => bail(console, format_args!("post_verify: {e}")),
    }
}

/// The bench main (entry contract: x0 = DTB, docs/01-architecture.md). `fallback_ram` is
/// the board's declared RAM (Board Package constants) used only when no DTB
/// is parseable — always announced, never silent.
///
/// # Safety
///
/// Called once from `gl_runtime_kmain` (boot.S); single core, interrupts
/// masked, MMU off at entry.
unsafe fn run_bench(dtb: u64, fallback_ram: Option<(u64, u64)>) -> ! {
    let mut console = arch::early_console();
    console.write(BANNER.as_bytes());

    //  reference state BEFORE anything touches the MMU (docs/02-components.md).
    let pre = mmu::read_state();
    print_state(&mut console, "pre", &pre);

    // S2: DTB → RAM regions → heap (the same window logic as the payload).
    // The bootstrap heap + device context were installed by init_device in
    // gl_runtime_kmain; the parse allocates into it, and the real window
    // replaces it once the DTB (or the board fallback) told us where.
    let mut ram: [(u64, u64); arch::MAX_RAM_REGIONS] = [(0, 0); arch::MAX_RAM_REGIONS];
    if dtb != 0 {
        // SAFETY: the previous stage guarantees the DTB pointer (docs/01-architecture.md);
        // on the QEMU ELF path the runner places the dumped DTB at the
        // board's measured DTB address.
        match gl_fdt::DeviceTree::parse(unsafe { arch::slice_at(dtb, 1 << 20) }) {
            Ok(tree) => {
                ram = arch::ram_regions(&tree);
                let n = ram.iter().filter(|&&(b, s)| b != 0 || s != 0).count();
                line(
                    &mut console,
                    format_args!("s2: dtb={dtb:#x} ok regions={n}"),
                );
            }
            Err(e) => line(
                &mut console,
                format_args!("s2: dtb={dtb:#x} parse failed: {e}"),
            ),
        }
    } else {
        line(&mut console, format_args!("s2: dtb pointer is zero"));
    }
    // Fixed-array pass first: NO allocation before the heap exists (S2
    // ordering — the third defect of this class the bench has caught; the
    // Vec for the enable call is built after init_heap below).
    let mut n = ram.iter().filter(|&&(b, s)| b != 0 || s != 0).count();
    let mut source = "dtb";
    if n == 0 {
        match fallback_ram {
            Some((b, s)) => {
                source = "board constants (no usable DTB)";
                line(
                    &mut console,
                    format_args!("s2: falling back to board RAM {b:#x}+{s:#x}"),
                );
                ram[0] = (b, s);
                n = 1;
            }
            None => bail(
                &mut console,
                format_args!("no RAM regions from the DTB and no board fallback"),
            ),
        }
    }
    let syms = arch::symbols();
    let Some((heap_base, heap_size)) = heap_window(&ram, syms.stack_top) else {
        bail(&mut console, format_args!("no heap window above the stack"));
    };
    gl_runtime::init_heap(heap_base, heap_size);
    line(
        &mut console,
        format_args!(
            "s2: heap={heap_base:#x}+{heap_size:#x} ram_source={source} ranges={n} bytes={VERIFY_BYTES}"
        ),
    );
    // Heap is up: the MMU enable list can allocate now.
    let regions: Vec<(u64, u64)> = ram
        .iter()
        .filter(|&&(b, s)| b != 0 || s != 0)
        .copied()
        .collect();

    let timer = GenericTimer::new();

    // ---- docs/10-design-decisions.md (1): Post Verify over 32 MiB — the gl-guard Verifier.
    let mut data: Vec<u8> = alloc::vec![0u8; VERIFY_BYTES];
    xorshift_fill(&mut data);
    let mut backing = RamBlock {
        data: data.as_mut_ptr(),
        len: data.len(),
    };
    let ranges = [VerifyRange::new(0, (VERIFY_BYTES / 512) as u64)];

    // Hardware crc32cx where FEAT_CRC32 exists, slice-by-8 elsewhere (D-13).
    let crc = gl_drivers::platform_crc32c();
    #[cfg(all(target_arch = "aarch64", target_endian = "little"))]
    let crc_kind = if gl_drivers::ArmCrc32c::supported() {
        "hw"
    } else {
        "sw"
    };
    #[cfg(not(all(target_arch = "aarch64", target_endian = "little")))]
    let crc_kind = "sw";
    line(&mut console, format_args!("bench: crc32c={crc_kind}"));
    // Pre and post use the same provider, so a wrong-but-deterministic CRC
    // would still verify Clean — pin the standard check value up front.
    let probe = crc.crc32c(b"123456789");
    if probe != 0xE306_9283 {
        bail(
            &mut console,
            format_args!("crc32c check value mismatch: {probe:#010x}"),
        );
    }
    let mut plan: Option<VerifyPlan> = None;
    let pre_us = time_us(&timer, || {
        match Verifier::pre_verify(&mut backing, &ranges, crc) {
            Ok(p) => plan = Some(p),
            Err(e) => bail(&mut console, format_args!("pre_verify: {e}")),
        }
    });
    let plan = match &plan {
        Some(p) => p,
        None => bail(&mut console, format_args!("pre_verify produced no plan")),
    };
    line(
        &mut console,
        format_args!(
            "bench: verify_pre_off_us={pre_us} blocks={}",
            VERIFY_BYTES / 512
        ),
    );
    let post_off_us = verify_once(&mut console, &mut backing, plan, crc);
    line(
        &mut console,
        format_args!("bench: verify_post_off_us={post_off_us}"),
    );

    // ---- docs/10-design-decisions.md (2): first-frame render, back buffer written directly.
    line(
        &mut console,
        format_args!("bench: render_size={FB_W}x{FB_H} synthetic_phone_class"),
    );
    let mut frame = Frame::new(FB_W, FB_H);
    let r1 = time_us(&timer, || render_first_frame(&mut frame));
    let r2 = time_us(&timer, || render_first_frame(&mut frame));
    line(&mut console, format_args!("bench: render_off_1_us={r1}"));
    line(&mut console, format_args!("bench: render_off_2_us={r2}"));

    // ---- Enable the identity map + caches (docs/10-design-decisions.md proposal).
    let console_base = arch::early_console_base();
    // SAFETY: single core, pre-handoff; refusals are checked inside enable.
    if let Err(e) = unsafe { mmu::enable(&regions, console_base) } {
        bail(&mut console, format_args!("mmu enable refused: {e:?}"));
    }
    let on = mmu::read_state();
    if on.sctlr & 1 == 0 {
        bail(&mut console, format_args!("sctlr.M not set after enable"));
    }
    print_state(&mut console, "on", &on);

    let cold_us = verify_once(&mut console, &mut backing, plan, crc);
    line(
        &mut console,
        format_args!("bench: verify_post_on_cold_us={cold_us}"),
    );
    let warm_us = verify_once(&mut console, &mut backing, plan, crc);
    line(
        &mut console,
        format_args!("bench: verify_post_on_warm_us={warm_us}"),
    );

    let mut frame_on = Frame::new(FB_W, FB_H);
    let b1 = time_us(&timer, || render_first_frame(&mut frame_on));
    let b2 = time_us(&timer, || render_first_frame(&mut frame_on));
    line(&mut console, format_args!("bench: render_on_cold_us={b1}"));
    line(&mut console, format_args!("bench: render_on_warm_us={b2}"));

    // ---- S7 clean disable + / state match (docs/01-architecture.md).
    // SAFETY: single core, pre-handoff; matches the enable call above.
    unsafe { mmu::disable_and_clean() };
    let post = mmu::read_state();
    print_state(&mut console, "post", &post);
    let matched = post == pre;
    line(
        &mut console,
        format_args!("PT8-MATCH {}", if matched { "yes" } else { "no" }),
    );
    if matched {
        console.write(b"MMU-BENCH-OK\r\n");
    } else {
        console.write(b"MMU-BENCH-FAIL: entry state not restored\r\n");
    }
    console.write(b"MMU-BENCH-END\r\n");
    safe_halt()
}
