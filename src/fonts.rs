//! The Windows fonts: the one the user chose and the symbol one. The sizes and the symbol numbers are in `design`.

use crate::design::SYMBOL;
use crate::pipe::wide;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Gdi::{
    CreateFontIndirectW, DEFAULT_CHARSET, DeleteObject, GGI_MARK_NONEXISTING_GLYPHS, GetDC,
    GetGlyphIndicesW, GetTextFaceW, HFONT, LOGFONTW, ReleaseDC, SelectObject,
};
use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, SystemParametersInfoForDpi};
use windows_sys::Win32::UI::WindowsAndMessaging::{NONCLIENTMETRICSW, SPI_GETNONCLIENTMETRICS};

const STRONG: i32 = 600;

/// The font the user chose in Windows, at this size. Whoever asks for it deletes it later.
pub fn letter(dpi: u32, (up, down): (i32, i32), is_strong: bool) -> HFONT {
    let mut metrics = NONCLIENTMETRICSW {
        cbSize: size_of::<NONCLIENTMETRICSW>() as u32,
        ..Default::default()
    };
    // SAFETY: the structure has the size given, and the font description lives through the call.
    unsafe {
        let (what, size) = (SPI_GETNONCLIENTMETRICS, metrics.cbSize);
        SystemParametersInfoForDpi(what, size, (&raw mut metrics).cast(), 0, dpi);
        let mut font = metrics.lfMessageFont;
        font.lfHeight = font.lfHeight * up / down;
        if is_strong {
            font.lfWeight = STRONG;
        }
        CreateFontIndirectW(&font)
    }
}

/// The scale of the monitor the window is on: 96 is 100%.
#[expect(
    clippy::not_unsafe_ptr_arg_deref,
    reason = "an HWND is only the number of a window, and Windows refuses one that does not exist"
)]
pub fn dpi_of(window: HWND) -> u32 {
    // To see the screens at another scale without touching Windows. It does not exist in the release version.
    #[cfg(debug_assertions)]
    if let Some(dpi) = std::env::var("SNOUT_SCALE")
        .ok()
        .and_then(|n| n.parse::<u32>().ok())
    {
        return dpi * 96 / 100;
    }
    // SAFETY: the call only queries.
    unsafe { GetDpiForWindow(window) }
}

/// That of Windows 11, with a thinner stroke, and that of 10.
pub const SYMBOLS: [&str; 2] = ["Segoe Fluent Icons", "Segoe MDL2 Assets"];

fn symbols_named(name: &str, side: i32) -> HFONT {
    let mut font = LOGFONTW {
        lfHeight: -side,
        lfCharSet: DEFAULT_CHARSET,
        ..Default::default()
    };
    let name = wide(name);
    font.lfFaceName[..name.len()].copy_from_slice(&name);
    // SAFETY: the structure lives through the call.
    unsafe { CreateFontIndirectW(&font) }
}

/// The symbol font, already at the size of this monitor. Whoever asks for it deletes it later.
pub fn symbols(side: i32) -> HFONT {
    let make = |name: &str| symbols_named(name, side);
    let fine = make(SYMBOLS[0]);
    if face(fine) == SYMBOLS[0] {
        return fine;
    }
    // SAFETY: the font was created here and nobody else has it.
    unsafe { DeleteObject(fine) };
    make(SYMBOLS[1])
}

/// The symbols missing from the font with this name. All of them, if Windows does not have the font itself. Only the tests ask.
pub fn missing(name: &str, symbols: &[u16]) -> Vec<u16> {
    let font = symbols_named(name, SYMBOL);
    let mut places = vec![0; symbols.len()];
    let is_there = face(font) == name;
    // SAFETY: the sheet and the font are given back here, and both lists have the same size.
    unsafe {
        let screen: HWND = std::ptr::null_mut();
        let dc = GetDC(screen);
        let old = SelectObject(dc, font);
        let (count, out) = (symbols.len() as i32, places.as_mut_ptr());
        GetGlyphIndicesW(
            dc,
            symbols.as_ptr(),
            count,
            out,
            GGI_MARK_NONEXISTING_GLYPHS,
        );
        SelectObject(dc, old);
        ReleaseDC(screen, dc);
        DeleteObject(font);
    }
    let pairs = symbols.iter().zip(places);
    pairs
        .filter(|(_, place)| !is_there || *place == u16::MAX)
        .map(|(symbol, _)| *symbol)
        .collect()
}

/// The name of the font Windows put in place of the one asked for. Without the one requested, it picks another without saying.
fn face(font: HFONT) -> String {
    let mut name = [0; 32];
    // SAFETY: the sheet is given back here with the font it had, and the buffer has the size given.
    let len = unsafe {
        let screen: HWND = std::ptr::null_mut();
        let dc = GetDC(screen);
        let old = SelectObject(dc, font);
        let len = GetTextFaceW(dc, name.len() as i32, name.as_mut_ptr());
        SelectObject(dc, old);
        ReleaseDC(screen, dc);
        len
    };
    String::from_utf16_lossy(&name[..(len as usize).saturating_sub(1)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::design::*;
    use crate::paint;

    #[test]
    fn fonts_grow_in_the_order_of_the_rules() {
        let sizes = [LIST_TEXT, SCREEN_TEXT, FIELD_TEXT, HEAD_TEXT];
        for dpi in [96, 144, 192] {
            // SAFETY: the sheet is given back here, with the font it had, and the fonts are deleted after use.
            let tall = sizes.map(|size| unsafe {
                let font = letter(dpi, size, false);
                let dc = GetDC(std::ptr::null_mut());
                let old = SelectObject(dc, font);
                let tall = paint::height(dc);
                SelectObject(dc, old);
                ReleaseDC(std::ptr::null_mut(), dc);
                DeleteObject(font);
                tall
            });
            // That of the screens and that of the search field are so close that, depending on the monitor, they come out the same.
            let is_ordered = tall[0] < tall[1] && tall[1] <= tall[2] && tall[2] < tall[3];
            assert!(is_ordered, "{dpi}: {tall:?}");
            // Each one fits in the line the rules give it.
            let fits = |tall: i32, room: i32| tall <= room * dpi as i32 / 96;
            assert!(fits(tall[1], LINE) && fits(tall[2], FIELD) && fits(tall[3], HEAD));
        }
    }

    #[test]
    fn symbols_exist_on_this_windows() {
        let font = symbols(SYMBOL);
        let got = face(font);
        assert!(SYMBOLS.contains(&got.as_str()), "{got}");
        // SAFETY: the font was created here.
        unsafe { DeleteObject(font) };
        for name in SYMBOLS {
            let all = [SEARCH, STAR, STAR_FULL, DOWN, UP, CHECK, DOT, NEXT];
            assert_eq!(missing(name, &all), [], "{name}");
            // A number neither of the two uses.
            assert_eq!(missing(name, &[CHECK, 0xE000]), [0xE000], "{name}");
        }
    }
}
