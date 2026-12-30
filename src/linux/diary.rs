//! The journal Linux doesn't have: what was created, renamed, moved and deleted last.
//!
//! NTFS notes everything in a journal on the disk itself. Here the system only tells at the moment, and whoever wants to remember has to take notes. The service keeps the last changes in memory, few and in a small format, and takes them to disk when the computer shuts down.
//!
//! What matters is separated from what doesn't right on arrival, or the temporary files of programs would take the place of the rest. Whatever lived briefly leaves without leaving anything behind, and a file saved over itself does not count as a change.
//!
//! Here there are names that no longer exist on disk, and the folder they were in answers for them. So, when a folder goes, what was known from inside it goes along: another with the same path may belong to another user.

use crate::build::hash;
use crate::changes::{Latest, SAVE_GAP, SHORT_LIFE, is_busy, is_trash};
use crate::protocol::MAX_NEWS;
use crate::slash::BYTE;
use std::collections::{HashMap, VecDeque};

/// How many are remembered, and how many of them can be from the places that programs touch without anyone asking.
const MOST: usize = MAX_NEWS as usize + MOST_BUSY;
const MOST_BUSY: usize = 250;

/// How long the notification that something was born can take, in seconds.
const FRESH: u32 = 10;

/// A path, with a number so there is no need to compare all the characters of all of them.
#[derive(Debug, PartialEq)]
struct Place {
    code: u32,
    path: Box<[u8]>,
}

impl Place {
    fn new(path: &[u8]) -> Self {
        Self {
            code: hash(path) as u32,
            path: path.into(),
        }
    }
}

/// The path of an item inside `folder`, counted from it. `None` if it is not there.
fn inside<'a>(folder: &[u8], path: &'a [u8]) -> Option<&'a [u8]> {
    let folder = folder.strip_suffix(&[BYTE]).unwrap_or(folder);
    path.strip_prefix(folder)
        .filter(|rest| rest.starts_with(&[BYTE]))
}

fn folder_of(path: &[u8]) -> &[u8] {
    match path.iter().rposition(|b| *b == BYTE) {
        Some(0) | None => &path[..path.len().min(1)],
        Some(at) => &path[..at],
    }
}

#[derive(Debug, PartialEq)]
struct Entry {
    time: u32,
    is_dir: bool,
    is_busy: bool,
    /// The original of a file that was saved again, under the name the program gave it before deleting it. It only stays here so that this departure is not counted.
    is_silent: bool,
    from: Option<Place>,
    to: Option<Place>,
}

/// What is known about what is at a place.
#[derive(Default)]
struct Life {
    /// Its changes, from the newest to the oldest.
    entries: Vec<usize>,
    born: Option<u32>,
    silent: Option<usize>,
}

/// What arrives or leaves. The date it was created goes with it wherever it goes.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub path: Vec<u8>,
    pub is_dir: bool,
    pub created: u32,
}

impl Item {
    fn is_same(&self, other: &Self) -> bool {
        (self.is_dir, self.created) == (other.is_dir, other.created)
    }
}

/// A rename that could not be followed in one go, seen from each side.
#[derive(Default)]
struct Pair {
    gone: Option<Item>,
    /// What is already at the place that became vacant. It only arrived later.
    next: Vec<Item>,
    is_second: bool,
    born: Option<Item>,
}

#[derive(Default)]
pub struct Diary {
    /// From the oldest to the newest.
    all: VecDeque<Entry>,
    busy: usize,
    pair: Option<Pair>,
}

impl Diary {
    /// An item appeared. `false` if it only changed place, and that has already been counted.
    pub fn born(&mut self, item: Item, now: u32) -> bool {
        match &mut self.pair {
            Some(pair) if !pair.is_second => pair.next.push(item),
            Some(pair) if pair.born.is_none() => pair.born = Some(item),
            _ => return self.welcome(&item, now),
        }
        true
    }

    /// It was born when the disk says, if that is not long before the notification. What came from a place that is left out has only appeared now.
    fn welcome(&mut self, item: &Item, now: u32) -> bool {
        let is_fresh = (now.saturating_sub(FRESH)..=now).contains(&item.created);
        let born = if is_fresh { item.created } else { now };
        self.arrive(&item.path, item.is_dir, born, now)
    }

    fn arrive(&mut self, path: &[u8], is_dir: bool, born: u32, now: u32) -> bool {
        if let Some((at, has_arrived)) = self.last(path, self.all.len()) {
            let age = now.saturating_sub(self.all[at].time);
            if has_arrived && age <= SHORT_LIFE {
                return false;
            }
            if !has_arrived && age <= SAVE_GAP {
                self.put_back(at);
                return true;
            }
        }
        self.push(born, is_dir, None, Some(Place::new(path)));
        true
    }

    /// What left this place was only replaced by a new version of itself.
    fn put_back(&mut self, at: usize) {
        let entry = &mut self.all[at];
        if entry.to.is_some() {
            (entry.from, entry.is_silent) = (None, true);
        } else {
            self.remove(at);
        }
    }

    /// An item is gone.
    pub fn gone(&mut self, item: Item, now: u32) {
        match &mut self.pair {
            Some(pair) if !pair.is_second && pair.gone.is_none() => pair.gone = Some(item),
            _ => self.leave(&item.path, item.is_dir, now),
        }
    }

    fn leave(&mut self, path: &[u8], is_dir: bool, now: u32) {
        if is_dir {
            self.forget(path);
        }
        let life = self.life(path);
        if let Some(at) = life.silent {
            return self.remove(at);
        }
        if life.is_young(now) {
            return self.remove_all(&life);
        }
        self.push(now, is_dir, Some(Place::new(path)), None);
    }

    /// An item went from one place to another.
    pub fn moved(&mut self, from: &[u8], to: &[u8], is_dir: bool, now: u32) {
        if is_dir {
            self.carry(from, to);
        }
        let life = self.life(from);
        if let Some(at) = life.silent {
            self.all[at].to = Some(Place::new(to));
        } else if let Some(born) = life.born.filter(|_| life.is_young(now)) {
            // A download changes name when it finishes, and a new folder when its name is typed. To whoever is looking, they were born that way.
            self.remove_all(&life);
            self.arrive(to, is_dir, born, now);
        } else {
            self.push(now, is_dir, Some(Place::new(from)), Some(Place::new(to)));
        }
    }

    /// From here to [`Diary::end_pair`], a departure and an arrival may be the two sides of the same rename. First comes what is seen at the place something left from.
    pub fn start_pair(&mut self) {
        self.pair = Some(Pair::default());
    }

    /// Now what is seen at the place it went to.
    pub fn turn_pair(&mut self) {
        if let Some(pair) = &mut self.pair {
            pair.is_second = true;
        }
    }

    /// Whether something left and it is not yet known where to.
    pub fn is_half(&self) -> bool {
        let pair = self.pair.as_ref();
        pair.is_some_and(|pair| match (&pair.gone, &pair.born) {
            (Some(gone), Some(born)) => !gone.is_same(born),
            (gone, _) => gone.is_some(),
        })
    }

    /// `there` is what is at the place it went to, if there was already something there with that name. Returns the new path of a folder: what is in it went along, and is not news.
    pub fn end_pair(&mut self, there: Option<Item>, now: u32) -> Option<Vec<u8>> {
        let pair = self.pair.take().unwrap_or_default();
        let (mut born, mut moved) = (pair.born, None);
        if let Some(gone) = pair.gone {
            // The catalog is going to read everything again on the other side, and what was known from inside it may no longer be there.
            self.forget(&gone.path);
            let has_come = born.take_if(|born| born.is_same(&gone));
            let is_cover = has_come.is_none();
            let to = has_come.or(there.filter(|there| there.is_same(&gone)));
            let life = self.life(&gone.path);
            match to {
                None => self.leave(&gone.path, gone.is_dir, now),
                // Writing alongside and putting on top is how many programs save.
                Some(_) if is_cover && life.is_young(now) => self.remove_all(&life),
                Some(to) => {
                    self.moved(&gone.path, &to.path, gone.is_dir, now);
                    moved = gone.is_dir.then_some(to.path);
                }
            }
        }
        let rest = born.into_iter().chain(pair.next);
        rest.for_each(|item| _ = self.welcome(&item, now));
        moved
    }

    /// What was in this folder is no longer what is in it.
    pub fn forget(&mut self, folder: &[u8]) {
        self.replace(folder, |_| None);
    }

    /// It moved to another place, with everything in it.
    fn carry(&mut self, from: &[u8], to: &[u8]) {
        self.replace(from, |rest| Some(Place::new(&[to, rest].concat())));
    }

    fn replace(&mut self, folder: &[u8], with: impl Fn(&[u8]) -> Option<Place>) {
        for entry in &mut self.all {
            for place in [&mut entry.from, &mut entry.to] {
                if let Some(rest) = place.as_ref().and_then(|p| inside(folder, &p.path)) {
                    *place = with(rest);
                }
            }
        }
        self.all.retain(|e| e.from.is_some() || e.to.is_some());
        self.busy = self.all.iter().filter(|entry| entry.is_busy).count();
    }

    /// The last change before `end` that talks about this place, and whether in it something arrived there.
    fn last(&self, path: &[u8], end: usize) -> Option<(usize, bool)> {
        let code = hash(path) as u32;
        let is_it = |place: &Option<Place>| {
            let place = place.as_ref().filter(|place| place.code == code);
            place.is_some_and(|place| *place.path == *path)
        };
        let mut all = self.all.range(..end).enumerate().rev();
        all.find_map(|(at, entry)| match entry {
            _ if is_it(&entry.to) => Some((at, true)),
            _ if is_it(&entry.from) => Some((at, false)),
            _ => None,
        })
    }

    fn life(&self, path: &[u8]) -> Life {
        let (mut life, mut path, mut end) = (Life::default(), path, self.all.len());
        while let Some((at, true)) = self.last(path, end) {
            let entry = &self.all[at];
            if entry.is_silent {
                life.silent = Some(at);
                break;
            }
            life.entries.push(at);
            let Some(from) = &entry.from else {
                life.born = Some(entry.time);
                break;
            };
            (path, end) = (&from.path, at);
        }
        life
    }

    fn push(&mut self, time: u32, is_dir: bool, from: Option<Place>, to: Option<Place>) {
        let places = || [&from, &to].into_iter().flatten();
        // What happens inside the Trash is not a change to anyone.
        if places().all(|place| is_trash(folder_of(&place.path))) {
            return;
        }
        let is_busy = places().all(|place| is_busy(&place.path));
        self.all.push_back(Entry {
            time,
            is_dir,
            is_busy,
            is_silent: false,
            from,
            to,
        });
        self.busy += usize::from(is_busy);
        if self.busy > MOST_BUSY {
            let oldest = self.all.iter().position(|entry| entry.is_busy);
            oldest.into_iter().for_each(|at| self.remove(at));
        } else if self.all.len() > MOST {
            self.remove(0);
        }
    }

    fn remove(&mut self, at: usize) {
        let entry = self.all.remove(at);
        self.busy -= usize::from(entry.is_some_and(|entry| entry.is_busy));
    }

    fn remove_all(&mut self, life: &Life) {
        life.entries.iter().for_each(|at| self.remove(*at));
    }

    /// What to tell whoever asks.
    pub fn latest(&self) -> Latest {
        let told = self.all.iter().filter(|entry| !entry.is_silent);
        let split = |place: &'_ Option<Place>| {
            let path = &place.as_ref()?.path;
            let folder = folder_of(path);
            let name = path.iter().rposition(|b| *b == BYTE).map_or(0, |at| at + 1);
            Some((folder.to_vec(), path[name..].to_vec()))
        };
        Latest::gather(told.map(|entry| {
            let places = (split(&entry.from), split(&entry.to));
            (entry.time, entry.is_dir, places.0, places.1)
        }))
    }
}

#[cfg(test)]
impl Diary {
    /// The folders it talks about.
    pub fn folders(&self) -> impl Iterator<Item = &[u8]> {
        let places = self.all.iter().flat_map(|entry| [&entry.from, &entry.to]);
        places.flatten().map(|place| folder_of(&place.path))
    }
}

impl Life {
    fn is_young(&self, now: u32) -> bool {
        self.born
            .is_some_and(|born| now.saturating_sub(born) <= SHORT_LIFE)
    }
}

// The file in which it waits for the computer to start again.

const START: &[u8; 8] = b"SNOUTDI1";
/// What does not have this side.
const NOWHERE: u32 = u32::MAX;
const IS_DIR: u8 = 1;
const IS_SILENT: u8 = 2;

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn bytes(&mut self, len: usize) -> Option<&'a [u8]> {
        let (now, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;
        Some(now)
    }

    fn number(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.bytes(4)?.try_into().ok()?))
    }

    fn text(&mut self) -> Option<&'a [u8]> {
        let len = self.number()?;
        self.bytes(len as usize)
    }
}

fn put(out: &mut Vec<u8>, text: &[u8]) {
    out.extend((text.len() as u32).to_le_bytes());
    out.extend(text);
}

impl Diary {
    /// How it goes to disk. `created` says when each folder was created, and that is how one knows, on the way back, whether it is still the same one.
    pub fn write(&self, mut created: impl FnMut(&[u8]) -> Option<u32>) -> Vec<u8> {
        let mut out = START.to_vec();
        let mut folders: HashMap<&[u8], u32> = HashMap::new();
        let mut names = Vec::new();
        let places = self.all.iter().flat_map(|entry| [&entry.from, &entry.to]);
        for place in places.flatten() {
            let folder = folder_of(&place.path);
            if !folders.contains_key(folder) {
                folders.insert(folder, names.len() as u32);
                names.push(folder);
            }
        }
        out.extend((names.len() as u32).to_le_bytes());
        for folder in names {
            out.extend(created(folder).unwrap_or(0).to_le_bytes());
            put(&mut out, folder);
        }
        for entry in &self.all {
            let flags = [(entry.is_dir, IS_DIR), (entry.is_silent, IS_SILENT)];
            out.push(flags.iter().filter(|(is, _)| *is).map(|(_, f)| f).sum());
            out.extend(entry.time.to_le_bytes());
            for place in [&entry.from, &entry.to] {
                let Some(Place { path, .. }) = place else {
                    out.extend(NOWHERE.to_le_bytes());
                    continue;
                };
                out.extend(folders[folder_of(path)].to_le_bytes());
                let name = path.iter().rposition(|b| *b == BYTE).map_or(0, |at| at + 1);
                put(&mut out, &path[name..]);
            }
        }
        out
    }

    /// It comes back, without what belonged to folders that are no longer the same. `None` if the file is not a whole journal.
    pub fn read(raw: &[u8], mut created: impl FnMut(&[u8]) -> Option<u32>) -> Option<Self> {
        let mut raw = Reader(raw.strip_prefix(START)?);
        let mut folders = Vec::new();
        for _ in 0..raw.number()? {
            let (then, folder) = (raw.number()?, raw.text()?);
            // A disk that does not store when folders were born does not give that certainty.
            let is_same = then != 0 && created(folder) == Some(then);
            folders.push((folder, is_same));
        }
        let mut diary = Self::default();
        while !raw.0.is_empty() {
            let (flags, time) = (raw.bytes(1)?[0], raw.number()?);
            let mut place = || {
                let folder = raw.number()?;
                if folder == NOWHERE {
                    return Some(None);
                }
                let (folder, is_same) = *folders.get(folder as usize)?;
                let name = raw.text()?;
                let folder = folder.strip_suffix(&[BYTE]).unwrap_or(folder);
                let path = [folder, &[BYTE], name].concat();
                Some(is_same.then(|| Place::new(&path)))
            };
            let (from, to) = (place()?, place()?);
            if from.is_none() && to.is_none() {
                continue;
            }
            let count = diary.all.len();
            diary.push(time, flags & IS_DIR != 0, from, to);
            if let Some(entry) = diary.all.get_mut(count) {
                entry.is_silent = flags & IS_SILENT != 0;
            }
        }
        Some(diary)
    }
}

#[cfg(test)]
mod tests;
