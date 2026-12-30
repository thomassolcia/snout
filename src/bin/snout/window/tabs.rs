//! The tabs of the window: saving the front one, bringing in another and putting the list as it was in it. What each one keeps is in `shelf`.

use super::strip::Strip;
use super::{App, PATIENCE, send, warn_if};
use crate::extras;
use crate::shelf::{Kept, MOST_KEPT, Shelf, Tab, Tabbing, print};
use crate::start::Start;
use snout::how::Manners;
use snout::pipe::wide;
use snout::search::Order;
use std::cell::{Cell, RefCell};
use windows_sys::Win32::UI::Controls::EM_SETSEL;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    PostMessageW, SC_CLOSE, SetWindowTextW, WM_SYSCOMMAND,
};

#[derive(Default)]
pub struct Tabs {
    shelf: RefCell<Shelf>,
    pub strip: Strip,
    /// The text of the field is being replaced by that of the other tab, and that is not the user typing.
    is_moving: Cell<bool>,
}

/// What a new tab starts with. What the request doesn't say stays as it was in the front one.
fn begun(start: &Start, manners: Manners, order: (Order, bool), by: extras::Order) -> Tab {
    let is_asked = start.order.is_some() || start.by.is_some();
    let by = if is_asked { start.by.clone() } else { by };
    let order = start.order.unwrap_or(order);
    Tab::new(start.text.clone(), start.kind, manners, order, by)
}

impl Tabs {
    pub fn count(&self) -> usize {
        self.shelf.borrow().count()
    }

    pub fn current(&self) -> usize {
        self.shelf.borrow().at
    }

    pub fn is_moving(&self) -> bool {
        self.is_moving.get()
    }

    pub fn can(&self, how: Tabbing) -> bool {
        self.shelf.borrow().can(how)
    }

    /// The search and the filter of a tab. `None` is the front one.
    pub fn read<T>(&self, at: usize, with: impl FnOnce(Option<&Tab>) -> T) -> T {
        with(self.shelf.borrow().get(at))
    }
}

impl App {
    pub fn tab(&self, how: Tabbing) {
        if !self.tabs.can(how) {
            return warn_if(true);
        }
        match how {
            Tabbing::New => self.new_tab(&Start::default()),
            Tabbing::Close => self.close_tab(self.tabs.current()),
            Tabbing::Reopen => self.swap_tab(Shelf::reopen),
            Tabbing::Next | Tabbing::Previous => {
                let to = self.tabs.shelf.borrow().beside(how == Tabbing::Next);
                self.go_to_tab(to);
            }
        }
    }

    pub fn new_tab(&self, start: &Start) {
        let by = self.extra_order.borrow().clone();
        let new = begun(start, self.manners.get(), self.order.get(), by);
        self.swap_tab(|shelf, now| {
            shelf.open(now);
            Some(new)
        });
        // A new tab calls for a new search.
        self.focus_search();
    }

    pub fn go_to_tab(&self, to: usize) {
        self.swap_tab(|shelf, now| shelf.go(to, now));
    }

    /// The arrows with the keyboard on the strip, where it stays after the switch.
    pub fn step_tab(&self, is_next: bool) {
        let to = self.tabs.shelf.borrow().beside(is_next);
        self.go_to_tab(to);
        if let Some(strip) = self.strip_stop() {
            // SAFETY: the window is ours.
            unsafe { SetFocus(strip) };
        }
    }

    /// Closes a tab. Closing the only one is the same as pressing the X of the window.
    pub fn close_tab(&self, at: usize) {
        if self.tabs.count() == 1 {
            // SAFETY: the window is ours.
            unsafe { PostMessageW(self.window, WM_SYSCOMMAND, SC_CLOSE as usize, 0) };
        } else if at == self.tabs.current() {
            self.swap_tab(Shelf::close);
        } else if at < self.tabs.count() {
            self.tabs.shelf.borrow_mut().close_other(at);
            self.show_strip();
        }
    }

    /// Replaces the front tab with the one `pick` returns after saving the state of the window.
    fn swap_tab(&self, pick: impl FnOnce(&mut Shelf, Tab) -> Option<Tab>) {
        self.close_hints();
        let in_list = self.end_rename();
        let now = self.as_tab();
        let next = pick(&mut self.tabs.shelf.borrow_mut(), now);
        let Some(next) = next else { return };
        self.mark_filter(next.kind);
        self.manners.set(next.manners);
        self.take_order(next.order, next.by);
        self.tabs.is_moving.set(true);
        // This way Ctrl+Z also forgets the text of the other tab, which means nothing here.
        // SAFETY: the field is ours and the text ends in zero.
        unsafe { SetWindowTextW(self.edit, wide(&next.text).as_ptr()) };
        self.tabs.is_moving.set(false);
        send(self.edit, EM_SETSEL, i32::MAX as usize, i32::MAX as isize);
        self.search();
        let mut shelf = self.tabs.shelf.borrow_mut();
        shelf.expect(self.serial.get(), next.top, next.kept);
        drop(shelf);
        self.show_strip();
        // Whoever was in the list stays in it, and whoever was anywhere else goes back to the field.
        // SAFETY: the windows are ours.
        unsafe { SetFocus(if in_list { self.list } else { self.edit }) };
    }

    /// Finishes the editing of a name, which would stay open on top of another list. Returns whether the keyboard was in the list.
    fn end_rename(&self) -> bool {
        let is_renaming = self.renaming.borrow().is_some();
        // SAFETY: the window is ours.
        unsafe {
            if is_renaming {
                SetFocus(self.list);
            }
            GetFocus() == self.list
        }
    }

    /// The state of the window, so the tab comes back the same.
    fn as_tab(&self) -> Tab {
        let is_here = self.view.borrow().serial == self.serial.get();
        if is_here {
            self.settle();
        }
        let pending = self.tabs.shelf.borrow_mut().pending(self.serial.get());
        let (top, kept) = match pending {
            Some(back) if !is_here || self.is_untouched() => back,
            _ if is_here => (self.first_shown(), self.kept()),
            _ => (0, Kept::Nothing),
        };
        Tab {
            text: self.asked.borrow().clone(),
            kind: self.kind.get(),
            manners: self.manners.get(),
            order: self.order.get(),
            by: self.extra_order.borrow().clone(),
            top,
            kept,
        }
    }

    fn kept(&self) -> Kept {
        let selection = self.selection.borrow().clone();
        let many = selection.items.len();
        if many == 0 {
            return Kept::Nothing;
        }
        if let Some((at, row)) = &*self.only.borrow() {
            return Kept::One(*at, row.clone());
        }
        let (total, list) = (self.view.borrow().total, self.view.borrow().list);
        if many == total {
            return Kept::All;
        }
        let rows = (many <= MOST_KEPT)
            .then(|| self.client.take(list, &selection.items, PATIENCE))
            .flatten();
        rows.map_or(Kept::Nothing, |rows| Kept::Many(selection, print(&rows)))
    }

    /// Whether the user has not yet scrolled the list or selected anything in it.
    fn is_untouched(&self) -> bool {
        self.first_shown() == 0 && self.selection.borrow().items.is_empty()
    }

    /// The list of the new search arrived in full: if it belongs to a tab that came back, puts the scroll position and the selection as they were.
    pub fn restore_tab(&self) {
        let (serial, list, total) = {
            let view = self.view.borrow();
            (view.serial, view.list, view.total)
        };
        let is_growing = self.is_growing();
        let back = self.tabs.shelf.borrow_mut().due(serial, is_growing);
        let Some((top, kept)) = back else { return };
        // During a long read the user may have selected something else, and that is what counts.
        if total == 0 || !self.is_untouched() {
            return;
        }
        self.scroll_to(top.min(total - 1));
        match kept {
            Kept::Nothing => {}
            Kept::One(at, row) => {
                let at = at.min(total - 1);
                self.need(at as i32, at as i32);
                let place = self.view.borrow().find(at, &row);
                if place.is_some() {
                    self.select(place);
                }
            }
            Kept::All => self.select_all(),
            Kept::Many(selection, mark) => {
                let rows = self.client.take(list, &selection.items, PATIENCE);
                if rows.is_some_and(|rows| print(&rows) == mark) {
                    self.choose(&selection);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use snout::how::Manner;

    const BY_NAME: (Order, bool) = (Order::Name, false);

    fn asks(text: &str) -> Start {
        Start {
            text: text.into(),
            ..Start::default()
        }
    }

    #[test]
    fn new_tab_follows_the_front_one_only_in_what_was_not_asked() {
        let (regex, by_size) = (Manners::NONE.toggled(Manner::Regex), (Order::Size, true));
        let empty = begun(&Start::default(), regex, by_size, None);
        assert_eq!((empty.manners, empty.order), (regex, by_size));
        // As a regular expression, the backslash of the path would mean something else.
        let ready = begun(&asks(r"c:\fotos\"), regex, by_size, None);
        assert_eq!((ready.manners, ready.order), (Manners::NONE, by_size));
        let start = Start {
            order: Some(BY_NAME),
            ..Start::default()
        };
        assert_eq!(begun(&start, regex, by_size, None).order, BY_NAME);
    }
}
