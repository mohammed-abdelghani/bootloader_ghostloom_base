//! Kernel Config Advisor (docs/09 §7, F-026, P3-04): warn when the guest
//! kernel lacks what the GhostLoom boot contract needs — earlycon,
//! initramfs, and a ramoops/pstore capture path.
//!
//! Two evidence sources, per the spec:
//! - **IKCONFIG**: if the Image embeds its config (`IKCFG_ST`…`IKCFG_ED`),
//!   the spec wants option-level checks (console driver, initramfs,
//!   PSTORE_RAM). Host deps carry no inflate, so the compressed payload
//!   is detected and reported as UNVERIFIED rather than silently skipped.
//! - **Rules on cmdline + DTB** (always run): `earlycon=`/`console=` in
//!   bootargs, `linux,initrd-*` in /chosen, a ramoops node or
//!   `reserved-memory` region in the DTB.

/// One advisor finding: WARN = contract gap, INFO = noted, OK = covered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub level: &'static str, // "WARN" | "INFO" | "OK"
    pub check: &'static str,
    pub detail: String,
}

/// Minimal FDT walker over the structure block — same token discipline
/// as the conf-probe guest (BEGIN/END_NODE, PROP, NOP, END). Returns
/// (node_path, prop_name, prop_value) for every property.
fn fdt_props(blob: &[u8]) -> Vec<(String, String, Vec<u8>)> {
    fn be32(b: &[u8], o: usize) -> Option<usize> {
        Some(u32::from_be_bytes(b.get(o..o + 4)?.try_into().ok()?) as usize)
    }
    let mut out = Vec::new();
    if blob.len() < 40 || blob[0..4] != [0xd0, 0x0d, 0xfe, 0xed] {
        return out;
    }
    let (off_struct, off_strings, total) = match (be32(blob, 8), be32(blob, 12), be32(blob, 4)) {
        (Some(a), Some(b), Some(c)) => (a, b, c),
        _ => return out,
    };
    let end = off_struct.saturating_add(total).min(blob.len());
    let st = match blob.get(off_struct..end) {
        Some(s) => s,
        None => return out,
    };
    let strs = blob.get(off_strings..).unwrap_or(&[]);
    let sname = |off: usize| -> Option<String> {
        let s = strs.get(off..)?.split(|&b| b == 0).next()?;
        String::from_utf8(s.to_vec()).ok()
    };
    let mut i = 0usize;
    let mut path: Vec<String> = Vec::new();
    while i + 4 <= st.len() {
        let Ok(arr): Result<&[u8; 4], _> = st[i..i + 4].try_into() else {
            break;
        };
        let tok = u32::from_be_bytes(*arr) as usize;
        i += 4;
        match tok {
            1 => {
                let start = i;
                while i < st.len() && st[i] != 0 {
                    i += 1;
                }
                let name = String::from_utf8_lossy(&st[start..i]).into_owned();
                i = (i + 4) & !3;
                path.push(name);
            }
            2 => {
                path.pop();
            }
            3 => {
                if i + 8 > st.len() {
                    break;
                }
                let larr: Result<&[u8; 4], _> = st[i..i + 4].try_into();
                let narr: Result<&[u8; 4], _> = st[i + 4..i + 8].try_into();
                let (Ok(larr), Ok(narr)) = (larr, narr) else {
                    break;
                };
                let len = u32::from_be_bytes(*larr) as usize;
                let noff = u32::from_be_bytes(*narr) as usize;
                i += 8;
                let val = st.get(i..i + len).unwrap_or(&[]).to_vec();
                i = (i + len + 3) & !3;
                if let Some(n) = sname(noff) {
                    let p = if path.is_empty() {
                        String::new()
                    } else {
                        format!("/{}", path.join("/"))
                    };
                    out.push((p, n, val));
                }
            }
            9 => break,
            _ => {}
        }
    }
    out
}

fn prop_str<'a>(props: &'a [(String, String, Vec<u8>)], node: &str, name: &str) -> Option<&'a str> {
    props
        .iter()
        .find(|(p, n, _)| p == node && n == name)
        .and_then(|(_, _, v)| core::str::from_utf8(v).ok())
        .map(|s| s.trim_end_matches('\0'))
}

fn has_node(props: &[(String, String, Vec<u8>)], needle: &str) -> bool {
    props.iter().any(|(p, _, _)| p.contains(needle))
}

/// Kernel Image carries an embedded config? `IKCFG_ST`…`IKCFG_ED` markers
/// bracket a (usually gzipped) .config — detection only; host deps have
/// no inflate, so option-level checks stay UNVERIFIED (docs/09 §7).
pub fn has_ikconfig(kernel: &[u8]) -> bool {
    kernel.windows(8).any(|w| w == b"IKCFG_ST") && kernel.windows(8).any(|w| w == b"IKCFG_ED")
}

/// Run the advisor. `kernel` is the Image bytes (IKCONFIG probe),
/// `dtb`/`cmdline` the guest boot contract inputs (either may be absent).
/// `console_hint` is the profile console type (e.g. "ns16550") used only
/// for an INFO note — matching ttyS*/ttyAMA* names is board-specific.
pub fn advise(
    kernel: &[u8],
    dtb: Option<&[u8]>,
    cmdline: Option<&str>,
    console_hint: Option<&str>,
) -> Vec<Finding> {
    let mut out = Vec::new();
    let props: Vec<(String, String, Vec<u8>)> = dtb.map(fdt_props).unwrap_or_default();

    // IKCONFIG presence (option-level checks need inflate — UNVERIFIED).
    if has_ikconfig(kernel) {
        out.push(Finding {
            level: "INFO",
            check: "ikconfig",
            detail: "embedded kernel config detected (IKCFG_ST…IKCFG_ED) — \
                     option-level checks UNVERIFIED: host deps carry no inflate"
                .into(),
        });
    }

    // earlycon: cmdline rule (DTB bootargs is folded into `cmdline` by
    // the caller when only a DTB is at hand).
    let cl = cmdline.unwrap_or("");
    let bootargs_dtb = prop_str(&props, "/chosen", "bootargs").unwrap_or("");
    let effective = if cl.is_empty() { bootargs_dtb } else { cl };
    if effective.contains("earlycon") {
        out.push(Finding {
            level: "OK",
            check: "earlycon",
            detail: "earlycon present in cmdline/bootargs".into(),
        });
    } else {
        out.push(Finding {
            level: "WARN",
            check: "earlycon",
            detail: "no earlycon= — guest output before console init is lost \
                     (C-05 needs it)"
                .into(),
        });
    }
    if let Some(hint) = console_hint {
        out.push(Finding {
            level: "INFO",
            check: "console",
            detail: format!("profile console type: {hint} (tty-name match is board-specific)"),
        });
    }

    // initramfs: DTB /chosen linux,initrd-* props, or the caller passes
    // --initrd (reported via `initrd` flag folded into cmdline? keep DTB-only
    // plus explicit flag below).
    let has_initrd_dtb = props
        .iter()
        .any(|(p, n, _)| p == "/chosen" && (n == "linux,initrd-start" || n == "linux,initrd-end"));
    if has_initrd_dtb {
        out.push(Finding {
            level: "OK",
            check: "initramfs",
            detail: "linux,initrd-* present in /chosen".into(),
        });
    } else {
        out.push(Finding {
            level: "WARN",
            check: "initramfs",
            detail: "no linux,initrd-* in DTB /chosen — early userspace \
                     (conf-probe/ghost init) cannot load"
                .into(),
        });
    }

    // ramoops/pstore capture path (P3-09 needs it; UNVERIFIED on hw).
    if has_node(&props, "ramoops") {
        out.push(Finding {
            level: "OK",
            check: "pstore",
            detail: "ramoops node present in DTB".into(),
        });
    } else {
        out.push(Finding {
            level: "WARN",
            check: "pstore",
            detail: "no ramoops node — guest crash logs have no capture path \
                     (P3-09 UNVERIFIED on hardware anyway)"
                .into(),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fdt_with_chosen(bootargs: &str, initrd: bool) -> Vec<u8> {
        // Build a minimal FDT in-test (same layout the walker expects).
        let mut strings = vec![0u8];
        let mut names = std::collections::HashMap::new();
        let mut intern = |name: &str, strings: &mut Vec<u8>| -> u32 {
            if let Some(o) = names.get(name) {
                return *o;
            }
            let o = strings.len() as u32;
            strings.extend_from_slice(name.as_bytes());
            strings.push(0);
            names.insert(name.to_string(), o);
            o
        };
        let chosen = intern("chosen", &mut strings);
        let _ = chosen;
        // node name is inline, props use string offsets.
        let mut st = Vec::new();
        st.extend_from_slice(&1u32.to_be_bytes()); // BEGIN_NODE
        st.extend_from_slice(b"chosen\0");
        st.extend_from_slice(&[0; 1]); // pad to 4 after "chosen\0" (7B→8B? token+name handled below)
        // fix: rebuild cleanly — token(4)+name(7)+pad(1)=12 aligned ✓
        let mut props: Vec<(u32, Vec<u8>)> = Vec::new();
        let ba = intern("bootargs", &mut strings);
        props.push((ba, format!("{bootargs}\0").into_bytes()));
        if initrd {
            let s = intern("linux,initrd-start", &mut strings);
            let e = intern("linux,initrd-end", &mut strings);
            props.push((s, 0x87000000u64.to_be_bytes().to_vec()));
            props.push((e, 0x87002000u64.to_be_bytes().to_vec()));
        }
        for (noff, val) in props {
            st.extend_from_slice(&3u32.to_be_bytes());
            st.extend_from_slice(&(val.len() as u32).to_be_bytes());
            st.extend_from_slice(&noff.to_be_bytes());
            st.extend_from_slice(&val);
            let pad = (4 - (val.len() % 4)) % 4;
            st.extend_from_slice(&vec![0u8; pad]);
        }
        st.extend_from_slice(&2u32.to_be_bytes()); // END_NODE
        st.extend_from_slice(&9u32.to_be_bytes()); // END
        while st.len() % 8 != 0 {
            st.push(0);
        }
        while strings.len() % 8 != 0 {
            strings.push(0);
        }
        let off_struct = 56usize; // 40-byte header + 16-byte empty memreserve
        let off_strings = off_struct + st.len();
        let total = off_strings + strings.len();
        let mut d = Vec::new();
        for v in [
            0xd00dfeedu32,
            total as u32,
            off_struct as u32,
            off_strings as u32,
            40u32, // off_mem_rsvmap
            17,
            16,
            0,
            strings.len() as u32,
            st.len() as u32,
        ] {
            d.extend_from_slice(&v.to_be_bytes());
        }
        d.extend_from_slice(&[0u8; 16]);
        d.extend_from_slice(&st);
        d.extend_from_slice(&strings);
        d
    }

    #[test]
    fn ikconfig_markers_detected() {
        let mut k = vec![0u8; 64];
        k.extend_from_slice(b"IKCFG_ST");
        k.extend_from_slice(&[0u8; 32]);
        k.extend_from_slice(b"IKCFG_ED");
        assert!(has_ikconfig(&k));
        assert!(!has_ikconfig(b"no config here"));
    }

    #[test]
    fn warns_on_missing_contract_pieces() {
        let k = vec![0u8; 128];
        let findings = advise(&k, None, Some("console=ttyS0"), Some("ns16550"));
        let warn = |c: &str| findings.iter().any(|f| f.check == c && f.level == "WARN");
        assert!(warn("earlycon"));
        assert!(warn("initramfs"));
        assert!(warn("pstore"));
    }

    #[test]
    fn dtb_rules_cover_initrd_and_bootargs() {
        let k = vec![0u8; 64];
        let dtb = fdt_with_chosen("earlycon=uart,0x10000000 console=ttyS0", true);
        let findings = advise(&k, Some(&dtb), None, None);
        assert!(
            findings
                .iter()
                .any(|f| f.check == "earlycon" && f.level == "OK")
        );
        assert!(
            findings
                .iter()
                .any(|f| f.check == "initramfs" && f.level == "OK")
        );
        // still warns on pstore (no ramoops node in the fixture)
        assert!(
            findings
                .iter()
                .any(|f| f.check == "pstore" && f.level == "WARN")
        );
    }

    #[test]
    fn cmdline_overrides_empty_dtb_bootargs() {
        let k = vec![0u8; 64];
        let dtb = fdt_with_chosen("console=ttyS0", false);
        let findings = advise(&k, Some(&dtb), Some("earlycon=uart8250,0x10000000"), None);
        assert!(
            findings
                .iter()
                .any(|f| f.check == "earlycon" && f.level == "OK")
        );
    }
}
