//! Editable device tree: path lookups and the DTB edits GhostLoom performs
//! before handoff (docs/01-architecture.md) and for Guard G1 (docs/09-security-model.md).

use crate::error::FdtError;
use crate::parse::{Node, RawDeviceTree, parse};
use alloc::string::String;
use alloc::vec::Vec;

/// A parsed DTB loaded for editing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceTree {
    pub raw: RawDeviceTree,
}

impl DeviceTree {
    /// Parse a DTB blob.
    pub fn parse(blob: &[u8]) -> Result<Self, FdtError> {
        Ok(Self { raw: parse(blob)? })
    }

    /// Resolve an absolute path like `/soc/mmc@1c0f000` to a node.
    /// Segments match the full node name (`mmc@1c0f000`) or, uniquely, the
    /// bare name (`mmc`) — matching DT path semantics used by our rules.
    pub fn find(&self, path: &str) -> Option<&Node> {
        let segs = segments(path);
        let mut cur = &self.raw.root;
        for seg in segs {
            cur = child_by_name(cur, seg)?;
        }
        Some(cur)
    }

    /// Replace or add a property on an existing node.
    pub fn set_prop(&mut self, path: &str, name: &str, value: Vec<u8>) -> Result<(), FdtError> {
        let node = self.find_mut_checked(path).ok_or(FdtError::NoSuchPath)?;
        for (n, v) in node.props.iter_mut() {
            if n == name {
                *v = value;
                return Ok(());
            }
        }
        node.props.push((String::from(name), value));
        Ok(())
    }

    /// `status = "disabled"` on a node (Guard G1 storage disable).
    // spec: docs/09-security-model.md G1 + docs/06-device-profile-reference.md dtb_rules.disable_nodes
    pub fn disable_node(&mut self, path: &str) -> Result<(), FdtError> {
        self.set_prop(path, "status", Vec::from(&b"disabled\0"[..]))
    }

    /// Remove an alias property from `/aliases` (Guard G1).
    pub fn remove_alias(&mut self, alias: &str) -> Result<(), FdtError> {
        let node = self
            .find_mut_checked("/aliases")
            .ok_or(FdtError::NoSuchPath)?;
        let before = node.props.len();
        node.props.retain(|(n, _)| n != alias);
        if node.props.len() == before {
            return Err(FdtError::NoSuchPath);
        }
        Ok(())
    }

    /// Set `/chosen/bootargs` (cmdline for the session, NUL-terminated).
    // spec: docs/01-architecture.md (تعديلات DTB)
    pub fn set_bootargs(&mut self, cmdline: &str) -> Result<(), FdtError> {
        let mut v = Vec::from(cmdline.as_bytes());
        v.push(0);
        self.ensure_node("/chosen")?;
        self.set_prop("/chosen", "bootargs", v)
    }

    /// Set `/chosen/linux,initrd-start` / `-end` as 64-bit big-endian cells.
    pub fn set_initrd(&mut self, start: u64, end: u64) -> Result<(), FdtError> {
        self.ensure_node("/chosen")?;
        self.set_prop("/chosen", "linux,initrd-start", u64_to_be_bytes(start))?;
        self.set_prop("/chosen", "linux,initrd-end", u64_to_be_bytes(end))
    }

    /// Add a `/reserved-memory/<name>@<hex>` child with `reg` and optional
    /// `no-map` (Ghost region, Black Box).
    // spec: docs/01-architecture.md (reserved-memory no-map) + docs/01-architecture.md
    pub fn add_reserved_memory(
        &mut self,
        name: &str,
        base: u64,
        size: u64,
        no_map: bool,
    ) -> Result<(), FdtError> {
        self.ensure_node("/reserved-memory")?;
        let child_path = alloc::format!("/reserved-memory/{name}@{base:x}");
        self.ensure_node(&child_path)?;
        self.set_prop(&child_path, "reg", reg_bytes(base, size))?;
        if no_map {
            self.set_prop(&child_path, "no-map", Vec::new())?;
        }
        Ok(())
    }

    /// Add the `ghostloom,session` node carrying the session UUID.
    // spec: docs/01-architecture.md (عقدة ghostloom,session)
    pub fn set_session(&mut self, session_id: &[u8; 16]) -> Result<(), FdtError> {
        self.ensure_node("/ghostloom,session")?;
        self.set_prop(
            "/ghostloom,session",
            "session-id",
            Vec::from(session_id.as_slice()),
        )
    }

    /// Append a `/memreserve/` entry (kept on re-serialization).
    pub fn add_memreserve(&mut self, base: u64, size: u64) {
        self.raw.mem_rsv.push((base, size));
    }

    /// Create `path` and any missing parents (empty nodes, no props).
    pub fn ensure_node(&mut self, path: &str) -> Result<(), FdtError> {
        let segs = segments(path);
        let mut cur = &mut self.raw.root;
        for seg in segs {
            if child_by_name_mut(cur, seg).is_none() {
                cur.children.push(Node {
                    name: String::from(seg),
                    props: Vec::new(),
                    children: Vec::new(),
                });
            }
            cur = child_by_name_mut(cur, seg).ok_or(FdtError::NoSuchPath)?;
        }
        Ok(())
    }

    fn find_mut_checked(&mut self, path: &str) -> Option<&mut Node> {
        let segs = segments(path);
        let mut cur = &mut self.raw.root;
        for seg in segs {
            cur = child_by_name_mut(cur, seg)?;
        }
        Some(cur)
    }
}

fn segments(path: &str) -> impl Iterator<Item = &str> {
    path.split('/').filter(|s| !s.is_empty())
}

fn child_by_name<'a>(node: &'a Node, seg: &str) -> Option<&'a Node> {
    node.children.iter().find(|c| node_matches(&c.name, seg))
}

fn child_by_name_mut<'a>(node: &'a mut Node, seg: &str) -> Option<&'a mut Node> {
    node.children
        .iter_mut()
        .find(|c| node_matches(&c.name, seg))
}

fn node_matches(actual: &str, seg: &str) -> bool {
    actual == seg
        || (actual
            .split_once('@')
            .map(|(base, _)| base == seg && !seg.contains('@'))
            .unwrap_or(false))
}

/// `reg` as two 64-bit big-endian cells (address, size).
fn reg_bytes(base: u64, size: u64) -> Vec<u8> {
    let mut v = Vec::with_capacity(16);
    v.extend_from_slice(&base.to_be_bytes());
    v.extend_from_slice(&size.to_be_bytes());
    v
}

fn u64_to_be_bytes(v: u64) -> Vec<u8> {
    Vec::from(v.to_be_bytes().as_slice())
}
