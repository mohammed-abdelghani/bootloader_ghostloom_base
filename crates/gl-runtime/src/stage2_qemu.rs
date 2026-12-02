//! G3/GRM stage-2 foundation (docs/06 §4): when the payload enters at EL2h
//! (`xtask qemu --el2` → `-machine virt,virtualization=on`), build the
//! stage-2 identity map from the DTB RAM regions plus a device window for
//! the low MMIO half, enable `HCR_EL2.VM` + `RW`, and drop to EL1h. The rest
//! of the session — and the S7 guest — then runs under stage-2 translation.
//!
//! This is the Guard G3 skeleton: translation is installed and verified
//! live. Protected-range carving is supported by the builder; wiring real
//! GRM windows lands with the EL2-resident monitor design.

#[cfg(target_arch = "aarch64")]
core::arch::global_asm!(include_str!("../../../arch/aarch64/el2_vectors.S"));

/// UART base for the EL2 fault dump — QEMU virt PL011. Read only by
/// `arch/aarch64/el2_vectors.S`; real boards set their console base.
#[cfg(target_arch = "aarch64")]
#[unsafe(no_mangle)]
#[allow(non_upper_case_globals)]
pub static mut gl_el2_uart_base: u64 = 0x0900_0000;

/// Bring-up self-test (docs/06 §4): protect one 4 KiB page and poke it
/// from EL1 after the drop — the stage-2 permission fault must print
/// `G3FLT` via the EL2 vector and park. VERIFIED on QEMU
/// (esr=0x9309004f DFSC=permission-fault-L3, far=0x4f000000); set true
/// to re-run the check, false for normal boots.
const S2_SELFTEST: bool = false;

/// Install stage-2 and drop EL2→EL1 when entered at EL2h.
///
/// `regions` are the DTB `/memory` RAM regions (base, size). Returns true
/// when the EL2 path ran (entry was EL2h); false when already at EL1 or on
/// a refusal — the caller continues identically either way (fail-open to
/// the previous behavior, INV-5 style: refuse loudly, never limp silently).
// spec: 06-guard §4 (G3) + 03-arch §EL2
#[cfg(target_arch = "aarch64")]
pub fn install_if_el2(console: &mut dyn gl_hal::Console, regions: &[(u64, u64)]) -> bool {
    let el = crate::mmu::read_state().el;
    if el != 2 {
        return false;
    }

    // Identity map: RAM regions Normal; the low half below the first RAM
    // base is the QEMU virt MMIO window (PL011 0x09000000, GIC 0x08000000,
    // virtio-mmio 0x0a000000…) mapped Device-nGnRnE. Anything else stays
    // unmapped — a guest touch faults to EL2 (safe hole).
    let mut ranges = alloc::vec::Vec::new();
    for &(base, size) in regions {
        if size == 0 {
            continue;
        }
        ranges.push(gl_guard::stage2::MapRange {
            base,
            size,
            attr: gl_guard::stage2::RegionAttr::Normal,
        });
    }
    // MMIO window: everything below the lowest RAM base. QEMU virt places
    // RAM at 0x40000000; devices (PL011, GIC, virtio-mmio) live below it.
    // The device range goes LAST so real RAM regions win on overlap.
    let mmio_end = regions
        .iter()
        .filter(|&&(_, s)| s != 0)
        .map(|&(b, _)| b)
        .min()
        .unwrap_or(0x4000_0000);
    if mmio_end > 0 {
        // Device range goes LAST so real RAM regions win on overlap.
        ranges.push(gl_guard::stage2::MapRange {
            base: 0,
            size: mmio_end,
            attr: gl_guard::stage2::RegionAttr::Device,
        });
    }

    // Table buffer: 24 KiB, 4 KiB aligned (the walker reads whole pages).
    // The bump allocator honors layout.align; the buffer lives for the
    // whole session (never freed — bump semantics).
    let layout = match core::alloc::Layout::from_size_align(gl_guard::stage2::TABLES_SIZE, 4096) {
        Ok(l) => l,
        Err(_) => {
            emit(console, "G3: stage2 layout error\r\n");
            return true;
        }
    };
    // SAFETY: single core, pre-handoff (AP-7); alloc through the global
    // bump is the session's normal allocation path.
    let ptr = unsafe { alloc::alloc::alloc(layout) };
    if ptr.is_null() {
        emit(console, "G3: stage2 table alloc failed\r\n");
        return true;
    }
    // SAFETY: `ptr` is a live TABLES_SIZE allocation from the global
    // allocator; used only as the table image until the EL drop (which
    // never returns to this frame's caller in the normal sense — the code
    // continues at EL1 and keeps using the same memory).
    let buf = unsafe { core::slice::from_raw_parts_mut(ptr, gl_guard::stage2::TABLES_SIZE) };
    // Self-test window: one RO 4 KiB page inside the RAM region.
    let prot_store;
    let prot: &[gl_guard::stage2::ProtectedRange] = if S2_SELFTEST {
        prot_store = [gl_guard::stage2::ProtectedRange {
            base: 0x4f00_0000,
            size: 0x1000,
        }];
        &prot_store
    } else {
        &[]
    };
    let tables = match gl_guard::stage2::build_tables(buf, ptr as u64, &ranges, prot) {
        Ok(t) => t,
        Err(e) => {
            emit_args(console, "G3: stage2 build failed: ", e);
            return true;
        }
    };
    {
        // DEBUG: dump table bases + first descriptors for walk verification.
        use core::fmt::Write as _;
        let mut line = alloc::vec::Vec::new();
        let rd = |off: usize| u64::from_le_bytes(buf[off..off + 8].try_into().unwrap());
        let _ = core::write!(
            crate::panic::FmtWriter(&mut line),
            "G3.dbg l1={:#x} l2_1={:#x} nregions={} l1e1={:#x} l2e={:#x}\r\n",
            tables.l1,
            tables.l2[1],
            ranges.len(),
            rd(4104), // L1 table (offset 4096) entry 1
            rd((tables.l2[1] - ptr as u64) as usize),
        );
        console.write(&line);
    }

    // SAFETY: single core at EL2h, MMU off; the sequence installs stage-2
    // and returns to EL1h at the instruction after `eret`. See asm notes.
    unsafe {
        // VBAR_EL2 → dump+park handler BEFORE stage-2 goes live: any fault
        // (stage-2 permission/translation, trapped insn) must land here,
        // not in the VBAR=0 crash loop.
        unsafe extern "C" {
            fn gl_el2_vectors();
        }
        core::arch::asm!(
            "msr vbar_el2, {}",
            in(reg) gl_el2_vectors as *const () as usize
        );
        // Stage-2 leaf descriptors carry MemAttr inline — no MAIR_EL2 write.
        core::arch::asm!("msr vtcr_el2, {v}", v = in(reg) gl_guard::stage2::vtcr_el2());
        core::arch::asm!("msr vttbr_el2, {v}", v = in(reg) gl_guard::stage2::vttbr(tables.l1));
        // Drop stale stage-2 TLB entries, then enable translation.
        core::arch::asm!("tlbi vmalle1is", "dsb sy", "isb");
        core::arch::asm!("isb");
        drop_el2_to_el1_continue();
    }
    // Reached only at EL1h — the caller's code continues translated.
    emit(console, "G3: stage-2 active, dropped to EL1h\r\n");
    if S2_SELFTEST {
        // Guest write into the RO window → stage-2 permission fault →
        // EL2 vector dumps G3FLT and parks (proof the guard holds).
        unsafe { core::ptr::write_volatile(0x4f00_0000 as *mut u8, 0x41) };
    }
    true
}

/// EL2h → EL1h continuation: same register contract spirit as
/// `handoff::drop_el2_to_el1`, but ELR points at the instruction after
/// `eret` so Rust execution simply continues at EL1.
///
/// # Safety
/// Caller must be at EL2h with stage-2 registers already installed
/// (MAIR/VTCR/VTTBR) and `HCR_EL2.VM` about to be set here. Never call at
/// any other EL.
#[cfg(target_arch = "aarch64")]
unsafe fn drop_el2_to_el1_continue() {
    // SAFETY: documented above; x9–x12 are scratch (declared clobbers),
    // `sp` is read before SP_EL1 is written, `eret` lands on `1:` at EL1h.
    unsafe {
        core::arch::asm!(
            // HCR_EL2: VM=1 (stage-2 translates EL1&0), RW=1 (EL1 is
            // AArch64) — read-modify-write to preserve other bits.
            "mrs x9, hcr_el2",
            "orr x9, x9, #(1 << 0)",
            "orr x9, x9, #(1 << 31)",
            "msr hcr_el2, x9",
            // SPSR_EL2 = EL1h, DAIF masked, AArch64 execution.
            "mov x10, #0x3c5",
            "msr spsr_el2, x10",
            // ELR_EL2 = the instruction after `eret`.
            "adr x11, 1f",
            "msr elr_el2, x11",
            // EL1h uses SP_EL1 — inherit the current stack pointer.
            "mov x12, sp",
            "msr sp_el1, x12",
            "isb",
            "eret",
            "1:",
            out("x9") _,
            out("x10") _,
            out("x11") _,
            out("x12") _,
        )
    }
}

fn emit(console: &mut dyn gl_hal::Console, s: &str) {
    console.write(s.as_bytes());
}

fn emit_args(console: &mut dyn gl_hal::Console, prefix: &str, msg: &str) {
    console.write(prefix.as_bytes());
    console.write(msg.as_bytes());
    console.write(b"\r\n");
}

/// Host-check stub (never runs): report "not EL2".
#[cfg(not(target_arch = "aarch64"))]
pub fn install_if_el2(_console: &mut dyn gl_hal::Console, _regions: &[(u64, u64)]) -> bool {
    false
}
