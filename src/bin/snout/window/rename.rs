//! Renomear na própria lista, como no Explorer.
//!
//! O campo de edição é do controle do Windows. Aqui ele só ganha as nossas cores e o lugar certo, e a lista para de se atualizar enquanto ele está aberto, para o nome não ir parar em outro item.

use super::{App, Column, send};
use crate::actions;
use crate::batch::{FORBIDDEN, tidy};
use crate::tastes::Taste;
use snout::design::{NAME_LEAST, TIGHT};
use snout::fold::to_utf16;
use snout::kind::extension;
use snout::paint;
use snout::protocol::Row;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Quantas letras do nome vêm marcadas: sem a extensão, que quase nunca é o que se quer trocar.
fn stem(row: &Row) -> usize {
    let extension = extension(&row.name);
    let end = row.name.len() - extension.len();
    if row.is_dir || extension.is_empty() || end <= 1 {
        to_utf16(&row.name).len()
    } else {
        to_utf16(&row.name[..end - 1]).len()
    }
}

/// O nome que vale depois da edição, ou `None` se não há o que mudar. O Windows ignora espaço e ponto no fim, e com eles o nome pareceria outro.
fn new_name(old: &[u16], typed: &str) -> Option<String> {
    let name = tidy(typed);
    let is_same = name == String::from_utf16_lossy(old);
    (!name.is_empty() && !is_same).then(|| name.to_owned())
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    app: usize,
) -> LRESULT {
    // SAFETY: `app` é o endereço de um `App`, que só sai da memória depois de todas as janelas dele, e em WM_WINDOWPOSCHANGING `l` aponta para a estrutura que o Windows vai ler.
    unsafe {
        let app = &*(app as *const App);
        match message {
            // O controle quer o campo do tamanho do texto e no lugar em que ele desenharia o nome.
            WM_WINDOWPOSCHANGING => {
                if let Some(area) = app.rename_area() {
                    let place = &mut *(l as *mut WINDOWPOS);
                    (place.x, place.y) = (area.left, area.top);
                    (place.cx, place.cy) = (area.right - area.left, area.bottom - area.top);
                }
            }
            WM_CHAR if char::from_u32(w as u32).is_some_and(|c| FORBIDDEN.contains(c)) => {
                MessageBeep(MB_ICONWARNING);
                return 0;
            }
            _ => {}
        }
        DefSubclassProc(window, message, w, l)
    }
}

impl App {
    /// Abre a edição do nome no item escolhido.
    pub fn start_rename(&self) {
        if let Some(at) = self.selected() {
            // SAFETY: a janela é nossa. A lista só edita com o foco nela.
            unsafe { SetFocus(self.list) };
            send(self.list, LVM_ENSUREVISIBLE, at as usize, 0);
            self.renames.set(true);
            send(self.list, LVM_EDITLABELW, at as usize, 0);
            self.renames.set(false);
        }
    }

    /// A lista avisa que vai abrir a edição. Devolve se é para impedir.
    pub fn rename_opening(&'static self, at: i32) -> bool {
        // O segundo clique no mesmo nome também começa a edição, mas para quem abre com um clique ele é só mais um pedido de abrir.
        if self.tastes.get().has(Taste::OneClick) && !self.renames.get() {
            return true;
        }
        let only = self.only.borrow().clone();
        let Some((place, row)) = only.filter(|c| c.0 as i32 == at) else {
            return true;
        };
        if !actions::Action::Rename.suits(std::slice::from_ref(&row)) {
            return true;
        }
        let field = send(self.list, LVM_GETEDITCONTROL, 0, 0) as HWND;
        let end = stem(&row);
        self.renaming.replace(Some((place, row)));
        // SAFETY: o campo é um controle da nossa lista, e o `App` só sai da memória depois dela.
        unsafe {
            SetWindowSubclass(field, Some(procedure), 1, self as *const _ as usize);
            self.give_menu(field);
            // Logo depois deste aviso a lista marca o nome inteiro, então a nossa marca precisa vir depois.
            PostMessageW(field, EM_SETSEL, 0, end as isize);
        }
        false
    }

    /// `typed` é nulo quando a pessoa desistiu.
    ///
    /// # Safety
    /// Não sendo nulo, `typed` precisa terminar em zero.
    pub unsafe fn rename_closing(&self, typed: *const u16) {
        let Some((_, row)) = self.renaming.replace(None) else {
            return;
        };
        if !typed.is_null() {
            // SAFETY: o texto termina em zero, como o aviso garante.
            let typed = unsafe {
                let len = (0..).take_while(|i| *typed.add(*i) != 0).count();
                String::from_utf16_lossy(std::slice::from_raw_parts(typed, len))
            };
            if let Some(name) = new_name(&to_utf16(&row.name), &typed) {
                self.renamed.set(true);
                actions::rename(&row, &name, self.window);
            }
        }
        // O que chegou durante a edição ficou esperando, e a lista ainda está fechando o campo.
        // SAFETY: a janela é nossa.
        unsafe { PostMessageW(self.window, super::ARRIVED, 0, 0) };
    }

    /// A célula do nome, já sem o ícone.
    fn rename_area(&self) -> Option<RECT> {
        let renaming = self.renaming.borrow();
        let (at, _) = renaming.as_ref()?;
        let mut area = RECT {
            left: LVIR_BOUNDS as i32,
            ..Default::default()
        };
        send(
            self.list,
            LVM_GETITEMRECT,
            *at as usize,
            (&raw mut area) as isize,
        );
        // A borda e a margem de dentro do campo, para as letras não saírem do lugar ao começar a edição.
        let (aside, above) = (self.scale(TIGHT) + 1, 2);
        if self.look.get().is_grid() {
            let name = self.name_area(&area);
            return Some(RECT {
                left: name.left - 1,
                top: name.top - above,
                right: name.right + 1,
                bottom: name.bottom + above,
            });
        }
        debug_assert_eq!(self.columns.borrow()[0], Column::Name);
        let start = area.left + self.name_start();
        let mut tall = 0;
        self.with_dc(self.list, |dc| {
            self.with_font(dc, super::LISTED, || tall = paint::height(dc));
        });
        let top = area.top + (area.bottom - area.top - tall) / 2 - above;
        Some(RECT {
            left: start - aside,
            top,
            right: (area.left + self.width_at(0) - self.scale(TIGHT))
                .max(start + self.scale(NAME_LEAST)),
            bottom: top + tall + above * 2,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(name: &str, is_dir: bool) -> Row {
        Row {
            is_dir,
            name: name.as_bytes().to_vec(),
            ..Default::default()
        }
    }

    #[test]
    fn marca_o_nome_sem_a_extensao() {
        assert_eq!(stem(&row("ação.txt", false)), 4);
        assert_eq!(stem(&row("pacote.tar.gz", false)), 10);
        assert_eq!(stem(&row("LEIAME", false)), 6);
        // Em pasta o ponto faz parte do nome, e em ".gitignore" não sobraria nada marcado.
        assert_eq!(stem(&row("v1.2", true)), 4);
        assert_eq!(stem(&row(".gitignore", false)), 10);
    }

    #[test]
    fn so_renomeia_se_o_nome_mudou_de_verdade() {
        let old = to_utf16("nota.txt".as_bytes());
        assert_eq!(new_name(&old, "nota.txt"), None);
        assert_eq!(new_name(&old, "  nota.txt. "), None);
        assert_eq!(new_name(&old, "   "), None);
        assert_eq!(new_name(&old, "..."), None);
        assert_eq!(new_name(&old, " Nota.txt"), Some("Nota.txt".into()));
        assert_eq!(new_name(&old, ".env"), Some(".env".into()));
        // Metade de um par de UTF-16 volta do campo como outra letra, sem ninguém ter escrito nada.
        let odd = [u16::from(b'a'), 0xD800];
        assert_eq!(new_name(&odd, &String::from_utf16_lossy(&odd)), None);
        assert_eq!(new_name(&odd, "a"), Some("a".into()));
    }
}
