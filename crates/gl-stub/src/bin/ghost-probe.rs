//! Ghost-blk probe guest (docs/01-architecture.md): plays the role of the ghost-blk
//! kernel module — issues HVC calls into the GRM-resident Ghost Layer and
//! verifies read-your-writes + backing fallthrough. All logic is in
//! `ghost_probe.S`; this bin only assembles it. Linked with
//! `boards/qemu-virt-aarch64/dump.ld` (same `_dump_entry` contract).

#![no_std]
#![no_main]

#[cfg(target_arch = "aarch64")]
core::arch::global_asm!(include_str!("ghost_probe.S"));

/// The guest has no Rust code — the probe and park are pure asm. A panic
/// handler is still required for the no_std bin to link; it parks fail-safe.
#[cfg(target_arch = "aarch64")]
#[panic_handler]
fn probe_panic(_info: &core::panic::PanicInfo<'_>) -> ! {
    loop {
        // SAFETY: wfe parks the core forever; execution never returns.
        unsafe {
            core::arch::asm!("wfe");
        }
    }
}
