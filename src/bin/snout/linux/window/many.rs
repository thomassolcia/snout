//! The dialog that gives new names to several items at once, with the before and after of each one. Nothing changes on disk until the button is pressed, and it only lights up when all names are valid.

use super::super::form::{Check, Form, Input, List, Part, Purpose, State};
use super::super::names::{self, Failure};
use super::super::panel::Place;
use super::*;
use crate::batch::Recipe;

/// How long to wait after the last letter to redo a large list.
const PAUSE: Duration = Duration::from_millis(120);
/// Up to this many items the list changes along with the letter.
const FEW: usize = 200;

impl Form {
    fn recipe(&self) -> Recipe {
        let is_on = |at: usize| self.checks.get(at).is_some_and(|check| check.is_on);
        Recipe {
            template: self.text(0).to_owned(),
            find: self.text(1).to_owned(),
            with: self.text(2).to_owned(),
            is_regex: is_on(0),
            is_whole: is_on(1),
        }
    }

    /// Redoes the names and the list. With a pattern that couldn't be understood, the last list that made sense stays.
    pub(super) fn name_all(&mut self) {
        let recipe = self.recipe();
        let Purpose::Many { rows, is_read } = &mut self.purpose else {
            return;
        };
        let all = recipe.names(rows);
        *is_read = all.is_ok();
        match all {
            Err(wrong) => {
                self.can = false;
                self.news = (names::unread(&wrong), true);
            }
            Ok(all) => {
                let flaws = names::flaws(rows, &all);
                let chosen = self.list.at;
                self.list.fill(names::items(rows, all, &flaws));
                // No line starts selected, because here selecting only serves to learn more about it.
                self.list.at = chosen;
                self.news = names::news(&self.list.items, chosen);
                let mut states = self.list.items.iter().map(|item| &item.state);
                self.can = !self.news.1 && states.any(|state| *state == State::Next);
            }
        }
    }
}

impl Window {
    pub(super) fn ask_names(&mut self, rows: Vec<Row>) {
        let t = text();
        if rows.len() > names::MOST {
            let most = line::number(names::MOST as u64);
            return self.tell(t.rename_title, &t.rename_most.replace('*', &most));
        }
        let mut template = Input::new(t.rename_name, t.rename_pieces[0].1.to_owned());
        template.side = Some((t.rename_insert, Answer::Pick));
        let check = |label: &str| Check::new(label, false);
        self.show_form(Form {
            purpose: Purpose::Many {
                rows,
                is_read: true,
            },
            title: t.rename_title.to_owned(),
            wide: RENAME_WIDE,
            parts: vec![
                Part::Input(0),
                Part::Note(t.rename_note.to_owned()),
                Part::Pair(1, 2),
                Part::Checks(0, 1),
                Part::List,
                Part::News,
            ],
            inputs: vec![
                template,
                Input::new(t.rename_swap, String::new()),
                Input::new(t.rename_with, String::new()),
            ],
            checks: [t.rename_regex, t.rename_whole].map(check).into(),
            list: List {
                can_choose: true,
                ..List::default()
            },
            news: (String::new(), false),
            can: false,
            buttons: vec![
                (t.rename_go.to_owned(), Answer::Give),
                (t.cancel.to_owned(), Answer::Close),
            ],
        });
    }

    /// One letter more or less in a dialog. With many names to redo, waits for the user to stop typing.
    pub(super) fn check_form_soon(&mut self) {
        if self.is_latest() {
            return self.ask_latest_soon();
        }
        let form = self.panel.as_ref().and_then(Panel::as_form);
        let is_big = form.is_some_and(
            |form| matches!(&form.purpose, Purpose::Many { rows, .. } if rows.len() > FEW),
        );
        if is_big {
            self.recheck = Some(Instant::now() + PAUSE);
        } else {
            self.check_form();
        }
    }

    /// The menu with the parts the pattern accepts, below its button.
    pub(super) fn pick_piece(&mut self) {
        let Some(panel) = &self.panel else { return };
        let (mut spots, has_keys) = (panel.buttons(), panel.has_keys());
        let button = spots.find(|spot| spot.kind == Place::Button);
        let from = button.map(|spot| spot.area);
        drop(spots);
        if let Some(from) = from {
            let pieces = menu::name_pieces();
            self.has_menu_keys = has_keys;
            self.open_menu(pieces, from, Side::BelowRight, Source::Other);
        }
    }

    /// Puts into the pattern, where the caret is, the part picked in the menu.
    pub(super) fn put_piece(&mut self, at: usize) {
        let Some(panel) = &mut self.panel else { return };
        panel.point_first();
        if let (Some(field), Some(piece)) = (panel.pen_mut(), text().rename_pieces.get(at)) {
            field.put(piece.1);
            self.wrote();
        }
    }

    /// How it ended: how many changed, or why none did.
    pub(super) fn renamed(&mut self, reply: names::Reply) {
        let t = text();
        self.client.hurry();
        match reply {
            Ok(1) => self.say(t.renamed_one.to_owned()),
            Ok(many) => self.say(t.renamed_many.replace('*', &line::number(many as u64))),
            Err(failure) => {
                let [title, body] = trouble(&failure);
                self.tell(&title, &body);
            }
        }
    }
}

fn trouble(failure: &Failure) -> [String; 2] {
    let t = text();
    let (title, body) = match failure {
        Failure {
            is_undone: false, ..
        } => (t.rename_broken, t.rename_broken_here),
        Failure {
            error: libc::EEXIST,
            ..
        } => (t.rename_failed, t.rename_taken_body),
        _ => (t.rename_failed, t.rename_failed_here),
    };
    // The reason goes in before the name, which may have a # of its own.
    let body = body.replace('#', &actions::reason(failure.error, &failure.to));
    [title.to_owned(), body.replacen('*', &failure.name, 1)]
}
