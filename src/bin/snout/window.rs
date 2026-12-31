//! The window: a search field, the list and a status line, all of them Windows's own controls.
//!
//! The list is virtual. The control only knows how many rows there are and asks for the text of the ones on screen, so the window keeps at most a few hundred of them, whatever the size of the result.
//!
//! The controls take care of the keyboard, the scrolling and the screen readers. The drawing is ours, because theirs has no dark theme and cannot highlight part of a name.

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
mod update;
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
use snout::update::Version;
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

/// A new result arrived from the thread that talks to the service.
const ARRIVED: u32 = WM_APP + 1;
/// The selection changed, and all the notices of that change have passed.
const SETTLE: u32 = WM_APP + 3;
/// The reading of the files moved on.
const SIFTED: u32 = WM_APP + 20;
/// The timer that has what changed since the last reading read, the minimum rest between the two, in milliseconds, and how many times the cost of the last one it needs to be.
const FRESH: usize = 20;
const FRESH_AFTER: u32 = 5000;
const FRESH_COST: u32 = 20;
/// How long the list waits for the rows when scrolling. Past that, they show up blank and are filled in when they arrive.
const PATIENCE: Duration = Duration::from_millis(50);
/// The timer that takes the status bar back to the item count, and how long a message stays there, in milliseconds.
const QUIET: usize = 1;
const SAID_FOR: u32 = 5000;
/// The timer of the network folders, and how often a round starts.
const AGAIN: usize = 3;
const ROUND_AFTER: u32 = 60_000;
/// A reading takes time, and its rest only counts from the end. If it were equal to the timer's, each round would arrive an instant early and read nothing.
const _: () = assert!(SHARED_REST.as_millis() + 5_000 <= ROUND_AFTER as u128);

/// How the window appears to someone who has never opened it.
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

/// The place of the list font among the others. It is the only one that changes with zoom.
const LISTED: usize = 4;

/// Where the filter bar starts, and where the list starts with the bar showing.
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
    /// Number of the most recent search. Until its result arrives, the list shows the previous one.
    serial: Cell<u64>,
    order: Cell<(Order, bool)>,
    /// The file type shown. `None` shows all.
    kind: Cell<Option<Kind>>,
    /// The ways of comparing turned on in the front tab.
    manners: Cell<Manners>,
    columns: RefCell<Vec<Column>>,
    /// The ones the user chose among the file properties, to the right of the others, and the one that sorts the list instead of `order`.
    extras: RefCell<Vec<Extra>>,
    extra_order: RefCell<extra_columns::Order>,
    gather: Gather,
    /// Width of each column on a screen at 100%, also of the ones that are not showing.
    widths: Cell<[i32; settings::COLUMNS]>,
    has_filters: Cell<bool>,
    pane: Pane,
    is_on_top: Cell<bool>,
    /// The message being handled came from the mouse.
    by_mouse: Cell<bool>,
    /// The item whose name is being edited.
    renaming: RefCell<Option<(u32, Row)>>,
    /// The selected item has just been renamed here, and the list with the new name has not arrived yet.
    renamed: Cell<bool>,
    /// While the right-click menu is open: its items, the Windows submenu and what Explorer put there.
    menu_rows: RefCell<Option<Rc<[Row]>>>,
    more: Cell<HMENU>,
    /// The menu that has just opened, and the background of all of them.
    opening: Cell<HMENU>,
    menu_back: Cell<HBRUSH>,
    shell: RefCell<Option<Rc<ShellMenu>>>,
    /// What is selected, in the positions of the list on screen.
    selection: RefCell<Selection>,
    /// The number the client gave this selection. Zero before the first one of each search.
    revision: Cell<u64>,
    look: Cell<Look>,
    /// Zeroed while the list is in details.
    cells: Cell<Cells>,
    /// The empty image that gives the control the size of each item of the grid.
    blank: Cell<HIMAGELIST>,
    thumbs: RefCell<Option<Thumbs<Image>>>,
    icons_large: RefCell<Icons>,
    /// Someone outside wants to know the text of a grid item. In the control's own math it stays empty, otherwise the area of the item would grow with the name.
    is_telling: Cell<bool>,
    /// How far the mouse wheel has already turned with Ctrl held.
    wheel: Cell<i32>,
    /// The one touching the selection is the program, and not the user.
    applying: Cell<bool>,
    /// The selection changed and the service has not been told yet.
    unsettled: Cell<bool>,
    /// The item, when there is only one, and not just the position: the list changes on its own, and opening whatever took its place would be a disaster.
    only: RefCell<Option<(u32, Row)>>,
    /// Someone has already selected an item in this search. If it vanishes from the disk, Enter cannot fall on the first of the list.
    picked: Cell<bool>,
    /// What is written in the status bar.
    noted: RefCell<String>,
    /// The status bar has a message in place of the count.
    is_saying: Cell<bool>,
    /// Whether an export is reading columns, and whether it has already been asked to stop.
    export_state: Cell<Option<bool>>,
    /// Some row was drawn blank because it had not arrived yet.
    has_blank: Cell<bool>,
    /// The text of the most recent search and, already split, the terms of the one on screen. They are what say what to highlight.
    asked: RefCell<String>,
    /// Whether the window is that of a saved list, and not of the computer.
    shelf: Option<Shown>,
    typing: Rc<Field>,
    /// The field on which the text menu is open.
    writing: Cell<HWND>,
    query: RefCell<Query>,
    /// The search split between what the service answers and what depends on opening the files, and who is opening them.
    parts: RefCell<Parts>,
    sift: RefCell<Option<Sift>>,
    /// The timer that has the news read is already running.
    is_due: Cell<bool>,
    /// The path up to the current search, to know which ones are worth saving.
    trail: RefCell<Trail>,
    keeps_history: Cell<bool>,
    /// The submenu with the saved searches, which is only filled when it opens.
    past: Cell<HMENU>,
    /// Whether the current search is in the favorites. `None` when there is neither search nor filter.
    star: Cell<Option<bool>>,
    /// The new version the menu bar tells about.
    update: Cell<Option<Version>>,
    /// The favorites menu, which is also only filled when it opens.
    stars: Cell<HMENU>,
    /// The last favorite that left.
    lost: RefCell<Option<Lost>>,
    /// The folders that do not show up in the results.
    without: RefCell<Vec<String>>,
    /// The network folders, and whether they are being read again from time to time.
    rounds: Rounds,
    is_watching: Cell<bool>,
    /// The process that is asking for a folder, or zero, and what it answered.
    asking: Cell<u32>,
    answer: RefCell<Option<PathBuf>>,
    palette: Cell<Palette>,
    /// The system icon list and the position of each extension in it.
    images: Cell<HIMAGELIST>,
    icons: RefCell<HashMap<Vec<u8>, i32>>,
    /// An empty image. Its height is what gives the height of the rows, and its width reserves the place of the icon.
    spacer: Cell<HIMAGELIST>,
    badges: Cell<[HICON; 2]>,
    /// The regular one, the one of the search field, the one of the symbols, the one of the arrows and the one of the list.
    fonts: Cell<[HFONT; 5]>,
    /// The part of the field that is under the mouse, when it is a button.
    hot: Cell<Spot>,
    is_past_open: Cell<bool>,
    dpi: Cell<u32>,
    tastes: Cell<Tastes>,
    /// The place of the window before it took the whole screen. `None` outside full screen.
    before: Cell<Option<WINDOWPLACEMENT>>,
    /// The menu bar of someone who does not want it showing, until Alt calls it.
    spare_bar: Cell<HMENU>,
    /// The number of the last search with nothing typed, for whoever only wants to see the list after typing.
    unseen: Cell<u64>,
    /// The one opening the name edit is the command, and not a click.
    renames: Cell<bool>,
    keys: RefCell<Keys>,
    tabs: Tabs,
    hints: Hints,
    tree: Tree,
}

fn send(window: HWND, message: u32, w: usize, l: isize) -> isize {
    // SAFETY: the caller passes a message whose parameters are valid during the call.
    unsafe { SendMessageW(window, message, w, l) }
}

fn repaint(window: HWND) {
    // SAFETY: the window is ours, and the null rectangle means all of it.
    unsafe { InvalidateRect(window, std::ptr::null(), 0) };
}

fn warn_if(has_failed: bool) {
    if has_failed {
        // SAFETY: the call only plays a sound.
        unsafe { MessageBeep(MB_ICONWARNING) };
    }
}

fn is_down(key: VIRTUAL_KEY) -> bool {
    // SAFETY: the call only queries the keyboard.
    unsafe { GetKeyState(key as i32) < 0 }
}

/// What changes in a window that shows a saved list.
struct Shown {
    pipe: String,
    name: String,
    /// When it is from, for the status bar.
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

/// The windows opened from another one, each on its own thread.
static OTHERS: Mutex<Vec<JoinHandle<()>>> = Mutex::new(Vec::new());

/// Opens the first window, or hands the request to the one already open, and only returns when the last one closes.
pub fn run(start: Start) -> io::Result<()> {
    if start.hand_over() {
        return Ok(());
    }
    // The one waiting for the key may have been closed by an update. On another thread, so as not to delay the window.
    std::thread::spawn(|| {
        std::env::current_exe().map(|program| {
            hotkey::start(&program);
            site::start(&program)
        })
    });
    let result = open(start, None);
    loop {
        // One of them may open one more while we wait, and that is why the list is not kept locked during the wait.
        let other = OTHERS.lock().unwrap().pop();
        let Some(other) = other else { break };
        _ = other.join();
    }
    actions::finish();
    result
}

/// Shows a saved list in a window of its own. Another process answers the searches, and it goes away when the window closes.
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

/// Whether there is another search window besides this one.
fn has_sisters(window: HWND) -> bool {
    let mut other = std::ptr::null_mut();
    loop {
        // SAFETY: the class is constant, and the null previous window means starting from the beginning.
        other = unsafe { FindWindowExW(std::ptr::null_mut(), other, WINDOW, std::ptr::null()) };
        if other.is_null() || other != window {
            return !other.is_null();
        }
    }
}

/// Opens Snout again, with this request and with permission to come to the front.
fn open_program(arguments: &str) -> io::Result<()> {
    let child = Process::start(&std::env::current_exe()?, arguments)?;
    // SAFETY: the call only takes the process number.
    unsafe { AllowSetForegroundWindow(child.id) };
    Ok(())
}

/// Opens one more window in this same process.
fn open_another(start: Start) {
    let window = std::thread::spawn(|| {
        warn_if(open(start, None).is_err());
        // With another window open the process continues, and what belonged to this one does not need to continue with it.
        snout::memory::give_back();
    });
    let mut others = OTHERS.lock().unwrap();
    others.retain(|other| !other.is_finished());
    others.push(window);
}

/// Where to put a window so that it does not cover the one in front: a step down and to the side or, with no room on screen, back to the corner.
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

/// The place of the next window, if there is already one.
fn beside_front() -> Option<[i32; 4]> {
    let mut now = WINDOWPLACEMENT {
        length: size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    let mut screen = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: the class is constant and the structures have the size given. A window that closes in the middle only makes the calls fail.
    unsafe {
        let front = FindWindowW(WINDOW, std::ptr::null());
        let monitor = MonitorFromWindow(front, MONITOR_DEFAULTTONEAREST);
        if GetWindowPlacement(front, &mut now) == 0 || GetMonitorInfoW(monitor, &mut screen) == 0 {
            return None;
        }
        let step = (EDGE + SMALL) * dpi_of(front) as i32 / 96;
        let mut area = now.rcNormalPosition;
        if GetWindowLongW(front, GWL_STYLE) as u32 & WS_THICKFRAME == 0 {
            // The front one is in full screen, and the place it had before is the one that was saved.
            area = Settings::area(Settings::load(SETTINGS)?.place?);
        }
        Some(cascade(area, step, screen.rcWork))
    }
}

/// A window, from start to finish. Everything of its own stays on this thread and leaves memory when it closes.
fn open(start: Start, shelf: Option<Shown>) -> io::Result<()> {
    let place = beside_front();
    // SAFETY: ordinary calls of the Windows interface, all on this thread. The `w!` texts are constants.
    unsafe {
        theme::follow_in_menus();
        // It also applies to the system icon list.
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
        // From the second window on the class already exists, and if it is really missing the next line is the one that complains.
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
        // A label with no size: no one sees it, but it is where the screen reader takes the name of the field from.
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
        // The network folders and the ones left out belong to the computer, and a list shows everything in it.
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
            update: Cell::new(None),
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
            // The thread that talks to the service starts on its own with everything, in name order.
            app.search();
        }
        app.arrived();
        // Even without any folder, because the service may have kept one that left the list while it was stopped.
        app.rounds.start(false);
        app.watch_network(false);
        app.follow_update();
        app.watch_updates(true);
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
        // The window no longer exists, and with it went whoever could still use this address.
        drop(Box::from_raw(raw));
    }
    shell::stop();
    Ok(())
}

unsafe extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: the stored address is that of an `App` that only leaves memory after the window is gone. Before it exists, the value is null. The WM_NOTIFY structures are of the type the code of the notice says.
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
        // SAFETY: the windows and menus that used all of this have already been destroyed, and the calls refuse what was never created.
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

/// A search that asks for nothing and finds nothing is a sign that there is no disk in the index. In a saved list, only that it is empty.
fn empty_line(t: &'static Text, is_saved: bool, asked: &str) -> &'static str {
    if !is_saved && asked.trim().is_empty() {
        t.nothing_there
    } else {
        t.nothing
    }
}

/// Sits in front of the list to draw the title of the columns, which only tells the list.
unsafe extern "system" fn list_procedure(
    window: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    app: usize,
) -> LRESULT {
    // SAFETY: `app` is the address of an `App`, which only leaves memory after all of its windows, and the notice is of the type its code says.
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
            // The field in which the name is edited.
            WM_CTLCOLOREDIT => return app.color_control(w as HDC, l as HWND),
            // The title of the columns and the field in which the name is edited also go through here.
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
            // A screen reader, or the name edit, which also starts from a timer after the second click.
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
        // SAFETY: the windows are ours, and the `App` only leaves memory after them.
        unsafe {
            SetWindowSubclass(
                self.list,
                Some(list_procedure),
                1,
                self as *const _ as usize,
            );
            self.typing.follow(self.edit);
            self.give_menu(self.edit);
            // Turns off the suggestions, but as a bonus makes Ctrl+Backspace delete a word instead of typing a little box.
            SHAutoComplete(
                self.edit,
                SHACF_AUTOSUGGEST_FORCE_OFF | SHACF_AUTOAPPEND_FORCE_OFF,
            );
        }
        send(self.edit, EM_SETLIMITTEXT, MAX_TEXT / 4, 0);
        self.insert_columns();
        let mut info = SHFILEINFOW::default();
        // SAFETY: with SHGFI_USEFILEATTRIBUTES the path is just an example, and the structure has the size given. The icon list belongs to the system and is not freed.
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

    /// Puts the window on screen, where it was last time.
    fn appear(&self, saved: &Settings) {
        // SAFETY: the window is ours and the structure has the size given. If the saved place ended up outside today's screens, Windows brings the window inside.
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

    /// Saves how the window is now.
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

    /// Saves what applies to all windows and tells the others.
    fn spread(&self) {
        self.save_settings();
        prefs::announce();
    }

    /// One more window, set up like this one.
    fn new_window(&self, start: Start) {
        self.save_settings();
        if self.shelf.is_some() {
            // This process keeps the whole list in memory, and a search window opened in it would keep it there after the list closed.
            return warn_if(open_program("--new").is_err());
        }
        open_another(start);
    }

    /// Does the search that came from outside.
    fn begin(&self, start: &Start) {
        if start.order.is_some() || start.by.is_some() {
            self.take_order(start.order.unwrap_or(self.order.get()), start.by.clone());
        }
        self.show_search(&start.text, start.kind);
    }

    /// Changes the order without redoing the search, which the caller is going to do. A property applies instead of the common order.
    fn take_order(&self, order: (Order, bool), by: extra_columns::Order) {
        let is_same = self.order.get() == order && *self.extra_order.borrow() == by;
        if !is_same {
            self.order.set(order);
            self.extra_order.replace(by);
            self.mark_order();
        }
    }

    /// Keeps the last window in the tray icon instead of closing it, if the user wanted it that way. Without the icon on screen it would be lost, so it closes as usual.
    fn tuck_away(&self) -> bool {
        let tastes = self.tastes.get();
        let is_wanted = tastes.has(Taste::Icon) && tastes.has(Taste::CloseToIcon);
        // The icon only knows how to call back the search on the computer.
        if !is_wanted || self.shelf.is_some() || has_sisters(self.window) || !hotkey::has_icon() {
            return false;
        }
        self.save();
        if tastes.has(Taste::Clear) {
            self.clear_search();
        }
        // SAFETY: the window is ours.
        unsafe { ShowWindow(self.window, SW_HIDE) };
        self.go_quiet(true);
        if self.is_growing() {
            // Whoever closed the window is not waiting for the result. A minimized one keeps reading.
            self.stop_sifting();
        }
        snout::memory::give_back();
        true
    }

    /// Stops following the disks while no one is seeing the window, or goes back to following.
    fn go_quiet(&self, is_hidden: bool) {
        self.client.pause(is_hidden);
        self.watch_network(is_hidden);
    }

    /// A request from whoever opened Snout again.
    fn asked_from_outside(&self, start: Start) {
        // SAFETY: the call only queries.
        let is_busy = unsafe { IsWindowEnabled(self.window) == 0 };
        // With another screen open on top, changing the search under it would happen without anyone seeing.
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

    /// Whether what is on screen is the result of what is in the field, and it is not empty.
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
        // SAFETY: the window is ours.
        unsafe { SetWindowPos(self.window, after, 0, 0, 0, 0, flags) };
    }

    /// Everything that depends on the monitor scale.
    fn fit_dpi(&self) {
        self.set_fonts();
        self.fit_rows();
        self.fit_tree();
        self.drop_pictures();
        // SAFETY: the old icons are only deleted after being replaced.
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

    /// Dresses the window in the colors of the theme in use.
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
        // SAFETY: the window is ours, and the null areas mean all of it.
        unsafe {
            RedrawWindow(self.window, std::ptr::null(), std::ptr::null_mut(), all);
            DrawMenuBar(self.window);
        }
    }

    /// Reads the preferences again, which may have changed in this window or in another.
    fn reload(&self) {
        theme::follow_in_menus();
        if Palette::current() != self.palette.get() {
            // The same notice Windows sends when the theme is its own, so that a screen open on top also changes clothes.
            // SAFETY: the windows belong to this thread, and the notice carries no address.
            unsafe { EnumThreadWindows(GetCurrentThreadId(), Some(theme_changed), 0) };
        }
        if let Some(saved) = Settings::load(SETTINGS) {
            self.keeps_history.set(saved.keeps_history);
            if self.has_filters.replace(saved.has_filters) != saved.has_filters {
                self.arrange();
            }
        }
        self.check_star();
        // The folders belong to the search on the computer, and the window of a list shows everything in it.
        if self.shelf.is_none() {
            self.leave_out(&excluded::load(SETTINGS).unwrap_or_default());
            if let Ok(folders) = network::load(SETTINGS) {
                self.share(&folders);
            }
        }
        let old = self.tastes.replace(Tastes::load(SETTINGS));
        self.follow_tastes(old);
        self.follow_keys();
        self.follow_update();
        self.show_tree();
    }

    fn dress_field(&self) {
        self.typing.dress(self.fonts.get()[1], self.palette.get());
    }

    fn with_dc(&self, window: HWND, draw: impl FnOnce(HDC)) {
        // SAFETY: the device context is released in the same call.
        unsafe {
            let dc = GetDC(window);
            draw(dc);
            ReleaseDC(window, dc);
        }
    }

    /// Draws with one of our fonts and puts the previous one back.
    fn with_font(&self, dc: HDC, which: usize, draw: impl FnOnce()) {
        // SAFETY: the font is ours and is in use as long as the window exists.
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

    /// The two buttons at the end of the field, the way they appear: the arrow one, which shows the saved searches, and the star one, which puts the search in the favorites.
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

    /// Where the click counts for each one: the whole height of the field and up to the edge, so that no one misses by a little.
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

    /// The magnifying glass, just a decoration that says what the field is for.
    fn lens(&self) -> RECT {
        let field = self.field();
        let left = field.left + self.scale(MARGIN);
        RECT {
            left,
            right: left + self.scale(SYMBOL),
            ..field
        }
    }

    /// Lights up the button under the mouse, and asks to be told when it leaves.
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
        // SAFETY: the window is ours, and the structures live during the calls.
        unsafe {
            TrackMouseEvent(&mut track);
            for button in [self.past_button(), self.star_button()] {
                InvalidateRect(self.window, &button, 0);
            }
        }
    }

    /// What is under the mouse now. An open menu keeps its notices to itself, and the window does not know where the mouse went.
    fn feel_again(&self) {
        let mut at = POINT::default();
        // SAFETY: the calls only query and fill in the point.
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

    /// What is at the place of the click.
    fn spot(&self, l: LPARAM) -> Spot {
        let star = self.star.get().map(|_| self.star_button());
        spot(&self.field(), &self.past_button(), star.as_ref(), l)
    }

    /// The text control is shorter than the drawn field. Someone who clicks on its border also wants to type.
    fn click_text(&self, w: WPARAM, l: LPARAM) {
        let mut at = [unpacked(l)];
        let area = client_area(self.edit);
        // SAFETY: the windows are ours, and the point lives during the call.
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
        // SAFETY: the device context is valid between the two calls.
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

    /// The area below the last row. The Windows theme draws the column lines down to the end of it.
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

    /// The muzzle and the reason the list is empty.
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
            // In a narrow window, the reason is what cannot be cut off.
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
            // SAFETY: the icon is created, used and deleted here.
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
                // What is left to the right of the last column.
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
            // The arrow sits on the outer side of the end the text rests against.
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
        // The state that comes in the notice says every row is selected when the list loses focus.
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
        // With a single item, the color of the row already says where the keyboard is. With several, or with Ctrl and arrows, it does not.
        // SAFETY: the call only queries.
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

    /// Draws the icon and pushes the start of the text past it.
    fn draw_icon(&self, dc: HDC, cell: &mut RECT, row: &Row) {
        let images = self.images.get();
        let (mut wide, mut tall) = (0, 0);
        let icon = self.icon(row);
        // SAFETY: the icon list belongs to the system and is valid as long as the program exists.
        unsafe {
            ImageList_GetIconSize(images, &mut wide, &mut tall);
            if cell.left + wide <= cell.right {
                let top = cell.top + (cell.bottom - cell.top - tall) / 2;
                ImageList_Draw(images, icon, dc, cell.left, top, ILD_TRANSPARENT);
            }
        }
        cell.left += wide + self.scale(SMALL);
    }

    /// Distance from the start of the row to the text of the name.
    fn name_start(&self) -> i32 {
        let (mut wide, mut tall) = (0, 0);
        // SAFETY: the icon list belongs to the system and the measures are only filled in.
        unsafe { ImageList_GetIconSize(self.images.get(), &mut wide, &mut tall) };
        self.scale(MARGIN) + wide + self.scale(SMALL)
    }

    /// Uses the font the user chose in Windows, a little larger in the search field.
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
            // SAFETY: the font is ours and has already been replaced in all the controls.
            unsafe { DeleteObject(font) };
        }
    }

    /// Where the list starts, below the field and the filters.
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
        // SAFETY: the windows are ours.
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
        // SAFETY: the window is ours and the rectangle lives during the call.
        unsafe { InvalidateRect(self.window, &self.field(), 0) };
    }

    /// Colors of the controls Windows itself draws: the search text and the status bar.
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
        // SAFETY: the device context is that of the control asking, and the brush belongs to the system.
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
            WM_TIMER if w == update::UPDATE => self.seek_update(),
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
            // A menu, another window in front or this one moving: the list belongs to whoever is typing, and does not follow.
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
                // SAFETY: the window is ours.
                unsafe { SetFocus(self.edit) };
            }
            WM_COPYDATA => {
                // SAFETY: this is the message it takes the request from.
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
                // SAFETY: in each of these notices `l` points to the structure the method expects.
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
            // SAFETY: in this notice `l` points to the structure the method expects.
            bar::DRAW_BAR => return unsafe { self.draw_bar(l) },
            // SAFETY: as in the notice above.
            bar::DRAW_TITLE => return unsafe { self.draw_title(l) },
            // The X and the taskbar go through here. Quit, which is also Alt+F4, and whoever needs the program to end send a WM_CLOSE directly.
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
            // A disk arrived or left.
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
            // The other windows ask this one before choosing their cursor, and theirs is already right.
            WM_SETCURSOR if w as HWND == self.window && l as u32 & 0xFFFF == HTCLIENT => {
                let mut at = POINT::default();
                // SAFETY: the structure is only filled in, and the cursor belongs to the system.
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
                // SAFETY: in this message `l` points to the structure Windows is going to read.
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
                // SAFETY: in this message `l` points to the rectangle suggested by Windows.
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
            // SAFETY: in this message `l` points to a notice valid during the call.
            WM_NOTIFY => return unsafe { self.notice(l) },
            _ => return None,
        }
        Some(0)
    }

    /// # Safety
    /// `l` must be the address that came in a WM_NOTIFY.
    unsafe fn notice(&'static self, l: LPARAM) -> Option<LRESULT> {
        // SAFETY: every notice starts with an NMHDR, and its code says what the whole structure is.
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

    /// Why the list is empty.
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
        // SAFETY: the buffer has the size given, counting the trailing zero.
        let text = unsafe {
            let mut units = vec![0; GetWindowTextLengthW(self.edit) as usize + 1];
            let len = GetWindowTextW(self.edit, units.as_mut_ptr(), units.len() as i32);
            String::from_utf16_lossy(&units[..len as usize])
        };
        let old = self.asked.replace(text.clone());
        if old != text {
            // The result on screen is still that of the previous text.
            let now = Instant::now();
            let left = self
                .trail
                .borrow_mut()
                .typed(&text, self.has_results(), now);
            self.remember(left);
        }
        if old.is_empty() != text.is_empty() {
            // The field only redraws the letters that changed, and the hint needs to disappear or come back whole.
            // SAFETY: the window is ours, and the null rectangle means all of it.
            unsafe { InvalidateRect(self.edit, std::ptr::null(), 1) };
        }
        self.check_star();
        // SAFETY: the window is ours and the text ends in zero.
        unsafe { SetWindowTextW(self.window, self.caption(&text).as_ptr()) };
        self.name_tab();
        self.stop_sifting();
        let manners = self.manners.get();
        let parts = divide(&text, manners, &Calendar::now(Local::current().habits));
        let extra_order = self.extra_order.borrow().clone();
        // The ones with the same value stay in the order the service hands them over.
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

    /// The name of the window in the taskbar. That of a saved list also says which list it is.
    fn caption(&self, search: &str) -> Vec<u16> {
        let search = search.trim();
        match &self.shelf {
            None => title(search),
            Some(shelf) if search.is_empty() => title(&shelf.name),
            Some(shelf) => title(&format!("{search} - {}", shelf.name)),
        }
    }

    /// Says where there are examples: on the help key or, for someone who removed it, in the menu.
    fn not_understood(&self, term: &str) -> String {
        let key = self.keys.borrow().first(Command::Help);
        let key = key.map(|key| key.short(text().space_bar));
        let line = key.map_or(text().unclear_bare.to_owned(), |key| {
            text().unclear.replace('#', &key)
        });
        line.replace('*', term)
    }

    fn stop_sifting(&self) {
        // SAFETY: the window is ours, and stopping a timer that is not running only makes the call fail.
        unsafe { KillTimer(self.window, FRESH) };
        self.is_due.set(false);
        self.sift.take();
    }

    /// Starts reading the files, if the service found a list no one has sifted yet, or sets the time to read what changed in it.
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
        // With the timer already running it cannot start over, otherwise a disk that never stops changing would never be read.
        if view.has_news && stage != Some(Stage::Going) && !self.is_due.replace(true) {
            let cost = cost.unwrap_or_default().as_millis() as u32;
            let wait = cost.saturating_mul(FRESH_COST).max(FRESH_AFTER);
            // SAFETY: the window is ours.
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
            // SAFETY: the call only leaves a message, and a window that has already closed does not receive it.
            unsafe { PostMessageW(target as HWND, SIFTED, 0, 0) };
        };
        let sift = Sift::start(self.client.helper(), list, over, job, notify);
        self.sift.replace(Some(sift));
    }

    fn sift_again(&self) {
        // SAFETY: the window is ours.
        unsafe { KillTimer(self.window, FRESH) };
        self.is_due.set(false);
        let view = self.client.view();
        if view.has_news && view.serial == self.serial.get() {
            self.start_sift(view.list, Over::News);
        }
    }

    /// Whether the reading that makes this list has not finished yet. The one that only checks what changed does not count, because the previous list stays on screen.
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

    /// What the status bar says while the files are read.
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

    /// What it says about the ones that could not be read.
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
            // Shrinking the list lets go of what was selected at the end of it, and that is not the user changing their mind.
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
        // Each click also brings an answer, and it changes no row.
        let is_same = !is_new && old.list == view.list && old.rows == view.rows;
        if self.has_blank.replace(false) || !is_same || old.status != view.status {
            repaint(self.list);
        }
        self.note();
        self.follow_pane();
    }

    /// Turns the timer of the network folders on or off. With the window minimized no one is going to see what changed in them.
    fn watch_network(&self, is_hidden: bool) {
        let is_on = !is_hidden && self.rounds.has_folders();
        if self.is_watching.replace(is_on) == is_on {
            return;
        }
        // SAFETY: the window is ours.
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

    /// Puts a message in the status bar for a few seconds, or until the user searches or selects something else.
    fn say(&self, line: String) {
        self.hold(line);
        // SAFETY: the window is ours. With a message still on screen, the count starts over.
        unsafe { SetTimer(self.window, QUIET, SAID_FOR, None) };
    }

    /// The same, with no deadline: whoever started something slow says when it is over.
    fn hold(&self, line: String) {
        self.stop_saying();
        self.write_foot(line);
        self.is_saying.set(true);
        self.follow_saying();
    }

    fn stop_saying(&self) {
        if self.is_saying.replace(false) {
            // SAFETY: the window is ours.
            unsafe { KillTimer(self.window, QUIET) };
            self.follow_saying();
        }
    }

    /// Sets the status bar right.
    fn note(&self) {
        let view = self.view.borrow();
        // New shortcuts change the disk, and the list that comes with them would erase the message right away.
        if self.is_saying.get() && view.status == Status::Ready {
            return;
        }
        let many = self.selection.borrow().items.len();
        let now = match view.status {
            // The space of the selected ones comes from the service, right after the click.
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
            // SAFETY: the window is ours and the text ends in zero.
            unsafe { SetWindowTextW(self.foot, wide(&line).as_ptr()) };
            self.noted.replace(line);
        }
    }

    fn need(&self, from: i32, to: i32) {
        let (from, to) = (from.max(0) as u32, to.max(0) as u32 + 1);
        let view = self.seen(self.client.rows(from..to, PATIENCE));
        // Another list has another size and other positions, and that is the business of the notice already on its way.
        if view.serial == self.view.borrow().serial && view.list == self.view.borrow().list {
            self.view.replace(view);
        }
    }

    /// The text of a cell, for whoever does not look at the drawing: screen readers and the tooltip of a cut off name.
    fn fill(&self, item: &mut LVITEMW) {
        let at = item.iItem.max(0) as u32;
        if self.look.get().is_grid() && !self.is_telling.get() {
            if item.mask & LVIF_TEXT != 0 && item.cchTextMax > 0 && !item.pszText.is_null() {
                // SAFETY: the control gives the address of its buffer, which has at least one slot.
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
            // SAFETY: the control gives the address and the size of its buffer.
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

    /// Icon by type, without opening the file: looking at them one by one would wake disks and download things from the cloud.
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
        // SAFETY: the example ends in zero and the structure has the size given.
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
        // Some files have an "extension" that is an arbitrary number. Without a limit, scrolling the whole list would fill the memory with them.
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

    /// Where the arrows start from: the last item touched, if it is selected.
    fn current(&self) -> Option<u32> {
        let selection = self.selection.borrow();
        let focus = selection.focus.filter(|at| selection.items.has(*at));
        focus.or_else(|| self.selected())
    }

    /// Moves through the list without taking the caret out of the search field.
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

    /// Extends the selection from the search field. From then on the list is the one that moves, with the focus on it.
    fn stretch(&self, message: &MSG) {
        self.settle();
        if self.selection.borrow().items.is_empty() {
            return self.walk(message.wParam as VIRTUAL_KEY);
        }
        // SAFETY: the window is ours.
        unsafe { SetFocus(self.list) };
        send(self.list, WM_KEYDOWN, message.wParam, message.lParam);
    }

    /// Sorts by one of the usual columns. Coming from a property, the column starts on its own side, and not on the opposite of what it had.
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

    /// Turns a way of comparing on or off.
    fn compare(&self, manner: Manner) {
        self.manners.set(self.manners.get().toggled(manner));
        self.search();
    }

    /// Replaces what the field says about the size or the date, and leaves the caret ready to continue the search.
    fn limit(&self, what: What, term: &str) {
        let mut text = terms::replaced(&self.asked.borrow(), what, term);
        if !text.is_empty() {
            text.push(' ');
        }
        self.write(&text);
    }

    /// Appends to the field the term that searches inside the files, with the caret between its quotes. If there is one already, the user just goes back to the field.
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

    /// Replaces what is in the search field and leaves the caret at the end. Unlike replacing the text of the control, this can be undone with Ctrl+Z.
    fn write(&self, search: &str) {
        self.focus_search();
        self.rewrite(search);
    }

    /// The same, with the keyboard staying where it is.
    fn rewrite(&self, search: &str) {
        send(self.edit, EM_SETSEL, 0, -1);
        send(self.edit, EM_REPLACESEL, 1, wide(search).as_ptr() as isize);
    }

    /// The search that is in the window, as it would be saved.
    fn favorite(&self) -> Option<Favorite> {
        let search = self.manners.get().spelled(&self.asked.borrow());
        Favorite::new(&search, self.kind.get())
    }

    /// Sets the star according to what is in the window.
    fn check_star(&self) {
        let now = self.favorite().map(|this| {
            let all = favorites::load(SETTINGS).unwrap_or_default();
            all.iter().any(|old| old.is_same(&this))
        });
        if self.star.replace(now) != now {
            // SAFETY: the window is ours and the rectangle lives during the call.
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

    /// Writes a search that came ready made.
    fn write_whole(&self, search: &str) {
        self.manners.set(self.manners.get().before(search));
        self.write(search);
    }

    fn show_search(&self, text: &str, kind: Option<Kind>) {
        let old = self.serial.get();
        self.mark_filter(kind);
        self.write_whole(text);
        // A field that was already empty and stays empty does not say it changed, and then only the filter is new.
        if self.serial.get() == old {
            self.search();
        }
    }

    /// Brings the window to the front. Returns whether it is the one that gets the keyboard, and not another screen open on top, which still waits for an answer.
    fn come_forward(&self) -> bool {
        // SAFETY: the window is ours.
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
        // SAFETY: the window is ours.
        unsafe { SetFocus(self.edit) };
        send(self.edit, EM_SETSEL, 0, -1);
    }

    fn act(&self, action: Action) {
        // With a search on its way, what is on screen still belongs to the previous one.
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
            // The editing happens on the selected row, which may have changed while a menu was open.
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

    /// Tab goes through the search field, the filter bar, the folder tree, the list and the text of the pane. Inside the bar the arrows are what move.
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
        // SAFETY: the window is ours.
        unsafe { SetFocus(stops[(at + step) % stops.len()]) };
    }

    fn has_selected_text(&self) -> bool {
        let range = send(self.edit, EM_GETSEL, 0, 0) as u32;
        range & 0xFFFF != range >> 16
    }

    /// In the text of the pane Windows takes care of the arrows and of what is marked. The item shortcuts are left out, so that a Delete there does not erase the file.
    fn pane_key(&self, message: &MSG) -> bool {
        let Some(pressed) = pressed(message) else {
            return false;
        };
        let is_ctrl = pressed.ctrl && !pressed.alt && !pressed.shift;
        match pressed.key {
            VK_TAB if !pressed.ctrl && !pressed.alt => self.next_stop(message.hwnd, pressed.shift),
            // SAFETY: the window is ours.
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

    /// A command from the keyboard. An action with nothing selected takes the first of the list, and the action is what decides that.
    fn press(&self, command: Command) {
        if matches!(command, Command::Act(_)) || self.state(command).0 {
            self.run(command);
        } else {
            warn_if(true);
        }
    }

    /// Shortcuts that work anywhere in the window. Returns whether the key has already been handled.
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
            // Starting to type with the list in focus continues the search.
            // SAFETY: the window is ours.
            unsafe { SetFocus(self.edit) };
            send(self.edit, EM_SETSEL, i32::MAX as usize, i32::MAX as isize);
            send(self.edit, WM_CHAR, message.wParam, message.lParam);
            return true;
        }
        // What is left are Enter, Tab and space, with which the tree would only make noise.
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
        // The "More" button opens the list of filters.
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
            // AltGr arrives as Ctrl+Alt and is used for typing, not for shortcuts.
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
                // SAFETY: the window is ours and the text is constant.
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

/// The key that has just gone down, with the modifier keys held along with it.
fn pressed(message: &MSG) -> Option<HotKey> {
    matches!(message.message, WM_KEYDOWN | WM_SYSKEYDOWN).then(|| HotKey {
        ctrl: is_down(VK_CONTROL),
        alt: is_down(VK_MENU),
        shift: is_down(VK_SHIFT),
        key: message.wParam as VIRTUAL_KEY,
    })
}

/// The point that came in a mouse message.
fn unpacked(l: LPARAM) -> POINT {
    POINT {
        x: l as i16 as i32,
        y: (l >> 16) as i16 as i32,
    }
}

fn packed(at: POINT) -> LPARAM {
    (at.y as u16 as isize) << 16 | at.x as u16 as isize
}

/// The parts of the search field.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Spot {
    Past,
    Star,
    Text,
    Outside,
}

impl Spot {
    /// Only the buttons respond to the mouse.
    fn button(self) -> Self {
        match self {
            Self::Past | Self::Star => self,
            Self::Text | Self::Outside => Self::Outside,
        }
    }
}

/// The color of the symbol of a button in the field. The filled star stays amber with the mouse on it, except in high contrast, where amber is the very color of the lit background.
fn lit(p: &Palette, color: COLORREF, is_hot: bool) -> COLORREF {
    if is_hot && (color != p.accent || p.is_system) {
        p.on_chosen
    } else {
        color
    }
}

/// With no star showing, its place is part of the text.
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

/// Whether the point that came in a mouse message is in the area.
fn is_inside(area: &RECT, l: LPARAM) -> bool {
    let POINT { x, y } = unpacked(l);
    (area.left..area.right).contains(&x) && (area.top..area.bottom).contains(&y)
}

fn client_area(window: HWND) -> RECT {
    let mut area = RECT::default();
    // SAFETY: the structure is only filled in.
    unsafe { GetClientRect(window, &mut area) };
    area
}

/// The bottom line: how many items the search found, how much they take up and how many folders were left out. Without that last part, a file that does not show up would seem not to exist.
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

/// What is turned on for the whole search goes at the end of the line. Someone who forgot to turn it off needs to see why a file does not show up.
fn with_manners(t: &Text, mut line: String, manners: Manners) -> String {
    for manner in manners.each() {
        line += &format!(" · {}", t.manners_on[manner as usize]);
    }
    line
}

/// How many files have been read, or that the reading stopped. Reading again only what changed needs no message.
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

/// What could not be read. Without this, a file without permission would seem not to have the text.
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

/// The bottom line with several items selected.
fn summary_of_chosen(local: &Local, many: u32, total: u32, space: u64) -> String {
    let line = text()
        .chosen
        .replace('*', &local.count(many as u64))
        .replace('#', &local.count(total as u64));
    format!("{line} · {}", local.size(space))
}

/// What the status bar says when the shortcuts are ready.
fn linked(t: &Text, local: &Local, count: usize) -> String {
    if count == 1 {
        t.linked.to_owned()
    } else {
        t.linked_many.replace('*', &local.count(count as u64))
    }
}

/// What the status bar says when the list is in the file.
fn exported(t: &Text, local: &Local, count: usize) -> String {
    if count == 1 {
        t.exported.to_owned()
    } else {
        t.exported_many.replace('*', &local.count(count as u64))
    }
}

/// Converts the byte ranges of the name into UTF-16 positions, which is how the text is drawn.
fn in_units(name: &[u8], marks: &[Range<usize>]) -> Vec<Range<usize>> {
    let place = |at: usize| to_utf16(&name[..at]).len();
    marks.iter().map(|m| place(m.start)..place(m.end)).collect()
}

/// Copies what fits and ends in zero, without leaving half an emoji at the end.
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

/// Clicking the same column again reverses it. Size and date start with the largest and the newest, which is what people look for.
fn next_order(now: (Order, bool), clicked: Order) -> (Order, bool) {
    if now.0 == clicked {
        (clicked, !now.1)
    } else {
        (clicked, clicked.starts_descending())
    }
}

/// `step` is how many items there are from one line to the next: one in the list, a row in the grid.
fn next_place(now: Option<u32>, key: VIRTUAL_KEY, step: u32, page: u32, total: u32) -> u32 {
    let last = total.saturating_sub(1);
    let Some(now) = now else { return 0 };
    let by = match key {
        VK_DOWN | VK_UP => step,
        _ => page,
    };
    let is_down = matches!(key, VK_DOWN | VK_NEXT);
    // On the first and last row there is nowhere to go, and jumping to the end would change columns.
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
    fn empty_saved_list_does_not_mention_the_disks() {
        for t in snout::text::BOTH {
            assert_eq!(empty_line(t, false, " "), t.nothing_there);
            assert_eq!(empty_line(t, false, "praia"), t.nothing);
            assert_eq!(empty_line(t, true, ""), t.nothing);
        }
    }

    #[test]
    fn click_on_a_column_reverses_or_switches() {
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
    fn new_window_does_not_cover_the_front_one() {
        let rect = |[left, top, right, bottom]: [i32; 4]| RECT {
            left,
            top,
            right,
            bottom,
        };
        let screen = rect([0, 0, 1920, 1040]);
        let next = |front| cascade(rect(front), 32, screen);
        assert_eq!(next([100, 100, 1200, 760]), [132, 132, 1232, 792]);
        // With no room below or to the side, it goes back to the start of the screen in that direction.
        assert_eq!(next([100, 360, 1200, 1020]), [132, 0, 1232, 660]);
        assert_eq!(next([800, 100, 1900, 760]), [0, 132, 1100, 792]);
        // On a monitor to the left of the primary one, it stays on it.
        let left = rect([-1920, 0, 0, 1040]);
        let front = rect([-1110, 390, -10, 1040]);
        assert_eq!(cascade(front, 32, left), [-1920, 0, -820, 650]);
    }

    #[test]
    fn arrows_stop_at_the_ends() {
        assert_eq!(next_place(None, VK_DOWN, 1, 10, 100), 0);
        assert_eq!(next_place(Some(0), VK_UP, 1, 10, 100), 0);
        assert_eq!(next_place(Some(0), VK_DOWN, 1, 10, 100), 1);
        assert_eq!(next_place(Some(95), VK_NEXT, 1, 10, 100), 99);
        assert_eq!(next_place(Some(5), VK_PRIOR, 1, 10, 100), 0);
        assert_eq!(next_place(Some(50), VK_DOWN, 1, 10, 3), 2);
    }

    /// Four columns and ten items: the last row has only two.
    #[test]
    fn arrows_in_the_grid_stay_in_the_same_column() {
        let next = |now, key| next_place(Some(now), key, 4, 8, 10);
        assert_eq!(next(1, VK_DOWN), 5);
        assert_eq!(next(5, VK_UP), 1);
        assert_eq!(next(2, VK_UP), 2);
        assert_eq!(next(9, VK_DOWN), 9);
        assert_eq!(next(8, VK_NEXT), 8);
        // There is no one below in this column, and the last one is the closest.
        assert_eq!(next(7, VK_DOWN), 9);
        assert_eq!(next(6, VK_PRIOR), 2);
        assert_eq!(next(9, VK_PRIOR), 1);
    }
    #[test]
    fn utf16_highlight_counts_letters_and_emoji() {
        let name = "ação🎉x";
        let at = |part: &str| {
            let start = name.find(part).unwrap();
            start..start + part.len()
        };
        let marks = in_units(name.as_bytes(), &[at("çã"), at("🎉"), at("x")]);
        assert_eq!(marks, [1..3, 4..6, 6..7]);
    }

    #[test]
    fn click_on_the_field_arrow_is_recognized() {
        let area = RECT {
            left: 100,
            top: 4,
            right: 138,
            bottom: 42,
        };
        let at = |x: i16, y: i16| ((y as u16 as isize) << 16) | x as u16 as isize;
        assert!(is_inside(&area, at(100, 4)) && is_inside(&area, at(137, 41)));
        assert!(!is_inside(&area, at(138, 20)) && !is_inside(&area, at(120, 42)));
        // With the mouse captured and outside the window, the positions are negative.
        assert!(!is_inside(&area, at(-120, 20)) && !is_inside(&area, at(120, -20)));
    }

    #[test]
    fn only_the_field_buttons_light_up_under_the_mouse() {
        assert_eq!(Spot::Past.button(), Spot::Past);
        assert_eq!(Spot::Star.button(), Spot::Star);
        assert_eq!(Spot::Text.button(), Spot::Outside);
        for p in [theme::DARK, theme::LIGHT] {
            assert_eq!(lit(&p, p.muted, false), p.muted);
            assert_eq!(lit(&p, p.muted, true), p.on_chosen);
            // The star of a saved search cannot look unlit just because the mouse passed over.
            assert_eq!(lit(&p, p.accent, true), p.accent);
        }
        let high = Palette {
            is_system: true,
            ..theme::DARK
        };
        assert_eq!(lit(&high, high.accent, true), high.on_chosen);
    }

    #[test]
    fn whole_field_is_for_typing_except_the_arrow_and_star() {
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
    fn status_bar_counts_the_items_and_the_space() {
        let local = Local::current();
        let (one, many) = (text().item, text().items);
        assert_eq!(summary(local, 0, 0, 0), format!("0 {many}"));
        assert_eq!(summary(local, 1, 512, 0), format!("1 {one} · 512 B"));
        assert_eq!(summary(local, 20, 0, 0), format!("20 {many} · 0 B"));
        // The folders left out show up even when nothing was found, which is when they matter most.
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
    fn status_bar_reminds_what_is_turned_on() {
        for t in snout::text::BOTH {
            let line = |manners| with_manners(t, "3".into(), manners);
            assert_eq!(line(Manners::NONE), "3");
            let some = Manners::NONE.toggled(Manner::Regex).toggled(Manner::Case);
            let [case, .., regex] = t.manners_on;
            assert_eq!(line(some), format!("3 · {case} · {regex}"));
        }
    }

    #[test]
    fn status_bar_says_how_many_files_were_read() {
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
    fn status_bar_counts_the_shortcuts_created() {
        for t in snout::text::BOTH {
            assert_eq!(linked(t, Local::current(), 1), t.linked);
            let many = linked(t, Local::current(), 12);
            assert!(many.starts_with("12 ") && !many.contains('*'), "{many}");
        }
    }

    #[test]
    fn cut_text_does_not_split_an_emoji() {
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
