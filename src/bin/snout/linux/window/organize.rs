//! The dialog that gives favorites a name, an order and a folder.
//!
//! As in the others, each change takes effect at once. The name is saved as the user types.

use super::super::field::Field;
use super::super::form::{Form, Input, Item, List, Part, Purpose};
use super::super::panel::Place;
use super::typing::sym;
use super::without::trouble;
use super::*;
use crate::arrange::{self, Row as Line};
use favorites::LONGEST_NAME;

/// The favorites as the dialog shows them.
#[derive(Default)]
pub struct Shown {
    all: Vec<Favorite>,
    rows: Vec<Line>,
    /// What the dialog put in the field. Anything different from it was typed by the user.
    named: String,
    /// What the selected line can do: move up, move down and go into a folder.
    can: [bool; 3],
}

impl Shown {
    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    /// Whether this button has nothing to do now.
    pub fn is_off(&self, answer: &Answer) -> bool {
        let [up, down, file] = self.can;
        match answer {
            Answer::Shift(true) => !up,
            Answer::Shift(false) => !down,
            Answer::File => !file,
            _ => false,
        }
    }

    fn items(&self) -> Vec<Item> {
        let t = text();
        let item = |row: &Line| {
            let this = &self.all[row.place()];
            let spoken = Some(arrange::spoken(t, &self.all, *row));
            match row {
                Line::Folder(_) => Item {
                    name: this.folder.clone(),
                    sign: sign::FOLDER,
                    spoken,
                    ..Item::default()
                },
                Line::One(_) => Item {
                    name: arrange::title(t, this),
                    more: arrange::detail(t, this),
                    is_inside: !this.folder.is_empty(),
                    spoken,
                    ..Item::default()
                },
            }
        };
        self.rows.iter().map(item).collect()
    }
}

/// The parts of the dialog that change while it is open.
struct Board<'a> {
    shown: &'a mut Shown,
    list: &'a mut List,
    field: &'a mut Field,
    news: &'a mut (String, bool),
    note: &'a mut Part,
}

impl Board<'_> {
    /// The selected line and its favorite, which in a folder is the first one.
    fn chosen(&self) -> Option<(Line, Favorite)> {
        let row = *self.shown.rows.get(self.list.at?)?;
        Some((row, self.shown.all[row.place()].clone()))
    }
}

impl Window {
    /// Opens the dialog, already on the favorite that is in the window.
    pub(super) fn organize(&mut self) {
        let t = text();
        self.show_form(Form {
            purpose: Purpose::Organize(Shown::default()),
            title: t.organize_title.to_owned(),
            wide: ORGANIZE_WIDE,
            parts: vec![
                Part::Note(format!("{} {}", t.organize_note, t.organize_keys)),
                Part::List,
                Part::News,
                Part::Input(0),
                Part::Note(t.name_note.to_owned()),
            ],
            inputs: vec![Input::new(t.name_title, String::new())],
            checks: Vec::new(),
            list: List {
                can_choose: true,
                empty: t.no_favorites,
                beside: vec![
                    (t.move_up, Answer::Shift(true)),
                    (t.move_down, Answer::Shift(false)),
                    (t.folder_button, Answer::File),
                    (t.take, Answer::Drop),
                ],
                ..List::default()
            },
            news: (String::new(), false),
            can: true,
            buttons: vec![(t.close.to_owned(), Answer::Close)],
        });
        self.fill_favorites();
        if let Some(now) = self.favorite() {
            self.point_favorite(&now, false);
        }
        self.rest_on_list();
    }

    pub(super) fn is_organizing(&self) -> bool {
        let form = self.panel.as_ref().and_then(Panel::as_form);
        form.is_some_and(|form| matches!(form.purpose, Purpose::Organize(_)))
    }

    fn organizer(&mut self) -> Option<Board<'_>> {
        let form = self.panel.as_mut().and_then(Panel::as_form_mut)?;
        let Purpose::Organize(shown) = &mut form.purpose else {
            return None;
        };
        Some(Board {
            shown,
            list: &mut form.list,
            field: &mut form.inputs.first_mut()?.field,
            news: &mut form.news,
            note: form.parts.last_mut()?,
        })
    }

    /// Shows what is saved now, at the same place in the list or at the last one, if it doesn't exist anymore.
    fn fill_favorites(&mut self) {
        let all = favorites::load(&self.home);
        let Some(board) = self.organizer() else {
            return;
        };
        let (all, news) = match all {
            Ok(all) => (all, (String::new(), false)),
            Err(error) => (Vec::new(), trouble(&error)),
        };
        *board.news = news;
        board.shown.rows = arrange::rows(&all);
        board.shown.all = all;
        board.list.fill(board.shown.items());
        self.pick_favorite();
        self.check_star();
    }

    /// Selects this one, or its folder, wherever they are now.
    fn point_favorite(&mut self, this: &Favorite, is_folder: bool) {
        let Some(board) = self.organizer() else {
            return;
        };
        let row = arrange::find(&board.shown.all, this, is_folder);
        let at = board.shown.rows.iter().position(|r| Some(*r) == row);
        if let Some(at) = at {
            board.list.point(at);
            self.pick_favorite();
        }
    }

    /// Another line was selected: updates the buttons, the name field and what is said below it.
    pub(super) fn pick_favorite(&mut self) {
        let t = text();
        let Some(board) = self.organizer() else {
            return;
        };
        let chosen = board.chosen();
        let row = chosen.as_ref().map(|(row, _)| *row);
        let [up, down] = row.map_or([false; 2], |row| arrange::ways(&board.shown.all, row));
        board.shown.can = [up, down, matches!(row, Some(Line::One(_)))];
        let (note, name) = match chosen {
            Some((Line::Folder(_), this)) => (t.folder_note, this.folder),
            Some((Line::One(_), this)) => (t.name_note, this.name),
            None => (t.name_note, String::new()),
        };
        *board.note = Part::Note(note.to_owned());
        let end = name.len();
        // A new field, so Ctrl+Z doesn't bring back another one's name.
        *board.field = Field::with(name.clone(), end..end);
        board.field.most = Some(LONGEST_NAME);
        board.shown.named = name;
        self.place();
        // Whoever pressed a button that has just been disabled stays on the list.
        let is_off = self.panel.as_ref().is_some_and(Panel::is_lost);
        if is_off || row.is_none() {
            self.rest_on_list();
        }
        self.is_dirty = true;
    }

    /// Leaves the keyboard on the list or, with no favorites, on the close button.
    fn rest_on_list(&mut self) {
        let is_empty = self.organizer().is_none_or(|board| board.shown.is_empty());
        if let Some(panel) = &mut self.panel {
            let list = panel.find(Place::List).filter(|_| !is_empty);
            panel.point(list.unwrap_or(panel.main()));
        }
    }

    fn tell_favorite(&mut self, news: (String, bool)) {
        if let Some(board) = self.organizer() {
            *board.news = news;
        }
        self.is_dirty = true;
    }

    /// The user edited the name.
    pub(super) fn name_favorite(&mut self) {
        let home = self.home.clone();
        let Some(board) = self.organizer() else {
            return;
        };
        let name = board.field.text.clone();
        if name == board.shown.named {
            return;
        }
        board.shown.named.clone_from(&name);
        let Some((row, this)) = board.chosen() else {
            return;
        };
        let all = &mut board.shown.all;
        let done = match row {
            Line::One(at) => favorites::rename(&home, &this, &name)
                .map(|new| new.map(|new| all[at] = new).is_some()),
            Line::Folder(_) => {
                // A folder with no name doesn't exist, so with the field empty it keeps the previous one.
                if name.trim().is_empty() {
                    return self.tell_favorite((String::new(), false));
                }
                if arrange::is_taken(all, &this, &name) {
                    return self.tell_favorite((text().folder_taken.to_owned(), true));
                }
                favorites::rename_folder(&home, &this.folder, &name).inspect(|_| {
                    for old in all.iter_mut().filter(|old| old.is_beside(&this)) {
                        name.trim().clone_into(&mut old.folder);
                    }
                })
            }
        };
        match done {
            Ok(true) => {
                board.list.fill(board.shown.items());
                self.tell_favorite((String::new(), false));
            }
            // Another Snout window removed this one.
            Ok(false) => self.fill_favorites(),
            Err(error) => self.tell_favorite(trouble(&error)),
        }
    }

    pub(super) fn shift_favorite(&mut self, is_up: bool) {
        let Some(board) = self.organizer() else {
            return;
        };
        if board.shown.is_off(&Answer::Shift(is_up)) {
            return;
        }
        let Some((row, this)) = board.chosen() else {
            return;
        };
        let is_folder = matches!(row, Line::Folder(_));
        let moved = if is_folder {
            favorites::shift_folder(&self.home, &this, is_up)
        } else {
            favorites::shift(&self.home, &this, is_up)
        };
        match moved {
            Ok(()) => {
                self.fill_favorites();
                self.point_favorite(&this, is_folder);
            }
            Err(error) => self.tell_favorite(trouble(&error)),
        }
    }

    /// Removes a favorite, or undoes a folder without taking what is in it along.
    pub(super) fn take_favorite(&mut self) {
        let Some((row, this)) = self.organizer().and_then(|board| board.chosen()) else {
            return;
        };
        let is_folder = matches!(row, Line::Folder(_));
        let done = if is_folder {
            favorites::rename_folder(&self.home, &this.folder, "").map(|_| None)
        } else {
            favorites::remove(&self.home, &this)
        };
        match done {
            Ok(lost) => {
                self.lost = lost.or(self.lost.take());
                self.fill_favorites();
                if is_folder {
                    self.tell_favorite((text().folder_undone.to_owned(), false));
                }
            }
            Err(error) => self.tell_favorite(trouble(&error)),
        }
    }

    /// Asks which folder to put the favorite in, below its button.
    pub(super) fn ask_home(&mut self) {
        let Some(board) = self.organizer() else {
            return;
        };
        let Some((Line::One(_), this)) = board.chosen() else {
            return;
        };
        let pieces = menu::homes(&arrange::folders(&board.shown.all), &this.folder);
        let Some(panel) = &self.panel else { return };
        let mut spots = panel.buttons();
        let button = spots.find(|spot| spot.label == text().folder_button);
        let (from, has_keys) = (button.map(|spot| spot.area), panel.has_keys());
        drop(spots);
        if let Some(from) = from {
            self.has_menu_keys = has_keys;
            self.open_menu(pieces, from, Side::Below, Source::Other);
        }
    }

    /// A line of that menu was picked. A new folder is already ready to be named.
    pub(super) fn file_favorite(&mut self, at: usize) {
        let home = self.home.clone();
        let Some(board) = self.organizer() else {
            return;
        };
        let Some((Line::One(_), this)) = board.chosen() else {
            return;
        };
        let all = &board.shown.all;
        let mut folders = arrange::folders(all).into_iter();
        let old = match at.checked_sub(1) {
            None => Some(String::new()),
            Some(at) => folders.nth(at),
        };
        let is_new = old.is_none();
        let folder = old.unwrap_or_else(|| arrange::new_folder(text(), all));
        if folder == this.folder {
            return;
        }
        if let Err(error) = favorites::file(&home, &this, &folder) {
            return self.tell_favorite(trouble(&error));
        }
        self.fill_favorites();
        self.point_favorite(&this, is_new);
        if is_new {
            self.edit_name();
        }
    }

    /// Takes the keyboard to the name, all selected, ready to be replaced.
    fn edit_name(&mut self) {
        let is_empty = self.organizer().is_none_or(|board| board.shown.is_empty());
        let Some(panel) = self.panel.as_mut().filter(|_| !is_empty) else {
            return;
        };
        panel.point_to(Place::Input(0));
        if let Some(field) = panel.pen_mut() {
            field.mark_all();
        }
        self.typed = Instant::now();
        self.slide_field();
        self.is_dirty = true;
    }

    /// Enter: from the list it goes to the name, and from the name it goes back to the list.
    pub(super) fn go_to_name(&mut self) {
        let is_writing = self.is_in_form();
        match self.panel.as_mut().filter(|_| is_writing) {
            Some(panel) => panel.point_to(Place::List),
            None => self.edit_name(),
        }
        self.is_dirty = true;
    }

    /// The keys that work anywhere in the dialog. Returns whether this was one of them.
    pub(super) fn key_in_organizer(&mut self, key: &Pressed) -> bool {
        if !self.is_organizing() {
            return false;
        }
        match key.sym {
            sym::UP | sym::DOWN if key.alt => self.shift_favorite(key.sym == sym::UP),
            sym::F2 => self.edit_name(),
            _ => return false,
        }
        true
    }
}
