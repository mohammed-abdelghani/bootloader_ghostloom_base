//! MMU identity map + cache control (docs/10-design-decisions.md, docs/01-architecture.md).
//!
//! The decision docs/10-design-decisions.md proposes — identity map with D/I caches on, and a
//! clean handoff at S7 — is gated on a measurement (`cargo xtask qemu
//! --mmu-bench`). This module provides the primitives:
//!
//! - **Table builders** (pure, host-tested in `tests/mmu_tables.rs`): a
//!   single L1 table for a 4 KiB granule with `TCR_EL1.T0SZ = 32` (a 4 GiB
//!   VA window starting the walk at level 1). Every 1 GiB slot covered by a
//!   DTB RAM range maps Normal WB cacheable RWX; every other slot maps
//!   Device-nGnRE (safe for MMIO, never speculative) or stays unmapped.
//!   Nothing board-specific is hard-coded: the RAM ranges come from
//!   the DTB the previous stage handed over (docs/01-architecture.md).
//! - **Enable**: stale cache/TLB state is swept first, then M|C|I are set.
//! - **Disable (S7-style)**: D-cache cleaned set/way to PoC, I-cache
//!   invalidated, and the *exact entry SCTLR* restored — the restored-state
//!   match (`docs/01-architecture.md`: MMU off, D-cache off, I-cache per convention)
//!   that the bench asserts before and after.
//!
//! Sources for the cache-primitive encodings (verified, not assumed):
//! ARM Trusted Firmware `lib/aarch64/cache_helpers.S` — LoC at CLIDR_EL1
//! bits [26:24], Ctype for level N at bits [3N:3N-2], CSSELR value = level
//! index << 1, set shift = LineSize_field + 4, way shift = clz(Assoc_field),
//! and the DC set/way operand packs way << way_shift | set << set_shift |
//! level << 1. The no-FEAT_CCIDX field widths (Assoc [12:3], NumSets
//! [27:13]) match the Cortex-A57 CI reference CPU; re-check per board at
//! Phase 1 (marked there in the bring-up checklist).

use core::sync::atomic::AtomicU64;
#[cfg(target_arch = "aarch64")]
use core::sync::atomic::Ordering;

/// One 1 GiB L1 slot attribute (4 KiB granule, level-1 block descriptors).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotAttr {
    /// Device-nGnRE: UART/virtio and anything non-RAM. Never speculative.
    Device,
    /// Normal WB cacheable, RWX, inner-shareable: DTB-declared RAM.
    NormalWb,
}

/// L1 block descriptor *attribute* bits (VMSAv8-64): Valid(0) | Block(1)=0 |
/// AttrIdx[4:2] | AP[7:6]=0b00 (EL1 RW, no EL0) | NS(5)=1 | SH[9:8] |
/// AF(10)=1 | PXN(53)=0 | XN(54). The output-PA base (bits [47:30] for a
/// 1 GiB block) is OR-ed in by [`build_l1_table`] — a descriptor without it
/// maps the slot onto PA 0x00000000 (measured: the first bench run fetched
/// zeros through exactly that hole). XN=1 for Device slots (nothing
/// executes from MMIO); Device slots use MAIR attr 0, Normal slots attr 1.
// spec: docs/01-architecture.md (MMU/cache handoff state) + docs/10-design-decisions.md
pub fn block_descriptor(attr: SlotAttr) -> u64 {
    const VALID: u64 = 1 << 0;
    const NS_NON_SECURE: u64 = 1 << 5; // matches non-secure EL1 execution
    const SH_OS: u64 = 0b10 << 8; // Device: outer shareable
    const SH_ISH: u64 = 0b11 << 8; // Normal: inner shareable
    const AF: u64 = 1 << 10; // access flag: required, else access faults
    const XN: u64 = 1 << 54; // execute-never (Device slots only)
    match attr {
        SlotAttr::Device => VALID | NS_NON_SECURE | SH_OS | AF | XN,
        SlotAttr::NormalWb => VALID | (1 << 2) | NS_NON_SECURE | SH_ISH | AF,
    }
}

/// Build the identity L1 table from DTB RAM ranges: every 1 GiB slot
/// overlapped by a RAM range maps Normal WB onto itself (identity: the
/// output-PA base = the slot index), everything else in the reachable
/// window maps Device-nGnRE (safe for MMIO, never speculative). Only the
/// four slots the `TCR_EL1.T0SZ = 32` window can reach are written; the
/// rest stay unmapped (0 = fault on access — the safe default).
pub fn build_l1_table(ram_ranges: &[(u64, u64)]) -> [u64; 512] {
    const SLOT: u64 = 1 << 30;
    const PA_BASE_SHIFT: u64 = 30; // 1 GiB block: PA base at bits [47:30]
    const VA_WINDOW_SLOTS: usize = 4; // 4 GiB window at T0SZ=32
    let mut table = [0u64; 512];
    for (slot, entry) in table.iter_mut().enumerate().take(VA_WINDOW_SLOTS) {
        let base = (slot as u64) * SLOT;
        let is_ram = ram_ranges
            .iter()
            .any(|&(b, s)| b < base + SLOT && base < b.saturating_add(s));
        let attrs = block_descriptor(if is_ram {
            SlotAttr::NormalWb
        } else {
            SlotAttr::Device
        });
        *entry = ((slot as u64) << PA_BASE_SHIFT) | attrs;
    }
    table
}

/// MAIR_EL1: attr 0 = 0x04 (Device-nGnRE), attr 1 = 0xFF (Normal WB, R/W
/// allocate — the ubiquitous cacheable-normal encoding).
pub fn mair_value() -> u64 {
    0xFF04
}

/// TCR_EL1: T0SZ=32 (4 GiB VA window, walk starts at L1 — one 4 KiB table),
/// TG0=00 (4 KiB), SH0=11 inner shareable, IRGN0/ORGN0=01 (write-back walk),
/// T1SZ=32 with EPD1=1 (TTBR1 walks disabled: high VAs fault, we never use
/// them), IPS=000 (32-bit PA — the CI board's RAM and MMIO are all < 4 GiB).
/// The Phase-1 integration re-derives these from the profile per board.
pub fn tcr_value() -> u64 {
    32u64 // T0SZ=32
        | (32u64 << 16) // T1SZ=32
        | (0b11 << 12) // SH0: inner shareable
        | (0b01 << 10) // ORGN0: write-back
        | (0b01 << 8) // IRGN0: write-back
        | (1 << 23) // EPD1: TTBR1 walks disabled
}

/// SCTLR_EL1 bits the enable path sets: M (MMU), C (D-cache), I (I-cache).
const SCTLR_ENABLE: u64 = (1 << 0) | (1 << 2) | (1 << 12);

/// Set/way operand shifts + counts derived from a CCSIDR_EL1 read (pure, so
/// the sweep logic is pinned by host tests). Field widths are the
/// no-FEAT_CCIDX layout (Assoc [12:3], NumSets [27:13]) — see the module
/// header for the verified source and the Phase-1 per-board re-check.
/// Returns (set_shift, way_shift, sets, ways).
pub fn set_way_shifts(ccsidr: u64) -> (u64, u64, u64, u64) {
    let line_field = ccsidr & 0x7; // LineSize [2:0]
    let assoc_field = (ccsidr >> 3) & 0x3FF; // Associativity [12:3] = ways-1
    let sets_field = (ccsidr >> 13) & 0x7FFF; // NumSets [27:13] = sets-1
    let set_shift = line_field + 4;
    // The way index occupies the top log2(ways) bits: shift = clz(ways-1).
    // For ways = 1 the only way index is 0, so the shift is irrelevant.
    let way_shift = (assoc_field as u32).leading_zeros() as u64;
    (set_shift, way_shift, sets_field + 1, assoc_field + 1)
}

/// Observable processor state for the / style match (docs/02-components.md):
/// SCTLR_EL1, DAIF, and the current exception level (number only).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MmuState {
    pub sctlr: u64,
    pub daif: u64,
    pub el: u64,
}

/// The SCTLR_EL1 value found at entry, saved by [`enable`] and restored by
/// [`disable_and_clean`] — the state match is then exact by
/// construction, whatever the previous stage left in the other bits.
static ENTRY_SCTLR: AtomicU64 = AtomicU64::new(0);

/// Read SCTLR_EL1 (never runs on host builds — the bench is aarch64-only).
#[cfg(target_arch = "aarch64")]
fn read_sctlr() -> u64 {
    let v: u64;
    // SAFETY: read-only system register; no state change.
    unsafe { core::arch::asm!("mrs {}, sctlr_el1", out(reg) v) };
    v
}

/// Write SCTLR_EL1. Callers sequence DSB/ISB around it (enable/disable).
#[cfg(target_arch = "aarch64")]
fn write_sctlr(v: u64) {
    // SAFETY: the enable/disable paths are the documented SCTLR sequences;
    // the identity map makes code/data addresses translation-invariant.
    unsafe { core::arch::asm!("msr sctlr_el1, {}", in(reg) v) }
}

/// DSB SY.
#[cfg(target_arch = "aarch64")]
fn dsb_sy() {
    // SAFETY: barrier primitive; no register state change.
    unsafe { core::arch::asm!("dsb sy") }
}

/// DSB ISH.
#[cfg(target_arch = "aarch64")]
fn dsb_ish() {
    // SAFETY: barrier primitive; no register state change.
    unsafe { core::arch::asm!("dsb ish") }
}

/// ISB.
#[cfg(target_arch = "aarch64")]
fn isb() {
    // SAFETY: barrier primitive; no register state change.
    unsafe { core::arch::asm!("isb") }
}

/// IC IALLU: invalidate the whole I-cache (no clean — instructions are not
/// dirty).
#[cfg(target_arch = "aarch64")]
fn ic_iallu() {
    // SAFETY: cache-maintenance primitive; data state is untouched.
    unsafe { core::arch::asm!("ic iallu") }
}

/// TLBI VMALLE1: invalidate all stage-1 EL1 TLB entries.
#[cfg(target_arch = "aarch64")]
fn tlbi_vmalle1() {
    // SAFETY: TLB-maintenance primitive; drops stale translated entries.
    unsafe { core::arch::asm!("tlbi vmalle1") }
}

/// Select a cache level in CSSELR_EL1 (value = 0-based level index << 1,
/// InD=0 for data/unified) — an ISB is required after the write.
#[cfg(target_arch = "aarch64")]
fn csselr_select(v: u64) {
    // SAFETY: read-side register selecting which cache CCSIDR reports.
    unsafe { core::arch::asm!("msr csselr_el1, {}", in(reg) v) }
}

/// Read CLIDR_EL1 (cache level IDs: CtypeN at [3N:3N-2], LoC at [26:24]).
#[cfg(target_arch = "aarch64")]
fn clidr_read() -> u64 {
    let v: u64;
    // SAFETY: read-only system register.
    unsafe { core::arch::asm!("mrs {}, clidr_el1", out(reg) v) };
    v
}

/// Read CCSIDR_EL1 for the level selected by [`csselr_select`].
#[cfg(target_arch = "aarch64")]
fn ccsidr_read() -> u64 {
    let v: u64;
    // SAFETY: read-only system register for the selected level.
    unsafe { core::arch::asm!("mrs {}, ccsidr_el1", out(reg) v) };
    v
}

/// DC CISW: clean + invalidate one line by set/way.
#[cfg(target_arch = "aarch64")]
fn dc_cisw(op: u64) {
    // SAFETY: cache-maintenance primitive over the operand built by
    // `set_way_shifts` (verified against the ARMv8-A VMSA format).
    unsafe { core::arch::asm!("dc cisw, {}", in(reg) op) }
}

/// DC CSW: clean (to PoC) one line by set/way.
#[cfg(target_arch = "aarch64")]
fn dc_csw(op: u64) {
    // SAFETY: cache-maintenance primitive over the operand built by
    // `set_way_shifts` (verified against the ARMv8-A VMSA format).
    unsafe { core::arch::asm!("dc csw, {}", in(reg) op) }
}

/// Set/way sweep over every data-cacheable level up to LoC — the whole-cache
/// op the enable path needs (stale tags from the previous stage) and the S7
/// clean-to-PoC (docs/01-architecture.md). `clean_only` selects DC CSW (S7: dirty data
/// must reach DRAM) vs DC CISW (enable: clean + invalidate).
// spec: docs/01-architecture.md (clean to PoC) + docs/10-design-decisions.md
#[cfg(target_arch = "aarch64")]
fn sweep_set_way(clean_only: bool) {
    let clidr = clidr_read();
    let loc = (clidr >> 24) & 0x7; // LoC [26:24]: coherent through level N
    for idx0 in 0..loc {
        let ctype = (clidr >> (3 * idx0)) & 0x7;
        if ctype < 2 {
            continue; // 0b000 none, 0b001 instruction-only: nothing to sweep
        }
        csselr_select(idx0 << 1);
        isb();
        let ccsidr = ccsidr_read();
        let (set_shift, way_shift, sets, ways) = set_way_shifts(ccsidr);
        for set in 0..sets {
            for way in 0..ways {
                let op = (way << way_shift) | (set << set_shift) | (idx0 << 1);
                if clean_only {
                    dc_csw(op);
                } else {
                    dc_cisw(op);
                }
            }
        }
    }
    csselr_select(0);
    isb();
    dsb_sy();
}

/// Read the observable state (SCTLR/DAIF/EL) for the / match.
// spec: docs/02-components.md ( observable state)
#[cfg(target_arch = "aarch64")]
pub fn read_state() -> MmuState {
    let daif: u64;
    // SAFETY: read-only system register.
    unsafe { core::arch::asm!("mrs {}, daif", out(reg) daif) };
    let el_raw: u64;
    // SAFETY: read-only register; CurrentEL.EL is bits [3:2].
    unsafe { core::arch::asm!("mrs {}, currentel", out(reg) el_raw) };
    MmuState {
        sctlr: read_sctlr(),
        daif,
        el: el_raw >> 2,
    }
}

/// Host-build stub (the bench bin is aarch64-only via `required-features`;
/// this exists so the lib stays host-checkable). Never runs.
#[cfg(not(target_arch = "aarch64"))]
pub fn read_state() -> MmuState {
    MmuState {
        sctlr: 0,
        daif: 0,
        el: 0,
    }
}

/// Why [`enable`] refused to run — surfaced as `MMU-BENCH-FAIL` on the
/// console (refuse, never limp).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MmuError {
    /// No RAM ranges were provided — nothing to map cacheable.
    NoRamRanges,
    /// The console base would land in a cacheable (Normal) slot; UART writes
    /// through a cacheable mapping would stall. Refused, never attempted.
    ConsoleWouldBeCached,
    /// The executing image is not inside a Normal (RAM) slot.
    CodeNotInRam,
    /// The MMU is already on — an unexpected previous-stage state (docs/01-architecture.md
    ///  says GhostLoom never assumes it off, it *checks*).
    AlreadyEnabled,
}

/// Attribute of a built L1 entry (`None` = invalid or not a block) — the
/// enable-path sanity checks read back the table through this instead of
/// comparing whole descriptors.
pub fn entry_attr(entry: u64) -> Option<SlotAttr> {
    if entry & 1 == 0 || entry & (1 << 1) != 0 {
        return None; // invalid, or a table descriptor instead of a block
    }
    match (entry >> 2) & 0b111 {
        0 => Some(SlotAttr::Device),
        1 => Some(SlotAttr::NormalWb),
        _ => None,
    }
}

/// The identity L1 table: 4 KiB-aligned so TTBR0_EL1 can point at it.
#[repr(C, align(4096))]
struct PageTable([u64; 512]);

static mut L1_TABLE: PageTable = PageTable([0; 512]);

/// Enable the identity map + caches (docs/10-design-decisions.md proposal). Refuses (before
/// touching any state) unless: RAM ranges are known, the console stays on a
/// Device slot, the executing image sits in a Normal slot, and the MMU is
/// currently off. The entry SCTLR is saved for [`disable_and_clean`].
///
/// # Safety
///
/// Single-core pre-handoff only (AP-7); the caller must not run concurrent
/// code, and the page-table write is the only global mutated.
#[cfg(target_arch = "aarch64")]
pub unsafe fn enable(ram_ranges: &[(u64, u64)], console_base: u64) -> Result<(), MmuError> {
    if read_sctlr() & (1 << 0) != 0 {
        return Err(MmuError::AlreadyEnabled);
    }
    if ram_ranges.is_empty() {
        return Err(MmuError::NoRamRanges);
    }
    let table = build_l1_table(ram_ranges);

    // Board sanity: refuse instead of faulting halfway.
    if console_base != 0
        && entry_attr(table[(console_base >> 30) as usize]) != Some(SlotAttr::Device)
    {
        return Err(MmuError::ConsoleWouldBeCached);
    }
    let code_slot = (crate::arch::symbols().payload_start >> 30) as usize;
    if entry_attr(table[code_slot]) != Some(SlotAttr::NormalWb) {
        return Err(MmuError::CodeNotInRam);
    }

    let table_addr = core::ptr::addr_of_mut!(L1_TABLE) as u64;
    // SAFETY: single core (AP-7), pre-handoff; L1_TABLE is only written here
    // (and read by the MMU walk itself). The aligned type keeps the address
    // 4 KiB-aligned for TTBR0.
    unsafe {
        core::ptr::addr_of_mut!(L1_TABLE).write(PageTable(table));
    }

    // Program translation registers first (all reads still uncached), then
    // sweep stale cache/TLB state, then enable (ARMv8-A enable sequence).
    write_mair(mair_value());
    write_tcr(tcr_value());
    write_ttbr0(table_addr);
    isb();
    ic_iallu();
    sweep_set_way(false); // clean + invalidate: previous-stage stale tags
    tlbi_vmalle1();
    dsb_sy();
    isb();

    ENTRY_SCTLR.store(read_sctlr(), Ordering::Release);
    let s = read_sctlr() | SCTLR_ENABLE;
    write_sctlr(s);
    isb();
    dsb_ish();
    Ok(())
}

/// Host stub: never runs (the bench bin is aarch64-only).
///
/// # Safety
///
/// No-op stub on the host: no register or memory state is touched.
#[cfg(not(target_arch = "aarch64"))]
pub unsafe fn enable(_ram: &[(u64, u64)], _console: u64) -> Result<(), MmuError> {
    Err(MmuError::NoRamRanges)
}

/// MAIR_EL1 write.
#[cfg(target_arch = "aarch64")]
fn write_mair(v: u64) {
    // SAFETY: translation-register programming before MMU enable.
    unsafe { core::arch::asm!("msr mair_el1, {}", in(reg) v) }
}

/// TCR_EL1 write.
#[cfg(target_arch = "aarch64")]
fn write_tcr(v: u64) {
    // SAFETY: translation-register programming before MMU enable.
    unsafe { core::arch::asm!("msr tcr_el1, {}", in(reg) v) }
}

/// TTBR0_EL1 write (identity: the table's virtual address is its physical
/// address).
#[cfg(target_arch = "aarch64")]
fn write_ttbr0(v: u64) {
    // SAFETY: translation-register programming before MMU enable.
    unsafe { core::arch::asm!("msr ttbr0_el1, {}", in(reg) v) }
}

/// S7-style clean disable (docs/01-architecture.md): D-cache cleaned set/way to PoC,
/// I-cache invalidated, MMU/D-cache off by restoring the exact entry SCTLR
/// (I-cache per the entry convention), then TLB entries dropped. After this,
/// `read_state` must equal the state captured at entry ( match).
///
/// A no-op if [`enable`] never ran (the saved value stays 0): the caller's
/// bench treats that as a fail marker rather than silently "passing".
///
/// # Safety
///
/// Single-core pre-handoff only (AP-7), as [`enable`].
#[cfg(target_arch = "aarch64")]
pub unsafe fn disable_and_clean() {
    dsb_sy();
    sweep_set_way(true); // clean to PoC: dirty data must reach DRAM
    ic_iallu();
    dsb_sy();
    isb();
    let saved = ENTRY_SCTLR.load(Ordering::Acquire);
    if saved != 0 {
        write_sctlr(saved); // entry value: M=0, C=0, I per convention
    } else {
        // Enable was never called: just make sure M|C are off (fail-safe).
        let s = read_sctlr() & !SCTLR_ENABLE;
        write_sctlr(s);
    }
    isb();
    tlbi_vmalle1();
    dsb_sy();
    isb();
}

/// Host stub: never runs (see [`enable`]).
///
/// # Safety
///
/// No-op stub on the host: no register or memory state is touched.
#[cfg(not(target_arch = "aarch64"))]
pub unsafe fn disable_and_clean() {}
