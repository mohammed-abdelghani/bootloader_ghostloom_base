//! GRM/G3 stage-2 probe guest (docs/09-security-model.md): prints markers, exercises the
//! EL2 GRM monitor (PSCI HVC passthrough + denied MMIO store into the
//! protected vblk0 window), then parks. All logic is in `grm_probe.S`;
//! this bin only assembles it. Linked with `boards/qemu-virt-aarch64/
//! dump.ld` (same `_dump_entry`/`__dump_stack_top` contract as qemu-dump).

#![no_std]
#![no_main]

#[cfg(target_arch = "aarch64")]
core::arch::global_asm!(include_str!("grm_probe.S"));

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
