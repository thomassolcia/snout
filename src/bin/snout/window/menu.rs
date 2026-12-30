//! Os menus: o que há em cada um, os atalhos e o que cada comando faz.
//!
//! A barra de cima, o botão direito e o título das colunas usam as mesmas listas, então um comando novo entra num lugar só.

use super::choice::Trouble;
use super::keys::Keys;
use super::popup::{self, Mark, Piece, Sheet};
use super::tabs::Tabbing;
use super::typing::{Typing, WRITING};
use super::zoom::Zoom;
use super::{App, Column, send};
use crate::actions::Action;
use crate::cells::Look;
use crate::favorites::{self, Favorite};
use crate::format::Units;
use crate::history;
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
    /// Um dos tamanhos ou das datas prontos, pela posição na lista de textos.
    Limit(What, usize),
    /// Só os arquivos com outro igual, ligado e desligado pelo próprio texto da busca.
    Repeated,
    /// Um jeito de comparar, para a busca inteira.
    Compare(Manner),
    /// Começa a busca de um texto dentro dos arquivos.
    Inside,
    /// Repete uma busca guardada, contando da mais nova.
    Again(usize),
    KeepHistory,
    ClearHistory,
    /// Contar o que é aberto pelo Snout, e zerar a conta.
    KeepRuns,
    ClearRuns,
    AddFavorite,
    RemoveFavorite,
    Organize,
    /// Abre um favorito, contando do primeiro guardado.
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
    /// O que foi criado, renomeado, movido ou apagado há pouco.
    Latest,
    Help,
    About,
    Options,
    /// Quais discos estão no índice.
    Drives,
    Export,
    /// Larga no meio uma exportação que está lendo colunas.
    StopExport,
    Exit,
    /// A linha no botão direito das pastas do Explorer.
    InExplorer,
    /// O `snout-cli` ao alcance de qualquer terminal.
    InTerminal,
    /// Uma lista guardada, em outra janela.
    OpenList,
    /// A busca por um navegador, deste aparelho ou de outro.
    Web,
    /// O que se faz com o texto de um campo.
    Type(Typing),
    /// As cores da janela.
    Colors(Theme),
    /// O tamanho do texto da lista.
    Text(Zoom),
    NewWindow,
    Tab(Tabbing),
    Taste(Taste),
    /// A tela que dá uma tecla a cada comando.
    Shortcuts,
    FullScreen,
    /// Como a coluna do tamanho escreve os números.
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
    /// As datas menos usadas e os atributos.
    Others,
    Created,
    Accessed,
    Seen,
    Attributes,
    /// As buscas guardadas mudam, então este só é preenchido ao abrir.
    History,
    Comparing,
    Columns,
    Looks,
    /// O que mais dá para copiar de um item, além dele, do nome e do caminho.
    CopyMore,
    /// O que do Snout aparece em outros programas.
    Outside,
    Theme,
    Text,
    Windows,
    /// O que se escolhe sobre a própria janela.
    Frame,
    /// O que se escolhe sobre a lista.
    List,
    Units,
    /// O menu do Explorer, que só é montado se alguém o abrir: ele carrega na memória partes de outros programas.
    Explorer,
}

/// O destino escolhido para um favorito.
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
const HELP: &[Entry] = &[Item(Help), Item(Shortcuts), Item(About)];
/// Os favoritos mudam, então o menu deles só é preenchido ao abrir. Sem nada dentro o Windows nem o abriria.
const BAR: [&[Entry]; 6] = [FILE, EDIT, VIEW, SEARCH, &[Line], HELP];
const FAVORITES_IN_BAR: i32 = 4;

/// O botão direito em cima de um item.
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
/// O botão direito na área vazia.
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
/// O Explorer olha arquivo por arquivo antes de montar o menu dele, e com mais que isto a janela ficaria parada.
const MOST_IN_SHELL: usize = 1000;

/// O nome fica sempre: sem ele a lista não diz nada.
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

/// O mesmo menu abre com o botão direito numa aba.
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

/// Um risco separa a linha que tira o limite das que põem um.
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

/// Um lugar para cada busca que pode estar guardada, e depois as linhas fixas.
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

/// Os filtros por tipo, sem o resto do menu Pesquisar.
fn filters() -> &'static [Entry] {
    &SEARCH[2..][..9]
}

/// A lista e os três tamanhos de miniatura, sem o resto do menu Exibir.
fn looks() -> &'static [Entry] {
    &VIEW[..Look::ALL.len()]
}

/// Todo comando que aparece em algum menu. O número dele no Windows é a posição aqui, a partir de 1.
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

/// Os comandos que podem ter uma tecla. As buscas e os favoritos guardados mudam de lugar, tirar um favorito é a mesma tecla de pôr, e as de um campo de texto são do próprio campo.
pub fn choosable() -> impl Iterator<Item = Command> {
    commands().filter(|c| {
        !matches!(
            c,
            Again(_) | Command::Favorite(_) | RemoveFavorite | Type(_)
        )
    })
}

/// Um comando com o nome dele e o caminho até lá pelos menus, sem as marcas do teclado.
pub struct Place {
    pub command: Command,
    pub name: String,
    pub path: String,
}

/// Todos os que podem ter uma tecla, na ordem dos menus.
pub fn places(t: &Text) -> Vec<Place> {
    fn walk(t: &Text, entries: &[Entry], path: &str, all: &mut Vec<Place>) {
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

/// Se o comando está em algum menu.
#[cfg(test)]
pub fn is_listed(command: Command) -> bool {
    number(command) != 0
}

/// O que fala da busca no computador inteiro. A janela de uma lista guardada só tem a lista, e lá isto fica apagado.
fn is_of_computer(command: Command) -> bool {
    matches!(
        command,
        Options | Web | Latest | Drives | Command::Taste(Taste::Folders)
    )
}

/// A posição de cada filtro nos textos e na barra: primeiro "Tudo", depois os tipos.
pub fn filter_place(kind: Option<Kind>) -> usize {
    kind.map_or(0, |kind| kind as usize + 1)
}

/// A linha do menu e o que ela escreve no campo de busca.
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
        // O texto destas é a própria busca.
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

/// Os comandos que valem um por vez ganham uma bolinha, e os que se liga e desliga, um visto.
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

/// O símbolo de um comando, ou zero para os dos menus que não têm nenhum.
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
        // O do favorito depende do filtro que ele guarda. Os outros estão em menus só de escolhas, onde já há a marca do que está valendo.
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

/// O símbolo de um aviso no lugar das linhas que um menu com ícones teria.
const NOTE: u16 = sign::ABOUT;

/// O título de um submenu, o símbolo dele e o que há dentro.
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
        // Um submenu sem nada dentro o Windows nem abre.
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
        // Fica no menu das colunas, que não tem símbolos.
        Sub::Units => (t.unit, 0, UNITS),
        Sub::Explorer => (t.more, sign::MORE, &[Line]),
    }
}

/// Uma busca como linha de menu, onde o `&` marcaria uma letra e uma linha comprida demais sairia da tela.
fn as_line(search: &str) -> String {
    let mut line: String = search.chars().take(favorites::LONGEST_NAME).collect();
    if line.len() < search.len() {
        line.push('…');
    }
    line.replace('&', "&&")
}

fn filter_name(t: &Text, kind: Option<Kind>) -> String {
    plain(t.filters[filter_place(kind)])
}

/// Como o favorito se chama: o nome que a pessoa deu ou a própria busca. Um que é só o filtro tem o nome dele.
pub fn favorite_title(t: &Text, this: &Favorite) -> String {
    let title = [&this.name, &this.search]
        .into_iter()
        .find(|s| !s.is_empty());
    title.map_or_else(|| filter_name(t, this.kind), String::clone)
}

/// O que o título não diz: a busca, se ele for um nome, e o filtro.
pub fn favorite_detail(t: &Text, this: &Favorite) -> String {
    let search = (!this.name.is_empty() && !this.search.is_empty()).then(|| this.search.clone());
    let is_said = this.name.is_empty() && this.search.is_empty();
    let filter = this.kind.filter(|_| !is_said);
    let filter = filter.map(|kind| filter_name(t, Some(kind)));
    let parts: Vec<String> = search.into_iter().chain(filter).collect();
    parts.join(" · ")
}

/// Um favorito como linha de menu, com o filtro na coluna dos atalhos.
fn favorite_line(t: &Text, this: &Favorite) -> String {
    let title = as_line(&favorite_title(t, this));
    let is_filter_only = this.name.is_empty() && this.search.is_empty();
    match this.kind {
        Some(kind) if !is_filter_only => format!("{title}\t{}", filter_name(t, Some(kind))),
        _ => title,
    }
}

/// Tira tudo do menu, com os submenus que ele tiver.
fn clear(menu: HMENU) {
    // SAFETY: a chamada recusa um menu que não existe.
    unsafe { while DeleteMenu(menu, 0, MF_BYPOSITION) != 0 {} }
}
impl App {
    /// Monta a barra de cima. As linhas guardam o tamanho e o jeito de se desenhar, então ela é refeita quando muda o tema ou a escala do monitor.
    pub fn set_bar(&self) {
        // SAFETY: os menus passam a ser da janela, que os destrói junto com ela. A barra e o fundo antigos só saem depois de trocados.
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
            self.stars.set(GetSubMenu(bar, FAVORITES_IN_BAR));
            // Sem a moldura da janela o Windows desenha a barra dele, clara em qualquer tema.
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
        // SAFETY: quem recebe o menu fica dono dele.
        let menu = unsafe { CreatePopupMenu() };
        self.fill_menu(menu, entries);
        menu
    }

    /// Põe o nosso fundo atrás das linhas.
    fn paper(&self, menu: HMENU) {
        if self.palette.get().is_system {
            return;
        }
        popup::paper(menu, self.menu_back.get());
    }

    fn put(&self, menu: HMENU, piece: Piece) {
        piece.add(menu, !self.palette.get().is_system);
    }

    /// Uma linha apagada, no lugar das que o menu teria.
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
                        // O que entra aqui é de outros programas, e continua com o desenho do Windows.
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
    /// Põe no menu as buscas guardadas até agora, da mais nova para a mais velha.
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

    /// Pergunta em que pasta pôr um favorito, embaixo do botão da tela que está aberta. `now` é a pasta em que ele está. `None` se a pessoa desistiu.
    pub fn folder_menu(&self, button: HWND, folders: &[String], now: &str) -> Option<Folder> {
        let t = text();
        let menu = self.popup(&[]);
        // Depois dos números dos comandos, senão a abertura do menu tomaria estas linhas por eles.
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
        // SAFETY: a chamada só preenche o retângulo, e o menu foi criado aqui.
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

    /// Os menus da barra num só, embaixo do campo, para a tela cheia. Com a letra de um deles, ele já se abre.
    pub fn whole_menu(&self, bar: HMENU, letter: usize) {
        let menu = self.popup(&[]);
        let field = self.field();
        let mut at = POINT {
            x: field.left,
            y: field.bottom + self.scale(TIGHT),
        };
        // SAFETY: o menu é criado e destruído aqui, depois de devolver os submenus, que são da barra. As mensagens são para a nossa janela.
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

    /// As buscas guardadas, logo abaixo da seta.
    pub fn past_menu(&self, by_key: bool) {
        let (mut at, side) = under(&self.past_button());
        // SAFETY: o menu é criado e destruído aqui, e as mensagens são para a nossa janela.
        let picked = unsafe {
            ClientToScreen(self.window, &mut at);
            let menu = self.popup(&[]);
            self.fill_past(menu);
            if by_key {
                // Quem abriu pelo teclado espera já estar na primeira linha.
                PostMessageW(self.window, WM_KEYDOWN, VK_DOWN as usize, 0);
            }
            self.is_past_open.set(true);
            self.repaint_field();
            let picked = self.show(menu, at, side);
            self.is_past_open.set(false);
            self.feel_again();
            DestroyMenu(menu);
            // O clique na seta com o menu aberto só o fecha. Sem isto ele abriria de novo.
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

    /// Se o comando pode ser usado agora e se já está valendo.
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
                // Quais são eles só se sabe perguntando ao serviço, e isso fica para quando alguém escolher o comando.
                (None, None) => match self.selection.borrow().items.len() {
                    0 => false,
                    1 => true,
                    _ => action.takes_many(),
                },
            },
            SelectAll | Invert | Export => self.view.borrow().total > 0,
            // Com o campo inteiro sendo uma expressão, o termo que estas linhas escrevem seria um pedaço dela.
            Limit(..) | Repeated => !self.manners.get().has(Manner::Regex),
            StopExport => self.export_state.get() == Some(false),
            ClearHistory => !history::load(SETTINGS).is_empty(),
            ClearRuns => !runs::is_empty(SETTINGS),
            AddFavorite => self.star.get().is_some(),
            // Se a lista não pôde ser lida, a tela diz por quê.
            Organize => favorites::load(SETTINGS).map_or(true, |all| !all.is_empty()),
            // A grade não tem colunas.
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

    /// Com o que desenhar as linhas dos menus desta janela.
    pub fn sheet(&self) -> Sheet {
        let [common, _, symbols, arrows, _] = self.fonts.get();
        Sheet {
            window: self.window,
            brush: self.brush(),
            fonts: [common, symbols, arrows],
        }
    }

    /// Acerta os vistos e o que está apagado logo antes de um menu aparecer.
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
        // SAFETY: as chamadas só consultam e mudam o estado das linhas do menu que está abrindo.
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

    /// Enche o submenu com o que o Explorer mostraria para os itens em que o menu foi aberto.
    fn add_shell(&self, menu: HMENU) {
        if self.shell.borrow().is_some() {
            return;
        }
        let rows = self.menu_rows.borrow().clone();
        // SAFETY: as chamadas só trocam o cursor e consultam o teclado. A linha removida é o risco que guardava o lugar.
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
                    // O motivo, em uma linha apagada, no lugar dos comandos.
                    clear(menu);
                    self.paper(menu);
                    self.put_note(menu, why, 0);
                }
            }
            SetCursor(arrow);
        }
    }

    /// As mensagens que são assunto do menu do Explorer, enquanto ele estiver aberto.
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
            Options => self.options(),
            Drives => self.drives(self.window),
            Export => self.export(),
            StopExport => self.stop_exporting(),
            Type(typing) => typing.act(self.writing.get()),
            Exit => {
                // SAFETY: a janela é nossa.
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
                    // Quem mostra o ícone é outro processo, que só faz o que lhe pedem ao começar.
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

    /// Pede à própria janela para abrir a tela de opções depois que esta mensagem acabar.
    pub fn options_soon(&self) {
        // SAFETY: a janela é nossa.
        unsafe { PostMessageW(self.window, WM_COMMAND, number(Options) as usize, 0) };
    }

    /// Relê as teclas e, se mudaram, refaz os menus, que as mostram ao lado de cada linha.
    pub fn follow_keys(&self) {
        let new = Keys::load(SETTINGS).unwrap_or_default();
        if *self.keys.borrow() != new {
            self.keys.replace(new);
            self.set_bar();
            super::repaint(self.list);
        }
    }

    /// Mostra um menu e devolve o número da linha escolhida, ou zero.
    pub fn track(&self, entries: &[Entry], at: POINT) -> u32 {
        let menu = self.popup(entries);
        let picked = self.show(menu, at, TPM_LEFTALIGN);
        // SAFETY: o menu foi criado aqui e já fechou.
        unsafe { DestroyMenu(menu) };
        picked
    }

    fn show(&self, menu: HMENU, at: POINT, side: u32) -> u32 {
        let flags = TPM_RETURNCMD | TPM_RIGHTBUTTON | side;
        // SAFETY: o menu e a janela são nossos.
        unsafe { TrackPopupMenuEx(menu, flags, at.x, at.y, self.window, std::ptr::null()) as u32 }
    }

    /// Menu dos itens escolhidos, no lugar do clique ou, pelo teclado, ao lado do item.
    pub fn item_menu(&self, place: Option<POINT>) {
        self.settle();
        if self.selection.borrow().items.is_empty() {
            return;
        }
        // A lista continua se atualizando com o menu aberto. O que vale são os itens em que ele foi aberto.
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
            // SAFETY: a chamada só descarrega bibliotecas que ninguém mais usa. Zero quer dizer sem esperar.
            unsafe { CoFreeUnusedLibrariesEx(0, 0) };
            snout::memory::give_back();
        }
    }

    /// Um menu avulso com estas linhas, embaixo de `area`. Devolve a posição da escolhida.
    pub fn pick_line(&self, lines: &[&str], area: &RECT) -> Option<usize> {
        let menu = self.popup(&[]);
        // Com o número de um comando, a linha ganharia a marca e o apagado dele.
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
        // SAFETY: o menu foi criado aqui e já fechou.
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

    /// Todos os filtros, para quando não cabem na barra.
    pub fn filter_menu(&self, below: HWND) {
        let area = super::client_area(below);
        let mut at = POINT {
            x: area.left,
            y: area.bottom,
        };
        // SAFETY: a janela é nossa e o ponto só é convertido.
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
        // O item pode ter rolado para fora da tela.
        let mut place = POINT {
            x: area.left,
            y: area.bottom.clamp(0, super::client_area(self.list).bottom),
        };
        // SAFETY: a janela é nossa e o ponto só é convertido.
        unsafe { ClientToScreen(self.list, &mut place) };
        self.item_menu(Some(place));
    }
}

/// Uma janela só destrói a barra que está nela, então a antiga é por nossa conta.
fn swap_bar(window: HWND, bar: HMENU) {
    // SAFETY: a janela é nossa e a barra passa a ser dela. Destruir uma que não existe não faz nada.
    unsafe {
        let old = GetMenu(window);
        SetMenu(window, bar);
        DestroyMenu(old);
    }
}

/// Põe uma barra nova no lugar da antiga. Quem não quer a barra à mostra fica com ela guardada em `spare`, para o Alt ter o que mostrar.
fn put_bar(window: HWND, spare: &Cell<HMENU>, bar: HMENU, is_shown: bool) {
    let none = std::ptr::null_mut();
    let (here, aside) = if is_shown { (bar, none) } else { (none, bar) };
    swap_bar(window, here);
    // SAFETY: a guardada não está em janela nenhuma. Se o Alt a estava mostrando, ela já saiu na linha de cima, e a chamada recusa.
    unsafe { DestroyMenu(spare.replace(aside)) };
}

/// Onde abre o menu de um botão que fica na ponta direita: embaixo dele, com as duas pontas alinhadas, e não na outra ponta da janela.
fn under(button: &RECT) -> (POINT, u32) {
    let corner = POINT {
        x: button.right,
        y: button.bottom,
    };
    (corner, TPM_RIGHTALIGN)
}

fn cursor() -> POINT {
    let mut at = POINT::default();
    // SAFETY: a estrutura só é preenchida.
    unsafe { GetCursorPos(&mut at) };
    at
}

impl Action {
    pub fn takes_many(self) -> bool {
        !matches!(self, Self::OpenWith | Self::Terminal)
    }

    /// Se a ação faz sentido nestes itens. A raiz de um disco não se renomeia, não se leva para outro lugar nem se apaga por aqui.
    pub fn suits(self, rows: &[Row]) -> bool {
        let suits = |row: &Row| match self {
            // O serviço manda sem nome o item que deixou de existir.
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
    fn cada_comando_tem_um_numero_so_seu() {
        let all: Vec<Command> = commands().collect();
        for (at, this) in all.iter().enumerate() {
            assert_eq!(number(*this), at as u32 + 1, "{this:?} aparece duas vezes");
            assert_eq!(command(at as u32 + 1), Some(*this));
        }
        assert_eq!(command(0), None);
        assert_eq!(command(all.len() as u32 + 1), None);
        assert!((all.len() as u32) < shell::FIRST);
        // O botão direito não pode ter um comando que a barra não conhece.
        for entry in ITEM.iter().chain(BACKGROUND) {
            if let Item(command) = entry {
                assert_ne!(number(*command), 0, "{command:?}");
            }
        }
    }

    /// A tela de atalhos precisa mostrar todos, e o nome sozinho às vezes não diz qual é.
    #[test]
    fn cada_comando_que_pode_ter_tecla_tem_nome_e_caminho() {
        for t in snout::text::BOTH {
            let all = places(t);
            let mut seen = HashSet::new();
            for place in &all {
                assert!(!place.name.is_empty() && !place.name.contains('&'));
                assert!(
                    seen.insert((&place.name, &place.path)),
                    "{} em {} aparece duas vezes",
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

    /// Duas linhas com a mesma letra fazem o teclado só andar entre elas, em vez de escolher.
    #[test]
    fn letras_dos_menus_nao_se_repetem() {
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
                    .unwrap_or_else(|| panic!("{title} não tem letra"));
                let letter = letter.to_lowercase().to_string();
                assert!(seen.insert(letter), "{title} repete a letra");
            }
        }
    }

    /// Os símbolos de cada menu, linha por linha. Os favoritos ficam de fora, porque o deles depende do filtro.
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

    /// Dois comandos com o mesmo desenho, um perto do outro, atrapalham mais do que ajudam.
    #[test]
    fn simbolos_de_um_menu_nao_se_repetem() {
        for menu in signs() {
            let mut seen = HashSet::new();
            for (entry, sign) in menu {
                assert!(sign == 0 || seen.insert(sign), "{entry:?} repete o símbolo");
            }
        }
    }

    /// Uma linha sem ícone no meio de outras com ele parece um defeito, e não uma escolha.
    #[test]
    fn menu_com_icones_tem_um_em_cada_linha() {
        for menu in signs() {
            let has_signs = menu.iter().any(|(_, sign)| *sign != 0);
            for (entry, sign) in menu {
                assert_eq!(sign != 0, has_signs, "{entry:?} está sem ícone");
            }
        }
        assert_ne!(NOTE, 0);
    }

    /// O Windows 10 só tem a letra mais antiga, e um símbolo que falte nela aparece como um quadrado vazio.
    #[test]
    fn simbolos_existem_nas_duas_letras_do_windows() {
        let all = signs().concat().into_iter().map(|(_, sign)| sign);
        let units: Vec<u16> = all.chain([NOTE]).filter(|sign| *sign != 0).collect();
        for name in SYMBOLS {
            let missing = snout::design::missing(name, &units);
            assert!(missing.is_empty(), "{name}: {missing:X?}");
        }
    }

    #[test]
    fn so_tem_marca_o_que_pode_estar_valendo() {
        assert_eq!(mark(Sort(Order::Name)), Mark::Dot);
        assert_eq!(mark(Show(Column::Size)), Mark::Check);
        assert_eq!(mark(Act(Action::Open)), Mark::Never);
        assert_eq!(mark(MoreColumns), Mark::Never);
        let columns = COLUMNS.strip_suffix(&[Item(MoreColumns)]).unwrap();
        // Uma lista de escolhas não mistura as duas marcas.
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
    fn busca_vira_linha_de_menu() {
        assert_eq!(as_line("foto praia"), "foto praia");
        assert_eq!(as_line("fotos & vídeos"), "fotos && vídeos");
        let long = as_line(&"é".repeat(61));
        assert_eq!(long, format!("{}…", "é".repeat(60)));
        assert_eq!(as_line(&"é".repeat(60)), "é".repeat(60));
    }

    #[test]
    fn barra_nova_entra_no_lugar_da_antiga() {
        // SAFETY: a janela nunca aparece, e é destruída aqui com a barra que estiver nela.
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
            // Escondida, a barra continua inteira fora da janela, e volta para ela ou sai da memória quando chega outra.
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
    fn historico_abre_embaixo_da_seta() {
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
    fn favorito_mostra_o_filtro_ao_lado() {
        for t in snout::text::BOTH {
            let line = |search, kind| favorite_line(t, &Favorite::new(search, kind).unwrap());
            let pictures = plain(t.filters[filter_place(Some(Kind::Picture))]);
            assert_eq!(line("a & b", None), "a && b");
            let both = line("a & b", Some(Kind::Picture));
            assert_eq!(both, format!("a && b\t{pictures}"));
            assert_eq!(line("", Some(Kind::Picture)), pictures);
            assert_eq!(
                favorite_detail(t, &Favorite::new("", Some(Kind::Picture)).unwrap()),
                ""
            );
            // Com um nome é ele que aparece, e a busca fica para a tela de organizar.
            let named = |search, kind| Favorite {
                name: "Férias & cia".into(),
                ..Favorite::new(search, kind).unwrap()
            };
            assert_eq!(favorite_line(t, &named("praia", None)), "Férias && cia");
            assert_eq!(favorite_detail(t, &named("praia", None)), "praia");
            let both = named("praia", Some(Kind::Picture));
            assert_eq!(
                favorite_line(t, &both),
                format!("Férias && cia\t{pictures}")
            );
            assert_eq!(favorite_detail(t, &both), format!("praia · {pictures}"));
            let only = named("", Some(Kind::Picture));
            assert_eq!(
                favorite_line(t, &only),
                format!("Férias && cia\t{pictures}")
            );
            assert_eq!(favorite_detail(t, &only), pictures);
        }
    }

    /// O maior nome que o campo aceita aparece inteiro no menu.
    #[test]
    fn nome_comprido_nao_e_cortado() {
        let name = "é".repeat(favorites::LONGEST_NAME);
        assert_eq!(as_line(&name), name);
    }

    #[test]
    fn menu_dos_favoritos_esta_onde_a_barra_diz() {
        assert_eq!(BAR[FAVORITES_IN_BAR as usize], [Line]);
        for t in snout::text::BOTH {
            let title = plain(t.bar[FAVORITES_IN_BAR as usize]);
            assert!(["Favoritos", "Favorites"].contains(&title.as_str()));
        }
    }

    #[test]
    fn so_o_que_fala_do_computador_se_apaga_numa_lista_guardada() {
        let off: Vec<Command> = commands().filter(|c| is_of_computer(*c)).collect();
        let folders = Command::Taste(Taste::Folders);
        assert_eq!(off, [Options, Drives, folders, Latest, Web]);
    }

    #[test]
    fn filtros_sao_so_os_tipos() {
        let all = std::iter::once(None).chain(Kind::ALL[..8].iter().copied().map(Some));
        let all: Vec<Entry> = all.map(|kind| Item(Only(kind))).collect();
        assert_eq!(filters(), all);
    }

    #[test]
    fn exibir_como_tem_a_lista_e_os_tamanhos_na_ordem() {
        let all: Vec<Entry> = Look::ALL.map(|look| Item(As(look))).into();
        assert_eq!(looks(), all);
    }

    #[test]
    fn raiz_do_disco_nao_se_apaga_nem_se_renomeia() {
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
            // Um disco no meio dos outros vale para todos.
            assert!(!suits(action, &[&file, &root]), "{action:?}");
        }
        assert!(suits(Action::Properties, &[&root]) && suits(Action::Link, &[&root, &file]));
        assert!(suits(Action::OpenWith, &[&file]) && !suits(Action::OpenWith, &[&root]));

        assert!(!suits(Action::OpenWith, &[&file, &file]), "é de um por vez");
        let several = [Action::Open, Action::Copy, Action::Link, Action::Delete];
        for action in several.into_iter().chain([Action::MoveTo, Action::Rename]) {
            assert!(suits(action, &[&file, &file]), "{action:?}");
            assert!(!suits(action, &[]), "{action:?}");
            assert!(!suits(action, &[&file, &Row::default()]), "{action:?}");
        }
    }
}
