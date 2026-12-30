//! The dialog of the folders that are left out of the search. Each change takes effect at once, with no confirm button.

use super::super::desk::Errand;
use super::super::form::{Form, Item, List, Part, Purpose};
use super::*;
use crate::excluded::{self, Added};
use std::path::Path;

/// What went wrong when reading or writing the list.
pub(super) fn trouble(error: &io::Error) -> (String, bool) {
    let number = error.raw_os_error();
    let line = number.map_or_else(|| error.to_string(), |number| actions::reason(number, ""));
    (line, true)
}

impl Window {
    /// Opens the dialog, or rebuilds it with what changed. `news` is what to say below the list.
    pub(super) fn show_without(&mut self, at: Option<usize>, news: Option<(String, bool)>) {
        let t = text();
        let (all, news) = match excluded::load(&self.home) {
            Ok(all) => (all, news.unwrap_or_default()),
            Err(error) => (Vec::new(), trouble(&error)),
        };
        let item = |folder: &String| Item {
            name: line::shown(folder.as_bytes()),
            ..Item::default()
        };
        let mut list = List {
            can_choose: true,
            empty: t.without_none,
            ..List::default()
        };
        list.at = at;
        list.fill(all.iter().map(item).collect());
        self.show_form(Form {
            purpose: Purpose::Without(all),
            title: t.without_title.to_owned(),
            wide: PANEL_SIZE.0,
            parts: vec![
                Part::Note(t.without_note.to_owned()),
                Part::List,
                Part::News,
            ],
            inputs: Vec::new(),
            checks: Vec::new(),
            list,
            news,
            can: false,
            buttons: vec![
                (t.add.to_owned(), Answer::Add),
                (t.take.to_owned(), Answer::Drop),
                (t.close.to_owned(), Answer::Close),
            ],
        });
    }

    pub(super) fn leave_out(&mut self, folder: &Path) {
        let t = text();
        let (at, news) = match excluded::leave_out(&self.home, folder) {
            Ok(Added::New(at)) => (Some(at), None),
            Ok(Added::Old(at)) => (Some(at), Some((t.without_old.to_owned(), false))),
            Ok(Added::Full) => {
                let most = excluded::MOST.to_string();
                (None, Some((t.without_full.replace('*', &most), true)))
            }
            Err(error) => (None, Some(trouble(&error))),
        };
        self.search_without();
        self.show_without(at, news);
    }

    /// The pointed folder goes back into the searches.
    pub(super) fn take_back(&mut self) {
        let form = self.panel.as_ref().and_then(Panel::as_form);
        let Some((Purpose::Without(all), Some(at))) = form.map(|f| (&f.purpose, f.list.at)) else {
            return;
        };
        let Some(folder) = all.get(at).cloned() else {
            return;
        };
        let news = excluded::remove(&self.home, &folder).err();
        self.search_without();
        self.show_without(Some(at), news.as_ref().map(trouble));
    }

    /// Runs the search again if the list changed.
    fn search_without(&mut self) {
        if excluded::load(&self.home).is_ok_and(|now| now != self.without) {
            self.search();
        }
    }

    /// Closes what is in front. Whoever gives up picking a folder for this dialog goes back to it.
    pub(super) fn leave_panel(&mut self) {
        self.is_dirty = true;
        if self.is_latest() {
            return self.leave_latest();
        }
        let form = self.panel.take().and_then(Panel::into_form);
        if form.is_some_and(|form| matches!(form.purpose, Purpose::Into(Errand::LeaveOut))) {
            return self.show_without(None, None);
        }
        // One that opened on top of another gives the place back to it.
        self.back();
    }
}
