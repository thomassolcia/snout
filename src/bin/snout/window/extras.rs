//! The columns with what each file says about itself, on the window's side. `gather.rs` is what fetches the values.

use super::columns::{self, Column};
use super::{App, repaint, send};
use crate::export;
use crate::extras::{self, Extra, fields};
pub use crate::gather::Gather;
use snout::design::*;
use snout::fold::to_utf16;
use snout::paint::{self, Ink};
use snout::pipe::wide;
use snout::prefs;
use snout::property;
use snout::protocol::Row;
use snout::runs;
use snout::search::Order;
use snout::setup::SETTINGS;
use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
use windows_sys::Win32::Graphics::Gdi::HDC;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

/// Values for some row arrived.
pub const FACTS: u32 = WM_APP + 21;

/// The open counts changed, in this window or in another.
pub const COUNTED: u32 = WM_APP + 24;

/// Removes from the extra columns the ones that today come from the index, and returns the ones that take their place and the order, if it was by one of them.
fn settle(
    extras: &mut Vec<Extra>,
    order: &mut extras::Order,
) -> (Vec<Column>, Option<(Order, bool)>) {
    let mut columns = Vec::new();
    extras.retain(|extra| match Column::of_field(&extra.field) {
        Some(column) => {
            columns.push(column);
            false
        }
        None => true,
    });
    let by = order.as_ref().and_then(|(field, is_descending)| {
        Some((Column::of_field(field)?.order(), *is_descending))
    });
    if by.is_some() {
        *order = None;
    }
    (columns, by)
}

impl App {
    pub fn load_extras(&self) {
        // If they cannot be read, the list opens with only the usual columns, and nothing is written over them until the user touches them.
        let (mut extras, mut order) = extras::load(SETTINGS).unwrap_or_default();
        let (columns, by) = settle(&mut extras, &mut order);
        let shown = columns::bits(&self.columns.borrow());
        let shown = columns.iter().fold(shown, |all, c| all | 1 << *c as u32);
        self.columns.replace(columns::chosen_columns(shown));
        if let Some(by) = by {
            self.order.set(by);
        }
        self.gather.reset(fields(&extras));
        self.extra_order.replace(order);
        self.extras.replace(extras);
    }

    /// Saves the columns, the widths and the order, if anything changed.
    pub fn save_extras(&self) {
        let now = (
            self.extras.borrow().clone(),
            self.extra_order.borrow().clone(),
        );
        if extras::load(SETTINGS).is_ok_and(|old| old != now) {
            _ = extras::save(SETTINGS, &now.0, &now.1);
        }
    }

    /// Adds or removes a column. Returns whether it now shows, or `None` if there are already too many columns.
    pub fn toggle_extra(&self, field: &str, label: &str) -> Option<bool> {
        self.keep_widths();
        let at = self.extras.borrow().iter().position(|e| e.field == field);
        let mut extras = self.extras.borrow_mut();
        match at {
            Some(at) => _ = extras.remove(at),
            None if extras.len() == extras::MOST => return None,
            None => extras.push(Extra::new(field, label)),
        }
        self.gather.reset(fields(&extras));
        drop(extras);
        // The list cannot stay sorted by a column that is gone.
        let is_sorted = matches!(&*self.extra_order.borrow(), Some((by, _)) if by == field);
        if at.is_some() && is_sorted {
            self.extra_order.replace(None);
            self.search();
        }
        if !self.look.get().is_grid() {
            self.insert_columns();
            self.fit_columns();
            // The list only redoes the bottom scroll bar when it counts the items.
            let (total, how) = (self.view.borrow().total as usize, LVSICF_NOSCROLL as isize);
            send(self.list, LVM_SETITEMCOUNT, total, how);
        }
        self.save_extras();
        repaint(self.list);
        Some(at.is_none())
    }

    /// Counts the opens of these items, and the list of each window shows the new number.
    pub fn count_runs(&self, rows: &[Row]) {
        let paths: Vec<_> = rows.iter().map(Row::path).collect();
        _ = runs::add(SETTINGS, paths.iter().map(Vec::as_slice));
        prefs::tell_all(COUNTED);
    }

    pub fn refresh_runs(&self) {
        let extras = self.extras.borrow();
        if extras.iter().any(|extra| property::is_run(&extra.field)) {
            self.gather.reset(fields(&extras));
            repaint(self.list);
        }
    }

    /// Clicking the same title again reverses the order. The opens start with the most opened and the most recent, which is what people look for.
    pub fn sort_by_extra(&self, at: usize) {
        let Some(field) = self.extras.borrow().get(at).map(|e| e.field.clone()) else {
            return;
        };
        let is_descending = match &*self.extra_order.borrow() {
            Some((by, is_descending)) if *by == field => !is_descending,
            _ => property::is_run(&field),
        };
        self.set_extra_order(field, is_descending);
    }

    pub fn set_extra_order(&self, field: String, is_descending: bool) {
        self.extra_order.replace(Some((field, is_descending)));
        self.mark_order();
        self.search();
    }

    /// Who tells this window that values arrived.
    fn bell(&self) -> impl Fn() + Send + 'static {
        let window = self.window as isize;
        // SAFETY: the call only leaves a message, and a window that has already closed does not receive it.
        move || _ = unsafe { PostMessageW(window as HWND, FACTS, 0, 0) }
    }

    pub fn facts_arrived(&self) {
        self.gather.heard();
        repaint(self.list);
    }

    pub fn insert_extras(&self) {
        let start = self.columns.borrow().len();
        for (at, extra) in self.extras.borrow().iter().enumerate() {
            let mut title = wide(extra.title());
            let new = LVCOLUMNW {
                mask: LVCF_TEXT | LVCF_WIDTH | LVCF_FMT,
                fmt: LVCFMT_LEFT,
                cx: self.scale(extra.width),
                pszText: title.as_mut_ptr(),
                ..Default::default()
            };
            let at = start + at;
            send(self.list, LVM_INSERTCOLUMNW, at, (&raw const new) as LPARAM);
        }
    }

    /// Gives the columns their width back, at the scale of the monitor the window is on.
    pub fn scale_extras(&self) {
        let start = self.columns.borrow().len();
        for (at, extra) in self.extras.borrow().iter().enumerate() {
            let width = self.scale(extra.width) as isize;
            send(self.list, LVM_SETCOLUMNWIDTH, start + at, width);
        }
    }

    pub fn keep_extra_widths(&self) {
        let (start, dpi) = (self.columns.borrow().len(), self.dpi.get() as i32);
        for (at, extra) in self.extras.borrow_mut().iter_mut().enumerate() {
            let width = (self.width_at(start + at) * 96 + dpi / 2) / dpi;
            if width > 0 {
                extra.width = width;
            }
        }
    }

    /// The title of one of these columns and, if it is the one that sorts the list, whether it goes from largest to smallest.
    pub fn extra_title(&self, at: usize) -> Option<(String, Option<bool>)> {
        let extras = self.extras.borrow();
        let extra = extras.get(at)?;
        let order = self.extra_order.borrow();
        let order = order.as_ref().filter(|order| order.0 == extra.field);
        Some((extra.title().to_owned(), order.map(|order| order.1)))
    }

    pub fn draw_extras(&self, dc: HDC, area: &RECT, mut left: i32, row: &Row, ink: Ink) {
        let extras = self.extras.borrow();
        if extras.is_empty() {
            return;
        }
        let texts = self.gather.of(row, self.bell()).unwrap_or_default();
        let start = self.columns.borrow().len();
        for (at, text) in texts.iter().enumerate().take(extras.len()) {
            let wide = self.width_at(start + at);
            let cell = RECT {
                left: left + self.scale(SMALL),
                right: left + wide - self.scale(SMALL),
                ..*area
            };
            left += wide;
            paint::text(dc, &cell, &to_utf16(text.as_bytes()), &[], ink);
        }
    }

    /// The ones on screen, to go with the exported list. The grid has no columns.
    pub fn shown_extras(&self) -> Vec<export::Extra> {
        if self.look.get().is_grid() {
            return Vec::new();
        }
        let extras = self.extras.borrow();
        let one = |extra: &Extra| export::Extra {
            field: extra.field.clone(),
            title: extra.title().to_owned(),
        };
        extras.iter().map(one).collect()
    }

    /// What the cell says, for a screen reader.
    pub fn extra_text(&self, row: &Row, at: usize) -> Option<String> {
        if at >= self.extras.borrow().len() {
            return None;
        }
        self.gather.of(row, self.bell())?.get(at).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn column_that_moved_to_the_index_changes_place_and_stays() {
        let mut extras = vec![
            Extra::new("System.DateCreated", "Data da criação"),
            Extra::new("System.Author", "Autores"),
            Extra::new("System.FileAttributes", "Atributos"),
        ];
        let mut order = Some(("System.DateCreated".to_owned(), true));
        let (columns, by) = settle(&mut extras, &mut order);
        assert_eq!(columns, [Column::Created, Column::Attributes]);
        assert_eq!(by, Some((Order::Created, true)));
        assert_eq!((extras.len(), &*extras[0].field), (1, "System.Author"));
        assert_eq!(order, None);

        let mut order = Some(("System.Author".to_owned(), false));
        assert_eq!(settle(&mut extras, &mut order), (Vec::new(), None));
        assert_eq!(order, Some(("System.Author".to_owned(), false)));
    }
}
