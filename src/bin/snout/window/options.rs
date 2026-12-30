//! A tela de opções.
//!
//! Não há um botão de confirmar: cada mudança já vale, e a janela de busca atrás mostra o efeito na hora.

use super::menu::Command;
use super::{App, is_down, send, shows_focus};
use crate::excluded::{self, Added};
use snout::fold::to_utf16;
use snout::hotkey::{self, Flaw, HotKey};
use snout::paint::{self, ICON, Ink};
use snout::panel::{self, explain};
use snout::pipe::wide;
use snout::process::Process;
use snout::setup::SETTINGS;
use snout::text::{Text, plain, text};
use snout::theme::Palette;
use std::cell::{Cell, RefCell};
use std::io;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontIndirectW, DC_BRUSH, DEFAULT_CHARSET, DeleteObject, EndPaint,
    GetStockObject, HDC, HFONT, LOGFONTW, PAINTSTRUCT, RDW_ALLCHILDREN, RDW_ERASE, RDW_INVALIDATE,
    RedrawWindow, SelectObject, SetBkColor, SetDCBrushColor, SetTextColor,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemServices::{SS_CENTERIMAGE, SS_NOPREFIX};
use windows_sys::Win32::System::Threading::INFINITE;
use windows_sys::Win32::UI::Controls::{
    CDDS_PREERASE, CDDS_PREPAINT, CDIS_HOT, CDIS_SELECTED, CDRF_DODEFAULT, CDRF_SKIPDEFAULT,
    DRAWITEMSTRUCT, NM_CUSTOMDRAW, NMCUSTOMDRAW, NMHDR, ODS_FOCUS, ODS_SELECTED,
};
use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, SystemParametersInfoForDpi};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::{PCWSTR, w};

const CLASS: PCWSTR = w!("snout_options");
const STYLE: WINDOW_STYLE = WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN;

/// Medidas em pixels de uma tela a 100%.
const WIDTH: i32 = 560;
const HEIGHT: i32 = 540;
const EDGE: i32 = 24;
const ROOM: i32 = WIDTH - EDGE * 2;
const TITLE: i32 = 26;
const LINE: i32 = 22;
const BUTTON: i32 = 34;
const BUTTON_WIDTH: i32 = 112;
const GAP: i32 = 8;
const KEY_TOP: i32 = 20;
const LIST_TOP: i32 = 158;
const LIST_TALL: i32 = 130;
const RULE_TOP: i32 = 378;
const BOX_TALL: i32 = 28;
const ROW: i32 = 26;

/// As partes da tela não se encostam.
const _: () = {
    assert!(KEY_TOP + TITLE + LINE + 6 + BUTTON + 4 + LINE < LIST_TOP);
    assert!(LIST_TOP + TITLE + LINE + 6 + LIST_TALL + 4 + LINE < RULE_TOP);
    assert!(RULE_TOP + 12 + BOX_TALL * BOXES.len() as i32 <= HEIGHT - EDGE);
    assert!(BUTTON * 2 + GAP <= LIST_TALL);
};

const CHECK: u16 = 0xE73E;

/// O que cada caixa de marcar liga e desliga, que é o mesmo que a linha do menu faz.
const BOXES: [Command; 3] = [Command::KeepHistory, Command::FilterBar, Command::OnTop];

/// Número de cada controle nos avisos do Windows.
const KEY: usize = 1;
const FORGET: usize = 2;
const LIST: usize = 3;
const ADD: usize = 4;
const TAKE: usize = 5;
const CLOSE: usize = 6;
const FIRST_BOX: usize = 7;

struct Options<'a> {
    app: &'a App,
    window: HWND,
    /// Os dois títulos e a explicação de cada um.
    titles: [HWND; 2],
    notes: [HWND; 2],
    /// O campo que recebe a combinação e o botão que a tira.
    key: HWND,
    forget: HWND,
    list: HWND,
    add: HWND,
    take: HWND,
    /// O que aconteceu com a última mudança, uma linha para a combinação e outra para as pastas.
    news: [HWND; 2],
    boxes: [HWND; BOXES.len()],
    close: HWND,
    /// Se a linha está contando um problema, e por isso aparece na cor do texto em vez de apagada.
    is_trouble: [Cell<bool>; 2],
    folders: RefCell<Vec<String>>,
    is_over: Cell<bool>,
    /// O seletor de pastas está aberto, e nada aqui responde até ele fechar.
    is_asking: Cell<bool>,
    palette: Cell<Palette>,
    /// A do texto, a dos títulos e a dos símbolos.
    fonts: Cell<[HFONT; 3]>,
    dpi: Cell<u32>,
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

/// As teclas de apoio que estão apertadas, enquanto falta a principal.
fn held(ctrl: bool, alt: bool, shift: bool) -> String {
    let marks = [(ctrl, "Ctrl + "), (alt, "Alt + "), (shift, "Shift + ")];
    let marks = marks.iter().filter(|m| m.0).map(|m| m.1);
    marks.chain(["…"]).collect()
}

impl App {
    /// Abre a tela e só volta quando ela fecha.
    pub fn options(&self) {
        super::warn_if(Options::show(self).is_err());
    }

    /// Relê as pastas que ficam de fora e, se mudaram, refaz a busca.
    fn leave_out(&self, folders: &[String]) {
        if *self.without.borrow() != folders {
            self.without.replace(folders.to_vec());
            self.search();
        }
    }
}

impl<'a> Options<'a> {
    fn show(app: &'a App) -> io::Result<()> {
        // SAFETY: chamadas comuns da interface do Windows, todas nesta thread. A janela perde o endereço das opções antes de elas saírem da memória.
        unsafe {
            let instance = GetModuleHandleW(std::ptr::null());
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(procedure),
                hInstance: instance,
                hIcon: LoadIconW(instance, ICON),
                hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
                lpszClassName: CLASS,
                ..Default::default()
            };
            // Da segunda vez em diante a classe já existe, e a janela é criada do mesmo jeito.
            RegisterClassExW(&class);
            let create = |class, title: &str, style, parent, id: usize| {
                CreateWindowExW(
                    0,
                    class,
                    wide(title).as_ptr(),
                    style,
                    0,
                    0,
                    0,
                    0,
                    parent,
                    id as _,
                    instance,
                    std::ptr::null(),
                )
            };
            let t = text();
            let window = create(CLASS, t.options_title, STYLE, app.window, 0);
            if window.is_null() {
                return Err(io::Error::last_os_error());
            }
            let child = |class, title: &str, style: u32, id| {
                create(class, title, WS_CHILD | WS_VISIBLE | style, window, id)
            };
            let line = |title: &str| {
                let style = SS_NOPREFIX | SS_CENTERIMAGE;
                child(w!("STATIC"), title, style, 0)
            };
            let button = |title: &str, id| {
                let style = BS_OWNERDRAW as u32 | WS_TABSTOP;
                child(w!("BUTTON"), title, style, id)
            };
            // A ordem de criação é a do Tab, e o leitor de tela dá à lista o nome do rótulo que vem antes dela.
            let (key_title, key_note) = (line(t.key_title), line(t.key_note));
            let (key, forget, key_news) = (button("", KEY), button(t.take, FORGET), line(""));
            let (list_note, list_title) = (line(t.without_note), line(t.without_title));
            let style = LBS_OWNERDRAWFIXED | LBS_HASSTRINGS | LBS_NOTIFY | LBS_NOINTEGRALHEIGHT;
            let style = style as u32 | WS_TABSTOP | WS_VSCROLL;
            let options = Options {
                app,
                window,
                titles: [key_title, list_title],
                notes: [key_note, list_note],
                key,
                forget,
                list: child(w!("LISTBOX"), "", style, LIST),
                add: button(t.add, ADD),
                take: button(t.take, TAKE),
                news: [key_news, line("")],
                boxes: std::array::from_fn(|at| {
                    let style = BS_AUTOCHECKBOX as u32 | WS_TABSTOP;
                    let label = plain(super::menu::label(t, BOXES[at]));
                    child(w!("BUTTON"), &label, style, FIRST_BOX + at)
                }),
                close: button(t.close, CLOSE),
                is_trouble: Default::default(),
                folders: RefCell::default(),
                is_over: Cell::new(false),
                is_asking: Cell::new(false),
                palette: Cell::new(app.palette.get()),
                fonts: Cell::new([std::ptr::null_mut(); 3]),
                dpi: Cell::new(GetDpiForWindow(window)),
            };
            SetWindowLongPtrW(window, GWLP_USERDATA, (&raw const options) as isize);
            options.fit_dpi();
            options.dress();
            options.show_key();
            options.show_folders(None);
            for (at, command) in BOXES.into_iter().enumerate() {
                options.show_box(at, command);
            }
            let size = [WIDTH, HEIGHT].map(|n| options.scale(n));
            panel::center(window, app.window, STYLE, size, options.dpi.get());
            options.arrange();
            EnableWindow(app.window, 0);
            ShowWindow(window, SW_SHOWNORMAL);
            SetFocus(key);
            options.pump();
            // Antes de fechar esta, senão o Windows passa a vez para a janela de outro programa.
            EnableWindow(app.window, 1);
            SetWindowLongPtrW(window, GWLP_USERDATA, 0);
            DestroyWindow(window);
            for font in options.fonts.get() {
                DeleteObject(font);
            }
        }
        Ok(())
    }

    fn scale(&self, n: i32) -> i32 {
        n * self.dpi.get() as i32 / 96
    }

    fn pump(&self) {
        let mut message = MSG::default();
        // SAFETY: a estrutura só é preenchida e repassada.
        unsafe {
            while !self.is_over.get() {
                if GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) <= 0 {
                    // O aviso de encerrar chega uma vez só, e a janela de busca também precisa dele.
                    PostQuitMessage(0);
                    break;
                }
                if !self.key(&message) {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
        }
    }

    /// Devolve se a tecla já foi atendida.
    fn key(&self, message: &MSG) -> bool {
        let key = message.wParam as VIRTUAL_KEY;
        if message.hwnd == self.key && self.catch(message.message, key, message.lParam) {
            return true;
        }
        if message.message != WM_KEYDOWN {
            return false;
        }
        match key {
            VK_ESCAPE => self.is_over.set(true),
            VK_TAB => self.next(is_down(VK_SHIFT)),
            VK_DELETE if message.hwnd == self.list => self.take(),
            VK_RETURN if message.hwnd != self.list => _ = send(message.hwnd, BM_CLICK, 0, 0),
            _ => return false,
        }
        true
    }

    fn next(&self, is_back: bool) {
        let show = UIS_CLEAR | UISF_HIDEFOCUS << 16;
        send(self.window, WM_CHANGEUISTATE, show as usize, 0);
        // SAFETY: as chamadas só consultam e mudam o foco entre controles nossos.
        unsafe { SetFocus(GetNextDlgTabItem(self.window, GetFocus(), is_back as i32)) };
    }

    /// Uma tecla com o campo da combinação em foco. As que servem para andar pela tela continuam servindo.
    fn catch(&self, message: u32, key: VIRTUAL_KEY, l: LPARAM) -> bool {
        let (ctrl, alt, shift) = (is_down(VK_CONTROL), is_down(VK_MENU), is_down(VK_SHIFT));
        match message {
            WM_KEYDOWN | WM_SYSKEYDOWN => {}
            WM_KEYUP | WM_SYSKEYUP => {
                self.write_key();
                // Soltar o Alt sozinho abriria o menu da janela.
                return message == WM_SYSKEYUP || key == VK_MENU;
            }
            _ => return false,
        }
        let is_plain = !ctrl && !alt;
        match key {
            VK_TAB | VK_ESCAPE | VK_RETURN if is_plain => return false,
            VK_F4 if alt && !ctrl && !shift => return false,
            VK_BACK | VK_DELETE if is_plain => self.change_key(None),
            VK_CONTROL | VK_MENU | VK_SHIFT => {
                // SAFETY: o campo é nosso e o texto termina em zero.
                unsafe { SetWindowTextW(self.key, wide(&held(ctrl, alt, shift)).as_ptr()) };
            }
            // A tecla continua apertada, e isto é só a repetição dela.
            _ if l >> 30 & 1 == 1 => {}
            _ => self.try_key(HotKey {
                ctrl,
                alt,
                shift,
                key,
            }),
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
                self.tell(0, &reason(text(), &flaw, &name), true);
            }
        }
    }

    fn change_key(&self, chosen: Option<HotKey>) {
        match hotkey::change(chosen) {
            Ok(()) => self.show_key(),
            Err(error) => self.tell(0, &explain(&error), true),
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
            return self.tell(0, text().key_hint, false);
        };
        let name = now.name(text().space_bar);
        if hotkey::is_waiting() {
            self.tell(0, &text().key_ready.replace('*', &name), false);
        } else {
            self.tell(0, &reason(text(), &Flaw::Taken, &name), true);
        }
    }

    /// Conta o que aconteceu, na linha da combinação ou na das pastas.
    fn tell(&self, which: usize, line: &str, is_trouble: bool) {
        self.is_trouble[which].set(is_trouble);
        // SAFETY: o controle é nosso e o texto termina em zero.
        unsafe { SetWindowTextW(self.news[which], wide(line).as_ptr()) };
    }

    /// Mostra as pastas guardadas, com esta escolhida.
    fn show_folders(&self, chosen: Option<usize>) {
        let (folders, trouble) = match excluded::load(SETTINGS) {
            Ok(folders) => (folders, String::new()),
            Err(error) => (Vec::new(), explain(&error)),
        };
        self.tell(1, &trouble, !trouble.is_empty());
        send(self.list, LB_RESETCONTENT, 0, 0);
        for folder in &folders {
            send(self.list, LB_ADDSTRING, 0, wide(folder).as_ptr() as isize);
        }
        if let Some(at) = chosen.filter(|_| !folders.is_empty()) {
            send(self.list, LB_SETCURSEL, at.min(folders.len() - 1), 0);
        }
        let how = if folders.is_empty() {
            SW_HIDE
        } else {
            SW_SHOWNA
        };
        // SAFETY: a lista é nossa.
        unsafe { ShowWindow(self.list, how) };
        self.app.leave_out(&folders);
        self.folders.replace(folders);
        self.folder_picked();
        super::repaint(self.window);
    }

    fn picked_folder(&self) -> Option<usize> {
        let at = send(self.list, LB_GETCURSEL, 0, 0);
        usize::try_from(at)
            .ok()
            .filter(|at| *at < self.folders.borrow().len())
    }

    fn folder_picked(&self) {
        let is_any = self.picked_folder().is_some();
        // SAFETY: as chamadas mudam controles nossos. O foco não pode ficar num botão apagado, senão o teclado se perde.
        unsafe {
            if !is_any && GetFocus() == self.take {
                SetFocus(self.add);
            }
            EnableWindow(self.take, is_any as i32);
        }
    }

    /// Pergunta por mais uma pasta. Quem pergunta e guarda é outro processo, e esta tela espera ele terminar.
    fn add(&self) {
        let answer = std::env::current_exe().and_then(|program| {
            let owner = self.window as isize;
            Process::start(&program, &format!("{} {owner}", excluded::ARGUMENT))
        });
        self.is_asking.set(true);
        let added = answer.and_then(|child| self.wait(&child));
        self.is_asking.set(false);
        match added {
            Ok(Added::None) => {}
            Ok(Added::New(at)) => self.show_folders(Some(at)),
            Ok(Added::Old(at)) => {
                self.show_folders(Some(at));
                self.tell(1, text().without_old, false);
            }
            Ok(Added::Full) => {
                let most = excluded::MOST.to_string();
                self.tell(1, &text().without_full.replace('*', &most), true);
            }
            Ok(Added::Far) => self.tell(1, text().without_far, true),
            Err(error) => self.tell(1, &explain(&error), true),
        }
    }

    /// Espera o seletor sem deixar de atender o Windows: a janela dele pertence a esta, e as duas travariam juntas.
    fn wait(&self, child: &Process) -> io::Result<Added> {
        let handle = child.raw();
        let mut message = MSG::default();
        loop {
            if let Some(code) = child.result() {
                return Added::from_code(code);
            }
            // SAFETY: o identificador vale enquanto `child` existir, e a estrutura só é preenchida e repassada.
            unsafe {
                MsgWaitForMultipleObjects(1, &handle, 0, INFINITE, QS_ALLINPUT);
                while PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                    if message.message == WM_QUIT {
                        // A janela de busca foi fechada por fora, e com ela vai o seletor.
                        child.end();
                        PostQuitMessage(0);
                        return Ok(Added::None);
                    }
                    DispatchMessageW(&message);
                }
            }
        }
    }
    fn take(&self) {
        let Some(at) = self.picked_folder() else {
            return;
        };
        let folder = self.folders.borrow()[at].clone();
        match excluded::remove(SETTINGS, &folder) {
            Ok(()) => self.show_folders(Some(at)),
            Err(error) => self.tell(1, &explain(&error), true),
        }
    }

    fn show_box(&self, at: usize, command: Command) {
        let is_on = self.app.state(command).1;
        send(self.boxes[at], BM_SETCHECK, is_on as usize, 0);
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
            ADD => self.add(),
            TAKE => self.take(),
            CLOSE => self.is_over.set(true),
            _ => {
                let at = id - FIRST_BOX;
                if let Some(command) = BOXES.get(at) {
                    self.app.run(*command);
                    self.show_box(at, *command);
                }
            }
        }
    }

    /// Tudo o que depende da escala do monitor.
    fn fit_dpi(&self) {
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
            let fonts = fonts(metrics.lfMessageFont, self.scale(14));
            let [normal, strong, _] = fonts;
            let old = self.fonts.replace(fonts);
            let buttons = [self.key, self.forget, self.add, self.take, self.close];
            let lines = [self.list].into_iter().chain(self.notes).chain(self.news);
            for window in lines.chain(buttons).chain(self.boxes) {
                send(window, WM_SETFONT, normal as usize, 0);
            }
            for title in self.titles {
                send(title, WM_SETFONT, strong as usize, 0);
            }
            for font in old.into_iter().filter(|f| !f.is_null()) {
                DeleteObject(font);
            }
        }
        send(self.list, LB_SETITEMHEIGHT, 0, self.scale(ROW) as isize);
    }

    /// Veste a janela com as cores do tema em uso.
    fn dress(&self) {
        let p = Palette::current();
        self.palette.set(p);
        p.frame(self.window);
        p.control(self.list);
        let all = RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN;
        // SAFETY: a janela é nossa, e as áreas nulas querem dizer ela toda.
        unsafe { RedrawWindow(self.window, std::ptr::null(), std::ptr::null_mut(), all) };
    }

    /// O contorno da lista, que também guarda o lugar dela quando está vazia.
    fn list_area(&self) -> RECT {
        let top = self.scale(LIST_TOP + TITLE + LINE + 6);
        RECT {
            left: self.scale(EDGE),
            top,
            right: self.scale(WIDTH - EDGE - BUTTON_WIDTH - GAP),
            bottom: top + self.scale(LIST_TALL),
        }
    }

    fn arrange(&self) {
        let s = |n| self.scale(n);
        let place = |window, left, top, wide, tall| {
            // SAFETY: o controle é nosso.
            unsafe { MoveWindow(window, left, top, wide, tall, 0) };
        };
        let side = s(WIDTH - EDGE - BUTTON_WIDTH);
        let button = |window, top| place(window, side, top, s(BUTTON_WIDTH), s(BUTTON));
        for (at, top) in [KEY_TOP, LIST_TOP].into_iter().enumerate() {
            place(self.titles[at], s(EDGE), s(top), s(ROOM), s(TITLE));
            place(self.notes[at], s(EDGE), s(top + TITLE), s(ROOM), s(LINE));
        }
        let top = s(KEY_TOP + TITLE + LINE + 6);
        place(self.key, s(EDGE), top, side - s(EDGE + GAP), s(BUTTON));
        button(self.forget, top);
        place(self.news[0], s(EDGE), top + s(BUTTON + 4), s(ROOM), s(LINE));
        let area = self.list_area();
        let (wide, tall) = (area.right - area.left - 2, area.bottom - area.top - 2);
        place(self.list, area.left + 1, area.top + 1, wide, tall);
        button(self.add, area.top);
        button(self.take, area.top + s(BUTTON + GAP));
        place(self.news[1], s(EDGE), area.bottom + s(4), s(ROOM), s(LINE));
        for (at, window) in self.boxes.into_iter().enumerate() {
            let top = s(RULE_TOP + 12 + BOX_TALL * at as i32);
            place(
                window,
                s(EDGE),
                top,
                s(ROOM - BUTTON_WIDTH - GAP),
                s(BOX_TALL),
            );
        }
        button(self.close, s(HEIGHT - EDGE - BUTTON));
    }

    fn write(&self, dc: HDC, area: &RECT, units: &[u16], font: usize, color: u32) {
        let ink = Ink {
            text: color,
            ..Ink::default()
        };
        // SAFETY: a letra é nossa e está em uso enquanto a janela existir.
        unsafe {
            let old = SelectObject(dc, self.fonts.get()[font]);
            paint::text(dc, area, units, &[], ink);
            SelectObject(dc, old);
        }
    }

    fn paint(&self) {
        let p = self.palette.get();
        let mut job = PAINTSTRUCT::default();
        // SAFETY: a folha vale entre as duas chamadas.
        unsafe {
            let dc = BeginPaint(self.window, &mut job);
            paint::fill(dc, &job.rcPaint, p.back);
            let mut area = self.list_area();
            paint::fill(dc, &area, p.line);
            area = paint::inset(&area, 1);
            paint::fill(dc, &area, p.field);
            if self.folders.borrow().is_empty() {
                area.left += self.scale(12);
                area.bottom = area.top + self.scale(ROW + 8);
                let units = to_utf16(text().without_none.as_bytes());
                self.write(dc, &area, &units, 0, p.muted);
            }
            let rule = RECT {
                left: self.scale(EDGE),
                top: self.scale(RULE_TOP),
                right: self.scale(WIDTH - EDGE),
                bottom: self.scale(RULE_TOP) + 1,
            };
            paint::fill(dc, &rule, p.line);
            EndPaint(self.window, &job);
        }
    }

    /// O campo da combinação, com a mesma cara do campo de busca.
    fn draw_key(&self, item: &DRAWITEMSTRUCT) {
        let p = self.palette.get();
        let has_focus = item.itemState & ODS_FOCUS != 0;
        let (under, thick) = if has_focus {
            (p.accent, self.scale(2))
        } else {
            (p.line, 1)
        };
        let mut area = item.rcItem;
        paint::field(item.hDC, &area, p.field, p.line, under, p.back, thick);
        area.left += self.scale(12);
        area.right -= self.scale(12);
        // SAFETY: a chamada só consulta o botão ao lado, que só fica aceso com uma combinação valendo.
        let is_set = unsafe { IsWindowEnabled(self.forget) } != 0;
        let color = if is_set { p.text } else { p.muted };
        self.write(item.hDC, &area, &paint::label(self.key), 0, color);
    }

    fn draw_folder(&self, item: &DRAWITEMSTRUCT) {
        let p = self.palette.get();
        let folders = self.folders.borrow();
        let Some(folder) = folders.get(item.itemID as usize) else {
            return;
        };
        let is_chosen = item.itemState & ODS_SELECTED != 0;
        let (back, front) = if is_chosen {
            (p.chosen, p.on_chosen)
        } else {
            (p.field, p.text)
        };
        let mut area = item.rcItem;
        paint::fill(item.hDC, &area, back);
        if is_chosen {
            let bar = RECT {
                right: area.left + self.scale(3),
                ..area
            };
            paint::fill(item.hDC, &bar, p.accent);
        }
        if item.itemState & ODS_FOCUS != 0 && shows_focus(self.window) {
            for edge in super::edges(&area, self.scale(1).max(1)) {
                paint::fill(item.hDC, &edge, p.accent);
            }
        }
        area.left += self.scale(12);
        area.right -= self.scale(8);
        self.write(item.hDC, &area, &to_utf16(folder.as_bytes()), 0, front);
    }

    fn draw_box(&self, draw: &NMCUSTOMDRAW) -> LRESULT {
        // Como na barra de filtros, o desenho inteiro é feito no primeiro aviso.
        if !matches!(draw.dwDrawStage, CDDS_PREERASE | CDDS_PREPAINT) {
            return CDRF_DODEFAULT as LRESULT;
        }
        let p = self.palette.get();
        let (dc, mut area, window) = (draw.hdc, draw.rc, draw.hdr.hwndFrom);
        paint::fill(dc, &area, p.back);
        let is_on = send(window, BM_GETCHECK, 0, 0) != 0;
        let is_hot = draw.uItemState & (CDIS_HOT | CDIS_SELECTED) != 0;
        let side = self.scale(18);
        let top = area.top + (area.bottom - area.top - side) / 2;
        let square = RECT {
            left: area.left + self.scale(2),
            top,
            right: area.left + self.scale(2) + side,
            bottom: top + side,
        };
        let (line, back) = match (is_on, is_hot) {
            (true, _) => (p.button, p.button),
            (false, true) => (p.muted, p.hover),
            (false, false) => (p.muted, p.field),
        };
        paint::fill(dc, &square, line);
        paint::fill(dc, &paint::inset(&square, 1), back);
        paint::soften(dc, &square, p.back);
        if is_on {
            let mut middle = square;
            // SAFETY: a letra é nossa, e a de antes volta para o lugar.
            unsafe {
                let old = SelectObject(dc, self.fonts.get()[2]);
                middle.left += (side - paint::width(dc, &[CHECK])) / 2;
                SelectObject(dc, old);
            }
            self.write(dc, &middle, &[CHECK], 2, p.on_button);
        }
        area.left = square.right + self.scale(10);
        self.write(dc, &area, &paint::label(window), 0, p.text);
        // SAFETY: a chamada só consulta.
        if unsafe { GetFocus() } == window && shows_focus(self.window) {
            for edge in super::edges(&draw.rc, self.scale(1).max(1)) {
                paint::fill(dc, &edge, p.accent);
            }
        }
        CDRF_SKIPDEFAULT as LRESULT
    }

    fn color(&self, dc: HDC, control: HWND) -> LRESULT {
        let p = self.palette.get();
        let is_trouble = |at: usize| control == self.news[at] && self.is_trouble[at].get();
        let is_strong = self.titles.contains(&control) || is_trouble(0) || is_trouble(1);
        let back = if control == self.list {
            p.field
        } else {
            p.back
        };
        // SAFETY: a folha é a do controle que perguntou, e o pincel é do sistema.
        unsafe {
            SetTextColor(dc, if is_strong { p.text } else { p.muted });
            SetBkColor(dc, back);
            SetDCBrushColor(dc, back);
            GetStockObject(DC_BRUSH) as LRESULT
        }
    }

    fn handle(&self, message: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        match message {
            // O seletor já apaga esta janela quando aparece, mas até lá passa um instante.
            WM_COMMAND | WM_CLOSE if self.is_asking.get() => {}
            WM_COMMAND => match (w & 0xFFFF, (w >> 16) as u32) {
                (LIST, LBN_SELCHANGE) => self.folder_picked(),
                (LIST, _) => return None,
                (id, BN_CLICKED) => self.clicked(id),
                _ => return None,
            },
            WM_CLOSE => self.is_over.set(true),
            WM_ERASEBKGND => return Some(1),
            WM_PAINT => self.paint(),
            WM_DRAWITEM => {
                // SAFETY: nesta mensagem `l` aponta para a descrição do que desenhar.
                let item = unsafe { &*(l as *const DRAWITEMSTRUCT) };
                match item.CtlID as usize {
                    KEY => self.draw_key(item),
                    LIST => self.draw_folder(item),
                    _ => paint::button(item, &self.palette.get(), false, self.scale(2)),
                }
                return Some(1);
            }
            WM_NOTIFY => {
                // SAFETY: todo aviso começa por um NMHDR, e o código dele diz qual é a estrutura inteira.
                unsafe {
                    let header = &*(l as *const NMHDR);
                    if header.code != NM_CUSTOMDRAW || !self.boxes.contains(&header.hwndFrom) {
                        return None;
                    }
                    return Some(self.draw_box(&*(l as *const NMCUSTOMDRAW)));
                }
            }
            WM_CTLCOLORSTATIC | WM_CTLCOLORLISTBOX => {
                return Some(self.color(w as HDC, l as HWND));
            }
            WM_SETTINGCHANGE | WM_SYSCOLORCHANGE | WM_THEMECHANGED => {
                if self.palette.get() != Palette::current() {
                    self.dress();
                }
                return None;
            }
            WM_DPICHANGED => {
                self.dpi.set((w & 0xFFFF) as u32);
                self.fit_dpi();
                // SAFETY: nesta mensagem `l` aponta para o retângulo sugerido pelo Windows.
                unsafe {
                    let to = &*(l as *const RECT);
                    let (wide, tall) = (to.right - to.left, to.bottom - to.top);
                    MoveWindow(self.window, to.left, to.top, wide, tall, 0);
                }
                self.arrange();
                self.dress();
            }
            _ => return None,
        }
        Some(0)
    }
}

/// A letra do texto, um pouco maior que a do Windows, a mesma em negrito e a dos símbolos. Quem pede apaga depois.
fn fonts(mut font: LOGFONTW, symbol: i32) -> [HFONT; 3] {
    let mut symbols = LOGFONTW {
        lfHeight: -symbol,
        lfCharSet: DEFAULT_CHARSET,
        ..Default::default()
    };
    super::copy_units(&wide("Segoe MDL2 Assets"), &mut symbols.lfFaceName);
    // SAFETY: as descrições vivem durante as chamadas.
    unsafe {
        font.lfHeight = font.lfHeight * 7 / 6;
        let normal = CreateFontIndirectW(&font);
        font.lfWeight = 600;
        [
            normal,
            CreateFontIndirectW(&font),
            CreateFontIndirectW(&symbols),
        ]
    }
}

unsafe extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: o endereço guardado é o das opções enquanto `show` não termina. Antes e depois disso, o valor é nulo.
    unsafe {
        let options = (GetWindowLongPtrW(window, GWLP_USERDATA) as *const Options).as_ref();
        if let Some(result) = options.and_then(|o| o.handle(message, w, l)) {
            return result;
        }
        DefWindowProcW(window, message, w, l)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use snout::text::BOTH;
    use windows_sys::Win32::Graphics::Gdi::{GetDC, ReleaseDC};

    const LONGEST: HotKey = HotKey {
        ctrl: true,
        alt: true,
        shift: true,
        key: VK_SPACE,
    };

    /// Uma linha que não coubesse seria cortada sem ninguém perceber.
    #[test]
    fn textos_cabem_na_tela() {
        let mut metrics = NONCLIENTMETRICSW {
            cbSize: size_of::<NONCLIENTMETRICSW>() as u32,
            ..Default::default()
        };
        // SAFETY: a estrutura tem o tamanho informado, e a folha e as letras são devolvidas no fim.
        unsafe {
            let (what, size) = (SPI_GETNONCLIENTMETRICS, metrics.cbSize);
            SystemParametersInfoForDpi(what, size, (&raw mut metrics).cast(), 0, 96);
            let all = fonts(metrics.lfMessageFont, 14);
            let dc = GetDC(std::ptr::null_mut());
            let fits = |line: &str, font: usize, room: i32| {
                SelectObject(dc, all[font]);
                let wide = paint::width(dc, &to_utf16(line.as_bytes()));
                assert!(wide <= room, "{line}: {wide} em {room}");
            };
            for t in BOTH {
                let name = LONGEST.name(t.space_bar);
                fits(t.key_title, 1, ROOM);
                fits(t.without_title, 1, ROOM);
                for line in [t.key_note, t.key_hint, t.without_note, t.without_old] {
                    fits(line, 0, ROOM);
                }
                fits(t.without_far, 0, ROOM);
                fits(&t.without_full.replace('*', "30"), 0, ROOM);
                fits(&t.key_ready.replace('*', &name), 0, ROOM);
                for flaw in [Flaw::Key, Flaw::Few, Flaw::Types("ß".into()), Flaw::Taken] {
                    fits(&reason(t, &flaw, &name), 0, ROOM);
                }
                for label in [t.add, t.take, t.close] {
                    fits(label, 0, BUTTON_WIDTH - 16);
                }
                for command in BOXES {
                    let label = plain(super::super::menu::label(t, command));
                    fits(&label, 0, ROOM - BUTTON_WIDTH - GAP - 40);
                }
            }
            ReleaseDC(std::ptr::null_mut(), dc);
            for font in all {
                DeleteObject(font);
            }
        }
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
        assert_eq!(held(true, true, false), "Ctrl + Alt + …");
        assert_eq!(held(false, false, false), "…");
    }
}
