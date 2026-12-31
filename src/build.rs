//! Building the index: receives the items in the order they show up on disk and writes everything sorted and compact.

use crate::bits::{BitVecBuf, PackedBuf};
use crate::fold::cmp_names;
use crate::index::{Header, Section, VolumeInfo, write_file};
use crate::names::NamesBuf;
use std::collections::HashMap;
use std::io;
use std::path::Path;

pub const NONE: u32 = u32::MAX;

/// Keeps each name only once while the items arrive. It is a simple hash table over a single block of text, because a `HashMap` of `String` would spend several times more.
#[derive(Default)]
struct Interner {
    bytes: Vec<u8>,
    ends: Vec<u32>,
    slots: Vec<u32>,
}

pub fn hash(name: &[u8]) -> u64 {
    let mut h = 0xCBF2_9CE4_8422_2325u64;
    let (chunks, rest) = name.as_chunks();
    for c in chunks {
        h = (h ^ u64::from_le_bytes(*c)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        h ^= h >> 29;
    }
    for b in rest {
        h = (h ^ *b as u64).wrapping_mul(0x100_0000_01B3);
    }
    h ^ h >> 32
}

impl Interner {
    fn get(&self, id: u32) -> &[u8] {
        let start = if id == 0 {
            0
        } else {
            self.ends[id as usize - 1] as usize
        };
        &self.bytes[start..self.ends[id as usize] as usize]
    }

    fn slot(&self, name: &[u8]) -> usize {
        let mask = self.slots.len() - 1;
        let mut at = hash(name) as usize & mask;
        while self.slots[at] != NONE && self.get(self.slots[at]) != name {
            at = (at + 1) & mask;
        }
        at
    }

    fn intern(&mut self, name: &[u8]) -> u32 {
        if (self.ends.len() + 1) * 4 > self.slots.len() * 3 {
            self.slots = vec![NONE; (self.slots.len() * 2).max(1024)];
            for id in 0..self.ends.len() as u32 {
                let at = self.slot(self.get(id));
                self.slots[at] = id;
            }
        }
        let at = self.slot(name);
        if self.slots[at] == NONE {
            self.slots[at] = self.ends.len() as u32;
            self.bytes.extend_from_slice(name);
            self.ends.push(self.bytes.len() as u32);
        }
        self.slots[at]
    }
}

/// One of the dates of an item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Moment {
    Modified,
    Created,
    Accessed,
    /// When Snout last saw the item change.
    Seen,
}

/// What is kept of an item besides the name and the place. The dates are seconds since 1970, and zero means there is none.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Data {
    pub size: u64,
    pub modified: u32,
    pub created: u32,
    pub accessed: u32,
    /// Zero also for those that haven't changed since the index was built.
    pub seen: u32,
    /// Only those of [`attributes::KEPT`](crate::attributes::KEPT) and, in a folder, [`attributes::SHUT`](crate::attributes::SHUT).
    pub attributes: u32,
    /// The number NTFS gives to the permissions of a folder. All those of the disk with the same number can be opened by the same people. Zero for files and where there is no such number.
    pub guard: u32,
}

impl Data {
    pub fn at(&self, moment: Moment) -> u32 {
        match moment {
            Moment::Modified => self.modified,
            Moment::Created => self.created,
            Moment::Accessed => self.accessed,
            Moment::Seen => self.seen,
        }
    }
}

/// An item as it comes off the disk. `parent` is the position of another item of this same builder.
#[derive(Clone, Copy, Debug)]
pub struct Entry {
    pub parent: u32,
    pub is_dir: bool,
    pub data: Data,
    /// Volume and record in the MFT. Only folders need this later.
    pub volume: u8,
    pub record: u32,
}

#[derive(Default)]
pub struct Builder {
    names: Interner,
    name: Vec<u32>,
    parent: Vec<u32>,
    size: Vec<u64>,
    modified: Vec<u32>,
    created: Vec<u32>,
    accessed: Vec<u32>,
    /// The position of each combination in `kinds`. There are few on the whole disk.
    attributes: Vec<u16>,
    kinds: Vec<u32>,
    known_kinds: HashMap<u32, u16>,
    /// Item and date, only for those that have one.
    seen: Vec<(u32, u32)>,
    /// Position, record, volume and guard of the folders, in position order.
    dirs: Vec<(u32, u32, u8, u32)>,
    volumes: Vec<VolumeInfo>,
}

/// The index keeps dates in 32 bits starting here: January 1, 1970. An earlier date becomes zero.
pub const EPOCH: u64 = 11_644_473_600;

impl Builder {
    pub fn len(&self) -> usize {
        self.name.len()
    }

    pub fn is_empty(&self) -> bool {
        self.name.is_empty()
    }

    pub fn push(&mut self, name: &[u8], entry: Entry) -> u32 {
        let at = self.name.len() as u32;
        self.name.push(self.names.intern(name));
        self.parent.push(entry.parent);
        self.size.push(entry.data.size);
        self.modified.push(entry.data.modified);
        self.created.push(entry.data.created);
        self.accessed.push(entry.data.accessed);
        let kind = self.kind(entry.data.attributes);
        self.attributes.push(kind);
        if entry.data.seen != 0 {
            self.seen.push((at, entry.data.seen));
        }
        if entry.is_dir {
            let guard = entry.data.guard;
            self.dirs.push((at, entry.record, entry.volume, guard));
        }
        at
    }

    fn kind(&mut self, attributes: u32) -> u16 {
        if let Some(kind) = self.known_kinds.get(&attributes) {
            return *kind;
        }
        // More combinations than fit would only exist if someone made them on purpose, and then the extra ones become like the first.
        let Ok(kind) = u16::try_from(self.kinds.len()) else {
            return 0;
        };
        self.kinds.push(attributes);
        self.known_kinds.insert(attributes, kind);
        kind
    }

    pub fn set_parent(&mut self, item: u32, parent: u32) {
        self.parent[item as usize] = parent;
    }

    pub fn parent(&self, item: u32) -> u32 {
        self.parent[item as usize]
    }

    pub fn set_size(&mut self, item: u32, size: u64) {
        self.size[item as usize] = size;
    }

    /// Registers a volume whose root has already been inserted with `parent` equal to itself.
    pub fn volume(&mut self, info: VolumeInfo) {
        self.volumes.push(info);
    }

    /// Sorts, compacts and writes. Items whose chain of folders doesn't reach a root are left out.
    pub fn finish(self, path: &Path) -> io::Result<()> {
        let Self {
            names,
            name,
            parent,
            mut size,
            modified,
            created,
            accessed,
            attributes,
            kinds,
            seen,
            dirs,
            mut volumes,
            ..
        } = self;
        let n = name.len();

        let mut is_dir = vec![0u64; n / 64 + 1];
        for (at, ..) in &dirs {
            is_dir[*at as usize >> 6] |= 1 << (at & 63);
        }
        let dir = |i: u32| is_dir[i as usize >> 6] >> (i & 63) & 1 == 1;

        // Alphabetical position of each name.
        let mut order: Vec<u32> = (0..names.ends.len() as u32).collect();
        parallel_sort(&mut order, |a, b| cmp_names(names.get(*a), names.get(*b)));
        let mut name_rank = vec![0u32; order.len()];
        for (rank, id) in order.iter().enumerate() {
            name_rank[*id as usize] = rank as u32;
        }

        // Folders in path order. Those not reached from a root stay with NONE.
        let mut children: Vec<(u32, u32, u32)> = dirs
            .iter()
            .map(|(at, ..)| {
                (
                    parent[*at as usize],
                    name_rank[name[*at as usize] as usize],
                    *at,
                )
            })
            .filter(|(p, _, at)| p == at || (*p != NONE && dir(*p)))
            .collect();
        children.sort_unstable();
        let mut path_rank = vec![NONE; n];
        let mut stack: Vec<u32> = children
            .iter()
            .filter(|(p, _, at)| p == at)
            .map(|c| c.2)
            .collect();
        stack.sort_unstable_by_key(|at| std::cmp::Reverse(name_rank[name[*at as usize] as usize]));
        let mut by_path = Vec::with_capacity(children.len());
        while let Some(at) = stack.pop() {
            path_rank[at as usize] = by_path.len() as u32;
            by_path.push(at);
            let first = children.partition_point(|c| c.0 < at);
            let count = children[first..].iter().take_while(|c| c.0 == at).count();
            stack.extend(
                children[first..first + count]
                    .iter()
                    .rev()
                    .map(|c| c.2)
                    .filter(|c| *c != at),
            );
        }
        drop(children);

        // The size of a folder is the sum of what is inside. Going backwards in path order, children always come before the parent.
        for i in 0..n {
            let p = parent[i];
            if !dir(i as u32) && p != NONE && path_rank[p as usize] != NONE {
                size[p as usize] += size[i];
            }
        }
        for at in by_path.iter().rev() {
            let p = parent[*at as usize];
            if p != *at {
                size[p as usize] += size[*at as usize];
            }
        }

        // Final order: name and, among equal names, path of the folder. The root comes before everything that has the same name.
        let mut keyed: Vec<(u64, u32)> = Vec::with_capacity(n);
        for i in 0..n as u32 {
            let p = parent[i as usize];
            if p == NONE || path_rank[p as usize] == NONE {
                continue;
            }
            let folder = if p == i {
                0
            } else {
                path_rank[p as usize] as u64 + 1
            };
            keyed.push((
                (name_rank[name[i as usize] as usize] as u64) << 32 | folder,
                i,
            ));
        }
        parallel_sort(&mut keyed, |a, b| a.cmp(b));
        let items: Vec<u32> = keyed.iter().map(|k| k.1).collect();
        drop(keyed);
        drop(name_rank);
        let n = items.len();

        // Number of each folder: its position among the folders, in the final order. Reuses the path column, which has already served its purpose.
        let folder_flag = BitVecBuf::new(n, |i| dir(items[i]));
        let mut path_of_folder = Vec::with_capacity(by_path.len());
        for item in items.iter().filter(|i| dir(**i)) {
            path_of_folder.push(path_rank[*item as usize]);
            path_rank[*item as usize] = path_of_folder.len() as u32 - 1;
        }
        let folder_number = path_rank;

        let mut new_names = NamesBuf::default();
        let mut last = NONE;
        let name_start = BitVecBuf::new(n, |i| {
            let id = name[items[i] as usize];
            let starts = id != last;
            if starts {
                new_names.push(names.get(id));
                last = id;
            }
            starts
        });
        drop(names);
        drop(name);
        drop(order);

        let parents = PackedBuf::new(n, |i| {
            folder_number[parent[items[i] as usize] as usize] as u64
        });
        drop(parent);
        let sizes = PackedBuf::new(n, |i| size[items[i] as usize]);
        drop(size);
        let times = PackedBuf::new(n, |i| modified[items[i] as usize] as u64);
        drop(modified);
        let births = PackedBuf::new(n, |i| created[items[i] as usize] as u64);
        drop(created);
        let reads = PackedBuf::new(n, |i| accessed[items[i] as usize] as u64);
        drop(accessed);
        // The most common combination gets number zero, and the others the following ones: that way almost all fit in a few bits.
        let mut uses = vec![0usize; kinds.len()];
        items
            .iter()
            .for_each(|i| uses[attributes[*i as usize] as usize] += 1);
        let mut common: Vec<u16> = (0..kinds.len()).map(|k| k as u16).collect();
        common.sort_by_key(|k| std::cmp::Reverse(uses[*k as usize]));
        let mut place = vec![0u64; kinds.len()];
        for (at, kind) in common.iter().enumerate() {
            place[*kind as usize] = at as u64;
        }
        let kinds: Vec<u32> = common.iter().map(|k| kinds[*k as usize]).collect();
        let flags = PackedBuf::new(n, |i| place[attributes[items[i] as usize] as usize]);
        drop(attributes);
        let changes = PackedBuf::new(n, |i| {
            let at = seen.binary_search_by_key(&items[i], |s| s.0);
            at.map_or(0, |at| seen[at].1 as u64)
        });
        drop(items);

        // Record in the MFT → folder, to find the folder mentioned in the change journal.
        let mut records: Vec<(u8, u32, u32)> = dirs
            .iter()
            .filter(|(at, ..)| folder_number[*at as usize] != NONE)
            .map(|(at, record, volume, _)| (*volume, *record, folder_number[*at as usize]))
            .collect();
        records.sort_unstable();
        let mut guards: Vec<u32> = Vec::new();
        let mut known_guards: HashMap<(u8, u32), u32> = HashMap::new();
        let mut guard_of_folder = vec![0u32; path_of_folder.len()];
        for (at, _, volume, guard) in &dirs {
            let folder = folder_number[*at as usize];
            if folder != NONE {
                let next = known_guards.len() as u32;
                guard_of_folder[folder as usize] =
                    *known_guards.entry((*volume, *guard)).or_insert_with(|| {
                        guards.extend([*volume as u32, *guard]);
                        next
                    });
            }
        }
        let guard_numbers = PackedBuf::new(guard_of_folder.len(), |i| guard_of_folder[i] as u64);
        for (v, info) in volumes.iter_mut().enumerate() {
            info.first_record = records.partition_point(|r| (r.0 as usize) < v) as u32;
            info.records =
                records.partition_point(|r| r.0 as usize <= v) as u32 - info.first_record;
            info.root = folder_number[info.root as usize];
        }
        let record: Vec<u32> = records.iter().map(|r| r.1).collect();
        let record_folder = PackedBuf::new(records.len(), |i| records[i].2 as u64);
        let path_order = PackedBuf::new(path_of_folder.len(), |i| path_of_folder[i] as u64);

        write_file(
            path,
            Header {
                items: n as u64,
                names: new_names.len as u64,
                folders: path_of_folder.len() as u64,
            },
            &volumes,
            &[
                Section::Bytes(&new_names.bytes),
                Section::U32(&new_names.blocks),
                Section::Bits(&name_start),
                Section::Bits(&folder_flag),
                Section::Packed(&parents),
                Section::Packed(&sizes),
                Section::Packed(&times),
                Section::Packed(&path_order),
                Section::U32(&record),
                Section::Packed(&record_folder),
                Section::Packed(&births),
                Section::Packed(&reads),
                Section::Packed(&flags),
                Section::U32(&kinds),
                Section::Packed(&changes),
                Section::Packed(&guard_numbers),
                Section::U32(&guards),
            ],
        )
    }
}

pub fn short_time(seconds: u64) -> u32 {
    u32::try_from(seconds.saturating_sub(EPOCH)).unwrap_or(u32::MAX)
}

pub fn threads() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get())
}

/// Sorts pieces in parallel and merges them. `sort_unstable` on each piece avoids the extra memory of stable sorting.
pub fn parallel_sort<T: Copy + Send + Sync>(
    items: &mut Vec<T>,
    cmp: impl Fn(&T, &T) -> std::cmp::Ordering + Sync,
) {
    let size = items.len().div_ceil(threads()).max(4096);
    if items.len() <= size {
        return items.sort_unstable_by(cmp);
    }
    std::thread::scope(|s| {
        for chunk in items.chunks_mut(size) {
            s.spawn(|| chunk.sort_unstable_by(&cmp));
        }
    });
    let mut size = size;
    while size < items.len() {
        let mut out: Vec<T> = Vec::with_capacity(items.len());
        std::thread::scope(|s| {
            let cmp = &cmp;
            let mut spare = &mut out.spare_capacity_mut()[..items.len()];
            for pair in items.chunks(size * 2) {
                let (dest, rest) = spare.split_at_mut(pair.len());
                spare = rest;
                s.spawn(move || {
                    let (a, b) = pair.split_at(size.min(pair.len()));
                    let (mut i, mut j) = (0, 0);
                    for slot in dest {
                        let left = j == b.len() || (i < a.len() && cmp(&a[i], &b[j]).is_le());
                        slot.write(if left { a[i] } else { b[j] });
                        if left { i += 1 } else { j += 1 }
                    }
                });
            }
        });
        // SAFETY: the threads above wrote every position of `0..items.len()`.
        unsafe { out.set_len(items.len()) };
        *items = out;
        size *= 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interner_does_not_repeat_and_returns_the_original() {
        let mut names = Interner::default();
        let ids: Vec<u32> = (0..9000)
            .map(|i| names.intern(format!("nome {}", i % 3000).as_bytes()))
            .collect();
        assert_eq!(names.ends.len(), 3000);
        for (i, id) in ids.iter().enumerate() {
            assert_eq!(names.get(*id), format!("nome {}", i % 3000).as_bytes());
        }
        assert_eq!(names.intern(b""), 3000);
        assert_eq!(names.get(3000), b"");
    }

    #[test]
    fn parallel_sort_matches_the_ordinary_one() {
        for n in [0usize, 1, 4096, 4097, 50_000] {
            let mut items: Vec<u32> = (0..n as u32)
                .map(|i| i.wrapping_mul(2_654_435_761) >> 4)
                .collect();
            let mut expected = items.clone();
            expected.sort_unstable();
            parallel_sort(&mut items, |a, b| a.cmp(b));
            assert_eq!(items, expected);
        }
    }

    #[test]
    fn out_of_range_date_does_not_overflow() {
        assert_eq!(short_time(0), 0);
        assert_eq!(short_time(EPOCH + 5), 5);
        assert_eq!(short_time(u64::MAX), u32::MAX);
    }
}
