//! gl-fdt tests: roundtrip determinism and the DTB edits GhostLoom performs
//! (docs/01-architecture.md chosen/reserved-memory/session, docs/09-security-model.md G1 disable/alias).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::vec::Vec;

use gl_fdt::{DeviceTree, FdtError, Node};

fn ok<T, E: std::fmt::Debug>(r: Result<T, E>, what: &str) -> T {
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

fn prop(name: &str, value: &[u8]) -> (String, Vec<u8>) {
    (String::from(name), Vec::from(value))
}

fn u32_prop(name: &str, v: u32) -> (String, Vec<u8>) {
    prop(name, &v.to_be_bytes())
}

fn sample_tree() -> DeviceTree {
    let mmc = Node {
        name: String::from("mmc@1c0f000"),
        props: vec![
            prop("compatible", b"acme,mmc\0"),
            u32_prop("reg", 0x1c0f000),
        ],
        children: Vec::new(),
    };
    let uart = Node {
        name: String::from("uart@1c28000"),
        props: vec![prop("compatible", b"arm,pl011\0")],
        children: Vec::new(),
    };
    let soc = Node {
        name: String::from("soc"),
        props: Vec::new(),
        children: vec![mmc, uart],
    };
    let aliases = Node {
        name: String::from("aliases"),
        props: vec![prop("mmc0", b"/soc/mmc@1c0f000\0")],
        children: Vec::new(),
    };
    let chosen = Node {
        name: String::from("chosen"),
        props: Vec::new(),
        children: Vec::new(),
    };
    let root = Node {
        name: String::new(),
        props: vec![
            prop("compatible", b"acme,board\0"),
            u32_prop("#address-cells", 2),
        ],
        children: vec![chosen, aliases, soc],
    };
    DeviceTree {
        raw: gl_fdt::parse::RawDeviceTree {
            root,
            mem_rsv: Vec::new(),
            boot_cpuid_phys: 0,
            version: 17,
            last_comp_version: 16,
        },
    }
}

#[test]
fn roundtrip_is_byte_identical() {
    let tree = sample_tree();
    let blob = ok(gl_fdt::ser::serialize(&tree), "serialize");
    let parsed = ok(DeviceTree::parse(&blob), "parse");
    assert_eq!(parsed, tree, "parse(serialize(tree)) == tree");
    let blob2 = ok(gl_fdt::ser::serialize(&parsed), "serialize2");
    assert_eq!(blob, blob2, "serialization must be deterministic");
}

#[test]
fn edits_land_and_preserve_the_rest() {
    let mut tree = sample_tree();
    // G1: disable the storage node and drop its alias (docs/09-security-model.md)
    ok(tree.disable_node("/soc/mmc@1c0f000"), "disable");
    ok(tree.remove_alias("mmc0"), "alias");
    // handoff prep (docs/01-architecture.md)
    ok(tree.set_bootargs("console=ttyAMA0 earlycon"), "bootargs");
    ok(tree.set_initrd(0x8800_0000, 0x8900_0000), "initrd");
    ok(
        tree.add_reserved_memory("ghost", 0x4000_0000, 0x1000_0000, true),
        "reserved",
    );
    ok(tree.set_session(&[7u8; 16]), "session");
    tree.add_memreserve(0x4000_0000, 0x1000_0000);

    let blob = ok(gl_fdt::ser::serialize(&tree), "serialize");
    let back = ok(DeviceTree::parse(&blob), "parse");

    let mmc = must(back.find("/soc/mmc@1c0f000"), "find mmc");
    assert_eq!(mmc.prop_str("status"), Some("disabled"));
    assert_eq!(
        mmc.prop_str("compatible"),
        Some("acme,mmc"),
        "untouched prop preserved"
    );

    assert_eq!(must(back.find("/aliases"), "aliases").prop("mmc0"), None);

    let chosen = must(back.find("/chosen"), "chosen");
    assert_eq!(
        chosen.prop_str("bootargs"),
        Some("console=ttyAMA0 earlycon")
    );
    assert_eq!(chosen.prop_u64("linux,initrd-start"), Some(0x8800_0000));
    assert_eq!(chosen.prop_u64("linux,initrd-end"), Some(0x8900_0000));

    let ghost = must(back.find("/reserved-memory/ghost@40000000"), "ghost");
    assert_eq!(ghost.prop_u64("reg"), Some(0x4000_0000));
    assert_eq!(ghost.prop("no-map"), Some(&[][..]));

    let session = must(back.find("/ghostloom,session"), "session");
    assert_eq!(session.prop("session-id"), Some(&[7u8; 16][..]));

    assert_eq!(back.raw.mem_rsv, vec![(0x4000_0000, 0x1000_0000)]);

    // bare-name matching still resolves the disabled node
    assert!(back.find("/soc/mmc").is_some());
    assert!(back.find("/soc/does-not-exist").is_none());
}

#[test]
fn ensure_node_creates_missing_parents() {
    let mut tree = sample_tree();
    ok(tree.ensure_node("/a/b/c"), "ensure");
    assert!(tree.find("/a/b/c").is_some());
    // idempotent
    ok(tree.ensure_node("/a/b/c"), "ensure2");
}

#[test]
fn corrupt_blobs_are_rejected() {
    assert_eq!(DeviceTree::parse(&[0u8; 8]), Err(FdtError::TooShort));
    let tree = sample_tree();
    let mut blob = ok(gl_fdt::ser::serialize(&tree), "serialize");
    blob[0] = 0x00; // break magic
    assert_eq!(DeviceTree::parse(&blob), Err(FdtError::BadMagic));
    // unknown token inside the structure block
    let mut blob2 = ok(gl_fdt::ser::serialize(&tree), "serialize2");
    let off_struct =
        u32::from_be_bytes(<[u8; 4]>::try_from(&blob2[8..12]).unwrap_or([0, 0, 0, 0])) as usize;
    blob2[off_struct] = 0x07; // first token 0x07xxxxxx is not a valid FDT token
    assert_eq!(DeviceTree::parse(&blob2), Err(FdtError::BadStructure));
    // truncated blob
    let blob3 = ok(gl_fdt::ser::serialize(&tree), "serialize3");
    assert_eq!(
        DeviceTree::parse(&blob3[..blob3.len() - 10]),
        Err(FdtError::TooShort)
    );
}
