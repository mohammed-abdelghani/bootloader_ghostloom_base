//! `sim-device.yaml` loader (docs/10-design-decisions.md): the host-side device/simulator
//! description — which emulator binary, machine args, payload format and
//! staged addresses a device needs. Data-only; `xtask qemu`/`conformance`
//! read it instead of hard-coding per-board flags ( for host tools).

use gl_profile::value::Value;
use std::path::Path;

/// How the firmware payload reaches the emulator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PayloadFmt {
    /// ELF `-kernel` (QEMU loads by p_vaddr).
    Elf,
    /// Raw Image/binary at `entry.load_addr`.
    Bin,
}

/// QEMU-backed device description.
#[derive(Debug, Clone)]
pub struct SimSpec {
    /// `qemu` today; `software` devices are driven by `gl-simdev` instead.
    pub kind: String,
    pub qemu_binary: String,
    pub machine: String,
    pub cpu: String,
    pub memory: String,
    pub smp: String,
    pub payload: PayloadFmt,
    /// Address where the machine DTB is staged via a loader device when the
    /// payload handover gives no DTB pointer (aarch64 ELF -kernel path).
    /// `None` = the emulator provides the DTB itself (riscv64 -kernel).
    pub staged_dtb_addr: Option<u64>,
    /// `-machine <m>,dumpdtb` is supported (needed for staged DTB).
    pub dumpdtb: bool,
    /// Ghost-blk backing image load address (`--el2` path only).
    pub ghost_backing_addr: Option<u64>,
    /// Extra emulator args appended verbatim (e.g. `-device virtio-...`).
    pub extra_args: Vec<String>,
    /// Block-device backing images referenced by `extra_args` (`-drive
    /// file=...`): materialized as sparse files before every spawn so a
    /// fresh checkout or `cargo clean` never breaks the boot.
    pub block_images: Vec<BlockImage>,
}

/// One backing image `extra_args` expects on disk.
#[derive(Debug, Clone)]
pub struct BlockImage {
    pub file: String,
    /// Size in bytes (sparse allocation).
    pub size: u64,
}

fn get<'a>(m: &'a [(String, Value)], key: &str) -> Option<&'a Value> {
    m.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

fn as_str(v: &Value) -> Option<&str> {
    match v {
        Value::Str(s) => Some(s.as_str()),
        _ => None,
    }
}

fn as_u64(v: &Value) -> Option<u64> {
    match v {
        Value::Int(n) => Some(*n),
        Value::Size(n) => Some(*n),
        _ => None,
    }
}

fn req_str(m: &[(String, Value)], key: &str, path: &str) -> Result<String, String> {
    get(m, key)
        .and_then(as_str)
        .map(str::to_string)
        .ok_or_else(|| format!("{path}: missing/invalid '{key}'"))
}

fn opt_u64(m: &[(String, Value)], key: &str) -> Option<u64> {
    get(m, key).and_then(as_u64)
}

/// Load `boards/<board>/sim-device.yaml`. Returns `Ok(None)` when the file
/// does not exist (device has no simulator description — `xtask qemu`
/// refuses, `conformance` falls back to firmware-only checks).
pub fn load(board: &str) -> Result<Option<SimSpec>, String> {
    let path = format!("boards/{board}/sim-device.yaml");
    let p = Path::new(&path);
    if !p.exists() {
        return Ok(None);
    }
    let src = std::fs::read_to_string(p).map_err(|e| format!("read {path}: {e}"))?;
    let parsed = gl_profile::yaml::parse(&src).map_err(|e| format!("parse {path}: {e}"))?;
    let root = parsed
        .root
        .as_map()
        .ok_or_else(|| format!("{path}: root is not a map"))?;
    let kind = req_str(root, "kind", &path)?;
    if kind != "qemu" {
        // `software` devices run under gl-simdev — no QEMU spec here.
        return Ok(Some(SimSpec {
            kind,
            qemu_binary: String::new(),
            machine: String::new(),
            cpu: String::new(),
            memory: String::new(),
            smp: String::new(),
            payload: PayloadFmt::Elf,
            staged_dtb_addr: None,
            dumpdtb: false,
            ghost_backing_addr: None,
            extra_args: Vec::new(),
            block_images: Vec::new(),
        }));
    }
    let qemu = get(root, "qemu")
        .and_then(Value::as_map)
        .ok_or_else(|| format!("{path}: missing 'qemu' map"))?;
    let payload = match req_str(qemu, "payload", &path)?.as_str() {
        "elf" => PayloadFmt::Elf,
        "bin" => PayloadFmt::Bin,
        other => return Err(format!("{path}: unknown payload '{other}'")),
    };
    let extra_args = get(qemu, "extra_args")
        .and_then(Value::as_seq)
        .map(|s| {
            s.iter()
                .filter_map(|v| as_str(v).map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let block_images = get(qemu, "block_images")
        .and_then(Value::as_seq)
        .map(|s| {
            s.iter()
                .filter_map(|v| {
                    let m = v.as_map()?;
                    let file = as_str(get(m, "file")?)?.to_string();
                    let size = as_u64(get(m, "size")?)?;
                    Some(BlockImage { file, size })
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(Some(SimSpec {
        kind,
        qemu_binary: req_str(qemu, "binary", &path)?,
        machine: req_str(qemu, "machine", &path)?,
        cpu: req_str(qemu, "cpu", &path)?,
        memory: req_str(qemu, "memory", &path)?,
        smp: req_str(qemu, "smp", &path)?,
        payload,
        staged_dtb_addr: opt_u64(qemu, "staged_dtb_addr"),
        dumpdtb: get(qemu, "dumpdtb").is_some_and(|v| matches!(v, Value::Bool(true))),
        ghost_backing_addr: opt_u64(qemu, "ghost_backing_addr"),
        extra_args,
        block_images,
    }))
}

/// Create every `block_images` file that is missing (sparse, deterministic
/// zeros — the conformance tamper test flips bytes itself). Existing files
/// are left alone so a tampered image is never silently healed mid-run.
pub fn materialize_block_images(spec: &SimSpec) -> Result<(), String> {
    for img in &spec.block_images {
        let p = Path::new(&img.file);
        if p.exists() {
            continue;
        }
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
        }
        let f = std::fs::File::create(p).map_err(|e| format!("create {}: {e}", img.file))?;
        f.set_len(img.size)
            .map_err(|e| format!("size {}: {e}", img.file))?;
    }
    Ok(())
}
