//! A tela que dá a cada comando a tecla que a pessoa quiser.
//!
//! Como nas outras, cada mudança já vale. Os comandos são os dos menus, com o caminho de cada um ao lado, porque é por ele que se reconhece um "Nome" ou um "Tudo".

use super::field::flatten;
use super::form::{Form, Letter, Screen, TOP, list_tall};
use super::keys::{Keys, Refusal, check};
use super::menu::{self, Command};
use super::press::{self, Press};
use super::{App, repaint, send};
use snout::design::*;
use snout::fold::{folded, to_utf16};
use snout::hotkey::HotKey;
use snout::paint;
use snout::panel::{Choice, Page, Panel, explain};
use snout::pipe::wide;
use snout::prefs;
use snout::setup::SETTINGS;
use snout::text::{Text, text};
use std::cell::{Cell, RefCell};
use std::io;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows_sys::Win32::UI::Controls::{
    DRAWITEMSTRUCT, EM_SETLIMITTEXT, EM_SETSEL, NM_CUSTOMDRAW, NMCUSTOMDRAW, NMHDR,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::w;

/// Medidas em pixels de uma tela a 100%. Cada parte começa onde a de cima acaba.
const WIDTH: i32 = SHORTCUTS_WIDE;
const ROOM: i32 = WIDTH - EDGE * 2;
const FIND_TOP: i32 = TOP + TITLE;
const LIST_TOP: i32 = FIND_TOP + BUTTON + SMALL;
const LIST_TALL: i32 = list_tall(9);
const NAME_TOP: i32 = LIST_TOP + LIST_TALL + LARGE;
const KEY_TOP: i32 = NAME_TOP + TITLE;
const KEY_WIDTH: i32 = ROOM - (BUTTON_WIDTH + SMALL) * 2;
const NEWS_TOP: i32 = KEY_TOP + BUTTON + TIGHT;
const FOOT: i32 = NEWS_TOP + LINE + LARGE;
const HEIGHT: i32 = FOOT + BUTTON + EDGE;
/// O botão que mexe em todos tem um texto mais comprido.
const ALL_WIDTH: i32 = BUTTON_WIDTH + LARGE * 2;

/// Cabe num monitor de 1080 linhas a 150%, com a barra de tarefas e o título.
const _: () = assert!(HEIGHT * 3 / 2 <= 1080 - 120);

/// Ninguém procura um comando por um texto maior que isto.
const LONGEST: usize = 60;

/// Número de cada controle nos avisos do Windows.
const FIND: usize = 1;
const LIST: usize = 2;
const KEY: usize = 3;
const TAKE: usize = 4;
const RESTORE: usize = 5;
const RESTORE_ALL: usize = 6;
const CLOSE: usize = 7;

/// Os lugares de `all` que têm todas as palavras de `typed`: primeiro os que as têm no nome, depois os que precisam do caminho.
fn matching(all: &[menu::Place], typed: &str) -> Vec<usize> {
    let typed = folded(typed.as_bytes());
    let words = typed.split(|b| *b == b' ').filter(|word| !word.is_empty());
    let words: Vec<_> = words.collect();
    let has_all = |line: &str| {
        let line = folded(line.as_bytes());
        let mut words = words.iter();
        words.all(|word| memchr::memmem::find(&line, word).is_some())
    };
    let (mut found, mut rest) = (Vec::new(), Vec::new());
    for (at, place) in all.iter().enumerate() {
        if has_all(&place.name) {
            found.push(at);
        } else if has_all(&format!("{} {}", place.name, place.path)) {
            rest.push(at);
        }
    }
    found.append(&mut rest);
    found
}

/// Por que a tecla não serve, para mostrar abaixo do campo.
fn reason(t: &Text, refusal: &Refusal, name: &str) -> String {
    match refusal {
        Refusal::Plain => t.shortcuts_plain.replace('*', name),
        Refusal::Fixed => t.shortcuts_fixed.replace('*', name),
        Refusal::Types(typed) => t.key_types.replace('*', name).replace('#', typed),
    }
}

/// O que se diz de um comando enquanto a pessoa não mexe nele: o de fábrica, se ela já o trocou, ou as outras teclas que ele tem.
fn note(t: &Text, keys: &Keys, command: Command) -> String {
    let names = |all: Vec<HotKey>| {
        let mut names: Vec<String> = Vec::new();
        for key in all {
            let name = key.name(t.space_bar);
            // O + do teclado comum e o do numérico têm o mesmo nome.
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names
    };
    if keys.is_changed(command) {
        let factory = names(Keys::default().of(command));
        return match factory.first() {
            Some(first) => t.shortcuts_factory.replace('*', first),
            None => t.shortcuts_factory_none.to_owned(),
        };
    }
    match names(keys.of(command)).get(1..) {
        Some(others) if !others.is_empty() => t.shortcuts_also.replace('*', &others.join(", ")),
        _ => t.shortcuts_hint.to_owned(),
    }
}

struct Board<'a> {
    app: &'a App,
    form: Form,
    find_title: HWND,
    find: HWND,
    list: HWND,
    name: HWND,
    key: HWND,
    take: HWND,
    restore: HWND,
    /// O que aconteceu com a última mudança ou, sem nenhuma, o que se sabe do comando.
    news: HWND,
    restore_all: HWND,
    close: HWND,
    all: Vec<menu::Place>,
    /// Os que a procura deixou à mostra.
    shown: RefCell<Vec<usize>>,
    /// Uma tecla que já é de outro comando só passa para este se a pessoa a apertar de novo.
    asked: Cell<Option<HotKey>>,
}

impl App {
    /// Abre a tela por cima de `owner` e só volta quando ela fecha.
    pub fn shortcuts(&self, owner: HWND) {
        super::warn_if(Board::show(self, owner).is_err());
    }
}

impl<'a> Board<'a> {
    fn show(app: &'a App, owner: HWND) -> io::Result<()> {
        let t = text();
        let (class, size) = (w!("snout_shortcuts"), [WIDTH, HEIGHT]);
        let form = Form::new::<Board>(class, t.shortcuts_title, owner, size)?;
        // A ordem de criação é a do Tab, e o leitor de tela dá ao campo e à lista o nome do rótulo que vem antes deles.
        let board = Board {
            app,
            find_title: form.title(t.shortcuts_find),
            find: form.child(w!("EDIT"), "", ES_AUTOHSCROLL as u32 | WS_TABSTOP, FIND),
            list: form.list(LIST),
            name: form.title(""),
            key: form.button("", KEY),
            take: form.button(t.take, TAKE),
            restore: form.button(t.restore, RESTORE),
            news: form.line(""),
            restore_all: form.button(t.restore_all, RESTORE_ALL),
            close: form.main_button(t.close, CLOSE),
            all: menu::places(t),
            shown: RefCell::default(),
            asked: Cell::new(None),
            form,
        };
        send(board.find, EM_SETLIMITTEXT, LONGEST, 0);
        app.give_menu(board.find);
        Form::prepare(&board);
        board.fill();
        Form::run(&board, board.find);
        Ok(())
    }

    fn chosen(&self) -> Option<&menu::Place> {
        let at = usize::try_from(send(self.list, LB_GETCURSEL, 0, 0)).ok()?;
        self.all.get(*self.shown.borrow().get(at)?)
    }

    /// Mostra os comandos que a procura achou, no mesmo de antes se ele ainda estiver entre eles.
    fn fill(&self) {
        let old = self.chosen().map(|place| place.command);
        let typed = String::from_utf16_lossy(&paint::label(self.find));
        self.shown.replace(matching(&self.all, &typed));
        let many = self.shown.borrow().len();
        let how = if many == 0 { SW_HIDE } else { SW_SHOWNA };
        self.write_rows();
        // SAFETY: a lista é nossa.
        unsafe { ShowWindow(self.list, how) };
        let same = self.shown.borrow().iter().position(|at| {
            let command = self.all[*at].command;
            Some(command) == old
        });
        send(self.list, LB_SETCURSEL, same.unwrap_or(0), 0);
        self.picked();
        repaint(self.form.window);
    }

    /// Os textos das linhas, que são o que um leitor de tela diz. Trocá-los é tirar e pôr, e sem parar o desenho elas piscariam.
    fn write_rows(&self) {
        let keys = self.app.keys.borrow();
        let at = send(self.list, LB_GETCURSEL, 0, 0);
        let top = send(self.list, LB_GETTOPINDEX, 0, 0);
        send(self.list, WM_SETREDRAW, 0, 0);
        send(self.list, LB_RESETCONTENT, 0, 0);
        for place in self.shown.borrow().iter().map(|at| &self.all[*at]) {
            let mut line = format!("{}, {}", place.name, place.path);
            if let Some(key) = keys.first(place.command) {
                line = format!("{line}, {}", key.name(text().space_bar));
            }
            send(self.list, LB_ADDSTRING, 0, wide(&line).as_ptr() as isize);
        }
        send(self.list, LB_SETCURSEL, at as usize, 0);
        send(self.list, LB_SETTOPINDEX, top as usize, 0);
        send(self.list, WM_SETREDRAW, 1, 0);
        repaint(self.list);
    }

    /// Outro comando foi escolhido: acerta o que está embaixo da lista.
    fn picked(&self) {
        self.asked.set(None);
        let chosen = self.chosen();
        let keys = self.app.keys.borrow();
        let name = chosen.map_or("", |place| &place.name);
        self.form.tell(self.name, name, false);
        let command = chosen.map(|place| place.command);
        let enable = |control, can| self.form.enable(control, can, self.find);
        enable(self.key, command.is_some());
        let is_changed = |command| keys.is_changed(command);
        enable(self.restore, command.is_some_and(is_changed));
        enable(self.restore_all, keys.has_changed());
        let note = command.map(|command| note(text(), &keys, command));
        drop(keys);
        self.write_key();
        self.form
            .tell(self.news, note.as_deref().unwrap_or(""), false);
    }

    /// Escreve no campo a tecla que está valendo.
    fn write_key(&self) {
        let keys = self.app.keys.borrow();
        let now = self.chosen().and_then(|place| keys.first(place.command));
        let line = match (now, self.chosen()) {
            (Some(key), _) => key.name(text().space_bar),
            (None, Some(_)) => text().shortcuts_unset.to_owned(),
            (None, None) => String::new(),
        };
        // Nesta ordem, porque a cor do campo depende de o botão estar aceso.
        self.form.enable(self.take, now.is_some(), self.key);
        // SAFETY: o controle é nosso e o texto termina em zero.
        unsafe { SetWindowTextW(self.key, wide(&line).as_ptr()) };
    }

    fn tell(&self, line: &str, is_trouble: bool) {
        self.form.tell(self.news, line, is_trouble);
    }

    /// Uma tecla com o campo em foco. Devolve se ela já foi atendida.
    fn catch(&self, message: &MSG) -> bool {
        match press::read(
            message.message,
            message.wParam as VIRTUAL_KEY,
            message.lParam,
        ) {
            Press::Pass => return false,
            Press::Again => {}
            Press::Released { is_ours } => {
                self.write_key();
                return is_ours;
            }
            Press::Clear => self.take(),
            Press::Held(line) => {
                // SAFETY: o campo é nosso e o texto termina em zero.
                unsafe { SetWindowTextW(self.key, wide(&line).as_ptr()) };
            }
            Press::Key(key) => self.try_key(key),
        }
        true
    }

    fn try_key(&self, key: HotKey) {
        let (t, name) = (text(), key.name(text().space_bar));
        let Some(this) = self.chosen().map(|place| place.command) else {
            return;
        };
        let asked = self.asked.take();
        if let Err(refusal) = check(key, t) {
            return self.tell(&reason(t, &refusal, &name), true);
        }
        let owner = self.app.keys.borrow().command_of(key);
        let owner = owner.filter(|owner| *owner != this);
        if let Some(owner) = owner.filter(|_| asked != Some(key)) {
            self.asked.set(Some(key));
            let line = t.shortcuts_used.replace('*', &name);
            return self.tell(&line.replace('#', &self.name_of(owner)), true);
        }
        self.change(|keys| {
            keys.give(this, key);
            owner.into_iter().collect()
        });
    }

    fn take(&self) {
        if let Some(this) = self.chosen().map(|place| place.command) {
            self.change(|keys| {
                keys.set(this, Vec::new());
                Vec::new()
            });
        }
    }

    fn restore(&self) {
        if let Some(this) = self.chosen().map(|place| place.command) {
            self.change(|keys| keys.restore(this));
        }
    }

    fn restore_all(&self) {
        let t = text();
        let page = Page {
            title: t.restore_ask,
            body: t.restore_body,
            primary: t.restore,
            secondary: t.cancel,
        };
        let panel = Panel::open_over(self.form.window);
        if panel.is_ok_and(|panel| panel.ask(&page) == Choice::Primary) {
            self.change(|keys| {
                *keys = Keys::default();
                Vec::new()
            });
        }
    }

    fn name_of(&self, command: Command) -> String {
        let mut all = self.all.iter();
        let place = all.find(|place| place.command == command);
        place.map(|place| place.name.clone()).unwrap_or_default()
    }

    /// Muda, guarda e conta às janelas. `job` devolve de quem as teclas saíram. O que está guardado é relido antes, porque outra janela pode ter esta mesma tela aberta.
    fn change(&self, job: impl FnOnce(&mut Keys) -> Vec<Command>) {
        let done = Keys::load(SETTINGS).and_then(|mut keys| {
            let losers = job(&mut keys);
            keys.save(SETTINGS)?;
            let mut losers = losers.into_iter();
            Ok(losers.find(|loser| keys.first(*loser).is_none()))
        });
        match done {
            Ok(loser) => {
                prefs::announce();
                self.write_rows();
                self.picked();
                if let Some(loser) = loser {
                    let name = self.name_of(loser);
                    self.tell(&text().shortcuts_lost.replace('*', &name), true);
                }
            }
            Err(error) => self.tell(&explain(&error), true),
        }
    }

    fn area(&self, [left, top, wide, tall]: [i32; 4]) -> RECT {
        let s = |n| self.form.scale(n);
        RECT {
            left: s(left),
            top: s(top),
            right: s(left + wide),
            bottom: s(top + tall),
        }
    }

    fn list_area(&self) -> RECT {
        self.area([EDGE, LIST_TOP, ROOM, LIST_TALL])
    }

    fn find_area(&self) -> RECT {
        self.area([EDGE, FIND_TOP, ROOM, BUTTON])
    }

    fn paint(&self) {
        let p = self.form.palette.get();
        let none = to_utf16(text().shortcuts_none.as_bytes());
        let empty = self.shown.borrow().is_empty().then_some(&none[..]);
        let mut job = PAINTSTRUCT::default();
        // SAFETY: a folha vale entre as duas chamadas.
        unsafe {
            let dc = BeginPaint(self.form.window, &mut job);
            paint::fill(dc, &job.rcPaint, p.back);
            self.form.draw_list_frame(dc, &self.list_area(), empty);
            let has_focus = GetFocus() == self.find;
            let brush = self.form.brush();
            brush.field(dc, &self.find_area(), has_focus, false);
            EndPaint(self.form.window, &job);
        }
    }

    /// O nome, o caminho nos menus sempre na mesma coluna, e a tecla encostada na direita. A que a pessoa escolheu vem na cor do texto, e a de fábrica, apagada.
    fn draw_command(&self, item: &DRAWITEMSTRUCT) {
        let shown = self.shown.borrow();
        let Some(place) = shown
            .get(item.itemID as usize)
            .and_then(|at| self.all.get(*at))
        else {
            return;
        };
        let (form, dc) = (&self.form, item.hDC);
        let p = form.palette.get();
        let (area, is_chosen) = form.draw_row(item);
        let (front, muted) = if is_chosen {
            (p.on_chosen, p.muted_on_chosen)
        } else {
            (p.text, p.muted)
        };
        let write = |left: i32, right: i32, line: &str, color| {
            let units = to_utf16(line.as_bytes());
            let area = RECT {
                left,
                right,
                ..area
            };
            form.write(dc, &area, &units, Letter::Normal, color);
        };
        let keys = self.app.keys.borrow();
        let mut right = area.right;
        if let Some(key) = keys.first(place.command) {
            let name = key.short(text().space_bar);
            let units = to_utf16(name.as_bytes());
            right -= form.with_letter(dc, Letter::Normal, || paint::width(dc, &units));
            let is_own = keys.is_changed(place.command);
            write(right, area.right, &name, if is_own { front } else { muted });
            right -= form.scale(SMALL);
        }
        let path = area.left + form.scale(COMMAND_WIDE);
        write(area.left, path - form.scale(SMALL), &place.name, front);
        write(path, right, &place.path, muted);
    }

    fn go_to_key(&self) {
        if self.chosen().is_some() {
            self.form.show_focus();
            // SAFETY: o campo é nosso.
            unsafe { SetFocus(self.key) };
        }
    }
}

impl Screen for Board<'_> {
    fn form(&self) -> &Form {
        &self.form
    }

    fn arrange(&self) {
        let s = |n| self.form.scale(n);
        let place = |window, left, top, wide, tall| {
            // SAFETY: o controle é nosso.
            unsafe { MoveWindow(window, left, top, wide, tall, 0) };
        };
        let put = |window, left, top, wide, tall| {
            place(window, s(left), s(top), s(wide), s(tall));
        };
        put(self.find_title, EDGE, TOP, ROOM, TITLE);
        self.form.place_list(self.list, &self.list_area());
        put(self.name, EDGE, NAME_TOP, ROOM, TITLE);
        put(self.key, EDGE, KEY_TOP, KEY_WIDTH, BUTTON);
        let right = WIDTH - EDGE - BUTTON_WIDTH;
        let left = right - SMALL - BUTTON_WIDTH;
        put(self.take, left, KEY_TOP, BUTTON_WIDTH, BUTTON);
        put(self.restore, right, KEY_TOP, BUTTON_WIDTH, BUTTON);
        put(self.news, EDGE, NEWS_TOP, ROOM, LINE);
        put(self.restore_all, EDGE, FOOT, ALL_WIDTH, BUTTON);
        put(self.close, right, FOOT, BUTTON_WIDTH, BUTTON);
        let (field, tall) = (self.find_area(), self.form.letter_height());
        let top = field.top + (field.bottom - field.top - tall) / 2;
        let wide = field.right - field.left - s(MARGIN) * 2;
        place(self.find, field.left + s(MARGIN), top, wide, tall);
        // Senão o texto não fica alinhado com a lista.
        flatten(self.find);
    }

    fn key(&self, message: &MSG) -> bool {
        if message.hwnd == self.key {
            return self.catch(message);
        }
        if message.message != WM_KEYDOWN {
            return false;
        }
        let (in_find, in_list) = (message.hwnd == self.find, message.hwnd == self.list);
        match message.wParam as VIRTUAL_KEY {
            // Do campo já se anda pela lista, sem sair dele.
            VK_DOWN | VK_UP | VK_NEXT | VK_PRIOR if in_find => {
                send(self.list, WM_KEYDOWN, message.wParam, message.lParam);
            }
            VK_RETURN if in_find || in_list => self.go_to_key(),
            _ => return false,
        }
        true
    }

    fn handle(&self, message: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        match message {
            WM_COMMAND => match (w & 0xFFFF, (w >> 16) as u32) {
                (FIND, EN_CHANGE) => self.fill(),
                (FIND, code @ (EN_SETFOCUS | EN_KILLFOCUS)) => {
                    // SAFETY: a janela é nossa e o retângulo vive durante a chamada.
                    unsafe { InvalidateRect(self.form.window, &self.find_area(), 0) };
                    if code == EN_SETFOCUS {
                        send(self.find, EM_SETSEL, 0, -1);
                    }
                }
                (LIST, LBN_SELCHANGE) => self.picked(),
                (LIST, LBN_DBLCLK) => self.go_to_key(),
                // SAFETY: o campo é nosso.
                (KEY, BN_CLICKED) => unsafe { _ = SetFocus(self.key) },
                (TAKE, BN_CLICKED) => {
                    // SAFETY: o campo é nosso, e o botão vai ficar apagado.
                    unsafe { SetFocus(self.key) };
                    self.take();
                }
                (RESTORE, BN_CLICKED) => {
                    // SAFETY: igual ao de cima.
                    unsafe { SetFocus(self.key) };
                    self.restore();
                }
                (RESTORE_ALL, BN_CLICKED) => self.restore_all(),
                (CLOSE, BN_CLICKED) => self.form.close(),
                _ => return None,
            },
            WM_PAINT => self.paint(),
            WM_DRAWITEM => {
                // SAFETY: nesta mensagem `l` aponta para a descrição do que desenhar, que aqui é sempre uma linha da lista.
                self.draw_command(unsafe { &*(l as *const DRAWITEMSTRUCT) });
                return Some(1);
            }
            WM_NOTIFY => {
                // SAFETY: todo aviso começa por um NMHDR, e o código dele diz qual é a estrutura inteira.
                unsafe {
                    let header = &*(l as *const NMHDR);
                    if header.code != NM_CUSTOMDRAW || header.hwndFrom != self.key {
                        return None;
                    }
                    let is_set = IsWindowEnabled(self.take) != 0;
                    return Some(self.form.draw_keys(&*(l as *const NMCUSTOMDRAW), is_set));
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
    use super::super::tabs::Tabbing;
    use super::*;
    use snout::text::BOTH;

    /// O que sobra para escrever numa linha da lista, sem o contorno, as folgas e a barra de rolagem.
    const LINE_WIDE: i32 = ROOM - TIGHT * 2 - (MARGIN - TIGHT) - SMALL - LARGE - TIGHT;

    #[test]
    fn textos_cabem_na_tela() {
        let ruler = Ruler::new();
        let fits = |line: &str, room| ruler.fits(line, Letter::Normal, room);
        for t in BOTH {
            let keys = Keys::default();
            let all = menu::places(t);
            let longest = all.iter().max_by_key(|place| place.name.len()).unwrap();
            for place in &all {
                fits(&place.name, COMMAND_WIDE - SMALL);
                let key = keys.first(place.command);
                let key = key.map_or(String::new(), |key| key.short(t.space_bar));
                let rest = format!("{}{key}", place.path);
                fits(&rest, LINE_WIDE - COMMAND_WIDE - SMALL);
                fits(&note(t, &keys, place.command), ROOM);
            }
            let combination = "Ctrl + Alt + Shift + Backspace";
            let used = t.shortcuts_used.replace('*', combination);
            fits(&used.replace('#', &longest.name), ROOM);
            fits(&t.shortcuts_lost.replace('*', &longest.name), ROOM);
            fits(&t.shortcuts_factory.replace('*', combination), ROOM);
            for refusal in [Refusal::Plain, Refusal::Fixed, Refusal::Types("ß".into())] {
                fits(&reason(t, &refusal, combination), ROOM);
            }
            for line in [
                t.shortcuts_hint,
                t.shortcuts_factory_none,
                t.shortcuts_none,
                t.shortcuts_find,
            ] {
                fits(line, ROOM - MARGIN * 2);
            }
            fits(t.shortcuts_unset, KEY_WIDTH - MARGIN * 2);
            for label in [t.take, t.restore, t.close] {
                fits(label, BUTTON_WIDTH - LARGE);
            }
            fits(t.restore_all, ALL_WIDTH - LARGE);
        }
    }

    #[test]
    fn procura_acha_pelo_nome_e_pelo_caminho_sem_ligar_para_acentos() {
        let all = menu::places(BOTH[0]);
        let found = |typed: &str| {
            let found = matching(&all, typed).into_iter();
            found.map(|at| all[at].command).collect::<Vec<_>>()
        };
        assert_eq!(found("").len(), all.len());
        assert_eq!(found("  ").len(), all.len());
        // "Nova janela" também serve, porque fica em "Janelas e abas", mas não é o que se procura.
        let new = [Command::Tab(Tabbing::New), Command::NewWindow];
        assert_eq!(found("NOVA aba"), new);
        assert_eq!(found("historico limpar"), [Command::ClearHistory]);
        // Quem procura pelo nome do menu quer ver o que há nele.
        assert!(found("colunas").len() > 1);
        assert_eq!(found("isto não existe"), []);
    }

    #[test]
    fn explicacao_diz_o_de_fabrica_so_de_quem_mudou() {
        let t = &BOTH[0];
        let (new, close) = (Command::Tab(Tabbing::New), Command::Tab(Tabbing::Close));
        let mut keys = Keys::default();
        assert_eq!(note(t, &keys, new), t.shortcuts_hint);
        assert_eq!(note(t, &keys, close), "Também vale Ctrl + F4.");
        keys.set(new, Vec::new());
        assert_eq!(note(t, &keys, new), "De fábrica: Ctrl + T.");
        keys.give(Command::Invert, Keys::default().of(new)[0]);
        assert_eq!(note(t, &keys, Command::Invert), t.shortcuts_factory_none);
    }
}
