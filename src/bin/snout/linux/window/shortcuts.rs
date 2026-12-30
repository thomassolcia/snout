//! The dialog that gives each command whatever key the user wants.
//!
//! As in the others, each change takes effect at once. The commands are those of the menus, with the path of each one beside it, because that is how you recognize a "Name" or an "All".

use super::super::form::{Form, Input, Item, List, Part, Purpose};
use super::super::panel::Place as PlaceOf;
use super::super::strokes::{Stroke, Strokes};
use super::combo::{HOLDERS, WALKERS};
use super::typing::sym;
use super::without::trouble;
use super::*;
use crate::keymap::{Place, matching};

/// What the dialog knows.
pub struct Board {
    pub all: Vec<Place<Command>>,
    /// The ones the search box left showing.
    pub shown: Vec<usize>,
    /// What is typed in the search box since the last time the search was run.
    typed: Option<String>,
    /// The key field: whose it is and what is written in it.
    pub title: String,
    pub key: String,
    pub has_key: bool,
    pub is_changed: bool,
    pub has_changed: bool,
    /// A key that already belongs to another command only passes to this one if the user presses it again.
    asked: Option<Stroke>,
}

impl Board {
    fn name_of(&self, command: Command) -> String {
        let mut all = self.all.iter();
        let place = all.find(|place| place.command == command);
        place.map(|place| place.name.clone()).unwrap_or_default()
    }

    /// Whether this button has nothing to do now.
    pub fn is_off(&self, answer: &Answer) -> bool {
        match answer {
            Answer::Unset => !self.has_key,
            Answer::Restore => !self.is_changed,
            Answer::RestoreAll(_) => !self.has_changed,
            _ => false,
        }
    }
}

impl Window {
    pub(super) fn show_shortcuts(&mut self) {
        let t = text();
        self.show_form(Form {
            purpose: Purpose::Shortcuts(Board {
                all: menu::places(t)
                    .into_iter()
                    .filter(|place| self.has(place.command))
                    .collect(),
                shown: Vec::new(),
                typed: None,
                title: String::new(),
                key: String::new(),
                has_key: false,
                is_changed: false,
                has_changed: false,
                asked: None,
            }),
            title: t.shortcuts_title.to_owned(),
            wide: SHORTCUTS_WIDE,
            parts: vec![Part::Input(0), Part::List, Part::Catch, Part::News],
            inputs: vec![Input::new(t.shortcuts_find, String::new())],
            checks: Vec::new(),
            list: List {
                can_choose: true,
                empty: t.shortcuts_none,
                ..List::default()
            },
            news: (String::new(), false),
            can: true,
            buttons: vec![
                (t.close.to_owned(), Answer::Close),
                (t.restore_all.to_owned(), Answer::RestoreAll(false)),
            ],
        });
    }

    fn board(&mut self) -> Option<(&mut Form, &Strokes)> {
        let form = self.panel.as_mut().and_then(Panel::as_form_mut)?;
        matches!(form.purpose, Purpose::Shortcuts(_)).then_some((form, &self.strokes))
    }

    pub(super) fn is_shortcuts(&self) -> bool {
        let form = self.panel.as_ref().and_then(Panel::as_form);
        form.is_some_and(|form| matches!(form.purpose, Purpose::Shortcuts(_)))
    }

    /// Shows the commands the search found, on the same one as before if it is still among them.
    pub(super) fn find_shortcuts(&mut self) {
        let Some((form, keys)) = self.board() else {
            return;
        };
        let typed = form.text(0).to_owned();
        let at = form.list.at;
        let Purpose::Shortcuts(board) = &mut form.purpose else {
            return;
        };
        let command = |board: &Board, at: usize| Some(board.all[*board.shown.get(at)?].command);
        let old = at.and_then(|at| command(board, at));
        let is_new = board.typed.as_ref() != Some(&typed);
        if is_new {
            board.shown = matching(&board.all, &typed);
            board.typed = Some(typed);
        }
        let line = |at: &usize| {
            let place = &board.all[*at];
            Item {
                name: place.name.clone(),
                more: place.path.clone(),
                key: keys.first(place.command).map(Stroke::short),
                is_own: keys.is_changed(place.command),
                ..Item::default()
            }
        };
        let items = board.shown.iter().map(line).collect();
        let same = (0..board.shown.len()).find(|at| command(board, *at) == old);
        form.list.fill(items);
        if is_new && !form.list.items.is_empty() {
            form.list.point(same.unwrap_or(0));
        }
        self.pick_shortcut();
    }

    fn chosen_command(&mut self) -> Option<Command> {
        let (form, _) = self.board()?;
        let Purpose::Shortcuts(board) = &form.purpose else {
            return None;
        };
        Some(board.all[*board.shown.get(form.list.at?)?].command)
    }

    /// Another command was selected: updates what is below the list.
    pub(super) fn pick_shortcut(&mut self) {
        let command = self.chosen_command();
        let t = text();
        let Some((form, keys)) = self.board() else {
            return;
        };
        let note = command.map(|command| keys.note(t, command, Stroke::name));
        let key = command.and_then(|command| keys.first(command));
        let line = match (key, command) {
            (Some(key), _) => key.name(),
            (None, Some(_)) => t.shortcuts_unset.to_owned(),
            (None, None) => String::new(),
        };
        let is_changed = command.is_some_and(|command| keys.is_changed(command));
        let has_changed = keys.has_changed();
        form.news = (note.unwrap_or_default(), false);
        if let Purpose::Shortcuts(board) = &mut form.purpose {
            let title = command.map(|command| board.name_of(command));
            board.title = title.unwrap_or_default();
            (board.key, board.has_key) = (line, key.is_some());
            (board.is_changed, board.has_changed) = (is_changed, has_changed);
            board.asked = None;
        }
        self.is_dirty = true;
    }

    /// Whoever picked a command in the list goes to its key field.
    pub(super) fn go_to_catch(&mut self) {
        if self.chosen_command().is_some()
            && let Some(panel) = &mut self.panel
        {
            panel.point_to(PlaceOf::Catch);
        }
        self.is_dirty = true;
    }

    fn tell_shortcut(&mut self, line: String) {
        if let Some((form, _)) = self.board() {
            form.news = (line, true);
        }
        self.is_dirty = true;
    }

    /// A key with the key field in focus. Returns whether it has been handled.
    pub(super) fn key_in_catch(&mut self, key: &Pressed) -> bool {
        if HOLDERS.iter().any(|range| range.contains(&key.sym)) {
            return true;
        }
        let is_alone = !key.ctrl && !key.alt && !key.logo;
        if is_alone && WALKERS.contains(&key.sym) {
            return false;
        }
        if is_alone && !key.shift && matches!(key.sym, sym::BACK | sym::DEL) {
            self.unset_shortcut();
        } else if !key.logo
            && let Some(stroke) = Stroke::of(key)
        {
            // One with the Super key always belongs to the desktop.
            self.try_shortcut(stroke);
        }
        true
    }

    fn try_shortcut(&mut self, key: Stroke) {
        let (t, name) = (text(), key.name());
        let Some(this) = self.chosen_command() else {
            return;
        };
        let owner = self.strokes.command_of(key).filter(|owner| *owner != this);
        let Some((form, _)) = self.board() else {
            return;
        };
        let Purpose::Shortcuts(board) = &mut form.purpose else {
            return;
        };
        let asked = board.asked.take();
        if let Err(refusal) = key.check(t) {
            return self.tell_shortcut(refusal.reason(t, &name));
        }
        if let Some(owner) = owner.filter(|_| asked != Some(key)) {
            board.asked = Some(key);
            let line = t.shortcuts_used.replace('*', &name);
            let line = line.replace('#', &board.name_of(owner));
            return self.tell_shortcut(line);
        }
        self.change_shortcuts(|keys| {
            keys.give(this, key);
            owner.into_iter().collect()
        });
    }

    pub(super) fn unset_shortcut(&mut self) {
        if let Some(this) = self.chosen_command() {
            self.change_shortcuts(|keys| {
                keys.set(this, Vec::new());
                Vec::new()
            });
        }
    }

    pub(super) fn restore_shortcut(&mut self) {
        if let Some(this) = self.chosen_command() {
            self.change_shortcuts(|keys| keys.restore(this));
        }
    }

    /// Asks first, because what the user chose doesn't come back.
    pub(super) fn restore_shortcuts(&mut self, is_sure: bool) {
        let t = text();
        if is_sure {
            self.leave_panel();
            return self.change_shortcuts(|keys| {
                *keys = Strokes::default();
                Vec::new()
            });
        }
        self.nest(Panel::question(
            [t.restore_ask, t.restore_body, t.restore],
            Answer::RestoreAll(true),
        ));
    }

    /// Changes and saves. `job` returns whom the keys were taken from. What is saved is reread first, because another window may have this same dialog open.
    fn change_shortcuts(&mut self, job: impl FnOnce(&mut Strokes) -> Vec<Command>) {
        let done = Strokes::load(&self.home).and_then(|mut keys| {
            let losers = job(&mut keys);
            keys.save(&self.home)?;
            let mut losers = losers.into_iter();
            let loser = losers.find(|loser| keys.first(*loser).is_none());
            Ok((keys, loser))
        });
        match done {
            Ok((keys, loser)) => {
                self.strokes = keys;
                self.find_shortcuts();
                if let Some(loser) = loser {
                    let name = match self.board().map(|(form, _)| &form.purpose) {
                        Some(Purpose::Shortcuts(board)) => board.name_of(loser),
                        _ => String::new(),
                    };
                    self.tell_shortcut(text().shortcuts_lost.replace('*', &name));
                }
            }
            Err(error) => self.tell_shortcut(trouble(&error).0),
        }
    }
}
