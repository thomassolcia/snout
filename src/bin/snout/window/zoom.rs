//! The size of the text in the list, which changes without touching the Windows one. The search field, the filters and the menus stay as they are.

use super::{App, Column, send};
use crate::cells::Look;
use crate::tastes::{NORMAL, Tastes, next_size};
use snout::design::{ROW, SMALL};
use snout::prefs;
use snout::setup::SETTINGS;
use windows_sys::Win32::UI::Controls::{
    ILC_COLOR32, ImageList_Create, ImageList_Destroy, ImageList_GetIconSize, LVM_SETCOLUMNWIDTH,
    LVM_SETIMAGELIST, LVSIL_SMALL,
};
use windows_sys::Win32::UI::WindowsAndMessaging::WHEEL_DELTA;

/// What is asked of the text size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Zoom {
    Larger,
    Smaller,
    Normal,
}

impl Zoom {
    /// The size that comes after `size`, or `None` if it is already that one.
    pub fn from(self, size: u32) -> Option<u32> {
        match self {
            Self::Larger => next_size(size, true),
            Self::Smaller => next_size(size, false),
            Self::Normal => (size != NORMAL).then_some(NORMAL),
        }
    }
}

/// One step of the wheel. The text grows up to the largest size and, from there on, the list turns into thumbnails. The way back is the same.
fn step(look: Look, size: u32, is_larger: bool) -> (Look, u32) {
    match next_size(size, is_larger) {
        Some(size) if !look.is_grid() => (look, size),
        _ => (look.next(is_larger), size),
    }
}

/// A size or a date that fit in the column still fits. The name and the folder split what is left, because with both growing they wouldn't fit in the window.
fn widened<const N: usize>(mut widths: [i32; N], old: u32, new: u32) -> [i32; N] {
    let (old, new) = (old as i32, new as i32);
    for column in Column::ALL {
        if !matches!(column, Column::Name | Column::Folder) {
            let width = &mut widths[column as usize];
            *width = (*width * new + old / 2) / old;
        }
    }
    widths
}

impl App {
    /// Ctrl with the mouse wheel. A touchpad sends a wheel turn in pieces.
    pub fn turn(&self, by: i32) {
        let turned = self.wheel.get() + by;
        self.wheel.set(turned % WHEEL_DELTA as i32);
        if turned.abs() >= WHEEL_DELTA as i32 {
            let size = self.tastes.get().text;
            let (look, new) = step(self.look.get(), size, turned > 0);
            self.set_look(look);
            if new != size {
                self.keep_text(new);
            }
        }
    }

    pub fn zoom(&self, how: Zoom) {
        if let Some(size) = how.from(self.tastes.get().text) {
            self.keep_text(size);
        }
    }

    fn keep_text(&self, size: u32) {
        super::warn_if(Tastes::keep_text(SETTINGS, size).is_err());
        prefs::announce();
    }

    /// Rebuilds the list at the current size, without taking off the screen what was in it.
    pub fn fit_text(&self, old: u32) {
        let first = self.first_shown();
        self.keep_widths();
        let new = self.tastes.get().text;
        self.widths.set(widened(self.widths.get(), old, new));
        self.set_fonts();
        self.fit_rows();
        self.put_widths();
        self.fit_columns();
        self.lay_out();
        self.scroll_to(first);
        super::repaint(self.list);
    }

    /// Gives the columns their saved widths.
    pub fn put_widths(&self) {
        if self.look.get().is_grid() {
            return;
        }
        for (at, column) in self.columns.borrow().iter().enumerate() {
            let width = self.scale(self.widths.get()[*column as usize]);
            send(self.list, LVM_SETCOLUMNWIDTH, at, width as isize);
        }
    }

    /// The height of the rows follows that of the text, and never cuts the icon.
    pub fn fit_rows(&self) {
        let (mut wide, mut tall) = (0, 0);
        // SAFETY: the icon list belongs to the system, and the old image is only deleted after being replaced.
        unsafe {
            ImageList_GetIconSize(self.images.get(), &mut wide, &mut tall);
            let row = self.scale(ROW) * self.tastes.get().text as i32 / NORMAL as i32;
            let (wide, tall) = (wide + self.scale(SMALL), row.max(tall + 2));
            let spacer = ImageList_Create(wide, tall, ILC_COLOR32, 1, 0);
            send(self.list, LVM_SETIMAGELIST, LVSIL_SMALL as usize, spacer);
            let old = self.spacer.replace(spacer);
            if old != 0 {
                ImageList_Destroy(old);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheel_goes_through_text_sizes_and_then_thumbnails() {
        let mut at = (Look::Details, NORMAL);
        let mut turns = 0;
        while at != step(at.0, at.1, true) {
            at = step(at.0, at.1, true);
            turns += 1;
        }
        assert_eq!(at, (Look::Huge, 200));
        for _ in 0..turns {
            at = step(at.0, at.1, false);
        }
        assert_eq!(at, (Look::Details, NORMAL));
        // Whoever is in thumbnails doesn't change the text without seeing it.
        assert_eq!(step(Look::Medium, 115, false), (Look::Details, 115));
        assert_eq!(step(Look::Details, 80, false), (Look::Details, 80));
    }

    #[test]
    fn columns_go_back_to_the_width_they_had() {
        let first = crate::settings::WIDTHS;
        let mut at = (first, NORMAL);
        let mut walk = |is_larger| {
            while let Some(size) = next_size(at.1, is_larger) {
                at = (widened(at.0, at.1, size), size);
                if size == NORMAL {
                    break;
                }
            }
            at.0
        };
        let large = walk(true);
        let size = Column::Size as usize;
        assert!(large[size].abs_diff(first[size] * 2) <= 2, "{large:?}");
        assert_eq!(large[Column::Name as usize], first[Column::Name as usize]);
        assert_eq!(walk(false), first);
    }

    #[test]
    fn request_that_changes_nothing_is_none() {
        assert_eq!(Zoom::Normal.from(NORMAL), None);
        assert_eq!(Zoom::Normal.from(150), Some(NORMAL));
        assert_eq!(Zoom::Larger.from(200), None);
        assert_eq!(Zoom::Smaller.from(NORMAL), Some(90));
    }
}
