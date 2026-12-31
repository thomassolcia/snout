//! The warning that something in a window's list has just changed.
//!
//! The window asks once a second what changed, and that is enough for the list to end up right. This only makes it ask sooner: whoever hears the disk says the names that changed, and the window whose search has one of them is told on a second connection. A warning that gets lost costs a second, never a wrong list, so when in doubt nobody is warned.

use crate::journal::Change;
use crate::search::Query;
use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// How many warnings in a row a window gets, and how long each one takes to be earned back. Creating, saving or deleting a file takes one or two of them. A program that keeps writing to a file of the list would make the search start over all the time, and past this it is limited to that pace.
const BURST: f32 = 5.0;
const PACE: Duration = Duration::from_millis(250);

/// Whoever waits for what changes on one disk.
pub trait Hear: Send {
    /// Comes back when something changes.
    fn hear(&mut self) -> io::Result<Vec<Change>>;
}

/// One for each conversation with a window.
#[derive(Default)]
pub struct Bell {
    cord: Mutex<Cord>,
    pulled: Condvar,
}

struct Cord {
    owner: Option<u64>,
    /// The list the window has now. It is by its number that whoever comes to listen says which window it is from.
    list: u64,
    query: Option<Query>,
    /// The search costs too much to be done again before this.
    rest: Instant,
    /// The window asked something after the last warning. Until then another one would say nothing new.
    is_armed: bool,
    is_heard: bool,
    due: Option<Instant>,
    is_over: bool,
    left: f32,
    counted: Instant,
}

impl Default for Cord {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            owner: None,
            list: 0,
            query: None,
            rest: now,
            is_armed: false,
            is_heard: false,
            due: None,
            is_over: false,
            left: BURST,
            counted: now,
        }
    }
}

impl Bell {
    pub fn belongs_to(&self, owner: Option<u64>) {
        self.cord.lock().unwrap().owner = owner;
    }

    /// The window is asking, and what happens from now on may not be in the answer.
    pub fn arm(&self) {
        self.cord.lock().unwrap().is_armed = true;
    }

    /// What the window is going to have on screen. Without a `query`, the search is still the one from before.
    pub fn show(&self, list: u64, query: Option<Query>, rest: Instant) {
        let mut cord = self.cord.lock().unwrap();
        (cord.list, cord.rest) = (list, rest);
        if query.is_some() {
            cord.query = query;
        }
    }

    fn ring(&self, changes: &[Change]) {
        let mut cord = self.cord.lock().unwrap();
        if !cord.is_armed || !cord.is_heard {
            return;
        }
        let could_be =
            |query: &Query| query.could_have(changes.iter().map(|change| &change.name[..]));
        if !cord.query.as_ref().is_some_and(could_be) {
            return;
        }
        let now = Instant::now();
        let earned = (now - cord.counted).as_secs_f32() / PACE.as_secs_f32();
        (cord.left, cord.counted) = ((cord.left + earned).min(BURST), now);
        if cord.left < 1.0 {
            return;
        }
        cord.left -= 1.0;
        cord.is_armed = false;
        cord.due = Some(cord.rest.max(now));
        self.pulled.notify_all();
    }

    /// Waits for the next warning. `false` when the window is gone.
    pub fn wait(&self) -> bool {
        let mut cord = self.cord.lock().unwrap();
        loop {
            if cord.is_over {
                return false;
            }
            let left = cord
                .due
                .map(|due| due.saturating_duration_since(Instant::now()));
            cord = match left {
                Some(Duration::ZERO) => {
                    cord.due = None;
                    return true;
                }
                Some(left) => self.pulled.wait_timeout(cord, left).unwrap().0,
                None => self.pulled.wait(cord).unwrap(),
            };
        }
    }
}

/// The bells of all the windows.
#[derive(Default)]
pub struct Bells {
    all: Mutex<Vec<Arc<Bell>>>,
    heard: AtomicUsize,
}

impl Bells {
    pub fn add(&self) -> Arc<Bell> {
        let bell = Arc::<Bell>::default();
        self.all.lock().unwrap().push(bell.clone());
        bell
    }

    pub fn remove(&self, bell: &Arc<Bell>) {
        self.all.lock().unwrap().retain(|b| !Arc::ptr_eq(b, bell));
        bell.cord.lock().unwrap().is_over = true;
        bell.pulled.notify_all();
        self.leave(bell);
    }

    /// Whoever was listening to this bell stopped, and another may take its place.
    pub fn leave(&self, bell: &Bell) {
        let mut cord = bell.cord.lock().unwrap();
        if std::mem::take(&mut cord.is_heard) {
            self.heard.fetch_sub(1, Ordering::Relaxed);
        }
    }

    /// The bell of this user's window that has list `list`, for the only one who is going to listen to it.
    pub fn listen(&self, owner: Option<u64>, list: u64) -> Option<Arc<Bell>> {
        let all = self.all.lock().unwrap();
        let found = all.iter().find(|bell| {
            let mut cord = bell.cord.lock().unwrap();
            let is_it = !cord.is_heard && cord.list == list && cord.owner == owner;
            cord.is_heard |= is_it;
            is_it
        })?;
        self.heard.fetch_add(1, Ordering::Relaxed);
        Some(found.clone())
    }

    /// Whether there is anyone to warn. Without them no disk needs to stay open.
    pub fn are_heard(&self) -> bool {
        self.heard.load(Ordering::Relaxed) > 0
    }

    pub fn ring(&self, changes: &[Change]) {
        let all = self.all.lock().unwrap();
        all.iter().for_each(|bell| bell.ring(changes));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::slash::test::way;

    fn change(name: &str) -> Change {
        Change {
            record: 0,
            sequence: 0,
            parent: 0,
            reason: 0,
            time: 0,
            is_dir: false,
            name: name.into(),
        }
    }

    fn is_due(bell: &Bell) -> bool {
        bell.cord.lock().unwrap().due.is_some()
    }

    /// A bell someone listens to, with this search on screen.
    fn bell(bells: &Bells, list: u64, text: &str) -> Arc<Bell> {
        let bell = bells.add();
        bell.belongs_to(Some(1));
        bell.show(list, Some(Query::parse(text)), Instant::now());
        bells.listen(Some(1), list).unwrap();
        bell.arm();
        bell
    }

    #[test]
    fn only_the_window_that_searches_for_it_is_warned() {
        let bells = Bells::default();
        let photo = bell(&bells, 1, "foto ext:jpg");
        let other = bell(&bells, 2, "relatorio");
        let place = bell(&bells, 3, &way("c:\\"));
        bells.ring(&[change("nada.txt"), change("Foto da praia.JPG")]);
        assert!(is_due(&photo) && photo.wait());
        assert!(!is_due(&other));
        // The name alone does not say in which folder it is, and it may well be there.
        assert!(is_due(&place));
        bells.ring(&[change("foto.png")]);
        assert!(!is_due(&photo));
    }

    #[test]
    fn next_warning_waits_for_the_window_to_ask() {
        let bells = Bells::default();
        let bell = bell(&bells, 1, "foto");
        let ring = || bells.ring(&[change("foto.jpg")]);
        ring();
        assert!(bell.wait());
        ring();
        assert!(!is_due(&bell));
        bell.arm();
        ring();
        assert!(bell.wait());
    }

    /// With something writing all the time, the window goes back to asking on its own.
    #[test]
    fn constant_changes_run_out_of_warnings() {
        let bells = Bells::default();
        let bell = bell(&bells, 1, "log");
        let mut count = 0;
        for _ in 0..50 {
            bell.arm();
            bells.ring(&[change("app.log")]);
            count += (is_due(&bell) && bell.wait()) as usize;
        }
        assert_eq!(count, BURST as usize);
        bell.cord.lock().unwrap().counted -= PACE * 2;
        bells.ring(&[change("app.log")]);
        assert!(is_due(&bell));
    }

    /// A file comes in more than one line of the journal, and each may be a warning. Someone who saves or deletes one a second must not run out of them.
    #[test]
    fn one_file_a_second_never_runs_out_of_warnings() {
        let bells = Bells::default();
        let bell = bell(&bells, 1, "foto");
        for second in 0..60 {
            for line in 0..2 {
                bell.arm();
                bells.ring(&[change("foto.jpg")]);
                assert!(is_due(&bell), "second {second}, line {line}");
                assert!(bell.wait());
            }
            bell.cord.lock().unwrap().counted -= Duration::from_secs(1);
        }
    }

    /// The list of a heavy search would come back the same if it were asked for before its rest.
    #[test]
    fn heavy_search_is_warned_after_its_rest() {
        let bells = Bells::default();
        let bell = bell(&bells, 1, "foto");
        let rest = Duration::from_millis(60);
        let start = Instant::now();
        bell.show(2, None, start + rest);
        bells.ring(&[change("foto.jpg")]);
        assert!(bell.wait());
        assert!(start.elapsed() >= rest);
    }

    #[test]
    fn whoever_listens_is_the_owner_and_only_one() {
        let bells = Bells::default();
        let bell = bells.add();
        bell.belongs_to(Some(1));
        bell.show(7, Some(Query::parse("")), Instant::now());
        assert!(bells.listen(Some(2), 7).is_none());
        assert!(bells.listen(Some(1), 8).is_none());
        assert!(!bells.are_heard());
        assert!(bells.listen(Some(1), 7).is_some());
        assert!(bells.listen(Some(1), 7).is_none());
        // Only the connection that listens fell, and the window opens another.
        bells.leave(&bell);
        assert!(!bells.are_heard());
        assert!(bells.listen(Some(1), 7).is_some());
        assert!(bells.are_heard());
        let waiting = std::thread::spawn({
            let bell = bell.clone();
            move || bell.wait()
        });
        bells.remove(&bell);
        assert!(!waiting.join().unwrap());
        assert!(!bells.are_heard());
    }
}
