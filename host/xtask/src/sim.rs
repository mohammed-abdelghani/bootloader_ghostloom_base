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
    parse(&src, &path).map(Some)
}

/// Parse `sim-device.yaml` source (`path` only feeds error messages).
fn parse(src: &str, path: &str) -> Result<SimSpec, String> {
    let parsed = gl_profile::yaml::parse(src).map_err(|e| format!("parse {path}: {e}"))?;
    let root = parsed
        .root
        .as_map()
        .ok_or_else(|| format!("{path}: root is not a map"))?;
    let kind = req_str(root, "kind", path)?;
    if kind != "qemu" {
        // `software` devices run under gl-simdev — no QEMU spec here.
        return Ok(SimSpec {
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
        });
    }
    let qemu = get(root, "qemu")
        .and_then(Value::as_map)
        .ok_or_else(|| format!("{path}: missing 'qemu' map"))?;
    let payload = match req_str(qemu, "payload", path)?.as_str() {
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
    Ok(SimSpec {
        kind,
        qemu_binary: req_str(qemu, "binary", path)?,
        machine: req_str(qemu, "machine", path)?,
        cpu: req_str(qemu, "cpu", path)?,
        memory: req_str(qemu, "memory", path)?,
        smp: req_str(qemu, "smp", path)?,
        payload,
        staged_dtb_addr: opt_u64(qemu, "staged_dtb_addr"),
        dumpdtb: get(qemu, "dumpdtb").is_some_and(|v| matches!(v, Value::Bool(true))),
        ghost_backing_addr: opt_u64(qemu, "ghost_backing_addr"),
        extra_args,
        block_images,
    })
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    /// cargo test runs with cwd = the package dir; `load()` paths are
    /// repo-relative, so fs tests chdir to the repo root (anchored at the
    /// manifest dir — works from any invocation cwd).
    fn at_repo_root() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .canonicalize()
            .unwrap();
        std::env::set_current_dir(root).unwrap();
    }

    fn tmpdir(tag: &str) -> std::path::PathBuf {
        static N: AtomicU64 = AtomicU64::new(0);
        let d = std::env::temp_dir().join(format!(
            "xtask-sim-test-{}-{tag}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn qemu_yaml(extra: &str) -> String {
        format!(
            r#"kind: qemu
qemu:
  binary: qemu-system-aarch64
  machine: virt
  cpu: cortex-a57
  memory: 1024M
  smp: "1"
{extra}"#
        )
    }

    #[test]
    fn load_missing_file_is_none() {
        at_repo_root();
        assert!(load("no-such-board").unwrap().is_none());
    }

    #[test]
    fn load_real_qemu_board() {
        at_repo_root();
        let s = load("qemu-virt-aarch64").unwrap().unwrap();
        assert_eq!(s.kind, "qemu");
        assert_eq!(s.qemu_binary, "qemu-system-aarch64");
        assert_eq!(s.machine, "virt");
        assert_eq!(s.payload, PayloadFmt::Elf);
        assert_eq!(s.staged_dtb_addr, Some(0x4800_0000));
        assert!(s.dumpdtb);
        assert_eq!(s.ghost_backing_addr, Some(0x6000_0000));
        assert_eq!(s.block_images.len(), 1);
        assert_eq!(s.block_images[0].size, 8 * 1024 * 1024);
        assert!(s.extra_args.iter().any(|a| a.contains("virtio-blk-device")));
    }

    #[test]
    fn load_software_board_yields_stub_spec() {
        at_repo_root();
        let s = load("sim-usb-cdc").unwrap().unwrap();
        assert_eq!(s.kind, "software");
        // No QEMU fields are populated for software devices.
        assert!(s.qemu_binary.is_empty());
        assert!(s.extra_args.is_empty());
        assert!(s.block_images.is_empty());
    }

    #[test]
    fn parse_qemu_minimal_and_optional_fields() {
        let s = parse(&qemu_yaml("  payload: elf\n"), "t.yaml").unwrap();
        assert_eq!(s.payload, PayloadFmt::Elf);
        assert_eq!(s.staged_dtb_addr, None);
        assert!(!s.dumpdtb);
        assert!(s.extra_args.is_empty());
        assert!(s.block_images.is_empty());

        let s = parse(
            &qemu_yaml(
                r#"  payload: bin
  staged_dtb_addr: 0x1000
  dumpdtb: true
  extra_args: ["-device", "loader,file=x"]
  block_images:
    - {file: img0, size: 4096}
"#,
            ),
            "t.yaml",
        )
        .unwrap();
        assert_eq!(s.payload, PayloadFmt::Bin);
        assert_eq!(s.staged_dtb_addr, Some(0x1000));
        assert!(s.dumpdtb);
        assert_eq!(s.extra_args, ["-device", "loader,file=x"]);
        assert_eq!(s.block_images.len(), 1);
        assert_eq!(s.block_images[0].file, "img0");
        assert_eq!(s.block_images[0].size, 4096);
    }

    #[test]
    fn parse_rejects_bad_docs() {
        // The yaml parser is lenient with scalar quoting — doc-shape
        // errors are what `parse` must reject.
        assert!(parse("a: [1,\n", "t.yaml").is_err());
        assert!(parse("- a\n- seq\n", "t.yaml").is_err());
        // Missing kind.
        assert!(parse("qemu: {}\n", "t.yaml").is_err());
        // qemu kind without the qemu map.
        assert!(parse("kind: qemu\n", "t.yaml").is_err());
        // Unknown payload format.
        assert!(parse(&qemu_yaml("  payload: hex\n"), "t.yaml").is_err());
        // Missing required qemu fields.
        assert!(parse("kind: qemu\nqemu: {binary: qemu}\n", "t.yaml").is_err());
    }

    #[test]
    fn materialize_creates_sparse_and_preserves_existing() {
        let dir = tmpdir("mat");
        let fresh = dir.join("nested/deep/img.bin");
        let kept = dir.join("kept.bin");
        std::fs::write(&kept, b"do-not-touch").unwrap();
        let spec = SimSpec {
            kind: "qemu".into(),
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
            block_images: vec![
                BlockImage {
                    file: fresh.to_string_lossy().into_owned(),
                    size: 1 << 20,
                },
                BlockImage {
                    file: kept.to_string_lossy().into_owned(),
                    size: 1 << 30, // would grow it — must NOT touch existing
                },
            ],
        };
        materialize_block_images(&spec).unwrap();
        assert_eq!(
            std::fs::metadata(&fresh).unwrap().len(),
            1 << 20,
            "missing image created at declared size"
        );
        // Existing file is left alone (a tampered image is never healed).
        assert_eq!(std::fs::read(&kept).unwrap(), b"do-not-touch");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
