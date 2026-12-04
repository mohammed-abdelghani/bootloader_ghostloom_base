//! Loader (docs/01-architecture.md): Linux `Image` header validation, kernel/DTB/initrd
//! placement rules, and the DTB edits GhostLoom performs before handoff.
//! Everything here is pure host-testable logic (AP-5) — the actual cache
//! clean + register handoff is exercised on QEMU in.
//!
//! Kernel boot protocol values (magic `ARM\x64`, text_offset, image_size,
//! flags) follow the public Linux arm64 booting documentation **and must be
//! re-verified against the target kernel version** (docs/01-architecture.md header note,
//! task).

#![no_std]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]
extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;
use gl_fdt::DeviceTree;

/// Linux arm64 Image magic at header offset 0x38 ("ARM\x64").
pub const IMAGE_MAGIC: [u8; 4] = *b"ARM\x64";
/// RISC-V Linux Image `magic2` at header offset 0x38 ("RSC\x05") — placed at
/// the same offset as the arm64 magic by design (header v0.2, see
/// `arch/riscv/include/asm/image.h` `RISCV_IMAGE_MAGIC2`). The deprecated
/// `magic` field "RISCV\0\0\0" sits at 0x30.
pub const RV64_IMAGE_MAGIC2: [u8; 4] = *b"RSC\x05";
/// 2 MiB placement alignment (docs/01-architecture.md).
pub const ALIGN_2M: u64 = 2 * 1024 * 1024;
/// DTB size budget (docs/01-architecture.md: ≤ 2 MiB, must not cross a 2 MiB boundary).
pub const DTB_MAX: u64 = 2 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoaderError {
    TooShort,
    BadMagic,
    Overlap(&'static str),
    OutOfRam,
    CrossesBoundary(&'static str),
    BadValue,
    Fdt(gl_fdt::FdtError),
}

impl core::fmt::Display for LoaderError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::TooShort => f.write_str("image too short"),
            Self::BadMagic => f.write_str("bad Image magic"),
            Self::Overlap(what) => core::write!(f, "placement overlaps {what}"),
            Self::OutOfRam => f.write_str("placement outside RAM"),
            Self::CrossesBoundary(what) => core::write!(f, "{what} crosses a 2 MiB boundary"),
            Self::BadValue => f.write_str("bad header value"),
            Self::Fdt(e) => core::write!(f, "dtb edit failed: {e}"),
        }
    }
}

impl From<gl_fdt::FdtError> for LoaderError {
    fn from(e: gl_fdt::FdtError) -> Self {
        Self::Fdt(e)
    }
}

type R<T> = Result<T, LoaderError>;

/// Parsed Linux Image header fields (docs/01-architecture.md). The arm64 and RISC-V
/// Image headers share the same 64-byte layout; only the magic at 0x38
/// differs (`ARM\x64` vs `RSC\x05`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageHeader {
    /// Where the kernel text starts relative to the Image base.
    pub text_offset: u64,
    pub image_size: u64,
    /// bit0: EFI handover expectations etc. (kept raw; verified in).
    pub flags: u64,
}

// spec: docs/01-architecture.md (Image header: magic at 0x38, text_offset, image_size, flags)
pub fn parse_image(img: &[u8]) -> R<ImageHeader> {
    if img.len() < 0x40 {
        return Err(LoaderError::TooShort);
    }
    let magic = <[u8; 4]>::try_from(&img[0x38..0x3C]).map_err(|_| LoaderError::BadMagic)?;
    if magic != IMAGE_MAGIC && magic != RV64_IMAGE_MAGIC2 {
        return Err(LoaderError::BadMagic);
    }
    let rd = |off: usize| -> u64 {
        u64::from_le_bytes(<[u8; 8]>::try_from(&img[off..off + 8]).unwrap_or([0; 8]))
    };
    Ok(ImageHeader {
        text_offset: rd(0x08),
        image_size: rd(0x10),
        flags: rd(0x18),
    })
}

pub fn align_up(v: u64, alignment: u64) -> u64 {
    (v + alignment - 1) & !(alignment - 1)
}

fn overlaps(a: (u64, u64), b: (u64, u64)) -> bool {
    a.0 < b.0.saturating_add(b.1) && b.0 < a.0.saturating_add(a.1)
}

/// Kernel placement (docs/01-architecture.md): 2 MiB-aligned while honoring
/// `text_offset`, inside RAM, disjoint from every `avoid` (base, size) range
/// (payload, DTB staging, Ghost region). The kernel occupies `image_size`
/// bytes (0 = load-time unknown → reserve one page for checks).
// NOTE: exact semantics verified against the target kernel in.
pub fn place_kernel(
    ram_base: u64,
    ram_size: u64,
    text_offset: u64,
    image_size: u64,
    avoid: &[(u64, u64)],
) -> R<u64> {
    let candidate = align_up(ram_base.saturating_add(text_offset), ALIGN_2M);
    let size = if image_size == 0 { 0x1000 } else { image_size };
    let range = (candidate, size);
    let ram_end = ram_base.saturating_add(ram_size);
    if candidate < ram_base || candidate.saturating_add(size) > ram_end {
        return Err(LoaderError::OutOfRam);
    }
    for r in avoid {
        if overlaps(range, *r) {
            return Err(LoaderError::Overlap("a reserved region"));
        }
    }
    Ok(candidate)
}

/// DTB placement checks (docs/01-architecture.md): in RAM, ≤ 2 MiB, no 2 MiB boundary
/// crossing, no overlap with the kernel image.
pub fn check_dtb(
    dtb_addr: u64,
    dtb_size: u64,
    kernel_addr: u64,
    kernel_size: u64,
    ram_base: u64,
    ram_size: u64,
) -> R<()> {
    let ram_end = ram_base.saturating_add(ram_size);
    if dtb_addr < ram_base || dtb_addr.saturating_add(dtb_size) > ram_end {
        return Err(LoaderError::OutOfRam);
    }
    if dtb_size > DTB_MAX {
        return Err(LoaderError::BadValue);
    }
    if dtb_addr / ALIGN_2M != (dtb_addr + dtb_size - 1) / ALIGN_2M {
        return Err(LoaderError::CrossesBoundary("DTB"));
    }
    if overlaps((dtb_addr, dtb_size), (kernel_addr, kernel_size)) {
        return Err(LoaderError::Overlap("the kernel image"));
    }
    Ok(())
}

/// Handoff parameters gathered from the session/profile (docs/01-architecture.md).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandoffParams {
    pub cmdline: String,
    pub initrd_start: u64,
    pub initrd_end: u64,
    /// Ghost + Black Box region announced as reserved-memory/no-map (docs/01-architecture.md).
    pub ghost_region: Option<(u64, u64)>,
    /// Guard G1: storage nodes to disable (docs/09-security-model.md).
    pub disable_nodes: Vec<alloc::string::String>,
    pub session_id: [u8; 16],
}

/// Apply every DTB edit GhostLoom performs before handoff (docs/01-architecture.md table).
// spec: docs/01-architecture.md (تعديلات DTB) + docs/09-security-model.md (G1 dtb_rules)
pub fn prepare_dtb(tree: &mut DeviceTree, p: &HandoffParams) -> R<()> {
    tree.set_bootargs(&p.cmdline)?;
    tree.set_initrd(p.initrd_start, p.initrd_end)?;
    if let Some((base, size)) = p.ghost_region {
        tree.add_reserved_memory("ghost", base, size, true)?;
        tree.add_memreserve(base, size);
    }
    for node in &p.disable_nodes {
        tree.disable_node(node)?;
    }
    tree.set_session(&p.session_id)?;
    Ok(())
}

/// Pre-flight for the images before boot (docs/01-architecture.md S6.preflight_ok):
/// header valid, DTB checks pass, initrd bounds sane.
#[allow(clippy::too_many_arguments)]
pub fn preflight(
    img: &[u8],
    dtb: &[u8],
    kernel_addr: u64,
    dtb_addr: u64,
    initrd_start: u64,
    initrd_end: u64,
    ram_base: u64,
    ram_size: u64,
) -> R<()> {
    let header = parse_image(img)?;
    if header.image_size > 0 && header.image_size as usize > img.len() {
        return Err(LoaderError::BadValue);
    }
    check_dtb(
        dtb_addr,
        dtb.len() as u64,
        kernel_addr,
        img.len() as u64,
        ram_base,
        ram_size,
    )?;
    if initrd_end < initrd_start {
        return Err(LoaderError::BadValue);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn ok<T, E: core::fmt::Debug>(r: Result<T, E>, what: &str) -> T {
        match r {
            Ok(v) => v,
            Err(e) => panic!("{what}: {e:?}"),
        }
    }

    fn must<T>(o: Option<T>, what: &str) -> T {
        match o {
            Some(v) => v,
            None => panic!("{what}: none"),
        }
    }

    fn mk_image(text_offset: u64, image_size: u64) -> Vec<u8> {
        let mut img = vec![0u8; 0x40];
        img[0x38..0x3C].copy_from_slice(&IMAGE_MAGIC);
        img[0x08..0x10].copy_from_slice(&text_offset.to_le_bytes());
        img[0x10..0x18].copy_from_slice(&image_size.to_le_bytes());
        img
    }

    #[test]
    fn image_header_roundtrip() {
        let mut img = mk_image(0x80000, 0x100_0000);
        let h = ok(parse_image(&img), "parse");
        assert_eq!(
            h,
            ImageHeader {
                text_offset: 0x80000,
                image_size: 0x100_0000,
                flags: 0
            }
        );
        img[0x38] = b'X';
        assert_eq!(parse_image(&img), Err(LoaderError::BadMagic));
        assert_eq!(parse_image(&img[..0x20]), Err(LoaderError::TooShort));
    }

    #[test]
    fn riscv64_image_header_accepted() {
        // spec: docs/01-architecture.md — RISC-V Image v0.2 shares the arm64 layout;
        // magic2 "RSC\x05" sits at 0x38 where arm64 keeps "ARM\x64".
        let mut img = mk_image(0, 0x8000);
        img[0x38..0x3C].copy_from_slice(&RV64_IMAGE_MAGIC2);
        let h = ok(parse_image(&img), "parse rv64");
        assert_eq!(h.text_offset, 0);
        assert_eq!(h.image_size, 0x8000);
    }

    #[test]
    fn kernel_placement_aligns_and_avoids() {
        // 2 MiB alignment honored, ghost region at top avoided
        let ghost = (0x7F00_0000, 0x100_0000);
        let addr = ok(
            place_kernel(0x4000_0000, 0x4000_0000, 0x80000, 0x100_0000, &[ghost]),
            "place",
        );
        assert_eq!(addr % ALIGN_2M, 0);
        assert!(!overlaps((addr, 0x100_0000), ghost));
        // overlapping payload → error
        let payload = (addr, 0x2000);
        assert_eq!(
            place_kernel(0x4000_0000, 0x4000_0000, 0x80000, 0x100_0000, &[payload]),
            Err(LoaderError::Overlap("a reserved region"))
        );
        // outside RAM → error
        assert_eq!(
            place_kernel(0xC000_0000, 0x1000, 0x80000, 0x100_0000, &[]),
            Err(LoaderError::OutOfRam)
        );
    }

    #[test]
    fn dtb_checks_boundaries_and_overlap() {
        // aligned inside one 2 MiB region
        assert!(
            check_dtb(
                0x4F00_0000,
                0x1000,
                0x4008_0000,
                0x100_0000,
                0x4000_0000,
                0x4000_0000
            )
            .is_ok()
        );
        // crossing a 2 MiB boundary
        assert_eq!(
            check_dtb(
                0x4F1F_FFF0,
                0x100,
                0x4008_0000,
                0x100_0000,
                0x4000_0000,
                0x4000_0000
            ),
            Err(LoaderError::CrossesBoundary("DTB"))
        );
        // overlapping the kernel
        assert_eq!(
            check_dtb(
                0x4009_0000,
                0x1000,
                0x4008_0000,
                0x100_0000,
                0x4000_0000,
                0x4000_0000
            ),
            Err(LoaderError::Overlap("the kernel image"))
        );
        // larger than 2 MiB
        assert_eq!(
            check_dtb(
                0x4F00_0000,
                DTB_MAX + 1,
                0x4008_0000,
                0x100_0000,
                0x4000_0000,
                0x4000_0000
            ),
            Err(LoaderError::BadValue)
        );
    }

    #[test]
    fn prepare_dtb_applies_every_edit() {
        // minimal tree: root + storage node
        let mut tree = DeviceTree {
            raw: gl_fdt::parse::RawDeviceTree {
                root: gl_fdt::Node {
                    name: alloc::string::String::new(),
                    props: vec![],
                    children: vec![gl_fdt::Node {
                        name: alloc::string::String::from("mmc@1000f000"),
                        props: vec![],
                        children: vec![],
                    }],
                },
                mem_rsv: vec![],
                boot_cpuid_phys: 0,
                version: 17,
                last_comp_version: 16,
            },
        };
        let params = HandoffParams {
            cmdline: alloc::string::String::from("console=ttyAMA0 earlycon"),
            initrd_start: 0x8800_0000,
            initrd_end: 0x8900_0000,
            ghost_region: Some((0x7F00_0000, 0x100_0000)),
            disable_nodes: vec![alloc::string::String::from("/mmc@1000f000")],
            session_id: [9; 16],
        };
        ok(prepare_dtb(&mut tree, &params), "prepare");
        let chosen = must(tree.find("/chosen"), "chosen");
        assert_eq!(
            chosen.prop_str("bootargs"),
            Some("console=ttyAMA0 earlycon")
        );
        assert_eq!(chosen.prop_u64("linux,initrd-start"), Some(0x8800_0000));
        let ghost = must(tree.find("/reserved-memory/ghost@7f000000"), "ghost");
        assert_eq!(ghost.prop("no-map"), Some(&[][..]));
        let mmc = must(tree.find("/mmc@1000f000"), "mmc");
        assert_eq!(mmc.prop_str("status"), Some("disabled"));
        assert_eq!(tree.raw.mem_rsv, vec![(0x7F00_0000, 0x100_0000)]);
    }

    #[test]
    fn preflight_rejects_bad_inputs() {
        // full-size synthetic kernel: declared size == buffer length
        let mut img = vec![0u8; 0x20_0000];
        img[0x38..0x3C].copy_from_slice(&IMAGE_MAGIC);
        img[0x08..0x10].copy_from_slice(&0x80000u64.to_le_bytes());
        img[0x10..0x18].copy_from_slice(&0x20_0000u64.to_le_bytes());
        let mut dtb = vec![0u8; 64];
        dtb[0..4].copy_from_slice(&0xd00d_feed_u32.to_be_bytes());
        // good: image/dtb placed apart
        assert!(
            preflight(
                &img,
                &dtb,
                0x4008_0000,
                0x4F00_0000,
                0x8800_0000,
                0x8900_0000,
                0x4000_0000,
                0x4000_0000
            )
            .is_ok()
        );
        // kernel overlapping dtb → error
        assert_eq!(
            preflight(
                &img,
                &dtb,
                0x4F00_0000,
                0x4F00_1000,
                0x8800_0000,
                0x8900_0000,
                0x4000_0000,
                0x4000_0000
            ),
            Err(LoaderError::Overlap("the kernel image"))
        );
    }
}
