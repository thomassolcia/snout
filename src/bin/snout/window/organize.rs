//! The screen that gives name and order to the favorites.
//!
//! As in the options one, each change applies at once. The name is saved while the user types.

use super::field::flatten;
use super::form::{Form, Letter, Screen, TOP, list_tall};
use super::menu::Folder;
use super::{App, repaint, send};
use crate::arrange::{Row, detail, find, folders, is_taken, new_folder, rows, spoken, title, ways};
use crate::favorites::{self, Favorite, LONGEST_NAME};
use snout::design::*;
use snout::fold::to_utf16;
use snout::paint;
use snout::panel::explain;
use snout::pipe::wide;
use snout::prefs;
use snout::setup::SETTINGS;
use snout::text::text;
use std::cell::{Cell, RefCell};
use std::io;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{BeginPaint, EndPaint, HDC, InvalidateRect, PAINTSTRUCT};
use windows_sys::Win32::UI::Controls::{DRAWITEMSTRUCT, EM_SETLIMITTEXT, EM_SETSEL};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::{
    SHACF_AUTOAPPEND_FORCE_OFF, SHACF_AUTOSUGGEST_FORCE_OFF, SHAutoComplete,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::w;

/// Measures in pixels of a screen at 100%. Each part starts where the one above ends.
const WIDTH: i32 = ORGANIZE_WIDE;
const ROOM: i32 = WIDTH - EDGE * 2;
const LIST_WIDTH: i32 = ROOM - BUTTON_WIDTH - SMALL;
const LIST_TOP: i32 = TOP + LINE + TIGHT;
const LIST_TALL: i32 = list_tall(8);
const NEWS_TOP: i32 = LIST_TOP + LIST_TALL + TIGHT;
const NAME_TOP: i32 = NEWS_TOP + LINE + LARGE;
const FIELD_TOP: i32 = NAME_TOP + TITLE + TIGHT;
const NOTE_TOP: i32 = FIELD_TOP + BUTTON + TIGHT;
const HEIGHT: i32 = NOTE_TOP + LINE + EDGE;

/// The buttons beside the list do not go past it. The field and the line below it end before the close button, which shares the height with them.
const _: () = assert!(BUTTON * 4 + SMALL * 3 <= LIST_TALL);
/// Number of each control in the Windows notices.
const LIST: usize = 1;
const UP: usize = 2;
const DOWN: usize = 3;
const TAKE: usize = 4;
const NAME: usize = 5;
const CLOSE: usize = 6;
const FILE: usize = 7;

struct Organizer<'a> {
    app: &'a App,
    form: Form,
    note: HWND,
    list: HWND,
    up: HWND,
    down: HWND,
    take: HWND,
    file: HWND,
    /// The keys that work here or, if something failed, the reason.
    news: HWND,
    name_title: HWND,
    name: HWND,
    name_note: HWND,
    close: HWND,
    all: RefCell<Vec<Favorite>>,
    /// The one changing what is in the field is the screen, and not the user.
    is_filling: Cell<bool>,
}

impl App {
    /// Opens the screen, already on the favorite that is in the window, and only returns when it closes.
    pub fn organize(&self) {
        super::warn_if(Organizer::show(self).is_err());
        // The star of the other windows may have changed.
        prefs::announce();
    }
}

impl<'a> Organizer<'a> {
    fn show(app: &'a App) -> io::Result<()> {
        let t = text();
        let form = Form::new::<Organizer>(
            w!("snout_favorites"),
            t.organize_title,
            app.window,
            [WIDTH, HEIGHT],
        )?;
        // The order of creation is that of Tab, and the screen reader gives the list and the field the name of the label that comes before them.
        let organizer = Organizer {
            app,
            note: form.line(t.organize_note),
            list: form.list(LIST),
            up: form.button(t.move_up, UP),
            down: form.button(t.move_down, DOWN),
            file: form.button(t.folder_button, FILE),
            take: form.button(t.take, TAKE),
            news: form.line(""),
            name_title: form.title(t.name_title),
            name: form.child(w!("EDIT"), "", ES_AUTOHSCROLL as u32 | WS_TABSTOP, NAME),
            name_note: form.line(t.name_note),
            close: form.main_button(t.close, CLOSE),
            all: RefCell::default(),
            is_filling: Cell::new(false),
            form,
        };
        send(organizer.name, EM_SETLIMITTEXT, LONGEST_NAME, 0);
        app.give_menu(organizer.name);
        // SAFETY: the field is ours. This only makes Ctrl+Backspace delete a word instead of typing a little box.
        unsafe {
            let how = SHACF_AUTOSUGGEST_FORCE_OFF | SHACF_AUTOAPPEND_FORCE_OFF;
            SHAutoComplete(organizer.name, how);
        }
        Form::prepare(&organizer);
        organizer.fill(0);
        let now = app.favorite();
        let is_now = |old: &Favorite| now.as_ref().is_some_and(|now| now.is_same(old));
        let at = organizer.all.borrow().iter().position(is_now);
        if let Some(at) = at {
            organizer.choose_this(Row::One(at));
        }
        let first = if organizer.all.borrow().is_empty() {
            organizer.close
        } else {
            organizer.list
        };
        Form::run(&organizer, first);
        Ok(())
    }

    /// Shows what is saved now, with the one in this place selected, or the last one if it no longer exists.
    fn fill(&self, chosen: usize) {
        let (all, trouble) = match favorites::load(SETTINGS) {
            Ok(all) => (all, None),
            Err(error) => (Vec::new(), Some(explain(&error))),
        };
        self.tell(trouble.as_deref());
        let top = send(self.list, LB_GETTOPINDEX, 0, 0);
        send(self.list, WM_SETREDRAW, 0, 0);
        send(self.list, LB_RESETCONTENT, 0, 0);
        let rows = rows(&all);
        for row in &rows {
            let line = wide(&spoken(text(), &all, *row));
            send(self.list, LB_ADDSTRING, 0, line.as_ptr() as isize);
        }
        let many = rows.len();
        self.all.replace(all);
        send(self.list, LB_SETTOPINDEX, top as usize, 0);
        send(self.list, WM_SETREDRAW, 1, 0);
        let how = if many == 0 { SW_HIDE } else { SW_SHOWNA };
        // SAFETY: the list is ours.
        unsafe { ShowWindow(self.list, how) };
        self.choose(chosen.min(many.saturating_sub(1)));
        self.app.check_star();
        repaint(self.form.window);
        repaint(self.list);
    }

    fn choose(&self, at: usize) {
        send(self.list, LB_SETCURSEL, at, 0);
        self.picked();
    }

    fn choose_this(&self, row: Row) {
        let at = rows(&self.all.borrow()).iter().position(|r| *r == row);
        if let Some(at) = at {
            self.choose(at);
        }
    }

    /// Shows what changed and stays on the same favorite or the same folder, wherever they are now.
    fn follow(&self, this: &Favorite, is_folder: bool) {
        self.fill(self.place());
        let row = find(&self.all.borrow(), this, is_folder);
        if let Some(row) = row {
            self.choose_this(row);
        }
    }

    fn place(&self) -> usize {
        send(self.list, LB_GETCURSEL, 0, 0).max(0) as usize
    }

    /// The selected row and its favorite, which for a folder is the first one.
    fn chosen(&self) -> Option<(Row, Favorite)> {
        let at = usize::try_from(send(self.list, LB_GETCURSEL, 0, 0)).ok()?;
        let all = self.all.borrow();
        let row = *rows(&all).get(at)?;
        Some((row, all[row.place()].clone()))
    }

    /// Another favorite was chosen: sets the buttons and the name field.
    fn picked(&self) {
        let chosen = self.chosen();
        let instead = if chosen.is_none() {
            self.close
        } else {
            self.list
        };
        let ways = chosen
            .as_ref()
            .map_or([false; 2], |(row, _)| ways(&self.all.borrow(), *row));
        let enable = |control, can| self.form.enable(control, can, instead);
        enable(self.up, ways[0]);
        enable(self.down, ways[1]);
        enable(self.take, chosen.is_some());
        enable(self.name, chosen.is_some());
        enable(self.file, matches!(chosen, Some((Row::One(_), _))));
        let (note, name) = match chosen {
            Some((Row::Folder(_), this)) => (text().folder_note, this.folder),
            Some((Row::One(_), this)) => (text().name_note, this.name),
            None => (text().name_note, String::new()),
        };
        self.form.tell(self.name_note, note, false);
        self.is_filling.set(true);
        // SAFETY: the field is ours and the text ends in zero.
        unsafe { SetWindowTextW(self.name, wide(&name).as_ptr()) };
        self.is_filling.set(false);
    }

    /// Tells what went wrong or, with nothing to tell, which keys work here.
    fn tell(&self, trouble: Option<&str>) {
        let line = trouble.unwrap_or(text().organize_keys);
        self.form.tell(self.news, line, trouble.is_some());
    }

    /// The user touched the name.
    fn rename(&self) {
        let Some((row, this)) = self.chosen().filter(|_| !self.is_filling.get()) else {
            return;
        };
        let name = String::from_utf16_lossy(&paint::label(self.name));
        let done = match row {
            Row::One(at) => favorites::rename(SETTINGS, &this, &name)
                .map(|new| new.map(|new| self.all.borrow_mut()[at] = new).is_some()),
            Row::Folder(_) => {
                let new = Favorite {
                    folder: name.trim().to_owned(),
                    ..this.clone()
                };
                // A folder without a name does not exist, so with the field empty it keeps the previous one.
                if new.folder.is_empty() {
                    return self.tell(None);
                }
                if is_taken(&self.all.borrow(), &this, &name) {
                    return self.tell(Some(text().folder_taken));
                }
                favorites::rename_folder(SETTINGS, &this.folder, &name).inspect(|_| {
                    let mut all = self.all.borrow_mut();
                    for old in all.iter_mut().filter(|old| old.is_beside(&this)) {
                        old.folder.clone_from(&new.folder);
                    }
                })
            }
        };
        match done {
            Ok(true) => {
                self.rewrite();
                self.tell(None);
            }
            // Another Snout window removed this one.
            Ok(false) => self.fill(self.place()),
            Err(error) => self.tell(Some(&explain(&error))),
        }
    }

    /// Replaces the text of the rows, which is what a screen reader says. This means removing and adding, and without stopping the drawing they would flicker on each letter.
    fn rewrite(&self) {
        let all = self.all.borrow();
        let top = send(self.list, LB_GETTOPINDEX, 0, 0) as usize;
        let at = self.place();
        send(self.list, WM_SETREDRAW, 0, 0);
        send(self.list, LB_RESETCONTENT, 0, 0);
        for row in rows(&all) {
            let line = wide(&spoken(text(), &all, row));
            send(self.list, LB_ADDSTRING, 0, line.as_ptr() as isize);
        }
        send(self.list, LB_SETCURSEL, at, 0);
        send(self.list, LB_SETTOPINDEX, top, 0);
        send(self.list, WM_SETREDRAW, 1, 0);
        repaint(self.list);
    }

    fn shift(&self, is_up: bool) {
        let Some((row, this)) = self.chosen() else {
            return;
        };
        if !ways(&self.all.borrow(), row)[!is_up as usize] {
            return;
        }
        let is_folder = matches!(row, Row::Folder(_));
        let moved = if is_folder {
            favorites::shift_folder(SETTINGS, &this, is_up)
        } else {
            favorites::shift(SETTINGS, &this, is_up)
        };
        match moved {
            Ok(()) => self.follow(&this, is_folder),
            Err(error) => self.tell(Some(&explain(&error))),
        }
    }

    /// Removes a favorite, or undoes a folder without taking along what is in it.
    fn take(&self) {
        let Some((row, this)) = self.chosen() else {
            return;
        };
        let at = self.place();
        let is_folder = matches!(row, Row::Folder(_));
        let done = if is_folder {
            favorites::rename_folder(SETTINGS, &this.folder, "").map(|_| None)
        } else {
            favorites::remove(SETTINGS, &this)
        };
        match done {
            Ok(lost) => {
                if lost.is_some() {
                    self.app.lost.replace(lost);
                }
                self.fill(at);
                if is_folder {
                    self.form.tell(self.news, text().folder_undone, true);
                }
            }
            Err(error) => self.tell(Some(&explain(&error))),
        }
    }

    /// Asks which folder to put the favorite in. A new one is left ready to get a name.
    fn file(&self) {
        let Some((Row::One(_), this)) = self.chosen() else {
            return;
        };
        let folders = folders(&self.all.borrow());
        let choice = self.app.folder_menu(self.file, &folders, &this.folder);
        let is_new = choice == Some(Folder::New);
        let folder = match choice {
            Some(Folder::Out) => String::new(),
            Some(Folder::In(folder)) => folder,
            Some(Folder::New) => new_folder(text(), &self.all.borrow()),
            None => return,
        };
        if folder == this.folder {
            return;
        }
        if let Err(error) = favorites::file(SETTINGS, &this, &folder) {
            return self.tell(Some(&explain(&error)));
        }
        self.follow(&this, is_new);
        if is_new {
            self.edit_name();
        }
    }

    fn edit_name(&self) {
        if self.chosen().is_some() {
            // SAFETY: the field is ours.
            unsafe { SetFocus(self.name) };
            send(self.name, EM_SETSEL, 0, -1);
        }
    }

    /// The outline of the list, which also holds its place when it is empty.
    fn list_area(&self) -> RECT {
        let s = |n| self.form.scale(n);
        RECT {
            left: s(EDGE),
            top: s(LIST_TOP),
            right: s(EDGE + LIST_WIDTH),
            bottom: s(LIST_TOP + LIST_TALL),
        }
    }

    fn field(&self) -> RECT {
        let s = |n| self.form.scale(n);
        RECT {
            left: s(EDGE),
            top: s(FIELD_TOP),
            right: s(EDGE + LIST_WIDTH),
            bottom: s(FIELD_TOP + BUTTON),
        }
    }

    fn paint(&self) {
        let p = self.form.palette.get();
        let none = to_utf16(text().no_favorites.as_bytes());
        let empty = self.all.borrow().is_empty().then_some(&none[..]);
        let mut job = PAINTSTRUCT::default();
        // SAFETY: the device context is valid between the two calls.
        unsafe {
            let dc = BeginPaint(self.form.window, &mut job);
            paint::fill(dc, &job.rcPaint, p.back);
            self.form.draw_list_frame(dc, &self.list_area(), empty);
            let has_focus = GetFocus() == self.name;
            self.form.brush().field(dc, &self.field(), has_focus, false);
            EndPaint(self.form.window, &job);
        }
    }

    /// The name in front and, dimmed beside it, what it searches for. The ones in a folder sit below it, a little indented.
    fn draw_favorite(&self, item: &DRAWITEMSTRUCT) {
        let all = self.all.borrow();
        let Some(row) = rows(&all).get(item.itemID as usize).copied() else {
            return;
        };
        let p = self.form.palette.get();
        let (area, is_chosen) = self.form.draw_row(item);
        let (front, muted) = if is_chosen {
            (p.on_chosen, p.muted_on_chosen)
        } else {
            (p.text, p.muted)
        };
        let write = |area: &RECT, line: &str, color| {
            let units = to_utf16(line.as_bytes());
            self.form
                .write(item.hDC, area, &units, Letter::Normal, color);
        };
        let symbol = RECT {
            right: area.left + self.form.scale(SYMBOL),
            ..area
        };
        let inside = RECT {
            left: symbol.right + self.form.scale(SMALL),
            ..area
        };
        let this = match row {
            Row::Folder(at) => {
                self.form.with_letter(item.hDC, Letter::Symbol, || {
                    paint::symbol(item.hDC, &symbol, sign::FOLDER, muted);
                });
                return write(&inside, &all[at].folder, front);
            }
            Row::One(at) => &all[at],
        };
        let mut left = if this.folder.is_empty() { area } else { inside };
        let detail = detail(text(), this);
        if !detail.is_empty() {
            let half = RECT {
                left: (area.left + area.right) / 2,
                ..area
            };
            left.right = half.left - self.form.scale(SMALL);
            write(&half, &detail, muted);
        }
        write(&left, &title(text(), this), front);
    }
}

impl Screen for Organizer<'_> {
    fn form(&self) -> &Form {
        &self.form
    }

    fn arrange(&self) {
        let s = |n| self.form.scale(n);
        let place = |window, left, top, wide, tall| {
            // SAFETY: the control is ours.
            unsafe { MoveWindow(window, left, top, wide, tall, 0) };
        };
        let line = |window, top, wide, tall| place(window, s(EDGE), s(top), s(wide), s(tall));
        line(self.note, TOP, ROOM, LINE);
        line(self.news, NEWS_TOP, ROOM, LINE);
        line(self.name_title, NAME_TOP, LIST_WIDTH, TITLE);
        line(self.name_note, NOTE_TOP, LIST_WIDTH, LINE);
        self.form.place_list(self.list, &self.list_area());
        let side = s(WIDTH - EDGE - BUTTON_WIDTH);
        let button = |window, top| place(window, side, s(top), s(BUTTON_WIDTH), s(BUTTON));
        let column = [self.up, self.down, self.file, self.take];
        for (window, at) in column.into_iter().zip(0..) {
            button(window, LIST_TOP + (BUTTON + SMALL) * at);
        }
        button(self.close, HEIGHT - EDGE - BUTTON);
        let (field, tall) = (self.field(), self.form.letter_height());
        let top = field.top + (field.bottom - field.top - tall) / 2;
        let wide = field.right - field.left - s(MARGIN) * 2;
        place(self.name, field.left + s(MARGIN), top, wide, tall);
        // Otherwise the name does not line up with the list.
        flatten(self.name);
    }
    fn key(&self, message: &MSG) -> bool {
        let key = message.wParam as VIRTUAL_KEY;
        let in_name = message.hwnd == self.name;
        match (message.message, key) {
            // With Alt held the key arrives through this message.
            (WM_SYSKEYDOWN, VK_UP | VK_DOWN) => self.shift(key == VK_UP),
            (WM_KEYDOWN, VK_F2) => self.edit_name(),
            (WM_KEYDOWN, VK_DELETE) if message.hwnd == self.list => self.take(),
            // SAFETY: the list is ours.
            (WM_KEYDOWN, VK_RETURN) if in_name => unsafe { _ = SetFocus(self.list) },
            _ => return false,
        }
        true
    }

    fn handle(&self, message: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        match message {
            WM_COMMAND => match (w & 0xFFFF, (w >> 16) as u32) {
                (LIST, LBN_SELCHANGE) => self.picked(),
                (LIST, LBN_DBLCLK) => self.edit_name(),
                (NAME, EN_CHANGE) => self.rename(),
                (NAME, EN_SETFOCUS | EN_KILLFOCUS) => {
                    // SAFETY: the window is ours and the rectangle lives during the call.
                    unsafe { InvalidateRect(self.form.window, &self.field(), 0) };
                }
                (UP | DOWN, BN_CLICKED) => self.shift(w & 0xFFFF == UP),
                (TAKE, BN_CLICKED) => self.take(),
                (FILE, BN_CLICKED) => self.file(),
                (CLOSE, BN_CLICKED) => self.form.close(),
                _ => return None,
            },
            WM_PAINT => self.paint(),
            WM_DRAWITEM => {
                // SAFETY: in this message `l` points to the description of what to draw, which here is always a row of the list.
                self.draw_favorite(unsafe { &*(l as *const DRAWITEMSTRUCT) });
                return Some(1);
            }
            // Disabled, the field asks for its colors as if it were a text line.
            WM_CTLCOLORSTATIC if l as HWND == self.name => {
                let p = self.form.palette.get();
                return Some(self.form.color(w as HDC, p.off, p.field));
            }
            _ => return None,
        }
        Some(0)
    }
}

#[cfg(test)]
mod tests {
    use super::super::form::Ruler;
    use super::*;
    use snout::text::BOTH;

    #[test]
    fn texts_fit_on_the_screen() {
        let ruler = Ruler::new();
        for t in BOTH {
            ruler.fits(t.name_title, Letter::Strong, LIST_WIDTH);
            for line in [
                t.organize_note,
                t.organize_keys,
                t.folder_taken,
                t.folder_undone,
            ] {
                ruler.fits(line, Letter::Normal, ROOM);
            }
            for line in [t.name_note, t.folder_note, t.no_favorites] {
                ruler.fits(line, Letter::Normal, LIST_WIDTH);
            }
            for label in [t.move_up, t.move_down, t.take, t.folder_button, t.close] {
                ruler.fits(label, Letter::Normal, BUTTON_WIDTH - LARGE);
            }
        }
    }
}
