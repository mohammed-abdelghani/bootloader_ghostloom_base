//! test guest (docs/02-components.md, docs/04-development.md): a tiny position-independent
//! aarch64 "kernel" that dumps the boot state it was entered with, then
//! parks. `cargo xtask qemu --stub` boots it twice — directly, and passed
//! through by the GLB stub — and requires the two dumps to match
//!. All logic is in `qemu_dump.S`; this bin only assembles it.
//!
//! Built with `boards/qemu-virt-aarch64/dump.ld` by `xtask build-stub`.

#![no_std]
#![no_main]

#[cfg(target_arch = "aarch64")]
core::arch::global_asm!(include_str!("qemu_dump.S"));

/// The guest has no Rust code — the dump and park are pure asm. A panic
/// handler is still required for the no_std bin to link; it parks fail-safe.
#[cfg(target_arch = "aarch64")]
#[panic_handler]
fn dump_panic(_info: &core::panic::PanicInfo<'_>) -> ! {
    loop {
        // SAFETY: wfe parks the core forever; execution never returns.
        unsafe {
            core::arch::asm!("wfe");
        }
    }
}
