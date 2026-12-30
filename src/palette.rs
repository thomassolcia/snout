//! Snout's colors, in the dark and light versions, and the choice between them. They are the same on every system, and only the order in which each one reads red, green and blue changes.

use crate::prefs;
use std::io;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub is_dark: bool,
    /// High contrast: the user chooses the colors, and Snout just obeys.
    pub is_system: bool,
    pub back: u32,
    pub field: u32,
    pub text: u32,
    pub muted: u32,
    /// The text of what is disabled.
    pub off: u32,
    pub line: u32,
    pub accent: u32,
    /// Main button and its text.
    pub button: u32,
    pub on_button: u32,
    pub pressed: u32,
    /// Highlight of the stretch searched for. It is weaker than the accent because it shows up on every row.
    pub mark: u32,
    pub on_mark: u32,
    /// Text selected in a field.
    pub select: u32,
    pub on_select: u32,
    /// The background of every other row, for whoever chose it that way.
    pub stripe: u32,
    pub hover: u32,
    pub chosen: u32,
    pub on_chosen: u32,
    pub muted_on_chosen: u32,
}

/// From `0xRRGGBB` to the order in which the system reads the color. Windows puts blue first.
pub const fn rgb(hex: u32) -> u32 {
    if cfg!(windows) {
        (hex & 0xFF) << 16 | hex & 0xFF00 | hex >> 16
    } else {
        hex
    }
}

pub const DARK: Palette = Palette {
    is_dark: true,
    is_system: false,
    back: rgb(0x1B1A18),
    field: rgb(0x282622),
    text: rgb(0xECE9E3),
    muted: rgb(0xA59F94),
    off: rgb(0xA59F94),
    line: rgb(0x38352F),
    accent: rgb(0xF2B33D),
    button: rgb(0xF2B33D),
    on_button: rgb(0x1B1A18),
    pressed: rgb(0xD6991F),
    mark: rgb(0x4D3D1E),
    on_mark: rgb(0xFFD98C),
    select: rgb(0x5A4722),
    on_select: rgb(0xFFFFFF),
    stripe: rgb(0x22201D),
    hover: rgb(0x282622),
    chosen: rgb(0x35322C),
    on_chosen: rgb(0xECE9E3),
    muted_on_chosen: rgb(0xB5AFA4),
};

pub const LIGHT: Palette = Palette {
    is_dark: false,
    is_system: false,
    back: rgb(0xFBF9F5),
    field: rgb(0xFFFFFF),
    text: rgb(0x26231E),
    muted: rgb(0x6B6458),
    off: rgb(0x6B6458),
    line: rgb(0xE2DCCF),
    accent: rgb(0xB57808),
    button: rgb(0xF2B33D),
    on_button: rgb(0x1B1A18),
    pressed: rgb(0xD6991F),
    mark: rgb(0xFFE7B8),
    on_mark: rgb(0x5E3D00),
    select: rgb(0xFFE1A6),
    on_select: rgb(0x26231E),
    stripe: rgb(0xF7F4EC),
    hover: rgb(0xF5F0E6),
    chosen: rgb(0xEEE5D3),
    on_chosen: rgb(0x26231E),
    muted_on_chosen: rgb(0x655E52),
};

/// Where the colors come from. The system's high contrast overrides any choice.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Theme {
    /// Whatever the system is using, even if it changes while Snout is open.
    Windows,
    Light,
    Dark,
}

impl Theme {
    pub const ALL: [Self; 3] = [Self::Windows, Self::Light, Self::Dark];
    pub const NAME: &str = "Theme";

    pub fn read(key: &str) -> Self {
        let place = prefs::number(key, Self::NAME).unwrap_or(0) as usize;
        *Self::ALL.get(place).unwrap_or(&Self::Windows)
    }

    pub fn write(self, key: &str) -> io::Result<()> {
        let value = (self != Self::Windows).then_some(self as u32);
        prefs::keep(key, Self::NAME, value)
    }

    pub fn is_dark(self, system: bool) -> bool {
        match self {
            Self::Windows => system,
            Self::Light => false,
            Self::Dark => true,
        }
    }
}
