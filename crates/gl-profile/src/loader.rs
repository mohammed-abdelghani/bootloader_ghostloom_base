//! Value → Profile loader with schema-structural validation (L-001).
//! Unknown keys are rejected where the schema sets additionalProperties:false
//! (root, entry, memory); item sections follow the schema's permissiveness.

use crate::error::ProfileError;
use crate::types::*;
use crate::value::Value;
use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

type R<T> = Result<T, ProfileError>;
type VMap = Vec<(String, Value)>;

impl Profile {
    /// Build a typed profile from a parsed YAML document.
    pub fn from_value(root: &Value, unverified: Vec<String>) -> R<Profile> {
        let m = crate::types::as_map(root, "/")?;
        check_keys(
            m,
            &[
                "profile_version",
                "device",
                "maturity",
                "entry",
                "memory",
                "console",
                "storage",
                "ghost",
                "guard",
                "risk_map",
                "hw_touch_allowlist",
                "handoff",
                "sensors",
                "link",
                "capabilities",
                "quirks",
                "headless",
                "display",
                "input",
                "boot_key",
                "install",
                "boot_image",
                "ui",
                "owned_regions",
            ],
            "",
        )?;
        // docs/10-design-decisions.md ( closed for 1.x): the key stays schema-visible so
        // profiles can declare intent, but any non-empty value is refused —
        // runtime never writes storage.
        if let Some(v) = get(m, "owned_regions") {
            let empty = match v {
                Value::Seq(s) => s.is_empty(),
                Value::Map(mm) => mm.is_empty(),
                _ => false,
            };
            if !empty {
                return Err(ProfileError::Yaml(String::from(
                    "owned_regions: not supported in 1.x (docs/10-design-decisions.md)",
                )));
            }
        }
        let profile_version = req_u64(m, "profile_version", "/")?;
        let device = parse_device(req_map(m, "device", "/")?, "/device")?;
        let maturity = req_enum(m, "maturity", "/", Maturity::from_word)?;
        let entry = parse_entry(req_map(m, "entry", "/")?, "/entry")?;
        let memory = parse_memory(req_map(m, "memory", "/")?, "/memory")?;
        let console = parse_console(req_map(m, "console", "/")?, "/console")?;
        let storage = parse_storage(get(m, "storage"), "/storage")?;
        let ghost = parse_ghost(req_map(m, "ghost", "/")?, "/ghost")?;
        let guard = parse_guard(req_map(m, "guard", "/")?, "/guard")?;
        let risk_map = parse_risk_map(req_map(m, "risk_map", "/")?, "/risk_map")?;
        let hw_touch_allowlist =
            parse_allowlist(get(m, "hw_touch_allowlist"), "/hw_touch_allowlist")?;
        let handoff = match get(m, "handoff") {
            None => None,
            Some(v) => Some(parse_handoff(as_map(v, "/handoff")?, "/handoff")?),
        };
        let sensors = parse_sensors(get(m, "sensors"), "/sensors")?;
        let link = parse_link(req_map(m, "link", "/")?, "/link")?;
        let capabilities = parse_capabilities(req_map(m, "capabilities", "/")?, "/capabilities")?;
        let quirks = str_seq(m, "quirks", "/")?;
        let headless = get_bool(m, "headless", "/")?;
        let display = match get(m, "display") {
            None => None,
            Some(v) => Some(parse_display(as_map(v, "/display")?, "/display")?),
        };
        let input = match get(m, "input") {
            None => None,
            Some(v) => Some(parse_input(as_map(v, "/input")?, "/input")?),
        };
        let boot_key = match get(m, "boot_key") {
            None => None,
            Some(v) => Some(parse_boot_key(as_map(v, "/boot_key")?, "/boot_key")?),
        };
        let install = match get(m, "install") {
            None => None,
            Some(v) => Some(parse_install(as_map(v, "/install")?, "/install")?),
        };
        let boot_image = match get(m, "boot_image") {
            None => None,
            Some(v) => Some(parse_boot_image(as_map(v, "/boot_image")?, "/boot_image")?),
        };
        let ui = match get(m, "ui") {
            None => None,
            Some(v) => Some(parse_ui(as_map(v, "/ui")?, "/ui")?),
        };
        Ok(Profile {
            profile_version: profile_version as u32,
            device,
            maturity,
            entry,
            memory,
            console,
            storage,
            ghost,
            guard,
            risk_map,
            hw_touch_allowlist,
            link,
            capabilities,
            handoff,
            sensors,
            quirks,
            headless,
            display,
            input,
            boot_key,
            install,
            boot_image,
            ui,
            unverified,
        })
    }
}

fn req_map<'a>(root: &'a VMap, key: &str, path: &str) -> R<&'a VMap> {
    let v = req(root, key, path)?;
    as_map(v, &format!("{path}/{key}"))
}

fn parse_device(m: &VMap, path: &str) -> R<Device> {
    // schema: device allows extra properties (hardware_id etc.)
    Ok(Device {
        name: req_str(m, "name", path)?,
        vendor: req_str(m, "vendor", path)?,
        soc: req_str(m, "soc", path)?,
        arch: req_enum(m, "arch", path, Arch::from_word)?,
        hardware_id: get_str(m, "hardware_id", path)?,
    })
}

fn parse_entry(m: &VMap, path: &str) -> R<Entry> {
    check_keys(m, &["load_addr", "el", "dtb_in_x0", "mmu_on_entry"], path)?;
    Ok(Entry {
        load_addr: req_u64(m, "load_addr", path)?,
        el: req_enum(m, "el", path, El::from_word)?,
        dtb_in_x0: req_bool(m, "dtb_in_x0", path)?,
        mmu_on_entry: get_enum(m, "mmu_on_entry", path, MmuOnEntry::from_word)?
            .unwrap_or(MmuOnEntry::Unknown),
    })
}

fn parse_memory(m: &VMap, path: &str) -> R<Memory> {
    check_keys(m, &["ram", "forbidden_ranges", "image_addrs"], path)?;
    let ram_v = req(m, "ram", path)?;
    let ram_seq = as_seq(ram_v, &format!("{path}/ram"))?;
    let mut ram = Vec::with_capacity(ram_seq.len());
    for (i, item) in ram_seq.iter().enumerate() {
        let im = as_map(item, &format!("{path}/ram[{i}]"))?;
        ram.push(RamRegion {
            base: req_u64(im, "base", &format!("{path}/ram[{i}]"))?,
            size: req_u64(im, "size", &format!("{path}/ram[{i}]"))?,
        });
    }
    let mut forbidden_ranges = Vec::new();
    if let Some(fv) = get(m, "forbidden_ranges") {
        for (i, item) in as_seq(fv, &format!("{path}/forbidden_ranges"))?
            .iter()
            .enumerate()
        {
            let im = as_map(item, &format!("{path}/forbidden_ranges[{i}]"))?;
            forbidden_ranges.push(ForbiddenRange {
                base: req_u64(im, "base", &format!("{path}/forbidden_ranges[{i}]"))?,
                size: req_u64(im, "size", &format!("{path}/forbidden_ranges[{i}]"))?,
                why: get_str(im, "why", &format!("{path}/forbidden_ranges[{i}]"))?,
            });
        }
    }
    let ia = req_map(m, "image_addrs", path)?;
    Ok(Memory {
        ram,
        forbidden_ranges,
        image_addrs: ImageAddrs {
            kernel: req_u64(ia, "kernel", &format!("{path}/image_addrs"))?,
            dtb: req_u64(ia, "dtb", &format!("{path}/image_addrs"))?,
            initrd: req_u64(ia, "initrd", &format!("{path}/image_addrs"))?,
        },
    })
}

fn parse_console_dev(m: &VMap, path: &str) -> R<ConsoleDevice> {
    Ok(ConsoleDevice {
        kind: req_str(m, "type", path)?,
        base: req_u64(m, "base", path)?,
        baud: match get_u64(m, "baud", path)? {
            Some(v) => Some(u32::try_from(v).map_err(|_| ProfileError::BadValue {
                path: String::from(path),
                message: String::from("baud exceeds u32"),
            })?),
            None => None,
        },
        inherited: get_bool(m, "inherited", path)?.unwrap_or(false),
    })
}

fn parse_console(m: &VMap, path: &str) -> R<ConsoleCfg> {
    let primary = parse_console_dev(req_map(m, "primary", path)?, &format!("{path}/primary"))?;
    let fallback = match get(m, "fallback") {
        None => None,
        Some(v) => Some(parse_console_dev(
            as_map(v, &format!("{path}/fallback"))?,
            &format!("{path}/fallback"),
        )?),
    };
    Ok(ConsoleCfg { primary, fallback })
}

fn parse_storage(v: Option<&Value>, path: &str) -> R<Vec<Storage>> {
    let mut out = Vec::new();
    if let Some(v) = v {
        for (i, item) in as_seq(v, path)?.iter().enumerate() {
            let p = format!("{path}[{i}]");
            let m = as_map(item, &p)?;
            let mut partitions = Vec::new();
            for (j, pv) in as_seq(req(m, "partitions", &p)?, &format!("{p}/partitions"))?
                .iter()
                .enumerate()
            {
                let pp = format!("{p}/partitions[{j}]");
                let pm = as_map(pv, &pp)?;
                partitions.push(Partition {
                    name: req_str(pm, "name", &pp)?,
                    role: req_enum(pm, "role", &pp, PartitionRole::from_word)?,
                    protected: req_bool(pm, "protected", &pp)?,
                });
            }
            out.push(Storage {
                id: req_str(m, "id", &p)?,
                kind: req_enum(m, "type", &p, StorageType::from_word)?,
                base: get_u64(m, "base", &p)?,
                internal: req_bool(m, "internal", &p)?,
                partitions,
            });
        }
    }
    Ok(out)
}

fn parse_ghost(m: &VMap, path: &str) -> R<GhostCfg> {
    Ok(GhostCfg {
        exposure: req_enum(m, "exposure", path, Exposure::from_word)?,
        guard_levels: enum_seq(m, "guard_levels", path, GuardLevel::from_word)?,
        block_size: get_u64(m, "block_size", path)?,
        ram_budget_percent: get_percent(m, "ram_budget", path)?.ok_or_else(|| {
            ProfileError::MissingField {
                path: String::from(path),
            }
        })?,
        on_full: req_enum(m, "on_full", path, OnFullPolicy::from_word)?,
        compress: get_bool(m, "compress", path)?.unwrap_or(false),
        warm_reboot_survive: get_bool(m, "warm_reboot_survive", path)?.unwrap_or(false),
        verify_scope: str_seq(m, "verify_scope", path)?,
        export_snapshot: enum_seq(m, "export_snapshot", path, ExportDest::from_word)?,
    })
}

fn parse_guard(m: &VMap, path: &str) -> R<GuardCfg> {
    let mut rules = DtbRules::default();
    if let Some(rv) = get(m, "dtb_rules") {
        let rm = as_map(rv, &format!("{path}/dtb_rules"))?;
        rules.disable_nodes = str_seq(rm, "disable_nodes", &format!("{path}/dtb_rules"))?;
        rules.remove_aliases = str_seq(rm, "remove_aliases", &format!("{path}/dtb_rules"))?;
        rules.add_reserved = str_seq(rm, "add_reserved", &format!("{path}/dtb_rules"))?;
    }
    let write_protect = match get(m, "write_protect") {
        None => None,
        Some(v) => {
            let wm = as_map(v, &format!("{path}/write_protect"))?;
            get_enum(
                wm,
                "type",
                &format!("{path}/write_protect"),
                WpType::from_word,
            )?
        }
    };
    let mut mmio_ranges = Vec::new();
    if let Some(mv) = get(m, "mmio_ranges") {
        for (i, item) in as_seq(mv, &format!("{path}/mmio_ranges"))?
            .iter()
            .enumerate()
        {
            let p = format!("{path}/mmio_ranges[{i}]");
            let im = as_map(item, &p)?;
            mmio_ranges.push(MmioRange {
                base: req_u64(im, "base", &p)?,
                size: req_u64(im, "size", &p)?,
                owner: get_str(im, "owner", &p)?,
            });
        }
    }
    Ok(GuardCfg {
        levels: enum_seq(m, "levels", path, GuardLevel::from_word)?,
        dtb_rules: rules,
        write_protect,
        mmio_ranges,
    })
}

fn parse_risk_map(m: &VMap, path: &str) -> R<RiskMap> {
    Ok(RiskMap {
        forbidden: str_seq(m, "forbidden", path)?,
        forbidden_none_reason: get_str(m, "forbidden_none_reason", path)?,
        watch: str_seq(m, "watch", path)?,
        safe: str_seq(m, "safe", path)?,
    })
}

fn parse_allowlist(v: Option<&Value>, path: &str) -> R<Vec<TouchRange>> {
    let mut out = Vec::new();
    if let Some(v) = v {
        for (i, item) in as_seq(v, path)?.iter().enumerate() {
            let p = format!("{path}[{i}]");
            let m = as_map(item, &p)?;
            out.push(TouchRange {
                base: req_u64(m, "base", &p)?,
                size: req_u64(m, "size", &p)?,
                class: req_enum(m, "class", &p, TouchClass::from_word)?,
                owner: req_str(m, "owner", &p)?,
            });
        }
    }
    Ok(out)
}

fn parse_handoff(m: &VMap, path: &str) -> R<Handoff> {
    let mut presets = BTreeMap::new();
    if let Some(pv) = get(m, "cmdline_presets") {
        for (k, v) in as_map(pv, &format!("{path}/cmdline_presets"))? {
            match v {
                Value::Str(s) => {
                    presets.insert(k.clone(), s.clone());
                }
                _ => {
                    return Err(ProfileError::TypeMismatch {
                        path: format!("{path}/cmdline_presets/{k}"),
                        expected: "string",
                    });
                }
            }
        }
    }
    Ok(Handoff {
        el_for_guest: get_enum(m, "el_for_guest", path, El::from_word)?,
        dt_overlays: str_seq(m, "dt_overlays", path)?,
        cmdline_presets: presets,
    })
}

/// Sensor milli limits may be negative (mV/°C×1000) — accept signed decimals.
fn get_milli(m: &VMap, key: &str, path: &str) -> R<Option<i32>> {
    match get(m, key) {
        None => Ok(None),
        Some(Value::Int(n)) => i32::try_from(*n)
            .map(Some)
            .map_err(|_| ProfileError::BadValue {
                path: format!("{path}/{key}"),
                message: String::from("exceeds i32"),
            }),
        Some(Value::Str(s)) => s
            .parse::<i32>()
            .map(Some)
            .map_err(|_| ProfileError::BadValue {
                path: format!("{path}/{key}"),
                message: String::from("not an integer"),
            }),
        Some(_) => Err(ProfileError::TypeMismatch {
            path: format!("{path}/{key}"),
            expected: "integer",
        }),
    }
}

fn parse_sensors(v: Option<&Value>, path: &str) -> R<Vec<SensorCfg>> {
    let mut out = Vec::new();
    if let Some(v) = v {
        for (i, item) in as_seq(v, path)?.iter().enumerate() {
            let p = format!("{path}[{i}]");
            let m = as_map(item, &p)?;
            out.push(SensorCfg {
                id: req_str(m, "id", &p)?,
                kind: req_enum(m, "kind", &p, SensorKind::from_word)?,
                base: get_u64(m, "base", &p)?,
                max_milli: get_milli(m, "max_milli", &p)?,
                min_milli: get_milli(m, "min_milli", &p)?,
            });
        }
    }
    Ok(out)
}

fn parse_link(m: &VMap, path: &str) -> R<LinkCfg> {
    Ok(LinkCfg {
        order: enum_seq(m, "order", path, LinkMedium::from_word)?,
    })
}

fn parse_capabilities(m: &VMap, path: &str) -> R<Capabilities> {
    // The five original fields are required; the docs/10-design-decisions.md service flags are
    // optional (default false) so older profiles stay valid (schema stays
    // additive — profile_version is unchanged).
    Ok(Capabilities {
        dram_retention: req_bool(m, "dram_retention", path)?,
        el2_available: req_bool(m, "el2_available", path)?,
        wp_temporary: req_bool(m, "wp_temporary", path)?,
        usb_gadget: req_bool(m, "usb_gadget", path)?,
        iommu: req_bool(m, "iommu", path)?,
        watchdog: get_bool(m, "watchdog", path)?.unwrap_or(false),
        rng: get_bool(m, "rng", path)?.unwrap_or(false),
        clock: get_bool(m, "clock", path)?.unwrap_or(false),
        irq: get_bool(m, "irq", path)?.unwrap_or(false),
    })
}

fn parse_display(m: &VMap, path: &str) -> R<Display> {
    let fb = req_map(m, "framebuffer", path)?;
    let framebuffer = FbCfg {
        base: req_u64(fb, "base", &format!("{path}/framebuffer"))?,
        width: u32::try_from(req_u64(fb, "width", &format!("{path}/framebuffer"))?).map_err(
            |_| ProfileError::BadValue {
                path: format!("{path}/framebuffer/width"),
                message: String::from("exceeds u32"),
            },
        )?,
        height: u32::try_from(req_u64(fb, "height", &format!("{path}/framebuffer"))?).map_err(
            |_| ProfileError::BadValue {
                path: format!("{path}/framebuffer/height"),
                message: String::from("exceeds u32"),
            },
        )?,
        stride: u32::try_from(req_u64(fb, "stride", &format!("{path}/framebuffer"))?).map_err(
            |_| ProfileError::BadValue {
                path: format!("{path}/framebuffer/stride"),
                message: String::from("exceeds u32"),
            },
        )?,
        format: req_enum(
            fb,
            "format",
            &format!("{path}/framebuffer"),
            PixelFormat::from_word,
        )?,
    };
    let fl = req_map(m, "flush", path)?;
    let flush = FlushCfg {
        kind: req_enum(fl, "type", &format!("{path}/flush"), FlushType::from_word)?,
        base: get_u64(fl, "base", &format!("{path}/flush"))?,
        size: get_u64(fl, "size", &format!("{path}/flush"))?,
    };
    Ok(Display { framebuffer, flush })
}

fn parse_key(m: &VMap, path: &str) -> R<KeyCfg> {
    Ok(KeyCfg {
        kind: req_enum(m, "type", path, KeyType::from_word)?,
        base: get_u64(m, "base", path)?,
        pin: match get_u64(m, "pin", path)? {
            Some(v) => Some(u32::try_from(v).map_err(|_| ProfileError::BadValue {
                path: String::from(path),
                message: String::from("pin exceeds u32"),
            })?),
            None => None,
        },
        active_low: get_bool(m, "active_low", path)?.unwrap_or(false),
        sid: match get_u64(m, "sid", path)? {
            Some(v) => Some(u8::try_from(v).map_err(|_| ProfileError::BadValue {
                path: String::from(path),
                message: String::from("sid exceeds u8"),
            })?),
            None => None,
        },
        addr: get_u64(m, "addr", path)?,
    })
}

fn parse_input(m: &VMap, path: &str) -> R<Input> {
    let mut keys = KeysMap::default();
    if let Some(kv) = get(m, "keys") {
        let km = as_map(kv, &format!("{path}/keys"))?;
        for (name, v) in km {
            let p = format!("{path}/keys/{name}");
            let cfg = parse_key(as_map(v, &p)?, &p)?;
            match name.as_str() {
                "vol_up" => keys.vol_up = Some(cfg),
                "vol_down" => keys.vol_down = Some(cfg),
                "power" => keys.power = Some(cfg),
                _ => return Err(ProfileError::UnknownKey { path: p }),
            }
        }
    }
    Ok(Input { keys })
}

fn parse_boot_key(m: &VMap, path: &str) -> R<BootKey> {
    Ok(BootKey {
        key: req_str(m, "key", path)?,
        timeout_ms: u32::try_from(req_u64(m, "timeout_ms", path)?).map_err(|_| {
            ProfileError::BadValue {
                path: format!("{path}/timeout_ms"),
                message: String::from("exceeds u32"),
            }
        })?,
        detect_held: get_bool(m, "detect_held", path)?.unwrap_or(false),
        show_message: get_bool(m, "show_message", path)?.unwrap_or(true),
        language: get_str(m, "language", path)?,
    })
}

fn parse_install(m: &VMap, path: &str) -> R<Install> {
    Ok(Install {
        modes: enum_seq(m, "modes", path, InstallMode::from_word)?,
        allowed_partitions: str_seq(m, "allowed_partitions", path)?,
        forbidden_partitions: str_seq(m, "forbidden_partitions", path)?,
        known_stock_hashes: str_seq(m, "known_stock_hashes", path)?,
        max_extra_size: get_u64(m, "max_extra_size", path)?,
        min_battery_percent: match get_u64(m, "min_battery_percent", path)? {
            Some(v) => Some(u8::try_from(v).map_err(|_| ProfileError::BadValue {
                path: format!("{path}/min_battery_percent"),
                message: String::from("exceeds u8"),
            })?),
            None => None,
        },
    })
}

fn parse_boot_image(m: &VMap, path: &str) -> R<BootImage> {
    Ok(BootImage {
        header_versions: u32_seq(m, "header_versions", path)?,
        kernel_in: get_str(m, "kernel_in", path)?,
        dtb_in: get_str(m, "dtb_in", path)?,
        ramdisk_in: get_str(m, "ramdisk_in", path)?,
    })
}

fn parse_ui(m: &VMap, path: &str) -> R<UiCfg> {
    let accent = get_str(m, "accent", path)?;
    if let Some(a) = &accent {
        let valid =
            a.len() == 7 && a.starts_with('#') && a[1..].bytes().all(|b| b.is_ascii_hexdigit());
        if !valid {
            return Err(ProfileError::BadValue {
                path: format!("{path}/accent"),
                message: String::from("accent must match #RRGGBB"),
            });
        }
    }
    Ok(UiCfg {
        default_language: req_str(m, "default_language", path)?,
        rtl: req_bool(m, "rtl", path)?,
        theme: get_enum(m, "theme", path, Theme::from_word)?,
        accent,
        reduced_motion: get_bool(m, "reduced_motion", path)?.unwrap_or(false),
    })
}
