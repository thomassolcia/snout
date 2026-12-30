//! O desenho das partes que têm a cara do Snout: a linha da lista, o título das colunas, o campo de busca e os botões.

#![expect(
    clippy::not_unsafe_ptr_arg_deref,
    reason = "HDC e HWND são só o número de uma folha ou de uma janela, e o Windows recusa um que não exista"
)]

use crate::fold::to_utf16;
use crate::theme::Palette;
use std::ops::Range;
use windows_sys::Win32::Foundation::{COLORREF, HWND, RECT, SIZE};
use windows_sys::Win32::Graphics::Gdi::{
    ETO_CLIPPED, ETO_OPAQUE, ExtTextOutW, GetTextExtentExPointW, GetTextMetricsW, HDC, SetBkColor,
    SetBkMode, SetTextColor, TEXTMETRICW, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::{
    DRAWITEMSTRUCT, LoadIconWithScaleDown, ODS_DISABLED, ODS_FOCUS, ODS_NOFOCUSRECT, ODS_SELECTED,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowTextW, HICON};

/// Número do ícone nos recursos do programa.
pub const ICON: windows_sys::core::PCWSTR = 1 as _;
const DOTS: u16 = '…' as u16;

/// O nosso ícone, neste tamanho. Quando não há um desenho exato, o maior seguinte é reduzido com cuidado, coisa que o `LoadImageW` não faz. Quem pede apaga depois.
pub fn load_icon(side: i32) -> HICON {
    let mut icon = std::ptr::null_mut();
    // SAFETY: o ícone vem dos recursos do próprio programa. Se falhar, `icon` continua nulo e nada é desenhado.
    unsafe {
        let program = GetModuleHandleW(std::ptr::null());
        LoadIconWithScaleDown(program, ICON, side, side, &mut icon);
    }
    icon
}

pub fn fill(dc: HDC, area: &RECT, color: COLORREF) {
    // SAFETY: sem texto, a chamada só pinta o retângulo.
    unsafe {
        SetBkColor(dc, color);
        ExtTextOutW(
            dc,
            0,
            0,
            ETO_OPAQUE,
            area,
            std::ptr::null(),
            0,
            std::ptr::null(),
        );
    }
}

/// Quantas unidades cabem em `room` e quanto elas ocupam.
fn measure(dc: HDC, units: &[u16], room: i32) -> (usize, i32) {
    let (mut fits, mut size) = (0, SIZE::default());
    // SAFETY: o texto tem o tamanho informado e as saídas só são preenchidas.
    unsafe {
        GetTextExtentExPointW(
            dc,
            units.as_ptr(),
            units.len() as i32,
            room.max(0),
            &mut fits,
            std::ptr::null_mut(),
            &mut size,
        );
    }
    (fits as usize, size.cx)
}

pub fn width(dc: HDC, units: &[u16]) -> i32 {
    if units.is_empty() {
        0
    } else {
        measure(dc, units, i32::MAX).1
    }
}

pub fn height(dc: HDC) -> i32 {
    let mut metrics = TEXTMETRICW::default();
    // SAFETY: a estrutura só é preenchida.
    unsafe { GetTextMetricsW(dc, &mut metrics) };
    metrics.tmHeight
}

/// Troca o fim por reticências se não couber. Devolve também quanto do original ficou.
fn shorten(dc: HDC, units: &[u16], room: i32) -> (Vec<u16>, usize) {
    if units.is_empty() || width(dc, units) <= room {
        return (units.to_vec(), units.len());
    }
    let (mut keep, _) = measure(dc, units, room - width(dc, &[DOTS]));
    if keep > 0 && (0xD800..0xDC00).contains(&units[keep - 1]) {
        keep -= 1;
    }
    let mut out = units[..keep].to_vec();
    out.push(DOTS);
    (out, keep)
}

#[derive(Clone, Copy, Default)]
pub struct Ink {
    pub text: COLORREF,
    pub mark: COLORREF,
    pub on_mark: COLORREF,
}

/// Escreve no meio da altura de `area`, com os trechos de `marks` grifados.
pub fn text(dc: HDC, area: &RECT, units: &[u16], marks: &[Range<usize>], ink: Ink) {
    let (shown, keep) = shorten(dc, units, area.right - area.left);
    let tall = height(dc);
    let top = area.top + (area.bottom - area.top - tall) / 2;
    let write = |options, clip: &RECT| {
        // SAFETY: o texto tem o tamanho informado e o retângulo vive durante a chamada.
        unsafe {
            ExtTextOutW(
                dc,
                area.left,
                top,
                options,
                clip,
                shown.as_ptr(),
                shown.len() as u32,
                std::ptr::null(),
            );
        }
    };
    // SAFETY: as chamadas só mudam como o texto é desenhado.
    unsafe {
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, ink.text);
    }
    write(ETO_CLIPPED, area);
    for mark in marks {
        let (start, end) = (mark.start.min(keep), mark.end.min(keep));
        if start == end {
            continue;
        }
        // O texto inteiro é escrito de novo, mas só aparece dentro do grifo. Assim as letras ficam no mesmo lugar de antes.
        let clip = RECT {
            left: area.left + width(dc, &shown[..start]),
            top: top.max(area.top),
            right: (area.left + width(dc, &shown[..end])).min(area.right),
            bottom: (top + tall).min(area.bottom),
        };
        // SAFETY: as chamadas só mudam as cores.
        unsafe {
            SetTextColor(dc, ink.on_mark);
            SetBkColor(dc, ink.mark);
        }
        write(ETO_CLIPPED | ETO_OPAQUE, &clip);
    }
}

/// Onde acaba a primeira linha de um texto que não cabe em `room`: depois de um espaço ou traço, se houver um perto do fim, ou onde der.
fn split(dc: HDC, units: &[u16], room: i32) -> usize {
    if units.is_empty() {
        return 0;
    }
    let (fits, _) = measure(dc, units, room);
    if fits >= units.len() {
        return units.len();
    }
    // O ponto só serve se não houver outro lugar, porque quase sempre é o da extensão.
    for pauses in [&b" -_"[..], b".,"] {
        let is_pause = |unit: &u16| u8::try_from(*unit).is_ok_and(|b| pauses.contains(&b));
        if let Some(at) = units[..fits].iter().rposition(is_pause) {
            let cut = at + 1;
            if cut * 2 >= fits || width(dc, &units[cut..]) <= room {
                return cut;
            }
        }
    }
    let is_half = fits > 0 && (0xD800..0xDC00).contains(&units[fits - 1]);
    fits - is_half as usize
}
/// Escreve um nome no centro de `area`, em até duas linhas.
pub fn name(dc: HDC, area: &RECT, units: &[u16], marks: &[Range<usize>], ink: Ink) {
    let (room, tall) = (area.right - area.left, height(dc));
    let cut = split(dc, units, room);
    let mut top = area.top;
    for part in [0..cut, cut..units.len()] {
        if part.is_empty() {
            continue;
        }
        let place = |at: usize| at.clamp(part.start, part.end) - part.start;
        let marks: Vec<_> = marks.iter().map(|m| place(m.start)..place(m.end)).collect();
        let units = &units[part.clone()];
        let wide = width(dc, units).min(room);
        let left = area.left + (room - wide) / 2;
        let line = RECT {
            left,
            top,
            right: left + wide,
            bottom: top + tall,
        };
        text(dc, &line, units, &marks, ink);
        top += tall;
    }
}

/// A seta de ordenação, uma pilha de linhas cada vez mais largas.
pub fn arrow(dc: HDC, left: i32, middle: i32, rows: i32, is_down: bool, color: COLORREF) {
    for row in 0..rows {
        let half = if is_down { rows - 1 - row } else { row };
        let top = middle - rows / 2 + row;
        let line = RECT {
            left: left + rows - 1 - half,
            top,
            right: left + rows + half,
            bottom: top + 1,
        };
        fill(dc, &line, color);
    }
}

/// O fundo do campo de busca, com os cantos amaciados e a linha de baixo na cor de destaque.
pub fn field(
    dc: HDC,
    area: &RECT,
    back: COLORREF,
    line: COLORREF,
    under: COLORREF,
    around: COLORREF,
    thick: i32,
) {
    fill(dc, area, line);
    let inside = RECT {
        left: area.left + 1,
        top: area.top + 1,
        right: area.right - 1,
        bottom: area.bottom - 1,
    };
    fill(dc, &inside, back);
    fill(
        dc,
        &RECT {
            top: area.bottom - thick,
            ..*area
        },
        under,
    );
    soften(dc, area, around);
}

/// Um botão que a janela desenha. O principal vem na cor do Snout, e `thick` é a grossura do contorno do foco.
pub fn button(item: &DRAWITEMSTRUCT, p: &Palette, is_primary: bool, thick: i32) {
    let area = item.rcItem;
    let is_pressed = item.itemState & ODS_SELECTED != 0;
    let (back, mut front, line) = match (is_primary, is_pressed) {
        (true, false) => (p.button, p.on_button, p.button),
        (true, true) => (p.mark, p.on_mark, p.accent),
        (false, false) => (p.field, p.text, p.line),
        (false, true) => (p.chosen, p.on_chosen, p.line),
    };
    if item.itemState & ODS_DISABLED != 0 {
        front = p.muted;
    }
    fill(item.hDC, &area, line);
    fill(item.hDC, &inset(&area, 1), back);
    if item.itemState & ODS_FOCUS != 0 && item.itemState & ODS_NOFOCUSRECT == 0 {
        fill(item.hDC, &inset(&area, thick), front);
        fill(item.hDC, &inset(&area, thick + 1), back);
    }
    soften(item.hDC, &area, p.back);
    let label = label(item.hwndItem);
    let mut middle = area;
    middle.left += (area.right - area.left - width(item.hDC, &label)) / 2;
    let ink = Ink {
        text: front,
        ..Ink::default()
    };
    text(item.hDC, &middle, &label, &[], ink);
}

pub fn inset(area: &RECT, by: i32) -> RECT {
    RECT {
        left: area.left + by,
        top: area.top + by,
        right: area.right - by,
        bottom: area.bottom - by,
    }
}

/// O que está escrito num botão.
pub fn label(button: HWND) -> Vec<u16> {
    let mut units = [0; 128];
    // SAFETY: o buffer tem o tamanho informado.
    let len = unsafe { GetWindowTextW(button, units.as_mut_ptr(), units.len() as i32) };
    to_utf16(String::from_utf16_lossy(&units[..len as usize]).as_bytes())
}

/// Tira o pixel de cada canto, o bastante para um retângulo não parecer cortado a faca.
pub fn soften(dc: HDC, area: &RECT, around: COLORREF) {
    for (x, y) in [
        (area.left, area.top),
        (area.right - 1, area.top),
        (area.left, area.bottom - 1),
        (area.right - 1, area.bottom - 1),
    ] {
        let corner = RECT {
            left: x,
            top: y,
            right: x + 1,
            bottom: y + 1,
        };
        fill(dc, &corner, around);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Graphics::Gdi::{
        CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetPixel,
        ReleaseDC, SelectObject,
    };

    /// Uma folha em memória, para conferir os pixels sem abrir janela.
    fn on_paper(check: impl FnOnce(HDC)) {
        // SAFETY: tudo o que é criado aqui é desfeito aqui, na ordem inversa.
        unsafe {
            let screen = GetDC(std::ptr::null_mut());
            let dc = CreateCompatibleDC(screen);
            let paper = CreateCompatibleBitmap(screen, 400, 40);
            let old = SelectObject(dc, paper);
            fill(dc, &area(400), 0);
            check(dc);
            SelectObject(dc, old);
            DeleteObject(paper);
            DeleteDC(dc);
            ReleaseDC(std::ptr::null_mut(), screen);
        }
    }

    fn area(right: i32) -> RECT {
        RECT {
            left: 0,
            top: 0,
            right,
            bottom: 40,
        }
    }

    const INK: Ink = Ink {
        text: 0xFFFFFF,
        mark: 0x0000FF,
        on_mark: 0x00FF00,
    };

    #[test]
    fn texto_comprido_ganha_reticencias_e_cabe() {
        on_paper(|dc| {
            let units = to_utf16("relatório de um nome bem comprido 🎉🎉🎉🎉.txt".as_bytes());
            assert_eq!(shorten(dc, &units, 5000), (units.clone(), units.len()));
            for room in [0, 5, 60, 150, 200, 230, 260] {
                let (shown, keep) = shorten(dc, &units, room);
                assert_eq!(shown.last(), Some(&DOTS));
                assert_eq!(shown[..keep], units[..keep]);
                assert!(room < 20 || width(dc, &shown) <= room, "{room}");
                assert!(
                    String::from_utf16(&shown).is_ok(),
                    "emoji partido em {room}"
                );
            }
        });
    }

    #[test]
    fn grifo_cobre_so_o_trecho_achado() {
        on_paper(|dc| {
            let units = to_utf16(b"abcdef");
            text(dc, &area(400), &units, std::slice::from_ref(&(2..4)), INK);
            let (start, end) = (width(dc, &units[..2]), width(dc, &units[..4]));
            let top = (40 - height(dc)) / 2;
            // SAFETY: a chamada só lê um pixel da folha.
            let at = |x| unsafe { GetPixel(dc, x, top) };
            assert_eq!((at(start - 1), at(start)), (0, INK.mark));
            assert_eq!((at(end - 1), at(end)), (INK.mark, 0));
        });
    }

    #[test]
    fn nome_comprido_quebra_em_duas_linhas_sem_perder_nada() {
        on_paper(|dc| {
            let units = to_utf16("praia com a família no verão.jpg".as_bytes());
            assert_eq!(split(dc, &units, 5000), units.len());
            assert_eq!(split(dc, &[], 100), 0);
            for room in [60, 80, 100, 140] {
                let cut = split(dc, &units, room);
                assert!(cut > 0 && cut < units.len(), "{room}");
                assert!(width(dc, &units[..cut]) <= room, "{room}");
                assert_eq!(units[cut - 1], b' ' as u16, "{room}");
            }
            // A extensão sozinha embaixo parece outra coisa. O nome quebra antes, se o resto couber.
            for (name, first) in [
                ("estrada para a serra.jpg", "estrada para a "),
                ("praia ao entardecer.jpg", "praia ao "),
            ] {
                let units = to_utf16(name.as_bytes());
                let room = width(dc, &units[..units.len() - 3]) + 1;
                assert_eq!(split(dc, &units, room), first.len(), "{name}");
            }
            // Sem lugar bom para quebrar, quebra onde der, mas não no meio de um emoji.
            let party = to_utf16("🎉🎉🎉🎉🎉🎉🎉🎉".as_bytes());
            for room in 0..60 {
                let cut = split(dc, &party, room);
                assert_eq!(cut % 2, 0, "{room}");
            }
        });
    }

    #[test]
    fn grifo_nao_passa_das_reticencias() {
        on_paper(|dc| {
            let units = to_utf16(b"abcdefghijklmnopqrstuvwxyz");
            let (_, keep) = shorten(dc, &units, 60);
            text(dc, &area(60), &units, std::slice::from_ref(&(1..26)), INK);
            let end = width(dc, &units[..keep]);
            let top = (40 - height(dc)) / 2;
            // SAFETY: a chamada só lê um pixel da folha.
            let at = |x| unsafe { GetPixel(dc, x, top) };
            assert_eq!((at(end - 1), at(end)), (INK.mark, 0));
        });
    }
}
