//! As letras do Windows: a que a pessoa escolheu e a dos símbolos. Os tamanhos e os números dos símbolos estão em `design`.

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

/// A letra que a pessoa escolheu no Windows, neste tamanho. Quem pede apaga depois.
pub fn letter(dpi: u32, (up, down): (i32, i32), is_strong: bool) -> HFONT {
    let mut metrics = NONCLIENTMETRICSW {
        cbSize: size_of::<NONCLIENTMETRICSW>() as u32,
        ..Default::default()
    };
    // SAFETY: a estrutura tem o tamanho informado, e a descrição da letra vive durante a chamada.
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

/// A escala do monitor em que a janela está: 96 é 100%.
#[expect(
    clippy::not_unsafe_ptr_arg_deref,
    reason = "HWND é só o número de uma janela, e o Windows recusa um que não exista"
)]
pub fn dpi_of(window: HWND) -> u32 {
    // Para ver as telas em outra escala sem mexer no Windows. Não existe na versão final.
    #[cfg(debug_assertions)]
    if let Some(dpi) = std::env::var("SNOUT_ESCALA")
        .ok()
        .and_then(|n| n.parse::<u32>().ok())
    {
        return dpi * 96 / 100;
    }
    // SAFETY: a chamada só consulta.
    unsafe { GetDpiForWindow(window) }
}

/// A do Windows 11, de traço mais fino, e a do 10.
pub const SYMBOLS: [&str; 2] = ["Segoe Fluent Icons", "Segoe MDL2 Assets"];

fn symbols_named(name: &str, side: i32) -> HFONT {
    let mut font = LOGFONTW {
        lfHeight: -side,
        lfCharSet: DEFAULT_CHARSET,
        ..Default::default()
    };
    let name = wide(name);
    font.lfFaceName[..name.len()].copy_from_slice(&name);
    // SAFETY: a estrutura vive durante a chamada.
    unsafe { CreateFontIndirectW(&font) }
}

/// A letra dos símbolos, já no tamanho deste monitor. Quem pede apaga depois.
pub fn symbols(side: i32) -> HFONT {
    let make = |name: &str| symbols_named(name, side);
    let fine = make(SYMBOLS[0]);
    if face(fine) == SYMBOLS[0] {
        return fine;
    }
    // SAFETY: a letra foi criada aqui e ninguém mais a tem.
    unsafe { DeleteObject(fine) };
    make(SYMBOLS[1])
}

/// Os símbolos que faltam na letra com este nome. Todos, se o Windows não tiver a própria letra. Só os testes perguntam.
pub fn missing(name: &str, symbols: &[u16]) -> Vec<u16> {
    let font = symbols_named(name, SYMBOL);
    let mut places = vec![0; symbols.len()];
    let is_there = face(font) == name;
    // SAFETY: a folha e a letra são devolvidas aqui, e as duas listas têm o mesmo tamanho.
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

/// O nome da letra que o Windows pôs no lugar da pedida. Sem a que se pediu, ele escolhe outra sem avisar.
fn face(font: HFONT) -> String {
    let mut name = [0; 32];
    // SAFETY: a folha é devolvida aqui com a letra que tinha, e o buffer tem o tamanho informado.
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
    fn letras_crescem_na_ordem_das_regras() {
        let sizes = [LIST_TEXT, SCREEN_TEXT, FIELD_TEXT, HEAD_TEXT];
        for dpi in [96, 144, 192] {
            // SAFETY: a folha é devolvida aqui, com a letra que tinha, e as letras são apagadas depois do uso.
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
            // A das telas e a do campo de busca são tão próximas que, conforme o monitor, dão no mesmo.
            let is_ordered = tall[0] < tall[1] && tall[1] <= tall[2] && tall[2] < tall[3];
            assert!(is_ordered, "{dpi}: {tall:?}");
            // Cada uma cabe na linha que as regras dão a ela.
            let fits = |tall: i32, room: i32| tall <= room * dpi as i32 / 96;
            assert!(fits(tall[1], LINE) && fits(tall[2], FIELD) && fits(tall[3], HEAD));
        }
    }

    #[test]
    fn simbolos_existem_neste_windows() {
        let font = symbols(SYMBOL);
        let got = face(font);
        assert!(SYMBOLS.contains(&got.as_str()), "{got}");
        // SAFETY: a letra foi criada aqui.
        unsafe { DeleteObject(font) };
        for name in SYMBOLS {
            let all = [SEARCH, STAR, STAR_FULL, DOWN, UP, CHECK, DOT, NEXT];
            assert_eq!(missing(name, &all), [], "{name}");
            // Um número que nenhuma das duas usa.
            assert_eq!(missing(name, &[CHECK, 0xE000]), [0xE000], "{name}");
        }
    }
}
