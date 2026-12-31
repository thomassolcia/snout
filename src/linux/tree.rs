//! Where the Linux service gets its items from: a single tree, with all the mounted disks inside it.
//!
//! While the service is stopped, no one keeps the notifications. So when it comes back, the old index already answers searches while the whole disk is compared with it. The same goes for a folder where a disk has just been mounted and for filesystems that send no notifications, which are compared from time to time.

use super::diary::Diary;
use super::mounts::{escaped, is_within, lines, number};
use super::trail::{Disk, Note, Trail, build};
use super::walk::{Over, Walk};
use crate::calendar;
use crate::catalog::Catalog;
use crate::changes::Latest;
use crate::index::VolumeInfo;
use crate::protocol::{Alter, DiskInfo, Standing};
use crate::server::{Hear, Reading, Source};
use crate::slash::BYTE;
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long a query may take. Whoever is typing is waiting for it, and what is left over goes to the next one.
const SHORT: Duration = Duration::from_millis(15);
const LONG: Duration = Duration::from_millis(50);
/// Interval between two queries while there is still work to do. That is when searches get in.
const BREATH: Duration = Duration::from_millis(5);
/// With some window open and with none. Until they are read, the notifications take up the system's memory.
const WATCHED: Duration = Duration::from_secs(1);
const IDLE: Duration = Duration::from_secs(5);
/// Rest for the disks that send no notifications.
const REST: Duration = Duration::from_secs(45);

/// The numbers the system gives for a disk that is not here and for one that cannot be taken out now.
pub const NOT_HERE: i32 = 19;
pub const IN_USE: i32 = 16;

/// The notifications the system had stored.
#[derive(Debug, PartialEq)]
pub enum Mail {
    Empty,
    Some,
    /// Some were lost, and no one knows what changed.
    Lost,
}

/// When this folder was created, if it is on the disk.
fn created(disk: &mut impl Disk, folder: &[u8]) -> Option<u32> {
    let fact = disk.stat(folder).ok().flatten();
    fact.filter(|fact| fact.is_dir)
        .map(|fact| fact.data.created)
}

/// What is asked of the system besides looking at files.
pub trait System: Disk + Send {
    /// The folders where something was mounted or unmounted since the last time it was asked.
    fn turned(&mut self) -> io::Result<Vec<Vec<u8>>>;

    /// The disks that do not say when something changes on them.
    fn silent(&self) -> Vec<Vec<u8>>;

    /// Where each disk is mounted, and whether it goes into the search.
    fn disks(&self) -> Vec<(Vec<u8>, bool)>;

    /// The disks of these folders no longer go in. What that changes comes with the next question.
    fn leave_out(&mut self, points: &[Vec<u8>]);

    /// Brings part of the notifications, in the order they were sent. They stay valid until the next call.
    fn mail(&mut self, notes: &mut Vec<Note>) -> io::Result<Mail>;

    /// Starts reading everything under a folder. With `is_quiet`, only when no one else needs the disk.
    fn walk(&mut self, path: Vec<u8>, is_quiet: bool) -> io::Result<Walk>;

    /// Whoever waits for the next notification without taking it from [`System::mail`].
    fn ear(&self) -> Option<Box<dyn Hear>> {
        None
    }

    /// Lets go of what was left open. A disk with any folder open cannot be ejected.
    fn let_go(&mut self) {}
}

pub struct Tree<S> {
    system: S,
    trail: Trail,
    walk: Option<(Walk, Vec<u8>)>,
    /// When each disk that sends no notifications was read.
    readings: HashMap<Vec<u8>, Reading>,
    /// The index is from before this service started, or notifications were lost.
    is_stale: bool,
    /// What to compare in the coming catalog, because the numbering changed midway.
    left: Vec<Vec<u8>>,
    /// Folders the first read could not read.
    unread: Vec<Vec<u8>>,
    is_behind: bool,
    /// Where the diary waits for the service to come back.
    diary: Option<PathBuf>,
    /// The disks the administrator took out, including those not mounted now, and where that is kept.
    out: Vec<Vec<u8>>,
    out_path: Option<PathBuf>,
    /// The disks that have arrived and have not been read yet.
    fresh: Vec<Vec<u8>>,
    /// The whole index is being compared with the disks.
    is_checking: bool,
    log: fn(&str),
}

impl<S: System> Tree<S> {
    pub fn new(system: S, log: fn(&str)) -> Self {
        Self {
            system,
            trail: Trail::default(),
            walk: None,
            readings: HashMap::new(),
            is_stale: true,
            left: Vec::new(),
            unread: Vec::new(),
            is_behind: true,
            diary: None,
            out: Vec::new(),
            out_path: None,
            fresh: Vec::new(),
            is_checking: false,
            log,
        }
    }

    /// Continues the diary kept in this file, and saves it again when the service stops.
    pub fn with_diary(mut self, path: PathBuf) -> Self {
        let raw = std::fs::read(&path).unwrap_or_default();
        let diary = Diary::read(&raw, |folder| created(&mut self.system, folder));
        self.trail.diary = diary.unwrap_or_default();
        self.diary = Some(path);
        self
    }

    /// Leaves out the disks written in this file, and saves in it the ones the administrator takes out.
    pub fn with_left_out(mut self, path: PathBuf) -> Self {
        self.out = lines(&std::fs::read(&path).unwrap_or_default());
        self.system.leave_out(&self.out);
        self.out_path = Some(path);
        self
    }

    fn keep_out(&mut self, out: Vec<Vec<u8>>) -> io::Result<()> {
        if let Some(path) = &self.out_path {
            let text: Vec<Vec<u8>> = out.iter().map(|point| escaped(point)).collect();
            let new = path.with_extension("new");
            std::fs::write(&new, text.join(&b'\n'))?;
            std::fs::rename(new, path)?;
        }
        self.system.leave_out(&out);
        self.out = out;
        self.is_behind = true;
        Ok(())
    }

    fn drop_all(&mut self) {
        self.trail.forget();
        self.fresh.clear();
        self.is_checking = false;
        (self.walk, self.is_stale) = (None, false);
        self.left.clear();
        self.unread.clear();
    }

    fn note_reading(&mut self, path: &[u8], cost: Duration) {
        for point in self.system.silent() {
            if is_within(&point, path) {
                self.readings.insert(point, Reading::done(cost));
            }
        }
    }

    /// Applies the notifications that were waiting. Returns `true` if any are left.
    fn read_mail(&mut self, catalog: &mut Catalog, until: Instant, now: u32) -> io::Result<bool> {
        let mut result = Ok(());
        let mut notes = Vec::new();
        loop {
            notes.clear();
            match self.system.mail(&mut notes)? {
                Mail::Empty => return result.map(|()| false),
                Mail::Lost => {
                    (self.log)("some notices were lost, comparing everything again");
                    self.is_stale = true;
                    return result.map(|()| true);
                }
                Mail::Some => {}
            }
            let it = self.trail.take(catalog, &mut self.system, &notes, now);
            result = result.and(it);
            if Instant::now() >= until {
                return result.map(|()| true);
            }
        }
    }

    /// Compares with the index what has already been read from the disk, and starts another read if needed.
    fn audit(&mut self, catalog: &mut Catalog, until: Instant, now: u32) -> io::Result<()> {
        if self.walk.is_none() {
            let Some(path) = self.trail.start_audit(catalog, &mut self.system, now) else {
                return Ok(());
            };
            match self.system.walk(path.clone(), true) {
                Ok(walk) => self.walk = Some((walk, path)),
                Err(e) => {
                    self.trail.end_audit();
                    self.trail.want(catalog, &path);
                    return Err(e);
                }
            }
        }
        let mut result = Ok(());
        while let Some((walk, path)) = &self.walk {
            match walk.try_next() {
                Ok(Some(chunk)) => {
                    let it = self.trail.check(catalog, &mut self.system, &chunk, now);
                    result = result.and(it);
                }
                Ok(None) => break,
                Err(Over) => {
                    let (path, cost) = (path.clone(), walk.started().elapsed());
                    if path == [BYTE] {
                        (self.log)(&format!("index compared with the disks in {cost:.1?}"));
                        self.is_checking = false;
                    }
                    self.walk = None;
                    self.trail.end_audit();
                    self.note_reading(&path, cost);
                }
            }
            if Instant::now() >= until {
                break;
            }
        }
        result
    }

    /// What a query does. Whatever goes wrong on one disk does not stop the rest.
    fn catch_up(
        &mut self,
        catalog: &mut Catalog,
        is_watched: bool,
        until: Instant,
    ) -> io::Result<()> {
        let now = calendar::now() as u32;
        // Asking also requests the notifications of the disks that have arrived, and that comes before any read of them.
        let mut turned = self.system.turned().inspect_err(|_| self.is_stale = true)?;
        if self.is_stale {
            self.drop_all();
            self.trail.want(catalog, &[BYTE]);
            self.is_checking = true;
            // The comparison goes through every disk, and the ones already in the index do not need to be read from scratch.
            turned.clear();
        }
        self.trail.doubt(catalog, &std::mem::take(&mut self.unread));
        for path in std::mem::take(&mut self.left) {
            self.trail.want(catalog, &path);
        }
        let mut result = Ok(());
        for path in &turned {
            if path == &[BYTE] {
                // The root is not a folder inside another, and what changed in it only shows up by comparing everything.
                self.trail.want(catalog, path);
                self.is_checking = true;
            }
            let it = self.trail.visit(catalog, &mut self.system, path, now);
            result = result.and(it);
        }
        self.fresh.append(&mut turned);
        if is_watched && self.walk.is_none() && !self.trail.is_waiting() {
            let is_due = |point: &Vec<u8>| {
                let read = self.readings.get(point);
                read.is_none_or(|read| read.is_old(REST, false))
            };
            if let Some(point) = self.system.silent().into_iter().find(is_due) {
                self.trail.want(catalog, &point);
            }
        }
        self.trail.read_new(catalog, &mut self.system, until, now);
        let mail = self.read_mail(catalog, until, now);
        self.is_behind = *mail.as_ref().unwrap_or(&false);
        // The notifications may have brought new folders. Leaving them for the next query would make the search that asked for this one answer without what is in them.
        if !self.is_behind {
            self.trail.read_new(catalog, &mut self.system, until, now);
        }
        if !self.trail.is_behind() {
            self.fresh.clear();
        }
        let audit = self.audit(catalog, until, now);
        self.is_behind |= self.is_stale
            || self.walk.is_some()
            || self.trail.is_behind()
            || (self.trail.is_waiting() && audit.is_ok());
        result.and(mail.map(drop)).and(audit)
    }
}

impl<S: System> Source for Tree<S> {
    fn scan(&mut self, index: &Path) -> io::Result<()> {
        self.drop_all();
        // The notifications are already being kept, and they tell whatever changes during the read.
        self.system.turned()?;
        let mut walk = self.system.walk(vec![BYTE], false)?;
        self.unread = build(&mut walk, VolumeInfo::default(), index)?;
        self.note_reading(&[BYTE], walk.started().elapsed());
        self.is_behind = true;
        Ok(())
    }

    fn follow(&mut self, catalog: &mut Catalog, is_watched: bool) -> io::Result<bool> {
        let volumes = catalog.volumes();
        if volumes.len() != 1 || volumes[0].letter != 0 {
            return Ok(false);
        }
        let until = Instant::now() + if is_watched { SHORT } else { LONG };
        let result = self.catch_up(catalog, is_watched, until);
        self.system.let_go();
        result.map(|()| true)
    }

    fn pause(&self, is_idle: bool) -> Duration {
        match (self.is_behind, is_idle) {
            (true, _) => BREATH,
            (false, true) => IDLE,
            (false, false) => WATCHED,
        }
    }

    fn is_reading(&self) -> bool {
        self.walk.is_some()
    }

    fn leave(&mut self, catalog: &Catalog) {
        self.walk = None;
        self.left.extend(self.trail.leave(catalog));
        self.is_behind = true;
    }

    fn disks(&self, catalog: Option<&Catalog>) -> Vec<DiskInfo> {
        let silent = self.system.silent();
        let standing = |point: &Vec<u8>, is_in| match catalog {
            _ if !is_in => Standing::Out,
            Some(catalog) if !self.is_checking && !self.fresh.contains(point) => {
                match catalog.folder_of(point) {
                    Some(_) => Standing::Ready,
                    None => Standing::Closed,
                }
            }
            _ => Standing::Reading,
        };
        let mut disks = self.system.disks();
        disks.sort_unstable();
        let about = |(point, is_in): &(Vec<u8>, bool)| DiskInfo {
            letter: '\0',
            serial: number(point),
            has_journal: !silent.contains(point),
            standing: standing(point, *is_in),
        };
        disks.iter().map(about).collect()
    }

    fn alter(&mut self, alter: Alter) -> io::Result<()> {
        let mut out = self.out.clone();
        match alter {
            Alter::LeaveOut(serial) => {
                let refuse = |code| Err(io::Error::from_raw_os_error(code));
                let mut disks = self.system.disks();
                disks.retain(|(_, is_in)| *is_in);
                let this = disks.iter().find(|(point, _)| number(point) == serial);
                let Some((point, _)) = this else {
                    return refuse(NOT_HERE);
                };
                // With no disk at all there would be nothing left to search.
                if disks.len() == 1 {
                    return refuse(IN_USE);
                }
                out.push(point.clone());
            }
            Alter::TakeIn(serial) => out.retain(|point| number(point) != serial),
            Alter::Again => {
                self.is_stale = true;
                self.is_checking = true;
                self.is_behind = true;
                return Ok(());
            }
        }
        self.keep_out(out)
    }

    fn latest(&mut self, _: &Catalog) -> Latest {
        self.trail.diary.latest()
    }

    fn told(&mut self) -> Vec<(u32, Vec<u8>)> {
        std::mem::take(&mut self.trail.told)
    }

    fn can_hear(&self) -> bool {
        true
    }

    /// The queue is the same for all the disks.
    fn ears(&self, heard: &[u32]) -> Vec<(u32, Box<dyn Hear>)> {
        let ear = heard.is_empty().then(|| self.system.ear()).flatten();
        ear.map(|ear| (0, ear)).into_iter().collect()
    }

    fn end(&mut self) {
        let Some(path) = &self.diary else { return };
        let diary = &self.trail.diary;
        let raw = diary.write(|folder| created(&mut self.system, folder));
        if let Err(e) = std::fs::write(path, raw) {
            (self.log)(&format!("could not keep the latest changes: {e}"));
        }
    }

    fn lose(&mut self) {
        self.is_stale = true;
        self.is_behind = true;
    }
}

#[cfg(test)]
mod tests;
