//! The field that takes a shortcut instead of text, used in Options and in the shortcuts screen.
//!
//! Inside it is a button, which takes the keyboard without letting anyone type. The keys that move around the screen still do that.

use super::form::{Form, Letter};
use super::is_down;
use snout::design::MARGIN;
use snout::hotkey::HotKey;
use snout::paint;
use windows_sys::Win32::Foundation::{LPARAM, LRESULT};
use windows_sys::Win32::UI::Controls::{CDRF_DODEFAULT, CDRF_SKIPDEFAULT, NMCUSTOMDRAW};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// What the user did with the field focused.
#[derive(Debug, PartialEq)]
pub enum Press {
    /// Not meant for the field.
    Pass,
    /// Only the repeat of a key that is still held down.
    Again,
    /// One of them was released, and what counts is what is stored. Releasing Alt alone would open the window menu, so the message stops here.
    Released {
        is_ours: bool,
    },
    /// Backspace or Del, with nothing else.
    Clear,
    /// The modifiers that are held down, while the main key is still missing.
    Held(String),
    Key(HotKey),
}

pub fn read(message: u32, key: VIRTUAL_KEY, l: LPARAM) -> Press {
    let marks = [is_down(VK_CONTROL), is_down(VK_MENU), is_down(VK_SHIFT)];
    understand(message, key, l >> 30 & 1 == 1, marks)
}

fn understand(message: u32, key: VIRTUAL_KEY, is_again: bool, marks: [bool; 3]) -> Press {
    let [ctrl, alt, shift] = marks;
    match message {
        WM_KEYDOWN | WM_SYSKEYDOWN => {}
        WM_KEYUP | WM_SYSKEYUP => {
            let is_ours = message == WM_SYSKEYUP || key == VK_MENU;
            return Press::Released { is_ours };
        }
        _ => return Press::Pass,
    }
    let is_plain = !ctrl && !alt;
    match key {
        VK_TAB | VK_ESCAPE | VK_RETURN if is_plain => Press::Pass,
        VK_F4 if alt && !ctrl && !shift => Press::Pass,
        // The Windows key and the lock keys belong to Windows.
        VK_LWIN | VK_RWIN | VK_CAPITAL | VK_NUMLOCK | VK_SCROLL => Press::Pass,
        VK_BACK | VK_DELETE if is_plain && !shift => Press::Clear,
        VK_CONTROL | VK_MENU | VK_SHIFT => Press::Held(held(marks)),
        _ if is_again => Press::Again,
        _ => Press::Key(HotKey {
            ctrl,
            alt,
            shift,
            key,
        }),
    }
}

fn held(marks: [bool; 3]) -> String {
    let names = ["Ctrl + ", "Alt + ", "Shift + "];
    let marks = marks.into_iter().zip(names).filter(|m| m.0).map(|m| m.1);
    marks.chain(["…"]).collect()
}

impl Form {
    /// Draws the field looking like a text one. `is_set` says whether there is a shortcut in it.
    pub fn draw_keys(&self, draw: &NMCUSTOMDRAW, is_set: bool) -> LRESULT {
        if !paint::is_time(draw) {
            return CDRF_DODEFAULT as LRESULT;
        }
        let p = self.palette.get();
        let (dc, mut area, field) = (draw.hdc, draw.rc, draw.hdr.hwndFrom);
        // SAFETY: the call only queries.
        let has_focus = unsafe { GetFocus() } == field;
        self.brush()
            .field(dc, &area, has_focus, paint::is_hot(draw));
        area.left += self.scale(MARGIN);
        area.right -= self.scale(MARGIN);
        let color = if is_set { p.text } else { p.muted };
        self.write(dc, &area, &paint::label(field), Letter::Normal, color);
        CDRF_SKIPDEFAULT as LRESULT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: [bool; 3] = [false; 3];
    const CTRL: [bool; 3] = [true, false, false];
    const ALT: [bool; 3] = [false, true, false];
    const SHIFT: [bool; 3] = [false, false, true];

    #[test]
    fn field_keeps_the_shortcut_and_passes_navigation_keys() {
        let down = |key, marks| understand(WM_KEYDOWN, key, false, marks);
        for (key, marks) in [
            (VK_TAB, NONE),
            (VK_TAB, SHIFT),
            (VK_ESCAPE, NONE),
            (VK_RETURN, NONE),
            (VK_F4, ALT),
            (VK_LWIN, NONE),
        ] {
            assert_eq!(down(key, marks), Press::Pass, "{key}");
        }
        assert_eq!(down(VK_DELETE, NONE), Press::Clear);
        assert_eq!(down(VK_BACK, NONE), Press::Clear);
        for (key, marks) in [
            (VK_TAB, CTRL),
            (VK_RETURN, CTRL),
            (VK_DELETE, SHIFT),
            (VK_F4, CTRL),
        ] {
            let [ctrl, alt, shift] = marks;
            let expected = HotKey {
                ctrl,
                alt,
                shift,
                key,
            };
            assert_eq!(down(key, marks), Press::Key(expected));
            // While it stays down, Windows repeats it.
            assert_eq!(understand(WM_KEYDOWN, key, true, marks), Press::Again);
        }
    }

    #[test]
    fn releasing_alt_does_not_reach_the_window_menu() {
        let up = |message, key| understand(message, key, true, NONE);
        let is = |is_ours| Press::Released { is_ours };
        assert_eq!(up(WM_KEYUP, VK_MENU), is(true));
        assert_eq!(up(WM_SYSKEYUP, VK_S), is(true));
        assert_eq!(up(WM_KEYUP, VK_CONTROL), is(false));
        assert_eq!(understand(WM_CHAR, VK_S, false, NONE), Press::Pass);
    }

    #[test]
    fn modifiers_show_up_while_the_main_key_is_missing() {
        let down = |marks| understand(WM_KEYDOWN, VK_CONTROL, false, marks);
        assert_eq!(
            down([true, true, false]),
            Press::Held("Ctrl + Alt + …".into())
        );
        assert_eq!(down(NONE), Press::Held("…".into()));
    }
}
