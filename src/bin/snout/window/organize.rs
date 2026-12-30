//! A tela que dá nome e ordem aos favoritos.
//!
//! Como na de opções, cada mudança já vale. O nome é guardado enquanto a pessoa escreve.

use super::form::{BUTTON, BUTTON_WIDTH, EDGE, Form, GAP, LINE, Letter, ROW, Screen, TITLE};
use super::menu::{favorite_detail, favorite_title};
use super::{App, repaint, send};
use crate::favorites::{self, Favorite, LONGEST_NAME};
use snout::fold::to_utf16;
use snout::paint;
use snout::panel::explain;
use snout::pipe::wide;
use snout::setup::SETTINGS;
use snout::text::{Text, text};
use std::cell::{Cell, RefCell};
use std::io;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{BeginPaint, EndPaint, HDC, InvalidateRect, PAINTSTRUCT};
use windows_sys::Win32::UI::Controls::{DRAWITEMSTRUCT, EM_SETLIMITTEXT, EM_SETMARGINS, EM_SETSEL};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::{
    SHACF_AUTOAPPEND_FORCE_OFF, SHACF_AUTOSUGGEST_FORCE_OFF, SHAutoComplete,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::w;

/// Medidas em pixels de uma tela a 100%.
const WIDTH: i32 = 620;
const HEIGHT: i32 = 452;
const ROOM: i32 = WIDTH - EDGE * 2;
const LIST_WIDTH: i32 = ROOM - BUTTON_WIDTH - GAP;
const LIST_TOP: i32 = 16 + LINE + 6;
const LIST_TALL: i32 = ROW * 8 + 2;
const NEWS_TOP: i32 = LIST_TOP + LIST_TALL + 4;
const NAME_TOP: i32 = NEWS_TOP + LINE + 14;
const FIELD_TOP: i32 = NAME_TOP + TITLE + 2;
const NOTE_TOP: i32 = FIELD_TOP + BUTTON + 4;

/// As partes da tela não se encostam. A última linha divide a altura com o botão de fechar.
const _: () = {
    assert!(BUTTON * 3 + GAP * 2 <= LIST_TALL);
    assert!(FIELD_TOP + BUTTON < HEIGHT - EDGE - BUTTON);
    assert!(NOTE_TOP + LINE <= HEIGHT - EDGE);
};

/// Número de cada controle nos avisos do Windows.
const LIST: usize = 1;
const UP: usize = 2;
const DOWN: usize = 3;
const TAKE: usize = 4;
const NAME: usize = 5;
const CLOSE: usize = 6;

struct Organizer<'a> {
    app: &'a App,
    form: Form,
    note: HWND,
    list: HWND,
    up: HWND,
    down: HWND,
    take: HWND,
    /// As teclas que servem aqui ou, se algo falhou, o motivo.
    news: HWND,
    name_title: HWND,
    name: HWND,
    name_note: HWND,
    close: HWND,
    all: RefCell<Vec<Favorite>>,
    /// Quem está trocando o que há no campo é a tela, e não a pessoa.
    is_filling: Cell<bool>,
}

impl App {
    /// Abre a tela, já no favorito que está na janela, e só volta quando ela fecha.
    pub fn organize(&self) {
        super::warn_if(Organizer::show(self).is_err());
    }
}

/// A linha como um leitor de tela a diz.
fn spoken(t: &Text, this: &Favorite) -> String {
    let (title, detail) = (favorite_title(t, this), favorite_detail(t, this));
    if detail.is_empty() {
        title
    } else {
        format!("{title}, {detail}")
    }
}

impl<'a> Organizer<'a> {
    fn show(app: &'a App) -> io::Result<()> {
        let t = text();
        let form = Form::new::<Organizer>(
            w!("snout_favorites"),
            t.organize_title,
            app.window,
            [WIDTH, HEIGHT],
        )?;
        // A ordem de criação é a do Tab, e o leitor de tela dá à lista e ao campo o nome do rótulo que vem antes deles.
        let organizer = Organizer {
            app,
            note: form.line(t.organize_note),
            list: form.list(LIST),
            up: form.button(t.move_up, UP),
            down: form.button(t.move_down, DOWN),
            take: form.button(t.take, TAKE),
            news: form.line(""),
            name_title: form.title(t.name_title),
            name: form.child(w!("EDIT"), "", ES_AUTOHSCROLL as u32 | WS_TABSTOP, NAME),
            name_note: form.line(t.name_note),
            close: form.button(t.close, CLOSE),
            all: RefCell::default(),
            is_filling: Cell::new(false),
            form,
        };
        send(organizer.name, EM_SETLIMITTEXT, LONGEST_NAME, 0);
        // SAFETY: o campo é nosso. Isto só faz o Ctrl+Backspace apagar uma palavra em vez de escrever um quadradinho.
        unsafe {
            let how = SHACF_AUTOSUGGEST_FORCE_OFF | SHACF_AUTOAPPEND_FORCE_OFF;
            SHAutoComplete(organizer.name, how);
        }
        Form::prepare(&organizer);
        organizer.fill(0);
        let now = app.favorite();
        let is_now = |old: &Favorite| now.as_ref().is_some_and(|now| now.is_same(old));
        let at = organizer.all.borrow().iter().position(is_now);
        if let Some(at) = at {
            organizer.choose(at);
        }
        let first = if organizer.all.borrow().is_empty() {
            organizer.close
        } else {
            organizer.list
        };
        Form::run(&organizer, first);
        Ok(())
    }

    /// Mostra o que está guardado agora, com o deste lugar escolhido, ou o último se ele não existir mais.
    fn fill(&self, chosen: usize) {
        let (all, trouble) = match favorites::load(SETTINGS) {
            Ok(all) => (all, None),
            Err(error) => (Vec::new(), Some(explain(&error))),
        };
        self.tell(trouble.as_deref());
        let top = send(self.list, LB_GETTOPINDEX, 0, 0);
        send(self.list, WM_SETREDRAW, 0, 0);
        send(self.list, LB_RESETCONTENT, 0, 0);
        for this in &all {
            let line = wide(&spoken(text(), this));
            send(self.list, LB_ADDSTRING, 0, line.as_ptr() as isize);
        }
        let many = all.len();
        self.all.replace(all);
        send(self.list, LB_SETTOPINDEX, top as usize, 0);
        send(self.list, WM_SETREDRAW, 1, 0);
        let how = if many == 0 { SW_HIDE } else { SW_SHOWNA };
        // SAFETY: a lista é nossa.
        unsafe { ShowWindow(self.list, how) };
        self.choose(chosen.min(many.saturating_sub(1)));
        self.app.check_star();
        repaint(self.form.window);
        repaint(self.list);
    }

    fn choose(&self, at: usize) {
        send(self.list, LB_SETCURSEL, at, 0);
        self.picked();
    }

    fn chosen(&self) -> Option<usize> {
        let at = send(self.list, LB_GETCURSEL, 0, 0);
        let many = self.all.borrow().len();
        usize::try_from(at).ok().filter(|at| *at < many)
    }

    /// Outro favorito foi escolhido: acerta os botões e o campo do nome.
    fn picked(&self) {
        let (at, many) = (self.chosen(), self.all.borrow().len());
        let instead = if many == 0 { self.close } else { self.list };
        let enable = |control, can| self.form.enable(control, can, instead);
        enable(self.up, at.is_some_and(|at| at > 0));
        enable(self.down, at.is_some_and(|at| at + 1 < many));
        enable(self.take, at.is_some());
        enable(self.name, at.is_some());
        let name = at.map(|at| self.all.borrow()[at].name.clone());
        self.is_filling.set(true);
        // SAFETY: o campo é nosso e o texto termina em zero.
        unsafe { SetWindowTextW(self.name, wide(&name.unwrap_or_default()).as_ptr()) };
        self.is_filling.set(false);
    }

    /// Conta o que deu errado ou, sem nada para contar, quais teclas servem aqui.
    fn tell(&self, trouble: Option<&str>) {
        let line = trouble.unwrap_or(text().organize_keys);
        self.form.tell(self.news, line, trouble.is_some());
    }

    /// A pessoa mexeu no nome.
    fn rename(&self) {
        let Some(at) = self.chosen().filter(|_| !self.is_filling.get()) else {
            return;
        };
        let this = self.all.borrow()[at].clone();
        let name = String::from_utf16_lossy(&paint::label(self.name));
        match favorites::rename(SETTINGS, &this, &name) {
            Ok(Some(new)) => {
                let line = wide(&spoken(text(), &new));
                self.all.borrow_mut()[at] = new;
                // Trocar a linha da lista é tirar e pôr. Sem parar o desenho, ela piscaria a cada letra.
                let top = send(self.list, LB_GETTOPINDEX, 0, 0) as usize;
                send(self.list, WM_SETREDRAW, 0, 0);
                send(self.list, LB_DELETESTRING, at, 0);
                send(self.list, LB_INSERTSTRING, at, line.as_ptr() as isize);
                send(self.list, LB_SETCURSEL, at, 0);
                send(self.list, LB_SETTOPINDEX, top, 0);
                send(self.list, WM_SETREDRAW, 1, 0);
                repaint(self.list);
                self.tell(None);
            }
            // Outra janela do Snout tirou este.
            Ok(None) => self.fill(at),
            Err(error) => self.tell(Some(&explain(&error))),
        }
    }

    fn shift(&self, is_up: bool) {
        let many = self.all.borrow().len();
        let to = match self.chosen() {
            Some(at) if is_up && at > 0 => at - 1,
            Some(at) if !is_up && at + 1 < many => at + 1,
            _ => return,
        };
        let at = if is_up { to + 1 } else { to - 1 };
        let this = self.all.borrow()[at].clone();
        match favorites::shift(SETTINGS, &this, is_up) {
            Ok(()) => self.fill(to),
            Err(error) => self.tell(Some(&explain(&error))),
        }
    }

    fn take(&self) {
        let Some(at) = self.chosen() else {
            return;
        };
        let this = self.all.borrow()[at].clone();
        match favorites::remove(SETTINGS, &this) {
            Ok(lost) => {
                if lost.is_some() {
                    self.app.lost.replace(lost);
                }
                self.fill(at);
            }
            Err(error) => self.tell(Some(&explain(&error))),
        }
    }

    fn edit_name(&self) {
        if self.chosen().is_some() {
            // SAFETY: o campo é nosso.
            unsafe { SetFocus(self.name) };
            send(self.name, EM_SETSEL, 0, -1);
        }
    }

    /// O contorno da lista, que também guarda o lugar dela quando está vazia.
    fn list_area(&self) -> RECT {
        let s = |n| self.form.scale(n);
        RECT {
            left: s(EDGE),
            top: s(LIST_TOP),
            right: s(EDGE + LIST_WIDTH),
            bottom: s(LIST_TOP + LIST_TALL),
        }
    }

    fn field(&self) -> RECT {
        let s = |n| self.form.scale(n);
        RECT {
            left: s(EDGE),
            top: s(FIELD_TOP),
            right: s(EDGE + LIST_WIDTH),
            bottom: s(FIELD_TOP + BUTTON),
        }
    }

    fn paint(&self) {
        let p = self.form.palette.get();
        let none = to_utf16(text().no_favorites.as_bytes());
        let empty = self.all.borrow().is_empty().then_some(&none[..]);
        let mut job = PAINTSTRUCT::default();
        // SAFETY: a folha vale entre as duas chamadas.
        unsafe {
            let dc = BeginPaint(self.form.window, &mut job);
            paint::fill(dc, &job.rcPaint, p.back);
            self.form.draw_list_frame(dc, &self.list_area(), empty);
            let (under, thick) = if GetFocus() == self.name {
                (p.accent, self.form.scale(2))
            } else {
                (p.line, 1)
            };
            paint::field(dc, &self.field(), p.field, p.line, under, p.back, thick);
            EndPaint(self.form.window, &job);
        }
    }

    /// O nome na frente e, apagado ao lado, o que ele procura.
    fn draw_favorite(&self, item: &DRAWITEMSTRUCT) {
        let all = self.all.borrow();
        let Some(this) = all.get(item.itemID as usize) else {
            return;
        };
        let p = self.form.palette.get();
        let (area, is_chosen) = self.form.draw_row(item);
        let (front, muted) = if is_chosen {
            (p.on_chosen, p.muted_on_chosen)
        } else {
            (p.text, p.muted)
        };
        let write = |area: &RECT, line: &str, color| {
            let units = to_utf16(line.as_bytes());
            self.form
                .write(item.hDC, area, &units, Letter::Normal, color);
        };
        let detail = favorite_detail(text(), this);
        let mut title = area;
        if !detail.is_empty() {
            let half = RECT {
                left: (area.left + area.right) / 2,
                ..area
            };
            title.right = half.left - self.form.scale(GAP);
            write(&half, &detail, muted);
        }
        write(&title, &favorite_title(text(), this), front);
    }
}

impl Screen for Organizer<'_> {
    fn form(&self) -> &Form {
        &self.form
    }

    fn arrange(&self) {
        let s = |n| self.form.scale(n);
        let place = |window, left, top, wide, tall| {
            // SAFETY: o controle é nosso.
            unsafe { MoveWindow(window, left, top, wide, tall, 0) };
        };
        let line = |window, top, wide, tall| place(window, s(EDGE), s(top), s(wide), s(tall));
        line(self.note, LIST_TOP - 6 - LINE, ROOM, LINE);
        line(self.news, NEWS_TOP, ROOM, LINE);
        line(self.name_title, NAME_TOP, LIST_WIDTH, TITLE);
        line(self.name_note, NOTE_TOP, LIST_WIDTH, LINE);
        let area = self.list_area();
        let (wide, tall) = (area.right - area.left - 2, area.bottom - area.top - 2);
        place(self.list, area.left + 1, area.top + 1, wide, tall);
        let side = s(WIDTH - EDGE - BUTTON_WIDTH);
        let button = |window, top| place(window, side, s(top), s(BUTTON_WIDTH), s(BUTTON));
        for (window, at) in [(self.up, 0), (self.down, 1), (self.take, 2)] {
            button(window, LIST_TOP + (BUTTON + GAP) * at);
        }
        button(self.close, HEIGHT - EDGE - BUTTON);
        let (field, tall) = (self.field(), self.form.letter_height());
        let top = field.top + (field.bottom - field.top - tall) / 2;
        let wide = field.right - field.left - s(24);
        place(self.name, field.left + s(12), top, wide, tall);
        // A folga que o Windows põe dentro do campo muda com a letra e desalinharia o nome da lista.
        let sides = EC_LEFTMARGIN | EC_RIGHTMARGIN;
        send(self.name, EM_SETMARGINS, sides as usize, 0);
    }

    fn key(&self, message: &MSG) -> bool {
        let key = message.wParam as VIRTUAL_KEY;
        let in_name = message.hwnd == self.name;
        match (message.message, key) {
            // Com o Alt apertado a tecla chega por este aviso.
            (WM_SYSKEYDOWN, VK_UP | VK_DOWN) => self.shift(key == VK_UP),
            (WM_KEYDOWN, VK_F2) => self.edit_name(),
            (WM_KEYDOWN, VK_DELETE) if message.hwnd == self.list => self.take(),
            // SAFETY: a lista é nossa.
            (WM_KEYDOWN, VK_RETURN) if in_name => unsafe { _ = SetFocus(self.list) },
            _ => return false,
        }
        true
    }

    fn handle(&self, message: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        match message {
            WM_COMMAND => match (w & 0xFFFF, (w >> 16) as u32) {
                (LIST, LBN_SELCHANGE) => self.picked(),
                (LIST, LBN_DBLCLK) => self.edit_name(),
                (NAME, EN_CHANGE) => self.rename(),
                (NAME, EN_SETFOCUS | EN_KILLFOCUS) => {
                    // SAFETY: a janela é nossa e o retângulo vive durante a chamada.
                    unsafe { InvalidateRect(self.form.window, &self.field(), 0) };
                }
                (UP | DOWN, BN_CLICKED) => self.shift(w & 0xFFFF == UP),
                (TAKE, BN_CLICKED) => self.take(),
                (CLOSE, BN_CLICKED) => self.form.close(),
                _ => return None,
            },
            WM_PAINT => self.paint(),
            WM_DRAWITEM => {
                // SAFETY: nesta mensagem `l` aponta para a descrição do que desenhar.
                let item = unsafe { &*(l as *const DRAWITEMSTRUCT) };
                if item.CtlID as usize == LIST {
                    self.draw_favorite(item);
                } else {
                    let (p, thick) = (self.form.palette.get(), self.form.scale(2));
                    paint::button(item, &p, false, thick);
                }
                return Some(1);
            }
            // Apagado, o campo pede as cores como se fosse uma linha.
            WM_CTLCOLORSTATIC if l as HWND == self.name => {
                let p = self.form.palette.get();
                return Some(self.form.color(w as HDC, p.muted, p.field));
            }
            _ => return None,
        }
        Some(0)
    }
}

#[cfg(test)]
mod tests {
    use super::super::form::Ruler;
    use super::*;
    use snout::kind::Kind;
    use snout::text::BOTH;

    #[test]
    fn textos_cabem_na_tela() {
        let ruler = Ruler::new();
        for t in BOTH {
            ruler.fits(t.name_title, Letter::Strong, LIST_WIDTH);
            for line in [t.organize_note, t.organize_keys] {
                ruler.fits(line, Letter::Normal, ROOM);
            }
            for line in [t.name_note, t.no_favorites] {
                ruler.fits(line, Letter::Normal, LIST_WIDTH);
            }
            for label in [t.move_up, t.move_down, t.take, t.close] {
                ruler.fits(label, Letter::Normal, BUTTON_WIDTH - 16);
            }
        }
    }

    #[test]
    fn leitor_de_tela_ouve_o_nome_e_o_que_ele_procura() {
        for t in BOTH {
            let mut this = Favorite::new("fotos & praia", Some(Kind::Picture)).unwrap();
            let filter = favorite_detail(t, &this);
            assert_eq!(spoken(t, &this), format!("fotos & praia, {filter}"));
            this.name = "Férias".into();
            let line = format!("Férias, fotos & praia · {filter}");
            assert_eq!(spoken(t, &this), line);
            let plain = Favorite::new("contrato", None).unwrap();
            assert_eq!(spoken(t, &plain), "contrato");
        }
    }
}
