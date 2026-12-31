//! The options screen.
//!
//! There is no confirm button: each change applies at once, and the search window behind shows the effect right away.
//!
//! Everything on a single sheet would not fit on a small monitor and would be a wall of boxes, so it is split into parts, with their list on the left. A new option goes into [`PARTS`], and the screen grows by itself if needed.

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
use snout::how::Manner;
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
use windows_sys::Win32::UI::Controls::{DRAWITEMSTRUCT, NM_CUSTOMDRAW, NMCUSTOMDRAW, NMHDR};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::w;

/// A block of a part. The titles are the menu texts, when there is already one that fits.
enum Block {
    /// The shortcut that opens Snout from anywhere.
    Key,
    Folders(Which),
    /// Things that are turned on and off, one per line. Each does the same as the menu line.
    Boxes(fn(&Text) -> &'static str, &'static [Command]),
    /// A choice among several, side by side.
    Choice(fn(&Text) -> &'static str, &'static [Command]),
    /// What has a screen of its own, with a line that says what is in it and the button that opens it.
    Another(Another),
}

#[derive(Clone, Copy)]
enum Another {
    Shortcuts,
    Drives,
    Web,
}

impl Another {
    #[cfg(test)]
    const ALL: [Self; 3] = [Self::Shortcuts, Self::Drives, Self::Web];

    /// The title, what is on the screen and what the button says.
    fn words(self, t: &Text) -> [&'static str; 3] {
        match self {
            Self::Shortcuts => [t.shortcuts_title, t.shortcuts_about, t.shortcuts_change],
            Self::Drives => [t.drives_title, t.drives_about, t.drives_open],
            Self::Web => [t.web_title, t.web_about, t.shortcuts_change],
        }
    }

    fn id(self) -> usize {
        match self {
            Self::Shortcuts => SHORTCUTS,
            Self::Drives => DRIVES,
            Self::Web => WEB,
        }
    }

    /// What opens the same screen from the menu.
    #[cfg(test)]
    fn command(self) -> Command {
        match self {
            Self::Shortcuts => Command::Shortcuts,
            Self::Drives => Command::Drives,
            Self::Web => Command::Web,
        }
    }
}

/// What is in each part, in the order of `Text::parts`.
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
        Block::Boxes(|t| t.updates_title, &[Command::Taste(Taste::Updates)]),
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
    &[
        Block::Boxes(
            |t| t.history,
            &[
                Command::KeepHistory,
                Command::Taste(Taste::Suggest),
                Command::KeepRuns,
            ],
        ),
        Block::Boxes(
            |t| t.comparing_title,
            &[
                Command::Compare(Manner::Case),
                Command::Compare(Manner::Accents),
                Command::Compare(Manner::Words),
                Command::Compare(Manner::Path),
                Command::Compare(Manner::Regex),
            ],
        ),
        Block::Another(Another::Drives),
    ],
    &[Block::Folders(Which::Out), Block::Folders(Which::Network)],
    &[
        Block::Boxes(
            |t| t.outside_title,
            &[Command::InExplorer, Command::InTerminal],
        ),
        Block::Another(Another::Web),
    ],
];

/// Measures in pixels of a screen at 100%. Each block starts where the one above ends: a title, an explanation, the control and what happened to it.
const WIDTH: i32 = PARTS_WIDE + OPTIONS_WIDE;
const LEFT: i32 = PARTS_WIDE + EDGE;
const ROOM: i32 = OPTIONS_WIDE - EDGE * 2;
/// Inside a block: where the control, the folder list and what is said about them start.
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

/// The buttons beside a list do not go past it. The whole screen fits on a 1080 line monitor at 150%, with the taskbar and the title.
const _: () = {
    assert!(BUTTON * 2 + SMALL <= LIST_TALL);
    assert!(HEIGHT * 3 / 2 <= 1080 - 120);
};

/// Number of each control in the Windows notices.
const KEY: usize = 1;
const FORGET: usize = 2;
const CLOSE: usize = 3;
/// The list, the add button and the remove one, the upper part first.
const LISTS: [[usize; 3]; 2] = [[4, 5, 6], [7, 8, 9]];
const PARTS_LIST: usize = 10;
const SHORTCUTS: usize = 11;
/// Opens the disks screen.
const DRIVES: usize = 12;
const WEB: usize = 13;
const FIRST_SWITCH: usize = 20;
/// Each folder list, in the order they appear.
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

    /// Puts the folder in the list. Returns its position, if it is there, and what to say.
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

/// A folder list and what is around it.
struct Folders {
    which: Which,
    part: usize,
    /// The outline of the list, which also holds its place when it is empty.
    area: [i32; 4],
    list: HWND,
    add: HWND,
    take: HWND,
    /// What happened with the last change.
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

/// A check box or a radio button.
struct Switch {
    window: HWND,
    command: Command,
    is_choice: bool,
}

/// A control, the part it appears in and its place: left, top, width and height.
struct Placed {
    window: HWND,
    part: usize,
    area: [i32; 4],
}

/// Creates the controls from top to bottom. The order of creation is that of Tab, and the screen reader gives each list the name of the label that comes before it.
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

    /// The field, the button that removes the shortcut and the line that tells what happened to it.
    fn key(&mut self, t: &Text) -> [HWND; 3] {
        self.title(t.key_title);
        self.line(t.key_note, TITLE);
        let area = [LEFT, self.top + INSIDE, ROOM - BUTTON_WIDTH - SMALL, BUTTON];
        let key = self.put(self.form.button("", KEY), area);
        let forget = self.button(t.take, FORGET, INSIDE);
        [key, forget, self.line("", INSIDE + BUTTON + TIGHT)]
    }

    fn another(&mut self, which: Another, t: &Text) {
        let [title, about, open] = which.words(t);
        self.title(title);
        let about = self.form.line(about);
        let wide = ROOM - BUTTON_WIDTH - SMALL;
        self.put(about, [LEFT, self.top + TITLE, wide, BUTTON]);
        self.button(open, which.id(), TITLE);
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
            // The screen is what changes the mark, asking the window how it turned out. The arrows are also its job.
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
            // A little outward, because the focus outline goes around the box, and it is the box that lines up with the rest.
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
    /// The list of parts, and which one is showing.
    parts: HWND,
    part: Cell<usize>,
    /// The field that receives the shortcut, the button that removes it and what happened to it.
    key: HWND,
    forget: HWND,
    key_news: HWND,
    folders: Vec<Folders>,
    switches: Vec<Switch>,
    placed: Vec<Placed>,
    close: HWND,
}
/// Why the shortcut will not do, to show below the field.
fn reason(t: &Text, flaw: &Flaw, name: &str) -> String {
    match flaw {
        Flaw::Key => t.key_wrong.to_owned(),
        Flaw::Few => t.key_few.replace('*', name),
        Flaw::Types(typed) => t.key_types.replace('*', name).replace('#', typed),
        Flaw::Taken => t.key_taken.replace('*', name),
    }
}

impl App {
    /// Opens the screen and only returns when it closes.
    pub fn options(&self) {
        if self.shelf.is_some() {
            // The folders it changes are those of the computer, and this window only has a list.
            return super::warn_if(true);
        }
        super::warn_if(Options::show(self).is_err());
    }

    /// Reads again the folders left out and, if they changed, redoes the search.
    pub fn leave_out(&self, folders: &[String]) {
        if *self.without.borrow() != folders {
            self.without.replace(folders.to_vec());
            self.search();
            prefs::announce();
        }
    }

    /// Starts following these network folders. The ones that left disappear from the search in the same round.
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
        // A label with no size, where the screen reader takes the name of the list from.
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

    /// Shows one part and hides the others. What is hidden also gets out of the way of Tab.
    fn show_part(&self, part: usize) {
        self.part.set(part);
        let how = |is_here: bool| if is_here { SW_SHOWNA } else { SW_HIDE };
        // SAFETY: the controls are ours.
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
    /// A key with the shortcut field in focus. Returns whether it has been handled.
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
                // SAFETY: the field is ours and the text ends in zero.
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

    /// Writes in the field the shortcut that is in effect.
    fn write_key(&self) {
        let now = hotkey::load(SETTINGS);
        let line = now.map_or(text().key_none.to_owned(), |key| key.name(text().space_bar));
        // SAFETY: the controls are ours and the text ends in zero.
        unsafe {
            // In this order, because the color of the field depends on whether the button is enabled.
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

    /// Shows the saved folders, with this one selected.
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
            // A list that could not be read does not mean the folders are gone.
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

    /// Sets all the marks, because one option may change another.
    fn mark(&self) {
        for switch in &self.switches {
            let (can, is_on) = self.app.state(switch.command);
            send(switch.window, BM_SETCHECK, is_on as usize, 0);
            self.form.enable(switch.window, can, self.parts);
        }
    }

    /// The arrows move through the radio buttons of a choice, and choose right away.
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
            // SAFETY: the control is ours.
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
            // SAFETY: the field is ours.
            KEY => unsafe { _ = SetFocus(self.key) },
            FORGET => {
                // SAFETY: the field is ours, and the button is going to be disabled.
                unsafe { SetFocus(self.key) };
                self.change_key(None);
            }
            CLOSE => self.form.close(),
            SHORTCUTS => self.app.shortcuts(self.form.window),
            DRIVES => self.app.drives(self.form.window),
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
                    // A radio button also notifies when it only receives the keyboard.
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
        // SAFETY: the device context is valid between the two calls.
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
    /// A row of the list of parts or of one of the folder lists.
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
}
impl Screen for Options<'_> {
    fn form(&self) -> &Form {
        &self.form
    }

    fn arrange(&self) {
        let s = |n| self.form.scale(n);
        let place = |window, left, top, wide, tall| {
            // SAFETY: the control is ours.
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
        // The last row of the list has a line below it, so the list has a little to spare.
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
            // The picker already dims this window when it appears, but until then an instant passes.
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
                // SAFETY: in this message `l` points to the description of what to draw, which here is always a row of a list.
                self.draw_line(unsafe { &*(l as *const DRAWITEMSTRUCT) });
                return Some(1);
            }
            WM_NOTIFY => {
                // SAFETY: every notice starts with an NMHDR, and its code says what the whole structure is.
                unsafe {
                    let header = &*(l as *const NMHDR);
                    if header.code != NM_CUSTOMDRAW {
                        return None;
                    }
                    let draw = &*(l as *const NMCUSTOMDRAW);
                    if header.hwndFrom == self.key {
                        // The button beside it is only enabled with a shortcut in effect.
                        let is_set = IsWindowEnabled(self.forget) != 0;
                        return Some(self.form.draw_keys(draw, is_set));
                    }
                    let mut switches = self.switches.iter();
                    let switch = switches.find(|switch| switch.window == header.hwndFrom);
                    return switch.map(|switch| self.form.draw_tick(draw, switch.is_choice));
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

    /// A line that did not fit would be cut off without anyone noticing.
    #[test]
    fn texts_fit_on_the_screen() {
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
            for [title, about, open] in Another::ALL.map(|which| which.words(t)) {
                ruler.fits(title, Letter::Strong, ROOM);
                fits(about, ROOM - BUTTON_WIDTH - SMALL);
                fits(open, BUTTON_WIDTH - LARGE);
            }
            for label in [t.add, t.take, t.close] {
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

    /// An option that only existed on this screen could not be found by someone looking in the menus.
    #[test]
    fn each_option_appears_once_and_also_in_the_menus() {
        let mut seen = Vec::new();
        for block in PARTS.into_iter().flatten() {
            if let Block::Boxes(_, all) | Block::Choice(_, all) = block {
                for command in *all {
                    assert!(menu::is_listed(*command), "{command:?}");
                    assert!(!seen.contains(command), "{command:?} shows up twice");
                    seen.push(*command);
                }
            }
        }
        assert!(!seen.is_empty());
        for command in Another::ALL.map(Another::command) {
            assert!(menu::is_listed(command), "{command:?}");
        }
    }
    #[test]
    fn reason_names_the_shortcut_and_leaves_no_marks() {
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
