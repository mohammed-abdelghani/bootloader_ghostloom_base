//! Device description data (docs/10-design-decisions.md): capability flags the core checks
//! before touching a service, and `BspFacts` — the const facts a Board
//! Support Package carries for hardware details that have no Device Profile
//! schema field yet. Everything here is plain data (`Copy`/`&'static`), so a
//! BSP can publish it as `pub const FACTS: BspFacts` with zero allocation.

/// Capability bitflags: what the device declares it provides. The core
/// degrades gracefully on a missing capability (skips the feature with a
/// log line) — it never assumes hardware and never silently
/// downgrades a *required* security capability (docs/01-architecture.md).
// spec: docs/02-components.md + docs/10-design-decisions.md
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeviceCaps(pub u32);

impl DeviceCaps {
    pub const NONE: Self = Self(0);
    pub const TIMER: Self = Self(1 << 0);
    pub const MEMORY_MAP: Self = Self(1 << 1);
    pub const RESET: Self = Self(1 << 2);
    pub const CONSOLE: Self = Self(1 << 3);
    pub const LINK_UART: Self = Self(1 << 4);
    pub const LINK_USB: Self = Self(1 << 5);
    pub const LINK_NET: Self = Self(1 << 6);
    pub const STORAGE: Self = Self(1 << 7);
    pub const FRAMEBUFFER: Self = Self(1 << 8);
    pub const KEYS: Self = Self(1 << 9);
    pub const TOUCH: Self = Self(1 << 10);
    pub const SENSOR: Self = Self(1 << 11);
    pub const WATCHDOG: Self = Self(1 << 12);
    pub const RNG: Self = Self(1 << 13);
    pub const CLOCK: Self = Self(1 << 14);
    pub const IRQ: Self = Self(1 << 15);

    pub const fn empty(self) -> bool {
        self.0 == 0
    }

    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Visit each set capability name (for log lines).
    pub fn for_each_name(self, mut f: impl FnMut(&'static str)) {
        const ALL: &[(u32, &str)] = &[
            (DeviceCaps::TIMER.0, "timer"),
            (DeviceCaps::MEMORY_MAP.0, "memory-map"),
            (DeviceCaps::RESET.0, "reset"),
            (DeviceCaps::CONSOLE.0, "console"),
            (DeviceCaps::LINK_UART.0, "link-uart"),
            (DeviceCaps::LINK_USB.0, "link-usb"),
            (DeviceCaps::LINK_NET.0, "link-net"),
            (DeviceCaps::STORAGE.0, "storage"),
            (DeviceCaps::FRAMEBUFFER.0, "framebuffer"),
            (DeviceCaps::KEYS.0, "keys"),
            (DeviceCaps::TOUCH.0, "touch"),
            (DeviceCaps::SENSOR.0, "sensor"),
            (DeviceCaps::WATCHDOG.0, "watchdog"),
            (DeviceCaps::RNG.0, "rng"),
            (DeviceCaps::CLOCK.0, "clock"),
            (DeviceCaps::IRQ.0, "irq"),
        ];
        for &(bit, name) in ALL {
            if self.0 & bit != 0 {
                f(name);
            }
        }
    }
}

/// Ghost-blk window addresses for the bring-up/test harness (docs/01-architecture.md).
/// These are *board facts*, not profile fields yet — a production profile
/// reserves them via `reserved-memory`/no-map instead. All zeros = the
/// ghost-blk service is disabled on this device.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GhostFacts {
    /// HVC mailbox page (meta + ring control + slots).
    pub mailbox: u64,
    /// Hidden backing-store image base/size (guest-invisible).
    pub backing_base: u64,
    pub backing_size: u64,
    /// Firmware-private shadow store base/size.
    pub shadow_base: u64,
    pub shadow_size: u64,
    /// M1 Materialized guest-visible window base/size + source LBA range.
    pub mat_base: u64,
    pub mat_size: u64,
    pub mat_lba: u64,
    pub mat_blocks: u64,
}

impl GhostFacts {
    /// No ghost-blk windows (the common case for non-EL2 devices).
    pub const NONE: Self = Self {
        mailbox: 0,
        backing_base: 0,
        backing_size: 0,
        shadow_base: 0,
        shadow_size: 0,
        mat_base: 0,
        mat_size: 0,
        mat_lba: 0,
        mat_blocks: 0,
    };

    /// Whether the ghost-blk service has a complete window set.
    pub const fn enabled(self) -> bool {
        self.mailbox != 0 && self.backing_base != 0 && self.shadow_base != 0
    }
}

/// Facts a Board Support Package declares that have no Device Profile schema
/// field. Every board crate exports `pub const FACTS: BspFacts`; the runtime
/// reads it through the `board-<name>` cargo feature — never by name in core
/// code. Extend the profile schema instead when a fact deserves one
/// (docs/06-device-profile-reference.md; schema change needs an ADR).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BspFacts {
    /// Address where the boot chain stages a machine DTB the firmware can
    /// fall back to when `entry.dtb_in_x0` hands over x0 = 0 (e.g. QEMU's
    /// ELF `-kernel` path writes no DTB). 0 = no staged DTB.
    pub staged_dtb: u64,
    /// Default guest kernel cmdline for bring-up when the profile has no
    /// `handoff.cmdline_presets`. Empty = none.
    pub guest_cmdline: &'static str,
    /// Ghost-blk bring-up windows (see [`GhostFacts`]).
    pub ghost: GhostFacts,
    /// GRM stage-2 protected windows (docs/09-security-model.md G3), page-aligned.
    /// Normally derived from `guard.mmio_ranges`; the BSP may override for
    /// page-granule rounding. Empty = no protected windows.
    pub grm_protected: &'static [(u64, u64)],
}

impl BspFacts {
    /// Minimal facts: no staged DTB, no cmdline, no ghost, no GRM windows.
    pub const EMPTY: Self = Self {
        staged_dtb: 0,
        guest_cmdline: "",
        ghost: GhostFacts::NONE,
        grm_protected: &[],
    };
}

/// FFI-safe device description handed from the board package to the
/// firmware entry (docs/10-design-decisions.md). `repr(C)` plain-old-data: raw pointer+length
/// pairs replace Rust slices/`&str` so the layout is fully specified and the
/// struct can cross the asm-called `extern "C"` boundary without relying on
/// fat-pointer representation.
///
/// A board package exports `pub const DEVICE_DESC: DeviceDesc =
/// DeviceDesc::new(PROFILE_GLP, FACTS)` next to the ergonomic `PROFILE_GLP`/
/// `FACTS` consts; the runtime converts back with [`DeviceDesc::into_rust`].
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeviceDesc {
    /// `.glp` blob embedded by the board package (pointer + byte length).
    pub profile_ptr: *const u8,
    pub profile_len: usize,
    /// DTB staging fallback for `entry.dtb_in_x0` handovers that pass x0 = 0.
    pub staged_dtb: u64,
    /// Guest cmdline fallback (pointer + byte length; not NUL-terminated).
    pub guest_cmdline_ptr: *const u8,
    pub guest_cmdline_len: usize,
    /// Ghost-blk bring-up windows (see [`GhostFacts`]).
    pub ghost: GhostFacts,
    /// GRM stage-2 protected windows (pointer + element count of `(u64,u64)`
    /// base/size pairs — the element type never crosses the boundary as a
    /// value, the pointer is rebuilt into the same slice on the Rust side).
    pub grm_ptr: *const (u64, u64),
    pub grm_len: usize,
}

impl DeviceDesc {
    /// Build the FFI view of a board package's const device description.
    /// All pointers reference 'static data owned by the board package.
    pub const fn new(profile_glb: &'static [u8], facts: BspFacts) -> Self {
        Self {
            profile_ptr: profile_glb.as_ptr(),
            profile_len: profile_glb.len(),
            staged_dtb: facts.staged_dtb,
            guest_cmdline_ptr: facts.guest_cmdline.as_ptr(),
            guest_cmdline_len: facts.guest_cmdline.len(),
            ghost: facts.ghost,
            grm_ptr: facts.grm_protected.as_ptr(),
            grm_len: facts.grm_protected.len(),
        }
    }
}

// Rebuilding the Rust-side `(profile_glb, BspFacts)` pair lives in
// `gl-runtime` (`init_device`) — gl-hal forbids `unsafe_code`, and turning
// raw pointer+len pairs back into slices is inherently unsafe; the decode
// belongs at the single consumer, next to the FFI entry point.

// FFI layout lock: the firmware entry passes this struct across the asm
// boundary — any layout drift must be a deliberate, reviewed change. The
// asserted values are the aarch64/riscv64 (LP64) layout; a 32-bit port must
// revisit them on purpose, not silently.
const _: () = {
    assert!(core::mem::size_of::<GhostFacts>() == 72);
    assert!(core::mem::size_of::<DeviceDesc>() == 128);
    assert!(core::mem::align_of::<DeviceDesc>() == 8);
    assert!(core::mem::offset_of!(DeviceDesc, profile_ptr) == 0);
    assert!(core::mem::offset_of!(DeviceDesc, profile_len) == 8);
    assert!(core::mem::offset_of!(DeviceDesc, staged_dtb) == 16);
    assert!(core::mem::offset_of!(DeviceDesc, guest_cmdline_ptr) == 24);
    assert!(core::mem::offset_of!(DeviceDesc, guest_cmdline_len) == 32);
    assert!(core::mem::offset_of!(DeviceDesc, ghost) == 40);
    assert!(core::mem::offset_of!(DeviceDesc, grm_ptr) == 112);
    assert!(core::mem::offset_of!(DeviceDesc, grm_len) == 120);
};

/// RAM region descriptor used by device descriptions (mirrors
/// [`MemRegion`] without the kind — device RAM is always usable; reserved
/// ranges come from the profile `memory.forbidden_ranges`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RamDesc {
    pub base: u64,
    pub size: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_caps_contains_union_empty() {
        let caps = DeviceCaps::CONSOLE.union(DeviceCaps::TIMER);
        assert!(!caps.empty());
        assert!(caps.contains(DeviceCaps::CONSOLE));
        assert!(caps.contains(DeviceCaps::TIMER));
        assert!(!caps.contains(DeviceCaps::STORAGE));
        assert!(DeviceCaps::NONE.empty());
        assert!(!DeviceCaps::NONE.contains(DeviceCaps::TIMER));
    }

    #[test]
    fn device_caps_names_cover_every_bit() {
        // for_each_name must name every defined capability exactly once.
        let mut names = 0usize;
        DeviceCaps(0x7fff).for_each_name(|_| names += 1);
        assert_eq!(names, 15);
        let mut seen_timer = false;
        DeviceCaps::TIMER.for_each_name(|n| seen_timer |= n == "timer");
        assert!(seen_timer);
    }

    #[test]
    fn ghost_facts_none_is_disabled() {
        assert!(!GhostFacts::NONE.enabled());
        let mut g = GhostFacts::NONE;
        g.mailbox = 0x8000_0000;
        g.backing_base = 0x8000_1000;
        g.shadow_base = 0x8000_2000;
        assert!(g.enabled());
        // Partial windows stay disabled — all three bases are required.
        g.shadow_base = 0;
        assert!(!g.enabled());
    }

    #[test]
    fn bsp_facts_empty_is_neutral() {
        assert_eq!(BspFacts::EMPTY.staged_dtb, 0);
        assert_eq!(BspFacts::EMPTY.guest_cmdline, "");
        assert!(!BspFacts::EMPTY.ghost.enabled());
        assert!(BspFacts::EMPTY.grm_protected.is_empty());
    }

    #[test]
    fn device_desc_new_carries_pointer_len_pairs() {
        static GLB: &[u8] = b"glp-blob";
        static CMD: &str = "console=ttyAMA0";
        static GRM: &[(u64, u64)] = &[(0x1000, 0x100), (0x2000, 0x200)];
        let facts = BspFacts {
            staged_dtb: 0xdead_0000,
            guest_cmdline: CMD,
            ghost: GhostFacts::NONE,
            grm_protected: GRM,
        };
        let d = DeviceDesc::new(GLB, facts);
        // Pointer identity + lengths — dereferencing would need unsafe,
        // which this crate forbids; the decode-side read is covered by
        // gl-runtime's init_device tests on real board consts.
        assert_eq!(d.profile_ptr, GLB.as_ptr());
        assert_eq!(d.profile_len, GLB.len());
        assert_eq!(d.staged_dtb, 0xdead_0000);
        assert_eq!(d.guest_cmdline_ptr, CMD.as_ptr());
        assert_eq!(d.guest_cmdline_len, CMD.len());
        assert_eq!(d.grm_ptr, GRM.as_ptr());
        assert_eq!(d.grm_len, GRM.len());
        assert_eq!(d.ghost, GhostFacts::NONE);
    }
}
