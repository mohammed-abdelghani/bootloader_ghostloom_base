//! Theme tokens (docs/02-components.md): colors as 0xRRGGBB, dark/light presets.
//! /: status must never rely on color alone — every color use here is
//! paired with text in the widgets.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeName {
    Dark,
    Light,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    pub name: ThemeName,
    /// App background.
    pub bg: u32,
    /// Card/tile surface.
    pub surface: u32,
    /// Primary text.
    pub text: u32,
    /// De-emphasized text.
    pub text_dim: u32,
    /// Accent (brand/actions).
    pub accent: u32,
    /// Success/guard-ok.
    pub ok: u32,
    /// Warning/guard-watch.
    pub warn: u32,
    /// Error/guard-block.
    pub err: u32,
}

impl Theme {
    pub const DARK: Self = Self {
        name: ThemeName::Dark,
        bg: 0x10_12_18,
        surface: 0x1A_1D_26,
        text: 0xEA_EA_F0,
        text_dim: 0x8A_8D_9A,
        accent: 0x7C_5C_FF,
        ok: 0x3F_B9_6B,
        warn: 0xE2_A8_34,
        err: 0xE5_48_4D,
    };

    pub const LIGHT: Self = Self {
        name: ThemeName::Light,
        bg: 0xF4_F5_F8,
        surface: 0xFF_FF_FF,
        text: 0x1A_1D_26,
        text_dim: 0x5C_60_6E,
        accent: 0x5A_3D_E8,
        ok: 0x1E_8E_5A,
        warn: 0xB4_7F_08,
        err: 0xC9_35_3A,
    };

    pub fn by_name(name: ThemeName) -> Self {
        match name {
            ThemeName::Dark => Self::DARK,
            ThemeName::Light => Self::LIGHT,
        }
    }

    /// Accent override from the profile `ui.accent` (#RRGGBB as u32 0xRRGGBB).
    pub const fn with_accent(self, accent: u32) -> Self {
        Self { accent, ..self }
    }
}
