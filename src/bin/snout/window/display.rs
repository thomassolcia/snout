//! O que aparece da janela, conforme o que a pessoa escolheu em Exibir, e o que o clique faz na lista.

use super::{App, Column, is_down, repaint, send};
use crate::actions::Action;
use crate::format::{self, Local};
use crate::tastes::{Taste, Tastes};
use snout::client::View;
use snout::design::{ROW, SMALL};
use snout::paint;
use std::sync::Arc;
use windows_sys::Win32::Foundation::{LPARAM, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, ScreenToClient,
};
use windows_sys::Win32::UI::Controls::{LVHITTESTINFO, LVM_SUBITEMHITTEST, NMITEMACTIVATE};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_CONTROL, VK_SHIFT};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// O que a janela perde ao tomar a tela toda. Uma maximizada também deixa de ser, senão o Windows a manteria acima da barra de tarefas.
const FRAME: u32 = WS_OVERLAPPEDWINDOW | WS_MAXIMIZE;

/// O maior arquivo que a coluna do tamanho precisa mostrar inteiro, seja qual for a unidade.
const HUGE: u64 = 999_999_999_999;

/// O que um clique num item faz, se fizer alguma coisa além de escolher.
fn clicked(tastes: Tastes, is_double: bool, column: Option<Column>) -> Option<Action> {
    if is_double == tastes.has(Taste::OneClick) {
        return None;
    }
    let is_folder = column == Some(Column::Folder) && tastes.has(Taste::OpenFolder);
    Some(if is_folder {
        Action::Reveal
    } else {
        Action::Open
    })
}

impl App {
    /// Acerta a janela com os gostos que acabaram de mudar.
    pub fn follow_tastes(&self, old: Tastes) {
        let new = self.tastes.get();
        let has_changed = |taste| new.has(taste) != old.has(taste);
        if new.text != old.text {
            self.fit_text(old.text);
        }
        if new.units != old.units {
            format::list_in(new.units);
            self.fit_units();
            repaint(self.list);
        }
        if has_changed(Taste::MenuBar) {
            self.set_bar();
        }
        if has_changed(Taste::Foot) {
            self.arrange();
        }
        if has_changed(Taste::Stripes) {
            repaint(self.list);
        }
        if has_changed(Taste::HideAll) {
            self.search();
        }
    }

    /// Alarga a coluna do tamanho se os números na unidade nova não couberem. Um tamanho cortado pareceria outro.
    fn fit_units(&self) {
        let sample: Vec<u16> = Local::current().listed(HUGE).encode_utf16().collect();
        let mut wide = 0;
        self.with_dc(self.list, |dc| {
            self.with_font(dc, super::LISTED, || wide = paint::width(dc, &sample));
        });
        let dpi = self.dpi.get() as i32;
        let least = (wide * 96 + dpi - 1) / dpi + SMALL * 2;
        self.keep_widths();
        let mut widths = self.widths.get();
        let size = &mut widths[Column::Size as usize];
        if *size < least {
            *size = least;
            self.widths.set(widths);
            self.put_widths();
            self.fit_columns();
        }
    }

    /// Se o rodapé está à mostra. Quem o esconde ainda o vê enquanto há um aviso nele, porque é só ali que o Snout conta que uma exportação terminou.
    pub fn has_foot(&self) -> bool {
        self.tastes.get().has(Taste::Foot) || self.is_saying.get()
    }

    /// O aviso do rodapé apareceu ou saiu.
    pub fn follow_saying(&self) {
        if !self.tastes.get().has(Taste::Foot) {
            self.arrange();
        }
    }

    /// O que o rodapé ocupa, com o risco em cima dele.
    pub fn foot_height(&self) -> i32 {
        if self.has_foot() {
            self.scale(ROW) + 1
        } else {
            0
        }
    }

    /// Mostra a barra de menus escondida enquanto o Alt a estiver usando. Devolve se cuidou da tecla.
    pub fn menu_by_alt(&self, w: WPARAM, l: LPARAM) -> bool {
        let bar = self.spare_bar.get();
        // Com o espaço, o Alt abre o menu da janela, que não está na barra.
        if bar.is_null() || l == b' ' as isize {
            return false;
        }
        if self.is_full() {
            self.whole_menu(bar, l as usize);
            return true;
        }
        // SAFETY: a janela e a barra são nossas. A chamada do meio só volta quando o menu fecha, e se nesse tempo a barra foi refeita, a que está na janela é destruída por quem a refez.
        unsafe {
            SetMenu(self.window, bar);
            DefWindowProcW(self.window, WM_SYSCOMMAND, w, l);
            if self.spare_bar.get() == bar {
                SetMenu(self.window, std::ptr::null_mut());
            }
        }
        true
    }

    pub fn is_full(&self) -> bool {
        self.before.get().is_some()
    }

    /// Toma a tela toda, sem título, menus nem barra de tarefas, ou volta a ser como era.
    pub fn toggle_full(&self) {
        // SAFETY: a janela é nossa, e a estrutura veio do próprio Windows.
        unsafe {
            let style = GetWindowLongW(self.window, GWL_STYLE) as u32;
            if let Some(before) = self.before.take() {
                let style = style | WS_OVERLAPPEDWINDOW;
                SetWindowLongW(self.window, GWL_STYLE, style as i32);
                SetWindowPlacement(self.window, &before);
                let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED;
                SetWindowPos(self.window, std::ptr::null_mut(), 0, 0, 0, 0, flags);
                self.set_bar();
            } else {
                self.before.set(Some(self.placement()));
                self.set_bar();
                SetWindowLongW(self.window, GWL_STYLE, (style & !FRAME) as i32);
                self.cover_screen();
            }
        }
    }

    /// Estica a janela sobre o monitor em que ela está. Serve também para quando ele muda de tamanho.
    pub fn cover_screen(&self) {
        let mut screen = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: a janela é nossa e a estrutura tem o tamanho informado.
        unsafe {
            let monitor = MonitorFromWindow(self.window, MONITOR_DEFAULTTONEAREST);
            GetMonitorInfoW(monitor, &mut screen);
            let to = screen.rcMonitor;
            let (wide, tall) = (to.right - to.left, to.bottom - to.top);
            let flags = SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_FRAMECHANGED;
            let none = std::ptr::null_mut();
            SetWindowPos(self.window, none, to.left, to.top, wide, tall, flags);
        }
    }

    /// Onde a janela está, para guardar. Na tela cheia é onde ela estava antes.
    pub fn placement(&self) -> WINDOWPLACEMENT {
        self.before.get().unwrap_or_else(|| {
            let mut now = WINDOWPLACEMENT {
                length: size_of::<WINDOWPLACEMENT>() as u32,
                ..Default::default()
            };
            // SAFETY: a estrutura tem o tamanho informado e só é preenchida.
            unsafe { GetWindowPlacement(self.window, &mut now) };
            now
        })
    }

    /// Se a lista só aparece depois de a pessoa escrever. A de uma lista guardada aparece sempre, porque é ela que se quis ver.
    pub fn hides_all(&self) -> bool {
        self.shelf.is_none() && self.tastes.get().has(Taste::HideAll)
    }

    /// O que a lista mostra de um resultado: nada, se ele é o de antes de a pessoa escrever e ela prefere assim.
    pub fn seen(&self, view: Arc<View>) -> Arc<View> {
        if view.serial <= self.unseen.get() {
            Arc::new(view.emptied())
        } else {
            view
        }
    }

    /// Se a lista está vazia só porque ninguém escreveu nada.
    pub fn is_idle(&self) -> bool {
        self.view.borrow().serial <= self.unseen.get()
    }

    /// Tira a busca e o filtro, sem levar o teclado para o campo. Ctrl+Z ainda traz o texto de volta.
    pub fn clear_search(&self) {
        if self.asked.borrow().is_empty() && self.kind.get().is_none() {
            return;
        }
        let old = self.serial.get();
        self.mark_filter(None);
        self.rewrite("");
        // Um campo que já estava vazio não avisa que mudou.
        if self.serial.get() == old {
            self.search();
        }
    }

    /// Um clique na lista, simples ou duplo.
    pub fn list_clicked(&self, at: &NMITEMACTIVATE, is_double: bool) {
        // Com Ctrl ou Shift, um clique está escolhendo vários.
        let is_choosing = !is_double && (is_down(VK_CONTROL) || is_down(VK_SHIFT));
        if at.iItem < 0 || is_choosing {
            return;
        }
        let column = self.columns.borrow().get(at.iSubItem as usize).copied();
        if let Some(action) = clicked(self.tastes.get(), is_double, column) {
            self.act(action);
        }
    }

    /// Se o mouse está em cima de um item que um clique só já abriria.
    pub fn is_on_link(&self) -> bool {
        if !self.tastes.get().has(Taste::OneClick) {
            return false;
        }
        let mut at = POINT::default();
        // SAFETY: a janela é nossa e a estrutura só é preenchida.
        unsafe {
            GetCursorPos(&mut at);
            ScreenToClient(self.list, &mut at);
        }
        let mut hit = LVHITTESTINFO {
            pt: at,
            ..Default::default()
        };
        send(self.list, LVM_SUBITEMHITTEST, 0, (&raw mut hit) as isize) >= 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lists::TestKey;

    fn with(all: &[Taste]) -> Tastes {
        let key = &TestKey::new(&format!("clique-{}", all.len())).0;
        for taste in all {
            Tastes::keep(key, *taste, true).unwrap();
        }
        Tastes::load(key)
    }

    #[test]
    fn clique_abre_o_item_ou_a_pasta_conforme_a_escolha() {
        let (name, folder) = (Some(Column::Name), Some(Column::Folder));
        let now = with(&[]);
        assert_eq!(clicked(now, false, name), None);
        assert_eq!(clicked(now, true, name), Some(Action::Open));
        assert_eq!(clicked(now, true, folder), Some(Action::Open));

        let now = with(&[Taste::OpenFolder]);
        assert_eq!(clicked(now, false, folder), None);
        assert_eq!(clicked(now, true, folder), Some(Action::Reveal));
        assert_eq!(clicked(now, true, name), Some(Action::Open));

        // Com um clique só, o segundo de quem ainda clica duas vezes não pode abrir de novo.
        let now = with(&[Taste::OpenFolder, Taste::OneClick]);
        assert_eq!(clicked(now, true, name), None);
        assert_eq!(clicked(now, false, name), Some(Action::Open));
        assert_eq!(clicked(now, false, folder), Some(Action::Reveal));
        assert_eq!(clicked(now, false, None), Some(Action::Open));
    }
}
