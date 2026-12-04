//! Handoff primitives (docs/01-architecture.md): linker symbols, safe halt, and the
//! kernel-jump plan. The cache-clean + jump sequence is validated on QEMU
//! with the stub work before being trusted on hardware.

use gl_profile::El;

/// Addresses from the board's linker script (never hard-coded).
#[derive(Debug, Clone, Copy)]
pub struct LinkerSymbols {
    pub bss_start: u64,
    pub bss_end: u64,
    pub stack_top: u64,
    pub payload_start: u64,
    pub payload_end: u64,
}

/// Fail-safe termination: mask interrupts and spin on WFE forever.
// spec: docs/09-security-model.md (panic = Black Box + safe halt) + docs/01-architecture.md
#[cfg(target_arch = "aarch64")]
pub fn safe_halt() -> ! {
    loop {
        // SAFETY: daifset + wfe is the documented safe-halt sequence; no
        // state is modified and execution never returns.
        unsafe {
            core::arch::asm!("msr daifset, #0xf", "wfe");
        }
    }
}

/// Host-check fallback (never runs): spin forever like the device path.
#[cfg(not(any(target_arch = "aarch64", target_arch = "riscv64")))]
pub fn safe_halt() -> ! {
    loop {
        core::hint::spin_loop();
    }
}

/// Fail-safe termination on RISC-V: mask M-mode interrupts and park on WFI.
#[cfg(target_arch = "riscv64")]
pub fn safe_halt() -> ! {
    loop {
        // SAFETY: csrci mstatus,MIE + wfi is the documented safe-halt
        // sequence; no state is modified and execution never returns.
        unsafe {
            core::arch::asm!("csrci mstatus, 8", "wfi");
        }
    }
}

/// What S7 must set up before jumping to the kernel (docs/01-architecture.md).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HandoffPlan {
    /// Kernel placement: 2 MiB-aligned base + text_offset (docs/01-architecture.md).
    pub kernel_addr: u64,
    pub dtb_addr: u64,
    pub initrd_start: u64,
    pub initrd_end: u64,
    /// EL the kernel is entered at (profile `handoff.el_for_guest`).
    pub enter_el: El,
}

impl HandoffPlan {
    pub fn enter_el_name(&self) -> &'static str {
        self.enter_el.as_str()
    }
}

/// Same-EL guest jump (docs/01-architecture.md): x0 = DTB, x1–x3 = 0, interrupts
/// masked, then `br` to the Image entry. Never returns.
#[cfg(target_arch = "aarch64")]
fn jump_same_el(entry: u64, dtb: u64) -> ! {
    // SAFETY: single core, pre-handoff (AP-7); the branch target and DTB
    // pointer are board/profile-placed RAM validated by gl_loader::preflight
    // + check_dtb. Register contract per docs/01-architecture.md.
    unsafe {
        core::arch::asm!(
            "msr daifset, #0xf",
            "mov x1, #0",
            "mov x2, #0",
            "mov x3, #0",
            "br {entry}",
            entry = in(reg) entry,
            in("x0") dtb,
            options(noreturn),
        )
    }
}

/// EL2 → EL1 guest jump: same register contract, but the level change goes
/// through `eret` with a fabricated SPSR_EL2 (EL1h, AArch64, DAIF masked)
/// and HCR_EL2.RW=1 so EL1 runs AArch64 (docs/01-architecture.md item 5). Never returns.
#[cfg(target_arch = "aarch64")]
fn drop_el2_to_el1(entry: u64, dtb: u64) -> ! {
    // SAFETY: single core, pre-handoff (AP-7); ELR/SPSR writes target only
    // the exception-return state consumed by `eret` — no live context is
    // preserved because the payload never returns.
    unsafe {
        core::arch::asm!(
            "msr daifset, #0xf",
            "mov x1, #0",
            "mov x2, #0",
            "mov x3, #0",
            "mov x9, #0x3c5", // SPSR: M=EL1h, DAIF masked, M[4]=0 (AArch64)
            "msr spsr_el2, x9",
            "msr elr_el2, {entry}",
            "mrs x9, hcr_el2",
            "orr x9, x9, #(1 << 31)", // HCR_EL2.RW: lower EL is AArch64
            "msr hcr_el2, x9",
            "isb",
            "eret",
            entry = in(reg) entry,
            in("x0") dtb,
            // x9 is scratch; `noreturn` forbids output operands and no
            // caller state survives the jump anyway.
            options(noreturn),
        )
    }
}

/// Jump to the guest kernel at `target` EL (docs/01-architecture.md). Supported
/// transitions: same-EL (`br`) and EL2→EL1 (`eret`); anything else is
/// refused — going UP a level is impossible without the higher EL's firmware.
///
/// Preconditions (caller's job): images placed per docs/01-architecture.md, MMU off,
/// caches coherent to PoC. On QEMU the payload path keeps MMU/D-cache/
/// I-cache off from entry (profile `entry.mmu_on_entry: disabled`), so the
/// staged bytes are already visible — no `dc cvac` sweep is needed there.
#[cfg(target_arch = "aarch64")]
pub fn jump_to_guest(entry: u64, dtb: u64, target: El) -> Result<(), &'static str> {
    let cur = crate::mmu::read_state().el;
    match (cur, target) {
        (1, El::El1) | (2, El::El2) => jump_same_el(entry, dtb),
        (2, El::El1) => drop_el2_to_el1(entry, dtb),
        _ => Err("unsupported EL transition for guest entry"),
    }
}

/// Host-check fallback (never runs): refuse every transition.
#[cfg(not(any(target_arch = "aarch64", target_arch = "riscv64")))]
pub fn jump_to_guest(_entry: u64, _dtb: u64, _target: El) -> Result<(), &'static str> {
    Err("no aarch64/riscv64 target")
}

/// RISC-V guest jump (docs/01-architecture.md, riscv64 bring-up level): MEASURED on
/// QEMU 10.0.13 — `-kernel` boots through OpenSBI, which enters the
/// payload at S-mode (a0 = hartid, a1 = FDT). The handoff is therefore a
/// same-privilege S-mode jump with the standard RISC-V boot register
/// contract: a0 = hartid (0 = BSP; multi-hart needs the real mhartid —
/// profile `entry.smp` is 1), a1 = DTB pointer, SIE masked. An M-mode
/// payload (no OpenSBI, e.g. `-bios none`) needs a different drop —
/// profile.yaml `entry.el` stays the placeholder until then.
#[cfg(target_arch = "riscv64")]
fn jump_s_mode(entry: u64, dtb: u64) -> ! {
    // SAFETY: single core, pre-handoff (AP-7); S-mode same-privilege jump,
    // no context is preserved because the payload never returns. `dtb`
    // lands directly in a1 and `entry` in t0 (neither is written by the
    // asm body), so no clobber declaration is needed under `noreturn`.
    unsafe {
        core::arch::asm!(
            "csrci sstatus, 2", // SIE = 0
            "li a0, 0",         // hartid = BSP
            "jr t0",            // t0 = entry, a1 = dtb (explicit regs)
            in("t0") entry,
            in("a1") dtb,
            options(noreturn),
        )
    }
}

/// RISC-V `jump_to_guest`: `target` is accepted for signature parity — the
/// S-mode bring-up path enters every guest at S-mode regardless.
#[cfg(target_arch = "riscv64")]
pub fn jump_to_guest(entry: u64, dtb: u64, _target: El) -> Result<(), &'static str> {
    jump_s_mode(entry, dtb)
}
