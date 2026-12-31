//! The catalog of a system in which changes arrive by name, like Linux: the folder and what changed in it, without the record of an MFT.
//!
//! Here there is a single volume, with all disks mounted inside it. The caller has already checked the disk: nothing here decides whether a file exists.

use super::{Before, Catalog, Recent};
use crate::build::{Data, hash};
use crate::fold::folded;
use crate::listing::{Item, Listing};
use crate::slash;
use std::collections::HashSet;

/// How a name is on disk now. The size of a folder does not count, because the index adds up what is in it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Fact {
    pub is_dir: bool,
    pub data: Data,
}

impl Fact {
    fn data(self) -> Data {
        Data {
            size: if self.is_dir { 0 } else { self.data.size },
            ..self.data
        }
    }
}

impl From<Item<'_>> for Fact {
    fn from(item: Item) -> Self {
        Self {
            is_dir: item.is_dir,
            data: item.data,
        }
    }
}

/// What is in each folder. The index only knows the folder of each item, and whoever compares the whole disk with it needs the reverse.
pub struct Children {
    starts: Vec<u32>,
    items: Vec<u32>,
}

impl Children {
    fn of(&self, slot: usize) -> &[u32] {
        match self.starts.get(slot..slot + 2) {
            Some(ends) => &self.items[ends[0] as usize..ends[1] as usize],
            None => &[],
        }
    }
}

/// What did not match between a folder on disk and the one in the index.
#[derive(Debug, Default, PartialEq)]
pub struct Differences {
    pub names: Vec<Box<[u8]>>,
    /// For each folder of the listing, in its order, which one it is in the index.
    pub folders: Vec<Option<u32>>,
}

/// On the disks here the place of the MFT record holds a piece of the name, to find a recent item without going through all of them. Case does not count, because on a USB stick one must also find those that differ only in it.
pub(super) fn code(name: &[u8]) -> u32 {
    hash(&folded(name)) as u32
}

impl Catalog {
    pub fn root(&self) -> u32 {
        self.slot_ref(self.volumes[0].root as usize)
    }

    /// Whether this item has not been removed yet.
    pub fn is_here(&self, item: u32) -> bool {
        self.is_alive(item)
    }

    /// The number the folder has in the index file. It is by it that the items there say where they are, even after the folder has moved.
    fn first_number(&self, folder: u32) -> Option<usize> {
        match Self::as_recent(folder) {
            Some(at) => self.was.get(&(at as u32)).map(|number| *number as usize),
            None => Some(self.view().folder.rank(folder as usize)),
        }
    }

    /// What has this name in this folder.
    pub fn child(&self, folder: u32, name: &[u8]) -> Option<u32> {
        let slot = self.slot(folder);
        let is_it = |item: &u32| {
            let at = Self::as_recent(*item).unwrap_or_default();
            *self.recent[at].name == *name && self.parent_slot(*item) == slot
        };
        let mut recents = self.recents(0, code(name)).into_iter();
        recents.find(is_it).or_else(|| {
            let item = self.view().child(self.first_number(folder)?, name)? as u32;
            self.is_alive(item).then_some(item)
        })
    }

    /// What is in this folder with a name that differs from this one only in case and accents, and how its name is written.
    pub fn alike(&self, folder: u32, name: &[u8]) -> Vec<(u32, Vec<u8>)> {
        let slot = self.slot(folder);
        let recents = self.recents(0, code(name)).into_iter();
        let recents =
            recents.filter(|item| self.is_alive(*item) && self.parent_slot(*item) == slot);
        let first = self.first_number(folder).into_iter();
        let view = self.view();
        let olds = first.flat_map(|folder| view.alike(folder, name));
        let olds = olds.map(|item| item as u32);
        let all = recents.chain(olds.filter(|item| self.is_alive(*item)));
        let named = all.map(|item| {
            let mut name = Vec::new();
            self.read_name(item, &mut name);
            (item, name)
        });
        named.collect()
    }

    /// The folder with this name inside the other.
    pub fn folder_named(&self, folder: u32, name: &[u8]) -> Option<u32> {
        self.child(folder, name).filter(|item| self.is_dir(*item))
    }

    /// The folder at this path, which starts at the root.
    pub fn folder_of(&self, path: &[u8]) -> Option<u32> {
        let mut parts = path.split(|b| *b == slash::BYTE).filter(|p| !p.is_empty());
        parts.try_fold(self.root(), |folder, name| self.folder_named(folder, name))
    }

    /// Notes how something already known is now, when it is still of the same type.
    pub fn update(&mut self, item: u32, fact: Fact, now: u32) {
        self.renew(item, fact.data(), now);
    }

    /// A name that was not in this folder.
    pub fn add(&mut self, folder: u32, name: &[u8], fact: Fact, now: u32) -> u32 {
        let data = Data {
            seen: now,
            ..fact.data()
        };
        // A file that came back takes the place that was its own, as when an editor saves. A folder does not: the items that were in the other one would say they are in it.
        let gone = self.first_number(folder).filter(|_| !fact.is_dir);
        let gone = gone.and_then(|number| self.view().child(number, name));
        let gone = gone.filter(|item| !self.view().folder.get(*item));
        if let Some(item) = gone.map(|item| item as u32)
            && self.revive(item)
        {
            self.renamed.remove(&item);
            let before = self.data(item).0;
            self.store(item, data);
            self.grow(folder, data.size as i64 - before as i64);
            return item;
        }
        let item = self.insert(Recent {
            name: name.into(),
            parent: folder,
            data,
            record: code(name),
            volume: 0,
            is_dir: fact.is_dir,
            alive: true,
            place: 0,
            born: 0,
        });
        self.renamed.remove(&item);
        item
    }

    /// Removes an item. If it is a folder, what was in it stays in the catalog until [`Catalog::sweep`].
    pub fn drop_out(&mut self, item: u32) {
        self.remove(item);
    }

    /// Removes everything that was left inside these folders, which have already gone.
    ///
    /// There is almost never anything, because whoever deletes a folder first deletes what is in it. The index cannot tell that without going through all the items, so the question is asked once for several folders.
    pub fn sweep(&mut self, gone: &[u32]) {
        let mut slots: HashSet<usize> = gone.iter().map(|folder| self.slot(*folder)).collect();
        while !slots.is_empty() {
            let v = self.view();
            let mut numbers = vec![0u64; v.folders / 64 + 1];
            let mut has_indexed = false;
            for slot in &slots {
                let number = match slot.checked_sub(v.folders) {
                    Some(at) => self.was.get(&(at as u32)).map(|number| *number as usize),
                    None => Some(*slot),
                };
                if let Some(number) = number {
                    numbers[number / 64] |= 1 << (number % 64);
                    has_indexed = true;
                }
            }
            let mut left = Vec::new();
            if has_indexed {
                let is_here = |item: &u32| {
                    let number = v.parent.get(*item as usize) as usize;
                    numbers[number / 64] >> (number % 64) & 1 == 1 && self.is_alive(*item)
                };
                left.extend((0..v.items as u32).filter(is_here));
            }
            let recents = (0..self.recent.len()).map(Self::recent_ref);
            left.extend(
                recents.filter(|item| {
                    self.is_alive(*item) && slots.contains(&self.parent_slot(*item))
                }),
            );
            slots.clear();
            for item in left {
                if self.is_dir(item) {
                    slots.insert(self.slot(item));
                }
                self.remove(item);
            }
        }
    }

    /// Changes the name or folder of an item, with everything in it. `None` if the destination is inside the item itself, and nothing changes.
    pub fn rename(
        &mut self,
        item: u32,
        folder: u32,
        name: &[u8],
        fact: Fact,
        now: u32,
    ) -> Option<u32> {
        let is_dir = self.is_dir(item);
        if is_dir && self.is_inside(folder, item) {
            return None;
        }
        let since = match self.recent_at(item) {
            Some(r) => r.born,
            None => self.revived.get(&item).copied().unwrap_or(0),
        };
        let size = self.data(item).0;
        let new = match Self::as_recent(item).filter(|_| is_dir) {
            // A folder that is already among the recent ones stays in the same place, because what is in it points there.
            Some(at) => {
                self.grow(self.parent(item), -(size as i64));
                self.version += 1;
                self.fences += 1;
                let born = self.version;
                let r = &mut self.recent[at];
                let old = std::mem::replace(&mut r.record, code(name));
                (r.parent, r.name, r.born) = (folder, name.into(), born);
                self.by_record.remove(&(0, old, at as u32));
                self.by_record.insert((0, code(name), at as u32));
                self.grow(folder, size as i64);
                self.renamed.remove(&item);
                item
            }
            None => {
                let number = self.first_number(item).filter(|_| is_dir);
                self.remove(item);
                let new = self.add(folder, name, fact, now);
                if let Some(number) = number {
                    let at = new & !super::RECENT;
                    self.moved.insert(number as u32, at);
                    self.was.insert(at, number as u32);
                    self.grow(new, size as i64);
                }
                new
            }
        };
        let seen = Data {
            seen: now,
            size: self.data(new).0,
            ..fact.data()
        };
        if is_dir {
            self.store(new, seen);
        }
        let before = Before {
            item,
            since,
            until: self.version,
        };
        self.renamed.insert(new, before);
        Some(new)
    }

    /// What is in each folder now.
    pub fn children(&self) -> Children {
        let slots = self.view().folders + self.recent.len();
        let mut starts = vec![0u32; slots + 1];
        let root = self.root();
        let each = |see: &mut dyn FnMut(usize, u32)| {
            for item in self.all_items().filter(|item| *item != root) {
                see(self.parent_slot(item), item);
            }
        };
        each(&mut |slot, _| starts[slot + 1] += 1);
        for at in 0..slots {
            starts[at + 1] += starts[at];
        }
        let mut items = vec![0; starts[slots] as usize];
        each(&mut |slot, item| {
            items[starts[slot] as usize] = item;
            starts[slot] += 1;
        });
        // Filling moved each start up to the start of the next one.
        starts.copy_within(0..slots, 1);
        starts[0] = 0;
        Children { starts, items }
    }

    /// Compares a folder of the index with what was read of it on disk. Whatever does not match must be checked again, because the read may predate a change the index already has.
    pub fn compare(&self, folder: u32, known: &Children, read: &Listing) -> Differences {
        let v = self.view();
        let mut before: Vec<(Vec<u8>, u32)> = Vec::new();
        let slot = self.slot(folder);
        let own = known.of(slot).iter();
        let first = self.first_number(folder).filter(|number| *number != slot);
        let first = first.map_or(&[][..], |number| known.of(number)).iter();
        // A slot that became vacant after the table may already belong to another item.
        let is_here = |item: &&u32| self.is_alive(**item) && self.parent_slot(**item) == slot;
        for item in own.chain(first).filter(is_here) {
            let mut name = Vec::new();
            match self.recent_at(*item) {
                Some(r) => name.extend_from_slice(&r.name),
                None => v.read_name(*item as usize, &mut name),
            }
            before.push((name, *item));
        }
        before.sort_unstable();
        let mut is_read = vec![false; before.len()];
        let mut out = Differences::default();
        for item in read.items() {
            let at = before.binary_search_by(|(name, _)| name.as_slice().cmp(item.name));
            let old = match at {
                Ok(at) => {
                    is_read[at] = true;
                    Some(before[at].1)
                }
                // Arrived after the table.
                Err(_) => self.child(folder, item.name),
            };
            let old = old.filter(|old| self.is_dir(*old) == item.is_dir);
            let is_same = old.is_some_and(|old| {
                let (was, is) = (self.facts(old), item.data());
                let size = if item.is_dir { was.size } else { is.size };
                // Reading a file changes the access date, and storing that for each one would fill up memory. It is the one from when something else changed.
                was == Data {
                    size,
                    accessed: was.accessed,
                    seen: was.seen,
                    ..is
                }
            });
            if !is_same {
                out.names.push(item.name.into());
            }
            if item.is_dir {
                out.folders.push(old);
            }
        }
        let gone = before
            .into_iter()
            .zip(is_read)
            .filter(|(_, is_read)| !is_read);
        out.names.extend(gone.map(|((name, _), _)| name.into()));
        out
    }
}
