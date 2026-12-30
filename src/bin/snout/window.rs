//! A janela: um campo de busca, a lista e uma linha de situação, todos controles do próprio Windows.
//!
//! A lista é virtual. O controle só sabe quantas linhas existem e pergunta o texto das que estão na tela, então a janela guarda no máximo algumas centenas delas, seja qual for o tamanho do resultado.
//!
//! Os controles cuidam do teclado, da rolagem e dos leitores de tela. O desenho é nosso, porque o deles não tem tema escuro nem sabe grifar um pedaço do nome.

mod bar;
mod branches;
mod choice;
mod columns;
mod dates;
mod display;
mod drives;
mod errand;
mod extras;
mod field;
mod filters;
mod folder;
mod form;
mod grid;
mod help;
mod highlight;
mod hints;
mod keys;
mod latest;
mod menu;
mod more;
mod options;
mod organize;
pub mod popup;
mod press;
mod preview;
mod rename;
mod rename_many;
mod shortcuts;
mod strip;
mod table;
mod tabs;
mod tree;
mod typing;
mod web;
mod zoom;

use crate::actions::{self, Action};
use crate::cells::{Cells, Look};
use crate::excluded;
use crate::extras::{self as extra_columns, Extra};
use crate::favorites::{self, Change, Favorite, Lost};
use crate::format::{self, Local};
use crate::history::{self, Trail};
use crate::image::Image;
use crate::network::{self, Rounds};
use crate::picker::{CHANGED, EXPORTED, EXPORTING, LINKED, Purpose};
use crate::settings::{self, Settings};
use crate::shelf::Tabbing;
use crate::shell::{self, ShellMenu};
use crate::sift::{Over, Progress, Sift, Stage};
use crate::start::{Place, Start, title};
use crate::tastes::{NORMAL, Taste, Tastes};
use crate::thumbs::Thumbs;
use columns::Column;
pub use columns::kind_name;
use extras::{FACTS, Gather};
use field::Field;
use grid::{Icons, PICTURED};
use hints::{Hints, PAUSE};
use keys::Keys;
use menu::Command;
use preview::{LATE, PREVIEWED, Pane};
use snout::calendar::Calendar;
use snout::chosen::Selection;
use snout::client::{Client, Status, View};
use snout::design::*;
use snout::fold::to_utf16;
use snout::hotkey::{self, HotKey};
use snout::how::{Manner, Manners};
use snout::kind::Kind;
use snout::local::{Parts, Want, divide};
use snout::paint::{self, Brush, ICON, Ink, Round, load_icon};
use snout::panel::{Page, Panel};
use snout::pipe::wide;
use snout::prefs::{self, RELOAD};
use snout::process::Process;
use snout::protocol::{MAX_TEXT, PIPE, Row, Search};
use snout::saved::{self, Lent};
use snout::search::{Order, Query};
use snout::server::SHARED_REST;
use snout::setup::{CALLED, LIST_WINDOW, SETTINGS, WINDOW};
use snout::sieve::Job;
use snout::terms::{self, What};
use snout::text::{Text, plain, text};
use snout::theme::{self, Palette};
use snout::web as site;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, UNIX_EPOCH};
use tabs::Tabs;
use tree::{FOLDED, GROWN, Tree};
use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, DC_BRUSH, DeleteObject, EndPaint, ExcludeClipRect, GetDC, GetMonitorInfoW,
    GetStockObject, HBRUSH, HDC, HFONT, InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MapWindowPoints, MonitorFromWindow, PAINTSTRUCT, RDW_ALLCHILDREN, RDW_ERASE, RDW_INVALIDATE,
    RedrawWindow, ReleaseDC, ScreenToClient, SelectObject, SetBkColor, SetDCBrushColor,
    SetTextColor,
};
use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL};
use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemServices::{MK_CONTROL, SS_CENTERIMAGE, SS_NOPREFIX};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::HiDpi::GetSystemMetricsForDpi;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::{
    DefSubclassProc, SHACF_AUTOAPPEND_FORCE_OFF, SHACF_AUTOSUGGEST_FORCE_OFF, SHAutoComplete,
    SHFILEINFOW, SHGFI_SMALLICON, SHGFI_SYSICONINDEX, SHGFI_USEFILEATTRIBUTES, SHGetFileInfoW,
    SetWindowSubclass,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::{BOOL, w};

/// Chegou resultado novo da thread que fala com o serviço.
const ARRIVED: u32 = WM_APP + 1;
/// A escolha mudou, e todos os avisos dessa mudança já passaram.
const SETTLE: u32 = WM_APP + 3;
/// A leitura dos arquivos andou.
const SIFTED: u32 = WM_APP + 20;
/// O relógio que manda ler o que mudou desde a última leitura, o descanso mínimo entre as duas, em milissegundos, e quantas vezes o custo da última ele precisa ter.
const FRESH: usize = 20;
const FRESH_AFTER: u32 = 5000;
const FRESH_COST: u32 = 20;
/// Quanto a lista espera pelas linhas ao rolar. Passou disso, elas aparecem em branco e são preenchidas quando chegarem.
const PATIENCE: Duration = Duration::from_millis(50);
/// O relógio que devolve o rodapé à contagem dos itens, e quanto um aviso fica nele, em milissegundos.
const QUIET: usize = 1;
const SAID_FOR: u32 = 5000;
/// O relógio das pastas de rede, e de quanto em quanto tempo uma rodada começa.
const AGAIN: usize = 3;
const ROUND_AFTER: u32 = 60_000;
/// Uma leitura leva tempo, e o descanso dela só conta do fim. Se fosse igual ao do relógio, cada rodada chegaria um instante antes da hora e não leria nada.
const _: () = assert!(SHARED_REST.as_millis() + 5_000 <= ROUND_AFTER as u128);

/// Como a janela aparece para quem nunca a abriu.
const FIRST: Settings = Settings {
    shown: settings::FIRST_SHOWN,
    widths: settings::WIDTHS,
    order: 0,
    is_descending: false,
    has_filters: true,
    is_on_top: false,
    is_maximized: false,
    place: None,
    look: 0,
    keeps_history: true,
    has_preview: false,
    preview: PANE,
    manners: Manners::NONE,
};

/// O lugar da letra da lista entre as outras. É a única que muda com o zoom.
const LISTED: usize = 4;

/// Onde começa a barra de filtros, e onde começa a lista com ela à mostra.
const UNDER_FIELD: i32 = TIGHT + FIELD + SMALL;
const UNDER_FILTERS: i32 = UNDER_FIELD + ROW + SMALL;

struct App {
    window: HWND,
    edit: HWND,
    list: HWND,
    foot: HWND,
    filters: [HWND; filters::COUNT + 1],
    client: Client,
    view: RefCell<Arc<View>>,
    /// Número da busca mais recente. Enquanto o resultado dela não chega, a lista mostra a anterior.
    serial: Cell<u64>,
    order: Cell<(Order, bool)>,
    /// O tipo de arquivo mostrado. `None` mostra todos.
    kind: Cell<Option<Kind>>,
    /// Os jeitos de comparar ligados na aba da frente.
    manners: Cell<Manners>,
    columns: RefCell<Vec<Column>>,
    /// As que a pessoa escolheu entre as propriedades dos arquivos, à direita das outras, e a que ordena a lista no lugar de `order`.
    extras: RefCell<Vec<Extra>>,
    extra_order: RefCell<extra_columns::Order>,
    gather: Gather,
    /// Largura de cada coluna numa tela a 100%, também das que não estão aparecendo.
    widths: Cell<[i32; settings::COLUMNS]>,
    has_filters: Cell<bool>,
    pane: Pane,
    is_on_top: Cell<bool>,
    /// A mensagem que está sendo atendida veio do mouse.
    by_mouse: Cell<bool>,
    /// O item cujo nome está sendo editado.
    renaming: RefCell<Option<(u32, Row)>>,
    /// O item escolhido acabou de ser renomeado aqui, e a lista com o nome novo ainda não chegou.
    renamed: Cell<bool>,
    /// Enquanto o menu do botão direito está aberto: os itens dele, o submenu do Windows e o que o Explorer pôs lá.
    menu_rows: RefCell<Option<Rc<[Row]>>>,
    more: Cell<HMENU>,
    /// O menu que acabou de abrir, e o fundo de todos eles.
    opening: Cell<HMENU>,
    menu_back: Cell<HBRUSH>,
    shell: RefCell<Option<Rc<ShellMenu>>>,
    /// O que está escolhido, nas posições da lista que está na tela.
    selection: RefCell<Selection>,
    /// O número que o cliente deu a esta escolha. Zero antes da primeira de cada busca.
    revision: Cell<u64>,
    look: Cell<Look>,
    /// Zerado enquanto a lista está nos detalhes.
    cells: Cell<Cells>,
    /// A imagem vazia que dá ao controle o tamanho de cada item da grade.
    blank: Cell<HIMAGELIST>,
    thumbs: RefCell<Option<Thumbs<Image>>>,
    icons_large: RefCell<Icons>,
    /// Alguém de fora quer saber o texto de um item da grade. Nas contas do próprio controle ele fica vazio, senão a área do item cresceria com o nome.
    is_telling: Cell<bool>,
    /// O quanto a roda do mouse já andou com o Ctrl apertado.
    wheel: Cell<i32>,
    /// Quem está mexendo na escolha é o programa, e não a pessoa.
    applying: Cell<bool>,
    /// A escolha mudou e o serviço ainda não foi avisado.
    unsettled: Cell<bool>,
    /// O item, quando há um só, e não apenas a posição: a lista muda sozinha, e abrir o que passou a ocupar o lugar seria um desastre.
    only: RefCell<Option<(u32, Row)>>,
    /// Alguém já escolheu um item nesta busca. Se ele sumir do disco, Enter não pode cair no primeiro da lista.
    picked: Cell<bool>,
    /// O que está escrito no rodapé.
    noted: RefCell<String>,
    /// O rodapé está com um aviso no lugar da contagem.
    is_saying: Cell<bool>,
    /// Se há uma exportação lendo colunas, e se já foi pedido que ela pare.
    export_state: Cell<Option<bool>>,
    /// Alguma linha foi desenhada em branco porque ainda não tinha chegado.
    has_blank: Cell<bool>,
    /// O texto da busca mais recente e, já separados, os termos da que está na tela. São eles que dizem o que grifar.
    asked: RefCell<String>,
    /// Se a janela é a de uma lista guardada, e não a do computador.
    shelf: Option<Shown>,
    typing: Rc<Field>,
    /// O campo em que o menu de texto está aberto.
    writing: Cell<HWND>,
    query: RefCell<Query>,
    /// A busca dividida entre o que o serviço responde e o que depende de abrir os arquivos, e quem está abrindo.
    parts: RefCell<Parts>,
    sift: RefCell<Option<Sift>>,
    /// O relógio que manda ler as novidades já está correndo.
    is_due: Cell<bool>,
    /// O caminho até a busca atual, para saber quais valem guardar.
    trail: RefCell<Trail>,
    keeps_history: Cell<bool>,
    /// O submenu com as buscas guardadas, que só é preenchido quando abre.
    past: Cell<HMENU>,
    /// Se a busca atual está nos favoritos. `None` quando não há busca nem filtro.
    star: Cell<Option<bool>>,
    /// O menu dos favoritos, que também só é preenchido quando abre.
    stars: Cell<HMENU>,
    /// O último favorito que saiu.
    lost: RefCell<Option<Lost>>,
    /// As pastas que não aparecem nos resultados.
    without: RefCell<Vec<String>>,
    /// As pastas de rede, e se elas estão sendo relidas de tempos em tempos.
    rounds: Rounds,
    is_watching: Cell<bool>,
    /// O processo que está perguntando por uma pasta, ou zero, e o que ele respondeu.
    asking: Cell<u32>,
    answer: RefCell<Option<PathBuf>>,
    palette: Cell<Palette>,
    /// A lista de ícones do sistema e a posição de cada extensão nela.
    images: Cell<HIMAGELIST>,
    icons: RefCell<HashMap<Vec<u8>, i32>>,
    /// Uma imagem vazia. A altura dela é o que dá a altura das linhas, e a largura guarda o lugar do ícone.
    spacer: Cell<HIMAGELIST>,
    badges: Cell<[HICON; 2]>,
    /// A comum, a do campo de busca, a dos símbolos, a das setas e a da lista.
    fonts: Cell<[HFONT; 5]>,
    /// A parte do campo que está sob o mouse, quando é um botão.
    hot: Cell<Spot>,
    is_past_open: Cell<bool>,
    dpi: Cell<u32>,
    tastes: Cell<Tastes>,
    /// O lugar da janela antes de ela tomar a tela toda. `None` fora da tela cheia.
    before: Cell<Option<WINDOWPLACEMENT>>,
    /// A barra de menus de quem não a quer à mostra, até o Alt chamar.
    spare_bar: Cell<HMENU>,
    /// O número da última busca sem nada escrito, para quem só quer ver a lista depois de escrever.
    unseen: Cell<u64>,
    /// Quem está abrindo a edição do nome é o comando, e não um clique.
    renames: Cell<bool>,
    keys: RefCell<Keys>,
    tabs: Tabs,
    hints: Hints,
    tree: Tree,
}

fn send(window: HWND, message: u32, w: usize, l: isize) -> isize {
    // SAFETY: quem chama passa uma mensagem cujos parâmetros valem durante a chamada.
    unsafe { SendMessageW(window, message, w, l) }
}

fn repaint(window: HWND) {
    // SAFETY: a janela é nossa, e o retângulo nulo quer dizer ela toda.
    unsafe { InvalidateRect(window, std::ptr::null(), 0) };
}

fn warn_if(has_failed: bool) {
    if has_failed {
        // SAFETY: a chamada só toca um som.
        unsafe { MessageBeep(MB_ICONWARNING) };
    }
}

fn is_down(key: VIRTUAL_KEY) -> bool {
    // SAFETY: a chamada só consulta o teclado.
    unsafe { GetKeyState(key as i32) < 0 }
}

/// O que muda numa janela que mostra uma lista guardada.
struct Shown {
    pipe: String,
    name: String,
    /// De quando ela é, para o rodapé.
    about: String,
}

impl Shown {
    fn new(path: &Path, list: &Lent) -> Self {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let changed = std::fs::metadata(path).and_then(|data| data.modified());
        let at = changed
            .ok()
            .and_then(|at| at.duration_since(UNIX_EPOCH).ok());
        let at = u32::try_from(at.map_or(0, |at| at.as_secs())).unwrap_or(0);
        Self {
            pipe: list.pipe().to_owned(),
            name: name.into_owned(),
            about: text().list_of.replace('*', &Local::current().date(at)),
        }
    }
}

/// As janelas abertas a partir de outra, cada uma na thread dela.
static OTHERS: Mutex<Vec<JoinHandle<()>>> = Mutex::new(Vec::new());

/// Abre a primeira janela, ou entrega o pedido à que já estiver aberta, e só volta quando a última fechar.
pub fn run(start: Start) -> io::Result<()> {
    if start.hand_over() {
        return Ok(());
    }
    // Quem espera a tecla pode ter sido fechado por uma atualização. Em outra thread, para não atrasar a janela.
    std::thread::spawn(|| {
        std::env::current_exe().map(|program| {
            hotkey::start(&program);
            site::start(&program)
        })
    });
    let result = open(start, None);
    loop {
        // Uma delas pode abrir mais uma enquanto se espera, e por isso a lista não fica presa durante a espera.
        let other = OTHERS.lock().unwrap().pop();
        let Some(other) = other else { break };
        _ = other.join();
    }
    actions::finish();
    result
}

/// Mostra uma lista guardada numa janela só dela. Quem responde às buscas é outro processo, que vai embora quando a janela fecha.
pub fn show_list(path: &Path, start: Start) -> io::Result<()> {
    let list = std::env::current_exe()
        .and_then(|program| Lent::open(&program.with_file_name("snout-cli.exe"), path));
    match list {
        Ok(list) => {
            let result = open(start, Some(Shown::new(path, &list)));
            actions::finish();
            result
        }
        Err(error) => {
            theme::follow_in_menus();
            let page = Page {
                title: text().list_failed,
                body: &saved::explain(path, &error),
                secondary: text().close,
                ..Page::default()
            };
            Panel::open()?.ask(&page);
            Err(error)
        }
    }
}

/// Se há outra janela de busca além desta.
fn has_sisters(window: HWND) -> bool {
    let mut other = std::ptr::null_mut();
    loop {
        // SAFETY: a classe é constante, e a janela anterior nula quer dizer começar do início.
        other = unsafe { FindWindowExW(std::ptr::null_mut(), other, WINDOW, std::ptr::null()) };
        if other.is_null() || other != window {
            return !other.is_null();
        }
    }
}

/// Abre o Snout de novo, com este pedido e com licença para ficar na frente.
fn open_program(arguments: &str) -> io::Result<()> {
    let child = Process::start(&std::env::current_exe()?, arguments)?;
    // SAFETY: a chamada só recebe o número do processo.
    unsafe { AllowSetForegroundWindow(child.id) };
    Ok(())
}

/// Abre mais uma janela neste mesmo processo.
fn open_another(start: Start) {
    let window = std::thread::spawn(|| {
        warn_if(open(start, None).is_err());
        // Com outra janela aberta o processo continua, e o que era desta não precisa continuar com ele.
        snout::memory::give_back();
    });
    let mut others = OTHERS.lock().unwrap();
    others.retain(|other| !other.is_finished());
    others.push(window);
}

/// Onde pôr uma janela para ela não cobrir a que está na frente: um passo para baixo e para o lado ou, sem lugar na tela, de volta ao canto.
fn cascade(front: RECT, step: i32, screen: RECT) -> [i32; 4] {
    let (wide, tall) = (front.right - front.left, front.bottom - front.top);
    let (mut left, mut top) = (front.left + step, front.top + step);
    if left + wide > screen.right {
        left = screen.left;
    }
    if top + tall > screen.bottom {
        top = screen.top;
    }
    [left, top, left + wide, top + tall]
}

/// O lugar da próxima janela, se já houver uma.
fn beside_front() -> Option<[i32; 4]> {
    let mut now = WINDOWPLACEMENT {
        length: size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    let mut screen = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: a classe é constante e as estruturas têm o tamanho informado. Uma janela que feche no meio só faz as chamadas falharem.
    unsafe {
        let front = FindWindowW(WINDOW, std::ptr::null());
        let monitor = MonitorFromWindow(front, MONITOR_DEFAULTTONEAREST);
        if GetWindowPlacement(front, &mut now) == 0 || GetMonitorInfoW(monitor, &mut screen) == 0 {
            return None;
        }
        let step = (EDGE + SMALL) * dpi_of(front) as i32 / 96;
        let mut area = now.rcNormalPosition;
        if GetWindowLongW(front, GWL_STYLE) as u32 & WS_THICKFRAME == 0 {
            // A da frente está na tela cheia, e o lugar que ela tinha antes é o que ficou guardado.
            area = Settings::area(Settings::load(SETTINGS)?.place?);
        }
        Some(cascade(area, step, screen.rcWork))
    }
}

/// Uma janela, do começo ao fim. Tudo o que é dela fica nesta thread e sai da memória quando ela fecha.
fn open(start: Start, shelf: Option<Shown>) -> io::Result<()> {
    let place = beside_front();
    // SAFETY: chamadas comuns da interface do Windows, todas nesta thread. Os textos de `w!` são constantes.
    unsafe {
        theme::follow_in_menus();
        // Também vale para a lista de ícones do sistema.
        shell::start();
        let controls = INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_LISTVIEW_CLASSES,
        };
        InitCommonControlsEx(&controls);
        let instance = GetModuleHandleW(std::ptr::null());
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            hIcon: LoadIconW(instance, ICON),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            lpszClassName: if shelf.is_some() { LIST_WINDOW } else { WINDOW },
            ..Default::default()
        };
        // Da segunda janela em diante a classe já existe, e se faltar de verdade quem reclama é a linha seguinte.
        RegisterClassExW(&class);
        let window = CreateWindowExW(
            0,
            class.lpszClassName,
            title(shelf.as_ref().map_or("", |shelf| &shelf.name)).as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            instance,
            std::ptr::null(),
        );
        if window.is_null() {
            return Err(io::Error::last_os_error());
        }
        let child = |class, style: u32, id: isize| {
            CreateWindowExW(
                0,
                class,
                std::ptr::null(),
                WS_CHILD | WS_VISIBLE | style,
                0,
                0,
                0,
                0,
                window,
                id as _,
                instance,
                std::ptr::null(),
            )
        };
        // Um rótulo sem tamanho: ninguém vê, mas é dele que o leitor de tela tira o nome do campo.
        let hint = match &shelf {
            Some(shelf) => text().list_hint.replace('*', &shelf.name),
            None => text().hint.to_owned(),
        };
        SetWindowTextW(child(w!("STATIC"), 0, 4), wide(&hint).as_ptr());
        let edit = child(w!("EDIT"), WS_TABSTOP | ES_AUTOHSCROLL as u32, 1);
        let list = child(
            WC_LISTVIEWW,
            WS_TABSTOP
                | LVS_REPORT
                | LVS_OWNERDATA
                | LVS_SHOWSELALWAYS
                | LVS_EDITLABELS
                | LVS_SHAREIMAGELISTS,
            2,
        );
        let foot = child(w!("STATIC"), SS_NOPREFIX | SS_CENTERIMAGE, 3);
        if edit.is_null() || list.is_null() || foot.is_null() {
            return Err(io::Error::last_os_error());
        }
        let filters = App::make_filters(window);
        if filters.contains(&std::ptr::null_mut()) {
            return Err(io::Error::last_os_error());
        }
        let mut saved = Settings::load(SETTINGS).unwrap_or(FIRST);
        if place.is_some() {
            (saved.place, saved.is_maximized) = (place, false);
        }
        let pipe = shelf.as_ref().map_or(PIPE, |shelf| &shelf.pipe).to_owned();
        // As pastas de rede e as que ficam de fora são do computador, e uma lista mostra tudo o que há nela.
        let (without, shared) = match shelf {
            Some(_) => Default::default(),
            None => (
                excluded::load(SETTINGS).unwrap_or_default(),
                network::load(SETTINGS).unwrap_or_default(),
            ),
        };
        let order = *Order::ALL.get(saved.order as usize).unwrap_or(&Order::Name);
        let order = start.order.unwrap_or((order, saved.is_descending));
        let target = window as isize;
        let raw = Box::into_raw(Box::new(App {
            window,
            edit,
            list,
            foot,
            filters,
            client: Client::start(pipe.clone(), move || {
                PostMessageW(target as HWND, ARRIVED, 0, 0);
            }),
            view: RefCell::default(),
            serial: Cell::new(1),
            order: Cell::new(order),
            kind: Cell::new(None),
            manners: Cell::new(saved.manners),
            columns: RefCell::new(columns::chosen_columns(saved.shown)),
            extras: RefCell::default(),
            extra_order: RefCell::default(),
            gather: Gather::default(),
            widths: Cell::new(saved.widths),
            has_filters: Cell::new(saved.has_filters),
            pane: Pane::new(saved.has_preview, saved.preview),
            is_on_top: Cell::new(false),
            by_mouse: Cell::new(false),
            renaming: RefCell::new(None),
            renamed: Cell::new(false),
            menu_rows: RefCell::new(None),
            more: Cell::new(std::ptr::null_mut()),
            opening: Cell::new(std::ptr::null_mut()),
            menu_back: Cell::new(std::ptr::null_mut()),
            shell: RefCell::new(None),
            selection: RefCell::default(),
            revision: Cell::new(0),
            look: Cell::new(*Look::ALL.get(saved.look as usize).unwrap_or(&Look::Details)),
            cells: Cell::default(),
            blank: Cell::new(0),
            thumbs: RefCell::new(None),
            icons_large: RefCell::default(),
            is_telling: Cell::new(false),
            wheel: Cell::new(0),
            applying: Cell::new(false),
            unsettled: Cell::new(false),
            only: RefCell::new(None),
            picked: Cell::new(false),
            noted: RefCell::default(),
            is_saying: Cell::default(),
            export_state: Cell::default(),
            has_blank: Cell::new(false),
            asked: RefCell::default(),
            typing: Rc::new(Field::new(&hint)),
            shelf,
            writing: Cell::new(std::ptr::null_mut()),
            query: RefCell::default(),
            parts: RefCell::default(),
            sift: RefCell::new(None),
            is_due: Cell::new(false),
            trail: RefCell::default(),
            keeps_history: Cell::new(saved.keeps_history),
            past: Cell::new(std::ptr::null_mut()),
            star: Cell::new(None),
            stars: Cell::new(std::ptr::null_mut()),
            lost: RefCell::default(),
            without: RefCell::new(without),
            rounds: Rounds::new(&pipe, shared),
            is_watching: Cell::new(false),
            asking: Cell::new(0),
            answer: RefCell::default(),
            palette: Cell::new(Palette::current()),
            images: Cell::new(0),
            icons: RefCell::default(),
            spacer: Cell::new(0),
            badges: Cell::new([std::ptr::null_mut(); 2]),
            fonts: Cell::new([std::ptr::null_mut(); 5]),
            hot: Cell::new(Spot::Outside),
            is_past_open: Cell::new(false),
            dpi: Cell::new(dpi_of(window)),
            tastes: Cell::new(Tastes::load(SETTINGS)),
            before: Cell::new(None),
            spare_bar: Cell::new(std::ptr::null_mut()),
            unseen: Cell::new(0),
            renames: Cell::new(false),
            keys: RefCell::new(Keys::load(SETTINGS).unwrap_or_default()),
            tabs: Tabs::default(),
            hints: Hints::default(),
            tree: Tree::default(),
        }));
        let app: &App = &*raw;
        format::list_in(app.tastes.get().units);
        app.load_extras();
        if start.order.is_some() || start.by.is_some() {
            app.order.set(order);
            app.extra_order.replace(start.by.clone());
        }
        app.prepare();
        SetWindowLongPtrW(window, GWLP_USERDATA, (&raw const *app) as isize);
        popup::follow_frames();
        app.set_bar();
        app.appear(&saved);
        app.arrange();
        app.show_tree();
        if app.look.get().is_grid() {
            app.apply_look();
        }
        let has_order =
            app.order.get() != (Order::Name, false) || app.extra_order.borrow().is_some();
        if start.kind.is_some() || !start.text.is_empty() {
            app.begin(&start);
        } else if has_order || !app.without.borrow().is_empty() || app.hides_all() {
            // A thread que fala com o serviço começa sozinha por tudo, na ordem dos nomes.
            app.search();
        }
        app.arrived();
        // Mesmo sem nenhuma pasta, porque o serviço pode ter guardado uma que saiu da lista com ele parado.
        app.rounds.start(false);
        app.watch_network(false);
        SetFocus(edit);
        if start.options {
            app.options_soon();
        }

        let mut message = MSG::default();
        while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
            let is_mouse = (WM_MOUSEFIRST..=WM_MOUSELAST).contains(&message.message);
            app.by_mouse.set(is_mouse);
            app.hints.hear(&message);
            if !app.key(&message) {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        // A janela já não existe, e com ela foi embora quem ainda poderia usar este endereço.
        drop(Box::from_raw(raw));
    }
    shell::stop();
    Ok(())
}

unsafe extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: o endereço guardado é o de um `App` que só sai da memória depois de a janela sumir. Antes de ele existir, o valor é nulo. As estruturas de WM_NOTIFY são do tipo que o código do aviso diz.
    unsafe {
        let app = (GetWindowLongPtrW(window, GWLP_USERDATA) as *const App).as_ref();
        if let Some(app) = app
            && let Some(result) = app.handle(message, w, l)
        {
            return result;
        }
        if message == WM_DESTROY {
            if let Some(app) = app {
                app.save();
            }
            PostQuitMessage(0);
            return 0;
        }
        let result = DefWindowProcW(window, message, w, l);
        if let (Some(app), WM_NCPAINT | WM_NCACTIVATE) = (app, message) {
            app.cover_line();
        }
        result
    }
}

impl Drop for App {
    fn drop(&mut self) {
        // SAFETY: as janelas e os menus que usavam tudo isto já foram destruídos, e as chamadas recusam o que nunca chegou a ser criado.
        unsafe {
            for font in self.fonts.get() {
                DeleteObject(font);
            }
            for icon in self.badges.get() {
                DestroyIcon(icon);
            }
            for images in [self.spacer.get(), self.blank.get()] {
                if images != 0 {
                    ImageList_Destroy(images);
                }
            }
            DeleteObject(self.menu_back.get());
            DestroyMenu(self.spare_bar.get());
        }
    }
}

/// Uma busca que não pede nada e não acha nada é sinal de que não há disco no índice. Numa lista guardada, só de que ela é vazia.
fn empty_line(t: &'static Text, is_saved: bool, asked: &str) -> &'static str {
    if !is_saved && asked.trim().is_empty() {
        t.nothing_there
    } else {
        t.nothing
    }
}

/// Fica na frente da lista para desenhar o título das colunas, que só avisa a ela.
unsafe extern "system" fn list_procedure(
    window: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    app: usize,
) -> LRESULT {
    // SAFETY: `app` é o endereço de um `App`, que só sai da memória depois de todas as janelas dele, e o aviso é do tipo que o código dele diz.
    unsafe {
        let app = &*(app as *const App);
        match message {
            WM_NOTIFY => match (*(l as *const NMHDR)).code {
                NM_CUSTOMDRAW => return app.draw_header(&*(l as *const NMCUSTOMDRAW)),
                NM_RCLICK => {
                    app.column_menu();
                    return 1;
                }
                _ => {}
            },
            // O campo em que se edita o nome.
            WM_CTLCOLOREDIT => return app.color_control(w as HDC, l as HWND),
            // O título das colunas e o campo em que se edita o nome também passam por aqui.
            WM_SETCURSOR
                if w as HWND == window && l as u32 & 0xFFFF == HTCLIENT && app.is_on_link() =>
            {
                SetCursor(LoadCursorW(std::ptr::null_mut(), IDC_HAND));
                return 1;
            }
            WM_MOUSEWHEEL if w as u32 & MK_CONTROL != 0 => {
                app.turn((w >> 16) as i16 as i32);
                return 0;
            }
            // Um leitor de tela, ou a edição do nome, que também começa por um relógio depois do segundo clique.
            LVM_GETITEMTEXTW | LVM_GETITEMTEXTA | LVM_GETITEMW | LVM_GETITEMA | LVM_EDITLABELW
            | LVM_FINDITEMW | WM_TIMER => {
                let old = app.is_telling.replace(true);
                let result = DefSubclassProc(window, message, w, l);
                app.is_telling.set(old);
                return result;
            }
            WM_NCPAINT => {
                let result = DefSubclassProc(window, message, w, l);
                app.cover_corner(window);
                return result;
            }
            _ => {}
        }
        DefSubclassProc(window, message, w, l)
    }
}

impl App {
    fn scale(&self, n: i32) -> i32 {
        self.brush().scale(n)
    }

    fn brush(&self) -> Brush {
        Brush {
            palette: self.palette.get(),
            dpi: self.dpi.get(),
        }
    }

    fn prepare(&'static self) {
        let style = LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER | LVS_EX_LABELTIP;
        send(
            self.list,
            LVM_SETEXTENDEDLISTVIEWSTYLE,
            style as usize,
            style as isize,
        );
        // SAFETY: as janelas são nossas, e o `App` só sai da memória depois delas.
        unsafe {
            SetWindowSubclass(
                self.list,
                Some(list_procedure),
                1,
                self as *const _ as usize,
            );
            self.typing.follow(self.edit);
            self.give_menu(self.edit);
            // Desliga as sugestões, mas de quebra faz o Ctrl+Backspace apagar uma palavra em vez de escrever um quadradinho.
            SHAutoComplete(
                self.edit,
                SHACF_AUTOSUGGEST_FORCE_OFF | SHACF_AUTOAPPEND_FORCE_OFF,
            );
        }
        send(self.edit, EM_SETLIMITTEXT, MAX_TEXT / 4, 0);
        self.insert_columns();
        let mut info = SHFILEINFOW::default();
        // SAFETY: com SHGFI_USEFILEATTRIBUTES o caminho é só um exemplo, e a estrutura tem o tamanho informado. A lista de ícones é do sistema e não é liberada.
        let images = unsafe {
            SHGetFileInfoW(
                w!("x"),
                FILE_ATTRIBUTE_NORMAL,
                &mut info,
                size_of::<SHFILEINFOW>() as u32,
                SHGFI_SYSICONINDEX | SHGFI_SMALLICON | SHGFI_USEFILEATTRIBUTES,
            )
        };
        self.images.set(images as HIMAGELIST);
        self.fit_dpi();
        self.dress();
    }

    /// Põe a janela na tela, onde ela estava da última vez.
    fn appear(&self, saved: &Settings) {
        // SAFETY: a janela é nossa e a estrutura tem o tamanho informado. Se o lugar guardado ficou fora das telas de hoje, o Windows traz a janela para dentro.
        unsafe {
            if let Some(place) = saved.place {
                let how = if saved.is_maximized {
                    SW_SHOWMAXIMIZED
                } else {
                    SW_SHOWNORMAL
                };
                let to = WINDOWPLACEMENT {
                    length: size_of::<WINDOWPLACEMENT>() as u32,
                    showCmd: how as u32,
                    rcNormalPosition: Settings::area(place),
                    ..Default::default()
                };
                SetWindowPlacement(self.window, &to);
            } else {
                let flags = SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE;
                let (wide, tall) = (self.scale(FIRST_SIZE.0), self.scale(FIRST_SIZE.1));
                SetWindowPos(self.window, std::ptr::null_mut(), 0, 0, wide, tall, flags);
                ShowWindow(self.window, SW_SHOWNORMAL);
            }
        }
        if saved.is_on_top {
            self.keep_on_top(true);
        }
    }

    fn save(&self) {
        self.save_settings();
        let last = self
            .trail
            .borrow_mut()
            .closed(self.has_results(), Instant::now());
        self.remember(last);
    }

    /// Guarda como a janela está agora.
    fn save_settings(&self) {
        self.keep_widths();
        let now = self.placement();
        let area = now.rcNormalPosition;
        let (order, is_descending) = self.order.get();
        let settings = Settings {
            shown: columns::bits(&self.columns.borrow()),
            widths: self.widths.get(),
            order: order as u32,
            is_descending,
            has_filters: self.has_filters.get(),
            is_on_top: self.is_on_top.get(),
            is_maximized: match now.showCmd as i32 {
                SW_SHOWMAXIMIZED => true,
                SW_SHOWMINIMIZED => now.flags & WPF_RESTORETOMAXIMIZED != 0,
                _ => false,
            },
            place: Some([area.left, area.top, area.right, area.bottom]),
            look: self.look.get() as u32,
            keeps_history: self.keeps_history.get(),
            has_preview: self.pane.is_on(),
            preview: self.pane.width(),
            manners: self.manners.get(),
        };
        settings.save(SETTINGS);
        self.save_extras();
    }

    /// Guarda o que vale para todas as janelas e avisa as outras.
    fn spread(&self) {
        self.save_settings();
        prefs::announce();
    }

    /// Mais uma janela, com o jeito desta.
    fn new_window(&self, start: Start) {
        self.save_settings();
        if self.shelf.is_some() {
            // Este processo guarda a lista inteira na memória, e uma janela de busca aberta nele a manteria lá depois de a lista fechar.
            return warn_if(open_program("--new").is_err());
        }
        open_another(start);
    }

    /// Faz a busca que veio de fora.
    fn begin(&self, start: &Start) {
        if start.order.is_some() || start.by.is_some() {
            self.take_order(start.order.unwrap_or(self.order.get()), start.by.clone());
        }
        self.show_search(&start.text, start.kind);
    }

    /// Troca a ordem sem refazer a busca, que quem chama vai fazer. Uma propriedade vale no lugar da ordem comum.
    fn take_order(&self, order: (Order, bool), by: extra_columns::Order) {
        let is_same = self.order.get() == order && *self.extra_order.borrow() == by;
        if !is_same {
            self.order.set(order);
            self.extra_order.replace(by);
            self.mark_order();
        }
    }

    /// Guarda a última janela no ícone perto do relógio em vez de fechá-la, se a pessoa quis assim. Sem o ícone na tela ela ficaria perdida, então fecha como sempre.
    fn tuck_away(&self) -> bool {
        let tastes = self.tastes.get();
        let is_wanted = tastes.has(Taste::Icon) && tastes.has(Taste::CloseToIcon);
        // O ícone só sabe chamar de volta a busca no computador.
        if !is_wanted || self.shelf.is_some() || has_sisters(self.window) || !hotkey::has_icon() {
            return false;
        }
        self.save();
        if tastes.has(Taste::Clear) {
            self.clear_search();
        }
        // SAFETY: a janela é nossa.
        unsafe { ShowWindow(self.window, SW_HIDE) };
        self.go_quiet(true);
        if self.is_growing() {
            // Quem fechou a janela não está esperando o resultado. Uma minimizada continua lendo.
            self.stop_sifting();
        }
        snout::memory::give_back();
        true
    }

    /// Para de acompanhar os discos enquanto ninguém está vendo a janela, ou volta a acompanhar.
    fn go_quiet(&self, is_hidden: bool) {
        self.client.pause(is_hidden);
        self.watch_network(is_hidden);
    }

    /// Um pedido de quem abriu o Snout de novo.
    fn asked_from_outside(&self, start: Start) {
        // SAFETY: a chamada só consulta.
        let is_busy = unsafe { IsWindowEnabled(self.window) == 0 };
        // Com outra tela aberta por cima, trocar a busca por baixo dela passaria sem ninguém ver.
        if start.place == Place::Window || is_busy {
            return self.new_window(start);
        }
        self.come_forward();
        if start.options {
            return self.options_soon();
        }
        if start.place == Place::Tab && self.tabs.can(Tabbing::New) {
            self.new_tab(&start);
        } else {
            self.begin(&start);
        }
    }

    fn remember(&self, search: Option<String>) {
        if let Some(search) = search
            && self.keeps_history.get()
        {
            history::add(SETTINGS, &search);
        }
    }

    /// Se o que está na tela é o resultado do que está no campo, e não está vazio.
    fn has_results(&self) -> bool {
        let view = self.view.borrow();
        view.status == Status::Ready && view.serial == self.serial.get() && view.total > 0
    }

    fn keep_on_top(&self, is_on_top: bool) {
        self.is_on_top.set(is_on_top);
        let after = if is_on_top {
            HWND_TOPMOST
        } else {
            HWND_NOTOPMOST
        };
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        // SAFETY: a janela é nossa.
        unsafe { SetWindowPos(self.window, after, 0, 0, 0, 0, flags) };
    }

    /// Tudo o que depende da escala do monitor.
    fn fit_dpi(&self) {
        self.set_fonts();
        self.fit_rows();
        self.fit_tree();
        self.drop_pictures();
        // SAFETY: os ícones antigos só são apagados depois de trocados.
        unsafe {
            let badge = |metric| {
                let side = GetSystemMetricsForDpi(metric, self.dpi.get());
                load_icon(side)
            };
            let badges = [badge(SM_CXSMICON), badge(SM_CXICON)];
            for (which, icon) in [ICON_SMALL, ICON_BIG].into_iter().zip(badges) {
                send(self.window, WM_SETICON, which as usize, icon as isize);
            }
            for icon in self.badges.replace(badges) {
                DestroyIcon(icon);
            }
        }
    }

    /// Veste a janela com as cores do tema em uso.
    fn dress(&self) {
        let palette = Palette::current();
        self.palette.set(palette);
        highlight::dress(&palette);
        self.dress_field();
        palette.frame(self.window);
        palette.control(self.list);
        palette.control(self.pane.text_window());
        palette.control(send(self.list, LVM_GETTOOLTIPS, 0, 0) as HWND);
        self.dress_strip();
        self.dress_tree();
        for (message, color) in [
            (LVM_SETBKCOLOR, palette.back),
            (LVM_SETTEXTBKCOLOR, palette.back),
            (LVM_SETTEXTCOLOR, palette.text),
        ] {
            send(self.list, message, 0, color as isize);
        }
        let all = RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN;
        // SAFETY: a janela é nossa, e as áreas nulas querem dizer ela toda.
        unsafe {
            RedrawWindow(self.window, std::ptr::null(), std::ptr::null_mut(), all);
            DrawMenuBar(self.window);
        }
    }

    /// Relê as preferências, que podem ter mudado nesta janela ou em outra.
    fn reload(&self) {
        theme::follow_in_menus();
        if Palette::current() != self.palette.get() {
            // O mesmo aviso que o Windows manda quando o tema é o dele, para a tela que estiver aberta por cima também trocar de roupa.
            // SAFETY: as janelas são desta thread, e o aviso não leva endereço.
            unsafe { EnumThreadWindows(GetCurrentThreadId(), Some(theme_changed), 0) };
        }
        if let Some(saved) = Settings::load(SETTINGS) {
            self.keeps_history.set(saved.keeps_history);
            if self.has_filters.replace(saved.has_filters) != saved.has_filters {
                self.arrange();
            }
        }
        self.check_star();
        // As pastas são da busca no computador, e a janela de uma lista mostra tudo o que há nela.
        if self.shelf.is_none() {
            self.leave_out(&excluded::load(SETTINGS).unwrap_or_default());
            if let Ok(folders) = network::load(SETTINGS) {
                self.share(&folders);
            }
        }
        let old = self.tastes.replace(Tastes::load(SETTINGS));
        self.follow_tastes(old);
        self.follow_keys();
        self.show_tree();
    }

    fn dress_field(&self) {
        self.typing.dress(self.fonts.get()[1], self.palette.get());
    }

    fn with_dc(&self, window: HWND, draw: impl FnOnce(HDC)) {
        // SAFETY: a folha é devolvida na mesma chamada.
        unsafe {
            let dc = GetDC(window);
            draw(dc);
            ReleaseDC(window, dc);
        }
    }

    /// Desenha com uma das nossas letras e deixa a anterior de volta no lugar.
    fn with_font(&self, dc: HDC, which: usize, draw: impl FnOnce()) {
        // SAFETY: a letra é nossa e está em uso enquanto a janela existir.
        unsafe {
            let old = SelectObject(dc, self.fonts.get()[which]);
            draw();
            SelectObject(dc, old);
        }
    }

    fn field(&self) -> RECT {
        let area = client_area(self.window);
        let top = self.strip_height() + self.scale(TIGHT);
        RECT {
            left: self.scale(MARGIN),
            top,
            right: area.right - self.scale(MARGIN),
            bottom: top + self.scale(FIELD),
        }
    }

    /// Os dois botões da ponta do campo, do jeito que aparecem: o da seta, que mostra as buscas guardadas, e o da estrela, que põe a busca nos favoritos.
    fn past_face(&self) -> RECT {
        let mut face = paint::inset(&self.field(), self.scale(TIGHT));
        face.left = face.right - self.scale(FIELD_BUTTON);
        face
    }

    fn star_face(&self) -> RECT {
        let past = self.past_face();
        let step = self.scale(FIELD_BUTTON + THICK);
        RECT {
            left: past.left - step,
            right: past.right - step,
            ..past
        }
    }

    /// Onde o clique vale para cada um: na altura toda do campo e até a beirada, para ninguém errar por pouco.
    fn past_button(&self) -> RECT {
        RECT {
            left: self.past_face().left - self.scale(HAIR),
            ..self.field()
        }
    }

    fn star_button(&self) -> RECT {
        RECT {
            left: self.star_face().left - self.scale(HAIR),
            right: self.past_button().left,
            ..self.field()
        }
    }

    /// A lupa, só um enfeite que diz para que serve o campo.
    fn lens(&self) -> RECT {
        let field = self.field();
        let left = field.left + self.scale(MARGIN);
        RECT {
            left,
            right: left + self.scale(SYMBOL),
            ..field
        }
    }

    /// Acende o botão que está sob o mouse, e pede para saber quando ele sair.
    fn feel(&self, spot: Spot) {
        let spot = spot.button();
        if self.hot.replace(spot) == spot {
            return;
        }
        let mut track = TRACKMOUSEEVENT {
            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: self.window,
            dwHoverTime: 0,
        };
        // SAFETY: a janela é nossa, e as estruturas vivem durante as chamadas.
        unsafe {
            TrackMouseEvent(&mut track);
            for button in [self.past_button(), self.star_button()] {
                InvalidateRect(self.window, &button, 0);
            }
        }
    }

    /// O que está sob o mouse agora. Um menu aberto fica com os avisos dele, e a janela não sabe para onde ele foi.
    fn feel_again(&self) {
        let mut at = POINT::default();
        // SAFETY: as chamadas só consultam e preenchem o ponto.
        let is_ours = unsafe {
            GetCursorPos(&mut at);
            let is_ours = WindowFromPoint(at) == self.window;
            ScreenToClient(self.window, &mut at);
            is_ours
        };
        self.hot.set(Spot::Outside);
        self.feel(if is_ours {
            self.spot(packed(at))
        } else {
            Spot::Outside
        });
        self.repaint_field();
    }

    fn draw_field_button(&self, dc: HDC, face: &RECT, symbol: u16, spot: Spot, color: COLORREF) {
        let p = self.palette.get();
        let is_open = spot == Spot::Past && self.is_past_open.get();
        let is_hot = is_open || self.hot.get() == spot;
        if is_hot {
            Round {
                back: p.chosen,
                line: p.chosen,
                edge: 0,
                around: p.field,
                radius: self.scale(ROUND_SMALL),
                under: None,
            }
            .draw(dc, face);
        }
        let color = lit(&p, color, is_hot);
        paint::symbol(dc, face, symbol, color);
    }

    /// O que há no lugar do clique.
    fn spot(&self, l: LPARAM) -> Spot {
        let star = self.star.get().map(|_| self.star_button());
        spot(&self.field(), &self.past_button(), star.as_ref(), l)
    }

    /// O controle do texto é mais baixo que o campo desenhado. Quem clica na borda dele também quer escrever.
    fn click_text(&self, w: WPARAM, l: LPARAM) {
        let mut at = [unpacked(l)];
        let area = client_area(self.edit);
        // SAFETY: as janelas são nossas, e o ponto vive durante a chamada.
        unsafe { MapWindowPoints(self.window, self.edit, at.as_mut_ptr(), 1) };
        let at = POINT {
            x: at[0].x.clamp(0, (area.right - 1).max(0)),
            y: at[0].y.clamp(0, (area.bottom - 1).max(0)),
        };
        send(self.edit, WM_LBUTTONDOWN, w, packed(at));
    }

    fn paint(&self) {
        let p = self.palette.get();
        let area = client_area(self.window);
        let mut job = PAINTSTRUCT::default();
        // SAFETY: a folha vale entre as duas chamadas.
        unsafe {
            let dc = BeginPaint(self.window, &mut job);
            self.draw_pane(dc);
            if let Some(pane) = self.pane_area() {
                ExcludeClipRect(dc, pane.left, pane.top, pane.right, pane.bottom);
            }
            paint::fill(dc, &area, p.back);
            let has_focus = GetFocus() == self.edit;
            self.brush().field(dc, &self.field(), has_focus, false);
            self.with_font(dc, 2, || {
                paint::symbol(dc, &self.lens(), SEARCH, p.muted);
                if let Some(is_on) = self.star.get() {
                    let (star, color) = if is_on {
                        (STAR_FULL, p.accent)
                    } else {
                        (STAR, p.muted)
                    };
                    self.draw_field_button(dc, &self.star_face(), star, Spot::Star, color);
                }
            });
            self.with_font(dc, 3, || {
                self.draw_field_button(dc, &self.past_face(), DOWN, Spot::Past, p.muted);
            });
            if self.has_foot() {
                let top = area.bottom - self.foot_height();
                let line = RECT {
                    top,
                    bottom: top + 1,
                    ..area
                };
                paint::fill(dc, &line, p.line);
            }
            if let Some(tree) = self.tree_area() {
                let edge = RECT {
                    left: tree.right - 1,
                    ..tree
                };
                paint::fill(dc, &edge, p.line);
            }
            EndPaint(self.window, &job);
        }
    }

    /// A área abaixo da última linha. O tema do Windows risca as colunas até o fim dela.
    fn draw_rest(&self, dc: HDC) {
        let total = self.view.borrow().total;
        let mut rest = client_area(self.list);
        if total == 0 {
            rest.top = self.empty_top();
        } else {
            let mut last = RECT {
                left: LVIR_BOUNDS as i32,
                ..Default::default()
            };
            let at = total as usize - 1;
            send(self.list, LVM_GETITEMRECT, at, (&raw mut last) as isize);
            rest.top = last.bottom;
        }
        if rest.top < rest.bottom {
            paint::fill(dc, &rest, self.palette.get().back);
        }
        if total == 0 {
            self.draw_empty(dc);
        }
    }

    /// O focinho e o motivo de a lista estar vazia.
    fn draw_empty(&self, dc: HDC) {
        let why = self.explanation();
        if why.is_empty() {
            return;
        }
        let area = client_area(self.list);
        let side = self.scale(EMPTY);
        let units = to_utf16(why.as_bytes());
        let ink = Ink {
            text: self.palette.get().muted,
            ..Default::default()
        };
        self.with_font(dc, 1, || {
            let (margin, gap, tall) = (self.scale(MARGIN), self.scale(LARGE), paint::height(dc));
            // Numa janela estreita, o porquê é o que não pode ficar cortado.
            let lines = paint::lines(dc, &units, area.right - margin * 2, 4);
            let deep = tall * lines.len() as i32;
            let top = ((area.bottom - side - gap - deep) * 2 / 5).max(gap);
            for (at, units) in lines.into_iter().enumerate() {
                let top = top + side + gap + tall * at as i32;
                let line = RECT {
                    left: ((area.right - paint::width(dc, units)) / 2).max(margin),
                    top,
                    right: area.right - margin,
                    bottom: top + tall,
                };
                paint::text(dc, &line, units, &[], ink);
            }
            // SAFETY: o ícone é criado, usado e apagado aqui.
            unsafe {
                let icon = load_icon(side);
                let left = (area.right - side) / 2;
                DrawIconEx(
                    dc,
                    left,
                    top,
                    icon,
                    side,
                    side,
                    0,
                    std::ptr::null_mut(),
                    DI_NORMAL,
                );
                DestroyIcon(icon);
            }
        });
    }

    fn draw_header(&self, draw: &NMCUSTOMDRAW) -> LRESULT {
        let p = self.palette.get();
        let (dc, mut area) = (draw.hdc, draw.rc);
        match draw.dwDrawStage {
            CDDS_PREPAINT => return (CDRF_NOTIFYITEMDRAW | CDRF_NOTIFYPOSTPAINT) as LRESULT,
            CDDS_POSTPAINT => {
                // O que sobra à direita da última coluna.
                let header = draw.hdr.hwndFrom;
                let mut last = RECT::default();
                send(
                    header,
                    HDM_GETITEMRECT,
                    self.columns.borrow().len() + self.extras.borrow().len() - 1,
                    (&raw mut last) as isize,
                );
                let all = client_area(header);
                let rest = RECT {
                    left: last.right,
                    ..all
                };
                paint::fill(dc, &rest, p.back);
                let line = RECT {
                    top: all.bottom - 1,
                    ..all
                };
                paint::fill(dc, &line, p.line);
                return 0;
            }
            CDDS_ITEMPREPAINT => {}
            _ => return CDRF_DODEFAULT as LRESULT,
        }
        let column = self.columns.borrow().get(draw.dwItemSpec).copied();
        let (current, descending) = self.order.get();
        let (title, sorted) = match column {
            Some(column) => {
                let is_current = column.shows(current) && self.extra_order.borrow().is_none();
                (column.title(), is_current.then_some(descending))
            }
            None => match self.extra_title(draw.dwItemSpec - self.columns.borrow().len()) {
                Some(extra) => extra,
                None => return CDRF_DODEFAULT as LRESULT,
            },
        };
        paint::fill(dc, &area, p.back);
        let edge = RECT {
            left: area.right - 1,
            top: area.top + self.scale(SMALL),
            right: area.right,
            bottom: area.bottom - self.scale(SMALL),
        };
        paint::fill(dc, &edge, p.line);
        let is_hot = draw.uItemState & (CDIS_HOT | CDIS_SELECTED) != 0;
        let ink = Ink {
            text: if is_hot || sorted.is_some() {
                p.text
            } else {
                p.muted
            },
            ..Default::default()
        };
        let units = to_utf16(title.as_bytes());
        area.left += self.scale(match column {
            Some(Column::Name) => MARGIN,
            _ => SMALL,
        });
        area.right -= self.scale(SMALL);
        self.with_font(dc, LISTED, || {
            let wide = paint::width(dc, &units);
            let (side, gap) = (self.scale(SYMBOL_SMALL), self.scale(TIGHT));
            if column == Some(Column::Size) {
                area.left = area.left.max(area.right - wide);
            }
            // A seta fica do lado de fora da ponta em que o texto se apoia.
            let left = if column == Some(Column::Size) {
                area.left - gap - side
            } else {
                area.left + wide + gap
            };
            if let Some(descending) = sorted
                && left + side <= area.right
            {
                let place = RECT {
                    left,
                    right: left + side,
                    ..area
                };
                let arrow = if descending { DOWN } else { UP };
                self.with_font(dc, 3, || paint::symbol(dc, &place, arrow, p.muted));
            }
            paint::text(dc, &area, &units, &[], ink);
        });
        CDRF_SKIPDEFAULT as LRESULT
    }

    fn draw_row(&self, draw: &NMCUSTOMDRAW) -> LRESULT {
        match draw.dwDrawStage {
            CDDS_PREPAINT => return (CDRF_NOTIFYITEMDRAW | CDRF_NOTIFYPOSTPAINT) as LRESULT,
            CDDS_POSTPAINT => {
                self.draw_rest(draw.hdc);
                return 0;
            }
            CDDS_ITEMPREPAINT => {}
            _ => return CDRF_DODEFAULT as LRESULT,
        }
        let (dc, at) = (draw.hdc, draw.dwItemSpec);
        let mut area = RECT {
            left: LVIR_BOUNDS as i32,
            ..Default::default()
        };
        send(self.list, LVM_GETITEMRECT, at, (&raw mut area) as isize);
        let p = self.palette.get();
        // O estado que vem no aviso diz que toda linha está escolhida quando a lista perde o foco.
        let mask = LVIS_SELECTED | LVIS_FOCUSED;
        let state = send(self.list, LVM_GETITEMSTATE, at, mask as isize) as u32;
        let is_chosen = state & LVIS_SELECTED != 0;
        let is_hot = draw.uItemState & CDIS_HOT != 0;
        let back = if is_chosen {
            p.chosen
        } else if is_hot {
            p.hover
        } else if at % 2 == 1 && self.tastes.get().has(Taste::Stripes) {
            p.stripe
        } else {
            p.back
        };
        let (front, muted) = if is_chosen {
            (p.on_chosen, p.muted_on_chosen)
        } else {
            (p.text, p.muted)
        };
        let row = RECT {
            left: 0,
            right: client_area(self.list).right,
            ..area
        };
        paint::fill(dc, &row, p.back);
        let body = RECT {
            left: self.scale(TIGHT),
            right: row.right - self.scale(TIGHT),
            bottom: row.bottom - 1,
            ..row
        };
        // Com um item só, a cor da linha já diz onde o teclado está. Com vários, ou com Ctrl e setas, não.
        // SAFETY: a chamada só consulta.
        let has_focus = state & LVIS_FOCUSED != 0
            && unsafe { GetFocus() } == self.list
            && self.selection.borrow().items.only() != Some(at as u32);
        self.brush().body(dc, &body, back, has_focus, is_hot);
        if is_chosen {
            self.brush().bar(dc, &body);
        }
        if self.view.borrow().row(at as u32).is_none() {
            self.need(at as i32, at as i32);
        }
        let view = self.view.borrow();
        let Some(item) = view.row(at as u32) else {
            self.has_blank.set(true);
            return CDRF_SKIPDEFAULT as LRESULT;
        };
        let ink = |text| Ink {
            text,
            back,
            mark: p.mark,
            on_mark: p.on_mark,
        };
        let [in_folder, in_name] = self.query.borrow().marks(&item.folder, &item.name);
        self.with_font(dc, LISTED, || {
            let mut left = area.left;
            for (place, column) in self.columns.borrow().iter().enumerate() {
                let wide = self.width_at(place);
                let mut cell = RECT {
                    left: left + self.scale(SMALL),
                    right: left + wide - self.scale(SMALL),
                    ..area
                };
                left += wide;
                match column {
                    Column::Name => {
                        cell.left = area.left + self.scale(MARGIN);
                        self.draw_icon(dc, &mut cell, item);
                        paint::text(
                            dc,
                            &cell,
                            &to_utf16(&item.name),
                            &in_units(&item.name, &in_name),
                            ink(front),
                        );
                    }
                    Column::Folder => paint::text(
                        dc,
                        &cell,
                        &to_utf16(&item.folder),
                        &in_units(&item.folder, &in_folder),
                        ink(muted),
                    ),
                    _ => {
                        let units = to_utf16(column.text(item).as_bytes());
                        if *column == Column::Size {
                            cell.left = cell.left.max(cell.right - paint::width(dc, &units));
                        }
                        paint::text(dc, &cell, &units, &[], ink(muted));
                    }
                }
            }
            self.draw_extras(dc, &area, left, item, ink(muted));
        });
        CDRF_SKIPDEFAULT as LRESULT
    }

    /// Desenha o ícone e empurra o começo do texto para depois dele.
    fn draw_icon(&self, dc: HDC, cell: &mut RECT, row: &Row) {
        let images = self.images.get();
        let (mut wide, mut tall) = (0, 0);
        let icon = self.icon(row);
        // SAFETY: a lista de ícones é do sistema e vale enquanto o programa existir.
        unsafe {
            ImageList_GetIconSize(images, &mut wide, &mut tall);
            if cell.left + wide <= cell.right {
                let top = cell.top + (cell.bottom - cell.top - tall) / 2;
                ImageList_Draw(images, icon, dc, cell.left, top, ILD_TRANSPARENT);
            }
        }
        cell.left += wide + self.scale(SMALL);
    }

    /// Distância do começo da linha até o texto do nome.
    fn name_start(&self) -> i32 {
        let (mut wide, mut tall) = (0, 0);
        // SAFETY: a lista de ícones é do sistema e as medidas só são preenchidas.
        unsafe { ImageList_GetIconSize(self.images.get(), &mut wide, &mut tall) };
        self.scale(MARGIN) + wide + self.scale(SMALL)
    }

    /// Usa a letra que a pessoa escolheu no Windows, um pouco maior no campo de busca.
    fn set_fonts(&self) {
        let dpi = self.dpi.get();
        let (small, big) = (
            letter(dpi, LIST_TEXT, false),
            letter(dpi, FIELD_TEXT, false),
        );
        let (large, tiny) = (self.scale(SYMBOL), self.scale(SYMBOL_SMALL));
        let (up, down) = LIST_TEXT;
        let size = self.tastes.get().text as i32;
        let listed = letter(dpi, (up * size, down * NORMAL as i32), false);
        let new = [small, big, symbols(large), symbols(tiny), listed];
        let old = self.fonts.replace(new);
        send(self.list, WM_SETFONT, listed as usize, 1);
        for window in [self.foot]
            .iter()
            .chain(&self.filters)
            .chain(&self.strip_stop())
        {
            send(*window, WM_SETFONT, small as usize, 1);
        }
        send(self.edit, WM_SETFONT, big as usize, 1);
        self.set_pane_font();
        field::flatten(self.edit);
        self.dress_field();
        for font in old.into_iter().filter(|f| !f.is_null()) {
            // SAFETY: a letra é nossa e já foi trocada em todos os controles.
            unsafe { DeleteObject(font) };
        }
    }

    /// Onde a lista começa, abaixo do campo e dos filtros.
    fn list_top(&self) -> i32 {
        let under = if self.has_filters.get() {
            UNDER_FILTERS
        } else {
            UNDER_FIELD
        };
        self.strip_height() + self.scale(under)
    }

    fn arrange(&self) {
        let (area, field) = (client_area(self.window), self.field());
        let (margin, foot) = (self.scale(MARGIN), self.scale(ROW));
        let mut tall = 0;
        self.with_dc(self.edit, |dc| {
            self.with_font(dc, 1, || tall = paint::height(dc));
        });
        self.place_strip();
        self.place_filters(self.strip_height() + self.scale(UNDER_FIELD));
        let top = self.list_top();
        let [tree, pane] = self.flanks();
        let list = (area.bottom - self.foot_height() - top).max(0);
        let left = self.lens().right + self.scale(SMALL);
        // SAFETY: as janelas são nossas.
        unsafe {
            MoveWindow(
                self.edit,
                left,
                field.top + (field.bottom - field.top - tall) / 2,
                (self.star_button().left - self.scale(TIGHT) - left).max(0),
                tall,
                1,
            );
            MoveWindow(self.list, tree, top, area.right - tree - pane, list, 1);
            let wide = area.right - margin * 2;
            MoveWindow(self.foot, margin, area.bottom - foot, wide, foot, 1);
            let how = if self.has_foot() { SW_SHOWNA } else { SW_HIDE };
            ShowWindow(self.foot, how);
            InvalidateRect(self.window, std::ptr::null(), 0);
        }
        self.place_tree();
        self.place_text();
        self.fit_columns();
        self.lay_out();
        self.follow_pane();
    }

    fn repaint_field(&self) {
        // SAFETY: a janela é nossa e o retângulo vive durante a chamada.
        unsafe { InvalidateRect(self.window, &self.field(), 0) };
    }

    /// Cores dos controles que o próprio Windows desenha: o texto da busca e o rodapé.
    fn color_control(&self, dc: HDC, control: HWND) -> LRESULT {
        let p = self.palette.get();
        let is_pane = control == self.pane.text_window();
        let (front, back) = if control == self.foot {
            (p.muted, p.back)
        } else if is_pane {
            (p.text, p.back)
        } else {
            (p.text, p.field)
        };
        if control == self.edit {
            self.typing.covered();
        }
        // SAFETY: a folha é a do controle que está perguntando, e o pincel é do sistema.
        unsafe {
            SetTextColor(dc, front);
            SetBkColor(dc, back);
            SetDCBrushColor(dc, back);
            GetStockObject(DC_BRUSH) as LRESULT
        }
    }

    fn handle(&'static self, message: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        match message {
            ARRIVED => self.arrived(),
            SETTLE => self.settle(),
            SIFTED => self.sifted(),
            FACTS => self.facts_arrived(),
            extras::COUNTED => self.refresh_runs(),
            PREVIEWED => self.previewed(),
            PICTURED => self.pictured(),
            LINKED if w > 0 => self.say(linked(text(), Local::current(), w)),
            EXPORTING => return Some(self.exporting(w, l as usize) as LRESULT),
            EXPORTED if l != 0 => {
                self.export_state.set(None);
                self.say(exported(text(), Local::current(), w));
                self.rounds.start(true);
            }
            EXPORTED => {
                self.export_state.set(None);
                self.stop_saying();
                self.note();
            }
            WM_TIMER if w == QUIET => {
                self.stop_saying();
                self.note();
            }
            WM_TIMER if w == LATE => self.pane_is_late(),
            WM_TIMER if w == FRESH => self.sift_again(),
            WM_TIMER if w == PAUSE => self.show_hints(),
            WM_TIMER if w == AGAIN => self.rounds.start(false),
            CHANGED => self.rounds.start(true),
            RELOAD => self.reload(),
            GROWN => self.grown(),
            FOLDED => self.folded(),
            actions::RENAMED => self.renamed_many(w),
            actions::DATED => self.dated(w),
            CALLED => {
                if self.come_forward() {
                    self.focus_search();
                }
            }
            // Um menu, outra janela na frente ou esta mudando de lugar: a lista é de quem está digitando, e não acompanha.
            WM_MOVE | WM_ENTERMENULOOP | WM_ACTIVATE => {
                self.close_hints();
                return None;
            }
            WM_SIZE => {
                self.close_hints();
                let is_hidden = w as u32 == SIZE_MINIMIZED;
                if !is_hidden {
                    self.arrange();
                } else if self.tastes.get().has(Taste::Clear) {
                    self.clear_search();
                }
                self.go_quiet(is_hidden);
            }
            WM_SETFOCUS => {
                // SAFETY: a janela é nossa.
                unsafe { SetFocus(self.edit) };
            }
            WM_COPYDATA => {
                // SAFETY: esta é a mensagem de onde ele tira o pedido.
                if let Some(start) = unsafe { Start::received(l) } {
                    self.asked_from_outside(start);
                    return Some(1);
                }
                return Some(self.folder_sent(w, l) as LRESULT);
            }
            WM_COMMAND if l == 0 => self.picked((w & 0xFFFF) as u32),
            WM_COMMAND if self.is_plus(l as HWND) => {
                if (w >> 16) as u32 != BN_CLICKED {
                    return None;
                }
                self.tab(Tabbing::New);
            }
            WM_COMMAND if self.is_filter(l as HWND) => {
                if (w >> 16) as u32 != BN_CLICKED {
                    return None;
                }
                self.filter_clicked(w & 0xFFFF);
            }
            WM_INITMENUPOPUP => {
                self.menu_opening(w as HMENU);
                self.shell_message(message, w, l);
            }
            WM_DRAWITEM | WM_MEASUREITEM => {
                // SAFETY: em cada um destes avisos `l` aponta para a estrutura que o método espera.
                let is_ours = unsafe {
                    if message == WM_DRAWITEM {
                        self.sheet().draw(&*(l as *const DRAWITEMSTRUCT))
                    } else {
                        let item = &mut *(l as *mut MEASUREITEMSTRUCT);
                        self.sheet().measure(self.opening.get(), item)
                    }
                };
                if !is_ours {
                    self.shell_message(message, w, l)?;
                }
                return Some(1);
            }
            WM_MENUCHAR => return self.shell_message(message, w, l),
            // SAFETY: neste aviso `l` aponta para a estrutura que o método espera.
            bar::DRAW_BAR => return unsafe { self.draw_bar(l) },
            // SAFETY: como no aviso acima.
            bar::DRAW_TITLE => return unsafe { self.draw_title(l) },
            // O X e a barra de tarefas passam por aqui. O Sair, que é também o Alt+F4, e quem precisa que o programa termine mandam direto um WM_CLOSE.
            WM_SYSCOMMAND if w as u32 & 0xFFF0 == SC_CLOSE && self.tuck_away() => {}
            WM_SYSCOMMAND if w as u32 & 0xFFF0 == SC_KEYMENU && self.menu_by_alt(w, l) => {}
            WM_DISPLAYCHANGE if self.is_full() => self.cover_screen(),
            WM_ENDSESSION if w != 0 => self.save(),
            WM_COMMAND if l == self.edit as isize => match (w >> 16) as u32 {
                EN_CHANGE if self.tabs.is_moving() => {}
                EN_CHANGE => {
                    self.search();
                    self.text_typed();
                }
                EN_SETFOCUS => self.repaint_field(),
                EN_KILLFOCUS => {
                    self.close_hints();
                    self.repaint_field();
                }
                _ => return None,
            },
            WM_LBUTTONDOWN if self.is_on_grip(l) => self.start_pull(l),
            WM_MOUSEMOVE if self.pane.is_pulling() => self.pull(l),
            WM_LBUTTONUP if self.pane.is_pulling() => self.end_pull(),
            WM_LBUTTONDOWN if self.is_on_tree_grip(l) => self.start_tree_pull(l),
            WM_MOUSEMOVE if self.tree.is_pulling() => self.pull_tree(l),
            WM_LBUTTONUP if self.tree.is_pulling() => self.end_pull(),
            WM_CAPTURECHANGED => {
                self.pulled();
                self.tree_pulled();
            }
            // Um disco chegou ou saiu.
            WM_DEVICECHANGE => {
                self.reread_roots();
                return None;
            }
            WM_MOUSEWHEEL if self.turn_page(w, l) => {}
            WM_LBUTTONDOWN => match self.spot(l) {
                Spot::Past => self.past_menu(false),
                Spot::Star => self.toggle_favorite(),
                Spot::Text => self.click_text(w, l),
                Spot::Outside => return None,
            },
            WM_MOUSEMOVE => {
                self.feel(self.spot(l));
                return None;
            }
            WM_MOUSELEAVE => self.feel(Spot::Outside),
            // As outras janelas perguntam a esta antes de escolher o seu cursor, e o delas já está certo.
            WM_SETCURSOR if w as HWND == self.window && l as u32 & 0xFFFF == HTCLIENT => {
                let mut at = POINT::default();
                // SAFETY: a estrutura só é preenchida, e o cursor é do sistema.
                unsafe {
                    GetCursorPos(&mut at);
                    ScreenToClient(self.window, &mut at);
                    let cursor = if self.is_on_grip(packed(at)) || self.is_on_tree_grip(packed(at))
                    {
                        IDC_SIZEWE
                    } else if self.spot(packed(at)) == Spot::Text {
                        IDC_IBEAM
                    } else {
                        return None;
                    };
                    SetCursor(LoadCursorW(std::ptr::null_mut(), cursor));
                }
                return Some(1);
            }
            WM_ERASEBKGND => return Some(1),
            WM_PAINT => self.paint(),
            WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC => {
                return Some(self.color_control(w as HDC, l as HWND));
            }
            WM_GETMINMAXINFO => {
                // SAFETY: nesta mensagem `l` aponta para a estrutura que o Windows vai ler.
                let info = unsafe { &mut *(l as *mut MINMAXINFO) };
                info.ptMinTrackSize = POINT {
                    x: self.scale(LEAST_SIZE.0),
                    y: self.scale(LEAST_SIZE.1),
                };
            }
            WM_SETTINGCHANGE | WM_SYSCOLORCHANGE | WM_THEMECHANGED => {
                if self.palette.get() != Palette::current() {
                    theme::follow_in_menus();
                    self.dress();
                    self.set_bar();
                }
                return None;
            }
            WM_DPICHANGED => {
                self.keep_widths();
                self.dpi.set((w & 0xFFFF) as u32);
                self.put_widths();
                self.scale_extras();
                self.fit_dpi();
                self.set_bar();
                if self.is_full() {
                    self.cover_screen();
                    self.arrange();
                    return Some(0);
                }
                // SAFETY: nesta mensagem `l` aponta para o retângulo sugerido pelo Windows.
                unsafe {
                    let to = *(l as *const RECT);
                    SetWindowPos(
                        self.window,
                        std::ptr::null_mut(),
                        to.left,
                        to.top,
                        to.right - to.left,
                        to.bottom - to.top,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
                self.arrange();
            }
            // SAFETY: nesta mensagem `l` aponta para um aviso válido durante a chamada.
            WM_NOTIFY => return unsafe { self.notice(l) },
            _ => return None,
        }
        Some(0)
    }

    /// # Safety
    /// `l` precisa ser o endereço que veio em um WM_NOTIFY.
    unsafe fn notice(&'static self, l: LPARAM) -> Option<LRESULT> {
        // SAFETY: todo aviso começa por um NMHDR, e o código dele diz qual é a estrutura inteira.
        unsafe {
            let header = &*(l as *const NMHDR);
            if self.is_filter(header.hwndFrom) && header.code == NM_CUSTOMDRAW {
                return Some(self.draw_filter(&*(l as *const NMCUSTOMDRAW)));
            }
            if self.tree.window() == Some(header.hwndFrom) {
                return self.tree_notice(l);
            }
            if header.hwndFrom != self.list {
                return self.strip_notice(l);
            }
            match header.code {
                NM_CUSTOMDRAW => {
                    let draw = &*(l as *const NMCUSTOMDRAW);
                    return Some(if self.look.get().is_grid() {
                        self.draw_cell(draw)
                    } else {
                        self.draw_row(draw)
                    });
                }
                LVN_GETINFOTIPW => self.fill_tip(&mut *(l as *mut NMLVGETINFOTIPW)),
                LVN_GETDISPINFOW => self.fill(&mut (*(l as *mut NMLVDISPINFOW)).item),
                LVN_ODCACHEHINT => {
                    let hint = &*(l as *const NMLVCACHEHINT);
                    self.need(hint.iFrom, hint.iTo);
                }
                LVN_ITEMCHANGED | LVN_ODSTATECHANGED => self.choice_changed(l),
                LVN_COLUMNCLICK => {
                    let at = (*(l as *const NMLISTVIEW)).iSubItem as usize;
                    let column = self.columns.borrow().get(at).copied();
                    if let Some(column) = column {
                        self.sort_by(next_order(self.order.get(), column.order()));
                    } else {
                        self.sort_by_extra(at - self.columns.borrow().len());
                    }
                }
                LVN_BEGINLABELEDITW => {
                    let at = (*(l as *const NMLVDISPINFOW)).item.iItem;
                    return Some(self.rename_opening(at) as LRESULT);
                }
                LVN_ENDLABELEDITW => {
                    self.rename_closing((*(l as *const NMLVDISPINFOW)).item.pszText);
                }
                NM_CLICK => self.list_clicked(&*(l as *const NMITEMACTIVATE), false),
                NM_DBLCLK => self.list_clicked(&*(l as *const NMITEMACTIVATE), true),
                NM_RCLICK => {
                    if (*(l as *const NMITEMACTIVATE)).iItem >= 0 {
                        self.item_menu(None);
                    } else {
                        self.background_menu();
                    }
                }
                _ => return None,
            }
        }
        Some(0)
    }

    /// Por que a lista está vazia.
    fn explanation(&self) -> String {
        let kind = self.kind.get();
        let query = self.query.borrow();
        let parts = self.parts.borrow();
        match self.view.borrow().status {
            Status::Starting => String::new(),
            Status::Offline => text().offline.to_owned(),
            Status::Busy if self.shelf.is_some() => text().list_busy.to_owned(),
            Status::Busy => text().busy.to_owned(),
            Status::Ready if self.is_idle() => text().idle.to_owned(),
            Status::Ready if let Some(term) = query.unclear() => self.not_understood(term),
            Status::Ready if let Some(term) = &parts.unclear => {
                if parts.is_mixed {
                    text().mixed.replace('*', term)
                } else {
                    self.not_understood(term)
                }
            }
            Status::Ready if let Some(line) = self.reading() => line,
            Status::Ready if let Some(line) = self.left_unread() => {
                format!("{}{line}.", text().nothing_read)
            }
            Status::Ready if kind.is_some() => {
                let filter = text().filters[menu::filter_place(kind)];
                text().nothing_in.replace('*', &plain(filter))
            }
            Status::Ready => {
                empty_line(text(), self.shelf.is_some(), &self.asked.borrow()).to_owned()
            }
        }
    }

    fn search(&self) {
        self.stop_saying();
        // SAFETY: o buffer tem o tamanho informado, contando o zero do fim.
        let text = unsafe {
            let mut units = vec![0; GetWindowTextLengthW(self.edit) as usize + 1];
            let len = GetWindowTextW(self.edit, units.as_mut_ptr(), units.len() as i32);
            String::from_utf16_lossy(&units[..len as usize])
        };
        let old = self.asked.replace(text.clone());
        if old != text {
            // O resultado que está na tela ainda é o do texto anterior.
            let now = Instant::now();
            let left = self
                .trail
                .borrow_mut()
                .typed(&text, self.has_results(), now);
            self.remember(left);
        }
        if old.is_empty() != text.is_empty() {
            // O campo só redesenha as letras que mudaram, e a dica precisa sumir ou voltar inteira.
            // SAFETY: a janela é nossa, e o retângulo nulo quer dizer ela toda.
            unsafe { InvalidateRect(self.edit, std::ptr::null(), 1) };
        }
        self.check_star();
        // SAFETY: a janela é nossa e o texto termina em zero.
        unsafe { SetWindowTextW(self.window, self.caption(&text).as_ptr()) };
        self.name_tab();
        self.stop_sifting();
        let manners = self.manners.get();
        let parts = divide(&text, manners, &Calendar::now(Local::current().habits));
        let extra_order = self.extra_order.borrow().clone();
        // Os que têm o mesmo valor ficam na ordem em que o serviço os entrega.
        let (order, descending) = match extra_order {
            Some(_) => (Order::Name, false),
            None => self.order.get(),
        };
        let is_blank = text.trim().is_empty() && self.kind.get().is_none();
        let search = Search {
            text: parts.rest.clone(),
            kind: self.kind.get(),
            order,
            descending,
            manners,
            habits: Local::current().habits,
            without: self.without.borrow().clone(),
            ..Search::default()
        };
        let is_partial = parts.wants.is_some() || parts.unclear.is_some() || extra_order.is_some();
        self.parts.replace(parts);
        self.serial.set(self.client.search_part(search, is_partial));
        if is_blank && self.hides_all() {
            self.unseen.set(self.serial.get());
        }
        self.follow_tree();
    }

    /// O nome da janela na barra de tarefas. A de uma lista guardada diz também de que lista ela é.
    fn caption(&self, search: &str) -> Vec<u16> {
        let search = search.trim();
        match &self.shelf {
            None => title(search),
            Some(shelf) if search.is_empty() => title(&shelf.name),
            Some(shelf) => title(&format!("{search} - {}", shelf.name)),
        }
    }

    /// Diz onde há exemplos: na tecla da ajuda ou, para quem a tirou, no menu.
    fn not_understood(&self, term: &str) -> String {
        let key = self.keys.borrow().first(Command::Help);
        let key = key.map(|key| key.short(text().space_bar));
        let line = key.map_or(text().unclear_bare.to_owned(), |key| {
            text().unclear.replace('#', &key)
        });
        line.replace('*', term)
    }

    fn stop_sifting(&self) {
        // SAFETY: a janela é nossa, e parar um relógio que não corre só faz a chamada falhar.
        unsafe { KillTimer(self.window, FRESH) };
        self.is_due.set(false);
        self.sift.take();
    }

    /// Começa a ler os arquivos, se o serviço achou uma lista que ainda ninguém peneirou, ou marca a hora de ler o que mudou nela.
    fn sift(&self, view: &View) {
        let is_wanted = {
            let parts = self.parts.borrow();
            let is_partial = parts.wants.is_some() || self.extra_order.borrow().is_some();
            is_partial && parts.unclear.is_none() && view.serial == self.serial.get()
        };
        if !is_wanted || view.status != Status::Ready {
            return;
        }
        if let Some(total) = view.base {
            let is_known = |sift: &Sift| sift.list == view.list;
            if total > 0 && !self.sift.borrow().as_ref().is_some_and(is_known) {
                self.start_sift(view.list, Over::All(total));
            }
            return;
        }
        let (stage, cost) = {
            let sift = self.sift.borrow();
            let sift = sift.as_ref();
            (sift.map(Sift::stage), sift.map(Sift::cost))
        };
        // Com o relógio já correndo ele não pode recomeçar, senão um disco que não para de mudar nunca seria lido.
        if view.has_news && stage != Some(Stage::Going) && !self.is_due.replace(true) {
            let cost = cost.unwrap_or_default().as_millis() as u32;
            let wait = cost.saturating_mul(FRESH_COST).max(FRESH_AFTER);
            // SAFETY: a janela é nossa.
            unsafe { SetTimer(self.window, FRESH, wait, None) };
        }
    }

    fn start_sift(&self, list: u64, over: Over) {
        self.stop_sifting();
        let job = Job {
            text: self.asked.borrow().clone(),
            manners: self.manners.get(),
            habits: Local::current().habits,
            order: self.extra_order.borrow().clone(),
        };
        let target = self.window as isize;
        let notify = move || {
            // SAFETY: a chamada só deixa um recado, e uma janela que já fechou não o recebe.
            unsafe { PostMessageW(target as HWND, SIFTED, 0, 0) };
        };
        let sift = Sift::start(self.client.helper(), list, over, job, notify);
        self.sift.replace(Some(sift));
    }

    fn sift_again(&self) {
        // SAFETY: a janela é nossa.
        unsafe { KillTimer(self.window, FRESH) };
        self.is_due.set(false);
        let view = self.client.view();
        if view.has_news && view.serial == self.serial.get() {
            self.start_sift(view.list, Over::News);
        }
    }

    /// Se a leitura que faz esta lista ainda não terminou. A que só confere o que mudou não conta, porque a lista de antes continua na tela.
    fn is_growing(&self) -> bool {
        let is_first = |sift: &Sift| sift.stage() == Stage::Going && !sift.is_again;
        self.sift.borrow().as_ref().is_some_and(is_first)
    }

    fn sifted(&self) {
        self.restore_tab();
        self.note();
        if self.view.borrow().total == 0 {
            repaint(self.list);
        }
    }

    /// O que o rodapé diz enquanto os arquivos são lidos.
    fn reading(&self) -> Option<String> {
        let sift = self.sift.borrow();
        let sift = sift.as_ref()?;
        reading(
            text(),
            Local::current(),
            sift.stage(),
            sift.is_again,
            sift.progress(),
        )
    }

    /// O que ele diz sobre os que não deu para ler.
    fn left_unread(&self) -> Option<String> {
        let sift = self.sift.borrow();
        unread(text(), Local::current(), sift.as_ref()?.progress())
    }

    fn arrived(&self) {
        if self.renaming.borrow().is_some() {
            return;
        }
        self.settle();
        let view = self.seen(self.client.view());
        let is_new = self.view.borrow().serial != view.serial;
        if !is_new && self.is_early(&view) {
            return;
        }
        self.sift(&view);
        let old = self.view.replace(view.clone());
        if is_new && view.serial == self.serial.get() {
            let calendar = Calendar::now(Local::current().habits);
            let rest = &self.parts.borrow().rest;
            let query = Query::read_as(rest, self.manners.get(), &calendar);
            self.query.replace(query);
        }
        if is_new || old.total != view.total || old.status != view.status {
            let keep = if is_new {
                0
            } else {
                LVSICF_NOSCROLL | LVSICF_NOINVALIDATEALL
            };
            // Diminuir a lista solta o que estava escolhido no fim dela, e isso não é a pessoa mudando de ideia.
            self.applying.set(true);
            send(
                self.list,
                LVM_SETITEMCOUNT,
                view.total as usize,
                keep as isize,
            );
            self.applying.set(false);
        }
        if is_new {
            self.forget_choice();
            if view.total > 0 {
                send(self.list, LVM_ENSUREVISIBLE, 0, 0);
            }
        } else if old.list != view.list {
            self.follow_choice(&view);
        }
        self.restore_tab();
        // Cada clique também traz uma resposta, e ela não muda nenhuma linha.
        let is_same = !is_new && old.list == view.list && old.rows == view.rows;
        if self.has_blank.replace(false) || !is_same || old.status != view.status {
            repaint(self.list);
        }
        self.note();
        self.follow_pane();
    }

    /// Liga ou desliga o relógio das pastas de rede. Com a janela minimizada ninguém vai ver o que mudou nelas.
    fn watch_network(&self, is_hidden: bool) {
        let is_on = !is_hidden && self.rounds.has_folders();
        if self.is_watching.replace(is_on) == is_on {
            return;
        }
        // SAFETY: a janela é nossa.
        unsafe {
            if is_on {
                SetTimer(self.window, AGAIN, ROUND_AFTER, None);
            } else {
                KillTimer(self.window, AGAIN);
            }
        }
        if is_on {
            self.rounds.start(false);
        }
    }

    /// Põe um aviso no rodapé por alguns segundos, ou até a pessoa buscar ou escolher outra coisa.
    fn say(&self, line: String) {
        self.hold(line);
        // SAFETY: a janela é nossa. Com um aviso ainda na tela, a contagem recomeça.
        unsafe { SetTimer(self.window, QUIET, SAID_FOR, None) };
    }

    /// O mesmo, sem prazo: quem começou uma coisa demorada avisa quando ela acabar.
    fn hold(&self, line: String) {
        self.stop_saying();
        self.write_foot(line);
        self.is_saying.set(true);
        self.follow_saying();
    }

    fn stop_saying(&self) {
        if self.is_saying.replace(false) {
            // SAFETY: a janela é nossa.
            unsafe { KillTimer(self.window, QUIET) };
            self.follow_saying();
        }
    }

    /// Acerta o rodapé.
    fn note(&self) {
        let view = self.view.borrow();
        // Os atalhos novos mudam o disco, e a lista que vem com eles apagaria o aviso na mesma hora.
        if self.is_saying.get() && view.status == Status::Ready {
            return;
        }
        let many = self.selection.borrow().items.len();
        let now = match view.status {
            // O espaço dos escolhidos vem do serviço, logo depois do clique.
            Status::Ready if many > 1 && view.revision != self.revision.get() => return,
            Status::Ready if many > 1 => {
                summary_of_chosen(Local::current(), many, view.total, view.chosen_space)
            }
            Status::Ready if self.is_idle() => self.explanation(),
            Status::Ready => {
                let out = self.without.borrow().len();
                let line = summary(Local::current(), view.total, view.space, out);
                let mut line = with_manners(text(), line, self.manners.get());
                if let Some(now) = self.reading() {
                    line = format!("{now} · {line}");
                } else {
                    line += &self.left_unread().unwrap_or_default();
                }
                if let Some(shelf) = &self.shelf {
                    line = format!("{} · {line}", shelf.about);
                }
                line
            }
            _ => self.explanation(),
        };
        self.write_foot(now);
    }

    fn write_foot(&self, line: String) {
        if *self.noted.borrow() != line {
            // SAFETY: a janela é nossa e o texto termina em zero.
            unsafe { SetWindowTextW(self.foot, wide(&line).as_ptr()) };
            self.noted.replace(line);
        }
    }

    fn need(&self, from: i32, to: i32) {
        let (from, to) = (from.max(0) as u32, to.max(0) as u32 + 1);
        let view = self.seen(self.client.rows(from..to, PATIENCE));
        // Outra lista tem outro tamanho e outras posições, e isso é assunto do aviso que já está a caminho.
        if view.serial == self.view.borrow().serial && view.list == self.view.borrow().list {
            self.view.replace(view);
        }
    }

    /// O texto de uma célula, para quem não olha o desenho: leitores de tela e a dica de nome cortado.
    fn fill(&self, item: &mut LVITEMW) {
        let at = item.iItem.max(0) as u32;
        if self.look.get().is_grid() && !self.is_telling.get() {
            if item.mask & LVIF_TEXT != 0 && item.cchTextMax > 0 && !item.pszText.is_null() {
                // SAFETY: o controle informa o endereço do buffer dele, que tem ao menos um lugar.
                unsafe { *item.pszText = 0 };
            }
            return;
        }
        if self.view.borrow().row(at).is_none() {
            self.need(item.iItem, item.iItem);
        }
        let view = self.view.borrow();
        let row = view.row(at);
        if item.mask & LVIF_TEXT != 0 && item.cchTextMax > 0 && !item.pszText.is_null() {
            // SAFETY: o controle informa o endereço e o tamanho do buffer dele.
            let out =
                unsafe { std::slice::from_raw_parts_mut(item.pszText, item.cchTextMax as usize) };
            let columns = self.columns.borrow();
            let at = item.iSubItem as usize;
            let units = match (row, columns.get(at)) {
                (Some(row), Some(Column::Name)) => to_utf16(&row.name),
                (Some(row), Some(Column::Folder)) => to_utf16(&row.folder),
                (Some(row), Some(column)) => to_utf16(column.text(row).as_bytes()),
                (Some(row), None) => {
                    let text = self.extra_text(row, at - columns.len());
                    to_utf16(text.unwrap_or_default().as_bytes())
                }
                _ => Vec::new(),
            };
            copy_units(&units, out);
        }
    }

    /// Ícone pelo tipo, sem abrir o arquivo: olhar um por um acordaria discos e baixaria coisas da nuvem.
    fn icon(&self, row: &Row) -> i32 {
        let dot = row.name.iter().rposition(|b| *b == b'.');
        let key = match (row.is_dir, dot) {
            (true, _) => b"\\".to_vec(),
            (false, Some(dot)) => row.name[dot..].to_ascii_lowercase(),
            (false, None) => Vec::new(),
        };
        if let Some(icon) = self.icons.borrow().get(&key) {
            return *icon;
        }
        let mut example = to_utf16(b"x");
        let attributes = if row.is_dir {
            FILE_ATTRIBUTE_DIRECTORY
        } else {
            example.extend(to_utf16(&key));
            FILE_ATTRIBUTE_NORMAL
        };
        example.push(0);
        let mut info = SHFILEINFOW::default();
        // SAFETY: o exemplo termina em zero e a estrutura tem o tamanho informado.
        unsafe {
            SHGetFileInfoW(
                example.as_ptr(),
                attributes,
                &mut info,
                size_of::<SHFILEINFOW>() as u32,
                SHGFI_SYSICONINDEX | SHGFI_SMALLICON | SHGFI_USEFILEATTRIBUTES,
            );
        }
        let mut icons = self.icons.borrow_mut();
        // Há arquivo cuja "extensão" é um número qualquer. Sem limite, rolar a lista inteira encheria a memória com elas.
        if icons.len() >= 2000 {
            icons.clear();
        }
        icons.insert(key, info.iIcon);
        info.iIcon
    }

    fn selected(&self) -> Option<u32> {
        let at = send(
            self.list,
            LVM_GETNEXTITEM,
            usize::MAX,
            LVNI_SELECTED as isize,
        );
        u32::try_from(at).ok()
    }

    /// De onde as setas partem: o último item em que se mexeu, se ele estiver escolhido.
    fn current(&self) -> Option<u32> {
        let selection = self.selection.borrow();
        let focus = selection.focus.filter(|at| selection.items.has(*at));
        focus.or_else(|| self.selected())
    }

    /// Anda na lista sem tirar o cursor do campo de busca.
    fn walk(&self, key: VIRTUAL_KEY) {
        let total = self.view.borrow().total;
        if total == 0 {
            return;
        }
        self.settle();
        let (step, page) = if self.look.get().is_grid() {
            let cells = self.cells.get();
            (cells.columns, cells.page(client_area(self.list).bottom))
        } else {
            let page = send(self.list, LVM_GETCOUNTPERPAGE, 0, 0).max(1);
            (1, page as u32)
        };
        let to = next_place(self.current(), key, step.max(1), page, total);
        self.select(Some(to));
        send(self.list, LVM_ENSUREVISIBLE, to as usize, 0);
    }

    /// Estende a escolha a partir do campo de busca. Daí em diante quem anda é a lista, com o foco nela.
    fn stretch(&self, message: &MSG) {
        self.settle();
        if self.selection.borrow().items.is_empty() {
            return self.walk(message.wParam as VIRTUAL_KEY);
        }
        // SAFETY: a janela é nossa.
        unsafe { SetFocus(self.list) };
        send(self.list, WM_KEYDOWN, message.wParam, message.lParam);
    }

    /// Ordena por uma das colunas de sempre. Vindo de uma propriedade, a coluna começa pelo lado dela, e não pelo contrário do que tinha.
    fn sort_by(&self, order: (Order, bool)) {
        if self.extra_order.replace(None).is_none() {
            return self.set_order(order);
        }
        self.order.set(next_order((Order::Name, true), order.0));
        self.mark_order();
        self.search();
    }

    fn set_order(&self, order: (Order, bool)) {
        if self.order.replace(order) != order {
            self.mark_order();
            self.search();
        }
    }

    /// Liga ou desliga um jeito de comparar.
    fn compare(&self, manner: Manner) {
        self.manners.set(self.manners.get().toggled(manner));
        self.search();
    }

    /// Troca o que o campo diz sobre o tamanho ou a data, e deixa o cursor pronto para continuar a busca.
    fn limit(&self, what: What, term: &str) {
        let mut text = terms::replaced(&self.asked.borrow(), what, term);
        if !text.is_empty() {
            text.push(' ');
        }
        self.write(&text);
    }

    /// Acrescenta ao campo o termo que procura dentro dos arquivos, com o cursor entre as aspas dele. Se já houver um, a pessoa só volta para o campo.
    fn look_inside(&self) {
        let mut has_one = false;
        if let Some(wants) = &self.parts.borrow().wants {
            wants.wants(&mut |want| has_one |= matches!(want, Want::Content(..)));
        }
        if has_one {
            return self.focus_search();
        }
        let mut text = self.asked.borrow().trim_end().to_owned();
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(crate::window::text().inside.1);
        self.write(&text);
        let at = to_utf16(text.as_bytes()).len() - 1;
        send(self.edit, EM_SETSEL, at, at as isize);
    }

    /// Troca o que está no campo de busca e deixa o cursor no fim. Diferente de trocar o texto do controle, isto pode ser desfeito com Ctrl+Z.
    fn write(&self, search: &str) {
        self.focus_search();
        self.rewrite(search);
    }

    /// O mesmo, com o teclado continuando onde está.
    fn rewrite(&self, search: &str) {
        send(self.edit, EM_SETSEL, 0, -1);
        send(self.edit, EM_REPLACESEL, 1, wide(search).as_ptr() as isize);
    }

    /// A busca que está na janela, como ela seria guardada.
    fn favorite(&self) -> Option<Favorite> {
        let search = self.manners.get().spelled(&self.asked.borrow());
        Favorite::new(&search, self.kind.get())
    }

    /// Acerta a estrela com o que está na janela.
    fn check_star(&self) {
        let now = self.favorite().map(|this| {
            let all = favorites::load(SETTINGS).unwrap_or_default();
            all.iter().any(|old| old.is_same(&this))
        });
        if self.star.replace(now) != now {
            // SAFETY: a janela é nossa e o retângulo vive durante a chamada.
            unsafe { InvalidateRect(self.window, &self.star_button(), 0) };
        }
    }

    fn toggle_favorite(&self) {
        let Some(this) = self.favorite() else {
            return warn_if(true);
        };
        let change = favorites::toggle(SETTINGS, &this, &mut self.lost.borrow_mut());
        match change {
            Ok(Change::Added | Change::Removed) => prefs::announce(),
            Ok(Change::Full) => {
                let most = favorites::MOST.to_string();
                let title = text().full_favorites.replace('*', &most);
                self.tell(&title, text().full_favorites_body);
            }
            Err(error) => self.tell(text().failed, &error.to_string()),
        }
    }

    fn open_favorite(&self, this: &Favorite) {
        self.show_search(&this.search, this.kind);
    }

    /// Escreve uma busca que veio pronta.
    fn write_whole(&self, search: &str) {
        self.manners.set(self.manners.get().before(search));
        self.write(search);
    }

    fn show_search(&self, text: &str, kind: Option<Kind>) {
        let old = self.serial.get();
        self.mark_filter(kind);
        self.write_whole(text);
        // Um campo que já estava vazio e continua vazio não avisa que mudou, e aí só o filtro é novo.
        if self.serial.get() == old {
            self.search();
        }
    }

    /// Traz a janela para a frente. Devolve se é ela que fica com o teclado, e não outra tela aberta por cima, que ainda espera uma resposta.
    fn come_forward(&self) -> bool {
        // SAFETY: a janela é nossa.
        unsafe {
            if IsWindowEnabled(self.window) == 0 {
                SetForegroundWindow(GetLastActivePopup(self.window));
                return false;
            }
            if IsWindowVisible(self.window) == 0 {
                ShowWindow(self.window, SW_SHOW);
                self.go_quiet(false);
                let is_partial =
                    self.parts.borrow().wants.is_some() || self.extra_order.borrow().is_some();
                if is_partial && self.sift.borrow().is_none() {
                    self.search();
                }
            }
            if IsIconic(self.window) != 0 {
                ShowWindow(self.window, SW_RESTORE);
            }
            SetForegroundWindow(self.window);
        }
        true
    }

    fn focus_search(&self) {
        // SAFETY: a janela é nossa.
        unsafe { SetFocus(self.edit) };
        send(self.edit, EM_SETSEL, 0, -1);
    }

    fn act(&self, action: Action) {
        // Com uma busca a caminho, o que está na tela ainda é da anterior.
        if self.view.borrow().serial != self.serial.get() {
            return;
        }
        self.settle();
        if action.may_guess() && !self.picked.get() && self.view.borrow().total > 0 {
            self.select(Some(0));
        }
        if self.selection.borrow().items.is_empty() {
            return;
        }
        match self.chosen_rows() {
            Ok(rows) => self.act_on(action, &rows),
            Err(trouble) => self.explain(trouble),
        }
    }

    fn act_on(&self, action: Action, rows: &[Row]) {
        if !action.suits(rows) {
            return warn_if(true);
        }
        let used = self.trail.borrow_mut().used();
        self.remember(used);
        if action == Action::Rename && rows.len() > 1 {
            self.rename_many(rows);
        } else if action == Action::Rename {
            // A edição acontece na linha escolhida, que pode ter mudado enquanto um menu estava aberto.
            let is_here = self.only.borrow().as_ref().is_some_and(|c| c.1 == rows[0]);
            warn_if(!is_here);
            if is_here {
                self.start_rename();
            }
        } else if action == Action::CopyTo {
            self.transfer(Purpose::Copy, rows);
        } else if action == Action::Dates {
            self.change_dates(rows);
        } else if action == Action::CopyTable {
            warn_if(self.copy_table(rows).is_err());
        } else if action == Action::MoveTo {
            self.transfer(Purpose::Move, rows);
        } else if self.is_sure(action, rows) {
            if action == Action::Link {
                self.link(rows);
            } else {
                if matches!(action, Action::Open | Action::OpenWith) {
                    self.count_runs(rows);
                }
                warn_if(actions::run(action, rows, self.window).is_err());
            }
        }
    }

    /// O Tab passa pelo campo de busca, pela barra de filtros, pela árvore de pastas, pela lista e pelo texto do painel. Dentro da barra andam as setas.
    fn next_stop(&self, from: HWND, is_back: bool) {
        let mut stops = vec![self.edit];
        stops.extend(self.filter_stop());
        stops.extend(self.tree.stop());
        stops.push(self.list);
        stops.extend(self.pane.text());
        stops.extend(self.strip_stop());
        let is_here = |w: &HWND| *w == from || (self.is_filter(*w) && self.is_filter(from));
        let at = stops.iter().position(is_here).unwrap_or(0);
        let step = if is_back { stops.len() - 1 } else { 1 };
        let show = UIS_CLEAR | UISF_HIDEFOCUS << 16;
        send(self.window, WM_CHANGEUISTATE, show as usize, 0);
        // SAFETY: a janela é nossa.
        unsafe { SetFocus(stops[(at + step) % stops.len()]) };
    }

    fn has_selected_text(&self) -> bool {
        let range = send(self.edit, EM_GETSEL, 0, 0) as u32;
        range & 0xFFFF != range >> 16
    }

    /// No texto do painel o Windows cuida das setas e do que está marcado. Os atalhos dos itens ficam de fora, para um Delete ali não apagar o arquivo.
    fn pane_key(&self, message: &MSG) -> bool {
        let Some(pressed) = pressed(message) else {
            return false;
        };
        let is_ctrl = pressed.ctrl && !pressed.alt && !pressed.shift;
        match pressed.key {
            VK_TAB if !pressed.ctrl && !pressed.alt => self.next_stop(message.hwnd, pressed.shift),
            // SAFETY: a janela é nossa.
            VK_ESCAPE => _ = unsafe { SetFocus(self.list) },
            VK_A if is_ctrl => self.select_pane_text(),
            _ if keys::is_text(pressed, true, false) => return false,
            _ => match self.command_of(pressed) {
                None | Some(Command::Act(_)) => return false,
                Some(command) => self.press(command),
            },
        }
        true
    }

    fn command_of(&self, pressed: HotKey) -> Option<Command> {
        self.keys.borrow().command_of(pressed)
    }

    /// Um comando pelo teclado. Uma ação sem nada escolhido fica com o primeiro da lista, e é ela que decide isso.
    fn press(&self, command: Command) {
        if matches!(command, Command::Act(_)) || self.state(command).0 {
            self.run(command);
        } else {
            warn_if(true);
        }
    }

    /// Atalhos que valem em qualquer lugar da janela. Devolve se a tecla já foi atendida.
    fn key(&self, message: &MSG) -> bool {
        let in_edit = message.hwnd == self.edit;
        let in_filter = self.is_filter(message.hwnd);
        let in_strip = self.is_strip(message.hwnd);
        if message.hwnd == self.pane.text_window() {
            return self.pane_key(message);
        }
        let in_tree = self.tree.window() == Some(message.hwnd);
        if !in_edit && !in_filter && !in_strip && !in_tree && message.hwnd != self.list {
            return false;
        }
        if message.message == WM_CHAR && !in_edit && message.wParam > b' ' as usize {
            // Começar a digitar com a lista em foco continua a busca.
            // SAFETY: a janela é nossa.
            unsafe { SetFocus(self.edit) };
            send(self.edit, EM_SETSEL, i32::MAX as usize, i32::MAX as isize);
            send(self.edit, WM_CHAR, message.wParam, message.lParam);
            return true;
        }
        // O que sobra são o Enter, o Tab e o espaço, com que a árvore só faria barulho.
        if message.message == WM_CHAR && in_tree {
            return true;
        }
        let Some(pressed) = pressed(message) else {
            return false;
        };
        if in_edit && self.hint_key(&pressed) {
            return true;
        }
        if in_tree {
            return self.tree_key(message, pressed);
        }
        let HotKey { ctrl, shift, .. } = pressed;
        // O botão "Mais" abre a lista de filtros.
        if pressed.key == VK_RETURN && message.hwnd == self.filters[filters::COUNT] {
            send(message.hwnd, BM_CLICK, 0, 0);
            return true;
        }
        let is_empty = self.asked.borrow().is_empty();
        if !(in_edit && keys::is_text(pressed, self.has_selected_text(), is_empty))
            && let Some(command) = self.command_of(pressed)
        {
            self.press(command);
            return true;
        }
        if pressed.alt {
            // AltGr chega como Ctrl+Alt e serve para digitar, não para atalho.
            let is_past = pressed.key == VK_DOWN && !ctrl;
            if is_past {
                self.past_menu(true);
            }
            return is_past;
        }
        match pressed.key {
            VK_LEFT | VK_UP if in_filter => self.step_filter(-1),
            VK_RIGHT | VK_DOWN if in_filter => self.step_filter(1),
            VK_LEFT if in_strip => self.step_tab(false),
            VK_RIGHT if in_strip => self.step_tab(true),
            VK_DOWN | VK_UP | VK_NEXT | VK_PRIOR if in_edit && !ctrl && !shift => {
                self.walk(message.wParam as VIRTUAL_KEY);
            }
            VK_DOWN | VK_UP | VK_NEXT | VK_PRIOR if in_edit && !ctrl => self.stretch(message),
            VK_APPS => self.menu_by_key(),
            VK_TAB => self.next_stop(message.hwnd, shift),
            VK_ESCAPE => {
                // SAFETY: a janela é nossa e o texto é constante.
                unsafe {
                    if GetWindowTextLengthW(self.edit) > 0 {
                        SetWindowTextW(self.edit, w!(""));
                        SetFocus(self.edit);
                    } else if self.kind.get().is_some() {
                        self.filter(None);
                    } else {
                        self.close_tab(self.tabs.current());
                    }
                }
            }
            _ => return false,
        }
        true
    }
}

unsafe extern "system" fn theme_changed(window: HWND, _: LPARAM) -> BOOL {
    send(window, WM_THEMECHANGED, 0, 0);
    1
}

/// A tecla que acabou de descer, com as de apoio que estão apertadas junto.
fn pressed(message: &MSG) -> Option<HotKey> {
    matches!(message.message, WM_KEYDOWN | WM_SYSKEYDOWN).then(|| HotKey {
        ctrl: is_down(VK_CONTROL),
        alt: is_down(VK_MENU),
        shift: is_down(VK_SHIFT),
        key: message.wParam as VIRTUAL_KEY,
    })
}

/// O ponto que veio numa mensagem do mouse.
fn unpacked(l: LPARAM) -> POINT {
    POINT {
        x: l as i16 as i32,
        y: (l >> 16) as i16 as i32,
    }
}

fn packed(at: POINT) -> LPARAM {
    (at.y as u16 as isize) << 16 | at.x as u16 as isize
}

/// As partes do campo de busca.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Spot {
    Past,
    Star,
    Text,
    Outside,
}

impl Spot {
    /// Só os botões respondem ao mouse.
    fn button(self) -> Self {
        match self {
            Self::Past | Self::Star => self,
            Self::Text | Self::Outside => Self::Outside,
        }
    }
}

/// A cor do símbolo de um botão do campo. A estrela cheia continua âmbar com o mouse em cima, menos no alto contraste, em que o âmbar é a própria cor do fundo aceso.
fn lit(p: &Palette, color: COLORREF, is_hot: bool) -> COLORREF {
    if is_hot && (color != p.accent || p.is_system) {
        p.on_chosen
    } else {
        color
    }
}

/// Sem estrela à mostra, o lugar dela faz parte do texto.
fn spot(field: &RECT, past: &RECT, star: Option<&RECT>, l: LPARAM) -> Spot {
    if !is_inside(field, l) {
        Spot::Outside
    } else if is_inside(past, l) {
        Spot::Past
    } else if star.is_some_and(|star| is_inside(star, l)) {
        Spot::Star
    } else {
        Spot::Text
    }
}

/// Se o ponto que veio numa mensagem do mouse está na área.
fn is_inside(area: &RECT, l: LPARAM) -> bool {
    let POINT { x, y } = unpacked(l);
    (area.left..area.right).contains(&x) && (area.top..area.bottom).contains(&y)
}

fn client_area(window: HWND) -> RECT {
    let mut area = RECT::default();
    // SAFETY: a estrutura só é preenchida.
    unsafe { GetClientRect(window, &mut area) };
    area
}

/// A linha de baixo: quantos itens a busca achou, quanto eles ocupam e quantas pastas ficaram de fora. Sem essa última parte, um arquivo que não aparece pareceria não existir.
fn summary(local: &Local, total: u32, space: u64, out: usize) -> String {
    let items = if total == 1 {
        text().item
    } else {
        text().items
    };
    let mut line = format!("{} {items}", local.count(total as u64));
    if total > 0 {
        line += &format!(" · {}", local.size(space));
    }
    match out {
        0 => {}
        1 => line += &format!(" · 1 {}", text().folder_out),
        _ => line += &format!(" · {out} {}", text().folders_out),
    }
    line
}

/// O que está ligado para a busca inteira vai no fim da linha. Quem esqueceu de desligar precisa ver por que um arquivo não aparece.
fn with_manners(t: &Text, mut line: String, manners: Manners) -> String {
    for manner in manners.each() {
        line += &format!(" · {}", t.manners_on[manner as usize]);
    }
    line
}

/// Quantos arquivos já foram lidos, ou que a leitura parou. Reler só o que mudou não precisa de aviso.
fn reading(t: &Text, local: &Local, stage: Stage, is_again: bool, now: Progress) -> Option<String> {
    match stage {
        Stage::Broken => Some(t.look_failed.to_owned()),
        Stage::Going if !is_again => Some(
            t.looking
                .replace('*', &local.count(now.seen as u64))
                .replace('#', &local.count(now.total as u64)),
        ),
        _ => None,
    }
}

/// O que não deu para ler. Sem isto, um arquivo sem permissão pareceria não ter o texto.
fn unread(t: &Text, local: &Local, now: Progress) -> Option<String> {
    let line = match now.unread {
        0 => return None,
        1 => t.unread.to_owned(),
        many => t.unread_many.replace('*', &local.count(many as u64)),
    };
    Some(if now.is_lame {
        format!(" · {line} ({})", t.no_reader)
    } else {
        format!(" · {line}")
    })
}

/// A linha de baixo com vários itens escolhidos.
fn summary_of_chosen(local: &Local, many: u32, total: u32, space: u64) -> String {
    let line = text()
        .chosen
        .replace('*', &local.count(many as u64))
        .replace('#', &local.count(total as u64));
    format!("{line} · {}", local.size(space))
}

/// O que o rodapé diz quando os atalhos ficam prontos.
fn linked(t: &Text, local: &Local, count: usize) -> String {
    if count == 1 {
        t.linked.to_owned()
    } else {
        t.linked_many.replace('*', &local.count(count as u64))
    }
}

/// O que o rodapé diz quando a lista está no arquivo.
fn exported(t: &Text, local: &Local, count: usize) -> String {
    if count == 1 {
        t.exported.to_owned()
    } else {
        t.exported_many.replace('*', &local.count(count as u64))
    }
}

/// Passa os trechos de bytes do nome para as posições em UTF-16, que é como o texto é desenhado.
fn in_units(name: &[u8], marks: &[Range<usize>]) -> Vec<Range<usize>> {
    let place = |at: usize| to_utf16(&name[..at]).len();
    marks.iter().map(|m| place(m.start)..place(m.end)).collect()
}

/// Copia o que couber e termina em zero, sem deixar metade de um emoji no fim.
fn copy_units(units: &[u16], out: &mut [u16]) {
    let Some(room) = out.len().checked_sub(1) else {
        return;
    };
    let mut len = units.len().min(room);
    if len < units.len() && len > 0 && (0xD800..0xDC00).contains(&units[len - 1]) {
        len -= 1;
    }
    out[..len].copy_from_slice(&units[..len]);
    out[len] = 0;
}

/// Clicar de novo na mesma coluna inverte. Tamanho e data começam pelo maior e pelo mais novo, que é o que se procura.
fn next_order(now: (Order, bool), clicked: Order) -> (Order, bool) {
    if now.0 == clicked {
        (clicked, !now.1)
    } else {
        (clicked, clicked.starts_descending())
    }
}

/// `step` é quantos itens há de uma linha à outra: um na lista, uma fileira na grade.
fn next_place(now: Option<u32>, key: VIRTUAL_KEY, step: u32, page: u32, total: u32) -> u32 {
    let last = total.saturating_sub(1);
    let Some(now) = now else { return 0 };
    let by = match key {
        VK_DOWN | VK_UP => step,
        _ => page,
    };
    let is_down = matches!(key, VK_DOWN | VK_NEXT);
    // Na primeira e na última fileira não há para onde ir, e pular para a ponta trocaria de coluna.
    if is_down && now / step == last / step {
        now.min(last)
    } else if is_down {
        now.saturating_add(by).min(last)
    } else {
        now.checked_sub(by).unwrap_or(now % step)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lista_guardada_vazia_nao_fala_dos_discos() {
        for t in snout::text::BOTH {
            assert_eq!(empty_line(t, false, " "), t.nothing_there);
            assert_eq!(empty_line(t, false, "praia"), t.nothing);
            assert_eq!(empty_line(t, true, ""), t.nothing);
        }
    }

    #[test]
    fn clique_na_coluna_inverte_ou_troca() {
        let start = (Order::Name, false);
        assert_eq!(next_order(start, Order::Name), (Order::Name, true));
        assert_eq!(next_order(start, Order::Path), (Order::Path, false));
        assert_eq!(next_order(start, Order::Size), (Order::Size, true));
        let newest = next_order(start, Order::Modified);
        assert_eq!(newest, (Order::Modified, true));
        assert_eq!(
            next_order(newest, Order::Modified),
            (Order::Modified, false)
        );
    }

    #[test]
    fn janela_nova_nao_cobre_a_da_frente() {
        let rect = |[left, top, right, bottom]: [i32; 4]| RECT {
            left,
            top,
            right,
            bottom,
        };
        let screen = rect([0, 0, 1920, 1040]);
        let next = |front| cascade(rect(front), 32, screen);
        assert_eq!(next([100, 100, 1200, 760]), [132, 132, 1232, 792]);
        // Sem lugar embaixo ou do lado, volta ao começo da tela nessa direção.
        assert_eq!(next([100, 360, 1200, 1020]), [132, 0, 1232, 660]);
        assert_eq!(next([800, 100, 1900, 760]), [0, 132, 1100, 792]);
        // Num monitor à esquerda do principal, continua nele.
        let left = rect([-1920, 0, 0, 1040]);
        let front = rect([-1110, 390, -10, 1040]);
        assert_eq!(cascade(front, 32, left), [-1920, 0, -820, 650]);
    }

    #[test]
    fn setas_param_nas_pontas() {
        assert_eq!(next_place(None, VK_DOWN, 1, 10, 100), 0);
        assert_eq!(next_place(Some(0), VK_UP, 1, 10, 100), 0);
        assert_eq!(next_place(Some(0), VK_DOWN, 1, 10, 100), 1);
        assert_eq!(next_place(Some(95), VK_NEXT, 1, 10, 100), 99);
        assert_eq!(next_place(Some(5), VK_PRIOR, 1, 10, 100), 0);
        assert_eq!(next_place(Some(50), VK_DOWN, 1, 10, 3), 2);
    }

    /// Quatro colunas e dez itens: a última fileira tem só dois.
    #[test]
    fn setas_na_grade_andam_na_mesma_coluna() {
        let next = |now, key| next_place(Some(now), key, 4, 8, 10);
        assert_eq!(next(1, VK_DOWN), 5);
        assert_eq!(next(5, VK_UP), 1);
        assert_eq!(next(2, VK_UP), 2);
        assert_eq!(next(9, VK_DOWN), 9);
        assert_eq!(next(8, VK_NEXT), 8);
        // Embaixo não há ninguém nesta coluna, e o último é o mais perto.
        assert_eq!(next(7, VK_DOWN), 9);
        assert_eq!(next(6, VK_PRIOR), 2);
        assert_eq!(next(9, VK_PRIOR), 1);
    }
    #[test]
    fn grifo_em_utf16_conta_letras_e_emoji() {
        let name = "ação🎉x";
        let at = |part: &str| {
            let start = name.find(part).unwrap();
            start..start + part.len()
        };
        let marks = in_units(name.as_bytes(), &[at("çã"), at("🎉"), at("x")]);
        assert_eq!(marks, [1..3, 4..6, 6..7]);
    }

    #[test]
    fn clique_na_seta_do_campo_e_reconhecido() {
        let area = RECT {
            left: 100,
            top: 4,
            right: 138,
            bottom: 42,
        };
        let at = |x: i16, y: i16| ((y as u16 as isize) << 16) | x as u16 as isize;
        assert!(is_inside(&area, at(100, 4)) && is_inside(&area, at(137, 41)));
        assert!(!is_inside(&area, at(138, 20)) && !is_inside(&area, at(120, 42)));
        // Com o mouse preso e fora da janela, as posições são negativas.
        assert!(!is_inside(&area, at(-120, 20)) && !is_inside(&area, at(120, -20)));
    }

    #[test]
    fn so_os_botoes_do_campo_acendem_com_o_mouse() {
        assert_eq!(Spot::Past.button(), Spot::Past);
        assert_eq!(Spot::Star.button(), Spot::Star);
        assert_eq!(Spot::Text.button(), Spot::Outside);
        for p in [theme::DARK, theme::LIGHT] {
            assert_eq!(lit(&p, p.muted, false), p.muted);
            assert_eq!(lit(&p, p.muted, true), p.on_chosen);
            // A estrela de uma busca guardada não pode parecer apagada só porque o mouse passou.
            assert_eq!(lit(&p, p.accent, true), p.accent);
        }
        let high = Palette {
            is_system: true,
            ..theme::DARK
        };
        assert_eq!(lit(&high, high.accent, true), high.on_chosen);
    }

    #[test]
    fn campo_inteiro_serve_para_escrever_menos_a_seta_e_a_estrela() {
        let part = |left, right| RECT {
            left,
            top: 4,
            right,
            bottom: 42,
        };
        let (field, past, star) = (part(12, 976), part(938, 976), part(908, 938));
        let at = |x, y| packed(POINT { x, y });
        let on = |l| spot(&field, &past, Some(&star), l);
        assert_eq!(on(at(500, 5)), Spot::Text);
        assert_eq!(on(at(13, 41)), Spot::Text);
        assert_eq!(on(at(920, 20)), Spot::Star);
        assert_eq!(on(at(940, 20)), Spot::Past);
        assert_eq!(on(at(500, 42)), Spot::Outside);
        assert_eq!(on(at(-3, 20)), Spot::Outside);
        assert_eq!(spot(&field, &past, None, at(920, 20)), Spot::Text);
        let POINT { x, y } = unpacked(at(-120, 20));
        assert_eq!((x, y), (-120, 20));
    }

    #[test]
    fn rodape_conta_os_itens_e_o_espaco() {
        let local = Local::current();
        let (one, many) = (text().item, text().items);
        assert_eq!(summary(local, 0, 0, 0), format!("0 {many}"));
        assert_eq!(summary(local, 1, 512, 0), format!("1 {one} · 512 B"));
        assert_eq!(summary(local, 20, 0, 0), format!("20 {many} · 0 B"));
        // As pastas de fora aparecem até quando nada foi achado, que é quando mais interessa.
        let (folder, folders) = (text().folder_out, text().folders_out);
        assert_eq!(summary(local, 0, 0, 1), format!("0 {many} · 1 {folder}"));
        let line = format!("1 {one} · 512 B · 2 {folders}");
        assert_eq!(summary(local, 1, 512, 2), line);
        let line = summary_of_chosen(local, 3, 61, 512);
        assert!(
            line.starts_with('3') && line.ends_with(" · 512 B"),
            "{line}"
        );
        assert!(line.contains("61") && !line.contains(['*', '#']), "{line}");
    }

    #[test]
    fn rodape_lembra_o_que_esta_ligado() {
        for t in snout::text::BOTH {
            let line = |manners| with_manners(t, "3".into(), manners);
            assert_eq!(line(Manners::NONE), "3");
            let some = Manners::NONE.toggled(Manner::Regex).toggled(Manner::Case);
            let [case, .., regex] = t.manners_on;
            assert_eq!(line(some), format!("3 · {case} · {regex}"));
        }
    }

    #[test]
    fn rodape_diz_quantos_arquivos_foram_lidos() {
        for t in snout::text::BOTH {
            let local = Local::current();
            let now = |unread, is_lame| Progress {
                seen: 12,
                total: 61,
                unread,
                is_lame,
            };
            let read = |stage, is_again| reading(t, local, stage, is_again, now(0, false));
            assert_eq!(read(Stage::Broken, false).unwrap(), t.look_failed);
            assert_eq!(read(Stage::Broken, true).unwrap(), t.look_failed);
            assert_eq!(read(Stage::Going, true), None);
            assert_eq!(read(Stage::Over, false), None);
            let line = read(Stage::Going, false).unwrap();
            assert!(line.contains("12") && line.contains("61"), "{line}");
            assert!(!line.contains(['*', '#']), "{line}");
            assert_eq!(unread(t, local, now(0, true)), None);
            assert!(unread(t, local, now(1, false)).unwrap().ends_with(t.unread));
            assert!(
                unread(t, local, now(1, true))
                    .unwrap()
                    .contains(t.no_reader)
            );
            let many = unread(t, local, now(7, false)).unwrap();
            assert!(many.starts_with(" · 7 ") && !many.contains('*'), "{many}");
        }
    }

    #[test]
    fn rodape_conta_os_atalhos_criados() {
        for t in snout::text::BOTH {
            assert_eq!(linked(t, Local::current(), 1), t.linked);
            let many = linked(t, Local::current(), 12);
            assert!(many.starts_with("12 ") && !many.contains('*'), "{many}");
        }
    }

    #[test]
    fn texto_cortado_nao_parte_um_emoji() {
        let units = to_utf16("ab🎉".as_bytes());
        let mut out = [9; 4];
        copy_units(&units, &mut out);
        assert_eq!(out[..3], [b'a' as u16, b'b' as u16, 0]);
        let mut out = [9; 5];
        copy_units(&units, &mut out);
        assert_eq!(out[..4], units[..]);
        assert_eq!(out[4], 0);
        copy_units(&units, &mut []);
    }
}
