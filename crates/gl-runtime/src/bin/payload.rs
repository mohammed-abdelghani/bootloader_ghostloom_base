//! GhostLoom payload binary (docs/13 §6): linked with the board's linker
//! script by `cargo xtask build --device <name>`. The entry `_entry`
//! (boot.S) calls `gl_runtime_kmain` with the DTB pointer per the profile
//! `entry` contract; the device description comes from the board package
//! selected by the `board-*` cargo feature.

#![no_std]
#![no_main]

#[cfg(feature = "board-qemu-virt-aarch64")]
use board_qemu as board;
#[cfg(feature = "board-qemu-riscv64-virt")]
use board_riscv64 as board;

#[cfg(not(any(
    feature = "board-qemu-virt-aarch64",
    feature = "board-qemu-riscv64-virt"
)))]
compile_error!("payload requires a device feature: board-<device-name>");

/// Firmware entry: hand the arch-provided DTB pointer plus the embedded
/// device description to the runtime. The runtime decodes the `.glp`,
/// builds the console from the profile, and runs the boot flow.
#[unsafe(no_mangle)]
pub extern "C" fn gl_runtime_kmain(dtb: u64) -> ! {
    // SAFETY: called once from boot.S per the profile entry contract;
    // DEVICE_DESC is the board package's repr(C) const built from its
    // embedded .glp + FACTS.
    unsafe { gl_runtime::gl_runtime_kmain(dtb, board::DEVICE_DESC) }
}

/// Firmware panic handler: record in the Black Box and halt safely (INV-5).
#[panic_handler]
fn firmware_panic(info: &core::panic::PanicInfo<'_>) -> ! {
    gl_runtime::panic::report_and_halt(info)
}
