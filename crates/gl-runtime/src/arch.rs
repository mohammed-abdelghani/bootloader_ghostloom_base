//! Arch bring-up (S1/S2): entry asm, early console bootstrap, DTB helpers.
//! Linker symbols (`__bss_start`, `__bss_end`, `__stack_top`, `__payload_*`)
//! come from the board's linker script (docs/13 §6) — never hard-coded (INV-6).

use crate::handoff::LinkerSymbols;
use core::sync::atomic::{AtomicU64, Ordering};

#[cfg(target_arch = "aarch64")]
core::arch::global_asm!(include_str!("../../../arch/aarch64/boot.S"));

// Linker-provided symbols (addresses only, never dereferenced here).
unsafe extern "C" {
    static __bss_start: u8;
    static __bss_end: u8;
    static __stack_top: u8;
    static __payload_start: u8;
    static __payload_end: u8;
}

/// Early console base, set by the payload bin before `kmain` (board package
/// reads it from its profile). 0 = no console yet.
static EARLY_CONSOLE_BASE: AtomicU64 = AtomicU64::new(0);

/// Register the early console (board package, before kmain).
pub fn set_early_console(base: u64) {
    EARLY_CONSOLE_BASE.store(base, Ordering::Release);
}

/// The registered early-console base (0 before registration) — the MMU
/// enable path sanity-checks that this MMIO address stays on a Device slot
/// (a cacheable UART mapping would stall, INV-5).
pub fn early_console_base() -> u64 {
    EARLY_CONSOLE_BASE.load(Ordering::Acquire)
}

/// The R0 console: profile-declared UART, allowlisted by the board.
/// Allocation-free on purpose: it is built BEFORE the heap is up (S2 — the
/// first allocation must not happen before `init_heap`; the old `Box<dyn …>`
/// version panicked silently there — measured on the first QEMU run, P0-17).
// spec: 08-hal §6 R0 (banner printed on the profile console)
pub enum EarlyConsole {
    Null(NullConsole),
    Pl011(gl_drivers::Pl011Uart),
}

impl gl_hal::Console for EarlyConsole {
    fn write(&mut self, bytes: &[u8]) {
        match self {
            EarlyConsole::Null(c) => c.write(bytes),
            EarlyConsole::Pl011(c) => c.write(bytes),
        }
    }
    fn read(&mut self, buf: &mut [u8]) -> usize {
        match self {
            EarlyConsole::Null(c) => c.read(buf),
            EarlyConsole::Pl011(c) => c.read(buf),
        }
    }
}

pub fn early_console() -> EarlyConsole {
    let base = EARLY_CONSOLE_BASE.load(Ordering::Acquire);
    if base == 0 {
        EarlyConsole::Null(NullConsole)
    } else {
        let allow = gl_drivers::Allowlist::single(gl_drivers::AllowedRange { base, size: 0x1000 });
        EarlyConsole::Pl011(gl_drivers::Pl011Uart::inherited(base, allow))
    }
}

/// Headless-safe console until the real one is up.
pub struct NullConsole;
impl gl_hal::Console for NullConsole {
    fn write(&mut self, _bytes: &[u8]) {}
    fn read(&mut self, _buf: &mut [u8]) -> usize {
        0
    }
}

/// Read the linker symbols once (docs/04 §2: load_addr from the script).
pub fn symbols() -> LinkerSymbols {
    // addr_of! on linker symbols: addresses only, never dereferences.
    LinkerSymbols {
        bss_start: core::ptr::addr_of!(__bss_start) as u64,
        bss_end: core::ptr::addr_of!(__bss_end) as u64,
        stack_top: core::ptr::addr_of!(__stack_top) as u64,
        payload_start: core::ptr::addr_of!(__payload_start) as u64,
        payload_end: core::ptr::addr_of!(__payload_end) as u64,
    }
}

/// Interpret `ptr` as a slice of `len` bytes (DTB blob handed over in x0).
///
/// # Safety
///
/// The previous stage guarantees the pointer per the entry contract
/// (docs/04 §2); the caller bounds the length.
pub unsafe fn slice_at(ptr: u64, len: usize) -> &'static [u8] {
    unsafe { core::slice::from_raw_parts(ptr as *const u8, len) }
}

/// R1 support: extract RAM regions from the DTB `/memory` node. Allocation-
/// free (fixed capacity): runs before the heap exists (S2 ordering — the
/// heap itself is sized FROM these regions).
// spec: 04-boot §3 (memory discovery from DTB)
pub const MAX_RAM_REGIONS: usize = 8;

pub fn ram_regions(tree: &gl_fdt::DeviceTree) -> [(u64, u64); MAX_RAM_REGIONS] {
    let mut out = [(0u64, 0u64); MAX_RAM_REGIONS];
    let mut n = 0;
    if let Some(mem) = tree.find("/memory")
        && let Some(reg) = mem.prop("reg")
    {
        let mut i = 0;
        while i + 16 <= reg.len() && n < MAX_RAM_REGIONS {
            let base = u64::from_be_bytes(<[u8; 8]>::try_from(&reg[i..i + 8]).unwrap_or([0; 8]));
            let size =
                u64::from_be_bytes(<[u8; 8]>::try_from(&reg[i + 8..i + 16]).unwrap_or([0; 8]));
            if size > 0 {
                out[n] = (base, size);
                n += 1;
            }
            i += 16;
        }
    }
    out
}
