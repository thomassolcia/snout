//! The screen that changes the dates of one item or of several.

use super::field::flatten;
use super::form::{Form, Screen, TOP};
use super::{App, send};
use crate::actions;
use crate::dates::{self, Dates};
use crate::format::Local;
use snout::build::EPOCH;
use snout::calendar::{read_clock, ticks_of};
use snout::design::*;
use snout::paint;
use snout::panel::explain;
use snout::protocol::Row;
use snout::text::{Text, text};
use std::cell::Cell;
use std::io;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows_sys::Win32::UI::Controls::EM_SETLIMITTEXT;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::w;

/// Measures in pixels of a screen at 100%. Each part starts where the one above ends.
const WIDTH: i32 = DATES_WIDE;
const ROOM: i32 = WIDTH - EDGE * 2;
const FIELDS_TOP: i32 = TOP + LINE + SMALL;
/// A field with its title and the space up to the next one.
const STEP: i32 = TITLE + TIGHT + BUTTON + SMALL;
const NOTE_TOP: i32 = FIELDS_TOP + STEP * 3;
const UNDO_TOP: i32 = NOTE_TOP + LINE;
const NEWS_TOP: i32 = UNDO_TOP + LINE + TIGHT;
const BUTTONS_TOP: i32 = NEWS_TOP + LINE + SMALL;
const HEIGHT: i32 = BUTTONS_TOP + BUTTON + EDGE;
const _: () = assert!(HEIGHT * 3 / 2 <= 1080 - 120);

/// Number of each control in the Windows notices. The fields are 0, 1 and 2 counting from the first.
const FIRST: usize = 1;
const LAST: usize = FIRST + 2;
const GO: usize = 4;
const CANCEL: usize = 5;
const LONGEST: usize = 40;
/// 15/06/2024 14:30 in Greenwich, to show how the date is written.
const EXAMPLE: u32 = 1_718_461_800;

struct Dater {
    form: Form,
    who: HWND,
    titles: [HWND; 3],
    fields: [HWND; 3],
    /// What each field said on opening. One that stays the same does not change, nor lose the fraction of a second the text does not show.
    before: [String; 3],
    note: HWND,
    undo: HWND,
    news: HWND,
    go: HWND,
    cancel: HWND,
    /// The new dates, when the user confirms.
    answer: Cell<Option<Dates>>,
}

impl App {
    pub fn change_dates(&self, rows: &[Row]) {
        match Dater::show(self, rows) {
            Ok(Some(dates)) => actions::change_dates(rows, dates, self.window),
            Ok(None) => {}
            Err(_) => super::warn_if(true),
        }
        snout::memory::give_back();
    }

    /// How it ended: on how many they changed, or why one stayed as it was.
    pub fn dated(&self, count: usize) {
        let t = text();
        match actions::missed_dates(self.window) {
            Some(missed) => self.tell(t.dates_failed, &failure(t, &missed)),
            None => self.say(done(t, count)),
        }
    }
}

fn done(t: &Text, count: usize) -> String {
    if count == 1 {
        return t.dated.to_owned();
    }
    let count = Local::current().count(count as u64);
    t.dated_many.replace('*', &count)
}

fn failure(t: &Text, missed: &dates::Missed) -> String {
    let line = if missed.count == 1 {
        t.dates_failed_one.to_owned()
    } else {
        let more = Local::current().count(missed.count as u64 - 1);
        t.dates_failed_many.replace('%', &more)
    };
    // The name goes last: it may have the same marks.
    line.replace('#', &explain(&missed.error))
        .replacen('*', &missed.name, 1)
}

/// The dates that change, or the first field that could not be understood.
fn wanted(local: &Local, now: &[String; 3], before: &[String; 3]) -> Result<Dates, usize> {
    let mut out = [None; 3];
    for (at, (now, before)) in now.iter().zip(before).enumerate() {
        let now = now.trim();
        if now.is_empty() || now == before {
            continue;
        }
        let ticks = read_clock(now, local.habits).and_then(ticks_of);
        out[at] = Some(ticks.ok_or(at)?);
    }
    Ok(out)
}

fn shown(local: &Local, ticks: u64) -> String {
    let seconds = (ticks / 10_000_000).checked_sub(EPOCH);
    let seconds = seconds.and_then(|s| u32::try_from(s).ok());
    seconds.map_or_else(String::new, |seconds| local.exact(seconds))
}

impl Dater {
    /// The new dates, if the user confirmed.
    fn show(app: &App, rows: &[Row]) -> io::Result<Option<Dates>> {
        let (t, local) = (text(), Local::current());
        let (who, before) = match rows {
            [row] => {
                let before = dates::read(row).map(|all| all.map(|at| shown(local, at)));
                let name = String::from_utf8_lossy(&row.name).into_owned();
                (name, before.unwrap_or_default())
            }
            rows => {
                let count = local.count(rows.len() as u64);
                (t.dates_many.replace('*', &count), Default::default())
            }
        };
        let size = [WIDTH, HEIGHT];
        let form = Form::new::<Dater>(w!("snout_dates"), t.dates_title, app.window, size)?;
        let who = form.line(&who);
        let edit = ES_AUTOHSCROLL as u32 | WS_TABSTOP;
        // The order of creation is that of Tab, and the screen reader gives each field the name of the label that comes before it.
        let pairs = [0, 1, 2].map(|at| {
            let title = form.title(t.dates_names[at]);
            (title, form.child(w!("EDIT"), &before[at], edit, FIRST + at))
        });
        let dater = Dater {
            who,
            titles: pairs.map(|pair| pair.0),
            fields: pairs.map(|pair| pair.1),
            before,
            note: form.line(t.dates_note),
            undo: form.line(t.dates_undo),
            news: form.line(""),
            go: form.main_button(t.dates_go, GO),
            cancel: form.button(t.cancel, CANCEL),
            answer: Cell::new(None),
            form,
        };
        for field in dater.fields {
            send(field, EM_SETLIMITTEXT, LONGEST, 0);
            app.give_menu(field);
        }
        Form::prepare(&dater);
        dater.check();
        Form::run(&dater, dater.fields[0]);
        Ok(dater.answer.take())
    }

    fn read(&self) -> Result<Dates, usize> {
        let now = self
            .fields
            .map(|f| String::from_utf16_lossy(&paint::label(f)));
        wanted(Local::current(), &now, &self.before)
    }

    /// Sets the message and the button right. Returns the dates, if there is anything to change.
    fn check(&self) -> Option<Dates> {
        let dates = self.read();
        let line = match dates {
            Err(_) => text()
                .dates_wrong
                .replace('*', &Local::current().date(EXAMPLE)),
            Ok(_) => String::new(),
        };
        self.form.tell(self.news, &line, dates.is_err());
        let dates = dates.ok().filter(|dates| dates.iter().any(Option::is_some));
        self.form.enable(self.go, dates.is_some(), self.fields[0]);
        dates
    }

    fn go(&self) {
        if let Some(dates) = self.check() {
            self.answer.set(Some(dates));
            self.form.close();
        }
    }

    /// A place on screen, counting from the inner edge.
    fn place(&self, left: i32, top: i32, wide: i32, tall: i32) -> RECT {
        let s = |n| self.form.scale(n);
        RECT {
            left: s(EDGE + left),
            top: s(top),
            right: s(EDGE + left + wide),
            bottom: s(top + tall),
        }
    }

    fn field_area(&self, at: usize) -> RECT {
        let top = FIELDS_TOP + STEP * at as i32 + TITLE + TIGHT;
        self.place(0, top, ROOM, BUTTON)
    }

    fn paint(&self) {
        let p = self.form.palette.get();
        let mut job = PAINTSTRUCT::default();
        // SAFETY: the device context is valid between the two calls.
        unsafe {
            let dc = BeginPaint(self.form.window, &mut job);
            paint::fill(dc, &job.rcPaint, p.back);
            let focus = GetFocus();
            for (at, field) in self.fields.into_iter().enumerate() {
                let area = self.field_area(at);
                self.form.brush().field(dc, &area, focus == field, false);
            }
            EndPaint(self.form.window, &job);
        }
    }
}

impl Screen for Dater {
    fn form(&self) -> &Form {
        &self.form
    }

    fn arrange(&self) {
        let put = |window, area: RECT| {
            let (wide, tall) = (area.right - area.left, area.bottom - area.top);
            // SAFETY: the control is ours.
            unsafe { MoveWindow(window, area.left, area.top, wide, tall, 0) };
        };
        let last = ROOM - BUTTON_WIDTH;
        for (window, [left, top, wide, tall]) in [
            (self.who, [0, TOP, ROOM, LINE]),
            (self.note, [0, NOTE_TOP, ROOM, LINE]),
            (self.undo, [0, UNDO_TOP, ROOM, LINE]),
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
        let tall = self.form.letter_height();
        for (at, (title, field)) in self.titles.into_iter().zip(self.fields).enumerate() {
            put(
                title,
                self.place(0, FIELDS_TOP + STEP * at as i32, ROOM, TITLE),
            );
            let area = self.field_area(at);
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
        let is_field = self.fields.contains(&message.hwnd);
        let is_enter = message.message == WM_KEYDOWN && message.wParam as VIRTUAL_KEY == VK_RETURN;
        if is_field && is_enter {
            self.go();
        }
        is_field && is_enter
    }

    fn handle(&self, message: u32, w: WPARAM, _: LPARAM) -> Option<LRESULT> {
        match message {
            WM_COMMAND => match (w & 0xFFFF, (w >> 16) as u32) {
                (FIRST..=LAST, EN_CHANGE) => _ = self.check(),
                (at @ FIRST..=LAST, EN_SETFOCUS | EN_KILLFOCUS) => {
                    let area = self.field_area(at - FIRST);
                    // SAFETY: the window is ours and the rectangle lives during the call.
                    unsafe { InvalidateRect(self.form.window, &area, 0) };
                }
                (GO, BN_CLICKED) => self.go(),
                (CANCEL, BN_CLICKED) => self.form.close(),
                _ => return None,
            },
            WM_PAINT => self.paint(),
            _ => return None,
        }
        Some(0)
    }
}

#[cfg(test)]
mod tests {
    use super::super::form::{Letter, Ruler};
    use super::*;
    use snout::text::BOTH;

    #[test]
    fn texts_fit_on_the_screen() {
        let ruler = Ruler::new();
        for t in BOTH {
            for title in t.dates_names {
                ruler.fits(title, Letter::Strong, ROOM);
            }
            let wrong = t.dates_wrong.replace('*', "30/12/2024 12:30 PM");
            for line in [t.dates_note, t.dates_undo, &wrong] {
                ruler.fits(line, Letter::Normal, ROOM);
            }
            for label in [t.dates_go, t.cancel] {
                ruler.fits(label, Letter::Normal, BUTTON_WIDTH - LARGE);
            }
        }
    }

    #[test]
    fn only_the_changed_field_becomes_a_date() {
        let local = Local::current();
        let texts = |all: [&str; 3]| all.map(str::to_owned);
        let ticks = (EXAMPLE as u64 + EPOCH) * 10_000_000;
        let example = shown(local, ticks + 1234);
        let before = [&*example, &*example, ""];
        let read = |now| wanted(local, &texts(now), &texts(before));
        assert_eq!(read(before), Ok([None; 3]));
        assert_eq!(read(["", " ", ""]), Ok([None; 3]));
        assert_eq!(
            read(["", &example, &example]),
            Ok([None, None, Some(ticks)])
        );
        assert_eq!(read(["2024-06-15 10:00", "ontem", "x"]), Err(1));
        // Without any date the disk answers zero, which does not fit in the 1970 count.
        assert_eq!(shown(local, 0), "");
    }

    #[test]
    fn message_says_how_many_stayed_as_they_were() {
        let missed = |count| dates::Missed {
            name: "a % # *.txt".into(),
            count,
            error: io::Error::from(io::ErrorKind::NotFound),
        };
        for t in BOTH {
            for count in [1, 3] {
                let line = failure(t, &missed(count));
                assert!(line.contains("“a % # *.txt”"), "{line}");
                assert_eq!(line.contains(" 2 "), count == 3, "{line}");
            }
            assert!(done(t, 1).contains('1') && done(t, 5).contains('5'));
        }
    }
}
