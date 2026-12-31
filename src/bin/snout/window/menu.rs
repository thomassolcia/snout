//! The menus: what is in each one, the shortcuts and what each command does.
//!
//! The top bar, the right button and the column titles use the same lists, so a new command goes into a single place.

use super::choice::Trouble;
use super::keys::Keys;
use super::popup::{self, Mark, Piece, Sheet};
use super::typing::{Typing, WRITING};
use super::zoom::Zoom;
use super::{App, Column, send};
use crate::actions::Action;
use crate::arrange;
pub use crate::arrange::filter_place;
use crate::cells::Look;
use crate::favorites::{self, Favorite};
use crate::format::Units;
use crate::history;
use crate::keymap::Place;
use crate::shelf::Tabbing;
use crate::shell::{self, ShellMenu};
use crate::start::Start;
use crate::tastes::{Taste, Tastes};
use snout::design::{SEARCH as LENS, STAR, TIGHT, sign};
use snout::explorer;
use snout::hotkey;
use snout::how::Manner;
use snout::kind::Kind;
use snout::panel::{Page, Panel};
use snout::prefs;
use snout::protocol::Row;
use snout::runs;
use snout::search::Order;
use snout::setup::SETTINGS;
use snout::terminal;
use snout::terms::{What, says};
use snout::text::{Text, plain, text};
use snout::theme::Theme;
use std::cell::Cell;
use std::rc::Rc;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{ClientToScreen, CreateSolidBrush, DeleteObject};
use windows_sys::Win32::System::Com::CoFreeUnusedLibrariesEx;
use windows_sys::Win32::UI::Controls::{LVIR_LABEL, LVM_GETITEMRECT};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_DOWN, VK_SHIFT};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    Act(Action),
    SelectAll,
    Invert,
    Only(Option<Kind>),
    /// One of the ready made sizes or dates, by its position in the list of texts.
    Limit(What, usize),
    /// Only the files with another one alike, turned on and off by the search text itself.
    Repeated,
    /// A way of comparing, for the whole search.
    Compare(Manner),
    /// Starts the search for a text inside the files.
    Inside,
    /// Repeats a saved search, counting from the newest.
    Again(usize),
    KeepHistory,
    ClearHistory,
    /// Counting what is opened through Snout, and resetting the count.
    KeepRuns,
    ClearRuns,
    AddFavorite,
    RemoveFavorite,
    Organize,
    /// Opens a favorite, counting from the first one saved.
    Favorite(usize),
    Sort(Order),
    Descending(bool),
    Show(Column),
    MoreColumns,
    As(Look),
    FilterBar,
    Preview,
    OnTop,
    Search,
    /// What was created, renamed, moved or deleted a little while ago.
    Latest,
    Help,
    About,
    /// Whether there is a new version, and installing it.
    Update,
    Options,
    /// Which disks are in the index.
    Drives,
    Export,
    /// Drops halfway an export that is reading columns.
    StopExport,
    Exit,
    /// The line in the right-click menu of Explorer folders.
    InExplorer,
    /// `snout-cli` within reach of any terminal.
    InTerminal,
    /// A saved list, in another window.
    OpenList,
    /// Searching from a browser, on this device or another.
    Web,
    /// What is done with the text of a field.
    Type(Typing),
    /// The colors of the window.
    Colors(Theme),
    /// The size of the list text.
    Text(Zoom),
    NewWindow,
    Tab(Tabbing),
    Taste(Taste),
    /// The screen that gives each command a key.
    Shortcuts,
    FullScreen,
    /// How the size column writes the numbers.
    Units(Units),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Entry {
    Item(Command),
    Line,
    Sub(Sub),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sub {
    Sort,
    Filter,
    Size,
    Date,
    /// The less used dates and the attributes.
    Others,
    Created,
    Accessed,
    Seen,
    Attributes,
    /// The saved searches change, so this one is only filled on opening.
    History,
    Comparing,
    Columns,
    Looks,
    /// What else can be copied from an item, besides the item itself, the name and the path.
    CopyMore,
    /// What of Snout shows up in other programs.
    Outside,
    Theme,
    Text,
    Windows,
    /// What is chosen about the window itself.
    Frame,
    /// What is chosen about the list.
    List,
    Units,
    /// Explorer's menu, which is only built if someone opens it: it loads pieces of other programs into memory.
    Explorer,
}

/// The destination chosen for a favorite.
#[derive(Debug, PartialEq)]
pub enum Folder {
    Out,
    In(String),
    New,
}

use Command::*;
use Entry::*;

const FILE: &[Entry] = &[
    Item(Act(Action::Open)),
    Item(Act(Action::OpenWith)),
    Item(Act(Action::Reveal)),
    Item(Act(Action::Terminal)),
    Line,
    Item(Act(Action::Link)),
    Item(Act(Action::Rename)),
    Item(Act(Action::Dates)),
    Item(Act(Action::Delete)),
    Item(Act(Action::Erase)),
    Item(Act(Action::Properties)),
    Line,
    Sub(Sub::Windows),
    Item(Export),
    Item(StopExport),
    Item(OpenList),
    Sub(Sub::Outside),
    Item(Options),
    Item(Drives),
    Item(Exit),
];
const EDIT: &[Entry] = &[
    Item(Act(Action::Cut)),
    Item(Act(Action::Copy)),
    Item(Act(Action::CopyTo)),
    Item(Act(Action::MoveTo)),
    Line,
    Item(Act(Action::CopyName)),
    Item(Act(Action::CopyPath)),
    Sub(Sub::CopyMore),
    Line,
    Item(SelectAll),
    Item(Invert),
];
const VIEW: &[Entry] = &[
    Item(As(Look::Details)),
    Item(As(Look::Medium)),
    Item(As(Look::Large)),
    Item(As(Look::Huge)),
    Line,
    Item(Preview),
    Item(Command::Taste(Taste::Folders)),
    Item(FilterBar),
    Sub(Sub::Columns),
    Sub(Sub::Sort),
    Line,
    Item(OnTop),
    Item(FullScreen),
    Sub(Sub::Theme),
    Sub(Sub::Text),
    Sub(Sub::List),
    Sub(Sub::Frame),
];
const SEARCH: &[Entry] = &[
    Item(Search),
    Line,
    Item(Only(None)),
    Item(Only(Some(Kind::Folder))),
    Item(Only(Some(Kind::Document))),
    Item(Only(Some(Kind::Picture))),
    Item(Only(Some(Kind::Video))),
    Item(Only(Some(Kind::Audio))),
    Item(Only(Some(Kind::Archive))),
    Item(Only(Some(Kind::Program))),
    Item(Only(Some(Kind::Code))),
    Line,
    Sub(Sub::Size),
    Sub(Sub::Date),
    Sub(Sub::Others),
    Item(Repeated),
    Item(Inside),
    Line,
    Sub(Sub::Comparing),
    Sub(Sub::History),
    Item(Latest),
];
const HELP: &[Entry] = &[Item(Help), Item(Shortcuts), Item(Update), Item(About)];
/// The favorites change, so their menu is only filled on opening. With nothing inside Windows would not even open it.
const BAR: [&[Entry]; 6] = [FILE, EDIT, VIEW, SEARCH, &[Line], HELP];
const FAVORITES_IN_BAR: i32 = 4;

/// The right button on top of an item.
const ITEM: &[Entry] = &[
    Item(Act(Action::Open)),
    Item(Act(Action::Reveal)),
    Item(Act(Action::OpenWith)),
    Item(Act(Action::Terminal)),
    Line,
    Item(Act(Action::Cut)),
    Item(Act(Action::Copy)),
    Item(Act(Action::CopyTo)),
    Item(Act(Action::MoveTo)),
    Item(Act(Action::CopyName)),
    Item(Act(Action::CopyPath)),
    Sub(Sub::CopyMore),
    Line,
    Item(Act(Action::Link)),
    Item(Act(Action::Rename)),
    Item(Act(Action::Delete)),
    Item(Act(Action::Properties)),
    Line,
    Sub(Sub::Explorer),
    Sub(Sub::Sort),
];
/// The right button on the empty area.
const BACKGROUND: &[Entry] = &[
    Sub(Sub::Looks),
    Sub(Sub::Sort),
    Sub(Sub::Filter),
    Sub(Sub::Columns),
    Line,
    Item(Export),
];

const SORT: &[Entry] = &[
    Item(Sort(Order::Name)),
    Item(Sort(Order::Path)),
    Item(Sort(Order::Kind)),
    Item(Sort(Order::Extension)),
    Item(Sort(Order::Size)),
    Item(Sort(Order::Modified)),
    Item(Sort(Order::Created)),
    Item(Sort(Order::Accessed)),
    Item(Sort(Order::Seen)),
    Item(Sort(Order::Attributes)),
    Line,
    Item(Descending(false)),
    Item(Descending(true)),
];
/// Explorer looks file by file before building its menu, and with more than this the window would stand still.
const MOST_IN_SHELL: usize = 1000;

/// The name always stays: without it the list says nothing.
const COLUMNS: &[Entry] = &[
    Item(Show(Column::Folder)),
    Item(Show(Column::Kind)),
    Item(Show(Column::Size)),
    Item(Show(Column::Modified)),
    Item(Show(Column::Created)),
    Item(Show(Column::Accessed)),
    Item(Show(Column::Seen)),
    Item(Show(Column::Attributes)),
    Line,
    Sub(Sub::Units),
    Item(MoreColumns),
];

const OUTSIDE: &[Entry] = &[Item(InExplorer), Item(InTerminal), Item(Web)];
const COPY_MORE: &[Entry] = &[
    Item(Act(Action::CopyFolder)),
    Item(Act(Action::CopyStem)),
    Item(Act(Action::CopyTable)),
];

const COMPARING: &[Entry] = &[
    Item(Compare(Manner::Case)),
    Item(Compare(Manner::Accents)),
    Item(Compare(Manner::Words)),
    Item(Compare(Manner::Path)),
    Item(Compare(Manner::Regex)),
];

const THEMES: &[Entry] = &[
    Item(Colors(Theme::Windows)),
    Item(Colors(Theme::Light)),
    Item(Colors(Theme::Dark)),
];

const TEXTS: &[Entry] = &[
    Item(Command::Text(Zoom::Larger)),
    Item(Command::Text(Zoom::Smaller)),
    Item(Command::Text(Zoom::Normal)),
];

/// The same menu opens with the right button on a tab.
const WINDOWS: &[Entry] = &[
    Item(NewWindow),
    Item(Tab(Tabbing::New)),
    Line,
    Item(Tab(Tabbing::Close)),
    Item(Tab(Tabbing::Reopen)),
    Line,
    Item(Tab(Tabbing::Next)),
    Item(Tab(Tabbing::Previous)),
];

const FRAME: &[Entry] = &[
    Item(Command::Taste(Taste::MenuBar)),
    Item(Command::Taste(Taste::Foot)),
    Line,
    Item(Command::Taste(Taste::Clear)),
    Item(Command::Taste(Taste::Icon)),
    Item(Command::Taste(Taste::CloseToIcon)),
    Line,
    Item(Command::Taste(Taste::Updates)),
];

const LIST: &[Entry] = &[
    Item(Command::Taste(Taste::Stripes)),
    Item(Command::Taste(Taste::HideAll)),
    Line,
    Item(Command::Taste(Taste::OneClick)),
    Item(Command::Taste(Taste::OpenFolder)),
];

const UNITS: &[Entry] = &[
    Item(Command::Units(Units::Automatic)),
    Item(Command::Units(Units::Bytes)),
    Item(Command::Units(Units::Kilo)),
    Item(Command::Units(Units::Mega)),
];

const SIZES: &[Entry] = &limits(What::Size);
const DATES: &[Entry] = &limits(What::Modified);
const OTHERS: &[Entry] = &[
    Sub(Sub::Created),
    Sub(Sub::Accessed),
    Sub(Sub::Seen),
    Sub(Sub::Attributes),
];
const CREATED: &[Entry] = &limits(What::Created);
const ACCESSED: &[Entry] = &limits(What::Accessed);
const SEEN: &[Entry] = &limits(What::Seen);
const ATTRIBUTES: &[Entry] = &limits(What::Attributes);

/// A separator sets the line that removes the limit apart from the ones that set one.
const fn limits(what: What) -> [Entry; 8] {
    let mut out = [Line; 8];
    out[0] = Item(Limit(what, 0));
    let mut at = 1;
    while at < 7 {
        out[at + 1] = Item(Limit(what, at));
        at += 1;
    }
    out
}

const HISTORY: &[Entry] = &history();

/// A place for each search that may be saved, and then the fixed lines.
const fn history() -> [Entry; history::MOST + 7] {
    let mut out = [Line; history::MOST + 7];
    let mut at = 0;
    while at < history::MOST {
        out[at] = Item(Again(at));
        at += 1;
    }
    out[history::MOST + 1] = Item(KeepHistory);
    out[history::MOST + 2] = Item(Command::Taste(Taste::Suggest));
    out[history::MOST + 3] = Item(ClearHistory);
    out[history::MOST + 5] = Item(KeepRuns);
    out[history::MOST + 6] = Item(ClearRuns);
    out
}

const FAVORITES: &[Entry] = &favorites();

const fn favorites() -> [Entry; favorites::MOST + 3] {
    let mut out = [Line; favorites::MOST + 3];
    out[0] = Item(AddFavorite);
    out[1] = Item(RemoveFavorite);
    out[2] = Item(Organize);
    let mut at = 0;
    while at < favorites::MOST {
        out[at + 3] = Item(Command::Favorite(at));
        at += 1;
    }
    out
}

/// The filters by type, without the rest of the Search menu.
fn filters() -> &'static [Entry] {
    &SEARCH[2..][..9]
}

/// The list and the three thumbnail sizes, without the rest of the View menu.
fn looks() -> &'static [Entry] {
    &VIEW[..Look::ALL.len()]
}

/// Every command that shows up in some menu. Its number in Windows is the position here, starting from 1.
const ALL: &[&[Entry]] = &[
    FILE, EDIT, VIEW, SEARCH, HELP, SORT, COLUMNS, SIZES, DATES, HISTORY, FAVORITES, COMPARING,
    CREATED, ACCESSED, SEEN, ATTRIBUTES, THEMES, TEXTS, WINDOWS, FRAME, LIST, UNITS, WRITING,
    OUTSIDE, COPY_MORE,
];

fn commands() -> impl Iterator<Item = Command> {
    ALL.iter()
        .copied()
        .flatten()
        .filter_map(|entry| match entry {
            Item(command) => Some(*command),
            _ => None,
        })
}

fn number(command: Command) -> u32 {
    let place = commands().position(|c| c == command);
    place.map_or(0, |at| at as u32 + 1)
}

fn command(number: u32) -> Option<Command> {
    commands().nth(number.checked_sub(1)? as usize)
}

/// The commands that can have a key. The saved searches and favorites change places, removing a favorite is the same key as adding it, and the ones of a text field belong to the field itself.
pub fn choosable() -> impl Iterator<Item = Command> {
    commands().filter(|c| {
        !matches!(
            c,
            Again(_) | Command::Favorite(_) | RemoveFavorite | Type(_)
        )
    })
}

/// All the ones that can have a key, in menu order.
pub fn places(t: &Text) -> Vec<Place<Command>> {
    fn walk(t: &Text, entries: &[Entry], path: &str, all: &mut Vec<Place<Command>>) {
        for entry in entries {
            match entry {
                Line => {}
                Item(command) => all.push(Place {
                    command: *command,
                    name: plain(label(t, *command)),
                    path: path.to_owned(),
                }),
                Sub(sub) => {
                    let (title, _, inside) = about(t, *sub);
                    let inside = match sub {
                        Sub::History => &HISTORY[history::MOST..],
                        _ => inside,
                    };
                    walk(t, inside, &format!("{path} › {}", plain(title)), all);
                }
            }
        }
    }
    let mut all = Vec::new();
    for (at, (title, entries)) in t.bar.into_iter().zip(BAR).enumerate() {
        let entries = if at == FAVORITES_IN_BAR as usize {
            &FAVORITES[..3]
        } else {
            entries
        };
        walk(t, entries, &plain(title), &mut all);
    }
    all.retain(|place| place.command != RemoveFavorite);
    all
}

/// Whether the command is in some menu.
#[cfg(test)]
pub fn is_listed(command: Command) -> bool {
    number(command) != 0
}

/// What is about searching the whole computer. The window of a saved list only has the list, and there this is grayed out.
fn is_of_computer(command: Command) -> bool {
    matches!(
        command,
        Options | Web | Latest | Drives | Command::Taste(Taste::Folders)
    )
}

/// The menu line and what it writes in the search field.
fn limit(t: &Text, what: What, at: usize) -> (&'static str, &'static str) {
    match what {
        What::Size => t.sizes[at],
        What::Created => t.created[at],
        What::Accessed => t.accessed[at],
        What::Seen => t.seen[at],
        What::Attributes => t.attributes[at],
        _ => t.dates[at],
    }
}

pub fn label(t: &Text, command: Command) -> &'static str {
    match command {
        Act(action) => match action {
            Action::Open => t.open,
            Action::OpenWith => t.open_with,
            Action::Reveal => t.reveal,
            Action::Cut => t.cut,
            Action::Copy => t.copy,
            Action::CopyTo => t.copy_to,
            Action::MoveTo => t.move_to,
            Action::CopyName => t.copy_name,
            Action::CopyPath => t.copy_path,
            Action::CopyFolder => t.copy_folder,
            Action::CopyStem => t.copy_stem,
            Action::CopyTable => t.copy_table,
            Action::Terminal => t.terminal,
            Action::Link => t.link,
            Action::Rename => t.rename,
            Action::Dates => t.dates_line,
            Action::Delete => t.delete,
            Action::Erase => t.erase,
            Action::Properties => t.properties,
        },
        SelectAll => t.select_all,
        Invert => t.invert,
        Only(kind) => t.filters[filter_place(kind)],
        Limit(what, at) => limit(t, what, at).0,
        Repeated => t.repeated.0,
        Compare(manner) => t.manners[manner as usize],
        Inside => t.inside.0,
        // The text of these is the search itself.
        Again(_) | Command::Favorite(_) => "",
        KeepHistory => t.keep_history,
        ClearHistory => t.clear_history,
        KeepRuns => t.keep_runs,
        ClearRuns => t.clear_runs,
        AddFavorite => t.add_favorite,
        RemoveFavorite => t.remove_favorite,
        Organize => t.organize,
        Sort(order) => t.orders[order as usize],
        Descending(false) => t.ascending,
        Descending(true) => t.descending,
        Show(column) => t.columns[column as usize],
        MoreColumns => t.more_columns,
        As(look) => t.looks[look as usize],
        FilterBar => t.filter_bar,
        Preview => t.preview,
        OnTop => t.on_top,
        Search => t.go_search,
        Latest => t.latest,
        Help => t.help,
        About => t.about,
        Update => t.update_find,
        Options => t.options,
        Drives => t.drives,
        Export => t.export,
        StopExport => t.stop_export,
        Exit => t.exit,
        InExplorer => t.in_explorer,
        InTerminal => t.in_terminal,
        OpenList => t.open_list,
        Web => t.web_line,
        Type(typing) => match typing {
            Typing::Undo => t.undo,
            Typing::Cut => t.cut,
            Typing::Copy => t.copy,
            Typing::Paste => t.paste,
            Typing::Clear => t.clear,
            Typing::All => t.select_all,
        },
        Colors(theme) => t.themes[theme as usize],
        Command::Text(zoom) => t.zooms[zoom as usize],
        NewWindow => t.new_window,
        Tab(how) => t.tabs[how as usize],
        Command::Taste(taste) => t.tastes[taste as usize],
        Shortcuts => t.shortcuts,
        FullScreen => t.full_screen,
        Command::Units(units) => t.units[units as usize],
    }
}

/// The commands that apply one at a time get a little dot, and the ones turned on and off, a check mark.
fn mark(command: Command) -> Mark {
    match command {
        Only(_)
        | Limit(..)
        | Sort(_)
        | Descending(_)
        | As(_)
        | Command::Favorite(_)
        | Command::Units(_)
        | Colors(_) => Mark::Dot,
        Show(_)
        | Repeated
        | Compare(_)
        | FilterBar
        | Preview
        | OnTop
        | FullScreen
        | KeepHistory
        | KeepRuns
        | InExplorer
        | InTerminal
        | Command::Taste(_) => Mark::Check,
        _ => Mark::Never,
    }
}

fn kind_symbol(kind: Option<Kind>) -> u16 {
    match kind {
        None => sign::EVERYTHING,
        Some(Kind::Folder) => sign::FOLDER,
        Some(Kind::Document) => sign::DOCUMENT,
        Some(Kind::Picture) => sign::PICTURE,
        Some(Kind::Video) => sign::VIDEO,
        Some(Kind::Audio) => sign::AUDIO,
        Some(Kind::Archive) => sign::ARCHIVE,
        Some(Kind::Program) => sign::PROGRAM,
        Some(Kind::Code) => sign::CODE,
        Some(Kind::Other) => 0,
    }
}

/// The symbol of a command, or zero for the ones in menus that have none.
fn symbol(command: Command) -> u16 {
    match command {
        Act(action) => match action {
            Action::Open => sign::OPEN,
            Action::OpenWith => sign::OPEN_WITH,
            Action::Reveal => sign::REVEAL,
            Action::Cut => sign::CUT,
            Action::Copy => sign::COPY,
            Action::CopyTo => sign::COPY_TO,
            Action::MoveTo => sign::MOVE_TO,
            Action::CopyName => sign::COPY_NAME,
            Action::CopyPath => sign::COPY_PATH,
            Action::CopyFolder => sign::FOLDER,
            Action::CopyStem => sign::COPY_NAME,
            Action::CopyTable => sign::COLUMNS,
            Action::Terminal => sign::TERMINAL,
            Action::Link => sign::LINK,
            Action::Rename => sign::RENAME,
            Action::Dates => sign::DATES,
            Action::Delete => sign::DELETE,
            Action::Erase => sign::ERASE,
            Action::Properties => sign::PROPERTIES,
        },
        SelectAll => sign::SELECT_ALL,
        Invert => sign::INVERT,
        Only(kind) => kind_symbol(kind),
        AddFavorite => STAR,
        RemoveFavorite => sign::STAR_OFF,
        Organize => sign::ORGANIZE,
        Repeated => sign::REPEATED,
        Inside => sign::INSIDE,
        As(Look::Details) => sign::DETAILS,
        As(Look::Medium) => sign::MEDIUM,
        As(Look::Large) => sign::LARGE,
        As(Look::Huge) => sign::HUGE,
        FilterBar => sign::FILTER,
        Preview => sign::PANE,
        OnTop => sign::PIN,
        Search => LENS,
        Latest => sign::LATEST,
        Help => sign::HELP,
        About => sign::ABOUT,
        Update => sign::UPDATE,
        Options => sign::OPTIONS,
        Drives => sign::DRIVES,
        Export => sign::EXPORT,
        StopExport => sign::STOP,
        OpenList => sign::SAVED,
        Exit => sign::EXIT,
        Type(typing) => match typing {
            Typing::Undo => sign::UNDO,
            Typing::Cut => sign::CUT,
            Typing::Copy => sign::COPY,
            Typing::Paste => sign::PASTE,
            Typing::Clear => sign::ERASE,
            Typing::All => sign::SELECT_ALL,
        },
        Command::Text(Zoom::Larger) => sign::TEXT_UP,
        Command::Text(Zoom::Smaller) => sign::TEXT_DOWN,
        Command::Text(Zoom::Normal) => sign::TEXT_BACK,
        NewWindow => sign::NEW_WINDOW,
        Tab(Tabbing::New) => sign::NEW_TAB,
        Tab(Tabbing::Close) => sign::CLOSE,
        Tab(Tabbing::Reopen) => sign::REOPEN,
        Tab(Tabbing::Next) => sign::FORTH,
        Tab(Tabbing::Previous) => sign::BACK,
        Shortcuts => sign::KEYBOARD,
        FullScreen => sign::FULL_SCREEN,
        Command::Taste(Taste::Folders) => sign::TREE,
        // The favorite's one depends on the filter it keeps. The others are in menus made only of choices, where there is already the mark of what is in effect.
        Limit(..)
        | Again(_)
        | Compare(_)
        | KeepHistory
        | Command::Taste(_)
        | ClearHistory
        | KeepRuns
        | InExplorer
        | InTerminal
        | Web
        | ClearRuns
        | Command::Favorite(_)
        | Sort(_)
        | Descending(_)
        | Show(_)
        | MoreColumns
        | Command::Units(_)
        | Colors(_) => 0,
    }
}

/// The symbol of a note in place of the lines a menu with icons would have.
const NOTE: u16 = sign::ABOUT;

/// The title of a submenu, its symbol and what is inside.
fn about(t: &Text, sub: Sub) -> (&'static str, u16, &'static [Entry]) {
    match sub {
        Sub::Sort => (t.sort, sign::SORT, SORT),
        Sub::Filter => (t.filter, sign::FILTER, filters()),
        Sub::Size => (t.by_size, sign::SIZE, SIZES),
        Sub::Date => (t.by_date, sign::DATE, DATES),
        Sub::Others => (t.by_others, sign::MORE, OTHERS),
        Sub::Created => (t.others[0], 0, CREATED),
        Sub::Accessed => (t.others[1], 0, ACCESSED),
        Sub::Seen => (t.others[2], 0, SEEN),
        Sub::Attributes => (t.others[3], 0, ATTRIBUTES),
        // Windows does not even open a submenu with nothing inside.
        Sub::History => (t.history, sign::HISTORY, &[Line]),
        Sub::Comparing => (t.comparing, sign::COMPARING, COMPARING),
        Sub::Columns => (t.show_columns, sign::COLUMNS, COLUMNS),
        Sub::Looks => (t.show_as, sign::VIEW, looks()),
        Sub::CopyMore => (t.copy_more, sign::COPY_MORE, COPY_MORE),
        Sub::Outside => (t.outside, sign::OUTSIDE, OUTSIDE),
        Sub::Theme => (t.theme, sign::THEME, THEMES),
        Sub::Text => (t.text_size, sign::TEXT_SIZE, TEXTS),
        Sub::Windows => (t.windows, sign::TABS, WINDOWS),
        Sub::Frame => (t.frame, sign::FRAME, FRAME),
        Sub::List => (t.list, sign::LIST, LIST),
        // It is in the columns menu, which has no symbols.
        Sub::Units => (t.unit, 0, UNITS),
        Sub::Explorer => (t.more, sign::MORE, &[Line]),
    }
}

/// A search as a menu line, where `&` would mark a letter and too long a line would go off screen.
fn as_line(search: &str) -> String {
    let mut line: String = search.chars().take(favorites::LONGEST_NAME).collect();
    if line.len() < search.len() {
        line.push('…');
    }
    line.replace('&', "&&")
}

/// A favorite as a menu line, with the filter in the shortcuts column.
fn favorite_line(t: &Text, this: &Favorite) -> String {
    let title = as_line(&arrange::title(t, this));
    match arrange::filter(t, this) {
        Some(filter) => format!("{title}\t{filter}"),
        None => title,
    }
}

/// Takes everything out of the menu, with any submenus it has.
fn clear(menu: HMENU) {
    // SAFETY: the call refuses a menu that does not exist.
    unsafe { while DeleteMenu(menu, 0, MF_BYPOSITION) != 0 {} }
}
impl App {
    /// Builds the top bar. The lines keep the size and the way of drawing themselves, so it is rebuilt when the theme or the monitor scale changes.
    pub fn set_bar(&self) {
        // SAFETY: the menus now belong to the window, which destroys them along with itself. The old bar and background only go after being replaced.
        unsafe {
            EndMenu();
            popup::dress_frames(self.brush());
            let back = CreateSolidBrush(self.palette.get().back);
            let old_back = self.menu_back.replace(back);
            let bar = CreateMenu();
            for (title, entries) in text().bar.into_iter().zip(BAR) {
                let title = Piece {
                    label: title,
                    sub: Some(self.popup(entries)),
                    ..Piece::default()
                };
                title.add(bar, false);
            }
            if let Some(line) = self.update_line() {
                let notice = Piece {
                    label: &line,
                    id: number(Update),
                    is_apart: true,
                    ..Piece::default()
                };
                notice.add(bar, false);
            }
            self.stars.set(GetSubMenu(bar, FAVORITES_IN_BAR));
            // Without the window frame Windows draws its own bar, light in any theme.
            let is_shown = self.tastes.get().has(Taste::MenuBar) && !self.is_full();
            put_bar(self.window, &self.spare_bar, bar, is_shown);
            DeleteObject(old_back);
        }
    }

    fn popup(&self, entries: &[Entry]) -> HMENU {
        let menu = self.bare(entries);
        self.paper(menu);
        menu
    }

    fn bare(&self, entries: &[Entry]) -> HMENU {
        // SAFETY: whoever receives the menu owns it.
        let menu = unsafe { CreatePopupMenu() };
        self.fill_menu(menu, entries);
        menu
    }

    /// Puts our background behind the lines.
    fn paper(&self, menu: HMENU) {
        if self.palette.get().is_system {
            return;
        }
        popup::paper(menu, self.menu_back.get());
    }

    fn put(&self, menu: HMENU, piece: Piece) {
        piece.add(menu, !self.palette.get().is_system);
    }

    /// A grayed out line, in place of the ones the menu would have.
    fn put_note(&self, menu: HMENU, note: &str, symbol: u16) {
        let note = Piece {
            label: note,
            symbol,
            is_off: true,
            ..Piece::default()
        };
        self.put(menu, note);
    }

    fn fill_menu(&self, menu: HMENU, entries: &[Entry]) {
        let (t, keys) = (text(), self.keys.borrow());
        for entry in entries {
            match entry {
                Line => self.put(menu, Piece::default()),
                Item(command) => {
                    let mut line = label(t, *command).to_owned();
                    let key = match command {
                        Type(typing) => Some(typing.key()),
                        _ => keys.first(*command),
                    };
                    if let Some(key) = key {
                        line = format!("{line}\t{}", key.short(t.space_bar));
                    }
                    let piece = Piece {
                        label: &line,
                        id: number(*command),
                        symbol: symbol(*command),
                        mark: mark(*command),
                        ..Piece::default()
                    };
                    self.put(menu, piece);
                }
                Sub(sub) => {
                    let (title, symbol, inside) = about(t, *sub);
                    let inside = if *sub == Sub::Explorer {
                        // What goes in here comes from other programs, and keeps the Windows drawing.
                        self.bare(inside)
                    } else {
                        self.popup(inside)
                    };
                    match sub {
                        Sub::History => self.past.set(inside),
                        Sub::Explorer => self.more.set(inside),
                        _ => {}
                    }
                    let piece = Piece {
                        label: title,
                        sub: Some(inside),
                        symbol,
                        ..Piece::default()
                    };
                    self.put(menu, piece);
                }
            }
        }
    }
    /// Puts in the menu the searches saved so far, from newest to oldest.
    fn fill_past(&self, menu: HMENU) {
        clear(menu);
        let searches = history::load(SETTINGS);
        for (at, search) in searches.iter().enumerate() {
            let piece = Piece {
                label: &as_line(search),
                id: number(Again(at)),
                ..Piece::default()
            };
            self.put(menu, piece);
        }
        if searches.is_empty() {
            self.put_note(menu, text().no_history, 0);
        }
        self.fill_menu(menu, &HISTORY[history::MOST..]);
    }

    fn fill_favorites(&self, menu: HMENU) {
        clear(menu);
        let change = if self.star.get() == Some(true) {
            RemoveFavorite
        } else {
            AddFavorite
        };
        self.fill_menu(menu, &[Item(change), Item(Organize), Line]);
        let all = match favorites::load(SETTINGS) {
            Ok(all) if all.is_empty() => return self.put_note(menu, text().no_favorites, NOTE),
            Ok(all) => all,
            Err(_) => return self.put_note(menu, text().failed, NOTE),
        };
        let mut at = 0;
        for group in all.chunk_by(Favorite::is_beside) {
            let folder = &group[0].folder;
            let inside = (!folder.is_empty()).then(|| self.popup(&[]));
            for this in group {
                let command = Command::Favorite(at);
                let piece = Piece {
                    label: &favorite_line(text(), this),
                    id: number(command),
                    symbol: this.kind.map_or(LENS, |kind| kind_symbol(Some(kind))),
                    mark: mark(command),
                    ..Piece::default()
                };
                self.put(inside.unwrap_or(menu), piece);
                at += 1;
            }
            if inside.is_some() {
                let piece = Piece {
                    label: &as_line(folder),
                    sub: inside,
                    symbol: sign::FOLDER,
                    ..Piece::default()
                };
                self.put(menu, piece);
            }
        }
    }

    /// Asks which folder to put a favorite in, below the button of the screen that is open. `now` is the folder it is in. `None` if the user gave up.
    pub fn folder_menu(&self, button: HWND, folders: &[String], now: &str) -> Option<Folder> {
        let t = text();
        let menu = self.popup(&[]);
        // After the command numbers, otherwise the menu opening would take these lines for them.
        let first = commands().count() as u32 + 1;
        let put = |label: &str, at: usize, mark: Mark, is_on: bool| {
            let piece = Piece {
                label,
                id: first + at as u32,
                mark,
                is_on,
                ..Piece::default()
            };
            self.put(menu, piece);
        };
        put(t.no_folder, 0, Mark::Dot, now.is_empty());
        for (at, folder) in folders.iter().enumerate() {
            put(&as_line(folder), at + 1, Mark::Dot, folder == now);
        }
        self.put(menu, Piece::default());
        put(t.new_folder, folders.len() + 1, Mark::Never, false);
        let mut area = RECT::default();
        // SAFETY: the call only fills in the rectangle, and the menu was created here.
        let picked = unsafe {
            GetWindowRect(button, &mut area);
            let at = POINT {
                x: area.left,
                y: area.bottom + self.scale(TIGHT),
            };
            let picked = self.show(menu, at, TPM_LEFTALIGN);
            DestroyMenu(menu);
            picked
        };
        let at = picked.checked_sub(first)? as usize;
        Some(match at.checked_sub(1) {
            None => Folder::Out,
            Some(at) => folders.get(at).cloned().map_or(Folder::New, Folder::In),
        })
    }

    /// The menus of the bar in one, below the field, for full screen. With the letter of one of them, that one opens right away.
    pub fn whole_menu(&self, bar: HMENU, letter: usize) {
        let menu = self.popup(&[]);
        let field = self.field();
        let mut at = POINT {
            x: field.left,
            y: field.bottom + self.scale(TIGHT),
        };
        // SAFETY: the menu is created and destroyed here, after giving back the submenus, which belong to the bar. The messages are for our window.
        let picked = unsafe {
            for (place, title) in text().bar.into_iter().enumerate() {
                let piece = Piece {
                    label: title,
                    sub: Some(GetSubMenu(bar, place as i32)),
                    ..Piece::default()
                };
                self.put(menu, piece);
            }
            ClientToScreen(self.window, &mut at);
            let (message, key) = if letter == 0 {
                (WM_KEYDOWN, VK_DOWN as usize)
            } else {
                (WM_CHAR, letter)
            };
            PostMessageW(self.window, message, key, 0);
            let picked = self.show(menu, at, TPM_LEFTALIGN);
            while RemoveMenu(menu, 0, MF_BYPOSITION) != 0 {}
            DestroyMenu(menu);
            picked
        };
        self.picked(picked);
    }

    /// The saved searches, right below the arrow.
    pub fn past_menu(&self, by_key: bool) {
        let (mut at, side) = under(&self.past_button());
        // SAFETY: the menu is created and destroyed here, and the messages are for our window.
        let picked = unsafe {
            ClientToScreen(self.window, &mut at);
            let menu = self.popup(&[]);
            self.fill_past(menu);
            if by_key {
                // Someone who opened it from the keyboard expects to be on the first line already.
                PostMessageW(self.window, WM_KEYDOWN, VK_DOWN as usize, 0);
            }
            self.is_past_open.set(true);
            self.repaint_field();
            let picked = self.show(menu, at, side);
            self.is_past_open.set(false);
            self.feel_again();
            DestroyMenu(menu);
            // The click on the arrow with the menu open only closes it. Without this it would open again.
            let mut click = MSG::default();
            let (kind, look) = (WM_LBUTTONDOWN, PM_NOREMOVE);
            if PeekMessageW(&mut click, self.window, kind, kind, look) != 0
                && super::is_inside(&self.past_button(), click.lParam)
            {
                PeekMessageW(&mut click, self.window, kind, kind, PM_REMOVE);
            }
            picked
        };
        self.picked(picked);
    }

    /// Whether the command can be used now and whether it is already in effect.
    pub fn state(&self, command: Command) -> (bool, bool) {
        let extra = self.extra_order.borrow().as_ref().map(|order| order.1);
        let (order, is_descending) = self.order.get();
        let is_on = match command {
            Only(kind) => self.kind.get() == kind,
            Limit(what, at) => says(&self.asked.borrow(), what, limit(text(), what, at).1),
            Repeated => says(&self.asked.borrow(), What::Repeated, text().repeated.1),
            Compare(manner) => self.manners.get().has(manner),
            Sort(this) => this == order && extra.is_none(),
            Descending(this) => this == extra.unwrap_or(is_descending),
            Show(column) => self.columns.borrow().contains(&column),
            As(look) => self.look.get() == look,
            FilterBar => self.has_filters.get(),
            Preview => self.pane.is_on(),
            OnTop => self.is_on_top.get(),
            KeepHistory => self.keeps_history.get(),
            KeepRuns => runs::is_on(SETTINGS),
            InExplorer => explorer::is_on(),
            InTerminal => terminal::is_on(),
            Command::Taste(taste) => self.tastes.get().has(taste),
            Colors(theme) => Theme::load() == theme,
            Command::Units(units) => self.tastes.get().units == units,
            FullScreen => self.is_full(),
            Command::Favorite(at) if self.star.get() == Some(true) => {
                let all = favorites::load(SETTINGS).unwrap_or_default();
                let this = self.favorite();
                this.is_some_and(|this| all.get(at).is_some_and(|old| old.is_same(&this)))
            }
            _ => false,
        };
        let can = match command {
            Act(action) => match (&*self.menu_rows.borrow(), &*self.only.borrow()) {
                (Some(rows), _) => action.suits(rows),
                (None, Some((_, row))) => action.suits(std::slice::from_ref(row)),
                // Which ones they are is only known by asking the service, and that is left for when someone chooses the command.
                (None, None) => match self.selection.borrow().items.len() {
                    0 => false,
                    1 => true,
                    _ => action.takes_many(),
                },
            },
            SelectAll | Invert | Export => self.view.borrow().total > 0,
            // With the whole field being an expression, the term these lines write would be a piece of it.
            Limit(..) | Repeated => !self.manners.get().has(Manner::Regex),
            StopExport => self.export_state.get() == Some(false),
            ClearHistory => !history::load(SETTINGS).is_empty(),
            ClearRuns => !runs::is_empty(SETTINGS),
            AddFavorite => self.star.get().is_some(),
            // If the list could not be read, the screen says why.
            Organize => favorites::load(SETTINGS).map_or(true, |all| !all.is_empty()),
            // The grid has no columns.
            Show(_) | MoreColumns => !self.look.get().is_grid(),
            _ if is_of_computer(command) => self.shelf.is_none(),
            Type(typing) => typing.suits(self.writing.get()),
            Command::Text(zoom) => zoom.from(self.tastes.get().text).is_some(),
            Tab(how) => self.tabs.can(how),
            Command::Taste(Taste::CloseToIcon) => self.tastes.get().has(Taste::Icon),
            _ => true,
        };
        (can, is_on)
    }

    /// What to draw the lines of this window's menus with.
    pub fn sheet(&self) -> Sheet {
        let [common, _, symbols, arrows, _] = self.fonts.get();
        Sheet {
            window: self.window,
            brush: self.brush(),
            fonts: [common, symbols, arrows],
        }
    }

    /// Sets the check marks and what is grayed out right before a menu shows up.
    pub fn menu_opening(&self, menu: HMENU) {
        self.opening.set(menu);
        if menu == self.more.get() {
            self.add_shell(menu);
            return;
        }
        if menu == self.past.get() {
            self.fill_past(menu);
        } else if menu == self.stars.get() {
            self.fill_favorites(menu);
        }
        // SAFETY: the calls only query and change the state of the lines of the menu that is opening.
        unsafe {
            for at in 0..GetMenuItemCount(menu).max(0) as u32 {
                let Some(command) = command(GetMenuItemID(menu, at as i32)) else {
                    continue;
                };
                let (can, is_on) = self.state(command);
                let item = MENUITEMINFOW {
                    cbSize: size_of::<MENUITEMINFOW>() as u32,
                    fMask: MIIM_STATE,
                    fState: if can { MFS_ENABLED } else { MFS_DISABLED }
                        | if is_on { MFS_CHECKED } else { MFS_UNCHECKED }
                        | if command == Act(Action::Open) {
                            MFS_DEFAULT
                        } else {
                            0
                        },
                    ..Default::default()
                };
                SetMenuItemInfoW(menu, at, 1, &item);
            }
        }
    }

    /// Fills the submenu with what Explorer would show for the items the menu was opened on.
    fn add_shell(&self, menu: HMENU) {
        if self.shell.borrow().is_some() {
            return;
        }
        let rows = self.menu_rows.borrow().clone();
        // SAFETY: the calls only change the cursor and query the keyboard. The removed line is the separator that was holding the place.
        unsafe {
            let arrow = SetCursor(LoadCursorW(std::ptr::null_mut(), IDC_WAIT));
            let all = super::is_down(VK_SHIFT);
            let filled = match rows {
                Some(rows) if rows.len() <= MOST_IN_SHELL => ShellMenu::of(&rows)
                    .and_then(|shell| shell.replace(menu, all).map(|()| shell))
                    .map_err(|_| text().gone),
                _ => Err(text().too_many_here),
            };
            match filled {
                Ok(shell) => _ = self.shell.replace(Some(Rc::new(shell))),
                Err(why) => {
                    // The reason, in a grayed out line, in place of the commands.
                    clear(menu);
                    self.paper(menu);
                    self.put_note(menu, why, 0);
                }
            }
            SetCursor(arrow);
        }
    }

    /// The messages that concern Explorer's menu, while it is open.
    pub fn shell_message(&self, message: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        let shell = self.shell.borrow().clone()?;
        shell.handle(message, w, l)
    }

    pub fn picked(&self, number: u32) {
        if let Some(command) = command(number) {
            self.run(command);
        }
    }

    pub fn run(&self, command: Command) {
        match command {
            Act(action) => self.act(action),
            SelectAll => self.select_all(),
            Invert => self.invert_choice(),
            Only(kind) => self.filter(kind),
            Limit(what, at) => self.limit(what, limit(text(), what, at).1),
            Repeated => {
                let is_on = self.state(Repeated).1;
                self.limit(What::Repeated, if is_on { "" } else { text().repeated.1 });
            }
            Compare(manner) => self.compare(manner),
            Inside => self.look_inside(),
            Again(at) => {
                if let Some(search) = history::load(SETTINGS).get(at) {
                    self.write(search);
                }
            }
            KeepHistory => {
                self.keeps_history.set(!self.keeps_history.get());
                self.spread();
            }
            ClearHistory => history::clear(SETTINGS),
            KeepRuns => super::warn_if(runs::turn(SETTINGS, !runs::is_on(SETTINGS)).is_err()),
            OpenList => self.open_list(),
            Web => self.web(self.window),
            InExplorer => super::warn_if(explorer::turn(!explorer::is_on()).is_err()),
            InTerminal => super::warn_if(terminal::turn(!terminal::is_on()).is_err()),
            ClearRuns => {
                super::warn_if(runs::clear(SETTINGS).is_err());
                snout::prefs::tell_all(super::extras::COUNTED);
            }
            AddFavorite | RemoveFavorite => self.toggle_favorite(),
            Organize => self.organize(),
            Command::Favorite(at) => {
                let all = favorites::load(SETTINGS).unwrap_or_default();
                if let Some(this) = all.get(at) {
                    self.open_favorite(this);
                }
            }
            Sort(order) => {
                if order != self.order.get().0 || self.extra_order.borrow().is_some() {
                    self.sort_by(super::next_order(self.order.get(), order));
                }
            }
            Descending(is_descending) => {
                let extra = self.extra_order.borrow().clone();
                match extra {
                    Some((field, _)) => self.set_extra_order(field, is_descending),
                    None => self.set_order((self.order.get().0, is_descending)),
                }
            }
            Show(column) => self.toggle_column(column),
            MoreColumns => self.more_columns(),
            As(look) => self.set_look(look),
            FilterBar => {
                self.has_filters.set(!self.has_filters.get());
                self.arrange();
                self.spread();
            }
            Preview => self.toggle_pane(),
            OnTop => self.keep_on_top(!self.is_on_top.get()),
            Search => self.focus_search(),
            Latest => self.latest(),
            Help => self.help(),
            About => {
                let version = env!("CARGO_PKG_VERSION");
                self.tell("Snout", &text().about_body.replace('*', version));
            }
            Update => self.update(),
            Options => self.options(),
            Drives => self.drives(self.window),
            Export => self.export(),
            StopExport => self.stop_exporting(),
            Type(typing) => typing.act(self.writing.get()),
            Exit => {
                // SAFETY: the window is ours.
                unsafe { PostMessageW(self.window, WM_CLOSE, 0, 0) };
            }
            Colors(theme) => {
                super::warn_if(theme.save().is_err());
                prefs::announce();
            }
            Command::Text(zoom) => self.zoom(zoom),
            NewWindow => self.new_window(Start::window()),
            Tab(how) => self.tab(how),
            Command::Taste(taste) => {
                let is_on = self.tastes.get().has(taste);
                let mut done = Tastes::keep(SETTINGS, taste, !is_on);
                if taste == Taste::Icon {
                    // Another process shows the icon, and it only does what it is asked when it starts.
                    done = done.and_then(|()| hotkey::renew());
                }
                super::warn_if(done.is_err());
                prefs::announce();
            }
            Shortcuts => self.shortcuts(self.window),
            FullScreen => self.toggle_full(),
            Command::Units(units) => {
                super::warn_if(Tastes::keep_units(SETTINGS, units).is_err());
                prefs::announce();
            }
        }
    }

    pub fn tell(&self, title: &str, body: &str) {
        let page = Page {
            title,
            body,
            secondary: text().close,
            ..Page::default()
        };
        if let Ok(panel) = Panel::open_over(self.window) {
            panel.ask(&page);
        }
    }

    /// Asks the window itself to open the options screen after this message is over.
    pub fn options_soon(&self) {
        // SAFETY: the window is ours.
        unsafe { PostMessageW(self.window, WM_COMMAND, number(Options) as usize, 0) };
    }

    /// Reads the keys again and, if they changed, rebuilds the menus, which show them beside each line.
    pub fn follow_keys(&self) {
        let new = Keys::load(SETTINGS).unwrap_or_default();
        if *self.keys.borrow() != new {
            self.keys.replace(new);
            self.set_bar();
            super::repaint(self.list);
        }
    }

    /// Shows a menu and returns the number of the chosen line, or zero.
    pub fn track(&self, entries: &[Entry], at: POINT) -> u32 {
        let menu = self.popup(entries);
        let picked = self.show(menu, at, TPM_LEFTALIGN);
        // SAFETY: the menu was created here and has already closed.
        unsafe { DestroyMenu(menu) };
        picked
    }

    fn show(&self, menu: HMENU, at: POINT, side: u32) -> u32 {
        let flags = TPM_RETURNCMD | TPM_RIGHTBUTTON | side;
        // SAFETY: the menu and the window are ours.
        unsafe { TrackPopupMenuEx(menu, flags, at.x, at.y, self.window, std::ptr::null()) as u32 }
    }

    /// Menu of the selected items, at the place of the click or, from the keyboard, beside the item.
    pub fn item_menu(&self, place: Option<POINT>) {
        self.settle();
        if self.selection.borrow().items.is_empty() {
            return;
        }
        // The list keeps updating with the menu open. What counts are the items it was opened on.
        let rows: Result<Rc<[Row]>, Trouble> = self.chosen_rows().map(Rc::from);
        if rows == Err(Trouble::Gone) {
            return super::warn_if(true);
        }
        let at = place.unwrap_or_else(cursor);
        self.menu_rows.replace(rows.clone().ok());
        let picked = self.track(ITEM, at);
        self.menu_rows.replace(None);
        let shell = self.shell.replace(None);
        self.more.set(std::ptr::null_mut());
        if picked >= shell::FIRST {
            if let Some(shell) = &shell {
                let used = self.trail.borrow_mut().used();
                self.remember(used);
                super::warn_if(shell.invoke(picked, self.window, at).is_err());
            }
        } else if let Some(Act(action)) = command(picked) {
            match &rows {
                Ok(rows) => self.act_on(action, rows),
                Err(trouble) => self.explain(*trouble),
            }
        } else {
            self.picked(picked);
        }
        if shell.is_some() {
            drop(shell);
            // SAFETY: the call only unloads libraries no one uses anymore. Zero means without waiting.
            unsafe { CoFreeUnusedLibrariesEx(0, 0) };
            snout::memory::give_back();
        }
    }

    /// A loose menu with these lines, below `area`. Returns the position of the chosen one.
    pub fn pick_line(&self, lines: &[&str], area: &RECT) -> Option<usize> {
        let menu = self.popup(&[]);
        // With the number of a command, the line would get that command's mark and grayed state.
        let first = commands().count() as u32 + 1;
        for (at, line) in lines.iter().enumerate() {
            let piece = Piece {
                label: line,
                id: first + at as u32,
                ..Piece::default()
            };
            self.put(menu, piece);
        }
        let at = POINT {
            x: area.right,
            y: area.bottom,
        };
        let picked = self.show(menu, at, TPM_RIGHTALIGN);
        // SAFETY: the menu was created here and has already closed.
        unsafe { DestroyMenu(menu) };
        picked.checked_sub(first).map(|at| at as usize)
    }

    pub fn background_menu(&self) {
        let picked = self.track(BACKGROUND, cursor());
        self.picked(picked);
    }

    pub fn tabs_menu(&self) {
        let picked = self.track(WINDOWS, cursor());
        self.picked(picked);
    }

    pub fn column_menu(&self) {
        let picked = self.track(COLUMNS, cursor());
        self.picked(picked);
    }

    /// All the filters, for when they do not fit in the bar.
    pub fn filter_menu(&self, below: HWND) {
        let area = super::client_area(below);
        let mut at = POINT {
            x: area.left,
            y: area.bottom,
        };
        // SAFETY: the window is ours and the point is only converted.
        unsafe { ClientToScreen(below, &mut at) };
        let picked = self.track(filters(), at);
        self.picked(picked);
    }

    pub fn menu_by_key(&self) {
        self.settle();
        let Some(at) = self.current() else {
            return self.background_menu();
        };
        let mut area = RECT {
            left: LVIR_LABEL as i32,
            ..Default::default()
        };
        send(
            self.list,
            LVM_GETITEMRECT,
            at as usize,
            (&raw mut area) as isize,
        );
        // The item may have scrolled off screen.
        let mut place = POINT {
            x: area.left,
            y: area.bottom.clamp(0, super::client_area(self.list).bottom),
        };
        // SAFETY: the window is ours and the point is only converted.
        unsafe { ClientToScreen(self.list, &mut place) };
        self.item_menu(Some(place));
    }
}

/// A window only destroys the bar that is on it, so the old one is up to us.
fn swap_bar(window: HWND, bar: HMENU) {
    // SAFETY: the window is ours and the bar now belongs to it. Destroying one that does not exist does nothing.
    unsafe {
        let old = GetMenu(window);
        SetMenu(window, bar);
        DestroyMenu(old);
    }
}

/// Puts a new bar in place of the old one. Someone who does not want the bar showing has it kept in `spare`, so that Alt has something to show.
fn put_bar(window: HWND, spare: &Cell<HMENU>, bar: HMENU, is_shown: bool) {
    let none = std::ptr::null_mut();
    let (here, aside) = if is_shown { (bar, none) } else { (none, bar) };
    swap_bar(window, here);
    // SAFETY: the stored one is on no window. If Alt was showing it, it already came off on the line above, and the call refuses.
    unsafe { DestroyMenu(spare.replace(aside)) };
}

/// Where the menu of a button on the right end opens: below it, with the two ends aligned, and not at the other end of the window.
fn under(button: &RECT) -> (POINT, u32) {
    let corner = POINT {
        x: button.right,
        y: button.bottom,
    };
    (corner, TPM_RIGHTALIGN)
}

fn cursor() -> POINT {
    let mut at = POINT::default();
    // SAFETY: the structure is only filled in.
    unsafe { GetCursorPos(&mut at) };
    at
}

impl Action {
    pub fn takes_many(self) -> bool {
        !matches!(self, Self::OpenWith | Self::Terminal)
    }

    /// Whether the action makes sense on these items. The root of a disk cannot be renamed, taken elsewhere or deleted from here.
    pub fn suits(self, rows: &[Row]) -> bool {
        let suits = |row: &Row| match self {
            // The service sends without a name the item that ceased to exist.
            _ if row.name.is_empty() => false,
            Self::OpenWith => !row.is_dir,
            Self::Cut
            | Self::CopyTo
            | Self::MoveTo
            | Self::Rename
            | Self::Dates
            | Self::Delete
            | Self::Erase => !row.folder.is_empty(),
            _ => true,
        };
        match rows {
            [] => false,
            [row] => suits(row),
            rows => self.takes_many() && rows.iter().all(suits),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use snout::design::SYMBOLS;
    use std::collections::HashSet;

    fn titles(t: &Text, entries: &[Entry]) -> Vec<&'static str> {
        let title = |entry: &Entry| match entry {
            Line => None,
            Item(command) => Some(label(t, *command)),
            Sub(sub) => Some(about(t, *sub).0),
        };
        entries.iter().filter_map(title).collect()
    }

    #[test]
    fn each_command_has_its_own_number() {
        let all: Vec<Command> = commands().collect();
        for (at, this) in all.iter().enumerate() {
            assert_eq!(number(*this), at as u32 + 1, "{this:?} shows up twice");
            assert_eq!(command(at as u32 + 1), Some(*this));
        }
        assert_eq!(command(0), None);
        assert_eq!(command(all.len() as u32 + 1), None);
        assert!((all.len() as u32) < shell::FIRST);
        // The right button cannot have a command the bar does not know.
        for entry in ITEM.iter().chain(BACKGROUND) {
            if let Item(command) = entry {
                assert_ne!(number(*command), 0, "{command:?}");
            }
        }
    }

    /// The shortcuts screen has to show all of them, and the name alone sometimes does not say which one it is.
    #[test]
    fn each_command_that_can_have_a_key_has_name_and_path() {
        for t in snout::text::BOTH {
            let all = places(t);
            let mut seen = HashSet::new();
            for place in &all {
                assert!(!place.name.is_empty() && !place.name.contains('&'));
                assert!(
                    seen.insert((&place.name, &place.path)),
                    "{} in {} shows up twice",
                    place.name,
                    place.path
                );
            }
            assert_eq!(all.len(), choosable().count());
            for command in choosable() {
                assert!(all.iter().any(|p| p.command == command), "{command:?}");
            }
        }
    }

    /// Two lines with the same letter make the keyboard only move between them, instead of choosing.
    #[test]
    fn menu_letters_do_not_repeat() {
        let lists = [
            FILE,
            EDIT,
            VIEW,
            SEARCH,
            HELP,
            ITEM,
            BACKGROUND,
            SORT,
            COLUMNS,
            SIZES,
            DATES,
            OTHERS,
            CREATED,
            ACCESSED,
            SEEN,
            ATTRIBUTES,
            COMPARING,
            &HISTORY[history::MOST..],
            &FAVORITES[..3],
            looks(),
            WRITING,
            THEMES,
            TEXTS,
            WINDOWS,
            FRAME,
            LIST,
            UNITS,
            OUTSIDE,
            COPY_MORE,
        ];
        let menus = snout::text::BOTH.into_iter().flat_map(|t| {
            let bar = std::iter::once(t.bar.to_vec());
            bar.chain(lists.map(|list| titles(t, list)))
        });
        for menu in menus {
            let mut seen = HashSet::new();
            for title in menu {
                let letter = title
                    .split_once('&')
                    .and_then(|(_, rest)| rest.chars().next())
                    .unwrap_or_else(|| panic!("{title} has no letter"));
                let letter = letter.to_lowercase().to_string();
                assert!(seen.insert(letter), "{title} repeats the letter");
            }
        }
    }

    /// The symbols of each menu, line by line. The favorites are left out, because theirs depends on the filter.
    fn signs() -> Vec<Vec<(Entry, u16)>> {
        let rest = [ITEM, BACKGROUND, filters(), looks()];
        let menus = ALL.iter().copied().chain(rest).map(|menu| {
            let signs = menu.iter().filter_map(|entry| match entry {
                Line | Item(Command::Favorite(_)) => None,
                Item(command) => Some((*entry, symbol(*command))),
                Sub(sub) => Some((*entry, about(text(), *sub).1)),
            });
            signs.collect()
        });
        menus.collect()
    }

    /// Two commands with the same drawing, close to each other, hinder more than they help.
    #[test]
    fn symbols_of_a_menu_do_not_repeat() {
        for menu in signs() {
            let mut seen = HashSet::new();
            for (entry, sign) in menu {
                assert!(
                    sign == 0 || seen.insert(sign),
                    "{entry:?} repeats the symbol"
                );
            }
        }
    }

    /// A line with no icon among others with one looks like a bug, and not a choice.
    #[test]
    fn menu_with_icons_has_one_on_every_line() {
        for menu in signs() {
            let has_signs = menu.iter().any(|(_, sign)| *sign != 0);
            for (entry, sign) in menu {
                assert_eq!(sign != 0, has_signs, "{entry:?} has no icon");
            }
        }
        assert_ne!(NOTE, 0);
    }

    /// Windows 10 only has the older font, and a symbol missing from it shows up as an empty box.
    #[test]
    fn symbols_exist_in_both_windows_fonts() {
        let all = signs().concat().into_iter().map(|(_, sign)| sign);
        let units: Vec<u16> = all.chain([NOTE]).filter(|sign| *sign != 0).collect();
        for name in SYMBOLS {
            let missing = snout::design::missing(name, &units);
            assert!(missing.is_empty(), "{name}: {missing:X?}");
        }
    }

    #[test]
    fn only_what_can_be_in_effect_has_a_mark() {
        assert_eq!(mark(Sort(Order::Name)), Mark::Dot);
        assert_eq!(mark(Show(Column::Size)), Mark::Check);
        assert_eq!(mark(Act(Action::Open)), Mark::Never);
        assert_eq!(mark(MoreColumns), Mark::Never);
        let columns = COLUMNS.strip_suffix(&[Item(MoreColumns)]).unwrap();
        // A list of choices does not mix the two marks.
        let limits = [SIZES, DATES, CREATED, ACCESSED, SEEN, ATTRIBUTES];
        let others = [SORT, columns, COMPARING, filters(), looks()];
        let tastes = [THEMES, FRAME, LIST, UNITS];
        for list in limits.into_iter().chain(others).chain(tastes) {
            let marks = list.iter().filter_map(|entry| match entry {
                Item(command) => Some(mark(*command)),
                _ => None,
            });
            let marks: Vec<Mark> = marks.collect();
            assert!(marks.iter().all(|mark| *mark == marks[0]) && marks[0] != Mark::Never);
        }
    }

    #[test]
    fn search_becomes_a_menu_line() {
        assert_eq!(as_line("foto praia"), "foto praia");
        assert_eq!(as_line("fotos & vídeos"), "fotos && vídeos");
        let long = as_line(&"é".repeat(61));
        assert_eq!(long, format!("{}…", "é".repeat(60)));
        assert_eq!(as_line(&"é".repeat(60)), "é".repeat(60));
    }

    #[test]
    fn new_bar_takes_the_place_of_the_old_one() {
        // SAFETY: the window never shows, and is destroyed here with whatever bar is on it.
        unsafe {
            let none = std::ptr::null_mut();
            let window = CreateWindowExW(
                0,
                windows_sys::core::w!("STATIC"),
                std::ptr::null(),
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                none,
                none,
                none,
                std::ptr::null(),
            );
            let bars = [CreateMenu(), CreateMenu(), CreateMenu()];
            for bar in bars {
                swap_bar(window, bar);
                assert_eq!(GetMenu(window), bar);
            }
            assert_eq!(bars.map(|bar| IsMenu(bar)), [0, 0, 1]);
            // Hidden, the bar stays whole outside the window, and goes back to it or leaves memory when another one arrives.
            let spare = Cell::new(none);
            let bars = [CreateMenu(), CreateMenu(), CreateMenu(), CreateMenu()];
            for (bar, is_shown) in bars.into_iter().zip([true, false, false, true]) {
                put_bar(window, &spare, bar, is_shown);
                assert_eq!(GetMenu(window), if is_shown { bar } else { none });
                assert_eq!(spare.get(), if is_shown { none } else { bar });
                assert_eq!(IsMenu(bar), 1);
            }
            assert_eq!(bars.map(|bar| IsMenu(bar)), [0, 0, 0, 1]);
            DestroyWindow(window);
            assert_eq!(IsMenu(bars[3]), 0);
        }
    }

    #[test]
    fn history_opens_below_the_arrow() {
        let arrow = RECT {
            left: 938,
            top: 4,
            right: 976,
            bottom: 42,
        };
        let (at, side) = under(&arrow);
        assert_eq!((at.x, at.y, side), (976, 42, TPM_RIGHTALIGN));
    }

    #[test]
    fn favorite_shows_the_filter_beside_it() {
        for t in snout::text::BOTH {
            let line = |search, kind| favorite_line(t, &Favorite::new(search, kind).unwrap());
            let pictures = plain(t.filters[filter_place(Some(Kind::Picture))]);
            assert_eq!(line("a & b", None), "a && b");
            let both = line("a & b", Some(Kind::Picture));
            assert_eq!(both, format!("a && b\t{pictures}"));
            assert_eq!(line("", Some(Kind::Picture)), pictures);
            assert_eq!(
                arrange::detail(t, &Favorite::new("", Some(Kind::Picture)).unwrap()),
                ""
            );
            // With a name, the name is what shows, and the search is left for the organize screen.
            let named = |search, kind| Favorite {
                name: "Férias & cia".into(),
                ..Favorite::new(search, kind).unwrap()
            };
            assert_eq!(favorite_line(t, &named("praia", None)), "Férias && cia");
            assert_eq!(arrange::detail(t, &named("praia", None)), "praia");
            let both = named("praia", Some(Kind::Picture));
            assert_eq!(
                favorite_line(t, &both),
                format!("Férias && cia\t{pictures}")
            );
            assert_eq!(arrange::detail(t, &both), format!("praia · {pictures}"));
            let only = named("", Some(Kind::Picture));
            assert_eq!(
                favorite_line(t, &only),
                format!("Férias && cia\t{pictures}")
            );
            assert_eq!(arrange::detail(t, &only), pictures);
        }
    }

    /// The longest name the field accepts shows whole in the menu.
    #[test]
    fn long_name_is_not_cut() {
        let name = "é".repeat(favorites::LONGEST_NAME);
        assert_eq!(as_line(&name), name);
    }

    #[test]
    fn favorites_menu_is_where_the_bar_says() {
        assert_eq!(BAR[FAVORITES_IN_BAR as usize], [Line]);
        for t in snout::text::BOTH {
            let title = plain(t.bar[FAVORITES_IN_BAR as usize]);
            assert!(["Favoritos", "Favorites"].contains(&title.as_str()));
        }
    }

    #[test]
    fn saved_list_only_grays_out_what_is_about_the_computer() {
        let off: Vec<Command> = commands().filter(|c| is_of_computer(*c)).collect();
        let folders = Command::Taste(Taste::Folders);
        assert_eq!(off, [Options, Drives, folders, Latest, Web]);
    }

    #[test]
    fn filters_are_only_the_types() {
        let all = std::iter::once(None).chain(Kind::ALL[..8].iter().copied().map(Some));
        let all: Vec<Entry> = all.map(|kind| Item(Only(kind))).collect();
        assert_eq!(filters(), all);
    }

    #[test]
    fn view_as_has_the_list_and_the_sizes_in_order() {
        let all: Vec<Entry> = Look::ALL.map(|look| Item(As(look))).into();
        assert_eq!(looks(), all);
    }

    #[test]
    fn disk_root_cannot_be_deleted_or_renamed() {
        let root = Row {
            is_dir: true,
            name: b"C:".to_vec(),
            ..Default::default()
        };
        let file = Row {
            name: b"a.txt".to_vec(),
            folder: b"C:".to_vec(),
            ..Default::default()
        };
        let suits = |action: Action, rows: &[&Row]| {
            let rows: Vec<Row> = rows.iter().map(|r| Row::clone(r)).collect();
            action.suits(&rows)
        };
        let risky = [Action::Cut, Action::Rename, Action::Delete, Action::Erase];
        for action in risky.into_iter().chain([Action::CopyTo, Action::MoveTo]) {
            assert!(!suits(action, &[&root]), "{action:?}");
            assert!(suits(action, &[&file]), "{action:?}");
            // One disk among the others counts for all.
            assert!(!suits(action, &[&file, &root]), "{action:?}");
        }
        assert!(suits(Action::Properties, &[&root]) && suits(Action::Link, &[&root, &file]));
        assert!(suits(Action::OpenWith, &[&file]) && !suits(Action::OpenWith, &[&root]));

        assert!(
            !suits(Action::OpenWith, &[&file, &file]),
            "it is one at a time"
        );
        let several = [Action::Open, Action::Copy, Action::Link, Action::Delete];
        for action in several.into_iter().chain([Action::MoveTo, Action::Rename]) {
            assert!(suits(action, &[&file, &file]), "{action:?}");
            assert!(!suits(action, &[]), "{action:?}");
            assert!(!suits(action, &[&file, &Row::default()]), "{action:?}");
        }
    }
}
