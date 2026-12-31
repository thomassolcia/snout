//! The warning that something in a window's list has just changed.
//!
//! The window asks once a second what changed, and that is enough for the list to end up right. This only makes it ask sooner: whoever hears the disk says the names that changed, and the window whose search has one of them is told on a second connection. A warning that gets lost costs a second, never a wrong list, so when in doubt nobody is warned.
//!
//! The warning also tells something. An account that can't open every folder would only need to search for a name to know when someone else touches a file called that, and so its warnings first go through whoever knows in which folders it can look.

use crate::journal::Change;
use crate::search::Query;
use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// How many warnings in a row a window gets, and how long each one takes to be earned back. Creating, saving or deleting a file takes one or two of them. A program that keeps writing to a file of the list would make the search start over all the time, and past this it is limited to that pace.
const BURST: f32 = 5.0;
const PACE: Duration = Duration::from_millis(250);

/// The folder in which something changed.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Spot {
    /// The number of the disk, and the record of the folder in it.
    Record(u32, u32),
    /// Which catalog it is, and the folder in it.
    Folder(u64, u32),
}

/// What whoever waits for a disk comes back with.
pub enum Sound {
    Changes(Vec<Change>),
    /// Something changed, and only [`super::Source::follow`] can say what.
    Stir,
    /// Nothing so far. It gives whoever is waiting a chance to stop.
    Silence,
}

/// Whoever waits for what changes on one disk.
pub trait Hear: Send {
    /// Comes back when something changes.
    fn hear(&mut self) -> io::Result<Sound>;
}

/// One for each conversation with a window.
#[derive(Default)]
pub struct Bell {
    cord: Mutex<Cord>,
    pulled: Condvar,
}

struct Cord {
    owner: Option<u64>,
    /// There are folders its account can't open.
    is_fenced: bool,
    /// Where what gave rise to the warning is, if it still has to be checked.
    doubts: Vec<Spot>,
    /// Someone is checking the last ones, and those that come up in the meantime wait for the result.
    is_checking: bool,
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
            is_fenced: false,
            doubts: Vec::new(),
            is_checking: false,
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
    pub fn belongs_to(&self, owner: Option<u64>, is_fenced: bool) {
        let mut cord = self.cord.lock().unwrap();
        (cord.owner, cord.is_fenced) = (owner, is_fenced);
    }

    /// The window is asking, and what happens from now on may not be in the answer.
    pub fn arm(&self) {
        let mut cord = self.cord.lock().unwrap();
        cord.is_armed = true;
        if std::mem::take(&mut cord.is_checking) {
            cord.doubts.clear();
        }
    }

    /// What the window is going to have on screen. Without a `query`, the search is still the one from before.
    pub fn show(&self, list: u64, query: Option<Query>, rest: Instant) {
        let mut cord = self.cord.lock().unwrap();
        (cord.list, cord.rest) = (list, rest);
        if query.is_some() {
            cord.query = query;
        }
    }

    fn ring(&self, told: &[(Spot, &[u8])]) {
        let mut cord = self.cord.lock().unwrap();
        // The warning may still turn out to be about what this account can't see, and then this one has to be there to take its place.
        let is_pending = cord.is_fenced && (cord.is_checking || cord.due.is_some());
        if !cord.is_heard || !(cord.is_armed || is_pending) {
            return;
        }
        let Some(query) = &cord.query else {
            return;
        };
        if !query.could_have(told.iter().map(|(_, name)| *name)) {
            return;
        }
        let mut doubts = Vec::new();
        if cord.is_fenced {
            let is_it = |(_, name): &&(Spot, &[u8])| query.could_have(std::iter::once(*name));
            doubts.extend(told.iter().filter(is_it).map(|(spot, _)| *spot));
            doubts.append(&mut cord.doubts);
            doubts.sort_unstable();
            doubts.dedup();
        }
        if is_pending {
            cord.doubts = doubts;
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
        cord.doubts = doubts;
        cord.due = Some(cord.rest.max(now));
        self.pulled.notify_all();
    }

    /// The last warning was about what this account can't see, and it is as if it had not happened.
    pub fn take_back(&self) {
        let mut cord = self.cord.lock().unwrap();
        if std::mem::take(&mut cord.is_checking) && !cord.doubts.is_empty() {
            cord.due = Some(cord.rest.max(Instant::now()));
            self.pulled.notify_all();
            return;
        }
        cord.is_armed = true;
        cord.left = (cord.left + 1.0).min(BURST);
    }

    /// Waits for the next warning, which brings what has to be checked before giving it. `None` when the window is gone.
    pub fn wait(&self) -> Option<Vec<Spot>> {
        let mut cord = self.cord.lock().unwrap();
        if std::mem::take(&mut cord.is_checking) {
            // The warning was given, and what came up in the meantime goes with it.
            cord.doubts.clear();
        }
        loop {
            if cord.is_over {
                return None;
            }
            let left = cord
                .due
                .map(|due| due.saturating_duration_since(Instant::now()));
            cord = match left {
                Some(Duration::ZERO) => {
                    cord.due = None;
                    let doubts = std::mem::take(&mut cord.doubts);
                    cord.is_checking = !doubts.is_empty();
                    return Some(doubts);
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

    pub fn ring(&self, told: &[(Spot, &[u8])]) {
        let all = self.all.lock().unwrap();
        all.iter().for_each(|bell| bell.ring(told));
    }

    /// The same, with the lines of the journal of a disk.
    pub fn tell(&self, disk: u32, changes: &[Change]) {
        let told = changes.iter();
        let told = told.map(|c| (Spot::Record(disk, c.parent), &c.name[..]));
        self.ring(&told.collect::<Vec<_>>());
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

    fn spots(parents: &[u32]) -> Vec<Spot> {
        let spot = |parent: &u32| Spot::Record(3, *parent);
        parents.iter().map(spot).collect()
    }

    fn is_due(bell: &Bell) -> bool {
        bell.cord.lock().unwrap().due.is_some()
    }

    /// A bell someone listens to, with this search on screen.
    fn bell(bells: &Bells, list: u64, text: &str) -> Arc<Bell> {
        let bell = bells.add();
        bell.belongs_to(Some(1), false);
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
        bells.tell(0, &[change("nada.txt"), change("Foto da praia.JPG")]);
        assert!(is_due(&photo) && photo.wait().is_some());
        assert!(!is_due(&other));
        // The name alone does not say in which folder it is, and it may well be there.
        assert!(is_due(&place));
        bells.tell(0, &[change("foto.png")]);
        assert!(!is_due(&photo));
    }

    #[test]
    fn next_warning_waits_for_the_window_to_ask() {
        let bells = Bells::default();
        let bell = bell(&bells, 1, "foto");
        let ring = || bells.tell(0, &[change("foto.jpg")]);
        ring();
        assert!(bell.wait().is_some());
        ring();
        assert!(!is_due(&bell));
        bell.arm();
        ring();
        assert!(bell.wait().is_some());
    }

    /// The names say what someone else is doing, so the folder has to be looked at first.
    #[test]
    fn account_with_closed_folders_is_only_warned_after_the_check() {
        let bells = Bells::default();
        let bell = bell(&bells, 1, "foto");
        bell.belongs_to(Some(1), true);
        let at = |parent, name| Change {
            parent,
            ..change(name)
        };
        let ring = || {
            let changes = [
                at(40, "foto.jpg"),
                at(41, "nada"),
                at(42, "Foto"),
                at(40, "foto"),
            ];
            bells.tell(3, &changes);
        };
        // As many as there may be, those it can't know about don't take the place of the others.
        for _ in 0..BURST as usize * 3 {
            ring();
            assert_eq!(bell.wait(), Some(spots(&[40, 42])));
            bell.take_back();
        }
        ring();
        assert!(bell.wait().is_some());
        ring();
        assert!(!is_due(&bell));
    }

    /// Something the account can see may change while something else it can't is being checked.
    #[test]
    fn change_during_the_check_is_not_lost() {
        let bells = Bells::default();
        let bell = bell(&bells, 1, "foto");
        bell.belongs_to(Some(1), true);
        let ring = |parent| {
            let change = Change {
                parent,
                ..change("foto.jpg")
            };
            bells.tell(3, &[change]);
        };
        // One more before anyone has even started checking.
        ring(40);
        ring(39);
        assert_eq!(bell.wait(), Some(spots(&[39, 40])));
        ring(41);
        ring(42);
        ring(41);
        assert!(!is_due(&bell));
        bell.take_back();
        assert!(is_due(&bell));
        assert_eq!(bell.wait(), Some(spots(&[41, 42])));
        bell.take_back();
        assert!(!is_due(&bell));
        // The window asked in the meantime, and already has what happened before that.
        ring(43);
        assert!(bell.wait().is_some());
        ring(44);
        bell.arm();
        bell.take_back();
        assert!(!is_due(&bell));
    }

    /// With something writing all the time, the window goes back to asking on its own.
    #[test]
    fn constant_changes_run_out_of_warnings() {
        let bells = Bells::default();
        let bell = bell(&bells, 1, "log");
        let mut count = 0;
        for _ in 0..50 {
            bell.arm();
            bells.tell(0, &[change("app.log")]);
            count += (is_due(&bell) && bell.wait().is_some()) as usize;
        }
        assert_eq!(count, BURST as usize);
        bell.cord.lock().unwrap().counted -= PACE * 2;
        bells.tell(0, &[change("app.log")]);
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
                bells.tell(0, &[change("foto.jpg")]);
                assert!(is_due(&bell), "second {second}, line {line}");
                assert!(bell.wait().is_some());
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
        bells.tell(0, &[change("foto.jpg")]);
        assert!(bell.wait().is_some());
        assert!(start.elapsed() >= rest);
    }

    #[test]
    fn whoever_listens_is_the_owner_and_only_one() {
        let bells = Bells::default();
        let bell = bells.add();
        bell.belongs_to(Some(1), false);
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
        assert_eq!(waiting.join().unwrap(), None);
        assert!(!bells.are_heard());
    }
}
