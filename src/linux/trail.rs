//! The path from the Linux notifications to the catalog.
//!
//! The system tells which folder something changed in and under what name, and the answer comes late: by the time it is read, the folder may have another name or not even exist. So a notification only says where to look, and what goes into the catalog is what the disk answers right then. A folder that has just appeared is read whole, because what was put in it before that sent no notification at all.

#[cfg(test)]
pub(in crate::linux) mod tests;

use super::diary::{self, Diary};
use crate::build::{Builder, Data, Entry, Moment};
use crate::catalog::{Catalog, Children, Fact};
use crate::index::VolumeInfo;
use crate::listing::Listing;
use crate::slash::BYTE;
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::Path;
use std::time::Instant;

/// The name the system uses for the folder itself.
const ITSELF: &[u8] = b".";
/// How many names are kept for whoever is waiting for one. Past this it is a flood, and the window finds out on its own a second later.
const MOST_TOLD: usize = 1000;
/// How many times to look again for a folder that moves while it is being looked at.
const TRIES: usize = 4;

/// The folder of a notification, as the system knows it. It stays the same after being renamed.
pub type Key = usize;

/// A name in a folder.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    pub folder: Key,
    pub name: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Note {
    /// Something changed. With `is_other`, what is there may be something else with the same name.
    Touched {
        spot: Spot,
        is_other: bool,
    },
    Renamed {
        from: Spot,
        to: Spot,
    },
}

/// The disk, as it is now.
pub trait Disk {
    /// Where the folder of a notification is. `None` if it no longer exists.
    fn path(&mut self, folder: Key) -> Option<Vec<u8>>;

    /// `None` if there is nothing at this path. An error means it could not be found out.
    fn stat(&mut self, path: &[u8]) -> io::Result<Option<Fact>>;

    /// The state of a folder and what is in it, both from the same folder even if the name passes to another in the meantime. One that was left out of the search has nothing.
    fn list(&mut self, path: &[u8]) -> io::Result<(Fact, Listing)>;

    /// A folder and the names in it, as they are written, if `foto` and `Foto` are the same to its disk. `None` on the others, where [`Disk::stat`] already answers only to this exact name.
    fn spelled(&mut self, path: &[u8]) -> io::Result<Option<(Fact, HashSet<Vec<u8>>)>>;

    /// Whether this path is inside a place that is left out of the search.
    fn is_left_out(&self, path: &[u8]) -> bool;
}

/// A folder read by whoever is walking the disk. The folders in it get consecutive numbers, starting at `first`, and each one arrives after the one it is in.
#[derive(Debug, PartialEq)]
pub struct Chunk {
    pub number: u32,
    pub first: u32,
    pub path: Vec<u8>,
    /// `None` if it could not be read.
    pub read: Option<(Fact, Listing)>,
}

impl Chunk {
    fn folders(&self) -> usize {
        let items = self.read.iter().flat_map(|read| read.1.items());
        items.filter(|item| item.is_dir).count()
    }
}

/// Where the folder of a notification is.
enum Place {
    /// No longer exists.
    Gone,
    /// The disk says it is where the catalog has another one, or none. Another notification will explain that.
    Elsewhere,
    Here(Vec<u8>, u32),
}

/// The path as the system understands it. In the catalog the root's path is empty.
fn whole(path: Vec<u8>) -> Vec<u8> {
    if path.is_empty() { vec![BYTE] } else { path }
}

/// A read of the disk being compared with the index.
struct Audit {
    known: Children,
    /// The number each folder has in the read → which one it is in the catalog.
    places: Vec<Option<u32>>,
}

/// The new folders that have not been read yet, in the order they arrived.
#[derive(Default)]
struct Todo {
    stack: Vec<u32>,
    all: HashSet<u32>,
    /// The ones that were already on the disk and only now entered the catalog. What is in them is not new.
    old: HashSet<u32>,
}

impl Todo {
    fn push(&mut self, folder: u32) {
        if self.all.insert(folder) {
            self.stack.push(folder);
        }
    }

    /// The next one, and whether it was already on the disk.
    fn pop(&mut self) -> Option<(u32, bool)> {
        let folder = self.stack.pop()?;
        self.all.remove(&folder);
        Some((folder, self.old.remove(&folder)))
    }

    fn contains(&self, folder: u32) -> bool {
        self.all.contains(&folder)
    }

    /// Keeps only the first `first` ones and whichever of the others pass.
    fn keep(&mut self, first: usize, is_kept: impl Fn(u32) -> bool) {
        for folder in self.stack.split_off(first) {
            if is_kept(folder) {
                self.stack.push(folder);
            } else {
                self.all.remove(&folder);
                self.old.remove(&folder);
            }
        }
    }
}

/// What is still left to do between one query and the next.
#[derive(Default)]
pub struct Trail {
    todo: Todo,
    audit: Option<Audit>,
    /// Folders that could not be read or compared. It is almost always because they have already been renamed and the notification about that has not arrived yet.
    doubtful: Vec<u32>,
    /// The ones that need to be compared with the disk, with everything in them.
    wanted: Vec<u32>,
    /// What changed last. It only speaks of paths, and stays valid when the numbering changes.
    pub diary: Diary,
    /// The names that changed since someone took them from here, each with its folder.
    pub told: Vec<(u32, Vec<u8>)>,
}

pub fn join(folder: &[u8], name: &[u8]) -> Vec<u8> {
    let mut path = folder.strip_suffix(&[BYTE]).unwrap_or(folder).to_vec();
    path.push(BYTE);
    path.extend_from_slice(name);
    path
}

/// Whether a disk that does not tell uppercase from lowercase sees these two as the same name.
fn is_same(a: &[u8], b: &[u8]) -> bool {
    let lower = |raw| {
        let text = std::str::from_utf8(raw).ok()?;
        Some(text.chars().flat_map(char::to_lowercase))
    };
    let (a, b) = (lower(a), lower(b));
    a.zip(b).is_some_and(|(a, b)| a.eq(b))
}

/// Who has a name in a folder on the disk.
struct Found {
    now: Option<Fact>,
    /// The disk answered for another one, which differs only in case. That is the one the notification is about.
    twin: Option<(Vec<u8>, Fact)>,
}

/// What lasts only one batch of notifications.
struct Batch<'a, D> {
    catalog: &'a mut Catalog,
    disk: &'a mut D,
    now: u32,
    /// Folders read, or still to be read, after the batch arrived. What it says about them has already been seen.
    fresh: HashSet<u32>,
    /// Folders that left.
    gone: Vec<u32>,
    /// Those where something came in or went out, which changes their date.
    changed: HashSet<u32>,
    todo: &'a mut Todo,
    doubtful: &'a mut Vec<u32>,
    wanted: &'a mut Vec<u32>,
    /// The names in each folder, only for disks that do not tell uppercase from lowercase. It holds for the whole batch: whatever changes after the read will still send a notification.
    spelled: HashMap<u32, Option<HashSet<Vec<u8>>>>,
    is_auditing: bool,
    diary: &'a mut Diary,
    told: &'a mut Vec<(u32, Vec<u8>)>,
    /// Whatever is found now changed at an unknown time, or came with a disk that has just been mounted. The catalog needs to know, and the diary does not.
    is_quiet: bool,
}

impl<D: Disk> Batch<'_, D> {
    fn drop_out(&mut self, item: u32) {
        let gone = self.known(item, self.catalog.facts(item).created);
        if gone.is_dir {
            self.gone.push(item);
        }
        self.catalog.drop_out(item);
        if !self.is_quiet {
            self.diary.gone(gone, self.now);
        } else if gone.is_dir {
            self.diary.forget(&gone.path);
        }
    }

    /// This item, as the diary refers to it.
    fn known(&self, item: u32, created: u32) -> diary::Item {
        diary::Item {
            path: self.catalog.path(item),
            is_dir: self.catalog.is_dir(item),
            created,
        }
    }

    fn add(&mut self, folder: u32, name: &[u8], fact: Fact) -> u32 {
        let item = self.catalog.add(folder, name, fact, self.now);
        if fact.is_dir {
            self.todo.push(item);
            self.fresh.insert(item);
            if self.is_quiet {
                self.todo.old.insert(item);
            }
        }
        if !self.is_quiet {
            let born = self.known(item, fact.data.created);
            if !self.diary.born(born, self.now) && fact.is_dir {
                self.todo.old.insert(item);
            }
        }
        item
    }

    /// Whoever has a window open may be waiting for this name.
    fn tell(&mut self, folder: u32, name: &[u8]) {
        if !self.is_quiet && self.told.len() < MOST_TOLD {
            self.told.push((folder, name.to_vec()));
        }
    }

    /// Leaves a name the way the disk says it is. Returns who ended up with it.
    fn settle(
        &mut self,
        folder: u32,
        name: &[u8],
        now: Option<Fact>,
        is_other: bool,
    ) -> Option<u32> {
        let old = self.catalog.child(folder, name);
        if old.is_some() || now.is_some() {
            self.tell(folder, name);
        }
        let Some(fact) = now else {
            let old = old?;
            self.changed.insert(folder);
            self.drop_out(old);
            return None;
        };
        if let Some(old) = old {
            // A file that took over another's name only changes size and date. With a folder, what was inside the other one is not in this one.
            let is_it = self.catalog.is_dir(old) == fact.is_dir
                && (!fact.is_dir
                    || self.is_it(old, fact) && (!is_other || self.fresh.contains(&old)));
            if is_it {
                self.catalog.update(old, fact, self.now);
                return Some(old);
            }
            self.drop_out(old);
        }
        self.changed.insert(folder);
        Some(self.add(folder, name, fact))
    }

    /// Whether what is on the disk is this item. The creation date goes along with the item: if it is not the same, what is there now is something else.
    fn is_same_item(&self, item: u32, fact: Fact) -> bool {
        fact.is_dir == self.catalog.is_dir(item)
            && self.catalog.facts(item).created == fact.data.created
    }

    /// Whether the folder on the disk is the same as the one in the catalog. The date it was created goes with it when it is renamed, and two that trade places with each other and were born at the same instant are rare enough.
    fn is_it(&self, item: u32, fact: Fact) -> bool {
        self.is_same_item(item, fact) || fact.is_dir && item == self.catalog.root()
    }

    /// How the disk is at this path. To the search, what was left out does not exist.
    fn look(&mut self, path: &[u8]) -> io::Result<Option<Fact>> {
        if self.disk.is_left_out(path) {
            Ok(None)
        } else {
            self.disk.stat(path)
        }
    }

    /// How the names in this folder are written. `None` if the disk answers only to the exact name, or if it could not be read. `there` is a name the disk has just said exists: if it is not in the stored list, the list is older than it.
    fn names(
        &mut self,
        folder: u32,
        path: &[u8],
        there: Option<&[u8]>,
    ) -> Option<&HashSet<Vec<u8>>> {
        let is_good = self.spelled.get(&folder).is_some_and(|names| {
            let (Some(names), Some(there)) = (names, there) else {
                return true;
            };
            names.contains(there)
        });
        if !is_good {
            let names = match self.disk.spelled(path) {
                Ok(None) => None,
                Ok(Some((own, names))) if self.is_it(folder, own) => Some(names),
                // It moved away in the meantime, and the answer is about another one.
                _ => {
                    self.spelled.remove(&folder);
                    self.doubtful.push(folder);
                    return None;
                }
            };
            self.spelled.insert(folder, names);
        }
        self.spelled[&folder].as_ref()
    }

    /// Looks for a name on the disk, written exactly like this. On a USB stick the question for `Foto` is also answered by `foto`, and believing it would leave both in the catalog.
    fn find(&mut self, folder: u32, path: &[u8], name: &[u8]) -> io::Result<Found> {
        let now = self.look(&join(path, name))?;
        let names = self.names(folder, path, now.map(|_| name));
        let Some(names) = names.filter(|names| !names.contains(name)) else {
            return Ok(Found { now, twin: None });
        };
        let twin = now.and_then(|fact| {
            let twin = names.iter().find(|other| is_same(other, name))?;
            Some((twin.clone(), fact))
        });
        Ok(Found { now: None, twin })
    }

    /// Removes whatever differs from this name only in case and is no longer on the disk. Whoever deleted `foto` may have typed `FOTO`, and that is the name that comes in the notification.
    fn drop_alike(&mut self, folder: u32, name: &[u8]) {
        let Some(Some(names)) = self.spelled.get(&folder) else {
            return;
        };
        let mut all = self.catalog.alike(folder, name);
        all.retain(|(_, other)| other != name && is_same(other, name) && !names.contains(other));
        for (item, _) in all {
            self.changed.insert(folder);
            self.drop_out(item);
        }
    }

    /// The path with the names as they are on disk, up to the first folder the catalog does not have. The system keeps a folder's path as the first person typed it.
    fn proper(&mut self, path: &[u8]) -> Vec<u8> {
        if self.catalog.folder_of(path).is_some() {
            return path.to_vec();
        }
        let mut folder = Some(self.catalog.root());
        let mut here = Vec::new();
        for name in path.split(|b| *b == BYTE).filter(|p| !p.is_empty()) {
            let mut name = name.to_vec();
            if let Some(above) = folder
                && self.catalog.folder_named(above, &name).is_none()
                && let Some(names) = self.names(above, &whole(here.clone()), Some(&name))
                && !names.contains(&name)
                && let Some(twin) = names.iter().find(|other| is_same(other, &name))
            {
                name.clone_from(twin);
            }
            folder = folder.and_then(|above| self.catalog.folder_named(above, &name));
            here.push(BYTE);
            here.extend_from_slice(&name);
        }
        whole(here)
    }

    /// Fixes in the catalog the first folder of this path that is missing from it, is a different one or no longer exists. The rest comes with that folder's read. With `is_other`, the one at the end of the path is a different one even if it looks the same.
    fn bring(&mut self, path: &[u8], is_other: bool) -> io::Result<()> {
        let path = self.proper(path);
        let mut folder = self.catalog.root();
        let mut here = Vec::new();
        for name in path.split(|b| *b == BYTE).filter(|p| !p.is_empty()) {
            if self.fresh.contains(&folder) {
                return Ok(());
            }
            let now = self.find(folder, &whole(here.clone()), name)?.now;
            here.push(BYTE);
            here.extend_from_slice(name);
            let is_other = is_other && here.len() == path.len();
            let known = self.catalog.folder_named(folder, name);
            let known = known.filter(|known| now.is_some_and(|now| self.is_it(*known, now)));
            match known.filter(|_| !is_other) {
                Some(known) => folder = known,
                None => {
                    self.settle(folder, name, now, is_other);
                    return Ok(());
                }
            }
        }
        Ok(())
    }

    fn locate(&mut self, folder: Key) -> io::Result<Place> {
        let Some(path) = self.disk.path(folder) else {
            return Ok(Place::Gone);
        };
        let proper = self.proper(&path);
        let Some(known) = self.catalog.folder_of(&proper) else {
            return Ok(Place::Elsewhere);
        };
        let fact = self.disk.stat(&path)?;
        Ok(match fact.filter(|fact| self.is_it(known, *fact)) {
            Some(_) => Place::Here(path, known),
            None => Place::Elsewhere,
        })
    }

    /// Looks at a name on the disk and fixes the catalog. Returns `false` if the folder is not in the catalog where the disk says it is.
    fn touch(&mut self, spot: &Spot, is_other: bool) -> io::Result<bool> {
        for _ in 0..TRIES {
            let (path, folder) = match self.locate(spot.folder)? {
                // Whoever deleted the folder sent a notification about it too.
                Place::Gone => return Ok(true),
                Place::Elsewhere => return Ok(false),
                Place::Here(path, folder) => (path, folder),
            };
            if self.fresh.contains(&folder) {
                return Ok(true);
            }
            if spot.name == ITSELF {
                self.changed.insert(folder);
                return Ok(true);
            }
            let place = join(&path, &spot.name);
            if self.disk.is_left_out(&place) {
                return Ok(true);
            }
            let found = match self.catalog.child(folder, &spot.name) {
                Some(old) if !is_other => {
                    let now = self.disk.stat(&place)?;
                    // One that only grew keeps the same name, and there is no need to read the folder to know that.
                    if now.is_some_and(|now| self.is_same_item(old, now)) {
                        Found { now, twin: None }
                    } else {
                        self.find(folder, &path, &spot.name)?
                    }
                }
                _ => self.find(folder, &path, &spot.name)?,
            };
            // The folder may have been renamed after the path was read, and then the answer is about another one.
            if self.disk.path(spot.folder).as_ref() != Some(&path) {
                continue;
            }
            self.settle(folder, &spot.name, found.now, is_other);
            self.drop_alike(folder, &spot.name);
            if let Some((twin, fact)) = found.twin {
                self.settle(folder, &twin, Some(fact), is_other);
            }
            if is_other {
                // Something that came in and has already left also changed its date.
                self.changed.insert(folder);
            }
            return Ok(true);
        }
        Ok(false)
    }

    /// Moves an item to the new name without rereading what is in it. `None` if the disk is no longer as the notification says.
    fn carry(&mut self, from: &Spot, to: &Spot) -> io::Result<Option<bool>> {
        let places = (self.locate(from.folder)?, self.locate(to.folder)?);
        let ((from_path, from_folder), (to_path, to_folder)) = match places {
            (Place::Here(a, b), Place::Here(c, d)) => ((a, b), (c, d)),
            (Place::Gone, _) | (_, Place::Gone) => return Ok(None),
            _ => return Ok(Some(false)),
        };
        let Some(item) = self.catalog.child(from_folder, &from.name) else {
            return Ok(None);
        };
        let place = join(&to_path, &to.name);
        let is_free = self.catalog.child(to_folder, &to.name).is_none();
        if !is_free || self.fresh.contains(&to_folder) || self.disk.is_left_out(&place) {
            return Ok(None);
        }
        let old = self.find(from_folder, &from_path, &from.name)?.now;
        let new = self.find(to_folder, &to_path, &to.name)?.now;
        let (None, Some(fact)) = (old, new) else {
            return Ok(None);
        };
        if !self.is_same_item(item, fact) {
            return Ok(None);
        }
        let before = self.catalog.path(item);
        let renamed = self
            .catalog
            .rename(item, to_folder, &to.name, fact, self.now);
        let Some(new) = renamed else {
            return Ok(None);
        };
        let after = self.catalog.path(new);
        self.diary.moved(&before, &after, fact.is_dir, self.now);
        self.tell(from_folder, &from.name);
        self.tell(to_folder, &to.name);
        self.changed.extend([from_folder, to_folder]);
        if self.changed.remove(&item) {
            self.changed.insert(new);
        }
        if fact.is_dir {
            if self.fresh.remove(&item) {
                self.fresh.insert(new);
            }
            if let Some(names) = self.spelled.remove(&item) {
                self.spelled.insert(new, names);
            }
            if self.is_auditing {
                // The read may have passed by one side first and then by the other, without seeing the folder in either.
                self.wanted.push(new);
            }
            // What was missing to find the folders in doubt may have been this.
            self.wanted.append(self.doubtful);
            for folder in self.wanted.iter_mut().filter(|folder| **folder == item) {
                *folder = new;
            }
        }
        Ok(Some(true))
    }

    /// Returns `false` if the folder on either side is not yet where the disk says it is.
    fn follow(&mut self, note: &Note) -> io::Result<bool> {
        match note {
            Note::Touched { spot, is_other } => self.touch(spot, *is_other),
            Note::Renamed { from, to } => match self.carry(from, to)? {
                Some(is_done) => Ok(is_done),
                None => {
                    self.diary.start_pair();
                    let is_done = self.touch_both(from, to);
                    let there = self.diary.is_half().then(|| self.place(to)).flatten();
                    let moved = self.diary.end_pair(there, self.now);
                    let moved = moved.and_then(|path| self.catalog.folder_of(&path));
                    if let Some(folder) = moved.filter(|folder| self.todo.contains(*folder)) {
                        self.todo.old.insert(folder);
                    }
                    is_done
                }
            },
        }
    }

    fn touch_both(&mut self, from: &Spot, to: &Spot) -> io::Result<bool> {
        let is_done = self.touch(from, true)?;
        self.diary.turn_pair();
        Ok(self.touch(to, true)? && is_done)
    }

    /// What is in this place, with the name written as in the catalog, if there is something and it is not left out.
    fn place(&mut self, spot: &Spot) -> Option<diary::Item> {
        let path = self.disk.path(spot.folder)?;
        let proper = self.proper(&path);
        let folder = self.catalog.folder_of(&proper)?;
        let found = self.find(folder, &path, &spot.name).ok()?;
        let (name, fact) = match (found.now, found.twin) {
            (Some(fact), _) => (spot.name.clone(), fact),
            (None, twin) => twin?,
        };
        Some(diary::Item {
            path: join(&self.catalog.path(folder), &name),
            is_dir: fact.is_dir,
            created: fact.data.created,
        })
    }

    fn follow_late(&mut self, note: &Note) -> io::Result<()> {
        let spots = match note {
            Note::Touched { spot, is_other } => vec![(spot, *is_other)],
            Note::Renamed { from, to } => vec![(from, true), (to, true)],
        };
        for (spot, is_other) in spots {
            if !self.touch(spot, is_other)?
                && let Some(path) = self.disk.path(spot.folder)
            {
                self.bring(&path, false)?;
            }
        }
        Ok(())
    }

    /// Compares a folder that was read with the one in the index. `places` receives which folder each one inside it is.
    fn check(
        mut self,
        folder: Option<u32>,
        known: &Children,
        chunk: &Chunk,
        places: &mut [Option<u32>],
    ) -> io::Result<()> {
        let Some(folder) = folder.filter(|folder| self.catalog.is_here(*folder)) else {
            return Ok(());
        };
        if self.todo.contains(folder) {
            // The notifications about it are being set aside, and this read may be older than they are.
            return Ok(());
        }
        let read = chunk.read.as_ref();
        let Some((fact, read)) = read.filter(|read| self.is_it(folder, read.0)) else {
            self.doubtful.push(folder);
            return Ok(());
        };
        if self.catalog.moment(folder, Moment::Modified) != fact.data.modified {
            self.changed.insert(folder);
        }
        // We get here when some notification may have been lost, and its notification may have been one of them.
        self.catalog.doubt_fence(folder);
        let found = self.catalog.compare(folder, known, read);
        places.copy_from_slice(&found.folders);
        if found.names.is_empty() {
            return self.end();
        }
        // The read may be from before a change the catalog already has.
        let path = whole(self.catalog.path(folder));
        let mut now = Vec::with_capacity(found.names.len());
        for name in &found.names {
            now.push(self.find(folder, &path, name).map(|found| found.now));
        }
        let here = self.disk.stat(&path)?;
        if !here.is_some_and(|here| self.is_it(folder, here)) {
            self.doubtful.push(folder);
            return Ok(());
        }
        // A file that could not be looked at does not hold up the others.
        let mut result = Ok(());
        for (name, now) in found.names.iter().zip(now) {
            match now {
                Ok(now) => _ = self.settle(folder, name, now, false),
                Err(e) => result = Err(e),
            }
        }
        let folders = read.items().filter(|item| item.is_dir);
        for (place, item) in places.iter_mut().zip(folders) {
            if !place.is_some_and(|place| self.catalog.is_here(place)) {
                *place = self.catalog.folder_named(folder, item.name);
            }
        }
        self.end().and(result)
    }

    /// What is only worth doing once for the whole batch.
    fn end(mut self) -> io::Result<()> {
        if !self.gone.is_empty() {
            self.catalog.sweep(&self.gone);
        }
        for folder in std::mem::take(&mut self.changed) {
            if !self.catalog.is_here(folder) {
                continue;
            }
            let path = whole(self.catalog.path(folder));
            let now = self.disk.stat(&path).ok().flatten();
            match now.filter(|now| self.is_it(folder, *now)) {
                Some(now) => self.catalog.update(folder, now, self.now),
                None => self.doubtful.push(folder),
            }
        }
        Ok(())
    }
}

/// A new index with everything read from the root. Returns the folders that ended up empty because they were not read.
pub fn build(
    chunks: impl IntoIterator<Item = Chunk>,
    info: VolumeInfo,
    index: &Path,
) -> io::Result<Vec<Vec<u8>>> {
    let entry = |parent: u32, fact: Fact| Entry {
        parent,
        is_dir: fact.is_dir,
        data: Data {
            size: if fact.is_dir { 0 } else { fact.data.size },
            ..fact.data
        },
        volume: 0,
        record: 0,
    };
    let mut builder = Builder::default();
    let mut unread = Vec::new();
    // Which position each folder is at and when it was created.
    let mut places: Vec<Option<(u32, u32)>> = Vec::new();
    for chunk in chunks {
        if let (0, Some((root, _))) = (chunk.number, &chunk.read) {
            builder.push(b"", entry(0, *root));
            places.push(Some((0, root.data.created)));
        }
        let place = places.get(chunk.number as usize).copied().flatten();
        let Some((folder, created)) = place else {
            continue;
        };
        // Between reading the folder above and reading this one, the name may have passed to another.
        let read = chunk.read.filter(|read| read.0.data.created == created);
        let Some((_, read)) = read else {
            unread.push(chunk.path);
            continue;
        };
        let mut next = chunk.first as usize;
        for item in read.items() {
            let at = builder.push(item.name, entry(folder, item.into()));
            if item.is_dir {
                places.resize(places.len().max(next + 1), None);
                places[next] = Some((at, item.data.created));
                next += 1;
            }
        }
    }
    if places.is_empty() {
        return Err(io::Error::other("could not read the root folder"));
    }
    builder.volume(VolumeInfo { root: 0, ..info });
    builder.finish(index)?;
    Ok(unread)
}

/// Above this it is better to compare the whole disk in one go.
const MANY: usize = 16;

impl Trail {
    fn batch<'a, D: Disk>(
        &'a mut self,
        catalog: &'a mut Catalog,
        disk: &'a mut D,
        now: u32,
    ) -> Batch<'a, D> {
        Batch {
            catalog,
            disk,
            now,
            fresh: HashSet::new(),
            gone: Vec::new(),
            changed: HashSet::new(),
            todo: &mut self.todo,
            diary: &mut self.diary,
            told: &mut self.told,
            is_quiet: false,
            doubtful: &mut self.doubtful,
            wanted: &mut self.wanted,
            is_auditing: self.audit.is_some(),
            spelled: HashMap::new(),
        }
    }

    /// Someone asked for a comparison that has not started yet.
    pub fn is_waiting(&self) -> bool {
        !self.wanted.is_empty()
    }

    /// There are still new folders to read.
    pub fn is_behind(&self) -> bool {
        !self.todo.stack.is_empty()
    }

    /// Applies a batch of notifications, in the order the system gave them.
    pub fn take<D: Disk>(
        &mut self,
        catalog: &mut Catalog,
        disk: &mut D,
        notes: &[Note],
        now: u32,
    ) -> io::Result<()> {
        let waiting = self.todo.all.clone();
        let mut batch = self.batch(catalog, disk, now);
        batch.fresh = waiting;
        let mut result = Ok(());
        // A faulty disk cannot hold up the notifications of the others.
        let mut keep = |it: io::Result<()>| {
            if result.is_ok() {
                result = it;
            }
        };
        // The folder that is not yet where the disk says may have been renamed in a later notification.
        let mut late = Vec::new();
        for note in notes {
            match batch.follow(note) {
                Ok(true) => {}
                Ok(false) => late.push(note),
                Err(e) => keep(Err(e)),
            }
        }
        for note in late {
            keep(batch.follow_late(note));
        }
        keep(batch.end());
        result
    }

    /// A disk was mounted on this folder, or left it. What the catalog had from there down is no longer good.
    pub fn visit<D: Disk>(
        &mut self,
        catalog: &mut Catalog,
        disk: &mut D,
        path: &[u8],
        now: u32,
    ) -> io::Result<()> {
        let waiting = self.todo.all.clone();
        if path == [BYTE] {
            self.diary = Diary::default();
        }
        self.diary.forget(path);
        let mut batch = self.batch(catalog, disk, now);
        batch.fresh = waiting;
        batch.is_quiet = true;
        let result = batch.bring(path, true);
        batch.end().and(result)
    }

    /// Reads the new folders until there are none left or it is time to stop.
    pub fn read_new<D: Disk>(
        &mut self,
        catalog: &mut Catalog,
        disk: &mut D,
        until: Instant,
        now: u32,
    ) {
        while let Some((folder, is_old)) = self.todo.pop() {
            if !catalog.is_here(folder) {
                continue;
            }
            let read = disk.list(&whole(catalog.path(folder)));
            let mut batch = self.batch(catalog, disk, now);
            batch.is_quiet = is_old;
            let Some((_, read)) = read.ok().filter(|read| batch.is_it(folder, read.0)) else {
                batch.doubtful.push(folder);
                continue;
            };
            for item in read.items() {
                batch.settle(folder, item.name, Some(item.into()), false);
            }
            // The notifications about a folder waiting its turn were set aside, and its date may be different.
            batch.changed = HashSet::from([folder]);
            _ = batch.end();
            if Instant::now() >= until {
                break;
            }
        }
    }

    /// Asks for a folder in the catalog to be compared with the disk, with everything in it. `false` if it is not in the catalog.
    pub fn want(&mut self, catalog: &Catalog, path: &[u8]) -> bool {
        let folder = catalog.folder_of(path);
        self.wanted.extend(folder);
        folder.is_some()
    }

    /// Starts the next comparison that was requested, if no other is in progress. Returns where the disk has to be read from.
    pub fn start_audit<D: Disk>(
        &mut self,
        catalog: &mut Catalog,
        disk: &mut D,
        now: u32,
    ) -> Option<Vec<u8>> {
        if self.audit.is_some() {
            return None;
        }
        self.wanted.retain(|folder| catalog.is_here(*folder));
        let folder = self.wanted.pop()?;
        self.wanted.retain(|other| *other != folder);
        let mut batch = self.batch(catalog, disk, now);
        // The others are compared along with the folder they are in.
        batch.changed.insert(folder);
        _ = batch.end();
        self.audit = Some(Audit {
            known: catalog.children(),
            places: vec![Some(folder)],
        });
        Some(whole(catalog.path(folder)))
    }

    pub fn is_auditing(&self) -> bool {
        self.audit.is_some()
    }

    /// The read is over.
    pub fn end_audit(&mut self) {
        self.audit = None;
    }

    /// These folders of the index are in it without what is inside them.
    pub fn doubt(&mut self, catalog: &Catalog, paths: &[Vec<u8>]) {
        let folders = paths.iter().filter_map(|path| catalog.folder_of(path));
        self.doubtful.extend(folders);
    }

    /// Drops everything that was half done.
    pub fn forget(&mut self) {
        *self = Self {
            diary: std::mem::take(&mut self.diary),
            ..Self::default()
        };
    }

    /// Drops everything because the catalog's numbering is about to change. Returns what has to be asked for again afterwards with [`Trail::want`].
    pub fn leave(&mut self, catalog: &Catalog) -> Vec<Vec<u8>> {
        let mut left = std::mem::take(self);
        self.diary = std::mem::take(&mut left.diary);
        let audited = left.audit.and_then(|audit| audit.places[0]);
        let mut all = left.todo.stack;
        all.extend(left.doubtful.into_iter().chain(left.wanted).chain(audited));
        all.retain(|folder| catalog.is_here(*folder));
        let paths = all.into_iter().map(|folder| whole(catalog.path(folder)));
        let mut paths: Vec<Vec<u8>> = paths.collect();
        paths.sort_unstable();
        paths.dedup();
        if paths.len() > MANY {
            return vec![vec![BYTE]];
        }
        paths
    }

    /// Compares one more folder that was read with the one in the index.
    pub fn check<D: Disk>(
        &mut self,
        catalog: &mut Catalog,
        disk: &mut D,
        chunk: &Chunk,
        now: u32,
    ) -> io::Result<()> {
        let Some(mut audit) = self.audit.take() else {
            return Ok(());
        };
        let folder = audit.places.get(chunk.number as usize).copied().flatten();
        let all = chunk.first as usize..chunk.first as usize + chunk.folders();
        if audit.places.len() < all.end {
            audit.places.resize(all.end, None);
        }
        let places = &mut audit.places[all];
        let waiting = self.todo.stack.len();
        let mut batch = self.batch(catalog, disk, now);
        batch.is_auditing = true;
        batch.is_quiet = true;
        let result = batch.check(folder, &audit.known, chunk, places);
        // Whoever is walking the disk also goes through the folders that have just come in. The ones already waiting their turn keep waiting: the walk may have gone through them before the notifications that were set aside.
        let places: HashSet<u32> = places.iter().flatten().copied().collect();
        self.todo.keep(waiting, |item| !places.contains(&item));
        self.audit = Some(audit);
        result
    }
}
