//! GRM runtime monitor (docs/09-security-model.md G3): the EL2-resident half of the
//! stage-2 guard. `arch/aarch64/el2_vectors.S` saves the interrupted
//! context and calls [`gl_grm_fault`]; this module classifies the fault,
//! logs every blocked guest attempt (spec: «يمنع الوصول... ويرصد
//! المحاولات — كل محاولة محجوبة»), and decides the resume action.
//!
//! Policy:
//! - Guest access inside a protected window → `GRM.blk` log; a *write*
//! (data-abort WnR) is skipped (`ELR += 4`, guest survives); a read or
//! an instruction fetch parks — we never fabricate a value.
//! - HVC/SMC → PSCI passthrough: every function returns
//! `PSCI_NOT_SUPPORTED` and the guest continues (spec: «يجب أن يمرّر
//! PSCI»; -smp 1 guests make no power calls anyway).
//! - Anything else → `G3FLT` dump + park (fail-safe, docs/09-security-model.md).
//!
//! Runs at EL2h on the dedicated monitor stack; no alloc, no locks.

use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

/// Guest-accessible protected windows registered at stage-2 install
/// (IPA base, end-exclusive). Written once before HCR.VM, read by the
/// fault handler — atomics keep the access defined.
static PROT_BASE: [AtomicU64; gl_guard::stage2::MAX_PROTECTED] =
    [const { AtomicU64::new(0) }; gl_guard::stage2::MAX_PROTECTED];
static PROT_END: [AtomicU64; gl_guard::stage2::MAX_PROTECTED] =
    [const { AtomicU64::new(0) }; gl_guard::stage2::MAX_PROTECTED];
static PROT_LEN: AtomicUsize = AtomicUsize::new(0);

/// Monitor-print UART base — written once by `stage2::install_if_el2` from
/// the profile console (`console.primary`), never a board constant.
/// The GRM print path is PL011-specific; 0 = monitor prints disabled.
#[cfg(target_arch = "aarch64")]
#[unsafe(no_mangle)]
#[allow(non_upper_case_globals)]
pub static mut gl_el2_uart_base: u64 = 0;

/// Dedicated EL2 monitor stack (16 KiB): installed as SP_EL2 by
/// `stage2_qemu::drop_el2_to_el1_continue` so the fault handler's frame
/// never collides with the EL1 session stack. Lives in `.bss` inside the
/// firmware RAM region → covered by the stage-2 identity map.
#[cfg(target_arch = "aarch64")]
/// 16-byte-aligned wrapper: SP_EL2 must be 16-aligned or the exception
/// entry itself raises a stack-alignment fault.
#[repr(align(16))]
struct MonitorStack([u64; 2048]);

#[unsafe(no_mangle)]
#[used]
static mut GL_EL2_STACK: MonitorStack = MonitorStack([0; 2048]);

/// Register the protected windows before stage-2 goes live.
#[cfg(target_arch = "aarch64")]
pub fn register_protected(windows: &[(u64, u64)]) {
    let n = windows.len().min(gl_guard::stage2::MAX_PROTECTED);
    for (i, &(base, size)) in windows.iter().take(n).enumerate() {
        PROT_BASE[i].store(base, Ordering::Relaxed);
        PROT_END[i].store(base + size, Ordering::Relaxed);
    }
    PROT_LEN.store(n, Ordering::Relaxed);
}

#[cfg(not(target_arch = "aarch64"))]
pub fn register_protected(_windows: &[(u64, u64)]) {}

#[inline]
fn in_protected(ipa: u64) -> bool {
    let n = PROT_LEN.load(Ordering::Relaxed);
    (0..n).any(|i| {
        ipa >= PROT_BASE[i].load(Ordering::Relaxed) && ipa < PROT_END[i].load(Ordering::Relaxed)
    })
}

// Frame layout written by el2_vectors.S (offsets in bytes):
//  x0..x29 @ 0..232, x30 @ 240, esr @ 248, elr @ 256, far @ 264,
//  spsr @ 272, action @ 280.
const F_ESR: usize = 248 / 8;
const F_ELR: usize = 256 / 8;
const F_FAR: usize = 264 / 8;

/// Resume actions returned to the asm stub.
const ACT_RESUME: u32 = 0; // eret to ELR unchanged
const ACT_SKIP: u32 = 1; // ELR += 4 (skip the denied store / HVC)
const ACT_PARK: u32 = 2; // wfi forever

// AArch64 exception classes (ESR_EL2.EC).
const EC_INSN_ABORT_LOWER: u64 = 0x20;
const EC_DATA_ABORT_LOWER: u64 = 0x24;
const EC_HVC: u64 = 0x16;
const EC_SMC: u64 = 0x17;

const PSCI_NOT_SUPPORTED: u64 = 0xFFFF_FFFF; // -1 as a 32-bit result

/// EL2 fault entry — called from `gl_el2_common` with the saved frame.
///
/// # Safety
/// `frame` points at the asm-saved register block on the monitor stack;
/// slots F_ESR/F_ELR/F_FAR hold the exception registers. Guest x0 (slot
/// 0) may be rewritten for PSCI results before returning ACT_SKIP.
#[cfg(target_arch = "aarch64")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gl_grm_fault(frame: *mut u64) -> u32 {
    // SAFETY: `frame` is the asm-saved register block on the monitor stack
    // (see the fn's `# Safety` contract); F_* slots hold exception regs.
    unsafe {
        let esr = *frame.add(F_ESR);
        let elr = *frame.add(F_ELR);
        let far = *frame.add(F_FAR);
        let ec = esr >> 26;
        match ec {
            EC_DATA_ABORT_LOWER | EC_INSN_ABORT_LOWER => {
                if in_protected(far) {
                    // GRM: every blocked attempt is recorded (docs/09-security-model.md).
                    print_str("GRM.blk esr=");
                    print_hex(esr);
                    print_str(" elr=");
                    print_hex(elr);
                    print_str(" far=");
                    print_hex(far);
                    print_str("\r\n");
                    // Data-abort WnR (ISS bit 6): the guest was writing —
                    // deny by skipping the store; reads/fetches park.
                    let iss = esr & 0x1FF_FFFF;
                    if ec == EC_DATA_ABORT_LOWER && (iss >> 6) & 1 == 1 {
                        ACT_SKIP
                    } else {
                        ACT_PARK
                    }
                } else {
                    print_str("G3FLT esr=");
                    print_hex(esr);
                    print_str(" elr=");
                    print_hex(elr);
                    print_str(" far=");
                    print_hex(far);
                    print_str("\r\n");
                    ACT_PARK
                }
            }
            EC_HVC => {
                // Ghost-blk (docs/01-architecture.md): x0 = "GHOS"<<32 | func → the
                // mailbox service; anything else is a PSCI call.
                let x0 = *frame;
                if crate::ghost::is_ghost_x0(x0) {
                    let func = x0 as u32;
                    *frame = crate::ghost::handle(func);
                } else {
                    // PSCI passthrough: report NOT_SUPPORTED in x0's slot.
                    // RESUME, not SKIP: for HVC/SMC, ELR_EL2 already points
                    // at the instruction AFTER the call (return-address
                    // semantics, unlike data aborts where ELR = the faulting
                    // insn) — a +4 skip would eat the guest's next insn.
                    *frame = PSCI_NOT_SUPPORTED;
                }
                ACT_RESUME
            }
            EC_SMC => {
                // PSCI passthrough via SMC — same return-address rule.
                *frame = PSCI_NOT_SUPPORTED;
                ACT_RESUME
            }
            _ => ACT_PARK,
        }
    }
}

#[cfg(target_arch = "aarch64")]
unsafe fn uart_base() -> u64 {
    // SAFETY: `gl_el2_uart_base` is written once at stage-2 install
    // (single core, before guests run) and only read here at EL2.
    unsafe { gl_el2_uart_base }
}

#[cfg(target_arch = "aarch64")]
unsafe fn putc(c: u8) {
    // SAFETY: `base` is the profile console base published at install;
    // FR/DR are PL011 registers and the polling write is the standard path.
    unsafe {
        let base = uart_base();
        if base == 0 {
            return;
        }
        let fr = (base + 0x18) as *const u32;
        let dr = base as *mut u32;
        let mut spins = 0u32;
        while core::ptr::read_volatile(fr) & 0x20 != 0 && spins < 1_000_000 {
            spins += 1;
            core::arch::asm!("nop", options(nomem, nostack));
        }
        core::ptr::write_volatile(dr, c as u32);
    }
}

#[cfg(target_arch = "aarch64")]
fn print_str(s: &str) {
    for &b in s.as_bytes() {
        // SAFETY: putc only touches the allowlisted profile UART; single
        // EL2 core, no reentrancy.
        unsafe { putc(b) };
    }
}

#[cfg(target_arch = "aarch64")]
fn print_hex(v: u64) {
    for i in (0..16).rev() {
        let nib = ((v >> (i * 4)) & 0xf) as u8;
        let c = if nib < 10 {
            b'0' + nib
        } else {
            b'a' + nib - 10
        };
        // SAFETY: same as print_str — monitor UART only, single EL2 core.
        unsafe { putc(c) };
    }
}
