//! The menus: what is in each one, the shortcuts and how each line appears.
//!
//! The order, the texts and the symbols are those of Windows, in `window/menu.rs`. Only what already works on Linux goes in here: a line that never lights up is worse than a missing one.

use super::field::Typing;
pub use super::line::ORDERS as ORDER_OF;
use super::popup::{Mark, Piece, Then};
use super::signs::WITHOUT;
use crate::arrange;
pub use crate::arrange::{filter_name, filter_place};
use crate::cells::Look;
use crate::favorites::{self, Favorite};
use crate::keymap::Place;
use crate::shelf::Tabbing;
use crate::tastes::Taste;
use snout::design::{SEARCH as LENS, STAR, sign};
use snout::how::Manner;
use snout::kind::Kind;
use snout::palette::Theme;
use snout::search::Order;
use snout::terms::What;
use snout::text::{Text, plain, text};
use snout::units::Units;

/// What is done with the chosen items.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Open,
    OpenWith,
    Reveal,
    /// The terminal, in the item's folder or inside it, if it is one.
    Terminal,
    Cut,
    Copy,
    CopyTo,
    MoveTo,
    CopyName,
    CopyPath,
    CopyFolder,
    CopyStem,
    /// The columns of the list, with the title of each one, to paste into a spreadsheet.
    CopyTable,
    /// On the desktop.
    Link,
    Rename,
    Dates,
    /// To the Trash, and without going through it.
    Delete,
    Erase,
    Properties,
}

/// What is asked of the list's text size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Zoom {
    Larger,
    Smaller,
    Normal,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    Act(Action),
    /// For what is being copied or moved.
    Halt,
    SelectAll,
    Invert,
    Only(Option<Kind>),
    /// One of the ready-made sizes or dates, by its position in the list of texts.
    Limit(What, usize),
    /// Only the files with another like them, turned on and off by the search text itself.
    Repeated,
    /// The text inside files.
    Inside,
    /// A way of comparing, for the whole search.
    Compare(Manner),
    /// Repeats a saved search, counting from the newest.
    Again(usize),
    KeepHistory,
    ClearHistory,
    /// Counting what is opened, and forgetting what has already been counted.
    KeepRuns,
    ClearRuns,
    AddFavorite,
    RemoveFavorite,
    /// The screen that gives favorites their name and order, and the folder of one of them, by the menu line it opens.
    Organize,
    File(usize),
    /// Opens a favorite, counting from the first one saved.
    Favorite(usize),
    Sort(Order),
    Descending(bool),
    /// A column, by position.
    Show(usize),
    /// The screen of the other columns.
    MoreColumns,
    /// How the list shows the items.
    As(Look),
    /// The preview pane.
    Preview,
    FilterBar,
    /// In front of the other windows, where a program can ask for that.
    OnTop,
    FullScreen,
    Search,
    Help,
    Options,
    /// The screen of the disks of the index.
    Drives,
    Web,
    /// The screen that changes the shortcuts.
    Shortcuts,
    About,
    /// Whether there is a new version.
    Update,
    NewWindow,
    Tab(Tabbing),
    /// Saves the list to a file, and drops midway the one that is reading columns.
    Export,
    StopExport,
    /// Shows a saved list.
    OpenList,
    Exit,
    /// What is done with the text of the field.
    Type(Typing),
    Colors(Theme),
    Text(Zoom),
    /// A window behavior that can be turned on and off.
    Taste(Taste),
    Units(Units),
    /// The shortcut that opens Snout from anywhere.
    HotKey,
    /// The folders left out of the search.
    Without,
    /// What changed last.
    Latest,
    /// A part of the name template, by its position in the list of texts.
    Insert(usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Entry {
    Item(Command),
    Line,
    Sub(Sub),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sub {
    Looks,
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
    History,
    Comparing,
    Columns,
    /// What else can be copied from an item, besides itself, the name and the path.
    CopyMore,
    Theme,
    Text,
    List,
    Frame,
    Units,
    /// Windows and tabs.
    Windows,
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
    Item(Halt),
    Sub(Sub::Windows),
    Item(Export),
    Item(StopExport),
    Item(OpenList),
    Line,
    Item(Options),
    Item(Drives),
    Item(Web),
    Item(Exit),
];
pub const WINDOWS: &[Entry] = &[
    Item(NewWindow),
    Item(Tab(Tabbing::New)),
    Line,
    Item(Tab(Tabbing::Close)),
    Item(Tab(Tabbing::Reopen)),
    Line,
    Item(Tab(Tabbing::Next)),
    Item(Tab(Tabbing::Previous)),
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
const FRAME: &[Entry] = &[
    Item(Command::Taste(Taste::MenuBar)),
    Item(Command::Taste(Taste::Foot)),
    Line,
    Item(Command::Taste(Taste::Clear)),
    Item(Command::Taste(Taste::Icon)),
    Item(Command::Taste(Taste::CloseToIcon)),
    Item(HotKey),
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
    Item(Without),
];
const HELP: &[Entry] = &[Item(Help), Item(Shortcuts), Item(Update), Item(About)];
/// Favorites change, so their menu is built when it opens.
pub const BAR: [&[Entry]; 6] = [FILE, EDIT, VIEW, SEARCH, &[], HELP];
pub const FAVORITES_IN_BAR: usize = 4;

/// The right button on an item.
pub const ITEM: &[Entry] = &[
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
    Line,
    Item(Act(Action::Properties)),
    Line,
    Sub(Sub::Sort),
];
/// The right button on the empty area.
pub const BACKGROUND: &[Entry] = &[
    Sub(Sub::Looks),
    Sub(Sub::Sort),
    Sub(Sub::Filter),
    Sub(Sub::Columns),
    Line,
    Item(Export),
];
pub const WRITING: &[Entry] = &[
    Item(Type(Typing::Undo)),
    Line,
    Item(Type(Typing::Cut)),
    Item(Type(Typing::Copy)),
    Item(Type(Typing::Paste)),
    Item(Type(Typing::Clear)),
    Line,
    Item(Type(Typing::All)),
];
/// The right button on the text of the pane, which is read-only.
pub const READING: &[Entry] = &[Item(Type(Typing::Copy)), Line, Item(Type(Typing::All))];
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
/// The name always stays: without it the list says nothing.
pub const SHOWN: &[Entry] = &[
    Item(Show(1)),
    Item(Show(2)),
    Item(Show(3)),
    Item(Show(4)),
    Item(Show(5)),
    Item(Show(6)),
    Item(Show(7)),
    Item(Show(8)),
    Line,
    Sub(Sub::Units),
    Item(MoreColumns),
];
/// What comes after the saved searches.
const HISTORY: &[Entry] = &[
    Item(KeepHistory),
    Item(Command::Taste(Taste::Suggest)),
    Item(ClearHistory),
    Line,
    Item(KeepRuns),
    Item(ClearRuns),
];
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
const OTHERS: &[Entry] = &[
    Sub(Sub::Created),
    Sub(Sub::Accessed),
    Sub(Sub::Seen),
    Sub(Sub::Attributes),
];
const SIZES: &[Entry] = &limits(What::Size);
const DATES: &[Entry] = &limits(What::Modified);
const CREATED: &[Entry] = &limits(What::Created);
const ACCESSED: &[Entry] = &limits(What::Accessed);
const SEEN: &[Entry] = &limits(What::Seen);
const ATTRIBUTES: &[Entry] = &limits(What::Attributes);

/// A separator sets the line that removes the limit apart from those that set one.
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

/// The menu line and what it writes into the search field.
pub fn limit(t: &Text, what: What, at: usize) -> (&'static str, &'static str) {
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
            Action::Terminal => t.terminal,
            Action::Cut => t.cut,
            Action::Copy => t.copy,
            Action::CopyTo => t.copy_to,
            Action::MoveTo => t.move_to,
            Action::CopyName => t.copy_name,
            Action::CopyPath => t.copy_path,
            Action::CopyFolder => t.copy_folder,
            Action::CopyStem => t.copy_stem,
            Action::CopyTable => t.copy_table,
            Action::Link => t.link,
            Action::Rename => t.rename,
            Action::Dates => t.dates_line,
            Action::Delete => t.delete,
            Action::Erase => t.erase,
            Action::Properties => t.properties,
        },
        Halt => t.stop_carrying,
        SelectAll => t.select_all,
        Invert => t.invert,
        Only(kind) => t.filters[filter_place(kind)],
        Limit(what, at) => limit(t, what, at).0,
        Repeated => t.repeated.0,
        Inside => t.inside.0,
        Compare(manner) => t.manners[manner as usize],
        // The text of these is the search itself.
        Again(_) | Command::Favorite(_) | Command::File(_) => "",
        Insert(at) => t.rename_pieces[at].0,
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
        Show(column) => t.columns[column],
        MoreColumns => t.more_columns,
        As(look) => t.looks[look as usize],
        Preview => t.preview,
        FilterBar => t.filter_bar,
        OnTop => t.on_top,
        FullScreen => t.full_screen,
        Search => t.go_search,
        Help => t.help,
        Options => t.options,
        Drives => t.drives,
        Web => t.web_line,
        Shortcuts => t.shortcuts,
        About => t.about,
        Update => t.update_find,
        NewWindow => t.new_window,
        Tab(how) => t.tabs[how as usize],
        Export => t.export,
        StopExport => t.stop_export,
        OpenList => t.open_list,
        Exit => t.exit,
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
        Command::Taste(taste) => t.tastes[taste as usize],
        Command::Units(units) => t.units[units as usize],
        HotKey => t.key_menu,
        Without => t.without_open,
        Latest => t.latest,
    }
}

/// All those that can have a shortcut, in menu order.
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
                    walk(t, inside, &format!("{path} › {}", plain(title)), all);
                }
            }
        }
    }
    let mut all = Vec::new();
    for (at, (title, entries)) in t.bar.into_iter().zip(BAR).enumerate() {
        // The rest of this menu is the user's favorites.
        let entries = if at == FAVORITES_IN_BAR {
            &[Item(AddFavorite), Item(Organize)]
        } else {
            entries
        };
        walk(t, entries, &plain(title), &mut all);
    }
    all
}

/// Commands where only one applies at a time get a radio mark, and those that are turned on and off get a check mark.
fn mark(command: Command) -> Mark {
    match command {
        Only(_)
        | Limit(..)
        | Sort(_)
        | Descending(_)
        | Command::Favorite(_)
        | Command::Units(_)
        | Colors(_)
        | As(_) => Mark::Dot,
        Show(_)
        | Repeated
        | Compare(_)
        | Preview
        | FilterBar
        | OnTop
        | FullScreen
        | KeepHistory
        | KeepRuns
        | Command::Taste(_) => Mark::Check,
        _ => Mark::Never,
    }
}

/// The parts the name template accepts.
pub fn name_pieces() -> Vec<Piece> {
    let count = text().rename_pieces.len();
    let piece = |at: usize| Piece {
        label: text().rename_pieces[at].0.to_owned(),
        then: Then::Do(Insert(at)),
        ..Piece::default()
    };
    (0..count).map(piece).collect()
}

/// The folders a favorite can be in: outside all of them, in each of those that exist and in a new one.
pub fn homes(folders: &[String], now: &str) -> Vec<Piece> {
    let t = text();
    let count = folders.len();
    let piece = |at: usize, label: String, mark| Piece {
        label,
        mark,
        then: Then::Do(Command::File(at)),
        ..Piece::default()
    };
    let mut out = vec![Piece {
        is_on: now.is_empty(),
        ..piece(0, t.no_folder.to_owned(), Mark::Dot)
    }];
    out.extend(folders.iter().enumerate().map(|(at, folder)| Piece {
        is_on: folder == now,
        ..piece(at + 1, as_line(folder), Mark::Dot)
    }));
    out.push(Piece::default());
    out.push(piece(count + 1, t.new_folder.to_owned(), Mark::Never));
    out
}

pub fn kind_symbol(kind: Option<Kind>) -> u16 {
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
        Some(Kind::Other) => super::signs::FILE,
    }
}

/// The symbol of a command, or zero for those in menus that have none.
fn symbol(command: Command) -> u16 {
    match command {
        Without => WITHOUT,
        Act(action) => match action {
            Action::Open => sign::OPEN,
            Action::OpenWith => sign::OPEN_WITH,
            Action::Reveal => sign::REVEAL,
            Action::Terminal => sign::TERMINAL,
            Action::Cut => sign::CUT,
            Action::Copy => sign::COPY,
            Action::CopyTo => sign::COPY_TO,
            Action::MoveTo => sign::MOVE_TO,
            Action::CopyName | Action::CopyStem => sign::COPY_NAME,
            Action::CopyPath => sign::COPY_PATH,
            Action::CopyFolder => sign::FOLDER,
            Action::CopyTable => sign::COLUMNS,
            Action::Link => sign::LINK,
            Action::Rename => sign::RENAME,
            Action::Dates => sign::DATES,
            Action::Delete => sign::DELETE,
            Action::Erase => sign::ERASE,
            Action::Properties => sign::PROPERTIES,
        },
        Halt => sign::STOP,
        SelectAll => sign::SELECT_ALL,
        Invert => sign::INVERT,
        Only(kind) => kind_symbol(kind),
        AddFavorite => STAR,
        RemoveFavorite => sign::STAR_OFF,
        Organize => sign::ORGANIZE,
        Repeated => sign::REPEATED,
        Inside => sign::INSIDE,
        Latest => sign::LATEST,
        As(Look::Details) => sign::DETAILS,
        As(Look::Medium) => sign::MEDIUM,
        As(Look::Large) => sign::LARGE,
        As(Look::Huge) => sign::HUGE,
        Preview => sign::PANE,
        FilterBar => sign::FILTER,
        Command::Taste(Taste::Folders) => sign::TREE,
        OnTop => sign::PIN,
        FullScreen => sign::FULL_SCREEN,
        Search => LENS,
        Help => sign::HELP,
        Options => sign::OPTIONS,
        Drives => sign::DRIVES,
        Web => super::signs::WEB,
        Shortcuts => sign::KEYBOARD,
        About => sign::ABOUT,
        Update => sign::UPDATE,
        NewWindow => sign::NEW_WINDOW,
        Tab(Tabbing::New) => sign::NEW_TAB,
        Tab(Tabbing::Close) => sign::CLOSE,
        Tab(Tabbing::Reopen) => sign::REOPEN,
        Tab(Tabbing::Next) => sign::FORTH,
        Tab(Tabbing::Previous) => sign::BACK,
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
        // The favorite's one depends on the filter it keeps. The others are in menus made only of choices, which already have the mark of what is in effect.
        Limit(..)
        | Again(_)
        | Compare(_)
        | KeepHistory
        | ClearHistory
        | KeepRuns
        | ClearRuns
        | Command::Favorite(_)
        | Sort(_)
        | Descending(_)
        | Show(_)
        | MoreColumns
        | Colors(_)
        | Command::Taste(_)
        | Command::Units(_)
        | Insert(_)
        | Command::File(_)
        | HotKey => 0,
    }
}

/// The title of a submenu, its symbol and what is inside.
fn about(t: &Text, sub: Sub) -> (&'static str, u16, &'static [Entry]) {
    match sub {
        Sub::Looks => (t.show_as, sign::VIEW, &VIEW[..4]),
        Sub::Sort => (t.sort, sign::SORT, SORT),
        Sub::Filter => (t.filter, sign::FILTER, filters()),
        Sub::Size => (t.by_size, sign::SIZE, SIZES),
        Sub::Date => (t.by_date, sign::DATE, DATES),
        Sub::Others => (t.by_others, sign::MORE, OTHERS),
        Sub::Created => (t.others[0], 0, CREATED),
        Sub::Accessed => (t.others[1], 0, ACCESSED),
        Sub::Seen => (t.others[2], 0, SEEN),
        Sub::Attributes => (t.others[3], 0, ATTRIBUTES),
        Sub::History => (t.history, sign::HISTORY, HISTORY),
        Sub::Comparing => (t.comparing, sign::COMPARING, COMPARING),
        Sub::Columns => (t.show_columns, sign::COLUMNS, SHOWN),
        Sub::CopyMore => (t.copy_more, sign::COPY_MORE, COPY_MORE),
        Sub::Theme => (t.theme, sign::THEME, THEMES),
        Sub::Text => (t.text_size, sign::TEXT_SIZE, TEXTS),
        Sub::List => (t.list, sign::LIST, LIST),
        Sub::Frame => (t.frame, sign::FRAME, FRAME),
        Sub::Windows => (t.windows, sign::TABS, WINDOWS),
        // It is in the columns menu, which has no symbols.
        Sub::Units => (t.unit, 0, UNITS),
    }
}

/// The filters by type, without the rest of the Search menu.
pub fn filters() -> &'static [Entry] {
    &SEARCH[2..][..9]
}

/// What the window knows and the menu has to show.
pub trait State {
    /// Whether the command can be used now and whether it is already in effect.
    fn state(&self, command: Command) -> (bool, bool);
    /// Whether it exists in this window. One that would never work here does not show.
    fn has(&self, _: Command) -> bool {
        true
    }
    /// Its shortcut, as in the menus.
    fn keys(&self, command: Command) -> String;
    fn history(&self) -> Vec<String>;
}

pub fn item(state: &dyn State, command: Command) -> Piece {
    let (can, is_on) = state.state(command);
    Piece {
        label: label(text(), command).to_owned(),
        keys: state.keys(command),
        symbol: symbol(command),
        mark: mark(command),
        is_on,
        is_off: !can,
        is_first: command == Act(Action::Open),
        then: Then::Do(command),
    }
}

pub fn pieces(state: &dyn State, entries: &[Entry]) -> Vec<Piece> {
    let entries = entries.iter().filter(|entry| match entry {
        Item(command) => state.has(*command),
        _ => true,
    });
    let each = entries.map(|entry| match entry {
        Line => Piece::default(),
        Item(command) => item(state, *command),
        Sub(sub) => {
            let (title, symbol, inside) = about(text(), *sub);
            let inside = match sub {
                Sub::History => past(state),
                _ => pieces(state, inside),
            };
            Piece {
                label: title.to_owned(),
                symbol,
                then: Then::Open(inside),
                ..Piece::default()
            }
        }
    });
    each.collect()
}

fn note(line: &str, symbol: u16) -> Piece {
    Piece {
        label: line.to_owned(),
        symbol,
        is_off: true,
        then: Then::Note,
        ..Piece::default()
    }
}

/// A search as a menu line, where `&` would mark a letter and a line that is too long would go off screen.
fn as_line(search: &str) -> String {
    let mut line: String = search.chars().take(favorites::LONGEST_NAME).collect();
    if line.len() < search.len() {
        line.push('…');
    }
    line.replace('&', "&&")
}

/// The saved searches, from newest to oldest.
pub fn past(state: &dyn State) -> Vec<Piece> {
    let searches = state.history();
    let mut out: Vec<Piece> = searches
        .iter()
        .enumerate()
        .map(|(at, search)| Piece {
            label: as_line(search),
            then: Then::Do(Again(at)),
            ..Piece::default()
        })
        .collect();
    if out.is_empty() {
        out.push(note(text().no_history, 0));
    }
    out.push(Piece::default());
    out.extend(pieces(state, HISTORY));
    out
}

/// The favorites, with those of a folder in a submenu.
pub fn starred(state: &dyn State, is_starred: bool, all: Option<Vec<Favorite>>) -> Vec<Piece> {
    let t = text();
    let change = if is_starred {
        RemoveFavorite
    } else {
        AddFavorite
    };
    let organize = item(state, Organize);
    let mut out = vec![item(state, change), organize, Piece::default()];
    let all = match all {
        Some(all) if !all.is_empty() => all,
        Some(_) => {
            out.push(note(t.no_favorites, sign::ABOUT));
            return out;
        }
        None => {
            out.push(note(t.failed, sign::ABOUT));
            return out;
        }
    };
    let mut at = 0;
    for group in all.chunk_by(Favorite::is_beside) {
        let lines = group.iter().map(|this| {
            let command = Command::Favorite(at);
            at += 1;
            Piece {
                label: as_line(&arrange::title(t, this)),
                keys: arrange::filter(t, this).unwrap_or_default(),
                symbol: this.kind.map_or(LENS, |kind| kind_symbol(Some(kind))),
                ..item(state, command)
            }
        });
        let lines: Vec<Piece> = lines.collect();
        let folder = &group[0].folder;
        if folder.is_empty() {
            out.extend(lines);
        } else {
            out.push(Piece {
                label: as_line(folder),
                symbol: sign::FOLDER,
                then: Then::Open(lines),
                ..Piece::default()
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::signs;
    use super::*;
    use snout::text::BOTH;
    use std::collections::HashSet;

    struct Anything;

    impl State for Anything {
        fn state(&self, _: Command) -> (bool, bool) {
            (true, false)
        }

        fn keys(&self, _: Command) -> String {
            String::new()
        }

        fn history(&self) -> Vec<String> {
            vec!["foto & praia".to_owned(), "x".repeat(300)]
        }
    }

    fn every(pieces: &[Piece], check: &mut impl FnMut(&[Piece])) {
        check(pieces);
        for piece in pieces {
            if let Then::Open(inside) = &piece.then {
                every(inside, check);
            }
        }
    }

    fn menus() -> Vec<Vec<Piece>> {
        let bar = BAR.iter().copied().filter(|entries| !entries.is_empty());
        let lists = bar.chain([ITEM, BACKGROUND, WRITING, READING, SHOWN]);
        let mut all: Vec<_> = lists.map(|entries| pieces(&Anything, entries)).collect();
        let kinds = [None, Some(Kind::Audio), None];
        let favorites = kinds.map(|kind| Favorite::new("foto", kind).unwrap());
        all.push(starred(&Anything, true, Some(favorites.to_vec())));
        all.push(starred(&Anything, false, Some(vec![])));
        all.push(starred(&Anything, false, None));
        all
    }

    /// The request came from users: in a menu with symbols, a line with nothing in front looks like a defect.
    #[test]
    fn either_every_line_has_a_symbol_or_none_does() {
        for menu in menus() {
            every(&menu, &mut |pieces| {
                let lines = || pieces.iter().filter(|piece| !piece.is_rule());
                let with = lines().filter(|piece| piece.symbol != 0).count();
                let label = lines().next().map(|piece| &piece.label);
                assert!(with == 0 || with == lines().count(), "{label:?}");
            });
        }
    }

    #[test]
    fn every_symbol_has_a_drawing() {
        for menu in menus() {
            every(&menu, &mut |pieces| {
                for piece in pieces.iter().filter(|piece| piece.symbol != 0) {
                    assert!(signs::has(piece.symbol), "{}", piece.label);
                }
            });
        }
    }

    #[test]
    fn menu_letters_do_not_repeat() {
        for menu in menus() {
            every(&menu, &mut |pieces| {
                let mut seen = HashSet::new();
                for piece in pieces {
                    if let Some(letter) = piece.letter() {
                        assert!(seen.insert(letter), "{letter} in {}", piece.label);
                    }
                }
            });
        }
    }

    /// The test above only sees the language of whoever runs it.
    #[test]
    fn letters_do_not_repeat_in_any_language() {
        fn check(t: &Text, entries: &[Entry]) {
            let mut seen = HashSet::new();
            for entry in entries {
                let line = match entry {
                    Line => continue,
                    Item(command) => label(t, *command),
                    Sub(sub) => {
                        let (title, _, inside) = about(t, *sub);
                        check(t, inside);
                        title
                    }
                };
                let piece = Piece {
                    label: line.to_owned(),
                    ..Piece::default()
                };
                if let Some(letter) = piece.letter() {
                    assert!(seen.insert(letter), "{letter} in {line}");
                }
            }
        }
        for t in BOTH {
            for entries in BAR
                .iter()
                .chain(&[ITEM, BACKGROUND, WRITING, READING, SHOWN])
            {
                check(t, entries);
            }
        }
    }

    #[test]
    fn separators_only_sit_between_lines() {
        for menu in menus() {
            every(&menu, &mut |pieces| {
                let is_rule = |piece: Option<&Piece>| piece.is_none_or(Piece::is_rule);
                assert!(!is_rule(pieces.first()) && !is_rule(pieces.last()));
                assert!(!pieces.windows(2).any(|two| two.iter().all(Piece::is_rule)));
            });
        }
    }

    #[test]
    fn long_search_does_not_go_off_screen() {
        let past = past(&Anything);
        assert!(past[1].label.chars().count() <= favorites::LONGEST_NAME + 1);
        assert_eq!(
            super::super::popup::shown(&past[0].label),
            ("foto & praia".to_owned(), None)
        );
    }
}
