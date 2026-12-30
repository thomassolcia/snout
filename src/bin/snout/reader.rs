//! Who reads the file the preview pane shows, the same on Windows and Linux. What changes is how each system opens an image or a text.
//!
//! Everything is read on a single thread, which forgets the previous request when another one arrives. Someone going down the list with the arrow key passes through dozens of files, and only the last one matters.

use snout::fold::folded;
use snout::kind::{Kind, extension};
use snout::protocol::Row;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// How much of a text file shows up. It is about a thousand lines, and with much more than that the pane gets slow.
pub const START: usize = 64 * 1024;
/// How long to wait before a slow kind, for someone who is only passing through it.
const PASSING: Duration = Duration::from_millis(150);

/// The file, the size it will show at and the page, if it has pages.
#[derive(Clone, Debug, PartialEq)]
pub struct Wish {
    pub row: Row,
    pub room: (i32, i32),
    /// The side of the icon for a file with no image.
    pub icon: i32,
    pub page: u32,
}

/// Why the inside of the file is not shown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Why {
    /// There is nothing to show for a folder.
    Folder,
    /// It is only in the cloud, and showing it would mean downloading it.
    #[cfg(windows)]
    Away,
    Empty,
    Unknown,
}

/// The kind of the item, to decide how to look inside it.
pub fn kind(row: &Row) -> Kind {
    Kind::of(row.is_dir, &folded(extension(&row.name)))
}

fn is_pdf(row: &Row) -> bool {
    extension(&row.name).eq_ignore_ascii_case(b"pdf")
}

/// Whether it is worth waiting a bit before opening this one.
fn is_slow(row: &Row) -> bool {
    is_pdf(row) || kind(row) == Kind::Video
}

/// Whether one of these bytes shows up in no text file. ESC is left out of the count because of the colors in the logs of some programs.
pub fn is_odd(byte: u8) -> bool {
    matches!(byte, 0..=8 | 14..=26 | 28..=31)
}

/// The width the pane can have in a window `room` wide, without squeezing the list.
pub fn fit(wanted: i32, room: i32, least: i32, list: i32) -> i32 {
    wanted.min(room - list).max(least)
}

/// What the window and the thread share.
struct Desk<F> {
    wanted: Option<Wish>,
    done: Option<(Wish, F)>,
    is_closed: bool,
}

type Shared<F> = (Mutex<Desk<F>>, Condvar);

pub struct Reader<F>(Arc<Shared<F>>);

impl<F: Send + 'static> Reader<F> {
    /// `load` reads a file, and can take a while. `around` receives the whole work of the thread, for whoever needs to set something up before and undo it afterwards. `notify` is called from there when there is something to fetch with [`Reader::take`].
    pub fn start(
        load: impl Fn(&Wish) -> F + Send + 'static,
        around: impl FnOnce(&mut dyn FnMut()) + Send + 'static,
        notify: impl Fn() + Send + 'static,
    ) -> Self {
        let desk = Desk {
            wanted: None,
            done: None,
            is_closed: false,
        };
        let shared = Arc::new((Mutex::new(desk), Condvar::new()));
        let theirs = shared.clone();
        std::thread::spawn(move || around(&mut || work(&theirs, &load, &notify)));
        Self(shared)
    }

    /// Replaces the request. What has not started yet is forgotten.
    pub fn ask(&self, wish: Option<Wish>) {
        let (desk, changed) = &*self.0;
        let mut desk = desk.lock().unwrap();
        desk.wanted = wish;
        desk.done = None;
        changed.notify_all();
    }

    pub fn take(&self) -> Option<(Wish, F)> {
        self.0.0.lock().unwrap().done.take()
    }
}

impl<F> Drop for Reader<F> {
    fn drop(&mut self) {
        self.0.0.lock().unwrap().is_closed = true;
        self.0.1.notify_all();
    }
}

fn work<F>(shared: &Shared<F>, load: &impl Fn(&Wish) -> F, notify: &impl Fn()) {
    let (desk, changed) = shared;
    let mut now = desk.lock().unwrap();
    while !now.is_closed {
        let Some(wish) = now.wanted.take() else {
            now = changed.wait(now).unwrap();
            continue;
        };
        if is_slow(&wish.row) {
            let is_same = |now: &mut Desk<F>| now.wanted.is_none() && !now.is_closed;
            now = changed.wait_timeout_while(now, PASSING, is_same).unwrap().0;
            if now.wanted.is_some() || now.is_closed {
                continue;
            }
        }
        drop(now);
        let found = load(&wish);
        now = desk.lock().unwrap();
        // Whoever asked for another one in the meantime no longer wants this one.
        if now.wanted.is_none() && !now.is_closed {
            now.done = Some((wish, found));
            notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use snout::design::{FIRST_SIZE, LEAST_SIZE, LIST_LEAST, PANE, PANE_LEAST};
    use std::sync::mpsc::{Receiver, channel};

    fn wish(name: &str) -> Wish {
        Wish {
            row: Row {
                name: name.into(),
                size: 1,
                ..Default::default()
            },
            room: (120, 90),
            icon: 48,
            page: 0,
        }
    }

    /// A thread with a fake reader, which only moves on when the test lets it.
    fn slow() -> (Reader<()>, Receiver<Vec<u8>>, impl Fn(), Receiver<()>) {
        let ((began, hear), (go, may)) = (channel(), channel());
        let (told, notice) = channel();
        let load = move |wish: &Wish| {
            began.send(wish.row.name.clone()).unwrap();
            may.recv().unwrap();
        };
        let reader = Reader::start(load, |work| work(), move || _ = told.send(()));
        (reader, hear, move || go.send(()).unwrap(), notice)
    }

    #[test]
    fn only_the_last_request_is_delivered() {
        const LONG: Duration = Duration::from_secs(10);
        let (reader, began, go, notice) = slow();
        let ask = |name: &str| reader.ask(Some(wish(name)));
        ask("um");
        assert_eq!(began.recv_timeout(LONG).unwrap(), b"um");
        ask("dois");
        ask("três");
        go();
        // The second one is not even opened.
        assert_eq!(began.recv_timeout(LONG).unwrap(), "três".as_bytes());
        assert!(reader.take().is_none(), "the first one no longer mattered");
        go();
        notice.recv_timeout(LONG).unwrap();
        assert_eq!(reader.take().unwrap().0.row.name, "três".as_bytes());
        assert!(reader.take().is_none());
        // Giving up also applies to what is ready.
        ask("quatro");
        began.recv_timeout(LONG).unwrap();
        go();
        notice.recv_timeout(LONG).unwrap();
        reader.ask(None);
        assert!(reader.take().is_none());
    }

    #[test]
    fn passing_through_a_pdf_does_not_open_it() {
        let (reader, began, go, _notice) = slow();
        for at in 0..5 {
            reader.ask(Some(wish(&format!("{at}.pdf"))));
        }
        reader.ask(Some(wish("fim.pdf")));
        let first = began.recv_timeout(Duration::from_secs(10)).unwrap();
        go();
        assert_eq!(first, b"fim.pdf");
        assert!(began.recv_timeout(PASSING * 2).is_err());
    }

    #[test]
    fn pane_does_not_squeeze_the_list_or_vanish() {
        assert_eq!(fit(320, 1100, 200, 320), 320);
        assert_eq!(fit(900, 1100, 200, 320), 780);
        assert_eq!(fit(50, 1100, 200, 320), 200);
        // In the smallest window the two still fit.
        let room = LEAST_SIZE.0;
        let pane = fit(900, room, PANE_LEAST, LIST_LEAST);
        assert!(pane >= PANE_LEAST && room - pane >= LIST_LEAST);
        const { assert!(PANE >= PANE_LEAST && FIRST_SIZE.0 - PANE >= LIST_LEAST) };
    }
}
