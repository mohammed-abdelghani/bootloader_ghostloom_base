//! DTB serialization: tree → blob (header v17 + memrsv + structure + strings).

use crate::edit::DeviceTree;
use crate::error::FdtError;
use crate::parse::{FDT_MAGIC, Node, pad4};
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;

const TOK_BEGIN_NODE: u32 = 1;
const TOK_END_NODE: u32 = 2;
const TOK_PROP: u32 = 3;
const TOK_END: u32 = 9;

/// Property-name strings block with dedup: offsets assigned on first use and
/// the buffer written back in offset order.
#[derive(Debug, Default)]
struct StringsTable {
    index: BTreeMap<String, usize>,
    buf: Vec<u8>,
}

impl StringsTable {
    fn intern(&mut self, name: &str) -> usize {
        if let Some(&off) = self.index.get(name) {
            return off;
        }
        let off = self.buf.len();
        self.buf.extend_from_slice(name.as_bytes());
        self.buf.push(0);
        self.index.insert(String::from(name), off);
        off
    }
}

/// Serialize the tree into a fresh DTB blob (format version 17).
pub fn serialize(tree: &DeviceTree) -> Result<Vec<u8>, FdtError> {
    let mut strings = StringsTable::default();
    let mut struct_block: Vec<u8> = Vec::new();

    push_u32(&mut struct_block, TOK_BEGIN_NODE);
    write_node(&tree.raw.root, &mut struct_block, &mut strings)?;
    push_u32(&mut struct_block, TOK_END);

    // layout: header (40) + memrsv entries + zero terminator + struct + strings
    let off_rsvmap = 40usize;
    let off_struct = off_rsvmap + (tree.raw.mem_rsv.len() + 1) * 16;
    let off_strings = off_struct + struct_block.len();
    let total = off_strings + strings.buf.len();

    let mut out = Vec::with_capacity(total);
    push_u32(&mut out, FDT_MAGIC);
    push_u32(&mut out, total as u32);
    push_u32(&mut out, off_struct as u32);
    push_u32(&mut out, off_strings as u32);
    push_u32(&mut out, off_rsvmap as u32);
    push_u32(
        &mut out,
        if tree.raw.version == 0 {
            17
        } else {
            tree.raw.version
        },
    );
    push_u32(
        &mut out,
        if tree.raw.last_comp_version == 0 {
            16
        } else {
            tree.raw.last_comp_version
        },
    );
    push_u32(&mut out, tree.raw.boot_cpuid_phys);
    push_u32(&mut out, strings.buf.len() as u32);
    push_u32(&mut out, struct_block.len() as u32);

    for (addr, size) in &tree.raw.mem_rsv {
        out.extend_from_slice(&addr.to_be_bytes());
        out.extend_from_slice(&size.to_be_bytes());
    }
    // zero terminator entry
    out.extend_from_slice(&0u64.to_be_bytes());
    out.extend_from_slice(&0u64.to_be_bytes());

    out.extend_from_slice(&struct_block);
    out.extend_from_slice(&strings.buf);

    if out.len() != total {
        return Err(FdtError::BadStructure);
    }
    Ok(out)
}

fn write_node(node: &Node, out: &mut Vec<u8>, strings: &mut StringsTable) -> Result<(), FdtError> {
    // node name, NUL-terminated and padded to 4 (root has an empty name)
    out.extend_from_slice(node.name.as_bytes());
    out.push(0);
    let name_len = node.name.len() + 1;
    for _ in 0..pad4(name_len) - name_len {
        out.push(0);
    }
    // properties
    for (pname, value) in &node.props {
        let off = strings.intern(pname);
        push_u32(out, TOK_PROP);
        push_u32(out, value.len() as u32);
        push_u32(out, off as u32);
        out.extend_from_slice(value);
        for _ in 0..pad4(value.len()) - value.len() {
            out.push(0);
        }
    }
    // children (write_node emits its own END_NODE)
    for child in &node.children {
        push_u32(out, TOK_BEGIN_NODE);
        write_node(child, out, strings)?;
    }
    push_u32(out, TOK_END_NODE);
    Ok(())
}

fn push_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_be_bytes());
}
