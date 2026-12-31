//! What a search does not show: what is inside the folders an account cannot open and, on Linux, what is in the Trash.
//!
//! Who can open each folder is for the system to say, on the spot, for the account that is asking. The index only notes what saves asking about all of them: on Linux and on disks that are not NTFS, which ones are not open to everyone, which are few; on NTFS, the number of each one's permissions, because a disk with a hundred thousand folders has some hundreds of those numbers and one answer serves for all the folders that have it.

use super::Catalog;
use super::named::code;
use crate::attributes::SHUT;
use crate::index::VolumeInfo;
use crate::slash::IS_UNIX;
use std::collections::HashMap;

/// How many folders with the same permissions are shown to whoever is going to see what these are. One may have just been deleted.
const SOME: usize = 4;

/// Folders of a volume with the same permissions.
#[derive(Debug, PartialEq)]
pub(crate) struct Guarded {
    pub volume: u8,
    pub guard: u32,
    /// Some of them.
    pub some: Vec<u32>,
}

/// The two folders every Trash must have, by the rule that Linux programs follow.
const INFO: &[u8] = b"info";
const FILES: &[u8] = b"files";

/// Whether all the characters of this text are digits, as in the number of an account.
fn is_number(text: &[u8]) -> bool {
    !text.is_empty() && text.iter().all(u8::is_ascii_digit)
}

impl Catalog {
    /// While this number does not change, the folders are the same and whoever could open each one still can.
    pub(crate) fn fences(&self) -> u64 {
        self.fences
    }

    /// Someone touched this folder. If it was already not open to everyone, it may have changed owners, and the index does not keep that.
    pub(crate) fn doubt_fence(&mut self, folder: u32) {
        let is_shut = self.is_dir(folder) && self.marks_of(folder) & SHUT != 0;
        self.fences += is_shut as u64;
    }

    /// The folders that not everyone can open.
    pub(crate) fn shut_folders(&self) -> Vec<u32> {
        let v = self.view();
        let mut out = Vec::new();
        let is_shut = |item: &u32| self.is_alive(*item) && self.marks_of(*item) & SHUT != 0;
        let mut item = v.folder.next_one(0, v.items);
        while item < v.items {
            out.extend(Some(item as u32).filter(is_shut));
            item = v.folder.next_one(item + 1, v.items);
        }
        let recent = self.recent.iter().enumerate().filter(|(_, r)| r.is_dir);
        out.extend(recent.map(|(at, _)| Self::recent_ref(at)).filter(is_shut));
        out
    }

    /// The folders with permissions that `is_open` says don't let anything be seen, and those it doesn't know.
    pub(crate) fn guarded(
        &self,
        is_open: impl Fn(u8, u32) -> Option<bool>,
    ) -> (Vec<u32>, Vec<Guarded>) {
        let v = self.view();
        let mut closed = Vec::new();
        let mut unknown: HashMap<(u8, u32), Vec<u32>> = HashMap::new();
        let mut see = |item: u32, (volume, guard): (u8, u32), answer: Option<bool>| match answer {
            Some(true) => {}
            Some(false) => closed.push(item),
            None => {
                let some = unknown.entry((volume, guard)).or_default();
                if some.len() < SOME {
                    some.push(item);
                }
            }
        };
        let ask = |(volume, guard): (u8, u32)| match guard {
            0 => Some(true),
            _ => is_open(volume, guard),
        };
        let pairs = v.guards.as_chunks::<2>().0.iter();
        let answers: Vec<Option<bool>> = pairs.map(|p| ask((p[0] as u8, p[1]))).collect();
        let is_plain = self.reguarded.is_empty() && answers.iter().all(|a| *a == Some(true));
        let mut item = if is_plain {
            v.items
        } else {
            v.folder.next_one(0, v.items)
        };
        let mut folder = 0;
        while item < v.items {
            let at = item as u32;
            if self.is_alive(at) {
                match self.reguarded.get(&at) {
                    Some(guard) => {
                        let now = (v.guarded(folder).0, *guard);
                        see(at, now, ask(now));
                    }
                    None => {
                        let pair = v.guard.get(folder) as usize;
                        let answer = answers.get(pair).copied().unwrap_or(Some(false));
                        if answer != Some(true) {
                            see(at, v.guarded(folder), answer);
                        }
                    }
                }
            }
            folder += 1;
            item = v.folder.next_one(item + 1, v.items);
        }
        for (at, r) in self.recent.iter().enumerate() {
            if r.alive && r.is_dir {
                let now = (r.volume, r.data.guard);
                see(Self::recent_ref(at), now, ask(now));
            }
        }
        let unknown = unknown.into_iter();
        let mut unknown: Vec<Guarded> = unknown
            .map(|((volume, guard), some)| Guarded {
                volume,
                guard,
                some,
            })
            .collect();
        unknown.sort_unstable_by_key(|u| (u.volume, u.guard));
        (closed, unknown)
    }

    /// Without the folders that are inside another one of these, in the numbering of [`Catalog::slot`]. A closed folder almost always has all of its own closed too.
    pub(crate) fn outermost(&self, folders: &[u32]) -> Vec<usize> {
        let slots = self.view().folders + self.recent.len();
        let mut is_in = vec![0u64; slots / 64 + 1];
        for slot in folders.iter().map(|folder| self.slot(*folder)) {
            is_in[slot / 64] |= 1 << (slot & 63);
        }
        let is_outer = |folder: &u32| {
            let (mut item, mut slot) = (*folder, self.slot(*folder));
            loop {
                let up = self.parent_slot(item);
                if up == slot {
                    return true;
                }
                if is_in[up / 64] >> (up & 63) & 1 == 1 {
                    return false;
                }
                (item, slot) = (self.slot_ref(up), up);
            }
        };
        let outer = folders.iter().filter(|folder| is_outer(folder));
        outer.map(|folder| self.slot(*folder)).collect()
    }

    /// The folder with this record on this disk.
    pub(crate) fn folder_on(&self, (disk, record): (u32, u32)) -> Option<u32> {
        let is_it = |info: &VolumeInfo| info.sharing().is_none() && info.serial as u32 == disk;
        let volume = self.volumes.iter().position(is_it)?;
        self.folder(volume as u8, record)
    }

    /// Whether this folder is one of these, in the numbering of [`Catalog::slot`], or is inside one of them.
    pub(crate) fn is_behind(&self, folder: u32, shut: &[usize]) -> bool {
        let (mut item, mut slot) = (folder, self.slot(folder));
        loop {
            if shut.contains(&slot) {
                return true;
            }
            let up = self.parent_slot(item);
            if up == slot {
                return false;
            }
            (item, slot) = (self.slot_ref(up), up);
        }
    }

    /// The Trash folders: that of each account, called `Trash`, and those of the other disks, in `.Trash-1000` or in `.Trash/1000`.
    pub(crate) fn trashes(&self) -> Vec<u32> {
        if !IS_UNIX {
            return Vec::new();
        }
        let v = self.view();
        let indexed = v.names.find(INFO).map_or(0..0, |name| v.items_named(name));
        let indexed = indexed.map(|item| item as u32);
        let recent = self.recents(0, code(INFO)).into_iter();
        let recent = recent.filter(|item| self.is_named(*item, |name| name == INFO));
        let info = indexed.chain(recent);
        let info = info.filter(|item| self.is_alive(*item) && self.is_dir(*item));
        let mut out: Vec<u32> = info.map(|item| self.parent(item)).collect();
        out.retain(|folder| self.is_trash(*folder) && self.folder_named(*folder, FILES).is_some());
        out
    }

    fn is_trash(&self, folder: u32) -> bool {
        self.is_named(folder, |name| {
            let of_disk = name.strip_prefix(b".Trash-");
            name == b"Trash" || of_disk.is_some_and(is_number)
        }) || self.is_named(folder, is_number)
            && self.is_named(self.parent(folder), |name| name == b".Trash")
    }

    fn is_named(&self, item: u32, is_it: impl Fn(&[u8]) -> bool) -> bool {
        let mut name = Vec::new();
        self.read_name(item, &mut name);
        is_it(&name)
    }
}
