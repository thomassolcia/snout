//! As buscas do histórico que começam com o que está sendo digitado, embaixo do campo.
//!
//! Elas não podem atrapalhar quem já sabe o que quer. Só aparecem quando a digitação para um instante, o Enter só escolhe uma que as setas apontaram, e o Esc as dispensa até o campo ser esvaziado. O teclado continua no campo o tempo todo: a lista nunca fica com o foco.

use super::{App, is_down, repaint, send, unpacked};
use crate::history;
use crate::tastes::Taste;
use snout::design::*;
use snout::fold::to_utf16;
use snout::hotkey::HotKey;
use snout::paint::{self, Ink};
use snout::pipe::wide;
use snout::setup::SETTINGS;
use snout::text::text;
use std::cell::{Cell, RefCell};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{ClientToScreen, HDC};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Accessibility::NotifyWinEvent;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::w;

/// O relógio que espera a digitação parar, e quanto ela precisa parar, em milissegundos. Quem digita depressa passa pela palavra inteira sem ver a lista.
pub const PAUSE: usize = 4;
const PAUSED_FOR: u32 = 350;

#[derive(Default)]
pub struct Hints {
    /// A lista, que só existe enquanto está na tela.
    window: Cell<HWND>,
    all: RefCell<Vec<String>>,
    /// A que está acesa, e se foram as setas que a acenderam. O mouse parado onde a lista abriu não pode decidir o que o Enter faz.
    at: Cell<Option<usize>>,
    by_keys: Cell<bool>,
    /// Onde o mouse estava quando a lista abriu.
    rest: Cell<(i32, i32)>,
    is_typing: Cell<bool>,
    is_dismissed: Cell<bool>,
}

impl Hints {
    /// O texto do campo só chama a lista quando muda pela mão de quem digita.
    pub fn hear(&self, message: &MSG) {
        let is_letter = message.wParam >= b' ' as usize || message.wParam == VK_BACK as usize;
        self.is_typing
            .set(message.message == WM_CHAR && is_letter && !is_down(VK_CONTROL));
    }
}

/// A linha seguinte ou a anterior. Entre a última e a primeira há um passo sem nenhuma, que é o texto como a pessoa o deixou.
fn step(at: Option<usize>, is_down: bool, count: usize) -> Option<usize> {
    match (at, is_down) {
        (None, true) => Some(0),
        (None, false) => count.checked_sub(1),
        (Some(at), true) => Some(at + 1).filter(|at| *at < count),
        (Some(at), false) => at.checked_sub(1),
    }
}

impl App {
    /// O texto do campo mudou.
    pub fn text_typed(&self) {
        let hints = &self.hints;
        let is_empty = self.asked.borrow().is_empty();
        if is_empty || !hints.is_typing.get() {
            hints.is_dismissed.set(false);
            return self.close_hints();
        }
        if hints.is_dismissed.get() || !self.tastes.get().has(Taste::Suggest) {
            return;
        }
        if hints.window.get().is_null() {
            // SAFETY: a janela é nossa. Com o relógio já andando, a espera recomeça.
            unsafe { SetTimer(self.window, PAUSE, PAUSED_FOR, None) };
        } else {
            self.show_hints();
        }
    }

    /// Mostra as que servem para o texto de agora, ou tira a lista se nenhuma servir.
    pub fn show_hints(&self) {
        // SAFETY: a janela é nossa, e a outra chamada só consulta.
        let has_focus = unsafe {
            KillTimer(self.window, PAUSE);
            GetFocus() == self.edit
        };
        let all = history::suggestions(&history::load(SETTINGS), &self.asked.borrow());
        if all.is_empty() || !has_focus {
            return self.close_hints();
        }
        let hints = &self.hints;
        hints.at.set(None);
        hints.by_keys.set(false);
        let is_new = hints.window.get().is_null();
        if is_new && !self.make_hints() {
            return;
        }
        let list = hints.window.get();
        send(list, LB_RESETCONTENT, 0, 0);
        for search in &all {
            send(list, LB_ADDSTRING, 0, wide(search).as_ptr() as isize);
        }
        let field = self.field();
        let mut at = POINT {
            x: field.left,
            y: field.bottom + self.scale(THICK),
        };
        let wide = self.scale(HINTS_WIDE).min(field.right - field.left);
        let tall = self.scale(ROW) * all.len() as i32 + self.scale(TIGHT) * 2;
        hints.all.replace(all);
        // SAFETY: as janelas são nossas, e o ponto só é convertido. A lista aparece sem tirar a vez da janela.
        unsafe {
            if is_new {
                let mut mouse = POINT::default();
                GetCursorPos(&mut mouse);
                hints.rest.set((mouse.x, mouse.y));
            }
            ClientToScreen(self.window, &mut at);
            let how = SWP_NOACTIVATE | SWP_SHOWWINDOW;
            SetWindowPos(list, HWND_TOP, at.x, at.y, wide, tall, how);
        }
        repaint(list);
    }

    fn make_hints(&self) -> bool {
        let style = LBS_OWNERDRAWFIXED | LBS_HASSTRINGS | LBS_NOINTEGRALHEIGHT;
        // SAFETY: os textos vivem durante a chamada. A lista pertence à janela, que é quem recebe os avisos dela e a leva junto quando some.
        let list = unsafe {
            CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                w!("LISTBOX"),
                wide(text().hints_title).as_ptr(),
                WS_POPUP | style as u32,
                0,
                0,
                0,
                0,
                self.window,
                std::ptr::null_mut(),
                GetModuleHandleW(std::ptr::null()),
                std::ptr::null(),
            )
        };
        if list.is_null() {
            return false;
        }
        self.hints.window.set(list);
        self.palette.get().popup(list);
        // Ao mudar a linha acesa, o controle a desenharia na hora com as cores dele. Quem pede o desenho somos nós.
        send(list, WM_SETREDRAW, 0, 0);
        send(list, LB_SETITEMHEIGHT, 0, self.scale(ROW) as isize);
        let app = std::ptr::from_ref(self) as usize;
        // SAFETY: a lista é nossa, e o `App` só sai da memória depois dela.
        unsafe { SetWindowSubclass(list, Some(procedure), 1, app) };
        true
    }

    pub fn close_hints(&self) {
        let list = self.hints.window.replace(std::ptr::null_mut());
        // SAFETY: as janelas são nossas. Um relógio que não está andando a chamada ignora.
        unsafe {
            KillTimer(self.window, PAUSE);
            if !list.is_null() {
                DestroyWindow(list);
            }
        }
        self.hints.all.take();
        self.hints.at.set(None);
    }

    /// Uma tecla com a lista na tela. Devolve se ela era da lista.
    pub fn hint_key(&self, pressed: &HotKey) -> bool {
        let hints = &self.hints;
        if hints.window.get().is_null() || pressed.ctrl || pressed.alt || pressed.shift {
            return false;
        }
        let chosen = hints.at.get().filter(|_| hints.by_keys.get());
        match (pressed.key, chosen) {
            (VK_DOWN | VK_UP, _) => {
                let count = hints.all.borrow().len();
                hints.by_keys.set(true);
                self.point_hint(step(chosen, pressed.key == VK_DOWN, count));
            }
            (VK_ESCAPE, _) => {
                hints.is_dismissed.set(true);
                self.close_hints();
            }
            (VK_RETURN | VK_TAB, Some(at)) => self.take_hint(at),
            (VK_RETURN | VK_TAB | VK_PRIOR | VK_NEXT, _) => {
                self.close_hints();
                return false;
            }
            _ => return false,
        }
        true
    }

    fn point_hint(&self, at: Option<usize>) {
        let hints = &self.hints;
        if hints.at.replace(at) == at {
            return;
        }
        let list = hints.window.get();
        send(list, LB_SETCURSEL, at.unwrap_or(usize::MAX), 0);
        repaint(list);
        // O teclado não sai do campo, então é daqui que um leitor de tela sabe em qual linha as setas estão.
        // SAFETY: o aviso não leva endereço.
        unsafe {
            match at {
                Some(at) => NotifyWinEvent(EVENT_OBJECT_FOCUS, list, OBJID_CLIENT, at as i32 + 1),
                None => NotifyWinEvent(EVENT_OBJECT_FOCUS, self.edit, OBJID_CLIENT, 0),
            }
        }
    }

    fn take_hint(&self, at: usize) {
        let search = self.hints.all.borrow().get(at).cloned();
        self.close_hints();
        if let Some(search) = search {
            self.hints.is_typing.set(false);
            self.write(&search);
        }
    }

    fn hint_under(&self, l: LPARAM) -> Option<usize> {
        let down = unpacked(l).y - self.scale(TIGHT);
        let at = usize::try_from(down.div_euclid(self.scale(ROW))).ok()?;
        (at < self.hints.all.borrow().len()).then_some(at)
    }

    fn draw_hints(&self, dc: HDC, area: &RECT) {
        let p = self.palette.get();
        paint::fill(dc, area, p.line);
        paint::fill(dc, &paint::inset(area, self.scale(HAIR).max(1)), p.back);
        let (tight, tall) = (self.scale(TIGHT), self.scale(ROW));
        let typed = self.asked.borrow();
        for (at, search) in self.hints.all.borrow().iter().enumerate() {
            let top = tight + tall * at as i32;
            let body = RECT {
                left: tight,
                top,
                right: area.right - tight,
                bottom: top + tall,
            };
            let is_on = self.hints.at.get() == Some(at);
            let (back, front, muted) = if is_on {
                (p.chosen, p.on_chosen, p.muted_on_chosen)
            } else {
                (p.back, p.text, p.muted)
            };
            self.brush().body(dc, &body, back, false, false);
            // O símbolo e o texto ficam embaixo da lupa e do texto do campo.
            let symbol = RECT {
                left: self.scale(MARGIN),
                right: self.scale(MARGIN + SYMBOL),
                ..body
            };
            self.with_font(dc, 2, || {
                paint::symbol(dc, &symbol, sign::HISTORY, muted);
            });
            let line = RECT {
                left: symbol.right + self.scale(SMALL),
                right: body.right - self.scale(SMALL),
                ..body
            };
            let raw = search.as_bytes();
            let marks = super::in_units(raw, &history::found(search, &typed));
            let ink = Ink {
                text: front,
                back,
                mark: p.mark,
                on_mark: p.on_mark,
            };
            self.with_font(dc, 0, || {
                paint::text(dc, &line, &to_utf16(raw), &marks, ink);
            });
        }
    }

    /// Uma mensagem da lista. `None` deixa com o Windows.
    fn hint_message(&self, message: u32, l: LPARAM) -> Option<LRESULT> {
        match message {
            WM_ERASEBKGND => return Some(1),
            WM_PAINT => {
                let list = self.hints.window.get();
                paint::buffered(list, |dc, area| self.draw_hints(dc, area));
            }
            WM_MOUSEACTIVATE => return Some(MA_NOACTIVATE as LRESULT),
            WM_MOUSEMOVE => {
                let mut mouse = POINT::default();
                // SAFETY: o ponto só é preenchido.
                unsafe { GetCursorPos(&mut mouse) };
                // Abrir a lista embaixo do mouse também manda este aviso, e isso não é ninguém apontando.
                if (mouse.x, mouse.y) != self.hints.rest.replace((mouse.x, mouse.y)) {
                    self.hints.by_keys.set(false);
                    self.point_hint(self.hint_under(l));
                }
            }
            WM_LBUTTONUP => {
                if let Some(at) = self.hint_under(l) {
                    self.take_hint(at);
                }
            }
            // O controle pegaria o foco para ele.
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_RBUTTONDOWN | WM_RBUTTONUP | WM_MBUTTONDOWN => {}
            _ => return None,
        }
        Some(0)
    }
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    app: usize,
) -> LRESULT {
    // SAFETY: `app` é o endereço de um `App`, que só sai da memória depois de todas as janelas dele.
    unsafe {
        let app = &*(app as *const App);
        let is_ours = app.hints.window.get() == window;
        let ours = is_ours.then(|| app.hint_message(message, l)).flatten();
        ours.unwrap_or_else(|| DefSubclassProc(window, message, w, l))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setas_passam_pelo_texto_digitado_entre_a_ultima_e_a_primeira() {
        assert_eq!(step(None, true, 3), Some(0));
        assert_eq!(step(Some(1), true, 3), Some(2));
        assert_eq!(step(Some(2), true, 3), None);
        assert_eq!(step(None, false, 3), Some(2));
        assert_eq!(step(Some(0), false, 3), None);
        assert_eq!(step(None, false, 0), None);
    }

    #[test]
    fn so_a_digitacao_chama_a_lista() {
        let hints = Hints::default();
        let hear = |message, key| {
            hints.hear(&MSG {
                message,
                wParam: key,
                ..Default::default()
            });
            hints.is_typing.get()
        };
        assert!(hear(WM_CHAR, 'a' as usize));
        assert!(hear(WM_CHAR, 'ç' as usize));
        assert!(hear(WM_CHAR, VK_BACK as usize));
        // Colar e desfazer também chegam como letras, abaixo do espaço.
        assert!(!hear(WM_CHAR, 0x16));
        assert!(!hear(WM_CHAR, 0x1A));
        assert!(!hear(WM_LBUTTONDOWN, 'a' as usize));
    }
}
