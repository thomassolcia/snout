//! Full scan of a volume: turns MFT records into index items.

use crate::build::{Builder, Data, Entry, NONE};
use crate::fold::utf16le_into;
use crate::index::VolumeInfo;
use crate::journal::Change;
use crate::mft::{ROOT, Record, is_internal, restore_sectors};
use std::collections::HashMap;

/// File with attributes spread over more than one record. The parts may arrive in any order, so it is only completed at the end.
struct Split {
    record: u32,
    is_dir: bool,
    data: Data,
    items: std::ops::Range<u32>,
}

/// Name found in a continuation record.
struct LooseName {
    base: u32,
    parent: u32,
    name: Vec<u8>,
}

pub struct Scanner<'b> {
    builder: &'b mut Builder,
    volume: u8,
    label: String,
    first_item: usize,
    /// Record → item, only for folders.
    folders: Vec<u32>,
    split: Vec<Split>,
    loose: Vec<LooseName>,
    loose_sizes: Vec<(u32, u64)>,
    /// Record → sequence and date of the last change journal line about it.
    seen: HashMap<u32, (u16, u32)>,
    name: Vec<u8>,
}

impl<'b> Scanner<'b> {
    /// `label` is the name shown for the root, such as `C:`.
    pub fn new(builder: &'b mut Builder, volume: u8, label: &str, records: usize) -> Self {
        Self {
            first_item: builder.len(),
            builder,
            volume,
            label: label.to_owned(),
            folders: vec![NONE; records],
            split: Vec::new(),
            loose: Vec::new(),
            loose_sizes: Vec::new(),
            seen: HashMap::new(),
            name: Vec::new(),
        }
    }

    /// Change journal lines that will be reread after the scan, from oldest to newest. Without their date already in the index, each file cited would stay in memory as a change.
    pub fn note(&mut self, changes: &[Change]) {
        for change in changes.iter().filter(|change| !change.is_guard()) {
            let last = (change.sequence, change.time);
            self.seen.insert(change.record, last);
        }
    }

    pub fn record(&mut self, number: u64, raw: &mut [u8]) {
        // Without the `$Extend` folder in the index, what is inside it has no parent and does not go in either.
        if is_internal(number) || !restore_sectors(raw) {
            return;
        }
        let (Ok(number), Some(record)) = (u32::try_from(number), Record::parse(raw)) else {
            return;
        };
        if let Some(base) = record.base {
            let Ok(base) = u32::try_from(base) else {
                return;
            };
            self.loose_sizes
                .extend(record.size.map(|size| (base, size)));
            for link in &record.links {
                let mut name = Vec::new();
                utf16le_into(link.name, &mut name);
                self.loose.push(LooseName {
                    base,
                    parent: link.parent as u32,
                    name,
                });
            }
            return;
        }
        let first = self.builder.len() as u32;
        let mut data = record.data();
        if let Some((sequence, time)) = self.seen.get(&number)
            && *sequence == record.sequence
        {
            data.seen = *time;
        }
        if number as u64 == ROOT {
            let label = std::mem::take(&mut self.label);
            self.add(number, number, label.as_bytes(), true, data);
        } else {
            let mut name = std::mem::take(&mut self.name);
            for link in &record.links {
                name.clear();
                utf16le_into(link.name, &mut name);
                self.add(number, link.parent as u32, &name, record.is_dir, data);
            }
            self.name = name;
        }
        if record.list.is_some() {
            let items = first..self.builder.len() as u32;
            self.split.push(Split {
                record: number,
                is_dir: record.is_dir,
                data,
                items,
            });
        }
    }

    /// The parent stays as a record number until the end, because the folder may show up after the file.
    fn add(&mut self, record: u32, parent: u32, name: &[u8], is_dir: bool, mut data: Data) {
        if is_dir {
            data.size = 0;
        }
        let entry = Entry {
            parent,
            is_dir,
            data,
            volume: self.volume,
            record,
        };
        let item = self.builder.push(name, entry);
        if is_dir {
            if self.folders.len() <= record as usize {
                self.folders.resize(record as usize + 1, NONE);
            }
            self.folders[record as usize] = item;
        }
    }

    /// Completes the spread-out files, links each item to its folder and registers the volume. Returns `false` if the root did not show up.
    pub fn finish(mut self, mut info: VolumeInfo) -> bool {
        self.split.sort_unstable_by_key(|s| s.record);
        let mut split = std::mem::take(&mut self.split);
        for (base, size) in std::mem::take(&mut self.loose_sizes) {
            if let Ok(at) = split.binary_search_by_key(&base, |s| s.record) {
                split[at].data.size = size;
                if !split[at].is_dir {
                    for item in split[at].items.clone() {
                        self.builder.set_size(item, size);
                    }
                }
            }
        }
        for loose in std::mem::take(&mut self.loose) {
            if let Ok(at) = split.binary_search_by_key(&loose.base, |s| s.record) {
                let s = &split[at];
                self.add(loose.base, loose.parent, &loose.name, s.is_dir, s.data);
            }
        }
        for item in self.first_item..self.builder.len() {
            let record = self.builder.parent(item as u32) as usize;
            let folder = self.folders.get(record).copied().unwrap_or(NONE);
            self.builder.set_parent(item as u32, folder);
        }
        info.root = self.folders.get(ROOT as usize).copied().unwrap_or(NONE);
        let found = info.root != NONE;
        if found {
            self.builder.volume(info);
        }
        found
    }
}
