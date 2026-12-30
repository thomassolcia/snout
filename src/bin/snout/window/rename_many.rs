//! The screen that gives new names to several items at once, with the before and after of each one.
//!
//! Nothing changes on disk until the button is pressed, and it only lights up when all the names are valid.

use super::field::flatten;
use super::form::{Form, Letter, Screen, TOP, list_tall};
use super::{App, repaint, send};
use crate::actions::{self, Failure};
use crate::batch::{self, Flaw, Recipe, Wrong, is_changed};
use crate::format::Local;
use snout::design::*;
use snout::fold::to_utf16;
use snout::paint;
use snout::pipe::wide;
use snout::protocol::Row;
use snout::text::{Text, text};
use std::cell::{Cell, RefCell};
use std::io;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows_sys::Win32::UI::Controls::{
    DRAWITEMSTRUCT, EM_REPLACESEL, EM_SETLIMITTEXT, EM_SETSEL, NM_CUSTOMDRAW, NMCUSTOMDRAW, NMHDR,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::w;

/// Sizes in pixels of a screen at 100%. Each part starts where the one above ends.
const WIDTH: i32 = RENAME_WIDE;
const ROOM: i32 = WIDTH - EDGE * 2;
const HALF: i32 = (ROOM - LARGE) / 2;
const FIELD_TOP: i32 = TOP + TITLE + TIGHT;
const NOTE_TOP: i32 = FIELD_TOP + BUTTON + TIGHT;
const SWAP_TOP: i32 = NOTE_TOP + LINE + SMALL;
const SWAP_FIELD: i32 = SWAP_TOP + TITLE + TIGHT;
const BOXES_TOP: i32 = SWAP_FIELD + BUTTON + SMALL;
const LIST_TOP: i32 = BOXES_TOP + ROW + SMALL;
const LIST_TALL: i32 = list_tall(9);
const NEWS_TOP: i32 = LIST_TOP + LIST_TALL + TIGHT;
const BUTTONS_TOP: i32 = NEWS_TOP + LINE + LARGE;
const HEIGHT: i32 = BUTTONS_TOP + BUTTON + EDGE;
/// The whole screen fits on a 1080-line monitor at 150%, with the taskbar and the title bar.
const _: () = assert!(HEIGHT * 3 / 2 <= 1080 - 120);

/// Number of each control in the Windows notifications.
const TEMPLATE: usize = 1;
const INSERT: usize = 2;
const FIND: usize = 3;
const WITH: usize = 4;
const REGEX: usize = 5;
const WHOLE: usize = 6;
const LIST: usize = 7;
const GO: usize = 8;
const CANCEL: usize = 9;
const LONGEST: usize = 300;
/// With more items than this there would be no checking them at every keystroke.
const MOST: usize = 5000;
/// How long to wait after the last keystroke before rebuilding the list.
const PAUSE: usize = 1;
const PAUSE_FOR: u32 = 120;

struct Renamer<'a> {
    app: &'a App,
    form: Form,
    rows: &'a [Row],
    template_title: HWND,
    template: HWND,
    insert: HWND,
    note: HWND,
    find_title: HWND,
    find: HWND,
    with_title: HWND,
    with: HWND,
    regex: HWND,
    whole: HWND,
    list: HWND,
    news: HWND,
    go: HWND,
    cancel: HWND,
    names: RefCell<Vec<String>>,
    flaws: RefCell<Vec<Option<Flaw>>>,
    can_go: Cell<bool>,
}

impl App {
    pub fn rename_many(&self, rows: &[Row]) {
        if rows.len() > MOST {
            let most = Local::current().count(MOST as u64);
            return self.tell(text().rename_title, &text().rename_most.replace('*', &most));
        }
        match Renamer::show(self, rows) {
            Ok(Some(names)) => actions::rename_many(rows, &names, self.window),
            Ok(None) => {}
            Err(_) => super::warn_if(true),
        }
        snout::memory::give_back();
    }

    /// How it ended: how many changed, or why none did.
    pub fn renamed_many(&self, count: usize) {
        let t = text();
        let Some(failure) = actions::rename_failure(self.window) else {
            return self.say(renamed(t, count));
        };
        let (title, body) = trouble(t, &failure);
        self.tell(title, &body.replace('*', &failure.name));
    }
}

/// The title and the text of the message, with `*` in place of the name.
fn trouble(t: &Text, failure: &Failure) -> (&'static str, &'static str) {
    match failure {
        Failure {
            is_undone: false, ..
        } => (t.rename_broken, t.rename_broken_body),
        Failure { is_taken: true, .. } => (t.rename_failed, t.rename_taken_body),
        _ => (t.rename_failed, t.rename_failed_body),
    }
}

/// What the status bar says once the names have changed.
fn renamed(t: &Text, count: usize) -> String {
    if count == 1 {
        return t.renamed_one.to_owned();
    }
    let count = Local::current().count(count as u64);
    t.renamed_many.replace('*', &count)
}

fn reason(t: &Text, flaw: Flaw) -> String {
    match flaw {
        Flaw::Empty => t.flaw_empty.to_owned(),
        Flaw::Letter(letter) if letter.is_control() => t.flaw_control.to_owned(),
        Flaw::Letter(letter) => t.flaw_letter.replace('*', letter.encode_utf8(&mut [0; 4])),
        Flaw::Reserved => t.flaw_reserved.to_owned(),
        Flaw::TooLong => t.flaw_long.to_owned(),
        Flaw::Twice => t.flaw_twice.to_owned(),
        Flaw::Taken => t.flaw_taken.to_owned(),
    }
}

/// The bottom line: what is left to understand, what is wrong with the selected row or with the first wrong one, or how many are going to change.
fn news(
    t: &Text,
    rows: &[Row],
    names: &Result<Vec<String>, Wrong>,
    flaws: &[Option<Flaw>],
    chosen: Option<usize>,
) -> (String, bool) {
    let names = match names {
        Err(Wrong::Piece(piece)) => return (t.rename_piece.replace('*', piece), true),
        Err(Wrong::Find) => return (t.rename_find.to_owned(), true),
        Ok(names) => names,
    };
    let is_bad = |at: &usize| flaws.get(*at).is_some_and(Option::is_some);
    let bad = chosen
        .filter(is_bad)
        .or_else(|| (0..flaws.len()).find(is_bad));
    if let Some(at) = bad
        && let Some(flaw) = flaws[at]
    {
        let name = String::from_utf8_lossy(&rows[at].name);
        let line = t.rename_flaw.replace('#', &reason(t, flaw));
        return (line.replace('*', &name), true);
    }
    let pairs = rows.iter().zip(names);
    let changed = pairs.filter(|(row, name)| is_changed(row, name));
    let line = match changed.count() {
        0 => t.rename_none.to_owned(),
        1 => t.rename_one.to_owned(),
        count => {
            let count = Local::current().count(count as u64);
            t.rename_count.replace('*', &count)
        }
    };
    (line, false)
}

/// Whether there is already something with this name. On a network folder each question can take long, so there it is the renaming itself that finds out, stopping at the taken name and giving the others back.
fn exists(path: &[u8]) -> bool {
    !path.starts_with(b"\\\\") && actions::exists(path)
}

impl<'a> Renamer<'a> {
    /// The new names, if the user confirmed.
    fn show(app: &'a App, rows: &'a [Row]) -> io::Result<Option<Vec<String>>> {
        let t = text();
        let form = Form::new::<Renamer>(
            w!("snout_rename"),
            t.rename_title,
            app.window,
            [WIDTH, HEIGHT],
        )?;
        let edit = ES_AUTOHSCROLL as u32 | WS_TABSTOP;
        let check = BS_AUTOCHECKBOX as u32 | WS_TABSTOP;
        let mut names = Vec::new();
        let start = t.rename_pieces[0].1;
        // The creation order is the Tab order, and the screen reader names each field after the label that comes before it.
        let renamer = Renamer {
            app,
            rows,
            template_title: form.title(t.rename_name),
            template: form.child(w!("EDIT"), start, edit, TEMPLATE),
            insert: form.button(t.rename_insert, INSERT),
            note: form.line(t.rename_note),
            find_title: form.title(t.rename_swap),
            find: form.child(w!("EDIT"), "", edit, FIND),
            with_title: form.title(t.rename_with),
            with: form.child(w!("EDIT"), "", edit, WITH),
            regex: form.child(w!("BUTTON"), t.rename_regex, check, REGEX),
            whole: form.child(w!("BUTTON"), t.rename_whole, check, WHOLE),
            list: form.list(LIST),
            news: form.line(""),
            go: form.main_button(t.rename_go, GO),
            cancel: form.button(t.cancel, CANCEL),
            names: RefCell::default(),
            flaws: RefCell::default(),
            can_go: Cell::new(false),
            form,
        };
        for edit in [renamer.template, renamer.find, renamer.with] {
            send(edit, EM_SETLIMITTEXT, LONGEST, 0);
        }
        app.give_menu(renamer.template);
        app.give_menu(renamer.find);
        app.give_menu(renamer.with);
        Form::prepare(&renamer);
        renamer.fill();
        send(renamer.template, EM_SETSEL, 0, -1);
        Form::run(&renamer, renamer.template);
        if renamer.can_go.get() {
            names = renamer.names.take();
        }
        Ok((!names.is_empty()).then_some(names))
    }

    fn recipe(&self) -> Recipe {
        let read = |edit| String::from_utf16_lossy(&paint::label(edit));
        let is_on = |button| send(button, BM_GETCHECK, 0, 0) != 0;
        Recipe {
            template: read(self.template),
            find: read(self.find),
            with: read(self.with),
            is_regex: is_on(self.regex),
            is_whole: is_on(self.whole),
        }
    }

    fn chosen(&self) -> Option<usize> {
        usize::try_from(send(self.list, LB_GETCURSEL, 0, 0)).ok()
    }

    /// Rebuilds the names and the list. Returns whether renaming is possible.
    fn fill(&self) -> bool {
        // SAFETY: the window is ours, and stopping a timer that isn't running does nothing.
        unsafe { KillTimer(self.form.window, PAUSE) };
        let names = self.recipe().names(self.rows);
        let flaws = match &names {
            Ok(names) => batch::check(self.rows, names, exists),
            Err(_) => Vec::new(),
        };
        let chosen = self.chosen();
        let (line, is_trouble) = news(text(), self.rows, &names, &flaws, chosen);
        self.form.tell(self.news, &line, is_trouble);
        let is_ready = names.as_ref().is_ok_and(|names| {
            let mut pairs = self.rows.iter().zip(names);
            pairs.any(|(row, name)| is_changed(row, name))
        });
        let is_ready = is_ready && flaws.iter().all(Option::is_none);
        self.form.enable(self.go, is_ready, self.template);
        // With a template that could not be understood, the last list that made sense stays.
        if let Ok(names) = names {
            let top = send(self.list, LB_GETTOPINDEX, 0, 0) as usize;
            send(self.list, WM_SETREDRAW, 0, 0);
            send(self.list, LB_RESETCONTENT, 0, 0);
            for (at, (row, name)) in self.rows.iter().zip(&names).enumerate() {
                let line = spoken(text(), row, name, flaws[at]);
                send(self.list, LB_ADDSTRING, 0, wide(&line).as_ptr() as isize);
            }
            self.names.replace(names);
            self.flaws.replace(flaws);
            send(self.list, LB_SETCURSEL, chosen.unwrap_or(usize::MAX), 0);
            send(self.list, LB_SETTOPINDEX, top, 0);
            send(self.list, WM_SETREDRAW, 1, 0);
        }
        repaint(self.list);
        is_ready
    }

    fn picked(&self) {
        let names = Ok(self.names.borrow().clone());
        let flaws = self.flaws.borrow();
        let (line, is_trouble) = news(text(), self.rows, &names, &flaws, self.chosen());
        self.form.tell(self.news, &line, is_trouble);
    }

    /// The menu with the parts the template accepts. The chosen one goes where the caret is.
    fn insert(&self) {
        let pieces = text().rename_pieces;
        let mut area = RECT::default();
        // SAFETY: the button is ours and the rectangle lives through the call.
        unsafe { GetWindowRect(self.insert, &mut area) };
        let lines: Vec<&str> = pieces.iter().map(|piece| piece.0).collect();
        if let Some(at) = self.app.pick_line(&lines, &area) {
            let piece = wide(pieces[at].1);
            send(self.template, EM_REPLACESEL, 1, piece.as_ptr() as isize);
        }
        // SAFETY: the field is ours.
        unsafe { SetFocus(self.template) };
    }

    fn go(&self) {
        // What is on screen may be from before the last keystroke.
        if self.fill() {
            self.can_go.set(true);
            self.form.close();
        }
    }

    fn list_area(&self) -> RECT {
        self.place(0, LIST_TOP, ROOM, LIST_TALL)
    }

    /// A place on the screen, counting from the inner edge.
    fn place(&self, left: i32, top: i32, wide: i32, tall: i32) -> RECT {
        let s = |n| self.form.scale(n);
        RECT {
            left: s(EDGE + left),
            top: s(top),
            right: s(EDGE + left + wide),
            bottom: s(top + tall),
        }
    }

    /// The fields, with the outline of each one.
    fn fields(&self) -> [(HWND, RECT); 3] {
        let first = ROOM - BUTTON_WIDTH - SMALL;
        [
            (self.template, self.place(0, FIELD_TOP, first, BUTTON)),
            (self.find, self.place(0, SWAP_FIELD, HALF, BUTTON)),
            (
                self.with,
                self.place(HALF + LARGE, SWAP_FIELD, HALF, BUTTON),
            ),
        ]
    }

    fn paint(&self) {
        let p = self.form.palette.get();
        let mut job = PAINTSTRUCT::default();
        // SAFETY: the sheet is valid between the two calls.
        unsafe {
            let dc = BeginPaint(self.form.window, &mut job);
            paint::fill(dc, &job.rcPaint, p.back);
            self.form.draw_list_frame(dc, &self.list_area(), None);
            let focus = GetFocus();
            for (field, area) in self.fields() {
                self.form.brush().field(dc, &area, focus == field, false);
            }
            EndPaint(self.form.window, &job);
        }
    }

    /// The current name and, next to it, what it is going to be. What doesn't change is dimmed, and what is not valid gets a warning in front.
    fn draw_line(&self, item: &DRAWITEMSTRUCT) {
        let at = item.itemID as usize;
        let names = self.names.borrow();
        let (Some(row), Some(name)) = (self.rows.get(at), names.get(at)) else {
            return;
        };
        let p = self.form.palette.get();
        let (area, is_chosen) = self.form.draw_row(item);
        let (front, muted) = if is_chosen {
            (p.on_chosen, p.muted_on_chosen)
        } else {
            (p.text, p.muted)
        };
        let middle = (area.left + area.right) / 2;
        let side = self.form.scale(SYMBOL);
        let old = RECT {
            right: middle - self.form.scale(SMALL),
            ..area
        };
        let new = RECT {
            left: middle + side + self.form.scale(SMALL),
            ..area
        };
        let is_same = !is_changed(row, name);
        let has_flaw = self.flaws.borrow().get(at).is_some_and(Option::is_some);
        let sign = if has_flaw {
            sign::WARNING
        } else if is_same {
            0
        } else {
            NEXT
        };
        let write = |area: &RECT, units: &[u16], letter, color| {
            self.form.write(item.hDC, area, units, letter, color);
        };
        write(&old, &to_utf16(&row.name), Letter::Normal, muted);
        if sign != 0 {
            let place = RECT {
                left: middle,
                right: middle + side,
                ..area
            };
            let color = if has_flaw { p.accent } else { muted };
            self.form.with_letter(item.hDC, Letter::Symbol, || {
                paint::symbol(item.hDC, &place, sign, color);
            });
        }
        let color = if is_same { muted } else { front };
        write(&new, &to_utf16(name.as_bytes()), Letter::Normal, color);
    }
}

/// The row as a screen reader says it.
fn spoken(t: &Text, row: &Row, name: &str, flaw: Option<Flaw>) -> String {
    let old = String::from_utf8_lossy(&row.name);
    let line = t.rename_spoken.replace('#', name).replace('*', &old);
    match flaw {
        Some(flaw) => format!("{line}. {}", reason(t, flaw)),
        None => line,
    }
}

impl Screen for Renamer<'_> {
    fn form(&self) -> &Form {
        &self.form
    }

    fn arrange(&self) {
        let put = |window, area: RECT| {
            let (wide, tall) = (area.right - area.left, area.bottom - area.top);
            // SAFETY: the control is ours.
            unsafe { MoveWindow(window, area.left, area.top, wide, tall, 0) };
        };
        let second = HALF + LARGE;
        let last = ROOM - BUTTON_WIDTH;
        for (window, [left, top, wide, tall]) in [
            (self.template_title, [0, TOP, ROOM, TITLE]),
            (self.insert, [last, FIELD_TOP, BUTTON_WIDTH, BUTTON]),
            (self.note, [0, NOTE_TOP, ROOM, LINE]),
            (self.find_title, [0, SWAP_TOP, HALF, TITLE]),
            (self.with_title, [second, SWAP_TOP, HALF, TITLE]),
            (self.regex, [0, BOXES_TOP, HALF, ROW]),
            (self.whole, [second, BOXES_TOP, HALF, ROW]),
            (self.news, [0, NEWS_TOP, ROOM, LINE]),
            (self.go, [last, BUTTONS_TOP, BUTTON_WIDTH, BUTTON]),
            (
                self.cancel,
                [
                    last - BUTTON_WIDTH - SMALL,
                    BUTTONS_TOP,
                    BUTTON_WIDTH,
                    BUTTON,
                ],
            ),
        ] {
            put(window, self.place(left, top, wide, tall));
        }
        self.form.place_list(self.list, &self.list_area());
        let tall = self.form.letter_height();
        for (field, area) in self.fields() {
            let top = area.top + (area.bottom - area.top - tall) / 2;
            put(
                field,
                RECT {
                    left: area.left + self.form.scale(MARGIN),
                    top,
                    right: area.right - self.form.scale(MARGIN),
                    bottom: top + tall,
                },
            );
            flatten(field);
        }
    }

    fn key(&self, message: &MSG) -> bool {
        let is_field = [self.template, self.find, self.with].contains(&message.hwnd);
        let is_enter = message.message == WM_KEYDOWN && message.wParam as VIRTUAL_KEY == VK_RETURN;
        if is_field && is_enter {
            self.go();
        }
        is_field && is_enter
    }

    fn handle(&self, message: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        match message {
            WM_COMMAND => match (w & 0xFFFF, (w >> 16) as u32) {
                (TEMPLATE | FIND | WITH, EN_CHANGE) => {
                    // SAFETY: the window is ours. Asking again restarts the countdown.
                    unsafe { SetTimer(self.form.window, PAUSE, PAUSE_FOR, None) };
                }
                (TEMPLATE | FIND | WITH, EN_SETFOCUS | EN_KILLFOCUS) => {
                    for (_, area) in self.fields() {
                        // SAFETY: the window is ours and the rectangle lives through the call.
                        unsafe { InvalidateRect(self.form.window, &area, 0) };
                    }
                }
                (REGEX | WHOLE, BN_CLICKED) => _ = self.fill(),
                (LIST, LBN_SELCHANGE) => self.picked(),
                (INSERT, BN_CLICKED) => self.insert(),
                (GO, BN_CLICKED) => self.go(),
                (CANCEL, BN_CLICKED) => self.form.close(),
                _ => return None,
            },
            WM_TIMER if w == PAUSE => _ = self.fill(),
            WM_PAINT => self.paint(),
            WM_DRAWITEM => {
                // SAFETY: in this message `l` points to the description of what to draw, which here is always a row of the list.
                self.draw_line(unsafe { &*(l as *const DRAWITEMSTRUCT) });
                return Some(1);
            }
            WM_NOTIFY => {
                // SAFETY: every notification starts with an NMHDR, and its code says which the whole structure is.
                let draw = unsafe {
                    let header = &*(l as *const NMHDR);
                    let is_box = [self.regex, self.whole].contains(&header.hwndFrom);
                    if header.code != NM_CUSTOMDRAW || !is_box {
                        return None;
                    }
                    &*(l as *const NMCUSTOMDRAW)
                };
                return Some(self.form.draw_tick(draw, false));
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

    const FLAWS: [Flaw; 7] = [
        Flaw::Empty,
        Flaw::Letter('?'),
        Flaw::Letter('\t'),
        Flaw::Reserved,
        Flaw::TooLong,
        Flaw::Twice,
        Flaw::Taken,
    ];

    fn row(name: &str) -> Row {
        Row {
            name: name.into(),
            folder: b"C:\\fotos".to_vec(),
            modified: 1_700_000_000,
            ..Default::default()
        }
    }

    #[test]
    fn texts_fit_on_the_screen() {
        let ruler = Ruler::new();
        for t in BOTH {
            ruler.fits(t.rename_name, Letter::Strong, ROOM);
            ruler.fits(t.rename_swap, Letter::Strong, HALF);
            ruler.fits(t.rename_with, Letter::Strong, HALF);
            for label in [t.rename_regex, t.rename_whole] {
                ruler.fits(label, Letter::Normal, HALF - TIGHT - BOX - SMALL * 2);
            }
            for label in [t.rename_insert, t.rename_go, t.cancel] {
                ruler.fits(label, Letter::Normal, BUTTON_WIDTH - LARGE);
            }
            let rows = [row("nome de arquivo comum.jpg")];
            let names = Ok(vec!["x".to_owned()]);
            for line in [t.rename_note, t.rename_none, t.rename_one, t.rename_find] {
                ruler.fits(line, Letter::Normal, ROOM);
            }
            for flaw in FLAWS {
                let (line, is_trouble) = news(t, &rows, &names, &[Some(flaw)], None);
                assert!(is_trouble && !line.contains(['*', '#']), "{line}");
                ruler.fits(&line, Letter::Normal, ROOM);
            }
        }
    }

    #[test]
    fn menu_parts_are_understood_and_change_the_name() {
        for t in BOTH {
            let rows = [row("Praia do Forte.jpg")];
            for (at, (label, piece)) in t.rename_pieces.iter().enumerate() {
                assert!(!label.contains('&'), "{label}");
                let recipe = Recipe {
                    template: piece.to_string(),
                    ..Default::default()
                };
                let names = recipe.names(&rows).unwrap();
                assert_eq!(names[0] == "Praia do Forte.jpg", at == 0, "{piece}");
            }
        }
    }

    #[test]
    fn message_says_why_nothing_was_renamed() {
        for t in BOTH {
            let body = |is_taken, is_undone| {
                let name = "a".to_owned();
                let failure = Failure {
                    name,
                    is_taken,
                    is_undone,
                };
                trouble(t, &failure).1
            };
            assert_eq!(body(true, true), t.rename_taken_body);
            assert_eq!(body(false, true), t.rename_failed_body);
            // If any was left halfway, that is what the user needs to know first.
            assert_eq!(body(true, false), t.rename_broken_body);
            assert!(t.rename_taken_body.contains('*'));
        }
    }

    #[test]
    fn status_bar_counts_the_renamed() {
        for t in BOTH {
            assert_eq!(renamed(t, 1), t.renamed_one);
            assert!(renamed(t, 12).starts_with("12 "));
        }
    }

    #[test]
    fn bottom_line_counts_what_will_change_and_what_blocks_it() {
        for t in BOTH {
            let rows = [row("a"), row("b"), row("c")];
            let names = |names: [&str; 3]| Ok(names.map(str::to_owned).to_vec());
            let say =
                |names, flaws: [Option<Flaw>; 3], chosen| news(t, &rows, &names, &flaws, chosen).0;
            let none = [None; 3];
            assert_eq!(say(names(["a", "b", "c"]), none, None), t.rename_none);
            assert_eq!(say(names(["a", "x", "c"]), none, None), t.rename_one);
            // What is not text doesn't change, and can't be counted.
            let odd = [Row {
                name: b"b\xED\xA0\x80.txt".to_vec(),
                ..row("")
            }];
            let same = Recipe {
                template: "novo".to_owned(),
                ..Default::default()
            };
            let line = news(t, &odd, &same.names(&odd), &[None], None).0;
            assert_eq!(line, t.rename_none);
            assert!(say(names(["y", "x", "c"]), none, None).contains('2'));
            // The selected row reports its own problem, and the others the first one there is.
            let flaws = [None, Some(Flaw::Taken), Some(Flaw::Empty)];
            let first = say(names(["a", "x", ""]), flaws, Some(0));
            let second = say(names(["a", "x", ""]), flaws, Some(2));
            assert!(first.contains(t.flaw_taken) && second.contains(t.flaw_empty));
            let wrong = say(Err(Wrong::Piece("<nada>".into())), none, None);
            assert!(wrong.contains("<nada>"));
        }
    }
}
