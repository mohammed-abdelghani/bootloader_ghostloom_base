//! G3/GRM stage-2 foundation (docs/09-security-model.md): when the payload enters at EL2h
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

/// Bring-up self-test (docs/09-security-model.md): protect one 4 KiB page and poke it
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
/// the previous behavior, style: refuse loudly, never limp silently).
// spec: docs/09-security-model.md (G3) + docs/01-architecture.md EL2
#[cfg(target_arch = "aarch64")]
pub fn install_if_el2(console: &mut dyn gl_hal::Console, regions: &[(u64, u64)]) -> bool {
    let el = crate::mmu::read_state().el;
    if el != 2 {
        return false;
    }

    // GRM monitor print path (grm.rs putc is PL011-specific): publish the
    // profile console base so EL2 fault logs reach the same UART the
    // session uses — never a hardcoded board address. A non-PL011
    // console leaves the base at 0 and monitor prints stay disabled.
    let primary = &crate::ctx().profile.console.primary;
    #[cfg(target_arch = "aarch64")]
    // SAFETY: single core at EL2 install time, before any guest runs;
    // `gl_el2_uart_base` is written once here and only read by the monitor.
    unsafe {
        crate::grm::gl_el2_uart_base = if primary.kind == "pl011" {
            primary.base
        } else {
            0
        };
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

    // Ghost-blk (docs/01-architecture.md): the shadow store is firmware-private — carve
    // it out of every mapped range so the guest cannot even translate it
    // (reserved-memory/no-map semantics, docs/01-architecture.md).
    let hole = (
        crate::ctx().facts.ghost.shadow_base,
        crate::ctx().facts.ghost.shadow_base + crate::ctx().facts.ghost.shadow_size,
    );
    let mut carved_ranges = alloc::vec::Vec::with_capacity(ranges.len() + 1);
    for r in ranges.drain(..) {
        let r_end = r.base + r.size;
        if r.base < hole.1 && r_end > hole.0 {
            if r.base < hole.0 {
                carved_ranges.push(gl_guard::stage2::MapRange {
                    base: r.base,
                    size: hole.0 - r.base,
                    attr: r.attr,
                });
            }
            if r_end > hole.1 {
                carved_ranges.push(gl_guard::stage2::MapRange {
                    base: hole.1,
                    size: r_end - hole.1,
                    attr: r.attr,
                });
            }
        } else {
            carved_ranges.push(r);
        }
    }
    ranges = carved_ranges;

    // Protected windows (docs/09-security-model.md GRM): the board's storage-MMIO ranges
    // become no-access stage-2 pages — guest touches fault to EL2 and are
    // logged by the monitor. The ghost backing store joins them: it is the
    // hidden read-only "device" (docs/01-architecture.md/M2) — guest writes are logged
    // and skipped, reads park. S2_SELFTEST adds one RO page for the
    // bring-up fault check.
    let mut prot_v: alloc::vec::Vec<gl_guard::stage2::ProtectedRange> = crate::ctx()
        .facts
        .grm_protected
        .iter()
        .map(|&(base, size)| gl_guard::stage2::ProtectedRange {
            base,
            size,
            perm: gl_guard::stage2::ProtectedPerm::NoAccess,
        })
        .collect();
    prot_v.push(gl_guard::stage2::ProtectedRange {
        base: crate::ctx().facts.ghost.backing_base,
        size: crate::ctx().facts.ghost.backing_size,
        perm: gl_guard::stage2::ProtectedPerm::NoAccess,
    });
    if S2_SELFTEST {
        prot_v.push(gl_guard::stage2::ProtectedRange {
            base: 0x4f00_0000,
            size: 0x1000,
            perm: gl_guard::stage2::ProtectedPerm::ReadOnly,
        });
    }

    // Table buffer sized for the actual protected-window count, 4 KiB
    // aligned (the walker reads whole pages). The bump allocator honors
    // layout.align; the buffer lives for the whole session (never freed).
    let layout = match core::alloc::Layout::from_size_align(
        gl_guard::stage2::tables_size(prot_v.len()),
        4096,
    ) {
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
    // SAFETY: `ptr` is a live tables_size allocation from the global
    // allocator; used only as the table image until the EL drop (which
    // never returns to this frame's caller in the normal sense — the code
    // continues at EL1 and keeps using the same memory).
    let buf = unsafe {
        core::slice::from_raw_parts_mut(ptr, gl_guard::stage2::tables_size(prot_v.len()))
    };
    // Register the GRM windows with the EL2 fault monitor BEFORE stage-2
    // goes live so the first protected access is already classified. The
    // ghost backing store is registered too: direct guest writes to the
    // "device" are blocked attempts worth logging (docs/09-security-model.md).
    let mut prot_windows = alloc::vec::Vec::new();
    prot_windows.extend_from_slice(crate::ctx().facts.grm_protected);
    prot_windows.push((
        crate::ctx().facts.ghost.backing_base,
        crate::ctx().facts.ghost.backing_size,
    ));
    crate::grm::register_protected(&prot_windows);
    let prot: &[gl_guard::stage2::ProtectedRange] = &prot_v;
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
        let rd = |off: usize| {
            u64::from_le_bytes(
                buf.get(off..off + 8)
                    .unwrap_or(&[0; 8])
                    .try_into()
                    .unwrap_or([0; 8]),
            )
        };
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

    // Arm the Ghost-blk service (docs/01-architecture.md): gl-ghost engine over the RAM
    // backing + reserved shadow region. Runs at EL2h pre-drop; the monitor
    // serves guest HVCs after handoff.
    match crate::ghost::init() {
        Ok(()) => emit(console, "G3.ghost armed\r\n"),
        Err(e) => emit_args(console, "G3.ghost init failed: ", e),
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
        // SAFETY: deliberate write into the stage-2 read-only window —
        // S2_SELFTEST exists to prove the permission fault fires.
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
            // GRM: give EL2 its own monitor stack so the fault handler's
            // register frame never collides with the live EL1 stack.
            // At EL2h `sp` IS SP_EL2 (PSTATE.SP=1) — `mov sp` writes it
            // directly (`msr sp_el2` trapped as undefined on QEMU —
            // measured: boot went silent after G3.dbg). Written AFTER
            // sp_el1 so x12 still holds the old EL2 stack for EL1.
            "ldr x13, =GL_EL2_STACK",
            "add x13, x13, #16384",
            "mov sp, x13",
            "isb",
            "eret",
            "1:",
            out("x9") _,
            out("x10") _,
            out("x11") _,
            out("x12") _,
            out("x13") _,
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
