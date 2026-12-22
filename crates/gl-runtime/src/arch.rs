//! Arch bring-up (S1/S2): entry asm, early console bootstrap, DTB helpers.
//! Linker symbols (`__bss_start`, `__bss_end`, `__stack_top`, `__payload_*`)
//! come from the board's linker script (docs/04-development.md) — never hard-coded.

use crate::handoff::LinkerSymbols;
use core::sync::atomic::{AtomicU64, Ordering};

#[cfg(target_arch = "aarch64")]
core::arch::global_asm!(include_str!("../../../arch/aarch64/boot.S"));
#[cfg(target_arch = "riscv64")]
core::arch::global_asm!(include_str!("../../../arch/riscv64/boot.S"));

// Linker-provided symbols (addresses only, never dereferenced here).
unsafe extern "C" {
    static __bss_start: u8;
    static __bss_end: u8;
    static __stack_top: u8;
    static __payload_start: u8;
    static __payload_end: u8;
}

/// Console base registered once the profile-driven console is built — the
/// MMU enable path sanity-checks that this MMIO address stays on a Device
/// slot (a cacheable UART mapping would stall). 0 before S2.
static EARLY_CONSOLE_BASE: AtomicU64 = AtomicU64::new(0);

/// The registered early-console base (0 before registration) — the MMU
/// enable path sanity-checks that this MMIO address stays on a Device slot
/// (a cacheable UART mapping would stall).
pub fn early_console_base() -> u64 {
    EARLY_CONSOLE_BASE.load(Ordering::Acquire)
}

/// One UART device: the two console/link parts the profile can name today
/// (docs/06-device-profile-reference.md `console.primary.type`). Both implement `Console` + `ByteLink`
/// so the same object can serve the R0 banner and the GL-Link session.
pub enum Uart {
    Pl011(gl_drivers::Pl011Uart),
    Ns16550(gl_drivers::Ns16550Uart),
}

impl gl_hal::Console for Uart {
    fn write(&mut self, bytes: &[u8]) {
        match self {
            Uart::Pl011(c) => c.write(bytes),
            Uart::Ns16550(c) => c.write(bytes),
        }
    }
    fn read(&mut self, buf: &mut [u8]) -> usize {
        match self {
            Uart::Pl011(c) => c.read(buf),
            Uart::Ns16550(c) => c.read(buf),
        }
    }
}

impl gl_hal::ByteLink for Uart {
    fn send(&mut self, bytes: &[u8]) -> Result<usize, gl_hal::LinkError> {
        match self {
            Uart::Pl011(c) => c.send(bytes),
            Uart::Ns16550(c) => c.send(bytes),
        }
    }
    fn recv(&mut self, buf: &mut [u8]) -> Result<usize, gl_hal::LinkError> {
        match self {
            Uart::Pl011(c) => c.recv(buf),
            Uart::Ns16550(c) => c.recv(buf),
        }
    }
    fn mtu(&self) -> usize {
        match self {
            Uart::Pl011(c) => c.mtu(),
            Uart::Ns16550(c) => c.mtu(),
        }
    }
}

/// The R0 console: profile-declared UART, allowlisted by the profile's
/// `hw_touch_allowlist` ( the console range itself). Allocation-light on
/// purpose: it is built right after the profile decode, before the heap.
// spec: docs/02-components.md R0 (banner printed on the profile console)
pub enum EarlyConsole {
    Null(NullConsole),
    Uart(alloc::boxed::Box<Uart>),
}

impl gl_hal::Console for EarlyConsole {
    fn write(&mut self, bytes: &[u8]) {
        match self {
            EarlyConsole::Null(c) => c.write(bytes),
            EarlyConsole::Uart(c) => c.write(bytes),
        }
    }
    fn read(&mut self, buf: &mut [u8]) -> usize {
        match self {
            EarlyConsole::Null(c) => c.read(buf),
            EarlyConsole::Uart(c) => c.read(buf),
        }
    }
}

/// MMIO allowlist for this device: every `hw_touch_allowlist` range plus
/// the console range (a profile that forgets to list its console still
/// gets a working R0 banner — the console is the device's own debug port,
/// not a peripheral the firmware "touches").
fn mmio_allowlist(profile: &gl_profile::Profile, console_base: u64) -> gl_drivers::Allowlist {
    use alloc::vec::Vec;
    let mut ranges = Vec::with_capacity(profile.hw_touch_allowlist.len() + 1);
    ranges.push(gl_drivers::AllowedRange {
        base: console_base,
        size: 0x1000,
    });
    for t in &profile.hw_touch_allowlist {
        // Dedupe the console range if the profile already lists it.
        if t.base == console_base {
            continue;
        }
        ranges.push(gl_drivers::AllowedRange {
            base: t.base,
            size: t.size,
        });
    }
    gl_drivers::Allowlist::from_ranges(&ranges)
}

/// Build the UART named by `console` (`type`/`base` from the profile).
/// `inherited` mode: no configuration,.
fn uart_for(kind: &str, base: u64, allow: gl_drivers::Allowlist) -> Option<Uart> {
    match kind {
        "pl011" => Some(Uart::Pl011(gl_drivers::Pl011Uart::inherited(base, allow))),
        "ns16550" => Some(Uart::Ns16550(gl_drivers::Ns16550Uart::inherited(
            base, allow,
        ))),
        _ => None,
    }
}

/// The profile's primary console as a `Console` (R0 banner + logs).
/// `Null` before the device context exists (panic path) or when the profile
/// names no known console — graceful degradation, never a guess.
pub fn early_console() -> EarlyConsole {
    let Some(ctx) = crate::try_ctx() else {
        return EarlyConsole::Null(NullConsole);
    };
    let dev = &ctx.profile.console.primary;
    if dev.base == 0 {
        return EarlyConsole::Null(NullConsole);
    }
    let allow = mmio_allowlist(&ctx.profile, dev.base);
    match uart_for(&dev.kind, dev.base, allow) {
        Some(u) => {
            EARLY_CONSOLE_BASE.store(dev.base, Ordering::Release);
            EarlyConsole::Uart(alloc::boxed::Box::new(u))
        }
        None => EarlyConsole::Null(NullConsole),
    }
}

/// A second UART instance for the GL-Link session (`ByteLink`), built from
/// the same profile console. `None` when the device has no usable console —
/// link-capable transports (USB/net) arrive with their own selectors.
pub fn link_uart() -> Option<Uart> {
    let ctx = crate::ctx();
    let dev = &ctx.profile.console.primary;
    if dev.base == 0 {
        return None;
    }
    uart_for(&dev.kind, dev.base, mmio_allowlist(&ctx.profile, dev.base))
}

/// Headless-safe console until the real one is up.
pub struct NullConsole;
impl gl_hal::Console for NullConsole {
    fn write(&mut self, _bytes: &[u8]) {}
    fn read(&mut self, _buf: &mut [u8]) -> usize {
        0
    }
}

/// Read the linker symbols once (docs/01-architecture.md: load_addr from the script).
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
/// (docs/01-architecture.md); the caller bounds the length.
pub unsafe fn slice_at(ptr: u64, len: usize) -> &'static [u8] {
    // SAFETY: forwarded from the caller's contract — the previous stage
    // guarantees `ptr..ptr+len` is valid readable memory for 'static.
    unsafe { core::slice::from_raw_parts(ptr as *const u8, len) }
}

/// R1 support: extract RAM regions from the DTB `/memory` node. Allocation-
/// free (fixed capacity): runs before the heap exists (S2 ordering — the
/// heap itself is sized FROM these regions).
// spec: docs/01-architecture.md (memory discovery from DTB)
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
