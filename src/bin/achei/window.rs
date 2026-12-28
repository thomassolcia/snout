//! A janela: um campo de busca, a lista e uma linha de situação, todos controles do próprio Windows.
//!
//! A lista é virtual. O controle só sabe quantas linhas existem e pergunta o texto das que estão na tela, então a janela guarda no máximo algumas centenas delas, seja qual for o tamanho do resultado.

use crate::actions::{self, Action};
use crate::format;
use achei::client::{Client, Status, View};
use achei::fold::to_utf16;
use achei::pipe::wide;
use achei::protocol::{MAX_TEXT, PIPE, Row, Search};
use achei::search::Order;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io;
use std::sync::Arc;
use std::time::Duration;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    COLOR_WINDOW, CreateFontIndirectW, DeleteObject, HFONT, InvalidateRect,
};
use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL};
use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, SystemParametersInfoForDpi};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::{
    SHACF_AUTOAPPEND_FORCE_OFF, SHACF_AUTOSUGGEST_FORCE_OFF, SHAutoComplete, SHFILEINFOW,
    SHGFI_SMALLICON, SHGFI_SYSICONINDEX, SHGFI_USEFILEATTRIBUTES, SHGetFileInfoW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::w;

const CLASS: windows_sys::core::PCWSTR = w!("achei_janela");
/// Chegou resultado novo da thread que fala com o serviço.
const ARRIVED: u32 = WM_APP + 1;
/// Alguém abriu o achei com ele já aberto.
const CALLED: u32 = WM_APP + 2;
/// Quanto a lista espera pelas linhas ao rolar. Passou disso, elas aparecem em branco e são preenchidas quando chegarem.
const PATIENCE: Duration = Duration::from_millis(50);

const COLUMNS: [(&str, i32, Order); 4] = [
    ("Nome", 330, Order::Name),
    ("Pasta", 430, Order::Path),
    ("Tamanho", 90, Order::Size),
    ("Modificado", 130, Order::Modified),
];

const MENU: [(&str, Action); 4] = [
    ("Abrir\tEnter", Action::Open),
    ("Mostrar na pasta\tCtrl+Enter", Action::Reveal),
    ("Copiar\tCtrl+C", Action::Copy),
    ("Copiar caminho\tCtrl+Shift+C", Action::CopyPath),
];

struct App {
    window: HWND,
    edit: HWND,
    list: HWND,
    bar: HWND,
    client: Client,
    view: RefCell<Arc<View>>,
    /// Número da busca mais recente. Enquanto o resultado dela não chega, a lista mostra a anterior.
    serial: Cell<u64>,
    order: Cell<(Order, bool)>,
    /// O item escolhido, e não só a posição: a lista muda sozinha, e abrir o que passou a ocupar o lugar seria um desastre.
    chosen: RefCell<Option<(u32, Row)>>,
    /// Alguém já escolheu um item nesta busca. Se ele sumir do disco, Enter não pode cair no primeiro da lista.
    picked: Cell<bool>,
    /// Posição na lista de ícones do sistema, por extensão.
    icons: RefCell<HashMap<Vec<u8>, i32>>,
    fonts: Cell<[HFONT; 2]>,
    dpi: Cell<u32>,
}

fn send(window: HWND, message: u32, w: usize, l: isize) -> isize {
    // SAFETY: quem chama passa uma mensagem cujos parâmetros valem durante a chamada.
    unsafe { SendMessageW(window, message, w, l) }
}

fn is_down(key: VIRTUAL_KEY) -> bool {
    // SAFETY: a chamada só consulta o teclado.
    unsafe { GetKeyState(key as i32) < 0 }
}

pub fn run() -> io::Result<()> {
    // SAFETY: chamadas comuns da interface do Windows, todas na thread principal. Os textos de `w!` são constantes.
    unsafe {
        let old = FindWindowW(CLASS, std::ptr::null());
        if !old.is_null() {
            SetForegroundWindow(old);
            PostMessageW(old, CALLED, 0, 0);
            return Ok(());
        }
        // A lista de ícones do sistema precisa do COM.
        CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        let controls = INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_LISTVIEW_CLASSES | ICC_BAR_CLASSES,
        };
        InitCommonControlsEx(&controls);
        let instance = GetModuleHandleW(std::ptr::null());
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            hIcon: LoadIconW(std::ptr::null_mut(), IDI_APPLICATION),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            hbrBackground: (COLOR_WINDOW + 1) as usize as _,
            lpszClassName: CLASS,
            ..Default::default()
        };
        if RegisterClassExW(&class) == 0 {
            return Err(io::Error::last_os_error());
        }
        let window = CreateWindowExW(
            0,
            CLASS,
            w!("achei"),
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
        let edit = child(
            w!("EDIT"),
            WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32,
            1,
        );
        let list = child(
            WC_LISTVIEWW,
            WS_TABSTOP
                | LVS_REPORT
                | LVS_OWNERDATA
                | LVS_SINGLESEL
                | LVS_SHOWSELALWAYS
                | LVS_SHAREIMAGELISTS,
            2,
        );
        let bar = child(STATUSCLASSNAMEW, SBARS_SIZEGRIP, 3);
        if edit.is_null() || list.is_null() || bar.is_null() {
            return Err(io::Error::last_os_error());
        }
        let target = window as isize;
        let app = Box::leak(Box::new(App {
            window,
            edit,
            list,
            bar,
            client: Client::start(PIPE.to_owned(), move || {
                PostMessageW(target as HWND, ARRIVED, 0, 0);
            }),
            view: RefCell::default(),
            serial: Cell::new(1),
            order: Cell::new((Order::Name, false)),
            chosen: RefCell::new(None),
            picked: Cell::new(false),
            icons: RefCell::default(),
            fonts: Cell::new([std::ptr::null_mut(); 2]),
            dpi: Cell::new(GetDpiForWindow(window)),
        }));
        app.prepare();
        SetWindowLongPtrW(window, GWLP_USERDATA, (&raw const *app) as isize);
        let size = |n: i32| app.scale(n);
        SetWindowPos(
            window,
            std::ptr::null_mut(),
            0,
            0,
            size(1040),
            size(620),
            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
        ShowWindow(window, SW_SHOWNORMAL);
        app.arrange();
        app.arrived();
        SetFocus(edit);

        let mut message = MSG::default();
        while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
            if !app.key(&message) {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
    Ok(())
}

unsafe extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: o endereço guardado é o de um `App` que nunca é liberado. Antes de ele existir, o valor é nulo. As estruturas de WM_NOTIFY são do tipo que o código do aviso diz.
    unsafe {
        let app = (GetWindowLongPtrW(window, GWLP_USERDATA) as *const App).as_ref();
        if let Some(app) = app
            && let Some(result) = app.handle(message, w, l)
        {
            return result;
        }
        if message == WM_DESTROY {
            PostQuitMessage(0);
            return 0;
        }
        DefWindowProcW(window, message, w, l)
    }
}

impl App {
    fn scale(&self, n: i32) -> i32 {
        n * self.dpi.get() as i32 / 96
    }

    fn prepare(&self) {
        let style = LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER | LVS_EX_LABELTIP;
        send(
            self.list,
            LVM_SETEXTENDEDLISTVIEWSTYLE,
            style as usize,
            style as isize,
        );
        // SAFETY: os textos são constantes e as janelas são nossas.
        unsafe {
            SetWindowTheme(self.list, w!("Explorer"), std::ptr::null());
            // Desliga as sugestões, mas de quebra faz o Ctrl+Backspace apagar uma palavra em vez de escrever um quadradinho.
            SHAutoComplete(
                self.edit,
                SHACF_AUTOSUGGEST_FORCE_OFF | SHACF_AUTOAPPEND_FORCE_OFF,
            );
        }
        let hint = wide("Buscar arquivos e pastas");
        send(self.edit, EM_SETCUEBANNER, 1, hint.as_ptr() as isize);
        send(self.edit, EM_SETLIMITTEXT, MAX_TEXT / 4, 0);
        for (i, (title, width, order)) in COLUMNS.iter().enumerate() {
            let mut title = wide(title);
            let column = LVCOLUMNW {
                mask: LVCF_TEXT | LVCF_WIDTH | LVCF_FMT,
                fmt: if *order == Order::Size {
                    LVCFMT_RIGHT
                } else {
                    LVCFMT_LEFT
                },
                cx: self.scale(*width),
                pszText: title.as_mut_ptr(),
                ..Default::default()
            };
            send(
                self.list,
                LVM_INSERTCOLUMNW,
                i,
                (&raw const column) as isize,
            );
        }
        self.mark_order();
        self.set_fonts();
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
        send(
            self.list,
            LVM_SETIMAGELIST,
            LVSIL_SMALL as usize,
            images as isize,
        );
    }

    /// Usa a letra que a pessoa escolheu no Windows, um pouco maior no campo de busca.
    fn set_fonts(&self) {
        let mut metrics = NONCLIENTMETRICSW {
            cbSize: size_of::<NONCLIENTMETRICSW>() as u32,
            ..Default::default()
        };
        // SAFETY: a estrutura tem o tamanho informado, e as fontes antigas só são apagadas depois de trocadas.
        unsafe {
            SystemParametersInfoForDpi(
                SPI_GETNONCLIENTMETRICS,
                metrics.cbSize,
                (&raw mut metrics).cast(),
                0,
                self.dpi.get(),
            );
            let mut font = metrics.lfMessageFont;
            let small = CreateFontIndirectW(&font);
            font.lfHeight = font.lfHeight * 5 / 4;
            let big = CreateFontIndirectW(&font);
            let old = self.fonts.replace([small, big]);
            for (window, font) in [(self.list, small), (self.bar, small), (self.edit, big)] {
                send(window, WM_SETFONT, font as usize, 1);
            }
            for font in old.into_iter().filter(|f| !f.is_null()) {
                DeleteObject(font);
            }
        }
    }

    fn arrange(&self) {
        let mut area = RECT::default();
        let mut bar = RECT::default();
        send(self.bar, WM_SIZE, 0, 0);
        // SAFETY: as janelas são nossas e as estruturas só são preenchidas.
        unsafe {
            GetClientRect(self.window, &mut area);
            GetWindowRect(self.bar, &mut bar);
            let (gap, tall) = (self.scale(8), self.scale(28));
            let top = tall + gap * 2;
            let bottom = area.bottom - (bar.bottom - bar.top);
            MoveWindow(self.edit, gap, gap, area.right - gap * 2, tall, 1);
            MoveWindow(self.list, 0, top, area.right, (bottom - top).max(0), 1);
        }
    }

    fn handle(&self, message: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        match message {
            ARRIVED => self.arrived(),
            CALLED => {
                // SAFETY: a janela é nossa.
                unsafe {
                    if IsIconic(self.window) != 0 {
                        ShowWindow(self.window, SW_RESTORE);
                    }
                    SetForegroundWindow(self.window);
                }
                self.focus_search();
            }
            WM_SIZE => {
                let is_hidden = w as u32 == SIZE_MINIMIZED;
                self.client.pause(is_hidden);
                if !is_hidden {
                    self.arrange();
                }
            }
            WM_SETFOCUS => {
                // SAFETY: a janela é nossa.
                unsafe { SetFocus(self.edit) };
            }
            WM_COMMAND if l == self.edit as isize && (w >> 16) as u32 == EN_CHANGE => self.search(),
            WM_DPICHANGED => {
                let old = self.dpi.replace((w & 0xFFFF) as u32) as i32;
                for i in 0..COLUMNS.len() {
                    let width = send(self.list, LVM_GETCOLUMNWIDTH, i, 0) as i32;
                    let width = width * self.dpi.get() as i32 / old.max(1);
                    send(self.list, LVM_SETCOLUMNWIDTH, i, width as isize);
                }
                self.set_fonts();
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
    unsafe fn notice(&self, l: LPARAM) -> Option<LRESULT> {
        // SAFETY: todo aviso começa por um NMHDR, e o código dele diz qual é a estrutura inteira.
        unsafe {
            let header = &*(l as *const NMHDR);
            if header.hwndFrom != self.list {
                return None;
            }
            match header.code {
                LVN_GETDISPINFOW => self.fill(&mut (*(l as *mut NMLVDISPINFOW)).item),
                LVN_ODCACHEHINT => {
                    let hint = &*(l as *const NMLVCACHEHINT);
                    self.need(hint.iFrom, hint.iTo);
                }
                LVN_ITEMCHANGED => {
                    let change = &*(l as *const NMLISTVIEW);
                    if change.uNewState & LVIS_SELECTED != 0 && change.iItem >= 0 {
                        self.choose(change.iItem as u32);
                    } else if self.selected().is_none() {
                        self.chosen.replace(None);
                    }
                }
                LVN_COLUMNCLICK => self.reorder((*(l as *const NMLISTVIEW)).iSubItem as usize),
                NM_DBLCLK => {
                    if (*(l as *const NMITEMACTIVATE)).iItem >= 0 {
                        self.act(Action::Open);
                    }
                }
                NM_RCLICK => {
                    if (*(l as *const NMITEMACTIVATE)).iItem >= 0 {
                        self.menu(None);
                    }
                }
                LVN_GETEMPTYMARKUP => {
                    let empty = &mut *(l as *mut NMLVEMPTYMARKUP);
                    empty.dwFlags = EMF_CENTERED;
                    copy_text(self.explanation(), &mut empty.szMarkup);
                    return Some(1);
                }
                _ => return None,
            }
        }
        Some(0)
    }

    /// Por que a lista está vazia.
    fn explanation(&self) -> &'static str {
        match self.view.borrow().status {
            Status::Starting => "",
            Status::Offline => "O serviço do achei não está rodando.",
            Status::Busy => "Lendo os discos…",
            Status::Ready => "Nada encontrado.",
        }
    }

    fn search(&self) {
        // SAFETY: o buffer tem o tamanho informado, contando o zero do fim.
        let text = unsafe {
            let mut units = vec![0; GetWindowTextLengthW(self.edit) as usize + 1];
            let len = GetWindowTextW(self.edit, units.as_mut_ptr(), units.len() as i32);
            String::from_utf16_lossy(&units[..len as usize])
        };
        let (order, descending) = self.order.get();
        self.serial.set(self.client.search(Search {
            text,
            order,
            descending,
        }));
    }

    fn arrived(&self) {
        let view = self.client.view();
        let old = self.view.replace(view.clone());
        let is_new = old.serial != view.serial;
        if is_new || old.total != view.total || old.status != view.status {
            let keep = if is_new {
                0
            } else {
                LVSICF_NOSCROLL | LVSICF_NOINVALIDATEALL
            };
            send(
                self.list,
                LVM_SETITEMCOUNT,
                view.total as usize,
                keep as isize,
            );
        }
        if is_new {
            self.select(None);
            self.picked.set(false);
            if view.total > 0 {
                send(self.list, LVM_ENSUREVISIBLE, 0, 0);
            }
        } else {
            let chosen = self.chosen.borrow().clone();
            if let Some((at, row)) = chosen {
                let now = view.find(at, &row);
                // Fora do pedaço que chegou não dá para saber onde o item foi parar, e só a rolagem para longe causa isso.
                if now != Some(at) && (now.is_some() || view.row(at).is_some()) {
                    self.select(now);
                }
            }
        }
        // SAFETY: a janela é nossa, e o retângulo nulo quer dizer ela toda.
        unsafe { InvalidateRect(self.list, std::ptr::null(), 0) };
        let text = match view.status {
            Status::Ready if view.total == 1 => "1 item".to_owned(),
            Status::Ready => format!("{} itens", format::count(view.total as u64)),
            _ => self.explanation().to_owned(),
        };
        send(self.bar, SB_SETTEXTW, 0, wide(&text).as_ptr() as isize);
    }

    fn need(&self, from: i32, to: i32) {
        let (from, to) = (from.max(0) as u32, to.max(0) as u32 + 1);
        let view = self.client.rows(from..to, PATIENCE);
        // Um resultado de outra busca muda o tamanho da lista, e isso é assunto do aviso que já está a caminho.
        if view.serial == self.view.borrow().serial && view.total == self.view.borrow().total {
            self.view.replace(view);
        }
    }

    fn fill(&self, item: &mut LVITEMW) {
        let at = item.iItem.max(0) as u32;
        if self.view.borrow().row(at).is_none() {
            self.need(item.iItem, item.iItem);
        }
        let view = self.view.borrow();
        let row = view.row(at);
        if item.mask & LVIF_TEXT != 0 && item.cchTextMax > 0 && !item.pszText.is_null() {
            // SAFETY: o controle informa o endereço e o tamanho do buffer dele.
            let out =
                unsafe { std::slice::from_raw_parts_mut(item.pszText, item.cchTextMax as usize) };
            let text = |bytes: &[u8]| to_utf16(bytes);
            let units = match (row, item.iSubItem) {
                (Some(row), 0) => text(&row.name),
                (Some(row), 1) => text(&row.folder),
                (Some(row), 2) => text(format::size(row.size).as_bytes()),
                (Some(row), 3) => text(format::date(row.modified).as_bytes()),
                _ => Vec::new(),
            };
            copy_units(&units, out);
        }
        if item.mask & LVIF_IMAGE != 0
            && let Some(row) = row
        {
            item.iImage = self.icon(row);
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

    fn choose(&self, at: u32) {
        if self.view.borrow().row(at).is_none() {
            self.need(at as i32, at as i32);
        }
        let row = self.view.borrow().row(at).cloned();
        self.picked.set(true);
        self.chosen.replace(row.map(|row| (at, row)));
    }

    fn select(&self, at: Option<u32>) {
        let mask = LVIS_SELECTED | LVIS_FOCUSED;
        let mut item = LVITEMW {
            stateMask: mask,
            ..Default::default()
        };
        // Posição -1 vale para todos os itens.
        send(
            self.list,
            LVM_SETITEMSTATE,
            usize::MAX,
            (&raw const item) as isize,
        );
        self.chosen.replace(None);
        if let Some(at) = at {
            item.state = mask;
            send(
                self.list,
                LVM_SETITEMSTATE,
                at as usize,
                (&raw const item) as isize,
            );
        }
    }

    /// Anda na lista sem tirar o cursor do campo de busca.
    fn walk(&self, key: VIRTUAL_KEY) {
        let total = self.view.borrow().total;
        if total == 0 {
            return;
        }
        let page = send(self.list, LVM_GETCOUNTPERPAGE, 0, 0).max(1) as u32;
        let to = next_place(self.selected(), key, page, total);
        self.select(Some(to));
        send(self.list, LVM_ENSUREVISIBLE, to as usize, 0);
    }

    fn reorder(&self, column: usize) {
        let Some((_, _, order)) = COLUMNS.get(column) else {
            return;
        };
        self.order.set(next_order(self.order.get(), *order));
        self.mark_order();
        self.search();
    }

    /// Desenha a seta no título da coluna que ordena a lista.
    fn mark_order(&self) {
        let header = send(self.list, LVM_GETHEADER, 0, 0) as HWND;
        let (current, descending) = self.order.get();
        for (i, (_, _, order)) in COLUMNS.iter().enumerate() {
            let mut item = HDITEMW {
                mask: HDI_FORMAT,
                ..Default::default()
            };
            send(header, HDM_GETITEMW, i, (&raw mut item) as isize);
            item.fmt &= !(HDF_SORTUP | HDF_SORTDOWN);
            if *order == current {
                item.fmt |= if descending { HDF_SORTDOWN } else { HDF_SORTUP };
            }
            send(header, HDM_SETITEMW, i, (&raw const item) as isize);
        }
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
        if !self.picked.get() && self.view.borrow().total > 0 {
            self.select(Some(0));
        }
        let chosen = self.chosen.borrow().clone();
        if let Some((_, row)) = chosen {
            self.perform(action, &row);
        }
    }

    fn perform(&self, action: Action, row: &Row) {
        if actions::run(action, row, self.window).is_err() {
            // SAFETY: a chamada só toca um som.
            unsafe { MessageBeep(MB_ICONWARNING) };
        }
    }

    /// Menu do item escolhido, no lugar do clique ou, pelo teclado, ao lado do item.
    fn menu(&self, place: Option<POINT>) {
        // A lista continua se atualizando com o menu aberto. O que vale é o item em que ele foi aberto.
        let chosen = self.chosen.borrow().clone();
        let Some((_, row)) = chosen else { return };
        // SAFETY: o menu é criado, usado e destruído aqui, e os textos vivem durante as chamadas.
        unsafe {
            let mut at = POINT::default();
            match place {
                Some(place) => at = place,
                None => _ = GetCursorPos(&mut at),
            }
            let menu = CreatePopupMenu();
            for (i, (text, _)) in MENU.iter().enumerate() {
                if i == 2 {
                    AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
                }
                AppendMenuW(menu, MF_STRING, i + 1, wide(text).as_ptr());
            }
            SetMenuDefaultItem(menu, 1, 0);
            let flags = TPM_RETURNCMD | TPM_RIGHTBUTTON;
            let picked = TrackPopupMenuEx(menu, flags, at.x, at.y, self.window, std::ptr::null());
            DestroyMenu(menu);
            if let Some((_, action)) = (picked as usize).checked_sub(1).and_then(|i| MENU.get(i)) {
                self.perform(*action, &row);
            }
        }
    }

    fn menu_by_key(&self) {
        let Some(at) = self.selected() else { return };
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
        let mut place = POINT {
            x: area.left,
            y: area.bottom,
        };
        // SAFETY: a janela é nossa e o ponto só é convertido.
        unsafe { windows_sys::Win32::Graphics::Gdi::ClientToScreen(self.list, &mut place) };
        self.menu(Some(place));
    }

    fn has_selected_text(&self) -> bool {
        let range = send(self.edit, EM_GETSEL, 0, 0) as u32;
        range & 0xFFFF != range >> 16
    }

    /// Atalhos que valem em qualquer lugar da janela. Devolve se a tecla já foi atendida.
    fn key(&self, message: &MSG) -> bool {
        let in_edit = message.hwnd == self.edit;
        if !in_edit && message.hwnd != self.list {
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
        if message.message != WM_KEYDOWN {
            return false;
        }
        let (ctrl, shift) = (is_down(VK_CONTROL), is_down(VK_SHIFT));
        // AltGr chega como Ctrl+Alt e serve para digitar, não para atalho.
        if ctrl && is_down(VK_MENU) {
            return false;
        }
        match message.wParam as VIRTUAL_KEY {
            VK_RETURN if ctrl => self.act(Action::Reveal),
            VK_RETURN => self.act(Action::Open),
            VK_C if ctrl && shift => self.act(Action::CopyPath),
            VK_C if ctrl && !(in_edit && self.has_selected_text()) => self.act(Action::Copy),
            VK_F if ctrl => self.focus_search(),
            VK_DOWN | VK_UP | VK_NEXT | VK_PRIOR if in_edit && !ctrl && !shift => {
                self.walk(message.wParam as VIRTUAL_KEY);
            }
            VK_APPS => self.menu_by_key(),
            VK_TAB => {
                let to = if in_edit { self.list } else { self.edit };
                // SAFETY: a janela é nossa.
                unsafe { SetFocus(to) };
            }
            VK_ESCAPE => {
                // SAFETY: a janela é nossa e o texto é constante.
                unsafe {
                    if GetWindowTextLengthW(self.edit) > 0 {
                        SetWindowTextW(self.edit, w!(""));
                        SetFocus(self.edit);
                    } else {
                        DestroyWindow(self.window);
                    }
                }
            }
            _ => return false,
        }
        true
    }
}

fn copy_text(text: &str, out: &mut [u16]) {
    copy_units(&to_utf16(text.as_bytes()), out);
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
        (clicked, matches!(clicked, Order::Size | Order::Modified))
    }
}

fn next_place(now: Option<u32>, key: VIRTUAL_KEY, page: u32, total: u32) -> u32 {
    let last = total.saturating_sub(1);
    let Some(now) = now else { return 0 };
    match key {
        VK_DOWN => now.saturating_add(1),
        VK_UP => now.saturating_sub(1),
        VK_NEXT => now.saturating_add(page),
        _ => now.saturating_sub(page),
    }
    .min(last)
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn setas_param_nas_pontas() {
        assert_eq!(next_place(None, VK_DOWN, 10, 100), 0);
        assert_eq!(next_place(Some(0), VK_UP, 10, 100), 0);
        assert_eq!(next_place(Some(0), VK_DOWN, 10, 100), 1);
        assert_eq!(next_place(Some(95), VK_NEXT, 10, 100), 99);
        assert_eq!(next_place(Some(5), VK_PRIOR, 10, 100), 0);
        assert_eq!(next_place(Some(50), VK_DOWN, 10, 3), 2);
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
