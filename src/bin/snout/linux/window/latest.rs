//! The dialog of what changed last: what was created, renamed, moved or deleted, from the newest to the oldest.
//!
//! The service is what tells. The question runs on another thread, so the field doesn't freeze while the user types, and the list only exists in memory with the dialog open.

use super::super::form::{Check, Form, Input, Item, List, Part, Purpose};
use super::super::panel::Place;
use super::typing::{spelled, sym};
use super::*;
use snout::changes::{self, HIDDEN, SYSTEM};
use snout::memory::give_back;
use snout::protocol::MAX_NEWS;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;

/// Whoever types fast doesn't make a request at every letter.
const PAUSE: Duration = Duration::from_millis(150);

/// A question to the service, with the number that comes back in the answer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Question {
    pub serial: u64,
    pub words: String,
    /// The folders nobody wants to hear about.
    pub without: Vec<String>,
}

/// The item of a line, for what is done with it.
fn item(news: &changes::News) -> Row {
    Row {
        is_dir: news.is_dir,
        name: news.name.clone(),
        folder: news.folder.clone(),
        ..Row::default()
    }
}

fn line_of(news: &changes::News) -> Item {
    let t = text();
    Item {
        name: line::shown(&news.name),
        more: news.place(t),
        edges: Some((t.latest_events[news.event as usize], line::date(news.time))),
        ..Item::default()
    }
}

fn foot(many: usize) -> String {
    let is_full = many == MAX_NEWS as usize;
    changes::foot(text(), many, is_full, &line::number(many as u64))
}

impl Window {
    pub(super) fn show_latest(&mut self) {
        let t = text();
        self.show_form(Form {
            purpose: Purpose::Latest {
                news: Vec::new(),
                words: String::new(),
            },
            title: t.latest_title.to_owned(),
            wide: LATEST_WIDE,
            parts: vec![
                Part::Note(t.latest_note_here.to_owned()),
                Part::Input(0),
                Part::Check(0),
                Part::List,
                Part::News,
            ],
            inputs: vec![Input::new(t.latest_find, String::new())],
            checks: vec![Check::new(t.latest_all_here, false)],
            list: List {
                can_choose: true,
                empty: t.latest_reading_here,
                ..List::default()
            },
            news: (String::new(), false),
            can: false,
            buttons: vec![(t.close.to_owned(), Answer::Close)],
        });
    }

    fn latest(&mut self) -> Option<&mut Form> {
        let form = self.panel.as_mut().and_then(Panel::as_form_mut);
        form.filter(|form| matches!(form.purpose, Purpose::Latest { .. }))
    }

    pub(super) fn is_latest(&self) -> bool {
        let form = self.panel.as_ref().and_then(Panel::as_form);
        form.is_some_and(|form| matches!(form.purpose, Purpose::Latest { .. }))
    }

    /// Asks the service. What is on screen stays until the answer arrives.
    pub(super) fn ask_latest(&mut self) {
        let mut without = self.without.clone();
        let Some(form) = self.latest() else { return };
        if !form.checks[0].is_on {
            without.extend(SYSTEM.map(|folder| format!("/{folder}")));
            without.push(HIDDEN.to_owned());
        }
        let now = form.text(0).to_owned();
        if let Purpose::Latest { words, .. } = &mut form.purpose {
            words.clone_from(&now);
        }
        self.recheck = None;
        self.latest += 1;
        self.wishes.push_back(Wish::Latest(Question {
            serial: self.latest,
            words: now,
            without,
        }));
    }

    /// One letter more or less in the field. Moving the caret isn't a new question.
    pub(super) fn ask_latest_soon(&mut self) {
        let Some(form) = self.latest() else { return };
        let is_same =
            matches!(&form.purpose, Purpose::Latest { words, .. } if words == form.text(0));
        self.recheck = (!is_same).then(|| Instant::now() + PAUSE);
    }

    /// The answer arrived, or nobody answered.
    pub(super) fn told_latest(&mut self, serial: u64, told: Option<Vec<changes::News>>) {
        if serial != self.latest {
            return;
        }
        let Some(form) = self.latest() else { return };
        let t = text();
        form.list.empty = if told.is_some() {
            t.latest_none
        } else {
            t.offline
        };
        let told = told.unwrap_or_default();
        (form.list.at, form.list.top) = (None, 0);
        form.list.fill(told.iter().map(line_of).collect());
        form.can = !told.is_empty();
        form.news = (foot(told.len()), false);
        let is_empty = told.is_empty();
        form.purpose = Purpose::Latest {
            words: match &mut form.purpose {
                Purpose::Latest { words, .. } => std::mem::take(words),
                _ => String::new(),
            },
            news: told,
        };
        // On an empty list the keyboard would have nothing to do.
        if let Some(panel) = &mut self.panel
            && is_empty
            && panel.kind(panel.pointed()) == Some(Place::List)
        {
            panel.point_first();
        }
        self.is_dirty = true;
    }

    fn chosen_news(&self) -> Option<changes::News> {
        let form = self.panel.as_ref().and_then(Panel::as_form)?;
        match &form.purpose {
            Purpose::Latest { news, .. } => news.get(form.list.at?).cloned(),
            _ => None,
        }
    }

    /// Shows the item in its folder or, if it isn't there anymore, only the folder.
    pub(super) fn reveal_news(&mut self) {
        let Some(news) = self.chosen_news() else {
            return;
        };
        let row = item(&news);
        let is_there = |path: Vec<u8>| std::fs::symlink_metadata(OsStr::from_bytes(&path)).is_ok();
        if is_there(row.path()) {
            return self.carry_out(Action::Reveal, vec![row]);
        }
        let folder = match &news.folder[..] {
            [] => b"/".to_vec(),
            folder => folder.to_vec(),
        };
        if is_there(folder.clone()) {
            return actions::open(folder, &self.post);
        }
        if let Some(form) = self.latest() {
            form.news = (text().latest_gone.to_owned(), true);
            self.is_dirty = true;
        }
    }

    /// Nothing opened what the user asked for. With this dialog open the window's status bar is behind it.
    pub(super) fn unopened(&mut self, line: &str) {
        match self.latest() {
            Some(form) => form.news = (line.to_owned(), true),
            None => self.say(line.to_owned()),
        }
        self.is_dirty = true;
    }

    /// The keys only this dialog has. Returns whether the key was one of them.
    pub(super) fn key_in_latest(&mut self, key: &Pressed) -> bool {
        let place = self.panel.as_ref();
        let place = place.and_then(|panel| panel.kind(panel.pointed()));
        let in_list = place == Some(Place::List);
        let is_above = matches!(place, Some(Place::Input(_) | Place::Check(_)));
        match key.sym {
            sym::F5 => self.ask_latest(),
            sym::ENTER | sym::DOWN if is_above => {
                let has_any = self.latest().is_some_and(|form| form.can);
                if let Some(panel) = self.panel.as_mut().filter(|_| has_any) {
                    panel.point_to(Place::List);
                }
            }
            _ if in_list && spelled(key) == "Ctrl+C" => {
                if let Some(news) = self.chosen_news() {
                    self.carry_out(Action::CopyPath, vec![item(&news)]);
                }
            }
            _ => return false,
        }
        self.is_dirty = true;
        true
    }

    /// The list can go past hundreds of KB, and is of no further use once closed.
    pub(super) fn leave_latest(&mut self) {
        self.recheck = None;
        self.back();
        give_back();
    }
}
