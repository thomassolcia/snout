//! A janelinha do instalador, do desinstalador e da ajuda: um ícone, um título, um texto e até dois botões.
//!
//! Quem usa pergunta e espera a resposta, como numa caixa de mensagem. A janela é a mesma do começo ao fim e só troca de conteúdo.

use crate::fold::to_utf16;
use crate::paint::{self, ICON, Ink, load_icon};
use crate::pipe::wide;
use crate::setup;
use crate::text::text;
use crate::theme::Palette;
use std::cell::Cell;
use std::io;
use std::sync::mpsc::{TryRecvError, channel};
use windows_sys::Win32::Foundation::{
    ERROR_CLASS_ALREADY_EXISTS, HWND, LPARAM, LRESULT, RECT, WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontIndirectW, DC_BRUSH, DT_CALCRECT, DT_NOPREFIX, DT_WORDBREAK,
    DeleteObject, DrawTextW, EndPaint, GetDC, GetStockObject, HDC, HFONT, InvalidateRect,
    PAINTSTRUCT, RDW_ALLCHILDREN, RDW_ERASE, RDW_INVALIDATE, RedrawWindow, ReleaseDC, SelectObject,
    SetBkColor, SetDCBrushColor, SetTextColor,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemServices::SS_NOPREFIX;
use windows_sys::Win32::UI::Controls::{DRAWITEMSTRUCT, ODS_FOCUS, ODS_NOFOCUSRECT, ODS_SELECTED};
use windows_sys::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForWindow, GetSystemMetricsForDpi, SystemParametersInfoForDpi,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, GetFocus, SetFocus, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT, VK_TAB,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::{PCWSTR, w};

const CLASS: PCWSTR = w!("snout_panel");
const STYLE: WINDOW_STYLE = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
const TICK: usize = 1;

/// Medidas em pixels de uma tela a 100%.
const WIDTH: i32 = 500;
const HEIGHT: i32 = 288;
const EDGE: i32 = 28;
const BADGE: i32 = 80;
const TEXT_LEFT: i32 = EDGE + BADGE + 24;
const TITLE_TOP: i32 = 26;
const BODY_TOP: i32 = 66;
const BUTTON: i32 = 34;
const BUTTON_WIDTH: i32 = 104;
const BAR_TOP: i32 = 78;

/// O que a janela mostra. Botão com texto vazio não aparece.
#[derive(Clone, Copy, Default)]
pub struct Page<'a> {
    pub title: &'a str,
    pub body: &'a str,
    pub primary: &'a str,
    pub secondary: &'a str,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Choice {
    Primary,
    /// O segundo botão, Esc ou fechar a janela.
    Secondary,
}

struct State {
    window: HWND,
    /// A janela que espera esta fechar, ou nulo.
    owner: HWND,
    /// Altura em pixels de uma tela a 100%. Cresce se o texto precisar.
    tall: Cell<i32>,
    title: HWND,
    body: HWND,
    buttons: [HWND; 2],
    choice: Cell<Option<Choice>>,
    is_busy: Cell<bool>,
    /// Posição da barra de andamento, que só vai e volta: não há como saber quanto falta.
    step: Cell<i32>,
    palette: Cell<Palette>,
    fonts: Cell<[HFONT; 2]>,
    badge: Cell<HICON>,
    small: Cell<HICON>,
    dpi: Cell<u32>,
}

pub struct Panel(&'static State);

fn send(window: HWND, message: u32, w: usize, l: isize) -> isize {
    // SAFETY: quem chama passa uma mensagem cujos parâmetros valem durante a chamada.
    unsafe { SendMessageW(window, message, w, l) }
}

/// A mensagem do Windows sem o número no fim, que só interessa a quem programa.
fn explain(error: &io::Error) -> String {
    let full = error.to_string();
    let end = full.find(" (os error ").unwrap_or(full.len());
    full[..end].to_owned()
}

impl Panel {
    pub fn open() -> io::Result<Self> {
        Self::open_over(std::ptr::null_mut())
    }

    /// Abre no meio de outra janela, que não responde enquanto esta existir.
    #[expect(
        clippy::not_unsafe_ptr_arg_deref,
        reason = "HWND é só o número de uma janela, e o Windows recusa um que não exista"
    )]
    pub fn open_over(owner: HWND) -> io::Result<Self> {
        // SAFETY: chamadas comuns da interface do Windows, todas nesta thread. Os textos de `w!` são constantes.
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
            if RegisterClassExW(&class) == 0 {
                let error = io::Error::last_os_error();
                if error.raw_os_error() != Some(ERROR_CLASS_ALREADY_EXISTS as i32) {
                    return Err(error);
                }
            }
            let create = |class, title, style, parent, id: isize| {
                CreateWindowExW(
                    0,
                    class,
                    title,
                    style,
                    CW_USEDEFAULT,
                    CW_USEDEFAULT,
                    0,
                    0,
                    parent,
                    id as _,
                    instance,
                    std::ptr::null(),
                )
            };
            let style = if owner.is_null() {
                STYLE
            } else {
                STYLE & !WS_MINIMIZEBOX
            };
            let window = create(CLASS, w!("Snout"), style, owner, 0);
            if window.is_null() {
                return Err(io::Error::last_os_error());
            }
            let child =
                |class, style, id| create(class, std::ptr::null(), WS_CHILD | style, window, id);
            let button = BS_OWNERDRAW as u32 | WS_TABSTOP;
            let state = Box::leak(Box::new(State {
                window,
                owner,
                tall: Cell::new(HEIGHT),
                title: child(w!("STATIC"), WS_VISIBLE | SS_NOPREFIX, 0),
                body: child(w!("STATIC"), WS_VISIBLE | SS_NOPREFIX, 0),
                buttons: [
                    child(w!("BUTTON"), button, 1),
                    child(w!("BUTTON"), button, 2),
                ],
                choice: Cell::new(None),
                is_busy: Cell::new(false),
                step: Cell::new(0),
                palette: Cell::new(Palette::current()),
                fonts: Cell::new([std::ptr::null_mut(); 2]),
                badge: Cell::new(std::ptr::null_mut()),
                small: Cell::new(std::ptr::null_mut()),
                dpi: Cell::new(GetDpiForWindow(window)),
            }));
            SetWindowLongPtrW(window, GWLP_USERDATA, (&raw const *state) as isize);
            state.palette.get().frame(window);
            state.fit_dpi();
            state.center();
            if !owner.is_null() {
                EnableWindow(owner, 0);
            }
            Ok(Self(state))
        }
    }

    /// Mostra a página e espera a resposta.
    pub fn ask(&self, page: &Page) -> Choice {
        self.0.choice.set(None);
        self.0.show(page);
        self.0.pump(|| self.0.choice.get().is_some());
        self.0.choice.get().unwrap_or(Choice::Secondary)
    }

    /// Mostra o andamento enquanto `job` trabalha em outra thread. A janela não fecha até ele terminar.
    pub fn work<T: Send + 'static>(
        &self,
        title: &str,
        job: impl FnOnce() -> T + Send + 'static,
    ) -> T {
        self.0.is_busy.set(true);
        self.0.step.set(0);
        self.0.show(&Page {
            title,
            ..Page::default()
        });
        let (done, wait) = channel();
        std::thread::spawn(move || _ = done.send(job()));
        // SAFETY: a janela é nossa. É o relógio que acorda o laço abaixo, além de mover a barra.
        unsafe { SetTimer(self.0.window, TICK, 16, None) };
        let mut result = Err(TryRecvError::Empty);
        self.0.pump(|| {
            result = wait.try_recv();
            !matches!(result, Err(TryRecvError::Empty))
        });
        // SAFETY: a janela e o relógio são nossos.
        unsafe { KillTimer(self.0.window, TICK) };
        self.0.is_busy.set(false);
        result.expect("a tarefa terminou sem resultado")
    }

    /// Pergunta, faz e conta como foi. Responder "Não" ao Windows volta para a pergunta. Devolve o que foi escolhido na última página, ou `None` se nada foi feito.
    pub fn guide(
        &self,
        start: &Page,
        doing: &str,
        job: fn() -> io::Result<()>,
        done: &Page,
    ) -> Option<Choice> {
        let mut reason = String::new();
        loop {
            let failed = Page {
                title: text().failed,
                body: &reason,
                primary: text().retry,
                secondary: text().close,
            };
            let page = if reason.is_empty() { start } else { &failed };
            if self.ask(page) == Choice::Secondary {
                return None;
            }
            match self.work(doing, job) {
                Ok(()) => return Some(self.ask(done)),
                Err(e) if setup::was_refused(&e) => reason.clear(),
                Err(e) => reason = explain(&e),
            }
        }
    }
}

impl Drop for Panel {
    fn drop(&mut self) {
        let state = self.0;
        // SAFETY: a janela, as letras e os ícones são nossos. O `State` fica, porque o Windows ainda manda mensagens durante a destruição.
        unsafe {
            // Antes de fechar esta, senão o Windows passa a vez para a janela de outro programa.
            if !state.owner.is_null() {
                EnableWindow(state.owner, 1);
            }
            DestroyWindow(state.window);
            for font in state.fonts.replace([std::ptr::null_mut(); 2]) {
                DeleteObject(font);
            }
            for icon in [&state.badge, &state.small] {
                DestroyIcon(icon.replace(std::ptr::null_mut()));
            }
        }
    }
}

impl State {
    fn scale(&self, n: i32) -> i32 {
        n * self.dpi.get() as i32 / 96
    }

    fn pump(&self, mut is_over: impl FnMut() -> bool) {
        let mut message = MSG::default();
        // SAFETY: a estrutura só é preenchida e repassada.
        unsafe {
            while !is_over() {
                if GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) <= 0 {
                    // O aviso de encerrar chega uma vez só, e quem está em volta também precisa dele.
                    PostQuitMessage(0);
                    break;
                }
                if message.message != WM_KEYDOWN || !self.key(message.wParam as u16) {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
        }
    }

    fn is_shown(window: HWND) -> bool {
        // SAFETY: a chamada só consulta um botão nosso. `IsWindowVisible` não serve: ela também olha a janela em volta, que na primeira página ainda não apareceu.
        unsafe { GetWindowLongPtrW(window, GWL_STYLE) as u32 & WS_VISIBLE != 0 }
    }

    fn key(&self, key: u16) -> bool {
        if self.is_busy.get() {
            return false;
        }
        let [primary, secondary] = self.buttons;
        // SAFETY: as chamadas só consultam e mudam o foco entre botões nossos.
        unsafe {
            let focus = GetFocus();
            match key {
                VK_ESCAPE => self.choice.set(Some(Choice::Secondary)),
                VK_RETURN if focus == secondary || !Self::is_shown(primary) => {
                    self.choice.set(Some(Choice::Secondary));
                }
                VK_RETURN => self.choice.set(Some(Choice::Primary)),
                VK_TAB | VK_LEFT | VK_RIGHT => {
                    // O contorno do foco só aparece para quem está usando o teclado.
                    let show = UIS_CLEAR | UISF_HIDEFOCUS << 16;
                    send(self.window, WM_CHANGEUISTATE, show as usize, 0);
                    let next = if focus == primary { secondary } else { primary };
                    if Self::is_shown(next) {
                        SetFocus(next);
                    }
                }
                _ => return false,
            }
        }
        true
    }

    fn show(&self, page: &Page) {
        // SAFETY: as janelas são nossas e os textos vivem durante as chamadas.
        unsafe {
            SetWindowTextW(self.title, wide(page.title).as_ptr());
            SetWindowTextW(self.body, wide(page.body).as_ptr());
            let labels = [page.primary, page.secondary];
            for (button, label) in self.buttons.into_iter().zip(labels) {
                SetWindowTextW(button, wide(label).as_ptr());
                EnableWindow(button, !label.is_empty() as i32);
                let how = if label.is_empty() { SW_HIDE } else { SW_SHOWNA };
                ShowWindow(button, how);
            }
            self.fit_body();
            self.arrange();
            ShowWindow(self.window, SW_SHOWNORMAL);
            let first = if page.primary.is_empty() { 1 } else { 0 };
            if Self::is_shown(self.buttons[first]) {
                SetFocus(self.buttons[first]);
            }
            self.redraw();
        }
    }

    fn redraw(&self) {
        // SAFETY: a janela é nossa.
        unsafe {
            RedrawWindow(
                self.window,
                std::ptr::null(),
                std::ptr::null_mut(),
                RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN,
            );
        }
    }

    /// Tudo o que depende da escala do monitor.
    fn fit_dpi(&self) {
        let mut metrics = NONCLIENTMETRICSW {
            cbSize: size_of::<NONCLIENTMETRICSW>() as u32,
            ..Default::default()
        };
        // SAFETY: a estrutura tem o tamanho informado, e as fontes e os ícones antigos só são apagados depois de trocados.
        unsafe {
            SystemParametersInfoForDpi(
                SPI_GETNONCLIENTMETRICS,
                metrics.cbSize,
                (&raw mut metrics).cast(),
                0,
                self.dpi.get(),
            );
            let mut font = metrics.lfMessageFont;
            font.lfHeight = font.lfHeight * 7 / 6;
            let normal = CreateFontIndirectW(&font);
            font.lfHeight = font.lfHeight * 3 / 2;
            font.lfWeight = 600;
            let big = CreateFontIndirectW(&font);
            let old = self.fonts.replace([normal, big]);
            let [primary, secondary] = self.buttons;
            for window in [self.body, primary, secondary] {
                send(window, WM_SETFONT, normal as usize, 0);
            }
            send(self.title, WM_SETFONT, big as usize, 0);
            for font in old.into_iter().filter(|f| !f.is_null()) {
                DeleteObject(font);
            }
            let badge = self.badge.replace(load_icon(self.scale(BADGE)));
            let side = GetSystemMetricsForDpi(SM_CXSMICON, self.dpi.get());
            let small = self.small.replace(load_icon(side));
            let shown = self.small.get() as isize;
            send(self.window, WM_SETICON, ICON_SMALL as usize, shown);
            for icon in [badge, small].into_iter().filter(|i| !i.is_null()) {
                DestroyIcon(icon);
            }
        }
    }

    /// Dá à janela a altura de que o texto precisa.
    fn fit_body(&self) {
        let mut area = RECT {
            right: self.scale(WIDTH - TEXT_LEFT - EDGE),
            ..Default::default()
        };
        // SAFETY: o buffer tem o tamanho informado, contando o zero do fim, e com DT_CALCRECT o texto só é medido.
        unsafe {
            let mut units = vec![0; GetWindowTextLengthW(self.body) as usize + 1];
            GetWindowTextW(self.body, units.as_mut_ptr(), units.len() as i32);
            let how = DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX;
            self.with_dc(self.body, |dc| {
                DrawTextW(dc, units.as_ptr(), -1, &mut area, how);
            });
        }
        let tall = tall_for(area.bottom * 96 / self.dpi.get() as i32 + 1);
        if self.tall.replace(tall) != tall {
            self.center();
        }
    }

    /// Põe a janela no meio da tela, ou da janela de quem a abriu, do tamanho certo para o conteúdo.
    fn center(&self) {
        let (mut area, mut outer) = (RECT::default(), RECT::default());
        outer.right = self.scale(WIDTH);
        outer.bottom = self.scale(self.tall.get());
        // SAFETY: as estruturas só são preenchidas e a janela é nossa.
        unsafe {
            AdjustWindowRectExForDpi(&mut outer, STYLE, 0, 0, self.dpi.get());
            if self.owner.is_null() || GetWindowRect(self.owner, &mut area) == 0 {
                SystemParametersInfoW(SPI_GETWORKAREA, 0, (&raw mut area).cast(), 0);
            }
            let (wide, tall) = (outer.right - outer.left, outer.bottom - outer.top);
            SetWindowPos(
                self.window,
                std::ptr::null_mut(),
                area.left + (area.right - area.left - wide) / 2,
                area.top + (area.bottom - area.top - tall) / 2,
                wide,
                tall,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }

    fn arrange(&self) {
        let place = |window, left, top, wide, tall| {
            // SAFETY: a janela é nossa.
            unsafe { MoveWindow(window, left, top, wide, tall, 0) };
        };
        let s = |n| self.scale(n);
        let (left, room) = (s(TEXT_LEFT), s(WIDTH - TEXT_LEFT - EDGE));
        place(
            self.title,
            left,
            s(TITLE_TOP),
            room,
            s(BODY_TOP - TITLE_TOP),
        );
        let foot = s(self.tall.get() - EDGE - BUTTON);
        // SAFETY: a chamada só mede o texto de um controle nosso.
        let is_empty = unsafe { GetWindowTextLengthW(self.body) } == 0;
        let body = body_height(is_empty, self.tall.get());
        place(self.body, left, s(BODY_TOP), room, s(body));
        let mut right = s(WIDTH - EDGE);
        for button in self.buttons.into_iter().rev() {
            if Self::is_shown(button) {
                let label = label(button);
                let mut wide = 0;
                self.with_dc(button, |dc| wide = paint::width(dc, &label));
                let wide = (wide + s(40)).max(s(BUTTON_WIDTH));
                place(button, right - wide, foot, wide, s(BUTTON));
                right -= wide + s(8);
            }
        }
    }

    /// Empresta a folha de desenho de uma janela, já com a letra do texto.
    fn with_dc(&self, window: HWND, draw: impl FnOnce(HDC)) {
        // SAFETY: a folha é devolvida logo depois do uso, com a letra que tinha.
        unsafe {
            let dc = GetDC(window);
            let old = SelectObject(dc, self.fonts.get()[0]);
            draw(dc);
            SelectObject(dc, old);
            ReleaseDC(window, dc);
        }
    }

    /// Desenha a barra em três pedaços que não se sobrepõem, para ela não piscar.
    fn draw_bar(&self, dc: HDC) {
        let (left, right) = (self.scale(TEXT_LEFT), self.scale(WIDTH - EDGE));
        let (top, palette) = (self.scale(BAR_TOP), self.palette.get());
        let long = (right - left) / 4;
        let start = left + swing(self.step.get(), right - left - long);
        for (from, to, color) in [
            (left, start, palette.line),
            (start, start + long, palette.accent),
            (start + long, right, palette.line),
        ] {
            let part = RECT {
                left: from,
                top,
                right: to,
                bottom: top + self.scale(4),
            };
            paint::fill(dc, &part, color);
        }
    }

    fn draw_button(&self, item: &DRAWITEMSTRUCT) {
        let (p, area) = (self.palette.get(), item.rcItem);
        let is_primary = item.hwndItem == self.buttons[0];
        let is_pressed = item.itemState & ODS_SELECTED != 0;
        let (back, front, line) = match (is_primary, is_pressed) {
            (true, false) => (p.button, p.on_button, p.button),
            (true, true) => (p.mark, p.on_mark, p.accent),
            (false, false) => (p.field, p.text, p.line),
            (false, true) => (p.chosen, p.on_chosen, p.line),
        };
        paint::fill(item.hDC, &area, line);
        paint::fill(item.hDC, &inset(&area, 1), back);
        if item.itemState & ODS_FOCUS != 0 && item.itemState & ODS_NOFOCUSRECT == 0 {
            let thick = self.scale(2);
            paint::fill(item.hDC, &inset(&area, thick), front);
            paint::fill(item.hDC, &inset(&area, thick + 1), back);
        }
        paint::soften(item.hDC, &area, p.back);
        let label = label(item.hwndItem);
        let mut middle = area;
        middle.left += (area.right - area.left - paint::width(item.hDC, &label)) / 2;
        let ink = Ink {
            text: front,
            ..Ink::default()
        };
        paint::text(item.hDC, &middle, &label, &[], ink);
    }

    fn paint(&self) {
        let mut info = PAINTSTRUCT::default();
        // SAFETY: a folha vale entre o começo e o fim do desenho.
        unsafe {
            let dc = BeginPaint(self.window, &mut info);
            paint::fill(dc, &info.rcPaint, self.palette.get().back);
            let (edge, side) = (self.scale(EDGE), self.scale(BADGE));
            let none = std::ptr::null_mut();
            DrawIconEx(
                dc,
                edge,
                edge,
                self.badge.get(),
                side,
                side,
                0,
                none,
                DI_NORMAL,
            );
            if self.is_busy.get() {
                self.draw_bar(dc);
            }
            EndPaint(self.window, &info);
        }
    }

    fn handle(&self, message: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        match message {
            WM_COMMAND if w as u32 >> 16 == BN_CLICKED => match w & 0xFFFF {
                1 => self.choice.set(Some(Choice::Primary)),
                2 => self.choice.set(Some(Choice::Secondary)),
                _ => return None,
            },
            WM_CLOSE => {
                if !self.is_busy.get() {
                    self.choice.set(Some(Choice::Secondary));
                }
            }
            WM_TIMER => {
                self.step.set(self.step.get() + self.scale(4).max(1));
                self.with_dc(self.window, |dc| self.draw_bar(dc));
            }
            WM_ERASEBKGND => return Some(1),
            WM_PAINT => self.paint(),
            // SAFETY: nesta mensagem `l` aponta para a descrição do botão a desenhar.
            WM_DRAWITEM => unsafe { self.draw_button(&*(l as *const DRAWITEMSTRUCT)) },
            WM_CTLCOLORSTATIC => {
                let p = self.palette.get();
                let is_body = l as HWND == self.body;
                // SAFETY: a folha é a do controle que perguntou, e o pincel é do sistema.
                unsafe {
                    let dc = w as HDC;
                    SetTextColor(dc, if is_body { p.muted } else { p.text });
                    SetBkColor(dc, p.back);
                    SetDCBrushColor(dc, p.back);
                    return Some(GetStockObject(DC_BRUSH) as LRESULT);
                }
            }
            WM_SETTINGCHANGE | WM_SYSCOLORCHANGE | WM_THEMECHANGED => {
                self.palette.set(Palette::current());
                self.palette.get().frame(self.window);
                self.redraw();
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
                    InvalidateRect(self.window, std::ptr::null(), 0);
                }
                self.arrange();
                self.redraw();
            }
            _ => return None,
        }
        Some(0)
    }
}

/// Altura do texto. Vazio ele não ocupa nada, senão cobriria a barra de andamento, que fica no mesmo lugar.
fn body_height(is_empty: bool, tall: i32) -> i32 {
    if is_empty {
        0
    } else {
        tall - EDGE - BUTTON - 8 - BODY_TOP
    }
}

/// A altura da janela para um texto desta altura.
fn tall_for(body: i32) -> i32 {
    (BODY_TOP + body + 8 + BUTTON + EDGE).max(HEIGHT)
}

fn inset(area: &RECT, by: i32) -> RECT {
    RECT {
        left: area.left + by,
        top: area.top + by,
        right: area.right - by,
        bottom: area.bottom - by,
    }
}

fn label(button: HWND) -> Vec<u16> {
    let mut units = [0; 64];
    // SAFETY: o buffer tem o tamanho informado.
    let len = unsafe { GetWindowTextW(button, units.as_mut_ptr(), units.len() as i32) };
    to_utf16(String::from_utf16_lossy(&units[..len as usize]).as_bytes())
}

/// Vai de 0 a `end` e volta, sem parar.
fn swing(step: i32, end: i32) -> i32 {
    let end = end.max(1);
    let at = step.rem_euclid(2 * end);
    at.min(2 * end - at)
}

unsafe extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: o endereço guardado é o de um `State` que nunca é liberado. Antes de ele existir, o valor é nulo.
    unsafe {
        let state = (GetWindowLongPtrW(window, GWLP_USERDATA) as *const State).as_ref();
        if let Some(result) = state.and_then(|s| s.handle(message, w, l)) {
            return result;
        }
        DefWindowProcW(window, message, w, l)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn erro_aparece_sem_o_numero() {
        let error = io::Error::from_raw_os_error(5);
        let shown = explain(&error);
        assert!(!shown.is_empty() && !shown.contains("os error"), "{shown}");
        assert_eq!(explain(&io::Error::other("sem número")), "sem número");
    }

    #[test]
    fn texto_vazio_nao_cobre_a_barra() {
        assert!(BODY_TOP + body_height(true, HEIGHT) <= BAR_TOP);
        assert!(BODY_TOP + body_height(false, HEIGHT) > BAR_TOP);
    }

    #[test]
    fn janela_cresce_so_se_o_texto_precisar() {
        assert_eq!(tall_for(20), HEIGHT);
        for body in [20, 152, 153, 400] {
            assert!(body_height(false, tall_for(body)) >= body, "{body}");
        }
    }

    #[test]
    fn barra_vai_e_volta_sem_sair_do_trilho() {
        assert_eq!(
            [0, 10, 90, 100, 110, 200, 210].map(|n| swing(n, 100)),
            [0, 10, 90, 100, 90, 0, 10]
        );
        assert!((0..500).all(|n| (0..=7).contains(&swing(n, 7))));
        assert_eq!(swing(50, 0), 0);
    }
}
