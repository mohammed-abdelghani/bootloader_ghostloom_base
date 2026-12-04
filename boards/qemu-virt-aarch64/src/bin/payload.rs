//! GhostLoom payload binary for this board (docs/04-development.md): linked with the
//! board's linker script by `cargo xtask build --board <name>`. The entry
//! `_entry` (boot.S) calls `gl_runtime_kmain` with the DTB pointer per the
//! profile `entry` contract; the device description comes from this board
//! package's `DEVICE_DESC`.

#![no_std]
#![no_main]

use qemu_virt_aarch64_board as board;

/// Firmware entry: hand the arch-provided DTB pointer plus the embedded
/// device description to the runtime. The runtime decodes the `.glp`,
/// builds the console from the profile, and runs the boot flow.
#[unsafe(no_mangle)]
pub extern "C" fn gl_runtime_kmain(dtb: u64) -> ! {
    // SAFETY: called once from boot.S per the profile entry contract;
    // DEVICE_DESC is this package's repr(C) const built from its
    // embedded.glp + FACTS.
    unsafe { gl_runtime::gl_runtime_kmain(dtb, board::DEVICE_DESC) }
}

/// Firmware panic handler: record in the Black Box and halt safely.
#[panic_handler]
fn firmware_panic(info: &core::panic::PanicInfo<'_>) -> ! {
    gl_runtime::panic::report_and_halt(info)
}
