//! A barra de filtros: um botão para cada tipo de arquivo.
//!
//! São botões de opção do próprio Windows, com o nosso desenho, para um leitor de tela dizer qual está marcado e quantos são.

use super::{App, client_area, send};
use snout::fold::to_utf16;
use snout::kind::Kind;
use snout::paint::{self, Ink};
use snout::pipe::wide;
use snout::text::{plain, text};
use windows_sys::Win32::Foundation::{HWND, LRESULT, RECT};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::{
    BST_CHECKED, BST_UNCHECKED, CDDS_PREERASE, CDDS_PREPAINT, CDIS_HOT, CDIS_SELECTED,
    CDRF_DODEFAULT, CDRF_SKIPDEFAULT, NMCUSTOMDRAW,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::w;

/// Quantos filtros há, contando "Tudo".
pub const COUNT: usize = 9;
/// Número do primeiro botão. O último é o que abre a lista inteira quando ela não cabe.
pub const FIRST: usize = 100;
const MORE: usize = FIRST + COUNT;

/// Medidas em pixels de uma tela a 100%.
pub const TALL: i32 = 28;
const INSIDE: i32 = 12;
const GAP: i32 = 4;

/// Quantos botões mostrar para caber em `room`. Se não couberem todos, sobra lugar para o botão que abre a lista.
fn fit(widths: &[i32], gap: i32, more: i32, room: i32) -> usize {
    let total: i32 = widths.iter().map(|w| w + gap).sum::<i32>() - gap;
    if total <= room {
        return widths.len();
    }
    let mut left = room - more;
    let mut count = 0;
    for width in widths {
        left -= width + gap;
        if left < 0 {
            break;
        }
        count += 1;
    }
    count
}

pub fn kind_at(place: usize) -> Option<Kind> {
    place.checked_sub(1).map(|at| Kind::ALL[at])
}

impl App {
    /// Cria os botões, ainda sem tamanho. Devolve nulos se o Windows recusar.
    pub fn make_filters(window: HWND) -> [HWND; COUNT + 1] {
        let button = |label: &str, style: i32, id: usize| {
            // SAFETY: os textos terminam em zero e vivem durante a chamada.
            unsafe {
                CreateWindowExW(
                    0,
                    w!("BUTTON"),
                    wide(label).as_ptr(),
                    WS_CHILD | style as u32,
                    0,
                    0,
                    0,
                    0,
                    window,
                    id as _,
                    GetModuleHandleW(std::ptr::null()),
                    std::ptr::null(),
                )
            }
        };
        let mut out = [std::ptr::null_mut(); COUNT + 1];
        for (at, label) in text().filters.into_iter().enumerate() {
            // Quem marca e desmarca somos nós, porque o filtro também muda pelo menu e pelo teclado.
            out[at] = button(&plain(label), BS_RADIOBUTTON | BS_PUSHLIKE, FIRST + at);
        }
        out[COUNT] = button(text().other_filters, BS_PUSHBUTTON, MORE);
        send(out[0], BM_SETCHECK, BST_CHECKED as usize, 0);
        out
    }

    /// Arruma os botões na linha deles, que começa em `top`.
    pub fn place_filters(&self, top: i32) {
        let is_shown = self.has_filters.get();
        let s = |n| self.scale(n);
        let mut widths = [0; COUNT + 1];
        self.with_dc(self.window, |dc| {
            self.with_font(dc, 0, || {
                for (width, button) in widths.iter_mut().zip(self.filters) {
                    *width = paint::width(dc, &label(button)) + s(INSIDE) * 2;
                }
            });
        });
        let room = client_area(self.window).right - s(super::MARGIN) * 2;
        let more = widths[COUNT];
        let count = fit(&widths[..COUNT], s(GAP), more, room);
        let mut left = s(super::MARGIN);
        for (at, (button, width)) in self.filters.into_iter().zip(widths).enumerate() {
            let fits = if at == COUNT {
                count < COUNT
            } else {
                at < count
            };
            // SAFETY: a janela é nossa.
            unsafe {
                if is_shown && fits {
                    MoveWindow(button, left, top, width, s(TALL), 1);
                    left += width + s(GAP);
                }
                let how = if is_shown && fits { SW_SHOWNA } else { SW_HIDE };
                ShowWindow(button, how);
            }
        }
    }

    /// Troca o tipo mostrado e refaz a busca.
    pub fn filter(&self, kind: Option<Kind>) {
        if self.mark_filter(kind) {
            self.search();
        }
    }

    /// Troca o tipo sem buscar. Devolve se ele era outro.
    pub fn mark_filter(&self, kind: Option<Kind>) -> bool {
        if self.kind.replace(kind) == kind {
            return false;
        }
        let current = super::menu::filter_place(kind);
        for (at, button) in self.filters[..COUNT].iter().enumerate() {
            let mark = if at == current {
                BST_CHECKED
            } else {
                BST_UNCHECKED
            };
            send(*button, BM_SETCHECK, mark as usize, 0);
        }
        // O botão "Mais" acende quando o escolhido não coube.
        super::repaint(self.filters[COUNT]);
        true
    }

    pub fn filter_clicked(&self, id: usize) {
        if id == MORE {
            self.filter_menu(self.filters[COUNT]);
        } else {
            self.filter(kind_at(id - FIRST));
        }
        // Escolher com o mouse não tira ninguém do campo de busca.
        // SAFETY: a janela é nossa.
        unsafe { SetFocus(self.edit) };
    }

    pub fn is_filter(&self, window: HWND) -> bool {
        self.filters.contains(&window)
    }

    /// O botão em que o teclado entra na barra: o que está marcado, se estiver à vista.
    pub fn filter_stop(&self) -> Option<HWND> {
        let current = self.filters[super::menu::filter_place(self.kind.get())];
        // SAFETY: a chamada só consulta.
        let is_shown = |window: &HWND| unsafe { IsWindowVisible(*window) != 0 };
        [current, self.filters[COUNT]].into_iter().find(is_shown)
    }

    /// Anda entre os filtros com as setas, já aplicando cada um.
    pub fn step_filter(&self, step: isize) {
        // SAFETY: a chamada só consulta.
        let is_shown = |at: usize| unsafe { IsWindowVisible(self.filters[at]) != 0 };
        let current = super::menu::filter_place(self.kind.get());
        if let Some(next) = current.checked_add_signed(step)
            && next < COUNT
            && is_shown(next)
        {
            self.filter(kind_at(next));
            // SAFETY: a janela é nossa.
            unsafe { SetFocus(self.filters[next]) };
        }
    }

    pub fn draw_filter(&self, draw: &NMCUSTOMDRAW) -> LRESULT {
        // Quem dispensa o Windows antes de ele limpar o fundo não é perguntado de novo, então o desenho inteiro é feito já no primeiro aviso.
        if !matches!(draw.dwDrawStage, CDDS_PREERASE | CDDS_PREPAINT) {
            return CDRF_DODEFAULT as LRESULT;
        }
        let p = self.palette.get();
        let (dc, area, button) = (draw.hdc, draw.rc, draw.hdr.hwndFrom);
        let current = self.filters[super::menu::filter_place(self.kind.get())];
        // SAFETY: as chamadas só consultam.
        let (is_hidden, has_focus) =
            unsafe { (IsWindowVisible(current) == 0, GetFocus() == button) };
        let is_on = button == current || (button == self.filters[COUNT] && is_hidden);
        let is_hot = draw.uItemState & (CDIS_HOT | CDIS_SELECTED) != 0;
        let (back, front) = if is_on {
            (p.chosen, p.on_chosen)
        } else if is_hot {
            (p.hover, p.text)
        } else {
            (p.back, p.muted)
        };
        paint::fill(dc, &area, back);
        if is_on {
            let under = RECT {
                top: area.bottom - self.scale(2),
                ..area
            };
            paint::fill(dc, &under, p.accent);
        }
        if has_focus && super::shows_focus(self.window) {
            let thick = self.scale(1).max(1);
            for edge in super::edges(&area, thick) {
                paint::fill(dc, &edge, p.accent);
            }
        }
        paint::soften(dc, &area, p.back);
        let units = label(button);
        self.with_font(dc, 0, || {
            let mut middle = area;
            middle.left += (area.right - area.left - paint::width(dc, &units)) / 2;
            let ink = Ink {
                text: front,
                ..Ink::default()
            };
            paint::text(dc, &middle, &units, &[], ink);
        });
        CDRF_SKIPDEFAULT as LRESULT
    }
}

fn label(button: HWND) -> Vec<u16> {
    let mut units = [0; 64];
    // SAFETY: o buffer tem o tamanho informado.
    let len = unsafe { GetWindowTextW(button, units.as_mut_ptr(), units.len() as i32) };
    to_utf16(String::from_utf16_lossy(&units[..len as usize]).as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mostra_os_filtros_que_cabem() {
        let widths = [50, 60, 70];
        // Os três com os dois espaços entre eles: 50 + 60 + 70 + 8.
        assert_eq!(fit(&widths, 4, 40, 188), 3);
        assert_eq!(fit(&widths, 4, 40, 187), 2);
        // Com dois ainda precisa caber o "Mais": 54 + 64 + 40.
        assert_eq!(fit(&widths, 4, 40, 158), 2);
        assert_eq!(fit(&widths, 4, 40, 157), 1);
        assert_eq!(fit(&widths, 4, 40, 30), 0);
    }

    #[test]
    fn botao_e_filtro_se_correspondem() {
        assert_eq!(kind_at(0), None);
        for at in 0..COUNT {
            assert_eq!(super::super::menu::filter_place(kind_at(at)), at);
        }
        assert_eq!(kind_at(COUNT - 1), Some(Kind::Code));
    }
}
