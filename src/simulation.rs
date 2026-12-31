//! A fake disk to test the whole engine: scan, search, sorting, journal and merge.
//!
//! The disk changes at random (with fixed seeds) and the catalog follows in pieces, almost always looking at a state newer than the journal line in hand, as happens on Windows. The result is compared with a direct listing of the disk.

use crate::build::{Builder, Data, EPOCH, Entry, Moment};
use crate::calendar::{self, Calendar, Day, Habits};
use crate::catalog::{Catalog, Fresh, State};
use crate::changes::News;
use crate::chosen::{Chosen, Selection};
use crate::fold::{cmp_names, folded};
use crate::how::{Manner, Manners};
use crate::index::VolumeInfo;
use crate::journal::{
    BASIC_INFO_CHANGE, Change, DATA_EXTEND, FILE_CREATE, FILE_DELETE, HARD_LINK_CHANGE,
    RENAME_NEW_NAME, RENAME_OLD_NAME, SECURITY_CHANGE,
};
use crate::kind::{Kind, extension};
use crate::listing::{self, Listing};
use crate::local::{Known, Want, divide};
use crate::mft::fake;
use crate::protocol::{
    Alter, Ask, DiskInfo, Keep, MAX_NEWS, MAX_REPLY, MAX_ROWS, PIECE, Reply, Request, Results,
    Search, Standing, read_message, write_message,
};
use crate::scan::Scanner;
use crate::search::{Hits, Order};
use crate::server::{Caller, DENIED, Engine, Gate, Hear, Place, Sight, Sound, Source, Turn};
use crate::slash;
use crate::slash::test::{ask, back, way, ways};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering as Atomic};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

/// The real search, with its text converted to the system the test runs on.
struct Query;

impl Query {
    fn parse(text: &str) -> crate::search::Query {
        crate::search::Query::parse(&ask(text))
    }

    fn read(text: &str, calendar: &Calendar) -> crate::search::Query {
        crate::search::Query::read(&ask(text), calendar)
    }

    fn read_as(text: &str, manners: Manners, calendar: &Calendar) -> crate::search::Query {
        crate::search::Query::read_as(&ask(text), manners, calendar)
    }
}

const ROOT: u32 = 5;
/// December 31, 2023. Each change on the disk advances almost three hours, so the search by date has different days and months.
const START: u64 = EPOCH + 1_704_000_000;
const TICK: u64 = 10_007;
/// NTFS internal folder where what was deleted while someone was still using it goes.
const HIDDEN: u32 = 11;
const NAMES: &[&str] = &[
    "a",
    "b",
    "A",
    "É",
    "e",
    "ab",
    "foto.jpg",
    "Foto (1).JPG",
    "relatório final.pdf",
    "Relatorio",
    "node_modules",
    "índice",
    "日本",
    "🎉 festa",
    "x y",
    ".git",
    "b.a",
    "z",
];

#[derive(Clone)]
struct Node {
    sequence: u16,
    is_dir: bool,
    size: u64,
    modified: u64,
    created: u64,
    accessed: u64,
    attributes: u32,
    /// The number of its permissions on this disk.
    guard: u32,
    links: Vec<(u32, String)>,
}

impl Node {
    fn data(&self) -> Data {
        let time = |time: u64| (time - EPOCH) as u32;
        Data {
            size: self.size,
            modified: time(self.modified),
            created: time(self.created),
            accessed: time(self.accessed),
            seen: 0,
            attributes: self.attributes,
            guard: if self.is_dir { self.guard } else { 0 },
        }
    }
}

/// The permissions of the roots. The other folders have these or one of the next ones.
const OPEN: u32 = 256;
const GUARDS: usize = 6;

fn roll(seed: &mut u64, limit: usize) -> usize {
    *seed = seed
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    ((*seed >> 33) % limit as u64) as usize
}

struct Disk {
    label: &'static str,
    nodes: BTreeMap<u32, Node>,
    sequences: HashMap<u32, u16>,
    journal: Vec<Change>,
    /// Everything that has gone through the journal, and the sequence the folder's record had at the time.
    past: Vec<(Change, u16)>,
    /// The date of the last journal line already delivered about each record and sequence.
    seen: HashMap<(u32, u16), u32>,
    seed: u64,
    /// Apart, so the permissions don't change what each seed does with the files.
    guard_seed: u64,
    clock: u64,
}

/// Path, whether it is a folder, size, modification date and the rest: creation, access, the change Snout saw and attributes.
type Row = (String, bool, u64, u32, [u32; 4]);

/// Without a journal, the change has the date of when the disk was read, and the disk here doesn't know which that was. There is a test just for it.
const WALKED: &str = "E:";

fn rest(path: &str, data: &Data) -> [u32; 4] {
    let seen = if path.starts_with(WALKED) {
        0
    } else {
        data.seen
    };
    [data.created, data.accessed, seen, data.attributes]
}

impl Disk {
    fn new(label: &'static str, seed: u64) -> Self {
        let root = Node {
            sequence: 5,
            is_dir: true,
            size: 0,
            modified: EPOCH + 1,
            created: EPOCH + 1,
            accessed: EPOCH + 1,
            attributes: 0x6,
            guard: OPEN,
            links: vec![(ROOT, ".".into())],
        };
        let mut disk = Self {
            label,
            nodes: BTreeMap::from([(ROOT, root)]),
            sequences: HashMap::new(),
            journal: Vec::new(),
            past: Vec::new(),
            seen: HashMap::new(),
            seed: seed * 2 + 1,
            guard_seed: seed * 2 + 1,
            clock: START,
        };
        for _ in 0..60 {
            disk.create();
        }
        disk
    }

    fn random(&mut self, limit: usize) -> usize {
        roll(&mut self.seed, limit)
    }

    /// Creating, renaming or deleting changes the folder's date, but the journal brings no line about it.
    fn log(&mut self, record: u32, parent: u32, name: &str, reason: u32) {
        if ![DATA_EXTEND, BASIC_INFO_CHANGE, SECURITY_CHANGE].contains(&reason) {
            self.clock += TICK;
            let clock = self.clock;
            if let Some(folder) = self.nodes.get_mut(&parent) {
                folder.modified = clock;
            }
        }
        let node = &self.nodes[&record];
        let change = Change {
            record,
            sequence: node.sequence,
            parent,
            reason,
            time: (self.clock - EPOCH) as u32,
            is_dir: node.is_dir,
            name: name.as_bytes().to_vec(),
        };
        let folder = self.nodes.get(&parent).map_or(0, |folder| folder.sequence);
        self.past.push((change.clone(), folder));
        self.journal.push(change);
    }

    /// The next journal lines.
    fn take(&mut self, count: usize) -> Vec<Change> {
        let out: Vec<Change> = self.journal.drain(..count).collect();
        for c in out.iter().filter(|c| !c.is_guard()) {
            self.seen.insert((c.record, c.sequence), c.time);
        }
        out
    }

    fn take_all(&mut self) -> Vec<Change> {
        self.take(self.journal.len())
    }

    fn pick(&mut self, is_dir: bool) -> Option<u32> {
        let all: Vec<u32> = self
            .nodes
            .iter()
            .filter(|(_, n)| n.is_dir == is_dir && n.links[0].0 != HIDDEN)
            .map(|(r, _)| *r)
            .collect();
        if all.is_empty() {
            None
        } else {
            Some(all[self.random(all.len())])
        }
    }

    fn free_place(&mut self) -> Option<(u32, String)> {
        let parent = self.pick(true)?;
        let name = NAMES[self.random(NAMES.len())].to_string();
        let taken = self
            .nodes
            .values()
            .any(|n| n.links.contains(&(parent, name.clone())));
        (!taken).then_some((parent, name))
    }

    fn create(&mut self) {
        let Some((parent, name)) = self.free_place() else {
            return;
        };
        // NTFS reuses the lowest free record, and that is what confuses whoever doesn't look at the sequence.
        let record = (24..).find(|r| !self.nodes.contains_key(r)).unwrap();
        let sequence = self.sequences.entry(record).or_insert(0);
        *sequence += 1;
        let sequence = *sequence;
        let is_dir = self.random(3) == 0;
        // A size that repeats a lot, so there are equal files in different folders.
        let size = match self.random(5000) as u64 {
            _ if is_dir => 0,
            size if size % 4 == 0 => 1234,
            size => size,
        };
        self.clock += TICK;
        let attributes = self.some_attributes();
        let guard = self.some_guard(parent);
        let links = vec![(parent, name.clone())];
        self.nodes.insert(
            record,
            Node {
                sequence,
                is_dir,
                size,
                modified: self.clock,
                created: self.clock,
                accessed: self.clock,
                attributes,
                guard,
                links,
            },
        );
        self.log(record, parent, &name, FILE_CREATE);
    }

    fn some_attributes(&mut self) -> u32 {
        [0x20, 0x20, 0x20, 0, 0x22, 0x21, 0x27, 0x2020][self.random(8)]
    }

    /// Almost always the ones of the folder it is in.
    fn some_guard(&mut self, parent: u32) -> u32 {
        match roll(&mut self.guard_seed, 3) {
            0 => OPEN + roll(&mut self.guard_seed, GUARDS) as u32,
            _ => self.nodes[&parent].guard,
        }
    }

    /// Changing who can open it.
    fn guard(&mut self) {
        let is_dir = roll(&mut self.guard_seed, 4) != 0;
        let shown = self.nodes.iter().filter(|(record, node)| {
            **record != ROOT && node.is_dir == is_dir && node.links[0].0 != HIDDEN
        });
        let all: Vec<u32> = shown.map(|(record, _)| *record).collect();
        if !all.is_empty() {
            let record = all[roll(&mut self.guard_seed, all.len())];
            let guard = OPEN + roll(&mut self.guard_seed, GUARDS) as u32;
            self.guard_with(record, guard);
        }
    }

    fn guard_with(&mut self, record: u32, guard: u32) {
        self.nodes.get_mut(&record).unwrap().guard = guard;
        let (parent, name) = self.nodes[&record].links[0].clone();
        self.log(record, parent, &name, SECURITY_CHANGE);
    }

    /// Changing a date or an attribute, without touching the contents.
    fn touch(&mut self) {
        let is_dir = self.random(2) == 0;
        let Some(record) = self.pick(is_dir) else {
            return;
        };
        self.clock += TICK;
        let attributes = self.some_attributes();
        let what = self.random(3);
        let clock = self.clock;
        let node = self.nodes.get_mut(&record).unwrap();
        match what {
            0 => node.attributes = attributes,
            1 => node.created = clock - 40 * TICK,
            _ => node.accessed = clock,
        }
        let (parent, name) = node.links[0].clone();
        self.log(record, parent, &name, BASIC_INFO_CHANGE);
    }

    fn write(&mut self) {
        let Some(record) = self.pick(false) else {
            return;
        };
        let size = [0, 10, 70_000, 9_000_000_000][self.random(4)];
        self.clock += TICK;
        let clock = self.clock;
        let node = self.nodes.get_mut(&record).unwrap();
        (node.size, node.modified) = (size, clock);
        let (parent, name) = node.links[0].clone();
        self.log(record, parent, &name, DATA_EXTEND);
    }

    fn is_inside(&self, mut folder: u32, of: u32) -> bool {
        while folder != ROOT {
            if folder == of {
                return true;
            }
            folder = self.nodes[&folder].links[0].0;
        }
        false
    }

    fn rename(&mut self) {
        let is_dir = self.random(2) == 0;
        let Some(record) = self.pick(is_dir).filter(|r| *r != ROOT) else {
            return;
        };
        let Some((parent, name)) = self.free_place() else {
            return;
        };
        if is_dir && self.is_inside(parent, record) {
            return;
        }
        let at = self.random(self.nodes[&record].links.len());
        self.rename_to(record, at, parent, &name);
    }

    fn rename_to(&mut self, record: u32, link: usize, parent: u32, name: &str) {
        let (old_parent, old_name) = self.nodes[&record].links[link].clone();
        self.log(record, old_parent, &old_name, RENAME_OLD_NAME);
        self.nodes.get_mut(&record).unwrap().links[link] = (parent, name.to_owned());
        self.log(record, parent, name, RENAME_NEW_NAME);
    }

    /// Editors' safe save: writes beside it, moves the original out of the way and puts the new one in place.
    fn safe_save(&mut self) {
        let Some(old) = self.pick(false) else { return };
        let (parent, name) = self.nodes[&old].links[0].clone();
        let before = self.nodes.len();
        self.create();
        if self.nodes.len() == before {
            return;
        }
        let new = self.journal.last().unwrap().record;
        if self.nodes[&new].is_dir {
            return;
        }
        self.unlink(old, 0);
        let (temp_parent, temp) = self.nodes[&new].links[0].clone();
        self.log(new, temp_parent, &temp, RENAME_OLD_NAME);
        self.nodes.get_mut(&new).unwrap().links[0] = (parent, name.clone());
        self.log(new, parent, &name, RENAME_NEW_NAME);
    }

    fn hard_link(&mut self) {
        let Some(record) = self.pick(false) else {
            return;
        };
        let Some((parent, name)) = self.free_place() else {
            return;
        };
        self.nodes
            .get_mut(&record)
            .unwrap()
            .links
            .push((parent, name.clone()));
        self.log(record, parent, &name, HARD_LINK_CHANGE);
    }

    fn unlink(&mut self, record: u32, link: usize) {
        let (parent, name) = self.nodes[&record].links[link].clone();
        let is_last = self.nodes[&record].links.len() == 1;
        self.log(
            record,
            parent,
            &name,
            if is_last {
                FILE_DELETE
            } else {
                HARD_LINK_CHANGE
            },
        );
        let node = self.nodes.get_mut(&record).unwrap();
        node.links.remove(link);
        if node.links.is_empty() {
            self.nodes.remove(&record);
        }
    }

    fn delete(&mut self) {
        let is_dir = self.random(4) == 0;
        let Some(record) = self.pick(is_dir).filter(|r| *r != ROOT) else {
            return;
        };
        if is_dir {
            self.delete_tree(record);
        } else {
            let link = self.random(self.nodes[&record].links.len());
            self.unlink(record, link);
        }
    }

    fn delete_tree(&mut self, folder: u32) {
        let child = |disk: &Self| {
            disk.nodes.iter().find_map(|(r, n)| {
                Some((*r, n.links.iter().position(|l| l.0 == folder)?, n.is_dir))
            })
        };
        while let Some((record, link, is_dir)) = child(self) {
            if is_dir {
                self.delete_tree(record)
            } else {
                self.unlink(record, link)
            }
        }
        self.unlink(folder, 0);
    }

    /// Deleting with the file still open: it leaves the folder right away, but the record only goes later.
    fn delete_in_use(&mut self) {
        let is_dir = self.random(2) == 0;
        let Some(record) = self.pick(is_dir).filter(|r| *r != ROOT) else {
            return;
        };
        let has_children = self
            .nodes
            .values()
            .any(|n| n.links.iter().any(|l| l.0 == record));
        if has_children || self.nodes[&record].links.len() > 1 {
            return;
        }
        let (parent, name) = self.nodes[&record].links[0].clone();
        self.log(record, parent, &name, RENAME_OLD_NAME);
        let hidden = format!("{record:08X}");
        self.nodes.get_mut(&record).unwrap().links[0] = (HIDDEN, hidden.clone());
        self.log(record, HIDDEN, &hidden, RENAME_NEW_NAME);
    }

    fn close(&mut self) {
        let hidden = self
            .nodes
            .iter()
            .find(|(_, n)| n.links[0].0 == HIDDEN)
            .map(|(r, _)| *r);
        if let Some(record) = hidden {
            self.unlink(record, 0);
        }
    }

    fn step(&mut self) {
        if roll(&mut self.guard_seed, 12) == 0 {
            self.guard();
        }
        match self.random(13) {
            0..3 => self.create(),
            3 => self.write(),
            4..6 => self.rename(),
            6 => self.safe_save(),
            7 => self.hard_link(),
            8 => self.delete_in_use(),
            9 => self.close(),
            10 => self.touch(),
            _ => self.delete(),
        }
    }

    fn state(&self, record: u32) -> Option<State> {
        let node = self.nodes.get(&record)?;
        let links = node
            .links
            .iter()
            .map(|(p, n)| (*p, n.as_bytes().to_vec()))
            .collect();
        Some(State {
            sequence: node.sequence,
            is_dir: node.is_dir,
            data: node.data(),
            links,
        })
    }

    fn path(&self, parent: u32, name: &str) -> String {
        if parent == ROOT {
            return format!("{}\\{name}", self.label);
        }
        let (up, folder) = &self.nodes[&parent].links[0];
        format!("{}\\{name}", self.path(*up, folder))
    }

    fn rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        for (record, node) in self.nodes.iter().filter(|(_, n)| n.links[0].0 != HIDDEN) {
            for (parent, name) in &node.links {
                let path = if *record == ROOT {
                    self.label.to_owned()
                } else {
                    self.path(*parent, name)
                };
                let seen = self.seen.get(&(*record, node.sequence));
                let data = Data {
                    seen: seen.copied().unwrap_or(0),
                    ..node.data()
                };
                let rest = rest(&path, &data);
                rows.push((path, node.is_dir, data.size, data.modified, rest));
            }
        }
        let files: Vec<(String, u64)> = rows
            .iter()
            .filter(|r| !r.1)
            .map(|r| (r.0.clone(), r.2))
            .collect();
        for row in rows.iter_mut().filter(|r| r.1) {
            let inside = format!("{}\\", row.0);
            row.2 = files
                .iter()
                .filter(|f| f.0.starts_with(&inside))
                .map(|f| f.1)
                .sum();
        }
        rows
    }

    /// The path of each item and the number of its permissions, which a disk without a journal doesn't have.
    fn guards(&self) -> Vec<(String, u32)> {
        let has_guards = self.label != WALKED;
        let shown = self.nodes.iter().filter(|(_, n)| n.links[0].0 != HIDDEN);
        let each = shown.flat_map(|(record, node)| {
            let links = node.links.iter();
            links.map(move |(parent, name)| {
                let path = match *record {
                    ROOT => self.label.to_owned(),
                    _ => self.path(*parent, name),
                };
                (path, if has_guards { node.data().guard } else { 0 })
            })
        });
        each.collect()
    }

    /// What a folder by folder read would bring.
    fn listing(&self) -> Listing {
        let mut out = Listing::default();
        let item = |parent, name, node: &'_ Node| listing::Item {
            parent,
            is_dir: node.is_dir,
            data: node.data(),
            name,
        };
        out.push(item(0, self.label.as_bytes(), &self.nodes[&ROOT]));
        let mut left = vec![(ROOT, 0)];
        while let Some((folder, at)) = left.pop() {
            for (record, node) in self.nodes.iter().filter(|(record, _)| **record != ROOT) {
                for (_, name) in node.links.iter().filter(|(parent, _)| *parent == folder) {
                    let this = out.push(item(at, name.as_bytes(), node));
                    if node.is_dir {
                        left.push((*record, this));
                    }
                }
            }
        }
        out
    }

    /// An index with only this disk, read that way.
    fn fresh(&self) -> Fresh {
        Fresh::of(&self.listing(), temp_index(), VolumeInfo::default()).unwrap()
    }

    /// Records as they would be on the disk, with extra hard links in an extension record.
    fn scan(&mut self, builder: &mut Builder, volume: u8) {
        let mut scanner = Scanner::new(builder, volume, self.label, 100);
        // What is still in the journal comes back through it after the scan.
        scanner.note(&self.journal);
        let lines = self.journal.iter().filter(|c| !c.is_guard());
        self.seen = lines.map(|c| ((c.record, c.sequence), c.time)).collect();
        // The internal NTFS files are in the MFT like the others and must not show up.
        for (record, name, is_dir) in [
            (0, "$MFT", false),
            (6, "$Bitmap", false),
            (HIDDEN, "$Extend", true),
        ] {
            let raw = fake::Builder::new(is_dir, 0)
                .modified(9)
                .link(ROOT as u64, name, 3);
            scanner.record(record as u64, &mut raw.on_disk());
        }
        let raw = fake::Builder::new(true, 0)
            .modified(9)
            .link(HIDDEN as u64, "$RmMetadata", 3);
        scanner.record(90_000, &mut raw.on_disk());
        for (record, node) in &self.nodes {
            let times = [node.created, node.modified, node.accessed].map(|t| t * 10_000_000);
            let mut main = fake::Builder::new(node.is_dir, 0)
                .sequence(node.sequence)
                .guarded(times, node.attributes, Some(node.guard))
                .link(node.links[0].0 as u64, &node.links[0].1, 1);
            let extra = 100_000 + record;
            if node.links.len() > 1 {
                main = main.list(&[*record as u64, extra as u64]);
            }
            if node.size < 200 {
                main = main.small_data(node.size as usize);
            } else {
                main = main.big_data(0, node.size, &[0]);
            }
            let mut other = fake::Builder::new(false, *record as u64);
            for (parent, name) in &node.links[1..] {
                other = other.link(*parent as u64, name, 1);
            }
            let has_more = node.links.len() > 1;
            // The extension can come before or after the base record.
            if has_more && record % 2 == 0 {
                scanner.record(extra as u64, &mut other.on_disk());
                scanner.record(*record as u64, &mut main.on_disk());
            } else {
                scanner.record(*record as u64, &mut main.on_disk());
                if has_more {
                    scanner.record(extra as u64, &mut other.on_disk());
                }
            }
        }
        assert!(scanner.finish(VolumeInfo {
            serial: volume as u64,
            ..Default::default()
        }));
    }
}

fn about(size: u64, modified: u32) -> Data {
    Data {
        size,
        modified,
        ..Data::default()
    }
}

pub(crate) fn temp_index() -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let n = NEXT.fetch_add(1, Atomic::Relaxed);
    let path = std::env::temp_dir().join(format!("snout-teste-{}-{n}.snout", std::process::id()));
    // Windows reuses process numbers, and a run that failed doesn't delete what it created.
    _ = std::fs::remove_file(&path);
    path
}

fn row(catalog: &Catalog, item: u32) -> Row {
    let data = catalog.facts(item);
    assert_eq!(catalog.data(item), (data.size, data.modified));
    for moment in [
        Moment::Modified,
        Moment::Created,
        Moment::Accessed,
        Moment::Seen,
    ] {
        assert_eq!(catalog.moment(item, moment), data.at(moment));
    }
    assert_eq!(catalog.attributes(item), data.attributes);
    let path = back(catalog.path(item));
    let rest = rest(&path, &data);
    (path, catalog.is_dir(item), data.size, data.modified, rest)
}

/// Folder and name of a path, to check the order.
fn split(path: &str) -> (Vec<&str>, &str) {
    let mut parts: Vec<&str> = path.split('\\').collect();
    let name = parts.pop().unwrap();
    (parts, name)
}

fn cmp_folders(a: &[&str], b: &[&str]) -> Ordering {
    let pairs = a
        .iter()
        .zip(b)
        .map(|(x, y)| cmp_names(x.as_bytes(), y.as_bytes()));
    pairs
        .into_iter()
        .find(|o| o.is_ne())
        .unwrap_or(a.len().cmp(&b.len()))
}

/// Thursday, February 1, 2024, in a time zone with no offset at all.
fn thursday() -> Calendar {
    let today = calendar::day(2024, 2, 1).unwrap();
    Calendar::fixed(today, Habits::default())
}

fn check_limits(catalog: &Catalog, expected: &[Row], context: &str) {
    let day = |r: &Row| calendar::date((r.3 / 86_400) as Day);
    let has = |r: &Row, term: &str| {
        let name = folded(split(&r.0).1.as_bytes());
        name.windows(term.len()).any(|w| w == term.as_bytes())
    };
    type Rule<'a> = &'a dyn Fn(&Row) -> bool;
    let midnight = |month, day| calendar::day(2024, month, day).unwrap() as u32 * 86_400;
    let queries: [(&str, Rule); 20] = [
        ("tamanho:>2kb", &|r| r.2 > 2048),
        ("a size:1kb..3kb", &|r| {
            has(r, "a") && (1024..=3072).contains(&r.2)
        }),
        ("tamanho:0", &|r| r.2 == 0),
        ("tamanho:>=1kb tamanho:<4000", &|r| {
            (1024..4000).contains(&r.2)
        }),
        ("tamanho:", &|_| true),
        ("arquivo:", &|r| !r.1),
        ("pasta:", &|r| r.1),
        ("arquivo:foto tamanho:<=3000", &|r| {
            !r.1 && has(r, "foto") && r.2 <= 3000
        }),
        ("pasta: tamanho:>5000", &|r| r.1 && r.2 > 5000),
        ("pasta:c:\\a", &|r| {
            r.1 && folded(r.0.as_bytes()).starts_with(b"c:\\a")
        }),
        ("data:01/2024", &|r| (day(r).0, day(r).1) == (2024, 1)),
        ("dm:>=2024-01-10 e", &|r| {
            day(r) >= (2024, 1, 10) && has(r, "e")
        }),
        ("d: data:<05/01/2024", &|r| {
            r.0.starts_with("D:") && day(r) < (2024, 1, 5)
        }),
        ("data:semana", &|r| {
            ((2024, 1, 29)..(2024, 2, 5)).contains(&day(r))
        }),
        ("data:hoje tamanho:<1kb", &|r| {
            day(r) == (2024, 2, 1) && r.2 < 1024
        }),
        ("a tamanho:grande", &|_| false),
        ("data:2024-01-04T06..2024-01-09T18:30", &|r| {
            (midnight(1, 4) + 6 * 3600..midnight(1, 9) + 18 * 3600 + 31 * 60).contains(&r.3)
        }),
        ("dc:last480hours", &|r| {
            (midnight(1, 12) + 12 * 3600..midnight(2, 2)).contains(&r.4[0])
        }),
        ("acesso:>=2024 e", &|r| {
            r.4[1] >= midnight(1, 1) && has(r, "e")
        }),
        ("mudou:2024-01-20..", &|r| r.4[2] >= midnight(1, 20)),
    ];
    for (text, rule) in queries {
        for kind in [None, Some(Kind::Folder), Some(Kind::Picture)] {
            let hits = catalog.search(&Query::read(text, &thursday()).only(kind));
            let items = hits.page(0..hits.len()).into_iter();
            let mut found: Vec<Row> = items.map(|i| row(catalog, i)).collect();
            found.sort();
            let is_kind = |r: &Row| kind.is_none_or(|kind| group(r).0 == kind);
            let wanted = expected.iter().filter(|r| is_kind(r) && rule(r));
            assert!(
                found.iter().eq(wanted),
                "{context}, search {text}, {kind:?}"
            );
            assert_eq!(
                catalog.space(&hits),
                space_by_hand(catalog, &hits),
                "{text}"
            );
        }
    }
}

/// A whole name with `*` and `?`, letter by letter.
fn is_like(pattern: &str, name: &str) -> bool {
    let mut rest = pattern.chars();
    match (rest.next(), name.chars().next()) {
        (None, first) => first.is_none(),
        (Some('*'), first) => {
            let next = first.map_or(0, char::len_utf8);
            is_like(rest.as_str(), name) || (next > 0 && is_like(pattern, &name[next..]))
        }
        (Some(letter), Some(first)) if letter == '?' || letter == first => {
            is_like(rest.as_str(), &name[first.len_utf8()..])
        }
        _ => false,
    }
}

/// Folders and name at the end of a path, each part in full.
fn ends_like(path: &[&str], parts: &[&str]) -> bool {
    let tail = path.len().checked_sub(parts.len()).map(|at| &path[at..]);
    tail.is_some_and(|tail| parts.iter().zip(tail).all(|(p, name)| is_like(p, name)))
}

/// A search put together at random. The terms are positions in an outside list.
enum Wish {
    Term(usize),
    /// Requirements, each with its options, and the ones that apply reversed.
    Group(Vec<Vec<(bool, Wish)>>),
}

impl Wish {
    fn any(dice: &mut Disk, terms: usize, depth: usize) -> Self {
        let needs = (0..1 + dice.random(3)).map(|_| {
            let count = 1 + dice.random(3);
            let one = |_| {
                let wish = if depth > 0 && dice.random(4) == 0 {
                    Self::any(dice, terms, depth - 1)
                } else {
                    Self::Term(dice.random(terms))
                };
                (dice.random(3) == 0, wish)
            };
            (0..count).map(one).collect()
        });
        Self::Group(needs.collect())
    }

    fn show(&self, term: &dyn Fn(usize) -> &'static str) -> String {
        self.show_as(term, &|_| "")
    }

    /// With what comes before each group and applies to everything in it.
    fn show_as(
        &self,
        term: &dyn Fn(usize) -> &'static str,
        words: &dyn Fn(&Self) -> &'static str,
    ) -> String {
        let one = |(is_not, wish): &(bool, Self)| {
            let text = match wish {
                Self::Term(at) => term(*at).to_owned(),
                Self::Group(_) => format!("{}<{}>", words(wish), wish.show_as(term, words)),
            };
            format!("{}{text}", if *is_not { "!" } else { "" })
        };
        match self {
            Self::Term(at) => term(*at).to_owned(),
            Self::Group(needs) => {
                let joined = |need: &Vec<_>| need.iter().map(one).collect::<Vec<_>>().join(" | ");
                needs.iter().map(joined).collect::<Vec<_>>().join(" ")
            }
        }
    }

    /// Requirements with no options, one after the other, and at least one of these terms among them.
    fn each_alone(dice: &mut Disk, terms: usize, of_these: &[usize]) -> Self {
        let mut needs = vec![of_these[dice.random(of_these.len())]];
        for _ in 0..dice.random(4) {
            needs.push(match dice.random(2) {
                0 => of_these[dice.random(of_these.len())],
                _ => dice.random(terms),
            });
        }
        let one = |at| vec![(dice.random(3) == 0, Self::Term(at))];
        Self::Group(needs.into_iter().map(one).collect())
    }

    /// The positions of the terms used.
    fn terms(&self) -> BTreeSet<usize> {
        match self {
            Self::Term(at) => BTreeSet::from([*at]),
            Self::Group(needs) => {
                let wishes = needs.iter().flatten();
                wishes.flat_map(|(_, wish)| wish.terms()).collect()
            }
        }
    }

    fn holds(&self, term: &dyn Fn(usize) -> bool) -> bool {
        match self {
            Self::Term(at) => term(*at),
            Self::Group(needs) => needs.iter().all(|need| {
                let mut options = need.iter();
                options.any(|(is_not, wish)| wish.holds(term) != *is_not)
            }),
        }
    }
}

/// The name as it is on disk.
fn raw(row: &Row) -> &str {
    split(&row.0).1
}

/// Searches put together at random with `|`, `!`, groups, wildcards and extensions, against the direct check of each term.
fn check_mixed(catalog: &Catalog, expected: &[Row], context: &str) {
    type Rule = fn(&Row, &[&str], &str) -> bool;
    let terms: [(&str, Rule); 96] = [
        ("a", |_, _, name| name.contains('a')),
        ("É", |_, _, name| name.contains('e')),
        ("\"x y\"", |_, _, name| name.contains("x y")),
        ("日", |_, _, name| name.contains('日')),
        ("*.JPG", |_, _, name| name.ends_with(".jpg")),
        ("foto*", |_, _, name| name.starts_with("foto")),
        ("*o*f*", |_, _, name| is_like("*o*f*", name)),
        ("?", |_, _, name| name.chars().count() == 1),
        ("\"* *\"", |_, _, name| name.contains(' ')),
        ("ext:jpg", |r, _, name| !r.1 && name.ends_with(".jpg")),
        ("ext:p*;git", |r, _, name| {
            !r.1 && (name.ends_with(".pdf") || name == ".git")
        }),
        ("arquivo:", |r, _, _| !r.1),
        ("pasta:", |r, _, _| r.1),
        ("arquivo:e", |r, _, name| !r.1 && name.contains('e')),
        ("pasta:?", |r, _, name| r.1 && name.chars().count() == 1),
        ("arquivo:c:\\a", |r, _, _| {
            !r.1 && folded(r.0.as_bytes()).starts_with(b"c:\\a")
        }),
        ("tamanho:>2kb", |r, _, _| r.2 > 2048),
        ("tamanho:0", |r, _, _| r.2 == 0),
        ("data:>=10/01/2024", |r, _, _| {
            calendar::date((r.3 / 86_400) as Day) >= (2024, 1, 10)
        }),
        ("c:", |_, path, _| path[0] == "c:"),
        ("\\a\\", |_, path, _| {
            path[1..].iter().rev().skip(1).any(|f| *f == "a")
        }),
        ("b\\", |_, path, _| {
            path.iter().rev().skip(1).any(|f| f.ends_with('b'))
        }),
        ("c:\\*", |_, path, _| ends_like(path, &["c:", "*"])),
        ("\\a\\*", |_, path, _| ends_like(path, &["a", "*"])),
        ("*b*\\?", |_, path, _| ends_like(path, &["*b*", "?"])),
        ("?\\*\\*e*", |_, path, _| {
            ends_like(path, &["?", "*", "*e*"])
        }),
        ("d:\\*\\a*\\", |_, path, _| {
            (3..path.len()).any(|end| ends_like(&path[..end], &["d:", "*", "a*"]))
        }),
        (r"regex:^foto.*\.JPG$", |_, _, name| {
            name.starts_with("foto") && name.ends_with(".jpg")
        }),
        ("regex:^(a|É)$|日", |_, _, name| {
            name == "a" || name == "e" || name.contains('日')
        }),
        (r"arquivo:regex:\d", |r, _, name| !r.1 && name.contains('1')),
        ("regex:\"X Y\"", |_, _, name| name.contains("x y")),
        (r"regex:^[^.\s]+$", |_, _, name| !name.contains(['.', ' '])),
        (r"regex:\\a\\", |_, path, _| {
            path[1..].iter().rev().skip(1).any(|f| *f == "a")
        }),
        (r"regex:^c:.*b$", |_, path, _| {
            path[0] == "c:" && path[path.len() - 1].ends_with('b')
        }),
        (r"regex:\\[^\\]*b[^\\]*\\.$", |_, path, _| {
            path.len() > 2 && ends_like(path, &["*b*", "?"])
        }),
        (r"regex:^d:(\\.*)?$", |_, path, _| path[0] == "d:"),
        ("maiusculas:Foto", |r, _, _| raw(r).contains("Foto")),
        ("case:RELAT", |_, _, _| false),
        ("acentos:Relatório", |r, _, _| {
            raw(r).to_lowercase().contains("relatório")
        }),
        ("case:diacritics:É", |r, _, _| raw(r) == "É"),
        ("ascii:É", |r, _, _| raw(r) == "É"),
        ("ascii:FOTO", |_, _, name| name.contains("foto")),
        ("palavra:foto", |_, _, name| name.contains("foto")),
        ("ww:b", |_, _, name| name == "b" || name == "b.a"),
        ("ww:module", |_, _, _| false),
        ("ww:modules", |_, _, name| name == "node_modules"),
        ("prefixo:fin", |_, _, name| name.contains("final")),
        ("prefixo:inal", |_, _, _| false),
        ("sufixo:al", |_, _, name| name.contains("final")),
        ("nomeinteiro:a", |_, _, name| name == "a"),
        ("arquivo:exato:*.jpg", |r, _, name| {
            !r.1 && name.ends_with(".jpg")
        }),
        ("comeca:a", |_, _, name| name.starts_with('a')),
        ("termina:\"o\"", |_, _, name| name.ends_with('o')),
        ("case:startwith:F", |r, _, _| raw(r).starts_with('F')),
        ("caminho:foto", |_, path, _| {
            path.iter().any(|part| part.contains("foto"))
        }),
        ("case:path:Foto", |r, _, _| r.0.contains("Foto")),
        ("path:ww:x", |_, path, _| path.contains(&"x y")),
        ("nopath:b", |_, _, name| name.contains('b')),
        (r"nopath:a\b", |_, _, _| false),
        (r"c:\**\*.jpg", |_, path, name| {
            path[0] == "c:" && path.len() > 2 && name.ends_with(".jpg")
        }),
        (r"\a\**", |_, path, _| path[..path.len() - 1].contains(&"a")),
        ("**a", |_, _, name| name.ends_with('a')),
        ("b**", |_, path, _| {
            path.iter().any(|part| part.starts_with('b'))
        }),
        ("comprimento:1", |r, _, _| units(r) == 1),
        ("len:5..8", |r, _, _| (5..=8).contains(&units(r))),
        ("arquivo:len:!=5", |r, _, _| !r.1 && units(r) != 5),
        ("raiz:", |_, path, _| path.len() == 1),
        ("root:d:", |_, path, _| path == ["d:"]),
        ("full-path-len:<30", |r, _, _| reach(r) < 30),
        ("comprimentodocaminho:>45", |r, _, _| reach(r) > 45),
        ("depth:0", |_, path, _| path.len() == 1),
        ("profundidade:2", |_, path, _| path.len() == 3),
        ("parents:>2", |_, path, _| path.len() > 3),
        ("imagem:", |r, _, _| group(r).0 == Kind::Picture),
        ("pic:foto", |r, _, name| {
            group(r).0 == Kind::Picture && name.contains("foto")
        }),
        ("doc:tamanho:>2kb", |r, _, _| {
            group(r).0 == Kind::Document && r.2 > 2048
        }),
        ("dentro:c:", |_, path, _| path.len() == 2 && path[0] == "c:"),
        ("parent:c:\\a\\", |_, path, _| {
            path.len() == 3 && path[..2] == ["c:", "a"]
        }),
        ("pasta:nosubfolders:b", |r, path, _| {
            r.1 && path.len() > 1 && path[path.len() - 2] == "b"
        }),
        ("tipo:\"imagem jpg\"", |r, _, name| {
            !r.1 && name.ends_with(".jpg")
        }),
        ("tipo:folder", |r, _, _| r.1),
        ("type:*PDF", |r, _, name| !r.1 && name.ends_with(".pdf")),
        ("nomes:\"a|foto*|É\"", |_, _, name| {
            name == "a" || name == "e" || name.starts_with("foto")
        }),
        ("criacao:>=10/01/2024", |r, _, _| {
            calendar::date((r.4[0] / 86_400) as Day) >= (2024, 1, 10)
        }),
        ("dc:01/2024;2023", |r, _, _| {
            calendar::date((r.4[0] / 86_400) as Day) < (2024, 2, 1) && r.4[0] > 1_600_000_000
        }),
        ("da:>2024", |_, _, _| false),
        ("acesso:2024", |r, _, _| {
            calendar::date((r.4[1] / 86_400) as Day).0 == 2024
        }),
        ("rc:>=2024", |r, _, _| {
            calendar::date((r.4[2] / 86_400) as Day).0 >= 2024
        }),
        ("atributos:h", |r, _, _| r.4[3] & 2 != 0),
        ("attrib:rh;n", |r, _, _| {
            r.4[3] & 3 == 3 || (!r.1 && r.4[3] == 0)
        }),
        ("attr:a!i", |r, _, _| r.4[3] & 0x2020 == 0x20),
        ("attributes:d", |r, _, _| r.1),
        ("arquivo:atributo:!oculto", |r, _, _| {
            !r.1 && r.4[3] & 2 == 0
        }),
        ("attribs:0x22", |r, _, _| r.4[3] & 0x22 == 0x22),
        ("tamanho:!=0", |r, _, _| r.2 != 0),
        ("tamanho:0;medio", |r, _, _| {
            r.2 == 0 || (100 * 1024 < r.2 && r.2 <= 1024 * 1024)
        }),
    ];
    let rows: Vec<(&Row, String)> = expected
        .iter()
        .map(|r| (r, String::from_utf8(folded(r.0.as_bytes())).unwrap()))
        .collect();
    let mut dice = Disk::new("X:", expected.len() as u64 * 31 + catalog.pending() as u64);
    let has_slash = |at: &usize| terms[*at].0.contains('\\') && !terms[*at].0.contains("regex:");
    let paths: Vec<usize> = (0..terms.len()).filter(has_slash).collect();
    for round in 0..terms.len() + 80 {
        // Each term alone once, and then up to three requirements with up to three options, some of them a group. In the end, what the search answers folder by folder: each path a requirement of its own.
        let (text, wish) = loop {
            let wish = if round < terms.len() {
                Wish::Term(round)
            } else if round < terms.len() + 40 {
                Wish::any(&mut dice, terms.len(), 2)
            } else {
                Wish::each_alone(&mut dice, terms.len(), &paths)
            };
            let text = wish.show(&|at| terms[at].0);
            if Query::read(&text, &thursday()).unclear().is_none() {
                break (text, wish);
            }
            // Only one that goes past the limit of expressions can be refused.
            assert!(wish.terms().len() > 16, "{text}");
        };
        let kind = [None, None, Some(Kind::Folder), Some(Kind::Picture)][round % 4];
        let wanted = rows.iter().filter(|(r, path)| {
            let parts: Vec<&str> = path.split('\\').collect();
            let name = parts[parts.len() - 1];
            let holds = |at: usize| terms[at].1(r, &parts, name);
            kind.is_none_or(|kind| group(r).0 == kind) && wish.holds(&holds)
        });
        let hits = catalog.search(&Query::read(&text, &thursday()).only(kind));
        let items = hits.page(0..hits.len()).into_iter();
        let mut found: Vec<Row> = items.map(|i| row(catalog, i)).collect();
        found.sort();
        let wanted: Vec<&Row> = wanted.map(|w| w.0).collect();
        let extra: Vec<&Row> = found.iter().filter(|r| !wanted.contains(r)).collect();
        let missing: Vec<&&Row> = wanted.iter().filter(|r| !found.contains(r)).collect();
        assert!(
            extra.is_empty() && missing.is_empty() && found.len() == wanted.len(),
            "{context}, search {text}, {kind:?}: extra {extra:?}, missing {missing:?}"
        );
        assert_eq!(
            catalog.space(&hits),
            space_by_hand(catalog, &hits),
            "{text}"
        );
    }
}

/// A search that opens the files is divided between the service and whoever opens them. What the two find together must be what the whole search says, and what can't be divided must be refused. Here what is inside each item is its own name, and then the service alone knows the right answer.
fn check_divided(catalog: &Catalog, context: &str) {
    let terms = [
        ("b", "b"),
        ("\"x y\"", "\"x y\""),
        ("ext:jpg", "ext:jpg"),
        ("arquivo:", "arquivo:"),
        ("tamanho: >1kb", "tamanho: >1kb"),
        ("contém:foto", "contém:foto"),
        ("repetidos:nome", "repetidos:nome"),
        ("conteúdo:a", "nopath:a"),
        ("conteúdo: foto", "nopath:foto"),
        ("utf8content:\"x y\"", "nopath:\"x y\""),
        ("case:conteúdo:Foto", "case:nopath:Foto"),
        ("acentos:content:É", "acentos:nopath:É"),
        ("ww:conteúdo:b", "ww:nopath:b"),
        ("começa:conteúdo:re", "começa:nopath:re"),
        ("arquivo:conteúdo:e", "arquivo:nopath:e"),
        ("imagem:conteúdo:1", "imagem:nopath:1"),
        (r"regex:conteúdo:^foto|\.pdf$", r"nopath:regex:^foto|\.pdf$"),
        ("contém:conteúdo:a", "contém:nopath:a"),
        ("<conteúdo:>", "<tipo:>"),
    ];
    let page = |query: &crate::search::Query| {
        let hits = catalog.search(query);
        hits.page(0..hits.len())
    };
    let mut dice = Disk::new("X:", catalog.pending() as u64 * 7 + 3);
    let (mut good, mut round) = (0, 0);
    // Most of the ones put together at random mix the two sides and are refused.
    while good < 50 {
        let wish = if round < terms.len() {
            Wish::Term(round)
        } else {
            Wish::any(&mut dice, terms.len(), 2)
        };
        round += 1;
        assert!(round < 5000, "almost everything is refused: {good}");
        let words = |group: &Wish| ["", "case:", "arquivo:"][group.terms().len() % 3];
        let text = wish.show_as(&|at| terms[at].0, &words);
        let whole = wish.show_as(&|at| terms[at].1, &words);
        let whole = Query::read(&whole, &thursday());
        if whole.unclear().is_some() {
            continue;
        }
        let parts = divide(&text, Manners::NONE, &thursday());
        if parts.unclear.is_some() {
            assert!(parts.is_mixed, "{text}");
            continue;
        }
        good += 1;
        let query = Query::read(&parts.rest, &thursday());
        assert_eq!(query.unclear(), None, "{text}, {}", parts.rest);
        let mut found = page(&query);
        if let Some(expr) = &parts.wants {
            found.retain(|item| {
                let row = row(catalog, *item);
                let known = expr.judge(&mut |want| match want {
                    Want::Content(_, needle) if needle.is_in(raw(&row)).unwrap() => Known::Yes,
                    _ => Known::No,
                });
                known == Known::Yes
            });
        }
        let is_same = found == page(&whole);
        assert!(is_same, "{context}, {text}, split into {}", parts.rest);
    }
}

/// How many the whole path has.
fn reach(row: &Row) -> usize {
    row.0.encode_utf16().count()
}

/// How many 16-bit units the name has.
fn units(row: &Row) -> usize {
    raw(row).encode_utf16().count()
}

/// What is asked of folders by what is in them, against a round through each one's neighbors.
fn check_inside(catalog: &Catalog, expected: &[Row], context: &str) {
    let mut inside: HashMap<&str, Vec<&Row>> = HashMap::new();
    for row in expected {
        if let Some((folder, _)) = row.0.rsplit_once('\\') {
            inside.entry(folder).or_default().push(row);
        }
    }
    let has = |name: &str, r: &Row| folded(raw(r).as_bytes()).starts_with(name.as_bytes());
    let count = |r: &Row, is_it: &dyn Fn(&Row) -> bool| {
        let all = inside.get(r.0.as_str()).into_iter().flatten();
        all.filter(|r| is_it(r)).count()
    };
    let any = |r: &Row, is_it: &dyn Fn(&Row) -> bool| r.1 && count(r, is_it) > 0;
    let below = |r: &Row, is_it: &dyn Fn(&Row) -> bool| {
        let start = format!("{}\\", r.0);
        let all = expected.iter().filter(|other| other.0.starts_with(&start));
        all.filter(|r| is_it(r)).count()
    };
    let under = |r: &Row, is_it: &dyn Fn(&Row) -> bool| r.1 && below(r, is_it) > 0;
    let homes: HashMap<&str, &Row> = expected.iter().map(|r| (r.0.as_str(), r)).collect();
    let home = |r: &Row| r.0.rsplit_once('\\').map(|(folder, _)| homes[folder]);
    let is_home = |r: &Row, is_it: &dyn Fn(&Row) -> bool| home(r).is_some_and(is_it);
    let is_above = |r: &Row, is_it: &dyn Fn(&Row) -> bool| {
        let mut up = std::iter::successors(home(r), |r| home(r));
        up.any(is_it)
    };
    let beside = |r: &Row, is_it: &dyn Fn(&Row) -> bool| {
        let all = |home: &Row| {
            let all = inside[home.0.as_str()].iter();
            all.filter(|other| other.0 != r.0 && is_it(other)).count()
        };
        home(r).map(all)
    };
    let has_mate = |r: &Row, is_it: &dyn Fn(&Row) -> bool| beside(r, is_it).is_some_and(|n| n > 0);
    let is_named = |name: &str, r: &Row| folded(raw(r).as_bytes()) == name.as_bytes();
    let is_new = |time: u32| calendar::date((time / 86_400) as Day) >= (2024, 1, 10);
    type Rule<'a> = &'a dyn Fn(&Row) -> bool;
    let queries: [(&str, Rule); 47] = [
        ("vazia:", &|r| r.1 && count(r, &|_| true) == 0),
        ("!empty:", &|r| !(r.1 && count(r, &|_| true) == 0)),
        ("quantositens:0", &|r| r.1 && count(r, &|_| true) == 0),
        ("childcount:>2", &|r| r.1 && count(r, &|_| true) > 2),
        ("!childcount:>2", &|r| !r.1 || count(r, &|_| true) <= 2),
        ("childfilecount:1", &|r| r.1 && count(r, &|r| !r.1) == 1),
        ("quantaspastas:1..2", &|r| {
            r.1 && (1..=2).contains(&count(r, &|r| r.1))
        }),
        ("contém:foto*", &|r| any(r, &|r| has("foto", r))),
        ("!child:foto*", &|r| !any(r, &|r| has("foto", r))),
        ("child:!pasta:", &|r| any(r, &|r| !r.1)),
        ("child:<foto*|b* pasta:>", &|r| {
            any(r, &|r| r.1 && (has("foto", r) || has("b", r)))
        }),
        ("child:tamanho:>4000 !raiz:", &|r| {
            r.0.len() > 2 && any(r, &|r| r.2 > 4000)
        }),
        ("raiz:child:arquivo:", &|r| {
            r.0.len() == 2 && any(r, &|r| !r.1)
        }),
        ("child:child:arquivo:", &|r| any(r, &|r| any(r, &|r| !r.1))),
        ("arquivo:child:a", &|_| false),
        ("child: ", &|_| true),
        ("vazia:|child:vazia:", &|r| {
            let is_empty = |r: &Row| r.1 && count(r, &|_| true) == 0;
            is_empty(r) || any(r, &is_empty)
        }),
        ("filho-data:>=10/01/2024", &|r| any(r, &|r| is_new(r.3))),
        ("child-dc:>=10/01/2024", &|r| any(r, &|r| is_new(r.4[0]))),
        ("child-file-size:1234", &|r| {
            any(r, &|r| !r.1 && r.2 == 1234)
        }),
        ("contém-pasta:b*", &|r| any(r, &|r| r.1 && has("b", r))),
        ("childfoldername:<foto*|b*>", &|r| {
            any(r, &|r| r.1 && (has("foto", r) || has("b", r)))
        }),
        ("descendente:foto*", &|r| under(r, &|r| has("foto", r))),
        ("!descendant-file:foto*", &|r| {
            !under(r, &|r| !r.1 && has("foto", r))
        }),
        ("raiz:descendantsize:>4000", &|r| {
            r.0.len() == 2 && under(r, &|r| r.2 > 4000)
        }),
        ("quantosabaixo:0", &|r| r.1 && below(r, &|_| true) == 0),
        ("descendant-count:>5", &|r| r.1 && below(r, &|_| true) > 5),
        ("arquivos-abaixo:1..4", &|r| {
            r.1 && (1..=4).contains(&below(r, &|r| !r.1))
        }),
        ("!pastas-abaixo:>1", &|r| !r.1 || below(r, &|r| r.1) <= 1),
        ("pai:a", &|r| is_home(r, &|r| is_named("a", r))),
        ("pai-nome:a", &|r| {
            is_home(r, &|r| folded(raw(r).as_bytes()).contains(&b'a'))
        }),
        ("parent:<foto*|b*>", &|r| {
            is_home(r, &|r| has("foto", r) || has("b", r))
        }),
        ("parent-size:>4000", &|r| is_home(r, &|r| r.2 > 4000)),
        ("arquivo:parentdm:>=10/01/2024", &|r| {
            !r.1 && is_home(r, &|r| is_new(r.3))
        }),
        ("!pai-atributos:h", &|r| !is_home(r, &|r| r.4[3] & 2 != 0)),
        ("ancestral:b", &|r| is_above(r, &|r| is_named("b", r))),
        ("abaixo:c:\\a", &|r| {
            is_above(r, &|r| r.0.eq_ignore_ascii_case("c:\\a"))
        }),
        ("ancestor-name:foto*", &|r| is_above(r, &|r| has("foto", r))),
        ("ancestor:<foto*|tamanho:0>", &|r| {
            is_above(r, &|r| has("foto", r) || r.2 == 0)
        }),
        ("ancestor-child-file:foto*", &|r| {
            is_above(r, &|r| any(r, &|r| !r.1 && has("foto", r)))
        }),
        ("irmao:foto*", &|r| has_mate(r, &|r| has("foto", r))),
        ("!sibling:foto*", &|r| !has_mate(r, &|r| has("foto", r))),
        ("pasta:sibling-file:tamanho:1234", &|r| {
            r.1 && has_mate(r, &|r| !r.1 && r.2 == 1234)
        }),
        ("parent-sibling:b*", &|r| {
            is_home(r, &|r| has_mate(r, &|r| has("b", r)))
        }),
        ("quantosirmaos:0", &|r| beside(r, &|_| true) == Some(0)),
        ("sibling-file-count:>1", &|r| {
            beside(r, &|r| !r.1).is_some_and(|n| n > 1)
        }),
        ("!pastas-irmãs:1", &|r| beside(r, &|r| r.1) != Some(1)),
    ];
    for (text, rule) in queries {
        let query = Query::read(text, &thursday());
        assert_eq!(query.unclear(), None, "{text}");
        let hits = catalog.search(&query);
        let items = hits.page(0..hits.len()).into_iter();
        let mut found: Vec<Row> = items.map(|i| row(catalog, i)).collect();
        found.sort();
        let wanted = expected.iter().filter(|r| rule(r));
        assert!(found.iter().eq(wanted), "{context}, search {text}");
    }
}

/// What is turned on in the menu applies to the whole search, and finds the same as the words written around it.
/// Each search made only among what another one found, whenever the engine says that it can.
fn check_typed(catalog: &Catalog, context: &str) {
    let texts = [
        "",
        "f",
        "fo",
        "foto",
        "oto",
        "foto j",
        "j foto",
        "FOTO ext:jpg",
        "foto !a",
        "foto|a",
        "!foto",
        "fot*",
        "\"x y\"",
        "x",
        "x y",
        "é",
        "e",
        "file:foto",
        "foto\\",
        "a\\ foto",
        "foto dupe:",
        "foto count:2",
        "foto size:>1",
        "foto size:x",
        "regex:foto",
        "case:foto",
    ];
    let all: Vec<_> = texts
        .iter()
        .map(|text| {
            (
                text,
                Query::parse(text),
                catalog.search(&Query::parse(text)),
            )
        })
        .collect();
    // Whoever listens to the disk only has the name to know whether the list may have changed, and cannot let one of these go by.
    let more = ["c:\\", "foto|c:\\", "!c:\\", "depth:2", "!e", "content:a"].map(|text| {
        let query = Query::parse(&way(text));
        (text, catalog.search(&query), query)
    });
    let known = all.iter().map(|(text, query, hits)| (**text, hits, query));
    let more = more.iter().map(|(text, hits, query)| (*text, hits, query));
    for (text, hits, query) in known.chain(more) {
        for item in hits.page(0..usize::MAX) {
            let path = back(catalog.path(item));
            let name = split(&path).1.as_bytes();
            assert!(
                query.could_have([name].into_iter()),
                "{context}, search {text} lets {path} go by"
            );
        }
    }
    let mut narrowed = Vec::new();
    for (before, old, among) in &all {
        for (text, query, hits) in all.iter().filter(|(_, query, _)| query.narrows(old)) {
            let found = catalog.search_among(query, Some(among));
            assert_eq!(
                found.page(0..usize::MAX),
                hits.page(0..usize::MAX),
                "{context}, search {text} after {before}"
            );
            narrowed.push((**before, **text));
        }
    }
    for pair in [
        ("f", "fo"),
        ("foto", "foto j"),
        ("oto", "foto"),
        ("foto", "FOTO ext:jpg"),
    ] {
        assert!(narrowed.contains(&pair), "{pair:?} reads everything again");
    }
    let is_plain = |old: &str| !["foto|a", "!foto", "fot*", "file:foto"].contains(&old);
    assert!(
        narrowed.iter().all(|(old, _)| is_plain(old)),
        "{narrowed:?}"
    );
}

fn check_manners(catalog: &Catalog, expected: &[Row], context: &str) {
    let texts = [
        "Foto",
        "a|É",
        "b !\"x y\"",
        "*.JPG",
        r"a\ foto",
        "^É$|日",
        "ext:jpg",
    ];
    let found = |query: &crate::search::Query| {
        let hits = catalog.search(query);
        hits.page(0..hits.len())
    };
    for bits in (catalog.pending() as u8 % 4..32).step_by(4) {
        let manners = Manners::new(bits).unwrap();
        for text in texts {
            let on = Query::read_as(text, manners, &thursday());
            let spelled = manners.spelled(text);
            let off = Query::read(&spelled, &thursday());
            // A lone wildcard at the start is not an expression.
            let is_wrong = manners.has(Manner::Regex) && text == "*.JPG";
            assert_eq!(on.unclear().is_some(), is_wrong, "{text}, {manners:?}");
            assert_eq!(off.unclear().is_some(), is_wrong, "{spelled}");
            assert!(found(&on) == found(&off), "{context}, {text} e {spelled}");
        }
    }
    let case = Manners::NONE.toggled(Manner::Case);
    let wanted = expected.iter().filter(|r| raw(r).contains("Foto")).count();
    let on = Query::read_as("Foto", case, &thursday());
    assert_eq!(found(&on).len(), wanted);
}

/// Some folders of the disk, a whole disk and things that are no folder at all.
fn some_folders(expected: &[Row], seed: usize) -> Vec<Vec<String>> {
    let folders: Vec<&Row> = expected.iter().filter(|r| r.1).collect();
    let folder = |at: usize| folders[(seed + at * 7) % folders.len()].0.clone();
    // A file with no folder of the same name beside it, not even with other letter case: that one would be found instead.
    let is_alone = |r: &&Row| {
        let is_same = |f: &&Row| f.0.to_lowercase() == r.0.to_lowercase();
        !r.1 && !folders.iter().any(is_same)
    };
    let file = expected.iter().find(is_alone).map(|r| r.0.clone());
    vec![
        vec![folder(0)],
        vec![folder(1), folder(2), folder(3), folder(1)],
        vec!["D:\\".into(), format!("{}\\", folder(4))],
        vec!["C:".into(), "D:".into()],
        ["", "\\", "X:", "C:\\não existe\\a", "C:\\\\a"]
            .map(str::to_owned)
            .into_iter()
            .chain(file)
            .collect(),
    ]
}

fn is_under(path: &str, folder: &str) -> bool {
    let folder = folder.trim_end_matches('\\');
    let rest = path.strip_prefix(folder);
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'))
}

fn check_without(catalog: &Catalog, expected: &[Row], context: &str) {
    for without in some_folders(expected, expected.len() + catalog.pending()) {
        // A file or a path that doesn't exist removes nothing.
        let is_folder = |path: &&String| {
            let path = path.trim_end_matches('\\');
            expected.iter().any(|r| r.1 && r.0 == path)
        };
        let folders: Vec<&String> = without.iter().filter(is_folder).collect();
        for text in ["", "a", "foto", "c:", "\\a\\", "pasta:", "tamanho:>2kb"] {
            let all = catalog.search(&Query::parse(text));
            let mut wanted: Vec<Row> = all
                .page(0..all.len())
                .into_iter()
                .map(|i| row(catalog, i))
                .filter(|r| !folders.iter().any(|folder| is_under(&r.0, folder)))
                .collect();
            let some = catalog.search(&Query::parse(text).without(&ways(&without)));
            let found: Vec<Row> = some
                .page(0..some.len())
                .into_iter()
                .map(|i| row(catalog, i))
                .collect();
            assert_eq!(
                found, wanted,
                "{context}, search {text} without {without:?}"
            );
            assert_eq!(catalog.space(&some), space_by_hand(catalog, &some));
            let mut sorted: Vec<Row> = catalog
                .sorted(&some, Order::Path)
                .into_iter()
                .map(|i| row(catalog, i))
                .collect();
            sorted.sort();
            wanted.sort();
            assert_eq!(sorted, wanted);
        }
    }
}

/// The space of the hits the slow way: goes up folder by folder and skips the item if any of them was also found. The catalog has a way for few hits and another for many, and here both have to agree with it, because no simulated disk is large enough to need the second.
fn space_by_hand(catalog: &Catalog, hits: &Hits) -> u64 {
    let items = hits.page(0..hits.len());
    let found: HashSet<u32> = items.iter().copied().collect();
    let is_inside = |mut item: u32| loop {
        let up = catalog.parent(item);
        if up == item {
            return false;
        }
        if found.contains(&up) {
            return true;
        }
        item = up;
    };
    let alone = items.iter().filter(|item| !is_inside(**item));
    let space = alone.map(|item| catalog.data(*item).0).sum();
    let roots = catalog.roots();
    assert_eq!(catalog.space_of_few(hits), space, "few hits");
    assert_eq!(catalog.space_of_many(hits, &roots), space, "many hits");
    space
}

/// Kind and extension of a row, which is where the two group orders start.
fn group(row: &Row) -> (Kind, Vec<u8>) {
    let name = folded(split(&row.0).1.as_bytes());
    if row.1 {
        return (Kind::Folder, Vec::new());
    }
    let extension = extension(&name).to_vec();
    (Kind::of(false, &extension), extension)
}

/// The duplicates of each search, against a direct count among what the rest of it finds. Says how many showed up, so the test knows whether it got to check anything.
fn check_repeated(catalog: &Catalog, expected: &[Row], context: &str) -> usize {
    type Rule = fn(&Row, bool, bool) -> bool;
    // The row, whether there is another with the same name and whether there is another with the same name and size.
    let lates: [(&str, Rule); 9] = [
        ("repetidos:", |_, _, both| both),
        ("repetidos:nome", |_, name, _| name),
        ("!repetidos:", |_, _, both| !both),
        ("!dupe:", |_, name, _| !name),
        ("dupe:name;size | pasta:", |r, _, both| both || r.1),
        ("repetidos: | !tamanho:<4000", |r, _, both| {
            both || r.2 >= 4000
        }),
        ("c:\\a | !repetidos:nome", |r, name, _| {
            !name || folded(r.0.as_bytes()).starts_with(b"c:\\a")
        }),
        ("dupe: !repetidos:", |_, name, both| name && !both),
        ("repetidos: foto|repetidos:nome", |r, _, both| both && !r.1),
    ];
    let mut dice = Disk::new("X:", expected.len() as u64 * 17 + catalog.pending() as u64);
    let mut count = 0;
    let rests = ["", "a", "d:", "arquivo:", "!pasta:e", "tamanho:0", "foto"];
    for (late, rule) in lates {
        let rest = rests[dice.random(rests.len())];
        let kind = [None, None, Some(Kind::Picture)][dice.random(3)];
        let without = if dice.random(3) == 0 {
            some_folders(expected, dice.random(50)).swap_remove(dice.random(4))
        } else {
            Vec::new()
        };
        let search = |text: &str| {
            let query = Query::read(text, &thursday()).only(kind);
            let query = query.without(&ways(&without));
            let hits = catalog.search(&query);
            assert_eq!(catalog.space(&hits), space_by_hand(catalog, &hits));
            let items = hits.page(0..hits.len()).into_iter();
            items.map(|i| row(catalog, i)).collect::<Vec<Row>>()
        };
        let among = search(rest);
        let key = |r: &Row| folded(split(&r.0).1.as_bytes());
        let mut names: HashMap<Vec<u8>, usize> = HashMap::new();
        let mut both: HashMap<(Vec<u8>, u64), usize> = HashMap::new();
        for r in among.iter().filter(|r| !r.1) {
            *names.entry(key(r)).or_default() += 1;
            *both.entry((key(r), r.2)).or_default() += 1;
        }
        let is_wanted = |r: &&Row| {
            let by_name = !r.1 && names[&key(r)] > 1;
            rule(r, by_name, !r.1 && both[&(key(r), r.2)] > 1)
        };
        let wanted: Vec<&Row> = among.iter().filter(is_wanted).collect();
        for text in [format!("{rest} {late}"), format!("{late} {rest}")] {
            let found = search(&text);
            assert!(
                found.iter().eq(wanted.iter().copied()),
                "{context}, search {text}, {kind:?} without {without:?}: {found:#?} instead of {wanted:#?}"
            );
        }
        count += both.values().filter(|n| **n > 1).count();
    }
    count
}

/// The files equal in each thing that can be compared, with equal names or not.
fn check_alike(catalog: &Catalog, context: &str) {
    type Key = (Vec<u8>, Vec<u8>, u64, u32);
    let label = |r: &Row| r.4[3].to_string().into_bytes();
    let part = |r: &Row| {
        let (name, extension) = (folded(raw(r).as_bytes()), group(r).1);
        let end = if extension.is_empty() {
            0
        } else {
            extension.len() + 1
        };
        name[..name.len() - end].to_vec()
    };
    let name = |r: &Row| folded(raw(r).as_bytes());
    let none = Vec::new;
    type Way<'a> = (&'a str, &'a dyn Fn(&Row) -> Key);
    let home = |r: &Row| split(&r.0).0.join("\\").into_bytes();
    let ways: [Way; 15] = [
        ("pathdupe:", &|r| (home(r), none(), 0, 0)),
        ("dupe:path;size", &|r| (home(r), none(), r.2, 0)),
        ("dupe:size", &|r| (none(), none(), r.2, 0)),
        ("sizedupe:", &|r| (none(), none(), r.2, 0)),
        ("namepartdupe:", &|r| (part(r), none(), 0, 0)),
        ("repetidos:ext", &|r| (none(), group(r).1, 0, 0)),
        ("dmdupe:", &|r| (none(), none(), 0, r.3)),
        ("dupe:name;dm", &|r| (name(r), none(), 0, r.3)),
        ("dcdupe:", &|r| (none(), none(), 0, r.4[0])),
        ("dupe:name;da", &|r| (name(r), none(), 0, r.4[1])),
        ("attribdupe:", &|r| (none(), label(r), 0, 0)),
        ("dupe-attr:", &|r| (none(), label(r), 0, 0)),
        ("repetidos:nome;atributos;criacao", &|r| {
            (name(r), label(r), 0, r.4[0])
        }),
        ("repetidos:tamanho;ext", &|r| (none(), group(r).1, r.2, 0)),
        ("repetidos:parte;tamanho;data", &|r| {
            (part(r), none(), r.2, r.3)
        }),
    ];
    for (text, key) in ways {
        for rest in ["", "a", "!ext:jpg"] {
            let search = |text: &str| {
                let hits = catalog.search(&Query::read(text, &thursday()));
                let items = hits.page(0..hits.len()).into_iter();
                items.map(|i| row(catalog, i)).collect::<Vec<Row>>()
            };
            let mut among = search(rest);
            among.retain(|r| !r.1);
            let mut count: HashMap<Key, usize> = HashMap::new();
            among
                .iter()
                .for_each(|r| *count.entry(key(r)).or_default() += 1);
            among.retain(|r| count[&key(r)] > 1);
            assert_eq!(
                search(&format!("{rest} {text}")),
                among,
                "{context}, {text} {rest}"
            );
        }
    }
}

/// Which groups of equals show and how many of each, against the groups made by hand.
fn check_groups(catalog: &Catalog, expected: &[Row], context: &str) {
    type Key = (Vec<u8>, u64);
    let name = |r: &Row| folded(raw(r).as_bytes());
    type Way<'a> = (&'a str, &'a dyn Fn(&Row) -> Key);
    let ways: [Way; 3] = [
        ("nome", &|r| (name(r), 0)),
        ("size", &|r| (Vec::new(), r.2)),
        ("name;tamanho", &|r| (name(r), r.2)),
    ];
    let search = |text: &str| {
        let query = Query::read(text, &thursday());
        assert_eq!(query.unclear(), None, "{text}");
        let hits = catalog.search(&query);
        let items = hits.page(0..hits.len()).into_iter();
        items.map(|i| row(catalog, i)).collect::<Vec<Row>>()
    };
    let seed = expected.len() + catalog.pending();
    let place = &some_folders(expected, seed)[0][0];
    let place = &place.trim_end_matches('\\');
    for (same, key) in ways {
        for rest in ["", "!ext:jpg"] {
            let mut among = search(rest);
            among.retain(|r| !r.1);
            let mut groups: HashMap<Key, Vec<&Row>> = HashMap::new();
            among
                .iter()
                .for_each(|r| groups.entry(key(r)).or_default().push(r));
            let size = |r: &Row| groups[&key(r)].len();
            let has_copy = |r: &Row| groups[&key(r)].iter().any(|r| is_under(&r.0, place));
            type Rule<'a> = &'a dyn Fn(&Row) -> bool;
            let rules: [(String, Rule); 6] = [
                (format!("únicos:{same}"), &|r| size(r) == 1),
                (format!("!unique:{same} arquivo:"), &|r| size(r) > 1),
                (format!("repetidos:{same} cópias:>2"), &|r| size(r) > 2),
                (format!("dupe-min:2 dupe:{same} dupe-max:3"), &|r| {
                    (2..=3).contains(&size(r))
                }),
                (format!("dupe:{same} cópia-em:\"{place}\""), &|r| {
                    size(r) > 1 && has_copy(r)
                }),
                (
                    format!("dupe:{same} dupe-from:\"{place}\\\" cópias:2"),
                    &|r| size(r) == 2 && has_copy(r),
                ),
            ];
            for (text, rule) in rules.iter().filter(|(text, _)| !needs_disk(text)) {
                let wanted: Vec<&Row> = among.iter().filter(|r| rule(r)).collect();
                let found = search(&format!("{rest} {text}"));
                assert!(found.iter().eq(wanted), "{context}, {text} {rest}");
            }
            // Which of the equals stays is the search's choice, but it is always one of each group.
            let repeated = groups.values().filter(|group| group.len() > 1).count();
            for (text, count) in [
                (format!("distintos:{same}"), groups.len()),
                (format!("repetidos:{same} por-grupo:1"), repeated),
            ] {
                let found = search(&format!("{rest} {text}"));
                let keys: HashSet<Key> = found.iter().map(key).collect();
                assert_eq!(
                    (found.len(), keys.len()),
                    (count, count),
                    "{context}, {text}"
                );
                assert!(found.iter().all(|r| among.contains(r)), "{text}");
            }
        }
    }
    assert_eq!(search("cópias:>2"), search("repetidos: cópias:>2"));
}

/// Checks everything and returns how many groups of duplicates there were.
fn check(catalog: &Catalog, disks: &[Disk], context: &str) -> usize {
    let mut expected: Vec<Row> = disks.iter().flat_map(Disk::rows).collect();
    expected.sort();
    let everything = catalog.search(&Query::parse(""));
    let mut found: Vec<Row> = everything
        .page(0..usize::MAX)
        .into_iter()
        .map(|i| row(catalog, i))
        .collect();
    found.sort();
    let extra: Vec<&Row> = found.iter().filter(|r| !expected.contains(r)).collect();
    let missing: Vec<&Row> = expected.iter().filter(|r| !found.contains(r)).collect();
    assert!(
        extra.is_empty() && missing.is_empty(),
        "{context}: extra {extra:?}, missing {missing:?}"
    );
    assert_eq!(found.len(), expected.len(), "{context}: repeated item");
    let mut guards: Vec<(String, u32)> = everything
        .page(0..usize::MAX)
        .into_iter()
        .map(|item| (row(catalog, item).0, catalog.facts(item).guard))
        .collect();
    guards.sort();
    let mut wanted: Vec<(String, u32)> = disks.iter().flat_map(Disk::guards).collect();
    wanted.sort();
    assert_eq!(guards, wanted, "{context}: permissions");
    for r in catalog.recent.iter().filter(|r| r.alive) {
        assert_eq!(r.place, catalog.place(&r.name), "{context}: old place");
    }
    check_limits(catalog, &expected, context);
    check_mixed(catalog, &expected, context);
    check_divided(catalog, context);
    check_inside(catalog, &expected, context);
    check_manners(catalog, &expected, context);
    check_typed(catalog, context);
    check_without(catalog, &expected, context);
    check_alike(catalog, context);
    check_groups(catalog, &expected, context);
    let repeated = check_repeated(catalog, &expected, context);

    let queries = [
        "a",
        "É",
        "foto",
        "FOTO jpg",
        "\"x y\"",
        "x y",
        "日",
        "zzz",
        "c:",
        "d: a",
        "\\a\\",
        "a\\b",
        "b\\",
        "\\",
        "c:\\a",
        "\\e",
        "\\node_modules\\ .",
        "a\\b\\e",
        "b\\a\\",
        "relatorio final",
    ];
    for text in queries {
        let hits = catalog.search(&Query::parse(text));
        let terms: Vec<Vec<u8>> = if text.contains('"') {
            vec![b"x y".to_vec()]
        } else {
            text.split(' ').map(|t| folded(t.as_bytes())).collect()
        };
        let matches = |r: &&Row| {
            let name = folded(split(&r.0).1.as_bytes());
            let path = folded(r.0.as_bytes());
            terms.iter().all(|t| {
                let place = if t.contains(&b'\\') || t.contains(&b':') {
                    &path
                } else {
                    &name
                };
                place.windows(t.len()).any(|w| w == &t[..])
            })
        };
        let wanted: Vec<&Row> = expected.iter().filter(matches).collect();
        assert_eq!(hits.len(), wanted.len(), "{context}, search {text}");
        assert_eq!(
            catalog.space(&hits),
            space_by_hand(catalog, &hits),
            "{context}, space of {text}"
        );
        for kind in Kind::ALL {
            let hits = catalog.search(&Query::parse(text).only(Some(kind)));
            let mut found: Vec<Row> = hits
                .page(0..hits.len())
                .into_iter()
                .map(|i| row(catalog, i))
                .collect();
            found.sort();
            let wanted = wanted.iter().filter(|r| group(r).0 == kind);
            assert!(
                found.iter().eq(wanted.copied()),
                "{context}, search {text}, kind {kind:?}"
            );
            assert_eq!(catalog.space(&hits), space_by_hand(catalog, &hits));
        }
        for order in Order::ALL {
            let rows: Vec<Row> = catalog
                .sorted(&hits, order)
                .into_iter()
                .map(|i| row(catalog, i))
                .collect();
            let in_order = rows.is_sorted_by(|a, b| {
                let (left, right) = (split(&a.0), split(&b.0));
                let by_name = || cmp_names(left.1.as_bytes(), right.1.as_bytes());
                match order {
                    Order::Name => by_name().is_le(),
                    Order::Path => cmp_folders(&left.0, &right.0).then_with(by_name).is_le(),
                    Order::Size => a.2 <= b.2,
                    Order::Modified => a.3 <= b.3,
                    Order::Created => a.4[0] <= b.4[0],
                    Order::Accessed => a.4[1] <= b.4[1],
                    Order::Seen => a.4[2] <= b.4[2],
                    Order::Attributes => {
                        let key = |r: &Row| crate::attributes::letters(r.4[3], r.1);
                        key(a).cmp(&key(b)).then_with(by_name).is_le()
                    }
                    Order::Extension => {
                        let key = |r: &Row| (!r.1, group(r).1);
                        key(a).cmp(&key(b)).then_with(by_name).is_le()
                    }
                    Order::Kind => group(a).cmp(&group(b)).then_with(by_name).is_le(),
                }
            });
            assert!(
                in_order,
                "{context}, search {text}, order {order:?}: {rows:#?}"
            );
            let mut rows: Vec<&Row> = rows.iter().collect();
            rows.sort();
            assert_eq!(rows, wanted, "{context}, search {text}, order {order:?}");
        }
        let all = hits.page(0..hits.len());
        for start in [0, 1, all.len() / 2, all.len()] {
            let end = (start + 7).min(all.len());
            assert_eq!(hits.page(start..start + 7), all[start.min(end)..end]);
        }
    }
    repeated
}

fn run(seed: u64, steps: usize) {
    let mut disks = [Disk::new("C:", seed), Disk::new("D:", seed + 1000)];
    let path = temp_index();
    let mut builder = Builder::default();
    for (volume, disk) in disks.iter_mut().enumerate() {
        disk.scan(&mut builder, volume as u8);
        // Part of what was already read in the scan comes back through the journal, as when the disk changes during the reading.
        disk.journal.drain(..30.min(disk.journal.len()));
    }
    builder.finish(&path).unwrap();
    let mut catalog = Catalog::open(&path).unwrap();
    let mut repeated = check(&catalog, &disks, &format!("seed {seed}, just built"));

    for step in 0..steps {
        for (volume, disk) in disks.iter_mut().enumerate() {
            for _ in 0..disk.random(6) {
                disk.step();
            }
            let count = disk.random(disk.journal.len() + 1);
            let batch = disk.take(count);
            catalog
                .apply(volume as u8, &batch, |r| Ok(disk.state(r)))
                .unwrap();
        }
        if step % 25 == 24 {
            for (volume, disk) in disks.iter_mut().enumerate() {
                let batch = disk.take_all();
                catalog
                    .apply(volume as u8, &batch, |r| Ok(disk.state(r)))
                    .unwrap();
            }
            repeated += check(&catalog, &disks, &format!("seed {seed}, step {step}"));
            if step % 50 == 49 {
                catalog = catalog.merge(&path).unwrap();
                assert_eq!(catalog.pending(), 0);
                repeated += check(
                    &catalog,
                    &disks,
                    &format!("seed {seed}, step {step}, after the merge"),
                );
            }
        }
    }
    assert!(repeated > 0, "seed {seed}: no duplicates to check");
    drop(catalog);
    std::fs::remove_file(path).unwrap();
}

/// After reading the whole disk, the service reads the end of the journal again. Tens of thousands of files stayed in memory only because of the date in those lines, a few steps from forcing the index to be written again.
#[test]
fn journal_reread_after_the_scan_does_not_weigh() {
    let mut disk = Disk::new("C:", 90);
    let path = temp_index();
    let mut builder = Builder::default();
    disk.scan(&mut builder, 0);
    builder.finish(&path).unwrap();
    let mut catalog = Catalog::open(&path).unwrap();
    let batch = disk.take_all();
    assert!(batch.len() > 30);
    let state = |r| Ok(disk.state(r));
    catalog.apply(0, &batch, state).unwrap();
    assert_eq!(catalog.pending(), 0);
    check(&catalog, std::slice::from_ref(&disk), "relido");

    // What changes and goes back to how it is in the index doesn't stay either.
    let (record, node) = disk.nodes.iter().find(|(_, n)| !n.is_dir).unwrap();
    let (parent, name) = &node.links[0];
    let line = |time| Change {
        record: *record,
        sequence: node.sequence,
        parent: *parent,
        reason: DATA_EXTEND,
        time,
        is_dir: false,
        name: name.as_bytes().to_vec(),
    };
    let last = disk.seen[&(*record, node.sequence)];
    catalog.apply(0, &[line(last + 9)], state).unwrap();
    assert_eq!(catalog.pending(), 1);
    catalog.apply(0, &[line(last)], state).unwrap();
    assert_eq!(catalog.pending(), 0);
    check(&catalog, std::slice::from_ref(&disk), "de volta");
    drop(catalog);
    std::fs::remove_file(path).unwrap();
}

/// A disk with a journal and one without, which enters and leaves the index while both change.
fn run_walked(seed: u64) {
    let mut disks = vec![Disk::new("C:", seed), Disk::new("E:", seed + 1000)];
    let path = temp_index();
    let mut builder = Builder::default();
    disks[0].scan(&mut builder, 0);
    disks[0].journal.clear();
    builder.finish(&path).unwrap();
    let mut catalog = Catalog::open(&path).unwrap();
    for step in 0..60 {
        let context = format!("seed {seed}, step {step}");
        // The first disk is left with changes in memory, which the swap must not lose.
        for disk in &mut disks {
            for _ in 0..disk.random(12) {
                disk.step();
            }
        }
        let batch = disks[0].take_all();
        let state = |r| Ok(disks[0].state(r));
        catalog.apply(0, &batch, state).unwrap();
        if step % 20 == 0 {
            let fresh = disks[1].fresh();
            catalog = catalog.join(&[0], fresh.catalog(), &path).unwrap();
            assert_eq!(catalog.pending(), 0);
        } else {
            catalog.refresh(1, &disks[1].listing(), 1);
        }
        if step % 10 == 0 {
            check(&catalog, &disks, &context);
        }
        if step % 20 == 13 {
            catalog = catalog.merge(&path).unwrap();
        }
        // With nothing new on the disk, nothing changes for whoever has the list on screen.
        let version = catalog.version();
        catalog.refresh(1, &disks[1].listing(), 1);
        assert_eq!(catalog.version(), version, "{context}");
        if step % 20 == 19 {
            catalog = catalog.join(&[0], None, &path).unwrap();
            check(
                &catalog,
                &disks[..1],
                &format!("{context}, without the second"),
            );
        }
    }
    drop(catalog);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn disk_without_a_journal_comes_in_changes_and_leaves() {
    std::thread::scope(|s| {
        for seed in 0..8 {
            s.spawn(move || run_walked(seed * 7919));
        }
    });
}

/// Without a journal, what is known is the time of the read in which the difference showed up.
#[test]
fn disk_without_a_journal_says_when_the_change_was_seen() {
    let list = |files: &[(&str, Data)], folder: Data| {
        let mut out = Listing::default();
        let mut push = |parent, is_dir, name: &str, data| {
            out.push(listing::Item {
                parent,
                is_dir,
                data,
                name: name.as_bytes(),
            })
        };
        push(0, true, "E:", about(0, 1));
        push(0, true, "pasta", folder);
        for (name, data) in files {
            push(1, false, name, *data);
        }
        out
    };
    let old = about(10, 5);
    let before = list(
        &[
            ("cresceu", old),
            ("igual", old),
            ("lido", old),
            ("oculto", old),
        ],
        old,
    );
    let path = temp_index();
    before.build(&path, VolumeInfo::default()).unwrap();
    let mut catalog = Catalog::open(&path).unwrap();
    let after = list(
        &[
            ("cresceu", about(11, 5)),
            ("igual", old),
            (
                "lido",
                Data {
                    accessed: 70,
                    ..old
                },
            ),
            (
                "oculto",
                Data {
                    attributes: 2,
                    ..old
                },
            ),
            ("novo", old),
        ],
        about(0, 60),
    );
    let seen = |catalog: &Catalog| {
        let hits = catalog.search(&Query::parse("mudou:!desconhecida"));
        let items = hits.page(0..hits.len()).into_iter();
        let name = |i| split(&row(catalog, i).0).1.to_owned();
        let all = items.map(|i| (name(i), catalog.moment(i, Moment::Seen)));
        all.collect::<Vec<_>>()
    };
    assert_eq!(seen(&catalog), []);
    catalog.refresh(0, &after, 100);
    let wanted = [("cresceu", 100), ("novo", 100), ("oculto", 100)];
    let wanted = wanted.map(|(name, at)| (name.to_owned(), at));
    assert_eq!(seen(&catalog), wanted);
    catalog.refresh(0, &after, 200);
    assert_eq!(seen(&catalog), wanted);
    // Writing the index doesn't lose the date.
    catalog = catalog.merge(&path).unwrap();
    assert_eq!(seen(&catalog), wanted);
    drop(catalog);
    std::fs::remove_file(path).unwrap();
}

/// The index of what is arriving is temporary.
#[test]
fn separate_index_disappears_along() {
    let path = temp_index();
    let list = Disk::new("E:", 1).listing();
    let fresh = Fresh::of(&list, path.clone(), VolumeInfo::default()).unwrap();
    let items = fresh.catalog().unwrap().view().items;
    assert_eq!(items, list.len() as usize);
    assert!(path.exists());
    drop(fresh);
    assert!(!path.exists());
}

/// With enough names for each thread to take a piece, the groups cut at the boundary must be seen too.
#[test]
fn duplicates_at_the_boundary_between_threads() {
    let path = temp_index();
    let mut builder = Builder::default();
    let file = |record: u32, size: u64| Entry {
        parent: 0,
        is_dir: record == ROOT,
        data: about(size, 0),
        volume: 0,
        record,
    };
    builder.push(b"C:", file(ROOT, 0));
    let names = 4_000;
    for i in 0..names {
        // Three different names that are the same to the search, and only two with the same size.
        let name = format!("arquivo {i:05}.txt");
        for (at, name) in [name.clone(), name.to_uppercase(), name.replace('a', "á")]
            .iter()
            .enumerate()
        {
            let size = i as u64 + (at as u64 / 2);
            builder.push(name.as_bytes(), file(100 + i * 3 + at as u32, size));
        }
        builder.push(format!("só um {i}").as_bytes(), file(50_000 + i, 7));
    }
    builder.volume(VolumeInfo {
        letter: 'C' as u32,
        ..Default::default()
    });
    builder.finish(&path).unwrap();
    let catalog = Catalog::open(&path).unwrap();
    let count = |text: &str| catalog.search(&Query::parse(text)).len() as u32;
    assert_eq!(count(""), names * 4 + 1);
    assert_eq!(count("repetidos:nome"), names * 3);
    assert_eq!(count("repetidos:"), names * 2);
    assert_eq!(count("arquivo: !repetidos:"), names * 2);
    // Only the largest of all has no pair.
    assert_eq!(count("dupe:size"), names * 4 - 1);
    assert_eq!(count("dupe:name;ext;size"), names * 2);
    assert_eq!(count("namepartdupe:"), names * 3);
    assert_eq!(count("raiz:childfilecount:>9999"), 1);
    drop(catalog);
    std::fs::remove_file(path).unwrap();
}

/// An expression that went past the work that is accepted answers that it found nothing, even reversed, instead of answering wrong.
#[test]
fn exhausted_expression_finds_nothing() {
    let mut builder = Builder::default();
    Disk::new("C:", 3).scan(&mut builder, 0);
    let path = temp_index();
    builder.finish(&path).unwrap();
    let catalog = Catalog::open(&path).unwrap();
    let texts = ["regex:a", "!regex:a", r"!regex:a\\", "foto|regex:x"];
    for text in texts.into_iter().chain(["child:regex:.", "!child:regex:a"]) {
        let query = Query::parse(text);
        assert!(!catalog.search(&query).is_empty(), "{text}");
        query.tire();
        assert!(catalog.search(&query).is_empty(), "{text}");
    }
    drop(catalog);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn catalog_follows_the_disk() {
    // For a long sweep: SNOUT_SEEDS=1000 cargo test --release
    let count = std::env::var("SNOUT_SEEDS").map_or(12, |n| n.parse().unwrap());
    std::thread::scope(|s| {
        for worker in 0..8 {
            s.spawn(move || (0..count).for_each(|i| run(worker * 100_000 + i, 150)));
        }
    });
}

/// The simulated disks are small and fit in a single thread. Here the index is large enough for the search to be divided.
#[test]
fn search_divided_between_threads() {
    let entry = |parent, is_dir, record: u32| Entry {
        parent,
        is_dir,
        data: Data {
            created: record * 31 % 50_000,
            accessed: record * 17 % 50_000,
            attributes: [0x20, 0, 0x22, 0x2021][record as usize % 4],
            seen: if record.is_multiple_of(50) { record } else { 0 },
            ..about(record as u64 * 7919 % 100_000, record * 104_729 % 50_000)
        },
        volume: 0,
        record,
    };
    let mut builder = Builder::default();
    let mut paths = vec!["C:".to_owned()];
    let root = builder.push(b"C:", entry(0, true, ROOT));
    for i in 1..30_000u32 {
        let is_dir = i % 9 == 1;
        // The parent is always a folder already created: the root or one of the positions 1, 10, 19...
        let parent = if i < 20 {
            0
        } else {
            (i * 31 % (i / 9)) / 4 * 9 + 1
        };
        let name = format!(
            "{} {}{}",
            NAMES[i as usize % NAMES.len()],
            i % 7001,
            ["", "ção", ".JPG"][i as usize % 3]
        );
        builder.push(name.as_bytes(), entry(parent, is_dir, i + 100));
        paths.push(format!("{}\\{name}", paths[parent as usize]));
    }
    builder.volume(VolumeInfo {
        root,
        ..Default::default()
    });
    let path = temp_index();
    builder.finish(&path).unwrap();
    let catalog = Catalog::open(&path).unwrap();
    assert!(catalog.view().names.blocks.len() > 64 * 8);
    let paths: Vec<Vec<u8>> = paths.iter().map(|p| folded(p.as_bytes())).collect();
    let all_items = catalog.search(&Query::parse("")).page(0..usize::MAX);
    for text in [
        "",
        "a",
        "FOTO 12",
        "cao",
        "zzz",
        "c:",
        "foto\\",
        "\\a 1",
        "ab 5\\x y",
        "é 12\\ 7",
    ] {
        let hits = catalog.search(&Query::parse(text));
        let terms: Vec<Vec<u8>> = match text {
            "ab 5\\x y" => vec![b"ab".to_vec(), b"5\\x".to_vec(), b"y".to_vec()],
            _ => text.split(' ').map(|t| folded(t.as_bytes())).collect(),
        };
        let expected = paths.iter().filter(|path| {
            let name = path.rsplit(|b| *b == b'\\').next().unwrap();
            terms.iter().filter(|t| !t.is_empty()).all(|t| {
                let place = if t.contains(&b'\\') || t.contains(&b':') {
                    path
                } else {
                    name
                };
                place.windows(t.len()).any(|w| w == &t[..])
            })
        });
        assert_eq!(hits.len(), expected.count(), "{text}");
        assert_eq!(
            catalog.space(&hits),
            space_by_hand(&catalog, &hits),
            "{text}"
        );
        for kind in Kind::ALL {
            let some = catalog.search(&Query::parse(text).only(Some(kind)));
            let all = hits.page(0..hits.len()).into_iter();
            let wanted = all.filter(|i| group(&row(&catalog, *i)).0 == kind);
            assert!(wanted.eq(some.page(0..some.len())), "{text}, {kind:?}");
            assert_eq!(catalog.space(&some), space_by_hand(&catalog, &some));
        }
        for (limits, rule) in [
            (
                "tamanho:>50000",
                (|size, _| size > 50_000) as fn(u64, u32) -> bool,
            ),
            ("size:10kb..20kb", |size, _| {
                (10_240..=20_480).contains(&size)
            }),
            ("data:1970 tamanho:0..90000", |size, time| {
                time > 0 && size <= 90_000
            }),
        ] {
            let query = Query::read(&format!("{text} {limits}"), &thursday());
            let some = catalog.search(&query);
            let all = hits.page(0..hits.len()).into_iter();
            let wanted: Vec<u32> = all
                .filter(|i| rule(catalog.data(*i).0, catalog.data(*i).1))
                .collect();
            assert_eq!(some.page(0..some.len()), wanted, "{text} {limits}");
            assert_eq!(catalog.space(&some), space_by_hand(&catalog, &some));
        }
        // A folder near the root, with plenty of things inside, and another inside it.
        let without = [
            back(catalog.path(catalog.parent(all_items[all_items.len() / 2]))),
            back(catalog.path(catalog.parent(all_items[all_items.len() / 3]))),
        ];
        let some = catalog.search(&Query::parse(text).without(&ways(&without)));
        let kept = hits.page(0..hits.len()).into_iter().filter(|i| {
            let path = back(catalog.path(*i));
            !without.iter().any(|folder| is_under(&path, folder))
        });
        assert!(
            kept.eq(some.page(0..some.len())),
            "{text} without {without:?}"
        );
        assert_eq!(catalog.space(&some), space_by_hand(&catalog, &some));
        type Rule = fn(&[u8], bool) -> bool;
        for (more, rule) in [
            ("*.jpg", (|path, _| path.ends_with(b".jpg")) as Rule),
            ("!*.jpg", |path, _| !path.ends_with(b".jpg")),
            ("pasta:|ext:jpg", |path, is_dir| {
                is_dir || path.ends_with(b".jpg")
            }),
            ("!\\foto*\\", |path, _| {
                let names: Vec<&[u8]> = path.split(|b| *b == b'\\').collect();
                let folders = &names[1..names.len().max(2) - 1];
                !folders.iter().any(|f| f.starts_with(b"foto"))
            }),
        ] {
            let some = catalog.search(&Query::parse(&format!("{text} {more}")));
            let all = hits.page(0..hits.len()).into_iter();
            let wanted: Vec<u32> = all
                .filter(|i| {
                    let path = back(catalog.path(*i));
                    rule(&folded(path.as_bytes()), catalog.is_dir(*i))
                })
                .collect();
            assert_eq!(some.page(0..some.len()), wanted, "{text} {more}");
        }
        let by_kind = catalog.sorted(&hits, Order::Kind);
        assert_eq!(by_kind.len(), hits.len());
        assert!(by_kind.is_sorted_by_key(|i| group(&row(&catalog, *i))));
        let by_size = catalog.sorted(&hits, Order::Size);
        assert!(by_size.is_sorted_by_key(|i| catalog.data(*i).0));
        for order in Order::ALL {
            if let Some(moment) = order.moment() {
                let sorted = catalog.sorted(&hits, order);
                assert!(sorted.is_sorted_by_key(|i| catalog.moment(*i, moment)));
            }
        }
        let by_path = catalog.sorted(&hits, Order::Path);
        assert!(by_path.is_sorted_by(|a, b| {
            let (a, b) = (back(catalog.path(*a)), back(catalog.path(*b)));
            let ((a, x), (b, y)) = (split(&a), split(&b));
            cmp_folders(&a, &b)
                .then_with(|| cmp_names(x.as_bytes(), y.as_bytes()))
                .is_le()
        }));
    }
    drop(catalog);
    std::fs::remove_file(path).unwrap();
}

/// Up to sixty folders a path term finds what it asks for. Past that it finds nothing, and negated it leaves everything.
#[test]
fn path_term_with_too_many_folders_finds_nothing() {
    const DEPTH: u32 = 70;
    let entry = |parent, is_dir, record| Entry {
        parent,
        is_dir,
        data: about(0, 0),
        volume: 0,
        record,
    };
    let mut builder = Builder::default();
    let root = builder.push(b"C:", entry(0, true, ROOT));
    let mut parent = root;
    for i in 0..DEPTH {
        parent = builder.push(b"a", entry(parent, true, i + 100));
    }
    builder.volume(VolumeInfo {
        root,
        ..Default::default()
    });
    let path = temp_index();
    builder.finish(&path).unwrap();
    let catalog = Catalog::open(&path).unwrap();
    let count = |text: &str| catalog.search(&Query::parse(text)).len();
    for folders in 1..=DEPTH as usize {
        let found = if folders <= 60 {
            DEPTH as usize - folders
        } else {
            0
        };
        let open = "a\\".repeat(folders);
        let all = DEPTH as usize + 1;
        assert_eq!(count(&open), found, "{folders} folders");
        assert_eq!(count(&format!("!{open}")), all - found, "not {folders}");
        assert_eq!(count(&format!("{open}a")), found, "{folders} and a name");
        assert_eq!(count(&format!("{open}*")), found, "{folders} and any name");
        assert_eq!(count(&format!("{open} a")), found, "{folders} besides a");
    }
    drop(catalog);
    std::fs::remove_file(path).unwrap();
}

/// The items are looked at 64 at a time, and here they end right on the edge or next to it.
#[test]
fn path_search_reaches_the_last_item() {
    for items in [63, 64, 65, 127, 128, 129, 192] {
        let entry = |parent, is_dir, record| Entry {
            parent,
            is_dir,
            data: about(0, 0),
            volume: 0,
            record,
        };
        let mut builder = Builder::default();
        let root = builder.push(b"C:", entry(0, true, ROOT));
        let folder = builder.push(b"a", entry(root, true, 100));
        for i in 2..items {
            builder.push(format!("z{i}").as_bytes(), entry(folder, false, i + 100));
        }
        builder.volume(VolumeInfo {
            root,
            ..Default::default()
        });
        let path = temp_index();
        builder.finish(&path).unwrap();
        let catalog = Catalog::open(&path).unwrap();
        assert_eq!(catalog.view().items, items as usize);
        let count = |text: &str| catalog.search(&Query::parse(text)).len() as u32;
        for text in ["\\a\\", "a\\z", "\\a\\*", "arquivo:c:\\", "\\a\\ z"] {
            assert_eq!(count(text), items - 2, "{text}, {items} items");
        }
        assert_eq!(count("!\\a\\"), 2, "{items} items");
        drop(catalog);
        std::fs::remove_file(path).unwrap();
    }
}

/// Letter case doesn't separate two folders on Windows, but accents do. Only in a folder used by Linux can both spellings exist, and then the identical spelling wins.
#[test]
fn excluded_folder_is_found_as_windows_would_find_it() {
    let entry = |parent, is_dir, record| Entry {
        parent,
        is_dir,
        data: about(1, 1),
        volume: 0,
        record,
    };
    let mut builder = Builder::default();
    let root = builder.push(b"C:", entry(0, true, ROOT));
    let mut record = 100;
    let mut push = |parent, name: &str, is_dir| {
        record += 1;
        builder.push(name.as_bytes(), entry(parent, is_dir, record))
    };
    for name in [
        "Ação", "Acao", "AÇÃO 2", "acaO 2", "linux", "LINUX", "Só Uma",
    ] {
        let folder = push(root, name, true);
        push(folder, &format!("dentro de {name}"), false);
    }
    // A file with the name of a folder that doesn't exist.
    push(root, "nota", false);
    builder.volume(VolumeInfo {
        root,
        ..Default::default()
    });
    let path = temp_index();
    builder.finish(&path).unwrap();
    let catalog = Catalog::open(&path).unwrap();
    let all = catalog.search(&Query::parse("")).len();
    for (folder, gone) in [
        (r"C:\Ação", Some("Ação")),
        (r"c:\ação", Some("Ação")),
        (r"C:\ACAO\", Some("Acao")),
        (r"C:\ação 2", Some("AÇÃO 2")),
        (r"C:\ACAO 2", Some("acaO 2")),
        (r"C:\linux", Some("linux")),
        (r"C:\LINUX", Some("LINUX")),
        (r"C:\SÓ UMA", Some("Só Uma")),
        (r"C:\so uma", None),
        (r"C:\nota", None),
        (r"C:\Ação\dentro de Ação", None),
    ] {
        let hits = catalog.search(&Query::parse("").without(&[way(folder)]));
        let left: Vec<Row> = hits
            .page(0..all)
            .into_iter()
            .map(|i| row(&catalog, i))
            .collect();
        assert_eq!(
            left.len(),
            all - if gone.is_some() { 2 } else { 0 },
            "{folder}"
        );
        if let Some(gone) = gone {
            assert!(left.iter().all(|r| !is_under(&r.0, &format!(r"C:\{gone}"))));
        }
    }
    drop(catalog);
    std::fs::remove_file(path).unwrap();
}

/// Each example of the help finds what the explanation beside it promises, and only that.
#[test]
fn help_examples_find_what_they_promise() {
    const MB: u64 = 1 << 20;
    let today = calendar::day(2024, 12, 28).unwrap();
    let calendar = Calendar::fixed(today, Habits::default());
    let june = calendar::day(2024, 6, 15).unwrap();
    let old = calendar::day(2019, 1, 1).unwrap();
    let disk = [
        (r"C:\fotos", 0, old),
        (r"C:\fotos\foto praia.jpg", MB, old),
        (r"C:\fotos\2024", 0, old),
        (r"C:\fotos\2024\praia foto.jpg", 3 * MB, june),
        (r"C:\praia.txt", 10, old),
        (r"C:\backup foto.png", 20, old),
        (r"C:\contrato.pdf", 30, old),
        (r"C:\nota fiscal.txt", 40, today),
        (r"C:\nota da loja fiscal.txt", 50, today - 1),
        (r"C:\aula.mkv", 2048 * MB, today - 6),
        (r"D:\contrato.docx", 60, today - 7),
        (r"D:\aula.mkv", 2048 * MB, old),
    ];
    // In screen order, the rows of the disk each example finds. A folder has the size of what is inside it, and the last two are the disks themselves.
    const DISKS: [&str; 2] = ["C:", "D:"];
    let expected: [&[usize]; 20] = [
        &[1, 3],
        &[0, 1, 3, 4, 5],
        &[0, 5],
        &[7],
        &[1],
        &[1, 2, 3],
        &[1, 3],
        &[1],
        &[6],
        &[6, 10],
        &[0],
        &[1, 3, 5],
        &[9, 11],
        &[9, 11, 12, 13],
        &[0, 1, 2, 3],
        &[7],
        &[7, 8, 9],
        &[3],
        &[3],
        // The index only answers for the name and the date. The sieve is what checks the text.
        &[6, 10],
    ];
    let english = [
        ("fotos", "photos"),
        ("foto", "photo"),
        ("praia", "beach"),
        ("contrato", "contract"),
        ("nota fiscal", "tax return"),
        ("nota da loja fiscal", "tax form return"),
    ];
    for (t, words) in crate::text::BOTH.into_iter().zip([&[][..], &english]) {
        let said = |path: &str| {
            let words = words.iter();
            words.fold(path.to_owned(), |path, (from, to)| path.replace(from, to))
        };
        let mut builder = Builder::default();
        let mut folders = HashMap::new();
        for (volume, root) in DISKS.into_iter().enumerate() {
            // The root of a disk is its own folder.
            let entry = Entry {
                parent: volume as u32,
                is_dir: true,
                data: about(0, 0),
                volume: volume as u8,
                record: ROOT,
            };
            folders.insert(root.to_owned(), builder.push(root.as_bytes(), entry));
        }
        for (at, (path, size, day)) in disk.into_iter().enumerate() {
            let path = said(path);
            let (folder, name) = path.rsplit_once('\\').unwrap();
            // A recent copy of an old file: Windows keeps the modification date and changes the creation one.
            let born = if name.ends_with(".pdf") { june } else { day };
            let data = Data {
                created: born as u32 * 86_400 + 1,
                ..about(size, day as u32 * 86_400 + 1)
            };
            let entry = Entry {
                parent: folders[folder],
                is_dir: size == 0,
                data,
                volume: path.starts_with("D:") as u8,
                record: 100 + at as u32,
            };
            let item = builder.push(name.as_bytes(), entry);
            folders.insert(path, item);
        }
        for root in DISKS {
            builder.volume(VolumeInfo {
                root: folders[root],
                ..Default::default()
            });
        }
        let index = temp_index();
        builder.finish(&index).unwrap();
        let catalog = Catalog::open(&index).unwrap();
        let examples = t.lessons.iter().flat_map(|lesson| lesson.examples);
        assert_eq!(examples.clone().count(), expected.len());
        for ((example, meaning), expected) in examples.zip(expected) {
            let hits = catalog.search(&Query::read(
                &divide(example, Manners::NONE, &calendar).rest,
                &calendar,
            ));
            let mut found: Vec<String> = hits
                .page(0..hits.len())
                .into_iter()
                .map(|item| row(&catalog, item).0)
                .collect();
            let paths: Vec<&str> = disk.iter().map(|line| line.0).chain(DISKS).collect();
            let mut expected: Vec<String> = expected.iter().map(|at| said(paths[*at])).collect();
            found.sort();
            expected.sort();
            assert_eq!(found, expected, "{example}: {meaning}");
        }
        drop(catalog);
        std::fs::remove_file(index).unwrap();
    }
}

/// Whoever left out `C:\projetos` still doesn't see the folder after renaming it to `Projetos`.
#[test]
fn excluded_folder_follows_a_change_of_case() {
    let mut disk = Disk::new("C:", 7);
    disk.nodes.retain(|record, _| *record == ROOT);
    disk.journal.clear();
    let add = |disk: &mut Disk, record: u32, parent: u32, name: &str, is_dir: bool| {
        let node = Node {
            sequence: 1,
            is_dir,
            size: 10,
            modified: START,
            created: START,
            accessed: START,
            attributes: 0,
            guard: OPEN,
            links: vec![(parent, name.to_owned())],
        };
        disk.nodes.insert(record, node);
        disk.log(record, parent, name, FILE_CREATE);
    };
    add(&mut disk, 30, ROOT, "projetos", true);
    add(&mut disk, 31, 30, "dentro.txt", false);
    add(&mut disk, 32, ROOT, "fora.txt", false);
    disk.journal.clear();
    let path = temp_index();
    let mut builder = Builder::default();
    disk.scan(&mut builder, 0);
    builder.finish(&path).unwrap();
    let mut catalog = Catalog::open(&path).unwrap();
    let left = |catalog: &Catalog, folder: &str| {
        let hits = catalog.search(&Query::parse("").without(&[way(folder)]));
        let items = hits.page(0..hits.len()).into_iter();
        items.map(|i| row(catalog, i).0).collect::<Vec<_>>()
    };
    assert_eq!(left(&catalog, r"C:\projetos"), ["C:", r"C:\fora.txt"]);
    disk.rename_to(30, 0, ROOT, "Projetos");
    let batch = disk.take_all();
    catalog.apply(0, &batch, |r| Ok(disk.state(r))).unwrap();
    assert_eq!(left(&catalog, r"C:\projetos"), ["C:", r"C:\fora.txt"]);
    assert_eq!(left(&catalog, r"C:\Projetos"), ["C:", r"C:\fora.txt"]);
    catalog = catalog.merge(&path).unwrap();
    assert_eq!(left(&catalog, r"C:\projetos"), ["C:", r"C:\fora.txt"]);
    drop(catalog);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn truncated_or_tampered_index_is_refused() {
    let path = temp_index();
    let mut builder = Builder::default();
    Disk::new("C:", 3).scan(&mut builder, 0);
    builder.finish(&path).unwrap();
    let good = std::fs::read(&path).unwrap();
    for len in [0, 7, 40, 600, good.len() - 8] {
        std::fs::write(&path, &good[..len]).unwrap();
        assert!(Catalog::open(&path).is_err(), "accepted {len} bytes");
    }
    let mut other = good.clone();
    other[7] += 1;
    std::fs::write(&path, &other).unwrap();
    assert!(Catalog::open(&path).is_err(), "accepted another version");
    std::fs::write(&path, &good).unwrap();
    assert!(Catalog::open(&path).is_ok());
    std::fs::remove_file(path).unwrap();
}

/// The only one who can change the disks of the index.
const ADMINISTRATOR: u64 = 77;
/// The folders with this name in the path are seen by nobody.
const UNSEEN: &str = "node_modules";

/// Simulated disks in place of the real ones, as the service sees them.
#[derive(Clone)]
struct Disks {
    disks: Arc<Mutex<Vec<Disk>>>,
    /// How many full scans have been requested.
    scans: Arc<AtomicU32>,
    /// The journal lost something.
    lost: Arc<AtomicBool>,
    broken: Arc<AtomicBool>,
    /// Disks that arrive and leave.
    turns: Arc<Mutex<Vec<Turn>>>,
    /// The changes that have arrived here.
    altered: Arc<Mutex<Vec<Alter>>>,
    /// What each open ear still has to hear. `None` for disks that cannot be heard.
    ears: Arc<Mutex<Option<Vec<Weak<Heard>>>>>,
    /// How many times someone wanted to know whether they can.
    asked: Arc<AtomicU32>,
}

/// What an ear still has to tell.
type Heard = Mutex<Vec<Change>>;
struct Ear(Arc<Heard>);

impl Hear for Ear {
    /// Nothing can take a thread out of here, so it comes back from time to time with nothing.
    fn hear(&mut self) -> io::Result<Sound> {
        std::thread::sleep(Duration::from_millis(1));
        let changes = std::mem::take(&mut *self.0.lock().unwrap());
        Ok(if changes.is_empty() {
            Sound::Silence
        } else {
            Sound::Changes(changes)
        })
    }
}

impl Disks {
    fn new(seed: u64) -> Self {
        Self {
            disks: Arc::new(Mutex::new(vec![
                Disk::new("C:", seed),
                Disk::new("D:", seed + 1000),
            ])),
            scans: Arc::default(),
            lost: Arc::default(),
            broken: Arc::default(),
            turns: Arc::default(),
            altered: Arc::default(),
            ears: Arc::default(),
            asked: Arc::default(),
        }
    }

    /// The ones someone has open now.
    fn heard(&self) -> Vec<Arc<Heard>> {
        let ears = self.ears.lock().unwrap();
        ears.iter().flatten().filter_map(Weak::upgrade).collect()
    }

    /// Puts what is in the journals in the ears, as Windows would.
    fn tell(&self) {
        // Only the first is heard.
        let all = self.disks.lock().unwrap()[0].journal.clone();
        for ear in self.heard() {
            ear.lock().unwrap().extend(all.iter().cloned());
        }
    }

    /// Fills the disks, so the lists go past one piece.
    fn fill(&self) {
        for disk in self.disks.lock().unwrap().iter_mut() {
            (0..400).for_each(|_| disk.create());
        }
    }

    fn change(&self, steps: usize) {
        for disk in self.disks.lock().unwrap().iter_mut() {
            (0..steps).for_each(|_| disk.step());
        }
        // The hours are the same for all the disks of the computer.
        let mut disks = self.disks.lock().unwrap();
        let latest = disks.iter().map(|disk| disk.clock).max().unwrap();
        disks.iter_mut().for_each(|disk| disk.clock = latest);
    }

    /// The files that gained or lost a hard link and are still in the journal to be read.
    fn linked(&self) -> HashSet<(usize, u32)> {
        let disks = self.disks.lock().unwrap();
        let all = disks.iter().enumerate();
        all.flat_map(|(volume, disk)| {
            let changes = disk.journal.iter();
            let links = changes.filter(|c| c.reason == HARD_LINK_CHANGE);
            links.map(move |c| (volume, c.record))
        })
        .collect()
    }

    /// The file behind each path: disk, record and sequence.
    fn owners(&self) -> HashMap<String, (usize, u32, u16)> {
        let disks = self.disks.lock().unwrap();
        let mut out = HashMap::new();
        for (volume, disk) in disks.iter().enumerate() {
            let shown = disk.nodes.iter().filter(|(_, n)| n.links[0].0 != HIDDEN);
            for (record, node) in shown {
                for (parent, name) in &node.links {
                    let path = if *record == ROOT {
                        disk.label.to_owned()
                    } else {
                        disk.path(*parent, name)
                    };
                    out.insert(path, (volume, *record, node.sequence));
                }
            }
        }
        out
    }

    fn guards(&self) -> HashMap<String, u32> {
        let disks = self.disks.lock().unwrap();
        disks.iter().flat_map(Disk::guards).collect()
    }

    fn rows(&self) -> Vec<Row> {
        let mut rows: Vec<Row> = self
            .disks
            .lock()
            .unwrap()
            .iter()
            .flat_map(Disk::rows)
            .collect();
        rows.sort();
        rows
    }
}

impl Source for Disks {
    fn scan(&mut self, index: &Path) -> io::Result<()> {
        self.scans.fetch_add(1, Atomic::Relaxed);
        if self.broken.load(Atomic::Relaxed) {
            return Err(io::Error::other("disco com defeito"));
        }
        let mut builder = Builder::default();
        for (volume, disk) in self.disks.lock().unwrap().iter_mut().enumerate() {
            disk.scan(&mut builder, volume as u8);
            disk.journal.clear();
        }
        self.lost.store(false, Atomic::Relaxed);
        builder.finish(index)
    }

    fn follow(&mut self, catalog: &mut Catalog, _: bool) -> io::Result<bool> {
        if self.broken.load(Atomic::Relaxed) {
            return Err(io::Error::other("disco com defeito"));
        }
        if self.lost.load(Atomic::Relaxed) {
            return Ok(false);
        }
        for (volume, disk) in self.disks.lock().unwrap().iter_mut().enumerate() {
            let batch = disk.take_all();
            catalog.apply(volume as u8, &batch, |r| Ok(disk.state(r)))?;
        }
        Ok(true)
    }

    fn turn(&mut self, _: &Catalog) -> Option<Turn> {
        self.turns.lock().unwrap().pop()
    }

    fn can_hear(&self) -> bool {
        self.asked.fetch_add(1, Atomic::Relaxed);
        self.ears.lock().unwrap().is_some()
    }

    fn ears(&self, heard: &[u32]) -> Vec<(u32, Box<dyn Hear>)> {
        if heard.contains(&0) {
            return Vec::new();
        }
        let ear = Arc::<Heard>::default();
        let mut ears = self.ears.lock().unwrap();
        ears.as_mut().unwrap().push(Arc::downgrade(&ear));
        vec![(0, Box::new(Ear(ear)))]
    }

    fn alter(&mut self, alter: Alter) -> io::Result<()> {
        if let Alter::LeaveOut(serial) = alter {
            if serial > 1 {
                return Err(io::Error::from_raw_os_error(21));
            }
            let gone = vec![serial as usize];
            self.turns.lock().unwrap().push(Turn { gone, new: None });
        }
        self.altered.lock().unwrap().push(alter);
        Ok(())
    }

    fn recent(&mut self, volume: &VolumeInfo, read: &mut dyn FnMut(&[Change])) -> io::Result<()> {
        let disks = self.disks.lock().unwrap();
        let past = &disks[volume.serial as usize].past;
        let lines: Vec<Change> = past.iter().map(|(line, _)| line.clone()).collect();
        lines.chunks(7).for_each(read);
        Ok(())
    }

    /// Each simulated disk has its own clock, and the one furthest behind counts.
    fn now(&self) -> u32 {
        let disks = self.disks.lock().unwrap();
        disks
            .iter()
            .map(|disk| (disk.clock - EPOCH) as u32)
            .min()
            .unwrap()
    }
}

/// A user's whole conversation with the service, without the channel: the requests already written and whatever answers come.
struct Talk {
    asked: io::Cursor<Vec<u8>>,
    heard: Vec<u8>,
    owner: Option<u64>,
}

impl Read for Talk {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.asked.read(buf)
    }
}

impl Write for Talk {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.heard.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Caller for Talk {
    fn owner(&self) -> Option<u64> {
        self.owner
    }

    fn is_admin(&self) -> bool {
        self.owner == Some(ADMINISTRATOR)
    }

    fn sight(&self) -> Option<Sight> {
        self.owner?;
        Some(Box::new(|folder| !folder.contains(UNSEEN)))
    }
}

fn talk(engine: &Engine<impl Source>, owner: Option<u64>, asks: Vec<Ask>) -> Vec<Reply> {
    let mut asked = Vec::new();
    for ask in asks {
        let request = Request {
            ask,
            list: 0,
            first: 0,
            count: MAX_NEWS,
        };
        write_message(&mut asked, &request.encode()).unwrap();
    }
    let mut talk = Talk {
        asked: io::Cursor::new(asked),
        heard: Vec::new(),
        owner,
    };
    engine.serve(&mut talk).unwrap();
    let mut heard = &talk.heard[..];
    let next = || read_message(&mut heard, MAX_REPLY).unwrap();
    let replies = std::iter::from_fn(next);
    replies.map(|raw| Reply::decode(&raw).unwrap()).collect()
}

/// A window of an account that can't open every folder, with the disks changing between one question and the next.
struct Visit<'a> {
    asked: io::Cursor<Vec<u8>>,
    heard: Vec<u8>,
    disks: &'a Disks,
    /// The permissions that don't let it in.
    closed: &'a [u32],
    /// How many times the folder asked about has just changed.
    misses: Arc<AtomicU32>,
    /// What to ask after each answer, about which list, until there is nothing more.
    next: &'a mut dyn FnMut(Option<Reply>) -> Option<(Ask, u64)>,
}

impl Read for Visit<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.asked.position() as usize == self.asked.get_ref().len() {
            let mut heard = &std::mem::take(&mut self.heard)[..];
            let raw = read_message(&mut heard, MAX_REPLY)?;
            let Some((ask, list)) = (self.next)(raw.map(|raw| Reply::decode(&raw).unwrap())) else {
                return Ok(0);
            };
            let request = Request {
                ask,
                list,
                first: 0,
                count: MAX_ROWS,
            };
            let mut asked = Vec::new();
            write_message(&mut asked, &request.encode())?;
            self.asked = io::Cursor::new(asked);
        }
        self.asked.read(buf)
    }
}

impl Write for Visit<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.heard.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Caller for Visit<'_> {
    fn owner(&self) -> Option<u64> {
        Some(1)
    }

    fn is_admin(&self) -> bool {
        false
    }

    fn sight(&self) -> Option<Sight> {
        None
    }

    /// As on Windows: the answer is about the permissions, and only counts if the folder still has them.
    fn gate(&self) -> Option<Gate> {
        Some(gate_of(self.disks, self.closed, self.misses.clone()))
    }
}

fn gate_of(disks: &Disks, closed: &[u32], misses: Arc<AtomicU32>) -> Gate {
    let (disks, closed) = (disks.clone(), closed.to_vec());
    Box::new(move |places| {
        let guards = disks.guards();
        let answer = |place: &Place| {
            let has_changed = |left: u32| left.checked_sub(1);
            if misses
                .try_update(Atomic::Relaxed, Atomic::Relaxed, has_changed)
                .is_ok()
            {
                return None;
            }
            let guard = guards.get(&back(place.path.clone()))?;
            (*guard == place.guard).then(|| !closed.contains(guard))
        };
        places.iter().map(answer).collect()
    })
}

/// The other connection of the same window, which only listens.
/// A window that comes through the real channel. The disks here are those of a made-up Windows, and no account of this computer would manage to open their folders.
struct Local(crate::pipe::Stream);

impl Read for Local {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }
}

impl Write for Local {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

impl Caller for Local {
    fn owner(&self) -> Option<u64> {
        self.0.owner()
    }

    fn is_admin(&self) -> bool {
        self.0.is_admin()
    }

    fn sight(&self) -> Option<Sight> {
        self.0.sight()
    }
}

struct Listening {
    asked: io::Cursor<Vec<u8>>,
    heard: Arc<Mutex<Vec<u8>>>,
    disks: Disks,
    closed: Vec<u32>,
}

impl Read for Listening {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.asked.read(buf)
    }
}

impl Write for Listening {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.heard.lock().unwrap().write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Caller for Listening {
    fn owner(&self) -> Option<u64> {
        Some(1)
    }

    fn is_admin(&self) -> bool {
        false
    }

    fn sight(&self) -> Option<Sight> {
        None
    }

    fn gate(&self) -> Option<Gate> {
        Some(gate_of(&self.disks, &self.closed, Arc::default()))
    }
}

/// Searching for a name and waiting for the warning would tell when someone else touches a file called that.
#[test]
fn warning_says_nothing_of_what_is_closed() {
    let (disks, path) = (Disks::new(6), temp_index());
    *disks.ears.lock().unwrap() = Some(Vec::new());
    let closed = [OPEN + 1];
    let put = |record: u32, parent: u32, name: &str, guard: Option<u32>| {
        let disk = &mut disks.disks.lock().unwrap()[0];
        let mut node = disk.nodes[&ROOT].clone();
        (node.is_dir, node.guard) = (guard.is_some(), guard.unwrap_or(0));
        node.links = vec![(parent, name.to_owned())];
        disk.nodes.insert(record, node);
        disk.log(record, parent, name, FILE_CREATE);
    };
    put(9000, ROOT, "ana", Some(closed[0]));
    put(9001, 9000, "aberta por dentro", Some(OPEN));
    put(9002, ROOT, "todos", Some(OPEN));
    // Whoever is waiting for a warning would hold the test when something here fails.
    let engine: &'static Engine<Disks> =
        Box::leak(Box::new(Engine::new(path.clone(), disks.clone(), |_| {})));
    let heard = Arc::<Mutex<Vec<u8>>>::default();
    let times = || {
        let heard = heard.lock().unwrap();
        let mut rest = &heard[..];
        let next = || read_message(&mut rest, MAX_REPLY).ok().flatten();
        std::iter::from_fn(next).count()
    };
    let until = |what: &str, is_it: &dyn Fn() -> bool| {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !is_it() {
            assert!(Instant::now() < deadline, "never happened: {what}");
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    engine.tick();
    let service = std::thread::spawn(|| engine.run());
    let mut is_over = false;
    visit(engine, &disks, &closed, &mut |reply| {
        if is_over {
            return None;
        }
        let Some(reply) = reply else {
            return Some((search_for("praia"), 0));
        };
        let Reply::Results(found) = reply else {
            panic!("{reply:?}");
        };
        assert_eq!(found.total, 0);
        let mut asked = Vec::new();
        let listen = Request {
            ask: Ask::Listen,
            list: found.list,
            first: 0,
            count: 0,
        };
        write_message(&mut asked, &listen.encode()).unwrap();
        let mut listening = Listening {
            asked: io::Cursor::new(asked),
            heard: heard.clone(),
            disks: disks.clone(),
            closed: closed.to_vec(),
        };
        std::thread::spawn(move || engine.serve(&mut listening));
        until("the disk is heard", &|| {
            times() == 1 && disks.heard().len() == 1
        });
        // More than the warnings that fit in a row.
        for at in 0..12 {
            put(9100 + at, 9000 + at % 2, "praia.txt", None);
            disks.tell();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(times(), 1);
        put(9200, 9002, "praia.txt", None);
        disks.tell();
        until("the warning", &|| times() == 2);
        is_over = true;
        Some((refresh(), found.list))
    });
    engine.stop();
    service.join().unwrap();
    engine.close();
    std::fs::remove_file(path).ok();
}

fn visit(
    engine: &Engine<Disks>,
    disks: &Disks,
    closed: &[u32],
    next: &mut dyn FnMut(Option<Reply>) -> Option<(Ask, u64)>,
) {
    let mut visit = Visit {
        asked: io::Cursor::default(),
        heard: Vec::new(),
        disks,
        closed,
        misses: Arc::default(),
        next,
    };
    engine.serve(&mut visit).unwrap();
}

fn search_for(text: &str) -> Ask {
    Ask::Search(Search {
        text: ask(text),
        ..Search::default()
    })
}

/// Whoever can't open a folder only finds its name, with the folders coming, going and changing permissions all the time.
#[test]
fn account_finds_only_what_its_folders_let() {
    let (mut hidden, mut shown) = (0, 0);
    for seed in 1..=12 {
        let (disks, path) = (Disks::new(seed), temp_index());
        let engine = Engine::new(path.clone(), disks.clone(), |_| {});
        engine.tick();
        let mut dice = Disk::new("X:", seed);
        let all = (1..GUARDS as u32).map(|at| OPEN + at);
        let closed: Vec<u32> = all.filter(|_| dice.random(2) == 0).collect();
        let (mut steps, mut asked) = (0, "");
        visit(&engine, &disks, &closed, &mut |reply| {
            let context = format!("seed {seed}, step {steps}, \"{asked}\"");
            if let Some(reply) = reply {
                let Reply::Results(found) = reply else {
                    panic!("{context}: {reply:?}");
                };
                let is_named = |row: &Row| {
                    let name = folded(split(&row.0).1.as_bytes());
                    String::from_utf8(name).unwrap().contains(asked)
                };
                let mut wanted = disks.rows();
                wanted.retain(is_named);
                let count = wanted.len();
                let guards = disks.guards();
                let is_open = |folder: &str| !closed.contains(&guards[folder]);
                wanted.retain(|row| {
                    let mut above = row.0.match_indices('\\').map(|(at, _)| &row.0[..at]);
                    above.all(is_open)
                });
                (hidden, shown) = (hidden + count - wanted.len(), shown + wanted.len());
                assert!(wanted.len() < MAX_ROWS as usize, "{context}");
                assert_eq!(found.total as usize, wanted.len(), "{context}");
                let mut rows: Vec<Row> = found.rows.iter().map(plain).collect();
                rows.sort();
                assert_eq!(rows, wanted, "{context}");
            }
            steps += 1;
            match dice.random(4) {
                0 => {
                    let mut all = disks.disks.lock().unwrap();
                    all[dice.random(2)].guard();
                }
                _ => disks.change(dice.random(5)),
            }
            if dice.random(12) == 0 {
                engine.merge_after(0);
                engine.tick();
            }
            asked = ["", "a", "foto"][dice.random(3)];
            (steps < 80).then(|| (search_for(asked), 0))
        });
        engine.close();
        std::fs::remove_file(path).unwrap();
    }
    assert!(
        hidden > 1000 && shown > 1000,
        "{hidden} hidden, {shown} shown"
    );
}

/// The list on screen follows the permissions even when nothing else changes, and one folder that vanished doesn't close the others like it.
#[test]
fn list_on_screen_follows_the_permissions() {
    let (disks, path) = (Disks::new(3), temp_index());
    let secret = OPEN + 1;
    let put = |disk: &mut Disk, record: u32, parent: u32, name: &str, guard: Option<u32>| {
        let mut node = disk.nodes[&ROOT].clone();
        (node.is_dir, node.guard) = (guard.is_some(), guard.unwrap_or(0));
        node.links = vec![(parent, name.to_owned())];
        disk.nodes.insert(record, node);
        disk.log(record, parent, name, FILE_CREATE);
    };
    let on_disk = |change: &dyn Fn(&mut Disk)| change(&mut disks.disks.lock().unwrap()[0]);
    on_disk(&|disk| {
        put(disk, 9000, ROOT, "ana", Some(OPEN));
        put(disk, 9001, 9000, "viagem", Some(OPEN));
        put(disk, 9002, 9001, "praia-1.txt", None);
    });
    let engine = Engine::new(path.clone(), disks.clone(), |_| {});
    engine.tick();
    let (inside, outside) = (
        &["C:\\ana\\viagem\\praia-1.txt"][..],
        &["C:\\viagem\\praia-1.txt"][..],
    );
    type Step<'a> = (&'a str, &'a dyn Fn(&mut Disk), &'a [&'a str]);
    let steps: [Step; 10] = [
        ("open", &|_| (), inside),
        ("closed", &|disk| disk.guard_with(9000, secret), &[]),
        ("open again", &|disk| disk.guard_with(9000, OPEN), inside),
        (
            "only the inner one",
            &|disk| disk.guard_with(9001, secret),
            &[],
        ),
        ("both", &|disk| disk.guard_with(9000, secret), &[]),
        // It leaves the closed one and is closed itself.
        (
            "moved",
            &|disk| disk.rename_to(9001, 0, ROOT, "viagem"),
            &[],
        ),
        (
            "moved and open",
            &|disk| disk.guard_with(9001, OPEN),
            outside,
        ),
        (
            "back in",
            &|disk| disk.rename_to(9001, 0, 9000, "viagem"),
            &[],
        ),
        ("closed inside", &|disk| disk.guard_with(9001, secret), &[]),
        (
            "out once more",
            &|disk| disk.rename_to(9001, 0, ROOT, "viagem"),
            &[],
        ),
    ];
    let mut list = 0;
    let mut left = steps.iter();
    let mut now: Option<&Step> = None;
    let mut asked = Instant::now();
    visit(&engine, &disks, &[secret], &mut |reply| {
        // A search that took long on a busy computer rests before the next one, and that is not what is being tested.
        if matches!(reply, Some(Reply::Same)) && asked.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(5));
            return Some((refresh(), list));
        }
        if let (Some(reply), Some((context, _, wanted))) = (reply, now) {
            let Reply::Results(found) = reply else {
                panic!("{context}: {reply:?}");
            };
            list = found.list;
            let rows: Vec<String> = found.rows.iter().map(|r| plain(r).0).collect();
            assert_eq!(rows, *wanted, "{context}");
        }
        let is_first = now.is_none();
        now = left.next();
        on_disk(now?.1);
        asked = Instant::now();
        Some(match is_first {
            true => (search_for("praia"), 0),
            false => (refresh(), list),
        })
    });
    engine.close();
    std::fs::remove_file(path).unwrap();
}

/// Asked about a folder that has just vanished, Windows says nothing of the others with the same permissions.
#[test]
fn folder_that_vanished_does_not_answer_for_the_others() {
    let (disks, path) = (Disks::new(4), temp_index());
    let guard = OPEN + 40;
    {
        let disk = &mut disks.disks.lock().unwrap()[0];
        for at in 0..3 {
            let mut folder = disk.nodes[&ROOT].clone();
            (folder.guard, folder.links) = (guard, vec![(ROOT, format!("pasta {at}"))]);
            disk.nodes.insert(9000 + at, folder);
            let mut file = disk.nodes[&ROOT].clone();
            (file.is_dir, file.links) = (false, vec![(9000 + at, "praia.txt".into())]);
            disk.nodes.insert(9100 + at, file);
        }
    }
    let engine = Engine::new(path.clone(), disks.clone(), |_| {});
    engine.tick();
    // The root has the permissions of others and is asked about in the same trip.
    for (misses, wanted) in [(0, 3), (2 * GUARDS as u32, 3), (100, 0)] {
        let (mut total, mut is_asked) = (None, false);
        let mut next = |reply: Option<Reply>| {
            if let Some(Reply::Results(found)) = reply {
                total = Some(found.total);
            }
            (!std::mem::replace(&mut is_asked, true)).then(|| (search_for("praia"), 0))
        };
        let mut visit = Visit {
            asked: io::Cursor::default(),
            heard: Vec::new(),
            disks: &disks,
            closed: &[],
            misses: Arc::new(misses.into()),
            next: &mut next,
        };
        engine.serve(&mut visit).unwrap();
        assert_eq!(total, Some(wanted), "{misses}");
    }
    engine.close();
    std::fs::remove_file(path).unwrap();
}

/// What the list of what changed last should say, taken from who knows which folder each one was. Everything here takes hours, so nothing looks like a temporary file or a file just saved.
fn told(disk: &Disk) -> Vec<(u32, String)> {
    let place = |(parent, sequence): (u32, u16), name: &[u8]| {
        let folder = disk.nodes.get(&parent)?;
        let is_here = folder.sequence == sequence && folder.links[0].0 != HIDDEN;
        let path = is_here.then(|| match parent {
            ROOT => disk.label.to_owned(),
            _ => disk.path(folder.links[0].0, &folder.links[0].1),
        })?;
        (!path.contains(UNSEEN)).then(|| (path, String::from_utf8(name.to_vec()).unwrap()))
    };
    let mut out = Vec::new();
    let mut left = HashMap::new();
    for (line, folder) in &disk.past {
        let here = place((line.parent, *folder), &line.name);
        let who = (line.record, line.sequence);
        let what = match line.reason {
            FILE_CREATE => here.map(|(folder, name)| format!("Created {folder}|{name}")),
            FILE_DELETE => here.map(|(folder, name)| format!("Deleted {folder}|{name}")),
            RENAME_OLD_NAME => {
                left.insert(who, here);
                None
            }
            RENAME_NEW_NAME => match (left.remove(&who).flatten(), here) {
                (Some((old, was)), Some((new, name))) => {
                    let how = if old == new { "Renamed" } else { "Moved" };
                    Some(format!("{how} {new}|{name} de {old}|{was}"))
                }
                (Some((old, was)), None) => Some(format!("Deleted {old}|{was}")),
                (None, Some((new, name))) => Some(format!("Created {new}|{name}")),
                (None, None) => None,
            },
            _ => None,
        };
        out.extend(what.map(|what| (line.time, what)));
    }
    out
}

fn shown(news: &News) -> (u32, String) {
    let text = |bytes: &[u8]| back(bytes.to_vec());
    let mut line = format!(
        "{:?} {}|{}",
        news.event,
        text(&news.folder),
        text(&news.name)
    );
    if let Some((name, folder)) = &news.before {
        line += &format!(" de {}|{}", text(folder), text(name));
    }
    (news.time, line)
}

#[test]
fn list_of_changes_tells_what_happened_in_each_folder() {
    let count = std::env::var("SNOUT_SEEDS").map_or(40, |n| n.parse().unwrap());
    for seed in 0..count {
        let disks = Disks::new(9000 + seed);
        let path = temp_index();
        let engine = Engine::new(path.clone(), disks.clone(), |_| {});
        let ask = |owner, words: &str, without: &[&str]| {
            let ask = Ask::Latest {
                words: words.into(),
                without: ways(without),
            };
            talk(&engine, owner, vec![ask]).pop().unwrap()
        };
        assert_eq!(ask(Some(1), "", &[]), Reply::Busy);
        engine.tick();
        disks.change(40);
        // Without knowing who it is there is no knowing what they can see.
        assert_eq!(ask(None, "", &[]), Reply::Gone);
        let news = |words: &str, without: &[&str]| {
            let Reply::Latest(news) = ask(Some(1), words, without) else {
                panic!("expected the list");
            };
            assert!(news.is_sorted_by(|a, b| a.time >= b.time));
            let mut lines: Vec<(u32, String)> = news.iter().map(shown).collect();
            lines.sort();
            lines
        };
        let all: Vec<Vec<(u32, String)>> = disks.disks.lock().unwrap().iter().map(told).collect();
        let mut wanted = all.concat();
        wanted.sort();
        assert_eq!(news("", &[]), wanted, "seed {seed}");
        assert_eq!(news("", &[r"c:\"]).len(), all[1].len(), "seed {seed}");
        // A folder that can't be opened still shows by name, because the name is in sight in the folder above.
        for word in ["RELATÓRIO", "node_modules"] {
            let finder = folded(word.as_bytes());
            let has =
                |line: &str| memchr::memmem::find(&folded(line.as_bytes()), &finder).is_some();
            let mut few = wanted.clone();
            few.retain(|(_, line)| has(line));
            assert_eq!(news(word, &[]), few, "seed {seed}");
        }
        drop(engine);
        std::fs::remove_file(path).unwrap();
    }
}

/// The index belongs to everyone, so only an administrator takes a disk out of it.
#[test]
fn only_an_administrator_changes_the_disks() {
    let disks = Disks::new(31);
    let path = temp_index();
    let engine = Engine::new(path.clone(), disks.clone(), |_| {});
    engine.tick();
    let ask = |owner, alter| talk(&engine, owner, vec![Ask::Alter(alter)]).pop().unwrap();
    let count = |letter: &str| {
        let search = Ask::Search(Search {
            text: format!("{letter}:"),
            ..Default::default()
        });
        match talk(&engine, Some(1), vec![search]).pop().unwrap() {
            Reply::Results(found) => found.total,
            other => panic!("{other:?}"),
        }
    };
    let before = [count("c"), count("d")];
    assert!(before.iter().all(|count| *count > 0));
    for alter in [Alter::LeaveOut(1), Alter::TakeIn(1), Alter::Again] {
        assert_eq!(ask(Some(1), alter), Reply::Refused(DENIED));
        assert_eq!(ask(None, alter), Reply::Refused(DENIED));
    }
    assert_eq!(*disks.altered.lock().unwrap(), []);
    assert_eq!([count("c"), count("d")], before);

    let admin = Some(ADMINISTRATOR);
    assert_eq!(ask(admin, Alter::LeaveOut(9)), Reply::Refused(21));
    // Already in the answer the disk is no longer there.
    assert_eq!(ask(admin, Alter::LeaveOut(1)), Reply::Done);
    assert_eq!([count("c"), count("d")], [before[0], 0]);
    assert_eq!(*disks.altered.lock().unwrap(), [Alter::LeaveOut(1)]);
    drop(engine);
    std::fs::remove_file(path).unwrap();
}

/// A disk someone took out of the search and another that can leave the computer, with the same rules as the service: what isn't here leaves the index, and what is missing from it is read.
#[derive(Clone)]
struct Shelf {
    disks: Arc<Vec<Disk>>,
    here: Arc<Mutex<Vec<usize>>>,
    out: Arc<Mutex<Vec<usize>>>,
}

impl Shelf {
    fn used(&self) -> Vec<usize> {
        let out = self.out.lock().unwrap();
        let mut here = self.here.lock().unwrap().clone();
        here.retain(|at| !out.contains(at));
        here
    }

    fn info(at: usize) -> VolumeInfo {
        VolumeInfo {
            serial: at as u64,
            ..Default::default()
        }
    }

    fn fresh(&self, at: usize) -> Fresh {
        Fresh::of(&self.disks[at].listing(), temp_index(), Self::info(at)).unwrap()
    }

    fn rows(&self, at: usize) -> usize {
        self.disks[at].rows().len()
    }
}

impl Source for Shelf {
    fn scan(&mut self, index: &Path) -> io::Result<()> {
        let used = self.used();
        let Some(first) = used.first() else {
            return Builder::default().finish(index);
        };
        self.disks[*first]
            .listing()
            .build(index, Self::info(*first))
    }

    fn follow(&mut self, _: &mut Catalog, _: bool) -> io::Result<bool> {
        Ok(true)
    }

    fn turn(&mut self, catalog: &Catalog) -> Option<Turn> {
        let used = self.used();
        let has = |at: &usize| catalog.volumes().iter().any(|v| v.serial == *at as u64);
        let new = used.iter().find(|at| !has(at));
        let volumes = catalog.volumes().iter().enumerate();
        let gone = volumes.filter(|v| !used.contains(&(v.1.serial as usize)));
        let gone: Vec<usize> = gone.map(|v| v.0).collect();
        (new.is_some() || !gone.is_empty()).then(|| Turn {
            gone,
            new: new.map(|at| self.fresh(*at)),
        })
    }

    fn disks(&self, _: Option<&Catalog>) -> Vec<DiskInfo> {
        let out = self.out.lock().unwrap();
        let here = self.here.lock().unwrap();
        let about = |at: &usize| DiskInfo {
            letter: ['C', 'D'][*at],
            serial: *at as u32,
            has_journal: true,
            standing: match out.contains(at) {
                true => Standing::Out,
                false => Standing::Ready,
            },
        };
        here.iter().map(about).collect()
    }

    fn alter(&mut self, alter: Alter) -> io::Result<()> {
        let mut out = self.out.lock().unwrap();
        match alter {
            Alter::LeaveOut(serial) => out.push(serial as usize),
            Alter::TakeIn(serial) => out.retain(|at| *at != serial as usize),
            Alter::Again => {}
        }
        Ok(())
    }
}

/// With C: out of the search and the only other disk unplugged, nothing is left for the index. Even so C: must be able to come back, including after the service restarts.
#[test]
fn left_out_disk_returns_even_with_no_other_connected() {
    let shelf = Shelf {
        disks: Arc::new(vec![Disk::new("C:", 61), Disk::new("D:", 62)]),
        here: Arc::new(Mutex::new(vec![0, 1])),
        out: Arc::default(),
    };
    let path = temp_index();
    let start = || Engine::new(path.clone(), shelf.clone(), |_| {});
    let ask = |engine: &Engine<Shelf>, ask| talk(engine, Some(ADMINISTRATOR), vec![ask]).pop();
    let count = |engine: &Engine<Shelf>| {
        let all = Ask::Search(Search::default());
        match ask(engine, all).unwrap() {
            Reply::Results(found) => Some(found.total as usize),
            Reply::Busy => None,
            other => panic!("{other:?}"),
        }
    };
    let shown = |engine: &Engine<Shelf>| match ask(engine, Ask::Disks).unwrap() {
        Reply::Disks(all) => {
            let all = all.iter().map(|disk| (disk.serial, disk.standing));
            all.collect::<Vec<_>>()
        }
        other => panic!("{other:?}"),
    };
    let [c, d] = [shelf.rows(0), shelf.rows(1)];

    for has_index in [true, false] {
        for restarts in [false, true] {
            let context = format!("with an index: {has_index}, restarting: {restarts}");
            *shelf.here.lock().unwrap() = vec![0, 1];
            let mut engine = start();
            (0..3).for_each(|_| engine.tick());
            assert_eq!(count(&engine), Some(c + d), "{context}");
            assert_eq!(
                ask(&engine, Ask::Alter(Alter::LeaveOut(0))),
                Some(Reply::Done)
            );
            assert_eq!(count(&engine), Some(d), "{context}");

            *shelf.here.lock().unwrap() = vec![0];
            engine.tick();
            assert_eq!(count(&engine), Some(0), "{context}");
            if restarts {
                drop(engine);
                if !has_index {
                    std::fs::remove_file(&path).unwrap();
                }
                engine = start();
                engine.tick();
            }
            assert_eq!(shown(&engine), [(0, Standing::Out)], "{context}");
            assert_eq!(
                ask(&engine, Ask::Alter(Alter::TakeIn(0))),
                Some(Reply::Done)
            );
            engine.tick();
            assert_eq!(count(&engine), Some(c), "{context}");
        }
    }
    std::fs::remove_file(path).unwrap();
}

/// Network folders belong to whoever put them in the search: it was with their permission that the folders were read.
#[test]
#[cfg_attr(any(unix, snout_unix), ignore = "on Linux it is inside another folder")]
fn network_folder_only_shows_to_whoever_added_it() {
    let disks = Disks::new(86);
    let path = temp_index();
    let start = || Engine::new(path.clone(), disks.clone(), |_| {});
    let engine = start();
    let (ana, bia) = (Some(1), Some(2));
    let folder = r"\\nas\Fotos";
    let shared = |folders: &[&str]| Ask::Shared {
        folders: folders.iter().map(|f| f.to_string()).collect(),
        is_hurried: false,
    };
    let list = |names: &[&str]| {
        let mut out = Listing::default();
        let mut push = |parent, is_dir, name: &str| {
            out.push(listing::Item {
                parent,
                is_dir,
                data: about(if is_dir { 0 } else { 77 }, 9),
                name: name.as_bytes(),
            })
        };
        push(0, true, r"\\nas");
        push(0, true, "Fotos");
        for name in names {
            push(1, false, name);
        }
        out
    };
    let give = |list: &Listing| {
        let count = list.bytes().len().div_ceil(20);
        let pieces = list.bytes().chunks(20).enumerate();
        let piece = |(at, bytes): (usize, &[u8])| Ask::Share {
            folder: folder.into(),
            bytes: bytes.to_vec(),
            is_first: at == 0,
            is_last: at + 1 == count,
            cost: 5,
        };
        pieces.map(piece).collect::<Vec<_>>()
    };
    let find = |engine: &Engine<Disks>, owner, text: &str, without: &[&str]| {
        let ask = Ask::Search(Search {
            text: text.into(),
            without: without.iter().map(|f| f.to_string()).collect(),
            ..Default::default()
        });
        let Some(Reply::Results(found)) = talk(engine, owner, vec![ask]).pop() else {
            panic!("expected results");
        };
        let rows = found.rows.iter();
        let rows = rows.map(|r| String::from_utf8(r.path()).unwrap());
        rows.filter(|path| path.starts_with(r"\\"))
            .collect::<Vec<_>>()
    };

    // With no index yet there is nowhere to put anything.
    assert_eq!(talk(&engine, ana, vec![shared(&[folder])]), [Reply::Busy]);
    engine.tick();
    let due = |is_due| vec![Reply::Due(vec![is_due])];
    assert_eq!(talk(&engine, ana, vec![shared(&[folder])]), due(true));
    let pictures = list(&["praia.jpg", "serra.jpg", "foto.jpg"]);
    let replies = talk(&engine, ana, give(&pictures));
    assert!(replies.iter().all(|r| *r == Reply::Done), "{replies:?}");
    // It has just been read. The letter case of a path doesn't make it another folder.
    let again = shared(&[r"\\NAS\fotos"]);
    assert_eq!(talk(&engine, ana, vec![again]), due(false));

    let all = [
        r"\\nas\Fotos\foto.jpg",
        r"\\nas\Fotos",
        r"\\nas\",
        r"\\nas\Fotos\praia.jpg",
        r"\\nas\Fotos\serra.jpg",
    ];
    let mut found = find(&engine, ana, "", &[]);
    found.sort();
    let mut wanted = all.map(String::from).to_vec();
    wanted.sort();
    assert_eq!(found, wanted);
    for text in [
        r"\\nas\fotos\praia",
        r"nas\fotos\praia",
        r"\\nas\fotos\pr*.jpg",
        r"\\nas\*\praia.jpg",
    ] {
        assert_eq!(find(&engine, ana, text, &[]), [all[3]], "{text}");
    }
    assert_eq!(find(&engine, ana, "", &[r"\\NAS\Fotos\"]), [all[2]]);
    assert_eq!(find(&engine, ana, "", &[r"\\nas"]), [""; 0]);

    // Not even the owner, when asking only for what is on this computer.
    for text in ["", r"\\nas\", "praia", "repetidos:nome foto.jpg"] {
        let ask = |is_local| {
            Ask::Search(Search {
                text: text.into(),
                is_local,
                ..Default::default()
            })
        };
        let (local, take) = (ask(true), Ask::Take(Chosen::from(0..200)));
        let Some(Reply::Results(found)) = talk(&engine, ana, vec![ask(false), local]).pop() else {
            panic!("expected results");
        };
        assert!(found.rows.iter().all(|row| !row.path().starts_with(br"\\")));
        assert!(found.rows.len() < 200 && found.total as usize == found.rows.len());
        // Not even by asking for the previous list, which is no longer theirs.
        let replies = talk(&engine, ana, vec![ask(false), ask(true), take]);
        assert_eq!(replies[2], Reply::Gone);
    }

    // Neither who asks with another account nor who can't be identified.
    for other in [bia, None] {
        for text in ["", r"\\nas\", "praia", "repetidos:nome foto.jpg"] {
            assert_eq!(find(&engine, other, text, &[]), [""; 0], "{text}");
        }
    }
    let refused = talk(&engine, None, vec![shared(&[]), give(&pictures).remove(0)]);
    assert_eq!(refused, [Reply::Gone, Reply::Gone]);
    assert_eq!(
        talk(&engine, bia, vec![shared(&[])]),
        [Reply::Due(Vec::new())]
    );
    assert_eq!(find(&engine, ana, "praia", &[]).len(), 1);

    // A list that is broken or has no beginning doesn't remove the one that was there.
    let broken = vec![Ask::Share {
        folder: folder.into(),
        bytes: vec![1, 2, 3],
        is_first: true,
        is_last: true,
        cost: 0,
    }];
    assert_eq!(talk(&engine, ana, broken), [Reply::Gone]);
    let lost = give(&pictures).split_off(1);
    assert!(talk(&engine, ana, lost).contains(&Reply::Gone));
    assert_eq!(find(&engine, ana, "praia", &[]).len(), 1);

    // The following read only fixes up what changed, and restarting the service loses nothing.
    talk(&engine, ana, give(&list(&["praia.jpg", "nova.jpg"])));
    assert_eq!(find(&engine, ana, r"\\nas\ .jpg", &[]).len(), 2);
    engine.stop();
    engine.run();
    drop(engine);
    let engine = start();
    assert_eq!(find(&engine, ana, "nova", &[]).len(), 1);
    assert_eq!(find(&engine, bia, "nova", &[]), [""; 0]);
    assert_eq!(talk(&engine, ana, vec![shared(&[folder])]), due(true));
    talk(&engine, ana, vec![shared(&[])]);
    assert_eq!(find(&engine, ana, "", &[]), [""; 0]);
    let total = talk(&engine, ana, vec![Ask::Search(Search::default())]);
    let Reply::Results(Results { total, .. }) = total[0] else {
        panic!("expected results");
    };
    assert_eq!(total as usize, disks.rows().len());
    drop(engine);
    std::fs::remove_file(path).unwrap();
}

/// A network folder with a copy of each file of the computer changes what `repetidos:` and its relatives answer to whoever added it. To the others, and to whoever asks only about this computer, the answer is the one from before it.
#[test]
#[cfg_attr(any(unix, snout_unix), ignore = "on Linux it is inside another folder")]
fn others_network_does_not_show_through_what_is_around() {
    let disks = Disks::new(87);
    let path = temp_index();
    let engine = Engine::new(path.clone(), disks.clone(), |_| {});
    engine.tick();
    let (ana, bia) = (Some(1), Some(2));
    let asks = |owner, is_local| {
        LOOKING_AROUND.map(|(text, _)| {
            let ask = Ask::Search(Search {
                text: text.into(),
                is_local,
                ..Default::default()
            });
            let Some(Reply::Results(found)) = talk(&engine, owner, vec![ask]).pop() else {
                panic!("{text}: expected results");
            };
            assert_eq!(found.total as usize, found.rows.len(), "{text}");
            (text, found.space, found.rows)
        })
    };
    let before = asks(ana, false);

    let mut copies = Listing::default();
    let mut push = |parent, is_dir, size, name: &str| {
        copies.push(listing::Item {
            parent,
            is_dir,
            data: about(size, 9),
            name: name.as_bytes(),
        })
    };
    push(0, true, 0, r"\\nas");
    push(0, true, 0, "cofre");
    for (path, is_dir, size, ..) in disks.rows() {
        if !is_dir {
            push(1, false, size, path.rsplit('\\').next().unwrap());
        }
    }
    let count = copies.bytes().len().div_ceil(PIECE);
    let pieces = copies.bytes().chunks(PIECE).enumerate();
    let give = pieces.map(|(at, bytes)| Ask::Share {
        folder: r"\\nas\cofre".into(),
        bytes: bytes.to_vec(),
        is_first: at == 0,
        is_last: at + 1 == count,
        cost: 5,
    });
    let shared = Ask::Shared {
        folders: vec![r"\\nas\cofre".into()],
        is_hurried: false,
    };
    talk(&engine, ana, vec![shared]);
    let replies = talk(&engine, ana, give.collect());
    assert!(replies.iter().all(|r| *r == Reply::Done), "{replies:?}");

    for (owner, is_local) in [(ana, true), (bia, false), (bia, true), (None, false)] {
        assert_eq!(asks(owner, is_local), before, "{owner:?} {is_local}");
    }
    // Without this the test would prove nothing: for the folder's owner, the copies change even what is found on the disks.
    let mut told = 0;
    for ((text, _, rows), (_, _, old)) in asks(ana, false).iter().zip(&before) {
        let here = rows.iter().filter(|row| !row.path().starts_with(br"\\"));
        told += here.ne(old) as usize;
        assert!(rows.len() < MAX_ROWS as usize, "{text}");
    }
    assert!(told > 5, "only {told}");
    drop(engine);
    std::fs::remove_file(path).unwrap();
}

/// What belongs to another user doesn't change anyone's answer, not even through a term that looks around the hits: the search finds the same as it would if that didn't exist. And a folder left out doesn't count either.
#[test]
fn hidden_does_not_show_even_through_what_is_around() {
    let mut disks = [Disk::new("C:", 71), Disk::new("D:", 72)];
    for disk in &mut disks {
        (0..150).for_each(|_| disk.create());
        // A file with a name and size unique on its disk, in a folder where there is nothing else.
        let mut add = |record: u32, is_dir, parent, name: &str| {
            let mut node = disk.nodes[&ROOT].clone();
            node.links = vec![(parent, name.to_owned())];
            (node.is_dir, node.size) = (is_dir, if is_dir { 0 } else { 98_765 });
            disk.nodes.insert(record, node);
        };
        add(9000, true, ROOT, "cofre");
        add(9001, true, 9000, "fundo");
        add(9002, false, 9001, "segredo.jpg");
    }
    let mut open = |count: usize| {
        let (path, mut builder) = (temp_index(), Builder::default());
        for (volume, disk) in disks[..count].iter_mut().enumerate() {
            disk.scan(&mut builder, volume as u8);
        }
        builder.finish(&path).unwrap();
        (Catalog::open(&path).unwrap(), path)
    };
    let ((alone, first), (both, second)) = (open(1), open(2));
    let root = both.volumes()[1].root as usize;
    for (text, tells) in LOOKING_AROUND
        .into_iter()
        .filter(|(text, _)| !needs_disk(text))
    {
        let rows = |catalog: &Catalog, query: crate::search::Query| -> Vec<Row> {
            assert_eq!(query.unclear(), None, "{text}");
            let hits = catalog.search(&query);
            let items = hits.page(0..hits.len()).into_iter();
            items.map(|item| row(catalog, item)).collect()
        };
        let query = || Query::read(text, &thursday());
        let wanted = rows(&alone, query());
        assert_eq!(rows(&both, query().hiding(vec![root])), wanted, "{text}");
        assert_eq!(
            rows(&both, query().without(&["D:".into()])),
            wanted,
            "{text}"
        );
        let mut all = rows(&both, query());
        all.retain(|row| row.0.starts_with("C:"));
        // What doesn't change even with everything in sight would prove nothing.
        assert_eq!(all != wanted, tells, "{text}");
    }
    drop((alone, both));
    std::fs::remove_file(first).unwrap();
    std::fs::remove_file(second).unwrap();
}

/// Whether the search asks for a folder by its whole path, which on Linux always starts at the root with no name. The disks here have one, and what checks that over there is [`linux_root_is_a_folder_like_any_other`].
fn needs_disk(text: &str) -> bool {
    let words = ["cópia-em:", "dupe-from:"];
    slash::IS_UNIX && words.iter().any(|word| text.contains(word))
}

/// Each search, and whether what is on one disk changes what it finds on the other.
const LOOKING_AROUND: [(&str, bool); 22] = [
    ("", false),
    ("repetidos:", true),
    ("!dupe:", true),
    ("child:dupe:", true),
    ("child:<repetidos:tamanho ext:jpg>", true),
    ("!child:dupe:", true),
    ("child:child:sizedupe:", true),
    ("childcount:>2", false),
    ("vazia:|a", false),
    ("<dupe:|b> !\"x y\"", true),
    ("únicos:", true),
    ("distintos:", false),
    ("cópias:2 dupe:name", true),
    ("sizedupe: cópia-em:d:\\cofre", true),
    ("irmao:<sizedupe:|b>", true),
    ("pai:<child:repetidos:>", true),
    ("ancestor:<child-name:fundo child:child:dupe:>", true),
    ("descendente:repetidos:", true),
    ("quantosabaixo:>3", false),
    ("quantosirmaos:0", false),
    ("ancestor-name:cofre", false),
    ("abaixo:c:\\cofre", false),
];

/// A window connected to the service through a real channel.
struct Window {
    stream: crate::pipe::Stream,
    /// The channel it is on, for whoever wants another connection.
    name: String,
    /// The list of the last answer.
    list: u64,
}

fn refresh() -> Ask {
    Ask::Refresh(Selection::default())
}

/// The path and the rest, in the format of the disk's direct listing.
fn plain(r: &crate::protocol::Row) -> Row {
    let path = back(r.path());
    // These disks have a name, and the Linux root doesn't.
    let path = path
        .trim_start_matches('\\')
        .trim_end_matches('\\')
        .to_owned();
    let data = Data {
        size: r.size,
        modified: r.modified,
        created: r.created,
        accessed: r.accessed,
        seen: r.seen,
        attributes: r.attributes,
        guard: 0,
    };
    let rest = rest(&path, &data);
    (path, r.is_dir, r.size, r.modified, rest)
}

impl Window {
    fn ask(&mut self, ask: Ask, first: u32, count: u32) -> Reply {
        let reply = self.ask_in(self.list, ask, first, count);
        if let Reply::Results(results) = &reply {
            self.list = results.list;
        }
        reply
    }

    fn ask_in(&mut self, list: u64, ask: Ask, first: u32, count: u32) -> Reply {
        let request = Request {
            ask,
            list,
            first,
            count,
        };
        write_message(&mut self.stream, &request.encode()).unwrap();
        let raw = read_message(&mut self.stream, MAX_REPLY).unwrap().unwrap();
        Reply::decode(&raw).unwrap()
    }

    /// Asks until the list `old` gives way to another, because it rests a little before being redone.
    fn renewed(&mut self, old: u64, selection: &Selection, context: &str) -> Results {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            match self.ask_in(old, Ask::Refresh(selection.clone()), 0, 7) {
                Reply::Results(results) if results.list != old => return results,
                _ => assert!(Instant::now() < deadline, "{context}: nothing arrived"),
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// The selected items, in pieces of three.
    fn take(&mut self, list: u64, chosen: &Chosen) -> Vec<Row> {
        let mut out = Vec::new();
        for first in (0..chosen.len()).step_by(3) {
            match self.ask_in(list, Ask::Take(chosen.clone()), first, 3) {
                Reply::Taken(rows) => out.extend(rows.iter().map(plain)),
                other => panic!("expected the selected ones and got {other:?}"),
            }
        }
        out
    }

    fn search(&mut self, text: &str, order: Order, descending: bool) -> Vec<Row> {
        let search = Search {
            text: text.into(),
            order,
            descending,
            ..Default::default()
        };
        self.all(Ask::Search(search))
    }

    /// Puts the whole list together in small pieces, like someone scrolling the screen.
    fn all(&mut self, ask: Ask) -> Vec<Row> {
        let mut out = Vec::new();
        let mut reply = self.ask(ask, 0, 7);
        loop {
            let Reply::Results(Results {
                total, first, rows, ..
            }) = reply
            else {
                panic!("expected results and got {reply:?}");
            };
            assert_eq!(first as usize, out.len());
            out.extend(rows.iter().map(plain));
            if out.len() == total as usize {
                return out;
            }
            assert!(!rows.is_empty());
            reply = self.ask(Ask::Rows, out.len() as u32, 7);
        }
    }
}

/// The name of a channel only for this test.
fn channel(index: &Path) -> String {
    let name = index.file_name().unwrap().to_str().unwrap();
    if cfg!(windows) {
        format!(r"\\.\pipe\{name}")
    } else {
        index.with_extension("sock").to_str().unwrap().to_owned()
    }
}

fn with_service(seed: u64, test: impl FnOnce(&Engine<Disks>, &Disks, &dyn Fn() -> Window)) {
    let disks = Disks::new(seed);
    let path = temp_index();
    let name = channel(&path);
    let engine: &'static Engine<Disks> =
        Box::leak(Box::new(Engine::new(path.clone(), disks.clone(), |_| {})));
    let mut listener = crate::pipe::Listener::new(&name).unwrap();
    std::thread::spawn(move || {
        while let Ok(stream) = listener.accept() {
            std::thread::spawn(move || engine.serve(&mut Local(stream)));
        }
    });
    test(engine, &disks, &|| Window {
        stream: crate::pipe::connect(&name).unwrap(),
        name: name.clone(),
        list: 0,
    });
    engine.stop();
    engine.run();
    std::fs::remove_file(path).ok();
}

/// The service makes use of the previous letter, and by the answer nobody can tell, not even with the disk changing between one letter and the next.
#[test]
fn typing_letter_by_letter_finds_the_same_as_at_once() {
    with_service(91, |engine, disks, open| {
        let mut window = open();
        window.ask(refresh(), 0, 7);
        engine.tick();
        let pictures = Some(Kind::Picture);
        let folder = vec![way("c:\\")];
        for round in 0..24 {
            for (text, kind, without) in [
                ("o", None, &[][..]),
                ("ot", None, &[]),
                ("oto", None, &[]),
                ("foto", None, &[]),
                ("foto", pictures, &[]),
                ("foto .", pictures, &[]),
                ("foto .", None, &[]),
                ("foto .", None, &folder),
                ("foto .", None, &[]),
                ("foto . a", None, &[]),
            ] {
                if round % 3 == 2 {
                    disks.change(4);
                }
                let ask = || {
                    Ask::Search(Search {
                        text: text.into(),
                        kind,
                        without: without.to_vec(),
                        ..Default::default()
                    })
                };
                let typed = window.all(ask());
                assert_eq!(typed, open().all(ask()), "round {round}, {text}");
            }
        }
    });
}

/// A file that was away during one letter comes back to its place in the index, where the search for that letter did not see it.
#[test]
fn file_that_returns_between_two_letters_is_found() {
    with_service(92, |engine, disks, open| {
        let mut window = open();
        window.ask(refresh(), 0, 7);
        engine.tick();
        let is_photo = |node: &&Node| {
            !node.is_dir
                && node.links.len() == 1
                && folded(node.links[0].1.as_bytes()).starts_with(b"foto")
        };
        let record = {
            let disks = disks.disks.lock().unwrap();
            let mut nodes = disks[0].nodes.iter();
            *nodes
                .find(|(_, node)| is_photo(node))
                .expect("some photo")
                .0
        };
        let rename = |name: &str| {
            let disk = &mut disks.disks.lock().unwrap()[0];
            let (parent, old) = disk.nodes[&record].links[0].clone();
            disk.log(record, parent, &old, RENAME_OLD_NAME);
            disk.nodes.get_mut(&record).unwrap().links[0] = (parent, name.to_owned());
            disk.log(record, parent, name, RENAME_NEW_NAME);
            old
        };
        let name = rename("zzz");
        let before = window.search("fot", Order::Name, false);
        rename(&name);
        let after = window.search("foto", Order::Name, false);
        assert_eq!(after.len(), before.len() + 1);
        assert_eq!(after, open().search("foto", Order::Name, false));
    });
}

#[test]
fn window_sees_the_disk_through_the_service() {
    with_service(77, |engine, disks, open| {
        let mut window = open();
        assert_eq!(window.ask(refresh(), 0, 7), Reply::Busy);
        engine.tick();

        let mut found = window.all(refresh());
        found.sort();
        assert_eq!(found, disks.rows());
        assert_eq!(window.ask(refresh(), 0, 7), Reply::Same);

        for order in Order::ALL {
            let up = window.search("a", order, false);
            let mut down = window.search("a", order, true);
            down.reverse();
            assert_eq!(up, down, "order {order:?}");
            assert!(up.len() > 7, "the search has to go past one page");
            // A limit keeps the first ones on screen, whatever the direction.
            for (is_descending, all) in [(false, up), (true, down.into_iter().rev().collect())] {
                let few = window.search("a maximo:9 count:8", order, is_descending);
                assert_eq!(few, all[..8], "order {order:?}");
                assert_eq!(window.search("a count:9999", order, is_descending), all);
            }
        }

        // The type and the space taken cross the channel.
        let pictures = Ask::Search(Search {
            kind: Some(Kind::Picture),
            ..Default::default()
        });
        let Reply::Results(Results { total, space, .. }) = window.ask(pictures, 0, 7) else {
            panic!("expected results");
        };
        let rows = disks.rows();
        let wanted: Vec<u64> = rows
            .iter()
            .filter(|r| group(r).0 == Kind::Picture)
            .map(|r| r.2)
            .collect();
        assert!(total > 0);
        assert_eq!((total as usize, space), (wanted.len(), wanted.iter().sum()));

        // The day and the month are read the way of whoever wrote, and not of the service.
        for month_first in [false, true] {
            let habits = Habits {
                month_first,
                ..Default::default()
            };
            let mut found = window.all(Ask::Search(Search {
                text: "data:01/04/2024 tamanho:>=0".into(),
                habits,
                ..Default::default()
            }));
            found.sort();
            let (day, month) = if month_first { (4, 1) } else { (1, 4) };
            let day = calendar::day(2024, month, day).unwrap();
            let limits = Calendar::now(habits).seconds(day..day + 1);
            let mut wanted = disks.rows();
            wanted.retain(|r| limits.contains(&(r.3 as u64)));
            assert_eq!(found, wanted);
            assert_eq!(found.is_empty(), !month_first);
        }

        // It is the window that leaves folders out, and another user's window keeps seeing everything.
        let mut found = window.all(Ask::Search(Search {
            without: vec![way("c:\\")],
            ..Default::default()
        }));
        found.sort();
        let mut wanted = disks.rows();
        wanted.retain(|r| r.0.starts_with("D:"));
        assert_eq!(found, wanted);
        assert_eq!(open().search("", Order::Name, false).len(), rows.len());

        // One window doesn't touch the other's search.
        window.search("a", Order::Modified, false);
        let mut other = open();
        let only_c = other.search("c:", Order::Name, false);
        assert!(only_c.iter().all(|r| r.0.starts_with("C:")));
        let mine = window.all(Ask::Rows);
        assert!(mine.iter().any(|r| r.0.starts_with("D:")));

        window.search("", Order::Name, false);
        for _ in 0..30 {
            disks.change(10);
            let mut found = window.search("", Order::Name, false);
            found.sort();
            assert_eq!(found, disks.rows());
        }
    });
}

/// Whoever exports goes through the whole list, in screen order, without repeating or skipping anyone.
#[test]
fn whole_list_comes_out_in_pieces() {
    use crate::client::each_piece;

    with_service(79, |engine, disks, open| {
        engine.tick();
        disks.fill();
        let rows = disks.rows().len();
        assert!(rows > 2 * crate::protocol::MAX_ROWS as usize, "{rows}");
        for (text, order, descending) in [
            ("", Order::Name, false),
            ("", Order::Size, true),
            ("a", Order::Path, false),
            ("nada disso existe", Order::Name, false),
        ] {
            let search = Search {
                text: text.into(),
                order,
                descending,
                ..Default::default()
            };
            let mut found = Vec::new();
            each_piece(&mut open().stream, search, |rows| {
                found.extend(rows.iter().map(plain));
                true
            })
            .unwrap();
            assert_eq!(found, open().search(text, order, descending), "{text}");
        }
        let mut pieces = 0;
        let stop = |_: &[crate::protocol::Row]| {
            pieces += 1;
            false
        };
        each_piece(&mut open().stream, Search::default(), stop).unwrap();
        assert_eq!(pieces, 1);
    });
}

/// With the numbering changed halfway, going on would put into the file items that are not the ones of the list.
#[test]
fn list_that_stops_existing_halfway_is_an_error() {
    use crate::client::each_piece;

    with_service(80, |engine, disks, open| {
        engine.tick();
        disks.fill();
        let mut pieces = 0;
        let result = each_piece(&mut open().stream, Search::default(), |_| {
            pieces += 1;
            engine.merge_after(0);
            disks.change(1);
            engine.tick();
            true
        });
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::Interrupted);
        assert_eq!(pieces, 1);
    });
}

#[test]
fn disk_change_reaches_an_idle_window() {
    with_service(78, |engine, disks, open| {
        engine.tick();
        let mut window = open();
        window.search("", Order::Size, true);
        disks.change(40);
        // The first answer can be "nothing changed" if it comes right after the search, which rests a little before repeating.
        let deadline = Instant::now() + Duration::from_secs(20);
        while window.ask(refresh(), 0, 7) == Reply::Same {
            assert!(Instant::now() < deadline, "the change never arrived");
            std::thread::sleep(Duration::from_millis(5));
        }
        let mut found = window.all(Ask::Rows);
        found.sort();
        assert_eq!(found, disks.rows());
    });
}

/// The worst possible defect here would be the selection moving to another file without anyone seeing, and "Delete" erasing the wrong one.
#[test]
fn selection_follows_the_items_as_the_disk_changes() {
    let count = std::env::var("SNOUT_SEEDS").map_or(6, |n| n.parse().unwrap());
    let renamed = AtomicU32::new(0);
    std::thread::scope(|s| {
        for worker in 0..4 {
            let seeds = (0..count).map(move |i| 1000 + worker * 1000 + i);
            s.spawn(|| seeds.for_each(|seed| follow_choice(seed, &renamed)));
        }
    });
    let renamed = renamed.into_inner();
    assert!(renamed > 100, "only {renamed} selected items were renamed");
}

fn follow_choice(seed: u64, renamed: &AtomicU32) {
    with_service(seed, |engine, disks, open| {
        engine.tick();
        let mut window = open();
        let mut dice = Disk::new("E:", seed);
        let mut moved = 0;
        for round in 0..60 {
            let order = Order::ALL[round % Order::ALL.len()];
            let text = ["", "a", "c:"][round % 3];
            let context = format!("seed {seed}, round {round}, order {order:?}, search {text}");
            let before = window.search(text, order, round % 2 == 1);
            let old = window.list;
            let owners = disks.owners();
            let mut selection = Selection::default();
            for at in 0..before.len() as u32 {
                if dice.random(4) == 0 {
                    selection.items.push(at);
                }
            }
            if before.is_empty() || selection.items.is_empty() {
                continue;
            }
            selection.focus = Some(dice.random(before.len()) as u32);
            selection.anchor = Some(dice.random(before.len()) as u32);
            let chosen: Vec<&Row> = selection
                .items
                .ranges()
                .iter()
                .flat_map(|r| r.clone())
                .map(|at| &before[at as usize])
                .collect();
            let files: HashSet<_> = chosen.iter().map(|r| owners[&r.0]).collect();
            let paths: HashSet<_> = chosen.iter().map(|r| r.0.as_str()).collect();
            let place = |path: &str, owners: &HashMap<String, (usize, u32, u16)>| {
                let (folder, name) = path.rsplit_once('\\')?;
                Some((owners[folder], name.to_owned()))
            };
            let places: HashSet<_> = chosen.iter().filter_map(|r| place(&r.0, &owners)).collect();

            // With the disk still, the selected ones are the ones on screen, and the space doesn't count twice what is inside a selected folder.
            let Reply::Results(now) = window.ask(Ask::Refresh(selection.clone()), 0, 7) else {
                panic!("{context}: expected results");
            };
            assert_eq!((now.list, &now.selection), (old, &selection), "{context}");
            let is_inside = |r: &Row| {
                chosen
                    .iter()
                    .any(|o| r.0.starts_with(&format!("{}\\", o.0)))
            };
            let space: u64 = chosen.iter().filter(|r| !is_inside(r)).map(|r| r.2).sum();
            if chosen.len() > 1 {
                assert_eq!(now.chosen_space, space, "{context}");
            }
            assert!(
                window
                    .take(old, &selection.items)
                    .iter()
                    .eq(chosen.iter().copied())
            );
            assert_eq!(
                window.ask(Ask::Refresh(selection.clone()), 0, 7),
                Reply::Same
            );

            let still = disks.rows();
            disks.change(dice.random(9));
            if still == disks.rows() {
                continue;
            }
            let linked = disks.linked();
            let results = window.renewed(old, &selection, &context);
            moved += 1;
            let owners_now = disks.owners();
            // It is either the same file, or another that took its place with the same name in the same folder, as an editor does when saving. The folder may have moved in the meantime.
            let is_right = |r: &Row| {
                let is_replaced = || place(&r.0, &owners_now).is_some_and(|p| places.contains(&p));
                files.contains(&owners_now[&r.0]) || paths.contains(r.0.as_str()) || is_replaced()
            };

            // The window hasn't switched lists yet, and its positions still hold.
            let taken = window.take(old, &selection.items);
            assert!(taken.iter().all(is_right), "{context}: {taken:?}");

            window.list = results.list;
            let after = window.all(Ask::Rows);
            let kept = window.take(results.list, &results.selection.items);
            let shown = results
                .selection
                .items
                .ranges()
                .iter()
                .flat_map(|r| r.clone())
                .map(|at| &after[at as usize]);
            assert!(kept.iter().eq(shown), "{context}");
            assert!(kept.iter().all(is_right), "{context}: {kept:?}");
            for row in &after {
                let is_same =
                    paths.contains(row.0.as_str()) && owners[&row.0] == owners_now[&row.0];
                assert!(
                    !is_same || kept.contains(row),
                    "{context}: {} was lost",
                    row.0
                );
            }
            assert!(kept.len() <= chosen.len(), "{context}: the selection grew");
            // Changing name or folder takes nobody out of the selection. What gained or lost a hard link stays out, because then there is no telling which name became which. And if another file has already taken the old name, that one is what stays.
            let links =
                |owners: &HashMap<_, _>, file| owners.values().filter(|o| **o == file).count();
            for row in &after {
                let file = owners_now[&row.0];
                let is_single = links(&owners, file) == 1 && links(&owners_now, file) == 1;
                if !is_single || linked.contains(&(file.0, file.1)) {
                    continue;
                }
                let was = before.iter().find(|r| owners[&r.0] == file);
                let Some(was) = was.filter(|r| paths.contains(r.0.as_str())) else {
                    continue;
                };
                let old_place = place(&was.0, &owners);
                let is_taken = owners_now
                    .iter()
                    .any(|(path, o)| *o != file && place(path, &owners_now) == old_place);
                assert!(
                    is_taken || kept.contains(row),
                    "{context}: {} became {} and was lost",
                    was.0,
                    row.0
                );
                renamed.fetch_add((was.0 != row.0) as u32, Atomic::Relaxed);
            }
            for (was, is) in [
                (selection.focus, results.selection.focus),
                (selection.anchor, results.selection.anchor),
            ] {
                let was = &before[was.unwrap() as usize].0;
                if let Some(is) = is.map(|at| &after[at as usize].0) {
                    let is_replaced = place(is, &owners_now) == place(was, &owners);
                    assert!(
                        is == was || owners_now[is] == owners[was] || is_replaced,
                        "{context}: {was} became {is}"
                    );
                }
            }
            // The window already talks about the new list, so the old one leaves memory and can't be confused with it.
            let same = window.ask(Ask::Refresh(results.selection.clone()), 0, 7);
            assert_eq!(same, Reply::Same, "{context}");
            let gone = window.ask_in(old, Ask::Take(selection.items.clone()), 0, 3);
            assert_eq!(gone, Reply::Gone, "{context}");
        }
        assert!(moved > 20, "the list changed only {moved} times");
    });
}

/// Renaming with F2 took the item out of the selection, because to the service the new name was another item.
#[test]
fn renaming_keeps_the_selection() {
    with_service(85, |engine, disks, open| {
        engine.tick();
        let mut window = open();
        let ids = {
            let disks = disks.disks.lock().unwrap();
            [false, true].map(|is_dir| {
                let mut nodes = disks[0].nodes.iter();
                let (record, node) = nodes
                    .find(|(r, n)| **r != ROOT && n.is_dir == is_dir && n.links.len() == 1)
                    .unwrap();
                (0, *record, node.sequence)
            })
        };
        // The first time both are still in the index file, and the other times they are already recent items. The last time they also change folders.
        for (round, name) in ["zz", "0 começo", "meio", "raiz"].into_iter().enumerate() {
            let before = window.search("", Order::Name, false);
            let (old, owners) = (window.list, disks.owners());
            let [file, folder] =
                ids.map(|id| before.iter().position(|r| owners[&r.0] == id).unwrap() as u32);
            let mut selection = Selection {
                focus: Some(file),
                anchor: Some(folder),
                ..Default::default()
            };
            selection.items.push(file.min(folder));
            selection.items.push(file.max(folder));
            window.ask(Ask::Refresh(selection.clone()), 0, 7);

            for (id, extra) in ids.into_iter().zip(["", " pasta"]) {
                let disk = &mut disks.disks.lock().unwrap()[0];
                let parent = if round == 3 {
                    ROOT
                } else {
                    disk.nodes[&id.1].links[0].0
                };
                disk.rename_to(id.1, 0, parent, &format!("{name}{extra}"));
            }
            let results = window.renewed(old, &selection, name);
            window.list = results.list;
            let after = window.all(Ask::Rows);
            let owners = disks.owners();
            let id_at = |at: u32| owners[&after[at as usize].0];
            let ranges = results.selection.items.ranges().iter();
            let kept: HashSet<_> = ranges.flat_map(|r| r.clone()).map(id_at).collect();
            assert_eq!(kept, HashSet::from(ids), "{name}");
            assert_eq!(results.selection.focus.map(id_at), Some(ids[0]), "{name}");
            assert_eq!(results.selection.anchor.map(id_at), Some(ids[1]), "{name}");
        }

        // What stops matching the search leaves the list, and the selection too.
        window.search("raiz", Order::Name, false);
        let old = window.list;
        let selection = Selection {
            items: Chosen::from(0..2),
            ..Default::default()
        };
        window.ask(Ask::Refresh(selection.clone()), 0, 7);
        disks.disks.lock().unwrap()[0].rename_to(ids[0].1, 0, ROOT, "outro nome");
        let results = window.renewed(old, &selection, "fora da busca");
        assert_eq!((results.total, results.selection.items.len()), (1, 1));
    });
}

/// NTFS gives the new folder the record of the one just deleted. A file with the same name inside it took the place of the selected one, and "Delete" would erase the wrong one.
#[test]
fn selection_does_not_pass_to_the_folder_that_got_the_record() {
    with_service(89, |engine, disks, open| {
        let put = |disk: &mut Disk, record: u32, sequence: u16, parent: u32, name: &str| {
            disk.clock += TICK;
            let time = disk.clock;
            let node = Node {
                sequence,
                is_dir: record != 9002,
                size: 0,
                modified: time,
                created: time,
                accessed: time,
                attributes: 0x20,
                guard: OPEN,
                links: vec![(parent, name.to_owned())],
            };
            disk.nodes.insert(record, node);
            disk.log(record, parent, name, FILE_CREATE);
        };
        let build = |disk: &mut Disk, sequence: u16, folder: &str| {
            put(disk, 9000, sequence, ROOT, folder);
            put(disk, 9001, sequence, 9000, "dentro");
            put(disk, 9002, sequence, 9000, "nota.txt");
        };
        build(&mut disks.disks.lock().unwrap()[0], 1, "pasta antiga");
        engine.tick();
        // The items need to be in the index file, which doesn't keep a file's record.
        engine.merge_after(0);
        engine.tick();
        let mut window = open();
        let before = window.search("", Order::Name, false);
        let old = window.list;
        let at = |path: &str| before.iter().position(|r| r.0 == path).unwrap() as u32;
        let mut both = [r"C:\pasta antiga\nota.txt", r"C:\pasta antiga\dentro"].map(at);
        both.sort();
        let mut selection = Selection {
            focus: Some(both[0]),
            anchor: Some(both[1]),
            ..Default::default()
        };
        both.iter().for_each(|at| selection.items.push(*at));
        window.ask(Ask::Refresh(selection.clone()), 0, 7);

        {
            let disk = &mut disks.disks.lock().unwrap()[0];
            disk.delete_tree(9000);
            build(disk, 2, "pasta nova");
        }
        let results = window.renewed(old, &selection, "pasta nova");
        assert_eq!(window.take(old, &selection.items), []);
        assert_eq!(results.selection, Selection::default());
    });
}

/// Writing the index changes the numbering of the items, so it waits a while for whoever is selecting.
#[test]
fn index_write_waits_for_the_selection() {
    with_service(83, |engine, disks, open| {
        engine.tick();
        let mut window = open();
        window.search("", Order::Name, false);
        let old = window.list;
        let some = Chosen::from(2..5);
        let choice = Ask::Refresh(Selection {
            items: some.clone(),
            ..Default::default()
        });
        window.ask(choice.clone(), 0, 7);
        disks.change(10);
        window.ask_in(old, choice, 0, 7);
        engine.merge_after(engine.pending() - 1);
        engine.tick();
        let taken = window.ask_in(old, Ask::Take(some.clone()), 0, 3);
        assert!(matches!(taken, Reply::Taken(_)), "{taken:?}");

        // With nothing selected, the write happens, and the old list stops being valid instead of pointing to other items.
        window.ask(refresh(), 0, 7);
        engine.tick();
        let gone = window.ask_in(old, Ask::Take(some), 0, 3);
        assert_eq!(gone, Reply::Gone);
    });
}

/// The window reads the folder with the permission of whoever opened it and sends the list through the real channel.
#[cfg(windows)]
#[test]
#[cfg_attr(snout_unix, ignore = "it reads folders through Windows")]
fn network_folder_goes_from_the_window_to_the_service() {
    use crate::client::share;
    let name = format!("snout-rede-{}", std::process::id());
    let base = std::env::temp_dir().join(&name);
    std::fs::create_dir_all(base.join("dentro")).unwrap();
    // Enough names for the list not to fit in a single piece.
    let many = 3000;
    let long = "x".repeat(100);
    for i in 0..many {
        std::fs::write(base.join(format!("dentro\\{i} {long}.tmp")), b"oi").unwrap();
    }
    let folders = [base.to_str().unwrap().to_owned()];
    with_service(88, |engine, disks, open| {
        engine.tick();
        let mut stream = open().stream;
        share(&mut stream, &folders, false).unwrap();
        let mut window = open();
        let inside = format!("{name}\\dentro\\ .tmp tamanho:2");
        assert_eq!(window.search(&inside, Order::Name, false).len(), many);
        // What changed shows up in the next round, without repeating the rest.
        std::fs::remove_file(base.join(format!("dentro\\7 {long}.tmp"))).unwrap();
        let start = Instant::now();
        while window.search(&inside, Order::Name, false).len() == many {
            share(&mut stream, &folders, true).unwrap();
            assert!(start.elapsed() < Duration::from_secs(30));
            std::thread::sleep(Duration::from_millis(100));
        }
        assert_eq!(window.search(&inside, Order::Name, false).len(), many - 1);

        // One that doesn't open stays as it was, and the others go on.
        let lost = [folders[0].clone(), r"C:\snout não existe".to_owned()];
        assert!(share(&mut stream, &lost, false).is_err());
        assert_eq!(window.search(&inside, Order::Name, false).len(), many - 1);
        share(&mut stream, &[], false).unwrap();
        let mut found = window.search("", Order::Name, false);
        found.sort();
        assert_eq!(found, disks.rows());
    });
    std::fs::remove_dir_all(base).unwrap();
}

/// Whoever selects the files and only then plugs in the USB stick can't lose the selection.
#[test]
fn arriving_disk_waits_for_the_selection() {
    with_service(87, |engine, disks, open| {
        engine.tick();
        let mut window = open();
        let before = window.search("", Order::Name, false).len();
        let choice = |items| {
            Ask::Refresh(Selection {
                items,
                ..Default::default()
            })
        };
        window.ask(choice(Chosen::from(2..5)), 0, 7);
        let stick = Disk::new("E:", 5);
        let turn = Turn {
            gone: Vec::new(),
            new: Some(stick.fresh()),
        };
        disks.turns.lock().unwrap().push(turn);
        engine.tick();
        let some = Chosen::from(2..5);
        assert_eq!(window.take(window.list, &some).len(), 3);
        assert_eq!(open().search("e:", Order::Name, false), []);

        window.ask(choice(Chosen::default()), 0, 7);
        engine.tick();
        let mut found = window.search("", Order::Name, false);
        found.sort();
        let mut wanted = [disks.rows(), stick.rows()].concat();
        wanted.sort();
        assert_eq!(found, wanted);
        // The others stay up to date without having been read again.
        disks.change(20);
        let turn = Turn {
            gone: vec![2],
            new: None,
        };
        disks.turns.lock().unwrap().push(turn);
        engine.tick();
        let mut found = window.search("", Order::Name, false);
        found.sort();
        assert_eq!(found, disks.rows());
        assert_eq!(disks.scans.load(Atomic::Relaxed), 1);
        assert!(before < wanted.len());
    });
}

#[test]
fn service_recovers_on_its_own() {
    with_service(79, |engine, disks, open| {
        engine.tick();
        let mut window = open();
        let before = window.search("", Order::Name, false).len();

        // Disk with a passing fault: the old list keeps serving.
        disks.broken.store(true, Atomic::Relaxed);
        assert_eq!(window.search("", Order::Name, false).len(), before);
        engine.tick();
        assert_eq!(disks.scans.load(Atomic::Relaxed), 1);
        disks.broken.store(false, Atomic::Relaxed);

        // The journal has already discarded part of what was missing: only a full scan fixes it, and the window is told meanwhile.
        disks.change(50);
        disks.lost.store(true, Atomic::Relaxed);
        assert_eq!(window.ask(Ask::Rows, 0, 7), Reply::Busy);
        engine.tick();
        assert_eq!(disks.scans.load(Atomic::Relaxed), 2);
        let mut found = window.all(Ask::Rows);
        found.sort();
        assert_eq!(found, disks.rows());
    });
}

#[test]
fn service_reuses_the_index_on_restart() {
    let disks = Disks::new(80);
    let path = temp_index();
    let start = || Engine::new(path.clone(), disks.clone(), |_| {});
    let first = start();
    first.tick();
    disks.change(50);
    first.tick();
    first.stop();
    first.run();
    drop(first);
    assert!(Catalog::open(&path).unwrap().view().items == disks.rows().len());

    start().tick();
    assert_eq!(
        disks.scans.load(Atomic::Relaxed),
        1,
        "read everything again for nothing"
    );

    std::fs::write(&path, b"estragado").unwrap();
    start().tick();
    assert_eq!(disks.scans.load(Atomic::Relaxed), 2);

    // What an earlier version wrote, without today's dates and attributes, is replaced the same way.
    let mut old = std::fs::read(&path).unwrap();
    old[7] = 1;
    std::fs::write(&path, &old).unwrap();
    start().tick();
    assert_eq!(disks.scans.load(Atomic::Relaxed), 3);
    assert!(Catalog::open(&path).unwrap().view().items == disks.rows().len());
    std::fs::remove_file(path).unwrap();
}

/// An open window asks several times a second whether the index is ready. With the disk failing, this must not turn into one full scan after another.
#[test]
fn failing_read_does_not_repeat_endlessly() {
    let disks = Disks::new(81);
    disks.broken.store(true, Atomic::Relaxed);
    let path = temp_index();
    let engine = Engine::new(path.clone(), disks.clone(), |_| {});
    (0..20).for_each(|_| engine.tick());
    assert_eq!(disks.scans.load(Atomic::Relaxed), 1);
    assert!(!path.exists());
}

/// The rest is for the window that only waits. Whoever asks to read again has already done something about the disk.
#[test]
fn reading_again_does_not_wait_out_the_failure_rest() {
    let disks = Disks::new(82);
    disks.broken.store(true, Atomic::Relaxed);
    let path = temp_index();
    let engine = Engine::new(path.clone(), disks.clone(), |_| {});
    engine.tick();
    disks.broken.store(false, Atomic::Relaxed);
    engine.tick();
    assert_eq!(disks.scans.load(Atomic::Relaxed), 1);
    let again = vec![Ask::Alter(Alter::Again)];
    assert_eq!(talk(&engine, Some(ADMINISTRATOR), again), [Reply::Done]);
    engine.tick();
    assert_eq!(disks.scans.load(Atomic::Relaxed), 2);
    assert!(Catalog::open(&path).unwrap().view().items > 0);
    drop(engine);
    std::fs::remove_file(path).unwrap();
}

/// Waits for the screen to reach the requested state, counting on the notices from the client thread.
fn wait(
    client: &crate::client::Client,
    what: &str,
    is_ready: impl Fn(&crate::client::View) -> bool,
) -> Arc<crate::client::View> {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let view = client.view();
        if is_ready(&view) {
            return view;
        }
        assert!(Instant::now() < deadline, "did not get to {what}: {view:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn screen_selection_round_trips_through_the_service() {
    use crate::client::{Client, Status};

    let disks = Disks::new(84);
    let path = temp_index();
    let name = channel(&path);
    let engine = Engine::new(path.clone(), disks.clone(), |_| {});
    engine.tick();
    let mut listener = crate::pipe::Listener::new(&name).unwrap();
    std::thread::scope(|s| {
        s.spawn(|| _ = engine.serve(&mut Local(listener.accept().unwrap())));
        let client = Client::start(name.clone(), || {});
        let patience = Duration::from_secs(20);
        let view = wait(&client, "resultado", |v| v.status == Status::Ready);
        let pick = |ranges| Selection {
            items: Chosen::new(ranges).unwrap(),
            ..Default::default()
        };

        let first = pick(vec![2..5, 9..10]);
        let revision = client.choose(view.serial, view.list, first.clone());
        let seen = wait(&client, "escolha", |v| v.revision == revision);
        assert_eq!((seen.list, &seen.selection), (view.list, &first));
        let rows = client.take(view.list, &first.items, patience).unwrap();
        let wanted = [2, 3, 4, 9].map(|at| view.row(at).unwrap().clone());
        assert_eq!(rows, wanted);
        assert_eq!(client.take(view.list + 5, &first.items, patience), None);

        // The disk changes and the list is another, but the screen still shows the old one when the user selects one more item.
        disks.change(30);
        let next = wait(&client, "lista nova", |v| v.list != view.list);
        let second = pick(vec![2..6, 9..10]);
        let revision = client.choose(view.serial, view.list, second.clone());
        let seen = wait(&client, "escolha na lista nova", |v| v.revision == revision);
        assert!(seen.list >= next.list);
        client.moved(seen.list, seen.selection.clone());
        let before = client
            .take(seen.list, &seen.selection.items, patience)
            .unwrap();
        let old = second.items.ranges().iter().flat_map(|r| r.clone());
        let old: Vec<_> = old.map(|at| view.row(at).unwrap().path()).collect();
        assert!(!before.is_empty());
        assert!(
            before.iter().all(|r| old.contains(&r.path())),
            "{before:?} of {old:?}"
        );

        // Another search starts with nothing selected, and selecting on the old screen doesn't count for it.
        let serial = client.search(Search {
            text: "a".into(),
            ..Default::default()
        });
        assert_eq!(client.choose(view.serial, seen.list, second), 0);
        let view = wait(&client, "outra busca", |v| v.serial == serial);
        assert_eq!((view.revision, &view.selection), (0, &Selection::default()));
        drop(client);
    });
    std::fs::remove_file(path).ok();
}

/// Without the warning, each change would wait for the window to ask again, a second after the last time.
#[test]
fn change_shows_up_in_the_window_at_once() {
    use crate::client::{Client, Status};

    let disks = Disks::new(95);
    *disks.ears.lock().unwrap() = Some(Vec::new());
    let path = temp_index();
    let name = channel(&path);
    let engine: &'static Engine<Disks> =
        Box::leak(Box::new(Engine::new(path.clone(), disks.clone(), |_| {})));
    let service = std::thread::spawn(|| engine.run());
    let mut listener = crate::pipe::Listener::new(&name).unwrap();
    std::thread::spawn(move || {
        while let Ok(stream) = listener.accept() {
            std::thread::spawn(move || engine.serve(&mut Local(stream)));
        }
    });
    let until = |what: &str, is_it: &dyn Fn() -> bool| {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !is_it() {
            assert!(Instant::now() < deadline, "never happened: {what}");
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    let client = Client::start(name.clone(), || {});
    wait(&client, "resultado", |v| v.status == Status::Ready);
    until("the disk is heard", &|| disks.heard().len() == 1);

    let mut times = Vec::new();
    for _ in 0..4 {
        disks.fill();
        let total = disks.rows().len();
        let start = Instant::now();
        disks.tell();
        wait(&client, "lista nova", |v| v.total as usize == total);
        times.push(start.elapsed());
    }
    let whole: Duration = times.iter().sum();
    assert!(whole < Duration::from_millis(1500), "{times:?}");

    // Paused, the window is told once and stays quiet, and what it lost comes when it is back.
    client.pause(true);
    disks.fill();
    disks.tell();
    client.pause(false);
    let total = disks.rows().len();
    wait(&client, "lista de volta", |v| v.total as usize == total);

    // With no window, no disk stays open.
    drop(client);
    until("the disk is let go", &|| disks.heard().is_empty());
    let opened = || disks.ears.lock().unwrap().as_ref().unwrap().len();
    let before = opened();
    engine.hurry();
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(opened(), before);
    engine.stop();
    service.join().unwrap();
    std::fs::remove_file(path).ok();
}

/// It is how it goes on Linux, and with only external disks: the window asks once and does not insist.
#[test]
fn window_does_not_insist_on_what_cannot_be_heard() {
    use crate::client::{Client, Status};

    with_service(96, |engine, disks, open| {
        engine.tick();
        let client = Client::start(open().name.clone(), || {});
        wait(&client, "resultado", |v| v.status == Status::Ready);
        for _ in 0..3 {
            disks.fill();
            let total = disks.rows().len();
            client.hurry();
            wait(&client, "lista nova", |v| v.total as usize == total);
        }
        assert_eq!(disks.asked.load(Atomic::Relaxed), 1);
    });
}

#[test]
fn window_survives_the_service_going_down_and_back() {
    use crate::client::{Client, Status};
    use crate::pipe::Listener;

    let disks = Disks::new(82);
    let path = temp_index();
    let name = channel(&path);
    let engine = Engine::new(path.clone(), disks.clone(), |_| {});
    let notices = Arc::new(AtomicU32::new(0));
    let count = notices.clone();
    let client = Client::start(name.clone(), move || {
        count.fetch_add(1, Atomic::Relaxed);
    });
    wait(&client, "fora do ar", |v| v.status == Status::Offline);

    let mut listener = Listener::new(&name).unwrap();
    std::thread::scope(|s| {
        // The service goes down after three requests and comes right back, with the window still open.
        let engine = &engine;
        s.spawn(move || {
            engine.tick();
            let mut stream = listener.accept().unwrap();
            for _ in 0..3 {
                let Some(raw) = read_message(&mut stream, MAX_REPLY).unwrap() else {
                    break;
                };
                assert!(Request::decode(&raw).is_some());
                write_message(&mut stream, &Reply::Busy.encode()).unwrap();
            }
            drop(stream);
            let stream = listener.accept().unwrap();
            _ = engine.serve(&mut Local(stream));
        });
        wait(&client, "ocupado", |v| v.status == Status::Busy);
        let serial = client.search(Search {
            text: "a".into(),
            ..Default::default()
        });
        let view = wait(&client, "resultado", |v| {
            v.status == Status::Ready && v.serial == serial
        });
        let wanted = disks.rows().into_iter().filter(|r| {
            let name = folded(split(&r.0).1.as_bytes());
            name.contains(&b'a')
        });
        assert_eq!(view.total as usize, wanted.count());

        // Typing fast: only the last search matters.
        let mut last = 0;
        for text in ["r", "re", "rel", ""] {
            last = client.search(Search {
                text: text.into(),
                ..Default::default()
            });
        }
        let view = wait(&client, "última busca", |v| v.serial == last);
        assert_eq!(view.total as usize, disks.rows().len());

        // The idle window learns of what changed on the disk.
        disks.change(60);
        let total = disks.rows().len();
        assert_ne!(view.total as usize, total);
        wait(&client, "lista nova", |v| v.total as usize == total);
        assert!(notices.load(Atomic::Relaxed) >= 4);
        drop(client);
    });
    std::fs::remove_file(path).unwrap();
}

/// What the window would say of a file after looking inside it.
fn is_wanted(path: &str) -> bool {
    path.bytes().map(u32::from).sum::<u32>() % 3 != 0
}

fn places_of(rows: &[Row], from: impl IntoIterator<Item = u32>) -> Vec<u32> {
    let is_in = |at: &u32| is_wanted(&rows[*at as usize].0);
    from.into_iter().filter(is_in).collect()
}

impl Window {
    /// Dictates a list in pieces of five positions.
    fn keep(&mut self, list: u64, places: &[u32], how: &Keep) -> Reply {
        let mut pieces = places.chunks(5).peekable();
        loop {
            let piece = pieces.next().unwrap_or_default();
            let is_last = pieces.peek().is_none();
            let ask = Ask::Keep(Keep {
                places: piece.to_vec(),
                is_last,
                ..how.clone()
            });
            let reply = self.ask_in(list, ask, 0, 7);
            if let Reply::Kept(results, _) = &reply {
                self.list = results.list;
            }
            if is_last || reply != Reply::Done {
                return reply;
            }
        }
    }

    /// The whole list, also saying whether it is a dictated one.
    fn whole(&mut self) -> (Vec<Row>, bool) {
        let mut out = Vec::new();
        loop {
            let (results, is_kept) = match self.ask_in(self.list, Ask::Rows, out.len() as u32, 7) {
                Reply::Results(results) => (results, false),
                Reply::Kept(results, _) => (results, true),
                other => panic!("expected results and got {other:?}"),
            };
            assert_eq!(results.list, self.list);
            out.extend(results.rows.iter().map(plain));
            if out.len() == results.total as usize {
                return (out, is_kept);
            }
        }
    }
}

#[test]
fn dictated_list_is_a_list_like_any_other() {
    with_service(91, |engine, disks, open| {
        engine.tick();
        disks.fill();
        let mut window = open();
        for (turn, order) in Order::ALL.into_iter().enumerate() {
            let descending = turn % 2 == 1;
            let context = format!("order {order:?}, descending: {descending}");
            let all = window.search("a", order, descending);
            let base = window.list;
            let count = all.len() as u32;
            let chosen = |places: &[u32]| -> Vec<Row> {
                places.iter().map(|at| all[*at as usize].clone()).collect()
            };
            let started = window.keep(base, &[], &Keep::default());
            assert!(matches!(started, Reply::Kept(ref r, false) if r.total == 0));

            // Whoever is reading the files sees the previous list, even with the other one on screen.
            let Reply::Results(seen) = window.ask_in(base, Ask::Rows, 3, 7) else {
                panic!("{context}: the list the positions come from is gone");
            };
            assert!(seen.rows.iter().map(plain).eq(all[3..10].iter().cloned()));

            // Out of order and with repeats, the list comes out in the usual order.
            let wanted = places_of(&all, 0..count);
            let (one, two) = wanted.split_at(wanted.len() / 2);
            window.keep(base, two, &Keep::default());
            assert_eq!(window.whole(), (chosen(two), true), "{context}");
            let mut rest = [one, &two[..3]].concat();
            rest.reverse();
            let over = Keep {
                is_over: true,
                ..Default::default()
            };
            let Reply::Kept(done, false) = window.keep(base, &rest, &over) else {
                panic!("{context}");
            };
            assert_eq!(window.whole(), (chosen(&wanted), true), "{context}");
            let is_inside = |r: &Row| {
                let mut others = wanted.iter().map(|at| &all[*at as usize].0);
                others.any(|o| r.0.starts_with(&format!("{o}\\")))
            };
            let rows = chosen(&wanted);
            let space: u64 = rows.iter().filter(|r| !is_inside(r)).map(|r| r.2).sum();
            assert_eq!(done.space, space, "{context}");
            let some = Chosen::new(vec![1..4, 6..7]).unwrap();
            let taken = window.take(window.list, &some);
            assert_eq!(taken, [&rows[1..4], &rows[6..7]].concat(), "{context}");

            // In an order only the window knows, with those that don't have that value at the end.
            let ranked = Keep {
                is_ranked: true,
                has_rest: true,
                is_over: true,
                ..Default::default()
            };
            window.search("a", order, descending);
            let mut places = wanted.clone();
            places.sort_by_key(|at| at.wrapping_mul(2_654_435_761));
            let Reply::Kept(done, _) = window.keep(window.list, &places, &ranked) else {
                panic!("{context}");
            };
            let left = (0..count).filter(|at| !wanted.contains(at));
            let left: Vec<u32> = left.collect();
            let expected = [chosen(&places), chosen(&left)].concat();
            assert_eq!(window.whole(), (expected, true), "{context}");
            let Reply::Results(whole) = window.ask(
                Ask::Search(Search {
                    text: "a".into(),
                    ..Default::default()
                }),
                0,
                7,
            ) else {
                panic!("{context}");
            };
            assert_eq!(done.space, whole.space, "{context}");
        }
    });
}

/// Any program can talk to the service, and the service belongs to everyone.
#[test]
fn nonsense_positions_do_not_change_the_list() {
    with_service(92, |engine, _, open| {
        engine.tick();
        let mut window = open();
        let all = window.search("", Order::Name, false);
        let (base, count) = (window.list, all.len() as u32);
        let piece = |places: Vec<u32>, is_last| {
            Ask::Keep(Keep {
                places,
                is_last,
                ..Default::default()
            })
        };
        assert_eq!(
            window.ask_in(base, piece(vec![count], true), 0, 7),
            Reply::Gone
        );
        assert_eq!(
            window.ask_in(base + 9, piece(vec![0], true), 0, 7),
            Reply::Gone
        );
        assert_eq!(window.ask_in(base, Ask::News, 0, 7), Reply::Gone);
        // Repeating positions without end would fill the memory.
        let many: Vec<u32> = (0..count).collect();
        assert_eq!(window.ask_in(base, piece(many, false), 0, 7), Reply::Done);
        assert_eq!(
            window.ask_in(base, piece(vec![0], false), 0, 7),
            Reply::Gone
        );
        assert_eq!(window.whole(), (all.clone(), false));
        // What was left over from a broken conversation doesn't get into the next one.
        let Reply::Kept(kept, _) = window.ask_in(base, piece(vec![2], true), 0, 7) else {
            panic!("expected the dictated list");
        };
        assert_eq!(kept.total, 1);
        // With the list in the hands of someone still reading, the disk can change as much as it likes.
        assert_eq!(window.ask_in(kept.list, Ask::News, 0, 7), Reply::Same);
        assert_eq!(window.ask_in(kept.list, refresh(), 0, 7), Reply::Same);
    });
}

/// After each change on the disk, looking only at what the service sends must give the same as looking at everything again.
#[test]
fn dictated_list_follows_the_disk() {
    with_service(93, |engine, disks, open| {
        engine.tick();
        disks.fill();
        let mut window = open();
        let over = Keep {
            is_over: true,
            ..Default::default()
        };
        // What is inside a file doesn't change when it is renamed, and changes when another takes its place.
        let good = |rows: &[Row], places: &mut dyn Iterator<Item = u32>| -> Vec<u32> {
            let owners = disks.owners();
            let is_good = |at: &u32| {
                let (_, record, sequence) = owners[&rows[*at as usize].0];
                (record + u32::from(sequence)) % 3 != 0
            };
            places.filter(is_good).collect()
        };
        let (mut looked, mut skipped) = (0, 0);
        for (turn, order) in Order::ALL.into_iter().enumerate() {
            let descending = turn % 2 == 1;
            let all = window.search("a", order, descending);
            let places = good(&all, &mut (0..all.len() as u32));
            window.keep(window.list, &places, &over);
            for round in 0..15 {
                let context = format!("order {order:?}, round {round}");
                let old = window.list;
                let deadline = Instant::now() + Duration::from_secs(20);
                disks.change(8);
                let has_news = loop {
                    match window.ask_in(old, refresh(), 0, 7) {
                        Reply::Kept(now, has_news) if now.list != old => {
                            window.list = now.list;
                            break has_news;
                        }
                        Reply::Same => std::thread::sleep(Duration::from_millis(1)),
                        other => panic!("{context}: {other:?}"),
                    }
                    assert!(Instant::now() < deadline, "{context}: nothing arrived");
                };
                if has_news {
                    let ask = window.ask_in(window.list, Ask::News, 0, 7);
                    let Reply::News(base, total, places) = ask else {
                        panic!("{context}: did not say what is left to look at");
                    };
                    let list = std::mem::replace(&mut window.list, base);
                    let (all, _) = window.whole();
                    window.list = list;
                    assert_eq!(all.len(), total as usize);
                    looked += places.len();
                    skipped += total - places.len();
                    let mut places = places.ranges().iter().cloned().flatten();
                    let places = good(&all, &mut places);
                    window.keep(base, &places, &over);
                }
                let (found, is_kept) = window.whole();
                assert!(is_kept, "{context}");
                let all = open().search("a", order, descending);
                let places = good(&all, &mut (0..all.len() as u32));
                let fresh: Vec<Row> = places.iter().map(|at| all[*at as usize].clone()).collect();
                assert_eq!(found, fresh, "{context}");
            }
        }
        assert!(
            looked * 2 < skipped,
            "looked at {looked} again and skipped {skipped}"
        );
    });
}

/// In a list only sorted by the window, what arrives later shows at the end, without anyone having to look.
#[test]
fn list_sorted_by_the_window_follows_the_disk() {
    with_service(95, |engine, disks, open| {
        engine.tick();
        disks.fill();
        let mut window = open();
        let all = window.search("", Order::Name, false);
        let how = Keep {
            is_ranked: true,
            has_rest: true,
            is_over: true,
            ..Default::default()
        };
        // The last forty, back to front, become the first.
        let last = all.len() as u32;
        let places: Vec<u32> = (last - 40..last).rev().collect();
        window.keep(window.list, &places, &how);
        for _ in 0..10 {
            disks.change(8);
            let old = window.list;
            while window.list == old {
                match window.ask_in(old, refresh(), 0, 7) {
                    Reply::Kept(now, has_news) => {
                        assert!(!has_news);
                        window.list = now.list;
                    }
                    Reply::Same => std::thread::sleep(Duration::from_millis(1)),
                    other => panic!("{other:?}"),
                }
            }
        }
        let (found, _) = window.whole();
        let mut sorted = found.clone();
        sorted.sort();
        assert_eq!(sorted, disks.rows());
        let paths: Vec<&str> = found.iter().map(|r| r.0.as_str()).collect();
        let place = |path: &str| paths.iter().position(|p| *p == path);
        let still = places.iter().filter_map(|at| place(&all[*at as usize].0));
        // One that vanished and came back with the same name is another file, and goes to the end of the list like the others.
        let still: Vec<usize> = still.filter(|at| *at < 40).collect();
        assert!(still.len() > 20 && still.is_sorted(), "{still:?}");
    });
}

/// The whole path on the window's side: it hides what the service found, and another thread says what shows.
#[cfg(windows)]
#[test]
fn helper_filters_the_window_list() {
    use crate::client::{Client, Status};

    let disks = Disks::new(94);
    let path = temp_index();
    let name = channel(&path);
    let engine: &'static Engine<Disks> =
        Box::leak(Box::new(Engine::new(path.clone(), disks.clone(), |_| {})));
    engine.tick();
    let mut listener = crate::pipe::Listener::new(&name).unwrap();
    std::thread::spawn(move || {
        while let Ok(stream) = listener.accept() {
            std::thread::spawn(move || engine.serve(&mut Local(stream)));
        }
    });
    let client = Client::start(name, || {});
    let search = Search {
        text: "a".into(),
        ..Default::default()
    };
    let serial = client.search_part(search.clone(), true);
    let view = wait(&client, "lista escondida", |view| {
        view.serial == serial && view.base.is_some()
    });
    assert_eq!((view.total, view.rows.len()), (0, 0));
    let total = view.base.unwrap();
    let helper = client.helper();
    assert!(helper.keep(
        view.list,
        Keep {
            is_last: true,
            ..Default::default()
        }
    ));
    let rows: Vec<Row> = (0..total)
        .step_by(50)
        .flat_map(|at| helper.rows(view.list, at..(at + 50).min(total)).unwrap())
        .map(|row| plain(&row))
        .collect();
    assert_eq!(rows.len(), total as usize);
    let places = places_of(&rows, 0..total);
    let over = Keep {
        places: places.clone(),
        is_last: true,
        is_over: true,
        ..Default::default()
    };
    assert!(helper.keep(view.list, over));
    let view = wait(&client, "lista ditada", |view| {
        view.is_kept && view.total > 0
    });
    assert_eq!(
        (view.total as usize, view.status),
        (places.len(), Status::Ready)
    );
    let shown = view.rows.iter().map(plain);
    assert!(
        shown.eq(places
            .iter()
            .take(view.rows.len())
            .map(|at| rows[*at as usize].clone()))
    );

    // With another search in the field, whoever was still reading stops.
    client.search(search);
    assert!(!helper.is_current());
    assert_eq!(helper.rows(view.list, 0..1), None);
    engine.stop();
    drop(client);
    std::fs::remove_file(path).ok();
}

/// The Linux root has no name, and every whole path starts from it.
#[cfg(any(unix, snout_unix))]
#[test]
fn linux_root_is_a_folder_like_any_other() {
    use crate::search::Query;
    let entry = |parent, is_dir, size| Entry {
        parent,
        is_dir,
        data: about(size, 1_704_000_000),
        volume: 0,
        record: 0,
    };
    let mut builder = Builder::default();
    let root = builder.push(b"", entry(0, true, 0));
    let mut push =
        |parent, is_dir, size, name: &[u8]| builder.push(name, entry(parent, is_dir, size));
    let home = push(root, true, 0, b"home");
    let copy = push(root, true, 0, b"bk");
    let inner = push(copy, true, 0, b"home");
    push(root, false, 5, b"solto.txt");
    push(home, false, 7, b"Carta.txt");
    push(home, false, 7, b"carta.txt");
    push(home, false, 1, b"hora 10:30.txt");
    push(home, false, 2, b"c\\d.txt");
    // Not every name is a text.
    push(home, false, 3, b"velho-\xE7\xE3o.txt");
    push(inner, false, 7, b"carta.txt");
    builder.volume(VolumeInfo {
        root,
        ..Default::default()
    });
    let path = temp_index();
    builder.finish(&path).unwrap();
    let catalog = Catalog::open(&path).unwrap();
    let find = |query: crate::search::Query| {
        assert_eq!(query.unclear(), None);
        let hits = catalog.search(&query);
        let mut found: Vec<String> = hits
            .page(0..hits.len())
            .into_iter()
            .map(|i| String::from_utf8_lossy(&catalog.path(i)).into_owned())
            .collect();
        found.sort();
        found
    };
    let of = |text: &str| find(Query::parse(text));
    let all = of("");
    assert_eq!(all.len(), 11);
    assert_eq!(all[0], "", "the root");
    assert_eq!(of("raiz:"), [""]);
    assert_eq!(
        of("/home/carta"),
        ["/bk/home/carta.txt", "/home/Carta.txt", "/home/carta.txt"]
    );
    // With a wildcard the leading slash is the root. Without it, a folder anywhere counts.
    assert_eq!(of("/home/c*a.txt"), ["/home/Carta.txt", "/home/carta.txt"]);
    assert_eq!(of("home/c*a.txt").len(), 3);
    assert_eq!(of("case:/home/c*a.txt"), ["/home/carta.txt"]);
    assert_eq!(of("/*.txt"), ["/solto.txt"]);
    assert_eq!(of("/**.txt").len(), 7);
    assert_eq!(of("regex:^/home/[^/]*$").len(), 5);
    // A folder written whole, from the first to the last slash, is only that folder. This is how the folder pane and `-path` narrow the search.
    let all = [Manner::Case, Manner::Accents, Manner::Words, Manner::Path];
    for bits in 0..16_u8 {
        let on = all.into_iter().filter(|m| bits >> *m as u8 & 1 == 1);
        let manners = on.fold(Manners::NONE, Manners::toggled);
        let within = |text: &str| {
            let calendar = Calendar::now(Habits::default());
            find(Query::read_as(text, manners, &calendar)).len()
        };
        assert_eq!(within("\"/home/\""), 5, "{bits}");
        assert_eq!(within("\"/bk/home/\""), 1, "{bits}");
        assert_eq!(within("\"/bk/\" carta.txt"), 1, "{bits}");
        assert_eq!(within("!/home/"), 6, "{bits}");
        assert_eq!(within("home/"), 6, "{bits}");
        assert_eq!(within("\"/\""), 10, "{bits}");
    }
    assert_eq!(of("dentro:/"), ["/bk", "/home", "/solto.txt"]);
    assert_eq!(of("dentro:/home").len(), 5);
    assert_eq!(of("dentro:/home/ carta").len(), 2);
    assert_eq!(of("parent:/bk"), ["/bk/home"]);
    // Here `:` and `\` are letters.
    assert_eq!(of("\"10:30\""), ["/home/hora 10:30.txt"]);
    assert_eq!(of(r"c\d"), [r"/home/c\d.txt"]);
    assert_eq!(of("velho-"), ["/home/velho-\u{FFFD}\u{FFFD}o.txt"]);
    assert_eq!(of("repetidos:tamanho cópia-em:/bk/home").len(), 3);
    assert_eq!(of("repetidos:tamanho cópia-em:/bk/nada"), [""; 0]);
    assert!(Query::parse("repetidos: cópia-em:home").unclear().is_some());

    let without = |folder: &str| find(Query::parse("").without(&[folder.to_owned()]));
    assert_eq!(without("/home").len(), 5);
    assert_eq!(without("/home/").len(), 5);
    assert_eq!(without("/"), [""; 0]);
    assert_eq!(without("home").len(), 11);
    assert_eq!(catalog.folders_at(&["/bk/home".into()]).len(), 1);
    drop(catalog);
    std::fs::remove_file(path).unwrap();
}
