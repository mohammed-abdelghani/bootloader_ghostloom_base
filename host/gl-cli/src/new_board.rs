//! `gl new-board <vendor>-<board>` (docs/02-components.md step 1): scaffold a
//! board package from the documented tree (docs/04-development.md) with an UNVERIFIED
//! profile draft — the developer reviews and classifies before any build.

use std::path::Path;

const PROFILE_TEMPLATE: &str = r#"# Draft Device Profile — every hardware fact is UNVERIFIED until confirmed
# from a trusted source (datasheet, DTB measurement, or live probe). See
# docs/06-device-profile-reference.md (sections and lint rules) and examples/ for full templates.
profile_version: 1
device: {name: VENDOR-BOARD, vendor: VENDOR, soc: SOC, arch: aarch64}   # UNVERIFIED
maturity: experimental
entry:
  load_addr: 0x80000000       # UNVERIFIED: previous stage load address
  el: EL2                     # UNVERIFIED
  dtb_in_x0: true             # UNVERIFIED
  mmu_on_entry: unknown       # explicit word — never bare on/off (docs/06-device-profile-reference.md)
memory:
  ram: [{base: 0x80000000, size: 1GiB}]                                # UNVERIFIED
  image_addrs: {kernel: 0x80200000, dtb: 0x8f000000, initrd: 0x88000000} # UNVERIFIED
console:
  primary: {type: pl011, base: 0x0, baud: 115200, inherited: true}     # UNVERIFIED
storage:
  - id: emmc0
    type: mmc
    base: 0x0                 # UNVERIFIED
    internal: true
    partitions:
      - {name: boot, role: boot, protected: true}
      - {name: system, role: system, protected: true}
      - {name: data, role: data, protected: true}
ghost: {exposure: M0, guard_levels: [G0, G1], ram_budget: 25%, on_full: snapshot-abort, verify_scope: [boot, system]}
guard:
  levels: [G0, G1]
  dtb_rules: {disable_nodes: []}
risk_map:
  forbidden: [efuse, otp, rpmb, bootloader, calibration]   # classify for THIS device
  watch: [pmic, clock-ctrl]
  safe: [uart0]
hw_touch_allowlist:
  - {base: 0x0, size: 0x1000, class: T1, owner: uart0}    # UNVERIFIED
link: {order: [uart]}
capabilities: {dram_retention: false, el2_available: false, wp_temporary: false, usb_gadget: false, iommu: false}
"#;

pub const HARDWARE_TEMPLATE: &str = r#"# HARDWARE.md — <vendor>-<board>
# Physical facts a developer needs (docs/04-development.md). Mark anything unconfirmed
# as UNVERIFIED and cite the source when it is confirmed ().
- UART/debug port: UNVERIFIED (connector, voltage, baud)
- Boot keys: UNVERIFIED (which buttons, active level)
- Fastboot availability: UNVERIFIED (mode T entry)
- Storage: UNVERIFIED (eMMC/UFS/SD, sizes)
- Safety notes: eFuse/OTP/RPMB locations, calibration partitions
"#;

pub const CONFORMANCE_TEMPLATE: &str = r#"# tests/conformance.yaml — what is skipped for this board and why (docs/04-development.md)
skips: []
# - id: C-10
#   reason: "dram_retention not claimed for this device"
"#;

const BUILD_PROP_TEMPLATE: &str = r#"# build.prop — host-side device metadata for tools + the ui-sim simulator
# (, docs/03-building.md, docs/10-design-decisions.md). NOT firmware configuration — profile.yaml stays
# the firmware authority (docs/06-device-profile-reference.md). Every hardware value is UNVERIFIED
# until confirmed from a trusted source ().
ro.product.manufacturer=VENDOR
ro.product.device=CODENAME
ro.product.model=VENDOR-BOARD        # UNVERIFIED
ro.sf.lcd_density=440                # UNVERIFIED — inherited panel density

gl.display.width=1080                # UNVERIFIED — inherited panel width
gl.display.height=2400               # UNVERIFIED — inherited panel height
"#;

/// Validate `<vendor>-<board>` naming (lowercase kebab with a dash).
pub fn valid_name(name: &str) -> bool {
    let ok = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    };
    // Every '-'-separated segment must be non-empty — "trail-" and
    // "a--b" used to pass and produce broken directory names.
    name.contains('-') && name.split('-').all(ok)
}

/// Create the board directory tree. Fails cleanly if it already exists.
pub fn create(name: &str) -> Result<Vec<String>, String> {
    if !valid_name(name) {
        return Err(format!(
            "'{name}' is not <vendor>-<board> (lowercase kebab)"
        ));
    }
    let root = Path::new("boards").join(name);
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
    mk(
        "profile.yaml",
        &PROFILE_TEMPLATE
            .replace("VENDOR-BOARD", name)
            .replace("VENDOR", name.split('-').next().unwrap_or(name)),
    )?;
    mk(
        "build.prop",
        &BUILD_PROP_TEMPLATE
            .replace("VENDOR", name.split('-').next().unwrap_or(name))
            .replace(
                "CODENAME",
                name.split_once('-').map(|(_, rest)| rest).unwrap_or(name),
            )
            .replace("VENDOR-BOARD", name),
    )?;
    mk("HARDWARE.md", HARDWARE_TEMPLATE)?;
    mk("STATUS", "experimental\n")?;
    mk("tests/conformance.yaml", CONFORMANCE_TEMPLATE)?;
    Ok(created)
}

/// The suggested customization-repo name for this device (docs/03-building.md):
/// `bootloader_ghostloom_<manufacturer>_<codename>`, e.g.
/// `samsung-a52` → `bootloader_ghostloom_samsung_a52`.
pub fn suggested_repo_name(name: &str) -> String {
    format!("bootloader_ghostloom_{}", name.replace('-', "_"))
}

/// The documented customization steps (docs/02-components.md) shown after scaffolding,
/// rendered as a numbered list by the caller.
pub const NEXT_STEPS: &[&str] = &[
    "راجع profile.yaml وصنّف risk_map وhw_touch_allowlist — كل UNVERIFIED يحتاج مصدرًا.",
    "راجع build.prop (أبعاد العرض وهوية الجهاز لأدوات المضيف) وعلّم كل قيمة عتاد UNVERIFIED (docs/03-building.md).",
    "gl profile-lint boards/<name>/profile.yaml حتى يصفر بلا أخطاء.",
    "اختر drivers العامة واكتب src/lib.rs لما ينقص (Board Package).",
    "gl dry-run لرؤية الحماية المفعّلة قبل أي إقلاع.",
    "اصعد سلم الإقلاع R0→R7 وسجل النتائج في tests/results/. عند التخصيص باسم مستودعك: bootloader_ghostloom_<manufacturer>_<codename>.",
];
