//! Storing the window in the tray icon instead of closing it, for whoever prefers it that way.
//!
//! It leaves the screen and stays idle, with the search and the tabs as they were, until someone calls it through the icon, the key or the applications menu. It only applies to the last window, and only with the icon on screen: without it the window would be lost.

use super::*;

/// How long to wait for the answer of whoever shows the icon. Past that, the window closes as usual.
const PATIENCE: Duration = Duration::from_millis(500);
/// How long to wait for another icon when the current one vanishes. Changing the key also changes who shows it.
const ORPHAN: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Tuck {
    #[default]
    Shown,
    /// The X was pressed, and it remains to know whether there is somewhere to keep the window.
    Asking(Instant),
    /// Off the screen. The time is when to give up waiting for another icon.
    Away(Option<Instant>),
}

impl Window {
    /// What closing the window does.
    pub(super) fn shut(&mut self) {
        self.end_naming(true);
        // The icon only knows how to call back the search on the computer.
        let is_wanted = self.tastes.has(Taste::CloseToIcon)
            && self.saved.is_none()
            && Outside::load(&self.home).has_icon;
        let is_asked = is_wanted && self.desk.as_mut().is_some_and(Desk::seek_icon);
        if is_asked {
            self.tuck = Tuck::Asking(Instant::now() + PATIENCE);
        } else {
            self.is_over = true;
        }
    }

    /// The answer came. The window may have been called back in the meantime.
    pub(super) fn tuck(&mut self, can: bool) {
        if !matches!(self.tuck, Tuck::Asking(_)) {
            return;
        }
        if !can {
            self.is_over = true;
            return;
        }
        self.close_menus();
        self.finish();
        if self.tastes.has(Taste::Clear) {
            self.clear_search();
        }
        if self.is_growing() {
            // Whoever closed the window isn't waiting for the result.
            self.inside = Inside::default();
        }
        self.drop_pictures();
        self.client.pause(true);
        self.tuck = Tuck::Away(None);
        (self.is_active, self.repeat, self.rising) = (false, None, None);
        if let Some(desk) = &mut self.desk {
            desk.tuck(true);
        }
        self.wishes.push_back(Wish::Hide(self.settings.size));
    }

    pub fn is_away(&self) -> bool {
        matches!(self.tuck, Tuck::Away(_))
    }

    /// Comes back to the screen, with the search selected for whoever wants to type another over it.
    pub(super) fn untuck(&mut self) {
        if !self.is_away() {
            self.tuck = Tuck::Shown;
            return;
        }
        self.tuck = Tuck::Shown;
        if let Some(desk) = &mut self.desk {
            desk.tuck(false);
        }
        self.client.pause(false);
        let is_partial = self.parts.wants.is_some() || self.extras.order.is_some();
        if is_partial && !self.has_inside() {
            self.search();
        }
        if self.panel.is_none() {
            self.go_to_field();
        }
        self.is_dirty = true;
    }

    /// Whoever shows the icon left, or another one took its place.
    pub(super) fn waiter_changed(&mut self, is_there: bool) {
        if self.is_away() {
            self.tuck = Tuck::Away((!is_there).then(|| Instant::now() + ORPHAN));
        }
    }

    pub(super) fn tuck_due(&self) -> Option<Instant> {
        match self.tuck {
            Tuck::Shown => None,
            Tuck::Asking(at) => Some(at),
            Tuck::Away(at) => at,
        }
    }

    /// Removes the search and the filter. Ctrl+Z still brings the text back.
    pub(super) fn clear_search(&mut self) {
        if self.asked.is_empty() && self.kind.is_none() {
            return;
        }
        self.kind = None;
        self.field.write("");
        self.slide_field();
        self.search();
    }

    /// The window is going to be minimized, or just was.
    pub(super) fn minimized(&mut self) {
        if self.tastes.has(Taste::Clear) {
            self.clear_search();
        }
    }
}
