//! Telling the user that a new version is out.
//!
//! The question to GitHub is in `snout::update`. Here the package came from the system, so instead of installing anything the main button opens the page of the new version.

use super::*;
use snout::update::{self, Version};

/// How long after opening it looks whether it is time to ask, and from then on.
const SOON: Duration = Duration::from_secs(10);
const LATER: Duration = Duration::from_secs(3600);

impl Window {
    /// Starts looking out for new versions. The window of a saved list lives for a short while, and is one more to say the same.
    pub fn watch_updates(&mut self) {
        self.follow_update();
        self.seek = self.saved.is_none().then(|| Instant::now() + SOON);
    }

    pub(super) fn seek_update(&mut self) {
        self.seek = Some(Instant::now() + LATER);
        if self.tastes.has(Taste::Updates) && update::is_due(&self.home) {
            self.wishes.push_back(Wish::Update);
        }
    }

    /// Shows or takes away the notice, after someone asked or answered it in any window. Someone who turned it off does not see a version found before.
    pub(super) fn follow_update(&mut self) {
        let is_wanted = self.tastes.has(Taste::Updates);
        let new = update::waiting(&self.home).filter(|_| is_wanted);
        if std::mem::replace(&mut self.update, new) == new {
            return;
        }
        self.is_dirty = true;
        self.place();
        // Without room for it in the bar, or without the bar, it is said once.
        if self.places.update.w == 0
            && let Some(line) = self.update_line()
        {
            self.say(line);
        }
    }

    /// What the menu bar says about the new version.
    pub fn update_line(&self) -> Option<String> {
        let version = self.update?;
        Some(text().update_out.replace('*', &version.to_string()))
    }

    /// Offers the new version. If none is known, asks first.
    pub(super) fn show_update(&mut self) {
        match update::newer(&self.home) {
            Some(version) => self.show_panel(Panel::update(version)),
            None => {
                self.show_panel(Panel::tell(text().update_seeking, ""));
                self.wishes.push_back(Wish::Update);
            }
        }
    }

    /// GitHub answered, or did not. Only someone waiting for it in front of the dialog hears about it.
    pub(super) fn updated(&mut self, has_answer: bool) {
        self.follow_update();
        let t = text();
        let is_waiting = |panel: &Panel| panel.words().0 == t.update_seeking;
        if !self.panel.as_ref().is_some_and(is_waiting) {
            return;
        }
        let this = Version::this().to_string();
        self.show_panel(match update::newer(&self.home) {
            Some(version) => Panel::update(version),
            None if has_answer => {
                Panel::tell(t.update_none, &t.update_none_body.replace('*', &this))
            }
            None => Panel::no_update(),
        });
    }

    pub(super) fn pass_update(&mut self) {
        if let Some(version) = update::newer(&self.home)
            && update::pass(&self.home, version).is_err()
        {
            self.say(text().failed.to_owned());
        }
        self.follow_update();
    }
}
