//! GhostLoom Device Profile (docs/06-device-profile-reference.md): typed document, YAML-subset loader
//! (host), lint rules L-001…L-020, and the `.glp` binary codec (docs/10-design-decisions.md
//! draft). Host tools load YAML → lint → build `.glp`; the firmware decodes
//! `.glp` only (no YAML parsing, no std).

#![cfg_attr(not(feature = "std"), no_std)]
extern crate alloc;

pub mod build_prop;
pub mod error;
pub mod glp;
pub mod lint;
pub mod loader;
pub mod types;
pub mod value;
#[cfg(feature = "std")]
pub mod yaml;

pub use error::ProfileError;
pub use lint::{LintFinding, LintSeverity, is_clean, lint_profile};
pub use types::*;

impl Profile {
    /// Device capability flags derived from the profile (docs/10-design-decisions.md): the core
    /// checks these before touching a service and degrades gracefully when
    /// one is missing. TIMER/MEMORY_MAP/RESET are unconditional — the boot
    /// flow cannot run without them.
    // spec: docs/02-components.md + docs/10-design-decisions.md
    pub fn device_caps(&self) -> gl_hal::DeviceCaps {
        use gl_hal::DeviceCaps as C;
        let mut caps = C::TIMER.union(C::MEMORY_MAP).union(C::RESET);
        if self.headless != Some(true) {
            caps = caps.union(C::CONSOLE);
        }
        for m in &self.link.order {
            caps = caps.union(match m {
                LinkMedium::Uart => C::LINK_UART,
                LinkMedium::UsbCdc => C::LINK_USB,
                LinkMedium::Net => C::LINK_NET,
            });
        }
        if !self.storage.is_empty() {
            caps = caps.union(C::STORAGE);
        }
        if self.display.is_some() {
            caps = caps.union(C::FRAMEBUFFER);
        }
        if self.input.as_ref().is_some_and(|i| {
            i.keys.vol_up.is_some() || i.keys.vol_down.is_some() || i.keys.power.is_some()
        }) {
            caps = caps.union(C::KEYS);
        }
        if !self.sensors.is_empty() {
            caps = caps.union(C::SENSOR);
        }
        let c = &self.capabilities;
        if c.watchdog {
            caps = caps.union(C::WATCHDOG);
        }
        if c.rng {
            caps = caps.union(C::RNG);
        }
        if c.clock {
            caps = caps.union(C::CLOCK);
        }
        if c.irq {
            caps = caps.union(C::IRQ);
        }
        caps
    }
}

/// YAML source loading (host tools only — needs std).
#[cfg(feature = "std")]
impl Profile {
    /// Parse and load a profile from a YAML string.
    pub fn from_yaml_str(src: &str) -> Result<Profile, ProfileError> {
        let parsed = yaml::parse(src).map_err(|e| ProfileError::Yaml(e.to_string()))?;
        Profile::from_value(&parsed.root, parsed.unverified)
    }

    /// Parse and load a profile from a YAML file.
    pub fn from_yaml_file(path: &str) -> Result<Profile, ProfileError> {
        let src = std::fs::read_to_string(path)
            .map_err(|e| ProfileError::Yaml(alloc::format!("read {path}: {e}")))?;
        Self::from_yaml_str(&src)
    }
}
