//! The service side: keeps a catalog up to date and answers the windows.
//!
//! Where the items come from is a detail of [`Source`]. In the service they are the real disks; in the tests, the simulated ones.

mod bell;
mod kept;

use self::bell::{Bell, Bells, Spot};
pub use self::bell::{Hear, Sound};
use self::kept::{Draft, Kept};
use crate::attributes::KEPT;
use crate::build::hash;
use crate::calendar::{self, Calendar, Day};
use crate::catalog::{Catalog, Fresh};
use crate::changes::Latest;
use crate::chosen::{Chosen, MAX_RANGES, Selection};
use crate::index::VolumeInfo;
use crate::journal::Change;
use crate::listing::{LARGEST, Listing};
use crate::protocol::{
    Alter, Ask, DiskInfo, MAX_NEWS, MAX_REQUEST, MAX_ROWS, MAX_SHARED, Reply, Request, Results,
    Row, Search, read_message, write_message,
};
use crate::search::{Hits, Order, Query};
use crate::slash::IS_UNIX;
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

/// Above this the changes in memory weigh more than the cost of writing a new index.
const MERGE_AT: usize = 20_000;
/// Writing the index changes the numbering of the items, and with it whatever is selected in the windows is lost. With several items selected the writing waits until this multiple.
const WAIT_FOR_CHOICE: usize = 4;
/// The same with a disk read in the middle, which would have to start over.
const WAIT_FOR_READING: usize = 8;
/// Interval between checks of the journal with some window open and with none. Each request also checks, so this only keeps the lag from piling up.
const BUSY_TICK: Duration = Duration::from_secs(1);
const IDLE_TICK: Duration = Duration::from_secs(15);
/// Rest after a full scan that failed.
const SCAN_REST: Duration = Duration::from_secs(10);
/// Connections served at the same time. Each window has two: one to ask and one to be warned.
const MAX_CLIENTS: usize = 64;
/// How often a search like `data:last2hours`, which changes with the clock, is run again.
const CLOCK_REST: Duration = Duration::from_secs(10);
/// A search is only run again on its own after this multiple of the time it cost has passed.
const REST: u32 = 20;
/// The same for reading a disk without a journal, when something is known to have changed on it.
const SHORT_REST: u32 = 5;
const LEAST_REST: Duration = Duration::from_secs(1);
/// Rest for network folders, where each read also keeps the server busy.
pub const SHARED_REST: Duration = Duration::from_secs(45);
/// How long a disk that arrived or left waits for whoever has several items selected. That is the case of someone who selects the files and only then plugs in the USB stick that will receive them.
const CHOICE_PATIENCE: Duration = Duration::from_secs(120);

pub trait Source: Send {
    /// Reads everything and writes a new index.
    fn scan(&mut self, index: &Path) -> io::Result<()>;

    /// Brings the catalog up to now. `false` if only a full scan can fix it. With `is_watched` there is a window waiting for the answer: a disk without a journal is only read again for someone who is going to see it.
    fn follow(&mut self, catalog: &mut Catalog, is_watched: bool) -> io::Result<bool>;

    /// The disks that arrived or left since last time.
    fn turn(&mut self, _: &Catalog) -> Option<Turn> {
        None
    }

    /// The window has just changed a file.
    fn hurry(&mut self) {}

    /// The disks there are now, also the ones someone left out.
    fn disks(&self, _: Option<&Catalog>) -> Vec<DiskInfo> {
        Vec::new()
    }

    /// Changes the disks of the index. The effect appears little by little, in [`Source::follow`] and [`Source::turn`], and the previous index holds until then.
    fn alter(&mut self, _: Alter) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Hands over the end of this volume's journal, one piece at a time, from oldest to newest. A volume without a journal hands over nothing.
    fn recent(&mut self, _: &VolumeInfo, _: &mut dyn FnMut(&[Change])) -> io::Result<()> {
        Ok(())
    }

    /// What changed last on all disks.
    fn latest(&mut self, catalog: &Catalog) -> Latest {
        Latest::read(catalog, |volume, read| self.recent(volume, read))
    }

    /// What the last [`Source::follow`] changed, by the folder in the catalog and the name in it, if [`Source::ears`] can't say it.
    fn told(&mut self) -> Vec<(u32, Vec<u8>)> {
        Vec::new()
    }

    /// Whether [`Source::ears`] is worth anything here.
    fn can_hear(&self) -> bool {
        false
    }

    /// Whoever waits for the changes of each disk, by its number, besides the ones someone already hears. They only bring the warning forward: what changed still comes in through [`Source::follow`].
    fn ears(&self, _heard: &[u32]) -> Vec<(u32, Box<dyn Hear>)> {
        Vec::new()
    }

    /// The service is going to stop.
    fn end(&mut self) {}

    /// How long to wait until the next check. `is_idle` means there is no window open.
    fn pause(&self, is_idle: bool) -> Duration {
        if is_idle { IDLE_TICK } else { BUSY_TICK }
    }

    /// Whether there is a read in progress, which would be lost when the numbering changes.
    fn is_reading(&self) -> bool {
        false
    }

    /// The index is going to be written, and this catalog's numbering stops being valid.
    fn leave(&mut self, _: &Catalog) {}

    /// The write failed, and the catalog went back to the one of the last index.
    fn lose(&mut self) {}

    /// What time it is for the disks, in seconds since 1970.
    fn now(&self) -> u32 {
        let time = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
        time.map_or(0, |t| t.as_secs() as u32)
    }
}

/// A swap of volumes in the catalog.
#[derive(Default)]
pub struct Turn {
    /// The ones that no longer exist and the ones `new` replaces.
    pub gone: Vec<usize>,
    pub new: Option<Fresh>,
}

/// The last full read of a disk without a journal.
#[derive(Clone, Copy)]
pub struct Reading {
    at: Instant,
    cost: Duration,
}

impl Reading {
    /// One that finished just now.
    pub fn done(cost: Duration) -> Self {
        Self {
            at: Instant::now(),
            cost,
        }
    }

    /// Whether it is time for another. One that takes long rests more, and one with a reason rests less.
    pub fn is_old(&self, rest: Duration, has_reason: bool) -> bool {
        let rest = if has_reason {
            LEAST_REST.max(self.cost * SHORT_REST)
        } else {
            rest.max(self.cost * REST)
        };
        self.at.elapsed() > rest
    }
}

/// Says whether a user can see what is in this folder.
pub type Sight = Box<dyn Fn(&str) -> bool>;

/// A folder, for whoever decides what a user can see.
pub struct Place {
    pub path: Vec<u8>,
    /// The number of the permissions it has to have, or zero if any will do. The answer counts for all the folders of the disk with this number.
    pub guard: u32,
}

/// Says, for each of these folders, whether a user can see what is inside it. What it doesn't know counts as no, and is asked again.
pub type Gate = Box<dyn Fn(&[Place]) -> Vec<Option<bool>>>;

/// Who is on the other side of the channel.
pub trait Caller: Read + Write {
    /// A number unique to this user, or nothing if it can't be known. Can only be asked after the first message.
    fn owner(&self) -> Option<u64>;

    /// Whether this program was opened as administrator.
    fn is_admin(&self) -> bool;

    /// What says whether this user can see what is in a folder of this computer. Also only after the first message.
    fn sight(&self) -> Option<Sight>;

    /// What says what this user's searches can't show. Nothing if they can show everything.
    fn gate(&self) -> Option<Gate> {
        None
    }
}

struct State<S> {
    catalog: Option<Catalog>,
    /// Comes out of here during the full scan, so nobody waits for it.
    source: Option<S>,
    /// Changes when the catalog is swapped for another, and with it the numbering of the items.
    epoch: u64,
    merge_at: usize,
    failed: Option<Instant>,
    complaint: String,
    /// When each network folder was read, by owner and folder.
    shared: HashMap<(u64, u64), Reading>,
    /// Since when there have been several items selected in some window.
    choosing_since: Option<Instant>,
    /// A swap of volumes that couldn't be written.
    stuck: Option<Instant>,
}

/// Wakes up whoever does the maintenance before its time.
#[derive(Default)]
struct Alarm {
    is_on: Mutex<bool>,
    rung: Condvar,
}

impl Alarm {
    fn ring(&self) {
        *self.is_on.lock().unwrap() = true;
        self.rung.notify_all();
    }

    fn sleep(&self, time: Duration) {
        let is_on = self.is_on.lock().unwrap();
        let asleep = self.rung.wait_timeout_while(is_on, time, |is_on| !*is_on);
        *asleep.unwrap().0 = false;
    }
}

pub struct Engine<S> {
    path: PathBuf,
    state: Mutex<State<S>>,
    clients: AtomicUsize,
    /// Windows with more than one item selected.
    choosing: AtomicUsize,
    /// Number of the next list.
    lists: AtomicU64,
    stopping: AtomicBool,
    alarm: Arc<Alarm>,
    /// There may be spare memory since the last time it was given back, because of a search or the reading of the journal.
    has_leftover: AtomicBool,
    /// There is a network folder list coming in. Only one fits at a time, because it stays whole in memory.
    receiving: Arc<AtomicBool>,
    bells: Arc<Bells>,
    log: fn(&str),
}

impl<S: Source> State<S> {
    /// Brings the catalog up to date. With no catalog at the end, a full scan is missing.
    fn follow(&mut self, engine: &Engine<S>, is_watched: bool) {
        let (Some(catalog), Some(source)) = (&mut self.catalog, &mut self.source) else {
            return;
        };
        match source.follow(catalog, is_watched) {
            Ok(true) => self.complaint.clear(),
            Ok(false) => return self.catalog = None,
            Err(e) => self.complain(engine.log, format!("could not follow the disks: {e}")),
        }
        if let Some(source) = &mut self.source {
            let told = source.told();
            let told = told.iter();
            let told = told.map(|(folder, name)| (Spot::Folder(self.epoch, *folder), &name[..]));
            engine.bells.ring(&told.collect::<Vec<_>>());
        }
        if engine.choosing.load(Ordering::Relaxed) == 0 {
            self.choosing_since = None;
        } else if self
            .choosing_since
            .get_or_insert_with(Instant::now)
            .elapsed()
            < CHOICE_PATIENCE
        {
            return;
        }
        if self.stuck.is_some_and(|at| at.elapsed() < SCAN_REST) {
            return;
        }
        let (Some(catalog), Some(source)) = (&self.catalog, &mut self.source) else {
            return;
        };
        if let Some(turn) = source.turn(catalog) {
            self.turn(turn, engine);
        }
    }

    /// Removes and adds volumes without reading again the ones that stay.
    fn turn(&mut self, turn: Turn, engine: &Engine<S>) {
        let is_done = self.rewrite(engine, |catalog, path| {
            let all = 0..catalog.volumes().len();
            let kept: Vec<usize> = all.filter(|v| !turn.gone.contains(v)).collect();
            let new = turn.new.as_ref().and_then(Fresh::catalog);
            catalog.join(&kept, new, path)
        });
        self.stuck = (!is_done).then(Instant::now);
        // The whole index went through memory.
        engine.has_leftover.store(true, Ordering::Relaxed);
    }
    /// A disk with a problem fails on every attempt, and repeating the same line only fills the log.
    fn complain(&mut self, log: fn(&str), text: String) {
        if self.complaint != text {
            log(&text);
            self.complaint = text;
        }
    }

    fn merge(&mut self, engine: &Engine<S>) {
        if !self.rewrite(engine, Catalog::merge) {
            // What is missing comes back through the journal. It just isn't worth trying again right away.
            self.merge_at = self.merge_at.saturating_mul(2);
        }
    }

    /// Swaps the index for another made from it. If that fails, the previous one stays whole.
    fn rewrite(
        &mut self,
        engine: &Engine<S>,
        with: impl FnOnce(Catalog, &Path) -> io::Result<Catalog>,
    ) -> bool {
        let Some(catalog) = self.catalog.take() else {
            return false;
        };
        if let Some(source) = &mut self.source {
            source.leave(&catalog);
        }
        self.epoch += 1;
        match with(catalog, &engine.path) {
            Ok(catalog) => {
                self.catalog = Some(catalog);
                true
            }
            Err(e) => {
                (engine.log)(&format!("could not write the index: {e}"));
                self.catalog = Catalog::open(&engine.path).ok();
                if let Some(source) = &mut self.source {
                    source.lose();
                }
                false
            }
        }
    }
}
impl<S: Source> Engine<S> {
    /// Reuses the index at `path` if it exists and is usable.
    pub fn new(path: PathBuf, source: S, log: fn(&str)) -> Self {
        // Starting from the time keeps the numbers from repeating after the service restarts, with the window still talking about an old list.
        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
        Self {
            lists: AtomicU64::new(now.map_or(1, |t| t.as_nanos() as u64)),
            choosing: AtomicUsize::new(0),
            state: Mutex::new(State {
                catalog: Catalog::open(&path).ok(),
                source: Some(source),
                epoch: 0,
                merge_at: MERGE_AT,
                failed: None,
                complaint: String::new(),
                shared: HashMap::new(),
                choosing_since: None,
                stuck: None,
            }),
            path,
            clients: AtomicUsize::new(0),
            stopping: AtomicBool::new(false),
            alarm: Arc::default(),
            has_leftover: AtomicBool::new(false),
            receiving: Arc::default(),
            bells: Arc::default(),
            log,
        }
    }

    #[cfg(test)]
    pub(crate) fn pending(&self) -> usize {
        self.lock().catalog.as_ref().map_or(0, Catalog::pending)
    }

    #[cfg(test)]
    pub(crate) fn merge_after(&self, changes: usize) {
        self.lock().merge_at = changes;
    }

    /// Whether the source still has something to do.
    #[cfg(test)]
    pub(crate) fn is_behind(&self) -> bool {
        self.pause(false) < BUSY_TICK
    }

    #[cfg(test)]
    pub(crate) fn follow_as(&self, is_watched: bool) {
        self.lock().follow(self, is_watched);
    }

    /// What happens when there is no room on the disk for a new index.
    #[cfg(test)]
    pub(crate) fn fail_to_write(&self) {
        let full = |_, _: &Path| Err(io::ErrorKind::StorageFull.into());
        assert!(!self.lock().rewrite(self, full));
    }

    #[cfg(test)]
    pub(crate) fn epoch(&self) -> u64 {
        self.lock().epoch
    }

    #[cfg(test)]
    pub(crate) fn look<R>(&self, at: impl FnOnce(&Catalog, &mut S) -> R) -> R {
        let state = &mut *self.lock();
        at(
            state.catalog.as_ref().unwrap(),
            state.source.as_mut().unwrap(),
        )
    }

    /// The number of a new list.
    fn number(&self) -> u64 {
        self.lists.fetch_add(1, Ordering::Relaxed)
    }

    fn lock(&self) -> MutexGuard<'_, State<S>> {
        self.state.lock().unwrap()
    }

    /// One step of maintenance: follows the disks, reads everything again if needed and writes the index when there are many changes in memory.
    pub fn tick(&self) {
        let mut state = self.lock();
        state.follow(self, false);
        if let Some(catalog) = &state.catalog {
            let is_reading = state.source.as_ref().is_some_and(Source::is_reading);
            let patience = match self.choosing.load(Ordering::Relaxed) {
                _ if is_reading => WAIT_FOR_READING,
                0 => 1,
                _ => WAIT_FOR_CHOICE,
            };
            if catalog.pending() > state.merge_at.saturating_mul(patience) {
                state.merge(self);
            }
            return;
        }
        if state.failed.is_some_and(|at| at.elapsed() < SCAN_REST) {
            return;
        }
        let Some(mut source) = state.source.take() else {
            return;
        };
        drop(state);
        let start = Instant::now();
        let result = source
            .scan(&self.path)
            .and_then(|()| Catalog::open(&self.path));
        let mut state = self.lock();
        state.source = Some(source);
        state.epoch += 1;
        match result {
            Ok(catalog) => {
                (self.log)(&format!(
                    "index built: {} items in {:.1?}",
                    catalog.view().items,
                    start.elapsed()
                ));
                state.catalog = Some(catalog);
                state.merge_at = MERGE_AT;
                state.failed = None;
                state.complaint.clear();
            }
            Err(e) => {
                state.failed = Some(Instant::now());
                state.complain(self.log, format!("could not build the index: {e}"));
            }
        }
    }

    /// How long to wait until the next [`Engine::tick`].
    fn pause(&self, is_idle: bool) -> Duration {
        let state = self.lock();
        let source = state.source.as_ref();
        source.map_or(BUSY_TICK, |source| source.pause(is_idle))
    }

    /// Does the maintenance until someone calls [`Engine::stop`].
    pub fn run(&self) {
        let mut ears = Vec::new();
        while !self.stopping.load(Ordering::Acquire) {
            self.tick();
            self.hear(&mut ears);
            // Following the journal also leaves reserved space behind, and with no window there is no search to remember to give it back.
            let is_idle = self.clients.load(Ordering::Relaxed) == 0;
            if is_idle {
                self.has_leftover.store(true, Ordering::Relaxed);
            }
            let pause = self.pause(is_idle);
            // In the middle of a job what was left over will be used again shortly.
            if pause >= BUSY_TICK {
                self.give_back();
            }
            self.alarm.sleep(pause);
        }
        hush(&mut ears);
        // What changed since the last write would come back through the journal, but writing now makes the next start faster.
        let mut state = self.lock();
        if state.catalog.as_ref().is_some_and(|c| c.pending() > 0) {
            state.merge(self);
        }
        if let Some(source) = &mut state.source {
            source.end();
        }
    }

    /// Keeps each disk with someone hearing it while there is a window to warn.
    fn hear(&self, ears: &mut Vec<(u32, JoinHandle<()>)>) {
        if !self.bells.are_heard() {
            return hush(ears);
        }
        ears.retain(|(_, thread)| !thread.is_finished());
        let heard: Vec<u32> = ears.iter().map(|(disk, _)| *disk).collect();
        let new = self
            .lock()
            .source
            .as_ref()
            .map(|source| source.ears(&heard));
        for (disk, mut ear) in new.into_iter().flatten() {
            let (bells, alarm) = (self.bells.clone(), self.alarm.clone());
            let hear = move || {
                while let Ok(sound) = ear.hear() {
                    if !bells.are_heard() {
                        break;
                    }
                    match sound {
                        Sound::Changes(changes) => bells.tell(disk, &changes),
                        Sound::Stir => alarm.ring(),
                        Sound::Silence => {}
                    }
                }
            };
            let thread = std::thread::Builder::new()
                .stack_size(128 << 10)
                .spawn(hear);
            ears.extend(thread.ok().map(|thread| (disk, thread)));
        }
    }

    /// Warns a window until it closes.
    fn warn(&self, stream: &mut impl Caller, list: u64) -> io::Result<()> {
        if self
            .lock()
            .source
            .as_ref()
            .is_some_and(|source| !source.can_hear())
        {
            return write_message(stream, &Reply::Gone.encode());
        }
        let Some(bell) = self.bells.listen(stream.owner(), list) else {
            return write_message(stream, &Reply::Busy.encode());
        };
        self.hurry();
        let (gate, mut shut) = (stream.gate(), Shut::default());
        let mut is_told = || {
            loop {
                let Some(doubts) = bell.wait() else {
                    return false;
                };
                let is_free = |gate| self.is_in_sight(&doubts, &mut shut, gate);
                if gate.as_ref().is_none_or(is_free) {
                    return true;
                }
                bell.take_back();
            }
        };
        let mut result = Ok(());
        while result.is_ok() {
            result = write_message(stream, &Reply::Done.encode());
            if !is_told() {
                break;
            }
        }
        self.bells.leave(&bell);
        result
    }

    /// Whether this user can see what is in one of these folders. One that isn't known yet may be anything.
    fn is_in_sight(&self, spots: &[Spot], shut: &mut Shut, gate: &Gate) -> bool {
        let mut state = self.lock();
        state.follow(self, true);
        let epoch = state.epoch;
        state.catalog.as_ref().is_some_and(|catalog| {
            shut.update(catalog, epoch, Some(gate));
            let folders = spots.iter().filter_map(|spot| match *spot {
                Spot::Record(disk, record) => catalog.folder_on(disk, record),
                Spot::Folder(from, folder) => {
                    (from == epoch && catalog.is_here(folder)).then_some(folder)
                }
            });
            let mut folders = folders.map(|folder| catalog.is_behind(folder, &shut.folders));
            folders.any(|is_behind| !is_behind)
        })
    }

    /// A big search is split among all cores, and each piece leaves reserved space behind.
    fn give_back(&self) {
        if self.has_leftover.swap(false, Ordering::Relaxed) {
            crate::memory::give_back();
        }
    }

    pub(crate) fn hurry(&self) {
        self.alarm.ring();
    }

    pub fn stop(&self) {
        self.stopping.store(true, Ordering::Release);
        self.hurry();
    }

    /// Stops for good and lets go of the index, so whoever created it can delete the file.
    pub fn close(&self) {
        self.stop();
        let mut state = self.lock();
        (state.catalog, state.source) = (None, None);
    }

    /// Serves a window until it closes.
    pub fn serve(&self, stream: &mut impl Caller) -> io::Result<()> {
        let before = self.clients.fetch_add(1, Ordering::Relaxed);
        let result = if before < MAX_CLIENTS {
            self.converse(stream)
        } else {
            Err(io::Error::other("too many windows"))
        };
        if self.clients.fetch_sub(1, Ordering::Relaxed) == 1 {
            self.give_back();
        }
        result
    }

    fn converse(&self, stream: &mut impl Caller) -> io::Result<()> {
        let mut session = Session {
            bell: self.bells.add(),
            ..Session::default()
        };
        let mut is_known = false;
        let result = loop {
            let raw = match read_message(stream, MAX_REQUEST) {
                Ok(Some(raw)) => raw,
                Ok(None) => break Ok(()),
                Err(e) => break Err(e),
            };
            let Some(request) = Request::decode(&raw) else {
                let what = io::ErrorKind::InvalidData;
                break Err(io::Error::new(what, "invalid request"));
            };
            if !is_known {
                session.owner = stream.owner();
                session.gate = stream.gate();
                let is_fenced = session.gate.is_some();
                session.bell.belongs_to(session.owner, is_fenced);
                is_known = true;
            }
            if request.ask == Ask::Listen {
                break self.warn(stream, request.list);
            }
            let reply = match &request.ask {
                Ask::Latest { words, without } => self.news(stream, words, without, request.count),
                Ask::Disks => self.disks(),
                Ask::Alter(alter) => self.alter(stream, *alter),
                _ => session.answer(self, request),
            };
            let reply = reply.encode();
            if let Err(e) = write_message(stream, &reply) {
                break Err(e);
            }
        };
        session.found = None;
        session.choose(self, Selection::default());
        self.bells.remove(&session.bell);
        result
    }

    /// Sets up a user's network folders and says which ones are due to be read.
    fn share(&self, owner: u64, folders: &[String], is_hurried: bool) -> Reply {
        let mut state = self.lock();
        if let Some(source) = state.source.as_mut().filter(|_| is_hurried) {
            source.hurry();
        }
        state.follow(self, true);
        let folders: Vec<u64> = folders.iter().map(|folder| folder_code(folder)).collect();
        let Some(catalog) = &state.catalog else {
            self.hurry();
            return Reply::Busy;
        };
        let here: Vec<Option<u64>> = shared_by(catalog, owner).collect();
        let is_gone = |folder: &Option<u64>| folder.is_some_and(|f| !folders.contains(&f));
        let gone: Vec<usize> = (0..here.len()).filter(|at| is_gone(&here[*at])).collect();
        if !gone.is_empty() {
            state.turn(Turn { gone, new: None }, self);
        }
        let is_due = |folder: &u64| {
            let read = state.shared.get(&(owner, *folder));
            !here.contains(&Some(*folder))
                || read.is_none_or(|read| read.is_old(SHARED_REST, is_hurried))
        };
        Reply::Due(folders.iter().map(is_due).collect())
    }

    /// Puts the list of a network folder into the index.
    fn receive(&self, owner: u64, folder: u64, listing: Listing, cost: Duration) -> Reply {
        let mut state = self.lock();
        let Some(catalog) = &mut state.catalog else {
            return Reply::Busy;
        };
        let here: Vec<Option<u64>> = shared_by(catalog, owner).collect();
        if let Some(at) = here.iter().position(|here| *here == Some(folder)) {
            catalog.refresh(at as u8, &listing, calendar::now() as u32);
        } else if here.iter().flatten().count() >= MAX_SHARED {
            return Reply::Gone;
        } else {
            // The assembly doesn't need to hold up the searches.
            drop(state);
            let path = self.path.with_extension("share");
            let new = match Fresh::of(&listing, path, VolumeInfo::shared(owner, folder)) {
                Ok(new) => Some(new),
                Err(e) => {
                    (self.log)(&format!("could not write the list of a folder: {e}"));
                    return Reply::Gone;
                }
            };
            state = self.lock();
            if state.catalog.is_none() {
                return Reply::Busy;
            }
            let gone = Vec::new();
            state.turn(Turn { gone, new }, self);
        }
        state.shared.insert((owner, folder), Reading::done(cost));
        self.has_leftover.store(true, Ordering::Relaxed);
        Reply::Done
    }
}

/// The number the system gives for "access denied".
pub const DENIED: u32 = if IS_UNIX { 13 } else { 5 };

impl<S: Source> Engine<S> {
    fn disks(&self) -> Reply {
        let mut state = self.lock();
        state.follow(self, true);
        let source = state.source.as_ref();
        source.map_or(Reply::Busy, |source| {
            Reply::Disks(source.disks(state.catalog.as_ref()))
        })
    }

    /// Changes the disks of the index, which belongs to all users.
    fn alter(&self, stream: &impl Caller, alter: Alter) -> Reply {
        if !stream.is_admin() {
            return Reply::Refused(DENIED);
        }
        let mut state = self.lock();
        let Some(source) = &mut state.source else {
            return Reply::Busy;
        };
        if let Err(e) = source.alter(alter) {
            return Reply::Refused(e.raw_os_error().map_or(1, |code| code as u32));
        }
        (self.log)(&match alter {
            Alter::LeaveOut(serial) => format!("disk {serial:08X} left out by an administrator"),
            Alter::TakeIn(serial) => format!("disk {serial:08X} back in the index"),
            Alter::Again => "reading every disk again".to_owned(),
        });
        // Whoever changed the disks by hand doesn't wait out the rest of a read that failed before.
        state.failed = None;
        state.follow(self, true);
        self.hurry();
        Reply::Done
    }

    /// What changed last, in time for whoever asks to learn of what has just happened.
    fn latest(&self) -> Option<Latest> {
        let mut state = self.lock();
        state.follow(self, true);
        let State {
            catalog: Some(catalog),
            source: Some(source),
            ..
        } = &mut *state
        else {
            self.hurry();
            return None;
        };
        self.has_leftover.store(true, Ordering::Relaxed);
        Some(source.latest(catalog))
    }

    /// What this user can know of what changed. Looking at the permissions goes to the disk, and other people's searches don't wait for that.
    fn news(&self, stream: &impl Caller, words: &str, without: &[String], most: u32) -> Reply {
        let Some(sees) = stream.sight() else {
            return Reply::Gone;
        };
        let most = most.min(MAX_NEWS) as usize;
        self.latest().map_or(Reply::Busy, |latest| {
            Reply::Latest(latest.tell(words, without, most, sees))
        })
    }
}

/// The number of a network folder. Letter case doesn't matter in the path.
fn folder_code(folder: &str) -> u64 {
    hash(folder.to_lowercase().as_bytes())
}

/// For each volume, the network folder it is, if it belongs to this user.
fn shared_by(catalog: &Catalog, owner: u64) -> impl Iterator<Item = Option<u64>> {
    let volumes = catalog.volumes().iter();
    volumes.map(move |v| v.sharing().filter(|s| s.0 == owner).map(|s| s.1))
}

/// A list arriving in pieces. While it exists, no other one starts.
struct Parcel {
    bytes: Vec<u8>,
    receiving: Arc<AtomicBool>,
}

impl Parcel {
    fn start(receiving: &Arc<AtomicBool>) -> Option<Self> {
        let is_free = !receiving.swap(true, Ordering::AcqRel);
        is_free.then(|| Self {
            bytes: Vec::new(),
            receiving: receiving.clone(),
        })
    }
}

impl Drop for Parcel {
    fn drop(&mut self) {
        self.receiving.store(false, Ordering::Release);
    }
}

/// The result of a search, in the requested order and always from smallest to largest.
enum List {
    /// Name order is already the index's, so it needs no list.
    Named(Hits),
    Sorted(Vec<u32>),
}

struct Found {
    number: u64,
    list: List,
    space: u64,
    epoch: u64,
    version: u64,
    at: Instant,
    cost: Duration,
    /// It only looked at what the previous letter had found, and cost less than the whole search.
    is_short: bool,
    /// The day the search was made, if it mentions dates. The next day "today" is already something else.
    day: Option<Day>,
    /// It counts time back from now, and the answer gets old even with the disk still.
    is_rolling: bool,
    /// Where this list came from, if it was the window that dictated it.
    kept: Option<Kept>,
}

impl Found {
    fn rest(&self) -> Duration {
        self.cost * REST
    }

    /// The same search done again. The first one after a pause also pays for the memory that Windows had taken back, and resting for that would leave the next change waiting for nothing.
    fn repeats(&mut self, old: &Found) {
        if !old.is_short {
            self.cost = self.cost.min(old.cost);
        }
    }

    /// Whether it still holds, with the disk at this version. A heavy search rests a little before repeating.
    fn is_current(&self, version: u64, today: Day) -> bool {
        if self.kept.as_ref().is_some_and(|kept| !kept.is_over) {
            return true;
        }
        let age = self.at.elapsed();
        let is_old = self.is_rolling && age >= CLOCK_REST.max(self.rest());
        self.day.is_none_or(|day| day == today)
            && !is_old
            && (self.version == version || age < self.rest())
    }

    fn len(&self) -> usize {
        match &self.list {
            List::Named(hits) => hits.len(),
            List::Sorted(items) => items.len(),
        }
    }

    fn page(&self, range: Range<usize>, descending: bool) -> Vec<u32> {
        let len = self.len();
        let range = range.start.min(len)..range.end.min(len);
        let from_start = if descending {
            len - range.end..len - range.start
        } else {
            range
        };
        let mut items = match &self.list {
            List::Named(hits) => hits.page(from_start),
            List::Sorted(items) => items[from_start].to_vec(),
        };
        if descending {
            items.reverse();
        }
        items
    }

    /// The selected items, skipping `range.start` of them and stopping after `range.len()`. Not all of them are still what they were.
    fn pick(&self, chosen: &Chosen, range: Range<usize>, descending: bool) -> Vec<u32> {
        let (mut skip, mut left) = (range.start, range.len());
        let mut out = Vec::new();
        for piece in chosen.ranges() {
            let len = piece.len();
            if skip >= len {
                skip -= len;
                continue;
            }
            let start = piece.start as usize + skip;
            let count = (len - skip).min(left);
            out.extend(self.page(start..start + count, descending));
            (skip, left) = (0, left - count);
            if left == 0 {
                break;
            }
        }
        out
    }

    /// Same as [`Found::pick`], only with the items that were not deleted or renamed.
    fn take(
        &self,
        catalog: &Catalog,
        chosen: &Chosen,
        range: Range<usize>,
        descending: bool,
    ) -> Vec<u32> {
        let mut out = self.pick(chosen, range, descending);
        out.retain(|item| catalog.is_same(*item, self.version));
        out
    }

    /// Where each item of this list is now, if it still exists.
    fn tracker(&self, catalog: &Catalog) -> impl Fn(u32) -> Option<u32> {
        let renamed: HashMap<u32, u32> = catalog.renamed_since(self.version).collect();
        move |item: u32| {
            if catalog.is_same(item, self.version) {
                Some(item)
            } else {
                renamed.get(&item).copied()
            }
        }
    }

    /// Where what was selected in this one ended up in the list `new`. What was renamed stays selected, and what vanished from the disk or left the search stays out.
    fn follow(
        &self,
        catalog: &Catalog,
        new: &Found,
        old: &Selection,
        descending: bool,
    ) -> Selection {
        let now = self.tracker(catalog);
        let mut wanted = vec![0u64; catalog.numbers() / 64 + 1];
        let all = 0..old.items.len() as usize;
        let items = self.pick(&old.items, all, descending);
        for item in items.into_iter().filter_map(&now) {
            let at = catalog.number(item);
            wanted[at / 64] |= 1 << (at & 63);
        }
        let item_at = |at: Option<u32>| {
            let at = at? as usize;
            now(*self.page(at..at + 1, descending).first()?)
        };
        let (focus, anchor) = (item_at(old.focus), item_at(old.anchor));
        let mut out = Selection::default();
        for first in (0..new.len()).step_by(STRETCH) {
            let items = new.page(first..first + STRETCH, descending);
            for (at, item) in (first as u32..).zip(items) {
                let number = catalog.number(item);
                if wanted[number / 64] >> (number & 63) & 1 == 1 {
                    out.items.push(at);
                }
                if focus == Some(item) {
                    out.focus = Some(at);
                }
                if anchor == Some(item) {
                    out.anchor = Some(at);
                }
            }
        }
        if out.items.ranges().len() > MAX_RANGES {
            return Selection::default();
        }
        out
    }
}

/// How many items are gone through at a time, so as not to copy the whole list.
const STRETCH: usize = 1 << 14;

/// The folders where a user can't see anything, in the catalog's numbering.
#[derive(Default)]
struct Shut {
    /// Which catalog this answer is from, and from when in it.
    at: Option<(u64, u64)>,
    folders: Vec<usize>,
    /// Whether the permissions with each number, by volume, let this user see what is in a folder. What a number means never changes.
    known: HashMap<(u8, u32), bool>,
}

/// How many folders are asked about at a time, so their paths don't fill the memory.
const ASKED: usize = 4096;

impl Shut {
    /// Asks again only after some folder has changed. Returns whether the answer is different.
    fn update(&mut self, catalog: &Catalog, epoch: u64, gate: Option<&Gate>) -> bool {
        let now = Some((epoch, catalog.fences()));
        if self.at == now {
            return false;
        }
        if self.at.is_none_or(|(old, _)| old != epoch) {
            // The volumes may be others.
            self.known.clear();
        }
        let mut out = catalog.trashes();
        if let Some(gate) = gate {
            let place = |folder: u32, guard| Place {
                path: catalog.path(folder),
                guard,
            };
            for some in catalog.shut_folders().chunks(ASKED) {
                let places: Vec<Place> = some.iter().map(|folder| place(*folder, 0)).collect();
                let all = some.iter().zip(gate(&places));
                let closed = all.filter(|(_, is_open)| *is_open != Some(true));
                out.extend(closed.map(|(folder, _)| *folder));
            }
            out.extend(self.behind_guards(catalog, gate, place));
        }
        let folders = catalog.outermost(&out);
        self.at = now;
        std::mem::replace(&mut self.folders, folders) != self.folders
    }

    /// The folders whose permissions keep this user out.
    fn behind_guards(
        &mut self,
        catalog: &Catalog,
        gate: &Gate,
        place: impl Fn(u32, u32) -> Place,
    ) -> Vec<u32> {
        let known = &self.known;
        let (closed, mut unknown) =
            catalog.guarded(|volume, guard| known.get(&(volume, guard)).copied());
        if unknown.is_empty() {
            return closed;
        }
        // One of the folders is enough to know, and the others are there for when it vanished or changed in the meantime.
        while !unknown.is_empty() {
            unknown.retain_mut(|these| !these.some.is_empty());
            let next = unknown
                .iter_mut()
                .map(|these| (these.some.remove(0), these.guard));
            let places: Vec<Place> = next.map(|(folder, guard)| place(folder, guard)).collect();
            let mut answers = gate(&places).into_iter();
            unknown.retain(|these| match answers.next().flatten() {
                Some(is_open) => {
                    self.known.insert((these.volume, these.guard), is_open);
                    false
                }
                None => true,
            });
        }
        let is_open = |volume, guard| Some(self.known.get(&(volume, guard)) == Some(&true));
        catalog.guarded(is_open).0
    }
}

/// The search in progress of a window.
#[derive(Default)]
struct Session {
    search: Search,
    found: Option<Found>,
    /// The list the window still has on screen, when there is already a newer one. The positions it gives are from this one.
    older: Option<Found>,
    /// What is selected, in the positions of `found`.
    selection: Selection,
    /// Who is asking.
    owner: Option<u64>,
    /// What says what they can't see, and the last answer.
    gate: Option<Gate>,
    shut: Shut,
    parcel: Option<Parcel>,
    /// The positions the window has already dictated and that don't hold yet.
    draft: Draft,
    /// Whether this window counts in `Engine::choosing`.
    is_choosing: bool,
    bell: Arc<Bell>,
}

impl Session {
    /// The list with this number, if it is still stored. The one a dictated list came from also is.
    fn held(&self, number: u64) -> Option<&Found> {
        let lists = [&self.found, &self.older].into_iter().flatten();
        let bases = lists.clone().filter_map(|f| Some(&*f.kept.as_ref()?.base));
        lists.chain(bases).find(|f| f.number == number)
    }

    fn choose<S: Source>(&mut self, engine: &Engine<S>, selection: Selection) {
        self.selection = selection;
        // Whoever is in the middle of reading files one by one would also lose everything with the numbering changed.
        let kept = self.found.as_ref().and_then(|f| f.kept.as_ref());
        let is = self.selection.items.len() > 1 || kept.is_some_and(|kept| !kept.is_over);
        let was = std::mem::replace(&mut self.is_choosing, is);
        if is && !was {
            engine.choosing.fetch_add(1, Ordering::Relaxed);
        } else if was && !is {
            engine.choosing.fetch_sub(1, Ordering::Relaxed);
        }
    }

    fn answer<S: Source>(&mut self, engine: &Engine<S>, request: Request) -> Reply {
        match (request.ask, self.owner) {
            // On Linux the index is a single tree, and someone's network folder wouldn't fit in it.
            (Ask::Shared { .. } | Ask::Share { .. }, _) if cfg!(unix) => Reply::Gone,
            (Ask::Shared { .. } | Ask::Share { .. }, None) => Reply::Gone,
            (
                Ask::Shared {
                    folders,
                    is_hurried,
                },
                Some(owner),
            ) => engine.share(owner, &folders, is_hurried),
            (
                Ask::Share {
                    folder,
                    bytes,
                    is_first,
                    is_last,
                    cost,
                },
                Some(owner),
            ) => {
                if is_first {
                    self.parcel = None;
                    self.parcel = Parcel::start(&engine.receiving);
                    if self.parcel.is_none() {
                        return Reply::Busy;
                    }
                }
                let Some(mut parcel) = self.parcel.take() else {
                    return Reply::Gone;
                };
                if parcel.bytes.len() + bytes.len() > LARGEST * 2 {
                    return Reply::Gone;
                }
                parcel.bytes.extend(bytes);
                if !is_last {
                    self.parcel = Some(parcel);
                    return Reply::Done;
                }
                let bytes = std::mem::take(&mut parcel.bytes);
                let cost = Duration::from_millis(cost.into());
                Listing::from_bytes(bytes).map_or(Reply::Gone, |listing| {
                    engine.receive(owner, folder_code(&folder), listing, cost)
                })
            }
            (Ask::Keep(keep), _) => {
                self.keep(engine, keep, request.list, request.first, request.count)
            }
            (Ask::News, _) => self.news(engine, request.list),
            (ask, _) => self.show(engine, Request { ask, ..request }),
        }
    }

    /// Answers a request about the list that is on screen.
    fn show<S: Source>(&mut self, engine: &Engine<S>, request: Request) -> Reply {
        let descending = self.search.descending;
        let first = request.first as usize;
        let count = request.count.min(MAX_ROWS) as usize;
        let range = first..first.saturating_add(count);

        self.bell.arm();
        let mut state = engine.lock();
        state.follow(engine, true);
        let epoch = state.epoch;
        for list in [&mut self.found, &mut self.older] {
            if state.catalog.is_none() || list.as_ref().is_some_and(|f| f.epoch != epoch) {
                *list = None;
            }
        }
        let Some(catalog) = &state.catalog else {
            if let Ask::Search(search) = request.ask {
                self.search = search;
            }
            engine.hurry();
            return Reply::Busy;
        };

        let is_refresh = matches!(request.ask, Ask::Refresh(_));
        let (mut before, mut asked) = (None, None);
        let mut selection = Selection::default();
        match request.ask {
            Ask::Search(search) => {
                let last = std::mem::replace(&mut self.search, search);
                before = self.found.take().map(|found| (last, found));
                self.older = None;
                self.draft = Draft::default();
            }
            Ask::Refresh(given) => selection = given,
            Ask::Rows => {
                // Whoever is scrolling the list needs the positions to stay the same, even if the disk has already changed.
                if let Some(found) = self.held(request.list) {
                    return self.reply(catalog, found, range, &Selection::default(), 0);
                }
            }
            Ask::Take(chosen) => {
                let Some(found) = self.held(request.list) else {
                    return Reply::Gone;
                };
                let items = found.take(catalog, &chosen, range, descending);
                return Reply::Taken(items.into_iter().map(|i| row(catalog, i)).collect());
            }
            Ask::Shared { .. }
            | Ask::Share { .. }
            | Ask::Latest { .. }
            | Ask::Disks
            | Ask::Alter(_)
            | Ask::Keep(_)
            | Ask::News
            | Ask::Listen => return Reply::Gone,
        }

        let is_other = self.shut.update(catalog, epoch, self.gate.as_ref());
        let is_current = !is_other
            && self
                .found
                .as_ref()
                .is_some_and(|f| f.is_current(catalog.version(), calendar::today()));
        let is_shown = |f: &Option<Found>| f.as_ref().is_some_and(|f| f.number == request.list);
        // The window already shows the new list, and a full sort is heavy.
        if is_refresh && is_shown(&self.found) {
            self.older = None;
        }
        if is_refresh && is_current && is_shown(&self.found) && selection == self.selection {
            return Reply::Same;
        }
        if !is_current {
            let before = before.filter(|_| !is_other);
            let (mut new, query) = self.run(catalog, epoch, engine.number(), before);
            asked = Some(query);
            if let Some(old) = &self.found {
                new.repeats(old);
                let now = state.source.as_ref().map_or(0, Source::now);
                new = old.again(catalog, new, engine.number(), now, descending);
            }
            let old = self.found.replace(new);
            if is_shown(&old) {
                self.older = old;
            }
            engine.has_leftover.store(true, Ordering::Relaxed);
        }
        let Some(found) = &self.found else {
            return Reply::Busy;
        };
        self.bell.show(found.number, asked, found.at + found.rest());
        let had_choice = !selection.items.is_empty();
        if found.number != request.list {
            selection = match self.held(request.list) {
                Some(older) => older.follow(catalog, found, &selection, self.search.descending),
                None => Selection::default(),
            };
        }
        let chosen = selection.items.len() as usize;
        let chosen_space = if chosen < 2 {
            0
        } else if chosen == found.len() {
            found.space
        } else {
            let descending = self.search.descending;
            catalog.space_of(&found.take(catalog, &selection.items, 0..chosen, descending))
        };
        let reply = self.reply(catalog, found, range, &selection, chosen_space);
        // With nothing selected, keeping a whole sort just in case is not worth the memory.
        let is_light = matches!(
            self.older,
            Some(Found {
                list: List::Named(_),
                ..
            })
        );
        if !is_shown(&self.older) || (!had_choice && !is_light) {
            self.older = None;
        }
        self.choose(engine, selection);
        reply
    }

    fn reply(
        &self,
        catalog: &Catalog,
        found: &Found,
        range: Range<usize>,
        selection: &Selection,
        chosen_space: u64,
    ) -> Reply {
        let first = range.start as u32;
        let show = |item: u32| {
            let is_other =
                Catalog::as_recent(item).is_some() && !catalog.is_same(item, found.version);
            // The place now belongs to another file, and showing its name here would be a lie.
            if is_other {
                Row::default()
            } else {
                row(catalog, item)
            }
        };
        let items = found.page(range, self.search.descending);
        let results = Results {
            list: found.number,
            total: found.len() as u32,
            space: found.space,
            selection: selection.clone(),
            chosen_space,
            first,
            rows: items.into_iter().map(show).collect(),
        };
        match &found.kept {
            Some(kept) => Reply::Kept(results, kept.has_news()),
            None => Reply::Results(results),
        }
    }

    /// Other people's network folders, or all of them if the search is only on this computer. They were the ones who read them, with their own permission.
    fn not_mine(&self, catalog: &Catalog, search: &Search) -> Vec<usize> {
        let is_mine = |owner| Some(owner) == self.owner && !search.is_local;
        let volumes = catalog.volumes().iter();
        let others = volumes.filter(|v| v.sharing().is_some_and(|s| !is_mine(s.0)));
        others.map(|v| v.root as usize).collect()
    }

    fn query(&self, catalog: &Catalog, search: &Search, calendar: &Calendar) -> Query {
        Query::read_as(&search.text, search.manners, calendar)
            .only(search.kind)
            .without(&search.without)
            .hiding(self.not_mine(catalog, search))
            .shutting(&self.shut.folders)
    }

    /// `before` is the search that was in the window until now, which almost always is this one without the last letter.
    fn run(
        &self,
        catalog: &Catalog,
        epoch: u64,
        number: u64,
        before: Option<(Search, Found)>,
    ) -> (Found, Query) {
        let start = Instant::now();
        let calendar = Calendar::now(self.search.habits);
        let query = self.query(catalog, &self.search, &calendar);
        let before = before.filter(|(_, found)| found.version == catalog.version());
        let is_short = before.is_some();
        let hits = match &before {
            Some((
                search,
                Found {
                    list: List::Named(hits),
                    kept: None,
                    ..
                },
            )) => {
                let old = self.query(catalog, search, &calendar);
                catalog.search_after(&query, &old, hits)
            }
            _ => catalog.search(&query),
        };
        drop(before);
        let (len, most) = (hits.len(), query.most().unwrap_or(usize::MAX));
        // The ones that stay are the first the user would see, and in reverse order they are at the end.
        let kept = if self.search.descending {
            len.saturating_sub(most)..len
        } else {
            0..len.min(most)
        };
        let is_cut = kept.len() < len;
        let mut space = if is_cut { 0 } else { catalog.space(&hits) };
        let list = match self.search.order {
            Order::Name if !is_cut => List::Named(hits),
            Order::Name => List::Sorted(hits.page(kept)),
            order => {
                let mut items = catalog.sorted(&hits, order);
                if is_cut {
                    items = items[kept].to_vec();
                }
                List::Sorted(items)
            }
        };
        if let List::Sorted(items) = &list
            && is_cut
        {
            space = catalog.space_of(items);
        }
        let found = Found {
            number,
            list,
            space,
            epoch,
            version: catalog.version(),
            at: Instant::now(),
            cost: start.elapsed(),
            is_short,
            is_rolling: query.is_rolling(),
            day: query.has_date().then_some(calendar.today),
            kept: None,
        };
        (found, query)
    }
}

/// Makes whoever is hearing the disks stop, and lets go of them. One that is between hearing and hearing again only notices on the next try.
#[cfg(windows)]
fn hush(ears: &mut Vec<(u32, JoinHandle<()>)>) {
    for _ in 0..50 {
        ears.retain(|(_, thread)| !thread.is_finished());
        if ears.is_empty() {
            break;
        }
        ears.iter()
            .for_each(|(_, thread)| crate::volume::interrupt(thread));
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Whoever is hearing sees within a second that there is no window, and nothing depends on it stopping sooner: it holds no disk.
#[cfg(unix)]
fn hush(ears: &mut Vec<(u32, JoinHandle<()>)>) {
    ears.retain(|(_, thread)| !thread.is_finished());
}

fn row(catalog: &Catalog, item: u32) -> Row {
    let data = catalog.facts(item);
    let parent = catalog.parent(item);
    let mut name = Vec::new();
    catalog.read_name(item, &mut name);
    Row {
        is_dir: catalog.is_dir(item),
        size: data.size,
        modified: data.modified,
        created: data.created,
        accessed: data.accessed,
        seen: data.seen,
        attributes: data.attributes & KEPT,
        name,
        folder: if parent == item {
            Vec::new()
        } else {
            catalog.path(parent)
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn date_search_does_not_cross_midnight() {
        let found = |day| Found {
            number: 1,
            list: List::Sorted(Vec::new()),
            space: 0,
            epoch: 0,
            version: 7,
            at: Instant::now(),
            cost: Duration::ZERO,
            is_short: false,
            day,
            is_rolling: false,
            kept: None,
        };
        assert!(found(Some(100)).is_current(7, 100));
        assert!(!found(Some(100)).is_current(7, 101));
        assert!(!found(Some(100)).is_current(8, 100));
        // With no date in the search, only the disk matters.
        assert!(found(None).is_current(7, 101));

        // The last two hours are different ones shortly, but not at every request from the window.
        let mut last = found(Some(100));
        last.is_rolling = true;
        assert!(last.is_current(7, 100));
        last.at -= CLOCK_REST;
        assert!(!last.is_current(7, 100));
        last.cost = CLOCK_REST;
        assert!(last.is_current(7, 100));
        last.is_rolling = false;
        assert!(last.is_current(7, 100));
    }

    #[test]
    fn slow_first_time_does_not_set_the_rest() {
        let found = |cost, is_short| Found {
            number: 1,
            list: List::Sorted(Vec::new()),
            space: 0,
            epoch: 0,
            version: 7,
            at: Instant::now() - Duration::from_millis(300),
            cost: Duration::from_millis(cost),
            is_short,
            day: None,
            is_rolling: false,
            kept: None,
        };
        let is_current = |cost, old| {
            let mut new = found(cost, false);
            new.repeats(&old);
            new.is_current(8, 100)
        };
        // Alone it would rest for a second and a half.
        assert!(found(75, false).is_current(8, 100));
        assert!(!is_current(75, found(5, false)));
        assert!(!is_current(5, found(75, false)));
        assert!(is_current(75, found(40, false)));
        // What the letter before had already found cost almost nothing, and says nothing of the whole search.
        assert!(is_current(75, found(1, true)));
    }
}
