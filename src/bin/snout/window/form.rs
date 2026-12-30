//! A base das telas que abrem por cima da janela de busca: cores, letras, teclado e os controles que elas têm em comum.

use super::{copy_units, edges, is_down, send, shows_focus};
use snout::paint::{self, ICON, Ink};
use snout::panel;
use snout::pipe::wide;
use snout::theme::Palette;
use std::cell::{Cell, RefCell};
use std::io;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CreateFontIndirectW, DC_BRUSH, DEFAULT_CHARSET, DeleteObject, GetDC, GetStockObject, HDC,
    HFONT, LOGFONTW, RDW_ALLCHILDREN, RDW_ERASE, RDW_INVALIDATE, RedrawWindow, ReleaseDC,
    SelectObject, SetBkColor, SetDCBrushColor, SetTextColor,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemServices::{SS_CENTERIMAGE, SS_NOPREFIX};
use windows_sys::Win32::UI::Controls::{DRAWITEMSTRUCT, ODS_FOCUS, ODS_SELECTED};
use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, SystemParametersInfoForDpi};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::{PCWSTR, w};

const STYLE: WINDOW_STYLE = WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN;

/// Medidas em pixels de uma tela a 100%.
pub const EDGE: i32 = 24;
pub const TITLE: i32 = 26;
pub const LINE: i32 = 22;
pub const BUTTON: i32 = 34;
pub const BUTTON_WIDTH: i32 = 112;
pub const GAP: i32 = 8;
pub const ROW: i32 = 26;

/// Qual das letras usar.
#[derive(Clone, Copy, PartialEq)]
pub enum Letter {
    Normal,
    Strong,
    Symbol,
}

/// O que é de cada tela.
pub trait Screen: Sized {
    fn form(&self) -> &Form;
    fn arrange(&self);
    /// Devolve se a tecla já foi atendida.
    fn key(&self, message: &MSG) -> bool;
    fn handle(&self, message: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT>;
}

pub struct Form {
    pub window: HWND,
    owner: HWND,
    size: [i32; 2],
    pub palette: Cell<Palette>,
    fonts: Cell<[HFONT; 3]>,
    dpi: Cell<u32>,
    is_over: Cell<bool>,
    titles: RefCell<Vec<HWND>>,
    /// As linhas que estão contando um problema, e por isso aparecem na cor do texto em vez de apagadas.
    troubles: RefCell<Vec<HWND>>,
    list: Cell<HWND>,
}

impl Form {
    /// Cria a janela, ainda escondida e sem nada dentro. `T` é a tela que vai receber as mensagens.
    pub fn new<T: Screen>(
        class: PCWSTR,
        title: &str,
        owner: HWND,
        size: [i32; 2],
    ) -> io::Result<Self> {
        // SAFETY: chamadas comuns da interface do Windows. Os textos vivem durante elas.
        unsafe {
            let instance = GetModuleHandleW(std::ptr::null());
            let description = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(procedure::<T>),
                hInstance: instance,
                hIcon: LoadIconW(instance, ICON),
                hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
                lpszClassName: class,
                ..Default::default()
            };
            // Da segunda vez em diante a classe já existe, e a janela é criada do mesmo jeito.
            RegisterClassExW(&description);
            let window = create(class, title, STYLE, owner, 0);
            if window.is_null() {
                return Err(io::Error::last_os_error());
            }
            Ok(Self {
                window,
                owner,
                size,
                palette: Cell::new(Palette::current()),
                fonts: Cell::new([std::ptr::null_mut(); 3]),
                dpi: Cell::new(GetDpiForWindow(window)),
                is_over: Cell::new(false),
                titles: RefCell::default(),
                troubles: RefCell::default(),
                list: Cell::new(std::ptr::null_mut()),
            })
        }
    }

    pub fn child(&self, class: PCWSTR, title: &str, style: u32, id: usize) -> HWND {
        create(class, title, WS_CHILD | WS_VISIBLE | style, self.window, id)
    }

    pub fn line(&self, words: &str) -> HWND {
        self.child(w!("STATIC"), words, SS_NOPREFIX | SS_CENTERIMAGE, 0)
    }

    pub fn title(&self, words: &str) -> HWND {
        let title = self.line(words);
        self.titles.borrow_mut().push(title);
        title
    }

    pub fn button(&self, words: &str, id: usize) -> HWND {
        self.child(w!("BUTTON"), words, BS_OWNERDRAW as u32 | WS_TABSTOP, id)
    }

    /// A lista da tela, que é uma só. O leitor de tela dá a ela o nome do rótulo criado logo antes.
    pub fn list(&self, id: usize) -> HWND {
        let style = LBS_OWNERDRAWFIXED | LBS_HASSTRINGS | LBS_NOTIFY | LBS_NOINTEGRALHEIGHT;
        let style = style as u32 | WS_TABSTOP | WS_VSCROLL;
        let list = self.child(w!("LISTBOX"), "", style, id);
        self.list.set(list);
        list
    }

    pub fn scale(&self, n: i32) -> i32 {
        n * self.dpi.get() as i32 / 96
    }

    pub fn close(&self) {
        self.is_over.set(true);
    }

    /// Põe a tela no lugar, com as letras e as cores, para ela poder ser preenchida.
    pub fn prepare<T: Screen>(screen: &T) {
        let form = screen.form();
        // SAFETY: a janela perde este endereço em `run`, antes de a tela sair da memória.
        unsafe {
            let address = std::ptr::from_ref(screen) as isize;
            SetWindowLongPtrW(form.window, GWLP_USERDATA, address);
        }
        form.fit_dpi();
        form.dress();
        let size = form.size.map(|n| form.scale(n));
        panel::center(form.window, form.owner, STYLE, size, form.dpi.get());
        screen.arrange();
    }

    /// Mostra a tela, com o teclado em `first`, e só volta quando ela fecha.
    pub fn run<T: Screen>(screen: &T, first: HWND) {
        let form = screen.form();
        // SAFETY: as janelas são nossas, todas desta thread. As letras só são apagadas depois de ninguém mais usar.
        unsafe {
            EnableWindow(form.owner, 0);
            ShowWindow(form.window, SW_SHOWNORMAL);
            SetFocus(first);
            pump(screen);
            // Antes de fechar esta, senão o Windows passa a vez para a janela de outro programa.
            EnableWindow(form.owner, 1);
            SetWindowLongPtrW(form.window, GWLP_USERDATA, 0);
            DestroyWindow(form.window);
            for font in form.fonts.get() {
                DeleteObject(font);
            }
        }
    }

    /// As teclas que fazem o mesmo em todas as telas.
    fn key(&self, message: &MSG) -> bool {
        if message.message != WM_KEYDOWN {
            return false;
        }
        match message.wParam as VIRTUAL_KEY {
            VK_ESCAPE => self.close(),
            VK_TAB => self.next(is_down(VK_SHIFT)),
            VK_RETURN if message.hwnd != self.list.get() => {
                send(message.hwnd, BM_CLICK, 0, 0);
            }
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

    /// Conta o que aconteceu numa das linhas da tela.
    pub fn tell(&self, line: HWND, words: &str, is_trouble: bool) {
        let mut troubles = self.troubles.borrow_mut();
        troubles.retain(|other| *other != line);
        if is_trouble {
            troubles.push(line);
        }
        // Escrever na linha já pergunta a cor dela.
        drop(troubles);
        // SAFETY: o controle é nosso e o texto termina em zero.
        unsafe { SetWindowTextW(line, wide(words).as_ptr()) };
    }

    /// Acende ou apaga um controle. O foco não pode ficar num apagado, senão o teclado se perde, então vai para `instead`.
    pub fn enable(&self, control: HWND, can: bool, instead: HWND) {
        // SAFETY: os controles são nossos.
        unsafe {
            if !can && GetFocus() == control {
                SetFocus(instead);
            }
            EnableWindow(control, can as i32);
        }
    }

    /// Tudo o que depende da escala do monitor.
    fn fit_dpi(&self) {
        let new = fonts(self.dpi.get());
        let old = self.fonts.replace(new);
        let titles = self.titles.borrow();
        // SAFETY: as chamadas só andam pelos controles da tela, e as letras antigas são apagadas depois de trocadas.
        unsafe {
            let mut child = GetWindow(self.window, GW_CHILD);
            while !child.is_null() {
                let letter = if titles.contains(&child) {
                    Letter::Strong
                } else {
                    Letter::Normal
                };
                send(child, WM_SETFONT, new[letter as usize] as usize, 0);
                child = GetWindow(child, GW_HWNDNEXT);
            }
            for font in old.into_iter().filter(|f| !f.is_null()) {
                DeleteObject(font);
            }
        }
        send(
            self.list.get(),
            LB_SETITEMHEIGHT,
            0,
            self.scale(ROW) as isize,
        );
    }

    /// Veste a janela com as cores do tema em uso.
    fn dress(&self) {
        let p = Palette::current();
        self.palette.set(p);
        p.frame(self.window);
        p.control(self.list.get());
        let all = RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN;
        // SAFETY: a janela é nossa, e as áreas nulas querem dizer ela toda.
        unsafe { RedrawWindow(self.window, std::ptr::null(), std::ptr::null_mut(), all) };
    }

    /// A altura da letra do texto, para acertar um campo no meio do contorno dele.
    pub fn letter_height(&self) -> i32 {
        // SAFETY: a folha é da nossa janela e volta para o Windows no fim.
        unsafe {
            let dc = GetDC(self.window);
            let old = SelectObject(dc, self.fonts.get()[Letter::Normal as usize]);
            let tall = paint::height(dc);
            SelectObject(dc, old);
            ReleaseDC(self.window, dc);
            tall
        }
    }

    pub fn write(&self, dc: HDC, area: &RECT, units: &[u16], letter: Letter, color: u32) {
        let ink = Ink {
            text: color,
            ..Ink::default()
        };
        self.with_letter(dc, letter, || paint::text(dc, area, units, &[], ink));
    }

    pub fn with_letter<T>(&self, dc: HDC, letter: Letter, job: impl FnOnce() -> T) -> T {
        // SAFETY: a letra é nossa e existe enquanto a janela existir. A de antes volta para o lugar.
        unsafe {
            let old = SelectObject(dc, self.fonts.get()[letter as usize]);
            let done = job();
            SelectObject(dc, old);
            done
        }
    }

    /// O contorno da lista. Quando ela está vazia e escondida, `empty` aparece no lugar.
    pub fn draw_list_frame(&self, dc: HDC, area: &RECT, empty: Option<&[u16]>) {
        let p = self.palette.get();
        paint::fill(dc, area, p.line);
        let mut inside = paint::inset(area, 1);
        paint::fill(dc, &inside, p.field);
        if let Some(words) = empty {
            inside.left += self.scale(12);
            inside.bottom = inside.top + self.scale(ROW + 8);
            self.write(dc, &inside, words, Letter::Normal, p.muted);
        }
    }

    /// O fundo de uma linha da lista. Devolve onde escrever e se a linha está escolhida.
    pub fn draw_row(&self, item: &DRAWITEMSTRUCT) -> (RECT, bool) {
        let p = self.palette.get();
        let is_chosen = item.itemState & ODS_SELECTED != 0;
        let mut area = item.rcItem;
        paint::fill(item.hDC, &area, if is_chosen { p.chosen } else { p.field });
        if is_chosen {
            let bar = RECT {
                right: area.left + self.scale(3),
                ..area
            };
            paint::fill(item.hDC, &bar, p.accent);
        }
        if item.itemState & ODS_FOCUS != 0 {
            self.draw_focus(item.hDC, &area);
        }
        area.left += self.scale(12);
        area.right -= self.scale(8);
        (area, is_chosen)
    }

    /// O contorno de quem está com o teclado, se a pessoa estiver usando o teclado.
    pub fn draw_focus(&self, dc: HDC, area: &RECT) {
        if shows_focus(self.window) {
            for edge in edges(area, self.scale(1).max(1)) {
                paint::fill(dc, &edge, self.palette.get().accent);
            }
        }
    }

    /// As cores de um controle que o próprio Windows desenha.
    pub fn color(&self, dc: HDC, front: u32, back: u32) -> LRESULT {
        // SAFETY: a folha é a do controle que perguntou, e o pincel é do sistema.
        unsafe {
            SetTextColor(dc, front);
            SetBkColor(dc, back);
            SetDCBrushColor(dc, back);
            GetStockObject(DC_BRUSH) as LRESULT
        }
    }

    fn color_line(&self, dc: HDC, line: HWND) -> LRESULT {
        let p = self.palette.get();
        let is_strong =
            self.titles.borrow().contains(&line) || self.troubles.borrow().contains(&line);
        self.color(dc, if is_strong { p.text } else { p.muted }, p.back)
    }
}

fn create(class: PCWSTR, title: &str, style: u32, parent: HWND, id: usize) -> HWND {
    // SAFETY: o nome da classe é constante e o texto vive durante a chamada.
    unsafe {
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
            GetModuleHandleW(std::ptr::null()),
            std::ptr::null(),
        )
    }
}

fn pump<T: Screen>(screen: &T) {
    let form = screen.form();
    let mut message = MSG::default();
    // SAFETY: a estrutura só é preenchida e repassada.
    unsafe {
        while !form.is_over.get() {
            if GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) <= 0 {
                // O aviso de encerrar chega uma vez só, e a janela de busca também precisa dele.
                PostQuitMessage(0);
                break;
            }
            if !screen.key(&message) && !form.key(&message) {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
}

/// O que as telas respondem igual.
fn handle<T: Screen>(screen: &T, message: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    let form = screen.form();
    let p = form.palette.get();
    match message {
        WM_CLOSE => form.close(),
        WM_ERASEBKGND => return Some(1),
        WM_CTLCOLORSTATIC => return Some(form.color_line(w as HDC, l as HWND)),
        WM_CTLCOLORLISTBOX | WM_CTLCOLOREDIT => {
            return Some(form.color(w as HDC, p.text, p.field));
        }
        WM_SETTINGCHANGE | WM_SYSCOLORCHANGE | WM_THEMECHANGED => {
            if p != Palette::current() {
                form.dress();
            }
            return None;
        }
        WM_DPICHANGED => {
            form.dpi.set((w & 0xFFFF) as u32);
            form.fit_dpi();
            // SAFETY: nesta mensagem `l` aponta para o retângulo sugerido pelo Windows.
            unsafe {
                let to = &*(l as *const RECT);
                let (wide, tall) = (to.right - to.left, to.bottom - to.top);
                MoveWindow(form.window, to.left, to.top, wide, tall, 0);
            }
            screen.arrange();
            form.dress();
        }
        _ => return None,
    }
    Some(0)
}

unsafe extern "system" fn procedure<T: Screen>(
    window: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
) -> LRESULT {
    // SAFETY: o endereço guardado é o da tela entre `prepare` e o fim de `run`. Antes e depois disso, o valor é nulo.
    unsafe {
        let screen = (GetWindowLongPtrW(window, GWLP_USERDATA) as *const T).as_ref();
        if let Some(screen) = screen {
            let result = screen.handle(message, w, l);
            if let Some(result) = result.or_else(|| handle(screen, message, w, l)) {
                return result;
            }
        }
        DefWindowProcW(window, message, w, l)
    }
}

/// A letra do texto, um pouco maior que a do Windows, a mesma em negrito e a dos símbolos. Quem pede apaga depois.
fn fonts(dpi: u32) -> [HFONT; 3] {
    let mut metrics = NONCLIENTMETRICSW {
        cbSize: size_of::<NONCLIENTMETRICSW>() as u32,
        ..Default::default()
    };
    let mut symbols = LOGFONTW {
        lfHeight: -14 * dpi as i32 / 96,
        lfCharSet: DEFAULT_CHARSET,
        ..Default::default()
    };
    copy_units(&wide("Segoe MDL2 Assets"), &mut symbols.lfFaceName);
    // SAFETY: a estrutura tem o tamanho informado, e as descrições vivem durante as chamadas.
    unsafe {
        let (what, size) = (SPI_GETNONCLIENTMETRICS, metrics.cbSize);
        SystemParametersInfoForDpi(what, size, (&raw mut metrics).cast(), 0, dpi);
        let mut font = metrics.lfMessageFont;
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

/// Mede os textos como a tela os escreve, porque uma linha que não coubesse seria cortada sem ninguém perceber.
#[cfg(test)]
pub struct Ruler {
    dc: HDC,
    fonts: [HFONT; 3],
}

#[cfg(test)]
impl Ruler {
    pub fn new() -> Self {
        // SAFETY: a folha é devolvida em `drop`.
        let dc = unsafe { GetDC(std::ptr::null_mut()) };
        let fonts = fonts(96);
        Self { dc, fonts }
    }

    pub fn fits(&self, line: &str, letter: Letter, room: i32) {
        let units = snout::fold::to_utf16(line.as_bytes());
        // SAFETY: a letra existe até `drop`.
        unsafe { SelectObject(self.dc, self.fonts[letter as usize]) };
        let wide = paint::width(self.dc, &units);
        assert!(wide <= room, "{line}: {wide} em {room}");
    }
}

#[cfg(test)]
impl Drop for Ruler {
    fn drop(&mut self) {
        // SAFETY: a folha e as letras são desta régua, e a folha sai antes delas.
        unsafe {
            ReleaseDC(std::ptr::null_mut(), self.dc);
            for font in self.fonts {
                DeleteObject(font);
            }
        }
    }
}
