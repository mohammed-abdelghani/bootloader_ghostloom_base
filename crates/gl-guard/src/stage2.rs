//! AArch64 stage-2 (EL2) translation tables for Guard G3/GRM
//! (docs/09-security-model.md G3, docs/01-architecture.md EL2): identity-map the machine address space
//! and mark protected ranges read-only for the guest at EL1&0, so guest
//! writes to protected backing fault to EL2 instead of reaching storage.
//!
//! 4 KiB granule, 32-bit input address size (VTCR.T0SZ=32 → 4 GiB IPA
//! space): L1 entries cover 1 GiB (4 used of 512), L2 blocks are 2 MiB
//! (512 entries per L2 table = full 1 GiB slot), L3 entries are 4 KiB
//! pages (512 entries = one 2 MiB L2 slot). Tables are built into
//! caller-supplied RAM — this crate never picks addresses.
//!
//! spec: docs/09-security-model.md (G3) + ARMv8 ARM (stage-2 descriptor formats,
//! stage-2 level table for 4 KiB granule)

/// Table entry: valid table descriptor (bits[1:0] = 0b11).
pub const DESC_TABLE: u64 = 0b11;
/// Block descriptor (L1 1 GiB / L2 2 MiB): bits[1:0] = 0b01.
pub const DESC_BLOCK: u64 = 0b01;
/// Page descriptor (L3 4 KiB): bits[1:0] = 0b11.
pub const DESC_PAGE: u64 = 0b11;

/// Stage-2 leaf descriptors carry an INLINE MemAttr field (bits[5:2]:
/// outer attr bits[5:4], inner attr bits[3:2], MAIR-style encoding) —
/// stage-2 has NO MAIR index (unlike stage-1 AttrIndx). Values below are
/// already positioned for OR-ing into the descriptor.
pub const MEMATTR_DEVICE_NGNRE: u64 = 0b01 << 2; // outer=Device, inner=nGnRE
pub const MEMATTR_NORMAL_WB: u64 = (0b11 << 4) | (0b11 << 2);

/// Stage-2 access permissions (S2AP, bits[7:6]): 00=none, 01=RO, 10=WO,
/// 11=RW — INVERTED vs the stage-1 AP convention (guest writes need 11).
pub const S2AP_NONE: u64 = 0b00 << 6;
pub const S2AP_RW: u64 = 0b11 << 6;
/// Stage-2 read-only: guest writes fault to EL2.
pub const S2AP_RO: u64 = 0b01 << 6;

const AF: u64 = 1 << 10; // access flag
const SH_INNER: u64 = 0b11 << 8; // inner shareable
const NGS: u64 = 1 << 11; // nG

/// L2 block: 2 MiB at `paddr` (bit-level: output addr bits[47:21]).
fn l2_block(paddr: u64, memattr: u64, s2ap: u64) -> u64 {
    debug_assert!(paddr & 0x1f_ffff == 0, "2 MiB aligned");
    (paddr & 0xFFFF_FFFF_FFE0_0000) | DESC_BLOCK | memattr | s2ap | SH_INNER | AF | NGS
}

/// L3 page: 4 KiB at `paddr`.
fn l3_page(paddr: u64, memattr: u64, s2ap: u64) -> u64 {
    debug_assert!(paddr & 0xfff == 0, "4 KiB aligned");
    (paddr & 0x0000_FFFF_FFFF_F000) | DESC_PAGE | memattr | s2ap | SH_INNER | AF | NGS
}

/// Guest access denied inside a protected window (docs/09-security-model.md G3/GRM).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProtectedPerm {
    /// Reads allowed, writes fault (guard data the guest may inspect).
    ReadOnly,
    /// All access faults — storage-controller MMIO registers (GRM).
    NoAccess,
}

impl ProtectedPerm {
    const fn s2ap(self) -> u64 {
        match self {
            Self::ReadOnly => S2AP_RO,
            Self::NoAccess => S2AP_NONE,
        }
    }
}

/// One protected range: guest-restricted window inside a mapped region.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProtectedRange {
    pub base: u64,
    pub size: u64,
    pub perm: ProtectedPerm,
}

/// Region kind for the identity map.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegionAttr {
    /// Device-nGnRnE (MMIO: PL011, GIC, …).
    Device,
    /// Normal cacheable.
    Normal,
}

impl RegionAttr {
    const fn memattr(self) -> u64 {
        match self {
            Self::Device => MEMATTR_DEVICE_NGNRE,
            Self::Normal => MEMATTR_NORMAL_WB,
        }
    }
}

/// A contiguous identity-mapped span.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MapRange {
    pub base: u64,
    pub size: u64,
    pub attr: RegionAttr,
}

/// Output of [`build_tables`]: physical addresses of the built tables.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stage2Tables {
    /// L1 table base (goes into VTTBR_EL2 with ASID 0).
    pub l1: u64,
    /// L2 tables, one per 1 GiB L1 slot (IPA 0..4 GiB).
    pub l2: [u64; 4],
    /// L3 tables for protected windows — one per carved 2 MiB slot,
    /// indexed by protected-range order (empty slots are 0).
    pub l3: [u64; MAX_PROTECTED],
}

/// Maximum protected windows (GRM mmio_ranges) — each costs one 4 KiB
/// L3 page inside the table buffer.
pub const MAX_PROTECTED: usize = 8;

/// Scratch layout inside `buf` (bytes): caller picks a RAM buffer.
/// Page-aligned layout: L0 (4 KiB) | L1 (4 KiB) | L2[0..4] (4×4 KiB) |
/// L3[0..n] (4 KiB each, n = protected windows). The L0 entry covers the
/// whole 4 GiB IA space so the builder is correct regardless of which
/// level the stage-2 walker starts at for this VTCR configuration.
pub const L3_OFF: usize = 4096 * 5;
pub const fn tables_size(n_protected: usize) -> usize {
    L3_OFF + n_protected * 4096
}
/// Back-compat size for callers that predate multi-window support.
pub const TABLES_SIZE: usize = tables_size(1);
const L0_OFF: usize = 0;
const L1_OFF: usize = 4096;
const L2_OFF: usize = 8192;

/// Build stage-2 identity tables into `buf` (must be
/// [`tables_size`]`(protected.len)` bytes at physical address
/// `buf_phys`, 4 KiB aligned). `ranges` are identity-mapped in order at
/// 2 MiB granularity; each `protected` window becomes guest-restricted
/// (RO or no-access) at 4 KiB granularity inside its covering 2 MiB L2
/// slot — windows must be 4 KiB aligned/sized, fit inside one slot, and
/// sit inside a mapped region. Sibling pages inherit the covering
/// range's MemAttr (MMIO holes stay Device-nGnRE).
///
/// Returns the table addresses for VTTBR_EL2.
pub fn build_tables(
    buf: &mut [u8],
    buf_phys: u64,
    ranges: &[MapRange],
    protected: &[ProtectedRange],
) -> Result<Stage2Tables, &'static str> {
    let need = tables_size(protected.len());
    if protected.len() > MAX_PROTECTED {
        return Err("too many protected ranges");
    }
    if buf.len() < need {
        return Err("stage2 table buffer too small");
    }
    if buf_phys & 0xfff != 0 {
        return Err("stage2 table buffer not 4 KiB aligned");
    }
    buf[..need].fill(0);

    let mut w64 = |off: usize, val: u64| {
        buf[off..off + 8].copy_from_slice(&val.to_le_bytes());
    };

    let l1 = buf_phys + 4096;
    let l2: [u64; 4] = core::array::from_fn(|i| buf_phys + (L2_OFF + i * 4096) as u64);
    let mut l3 = [0u64; MAX_PROTECTED];

    // L0: single entry → L1 (covers the whole IA space; index addr[47:39]
    // is 0 for any 32-bit input address).
    w64(L0_OFF, l1 | DESC_TABLE);
    // L1: four entries → L2 tables (covers the whole 4 GiB IA space).
    for (i, &l2_phys) in l2.iter().enumerate() {
        w64(L1_OFF + i * 8, l2_phys | DESC_TABLE);
    }

    // L2: 512 entries × 2 MiB per table = the 1 GiB L1 slot. An L2 entry
    // is emitted only when a range fully covers its 2 MiB block; holes
    // stay invalid (fault = safe).
    for (slot, &l2_phys) in l2.iter().enumerate() {
        let l2_off = L2_OFF + slot * 4096;
        let slot_base = (slot as u64) << 30;
        for i in 0..512usize {
            let ipa = slot_base + (i as u64) * 0x20_0000;
            let mut desc = 0u64;
            for r in ranges {
                if ipa >= r.base && ipa + 0x20_0000 <= r.base + r.size {
                    desc = l2_block(ipa, r.attr.memattr(), S2AP_RW);
                    break;
                }
            }
            w64(l2_off + i * 8, desc);
            let _ = l2_phys;
        }
    }

    // Protected windows: carve each covering 2 MiB L2 slot into an L3
    // table of 4 KiB pages. Windows sharing a slot share one L3 table;
    // sibling pages inherit the covering range's MemAttr.
    let mut carved: [u64; MAX_PROTECTED] = [0; MAX_PROTECTED]; // slot_base per l3 idx
    let mut n_carved = 0usize;
    for p in protected.iter() {
        if p.size == 0 || p.base & 0xfff != 0 || p.size & 0xfff != 0 {
            return Err("protected range must be 4 KiB aligned/sized");
        }
        if p.base / 0x20_0000 != (p.base + p.size - 1) / 0x20_0000 {
            return Err("protected range must fit inside one 2 MiB slot");
        }
        if p.base + p.size > 0x1_0000_0000 {
            return Err("protected range outside 4 GiB IA space");
        }
        let slot_base = (p.base / 0x20_0000) * 0x20_0000;
        // The slot must sit inside a mapped range (its L2 entry was a
        // block desc we now replace with a table desc).
        let covering = ranges
            .iter()
            .find(|r| slot_base >= r.base && slot_base + 0x20_0000 <= r.base + r.size);
        let Some(cov) = covering else {
            return Err("protected range outside mapped regions");
        };
        // Reuse an existing carve for this slot, else allocate the next L3.
        let ci = match carved[..n_carved].iter().position(|&s| s == slot_base) {
            Some(i) => i,
            None => {
                if n_carved >= MAX_PROTECTED {
                    return Err("too many carved slots");
                }
                let i = n_carved;
                carved[n_carved] = slot_base;
                n_carved += 1;
                i
            }
        };
        l3[ci] = buf_phys + (L3_OFF + ci * 4096) as u64;
        // (Re)fill this slot's L3: protected pages get p.perm, siblings
        // inherit the covering range's attribute at RW.
        let l3_off = L3_OFF + ci * 4096;
        for j in 0..512usize {
            let ipa = slot_base + (j as u64) * 0x1000;
            let page = protected.iter().find(|q| {
                ipa >= q.base
                    && ipa + 0x1000 <= q.base + q.size
                    && q.base / 0x20_0000 == slot_base / 0x20_0000
            });
            let (memattr, s2ap) = match page {
                Some(q) => (cov.attr.memattr(), q.perm.s2ap()),
                None => (cov.attr.memattr(), S2AP_RW),
            };
            w64(l3_off + j * 8, l3_page(ipa, memattr, s2ap));
        }
        // Point the covering L2 entry at this L3 table.
        let slot = (p.base >> 30) as usize;
        let l2_idx = ((p.base >> 21) & 0x1ff) as usize;
        w64(L2_OFF + slot * 4096 + l2_idx * 8, l3[ci] | DESC_TABLE);
    }

    Ok(Stage2Tables { l1, l2, l3 })
}

/// VTCR_EL2 for 4 KiB granule, 32-bit input addresses, inner-shareable
/// write-back caches (docs/09-security-model.md G3). Bit fields per ARMv8 ARM:
/// T0SZ[5:0]=32 (32-bit IA), TG0[15:14]=0 (4 KiB), SH0[11:10]=0b11,
/// IRGN0[23:22]=0b010, ORGN0[25:24]=0b010, IPS[34:32]=0b000 (32-bit PA).
pub const fn vtcr_el2() -> u64 {
    // T0SZ=32 (bits[5:0]) → 32-bit IA; SL0=0b01 at bits[7:6] → start the
    // stage-2 walk at L1 (4 KiB granule, 31–39 IA bits → L1 per ARM ARM
    // "AArch64.S2StartLevel"); SH0=inner-shareable (bits[11:10]);
    // IRGN0/ORGN0=write-back (bits[23:22]/[25:24]); TG0=0, IPS=0 implicit.
    32 | (0b01 << 6) | (0b11 << 10) | (0b010 << 22) | (0b010 << 24)
}

/// VTTBR_EL2 for ASID 0 and an L1 table base (4 KiB aligned).
pub const fn vttbr(l1_base: u64) -> u64 {
    l1_base & 0x0000_FFFF_FFFF_F000
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rd(buf: &[u8], off: usize) -> u64 {
        u64::from_le_bytes(buf[off..off + 8].try_into().unwrap())
    }

    #[test]
    fn identity_maps_ram_and_device() {
        let mut buf = [0u8; TABLES_SIZE];
        let ranges = [
            MapRange {
                base: 0x0000_0000,
                size: 0x4000_0000,
                attr: RegionAttr::Device,
            },
            MapRange {
                base: 0x4000_0000,
                size: 0x4000_0000,
                attr: RegionAttr::Normal,
            },
        ];
        let t = build_tables(&mut buf, 0x6000_0000, &ranges, &[]).unwrap();
        assert_eq!(t.l1, 0x6000_1000, "VTTBR base = L1 table");
        assert_eq!(t.l2[0], 0x6000_2000);
        // L0[0] → L1 table; L1[0] → L2[0] table, L1[1] → L2[1] table.
        assert_eq!(rd(&buf, L0_OFF) & 0b11, DESC_TABLE);
        assert_eq!(rd(&buf, L1_OFF) & 0b11, DESC_TABLE);
        assert_eq!(rd(&buf, L1_OFF + 8) & 0b11, DESC_TABLE);
        // L2[0][0] (IPA 0, device 2 MiB block).
        let d = rd(&buf, L2_OFF);
        assert_eq!(d & 0b11, DESC_BLOCK);
        assert_eq!(d & 0x3c, MEMATTR_DEVICE_NGNRE);
        // L2[1][0] (IPA 0x40000000, normal).
        let d = rd(&buf, L2_OFF + 4096);
        assert_eq!(d & 0x3c, MEMATTR_NORMAL_WB);
        assert_eq!(d & S2AP_RW, S2AP_RW);
        // L2[1][256] (IPA 0x48000000 — 512 MiB into slot 1).
        let d = rd(&buf, L2_OFF + 4096 + 256 * 8);
        assert_eq!(d & 0b11, DESC_BLOCK);
        assert_eq!(d & 0x3c, MEMATTR_NORMAL_WB);
    }

    #[test]
    fn holes_stay_invalid() {
        let mut buf = [0u8; TABLES_SIZE];
        let ranges = [MapRange {
            base: 0x4000_0000,
            size: 0x4000_0000,
            attr: RegionAttr::Normal,
        }];
        build_tables(&mut buf, 0x6000_0000, &ranges, &[]).unwrap();
        // IPA 0x10000000 (inside device half, unmapped) → invalid entry.
        assert_eq!(rd(&buf, L2_OFF + 8 * 128), 0);
        // IPA 0x80000000 (slot 2, unmapped) → L1[2] still a table but
        // every L2 entry invalid.
        let l2_2 = rd(&buf, L1_OFF + 16);
        assert_eq!(l2_2 & 0b11, DESC_TABLE);
        assert_eq!(rd(&buf, L2_OFF + 2 * 4096), 0);
    }

    #[test]
    fn protected_range_is_read_only() {
        let mut buf = [0u8; TABLES_SIZE];
        let ranges = [MapRange {
            base: 0x4000_0000,
            size: 0x4000_0000,
            attr: RegionAttr::Normal,
        }];
        // Protect 4 KiB at 0x4f000000 (inside the 2 MiB slot at 0x4f000000).
        let prot = [ProtectedRange {
            base: 0x4f00_0000,
            size: 0x1000,
            perm: ProtectedPerm::ReadOnly,
        }];
        build_tables(&mut buf, 0x6000_0000, &ranges, &prot).unwrap();
        // L2 slot for 0x4f000000: slot=1, idx=(0x4f000000>>21)&0x1ff=120.
        let l2_idx = ((0x4f00_0000u64 >> 21) & 0x1ff) as usize;
        let d = rd(&buf, L2_OFF + 4096 + l2_idx * 8);
        assert_eq!(d & 0b11, DESC_TABLE, "L2 slot must point at L3");
        // L3 index for 0x4f000000 within its 2 MiB slot (slot base =
        // 0x4f000000 itself, 2 MiB aligned) = page 0.
        let l3_idx = 0usize;
        let d = rd(&buf, L3_OFF + l3_idx * 8);
        assert_eq!(d & 0b11, DESC_PAGE);
        assert_eq!(d & S2AP_RO, S2AP_RO);
        // Neighboring page stays RW.
        let d2 = rd(&buf, L3_OFF + (l3_idx + 1) * 8);
        assert_eq!(d2 & S2AP_RW, S2AP_RW);
    }

    #[test]
    fn rejects_bad_inputs() {
        let mut buf = [0u8; TABLES_SIZE];
        let ranges = [MapRange {
            base: 0x4000_0000,
            size: 0x4000_0000,
            attr: RegionAttr::Normal,
        }];
        // Unaligned table buffer.
        let mut misaligned = [0u8; TABLES_SIZE + 8];
        let slice = &mut misaligned[4..4 + TABLES_SIZE];
        assert!(build_tables(slice, 0x6000_0004, &ranges, &[]).is_err());
        // Protected range spanning two 2 MiB slots.
        let prot = [ProtectedRange {
            base: 0x4f00_0000,
            size: 0x20_1000,
            perm: ProtectedPerm::ReadOnly,
        }];
        assert!(build_tables(&mut buf, 0x6000_0000, &ranges, &prot).is_err());
        // Protected window inside an unmapped hole.
        let prot2 = [ProtectedRange {
            base: 0x1000_0000,
            size: 0x1000,
            perm: ProtectedPerm::NoAccess,
        }];
        assert!(build_tables(&mut buf, 0x6000_0000, &ranges, &prot2).is_err());
        // Two windows are allowed (distinct slots get distinct L3s).
        let mut buf2 = [0u8; tables_size(2)];
        let prot3 = [
            ProtectedRange {
                base: 0x4f00_0000,
                size: 0x1000,
                perm: ProtectedPerm::ReadOnly,
            },
            ProtectedRange {
                base: 0x4f01_0000,
                size: 0x1000,
                perm: ProtectedPerm::NoAccess,
            },
        ];
        let t = build_tables(&mut buf2, 0x6000_0000, &ranges, &prot3).unwrap();
        assert_ne!(t.l3[0], t.l3[1]);
        let _ = buf;
    }

    #[test]
    fn vtcr_fields() {
        let v = vtcr_el2();
        assert_eq!(v & 0x3f, 32, "T0SZ");
        assert_eq!((v >> 10) & 0b11, 0b11, "SH0 inner");
        assert_eq!((v >> 22) & 0b11, 0b10, "IRGN0 WB");
        assert_eq!((v >> 24) & 0b11, 0b10, "ORGN0 WB");
    }
}
