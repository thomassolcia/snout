//! Os menus: o que há em cada um, os atalhos e como cada linha aparece.
//!
//! A ordem, os textos e os símbolos são os do Windows, em `window/menu.rs`. Só entra aqui o que já funciona no Linux: uma linha que nunca acende é pior que uma que falta.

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

/// O que se faz com os itens escolhidos.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Open,
    OpenWith,
    Reveal,
    /// O terminal, na pasta do item ou dentro dele, se for uma.
    Terminal,
    Cut,
    Copy,
    CopyTo,
    MoveTo,
    CopyName,
    CopyPath,
    CopyFolder,
    CopyStem,
    /// As colunas da lista, com o título de cada uma, para colar numa planilha.
    CopyTable,
    /// Na área de trabalho.
    Link,
    Rename,
    Dates,
    /// Para a lixeira, e sem passar por ela.
    Delete,
    Erase,
    Properties,
}

/// O que se pede ao tamanho do texto da lista.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Zoom {
    Larger,
    Smaller,
    Normal,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    Act(Action),
    /// Para o que está sendo copiado ou movido.
    Halt,
    SelectAll,
    Invert,
    Only(Option<Kind>),
    /// Um dos tamanhos ou das datas prontos, pela posição na lista de textos.
    Limit(What, usize),
    /// Só os arquivos com outro igual, ligado e desligado pelo próprio texto da busca.
    Repeated,
    /// O texto dentro dos arquivos.
    Inside,
    /// Um jeito de comparar, para a busca inteira.
    Compare(Manner),
    /// Repete uma busca guardada, contando da mais nova.
    Again(usize),
    KeepHistory,
    ClearHistory,
    /// Contar o que se abre, e esquecer o que já foi contado.
    KeepRuns,
    ClearRuns,
    AddFavorite,
    RemoveFavorite,
    /// A tela que dá nome e ordem aos favoritos, e a pasta de um deles, pela linha do menu que ela abre.
    Organize,
    File(usize),
    /// Abre um favorito, contando do primeiro guardado.
    Favorite(usize),
    Sort(Order),
    Descending(bool),
    /// Uma coluna, pela posição.
    Show(usize),
    /// A tela das outras colunas.
    MoreColumns,
    /// Como a lista mostra os itens.
    As(Look),
    /// O painel de visualização.
    Preview,
    FilterBar,
    /// Na frente das outras janelas, onde um programa pode pedir isso.
    OnTop,
    FullScreen,
    Search,
    Help,
    Options,
    /// A tela dos discos do índice.
    Drives,
    Web,
    /// A tela que troca as teclas.
    Shortcuts,
    About,
    NewWindow,
    Tab(Tabbing),
    /// Guarda a lista num arquivo, e larga no meio a que está lendo colunas.
    Export,
    StopExport,
    /// Mostra uma lista guardada.
    OpenList,
    Exit,
    /// O que se faz com o texto do campo.
    Type(Typing),
    Colors(Theme),
    Text(Zoom),
    /// Um jeito da janela que se liga e desliga.
    Taste(Taste),
    Units(Units),
    /// A tecla que abre o Snout de qualquer lugar.
    HotKey,
    /// As pastas que ficam fora da busca.
    Without,
    /// O que mudou por último.
    Latest,
    /// Uma parte do modelo dos nomes, pela posição na lista de textos.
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
    /// As datas menos usadas e os atributos.
    Others,
    Created,
    Accessed,
    Seen,
    Attributes,
    History,
    Comparing,
    Columns,
    /// O que mais dá para copiar de um item, além dele, do nome e do caminho.
    CopyMore,
    Theme,
    Text,
    List,
    Frame,
    Units,
    /// As janelas e as abas.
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
const HELP: &[Entry] = &[Item(Help), Item(Shortcuts), Item(About)];
/// Os favoritos mudam, e o menu deles é montado na hora de abrir.
pub const BAR: [&[Entry]; 6] = [FILE, EDIT, VIEW, SEARCH, &[], HELP];
pub const FAVORITES_IN_BAR: usize = 4;

/// O botão direito em cima de um item.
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
/// O botão direito na área vazia.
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
/// O botão direito no texto do painel, que só se lê.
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
/// O nome fica sempre: sem ele a lista não diz nada.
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
/// O que vem depois das buscas guardadas.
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

/// A linha do menu e o que ela escreve no campo de busca.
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
        // O texto destas é a própria busca.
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

/// Todos os que podem ter uma tecla, na ordem dos menus.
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
        // O resto deste menu são os favoritos da pessoa.
        let entries = if at == FAVORITES_IN_BAR {
            &[Item(AddFavorite), Item(Organize)]
        } else {
            entries
        };
        walk(t, entries, &plain(title), &mut all);
    }
    all
}

/// Os comandos que valem um por vez ganham uma bolinha, e os que se liga e desliga, um visto.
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

/// As partes que o modelo dos nomes aceita.
pub fn name_pieces() -> Vec<Piece> {
    let count = text().rename_pieces.len();
    let piece = |at: usize| Piece {
        label: text().rename_pieces[at].0.to_owned(),
        then: Then::Do(Insert(at)),
        ..Piece::default()
    };
    (0..count).map(piece).collect()
}

/// As pastas em que um favorito pode ficar: fora de todas, em cada uma das que existem e numa nova.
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

/// O símbolo de um comando, ou zero para os dos menus que não têm nenhum.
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
        // O do favorito depende do filtro que ele guarda. Os outros estão em menus só de escolhas, onde já há a marca do que está valendo.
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

/// O título de um submenu, o símbolo dele e o que há dentro.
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
        // Fica no menu das colunas, que não tem símbolos.
        Sub::Units => (t.unit, 0, UNITS),
    }
}

/// Os filtros por tipo, sem o resto do menu Pesquisar.
pub fn filters() -> &'static [Entry] {
    &SEARCH[2..][..9]
}

/// O que a janela sabe e o menu precisa mostrar.
pub trait State {
    /// Se o comando pode ser usado agora e se já está valendo.
    fn state(&self, command: Command) -> (bool, bool);
    /// Se ele existe nesta janela. Um que nunca funcionaria aqui não aparece.
    fn has(&self, _: Command) -> bool {
        true
    }
    /// A tecla dele, como nos menus.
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

/// Uma busca como linha de menu, onde o `&` marcaria uma letra e uma linha comprida demais sairia da tela.
fn as_line(search: &str) -> String {
    let mut line: String = search.chars().take(favorites::LONGEST_NAME).collect();
    if line.len() < search.len() {
        line.push('…');
    }
    line.replace('&', "&&")
}

/// As buscas guardadas, da mais nova para a mais velha.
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

/// Os favoritos, com os de uma pasta num submenu.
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

    /// O pedido foi de quem usa: num menu com símbolos, uma linha sem nada na frente parece defeito.
    #[test]
    fn ou_todas_as_linhas_tem_simbolo_ou_nenhuma() {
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
    fn todo_simbolo_tem_desenho() {
        for menu in menus() {
            every(&menu, &mut |pieces| {
                for piece in pieces.iter().filter(|piece| piece.symbol != 0) {
                    assert!(signs::has(piece.symbol), "{}", piece.label);
                }
            });
        }
    }

    #[test]
    fn letras_dos_menus_nao_se_repetem() {
        for menu in menus() {
            every(&menu, &mut |pieces| {
                let mut seen = HashSet::new();
                for piece in pieces {
                    if let Some(letter) = piece.letter() {
                        assert!(seen.insert(letter), "{letter} em {}", piece.label);
                    }
                }
            });
        }
    }

    /// O teste de cima só vê a língua de quem o roda.
    #[test]
    fn letras_nao_se_repetem_em_nenhuma_lingua() {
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
                    assert!(seen.insert(letter), "{letter} em {line}");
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
    fn riscos_so_ficam_entre_linhas() {
        for menu in menus() {
            every(&menu, &mut |pieces| {
                let is_rule = |piece: Option<&Piece>| piece.is_none_or(Piece::is_rule);
                assert!(!is_rule(pieces.first()) && !is_rule(pieces.last()));
                assert!(!pieces.windows(2).any(|two| two.iter().all(Piece::is_rule)));
            });
        }
    }

    #[test]
    fn busca_comprida_nao_sai_da_tela() {
        let past = past(&Anything);
        assert!(past[1].label.chars().count() <= favorites::LONGEST_NAME + 1);
        assert_eq!(
            super::super::popup::shown(&past[0].label),
            ("foto & praia".to_owned(), None)
        );
    }
}
