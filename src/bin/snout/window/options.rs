//! A tela de opções.
//!
//! Não há um botão de confirmar: cada mudança já vale, e a janela de busca atrás mostra o efeito na hora.
//!
//! Tudo numa folha só não caberia num monitor pequeno e seria uma parede de caixas, então ela é dividida em partes, com a lista delas à esquerda. Uma opção nova entra em [`PARTS`], e a tela cresce sozinha se precisar.

use super::form::{Form, Letter, Screen, TOP, list_tall};
use super::menu::{self, Command};
use super::press::{self, Press};
use super::{App, send};
use crate::format::Units;
use crate::picker::Purpose;
use crate::tastes::Taste;
use crate::{excluded, network};
use snout::design::*;
use snout::fold::to_utf16;
use snout::hotkey::{self, Flaw, HotKey};
use snout::paint;
use snout::panel::explain;
use snout::pipe::wide;
use snout::prefs;
use snout::setup::SETTINGS;
use snout::text::{Text, plain, text};
use snout::theme::Theme;
use std::cell::{Cell, RefCell};
use std::io;
use std::path::Path;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{BeginPaint, EndPaint, PAINTSTRUCT};
use windows_sys::Win32::UI::Controls::{
    CDIS_DISABLED, CDRF_DODEFAULT, CDRF_SKIPDEFAULT, DRAWITEMSTRUCT, NM_CUSTOMDRAW, NMCUSTOMDRAW,
    NMHDR,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::w;

/// Um bloco de uma parte. Os títulos são os textos dos menus, quando já há um que serve.
enum Block {
    /// A combinação que abre o Snout de qualquer lugar.
    Key,
    Folders(Which),
    /// Coisas que se ligam e desligam, uma por linha. Cada uma faz o mesmo que a linha do menu.
    Boxes(fn(&Text) -> &'static str, &'static [Command]),
    /// Uma escolha entre várias, lado a lado.
    Choice(fn(&Text) -> &'static str, &'static [Command]),
    /// O que tem uma tela só para si, com uma linha que diz o que há nela e o botão que a abre.
    Another(Another),
}

#[derive(Clone, Copy)]
enum Another {
    Shortcuts,
    Web,
}

impl Another {
    fn words(self, t: &Text) -> [&'static str; 2] {
        match self {
            Self::Shortcuts => [t.shortcuts_title, t.shortcuts_about],
            Self::Web => [t.web_title, t.web_about],
        }
    }

    fn id(self) -> usize {
        match self {
            Self::Shortcuts => SHORTCUTS,
            Self::Web => WEB,
        }
    }
}

/// O que há em cada parte, na ordem de `Text::parts`.
const PARTS: [&[Block]; 6] = [
    &[
        Block::Key,
        Block::Another(Another::Shortcuts),
        Block::Choice(
            |t| t.theme,
            &[
                Command::Colors(Theme::Windows),
                Command::Colors(Theme::Light),
                Command::Colors(Theme::Dark),
            ],
        ),
        Block::Boxes(
            |t| t.icon_title,
            &[
                Command::Taste(Taste::Icon),
                Command::Taste(Taste::CloseToIcon),
            ],
        ),
    ],
    &[
        Block::Boxes(
            |t| t.shown_title,
            &[
                Command::Taste(Taste::MenuBar),
                Command::FilterBar,
                Command::Taste(Taste::Foot),
            ],
        ),
        Block::Boxes(
            |t| t.window_title,
            &[Command::OnTop, Command::Taste(Taste::Clear)],
        ),
    ],
    &[
        Block::Choice(
            |t| t.unit,
            &[
                Command::Units(Units::Automatic),
                Command::Units(Units::Bytes),
                Command::Units(Units::Kilo),
                Command::Units(Units::Mega),
            ],
        ),
        Block::Boxes(
            |t| t.list,
            &[
                Command::Taste(Taste::Stripes),
                Command::Taste(Taste::HideAll),
            ],
        ),
        Block::Boxes(
            |t| t.mouse_title,
            &[
                Command::Taste(Taste::OneClick),
                Command::Taste(Taste::OpenFolder),
            ],
        ),
    ],
    &[Block::Boxes(
        |t| t.history,
        &[
            Command::KeepHistory,
            Command::Taste(Taste::Suggest),
            Command::KeepRuns,
        ],
    )],
    &[Block::Folders(Which::Out), Block::Folders(Which::Network)],
    &[
        Block::Boxes(
            |t| t.outside_title,
            &[Command::InExplorer, Command::InTerminal],
        ),
        Block::Another(Another::Web),
    ],
];

/// Medidas em pixels de uma tela a 100%. Cada bloco começa onde o de cima acaba: um título, uma explicação, o controle e o que aconteceu com ele.
const WIDTH: i32 = PARTS_WIDE + OPTIONS_WIDE;
const LEFT: i32 = PARTS_WIDE + EDGE;
const ROOM: i32 = OPTIONS_WIDE - EDGE * 2;
/// Dentro de um bloco: onde começa o controle, a lista de pastas e o que se diz delas.
const INSIDE: i32 = TITLE + LINE + TIGHT;
const LIST_TALL: i32 = list_tall(4);
const LISTS_NEWS: i32 = INSIDE + LIST_TALL + TIGHT;
const HEIGHT: i32 = TOP + tallest() + LARGE + BUTTON + EDGE;

impl Block {
    const fn tall(&self) -> i32 {
        match self {
            Self::Key => INSIDE + BUTTON + TIGHT + LINE,
            Self::Folders(_) => LISTS_NEWS + LINE,
            Self::Boxes(_, all) => TITLE + ROW * all.len() as i32,
            Self::Choice(..) => TITLE + ROW,
            Self::Another(_) => TITLE + BUTTON,
        }
    }
}

const fn tallest() -> i32 {
    let (mut most, mut part) = (0, 0);
    while part < PARTS.len() {
        let (mut tall, mut at) = (LARGE * (PARTS[part].len() as i32 - 1), 0);
        while at < PARTS[part].len() {
            tall += PARTS[part][at].tall();
            at += 1;
        }
        if tall > most {
            most = tall;
        }
        part += 1;
    }
    most
}

/// Os botões ao lado de uma lista não passam dela. A tela inteira cabe num monitor de 1080 linhas a 150%, com a barra de tarefas e o título.
const _: () = {
    assert!(BUTTON * 2 + SMALL <= LIST_TALL);
    assert!(HEIGHT * 3 / 2 <= 1080 - 120);
};

/// Número de cada controle nos avisos do Windows.
const KEY: usize = 1;
const FORGET: usize = 2;
const CLOSE: usize = 3;
/// A lista, o botão de pôr e o de tirar, primeiro da parte de cima.
const LISTS: [[usize; 3]; 2] = [[4, 5, 6], [7, 8, 9]];
const PARTS_LIST: usize = 10;
const SHORTCUTS: usize = 11;
const WEB: usize = 12;
const FIRST_SWITCH: usize = 20;
/// Cada lista de pastas, na ordem em que aparecem.
#[derive(Clone, Copy, PartialEq)]
enum Which {
    Out,
    Network,
}

impl Which {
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
    part: usize,
    /// O contorno da lista, que também guarda o lugar dela quando está vazia.
    area: [i32; 4],
    list: HWND,
    add: HWND,
    take: HWND,
    /// O que aconteceu com a última mudança.
    news: HWND,
    all: RefCell<Vec<String>>,
}

impl Folders {
    fn picked(&self) -> Option<usize> {
        let at = send(self.list, LB_GETCURSEL, 0, 0);
        usize::try_from(at)
            .ok()
            .filter(|at| *at < self.all.borrow().len())
    }

    fn area(&self, form: &Form) -> RECT {
        let [left, top, wide, tall] = self.area.map(|n| form.scale(n));
        RECT {
            left,
            top,
            right: left + wide,
            bottom: top + tall,
        }
    }
}

/// Uma caixa de marcar ou uma bolinha.
struct Switch {
    window: HWND,
    command: Command,
    is_choice: bool,
}

/// Um controle, a parte em que ele aparece e o lugar dele: esquerda, topo, largura e altura.
struct Placed {
    window: HWND,
    part: usize,
    area: [i32; 4],
}

/// Cria os controles de cima para baixo. A ordem de criação é a do Tab, e o leitor de tela dá a cada lista o nome do rótulo que vem antes dela.
struct Maker<'a> {
    form: &'a Form,
    part: usize,
    top: i32,
    all: Vec<Placed>,
    switches: Vec<Switch>,
}

impl Maker<'_> {
    fn put(&mut self, window: HWND, area: [i32; 4]) -> HWND {
        self.all.push(Placed {
            window,
            part: self.part,
            area,
        });
        window
    }

    fn line(&mut self, words: &str, down: i32) -> HWND {
        self.put(self.form.line(words), [LEFT, self.top + down, ROOM, LINE])
    }

    fn title(&mut self, words: &str) {
        let title = self.form.title(&plain(words));
        self.put(title, [LEFT, self.top, ROOM, TITLE]);
    }

    fn button(&mut self, words: &str, id: usize, down: i32) -> HWND {
        let left = LEFT + ROOM - BUTTON_WIDTH;
        let area = [left, self.top + down, BUTTON_WIDTH, BUTTON];
        self.put(self.form.button(words, id), area)
    }

    /// O campo, o botão que tira a combinação e a linha que conta o que aconteceu com ela.
    fn key(&mut self, t: &Text) -> [HWND; 3] {
        self.title(t.key_title);
        self.line(t.key_note, TITLE);
        let area = [LEFT, self.top + INSIDE, ROOM - BUTTON_WIDTH - SMALL, BUTTON];
        let key = self.put(self.form.button("", KEY), area);
        let forget = self.button(t.take, FORGET, INSIDE);
        [key, forget, self.line("", INSIDE + BUTTON + TIGHT)]
    }

    fn another(&mut self, which: Another, t: &Text) {
        let [title, about] = which.words(t);
        self.title(title);
        let about = self.form.line(about);
        let wide = ROOM - BUTTON_WIDTH - SMALL;
        self.put(about, [LEFT, self.top + TITLE, wide, BUTTON]);
        self.button(t.shortcuts_change, which.id(), TITLE);
    }

    fn folders(&mut self, which: Which, t: &Text) -> Folders {
        let [list, add, take] = LISTS[which as usize];
        self.title(which.title(t));
        self.line(which.note(t), TITLE);
        Folders {
            which,
            part: self.part,
            area: [
                LEFT,
                self.top + INSIDE,
                ROOM - BUTTON_WIDTH - SMALL,
                LIST_TALL,
            ],
            list: self.form.list(list),
            add: self.button(t.add, add, INSIDE),
            take: self.button(t.take, take, INSIDE + BUTTON + SMALL),
            news: self.line("", LISTS_NEWS),
            all: RefCell::default(),
        }
    }

    fn switches(&mut self, title: &str, all: &[Command], is_choice: bool, t: &Text) {
        self.title(title);
        let wide = if is_choice {
            ROOM / all.len() as i32
        } else {
            ROOM
        };
        for (at, command) in all.iter().enumerate() {
            let at = at as i32;
            let (right, down) = if is_choice {
                (wide * at, 0)
            } else {
                (0, ROW * at)
            };
            // Quem troca a marca é a tela, que pergunta à janela como ficou. As setas também são dela.
            let kind = if is_choice {
                BS_RADIOBUTTON
            } else {
                BS_CHECKBOX
            };
            let label = plain(menu::label(t, *command));
            let id = FIRST_SWITCH + self.switches.len();
            let window = self
                .form
                .child(w!("BUTTON"), &label, kind as u32 | WS_TABSTOP, id);
            // Um pouco para fora, porque o contorno do foco passa em volta da caixa, e é a caixa que se alinha com o resto.
            let area = [LEFT - TIGHT + right, self.top + TITLE + down, wide, ROW];
            self.put(window, area);
            self.switches.push(Switch {
                window,
                command: *command,
                is_choice,
            });
        }
    }
}

struct Options<'a> {
    app: &'a App,
    form: Form,
    /// A lista das partes, e qual está à mostra.
    parts: HWND,
    part: Cell<usize>,
    /// O campo que recebe a combinação, o botão que a tira e o que aconteceu com ela.
    key: HWND,
    forget: HWND,
    key_news: HWND,
    folders: Vec<Folders>,
    switches: Vec<Switch>,
    placed: Vec<Placed>,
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
    pub fn leave_out(&self, folders: &[String]) {
        if *self.without.borrow() != folders {
            self.without.replace(folders.to_vec());
            self.search();
            prefs::announce();
        }
    }

    /// Passa a acompanhar estas pastas de rede. As que saíram somem da busca na mesma rodada.
    pub fn share(&self, folders: &[String]) {
        if self.rounds.change(folders) {
            self.watch_network(false);
            self.rounds.start(false);
            self.reread_roots();
            prefs::announce();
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
        // Um rótulo sem tamanho, de onde o leitor de tela tira o nome da lista.
        form.line(t.parts_list);
        let parts = form.list(PARTS_LIST);
        for name in t.parts {
            send(parts, LB_ADDSTRING, 0, wide(name).as_ptr() as isize);
        }
        send(parts, LB_SETCURSEL, 0, 0);
        let mut maker = Maker {
            form: &form,
            part: 0,
            top: TOP,
            all: Vec::new(),
            switches: Vec::new(),
        };
        let ([mut key, mut forget, mut key_news], mut folders) =
            ([std::ptr::null_mut(); 3], Vec::new());
        for (part, blocks) in PARTS.into_iter().enumerate() {
            (maker.part, maker.top) = (part, TOP);
            for block in blocks {
                match block {
                    Block::Key => [key, forget, key_news] = maker.key(t),
                    Block::Folders(which) => folders.push(maker.folders(*which, t)),
                    Block::Boxes(title, all) => maker.switches(title(t), all, false, t),
                    Block::Choice(title, all) => maker.switches(title(t), all, true, t),
                    Block::Another(which) => maker.another(*which, t),
                }
                maker.top += block.tall() + LARGE;
            }
        }
        let (placed, switches) = (maker.all, maker.switches);
        let options = Options {
            app,
            parts,
            part: Cell::new(0),
            key,
            forget,
            key_news,
            folders,
            switches,
            placed,
            close: form.main_button(t.close, CLOSE),
            form,
        };
        Form::prepare(&options);
        options.show_key();
        for folders in &options.folders {
            options.show_folders(folders, None);
        }
        options.mark();
        options.show_part(0);
        Form::run(&options, parts);
        Ok(())
    }

    /// Mostra uma parte e esconde as outras. O que está escondido também sai do caminho do Tab.
    fn show_part(&self, part: usize) {
        self.part.set(part);
        let how = |is_here: bool| if is_here { SW_SHOWNA } else { SW_HIDE };
        // SAFETY: os controles são nossos.
        unsafe {
            for placed in &self.placed {
                ShowWindow(placed.window, how(placed.part == part));
            }
            for folders in &self.folders {
                let is_empty = folders.all.borrow().is_empty();
                ShowWindow(folders.list, how(folders.part == part && !is_empty));
            }
        }
        super::repaint(self.form.window);
    }
    /// Uma tecla com o campo da combinação em foco. Devolve se ela já foi atendida.
    fn catch(&self, message: u32, key: VIRTUAL_KEY, l: LPARAM) -> bool {
        match press::read(message, key, l) {
            Press::Pass => return false,
            Press::Again => {}
            Press::Released { is_ours } => {
                self.write_key();
                return is_ours;
            }
            Press::Clear => self.change_key(None),
            Press::Held(line) => {
                // SAFETY: o campo é nosso e o texto termina em zero.
                unsafe { SetWindowTextW(self.key, wide(&line).as_ptr()) };
            }
            Press::Key(key) => self.try_key(key),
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
        match folders.which {
            Which::Out => self.app.leave_out(&all),
            // Uma lista que não deu para ler não quer dizer que as pastas saíram.
            Which::Network if trouble.is_empty() => self.app.share(&all),
            Which::Network => {}
        }
        folders.all.replace(all);
        self.folder_picked(folders);
        self.show_part(self.part.get());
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

    /// Acerta todas as marcas, porque uma opção pode mudar outra.
    fn mark(&self) {
        for switch in &self.switches {
            let (can, is_on) = self.app.state(switch.command);
            send(switch.window, BM_SETCHECK, is_on as usize, 0);
            self.form.enable(switch.window, can, self.parts);
        }
    }

    /// As setas andam pelas bolinhas de uma escolha, e já escolhem.
    fn step(&self, from: HWND, by: isize) -> bool {
        let Some(at) = self.switches.iter().position(|s| s.window == from) else {
            return false;
        };
        let block = |switch: &Switch| {
            let mut blocks = PARTS.into_iter().flatten();
            blocks.position(|b| matches!(b, Block::Choice(_, all) if all.contains(&switch.command)))
        };
        let is_near =
            |other: &&Switch| other.is_choice && block(other) == block(&self.switches[at]);
        let next = at
            .checked_add_signed(by)
            .and_then(|at| self.switches.get(at));
        if let Some(next) = next.filter(is_near) {
            self.form.show_focus();
            // SAFETY: o controle é nosso.
            unsafe { SetFocus(next.window) };
            self.choose(next.command);
        }
        self.switches[at].is_choice
    }

    fn choose(&self, command: Command) {
        self.app.run(command);
        self.mark();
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
            SHORTCUTS => self.app.shortcuts(self.form.window),
            WEB => self.app.web(self.form.window),
            _ if id < PARTS_LIST => {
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
                let switch = self.switches.get(id.wrapping_sub(FIRST_SWITCH));
                if let Some(switch) = switch {
                    // Uma bolinha também avisa quando só recebe o teclado.
                    let is_on = self.app.state(switch.command).1;
                    if !(switch.is_choice && is_on) {
                        self.choose(switch.command);
                    }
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
                if folders.part != self.part.get() {
                    continue;
                }
                let none = to_utf16(folders.which.none(text()).as_bytes());
                let empty = folders.all.borrow().is_empty().then_some(&none[..]);
                self.form
                    .draw_list_frame(dc, &folders.area(&self.form), empty);
            }
            let rule = RECT {
                left: s(PARTS_WIDE),
                top: 0,
                right: s(PARTS_WIDE) + 1,
                bottom: s(HEIGHT),
            };
            paint::fill(dc, &rule, p.line);
            EndPaint(self.form.window, &job);
        }
    }
    /// Uma linha da lista das partes ou de uma das de pastas.
    fn draw_line(&self, item: &DRAWITEMSTRUCT) {
        let at = item.itemID as usize;
        let mut lists = self.folders.iter();
        let words = if item.hwndItem == self.parts {
            text().parts.get(at).map(|name| to_utf16(name.as_bytes()))
        } else {
            let folders = lists.find(|folders| folders.list == item.hwndItem);
            folders.and_then(|folders| Some(to_utf16(folders.all.borrow().get(at)?.as_bytes())))
        };
        if let Some(units) = words {
            let p = self.form.palette.get();
            let (area, is_chosen) = self.form.draw_row(item);
            let color = if is_chosen { p.on_chosen } else { p.text };
            self.form
                .write(item.hDC, &area, &units, Letter::Normal, color);
        }
    }
    fn draw_switch(&self, switch: &Switch, draw: &NMCUSTOMDRAW) -> LRESULT {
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
        let (is_on, is_hot) = (send(window, BM_GETCHECK, 0, 0) != 0, paint::is_hot(draw));
        form.with_letter(dc, Letter::Symbol, || {
            if switch.is_choice {
                brush.radio(dc, &square, is_on, is_hot);
            } else {
                brush.check(dc, &square, is_on, is_hot);
            }
        });
        area.left = square.right + form.scale(SMALL);
        let p = brush.palette;
        let is_off = draw.uItemState & CDIS_DISABLED != 0;
        let color = if is_off { p.off } else { p.text };
        form.write(dc, &area, &label, Letter::Normal, color);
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
        for placed in &self.placed {
            let [left, top, wide, tall] = placed.area.map(s);
            place(placed.window, left, top, wide, tall);
        }
        for folders in &self.folders {
            self.form
                .place_list(folders.list, &folders.area(&self.form));
        }
        // A última linha da lista tem um risco embaixo, e por isso ela sobra um pouco.
        let (wide, tall) = (PARTS_WIDE - SMALL * 2, ROW * PARTS.len() as i32);
        place(self.parts, s(SMALL), s(TOP), s(wide), s(tall));
        let (left, top) = (LEFT + ROOM - BUTTON_WIDTH, HEIGHT - EDGE - BUTTON);
        place(self.close, s(left), s(top), s(BUTTON_WIDTH), s(BUTTON));
    }
    fn key(&self, message: &MSG) -> bool {
        let key = message.wParam as VIRTUAL_KEY;
        if message.hwnd == self.key && self.catch(message.message, key, message.lParam) {
            return true;
        }
        if message.message == WM_KEYDOWN {
            match key {
                VK_LEFT | VK_UP if self.step(message.hwnd, -1) => return true,
                VK_RIGHT | VK_DOWN if self.step(message.hwnd, 1) => return true,
                _ => {}
            }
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
                (PARTS_LIST, LBN_SELCHANGE) => {
                    let at = send(self.parts, LB_GETCURSEL, 0, 0);
                    self.show_part(at.max(0) as usize);
                }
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
                // SAFETY: nesta mensagem `l` aponta para a descrição do que desenhar, que aqui é sempre uma linha de uma lista.
                self.draw_line(unsafe { &*(l as *const DRAWITEMSTRUCT) });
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
                    if header.hwndFrom == self.key {
                        // O botão ao lado só fica aceso com uma combinação valendo.
                        let is_set = IsWindowEnabled(self.forget) != 0;
                        return Some(self.form.draw_keys(draw, is_set));
                    }
                    let mut switches = self.switches.iter();
                    let switch = switches.find(|switch| switch.window == header.hwndFrom);
                    return switch.map(|switch| self.draw_switch(switch, draw));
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
            for name in t.parts {
                fits(name, PARTS_WIDE - SMALL * 3 - MARGIN);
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
            for [title, about] in [Another::Shortcuts, Another::Web].map(|which| which.words(t)) {
                ruler.fits(title, Letter::Strong, ROOM);
                fits(about, ROOM - BUTTON_WIDTH - SMALL);
            }
            for label in [t.add, t.take, t.close, t.shortcuts_change] {
                fits(label, BUTTON_WIDTH - LARGE);
            }
            for block in PARTS.into_iter().flatten() {
                let (title, all, room) = match block {
                    Block::Boxes(title, all) => (title, all, ROOM),
                    Block::Choice(title, all) => (title, all, ROOM / all.len() as i32),
                    _ => continue,
                };
                ruler.fits(&plain(title(t)), Letter::Strong, ROOM);
                for command in *all {
                    let label = plain(menu::label(t, *command));
                    fits(&label, room - TIGHT - BOX - SMALL * 2);
                }
            }
        }
    }

    /// Uma opção que só existisse nesta tela não teria como ser achada por quem procura nos menus.
    #[test]
    fn cada_opcao_aparece_uma_vez_e_tambem_nos_menus() {
        let mut seen = Vec::new();
        for block in PARTS.into_iter().flatten() {
            if let Block::Boxes(_, all) | Block::Choice(_, all) = block {
                for command in *all {
                    assert!(menu::is_listed(*command), "{command:?}");
                    assert!(!seen.contains(command), "{command:?} aparece duas vezes");
                    seen.push(*command);
                }
            }
        }
        assert!(!seen.is_empty());
        assert!(menu::is_listed(Command::Shortcuts));
        assert!(menu::is_listed(Command::Web));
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
    }
}
