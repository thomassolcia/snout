//! What shows of the window, according to what the user chose under View, and what a click does in the list.

use super::super::letters::letter;
use super::super::line::{FOLDER, SIZE};
use super::*;

/// The largest file the size column has to show whole, whatever the unit.
const HUGE: u64 = 999_999_999_999;

impl Window {
    /// Rereads what another window may have changed.
    pub(super) fn follow(&mut self) {
        self.follow_tastes();
        self.follow_update();
        self.strokes = Strokes::load(&self.home).unwrap_or_default();
        self.theme = Theme::read(&self.home);
        self.fill_options();
        self.follow_runs();
        self.reread_roots();
    }

    /// Rereads the tastes and adjusts the window to those that changed.
    pub(super) fn follow_tastes(&mut self) {
        let old = std::mem::replace(&mut self.tastes, Tastes::load(&self.home));
        if self.tastes == old {
            return;
        }
        self.is_dirty = true;
        if self.tastes.text != old.text {
            // A size or a date that fit the column keeps fitting. Name and folder share what is left.
            let (old, new) = (old.text as i32, self.tastes.text as i32);
            let extras = self.extras.all.iter_mut().map(|extra| &mut extra.width);
            for wide in self.settings.widths.iter_mut().skip(2).chain(extras) {
                *wide = (*wide * new + old / 2) / old;
            }
        }
        if self.tastes.units != old.units {
            units::list_in(self.tastes.units);
            self.fit_units();
        }
        self.show_folders();
        if self.tastes.has(Taste::Updates) != old.has(Taste::Updates) {
            self.follow_update();
        }
        if self.tastes.has(Taste::HideAll) != old.has(Taste::HideAll) {
            self.search();
        }
    }

    /// After saving a taste, puts it into effect.
    pub(super) fn kept(&mut self, result: io::Result<()>) {
        self.follow_tastes();
        if result.is_err() {
            self.say(text().failed.to_owned());
        }
    }

    /// Widens the size column if the numbers in the new unit don't fit. A cut size would look like another one.
    fn fit_units(&mut self) {
        let sample = line::size_in(HUGE, self.tastes.units);
        let size = letter(self.zoom, self.listed());
        let wide = self.letters.borrow_mut().measure(&sample, size).wide();
        let least = (wide * 120.0 / self.zoom as f32).ceil() as i32 + SMALL * 2;
        let own = &mut self.settings.widths[SIZE];
        *own = (*own).max(least);
    }

    /// Whether the menu bar is showing. Whoever hides it still sees it while Alt is using it, and in full screen too.
    pub fn shows_bar(&self) -> bool {
        self.open_title().is_some() || self.tastes.has(Taste::MenuBar) && !self.is_full
    }

    /// Whoever hides the status bar still sees it while there is a notice in it, because it is only there that Snout tells that a copy finished or how much is left.
    pub fn shows_foot(&self) -> bool {
        self.tastes.has(Taste::Foot)
            || self.said.is_some()
            || self.progress().is_some()
            || self.leaving.is_some()
    }

    /// Whether this click opens something. With Ctrl or Shift, a click is selecting several.
    pub(super) fn opens(&self, is_double: bool) -> bool {
        self.held == Held::default() && is_double != self.tastes.has(Taste::OneClick)
    }

    /// Opens the clicked item, or its folder if that was what was clicked and the user prefers it that way.
    pub(super) fn open_clicked(&mut self) {
        let x = self.mouse.0;
        let mut columns = self.places.columns.iter();
        let is_folder = columns
            .any(|(at, area)| *at == FOLDER && x >= area.x as f32 && x < area.right() as f32);
        self.act(if is_folder && self.tastes.has(Taste::OpenFolder) {
            Action::Reveal
        } else {
            Action::Open
        });
    }
}
