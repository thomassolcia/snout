//! As cores do Snout, na versão escura e na clara, conforme o tema do Windows ou o que a pessoa escolheu em Opções.

use crate::prefs;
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub is_dark: bool,
    /// Alto contraste: quem escolhe as cores é a pessoa, e o Snout só obedece.
    pub is_system: bool,
    pub back: COLORREF,
    pub field: COLORREF,
    pub text: COLORREF,
    pub muted: COLORREF,
    /// O texto do que está apagado.
    pub off: COLORREF,
    pub line: COLORREF,
    pub accent: COLORREF,
    /// Botão principal e o texto dele.
    pub button: COLORREF,
    pub on_button: COLORREF,
    pub pressed: COLORREF,
    /// Grifo do trecho buscado. É mais fraco que o destaque porque aparece em todas as linhas.
    pub mark: COLORREF,
    pub on_mark: COLORREF,
    /// Texto marcado num campo.
    pub select: COLORREF,
    pub on_select: COLORREF,
    /// O fundo de uma linha sim, outra não, para quem escolheu assim.
    pub stripe: COLORREF,
    pub hover: COLORREF,
    pub chosen: COLORREF,
    pub on_chosen: COLORREF,
    pub muted_on_chosen: COLORREF,
}

/// De `0xRRGGBB` para a ordem que o Windows usa, com o azul na frente.
const fn rgb(hex: u32) -> COLORREF {
    (hex & 0xFF) << 16 | hex & 0xFF00 | hex >> 16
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

/// De onde vêm as cores. O alto contraste do Windows passa na frente de qualquer escolha.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Theme {
    /// O que o Windows estiver usando, mesmo que mude com o Snout aberto.
    Windows,
    Light,
    Dark,
}

impl Theme {
    pub const ALL: [Self; 3] = [Self::Windows, Self::Light, Self::Dark];
    const NAME: &str = "Theme";

    pub fn load() -> Self {
        Self::read(SETTINGS)
    }

    pub fn save(self) -> io::Result<()> {
        self.write(SETTINGS)
    }

    fn read(key: &str) -> Self {
        let place = prefs::number(key, Self::NAME).unwrap_or(0) as usize;
        *Self::ALL.get(place).unwrap_or(&Self::Windows)
    }

    fn write(self, key: &str) -> io::Result<()> {
        let value = (self != Self::Windows).then_some(self as u32);
        prefs::keep(key, Self::NAME, value)
    }

    fn is_dark(self, windows: bool) -> bool {
        match self {
            Self::Windows => windows,
            Self::Light => false,
            Self::Dark => true,
        }
    }
}

fn high_contrast() -> bool {
    let mut info = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    // SAFETY: a estrutura tem o tamanho informado e só é preenchida.
    let ok = unsafe {
        SystemParametersInfoW(SPI_GETHIGHCONTRAST, info.cbSize, (&raw mut info).cast(), 0)
    };
    ok != 0 && info.dwFlags & HCF_HIGHCONTRASTON != 0
}

fn prefers_dark() -> bool {
    let (mut light, mut size) = (1u32, size_of::<u32>() as u32);
    // SAFETY: os textos são constantes e o buffer tem o tamanho informado. Sem o valor, `light` continua 1.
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

/// Os temas de contraste que vêm no Windows 11, na ordem em que [`with_system`] recebe as cores. Servem para ver e testar o alto contraste sem ligá-lo, porque ligar muda o computador inteiro.
#[cfg(any(test, debug_assertions))]
const CONTRAST: [(&str, [COLORREF; 6]); 4] = [
    (
        "aquatico",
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
        "deserto",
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
        "crepusculo",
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
        "noturno",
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
    // SAFETY: a chamada só consulta uma cor.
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

/// O fundo, o texto, o escolhido, o texto sobre ele, o destaque e o texto apagado, que é tudo o que se tem no alto contraste.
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
    reason = "HWND é só o número de uma janela, e o Windows recusa um que não exista"
)]
impl Palette {
    /// As cores para o tema em uso neste momento.
    pub fn current() -> Self {
        // Para ver os temas sem mexer no Windows. Não existe na versão final.
        #[cfg(debug_assertions)]
        match std::env::var("SNOUT_TEMA").as_deref() {
            Ok("claro") => return LIGHT,
            Ok("escuro") => return DARK,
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

    /// Pinta a barra de título. Num Windows que não conhece um destes pedidos, a barra fica como está.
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
            // SAFETY: os três atributos são valores de 32 bits.
            unsafe {
                DwmSetWindowAttribute(window, what as u32, (&raw const value).cast(), 4);
            }
        }
    }

    /// Arredonda a janela de um menu e pinta o contorno dela. O Windows 10 não conhece estes pedidos, e lá ela continua quadrada.
    pub fn popup(&self, window: HWND) {
        for (what, value) in [
            (DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND as u32),
            (DWMWA_BORDER_COLOR, self.line),
        ] {
            // SAFETY: os dois atributos são valores de 32 bits.
            unsafe {
                DwmSetWindowAttribute(window, what as u32, (&raw const value).cast(), 4);
            }
        }
    }

    /// Escolhe a versão escura ou clara das partes que o próprio Windows desenha, como a barra de rolagem.
    pub fn control(&self, window: HWND) {
        let name = if self.is_dark {
            w!("DarkMode_Explorer")
        } else {
            w!("Explorer")
        };
        // SAFETY: o texto é constante.
        unsafe { SetWindowTheme(window, name, std::ptr::null()) };
    }
}

/// Deixa os menus que o Windows desenha acompanharem o tema em uso.
///
/// O Windows não documenta essas duas funções, só acessíveis pelo número, mas é o que os programas dele usam. Se um dia sumirem, os menus voltam a ser claros e nada mais muda.
pub fn follow_in_menus() {
    const SET_PREFERRED_APP_MODE: usize = 135;
    const FLUSH_MENU_THEMES: usize = 136;
    /// Permitir o escuro, e só o escuro ou o claro, qualquer que seja o do Windows. No alto contraste ele não olha para isto.
    const MODES: [i32; 3] = [1, 3, 2];
    // SAFETY: as assinaturas são as que o Windows usa desde a versão 1903, e a biblioteca vem da pasta do sistema.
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

    /// Contraste entre duas cores na conta da WCAG, de 1 a 21.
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
    fn cor_vai_na_ordem_do_windows() {
        assert_eq!(rgb(0x123456), 0x563412);
    }

    #[test]
    fn tema_escolhido_vale_mais_que_o_do_windows() {
        for windows in [false, true] {
            assert_eq!(Theme::Windows.is_dark(windows), windows);
            assert!(!Theme::Light.is_dark(windows));
            assert!(Theme::Dark.is_dark(windows));
        }
    }

    #[test]
    fn tema_fica_guardado_e_um_desconhecido_vira_o_do_windows() {
        use crate::pipe::wide;
        use windows_sys::Win32::System::Registry::RegDeleteTreeW;
        let key = format!(r"Software\snout-teste-tema-{}", std::process::id());
        for theme in Theme::ALL.into_iter().chain([Theme::Dark]) {
            theme.write(&key).unwrap();
            assert_eq!(Theme::read(&key), theme);
        }
        // O que uma versão mais nova possa ter escrito.
        prefs::keep(&key, Theme::NAME, Some(9)).unwrap();
        assert_eq!(Theme::read(&key), Theme::Windows);
        // SAFETY: o nome termina em zero e a chave é só deste teste.
        unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(&key).as_ptr()) };
    }

    /// Todo texto e o fundo em que ele aparece.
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
    fn textos_sao_legiveis_nos_dois_temas() {
        for p in [DARK, LIGHT] {
            for (what, front, back) in texts(&p) {
                let got = contrast(front, back);
                assert!(got >= 4.5, "{what}, escuro={}: {got:.2}", p.is_dark);
            }
            let gap = |a: COLORREF, b: COLORREF| {
                let part = |shift: u32| (a >> shift & 0xFF).abs_diff(b >> shift & 0xFF);
                part(0).max(part(8)).max(part(16))
            };
            // O que está sob o mouse não pode passar por escolhido, nem sumir no fundo.
            let steps = (gap(p.back, p.hover), gap(p.hover, p.chosen));
            assert!(
                steps.0.min(steps.1) >= 12,
                "escuro={}: {steps:?}",
                p.is_dark
            );
            // A linha alternada fica no meio do caminho: dá para ver, e o mouse em cima dela também.
            let stripe = gap(p.back, p.stripe).min(gap(p.stripe, p.hover));
            assert!(stripe >= 6, "escuro={}: {stripe}", p.is_dark);
            // Fraco, mas não a ponto de sumir na linha comum, na alternada, na escolhida ou na do mouse.
            for back in [p.back, p.stripe, p.chosen, p.hover] {
                let gap = gap(p.mark, back);
                assert!(gap >= 20, "grifo, escuro={}: {gap}", p.is_dark);
            }
            let line = contrast(p.accent, p.field);
            assert!(line >= 3.0, "destaque, escuro={}: {line:.2}", p.is_dark);
        }
    }

    /// No alto contraste as cores são da pessoa, e o que é nosso é não juntar duas que não foram feitas uma para a outra.
    #[test]
    fn textos_sao_legiveis_nos_temas_de_contraste() {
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
