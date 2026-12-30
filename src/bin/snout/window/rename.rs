//! Renaming in the list itself, as in Explorer.
//!
//! The edit field belongs to the Windows control. Here it only gets our colors and the right place, and the list stops updating while it is open, so the name doesn't end up on another item.

use super::{App, Column, send};
use crate::actions;
use crate::batch::{FORBIDDEN, tidy};
use crate::tastes::Taste;
use snout::design::{NAME_LEAST, TIGHT};
use snout::fold::to_utf16;
use snout::kind::extension;
use snout::paint;
use snout::protocol::Row;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// How many characters of the name start out selected: without the extension, which is almost never what one wants to change.
fn stem(row: &Row) -> usize {
    let extension = extension(&row.name);
    let end = row.name.len() - extension.len();
    if row.is_dir || extension.is_empty() || end <= 1 {
        to_utf16(&row.name).len()
    } else {
        to_utf16(&row.name[..end - 1]).len()
    }
}

/// The name that counts after the edit, or `None` if there is nothing to change. Windows ignores spaces and periods at the end, and with them the name would look different.
fn new_name(old: &[u16], typed: &str) -> Option<String> {
    let name = tidy(typed);
    let is_same = name == String::from_utf16_lossy(old);
    (!name.is_empty() && !is_same).then(|| name.to_owned())
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    app: usize,
) -> LRESULT {
    // SAFETY: `app` is the address of an `App`, which only leaves memory after all of its windows, and in WM_WINDOWPOSCHANGING `l` points to the structure that Windows is going to read.
    unsafe {
        let app = &*(app as *const App);
        match message {
            // The control wants the field to be the size of the text and in the place where it would draw the name.
            WM_WINDOWPOSCHANGING => {
                if let Some(area) = app.rename_area() {
                    let place = &mut *(l as *mut WINDOWPOS);
                    (place.x, place.y) = (area.left, area.top);
                    (place.cx, place.cy) = (area.right - area.left, area.bottom - area.top);
                }
            }
            WM_CHAR if char::from_u32(w as u32).is_some_and(|c| FORBIDDEN.contains(c)) => {
                MessageBeep(MB_ICONWARNING);
                return 0;
            }
            _ => {}
        }
        DefSubclassProc(window, message, w, l)
    }
}

impl App {
    /// Opens the editing of the name on the selected item.
    pub fn start_rename(&self) {
        if let Some(at) = self.selected() {
            // SAFETY: the window is ours. The list only edits with the focus on it.
            unsafe { SetFocus(self.list) };
            send(self.list, LVM_ENSUREVISIBLE, at as usize, 0);
            self.renames.set(true);
            send(self.list, LVM_EDITLABELW, at as usize, 0);
            self.renames.set(false);
        }
    }

    /// The list says it is about to open the edit. Returns whether to prevent it.
    pub fn rename_opening(&'static self, at: i32) -> bool {
        // A second click on the same name also starts the edit, but for someone who opens with one click it is just one more request to open.
        if self.tastes.get().has(Taste::OneClick) && !self.renames.get() {
            return true;
        }
        let only = self.only.borrow().clone();
        let Some((place, row)) = only.filter(|c| c.0 as i32 == at) else {
            return true;
        };
        if !actions::Action::Rename.suits(std::slice::from_ref(&row)) {
            return true;
        }
        let field = send(self.list, LVM_GETEDITCONTROL, 0, 0) as HWND;
        let end = stem(&row);
        self.renaming.replace(Some((place, row)));
        // SAFETY: the field is a control of our list, and the `App` only leaves memory after it.
        unsafe {
            SetWindowSubclass(field, Some(procedure), 1, self as *const _ as usize);
            self.give_menu(field);
            // Right after this notification the list selects the whole name, so our selection has to come later.
            PostMessageW(field, EM_SETSEL, 0, end as isize);
        }
        false
    }

    /// `typed` is null when the user gave up.
    ///
    /// # Safety
    /// If not null, `typed` must end in zero.
    pub unsafe fn rename_closing(&self, typed: *const u16) {
        let Some((_, row)) = self.renaming.replace(None) else {
            return;
        };
        if !typed.is_null() {
            // SAFETY: the text ends in zero, as the notification guarantees.
            let typed = unsafe {
                let len = (0..).take_while(|i| *typed.add(*i) != 0).count();
                String::from_utf16_lossy(std::slice::from_raw_parts(typed, len))
            };
            if let Some(name) = new_name(&to_utf16(&row.name), &typed) {
                self.renamed.set(true);
                actions::rename(&row, &name, self.window);
            }
        }
        // What arrived during the edit was left waiting, and the list is still closing the field.
        // SAFETY: the window is ours.
        unsafe { PostMessageW(self.window, super::ARRIVED, 0, 0) };
    }

    /// The name cell, without the icon.
    fn rename_area(&self) -> Option<RECT> {
        let renaming = self.renaming.borrow();
        let (at, _) = renaming.as_ref()?;
        let mut area = RECT {
            left: LVIR_BOUNDS as i32,
            ..Default::default()
        };
        send(
            self.list,
            LVM_GETITEMRECT,
            *at as usize,
            (&raw mut area) as isize,
        );
        // The border and the inner margin of the field, so the letters don't move when the edit starts.
        let (aside, above) = (self.scale(TIGHT) + 1, 2);
        if self.look.get().is_grid() {
            let name = self.name_area(&area);
            return Some(RECT {
                left: name.left - 1,
                top: name.top - above,
                right: name.right + 1,
                bottom: name.bottom + above,
            });
        }
        debug_assert_eq!(self.columns.borrow()[0], Column::Name);
        let start = area.left + self.name_start();
        let mut tall = 0;
        self.with_dc(self.list, |dc| {
            self.with_font(dc, super::LISTED, || tall = paint::height(dc));
        });
        let top = area.top + (area.bottom - area.top - tall) / 2 - above;
        Some(RECT {
            left: start - aside,
            top,
            right: (area.left + self.width_at(0) - self.scale(TIGHT))
                .max(start + self.scale(NAME_LEAST)),
            bottom: top + tall + above * 2,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(name: &str, is_dir: bool) -> Row {
        Row {
            is_dir,
            name: name.as_bytes().to_vec(),
            ..Default::default()
        }
    }

    #[test]
    fn selects_the_name_without_the_extension() {
        assert_eq!(stem(&row("ação.txt", false)), 4);
        assert_eq!(stem(&row("pacote.tar.gz", false)), 10);
        assert_eq!(stem(&row("LEIAME", false)), 6);
        // In a folder the period is part of the name, and in ".gitignore" nothing would be left selected.
        assert_eq!(stem(&row("v1.2", true)), 4);
        assert_eq!(stem(&row(".gitignore", false)), 10);
    }

    #[test]
    fn only_renames_if_the_name_really_changed() {
        let old = to_utf16("nota.txt".as_bytes());
        assert_eq!(new_name(&old, "nota.txt"), None);
        assert_eq!(new_name(&old, "  nota.txt. "), None);
        assert_eq!(new_name(&old, "   "), None);
        assert_eq!(new_name(&old, "..."), None);
        assert_eq!(new_name(&old, " Nota.txt"), Some("Nota.txt".into()));
        assert_eq!(new_name(&old, ".env"), Some(".env".into()));
        // Half of a UTF-16 pair comes back from the field as another character, without anyone having typed anything.
        let odd = [u16::from(b'a'), 0xD800];
        assert_eq!(new_name(&odd, &String::from_utf16_lossy(&odd)), None);
        assert_eq!(new_name(&odd, "a"), Some("a".into()));
    }
}
