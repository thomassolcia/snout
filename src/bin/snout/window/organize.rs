//! A tela que dá nome e ordem aos favoritos.
//!
//! Como na de opções, cada mudança já vale. O nome é guardado enquanto a pessoa escreve.

use super::field::flatten;
use super::form::{Form, Letter, Screen, TOP, list_tall};
use super::menu::{Folder, favorite_detail, favorite_title};
use super::{App, repaint, send};
use crate::favorites::{self, Favorite, LONGEST_NAME};
use snout::design::*;
use snout::fold::to_utf16;
use snout::paint;
use snout::panel::explain;
use snout::pipe::wide;
use snout::prefs;
use snout::setup::SETTINGS;
use snout::text::{Text, text};
use std::cell::{Cell, RefCell};
use std::io;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{BeginPaint, EndPaint, HDC, InvalidateRect, PAINTSTRUCT};
use windows_sys::Win32::UI::Controls::{DRAWITEMSTRUCT, EM_SETLIMITTEXT, EM_SETSEL};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::{
    SHACF_AUTOAPPEND_FORCE_OFF, SHACF_AUTOSUGGEST_FORCE_OFF, SHAutoComplete,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::w;

/// Medidas em pixels de uma tela a 100%. Cada parte começa onde a de cima acaba.
const WIDTH: i32 = ORGANIZE_WIDE;
const ROOM: i32 = WIDTH - EDGE * 2;
const LIST_WIDTH: i32 = ROOM - BUTTON_WIDTH - SMALL;
const LIST_TOP: i32 = TOP + LINE + TIGHT;
const LIST_TALL: i32 = list_tall(8);
const NEWS_TOP: i32 = LIST_TOP + LIST_TALL + TIGHT;
const NAME_TOP: i32 = NEWS_TOP + LINE + LARGE;
const FIELD_TOP: i32 = NAME_TOP + TITLE + TIGHT;
const NOTE_TOP: i32 = FIELD_TOP + BUTTON + TIGHT;
const HEIGHT: i32 = NOTE_TOP + LINE + EDGE;

/// Os botões ao lado da lista não passam dela. O campo e a linha abaixo dele acabam antes do botão de fechar, que divide a altura com eles.
const _: () = assert!(BUTTON * 4 + SMALL * 3 <= LIST_TALL);
/// Número de cada controle nos avisos do Windows.
const LIST: usize = 1;
const UP: usize = 2;
const DOWN: usize = 3;
const TAKE: usize = 4;
const NAME: usize = 5;
const CLOSE: usize = 6;
const FILE: usize = 7;

/// Uma linha da lista, com o lugar do favorito dela. A de uma pasta fica em cima dos favoritos que estão nela, e o lugar é o do primeiro.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Row {
    Folder(usize),
    One(usize),
}

/// `all` já vem com os de cada pasta juntos.
fn rows(all: &[Favorite]) -> Vec<Row> {
    let mut rows = Vec::with_capacity(all.len());
    let mut at = 0;
    for group in all.chunk_by(Favorite::is_beside) {
        if !group[0].folder.is_empty() {
            rows.push(Row::Folder(at));
        }
        rows.extend((at..).take(group.len()).map(Row::One));
        at += group.len();
    }
    rows
}

/// Se a linha pode subir e se pode descer. Um favorito de uma pasta só anda dentro dela.
fn ways(all: &[Favorite], row: Row) -> [bool; 2] {
    let (Row::Folder(at) | Row::One(at)) = row;
    let mut start = 0;
    for group in all.chunk_by(Favorite::is_beside) {
        let end = start + group.len();
        if at < end {
            let is_inside = row == Row::One(at) && !group[0].folder.is_empty();
            return if is_inside {
                [at > start, at + 1 < end]
            } else {
                [start > 0, end < all.len()]
            };
        }
        start = end;
    }
    [false; 2]
}

/// Um nome que nenhuma pasta tem ainda.
fn new_folder(t: &Text, all: &[Favorite]) -> String {
    let is_free = |name: &String| all.iter().all(|this| this.folder != *name);
    let first = std::iter::once(t.new_folder_name.to_owned());
    let mut names = first.chain((2..).map(|n| format!("{} {n}", t.new_folder_name)));
    names.find(is_free).unwrap_or_default()
}

struct Organizer<'a> {
    app: &'a App,
    form: Form,
    note: HWND,
    list: HWND,
    up: HWND,
    down: HWND,
    take: HWND,
    file: HWND,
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
        // A estrela das outras janelas pode ter mudado.
        prefs::announce();
    }
}

/// A linha como um leitor de tela a diz.
fn spoken(t: &Text, all: &[Favorite], row: Row) -> String {
    let folder = |this: &Favorite| t.folder_row.replace('*', &this.folder);
    let this = match row {
        Row::Folder(at) => return folder(&all[at]),
        Row::One(at) => &all[at],
    };
    let mut parts = vec![favorite_title(t, this), favorite_detail(t, this)];
    if !this.folder.is_empty() {
        parts.push(folder(this));
    }
    parts.retain(|part| !part.is_empty());
    parts.join(", ")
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
            file: form.button(t.folder_button, FILE),
            take: form.button(t.take, TAKE),
            news: form.line(""),
            name_title: form.title(t.name_title),
            name: form.child(w!("EDIT"), "", ES_AUTOHSCROLL as u32 | WS_TABSTOP, NAME),
            name_note: form.line(t.name_note),
            close: form.main_button(t.close, CLOSE),
            all: RefCell::default(),
            is_filling: Cell::new(false),
            form,
        };
        send(organizer.name, EM_SETLIMITTEXT, LONGEST_NAME, 0);
        app.give_menu(organizer.name);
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
            organizer.choose_this(Row::One(at));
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
        let rows = rows(&all);
        for row in &rows {
            let line = wide(&spoken(text(), &all, *row));
            send(self.list, LB_ADDSTRING, 0, line.as_ptr() as isize);
        }
        let many = rows.len();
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

    fn choose_this(&self, row: Row) {
        let at = rows(&self.all.borrow()).iter().position(|r| *r == row);
        if let Some(at) = at {
            self.choose(at);
        }
    }

    /// Mostra o que mudou e continua no mesmo favorito ou na mesma pasta, onde quer que estejam agora.
    fn follow(&self, this: &Favorite, is_folder: bool) {
        self.fill(self.place());
        let row = {
            let all = self.all.borrow();
            let Some(at) = all.iter().position(|old| old.is_same(this)) else {
                return;
            };
            let first = all.iter().position(|old| old.is_beside(&all[at]));
            match first.filter(|_| is_folder) {
                Some(first) => Row::Folder(first),
                None => Row::One(at),
            }
        };
        self.choose_this(row);
    }

    fn place(&self) -> usize {
        send(self.list, LB_GETCURSEL, 0, 0).max(0) as usize
    }

    /// A linha escolhida e o favorito dela, que numa pasta é o primeiro.
    fn chosen(&self) -> Option<(Row, Favorite)> {
        let at = usize::try_from(send(self.list, LB_GETCURSEL, 0, 0)).ok()?;
        let all = self.all.borrow();
        let row = *rows(&all).get(at)?;
        let (Row::Folder(at) | Row::One(at)) = row;
        Some((row, all[at].clone()))
    }

    /// Outro favorito foi escolhido: acerta os botões e o campo do nome.
    fn picked(&self) {
        let chosen = self.chosen();
        let instead = if chosen.is_none() {
            self.close
        } else {
            self.list
        };
        let ways = chosen
            .as_ref()
            .map_or([false; 2], |(row, _)| ways(&self.all.borrow(), *row));
        let enable = |control, can| self.form.enable(control, can, instead);
        enable(self.up, ways[0]);
        enable(self.down, ways[1]);
        enable(self.take, chosen.is_some());
        enable(self.name, chosen.is_some());
        enable(self.file, matches!(chosen, Some((Row::One(_), _))));
        let (note, name) = match chosen {
            Some((Row::Folder(_), this)) => (text().folder_note, this.folder),
            Some((Row::One(_), this)) => (text().name_note, this.name),
            None => (text().name_note, String::new()),
        };
        self.form.tell(self.name_note, note, false);
        self.is_filling.set(true);
        // SAFETY: o campo é nosso e o texto termina em zero.
        unsafe { SetWindowTextW(self.name, wide(&name).as_ptr()) };
        self.is_filling.set(false);
    }

    /// Conta o que deu errado ou, sem nada para contar, quais teclas servem aqui.
    fn tell(&self, trouble: Option<&str>) {
        let line = trouble.unwrap_or(text().organize_keys);
        self.form.tell(self.news, line, trouble.is_some());
    }

    /// A pessoa mexeu no nome.
    fn rename(&self) {
        let Some((row, this)) = self.chosen().filter(|_| !self.is_filling.get()) else {
            return;
        };
        let name = String::from_utf16_lossy(&paint::label(self.name));
        let done = match row {
            Row::One(at) => favorites::rename(SETTINGS, &this, &name)
                .map(|new| new.map(|new| self.all.borrow_mut()[at] = new).is_some()),
            Row::Folder(_) => {
                let new = Favorite {
                    folder: name.trim().to_owned(),
                    ..this.clone()
                };
                // Uma pasta sem nome não existe, então com o campo vazio ela continua com o de antes.
                if new.folder.is_empty() {
                    return self.tell(None);
                }
                let is_other = |old: &Favorite| old.is_beside(&new) && !old.is_beside(&this);
                if self.all.borrow().iter().any(is_other) {
                    return self.tell(Some(text().folder_taken));
                }
                favorites::rename_folder(SETTINGS, &this.folder, &name).inspect(|_| {
                    let mut all = self.all.borrow_mut();
                    for old in all.iter_mut().filter(|old| old.is_beside(&this)) {
                        old.folder.clone_from(&new.folder);
                    }
                })
            }
        };
        match done {
            Ok(true) => {
                self.rewrite();
                self.tell(None);
            }
            // Outra janela do Snout tirou este.
            Ok(false) => self.fill(self.place()),
            Err(error) => self.tell(Some(&explain(&error))),
        }
    }

    /// Troca o texto das linhas, que é o que um leitor de tela diz. Isto é tirar e pôr, e sem parar o desenho elas piscariam a cada letra.
    fn rewrite(&self) {
        let all = self.all.borrow();
        let top = send(self.list, LB_GETTOPINDEX, 0, 0) as usize;
        let at = self.place();
        send(self.list, WM_SETREDRAW, 0, 0);
        send(self.list, LB_RESETCONTENT, 0, 0);
        for row in rows(&all) {
            let line = wide(&spoken(text(), &all, row));
            send(self.list, LB_ADDSTRING, 0, line.as_ptr() as isize);
        }
        send(self.list, LB_SETCURSEL, at, 0);
        send(self.list, LB_SETTOPINDEX, top, 0);
        send(self.list, WM_SETREDRAW, 1, 0);
        repaint(self.list);
    }

    fn shift(&self, is_up: bool) {
        let Some((row, this)) = self.chosen() else {
            return;
        };
        if !ways(&self.all.borrow(), row)[!is_up as usize] {
            return;
        }
        let is_folder = matches!(row, Row::Folder(_));
        let moved = if is_folder {
            favorites::shift_folder(SETTINGS, &this, is_up)
        } else {
            favorites::shift(SETTINGS, &this, is_up)
        };
        match moved {
            Ok(()) => self.follow(&this, is_folder),
            Err(error) => self.tell(Some(&explain(&error))),
        }
    }

    /// Tira um favorito, ou desfaz uma pasta sem levar junto o que está nela.
    fn take(&self) {
        let Some((row, this)) = self.chosen() else {
            return;
        };
        let at = self.place();
        let is_folder = matches!(row, Row::Folder(_));
        let done = if is_folder {
            favorites::rename_folder(SETTINGS, &this.folder, "").map(|_| None)
        } else {
            favorites::remove(SETTINGS, &this)
        };
        match done {
            Ok(lost) => {
                if lost.is_some() {
                    self.app.lost.replace(lost);
                }
                self.fill(at);
                if is_folder {
                    self.form.tell(self.news, text().folder_undone, true);
                }
            }
            Err(error) => self.tell(Some(&explain(&error))),
        }
    }

    /// Pergunta em que pasta pôr o favorito. Uma nova já fica pronta para ganhar nome.
    fn file(&self) {
        let Some((Row::One(_), this)) = self.chosen() else {
            return;
        };
        let mut folders: Vec<String> = Vec::new();
        for group in self.all.borrow().chunk_by(Favorite::is_beside) {
            folders.extend(Some(&group[0].folder).filter(|f| !f.is_empty()).cloned());
        }
        let choice = self.app.folder_menu(self.file, &folders, &this.folder);
        let is_new = choice == Some(Folder::New);
        let folder = match choice {
            Some(Folder::Out) => String::new(),
            Some(Folder::In(folder)) => folder,
            Some(Folder::New) => new_folder(text(), &self.all.borrow()),
            None => return,
        };
        if folder == this.folder {
            return;
        }
        if let Err(error) = favorites::file(SETTINGS, &this, &folder) {
            return self.tell(Some(&explain(&error)));
        }
        self.follow(&this, is_new);
        if is_new {
            self.edit_name();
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
            let has_focus = GetFocus() == self.name;
            self.form.brush().field(dc, &self.field(), has_focus, false);
            EndPaint(self.form.window, &job);
        }
    }

    /// O nome na frente e, apagado ao lado, o que ele procura. Os de uma pasta ficam embaixo dela, um pouco para dentro.
    fn draw_favorite(&self, item: &DRAWITEMSTRUCT) {
        let all = self.all.borrow();
        let Some(row) = rows(&all).get(item.itemID as usize).copied() else {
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
        let symbol = RECT {
            right: area.left + self.form.scale(SYMBOL),
            ..area
        };
        let inside = RECT {
            left: symbol.right + self.form.scale(SMALL),
            ..area
        };
        let this = match row {
            Row::Folder(at) => {
                self.form.with_letter(item.hDC, Letter::Symbol, || {
                    paint::symbol(item.hDC, &symbol, sign::FOLDER, muted);
                });
                return write(&inside, &all[at].folder, front);
            }
            Row::One(at) => &all[at],
        };
        let mut title = if this.folder.is_empty() { area } else { inside };
        let detail = favorite_detail(text(), this);
        if !detail.is_empty() {
            let half = RECT {
                left: (area.left + area.right) / 2,
                ..area
            };
            title.right = half.left - self.form.scale(SMALL);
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
        line(self.note, TOP, ROOM, LINE);
        line(self.news, NEWS_TOP, ROOM, LINE);
        line(self.name_title, NAME_TOP, LIST_WIDTH, TITLE);
        line(self.name_note, NOTE_TOP, LIST_WIDTH, LINE);
        self.form.place_list(self.list, &self.list_area());
        let side = s(WIDTH - EDGE - BUTTON_WIDTH);
        let button = |window, top| place(window, side, s(top), s(BUTTON_WIDTH), s(BUTTON));
        let column = [self.up, self.down, self.file, self.take];
        for (window, at) in column.into_iter().zip(0..) {
            button(window, LIST_TOP + (BUTTON + SMALL) * at);
        }
        button(self.close, HEIGHT - EDGE - BUTTON);
        let (field, tall) = (self.field(), self.form.letter_height());
        let top = field.top + (field.bottom - field.top - tall) / 2;
        let wide = field.right - field.left - s(MARGIN) * 2;
        place(self.name, field.left + s(MARGIN), top, wide, tall);
        // Senão o nome não fica alinhado com a lista.
        flatten(self.name);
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
                (FILE, BN_CLICKED) => self.file(),
                (CLOSE, BN_CLICKED) => self.form.close(),
                _ => return None,
            },
            WM_PAINT => self.paint(),
            WM_DRAWITEM => {
                // SAFETY: nesta mensagem `l` aponta para a descrição do que desenhar, que aqui é sempre uma linha da lista.
                self.draw_favorite(unsafe { &*(l as *const DRAWITEMSTRUCT) });
                return Some(1);
            }
            // Apagado, o campo pede as cores como se fosse uma linha.
            WM_CTLCOLORSTATIC if l as HWND == self.name => {
                let p = self.form.palette.get();
                return Some(self.form.color(w as HDC, p.off, p.field));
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
            for line in [
                t.organize_note,
                t.organize_keys,
                t.folder_taken,
                t.folder_undone,
            ] {
                ruler.fits(line, Letter::Normal, ROOM);
            }
            for line in [t.name_note, t.folder_note, t.no_favorites] {
                ruler.fits(line, Letter::Normal, LIST_WIDTH);
            }
            for label in [t.move_up, t.move_down, t.take, t.folder_button, t.close] {
                ruler.fits(label, Letter::Normal, BUTTON_WIDTH - LARGE);
            }
        }
    }

    #[test]
    fn leitor_de_tela_ouve_o_nome_e_o_que_ele_procura() {
        for t in BOTH {
            let of = |this: &Favorite| spoken(t, std::slice::from_ref(this), Row::One(0));
            let mut this = Favorite::new("fotos & praia", Some(Kind::Picture)).unwrap();
            let filter = favorite_detail(t, &this);
            assert_eq!(of(&this), format!("fotos & praia, {filter}"));
            this.name = "Férias".into();
            let line = format!("Férias, fotos & praia · {filter}");
            assert_eq!(of(&this), line);
            let plain = Favorite::new("contrato", None).unwrap();
            assert_eq!(of(&plain), "contrato");
            // Quem não vê a linha mais para dentro precisa ouvir de que pasta ela é.
            this.folder = "2025".into();
            let folder = spoken(t, std::slice::from_ref(&this), Row::Folder(0));
            assert!(folder.ends_with("2025") && folder != "2025");
            assert_eq!(of(&this), format!("{line}, {folder}"));
        }
    }

    fn all(places: &[&str]) -> Vec<Favorite> {
        let one = |(at, folder): (usize, &&str)| Favorite {
            folder: (*folder).to_owned(),
            ..Favorite::new(&at.to_string(), None).unwrap()
        };
        places.iter().enumerate().map(one).collect()
    }

    #[test]
    fn pasta_ganha_uma_linha_em_cima_dos_favoritos_dela() {
        let all = all(&["", "a", "a", "", "b"]);
        let expected = [
            Row::One(0),
            Row::Folder(1),
            Row::One(1),
            Row::One(2),
            Row::One(3),
            Row::Folder(4),
            Row::One(4),
        ];
        assert_eq!(rows(&all), expected);
        assert_eq!(rows(&[]), []);
        for (row, can) in expected.into_iter().zip([
            [false, true],
            [true, true],
            // Dentro da pasta, só até as pontas dela.
            [false, true],
            [true, false],
            [true, true],
            [true, false],
            [false, false],
        ]) {
            assert_eq!(ways(&all, row), can, "{row:?}");
        }
    }

    #[test]
    fn pasta_nova_nao_repete_nome() {
        for t in BOTH {
            let first = new_folder(t, &[]);
            assert_eq!(first, t.new_folder_name);
            let second = new_folder(t, &all(&["", &first]));
            assert_eq!(second, format!("{first} 2"));
            assert_eq!(new_folder(t, &all(&[&second])), first);
        }
    }
}
