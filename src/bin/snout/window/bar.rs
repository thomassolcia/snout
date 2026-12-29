//! A barra de menus nas nossas cores.
//!
//! O Windows não tem barra de menus escura para programas comuns. O teclado e os leitores de tela continuam com ele, e só o desenho é nosso, por três avisos que ele manda e não documenta. Se um dia sumirem, a barra volta a ser a clara de sempre e nada mais muda.

use super::App;
use snout::design::ROUND_SMALL;
use snout::paint::{self, Round};
use snout::theme::Palette;
use windows_sys::Win32::Foundation::{LPARAM, LRESULT, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    DT_CENTER, DT_HIDEPREFIX, DT_SINGLELINE, DT_VCENTER, DrawTextW, GetWindowDC, HDC,
    MapWindowPoints, OffsetRect, ReleaseDC, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows_sys::Win32::UI::Controls::{
    DRAWITEMSTRUCT, ODS_DISABLED, ODS_GRAYED, ODS_HOTLIGHT, ODS_INACTIVE, ODS_NOACCEL, ODS_SELECTED,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetMenuBarInfo, GetMenuStringW, GetWindowRect, HMENU, MENUBARINFO, MF_BYPOSITION, OBJID_MENU,
};

pub const DRAW_BAR: u32 = 0x91;
pub const DRAW_TITLE: u32 = 0x92;

#[repr(C)]
struct Bar {
    menu: HMENU,
    dc: HDC,
    flags: u32,
}

#[repr(C)]
struct Title {
    item: DRAWITEMSTRUCT,
    bar: Bar,
    place: i32,
}

/// Cor de um título, conforme o que está acontecendo com ele: fundo e texto.
fn colors(p: &Palette, state: u32) -> (u32, u32) {
    if state & ODS_SELECTED != 0 {
        (p.chosen, p.on_chosen)
    } else if state & ODS_HOTLIGHT != 0 {
        (p.hover, p.text)
    } else if state & (ODS_GRAYED | ODS_DISABLED | ODS_INACTIVE) != 0 {
        (p.back, p.muted)
    } else {
        (p.back, p.text)
    }
}

impl App {
    /// # Safety
    /// `l` precisa ter vindo no aviso `DRAW_BAR`.
    pub unsafe fn draw_bar(&self, l: LPARAM) -> Option<LRESULT> {
        let p = self.palette.get();
        if p.is_system {
            return None;
        }
        // SAFETY: neste aviso `l` aponta para um `Bar`, e as estruturas só são preenchidas.
        unsafe {
            let bar = &*(l as *const Bar);
            let mut info = MENUBARINFO {
                cbSize: size_of::<MENUBARINFO>() as u32,
                ..Default::default()
            };
            let mut outer = RECT::default();
            if GetMenuBarInfo(self.window, OBJID_MENU, 0, &mut info) == 0
                || GetWindowRect(self.window, &mut outer) == 0
            {
                return None;
            }
            let mut area = info.rcBar;
            OffsetRect(&mut area, -outer.left, -outer.top);
            paint::fill(bar.dc, &area, p.back);
        }
        Some(1)
    }

    /// # Safety
    /// `l` precisa ter vindo no aviso `DRAW_TITLE`.
    pub unsafe fn draw_title(&self, l: LPARAM) -> Option<LRESULT> {
        let p = self.palette.get();
        if p.is_system {
            return None;
        }
        // SAFETY: neste aviso `l` aponta para um `Title`, e o buffer do texto tem o tamanho informado.
        unsafe {
            let title = &*(l as *const Title);
            let mut label = [0u16; 64];
            let len = GetMenuStringW(
                title.bar.menu,
                title.place as u32,
                label.as_mut_ptr(),
                label.len() as i32,
                MF_BYPOSITION,
            );
            let (state, dc) = (title.item.itemState, title.bar.dc);
            let (back, front) = colors(&p, state);
            let mut area = title.item.rcItem;
            paint::fill(dc, &area, p.back);
            if back != p.back {
                Round {
                    back,
                    line: back,
                    edge: 0,
                    around: p.back,
                    radius: self.scale(ROUND_SMALL),
                    under: None,
                }
                .draw(dc, &paint::inset(&area, 1));
            }
            SetBkMode(dc, TRANSPARENT as i32);
            SetTextColor(dc, front);
            // O risco embaixo da letra só aparece para quem apertou Alt.
            let hide = if state & ODS_NOACCEL != 0 {
                DT_HIDEPREFIX
            } else {
                0
            };
            let how = DT_CENTER | DT_VCENTER | DT_SINGLELINE | hide;
            DrawTextW(dc, label.as_ptr(), len, &mut area, how);
        }
        Some(0)
    }

    /// Entre a barra e o resto da janela o Windows deixa um risco claro.
    pub fn cover_line(&self) {
        let p = self.palette.get();
        if p.is_system {
            return;
        }
        let mut area = super::client_area(self.window);
        let mut outer = RECT::default();
        // SAFETY: as estruturas só são preenchidas, um RECT é o mesmo que dois POINT, e a folha é devolvida na mesma chamada.
        unsafe {
            let points = (&raw mut area).cast::<POINT>();
            MapWindowPoints(self.window, std::ptr::null_mut(), points, 2);
            GetWindowRect(self.window, &mut outer);
            OffsetRect(&mut area, -outer.left, -outer.top);
            area.bottom = area.top;
            area.top -= 1;
            let dc = GetWindowDC(self.window);
            paint::fill(dc, &area, p.back);
            ReleaseDC(self.window, dc);
        }
    }

    /// Onde as duas barras de rolagem da lista se encontram, o Windows deixa um quadrado claro mesmo no tema escuro.
    pub fn cover_corner(&self) {
        let p = self.palette.get();
        if p.is_system {
            return;
        }
        let mut inner = super::client_area(self.list);
        let mut outer = RECT::default();
        // SAFETY: como na função acima.
        unsafe {
            let points = (&raw mut inner).cast::<POINT>();
            MapWindowPoints(self.list, std::ptr::null_mut(), points, 2);
            GetWindowRect(self.list, &mut outer);
            let Some(mut area) = corner(&outer, &inner) else {
                return;
            };
            OffsetRect(&mut area, -outer.left, -outer.top);
            let dc = GetWindowDC(self.list);
            paint::fill(dc, &area, p.back);
            ReleaseDC(self.list, dc);
        }
    }
}

/// O que sobra embaixo e à direita do conteúdo de uma lista, quando as duas barras de rolagem estão à mostra.
fn corner(outer: &RECT, inner: &RECT) -> Option<RECT> {
    (inner.right < outer.right && inner.bottom < outer.bottom).then_some(RECT {
        left: inner.right,
        top: inner.bottom,
        ..*outer
    })
}

/// O número da versão que o Windows mostra não serve para saber se os avisos existem, então o jeito é conferir a forma deles.
#[cfg(test)]
mod tests {
    use super::*;
    use snout::pipe::wide;
    use snout::theme::{DARK, LIGHT};

    #[test]
    fn canto_so_existe_com_as_duas_barras() {
        let area = |right, bottom| RECT {
            left: 10,
            top: 20,
            right,
            bottom,
        };
        let outer = area(500, 400);
        let found = corner(&outer, &area(483, 383)).unwrap();
        let sides = (found.left, found.top, found.right, found.bottom);
        assert_eq!(sides, (483, 383, 500, 400));
        for inner in [area(500, 383), area(483, 400), outer] {
            assert!(corner(&outer, &inner).is_none());
        }
    }

    #[test]
    fn estruturas_tem_a_forma_que_o_windows_manda() {
        assert_eq!(size_of::<DRAWITEMSTRUCT>(), 64);
        assert_eq!(std::mem::offset_of!(Title, bar), 64);
        assert_eq!(std::mem::offset_of!(Title, place), 88);
    }

    #[test]
    fn titulo_aberto_e_titulo_sob_o_mouse_se_destacam() {
        for p in [DARK, LIGHT] {
            let (normal, hot) = (colors(&p, 0), colors(&p, ODS_HOTLIGHT));
            let open = colors(&p, ODS_SELECTED | ODS_HOTLIGHT);
            assert!(normal.0 != hot.0 && hot.0 != open.0 && normal.0 != open.0);
            assert_eq!(colors(&p, ODS_INACTIVE).1, p.muted);
        }
    }

    #[test]
    fn texto_do_titulo_cabe_no_buffer() {
        for title in snout::text::text().bar {
            assert!(wide(title).len() < 64);
        }
    }
}
