//! What is only known about an item by looking at the folders around it: how deep it is and what there is inside each folder.
//!
//! None of this is stored. Each search that needs it builds its own, with a place for each folder in the catalog's single numbering, and throws it away at the end.

use crate::build::threads;
use crate::catalog::Catalog;
use crate::search::{Hits, units};
use crate::terms::{Kin, Within};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// What a search asks about the folders.
#[derive(Default)]
pub(crate) struct Needs {
    pub depth: bool,
    pub length: bool,
    pub counts: bool,
    /// Also what there is at any level below each one.
    pub below: bool,
}

/// No hit in this folder, and more than one.
const NOBODY: u32 = u32::MAX;
const MANY: u32 = u32::MAX - 1;

/// Who has as a relative what an inner search found.
enum Relatives {
    /// The folders that have it, directly in them or at any level.
    Holders(Vec<bool>),
    /// The folders in which whoever is inside has it.
    Homes(Vec<bool>),
    /// The only hit of each folder, so it doesn't count as its own sibling.
    Mates(Vec<u32>),
}

/// How many files and how many folders there are in each folder.
#[derive(Default)]
struct Counts {
    files: Vec<u32>,
    folders: Vec<u32>,
}

impl Counts {
    fn get(&self, slot: usize, what: Within) -> u64 {
        let (files, folders) = (self.files[slot] as u64, self.folders[slot] as u64);
        match what {
            Within::All => files + folders,
            Within::Files => files,
            Within::Folders => folders,
        }
    }
}

#[derive(Default)]
pub(crate) struct Tree {
    depths: Vec<u32>,
    /// The length of each folder's path.
    lengths: Vec<u32>,
    direct: Counts,
    below: Counts,
    /// One for each kinship of the search.
    relatives: Vec<Relatives>,
}

impl Tree {
    /// How many folders there are above what is in this one.
    pub fn depth_in(&self, slot: usize) -> u64 {
        self.depths[slot] as u64 + 1
    }

    /// How many characters this folder's path has.
    pub fn length(&self, slot: usize) -> u64 {
        self.lengths[slot] as u64
    }

    /// How many children or descendants the folder at this place has.
    pub fn count(&self, slot: usize, kin: Kin, what: Within) -> u64 {
        let counts = if kin == Kin::Descendant {
            &self.below
        } else {
            &self.direct
        };
        counts.get(slot, what)
    }

    /// Whether this item has the relative the search at this position looks for. `own` is its place, if it is a folder, and `up` that of the folder it is in, which a disk doesn't have.
    pub fn is_related(
        &self,
        at: usize,
        item: u32,
        own: impl Fn() -> usize,
        up: Option<usize>,
    ) -> bool {
        match &self.relatives[at] {
            Relatives::Holders(has) => has[own()],
            Relatives::Homes(has) => up.is_some_and(|up| has[up]),
            Relatives::Mates(only) => up.is_some_and(|up| ![NOBODY, item].contains(&only[up])),
        }
    }
}

impl Catalog {
    pub(crate) fn tree(&self, needs: Needs, inside: &[(Kin, Hits)]) -> Tree {
        let mut out = Tree::default();
        if needs.depth {
            out.depths = summed(&self.ups(), |_, is_root| !is_root as u32);
        }
        if needs.length {
            let mut name = Vec::new();
            out.lengths = summed(&self.ups(), |slot, is_root| {
                self.read_name(self.slot_ref(slot), &mut name);
                units(&name) as u32 + !is_root as u32
            });
        }
        if needs.counts || needs.below {
            out.direct = self.counts();
        }
        if needs.below {
            let up = self.ups();
            out.below = Counts {
                files: gathered(&up, &out.direct.files),
                folders: gathered(&up, &out.direct.folders),
            };
        }
        let relatives = inside.iter().map(|(kin, hits)| self.relatives(*kin, hits));
        out.relatives = relatives.collect();
        out
    }

    /// How many files and how many folders there are directly in each folder.
    fn counts(&self) -> Counts {
        let v = self.view();
        let slots = v.folders + self.recent.len();
        let empty = || (0..slots).map(|_| AtomicU32::new(0)).collect::<Vec<_>>();
        let (files, folders) = (empty(), empty());
        let add = |item: u32| {
            let list = if self.is_dir(item) { &folders } else { &files };
            list[self.parent_slot(item)].fetch_add(1, Relaxed);
        };
        let size = self.removed.len().div_ceil(threads()).max(256);
        std::thread::scope(|s| {
            for (part, removed) in self.removed.chunks(size).enumerate() {
                let add = &add;
                s.spawn(move || {
                    for (i, removed) in removed.iter().enumerate() {
                        let first = (part * size + i) * 64;
                        for item in first..(first + 64).min(v.items) {
                            if removed >> (item & 63) & 1 == 0 {
                                add(item as u32);
                            }
                        }
                    }
                });
            }
        });
        let recent = self.recent.iter().enumerate();
        recent
            .filter(|(_, r)| r.alive)
            .for_each(|(at, _)| add(Self::recent_ref(at)));
        let plain = |list: Vec<AtomicU32>| list.into_iter().map(AtomicU32::into_inner);
        let mut folders: Vec<u32> = plain(folders).collect();
        // The root of a disk is listed as being inside itself.
        for volume in v.volumes {
            folders[volume.root as usize] -= 1;
        }
        Counts {
            files: plain(files).collect(),
            folders,
        }
    }

    fn relatives(&self, kin: Kin, hits: &Hits) -> Relatives {
        let slots = self.view().folders + self.recent.len();
        let hits = hits.page(0..hits.len());
        // A disk is inside nothing.
        let inner = hits.iter().filter(|item| self.parent(**item) != **item);
        let homes = inner.map(|item| (*item, self.parent_slot(*item)));
        match kin {
            Kin::Child => {
                let mut has = vec![false; slots];
                homes.for_each(|(_, up)| has[up] = true);
                Relatives::Holders(has)
            }
            Kin::Descendant => {
                let (up, mut has) = (self.ups(), vec![false; slots]);
                for (_, mut slot) in homes {
                    while !has[slot] {
                        has[slot] = true;
                        slot = up[slot] as usize;
                    }
                }
                Relatives::Holders(has)
            }
            Kin::Parent | Kin::Ancestor => {
                let mut has = vec![false; slots];
                let folders = hits.iter().filter(|item| self.is_dir(**item));
                folders.for_each(|item| has[self.slot(*item)] = true);
                if kin == Kin::Ancestor {
                    let above = summed(&self.ups(), |slot, _| has[slot] as u32);
                    has = above.into_iter().map(|count| count > 0).collect();
                }
                Relatives::Homes(has)
            }
            Kin::Sibling => {
                let mut only = vec![NOBODY; slots];
                for (item, up) in homes {
                    only[up] = if only[up] == NOBODY { item } else { MANY };
                }
                Relatives::Mates(only)
            }
        }
    }
}

/// Adds up, for each folder, what `own` is worth in it and in all the ones below it.
fn gathered(up: &[u32], own: &[u32]) -> Vec<u32> {
    let mut out = own.to_vec();
    let is_root = |slot: usize| up[slot] as usize == slot;
    // A folder only passes the count on after receiving that of all the ones below.
    let mut waiting = vec![0u32; up.len()];
    let inner = (0..up.len()).filter(|slot| !is_root(*slot));
    inner.for_each(|slot| waiting[up[slot] as usize] += 1);
    let mut ready: Vec<usize> = (0..up.len()).filter(|slot| waiting[*slot] == 0).collect();
    while let Some(slot) = ready.pop() {
        if is_root(slot) {
            continue;
        }
        let above = up[slot] as usize;
        out[above] += out[slot];
        waiting[above] -= 1;
        if waiting[above] == 0 {
            ready.push(above);
        }
    }
    out
}

/// Adds up, for each folder, what it and the ones above are worth. `own` receives the folder and whether it is a root, which is in itself.
fn summed(up: &[u32], mut own: impl FnMut(usize, bool) -> u32) -> Vec<u32> {
    const NOT_YET: u32 = u32::MAX;
    let mut out = vec![NOT_YET; up.len()];
    let mut climb = Vec::new();
    for start in 0..up.len() {
        let mut slot = start;
        while out[slot] == NOT_YET {
            if up[slot] as usize == slot {
                out[slot] = own(slot, true);
                break;
            }
            climb.push(slot);
            slot = up[slot] as usize;
        }
        let mut sum = out[slot];
        while let Some(slot) = climb.pop() {
            sum += own(slot, false);
            out[slot] = sum;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn depths(up: &[u32]) -> Vec<u32> {
        summed(up, |_, is_root| !is_root as u32)
    }

    #[test]
    fn folder_gathers_what_is_in_all_the_ones_below() {
        //    1 is a root, 0 is in it, 3 in 0 and 2 in 3; 4 is another root.
        let below = gathered(&[1, 1, 3, 0, 4], &[1, 10, 100, 1000, 7]);
        assert_eq!(below, [1101, 1111, 100, 1100, 7]);
        assert_eq!(gathered(&[], &[]), []);
        let chain: Vec<u32> = (0..100_000u32).map(|i| i.saturating_sub(1)).collect();
        assert_eq!(gathered(&chain, &vec![1; 100_000])[0], 100_000);
    }

    #[test]
    fn depth_counts_the_folders_above() {
        //    1 is a root, 0 is in it, 3 in 0 and 2 in 3; 4 is another root.
        assert_eq!(depths(&[1, 1, 3, 0, 4]), [1, 0, 3, 2, 0]);
        assert_eq!(depths(&[]), []);
        let chain: Vec<u32> = (0..100_000u32).map(|i| i.saturating_sub(1)).collect();
        assert_eq!(depths(&chain)[99_999], 99_999);
        let names = [5, 2, 1, 3, 9];
        let lengths = summed(&[1, 1, 3, 0, 4], |slot, _| names[slot]);
        assert_eq!(lengths, [7, 2, 11, 10, 9]);
    }
}
