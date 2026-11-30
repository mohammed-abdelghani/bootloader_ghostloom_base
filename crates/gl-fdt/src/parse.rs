//! DTB parsing: header + memory reservation block + structure block → tree.

use crate::error::FdtError;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// FDT magic 0xd00dfeed.
pub const FDT_MAGIC: u32 = 0xd00d_feed;
/// Structure block tokens (DT spec v17).
const TOK_BEGIN_NODE: u32 = 1;
const TOK_END_NODE: u32 = 2;
const TOK_PROP: u32 = 3;
const TOK_NOP: u32 = 4;
const TOK_END: u32 = 9;

/// A device-tree node: name, properties, children.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Node {
    /// Node name without path (`""` for the root, e.g. `mmc@1c0f000`).
    pub name: String,
    /// Property (name, value) pairs in blob order.
    pub props: Vec<(String, Vec<u8>)>,
    pub children: Vec<Node>,
}

impl Node {
    /// First property with this name.
    pub fn prop(&self, name: &str) -> Option<&[u8]> {
        self.props
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_slice())
    }

    /// Property value decoded as a single big-endian u32 cell.
    pub fn prop_u32(&self, name: &str) -> Option<u32> {
        let v = self.prop(name)?;
        Some(u32::from_be_bytes(<[u8; 4]>::try_from(v).ok()?))
    }

    /// Property value decoded as one or two big-endian u32 cells (u64).
    pub fn prop_u64(&self, name: &str) -> Option<u64> {
        let v = self.prop(name)?;
        match v.len() {
            4 => Some(u32::from_be_bytes(<[u8; 4]>::try_from(v).ok()?) as u64),
            8 => Some(u64::from_be_bytes(<[u8; 8]>::try_from(v).ok()?)),
            // (address, size) cell pair — return the address
            16 => Some(u64::from_be_bytes(<[u8; 8]>::try_from(&v[0..8]).ok()?)),
            _ => None,
        }
    }

    /// Property decoded as a NUL-terminated string.
    pub fn prop_str(&self, name: &str) -> Option<&str> {
        let v = self.prop(name)?;
        let end = v.iter().position(|&b| b == 0).unwrap_or(v.len());
        core::str::from_utf8(&v[..end]).ok()
    }
}

/// A parsed device tree blob.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RawDeviceTree {
    pub root: Node,
    /// `/memreserve/` entries (address, size) in blob order.
    pub mem_rsv: Vec<(u64, u64)>,
    pub boot_cpuid_phys: u32,
    /// Version fields preserved for re-serialization.
    pub version: u32,
    pub last_comp_version: u32,
}

fn rd_u32(buf: &[u8], off: usize) -> Result<u32, FdtError> {
    let b = buf.get(off..off + 4).ok_or(FdtError::TooShort)?;
    Ok(u32::from_be_bytes(
        <[u8; 4]>::try_from(b).map_err(|_| FdtError::TooShort)?,
    ))
}

/// C-string from the strings block.
fn strings_get(buf: &[u8], off: usize) -> Result<String, FdtError> {
    let rest = buf.get(off..).ok_or(FdtError::BadStrings)?;
    let end = rest
        .iter()
        .position(|&b| b == 0)
        .ok_or(FdtError::BadStrings)?;
    core::str::from_utf8(&rest[..end])
        .map(String::from)
        .map_err(|_| FdtError::BadStrings)
}

/// Parse a complete DTB blob.
pub fn parse(blob: &[u8]) -> Result<RawDeviceTree, FdtError> {
    if blob.len() < 40 {
        return Err(FdtError::TooShort);
    }
    if rd_u32(blob, 0)? != FDT_MAGIC {
        return Err(FdtError::BadMagic);
    }
    let total_size = rd_u32(blob, 4)? as usize;
    if blob.len() < total_size {
        return Err(FdtError::TooShort);
    }
    let off_struct = rd_u32(blob, 8)? as usize;
    let off_strings = rd_u32(blob, 12)? as usize;
    let off_rsvmap = rd_u32(blob, 16)? as usize;
    let version = rd_u32(blob, 20)?;
    let last_comp = rd_u32(blob, 24)?;
    let boot_cpuid_phys = rd_u32(blob, 28)?;
    if version < 17 {
        return Err(FdtError::UnsupportedVersion);
    }

    // memory reservation block: (u64 addr, u64 size) pairs, (0,0) terminated
    let mut mem_rsv = Vec::new();
    let mut rsv = off_rsvmap;
    loop {
        let addr = rd_u64(blob, rsv)?;
        let size = rd_u64(blob, rsv + 8)?;
        if addr == 0 && size == 0 {
            break;
        }
        mem_rsv.push((addr, size));
        rsv += 16;
        if mem_rsv.len() > 4096 {
            return Err(FdtError::BadStructure);
        }
    }

    // structure block walk
    let strings_len = rd_u32(blob, 32)? as usize;
    let strings = blob
        .get(off_strings..off_strings + strings_len)
        .ok_or(FdtError::BadStrings)?;
    let mut pos = off_struct;
    let mut stack: Vec<Node> = Vec::new();
    let mut root: Option<Node> = None;
    loop {
        let tok = rd_u32(blob, pos)?;
        pos += 4;
        match tok {
            TOK_BEGIN_NODE => {
                let (name, consumed) = read_name(blob, pos)?;
                pos += consumed;
                stack.push(Node {
                    name,
                    props: Vec::new(),
                    children: Vec::new(),
                });
            }
            TOK_END_NODE => {
                let node = stack.pop().ok_or(FdtError::BadStructure)?;
                match stack.last_mut() {
                    Some(parent) => parent.children.push(node),
                    None => {
                        if root.is_some() {
                            return Err(FdtError::BadStructure);
                        }
                        root = Some(node);
                    }
                }
            }
            TOK_PROP => {
                let len = rd_u32(blob, pos)? as usize;
                let nameoff = rd_u32(blob, pos + 4)? as usize;
                pos += 8;
                let value = blob.get(pos..pos + len).ok_or(FdtError::TooShort)?.to_vec();
                pos += pad4(len);
                let name = strings_get(strings, nameoff)?;
                let node = stack.last_mut().ok_or(FdtError::BadStructure)?;
                node.props.push((name, value));
            }
            TOK_NOP => {}
            TOK_END => break,
            _ => return Err(FdtError::BadStructure),
        }
        if pos > blob.len() {
            return Err(FdtError::TooShort);
        }
    }
    if !stack.is_empty() {
        return Err(FdtError::BadStructure);
    }
    Ok(RawDeviceTree {
        root: root.ok_or(FdtError::BadStructure)?,
        mem_rsv,
        boot_cpuid_phys,
        version,
        last_comp_version: last_comp,
    })
}

fn rd_u64(buf: &[u8], off: usize) -> Result<u64, FdtError> {
    let hi = rd_u32(buf, off)? as u64;
    let lo = rd_u32(buf, off + 4)? as u64;
    Ok((hi << 32) | lo)
}

/// NUL-terminated node name, padded to 4 bytes.
fn read_name(buf: &[u8], off: usize) -> Result<(String, usize), FdtError> {
    let rest = buf.get(off..).ok_or(FdtError::TooShort)?;
    let end = rest
        .iter()
        .position(|&b| b == 0)
        .ok_or(FdtError::BadStructure)?;
    let name = core::str::from_utf8(&rest[..end])
        .map_err(|_| FdtError::BadStructure)?
        .trim_end_matches('\0')
        .to_string();
    Ok((name, pad4(end + 1)))
}

pub(crate) fn pad4(n: usize) -> usize {
    (n + 3) & !3
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pad4_works() {
        assert_eq!(pad4(0), 0);
        assert_eq!(pad4(1), 4);
        assert_eq!(pad4(4), 4);
        assert_eq!(pad4(5), 8);
    }
}
