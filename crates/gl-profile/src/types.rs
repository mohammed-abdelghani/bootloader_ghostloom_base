//! Profile types mirroring schemas/profile.schema.json (docs/06-device-profile-reference.md).
//! Every enum rejects unknown words at load time (L-001 structural validity).

use crate::error::ProfileError;
use crate::value::Value;
use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

type R<T> = Result<T, ProfileError>;

macro_rules! enum_word {
    ($name:ident, { $($variant:ident => $word:expr),+ $(,)? }) => {
        impl $name {
            pub const fn as_str(self) -> &'static str {
                match self { $($name::$variant => $word),+ }
            }
            pub fn from_word(s: &str) -> Option<Self> {
                match s { $($word => Some($name::$variant),)+ _ => None }
            }
        }
    };
}

// ------------------------------------------------------------------ enums

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arch {
    Aarch64,
    Riscv64,
    Arm32,
}
enum_word!(Arch, { Aarch64 => "aarch64", Riscv64 => "riscv64", Arm32 => "arm32" });

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Maturity {
    Experimental,
    Tested,
    Verified,
}
enum_word!(Maturity, { Experimental => "experimental", Tested => "tested", Verified => "verified" });

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum El {
    El1,
    El2,
}
enum_word!(El, { El1 => "EL1", El2 => "EL2" });

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MmuOnEntry {
    Unknown,
    Enabled,
    Disabled,
}
enum_word!(MmuOnEntry, { Unknown => "unknown", Enabled => "enabled", Disabled => "disabled" });

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exposure {
    M0,
    M1,
    M2,
}
enum_word!(Exposure, { M0 => "M0", M1 => "M1", M2 => "M2" });

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum GuardLevel {
    G0,
    G1,
    G2,
    G3,
}
enum_word!(GuardLevel, { G0 => "G0", G1 => "G1", G2 => "G2", G3 => "G3" });

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnFullPolicy {
    SnapshotAbort,
    Enospc,
    Compress,
    SpillRemote,
}
enum_word!(OnFullPolicy, {
    SnapshotAbort => "snapshot-abort", Enospc => "enospc",
    Compress => "compress", SpillRemote => "spill-remote",
});

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportDest {
    Usb,
    Network,
    Serial,
}
enum_word!(ExportDest, { Usb => "usb", Network => "network", Serial => "serial" });

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageType {
    Mmc,
    Sd,
    Nvme,
    SpiNor,
    Virtio,
}
enum_word!(StorageType, { Mmc => "mmc", Sd => "sd", Nvme => "nvme", SpiNor => "spi-nor", Virtio => "virtio" });

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartitionRole {
    Bootloader,
    Boot,
    System,
    Vendor,
    Data,
    Calibration,
    Other,
}
enum_word!(PartitionRole, {
    Bootloader => "bootloader", Boot => "boot", System => "system",
    Vendor => "vendor", Data => "data", Calibration => "calibration", Other => "other",
});

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WpType {
    EmmcTemporary,
    SdLock,
    None,
}
enum_word!(WpType, { EmmcTemporary => "emmc-temporary", SdLock => "sd-lock", None => "none" });

/// T1/T2 only — T3 has no representation anywhere in the type system (L-003).
// spec: docs/06-device-profile-reference.md (hw_touch_allowlist) + docs/09-security-model.md
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TouchClass {
    T1,
    T2,
}
enum_word!(TouchClass, { T1 => "T1", T2 => "T2" });

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkMedium {
    Uart,
    UsbCdc,
    Net,
}
enum_word!(LinkMedium, { Uart => "uart", UsbCdc => "usb-cdc", Net => "net" });

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SensorKind {
    Temperature,
    Voltage,
}
enum_word!(SensorKind, { Temperature => "temperature", Voltage => "voltage" });

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PixelFormat {
    Xrgb8888,
    Argb8888,
    Bgrx8888,
    Rgb565,
}
enum_word!(PixelFormat, {
    Xrgb8888 => "xrgb8888", Argb8888 => "argb8888",
    Bgrx8888 => "bgrx8888", Rgb565 => "rgb565",
});

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlushType {
    None,
    Register,
    Hook,
}
enum_word!(FlushType, { None => "none", Register => "register", Hook => "hook" });

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyType {
    Gpio,
    PmicRead,
}
enum_word!(KeyType, { Gpio => "gpio", PmicRead => "pmic-read" });

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallMode {
    T,
    I,
    S,
    R,
}
enum_word!(InstallMode, { T => "T", I => "I", S => "S", R => "R" });

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Theme {
    Dark,
    Light,
    Auto,
}
enum_word!(Theme, { Dark => "dark", Light => "light", Auto => "auto" });

/// Boot-key names (docs/02-components.md): vol_up / vol_down / power, combinable with `+`.
pub const BOOT_KEY_NAMES: [&str; 3] = ["vol_up", "vol_down", "power"];

// ---------------------------------------------------------------- structs

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub name: String,
    pub vendor: String,
    pub soc: String,
    pub arch: Arch,
    pub hardware_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub load_addr: u64,
    pub el: El,
    pub dtb_in_x0: bool,
    pub mmu_on_entry: MmuOnEntry,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RamRegion {
    pub base: u64,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForbiddenRange {
    pub base: u64,
    pub size: u64,
    pub why: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageAddrs {
    pub kernel: u64,
    pub dtb: u64,
    pub initrd: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Memory {
    pub ram: Vec<RamRegion>,
    pub forbidden_ranges: Vec<ForbiddenRange>,
    pub image_addrs: ImageAddrs,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsoleDevice {
    pub kind: String,
    pub base: u64,
    pub baud: Option<u32>,
    pub inherited: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsoleCfg {
    pub primary: ConsoleDevice,
    pub fallback: Option<ConsoleDevice>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Partition {
    pub name: String,
    pub role: PartitionRole,
    pub protected: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Storage {
    pub id: String,
    pub kind: StorageType,
    pub base: Option<u64>,
    pub internal: bool,
    pub partitions: Vec<Partition>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GhostCfg {
    pub exposure: Exposure,
    pub guard_levels: Vec<GuardLevel>,
    pub block_size: Option<u64>,
    pub ram_budget_percent: u8,
    pub on_full: OnFullPolicy,
    pub compress: bool,
    pub warm_reboot_survive: bool,
    pub verify_scope: Vec<String>,
    pub export_snapshot: Vec<ExportDest>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DtbRules {
    pub disable_nodes: Vec<String>,
    pub remove_aliases: Vec<String>,
    pub add_reserved: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MmioRange {
    pub base: u64,
    pub size: u64,
    pub owner: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuardCfg {
    pub levels: Vec<GuardLevel>,
    pub dtb_rules: DtbRules,
    pub write_protect: Option<WpType>,
    pub mmio_ranges: Vec<MmioRange>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RiskMap {
    pub forbidden: Vec<String>,
    pub forbidden_none_reason: Option<String>,
    pub watch: Vec<String>,
    pub safe: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TouchRange {
    pub base: u64,
    pub size: u64,
    pub class: TouchClass,
    pub owner: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Handoff {
    pub el_for_guest: Option<El>,
    pub dt_overlays: Vec<String>,
    pub cmdline_presets: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SensorCfg {
    pub id: String,
    pub kind: SensorKind,
    pub base: Option<u64>,
    pub max_milli: Option<i32>,
    pub min_milli: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkCfg {
    pub order: Vec<LinkMedium>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Capabilities {
    pub dram_retention: bool,
    pub el2_available: bool,
    pub wp_temporary: bool,
    pub usb_gadget: bool,
    pub iommu: bool,
    /// Watchdog keep-alive peripheral (docs/10-design-decisions.md; optional, default false).
    pub watchdog: bool,
    /// Cryptographic RNG peripheral (docs/10-design-decisions.md; optional, default false).
    pub rng: bool,
    /// Readable clock-frequency source (docs/10-design-decisions.md; optional, default false).
    pub clock: bool,
    /// Programmable interrupt controller (docs/10-design-decisions.md; optional, default false).
    pub irq: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FbCfg {
    pub base: u64,
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub format: PixelFormat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FlushCfg {
    pub kind: FlushType,
    pub base: Option<u64>,
    pub size: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Display {
    pub framebuffer: FbCfg,
    pub flush: FlushCfg,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyCfg {
    pub kind: KeyType,
    pub base: Option<u64>,
    pub pin: Option<u32>,
    pub active_low: bool,
    pub sid: Option<u8>,
    pub addr: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeysMap {
    pub vol_up: Option<KeyCfg>,
    pub vol_down: Option<KeyCfg>,
    pub power: Option<KeyCfg>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Input {
    pub keys: KeysMap,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BootKey {
    /// e.g. `vol_up` or `vol_up+vol_down` (docs/02-components.md).
    pub key: String,
    pub timeout_ms: u32,
    pub detect_held: bool,
    pub show_message: bool,
    pub language: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Install {
    pub modes: Vec<InstallMode>,
    pub allowed_partitions: Vec<String>,
    pub forbidden_partitions: Vec<String>,
    pub known_stock_hashes: Vec<String>,
    pub max_extra_size: Option<u64>,
    pub min_battery_percent: Option<u8>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BootImage {
    pub header_versions: Vec<u32>,
    pub kernel_in: Option<String>,
    pub dtb_in: Option<String>,
    pub ramdisk_in: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiCfg {
    pub default_language: String,
    pub rtl: bool,
    pub theme: Option<Theme>,
    pub accent: Option<String>,
    pub reduced_motion: bool,
}

/// The complete Device Profile (docs/06-device-profile-reference.md).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    pub profile_version: u32,
    pub device: Device,
    pub maturity: Maturity,
    pub entry: Entry,
    pub memory: Memory,
    pub console: ConsoleCfg,
    pub storage: Vec<Storage>,
    pub ghost: GhostCfg,
    pub guard: GuardCfg,
    pub risk_map: RiskMap,
    pub hw_touch_allowlist: Vec<TouchRange>,
    pub link: LinkCfg,
    pub capabilities: Capabilities,
    pub handoff: Option<Handoff>,
    pub sensors: Vec<SensorCfg>,
    pub quirks: Vec<String>,
    pub headless: Option<bool>,
    pub display: Option<Display>,
    pub input: Option<Input>,
    pub boot_key: Option<BootKey>,
    pub install: Option<Install>,
    pub boot_image: Option<BootImage>,
    pub ui: Option<UiCfg>,
    /// Key paths whose YAML comment contained `UNVERIFIED` (L-013).
    pub unverified: Vec<String>,
}

// ------------------------------------------------------------- extraction

type VMap = Vec<(String, Value)>;

pub(crate) fn as_map<'a>(v: &'a Value, path: &str) -> R<&'a VMap> {
    v.as_map().ok_or_else(|| ProfileError::TypeMismatch {
        path: String::from(path),
        expected: "map",
    })
}

pub(crate) fn as_seq<'a>(v: &'a Value, path: &str) -> R<&'a Vec<Value>> {
    v.as_seq().ok_or_else(|| ProfileError::TypeMismatch {
        path: String::from(path),
        expected: "seq",
    })
}

pub(crate) fn get<'a>(m: &'a VMap, key: &str) -> Option<&'a Value> {
    m.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

pub(crate) fn req<'a>(m: &'a VMap, key: &str, path: &str) -> R<&'a Value> {
    get(m, key).ok_or_else(|| ProfileError::MissingField {
        path: format!("{path}/{key}"),
    })
}

pub(crate) fn get_u64(m: &VMap, key: &str, path: &str) -> R<Option<u64>> {
    match get(m, key) {
        None => Ok(None),
        Some(Value::Int(n)) => Ok(Some(*n)),
        Some(Value::Size(n)) => Ok(Some(*n)),
        Some(_) => Err(ProfileError::TypeMismatch {
            path: format!("{path}/{key}"),
            expected: "integer/size",
        }),
    }
}

pub(crate) fn req_u64(m: &VMap, key: &str, path: &str) -> R<u64> {
    get_u64(m, key, path)?.ok_or_else(|| ProfileError::MissingField {
        path: format!("{path}/{key}"),
    })
}

pub(crate) fn get_bool(m: &VMap, key: &str, path: &str) -> R<Option<bool>> {
    match get(m, key) {
        None => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(ProfileError::TypeMismatch {
            path: format!("{path}/{key}"),
            expected: "bool",
        }),
    }
}

pub(crate) fn req_bool(m: &VMap, key: &str, path: &str) -> R<bool> {
    get_bool(m, key, path)?.ok_or_else(|| ProfileError::MissingField {
        path: format!("{path}/{key}"),
    })
}

pub(crate) fn get_str(m: &VMap, key: &str, path: &str) -> R<Option<String>> {
    match get(m, key) {
        None => Ok(None),
        Some(Value::Str(s)) => Ok(Some(s.clone())),
        Some(_) => Err(ProfileError::TypeMismatch {
            path: format!("{path}/{key}"),
            expected: "string",
        }),
    }
}

pub(crate) fn req_str(m: &VMap, key: &str, path: &str) -> R<String> {
    get_str(m, key, path)?.ok_or_else(|| ProfileError::MissingField {
        path: format!("{path}/{key}"),
    })
}

pub(crate) fn get_enum<T: Copy>(
    m: &VMap,
    key: &str,
    path: &str,
    f: fn(&str) -> Option<T>,
) -> R<Option<T>> {
    match get(m, key) {
        None => Ok(None),
        Some(Value::Str(s)) => f(s).map(Some).ok_or_else(|| ProfileError::BadEnum {
            path: format!("{path}/{key}"),
            value: s.clone(),
        }),
        Some(_) => Err(ProfileError::TypeMismatch {
            path: format!("{path}/{key}"),
            expected: "enum word",
        }),
    }
}

pub(crate) fn req_enum<T: Copy>(m: &VMap, key: &str, path: &str, f: fn(&str) -> Option<T>) -> R<T> {
    get_enum(m, key, path, f)?.ok_or_else(|| ProfileError::MissingField {
        path: format!("{path}/{key}"),
    })
}

/// Reject unknown keys in a section (schema additionalProperties: false).
pub(crate) fn check_keys(m: &VMap, allowed: &[&str], path: &str) -> R<()> {
    for (k, _) in m {
        if !allowed.contains(&k.as_str()) {
            return Err(ProfileError::UnknownKey {
                path: format!("{path}/{k}"),
            });
        }
    }
    Ok(())
}

pub(crate) fn get_percent(m: &VMap, key: &str, path: &str) -> R<Option<u8>> {
    match get(m, key) {
        None => Ok(None),
        Some(Value::Percent(p)) => Ok(Some(*p)),
        Some(_) => Err(ProfileError::TypeMismatch {
            path: format!("{path}/{key}"),
            expected: "percent",
        }),
    }
}

pub(crate) fn str_seq(m: &VMap, key: &str, path: &str) -> R<Vec<String>> {
    match get(m, key) {
        None => Ok(Vec::new()),
        Some(v) => {
            let seq = as_seq(v, &format!("{path}/{key}"))?;
            let mut out = Vec::with_capacity(seq.len());
            for item in seq {
                match item {
                    Value::Str(s) => out.push(s.clone()),
                    _ => {
                        return Err(ProfileError::TypeMismatch {
                            path: format!("{path}/{key}"),
                            expected: "string seq",
                        });
                    }
                }
            }
            Ok(out)
        }
    }
}

pub(crate) fn u32_seq(m: &VMap, key: &str, path: &str) -> R<Vec<u32>> {
    match get(m, key) {
        None => Ok(Vec::new()),
        Some(v) => {
            let seq = as_seq(v, &format!("{path}/{key}"))?;
            let mut out = Vec::with_capacity(seq.len());
            for item in seq {
                match item {
                    Value::Int(n) => match u32::try_from(*n) {
                        Ok(x) => out.push(x),
                        Err(_) => {
                            return Err(ProfileError::BadValue {
                                path: format!("{path}/{key}"),
                                message: String::from("exceeds u32"),
                            });
                        }
                    },
                    _ => {
                        return Err(ProfileError::TypeMismatch {
                            path: format!("{path}/{key}"),
                            expected: "int seq",
                        });
                    }
                }
            }
            Ok(out)
        }
    }
}

/// Enum word sequence (`[G0, G1]`).
pub(crate) fn enum_seq<T: Copy>(
    m: &VMap,
    key: &str,
    path: &str,
    f: fn(&str) -> Option<T>,
) -> R<Vec<T>> {
    match get(m, key) {
        None => Ok(Vec::new()),
        Some(v) => {
            let seq = as_seq(v, &format!("{path}/{key}"))?;
            let mut out = Vec::with_capacity(seq.len());
            for item in seq {
                match item {
                    Value::Str(s) => match f(s) {
                        Some(x) => out.push(x),
                        None => {
                            return Err(ProfileError::BadEnum {
                                path: format!("{path}/{key}"),
                                value: s.clone(),
                            });
                        }
                    },
                    _ => {
                        return Err(ProfileError::TypeMismatch {
                            path: format!("{path}/{key}"),
                            expected: "enum seq",
                        });
                    }
                }
            }
            Ok(out)
        }
    }
}
