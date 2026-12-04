//! Host tests for Guard G1 `dtb_rules` application (docs/09-security-model.md).

use gl_fdt::parse::RawDeviceTree;
use gl_fdt::{DeviceTree, Node};
use gl_guard::{DtbRulesError, apply_dtb_rules};
use gl_profile::DtbRules;

fn node(name: &str, props: Vec<(String, Vec<u8>)>, children: Vec<Node>) -> Node {
    Node {
        name: String::from(name),
        props,
        children,
    }
}

fn tree() -> DeviceTree {
    let soc = node("soc", vec![], vec![node("mmc@1c0f000", vec![], vec![])]);
    let aliases = node("aliases", vec![(String::from("mmc0"), vec![0])], vec![]);
    let root = node("", vec![], vec![soc, aliases]);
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

#[test]
fn g1_disables_nodes_and_removes_aliases() {
    let mut t = tree();
    let rules = DtbRules {
        disable_nodes: vec![String::from("/soc/mmc@1c0f000")],
        remove_aliases: vec![String::from("mmc0")],
        add_reserved: vec![],
    };
    assert!(apply_dtb_rules(&mut t, &rules).is_ok());
    assert_eq!(
        t.find("/soc/mmc@1c0f000")
            .and_then(|n| n.prop_str("status")),
        Some("disabled")
    );
    let alias_gone = t
        .find("/aliases")
        .map(|n| n.prop("mmc0").is_none())
        .unwrap_or(false);
    assert!(alias_gone);
}

#[test]
fn g1_rejects_reserved_names_without_geometry() {
    let mut t = tree();
    let rules = DtbRules {
        disable_nodes: vec![],
        remove_aliases: vec![],
        add_reserved: vec![String::from("ghost-region")],
    };
    match apply_dtb_rules(&mut t, &rules) {
        Err(DtbRulesError::UnsupportedReserved) => {}
        Err(e) => panic!("unexpected error: {e}"),
        Ok(()) => panic!("expected UnsupportedReserved"),
    }
    assert_eq!(
        t.find("/soc/mmc@1c0f000")
            .and_then(|n| n.prop_str("status")),
        None
    );
}
