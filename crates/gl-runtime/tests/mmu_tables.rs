//! Host tests for the MMU table builders (P0-13, ADR-0016 acceptance
//! measurement). The encodings are pinned bit-for-bit against the ARMv8-A
//! VMSA format and the ARM Trusted Firmware set/way recipe cited in the
//! module header (`crates/gl-runtime/src/mmu.rs`) — these are the values the
//! firmware walks, so they must not drift silently.

use gl_runtime::mmu::{
    SlotAttr, block_descriptor, build_l1_table, mair_value, set_way_shifts, tcr_value,
};

/// Device-nGnRE slot: Valid | AttrIdx=0 (no bits) | NS | SH=OS | AF | XN.
#[test]
fn device_descriptor_bits() {
    assert_eq!(
        block_descriptor(SlotAttr::Device),
        1 | (1 << 5) | (0b10 << 8) | (1 << 10) | (1 << 54)
    );
}

/// Normal WB RWX slot: Valid | AttrIdx=1 | NS | SH=IS | AF (XN=0 — code
/// executes from RAM).
#[test]
fn normal_descriptor_bits() {
    assert_eq!(
        block_descriptor(SlotAttr::NormalWb),
        (1 << 0) | (1 << 2) | (1 << 5) | (0b11 << 8) | (1 << 10)
    );
}

/// Expected full L1 entry: the output-PA base (bits [47:30] — the IDENTITY
/// mapping means the PA base equals the slot index) OR the attribute bits.
/// The PA field is what the first bench run got wrong (a descriptor without
/// it maps the slot onto PA 0x00000000 — the CPU fetched zeros).
fn expect(slot: usize, attr: SlotAttr) -> u64 {
    ((slot as u64) << 30) | block_descriptor(attr)
}

/// QEMU virt layout (P0-09 MEASURED): RAM at 0x40000000 (1 GiB) → slot 1 is
/// Normal; the PL011 console at 0x09000000 lands in slot 0 → Device; the
/// reachable window is exactly 4 slots (T0SZ=32) — non-RAM reachable slots
/// map Device, and slots beyond the window stay unmapped (fault on access,
/// the safe default).
#[test]
fn l1_layout_qemu_virt() {
    let ram = [(0x4000_0000, 0x4000_0000)];
    let table = build_l1_table(&ram);
    assert_eq!(table[0], expect(0, SlotAttr::Device));
    assert_eq!(table[1], expect(1, SlotAttr::NormalWb));
    assert_eq!(table[2], expect(2, SlotAttr::Device));
    assert_eq!(table[3], expect(3, SlotAttr::Device));
    assert_eq!(table[4], 0, "beyond the 4 GiB window: unmapped");
    assert_eq!(table[511], 0);
    // The console and the image must land in the slots the enable-path
    // sanity checks expect (INV-5: refuse, never fault halfway).
    assert_eq!(
        table[(0x0900_0000 >> 30) as usize],
        expect(0, SlotAttr::Device)
    );
    assert_eq!(
        table[(0x4008_0000 >> 30) as usize],
        expect(1, SlotAttr::NormalWb)
    );
}

/// Identity semantics: an L1 block's output-PA base must equal its own slot
/// index, so VA = PA for every address inside a mapped slot.
#[test]
fn identity_output_pa_base() {
    let table = build_l1_table(&[(0x4000_0000, 0x4000_0000)]);
    for (slot, entry) in table.iter().enumerate().take(4) {
        // Output-PA base lives in bits [47:30] for a 1 GiB block.
        let pa_slot = (entry >> 30) & 0x3_FFFF;
        assert_eq!(pa_slot, slot as u64, "slot {slot} maps onto itself");
    }
}

/// Slot coverage boundaries: a range covering 1.5 slots marks every slot it
/// touches Normal, and a range ending exactly on a slot boundary does not
/// leak into the next one.
#[test]
fn l1_layout_spanning_range() {
    // 3 GiB from 0x0: slots 0–1 fully covered, slot 2 half-covered.
    let ram = [(0x0000_0000, 0xC000_0000)];
    let table = build_l1_table(&ram);
    for (slot, entry) in table.iter().take(3).enumerate() {
        assert_eq!(*entry, expect(slot, SlotAttr::NormalWb));
    }
    assert_eq!(table[3], expect(3, SlotAttr::Device));
    // 2 GiB from 0x0 ends exactly at the slot-2 boundary: no leak.
    let ram2 = [(0x0000_0000, 0x8000_0000)];
    let table2 = build_l1_table(&ram2);
    assert_eq!(table2[0], expect(0, SlotAttr::NormalWb));
    assert_eq!(table2[1], expect(1, SlotAttr::NormalWb));
    assert_eq!(table2[2], expect(2, SlotAttr::Device));
}

/// MAIR: attr 0 = Device-nGnRE (0x04), attr 1 = Normal WB RWA (0xFF).
#[test]
fn mair_attributes() {
    let mair = mair_value();
    assert_eq!(mair & 0xFF, 0x04, "attr 0: Device-nGnRE");
    assert_eq!((mair >> 8) & 0xFF, 0xFF, "attr 1: Normal WB RWA");
}

/// TCR: 4 GiB VA window (T0SZ=32) starting the walk at level 1, 4 KiB
/// granule, TTBR1 walks disabled, write-back walk attributes.
#[test]
fn tcr_window() {
    let tcr = tcr_value();
    assert_eq!(tcr & 0x3F, 32, "T0SZ=32: 4 GiB window, L1 walk start");
    assert_eq!((tcr >> 16) & 0x3F, 32, "T1SZ=32");
    assert_eq!((tcr >> 12) & 0b11, 0b11, "SH0 inner shareable");
    assert_eq!((tcr >> 10) & 0b11, 0b01, "ORGN0 write-back");
    assert_eq!((tcr >> 8) & 0b11, 0b01, "IRGN0 write-back");
    assert_eq!((tcr >> 14) & 0b11, 0, "TG0=00: 4 KiB granule");
    assert_eq!((tcr >> 23) & 1, 1, "EPD1: TTBR1 walks disabled");
}

/// Set/way shifts for a Cortex-A57-class L1-D (64 B lines, 8 ways, 64 sets):
/// LineSize field = 4 → set shift 8; Associativity field = 7 → way shift =
/// clz(7) = 29; NumSets field = 63. Mirrors the TF-A cache_helpers.S recipe.
#[test]
fn set_way_shifts_a57_l1d() {
    let ccsidr = (4u64) // LineSize [2:0]: 64 B lines
        | (7 << 3) // Associativity [12:3]: 8 ways - 1
        | (63 << 13); // NumSets [27:13]: 64 sets - 1
    let (set_shift, way_shift, sets, ways) = set_way_shifts(ccsidr);
    assert_eq!(set_shift, 8);
    assert_eq!(way_shift, 29);
    assert_eq!(sets, 64);
    assert_eq!(ways, 8);
    // The composed operand must fit the 32-bit SW field: top way + top set
    // + level never collide with reserved bits.
    let op = (7u64 << 29) | (63 << 8) | (1 << 1);
    assert_eq!(op & !0xFFFF_FFFF, 0, "operand stays inside bits [31:0]");
    assert_eq!(op & 0b1110, 0b10, "level (0-based idx 1) at bits [3:1]");
}

/// Single-way edge (Associativity field = 0): way shift 32 is irrelevant
/// because the only way index is 0 — the operand never sets bit 32+.
#[test]
fn set_way_shifts_one_way() {
    let ccsidr = 4u64 | (255 << 13); // LineSize 4, Associativity 0 (1 way), 256 sets
    let (set_shift, way_shift, sets, ways) = set_way_shifts(ccsidr);
    assert_eq!(set_shift, 8);
    assert_eq!(way_shift, 32, "clz(0) = 32 — unused, way index is 0");
    assert_eq!((sets, ways), (256, 1));
}
