//! GhostLoom payload binary (docs/13 §6): linked with the board's linker
//! script by `cargo xtask build --board <name>`. The entry `_entry` (boot.S)
//! calls `gl_runtime_kmain` below with x0 = DTB.

#![no_std]
#![no_main]

/// Board wiring: set the early console from the board package, then enter the
/// runtime main. The board selection is a cargo feature per board (docs/13 §6).
/// Where the handover left x0 = 0 (QEMU's ELF `-kernel` path writes no DTB
/// at all — MEASURED 2026-12-01), the board's staged-DTB address is used so
/// S2 memory discovery works headless too (same wiring as the mmu-bench bin).
#[unsafe(no_mangle)]
pub extern "C" fn gl_runtime_kmain(dtb: u64) -> ! {
    #[cfg(feature = "board-qemu")]
    gl_runtime::arch::set_early_console(board_qemu::EARLY_CONSOLE_BASE);
    #[allow(unused_mut)]
    let mut dtb = dtb;
    #[cfg(feature = "board-qemu")]
    if dtb == 0 {
        dtb = board_qemu::MEASURED_DTB_ADDR;
    }

    // SAFETY: called once from boot.S per the profile entry contract.
    unsafe { gl_runtime::gl_runtime_kmain(dtb) }
}

/// Firmware panic handler (aarch64 only — host checks use std's).
#[cfg(target_arch = "aarch64")]
#[panic_handler]
fn firmware_panic(info: &core::panic::PanicInfo<'_>) -> ! {
    gl_runtime::panic::report_and_halt(info)
}
