//! The screen of the disks: which ones are in the search, taking one out entirely, putting it back and reading all of them again.
//!
//! The index belongs to all users of the computer, so the service is what changes it, and it only obeys an administrator. This window is not one: it asks Windows to open `snout-service` with that right, and that is when the confirmation appears.

use super::errand::{ARRIVED, Errands};
use super::form::{Form, Letter, Screen, TOP, list_tall};
use super::{App, repaint, send};
use crate::drives::{self, Drive, turn};
use snout::client;
use snout::design::*;
use snout::fold::to_utf16;
use snout::paint;
use snout::panel::explain;
use snout::pipe::wide;
use snout::protocol::{Alter, DiskInfo, PIPE};
use snout::setup;
use snout::text::text;
use std::cell::{Cell, RefCell};
use std::io;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{BeginPaint, EndPaint, PAINTSTRUCT};
use windows_sys::Win32::Storage::FileSystem::GetVolumeInformationW;
use windows_sys::Win32::UI::Controls::DRAWITEMSTRUCT;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::w;

/// Measures in pixels of a screen at 100%. Each part starts where the one above ends.
const WIDTH: i32 = ORGANIZE_WIDE;
const ROOM: i32 = WIDTH - EDGE * 2;
const LIST_WIDTH: i32 = ROOM - BUTTON_WIDTH - SMALL;
const LIST_TOP: i32 = TOP + LINE * 2 + SMALL;
const LIST_TALL: i32 = list_tall(6);
const NEWS_TOP: i32 = LIST_TOP + LIST_TALL + TIGHT;
const CLOSE_TOP: i32 = NEWS_TOP + LINE + LARGE;
const HEIGHT: i32 = CLOSE_TOP + BUTTON + EDGE;
const _: () = assert!(BUTTON * 2 + SMALL <= LIST_TALL);

/// Number of each control in the Windows notices.
const LIST: usize = 1;
const TURN: usize = 2;
const AGAIN: usize = 3;
const CLOSE: usize = 4;
/// How often to ask how the disks are.
const LOOK: u32 = 1000;

enum Answer {
    Drives(io::Result<Vec<Drive>>),
    /// What the administrator was told to do is done.
    Altered(io::Result<()>),
}

struct Drives<'a> {
    app: &'a App,
    form: Form,
    notes: [HWND; 2],
    list: HWND,
    /// Takes the selected disk out of the search or puts it back.
    turn: HWND,
    again: HWND,
    news: HWND,
    close: HWND,
    all: RefCell<Vec<Drive>>,
    errands: Errands<Answer>,
    /// What was asked of the administrator and has not finished yet.
    asked: Cell<Option<Alter>>,
    /// What to say in place of the empty list.
    empty: Cell<&'static str>,
}

impl App {
    /// Opens the screen on top of this window and only returns when it closes.
    pub fn drives(&self, owner: HWND) {
        super::warn_if(Drives::show(self, owner).is_err());
    }
}

fn find() -> io::Result<Vec<Drive>> {
    let about = |info: DiskInfo| {
        // A locked disk may say nothing, and stays on the list with just the letter.
        let (label, system) = about(info.letter).unwrap_or_default();
        let title = format!("{}: {label}", info.letter);
        Drive {
            info,
            title: title.trim_end().to_owned(),
            system,
        }
    };
    let disks = client::disks(PIPE)?;
    Ok(disks.into_iter().map(about).collect())
}

/// The name the user gave the disk and its file system.
fn about(letter: char) -> Option<(String, String)> {
    let root = wide(&format!("{letter}:\\"));
    let (mut label, mut system) = ([0u16; 64], [0u16; 16]);
    let none = std::ptr::null_mut::<u32>();
    // SAFETY: the path ends in zero, and each size given is that of the buffer. The rest does not matter and goes in null.
    let ok = unsafe {
        GetVolumeInformationW(
            root.as_ptr(),
            label.as_mut_ptr(),
            label.len() as u32,
            none,
            none,
            none,
            system.as_mut_ptr(),
            system.len() as u32,
        )
    };
    let read = |units: &[u16]| {
        let end = units.iter().position(|unit| *unit == 0);
        String::from_utf16_lossy(&units[..end.unwrap_or(units.len())])
    };
    (ok != 0).then(|| (read(&label), read(&system)))
}

/// What `snout-service` receives on the command line.
fn arguments(alter: Alter) -> String {
    match alter {
        Alter::LeaveOut(serial) => format!("leave-out {serial:08X}"),
        Alter::TakeIn(serial) => format!("take-in {serial:08X}"),
        Alter::Again => "rebuild".to_owned(),
    }
}

impl<'a> Drives<'a> {
    fn show(app: &'a App, owner: HWND) -> io::Result<()> {
        let t = text();
        let form = Form::new::<Drives>(w!("snout_drives"), t.drives_title, owner, [WIDTH, HEIGHT])?;
        // The order of creation is that of Tab, and the screen reader gives the list the name of the label that comes before it.
        let drives = Drives {
            app,
            notes: t.drives_notes.map(|note| form.line(note)),
            list: form.list(LIST),
            turn: form.button(t.take, TURN),
            again: form.button(t.drives_again, AGAIN),
            news: form.line(""),
            close: form.main_button(t.close, CLOSE),
            all: RefCell::default(),
            errands: Errands::new(form.window),
            asked: Cell::new(None),
            empty: Cell::new(t.busy),
            form,
        };
        Form::prepare(&drives);
        drives.fill(Vec::new());
        drives.errands.start(|| Answer::Drives(find()));
        // SAFETY: the window is ours, and the timer goes away with it.
        unsafe { SetTimer(drives.form.window, LIST, LOOK, None) };
        Form::run(&drives, drives.close);
        Ok(())
    }

    fn chosen(&self) -> Option<usize> {
        let at = usize::try_from(send(self.list, LB_GETCURSEL, 0, 0)).ok();
        at.filter(|at| *at < self.all.borrow().len())
    }

    fn fill(&self, all: Vec<Drive>) {
        if !all.is_empty() && *self.all.borrow() == all {
            return self.picked();
        }
        let is_first = self.all.borrow().is_empty();
        let old = self.chosen().map(|at| self.all.borrow()[at].info.serial);
        let at = all.iter().position(|drive| Some(drive.info.serial) == old);
        send(self.list, WM_SETREDRAW, 0, 0);
        send(self.list, LB_RESETCONTENT, 0, 0);
        for drive in &all {
            let line = wide(&drives::spoken(text(), drive));
            send(self.list, LB_ADDSTRING, 0, line.as_ptr() as isize);
        }
        send(self.list, LB_SETCURSEL, at.unwrap_or(0), 0);
        send(self.list, WM_SETREDRAW, 1, 0);
        let is_empty = all.is_empty();
        self.all.replace(all);
        // SAFETY: the list and the button are ours.
        unsafe {
            ShowWindow(self.list, if is_empty { SW_HIDE } else { SW_SHOWNA });
            // The list starts empty, and the keyboard can only go to it now.
            if is_first && !is_empty && GetFocus() == self.close {
                SetFocus(self.list);
            }
        }
        self.picked();
        repaint(self.form.window);
        repaint(self.list);
    }

    /// Sets the buttons according to the selected disk and to whatever is in progress.
    fn picked(&self) {
        let (t, all) = (text(), self.all.borrow());
        let chosen = self.chosen();
        let next = chosen.and_then(|at| turn(&all, at));
        let is_out = chosen.is_some_and(|at| all[at].is_out());
        let label = to_utf16(if is_out { t.drives_put } else { t.take }.as_bytes());
        if paint::label(self.turn) != label {
            let label = wide(&String::from_utf16_lossy(&label));
            // SAFETY: the button is ours and the text ends in zero.
            unsafe { SetWindowTextW(self.turn, label.as_ptr()) };
        }
        let is_free = self.asked.get().is_none();
        let instead = if all.is_empty() {
            self.close
        } else {
            self.list
        };
        self.form
            .enable(self.turn, is_free && next.is_some(), instead);
        self.form
            .enable(self.again, is_free && !all.is_empty(), instead);
    }

    fn turn(&self) {
        let next = self.chosen().and_then(|at| turn(&self.all.borrow(), at));
        if let Some(alter) = next {
            self.alter(alter);
        }
    }

    fn alter(&self, alter: Alter) {
        if self.asked.replace(Some(alter)).is_some() {
            return;
        }
        self.picked();
        self.form.tell(self.news, text().drives_asking, false);
        self.errands.start(move || {
            let service = setup::service_beside();
            let done = service.and_then(|service| setup::elevate(&service, &arguments(alter)));
            Answer::Altered(done)
        });
    }

    fn look(&self) {
        // With the Windows confirmation open, a new request would take the place of its answer.
        if self.asked.get().is_none() {
            self.errands.start(|| Answer::Drives(find()));
        }
    }

    fn arrived(&self) {
        let t = text();
        match self.errands.collect() {
            None => {}
            Some(Answer::Drives(Ok(all))) => self.fill(all),
            Some(Answer::Drives(Err(_))) => {
                self.empty.set(t.offline);
                self.fill(Vec::new());
            }
            Some(Answer::Altered(result)) => {
                let alter = self.asked.take();
                match result {
                    Ok(()) => {
                        let line = alter.map_or("", |alter| drives::done(t, alter));
                        self.form.tell(self.news, line, false);
                        // The list behind still has, or does not yet have, what changed.
                        self.app.search();
                    }
                    Err(error) if setup::was_refused(&error) => {
                        self.form.tell(self.news, "", false);
                    }
                    Err(error) => self.form.tell(self.news, &explain(&error), true),
                }
                self.picked();
                self.look();
            }
        }
    }

    fn list_area(&self) -> RECT {
        let s = |n| self.form.scale(n);
        RECT {
            left: s(EDGE),
            top: s(LIST_TOP),
            right: s(EDGE + LIST_WIDTH),
            bottom: s(LIST_TOP + LIST_TALL),
        }
    }

    fn paint(&self) {
        let words = to_utf16(self.empty.get().as_bytes());
        let empty = self.all.borrow().is_empty().then_some(&words[..]);
        let mut job = PAINTSTRUCT::default();
        // SAFETY: the device context is valid between the two calls.
        unsafe {
            let dc = BeginPaint(self.form.window, &mut job);
            paint::fill(dc, &job.rcPaint, self.form.palette.get().back);
            self.form.draw_list_frame(dc, &self.list_area(), empty);
            EndPaint(self.form.window, &job);
        }
    }

    /// The disk, the file system and how it is doing.
    fn draw_drive(&self, item: &DRAWITEMSTRUCT) {
        let all = self.all.borrow();
        let Some(drive) = all.get(item.itemID as usize) else {
            return;
        };
        let (p, s) = (self.form.palette.get(), |n| self.form.scale(n));
        let (area, is_chosen) = self.form.draw_row(item);
        let (front, muted) = if is_chosen {
            (p.on_chosen, p.muted_on_chosen)
        } else {
            (p.text, p.muted)
        };
        let write = |left: i32, right: i32, line: &str, color| {
            let area = RECT {
                left,
                right,
                ..area
            };
            let units = to_utf16(line.as_bytes());
            self.form
                .write(item.hDC, &area, &units, Letter::Normal, color);
        };
        let gap = s(SMALL);
        let standing_left = area.right - s(STANDING_WIDE);
        let system_left = standing_left - s(SYSTEM_WIDE);
        // A disk out of the search is dimmed, like what is in it.
        let color = if drive.is_out() { muted } else { front };
        write(area.left, system_left - gap, &drive.title, color);
        write(system_left, standing_left - gap, &drive.system, muted);
        let standing = drives::standing(text(), drive);
        write(standing_left, area.right, standing, muted);
    }
}

impl Screen for Drives<'_> {
    fn form(&self) -> &Form {
        &self.form
    }

    fn arrange(&self) {
        let s = |n| self.form.scale(n);
        let place = |window, left, top, wide, tall| {
            // SAFETY: the control is ours.
            unsafe { MoveWindow(window, left, top, wide, tall, 0) };
        };
        for (at, note) in self.notes.into_iter().enumerate() {
            place(note, s(EDGE), s(TOP + LINE * at as i32), s(ROOM), s(LINE));
        }
        place(self.news, s(EDGE), s(NEWS_TOP), s(ROOM), s(LINE));
        self.form.place_list(self.list, &self.list_area());
        let side = s(WIDTH - EDGE - BUTTON_WIDTH);
        let button = |window, top| place(window, side, s(top), s(BUTTON_WIDTH), s(BUTTON));
        button(self.turn, LIST_TOP);
        button(self.again, LIST_TOP + BUTTON + SMALL);
        button(self.close, CLOSE_TOP);
    }

    fn key(&self, message: &MSG) -> bool {
        let is_down = message.message == WM_KEYDOWN;
        let is_take = is_down && message.wParam as VIRTUAL_KEY == VK_DELETE;
        // SAFETY: the call only queries.
        let can = unsafe { IsWindowEnabled(self.turn) } != 0;
        let all = self.all.borrow();
        let next = self.chosen().and_then(|at| turn(&all, at));
        drop(all);
        match next {
            Some(alter @ Alter::LeaveOut(_)) if is_take && can && message.hwnd == self.list => {
                self.alter(alter);
                true
            }
            _ => false,
        }
    }

    fn handle(&self, message: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        match message {
            WM_COMMAND => match (w & 0xFFFF, (w >> 16) as u32) {
                (LIST, LBN_SELCHANGE) => self.picked(),
                (TURN, BN_CLICKED) => self.turn(),
                (AGAIN, BN_CLICKED) => self.alter(Alter::Again),
                (CLOSE, BN_CLICKED) => self.form.close(),
                _ => return None,
            },
            WM_TIMER => self.look(),
            ARRIVED => self.arrived(),
            WM_PAINT => self.paint(),
            WM_DRAWITEM => {
                // SAFETY: in this message `l` points to the description of what to draw, which here is always a row of the list.
                self.draw_drive(unsafe { &*(l as *const DRAWITEMSTRUCT) });
                return Some(1);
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
            let lines = [
                t.drives_asking,
                t.drives_left,
                t.drives_back,
                t.drives_reading,
            ];
            for line in t.drives_notes.into_iter().chain(lines) {
                ruler.fits(line, Letter::Normal, ROOM);
            }
            for line in [t.offline, t.busy] {
                ruler.fits(line, Letter::Normal, LIST_WIDTH - MARGIN * 2);
            }
            for label in [t.take, t.drives_put, t.drives_again, t.close] {
                ruler.fits(label, Letter::Normal, BUTTON_WIDTH - LARGE);
            }
            for standing in t.drives_standing {
                ruler.fits(standing, Letter::Normal, STANDING_WIDE);
            }
        }
        for system in ["NTFS", "exFAT", "FAT32", "ReFS"] {
            ruler.fits(system, Letter::Normal, SYSTEM_WIDE - SMALL);
        }
    }

    #[test]
    fn system_disk_says_what_it_is() {
        let system = std::env::var("SystemDrive").unwrap();
        assert_eq!(about(system.chars().next().unwrap()).unwrap().1, "NTFS");
        assert_eq!(about('?'), None);
    }
}
