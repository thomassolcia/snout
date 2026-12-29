//! A base das telas que abrem por cima da janela de busca: cores, letras, teclado, mouse e os controles que elas têm em comum.

use super::{is_down, send};
use snout::design::*;
use snout::paint::{self, Brush, ICON, Ink};
use snout::panel;
use snout::pipe::wide;
use snout::theme::Palette;
use std::cell::{Cell, RefCell};
use std::io;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    DC_BRUSH, DeleteObject, GetDC, GetStockObject, HDC, HFONT, InvalidateRect, PtInRect,
    RDW_ALLCHILDREN, RDW_ERASE, RDW_INVALIDATE, RedrawWindow, ReleaseDC, ScreenToClient,
    SelectObject, SetBkColor, SetDCBrushColor, SetTextColor,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemServices::{SS_CENTERIMAGE, SS_NOPREFIX};
use windows_sys::Win32::UI::Controls::{
    CDIS_DISABLED, CDRF_DODEFAULT, CDRF_SKIPDEFAULT, DRAWITEMSTRUCT, NM_CUSTOMDRAW, NMCUSTOMDRAW,
    NMHDR, ODS_FOCUS, ODS_SELECTED, WM_MOUSELEAVE,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::{PCWSTR, w};

const STYLE: WINDOW_STYLE = WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN;

/// Onde começa o texto de cima. A linha é mais alta que a letra, e assim é a letra que fica à distância da borda.
pub const TOP: i32 = EDGE - TIGHT;
/// O contorno de uma lista com estas linhas à vista.
pub const fn list_tall(rows: i32) -> i32 {
    ROW * rows + TIGHT * 2
}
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
    lists: RefCell<Vec<HWND>>,
    /// A linha que está sob o mouse, e em qual lista.
    hot: Cell<Option<(HWND, u32)>>,
    /// O botão em âmbar, que é um só.
    main: Cell<HWND>,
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
                dpi: Cell::new(dpi_of(window)),
                is_over: Cell::new(false),
                titles: RefCell::default(),
                troubles: RefCell::default(),
                lists: RefCell::default(),
                hot: Cell::new(None),
                main: Cell::new(std::ptr::null_mut()),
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

    /// Um botão comum do Windows, que nos chama na hora do desenho. É ele que percebe o mouse.
    pub fn button(&self, words: &str, id: usize) -> HWND {
        self.child(w!("BUTTON"), words, BS_PUSHBUTTON as u32 | WS_TABSTOP, id)
    }

    /// O botão principal, que é o que se espera que a pessoa aperte para sair da tela. Cada tela tem um.
    pub fn main_button(&self, words: &str, id: usize) -> HWND {
        let button = self.button(words, id);
        let old = self.main.replace(button);
        debug_assert!(old.is_null(), "dois botões principais na mesma tela");
        button
    }

    /// Uma caixa que se marca sozinha com o clique. Quem pede precisa desenhá-la com `draw_tick`.
    pub fn tick(&self, words: &str, id: usize) -> HWND {
        self.child(w!("BUTTON"), words, BS_AUTOCHECKBOX as u32 | WS_TABSTOP, id)
    }

    /// Uma lista. O leitor de tela dá a ela o nome do rótulo criado logo antes.
    pub fn list(&self, id: usize) -> HWND {
        let style = LBS_OWNERDRAWFIXED | LBS_HASSTRINGS | LBS_NOTIFY | LBS_NOINTEGRALHEIGHT;
        let style = style as u32 | WS_TABSTOP | WS_VSCROLL;
        let list = self.child(w!("LISTBOX"), "", style, id);
        self.lists.borrow_mut().push(list);
        list
    }

    pub fn scale(&self, n: i32) -> i32 {
        self.brush().scale(n)
    }

    pub fn brush(&self) -> Brush {
        Brush {
            palette: self.palette.get(),
            dpi: self.dpi.get(),
        }
    }

    pub fn font(&self, letter: Letter) -> HFONT {
        self.fonts.get()[letter as usize]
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
            VK_RETURN if !self.is_list(message.hwnd) => {
                send(message.hwnd, BM_CLICK, 0, 0);
            }
            _ => return false,
        }
        true
    }

    fn is_list(&self, window: HWND) -> bool {
        self.lists.borrow().contains(&window)
    }

    /// Acende a linha da lista que está sob o mouse, coisa que este controle do Windows não faz sozinho.
    fn feel(&self, message: &MSG) {
        let list = message.hwnd;
        if !self.is_list(list) {
            return;
        }
        let hot = match message.message {
            WM_MOUSEMOVE | WM_MOUSEWHEEL => row_at(list, message.pt),
            WM_MOUSELEAVE => None,
            _ => return,
        };
        let hot = hot.map(|row| (list, row));
        let old = self.hot.replace(hot);
        if old == hot {
            return;
        }
        let mut track = TRACKMOUSEEVENT {
            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: list,
            dwHoverTime: 0,
        };
        // SAFETY: a lista é nossa, e as estruturas vivem durante as chamadas.
        unsafe {
            TrackMouseEvent(&mut track);
            for (list, row) in [old, hot].into_iter().flatten() {
                InvalidateRect(list, &row_area(list, row), 0);
            }
        }
    }

    /// O contorno do foco só aparece para quem está usando o teclado, e a partir daqui está.
    pub fn show_focus(&self) {
        let show = UIS_CLEAR | UISF_HIDEFOCUS << 16;
        send(self.window, WM_CHANGEUISTATE, show as usize, 0);
    }

    fn next(&self, is_back: bool) {
        self.show_focus();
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
        for list in self.lists.borrow().iter() {
            send(*list, LB_SETITEMHEIGHT, 0, self.scale(ROW) as isize);
        }
    }

    /// Veste a janela com as cores do tema em uso.
    fn dress(&self) {
        let p = Palette::current();
        self.palette.set(p);
        p.frame(self.window);
        for list in self.lists.borrow().iter() {
            p.control(*list);
        }
        let all = RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN;
        // SAFETY: a janela é nossa, e as áreas nulas querem dizer ela toda.
        unsafe { RedrawWindow(self.window, std::ptr::null(), std::ptr::null_mut(), all) };
    }

    /// A altura da letra do texto, para acertar um campo no meio do contorno dele.
    pub fn letter_height(&self) -> i32 {
        // SAFETY: a folha é da nossa janela e volta para o Windows no fim.
        unsafe {
            let dc = GetDC(self.window);
            let old = SelectObject(dc, self.font(Letter::Normal));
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
            let old = SelectObject(dc, self.font(letter));
            let done = job();
            SelectObject(dc, old);
            done
        }
    }

    /// Põe uma lista dentro do contorno dela, com folga para não cobrir os cantos redondos.
    pub fn place_list(&self, list: HWND, area: &RECT) {
        let inside = paint::inset(area, self.scale(TIGHT));
        let (wide, tall) = (inside.right - inside.left, inside.bottom - inside.top);
        // SAFETY: a lista é nossa.
        unsafe { MoveWindow(list, inside.left, inside.top, wide, tall, 0) };
    }

    /// O contorno de uma lista. Quando ela está vazia e escondida, `empty` aparece no lugar.
    pub fn draw_list_frame(&self, dc: HDC, area: &RECT, empty: Option<&[u16]>) {
        self.brush().frame(dc, area);
        if let Some(words) = empty {
            let top = area.top + self.scale(TIGHT);
            let line = RECT {
                left: area.left + self.scale(MARGIN),
                top,
                bottom: top + self.scale(ROW),
                ..*area
            };
            let muted = self.palette.get().muted;
            self.write(dc, &line, words, Letter::Normal, muted);
        }
    }

    /// O fundo de uma linha da lista, igual ao da janela de busca. Devolve onde escrever e se a linha está escolhida.
    pub fn draw_row(&self, item: &DRAWITEMSTRUCT) -> (RECT, bool) {
        let (brush, dc, mut area) = (self.brush(), item.hDC, item.rcItem);
        let p = brush.palette;
        let is_chosen = item.itemState & ODS_SELECTED != 0;
        let is_hot = self.hot.get() == Some((item.hwndItem, item.itemID));
        let back = if is_chosen {
            p.chosen
        } else if is_hot {
            p.hover
        } else {
            p.back
        };
        paint::fill(dc, &area, p.back);
        let body = RECT {
            bottom: area.bottom - 1,
            ..area
        };
        let has_focus = item.itemState & ODS_FOCUS != 0 && paint::shows_focus(self.window);
        brush.body(dc, &body, back, has_focus, is_hot);
        if is_chosen {
            brush.bar(dc, &body);
        }
        // Na mesma linha do texto de um campo, que não tem a folga da lista.
        area.left += self.scale(MARGIN - TIGHT);
        area.right -= self.scale(SMALL);
        (area, is_chosen)
    }

    /// Uma caixa de marcar ou, numa escolha de uma só, a bolinha dela.
    pub fn draw_tick(&self, draw: &NMCUSTOMDRAW, is_choice: bool) -> LRESULT {
        if !paint::is_time(draw) {
            return CDRF_DODEFAULT as LRESULT;
        }
        let brush = self.brush();
        let (dc, mut area, window) = (draw.hdc, draw.rc, draw.hdr.hwndFrom);
        let label = paint::label(window);
        let wide = self.with_letter(dc, Letter::Normal, || paint::width(dc, &label));
        paint::fill(dc, &area, brush.palette.back);
        // SAFETY: a chamada só consulta.
        let has_focus = unsafe { GetFocus() } == window && paint::shows_focus(self.window);
        let around = RECT {
            right: area.left + self.scale(TIGHT + BOX + SMALL) + wide + self.scale(SMALL),
            ..area
        };
        brush.body(dc, &around, brush.palette.back, has_focus, false);
        let side = self.scale(BOX);
        let (left, top) = (
            area.left + self.scale(TIGHT),
            area.top + (area.bottom - area.top - side) / 2,
        );
        let square = RECT {
            left,
            top,
            right: left + side,
            bottom: top + side,
        };
        let (is_on, is_hot) = (send(window, BM_GETCHECK, 0, 0) != 0, paint::is_hot(draw));
        self.with_letter(dc, Letter::Symbol, || {
            if is_choice {
                brush.radio(dc, &square, is_on, is_hot);
            } else {
                brush.check(dc, &square, is_on, is_hot);
            }
        });
        area.left = square.right + self.scale(SMALL);
        let p = brush.palette;
        let is_off = draw.uItemState & CDIS_DISABLED != 0;
        let color = if is_off { p.off } else { p.text };
        self.write(dc, &area, &label, Letter::Normal, color);
        CDRF_SKIPDEFAULT as LRESULT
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

fn row_area(list: HWND, row: u32) -> RECT {
    let mut area = RECT::default();
    send(list, LB_GETITEMRECT, row as usize, (&raw mut area) as isize);
    area
}

/// A linha que está neste ponto do monitor, se houver uma.
fn row_at(list: HWND, mut at: POINT) -> Option<u32> {
    // SAFETY: as chamadas só consultam, e o ponto vive durante elas.
    unsafe {
        ScreenToClient(list, &mut at);
        if PtInRect(&super::client_area(list), at) == 0 {
            return None;
        }
        // Abaixo da última linha a resposta ainda é ela.
        let packed = (at.y as u16 as u32) << 16 | at.x as u16 as u32;
        let row = send(list, LB_ITEMFROMPOINT, 0, packed as isize) as u32 & 0xFFFF;
        (PtInRect(&row_area(list, row), at) != 0).then_some(row)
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
            // Depois do controle, que com a roda do mouse troca as linhas de lugar.
            form.feel(&message);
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
        WM_CTLCOLORLISTBOX => return Some(form.color(w as HDC, p.text, p.back)),
        WM_CTLCOLOREDIT => return Some(form.color(w as HDC, p.text, p.field)),
        WM_NOTIFY => {
            // SAFETY: todo aviso começa por um NMHDR, e o código dele diz qual é a estrutura inteira. Aqui só os botões mandam este.
            unsafe {
                let header = &*(l as *const NMHDR);
                if header.code != NM_CUSTOMDRAW {
                    return None;
                }
                let (is_main, cues) = (
                    header.hwndFrom == form.main.get(),
                    paint::shows_focus(form.window),
                );
                let draw = &*(l as *const NMCUSTOMDRAW);
                return Some(form.brush().button(draw, is_main, cues));
            }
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

/// A letra do texto, a mesma em negrito e a dos símbolos. Quem pede apaga depois.
fn fonts(dpi: u32) -> [HFONT; 3] {
    [
        letter(dpi, SCREEN_TEXT, false),
        letter(dpi, SCREEN_TEXT, true),
        symbols(SYMBOL * dpi as i32 / 96),
    ]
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

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Graphics::Gdi::ClientToScreen;

    #[test]
    fn linha_sob_o_mouse_e_achada_e_o_vazio_nao_conta() {
        const WIDE: i32 = 200;
        let style = (LBS_NOINTEGRALHEIGHT | LBS_HASSTRINGS) as u32 | WS_POPUP | WS_VSCROLL;
        let list = create(w!("LISTBOX"), "", style, std::ptr::null_mut(), 0);
        // SAFETY: a lista é deste teste, e nem chega a aparecer.
        unsafe { MoveWindow(list, 0, 0, WIDE, ROW * 4, 0) };
        send(list, LB_SETITEMHEIGHT, 0, ROW as isize);
        let at = |x, y| {
            let mut point = POINT { x, y };
            // SAFETY: a chamada só faz a conta no ponto.
            unsafe { ClientToScreen(list, &mut point) };
            row_at(list, point)
        };
        assert_eq!(at(5, 5), None);
        for word in ["um", "dois"] {
            send(list, LB_ADDSTRING, 0, wide(word).as_ptr() as isize);
        }
        assert_eq!(
            [at(5, 0), at(5, ROW - 1), at(5, ROW)],
            [Some(0), Some(0), Some(1)]
        );
        // Abaixo da última linha e fora da lista não há nada para acender.
        assert_eq!(
            [at(5, ROW * 2), at(-1, 5), at(5, -1), at(WIDE, 5)],
            [None; 4]
        );
        for _ in 0..20 {
            send(list, LB_ADDSTRING, 0, wide("mais").as_ptr() as isize);
        }
        send(list, LB_SETTOPINDEX, 7, 0);
        assert_eq!(at(5, ROW + 1), Some(8));
        // SAFETY: a lista é deste teste.
        unsafe { DestroyWindow(list) };
    }
}
