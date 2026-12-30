//! O desenho das partes que têm a cara do Snout: a linha da lista, o campo de texto, a caixa de marcar e os botões. É o mesmo em todas as janelas, e as medidas vêm de `design`.

#![expect(
    clippy::not_unsafe_ptr_arg_deref,
    reason = "HDC e HWND são só o número de uma folha ou de uma janela, e o Windows recusa um que não exista"
)]

use crate::design::*;
use crate::fold::to_utf16;
use crate::theme::Palette;
use std::ops::Range;
use windows_sys::Win32::Foundation::{COLORREF, HWND, LRESULT, RECT, SIZE};
use windows_sys::Win32::Graphics::Gdi::{
    BITMAPINFO, BITMAPINFOHEADER, BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, ETO_CLIPPED, ETO_OPAQUE, EndPaint, ExtTextOutW,
    GetTextExtentExPointW, GetTextMetricsW, HDC, PAINTSTRUCT, SRCCOPY, SelectObject, SetBkColor,
    SetBkMode, SetDIBitsToDevice, SetTextColor, TEXTMETRICW, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::{
    CDDS_PREERASE, CDDS_PREPAINT, CDIS_DISABLED, CDIS_HOT, CDIS_SELECTED, CDRF_DODEFAULT,
    CDRF_SKIPDEFAULT, LoadIconWithScaleDown, NMCUSTOMDRAW,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetFocus;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetWindowTextW, HICON, SendMessageW, UISF_HIDEFOCUS, WM_GETFONT, WM_QUERYUISTATE,
};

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

/// Atende um WM_PAINT desenhando numa folha à parte e passando tudo de uma vez para a tela, para nada piscar.
pub fn buffered(window: HWND, draw: impl FnOnce(HDC, &RECT)) {
    let (mut area, mut job) = (RECT::default(), PAINTSTRUCT::default());
    // SAFETY: as folhas e a imagem são devolvidas aqui, depois de a folha receber de volta a imagem que tinha.
    unsafe {
        GetClientRect(window, &mut area);
        let screen = BeginPaint(window, &mut job);
        let dc = CreateCompatibleDC(screen);
        let paper = CreateCompatibleBitmap(screen, area.right, area.bottom);
        let old = SelectObject(dc, paper);
        draw(dc, &area);
        BitBlt(screen, 0, 0, area.right, area.bottom, dc, 0, 0, SRCCOPY);
        SelectObject(dc, old);
        DeleteObject(paper);
        DeleteDC(dc);
        EndPaint(window, &job);
    }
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

/// Uma frase em até `most` linhas que cabem em `room`, partida só nos espaços. Uma palavra maior que a linha fica sozinha nela.
pub fn lines(dc: HDC, units: &[u16], room: i32, most: usize) -> Vec<&[u16]> {
    let is_space = |unit: &u16| *unit == b' ' as u16;
    let (mut out, mut rest) = (Vec::new(), units);
    while out.len() + 1 < most && width(dc, rest) > room {
        let (fits, _) = measure(dc, rest, room);
        let at = rest[..rest.len().min(fits + 1)].iter().rposition(is_space);
        let Some(at) = at.or_else(|| rest.iter().position(is_space)) else {
            break;
        };
        out.push(&rest[..at]);
        rest = &rest[at + 1..];
    }
    out.push(rest);
    out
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

/// O contorno do foco só aparece para quem está usando o teclado.
pub fn shows_focus(window: HWND) -> bool {
    // SAFETY: a mensagem só consulta, e não leva endereço.
    unsafe { SendMessageW(window, WM_QUERYUISTATE, 0, 0) as u32 & UISF_HIDEFOCUS == 0 }
}

/// Se este é o aviso em que se desenha um botão. Quem dispensa o Windows antes de ele limpar o fundo não é perguntado de novo, então o desenho inteiro é feito já no primeiro.
pub fn is_time(draw: &NMCUSTOMDRAW) -> bool {
    matches!(draw.dwDrawStage, CDDS_PREERASE | CDDS_PREPAINT)
}

/// Se o mouse está em cima de um botão que responde a ele, ou o apertando.
pub fn is_hot(draw: &NMCUSTOMDRAW) -> bool {
    draw.uItemState & CDIS_DISABLED == 0 && draw.uItemState & (CDIS_HOT | CDIS_SELECTED) != 0
}

/// O fundo, o contorno e a letra de um botão neste estado.
fn dress(p: &Palette, is_main: bool, state: u32) -> [COLORREF; 3] {
    let is = |what: u32| state & what != 0;
    if is(CDIS_DISABLED) {
        return [p.back, p.hover, p.off];
    }
    // No alto contraste não há um tom entre o fundo e o escolhido. Sob o mouse, a letra e o fundo do escolhido trocam de lugar, e assim um botão comum não passa pelo principal.
    if p.is_system && (is_main && is(CDIS_SELECTED) || is(CDIS_HOT) && !is(CDIS_SELECTED)) {
        return [p.on_chosen, p.chosen, p.chosen];
    }
    if is_main {
        let back = if is(CDIS_SELECTED) {
            p.pressed
        } else if is(CDIS_HOT) {
            mix(p.button, p.pressed, 0.5)
        } else {
            p.button
        };
        return [back, back, p.on_button];
    }
    if is(CDIS_SELECTED) {
        [p.chosen, p.line, p.on_chosen]
    } else if is(CDIS_HOT) {
        [p.hover, p.line, p.text]
    } else {
        [p.back, p.line, p.text]
    }
}

/// As cores e a escala da janela em que se desenha.
#[derive(Clone, Copy)]
pub struct Brush {
    pub palette: Palette,
    pub dpi: u32,
}

impl Brush {
    pub fn scale(&self, n: i32) -> i32 {
        n * self.dpi as i32 / 96
    }

    /// O fundo do que se escolhe: uma linha, uma célula da grade ou um filtro. O contorno é o de quem está com o teclado e, no alto contraste, também o do mouse, porque lá não há um tom entre o fundo e o escolhido.
    pub fn body(&self, dc: HDC, area: &RECT, back: COLORREF, has_focus: bool, is_hot: bool) {
        let p = self.palette;
        let is_lit = is_hot && p.is_system;
        if back == p.back && !has_focus && !is_lit {
            return;
        }
        let is_inside = has_focus && back == p.accent;
        Round {
            back,
            line: if has_focus {
                p.accent
            } else if is_lit && back == p.back {
                p.line
            } else {
                back
            },
            edge: self.scale(HAIR).max(1),
            around: p.back,
            radius: self.scale(ROUND),
            under: None,
        }
        .draw(dc, area);
        if is_inside {
            self.ring(dc, area, back, p.on_chosen);
        }
    }

    /// O contorno do teclado por dentro, para quando o fundo é da mesma cor que ele e por fora não apareceria.
    fn ring(&self, dc: HDC, area: &RECT, back: COLORREF, line: COLORREF) {
        let thick = self.scale(THICK);
        Round {
            back,
            line,
            edge: self.scale(HAIR).max(1),
            around: back,
            radius: self.scale(ROUND) - thick,
            under: None,
        }
        .draw(dc, &inset(area, thick));
    }
    /// A marca da linha escolhida.
    pub fn bar(&self, dc: HDC, body: &RECT) {
        // No alto contraste ela é da cor da linha: não se vê, e ainda cobriria o contorno do teclado.
        if self.palette.is_system {
            return;
        }
        let inside = (body.bottom - body.top) / 4;
        let bar = RECT {
            right: body.left + self.scale(BAR),
            top: body.top + inside,
            bottom: body.bottom - inside,
            ..*body
        };
        fill(dc, &bar, self.palette.accent);
    }

    /// Onde se escreve. O traço de baixo diz se é ali que o teclado está.
    pub fn field(&self, dc: HDC, area: &RECT, has_focus: bool, is_hot: bool) {
        let p = self.palette;
        Round {
            back: if is_hot && !p.is_system {
                p.chosen
            } else {
                p.field
            },
            line: if is_hot && p.is_system {
                p.accent
            } else {
                p.line
            },
            edge: 1,
            around: p.back,
            radius: self.scale(ROUND),
            under: Some(if has_focus {
                (p.accent, self.scale(THICK))
            } else {
                (p.line, 1)
            }),
        }
        .draw(dc, area);
    }

    /// O contorno em volta de uma lista.
    pub fn frame(&self, dc: HDC, area: &RECT) {
        let p = self.palette;
        Round {
            back: p.back,
            line: p.line,
            edge: 1,
            around: p.back,
            radius: self.scale(ROUND),
            under: None,
        }
        .draw(dc, area);
    }

    /// Uma caixa de marcar. A letra escolhida tem de ser a dos símbolos.
    pub fn check(&self, dc: HDC, area: &RECT, is_on: bool, is_hot: bool) {
        self.mark(dc, area, self.scale(ROUND_SMALL), CHECK, is_on, is_hot);
    }

    /// A bolinha de uma escolha entre várias, com as mesmas cores da caixa de marcar.
    pub fn radio(&self, dc: HDC, area: &RECT, is_on: bool, is_hot: bool) {
        self.mark(dc, area, (area.right - area.left) / 2, DOT, is_on, is_hot);
    }

    fn mark(&self, dc: HDC, area: &RECT, radius: i32, sign: u16, is_on: bool, is_hot: bool) {
        let p = self.palette;
        let (back, line) = match (is_on, is_hot) {
            // No alto contraste o fundo aceso é o da caixa marcada, e quem responde ao mouse é o contorno.
            (true, true) if p.is_system => (p.button, p.line),
            (false, true) if p.is_system => (p.field, p.accent),
            (true, _) => {
                let [back, line, _] = dress(&p, true, if is_hot { CDIS_HOT } else { 0 });
                (back, line)
            }
            (false, true) => (p.chosen, p.muted),
            (false, false) => (p.field, p.muted),
        };
        Round {
            back,
            line,
            edge: self.scale(HAIR).max(1),
            around: p.back,
            radius,
            under: None,
        }
        .draw(dc, area);
        if is_on {
            symbol(dc, area, sign, p.on_button);
        }
    }

    /// Um botão do Windows com o nosso desenho. O principal de cada tela vem em âmbar. `cues` diz se a pessoa está usando o teclado.
    pub fn button(&self, draw: &NMCUSTOMDRAW, is_main: bool, cues: bool) -> LRESULT {
        if !is_time(draw) {
            return CDRF_DODEFAULT as LRESULT;
        }
        let window = draw.hdr.hwndFrom;
        // SAFETY: as chamadas só consultam o botão, e a letra dele continua sendo dele.
        let old = unsafe {
            let font = SendMessageW(window, WM_GETFONT, 0, 0);
            SelectObject(draw.hdc, font as _)
        };
        // SAFETY: a chamada só consulta.
        let has_focus = cues && unsafe { GetFocus() } == window;
        let (state, label) = (draw.uItemState, label(window));
        self.push(draw.hdc, &draw.rc, &label, is_main, state, has_focus);
        // SAFETY: a letra de antes volta para o lugar.
        unsafe { SelectObject(draw.hdc, old) };
        CDRF_SKIPDEFAULT as LRESULT
    }

    fn push(
        &self,
        dc: HDC,
        area: &RECT,
        label: &[u16],
        is_main: bool,
        state: u32,
        has_focus: bool,
    ) {
        let p = self.palette;
        let [back, line, front] = dress(&p, is_main, state);
        let thick = self.scale(THICK);
        // O contorno comum já existe, então o do foco precisa ser mais grosso para se notar.
        // Âmbar sobre âmbar não apareceria.
        let is_inside = has_focus && (is_main || back == p.accent);
        let (line, edge) = if has_focus && !is_inside {
            (p.accent, thick)
        } else {
            (line, self.scale(HAIR).max(1))
        };
        let shape = Round {
            back,
            line,
            edge,
            around: p.back,
            radius: self.scale(ROUND),
            under: None,
        };
        fill(dc, area, p.back);
        shape.draw(dc, area);
        if is_inside {
            self.ring(dc, area, back, front);
        }
        let mut middle = *area;
        middle.left += (area.right - area.left - width(dc, label)) / 2;
        let ink = Ink {
            text: front,
            ..Ink::default()
        };
        text(dc, &middle, label, &[], ink);
    }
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

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::theme::{DARK, LIGHT, contrasts};
    use windows_sys::Win32::Graphics::Gdi::{
        CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetPixel,
        ReleaseDC, SelectObject,
    };

    /// Uma folha em memória, para conferir os pixels sem abrir janela.
    pub fn on_paper(check: impl FnOnce(HDC)) {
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
    fn frase_comprida_vira_linhas_sem_perder_nada() {
        on_paper(|dc| {
            let whole = "“foto|conteúdo:multa” não tem resposta: um depende de abrir";
            let units = to_utf16(whole.as_bytes());
            assert_eq!(lines(dc, &units, 5000, 4), [&units[..]]);
            for room in [90, 150, 220, 300] {
                let all = lines(dc, &units, room, 40);
                assert!(all.len() > 1, "{room}");
                assert_eq!(all.join(&(b' ' as u16)), units, "{room}");
                for line in all {
                    assert!(width(dc, line) <= room || !line.contains(&(b' ' as u16)));
                }
            }
            let all = lines(dc, &units, 90, 2);
            assert_eq!((all.len(), all.join(&(b' ' as u16))), (2, units.clone()));
            assert_eq!(lines(dc, &[], 90, 2), [&[] as &[u16]]);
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

    /// Os estados em que um botão pode ser visto.
    const STATES: [u32; 4] = [0, CDIS_HOT, CDIS_SELECTED | CDIS_HOT, CDIS_DISABLED];

    #[test]
    fn botao_mostra_cada_estado_de_um_jeito() {
        for p in [DARK, LIGHT] {
            for is_main in [false, true] {
                let looks = STATES.map(|state| dress(&p, is_main, state));
                for (at, look) in looks.iter().enumerate() {
                    let is_new = looks[..at].iter().all(|other| other != look);
                    assert!(is_new, "escuro={} {is_main} {at}", p.is_dark);
                }
            }
            // O mouse não faz um botão comum parecer o principal, nem o contrário.
            for (common, main) in STATES[..3].iter().zip(STATES) {
                assert_ne!(dress(&p, false, *common)[0], dress(&p, true, main)[0]);
            }
        }
        // Quem escolheu o alto contraste também precisa ver o mouse em cima.
        let high = Palette {
            is_system: true,
            hover: DARK.back,
            ..DARK
        };
        assert_ne!(dress(&high, false, 0), dress(&high, false, CDIS_HOT));
    }

    /// O botão como ele sai na folha, com a cor de fora já posta em volta.
    fn drawn(dc: HDC, p: Palette, is_main: bool, state: u32, has_focus: bool) -> Vec<COLORREF> {
        let brush = Brush {
            palette: p,
            dpi: 96,
        };
        let place = RECT {
            right: BUTTON_WIDTH,
            bottom: BUTTON,
            ..area(0)
        };
        brush.push(dc, &place, &[], is_main, state, has_focus);
        let dots = (0..place.bottom).flat_map(|y| (0..place.right).map(move |x| (x, y)));
        // SAFETY: a chamada só lê um pixel da folha.
        dots.map(|(x, y)| unsafe { GetPixel(dc, x, y) }).collect()
    }

    #[test]
    fn botao_com_o_teclado_tem_um_contorno_que_se_ve() {
        on_paper(|dc| {
            for p in [DARK, LIGHT] {
                for is_main in [false, true] {
                    let [calm, focused] = [false, true].map(|f| drawn(dc, p, is_main, 0, f));
                    let corner = calm[0];
                    assert_eq!((corner, focused[0]), (p.back, p.back));
                    let ring = if is_main { p.on_button } else { p.accent };
                    let count = |dots: &[COLORREF]| dots.iter().filter(|c| **c == ring).count();
                    // Os quatro lados, sem contar os cantos nem o que já era desta cor.
                    let around = (BUTTON_WIDTH + BUTTON - ROUND * 4) as usize * 2;
                    let new = count(&focused) - count(&calm);
                    assert!(new >= around, "{is_main}: {new}");
                }
            }
        });
    }

    #[test]
    fn caixa_marcada_e_vazia_respondem_ao_mouse() {
        on_paper(|dc| {
            for palette in [DARK, LIGHT] {
                let brush = Brush { palette, dpi: 96 };
                let place = RECT {
                    right: BOX,
                    bottom: BOX,
                    ..area(0)
                };
                let looks = [(false, false), (false, true), (true, false), (true, true)];
                let looks = looks.map(|(is_on, is_hot)| {
                    brush.check(dc, &place, is_on, is_hot);
                    // SAFETY: a chamada só lê um pixel da folha, ao lado do certo.
                    unsafe { GetPixel(dc, BOX / 2, THICK) }
                });
                assert!(
                    (1..4).all(|at| !looks[..at].contains(&looks[at])),
                    "{looks:?}"
                );
            }
        });
    }

    #[test]
    fn campo_com_o_teclado_ganha_o_traco_de_baixo() {
        on_paper(|dc| {
            let brush = Brush {
                palette: DARK,
                dpi: 96,
            };
            let place = RECT {
                right: 200,
                bottom: BUTTON,
                ..area(0)
            };
            // SAFETY: a chamada só lê um pixel da folha.
            let at = |y| unsafe { GetPixel(dc, 100, y) };
            brush.field(dc, &place, false, false);
            assert_eq!((at(BUTTON - 1), at(BUTTON - 2)), (DARK.line, DARK.field));
            brush.field(dc, &place, true, false);
            assert_eq!(
                (at(BUTTON - 1), at(BUTTON - THICK)),
                (DARK.accent, DARK.accent)
            );
            assert_eq!(at(BUTTON - THICK - 1), DARK.field);
            brush.field(dc, &place, true, true);
            assert_eq!(at(BUTTON / 2), DARK.chosen);
        });
    }

    /// Todos os pontos do canto da folha até ali.
    fn dots(dc: HDC, wide: i32, tall: i32) -> Vec<COLORREF> {
        let all = (0..tall).flat_map(|y| (0..wide).map(move |x| (x, y)));
        // SAFETY: a chamada só lê um pixel da folha.
        all.map(|(x, y)| unsafe { GetPixel(dc, x, y) }).collect()
    }

    #[test]
    fn botao_no_alto_contraste_mostra_o_mouse_e_se_esta_apagado() {
        for (name, p) in contrasts() {
            // Só estes pares foram feitos um para o outro.
            let pairs = [
                (p.back, p.text),
                (p.back, p.off),
                (p.chosen, p.on_chosen),
                (p.on_chosen, p.chosen),
            ];
            for is_main in [false, true] {
                let looks = STATES.map(|state| dress(&p, is_main, state));
                for (at, [back, _, front]) in looks.into_iter().enumerate() {
                    assert!(pairs.contains(&(back, front)), "{name} {is_main} {at}");
                    assert!(at == 0 || looks[at] != looks[0], "{name} {is_main} {at}");
                }
                assert_eq!(looks[3][2], p.off, "{name} {is_main}");
            }
            // Numa pergunta os dois estão lado a lado, e o que está sob o mouse não pode passar pelo principal.
            let (common, main) = (dress(&p, false, CDIS_HOT), dress(&p, true, 0));
            assert_ne!(common[0], main[0], "{name}");
        }
    }

    #[test]
    fn campo_sob_o_mouse_no_alto_contraste_nao_esconde_o_texto() {
        on_paper(|dc| {
            for (name, palette) in contrasts() {
                let brush = Brush { palette, dpi: 96 };
                let place = RECT {
                    right: 200,
                    bottom: BUTTON,
                    ..area(0)
                };
                let looks = [false, true].map(|is_hot| {
                    brush.field(dc, &place, false, is_hot);
                    dots(dc, 200, BUTTON)
                });
                let middle = (BUTTON / 2 * 200 + 100) as usize;
                assert_eq!(looks[1][middle], palette.field, "{name}");
                assert_ne!(looks[0], looks[1], "{name}");
            }
        });
    }

    #[test]
    fn caixa_vazia_sob_o_mouse_no_alto_contraste_nao_parece_marcada() {
        on_paper(|dc| {
            for (name, palette) in contrasts() {
                let brush = Brush { palette, dpi: 96 };
                let place = RECT {
                    right: BOX,
                    bottom: BOX,
                    ..area(0)
                };
                let looks = [(false, false), (false, true), (true, false), (true, true)];
                let looks = looks.map(|(is_on, is_hot)| {
                    brush.check(dc, &place, is_on, is_hot);
                    dots(dc, BOX, BOX)
                });
                assert!((1..4).all(|at| !looks[..at].contains(&looks[at])), "{name}");
                let inside = (BOX * THICK + BOX / 2) as usize;
                assert_eq!(looks[1][inside], palette.field, "{name}");
            }
        });
    }

    #[test]
    fn linha_no_alto_contraste_mostra_o_mouse_e_o_teclado() {
        on_paper(|dc| {
            for (name, palette) in contrasts() {
                let brush = Brush { palette, dpi: 96 };
                let place = RECT {
                    right: 200,
                    bottom: BUTTON,
                    ..area(0)
                };
                let look = |back, has_focus, is_hot| {
                    fill(dc, &area(400), palette.back);
                    brush.body(dc, &place, back, has_focus, is_hot);
                    if back == palette.chosen {
                        brush.bar(dc, &place);
                    }
                    dots(dc, 200, BUTTON)
                };
                let middle = (BUTTON / 2 * 200 + 100) as usize;
                let calm = look(palette.back, false, false);
                let (hot, focused) = (
                    look(palette.back, false, true),
                    look(palette.back, true, false),
                );
                assert!(hot != calm && focused != calm && hot != focused, "{name}");
                // O que está sob o mouse não pode passar por escolhido.
                assert_eq!(hot[middle], palette.back, "{name}");

                let count = |dots: &[COLORREF]| {
                    let ring = dots.iter().filter(|c| **c == palette.on_chosen);
                    ring.count()
                };
                let [calm, focused] = [false, true].map(|f| look(palette.chosen, f, false));
                assert_eq!((count(&calm), calm[middle]), (0, palette.chosen), "{name}");
                // Os quatro lados inteiros, sem contar os cantos nem a folga.
                let around = (200 + BUTTON - ROUND * 4 - THICK * 4) as usize * 2;
                assert!(count(&focused) >= around, "{name}: {}", count(&focused));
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
