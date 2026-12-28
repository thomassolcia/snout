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
    BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, ETO_CLIPPED, ETO_OPAQUE, ExtTextOutW,
    GetTextExtentExPointW, GetTextMetricsW, HDC, SetBkColor, SetBkMode, SetDIBitsToDevice,
    SetTextColor, TEXTMETRICW, TRANSPARENT,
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
    /// O que há atrás do texto, para arredondar o grifo.
    pub back: COLORREF,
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
        Round {
            back: ink.mark,
            line: ink.mark,
            edge: 0,
            around: ink.back,
            radius: tall / 5,
            under: None,
        }
        .draw(dc, &clip);
        // SAFETY: a chamada só muda a cor.
        unsafe { SetTextColor(dc, ink.on_mark) };
        write(ETO_CLIPPED, &clip);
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

/// O maior canto que desenhamos: o de 6 num monitor a 500%.
const ROUNDEST: usize = 32;

/// Um retângulo de cantos redondos. O GDI só faz esses cantos serrilhados, então os quatro são calculados ponto a ponto.
#[derive(Clone, Copy)]
pub struct Round {
    pub back: COLORREF,
    pub line: COLORREF,
    /// A grossura do contorno.
    pub edge: i32,
    pub around: COLORREF,
    pub radius: i32,
    /// A cor e a grossura do traço de baixo.
    pub under: Option<(COLORREF, i32)>,
}

/// `much` vai de 0, só a primeira, a 1, só a segunda.
fn mix(a: COLORREF, b: COLORREF, much: f32) -> COLORREF {
    let part = |shift: u32| {
        let (a, b) = ((a >> shift & 0xFF) as f32, (b >> shift & 0xFF) as f32);
        ((a + (b - a) * much).round() as u32) << shift
    };
    part(0) | part(8) | part(16)
}

impl Round {
    pub fn draw(&self, dc: HDC, area: &RECT) {
        let (wide, tall) = (area.right - area.left, area.bottom - area.top);
        if wide <= 0 || tall <= 0 {
            return;
        }
        fill(dc, area, self.line);
        if self.back != self.line {
            fill(dc, &inset(area, self.edge), self.back);
        }
        if let Some((color, thick)) = self.under {
            let top = area.bottom - thick;
            fill(dc, &RECT { top, ..*area }, color);
        }
        let side = self.radius.min(wide / 2).min(tall / 2).min(ROUNDEST as i32);
        if side <= 0 {
            return;
        }
        for is_right in [false, true] {
            for is_low in [false, true] {
                self.corner(dc, area, side, is_right, is_low);
            }
        }
    }

    fn corner(&self, dc: HDC, area: &RECT, side: i32, is_right: bool, is_low: bool) {
        let mut dots = [0_u32; ROUNDEST * ROUNDEST];
        for (at, dot) in dots[..(side * side) as usize].iter_mut().enumerate() {
            let (x, y) = (at as i32 % side, at as i32 / side);
            // Contados a partir da ponta do retângulo, qualquer que seja ela.
            let x = if is_right { side - 1 - x } else { x };
            let y = if is_low { side - 1 - y } else { y };
            let part = |n: i32| side as f32 - n as f32 - 0.5;
            let far = part(x).hypot(part(y));
            let reach = |radius: i32| (radius as f32 - far + 0.5).clamp(0.0, 1.0);
            let body = match self.under {
                Some((color, thick)) if is_low && y < thick => color,
                _ => mix(self.line, self.back, reach(side - self.edge)),
            };
            // A imagem guarda o azul primeiro, e a cor do Windows, o vermelho.
            *dot = mix(self.around, body, reach(side)).swap_bytes() >> 8;
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: side,
                biHeight: -side,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let left = if is_right {
            area.right - side
        } else {
            area.left
        };
        let top = if is_low { area.bottom - side } else { area.top };
        let (wide, rows) = (side as u32, side as u32);
        // SAFETY: a imagem tem o tamanho que a estrutura descreve, e as duas vivem durante a chamada.
        unsafe {
            let dots = dots.as_ptr().cast();
            SetDIBitsToDevice(
                dc,
                left,
                top,
                wide,
                rows,
                0,
                0,
                0,
                rows,
                dots,
                &info,
                DIB_RGB_COLORS,
            );
        }
    }
}

/// Um símbolo no meio de `area`, com a letra que já estiver escolhida.
pub fn symbol(dc: HDC, area: &RECT, symbol: u16, color: COLORREF) {
    let ink = Ink {
        text: color,
        ..Ink::default()
    };
    let mut place = *area;
    place.left += (area.right - area.left - width(dc, &[symbol])) / 2;
    text(dc, &place, &[symbol], &[], ink);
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
        (true, true) => (p.pressed, p.on_button, p.pressed),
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
        back: 0,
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
            // Abaixo do canto redondo, e ainda acima das letras.
            let top = (40 - height(dc)) / 2 + height(dc) / 5;
            // SAFETY: a chamada só lê um pixel da folha.
            let at = |x| unsafe { GetPixel(dc, x, top) };
            assert_eq!((at(start - 1), at(start)), (0, INK.mark));
            assert_eq!((at(end - 1), at(end)), (INK.mark, 0));
        });
    }

    #[test]
    fn canto_redondo_mostra_o_que_ha_em_volta_e_nao_sai_do_lugar() {
        const SHAPE: Round = Round {
            back: 0x203040,
            line: 0x506070,
            edge: 1,
            around: 0x0A0B0C,
            radius: 6,
            under: Some((0x3DB3F2, 2)),
        };
        on_paper(|dc| {
            let place = RECT {
                left: 10,
                top: 5,
                right: 60,
                bottom: 35,
            };
            fill(dc, &area(400), SHAPE.around);
            SHAPE.draw(dc, &place);
            // SAFETY: a chamada só lê um pixel da folha.
            let at = |x, y| unsafe { GetPixel(dc, x, y) };
            for (x, y) in [(10, 5), (59, 5), (10, 34), (59, 34)] {
                assert_eq!(at(x, y), SHAPE.around, "ponta {x}, {y}");
            }
            assert_eq!((at(35, 5), at(10, 20)), (SHAPE.line, SHAPE.line));
            assert_eq!((at(35, 20), at(16, 11)), (SHAPE.back, SHAPE.back));
            assert_eq!((at(35, 33), at(35, 32)), (0x3DB3F2, SHAPE.back));
            // Um lado é o espelho do outro, e nada passa da área.
            for y in 0..40 {
                for x in 0..25 {
                    assert_eq!(at(10 + x, y), at(59 - x, y), "{x}, {y}");
                }
                assert_eq!((at(9, y), at(60, y)), (SHAPE.around, SHAPE.around));
            }
            // O meio do canto não é nem a cor de dentro nem a de fora: é isso que tira o serrilhado.
            let edge: Vec<_> = (10..16).map(|x| at(x, 5)).collect();
            assert!(edge.iter().any(|c| *c != SHAPE.around && *c != SHAPE.line));
        });
    }

    #[test]
    fn canto_nao_passa_da_metade_de_uma_area_pequena() {
        on_paper(|dc| {
            let shape = Round {
                back: 0xFFFFFF,
                line: 0xFFFFFF,
                edge: 0,
                around: 0,
                radius: 50,
                under: None,
            };
            for (wide, tall) in [(0, 10), (1, 10), (3, 16), (10, 1), (100, 40)] {
                let place = RECT {
                    left: 5,
                    top: 0,
                    right: 5 + wide,
                    bottom: tall,
                };
                fill(dc, &area(400), 0);
                shape.draw(dc, &place);
                // SAFETY: a chamada só lê um pixel da folha.
                let at = |x, y| unsafe { GetPixel(dc, x, y) };
                assert_eq!((at(4, tall / 2), at(5 + wide, tall / 2)), (0, 0));
                let is_drawn = at(5 + wide / 2, tall / 2) == 0xFFFFFF;
                assert_eq!(is_drawn, wide > 0, "{wide}x{tall}");
            }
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
            // Abaixo do canto redondo, e ainda acima das letras.
            let top = (40 - height(dc)) / 2 + height(dc) / 5;
            // SAFETY: a chamada só lê um pixel da folha.
            let at = |x| unsafe { GetPixel(dc, x, top) };
            assert_eq!((at(end - 1), at(end)), (INK.mark, 0));
        });
    }
}
