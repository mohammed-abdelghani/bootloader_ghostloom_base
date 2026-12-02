//! GhostLoom payload binary for ghost-port-proof — linked with this board's
//! linker script by `cargo xtask build --board <name>`.
#![no_std]
#![no_main]

use ghost_port_proof_board as board;

/// Firmware entry: hand the arch-provided DTB pointer plus the embedded
/// device description to the runtime.
#[unsafe(no_mangle)]
pub extern "C" fn gl_runtime_kmain(dtb: u64) -> ! {
    // SAFETY: called once from boot.S per the profile entry contract.
    unsafe { gl_runtime::gl_runtime_kmain(dtb, board::DEVICE_DESC) }
}

/// Firmware panic handler: record in the Black Box and halt safely (INV-5).
#[panic_handler]
fn firmware_panic(info: &core::panic::PanicInfo<'_>) -> ! {
    gl_runtime::panic::report_and_halt(info)
}
