//! `.glp` binary codec — docs/10-design-decisions.md draft (resolves, pending acceptance).
//!
//! Format: `GLP` magic + format version + canonical TLV serialization of the
//! profile document IR + CRC32C trailer. The TLV is deterministic (fields in
//! document order), fuzzable, and carries `profile_version` inside the
//! document so the firmware can reject unknown schema versions. Compression
//! (LZ4, docs/10-design-decisions.md) may wrap the body once the dependency is vetted.

use crate::error::ProfileError;
use crate::types::Profile;
use crate::value::Value;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

/// `.glp` magic.
pub const MAGIC: [u8; 3] = *b"GLP";
/// On-disk format version.
pub const FORMAT_VERSION: u8 = 1;

const T_STR: u8 = 1;
const T_INT: u8 = 2;
const T_BOOL: u8 = 3;
const T_PERCENT: u8 = 4;
const T_SIZE: u8 = 5;
const T_MAP: u8 = 6;
const T_SEQ: u8 = 7;

type R<T> = Result<T, ProfileError>;

// ------------------------------------------------------------------ CRC32C
// Duplicated in-tree (docs/04-development.md keeps logic crates independent); the
// algorithm is small, standard and fully specified.

const POLY: u32 = 0x82F6_3B78;
const CRC_INIT: u32 = 0xFFFF_FFFF;

const fn build_tables() -> [[u32; 256]; 8] {
    let mut tables = [[0u32; 256]; 8];
    let mut i = 0usize;
    while i < 256 {
        let mut crc = i as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ POLY
            } else {
                crc >> 1
            };
            bit += 1;
        }
        tables[0][i] = crc;
        i += 1;
    }
    // tables[k][i] = CRC of byte `i` followed by k zero bytes.
    let mut k = 1usize;
    while k < 8 {
        let mut i = 0usize;
        while i < 256 {
            let prev = tables[k - 1][i];
            tables[k][i] = (prev >> 8) ^ tables[0][(prev & 0xFF) as usize];
            i += 1;
        }
        k += 1;
    }
    tables
}

static TABLES: [[u32; 256]; 8] = build_tables();

fn crc32c(data: &[u8]) -> u32 {
    let mut crc = CRC_INIT;
    let (chunks, rem) = data.as_chunks::<8>();
    for c in chunks {
        let y = (crc as u64) ^ u64::from_le_bytes(*c);
        crc = TABLES[7][(y & 0xFF) as usize]
            ^ TABLES[6][((y >> 8) & 0xFF) as usize]
            ^ TABLES[5][((y >> 16) & 0xFF) as usize]
            ^ TABLES[4][((y >> 24) & 0xFF) as usize]
            ^ TABLES[3][((y >> 32) & 0xFF) as usize]
            ^ TABLES[2][((y >> 40) & 0xFF) as usize]
            ^ TABLES[1][((y >> 48) & 0xFF) as usize]
            ^ TABLES[0][(y >> 56) as usize];
    }
    for &b in rem {
        crc = TABLES[0][((crc ^ b as u32) & 0xFF) as usize] ^ (crc >> 8);
    }
    crc ^ CRC_INIT
}

// ------------------------------------------------------------------ encode

/// Encode a profile into the `.glp` binary form.
pub fn encode(p: &Profile) -> R<Vec<u8>> {
    let root = to_value(p);
    let mut body = Vec::new();
    encode_value(&root, &mut body);
    let mut out = Vec::with_capacity(body.len() + 8);
    out.extend_from_slice(&MAGIC);
    out.push(FORMAT_VERSION);
    out.extend_from_slice(&body);
    let crc = crc32c(&out);
    out.extend_from_slice(&crc.to_le_bytes());
    Ok(out)
}

fn encode_value(v: &Value, out: &mut Vec<u8>) {
    match v {
        Value::Str(s) => {
            out.push(T_STR);
            out.extend_from_slice(&(s.len() as u32).to_le_bytes());
            out.extend_from_slice(s.as_bytes());
        }
        Value::Int(n) => {
            out.push(T_INT);
            out.extend_from_slice(&n.to_le_bytes());
        }
        Value::Bool(b) => {
            out.push(T_BOOL);
            out.push(*b as u8);
        }
        Value::Percent(p) => {
            out.push(T_PERCENT);
            out.push(*p);
        }
        Value::Size(n) => {
            out.push(T_SIZE);
            out.extend_from_slice(&n.to_le_bytes());
        }
        Value::Map(m) => {
            out.push(T_MAP);
            out.extend_from_slice(&(m.len() as u32).to_le_bytes());
            for (k, v) in m {
                out.extend_from_slice(&(k.len() as u16).to_le_bytes());
                out.extend_from_slice(k.as_bytes());
                encode_value(v, out);
            }
        }
        Value::Seq(s) => {
            out.push(T_SEQ);
            out.extend_from_slice(&(s.len() as u32).to_le_bytes());
            for v in s {
                encode_value(v, out);
            }
        }
    }
}

// ------------------------------------------------------------------ decode

/// Decode a `.glp` blob back into a typed profile (schema rules re-run).
pub fn decode(blob: &[u8]) -> R<Profile> {
    if blob.len() < 12 {
        return Err(glp_err("too short"));
    }
    if blob[0..3] != MAGIC {
        return Err(glp_err("bad magic"));
    }
    if blob[3] != FORMAT_VERSION {
        return Err(glp_err("unsupported format version"));
    }
    let body_len = blob.len() - 4;
    let stored = u32::from_le_bytes(
        <[u8; 4]>::try_from(&blob[body_len..]).map_err(|_| glp_err("truncated"))?,
    );
    if stored != crc32c(&blob[..body_len]) {
        return Err(glp_err("crc mismatch"));
    }
    let mut pos = 4usize;
    let root = decode_value(&blob[..body_len], &mut pos)?;
    if pos != body_len {
        return Err(glp_err("trailing bytes"));
    }
    Profile::from_value(&root, Vec::new())
}

fn glp_err(m: &'static str) -> ProfileError {
    ProfileError::BadValue {
        path: String::from("glp"),
        message: String::from(m),
    }
}

fn take_u8(buf: &[u8], pos: &mut usize) -> R<u8> {
    let b = *buf.get(*pos).ok_or_else(|| glp_err("truncated"))?;
    *pos += 1;
    Ok(b)
}

fn take_slice<'a>(buf: &'a [u8], pos: &mut usize, n: usize) -> R<&'a [u8]> {
    let s = buf
        .get(*pos..*pos + n)
        .ok_or_else(|| glp_err("truncated"))?;
    *pos += n;
    Ok(s)
}

fn take_u32(buf: &[u8], pos: &mut usize) -> R<u32> {
    let b = take_slice(buf, pos, 4)?;
    Ok(u32::from_le_bytes(
        <[u8; 4]>::try_from(b).map_err(|_| glp_err("truncated"))?,
    ))
}

fn take_u64(buf: &[u8], pos: &mut usize) -> R<u64> {
    let b = take_slice(buf, pos, 8)?;
    Ok(u64::from_le_bytes(
        <[u8; 8]>::try_from(b).map_err(|_| glp_err("truncated"))?,
    ))
}

fn take_u16(buf: &[u8], pos: &mut usize) -> R<u16> {
    let b = take_slice(buf, pos, 2)?;
    Ok(u16::from_le_bytes(
        <[u8; 2]>::try_from(b).map_err(|_| glp_err("truncated"))?,
    ))
}

fn decode_value(buf: &[u8], pos: &mut usize) -> R<Value> {
    match take_u8(buf, pos)? {
        T_STR => {
            let len = take_u32(buf, pos)? as usize;
            let bytes = take_slice(buf, pos, len)?;
            String::from_utf8(bytes.to_vec())
                .map(Value::Str)
                .map_err(|_| glp_err("invalid utf8 in string"))
        }
        T_INT => Ok(Value::Int(take_u64(buf, pos)?)),
        T_BOOL => match take_u8(buf, pos)? {
            0 => Ok(Value::Bool(false)),
            1 => Ok(Value::Bool(true)),
            _ => Err(glp_err("invalid bool")),
        },
        T_PERCENT => Ok(Value::Percent(take_u8(buf, pos)?)),
        T_SIZE => Ok(Value::Size(take_u64(buf, pos)?)),
        T_MAP => {
            let n = take_u32(buf, pos)? as usize;
            let mut m = Vec::with_capacity(n.min(4096));
            for _ in 0..n {
                let klen = take_u16(buf, pos)? as usize;
                let key = String::from_utf8(take_slice(buf, pos, klen)?.to_vec())
                    .map_err(|_| glp_err("invalid utf8 in key"))?;
                let v = decode_value(buf, pos)?;
                m.push((key, v));
            }
            Ok(Value::Map(m))
        }
        T_SEQ => {
            let n = take_u32(buf, pos)? as usize;
            let mut s = Vec::with_capacity(n.min(4096));
            for _ in 0..n {
                s.push(decode_value(buf, pos)?);
            }
            Ok(Value::Seq(s))
        }
        _ => Err(glp_err("unknown type tag")),
    }
}

// -------------------------------------------------------- Profile → IR

fn m(entries: Vec<(&str, Value)>) -> Value {
    Value::Map(
        entries
            .into_iter()
            .map(|(k, v)| (String::from(k), v))
            .collect(),
    )
}

fn s(v: &str) -> Value {
    Value::Str(String::from(v))
}

fn i(v: u64) -> Value {
    Value::Int(v)
}

fn b(v: bool) -> Value {
    Value::Bool(v)
}

/// Signed milli values ride as decimal strings; the loader accepts both.
fn milli(v: i32) -> Value {
    Value::Str(alloc::format!("{v}"))
}

/// Serialize a typed profile back to the document IR (canonical order).
pub fn to_value(p: &Profile) -> Value {
    let mut device = vec![
        ("name", s(&p.device.name)),
        ("vendor", s(&p.device.vendor)),
        ("soc", s(&p.device.soc)),
        ("arch", s(p.device.arch.as_str())),
    ];
    if let Some(h) = &p.device.hardware_id {
        device.push(("hardware_id", s(h)));
    }

    let mut ram = Vec::new();
    for r in &p.memory.ram {
        ram.push(m(vec![("base", i(r.base)), ("size", i(r.size))]));
    }
    let mut forbidden = Vec::new();
    for r in &p.memory.forbidden_ranges {
        let mut e = vec![("base", i(r.base)), ("size", i(r.size))];
        if let Some(why) = &r.why {
            e.push(("why", s(why)));
        }
        forbidden.push(m(e));
    }

    let mut console = vec![(
        "primary",
        m(vec![
            ("type", s(&p.console.primary.kind)),
            ("base", i(p.console.primary.base)),
            (
                "baud",
                p.console
                    .primary
                    .baud
                    .map(|x| i(x as u64))
                    .unwrap_or(Value::Str(String::new())),
            ),
            ("inherited", b(p.console.primary.inherited)),
        ]),
    )];
    if p.console.primary.baud.is_none() {
        // baud omitted: represent as absent for roundtrip fidelity
        if let Value::Map(cm) = &mut console[0].1 {
            cm.retain(|(k, _)| k != "baud");
        }
    }
    if let Some(fb) = &p.console.fallback {
        let mut fb_e = vec![("type", s(&fb.kind)), ("base", i(fb.base))];
        if let Some(bd) = fb.baud {
            fb_e.push(("baud", i(bd as u64)));
        }
        fb_e.push(("inherited", b(fb.inherited)));
        console.push(("fallback", m(fb_e)));
    }

    let mut storage = Vec::new();
    for st in &p.storage {
        let mut parts = Vec::new();
        for part in &st.partitions {
            parts.push(m(vec![
                ("name", s(&part.name)),
                ("role", s(part.role.as_str())),
                ("protected", b(part.protected)),
            ]));
        }
        let mut e = vec![
            ("id", s(&st.id)),
            ("type", s(st.kind.as_str())),
            ("internal", b(st.internal)),
            ("partitions", Value::Seq(parts)),
        ];
        if let Some(base) = st.base {
            e.push(("base", i(base)));
        }
        storage.push(m(e));
    }

    let mut ghost_e = vec![
        ("exposure", s(p.ghost.exposure.as_str())),
        (
            "guard_levels",
            Value::Seq(p.ghost.guard_levels.iter().map(|g| s(g.as_str())).collect()),
        ),
        ("ram_budget", Value::Percent(p.ghost.ram_budget_percent)),
        ("on_full", s(p.ghost.on_full.as_str())),
        ("compress", b(p.ghost.compress)),
        ("warm_reboot_survive", b(p.ghost.warm_reboot_survive)),
        (
            "verify_scope",
            Value::Seq(p.ghost.verify_scope.iter().map(|x| s(x)).collect()),
        ),
        (
            "export_snapshot",
            Value::Seq(
                p.ghost
                    .export_snapshot
                    .iter()
                    .map(|x| s(x.as_str()))
                    .collect(),
            ),
        ),
    ];
    if let Some(bs) = p.ghost.block_size {
        ghost_e.insert(2, ("block_size", i(bs)));
    }
    let ghost = m(ghost_e);

    let mut guard_e = vec![(
        "levels",
        Value::Seq(p.guard.levels.iter().map(|g| s(g.as_str())).collect()),
    )];
    let rules = &p.guard.dtb_rules;
    guard_e.push((
        "dtb_rules",
        m(vec![
            (
                "disable_nodes",
                Value::Seq(rules.disable_nodes.iter().map(|x| s(x)).collect()),
            ),
            (
                "remove_aliases",
                Value::Seq(rules.remove_aliases.iter().map(|x| s(x)).collect()),
            ),
            (
                "add_reserved",
                Value::Seq(rules.add_reserved.iter().map(|x| s(x)).collect()),
            ),
        ]),
    ));
    if let Some(wp) = &p.guard.write_protect {
        guard_e.push(("write_protect", m(vec![("type", s(wp.as_str()))])));
    }
    if !p.guard.mmio_ranges.is_empty() {
        let ranges = p
            .guard
            .mmio_ranges
            .iter()
            .map(|r| {
                let mut e = vec![("base", i(r.base)), ("size", i(r.size))];
                if let Some(owner) = &r.owner {
                    e.push(("owner", s(owner)));
                }
                m(e)
            })
            .collect();
        guard_e.push(("mmio_ranges", Value::Seq(ranges)));
    }

    let mut risk = vec![
        (
            "forbidden",
            Value::Seq(p.risk_map.forbidden.iter().map(|x| s(x)).collect()),
        ),
        (
            "watch",
            Value::Seq(p.risk_map.watch.iter().map(|x| s(x)).collect()),
        ),
        (
            "safe",
            Value::Seq(p.risk_map.safe.iter().map(|x| s(x)).collect()),
        ),
    ];
    if let Some(reason) = &p.risk_map.forbidden_none_reason {
        risk.push(("forbidden_none_reason", s(reason)));
    }

    let allowlist = Value::Seq(
        p.hw_touch_allowlist
            .iter()
            .map(|r| {
                m(vec![
                    ("base", i(r.base)),
                    ("size", i(r.size)),
                    ("class", s(r.class.as_str())),
                    ("owner", s(&r.owner)),
                ])
            })
            .collect(),
    );

    let caps = m(vec![
        ("dram_retention", b(p.capabilities.dram_retention)),
        ("el2_available", b(p.capabilities.el2_available)),
        ("wp_temporary", b(p.capabilities.wp_temporary)),
        ("usb_gadget", b(p.capabilities.usb_gadget)),
        ("iommu", b(p.capabilities.iommu)),
        ("watchdog", b(p.capabilities.watchdog)),
        ("rng", b(p.capabilities.rng)),
        ("clock", b(p.capabilities.clock)),
        ("irq", b(p.capabilities.irq)),
    ]);

    let mut root: Vec<(&str, Value)> = vec![
        ("profile_version", i(p.profile_version as u64)),
        ("device", m(device)),
        ("maturity", s(p.maturity.as_str())),
        (
            "entry",
            m(vec![
                ("load_addr", i(p.entry.load_addr)),
                ("el", s(p.entry.el.as_str())),
                ("dtb_in_x0", b(p.entry.dtb_in_x0)),
                ("mmu_on_entry", s(p.entry.mmu_on_entry.as_str())),
            ]),
        ),
        (
            "memory",
            m(vec![
                ("ram", Value::Seq(ram)),
                ("forbidden_ranges", Value::Seq(forbidden)),
                (
                    "image_addrs",
                    m(vec![
                        ("kernel", i(p.memory.image_addrs.kernel)),
                        ("dtb", i(p.memory.image_addrs.dtb)),
                        ("initrd", i(p.memory.image_addrs.initrd)),
                    ]),
                ),
            ]),
        ),
        ("console", m(console)),
        ("storage", Value::Seq(storage)),
        ("ghost", ghost),
        ("guard", m(guard_e)),
        ("risk_map", m(risk)),
        ("hw_touch_allowlist", allowlist),
        (
            "link",
            m(vec![(
                "order",
                Value::Seq(p.link.order.iter().map(|x| s(x.as_str())).collect()),
            )]),
        ),
        ("capabilities", caps),
    ];

    if let Some(h) = &p.handoff {
        let mut presets = Vec::new();
        for (k, v) in &h.cmdline_presets {
            presets.push((k.as_str().to_string(), s(v)));
        }
        let mut e = vec![
            (
                "dt_overlays",
                Value::Seq(h.dt_overlays.iter().map(|x| s(x)).collect()),
            ),
            ("cmdline_presets", Value::Map(presets.into_iter().collect())),
        ];
        if let Some(el) = &h.el_for_guest {
            e.insert(0, ("el_for_guest", s(el.as_str())));
        }
        root.push(("handoff", m(e)));
    }

    if !p.sensors.is_empty() {
        let sensors = p
            .sensors
            .iter()
            .map(|sn| {
                let mut e = vec![("id", s(&sn.id)), ("kind", s(sn.kind.as_str()))];
                if let Some(base) = sn.base {
                    e.push(("base", i(base)));
                }
                if let Some(v) = sn.max_milli {
                    e.push(("max_milli", milli(v)));
                }
                if let Some(v) = sn.min_milli {
                    e.push(("min_milli", milli(v)));
                }
                m(e)
            })
            .collect();
        root.push(("sensors", Value::Seq(sensors)));
    }

    if !p.quirks.is_empty() {
        root.push((
            "quirks",
            Value::Seq(p.quirks.iter().map(|x| s(x)).collect()),
        ));
    }
    if let Some(h) = p.headless {
        root.push(("headless", b(h)));
    }
    if let Some(d) = &p.display {
        let mut flush_e = vec![("type", s(d.flush.kind.as_str()))];
        if let Some(base) = d.flush.base {
            flush_e.push(("base", i(base)));
        }
        if let Some(size) = d.flush.size {
            flush_e.push(("size", i(size)));
        }
        root.push((
            "display",
            m(vec![
                (
                    "framebuffer",
                    m(vec![
                        ("base", i(d.framebuffer.base)),
                        ("width", i(d.framebuffer.width as u64)),
                        ("height", i(d.framebuffer.height as u64)),
                        ("stride", i(d.framebuffer.stride as u64)),
                        ("format", s(d.framebuffer.format.as_str())),
                    ]),
                ),
                ("flush", m(flush_e)),
            ]),
        ));
    }
    if let Some(inp) = &p.input {
        let mut keys = Vec::new();
        for (name, kc) in [
            ("vol_up", &inp.keys.vol_up),
            ("vol_down", &inp.keys.vol_down),
            ("power", &inp.keys.power),
        ] {
            if let Some(k) = kc {
                let mut e = vec![("type", s(k.kind.as_str()))];
                if let Some(base) = k.base {
                    e.push(("base", i(base)));
                }
                if let Some(pin) = k.pin {
                    e.push(("pin", i(pin as u64)));
                }
                e.push(("active_low", b(k.active_low)));
                if let Some(sid) = k.sid {
                    e.push(("sid", i(sid as u64)));
                }
                if let Some(addr) = k.addr {
                    e.push(("addr", i(addr)));
                }
                keys.push((String::from(name), m(e)));
            }
        }
        root.push(("input", m(vec![("keys", Value::Map(keys))])));
    }
    if let Some(bk) = &p.boot_key {
        let mut e = vec![
            ("key", s(&bk.key)),
            ("timeout_ms", i(bk.timeout_ms as u64)),
            ("detect_held", b(bk.detect_held)),
            ("show_message", b(bk.show_message)),
        ];
        if let Some(lang) = &bk.language {
            e.push(("language", s(lang)));
        }
        root.push(("boot_key", m(e)));
    }
    if let Some(inst) = &p.install {
        let mut e = vec![
            (
                "modes",
                Value::Seq(inst.modes.iter().map(|x| s(x.as_str())).collect()),
            ),
            (
                "allowed_partitions",
                Value::Seq(inst.allowed_partitions.iter().map(|x| s(x)).collect()),
            ),
            (
                "forbidden_partitions",
                Value::Seq(inst.forbidden_partitions.iter().map(|x| s(x)).collect()),
            ),
            (
                "known_stock_hashes",
                Value::Seq(inst.known_stock_hashes.iter().map(|x| s(x)).collect()),
            ),
        ];
        if let Some(sz) = inst.max_extra_size {
            e.push(("max_extra_size", i(sz)));
        }
        if let Some(bat) = inst.min_battery_percent {
            e.push(("min_battery_percent", i(bat as u64)));
        }
        root.push(("install", m(e)));
    }
    if let Some(bi) = &p.boot_image {
        let mut e = vec![(
            "header_versions",
            Value::Seq(bi.header_versions.iter().map(|x| i(*x as u64)).collect()),
        )];
        if let Some(v) = &bi.kernel_in {
            e.push(("kernel_in", s(v)));
        }
        if let Some(v) = &bi.dtb_in {
            e.push(("dtb_in", s(v)));
        }
        if let Some(v) = &bi.ramdisk_in {
            e.push(("ramdisk_in", s(v)));
        }
        root.push(("boot_image", m(e)));
    }
    if let Some(ui) = &p.ui {
        let mut e = vec![
            ("default_language", s(&ui.default_language)),
            ("rtl", b(ui.rtl)),
            ("reduced_motion", b(ui.reduced_motion)),
        ];
        if let Some(t) = &ui.theme {
            e.push(("theme", s(t.as_str())));
        }
        if let Some(a) = &ui.accent {
            e.push(("accent", s(a)));
        }
        root.push(("ui", m(e)));
    }

    Value::Map(
        root.into_iter()
            .map(|(k, v)| (String::from(k), v))
            .collect(),
    )
}
