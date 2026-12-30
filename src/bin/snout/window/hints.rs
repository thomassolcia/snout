//! The searches from the history that start with what is being typed, below the field.
//!
//! They cannot get in the way of someone who already knows what they want. They only show up when typing stops for an instant, Enter only picks one the arrows pointed at, and Esc dismisses them until the field is emptied. The keyboard stays in the field the whole time: the list never gets the focus.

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

/// The timer that waits for typing to stop.
pub const PAUSE: usize = 4;

#[derive(Default)]
pub struct Hints {
    /// The list, which only exists while it is on screen.
    window: Cell<HWND>,
    all: RefCell<Vec<String>>,
    /// The one that is lit, and whether the arrows were what lit it. The mouse resting where the list opened cannot decide what Enter does.
    at: Cell<Option<usize>>,
    by_keys: Cell<bool>,
    /// Where the mouse was when the list opened.
    rest: Cell<(i32, i32)>,
    is_typing: Cell<bool>,
    is_dismissed: Cell<bool>,
}

impl Hints {
    /// The text of the field only calls the list when it changes by the hand of whoever is typing.
    pub fn hear(&self, message: &MSG) {
        let is_letter = message.wParam >= b' ' as usize || message.wParam == VK_BACK as usize;
        self.is_typing
            .set(message.message == WM_CHAR && is_letter && !is_down(VK_CONTROL));
    }
}

impl App {
    /// The text of the field changed.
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
            // SAFETY: the window is ours. With the timer already running, the wait starts over.
            unsafe { SetTimer(self.window, PAUSE, history::PAUSE.as_millis() as u32, None) };
        } else {
            self.show_hints();
        }
    }

    /// Shows the ones that fit the current text, or removes the list if none does.
    pub fn show_hints(&self) {
        // SAFETY: the window is ours, and the other call only queries.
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
        // SAFETY: the windows are ours, and the point is only converted. The list shows up without taking the turn from the window.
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
        // SAFETY: the texts live during the call. The list belongs to the window, which is the one that receives its notices and takes it along when it goes away.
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
        // On changing the lit row, the control would draw it right away with its own colors. We are the ones who ask for the drawing.
        send(list, WM_SETREDRAW, 0, 0);
        send(list, LB_SETITEMHEIGHT, 0, self.scale(ROW) as isize);
        let app = std::ptr::from_ref(self) as usize;
        // SAFETY: the list is ours, and the `App` only leaves memory after it.
        unsafe { SetWindowSubclass(list, Some(procedure), 1, app) };
        true
    }

    pub fn close_hints(&self) {
        let list = self.hints.window.replace(std::ptr::null_mut());
        // SAFETY: the windows are ours. The call ignores a timer that is not running.
        unsafe {
            KillTimer(self.window, PAUSE);
            if !list.is_null() {
                DestroyWindow(list);
            }
        }
        self.hints.all.take();
        self.hints.at.set(None);
    }

    /// A key with the list on screen. Returns whether it belonged to the list.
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
                self.point_hint(history::step(chosen, pressed.key == VK_DOWN, count));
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
        // The keyboard does not leave the field, so this is how a screen reader knows which row the arrows are on.
        // SAFETY: the notice carries no address.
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
            // The symbol and the text sit below the magnifying glass and the text of the field.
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

    /// A message of the list. `None` leaves it to Windows.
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
                // SAFETY: the point is only filled in.
                unsafe { GetCursorPos(&mut mouse) };
                // Opening the list under the mouse also sends this notice, and that is not someone pointing.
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
            // The control would take the focus for itself.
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
    // SAFETY: `app` is the address of an `App`, which only leaves memory after all of its windows.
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
    fn only_typing_calls_up_the_list() {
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
        // Pasting and undoing also arrive as characters, below space.
        assert!(!hear(WM_CHAR, 0x16));
        assert!(!hear(WM_CHAR, 0x1A));
        assert!(!hear(WM_LBUTTONDOWN, 'a' as usize));
    }
}
