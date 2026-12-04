//! Host tests for gl-core guest-DTB preparation (docs/01-architecture.md, docs/09-security-model.md).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use gl_core::{BootRequest, prepare_boot, prepare_guest_dtb};
use gl_fdt::parse::RawDeviceTree;
use gl_fdt::{DeviceTree, Node};
use gl_loader::HandoffParams;
use gl_profile::{DtbRules, El, ImageAddrs, Memory, RamRegion};

fn node(name: &str, props: Vec<(String, Vec<u8>)>, children: Vec<Node>) -> Node {
    Node {
        name: String::from(name),
        props,
        children,
    }
}

fn tree() -> DeviceTree {
    let virtio = node("virtio_mmio@a003e00", vec![], vec![]);
    let soc = node("soc", vec![], vec![virtio]);
    let root = node("", vec![], vec![soc]);
    DeviceTree {
        raw: RawDeviceTree {
            root,
            mem_rsv: vec![],
            boot_cpuid_phys: 0,
            version: 17,
            last_comp_version: 16,
        },
    }
}

// spec: docs/01-architecture.md + docs/09-security-model.md (G1 dtb_rules land in the guest DTB)
#[test]
fn prepares_guest_dtb_with_g1_and_handoff_edits() {
    let bytes = gl_fdt::ser::serialize(&tree()).unwrap();
    let rules = DtbRules {
        disable_nodes: vec![String::from("/soc/virtio_mmio@a003e00")],
        remove_aliases: vec![],
        add_reserved: vec![],
    };
    let handoff = HandoffParams {
        cmdline: String::from("console=ttyAMA0 earlycon"),
        initrd_start: 0x5000_0000,
        initrd_end: 0x5100_0000,
        ghost_region: Some((0x7f00_0000, 0x0100_0000)),
        disable_nodes: vec![],
        session_id: [7; 16],
    };
    let out = prepare_guest_dtb(&bytes, &rules, &handoff).unwrap();
    let t = DeviceTree::parse(&out).unwrap();
    assert_eq!(
        t.find("/soc/virtio_mmio@a003e00")
            .and_then(|n| n.prop_str("status")),
        Some("disabled")
    );
    let chosen = t.find("/chosen").unwrap();
    assert_eq!(
        chosen.prop_str("bootargs"),
        Some("console=ttyAMA0 earlycon")
    );
    assert_eq!(chosen.prop_u64("linux,initrd-start"), Some(0x5000_0000));
    assert!(t.find("/reserved-memory/ghost@7f000000").is_some());
}

fn kernel_image() -> Vec<u8> {
    let mut img = vec![0u8; 0x1000];
    img[0x38..0x3C].copy_from_slice(&gl_loader::IMAGE_MAGIC);
    img
}

fn memory() -> Memory {
    Memory {
        ram: vec![RamRegion {
            base: 0x4000_0000,
            size: 0x4000_0000,
        }],
        forbidden_ranges: vec![],
        image_addrs: ImageAddrs {
            kernel: 0x4a00_0000,
            dtb: 0x4f00_0000,
            initrd: 0x5000_0000,
        },
    }
}

// spec: docs/01-architecture.md (S5.preflight_ok → S7.dtb_ready)
#[test]
fn prepare_boot_validates_images_and_prepares_guest_dtb() {
    let dtb = gl_fdt::ser::serialize(&tree()).unwrap();
    let req = BootRequest {
        kernel: kernel_image(),
        dtb,
        initrd: vec![0u8; 0x100],
        cmdline: String::from("console=ttyAMA0"),
        session_id: [3; 16],
        ghost_region: Some((0x7f00_0000, 0x0100_0000)),
    };
    let plan = prepare_boot(&memory(), &DtbRules::default(), El::El1, req).unwrap();
    assert_eq!(plan.kernel_addr, 0x4a00_0000);
    assert_eq!(plan.dtb_addr, 0x4f00_0000);
    assert_eq!(plan.initrd_start, 0x5000_0000);
    assert_eq!(plan.initrd_end, 0x5000_0100);
    assert_eq!(plan.enter_el, El::El1);
    let t = DeviceTree::parse(&plan.prepared_dtb).unwrap();
    let chosen = t.find("/chosen").unwrap();
    assert_eq!(chosen.prop_str("bootargs"), Some("console=ttyAMA0"));
    assert_eq!(chosen.prop_u64("linux,initrd-end"), Some(0x5000_0100));
    assert!(t.find("/reserved-memory/ghost@7f000000").is_some());
}
