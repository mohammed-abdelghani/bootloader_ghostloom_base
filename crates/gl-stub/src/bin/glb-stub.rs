//! GLB stub firmware (docs/18 §2–5, P0-17): the smallest code that runs on
//! every injected boot. asm side: `arch/aarch64/stub_tramp.S` (entry, register
//! save, cache clean, jump). Rust side: key window + placement decision +
//! kernel copy — all logic lives in the host-tested `gl_stub` lib.
//!
//! State discipline (PT-1/PT-2, INV-2): no MMU, no allocator, no driver init.
//! MMIO is read-only polling of the profile console (T0) plus DR writes for
//! the markers; the framebuffer/message path stays skipped until a
//! framebuffer exists (P0-18 bakes the bitmaps). Nothing is configured —
//! everything is inherited from the previous stage.

#![no_std]
#![no_main]

/// Action codes returned to the trampoline (`arch/aarch64/stub_tramp.S`).
#[cfg(target_arch = "aarch64")]
mod action {
    pub const PASS_THROUGH: u64 = 0;
    pub const GLB_MODE: u64 = 1;
    pub const FATAL: u64 = 2;
}

#[cfg(target_arch = "aarch64")]
core::arch::global_asm!(include_str!("../../../../arch/aarch64/stub_tramp.S"));

/// Trampoline entry (docs/20 §: [asm] stub trampoline ◄── [Rust] decisions).
/// x0 = runtime image base, x1 = config/blob start, x2 = target slot pointer.
/// Returns the action code; for `PASS_THROUGH` the target is in the slot.
///
/// # Safety
///
/// Called once from `stub_tramp.S` per the arm64 boot protocol: x0 = DTB
/// (saved by the asm), interrupts masked, other cores parked. `target_slot`
/// points to a 16-byte stack slot owned by the trampoline.
#[cfg(target_arch = "aarch64")]
#[unsafe(no_mangle)]
extern "C" fn gl_stub_decide(image_base: u64, blob_addr: u64, target_slot: *mut u64) -> u64 {
    #[cfg(feature = "board-qemu")]
    {
        qemu::decide(image_base, blob_addr, target_slot)
    }
    #[cfg(not(feature = "board-qemu"))]
    {
        // No board wiring: without a key source we cannot open GLB mode, and
        // without a validated placement we must not jump — fail safe (INV-5).
        let _ = (image_base, blob_addr, target_slot);
        action::FATAL
    }
}

/// Firmware panic handler (aarch64 only — host builds link std's). The stub
/// has no Black Box; the window logic is panic-free by construction (no
/// unwrap/expect, no unguarded slicing — workspace lints) and this is the
/// last resort: best-effort marker, then the fail-safe park (INV-5).
#[cfg(target_arch = "aarch64")]
#[panic_handler]
fn stub_panic(_info: &core::panic::PanicInfo<'_>) -> ! {
    #[cfg(feature = "board-qemu")]
    qemu::uart_write(b"GLB-STUB PANIC\r\n");
    loop {
        // SAFETY: wfe parks the core forever; execution never returns.
        unsafe {
            core::arch::asm!("wfe");
        }
    }
}

/// Board wiring for the QEMU CI reference board (docs/13 §6). The key window
/// is *simulated* here: the profile console (PL011) doubles as the key input
/// — any received byte is a simulated `vol_up` press — and the timer is the
/// architected generic counter (T0 reads only).
#[cfg(all(target_arch = "aarch64", feature = "board-qemu"))]
mod qemu {
    use gl_hal::stub::StubKeyInput;
    use gl_hal::{Keys, Timer};
    use gl_stub::StubAction;
    use gl_stub::config::StubConfig;

    /// Console range from the board profile `hw_touch_allowlist` entry for
    /// pl011 (size 0x1000) — the stub's only MMIO window (INV-3, T0/T1).
    const CONSOLE_SIZE: u64 = 0x1000;

    /// PL011 register offsets (docs/08 §3): DR at 0x00, FR at 0x18.
    const FR: u64 = 0x18;
    const FR_TXFF: u32 = 1 << 5;
    const FR_RXFE: u32 = 1 << 4;

    fn console_base() -> u64 {
        board_qemu::EARLY_CONSOLE_BASE
    }

    fn in_console_range(addr: u64) -> bool {
        let base = console_base();
        addr >= base && addr + 4 <= base.saturating_add(CONSOLE_SIZE)
    }

    /// Allowlist-guarded MMIO read (None = outside the window → treated as
    /// "no signal", the fail-open reading, PT-5).
    // spec: 08-hal §3 (T0 read) + 18-install §5 PT-5
    fn mmio_read32(addr: u64) -> Option<u32> {
        if in_console_range(addr) {
            // SAFETY: address checked against the board allowlist range; the
            // console is inherited and read-only here (INV-2/INV-3).
            Some(unsafe { (addr as *const u32).read_volatile() })
        } else {
            None
        }
    }

    /// Allowlist-guarded MMIO write — DR bytes for markers only.
    // spec: 08-hal §3 (T1 owned-peripheral write: inherited console DR)
    fn mmio_write32(addr: u64, v: u32) {
        if in_console_range(addr) {
            // SAFETY: address checked against the board allowlist range; the
            // only writes are data-register bytes (inherited UART, INV-2).
            unsafe { (addr as *mut u32).write_volatile(v) }
        }
    }

    /// Marker writer: never blocks indefinitely (TXFF is bounded by hardware
    /// drain) and never panics (PT-5).
    pub fn uart_write(bytes: &[u8]) {
        let base = console_base();
        for &b in bytes {
            loop {
                match mmio_read32(base + FR) {
                    Some(fr) if fr & FR_TXFF != 0 => core::hint::spin_loop(),
                    _ => break, // FIFO ready or no console → proceed/fail-open
                }
            }
            mmio_write32(base, u32::from(b));
        }
    }

    /// Simulated boot key: any byte received on the console is a press of
    /// the configured key (the harness writes one byte into stdin; the stub
    /// config defaults to `key = vol_up`, docs/18 §4). Read-only,
    /// non-blocking, no driver init (PT-1).
    struct UartKeys;

    impl StubKeyInput for UartKeys {
        fn poll(&mut self) -> Keys {
            let base = console_base();
            match mmio_read32(base + FR) {
                Some(fr) if fr & FR_RXFE == 0 => {
                    // consume the byte and report a vol_up press
                    let _ = mmio_read32(base);
                    Keys::VOL_UP
                }
                _ => Keys::default(),
            }
        }
    }

    /// Architected generic timer (CNTVCT_EL0 / CNTFRQ_EL0) — T0 reads, no
    /// configuration (INV-2). Bounds the window loop (PT-6).
    struct CntvctTimer;

    impl Timer for CntvctTimer {
        fn now_us(&self) -> u64 {
            let cnt: u64;
            let freq: u64;
            // SAFETY: MRS reads of architected counters; no state change.
            unsafe {
                core::arch::asm!("mrs {}, cntvct_el0", out(reg) cnt);
                core::arch::asm!("mrs {}, cntfrq_el0", out(reg) freq);
            }
            if freq == 0 {
                return 0;
            }
            // u128 intermediate: cnt × 1e6 only wraps after ~584k years.
            ((u128::from(cnt) * 1_000_000) / u128::from(freq)) as u64
        }

        fn delay_us(&self, us: u32) {
            let end = self.now_us().saturating_add(u64::from(us));
            while self.now_us() < end {
                core::hint::spin_loop();
            }
        }
    }

    /// The one decision (docs/18 §3): read the structural fields, validate
    /// placement, run the key window, then act.
    pub fn decide(image_base: u64, blob_addr: u64, target_slot: *mut u64) -> u64 {
        // Structural fields (docs/18 §2 layout): the stub's own image_size at
        // 0x10 (for the overlap check) and the baked target/size at 0x40/0x48.
        // These are our own loaded image bytes — the bootloader fetched them
        // contiguously.
        let image_size = read_u64(image_base + 0x10);
        let target = read_u64(image_base + 0x40);
        let size = read_u64(image_base + 0x48);
        // PT-4's placement rule is relative to the EMBEDDED KERNEL's own
        // Image header (its text_offset lives inside the blob we copy), not
        // the stub's header: target must be (2 MiB-aligned base) + kernel
        // text_offset (docs/04 §4.1).
        let kernel_text_offset = read_u64(blob_addr + gl_stub::layout::CONFIG_SIZE + 0x08);
        let plan =
            gl_stub::passthrough::plan(kernel_text_offset, image_base, image_size, target, size);

        // Config block at the blob start; corrupt/missing → defaults (PT-5).
        let cfg = StubConfig::decode(config_bytes(blob_addr));

        // Message path (P0-18): the baked bitmap (config msg fields, CRC
        // checked) is drawn when a board provides a framebuffer; qemu
        // -nographic provides none, so this stays skipped here — the blit
        // itself is host-tested (gl-stub::draw). Fail-open throughout (PT-5).
        draw_baked_message(&cfg, image_base, image_size, None);

        let mut keys = UartKeys;
        let timer = CntvctTimer;
        match gl_stub::decide(&mut keys, &timer, &cfg, plan) {
            StubAction::PassThrough { target: dst } => {
                let src = blob_addr + gl_stub::layout::CONFIG_SIZE;
                copy_kernel(src, dst, size);
                uart_write(b"GLB-PT\r\n");
                // SAFETY: the slot is the trampoline's 16-byte stack area.
                unsafe {
                    target_slot.write_volatile(dst);
                }
                crate::action::PASS_THROUGH
            }
            StubAction::GlbMode => {
                uart_write(b"GLB-MODE-ENTERED\r\n");
                crate::action::GLB_MODE
            }
            StubAction::FatalHalt(_) => {
                uart_write(b"GLB-STUB FATAL: placement\r\n");
                crate::action::FATAL
            }
        }
    }

    /// Draw the baked window message (bottom-centre, docs/18 §4). Every
    /// step is fail-open: no framebuffer, bad config fields, out-of-image
    /// bounds, or a failed blit simply skip the message (PT-5).
    fn draw_baked_message(
        cfg: &StubConfig,
        image_base: u64,
        image_size: u64,
        mut fb: Option<&mut dyn gl_hal::stub::StubFramebuffer>,
    ) {
        let Some(fb) = fb.as_deref_mut() else {
            return;
        };
        if !cfg.wants_message(true) {
            return;
        }
        let Some(end) = (cfg.msg_offset as u64).checked_add(cfg.msg_len as u64) else {
            return;
        };
        if end > image_size || cfg.msg_len == 0 {
            return;
        }
        // SAFETY: within our own loaded image, bounds checked above; the
        // bytes are the bootloader-fetched bitmap baked by assemble-stub.
        let data = unsafe {
            core::slice::from_raw_parts(
                (image_base + cfg.msg_offset as u64) as *const u8,
                cfg.msg_len as usize,
            )
        };
        if let Some(bm) = gl_stub::draw::Bitmap::new(cfg.msg_width, cfg.msg_height, data) {
            let info = fb.info();
            let x = info.width.saturating_sub(bm.width) / 2;
            let y = info.height.saturating_sub(bm.height).saturating_sub(24);
            let _ = bm.draw(fb, x, y);
        }
    }

    fn read_u64(addr: u64) -> u64 {
        // SAFETY: addresses inside our own loaded image (base..base+image_size),
        // mapped by the loader before entry.
        unsafe { (addr as *const u64).read() }
    }

    fn config_bytes(blob_addr: u64) -> &'static [u8] {
        // SAFETY: blob_addr is the __stub_blob_start runtime address computed
        // by stub_tramp.S; the assembler appended the 64-byte config there.
        unsafe { core::slice::from_raw_parts(blob_addr as *const u8, 64) }
    }

    /// u64-chunked copy with a byte tail (the blob length is arbitrary).
    // SAFETY: `plan()` validated [dst, dst+len) disjoint from the running
    // image and inside RAM (baked from the board profile by the assembler);
    // src is our own loaded image.
    fn copy_kernel(src: u64, dst: u64, len: u64) {
        let chunks = len / 8;
        let mut s = src as *const u64;
        let mut d = dst as *mut u64;
        for _ in 0..chunks {
            // SAFETY: within the validated disjoint ranges above.
            unsafe {
                d.write(s.read());
                s = s.add(1);
                d = d.add(1);
            }
        }
        let tail = (len % 8) as usize;
        if tail > 0 {
            let sb = (src + chunks * 8) as *const u8;
            let db = (dst + chunks * 8) as *mut u8;
            for i in 0..tail {
                // SAFETY: within the validated ranges (byte tail).
                unsafe {
                    db.add(i).write(sb.add(i).read());
                }
            }
        }
    }
}
