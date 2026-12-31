//! Snout's colors, in the dark and light versions, following the Windows theme or what the user chose in Options.

#[cfg(any(test, debug_assertions))]
use crate::palette::rgb;
pub use crate::palette::{DARK, LIGHT, Palette, Theme};
use crate::setup::SETTINGS;
use std::io;
use windows_sys::Win32::Foundation::{COLORREF, HWND};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_COLOR_DEFAULT, DWMWA_TEXT_COLOR,
    DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    DwmSetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::{
    COLOR_GRAYTEXT, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_HOTLIGHT, COLOR_WINDOW,
    COLOR_WINDOWTEXT, GetSysColor,
};
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows_sys::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows_sys::Win32::UI::Controls::SetWindowTheme;
use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETHIGHCONTRAST, SystemParametersInfoW};
use windows_sys::core::w;

impl Theme {
    pub fn load() -> Self {
        Self::read(SETTINGS)
    }

    pub fn save(self) -> io::Result<()> {
        self.write(SETTINGS)
    }
}

fn high_contrast() -> bool {
    let mut info = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    // SAFETY: the structure has the stated size and is only filled.
    let ok = unsafe {
        SystemParametersInfoW(SPI_GETHIGHCONTRAST, info.cbSize, (&raw mut info).cast(), 0)
    };
    ok != 0 && info.dwFlags & HCF_HIGHCONTRASTON != 0
}

fn prefers_dark() -> bool {
    let (mut light, mut size) = (1u32, size_of::<u32>() as u32);
    // SAFETY: the texts are constant and the buffer has the stated size. Without the value, `light` stays 1.
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&raw mut light).cast(),
            &mut size,
        );
    }
    light == 0
}

/// The contrast themes that come with Windows 11, in the order in which [`with_system`] receives the colors. They serve to see and test high contrast without turning it on, because turning it on changes the whole computer.
#[cfg(any(test, debug_assertions))]
const CONTRAST: [(&str, [COLORREF; 6]); 4] = [
    (
        "aquatic",
        [
            rgb(0x202020),
            rgb(0xFFFFFF),
            rgb(0x8EE3F0),
            rgb(0x263B50),
            rgb(0x75E9FC),
            rgb(0xA6A6A6),
        ],
    ),
    (
        "desert",
        [
            rgb(0xFFFAEF),
            rgb(0x3D3D3D),
            rgb(0x903909),
            rgb(0xFFF5E3),
            rgb(0x1C5E75),
            rgb(0x676767),
        ],
    ),
    (
        "dusk",
        [
            rgb(0x2D3236),
            rgb(0xFFFFFF),
            rgb(0xA1BFDE),
            rgb(0x212D3B),
            rgb(0x70EBDE),
            rgb(0xA6A6A6),
        ],
    ),
    (
        "night",
        [
            rgb(0x000000),
            rgb(0xFFFFFF),
            rgb(0xD6B4FD),
            rgb(0x2B2B2B),
            rgb(0x8080FF),
            rgb(0xA6A6A6),
        ],
    ),
];

#[cfg(test)]
pub fn contrasts() -> [(&'static str, Palette); 4] {
    CONTRAST.map(|(name, colors)| (name, with_system(colors)))
}

fn system() -> Palette {
    // SAFETY: the call only queries a color.
    with_system(
        [
            COLOR_WINDOW,
            COLOR_WINDOWTEXT,
            COLOR_HIGHLIGHT,
            COLOR_HIGHLIGHTTEXT,
            COLOR_HOTLIGHT,
            COLOR_GRAYTEXT,
        ]
        .map(|index| unsafe { GetSysColor(index) }),
    )
}

/// The background, the text, the selection, the text on it, the accent and the dimmed text, which is all there is in high contrast.
fn with_system([back, text, chosen, on_chosen, hot, off]: [COLORREF; 6]) -> Palette {
    Palette {
        is_dark: false,
        is_system: true,
        back,
        field: back,
        text,
        muted: text,
        off,
        line: text,
        accent: chosen,
        button: chosen,
        on_button: on_chosen,
        pressed: chosen,
        select: chosen,
        on_select: on_chosen,
        mark: back,
        on_mark: hot,
        stripe: back,
        hover: back,
        chosen,
        on_chosen,
        muted_on_chosen: on_chosen,
    }
}

#[expect(
    clippy::not_unsafe_ptr_arg_deref,
    reason = "an HWND is only the number of a window, and Windows refuses one that does not exist"
)]
impl Palette {
    /// The colors for the theme in use right now.
    pub fn current() -> Self {
        // To see the themes without changing Windows. It doesn't exist in the release version.
        #[cfg(debug_assertions)]
        match std::env::var("SNOUT_THEME").as_deref() {
            Ok("light") => return LIGHT,
            Ok("dark") => return DARK,
            Ok(name) => {
                if let Some((_, colors)) = CONTRAST.iter().find(|theme| theme.0 == name) {
                    return with_system(*colors);
                }
            }
            _ => {}
        }
        if high_contrast() {
            system()
        } else if Theme::load().is_dark(prefers_dark()) {
            DARK
        } else {
            LIGHT
        }
    }

    /// Paints the title bar. On a Windows that doesn't know one of these requests, the bar stays as it is.
    pub fn frame(&self, window: HWND) {
        let (back, text) = if self.is_system {
            (DWMWA_COLOR_DEFAULT, DWMWA_COLOR_DEFAULT)
        } else {
            (self.back, self.text)
        };
        for (what, value) in [
            (DWMWA_USE_IMMERSIVE_DARK_MODE, self.is_dark as u32),
            (DWMWA_CAPTION_COLOR, back),
            (DWMWA_TEXT_COLOR, text),
        ] {
            // SAFETY: the three attributes are 32-bit values.
            unsafe {
                DwmSetWindowAttribute(window, what as u32, (&raw const value).cast(), 4);
            }
        }
    }

    /// Rounds a menu window and paints its outline. Windows 10 doesn't know these requests, and there it stays square.
    pub fn popup(&self, window: HWND) {
        for (what, value) in [
            (DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND as u32),
            (DWMWA_BORDER_COLOR, self.line),
        ] {
            // SAFETY: the two attributes are 32-bit values.
            unsafe {
                DwmSetWindowAttribute(window, what as u32, (&raw const value).cast(), 4);
            }
        }
    }

    /// Chooses the dark or light version of the parts Windows itself draws, such as the scroll bar.
    pub fn control(&self, window: HWND) {
        let name = if self.is_dark {
            w!("DarkMode_Explorer")
        } else {
            w!("Explorer")
        };
        // SAFETY: the text is constant.
        unsafe { SetWindowTheme(window, name, std::ptr::null()) };
    }
}

/// Lets the menus Windows draws follow the theme in use.
///
/// Windows doesn't document these two functions, reachable only by number, but it is what its own programs use. If they disappear one day, the menus go back to being light and nothing else changes.
pub fn follow_in_menus() {
    const SET_PREFERRED_APP_MODE: usize = 135;
    const FLUSH_MENU_THEMES: usize = 136;
    /// Allow dark, and only dark or light, whatever the Windows one is. In high contrast it doesn't look at this.
    const MODES: [i32; 3] = [1, 3, 2];
    // SAFETY: the signatures are the ones Windows has used since version 1903, and the library comes from the system folder.
    unsafe {
        let library = LoadLibraryExW(
            w!("uxtheme.dll"),
            std::ptr::null_mut(),
            LOAD_LIBRARY_SEARCH_SYSTEM32,
        );
        if library.is_null() {
            return;
        }
        if let Some(set) = GetProcAddress(library, SET_PREFERRED_APP_MODE as _) {
            let set: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(set);
            set(MODES[Theme::load() as usize]);
        }
        if let Some(flush) = GetProcAddress(library, FLUSH_MENU_THEMES as _) {
            let flush: unsafe extern "system" fn() = std::mem::transmute(flush);
            flush();
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Contrast between two colors by the WCAG formula, from 1 to 21.
    pub fn contrast(a: COLORREF, b: COLORREF) -> f64 {
        let light = |color: COLORREF| {
            let part = |shift: u32| {
                let c = (color >> shift & 0xFF) as f64 / 255.0;
                if c <= 0.04045 {
                    c / 12.92
                } else {
                    ((c + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * part(0) + 0.7152 * part(8) + 0.0722 * part(16) + 0.05
        };
        let (a, b) = (light(a), light(b));
        a.max(b) / a.min(b)
    }

    #[test]
    fn color_goes_in_windows_order() {
        assert_eq!(rgb(0x123456), 0x563412);
    }

    #[test]
    fn chosen_theme_overrides_the_windows_one() {
        for windows in [false, true] {
            assert_eq!(Theme::Windows.is_dark(windows), windows);
            assert!(!Theme::Light.is_dark(windows));
            assert!(Theme::Dark.is_dark(windows));
        }
    }

    #[test]
    fn theme_is_saved_and_an_unknown_one_becomes_windows() {
        use crate::pipe::wide;
        use windows_sys::Win32::System::Registry::RegDeleteTreeW;
        let key = format!(r"Software\snout-teste-tema-{}", std::process::id());
        for theme in Theme::ALL.into_iter().chain([Theme::Dark]) {
            theme.write(&key).unwrap();
            assert_eq!(Theme::read(&key), theme);
        }
        // What a newer version may have written.
        crate::prefs::keep(&key, Theme::NAME, Some(9)).unwrap();
        assert_eq!(Theme::read(&key), Theme::Windows);
        // SAFETY: the name ends in zero and the key belongs only to this test.
        unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(&key).as_ptr()) };
    }

    /// Every text and the background it appears on.
    fn texts(p: &Palette) -> [(&str, COLORREF, COLORREF); 16] {
        [
            ("texto", p.text, p.back),
            ("texto no campo", p.text, p.field),
            ("texto na linha alternada", p.text, p.stripe),
            ("secundário na linha alternada", p.muted, p.stripe),
            ("texto sob o mouse", p.text, p.hover),
            ("texto escolhido", p.on_chosen, p.chosen),
            ("secundário", p.muted, p.back),
            ("apagado", p.off, p.back),
            ("apagado no campo", p.off, p.field),
            ("secundário no campo", p.muted, p.field),
            ("secundário sob o mouse", p.muted, p.hover),
            ("secundário escolhido", p.muted_on_chosen, p.chosen),
            ("grifo", p.on_mark, p.mark),
            ("marcado no campo", p.on_select, p.select),
            ("botão", p.on_button, p.button),
            ("botão apertado", p.on_button, p.pressed),
        ]
    }

    #[test]
    fn texts_are_legible_in_both_themes() {
        for p in [DARK, LIGHT] {
            for (what, front, back) in texts(&p) {
                let got = contrast(front, back);
                assert!(got >= 4.5, "{what}, dark={}: {got:.2}", p.is_dark);
            }
            let gap = |a: COLORREF, b: COLORREF| {
                let part = |shift: u32| (a >> shift & 0xFF).abs_diff(b >> shift & 0xFF);
                part(0).max(part(8)).max(part(16))
            };
            // What is under the mouse can't pass for selected, nor disappear into the background.
            let steps = (gap(p.back, p.hover), gap(p.hover, p.chosen));
            assert!(steps.0.min(steps.1) >= 12, "dark={}: {steps:?}", p.is_dark);
            // The alternate row sits halfway: it can be seen, and so can the mouse on top of it.
            let stripe = gap(p.back, p.stripe).min(gap(p.stripe, p.hover));
            assert!(stripe >= 6, "dark={}: {stripe}", p.is_dark);
            // Faint, but not to the point of disappearing on the ordinary row, the alternate one, the selected one or the hovered one.
            for back in [p.back, p.stripe, p.chosen, p.hover] {
                let gap = gap(p.mark, back);
                assert!(gap >= 20, "highlight, dark={}: {gap}", p.is_dark);
            }
            let line = contrast(p.accent, p.field);
            assert!(line >= 3.0, "accent, dark={}: {line:.2}", p.is_dark);
        }
    }

    /// In high contrast the colors are the user's, and our part is not to pair two that weren't made for each other.
    #[test]
    fn texts_are_legible_in_contrast_themes() {
        for (name, p) in contrasts() {
            for (what, front, back) in texts(&p) {
                let got = contrast(front, back);
                assert!(got >= 4.5, "{what}, {name}: {got:.2}");
            }
            for (what, color) in [("contorno", p.line), ("destaque", p.accent)] {
                let got = contrast(color, p.back);
                assert!(got >= 3.0, "{what}, {name}: {got:.2}");
            }
        }
    }
}
