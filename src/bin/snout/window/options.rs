//! A tela de opções.
//!
//! Não há um botão de confirmar: cada mudança já vale, e a janela de busca atrás mostra o efeito na hora.

use super::form::{Form, Letter, Screen, TOP, list_tall};
use super::menu::Command;
use super::{App, is_down, send};
use crate::picker::Purpose;
use crate::{excluded, network};
use snout::design::*;
use snout::fold::to_utf16;
use snout::hotkey::{self, Flaw, HotKey};
use snout::paint;
use snout::panel::explain;
use snout::pipe::wide;
use snout::setup::SETTINGS;
use snout::text::{Text, plain, text};
use std::cell::RefCell;
use std::io;
use std::path::Path;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{BeginPaint, EndPaint, PAINTSTRUCT};
use windows_sys::Win32::UI::Controls::{
    CDRF_DODEFAULT, CDRF_SKIPDEFAULT, DRAWITEMSTRUCT, NM_CUSTOMDRAW, NMCUSTOMDRAW, NMHDR,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::w;

/// Medidas em pixels de uma tela a 100%. Cada parte começa onde a de cima acaba: um título, uma explicação, o controle e o que aconteceu com ele.
const WIDTH: i32 = OPTIONS_WIDE;
const ROOM: i32 = WIDTH - EDGE * 2;
const KEY_TOP: i32 = TOP;
const FIELD_TOP: i32 = KEY_TOP + TITLE + LINE + TIGHT;
const KEY_NEWS: i32 = FIELD_TOP + BUTTON + TIGHT;
/// As duas partes com uma lista de pastas são iguais por dentro.
const OUT_TOP: i32 = KEY_NEWS + LINE + LARGE;
const NETWORK_TOP: i32 = OUT_TOP + LISTS_NEWS + LINE + LARGE;
const LIST_TOP: i32 = TITLE + LINE + TIGHT;
const LIST_TALL: i32 = list_tall(3);
const LISTS_NEWS: i32 = LIST_TOP + LIST_TALL + TIGHT;
const RULE_TOP: i32 = NETWORK_TOP + LISTS_NEWS + LINE;
const BOXES_TOP: i32 = RULE_TOP + SMALL;
const HEIGHT: i32 = BOXES_TOP + ROW * BOXES.len() as i32 + EDGE;

/// Os botões ao lado de uma lista não passam dela, e o de fechar, ao lado das caixas de marcar, não chega na linha acima delas. A tela inteira cabe num monitor de 1080 linhas a 150%, com a barra de tarefas e o título.
const _: () = {
    assert!(BUTTON * 2 + SMALL <= LIST_TALL);
    assert!(HEIGHT - EDGE - BUTTON >= BOXES_TOP);
    assert!(HEIGHT * 3 / 2 <= 1080 - 120);
};
/// O que cada caixa de marcar liga e desliga, que é o mesmo que a linha do menu faz.
const BOXES: [Command; 3] = [Command::KeepHistory, Command::FilterBar, Command::OnTop];

/// Número de cada controle nos avisos do Windows.
const KEY: usize = 1;
const FORGET: usize = 2;
const CLOSE: usize = 3;
/// A lista, o botão de pôr e o de tirar, primeiro da parte de cima.
const LISTS: [[usize; 3]; 2] = [[4, 5, 6], [7, 8, 9]];
const FIRST_BOX: usize = 10;

/// Cada lista de pastas, na ordem em que aparecem.
#[derive(Clone, Copy, PartialEq)]
enum Which {
    Out,
    Network,
}

impl Which {
    const ALL: [Self; 2] = [Self::Out, Self::Network];

    fn title(self, t: &Text) -> &'static str {
        match self {
            Self::Out => t.without_title,
            Self::Network => t.network_title,
        }
    }

    fn note(self, t: &Text) -> &'static str {
        match self {
            Self::Out => t.without_note,
            Self::Network => t.network_note,
        }
    }

    fn none(self, t: &Text) -> &'static str {
        match self {
            Self::Out => t.without_none,
            Self::Network => t.network_none,
        }
    }

    fn load(self) -> io::Result<Vec<String>> {
        match self {
            Self::Out => excluded::load(SETTINGS),
            Self::Network => network::load(SETTINGS),
        }
    }

    fn remove(self, folder: &str) -> io::Result<()> {
        match self {
            Self::Out => excluded::remove(SETTINGS, folder),
            Self::Network => network::remove(SETTINGS, folder),
        }
    }

    /// Põe a pasta na lista. Devolve a posição dela, se estiver lá, e o que dizer.
    fn put(self, folder: &Path, t: &Text) -> io::Result<(Option<usize>, String, bool)> {
        let full = |most: usize| t.without_full.replace('*', &most.to_string());
        let (at, line, is_trouble) = match self {
            Self::Out => match excluded::leave_out(SETTINGS, folder)? {
                excluded::Added::New(at) => (Some(at), String::new(), false),
                excluded::Added::Old(at) => (Some(at), t.without_old.to_owned(), false),
                excluded::Added::Full => (None, full(excluded::MOST), true),
                excluded::Added::Far => (None, t.without_far.to_owned(), true),
            },
            Self::Network => match network::include(SETTINGS, folder)? {
                network::Added::New(at) => (Some(at), t.network_new.to_owned(), false),
                network::Added::Old(at) => (Some(at), t.network_old.to_owned(), false),
                network::Added::Full => (None, full(network::MOST), true),
                network::Added::Near => (None, t.network_near.to_owned(), true),
            },
        };
        Ok((at, line, is_trouble))
    }
}

/// Uma lista de pastas e o que há em volta dela.
struct Folders {
    which: Which,
    top: i32,
    title: HWND,
    note: HWND,
    list: HWND,
    add: HWND,
    take: HWND,
    /// O que aconteceu com a última mudança.
    news: HWND,
    all: RefCell<Vec<String>>,
}

impl Folders {
    // A ordem de criação é a do Tab, e o leitor de tela dá à lista o nome do rótulo que vem antes dela.
    fn new(form: &Form, which: Which, t: &Text) -> Self {
        let [list, add, take] = LISTS[which as usize];
        let (note, title) = (form.line(which.note(t)), form.title(which.title(t)));
        Self {
            which,
            top: [OUT_TOP, NETWORK_TOP][which as usize],
            title,
            note,
            list: form.list(list),
            add: form.button(t.add, add),
            take: form.button(t.take, take),
            news: form.line(""),
            all: RefCell::default(),
        }
    }

    fn picked(&self) -> Option<usize> {
        let at = send(self.list, LB_GETCURSEL, 0, 0);
        usize::try_from(at)
            .ok()
            .filter(|at| *at < self.all.borrow().len())
    }

    /// O contorno da lista, que também guarda o lugar dela quando está vazia.
    fn area(&self, form: &Form) -> RECT {
        let s = |n| form.scale(n);
        RECT {
            left: s(EDGE),
            top: s(self.top + LIST_TOP),
            right: s(WIDTH - EDGE - BUTTON_WIDTH - SMALL),
            bottom: s(self.top + LIST_TOP + LIST_TALL),
        }
    }
}
struct Options<'a> {
    app: &'a App,
    form: Form,
    key_title: HWND,
    key_note: HWND,
    /// O campo que recebe a combinação e o botão que a tira.
    key: HWND,
    forget: HWND,
    /// O que aconteceu com a combinação.
    key_news: HWND,
    folders: [Folders; 2],
    boxes: [HWND; BOXES.len()],
    close: HWND,
}
/// Por que a combinação não serve, para mostrar abaixo do campo.
fn reason(t: &Text, flaw: &Flaw, name: &str) -> String {
    match flaw {
        Flaw::Key => t.key_wrong.to_owned(),
        Flaw::Few => t.key_few.replace('*', name),
        Flaw::Types(typed) => t.key_types.replace('*', name).replace('#', typed),
        Flaw::Taken => t.key_taken.replace('*', name),
    }
}

/// As teclas de apoio que estão apertadas, enquanto falta a principal.
fn held(ctrl: bool, alt: bool, shift: bool) -> String {
    let marks = [(ctrl, "Ctrl + "), (alt, "Alt + "), (shift, "Shift + ")];
    let marks = marks.iter().filter(|m| m.0).map(|m| m.1);
    marks.chain(["…"]).collect()
}

impl App {
    /// Abre a tela e só volta quando ela fecha.
    pub fn options(&self) {
        if self.shelf.is_some() {
            // As pastas que ela muda são as do computador, e esta janela só tem uma lista.
            return super::warn_if(true);
        }
        super::warn_if(Options::show(self).is_err());
    }

    /// Relê as pastas que ficam de fora e, se mudaram, refaz a busca.
    fn leave_out(&self, folders: &[String]) {
        if *self.without.borrow() != folders {
            self.without.replace(folders.to_vec());
            self.search();
        }
    }

    /// Passa a acompanhar estas pastas de rede. As que saíram somem da busca na mesma rodada.
    fn share(&self, folders: &[String]) {
        if self.rounds.change(folders) {
            self.watch_network(false);
            self.rounds.start(false);
        }
    }
}

impl<'a> Options<'a> {
    fn show(app: &'a App) -> io::Result<()> {
        let t = text();
        let form = Form::new::<Options>(
            w!("snout_options"),
            t.options_title,
            app.window,
            [WIDTH, HEIGHT],
        )?;
        let (key_title, key_note) = (form.title(t.key_title), form.line(t.key_note));
        let (key, forget) = (form.button("", KEY), form.button(t.take, FORGET));
        let options = Options {
            app,
            key_title,
            key_note,
            key,
            forget,
            key_news: form.line(""),
            folders: Which::ALL.map(|which| Folders::new(&form, which, t)),
            boxes: std::array::from_fn(|at| {
                let style = BS_AUTOCHECKBOX as u32 | WS_TABSTOP;
                let label = plain(super::menu::label(t, BOXES[at]));
                form.child(w!("BUTTON"), &label, style, FIRST_BOX + at)
            }),
            close: form.main_button(t.close, CLOSE),
            form,
        };
        Form::prepare(&options);
        options.show_key();
        for folders in &options.folders {
            options.show_folders(folders, None);
        }
        for (at, command) in BOXES.into_iter().enumerate() {
            options.show_box(at, command);
        }
        Form::run(&options, key);
        Ok(())
    }
    /// Uma tecla com o campo da combinação em foco. As que servem para andar pela tela continuam servindo.
    fn catch(&self, message: u32, key: VIRTUAL_KEY, l: LPARAM) -> bool {
        let (ctrl, alt, shift) = (is_down(VK_CONTROL), is_down(VK_MENU), is_down(VK_SHIFT));
        match message {
            WM_KEYDOWN | WM_SYSKEYDOWN => {}
            WM_KEYUP | WM_SYSKEYUP => {
                self.write_key();
                // Soltar o Alt sozinho abriria o menu da janela.
                return message == WM_SYSKEYUP || key == VK_MENU;
            }
            _ => return false,
        }
        let is_plain = !ctrl && !alt;
        match key {
            VK_TAB | VK_ESCAPE | VK_RETURN if is_plain => return false,
            VK_F4 if alt && !ctrl && !shift => return false,
            VK_BACK | VK_DELETE if is_plain => self.change_key(None),
            VK_CONTROL | VK_MENU | VK_SHIFT => {
                // SAFETY: o campo é nosso e o texto termina em zero.
                unsafe { SetWindowTextW(self.key, wide(&held(ctrl, alt, shift)).as_ptr()) };
            }
            // A tecla continua apertada, e isto é só a repetição dela.
            _ if l >> 30 & 1 == 1 => {}
            _ => self.try_key(HotKey {
                ctrl,
                alt,
                shift,
                key,
            }),
        }
        true
    }

    fn try_key(&self, chosen: HotKey) {
        if hotkey::load(SETTINGS) == Some(chosen) && hotkey::is_waiting() {
            return self.show_key();
        }
        match chosen.check() {
            Ok(()) => self.change_key(Some(chosen)),
            Err(flaw) => {
                let name = chosen.name(text().space_bar);
                self.tell_key(&reason(text(), &flaw, &name), true);
            }
        }
    }

    fn change_key(&self, chosen: Option<HotKey>) {
        match hotkey::change(chosen) {
            Ok(()) => self.show_key(),
            Err(error) => self.tell_key(&explain(&error), true),
        }
    }

    /// Escreve no campo a combinação que está valendo.
    fn write_key(&self) {
        let now = hotkey::load(SETTINGS);
        let line = now.map_or(text().key_none.to_owned(), |key| key.name(text().space_bar));
        // SAFETY: os controles são nossos e o texto termina em zero.
        unsafe {
            // Nesta ordem, porque a cor do campo depende de o botão estar aceso.
            EnableWindow(self.forget, now.is_some() as i32);
            SetWindowTextW(self.key, wide(&line).as_ptr());
        }
    }

    fn show_key(&self) {
        self.write_key();
        let Some(now) = hotkey::load(SETTINGS) else {
            return self.tell_key(text().key_hint, false);
        };
        let name = now.name(text().space_bar);
        if hotkey::is_waiting() {
            self.tell_key(&text().key_ready.replace('*', &name), false);
        } else {
            self.tell_key(&reason(text(), &Flaw::Taken, &name), true);
        }
    }

    fn tell_key(&self, line: &str, is_trouble: bool) {
        self.form.tell(self.key_news, line, is_trouble);
    }

    /// Mostra as pastas guardadas, com esta escolhida.
    fn show_folders(&self, folders: &Folders, chosen: Option<usize>) {
        let (all, trouble) = match folders.which.load() {
            Ok(all) => (all, String::new()),
            Err(error) => (Vec::new(), explain(&error)),
        };
        self.form.tell(folders.news, &trouble, !trouble.is_empty());
        let list = folders.list;
        send(list, LB_RESETCONTENT, 0, 0);
        for folder in &all {
            send(list, LB_ADDSTRING, 0, wide(folder).as_ptr() as isize);
        }
        if let Some(at) = chosen.filter(|_| !all.is_empty()) {
            send(list, LB_SETCURSEL, at.min(all.len() - 1), 0);
        }
        let how = if all.is_empty() { SW_HIDE } else { SW_SHOWNA };
        // SAFETY: a lista é nossa.
        unsafe { ShowWindow(list, how) };
        match folders.which {
            Which::Out => self.app.leave_out(&all),
            // Uma lista que não deu para ler não quer dizer que as pastas saíram.
            Which::Network if trouble.is_empty() => self.app.share(&all),
            Which::Network => {}
        }
        folders.all.replace(all);
        self.folder_picked(folders);
        super::repaint(self.form.window);
    }

    fn folder_picked(&self, folders: &Folders) {
        let is_any = folders.picked().is_some();
        self.form.enable(folders.take, is_any, folders.add);
    }

    fn add(&self, folders: &Folders) {
        let owner = self.form.window;
        let picked = match self.app.ask_folder(owner, Purpose::Folder, 0, &[]) {
            Ok(Some(picked)) => picked,
            Ok(None) => return,
            Err(error) => return self.form.tell(folders.news, &explain(&error), true),
        };
        let (line, is_trouble) = match folders.which.put(&picked, text()) {
            Ok((at, line, is_trouble)) => {
                if at.is_some() {
                    self.show_folders(folders, at);
                }
                (line, is_trouble)
            }
            Err(error) => (explain(&error), true),
        };
        self.form.tell(folders.news, &line, is_trouble);
    }

    fn take(&self, folders: &Folders) {
        let Some(at) = folders.picked() else {
            return;
        };
        let folder = folders.all.borrow()[at].clone();
        match folders.which.remove(&folder) {
            Ok(()) => self.show_folders(folders, Some(at)),
            Err(error) => self.form.tell(folders.news, &explain(&error), true),
        }
    }
    fn show_box(&self, at: usize, command: Command) {
        let is_on = self.app.state(command).1;
        send(self.boxes[at], BM_SETCHECK, is_on as usize, 0);
    }

    fn clicked(&self, id: usize) {
        match id {
            // SAFETY: o campo é nosso.
            KEY => unsafe { _ = SetFocus(self.key) },
            FORGET => {
                // SAFETY: o campo é nosso, e o botão vai ficar apagado.
                unsafe { SetFocus(self.key) };
                self.change_key(None);
            }
            CLOSE => self.form.close(),
            _ if id < FIRST_BOX => {
                for folders in &self.folders {
                    let [_, add, take] = LISTS[folders.which as usize];
                    if id == add {
                        self.add(folders);
                    } else if id == take {
                        self.take(folders);
                    }
                }
            }
            _ => {
                let at = id - FIRST_BOX;
                if let Some(command) = BOXES.get(at) {
                    self.app.run(*command);
                    self.show_box(at, *command);
                }
            }
        }
    }

    fn paint(&self) {
        let (p, s) = (self.form.palette.get(), |n| self.form.scale(n));
        let mut job = PAINTSTRUCT::default();
        // SAFETY: a folha vale entre as duas chamadas.
        unsafe {
            let dc = BeginPaint(self.form.window, &mut job);
            paint::fill(dc, &job.rcPaint, p.back);
            for folders in &self.folders {
                let none = to_utf16(folders.which.none(text()).as_bytes());
                let empty = folders.all.borrow().is_empty().then_some(&none[..]);
                self.form
                    .draw_list_frame(dc, &folders.area(&self.form), empty);
            }
            let rule = RECT {
                left: s(EDGE),
                top: s(RULE_TOP),
                right: s(WIDTH - EDGE),
                bottom: s(RULE_TOP) + 1,
            };
            paint::fill(dc, &rule, p.line);
            EndPaint(self.form.window, &job);
        }
    }
    /// O campo da combinação, com a mesma cara de um campo de texto. Por dentro é um botão, que recebe o teclado sem deixar escrever.
    fn draw_key(&self, draw: &NMCUSTOMDRAW) -> LRESULT {
        if !paint::is_time(draw) {
            return CDRF_DODEFAULT as LRESULT;
        }
        let p = self.form.palette.get();
        let (dc, mut area) = (draw.hdc, draw.rc);
        // SAFETY: as chamadas só consultam. O botão ao lado só fica aceso com uma combinação valendo.
        let (has_focus, is_set) =
            unsafe { (GetFocus() == self.key, IsWindowEnabled(self.forget) != 0) };
        self.form
            .brush()
            .field(dc, &area, has_focus, paint::is_hot(draw));
        area.left += self.form.scale(MARGIN);
        area.right -= self.form.scale(MARGIN);
        let color = if is_set { p.text } else { p.muted };
        self.form
            .write(dc, &area, &paint::label(self.key), Letter::Normal, color);
        CDRF_SKIPDEFAULT as LRESULT
    }
    fn draw_folder(&self, item: &DRAWITEMSTRUCT) {
        let p = self.form.palette.get();
        let mut lists = self.folders.iter();
        let Some(folders) = lists.find(|folders| folders.list == item.hwndItem) else {
            return;
        };
        if let Some(folder) = folders.all.borrow().get(item.itemID as usize) {
            let (area, is_chosen) = self.form.draw_row(item);
            let color = if is_chosen { p.on_chosen } else { p.text };
            let units = to_utf16(folder.as_bytes());
            self.form
                .write(item.hDC, &area, &units, Letter::Normal, color);
        }
    }

    fn draw_box(&self, draw: &NMCUSTOMDRAW) -> LRESULT {
        if !paint::is_time(draw) {
            return CDRF_DODEFAULT as LRESULT;
        }
        let (form, brush) = (&self.form, self.form.brush());
        let (dc, mut area, window) = (draw.hdc, draw.rc, draw.hdr.hwndFrom);
        let label = paint::label(window);
        let wide = form.with_letter(dc, Letter::Normal, || paint::width(dc, &label));
        paint::fill(dc, &area, brush.palette.back);
        // SAFETY: a chamada só consulta.
        let has_focus = unsafe { GetFocus() } == window && paint::shows_focus(form.window);
        let around = RECT {
            right: area.left + form.scale(TIGHT + BOX + SMALL) + wide + form.scale(SMALL),
            ..area
        };
        brush.body(dc, &around, brush.palette.back, has_focus, false);
        let side = form.scale(BOX);
        let (left, top) = (
            area.left + form.scale(TIGHT),
            area.top + (area.bottom - area.top - side) / 2,
        );
        let square = RECT {
            left,
            top,
            right: left + side,
            bottom: top + side,
        };
        let is_on = send(window, BM_GETCHECK, 0, 0) != 0;
        form.with_letter(dc, Letter::Symbol, || {
            brush.check(dc, &square, is_on, paint::is_hot(draw));
        });
        area.left = square.right + form.scale(SMALL);
        form.write(dc, &area, &label, Letter::Normal, brush.palette.text);
        CDRF_SKIPDEFAULT as LRESULT
    }
}
impl Screen for Options<'_> {
    fn form(&self) -> &Form {
        &self.form
    }

    fn arrange(&self) {
        let s = |n| self.form.scale(n);
        let place = |window, left, top, wide, tall| {
            // SAFETY: o controle é nosso.
            unsafe { MoveWindow(window, left, top, wide, tall, 0) };
        };
        let side = s(WIDTH - EDGE - BUTTON_WIDTH);
        let button = |window, top| place(window, side, top, s(BUTTON_WIDTH), s(BUTTON));
        let line = |window, top, tall| place(window, s(EDGE), s(top), s(ROOM), s(tall));
        line(self.key_title, KEY_TOP, TITLE);
        line(self.key_note, KEY_TOP + TITLE, LINE);
        line(self.key_news, KEY_NEWS, LINE);
        let wide = side - s(EDGE + SMALL);
        place(self.key, s(EDGE), s(FIELD_TOP), wide, s(BUTTON));
        button(self.forget, s(FIELD_TOP));
        for folders in &self.folders {
            let top = folders.top;
            line(folders.title, top, TITLE);
            line(folders.note, top + TITLE, LINE);
            line(folders.news, top + LISTS_NEWS, LINE);
            self.form
                .place_list(folders.list, &folders.area(&self.form));
            button(folders.add, s(top + LIST_TOP));
            button(folders.take, s(top + LIST_TOP + BUTTON + SMALL));
        }
        for (at, window) in self.boxes.into_iter().enumerate() {
            // Um pouco para fora, porque o contorno do foco passa em volta da caixa, e é a caixa que se alinha com o resto.
            let (left, top) = (s(EDGE - TIGHT), s(BOXES_TOP + ROW * at as i32));
            place(window, left, top, wide, s(ROW));
        }
        button(self.close, s(HEIGHT - EDGE - BUTTON));
    }
    fn key(&self, message: &MSG) -> bool {
        let key = message.wParam as VIRTUAL_KEY;
        if message.hwnd == self.key && self.catch(message.message, key, message.lParam) {
            return true;
        }
        let is_take = message.message == WM_KEYDOWN && key == VK_DELETE;
        let mut lists = self.folders.iter();
        let list = lists.find(|folders| is_take && folders.list == message.hwnd);
        if let Some(folders) = list {
            self.take(folders);
        }
        list.is_some()
    }

    fn handle(&self, message: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        match message {
            // O seletor já apaga esta janela quando aparece, mas até lá passa um instante.
            WM_COMMAND | WM_CLOSE if self.app.is_asking() => {}
            WM_COMMAND => match (w & 0xFFFF, (w >> 16) as u32) {
                (id, code) if LISTS.iter().any(|list| list[0] == id) => {
                    if code != LBN_SELCHANGE {
                        return None;
                    }
                    for folders in self.folders.iter().filter(|f| f.list == l as HWND) {
                        self.folder_picked(folders);
                    }
                }
                (id, BN_CLICKED) => self.clicked(id),
                _ => return None,
            },

            WM_PAINT => self.paint(),
            WM_DRAWITEM => {
                // SAFETY: nesta mensagem `l` aponta para a descrição do que desenhar, que aqui é sempre uma linha da lista.
                self.draw_folder(unsafe { &*(l as *const DRAWITEMSTRUCT) });
                return Some(1);
            }
            WM_NOTIFY => {
                // SAFETY: todo aviso começa por um NMHDR, e o código dele diz qual é a estrutura inteira.
                unsafe {
                    let header = &*(l as *const NMHDR);
                    if header.code != NM_CUSTOMDRAW {
                        return None;
                    }
                    let draw = &*(l as *const NMCUSTOMDRAW);
                    return if header.hwndFrom == self.key {
                        Some(self.draw_key(draw))
                    } else if self.boxes.contains(&header.hwndFrom) {
                        Some(self.draw_box(draw))
                    } else {
                        None
                    };
                }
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
    use snout::text::BOTH;

    const LONGEST: HotKey = HotKey {
        ctrl: true,
        alt: true,
        shift: true,
        key: VK_SPACE,
    };

    /// Uma linha que não coubesse seria cortada sem ninguém perceber.
    #[test]
    fn textos_cabem_na_tela() {
        let ruler = Ruler::new();
        let fits = |line: &str, room| ruler.fits(line, Letter::Normal, room);
        for t in BOTH {
            let name = LONGEST.name(t.space_bar);
            for title in [t.key_title, t.without_title, t.network_title] {
                ruler.fits(title, Letter::Strong, ROOM);
            }
            let lines = [
                t.key_note,
                t.key_hint,
                t.without_note,
                t.without_old,
                t.without_far,
                t.network_note,
                t.network_new,
                t.network_old,
                t.network_near,
            ];
            for line in lines {
                fits(line, ROOM);
            }
            for line in [t.without_none, t.network_none] {
                fits(line, ROOM - BUTTON_WIDTH - SMALL - MARGIN * 2);
            }
            fits(&t.without_full.replace('*', "30"), ROOM);
            fits(&t.key_ready.replace('*', &name), ROOM);
            for flaw in [Flaw::Key, Flaw::Few, Flaw::Types("ß".into()), Flaw::Taken] {
                fits(&reason(t, &flaw, &name), ROOM);
            }
            for label in [t.add, t.take, t.close] {
                fits(label, BUTTON_WIDTH - LARGE);
            }
            for command in BOXES {
                let label = plain(super::super::menu::label(t, command));
                fits(&label, ROOM - BUTTON_WIDTH - SMALL * 3 - TIGHT - BOX);
            }
        }
    }
    #[test]
    fn motivo_diz_a_combinacao_e_nao_deixa_marcas() {
        for t in BOTH {
            for flaw in [Flaw::Key, Flaw::Few, Flaw::Types("₢".into()), Flaw::Taken] {
                let line = reason(t, &flaw, "Ctrl + C");
                assert!(!line.contains(['*', '#']), "{line}");
                assert_eq!(line.contains("Ctrl + C"), flaw != Flaw::Key, "{line}");
            }
            assert!(reason(t, &Flaw::Types("₢".into()), "x").contains('₢'));
        }
        assert_eq!(held(true, true, false), "Ctrl + Alt + …");
        assert_eq!(held(false, false, false), "…");
    }
}
