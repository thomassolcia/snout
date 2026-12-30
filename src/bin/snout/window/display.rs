//! What shows of the window, according to what the user chose under View, and what a click does in the list.

use super::{App, Column, is_down, repaint, send};
use crate::actions::Action;
use crate::format::{self, Local};
use crate::tastes::{Taste, Tastes};
use snout::client::View;
use snout::design::{ROW, SMALL};
use snout::paint;
use std::sync::Arc;
use windows_sys::Win32::Foundation::{LPARAM, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, ScreenToClient,
};
use windows_sys::Win32::UI::Controls::{LVHITTESTINFO, LVM_SUBITEMHITTEST, NMITEMACTIVATE};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_CONTROL, VK_SHIFT};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// What the window loses when it takes the whole screen. A maximized one also stops being so, otherwise Windows would keep it above the taskbar.
const FRAME: u32 = WS_OVERLAPPEDWINDOW | WS_MAXIMIZE;

/// The largest file the size column needs to show whole, whatever the unit.
const HUGE: u64 = 999_999_999_999;

/// What a click on an item does, if it does anything besides selecting.
fn clicked(tastes: Tastes, is_double: bool, column: Option<Column>) -> Option<Action> {
    if is_double == tastes.has(Taste::OneClick) {
        return None;
    }
    let is_folder = column == Some(Column::Folder) && tastes.has(Taste::OpenFolder);
    Some(if is_folder {
        Action::Reveal
    } else {
        Action::Open
    })
}

impl App {
    /// Sets the window according to the tastes that have just changed.
    pub fn follow_tastes(&self, old: Tastes) {
        let new = self.tastes.get();
        let has_changed = |taste| new.has(taste) != old.has(taste);
        if new.text != old.text {
            self.fit_text(old.text);
        }
        if new.units != old.units {
            format::list_in(new.units);
            self.fit_units();
            repaint(self.list);
        }
        if has_changed(Taste::MenuBar) {
            self.set_bar();
        }
        if has_changed(Taste::Foot) {
            self.arrange();
        }
        if has_changed(Taste::Stripes) {
            repaint(self.list);
        }
        if has_changed(Taste::HideAll) {
            self.search();
        }
    }

    /// Widens the size column if the numbers in the new unit do not fit. A cut off size would look like another one.
    fn fit_units(&self) {
        let sample: Vec<u16> = Local::current().listed(HUGE).encode_utf16().collect();
        let mut wide = 0;
        self.with_dc(self.list, |dc| {
            self.with_font(dc, super::LISTED, || wide = paint::width(dc, &sample));
        });
        let dpi = self.dpi.get() as i32;
        let least = (wide * 96 + dpi - 1) / dpi + SMALL * 2;
        self.keep_widths();
        let mut widths = self.widths.get();
        let size = &mut widths[Column::Size as usize];
        if *size < least {
            *size = least;
            self.widths.set(widths);
            self.put_widths();
            self.fit_columns();
        }
    }

    /// Whether the status bar is showing. Someone who hides it still sees it while there is a message in it, because only there does Snout say that an export has finished.
    pub fn has_foot(&self) -> bool {
        self.tastes.get().has(Taste::Foot) || self.is_saying.get()
    }

    /// The status bar message appeared or left.
    pub fn follow_saying(&self) {
        if !self.tastes.get().has(Taste::Foot) {
            self.arrange();
        }
    }

    /// What the status bar takes up, with the line above it.
    pub fn foot_height(&self) -> i32 {
        if self.has_foot() {
            self.scale(ROW) + 1
        } else {
            0
        }
    }

    /// Shows the hidden menu bar while Alt is using it. Returns whether it took care of the key.
    pub fn menu_by_alt(&self, w: WPARAM, l: LPARAM) -> bool {
        let bar = self.spare_bar.get();
        // With space, Alt opens the window menu, which is not on the bar.
        if bar.is_null() || l == b' ' as isize {
            return false;
        }
        if self.is_full() {
            self.whole_menu(bar, l as usize);
            return true;
        }
        // SAFETY: the window and the bar are ours. The middle call only returns when the menu closes, and if the bar was rebuilt in the meantime, the one on the window is destroyed by whoever rebuilt it.
        unsafe {
            SetMenu(self.window, bar);
            DefWindowProcW(self.window, WM_SYSCOMMAND, w, l);
            if self.spare_bar.get() == bar {
                SetMenu(self.window, std::ptr::null_mut());
            }
        }
        true
    }

    pub fn is_full(&self) -> bool {
        self.before.get().is_some()
    }

    /// Takes the whole screen, with no title, menus or taskbar, or goes back to how it was.
    pub fn toggle_full(&self) {
        // SAFETY: the window is ours, and the structure came from Windows itself.
        unsafe {
            let style = GetWindowLongW(self.window, GWL_STYLE) as u32;
            if let Some(before) = self.before.take() {
                let style = style | WS_OVERLAPPEDWINDOW;
                SetWindowLongW(self.window, GWL_STYLE, style as i32);
                SetWindowPlacement(self.window, &before);
                let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED;
                SetWindowPos(self.window, std::ptr::null_mut(), 0, 0, 0, 0, flags);
                self.set_bar();
            } else {
                self.before.set(Some(self.placement()));
                self.set_bar();
                SetWindowLongW(self.window, GWL_STYLE, (style & !FRAME) as i32);
                self.cover_screen();
            }
        }
    }

    /// Stretches the window over the monitor it is on. It also serves for when the monitor changes size.
    pub fn cover_screen(&self) {
        let mut screen = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: the window is ours and the structure has the size given.
        unsafe {
            let monitor = MonitorFromWindow(self.window, MONITOR_DEFAULTTONEAREST);
            GetMonitorInfoW(monitor, &mut screen);
            let to = screen.rcMonitor;
            let (wide, tall) = (to.right - to.left, to.bottom - to.top);
            let flags = SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_FRAMECHANGED;
            let none = std::ptr::null_mut();
            SetWindowPos(self.window, none, to.left, to.top, wide, tall, flags);
        }
    }

    /// Where the window is, to save it. In full screen it is where it was before.
    pub fn placement(&self) -> WINDOWPLACEMENT {
        self.before.get().unwrap_or_else(|| {
            let mut now = WINDOWPLACEMENT {
                length: size_of::<WINDOWPLACEMENT>() as u32,
                ..Default::default()
            };
            // SAFETY: the structure has the size given and is only filled in.
            unsafe { GetWindowPlacement(self.window, &mut now) };
            now
        })
    }

    /// Whether the list only shows after the user types. That of a saved list always shows, because it is what they wanted to see.
    pub fn hides_all(&self) -> bool {
        self.shelf.is_none() && self.tastes.get().has(Taste::HideAll)
    }

    /// What the list shows of a result: nothing, if it is the one from before the user typed and they prefer it that way.
    pub fn seen(&self, view: Arc<View>) -> Arc<View> {
        if view.serial <= self.unseen.get() {
            Arc::new(view.emptied())
        } else {
            view
        }
    }

    /// Whether the list is empty only because no one typed anything.
    pub fn is_idle(&self) -> bool {
        self.view.borrow().serial <= self.unseen.get()
    }

    /// Removes the search and the filter, without taking the keyboard to the field. Ctrl+Z still brings the text back.
    pub fn clear_search(&self) {
        if self.asked.borrow().is_empty() && self.kind.get().is_none() {
            return;
        }
        let old = self.serial.get();
        self.mark_filter(None);
        self.rewrite("");
        // A field that was already empty does not say it changed.
        if self.serial.get() == old {
            self.search();
        }
    }

    /// A click on the list, single or double.
    pub fn list_clicked(&self, at: &NMITEMACTIVATE, is_double: bool) {
        // With Ctrl or Shift, a click is selecting several.
        let is_choosing = !is_double && (is_down(VK_CONTROL) || is_down(VK_SHIFT));
        if at.iItem < 0 || is_choosing {
            return;
        }
        let column = self.columns.borrow().get(at.iSubItem as usize).copied();
        if let Some(action) = clicked(self.tastes.get(), is_double, column) {
            self.act(action);
        }
    }

    /// Whether the mouse is over an item that a single click would already open.
    pub fn is_on_link(&self) -> bool {
        if !self.tastes.get().has(Taste::OneClick) {
            return false;
        }
        let mut at = POINT::default();
        // SAFETY: the window is ours and the structure is only filled in.
        unsafe {
            GetCursorPos(&mut at);
            ScreenToClient(self.list, &mut at);
        }
        let mut hit = LVHITTESTINFO {
            pt: at,
            ..Default::default()
        };
        send(self.list, LVM_SUBITEMHITTEST, 0, (&raw mut hit) as isize) >= 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lists::TestKey;

    fn with(all: &[Taste]) -> Tastes {
        let key = &TestKey::new(&format!("clique-{}", all.len())).0;
        for taste in all {
            Tastes::keep(key, *taste, true).unwrap();
        }
        Tastes::load(key)
    }

    #[test]
    fn click_opens_the_item_or_the_folder_as_chosen() {
        let (name, folder) = (Some(Column::Name), Some(Column::Folder));
        let now = with(&[]);
        assert_eq!(clicked(now, false, name), None);
        assert_eq!(clicked(now, true, name), Some(Action::Open));
        assert_eq!(clicked(now, true, folder), Some(Action::Open));

        let now = with(&[Taste::OpenFolder]);
        assert_eq!(clicked(now, false, folder), None);
        assert_eq!(clicked(now, true, folder), Some(Action::Reveal));
        assert_eq!(clicked(now, true, name), Some(Action::Open));

        // With a single click, the second one from someone who still double-clicks cannot open it again.
        let now = with(&[Taste::OpenFolder, Taste::OneClick]);
        assert_eq!(clicked(now, true, name), None);
        assert_eq!(clicked(now, false, name), Some(Action::Open));
        assert_eq!(clicked(now, false, folder), Some(Action::Reveal));
        assert_eq!(clicked(now, false, None), Some(Action::Open));
    }
}
