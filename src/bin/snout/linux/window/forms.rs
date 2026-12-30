//! The dialogs where something is typed or picked, and what is done with what is in them.

use super::super::carry::{Clash, Job, Meter, Outcome, Reply};
use super::super::dates::{self, Dates};
use super::super::desk::{self, Errand};
use super::super::form::{Form, Input, Item, List, Part, Purpose};
use super::super::names;
use super::super::panel::Place;
use super::super::programs::{self, Program};
use super::typing::sym;
use super::*;
use snout::fold::folded;
use snout::protocol::Alter;
use std::path::PathBuf;

/// What is being copied or moved.
pub struct Carrying {
    meter: Arc<Meter>,
    is_move: bool,
}

/// The home folder, for the `~` and to start the choice of a folder.
fn home() -> PathBuf {
    std::env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from)
}

/// A path typed by hand, counted from the root or from the home folder.
fn typed_path(text: &str) -> PathBuf {
    let text = text.trim();
    match text.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => {
            home().join(rest.trim_start_matches('/'))
        }
        _ => PathBuf::from(text),
    }
}

/// Only a folder that exists counts.
fn typed_folder(text: &str) -> Option<PathBuf> {
    let path = typed_path(text);
    (path.is_absolute() && path.is_dir()).then_some(path)
}

/// Only a file in a folder that exists counts.
fn typed_file(text: &str) -> Option<PathBuf> {
    Some(typed_path(text)).filter(|path| export::suits(path))
}

/// What serves as the answer to this request.
fn typed_for(errand: &Errand, text: &str) -> Option<PathBuf> {
    match errand {
        Errand::Save(_) => typed_file(text),
        Errand::List => Some(typed_path(text)).filter(|path| path.is_absolute() && path.is_file()),
        Errand::Carry { .. } | Errand::LeaveOut => typed_folder(text),
    }
}

/// Which programs have what was typed in their name, ignoring case and accents.
fn matching(all: &[Program], text: &str) -> Vec<usize> {
    let wanted = folded(text.trim().as_bytes());
    let has =
        |name: &[u8]| wanted.is_empty() || name.windows(wanted.len()).any(|part| part == wanted);
    let found = all.iter().enumerate();
    let found = found.filter(|(_, one)| has(&folded(one.name.as_bytes())));
    found.map(|(at, _)| at).collect()
}

impl Window {
    /// Whether the keyboard is in a field of an open dialog.
    pub(super) fn is_in_form(&self) -> bool {
        self.panel
            .as_ref()
            .is_some_and(|panel| panel.pen().is_some())
    }

    /// Opens a dialog, with the keyboard on its first field or, with none, on the list.
    pub(super) fn show_form(&mut self, form: Form) {
        self.show_panel(Panel::form(form));
        self.check_form();
        self.place();
        if let Some(panel) = &mut self.panel {
            panel.point_first();
        }
        self.typed = Instant::now();
        self.slide_field();
    }

    /// Something changed in what is typed or checked.
    pub(super) fn check_form(&mut self) {
        self.recheck = None;
        let Some(form) = self.panel.as_mut().and_then(Panel::as_form_mut) else {
            return;
        };
        match &form.purpose {
            Purpose::Into(Errand::Save(_)) => {
                let (t, is_empty) = (text(), form.text(0).trim().is_empty());
                let path = typed_file(form.text(0));
                form.can = path.is_some();
                let line = match path {
                    // Whoever types the name here didn't go through any dialog that would warn about that.
                    Some(path) if path.exists() => t.export_over,
                    None if !is_empty => t.export_wrong,
                    _ => "",
                };
                form.news = (line.to_owned(), !line.is_empty());
            }
            Purpose::Into(errand) => {
                let (t, written) = (text(), form.text(0));
                let can = typed_for(errand, written).is_some();
                let (is_ended, line) = match errand {
                    // Whoever is still on a folder just hasn't finished typing.
                    Errand::List => (!typed_path(written).is_dir(), t.list_missing),
                    _ => (true, t.folder_wrong),
                };
                let is_wrong = !can && !written.trim().is_empty() && is_ended;
                let line = if is_wrong { line } else { "" };
                form.can = can;
                form.news = (line.to_owned(), is_wrong);
            }
            Purpose::With { all, .. } => {
                let found = matching(all, form.text(0));
                let item = |at: &usize| {
                    let one = &all[*at];
                    let more = match (one.is_usual, one.is_known) {
                        (true, _) => text().with_usual,
                        (_, true) => text().with_known,
                        _ => "",
                    };
                    Item {
                        name: one.name.clone(),
                        more: more.to_owned(),
                        ..Item::default()
                    }
                };
                let items: Vec<Item> = found.iter().map(item).collect();
                // Whoever is typing wants the first of those that are left.
                if items != form.list.items {
                    (form.list.at, form.list.top) = (None, 0);
                    form.list.fill(items);
                }
                form.can = form.list.at.is_some();
            }
            Purpose::Many { .. } => form.name_all(),
            Purpose::Latest { .. } => self.ask_latest(),
            Purpose::Without(_) | Purpose::Web(_) => {}
            Purpose::Shortcuts(_) => self.find_shortcuts(),
            Purpose::Columns(_) => self.find_columns(),
            Purpose::Organize(_) => self.name_favorite(),
            Purpose::Drives(_) => self.wishes.push_back(Wish::Drives),
            Purpose::Options(_) => self.fill_options(),
            Purpose::Dates { before, .. } => {
                let now = [form.text(0), form.text(1)];
                let wanted = dates::wanted(now, before);
                form.can = wanted.is_ok_and(|all| all.iter().any(Option::is_some));
                let example = dates::shown(snout::calendar::now() as i64);
                let line = wanted.map(|_| String::new());
                form.news = match line {
                    Ok(line) => (line, false),
                    Err(_) => (text().dates_wrong.replace('*', &example), true),
                };
            }
        }
        self.is_dirty = true;
    }

    /// A button, a checkbox or Enter in an open dialog.
    pub(super) fn answer_form(&mut self, answer: Answer) {
        let Some(form) = self.panel.as_mut().and_then(Panel::as_form_mut) else {
            return;
        };
        match answer {
            Answer::Toggle(at) if form.sheets().is_some() => self.toggle_option(at),
            Answer::Toggle(at) => {
                if let Some(check) = form.checks.get_mut(at) {
                    check.is_on = !check.is_on;
                }
                self.check_form();
            }
            Answer::Pick => self.pick_piece(),
            Answer::Add => self.ask_folder(Errand::LeaveOut),
            Answer::Drop if matches!(form.purpose, Purpose::Organize(_)) => self.take_favorite(),
            Answer::Drop if matches!(form.purpose, Purpose::Drives(_)) => self.turn_drive(),
            Answer::Drop => self.take_back(),
            Answer::Again => self.alter_drives(Alter::Again),
            Answer::Browse => self.browse(),
            Answer::Shift(is_up) => self.shift_favorite(is_up),
            Answer::File => self.ask_home(),
            Answer::Unset => self.unset_shortcut(),
            Answer::Restore => self.restore_shortcut(),
            Answer::Give => {
                // What is on screen may be from before the last letter, and a folder may have vanished since.
                if self.recheck.is_some() || matches!(form.purpose, Purpose::Into(_)) {
                    self.check_form();
                }
                // This one stays open, so the user can see more than one.
                if self.is_latest() {
                    return self.reveal_news();
                }
                if self.is_shortcuts() {
                    return self.go_to_catch();
                }
                if self.is_organizing() {
                    return self.go_to_name();
                }
                if self.is_choosing_columns() {
                    return self.toggle_column();
                }
                if self.is_showing_drives() {
                    return;
                }
                if self.is_on_web() {
                    return self.save_web();
                }
                let form = self.panel.as_ref().and_then(Panel::as_form);
                if form.is_some_and(|form| form.can) {
                    self.give_form();
                }
            }
            _ => {}
        }
    }

    fn give_form(&mut self) {
        let Some(form) = self.panel.take().and_then(Panel::into_form) else {
            return;
        };
        let [written, second] = [0, 1].map(|at| form.text(at).to_owned());
        match form.purpose {
            Purpose::Into(errand) => {
                if let Some(folder) = typed_for(&errand, &written) {
                    self.found_folder(errand, folder);
                }
            }
            Purpose::With { path, all } => {
                let found = matching(&all, &written);
                let chosen = form.list.at.and_then(|at| found.get(at).copied());
                if let Some(at) = chosen {
                    actions::open_with(&all[at], &path, &self.post);
                }
            }
            Purpose::Without(_)
            | Purpose::Latest { .. }
            | Purpose::Shortcuts(_)
            | Purpose::Columns(_)
            | Purpose::Organize(_)
            | Purpose::Drives(_)
            | Purpose::Web(_)
            | Purpose::Options(_) => {}
            Purpose::Many { rows, .. } => {
                let names = form.list.items.into_iter().map(|item| item.more);
                names::start(rows, names.collect(), &self.home, &self.post);
            }
            Purpose::Dates { rows, before } => {
                if let Ok(dates) = dates::wanted([&written, &second], &before) {
                    self.change_dates(&rows, dates);
                }
            }
        }
    }

    /// The keys of a dialog with fields. Returns whether the key was meant for it.
    pub(super) fn key_in_form(&mut self, key: &Pressed) -> bool {
        let is_latest = self.is_latest();
        if is_latest && self.key_in_latest(key) {
            return true;
        }
        if self.key_in_organizer(key) {
            return true;
        }
        if self.panel.as_ref().is_some_and(Panel::is_options) {
            // The rest is as in a message box: Tab moves, and Enter and space press.
            return self.key_in_options(key);
        }
        let page = self.panel.as_ref().and_then(Panel::as_form);
        let Some(page) = page.map(|form| form.list.room as isize) else {
            return false;
        };
        let Some(panel) = &mut self.panel else {
            return false;
        };
        let place = panel.kind(panel.pointed());
        if place == Some(Place::Catch) {
            return self.key_in_catch(key);
        }
        let is_writing = matches!(place, Some(Place::Input(_)));
        let has_list = panel.as_form().is_some_and(|form| {
            let is_listed = form.parts.iter().any(|part| matches!(part, Part::List));
            is_listed && (is_writing && !is_latest || place == Some(Place::List))
        });
        let steps = match key.sym {
            sym::UP => -1,
            sym::DOWN => 1,
            sym::PAGE_UP => -page,
            sym::PAGE_DOWN => page,
            // In a field these move through the text.
            sym::HOME if !is_writing => isize::MIN / 2,
            sym::END if !is_writing => isize::MAX / 2,
            _ => 0,
        };
        if steps != 0
            && has_list
            && let Some(form) = panel.as_form_mut()
        {
            form.list.step(steps);
            self.pick_line();
            return true;
        }
        if key.sym == sym::ENTER
            && matches!(place, Some(Place::Input(_) | Place::List | Place::Check(_)))
        {
            self.answer(Answer::Give);
            return true;
        }
        if key.sym == sym::SPACE && place == Some(Place::List) && self.is_choosing_columns() {
            self.answer(Answer::Give);
            return true;
        }
        if key.sym == sym::DEL && place == Some(Place::List) && self.is_showing_drives() {
            self.drop_drive();
            return true;
        }
        if key.sym == sym::DEL && place == Some(Place::List) {
            self.answer(Answer::Drop);
            return true;
        }
        if !is_writing {
            return false;
        }
        if matches!(
            key.sym,
            sym::ESC | sym::TAB | sym::BACK_TAB | sym::UP | sym::DOWN
        ) {
            return false;
        }
        if !key.text.is_empty() {
            self.pen_mut().put(&key.text);
            self.wrote();
        } else if typing::spelled(key) == "Ctrl+A" {
            self.edit(Typing::All);
        } else {
            self.key_in_text(key);
        }
        true
    }

    /// The mouse button went down on a field or on the list of an open dialog.
    pub(super) fn press_in_form(&mut self, at: usize, count: u32) {
        let (x, y) = self.mouse;
        let Some(panel) = &mut self.panel else { return };
        match panel.kind(at) {
            Some(Place::Input(_)) => {
                panel.point(at);
                let (at, shift) = (self.letter_at(x), self.held.shift);
                let pen = self.pen_mut();
                match count {
                    1 => pen.go(at, shift),
                    2 => pen.mark_word(at),
                    _ => pen.mark_all(),
                }
                self.typed = Instant::now();
                self.slide_field();
            }
            Some(Place::List) => {
                panel.point(at);
                let line = panel.line_at(y);
                if let (Some(line), Some(form)) = (line, panel.as_form_mut()) {
                    form.list.point(line);
                    // Only where picking a line is the answer. One with a checkbox changes on the first click.
                    let is_answer = match form.purpose {
                        Purpose::Columns(_) => true,
                        Purpose::With { .. }
                        | Purpose::Latest { .. }
                        | Purpose::Shortcuts(_)
                        | Purpose::Organize(_) => count == 2,
                        _ => false,
                    };
                    if is_answer {
                        self.pressed = Spot::Nothing;
                        self.answer(Answer::Give);
                    } else {
                        self.pick_line();
                    }
                }
            }
            Some(Place::Catch) => panel.point(at),
            _ => {}
        }
    }

    /// Another line of the list was picked.
    fn pick_line(&mut self) {
        if self.is_shortcuts() {
            return self.pick_shortcut();
        }
        if self.is_organizing() {
            return self.pick_favorite();
        }
        if self.is_showing_drives() {
            return self.check_drives();
        }
        if let Some(form) = self.panel.as_mut().and_then(Panel::as_form_mut)
            && matches!(form.purpose, Purpose::Many { is_read: true, .. })
        {
            form.news = names::news(&form.list.items, form.list.at);
        }
    }

    // Open with, and the dates.

    pub(super) fn ask_program(&mut self, row: &Row) {
        let t = text();
        let path = row.path();
        let all = programs::find(&path);
        self.show_form(Form {
            purpose: Purpose::With { path, all },
            title: plain(t.open_with).trim_end_matches('…').to_owned(),
            wide: PANEL_SIZE.0,
            parts: vec![
                Part::Note(line::shown(&row.name)),
                Part::Input(0),
                Part::List,
            ],
            inputs: vec![Input::new(t.with_find, String::new())],
            checks: Vec::new(),
            list: List {
                can_choose: true,
                empty: t.with_none,
                ..List::default()
            },
            news: (String::new(), false),
            can: false,
            buttons: vec![
                (plain(t.open), Answer::Give),
                (t.cancel.to_owned(), Answer::Close),
            ],
        });
    }

    pub(super) fn ask_dates(&mut self, rows: Vec<Row>) {
        let t = text();
        // With several, each one has its own, and the fields start out blank.
        let (who, before) = match &rows[..] {
            [row] => (line::shown(&row.name), dates::read(row).unwrap_or_default()),
            rows => {
                let count = line::number(rows.len() as u64);
                (t.dates_many.replace('*', &count), <[String; 2]>::default())
            }
        };
        let names = [t.dates_names[0], t.dates_names[2]];
        let inputs = names.iter().zip(&before);
        let inputs = inputs.map(|(name, now)| Input::new(name, now.clone()));
        self.show_form(Form {
            inputs: inputs.collect(),
            purpose: Purpose::Dates { rows, before },
            title: t.dates_title.to_owned(),
            wide: DATES_PAIR,
            parts: vec![
                Part::Line(who),
                Part::Pair(0, 1),
                Part::Note(t.dates_note.to_owned()),
                Part::News,
            ],
            checks: Vec::new(),
            list: List::default(),
            news: (String::new(), false),
            can: false,
            buttons: vec![
                (t.dates_go.to_owned(), Answer::Give),
                (t.cancel.to_owned(), Answer::Close),
            ],
        });
    }

    fn change_dates(&mut self, rows: &[Row], dates: Dates) {
        let t = text();
        let (done, missed) = dates::write_all(rows, dates);
        self.client.hurry();
        match done {
            0 => {}
            1 => self.say(t.dated.to_owned()),
            many => self.say(t.dated_many.replace('*', &line::number(many as u64))),
        }
        if let Some(missed) = missed {
            let [title, body] = actions::undated(&missed);
            self.tell(&title, &body);
        }
    }

    // Copy and move.

    /// Asks for the folder through whatever the system has for that.
    pub(super) fn ask_folder(&mut self, errand: Errand) {
        let (title, label) = errand.words();
        let start = self.first_folder(&errand);
        let left = match &mut self.desk {
            Some(desk) => desk.seek([&title, label], &start, errand),
            None => Some(Told::Unasked(errand)),
        };
        left.into_iter().for_each(|told| self.hear(told));
    }

    /// Where the choice starts: in the folder from the last time, if it still exists.
    fn first_folder(&self, errand: &Errand) -> PathBuf {
        let last = match errand {
            Errand::Save(_) | Errand::List => &self.list_folder,
            _ => &self.last_folder,
        };
        let last = last.clone().filter(|folder| folder.is_dir());
        last.unwrap_or_else(home)
    }

    /// Nobody asks on our behalf, so the path is typed here.
    pub(super) fn type_folder(&mut self, errand: Errand) {
        let t = text();
        let (title, label) = errand.words();
        let mut start = self.first_folder(&errand);
        let mut name = t.folder;
        if let Errand::Save(_) = errand {
            start.push(desk::file_name());
        }
        if let Errand::Save(_) | Errand::List = errand {
            name = t.export_file;
        }
        let start = line::shown(std::os::unix::ffi::OsStrExt::as_bytes(start.as_os_str()));
        self.show_form(Form {
            purpose: Purpose::Into(errand),
            title,
            wide: PANEL_SIZE.0,
            parts: vec![Part::Input(0), Part::News],
            inputs: vec![Input::new(name, start)],
            checks: Vec::new(),
            list: List::default(),
            news: (String::new(), false),
            can: false,
            buttons: vec![
                (label.to_owned(), Answer::Give),
                (t.cancel.to_owned(), Answer::Close),
            ],
        });
    }

    pub(super) fn found_folder(&mut self, errand: Errand, folder: PathBuf) {
        match errand {
            Errand::LeaveOut => self.leave_out(&folder),
            Errand::Save(parcel) => self.save_list(*parcel, folder),
            Errand::List => self.open_list(folder),
            Errand::Carry { rows, is_move } => {
                self.last_folder = Some(folder.clone());
                let rows = actions::outermost(&rows).into_iter().cloned().collect();
                self.carry(Job {
                    rows,
                    to: folder,
                    is_move,
                    clash: Clash::Ask,
                });
            }
        }
    }

    pub(super) fn is_carrying(&self) -> bool {
        self.carrying.is_some()
    }

    pub(super) fn carry(&mut self, job: Job) {
        if self.is_carrying() {
            return self.say(text().carry_busy.to_owned());
        }
        let meter = Arc::new(Meter::new(&job.rows));
        self.carrying = Some(Carrying {
            meter: meter.clone(),
            is_move: job.is_move,
        });
        self.said = None;
        self.is_dirty = true;
        self.wishes.push_back(Wish::Carry(job, meter));
    }

    pub(super) fn halt(&self) {
        if let Some(carrying) = &self.carrying {
            carrying.meter.stop();
        }
    }

    /// How much has been done, for the status bar.
    pub(super) fn progress(&self) -> Option<String> {
        let (t, now) = (text(), self.carrying.as_ref()?);
        let what = t.carrying[usize::from(now.is_move)];
        if now.meter.whole() == 0 {
            return Some(what.to_owned());
        }
        let part = t.carrying_part;
        let part = part.replace('*', &now.meter.percent().to_string());
        let part = part.replace('#', &line::size(now.meter.whole()));
        Some(format!("{what} {part}"))
    }

    /// How it ended, or what is left to decide.
    pub(super) fn carried(&mut self, reply: Reply) {
        self.carrying = None;
        self.is_dirty = true;
        match reply {
            Reply::Clash(job, names) => {
                let words = actions::clash(&names, &job.to);
                self.nest(Panel::clash(words, &job));
            }
            Reply::Done(out) => self.tell_carried(&out),
        }
    }

    fn tell_carried(&mut self, out: &Outcome) {
        let (t, at) = (text(), usize::from(out.is_move));
        if out.is_nothing {
            return self.tell(t.nothing_to_move, t.nothing_to_move_body);
        }
        // Even what was left half done changed the folder.
        self.client.hurry();
        if out.is_stopped {
            self.say(t.halted[at].to_owned());
        } else if out.done > 0 {
            let lines = if out.is_move { t.moved } else { t.copied };
            let line = match out.done {
                1 => lines[0].to_owned(),
                many => lines[1].replace('*', &line::number(many as u64)),
            };
            self.say(line.replace('#', &actions::folder_name(&out.to)));
        }
        if let Some([title, body]) = actions::uncarried(out) {
            self.tell(&title, &body);
        }
    }
}
