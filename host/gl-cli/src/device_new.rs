//! `gl device new <name> [--kind software|qemu]` (docs/10-design-decisions.md): scaffold a
//! GhostLoom *device* — the data-only unit the whole system is built
//! around (profile + simulator description + conformance overrides).
//!
//! - `software` (default): a `gl-simdev` device — profile.yaml +
//!   sim-device.yaml + tests/conformance.yaml only. No Rust code at all:
//!   this is the Porting Proof path (docs/05-device-porting.md).
//! - `qemu`: additionally emits the firmware skeleton (Cargo.toml,
//!   src/lib.rs BSP stub, linker.ld) for a device that runs the real
//!   payload under QEMU.

use std::path::Path;

use crate::new_board::valid_name;

const SOFTWARE_PROFILE: &str = r#"# Device Profile — <NAME> (scaffolded by `gl device new`).
# Software-simulated device: every concrete fact is ASSUMED/UNVERIFIED —
# see docs/05-device-porting.md before claiming anything real.
profile_version: 1
device: {name: NAME, vendor: VENDOR, soc: SOC, arch: ARCH}
maturity: experimental
entry:
  load_addr: 0x40080000      # ASSUMED — adjust to the real boot contract
  el: EL1
  dtb_in_x0: true
  mmu_on_entry: disabled
memory:
  ram: [{base: 0x40000000, size: 256MiB}]            # ASSUMED
  image_addrs: {kernel: 0x48000000, dtb: 0x4a000000, initrd: 0x4c000000}
console:
  # `type: none` = headless device (usb-cdc/net link only). For a UART
  # console use {type: ns16550|pl011, base: 0x…, baud: 115200, inherited: true}.
  primary: {type: none, base: 0x0}
storage: []
ghost:
  exposure: M0
  guard_levels: []
  ram_budget: 0%
  on_full: snapshot-abort
  verify_scope: []
  export_snapshot: []
guard:
  levels: []
  mmio_ranges: []
  dtb_rules:
    disable_nodes: []
risk_map:
  forbidden: []
  forbidden_none_reason: "simulated device: no fuses, OTP, RPMB or calibration data"
  watch: []
  safe: [usb-cdc]
hw_touch_allowlist: []
link: {order: [usb-cdc]}
capabilities:
  dram_retention: false
  el2_available: false
  wp_temporary: false
  usb_gadget: true
  iommu: false
  watchdog: false
  rng: false
  clock: false
  irq: false
"#;

const SOFTWARE_SIM: &str = r#"# sim-device.yaml — <NAME> (docs/10-design-decisions.md). kind: software runs
# under `gl-simdev`; the usb-cdc link is a TCP endpoint on the host.
kind: software
listen: "127.0.0.1:PORT"
console: none        # none | stderr — where device Console output goes
sessions: 4          # max GL-Link sessions before gl-simdev exits
faults: {}           # drop_after_rx_bytes: N → disconnect-mid-upload fault
"#;

const QEMU_SIM: &str = r#"# sim-device.yaml — <NAME> (docs/10-design-decisions.md). kind: qemu runs the
# real firmware payload under the emulator below; fields mirror
# boards/qemu-virt-aarch64/sim-device.yaml — verify every value against
# `qemu-system-<arch> -M <machine>,dumpdtb` before trusting it ().
kind: qemu
qemu:
  binary: QEMU_BINARY      # e.g. qemu-system-aarch64 / qemu-system-riscv64
  machine: MACHINE         # e.g. virt
  cpu: CPU                 # e.g. cortex-a57 / rv64
  memory: 128M
  smp: "1"
  payload: elf             # elf | bin
  dumpdtb: true
  staged_dtb_addr: 0x0     # set when the payload gets no DTB pointer
  ghost_backing_addr: 0x0  # --el2 path only; 0 = omit
  extra_args: []
"#;

const QEMU_PROFILE_EXTRA: &str = r#"# NOTE: for a QEMU device also generate the firmware
# skeleton (`--kind qemu`): Cargo.toml + src/lib.rs (BspFacts) + linker.ld.
# Replace the ASSUMED values in profile.yaml with MEASURED ones from
# `xtask qemu` output and the dumped DTB — never present guesses as facts.
"#;

const BOARD_CARGO: &str = r#"# Board package for <NAME> — HAL-facing BSP facts plus the
# firmware payload bin (docs/10-design-decisions.md: adding a device never touches crates/).
[package]
name = "<NAME>-board"
version = "0.1.0"
edition.workspace = true
license.workspace = true
rust-version.workspace = true
publish = false

# Not `workspace = true`: the workspace forbids unsafe_code, but the firmware
# bins are the crate root (entry symbol + panic handler need it). Clippy
# denies are kept.
[lints.rust]
unsafe_code = "allow"

[lints.clippy]
unwrap_used = "deny"
expect_used = "deny"

[dependencies]
gl-hal = { path = "../../crates/gl-hal" }
gl-runtime = { path = "../../crates/gl-runtime", features = ["firmware"], optional = true }

[features]
payload = ["dep:gl-runtime", "gl-runtime/guard"]

[[bin]]
name = "payload"
path = "src/bin/payload.rs"
test = false
bench = false
required-features = ["payload"]
"#;

const BOARD_PAYLOAD: &str = r#"//! GhostLoom payload binary for <NAME> — linked with this board's
//! linker script by `cargo xtask build --board <name>`.
#![no_std]
#![no_main]

use <LIB_NAME> as board;

/// Firmware entry: hand the arch-provided DTB pointer plus the embedded
/// device description to the runtime.
#[unsafe(no_mangle)]
pub extern "C" fn gl_runtime_kmain(dtb: u64) -> ! {
    // SAFETY: called once from boot.S per the profile entry contract.
    unsafe { gl_runtime::gl_runtime_kmain(dtb, board::DEVICE_DESC) }
}

/// Firmware panic handler: record in the Black Box and halt safely.
#[panic_handler]
fn firmware_panic(info: &core::panic::PanicInfo<'_>) -> ! {
    gl_runtime::panic::report_and_halt(info)
}
"#;

const BOARD_LIB: &str = r#"//! <NAME> board package (docs/10-design-decisions.md): BSP facts the firmware consumes
//! via `init_device`. Every address below is ASSUMED — replace with
//! MEASURED values from the first QEMU boot / DTB dump.
#![no_std]

use gl_hal::device::{BspFacts, DeviceDesc};

/// Embedded device profile: the `.glp` binary generated by
/// `cargo xtask build` / `gl profile-build` from `profile.yaml`.
/// Regenerate it — never hand-edit (the firmware CRC-checks it at decode).
pub const PROFILE_GLP: &[u8] = include_bytes!("../profile.glp");

/// Early-console base consumed before the profile is parsed (S2).
/// ASSUMED — must match profile.yaml console.primary.base.
pub const EARLY_CONSOLE_BASE: u64 = 0x0;

/// Static facts the profile cannot express (staged DTB, guest cmdline,
/// Ghost/GRM windows). ASSUMED placeholders — TODO(measure).
pub const FACTS: BspFacts = BspFacts {
    staged_dtb: 0,
    guest_cmdline: "",
    ghost: gl_hal::device::GhostFacts::NONE,
    grm_protected: &[],
};

/// FFI-safe device description for the firmware entry (repr(C), raw
/// pointer+len pairs — gl_hal::device::DeviceDesc). Derived from
/// `PROFILE_GLP` + `FACTS`.
pub const DEVICE_DESC: DeviceDesc = DeviceDesc::new(PROFILE_GLP, FACTS);
"#;

const LINKER_LD: &str = r#"/* <NAME> linker script — mirror entry.load_addr from
   profile.yaml (ASSUMED until measured). xtask passes -T boards/<name>/linker.ld. */
ENTRY(_entry)
MEMORY { RAM (rwx) : ORIGIN = 0x40080000, LENGTH = 0x1000000 }
SECTIONS {
    . = ORIGIN(RAM);
    __payload_start = .;
    .text : { KEEP(*(.text.boot)) *(.text .text.*) } > RAM
    .rodata : ALIGN(8) { *(.rodata .rodata.*) } > RAM
    .data : ALIGN(8) { *(.data .data.*) } > RAM
    .bss (NOLOAD) : ALIGN(8) {
        __bss_start = .; *(.bss .bss.*) *(COMMON) __bss_end = .;
    } > RAM
    __payload_end = .;
    .stack (NOLOAD) : ALIGN(16) { . += 0x100000; __stack_top = .; } > RAM
}
"#;

/// Create a device scaffold under `boards/<name>/`. `kind` is `software`
/// (default — data only) or `qemu` (adds the firmware BSP skeleton).
pub fn create(name: &str, kind: &str) -> Result<Vec<String>, String> {
    create_at(Path::new("boards"), name, kind)
}

/// `create` with an explicit boards root — the seam unit tests use so they
/// never touch the real `boards/` tree.
pub fn create_at(boards_root: &Path, name: &str, kind: &str) -> Result<Vec<String>, String> {
    if !valid_name(name) {
        return Err(format!(
            "'{name}' is not a valid device name (lowercase kebab, e.g. vendor-board)"
        ));
    }
    let (vendor, rest) = name.split_once('-').unwrap_or((name, name));
    let root = boards_root.join(name);
    if root.exists() {
        return Err(format!("{root:?} already exists"));
    }
    let mut created = Vec::new();
    let mut mk = |rel: &str, body: &str| -> Result<(), String> {
        let p = root.join(rel);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{parent:?}: {e}"))?;
        }
        std::fs::write(&p, body).map_err(|e| format!("{p:?}: {e}"))?;
        created.push(p.display().to_string());
        Ok(())
    };

    let base_profile = SOFTWARE_PROFILE
        .replace("NAME", name)
        .replace("VENDOR", vendor)
        .replace("SOC", rest)
        .replace("ARCH", "aarch64");
    match kind {
        "software" => {
            // Pick a default port from the device name hash so two scaffolds
            // rarely collide; the port is data, editable.
            let port = 4700 + (name.bytes().map(|b| b as u32).sum::<u32>() % 200);
            mk("profile.yaml", &base_profile)?;
            let sim = SOFTWARE_SIM
                .replace("NAME", name)
                .replace("PORT", &port.to_string());
            mk("sim-device.yaml", &sim)?;
        }
        "qemu" => {
            let sim = QEMU_SIM
                .replace("NAME", name)
                .replace("QEMU_BINARY", "qemu-system-aarch64")
                .replace("MACHINE", "virt")
                .replace("CPU", "cortex-a57");
            mk("sim-device.yaml", &sim)?;
            mk("profile.yaml", &(base_profile + "\n" + QEMU_PROFILE_EXTRA))?;
            mk("Cargo.toml", &BOARD_CARGO.replace("<NAME>", name))?;
            mk("src/lib.rs", &BOARD_LIB.replace("<NAME>", name))?;
            let lib_name = format!("{}_board", name.replace('-', "_"));
            mk(
                "src/bin/payload.rs",
                &BOARD_PAYLOAD
                    .replace("<NAME>", name)
                    .replace("<LIB_NAME>", &lib_name),
            )?;
            mk("linker.ld", &LINKER_LD.replace("<NAME>", name))?;
        }
        other => {
            return Err(format!("unknown --kind '{other}' (software|qemu)"));
        }
    }
    mk(
        "tests/conformance.yaml",
        crate::new_board::CONFORMANCE_TEMPLATE,
    )?;
    mk("HARDWARE.md", crate::new_board::HARDWARE_TEMPLATE)?;
    Ok(created)
}

/// Next steps printed after scaffolding (docs/05-device-porting.md is the
/// full procedure; these are the mechanical ones).
pub const DEVICE_NEXT_STEPS: &[&str] = &[
    "املأ profile.yaml بقيم MEASURED/UNVERIFIED الموثقة — كل رقم يحتاج مصدرًا.",
    "gl profile-lint boards/<name>/profile.yaml حتى يصفر بلا أخطاء.",
    "gl-simdev --device <name> أو xtask qemu --board <name> للتشغيل.",
    "cargo xtask conformance --device <name> — يجب أن تمر أو تُتخطى بسبب موثق.",
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn tmp_boards(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("device-new-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn rejects_invalid_names() {
        let root = tmp_boards("names");
        for bad in ["", "Has-Caps", "under_score", "-lead", "trail-", "a b"] {
            assert!(create_at(&root, bad, "software").is_err(), "{bad:?}");
        }
        assert!(create_at(&root, "ok-name", "bogus-kind").is_err());
    }

    #[test]
    fn software_scaffold_emits_profile_sim_and_docs() {
        let root = tmp_boards("sw");
        let created = create_at(&root, "acme-gadget", "software").unwrap();
        for rel in [
            "profile.yaml",
            "sim-device.yaml",
            "tests/conformance.yaml",
            "HARDWARE.md",
        ] {
            assert!(root.join("acme-gadget").join(rel).exists(), "{rel}");
        }
        assert_eq!(created.len(), 4);
        // No firmware BSP for kind=software.
        assert!(!root.join("acme-gadget/src/lib.rs").exists());
        // Second create of the same name must fail.
        assert!(create_at(&root, "acme-gadget", "software").is_err());
    }

    #[test]
    fn qemu_scaffold_emits_full_bsp_package() {
        let root = tmp_boards("qemu");
        create_at(&root, "acme-board", "qemu").unwrap();
        let dir = root.join("acme-board");
        for rel in [
            "Cargo.toml",
            "src/lib.rs",
            "src/bin/payload.rs",
            "linker.ld",
            "profile.yaml",
            "sim-device.yaml",
            "tests/conformance.yaml",
            "HARDWARE.md",
        ] {
            assert!(dir.join(rel).exists(), "{rel}");
        }
        // lib.rs must carry the FFI device description, not just data.
        let lib = std::fs::read_to_string(dir.join("src/lib.rs")).unwrap();
        assert!(lib.contains("DEVICE_DESC"));
        assert!(lib.contains("DeviceDesc::new"));
    }
}
