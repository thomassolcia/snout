//! A fake disk that changes nonstop, with the notifications Linux would send, and the catalog running after it.

use super::*;
use crate::attributes::SHUT;
use crate::search::Query;
use crate::simulation::temp_index;
use crate::slash::SLASH;
use std::collections::{BTreeMap, VecDeque};

/// A folder of the root that plays the part of a place that is left out, like `/proc`. It shows up, and what is in it does not.
const OUTSIDE: &str = "fora";
pub const ROOT: Key = 0;

#[derive(Clone, Debug)]
struct Node {
    parent: Key,
    name: String,
    fact: Fact,
}

pub struct World {
    nodes: BTreeMap<Key, Node>,
    next: Key,
    clock: u32,
    seed: u64,
    pub notes: Vec<Note>,
    /// How many times in a thousand the disk changes while someone is looking at it.
    pub restless: usize,
    /// How many folders have been read.
    pub listed: usize,
    /// Folders where a disk was mounted or unmounted. The system does not say what is new in them, only that the list of disks changed.
    pub turned: Vec<Key>,
    /// Folders where the mounted disk does not send notifications.
    pub silent: Vec<Vec<u8>>,
    /// Folders that hold a disk the administrator can take out.
    pub disks: Vec<Key>,
    /// Folders that are left out of the search.
    closed: Vec<Key>,
    /// Folders that only one account can open, and which account.
    owners: BTreeMap<Key, u32>,
    /// To this disk `a` and `A` are the same name, as on a USB stick. The notification brings the name as it was typed, not as it is written.
    pub is_loose: bool,
    pub is_lost: bool,
}

impl World {
    pub fn new(seed: u64) -> Self {
        let mut world = Self {
            nodes: BTreeMap::new(),
            next: ROOT,
            clock: 1_000,
            seed: seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1,
            notes: Vec::new(),
            restless: 0,
            listed: 0,
            turned: Vec::new(),
            silent: Vec::new(),
            disks: Vec::new(),
            closed: vec![1],
            owners: BTreeMap::new(),
            is_loose: false,
            is_lost: false,
        };
        world.make(ROOT, "", true);
        world.make(ROOT, OUTSIDE, true);
        world
    }

    pub fn random(&mut self, below: usize) -> usize {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        (self.seed >> 11) as usize % below
    }

    /// The clock runs slowly, so several things happen in the same second.
    fn tick(&mut self) -> u32 {
        self.clock += (self.random(3) == 0) as u32;
        self.clock
    }

    fn note(&mut self, note: Note) {
        // The system merges a notification with the one already in the queue about the same name, in the first one's place.
        if let Note::Touched { spot, is_other } = &note {
            for old in &mut self.notes {
                if let Note::Touched {
                    spot: before,
                    is_other: was_other,
                } = old
                    && before == spot
                {
                    *was_other |= is_other;
                    return;
                }
            }
        }
        self.notes.push(note);
    }

    fn touch(&mut self, folder: Key, name: &str, is_other: bool) {
        let name = self.typed(name).into_bytes();
        let spot = Spot { folder, name };
        self.note(Note::Touched { spot, is_other });
    }

    /// The way someone typed this name.
    fn typed(&mut self, name: &str) -> String {
        if !self.is_loose || name.len() != 1 || self.random(3) > 0 {
            name.to_owned()
        } else if name.chars().all(char::is_uppercase) {
            name.to_lowercase()
        } else {
            name.to_uppercase()
        }
    }

    pub fn make(&mut self, parent: Key, name: &str, is_dir: bool) -> Key {
        let (at, now) = (self.next, self.tick());
        self.next += 1;
        let size = if is_dir { 0 } else { self.random(50) as u64 };
        let data = Data {
            size,
            modified: now,
            created: at as u32 + 1,
            ..Data::default()
        };
        let node = Node {
            parent,
            name: name.to_owned(),
            fact: Fact { is_dir, data },
        };
        self.nodes.insert(at, node);
        self.stamp(parent);
        if at != ROOT {
            self.touch(parent, name, true);
        }
        at
    }

    fn stamp(&mut self, folder: Key) {
        let now = self.clock;
        if let Some(node) = self.nodes.get_mut(&folder) {
            node.fact.data.modified = now;
        }
    }

    fn child(&self, folder: Key, name: &[u8]) -> Option<Key> {
        let is_it = |(at, node): &(&Key, &Node)| {
            let is_named = node.name.as_bytes() == name
                || self.is_loose && node.name.as_bytes().eq_ignore_ascii_case(name);
            **at != ROOT && node.parent == folder && is_named
        };
        self.nodes.iter().find(is_it).map(|(at, _)| *at)
    }

    fn children(&self, folder: Key) -> Vec<Key> {
        let all = self.nodes.iter();
        let all = all.filter(|(at, node)| **at != ROOT && node.parent == folder);
        all.map(|(at, _)| *at).collect()
    }

    fn at(&self, path: &[u8]) -> Option<Key> {
        let mut parts = path.split(|b| *b == BYTE).filter(|p| !p.is_empty());
        parts.try_fold(ROOT, |folder, name| self.child(folder, name))
    }

    pub fn path_of(&self, mut at: Key) -> Option<String> {
        let mut parts = Vec::new();
        while at != ROOT {
            let node = self.nodes.get(&at)?;
            parts.push(node.name.as_str());
            at = node.parent;
        }
        parts.push("");
        parts.reverse();
        Some(parts.join(&SLASH.to_string()))
    }

    fn is_within(&self, mut at: Key, of: Key) -> bool {
        while at != of && at != ROOT {
            at = self.nodes[&at].parent;
        }
        at == of
    }

    pub fn delete(&mut self, at: Key) {
        for child in self.children(at) {
            self.delete(child);
        }
        let node = self.nodes.remove(&at).unwrap();
        self.stamp(node.parent);
        self.touch(node.parent, &node.name, true);
    }

    pub fn pick(&mut self, is_dir: bool) -> Option<Key> {
        let all = self.nodes.iter().filter(|(_, n)| n.fact.is_dir == is_dir);
        let all: Vec<Key> = all.map(|(at, _)| *at).collect();
        (!all.is_empty()).then(|| all[self.random(all.len())])
    }

    pub fn change(&mut self) {
        self.tick();
        let names = if self.is_loose {
            ["a", "A", "b", "B", "é"]
        } else {
            ["a", "b", "c", "d:1", "é"]
        };
        let name = names[self.random(names.len())];
        let folder = self.pick(true).unwrap();
        let taken = self.child(folder, name.as_bytes());
        let kind = self.random(4) != 0;
        match self.random(10) {
            0..3 if taken.is_none() => {
                let is_dir = self.random(5) < 3;
                self.make(folder, name, is_dir);
            }
            3 | 4 => {
                let Some(at) = self.pick(false) else { return };
                let (size, now) = (self.random(90) as u64, self.clock);
                let node = self.nodes.get_mut(&at).unwrap();
                (node.fact.data.size, node.fact.data.modified) = (size, now);
                let (parent, name) = (node.parent, node.name.clone());
                self.touch(parent, &name, false);
            }
            5 => {
                let Some(at) = self.pick(kind).filter(|at| *at > 1) else {
                    return;
                };
                self.delete(at);
            }
            6 => {
                let attributes = self.random(3) as u32;
                let node = self.nodes.get_mut(&folder).unwrap();
                node.fact.data.attributes = attributes;
                let owner = self.random(4) as u32;
                self.shut(folder, Some(owner).filter(|owner| [1, 2].contains(owner)));
            }
            _ => {
                let Some(at) = self.pick(kind).filter(|at| *at > 1) else {
                    return;
                };
                self.rename(at, folder, name, taken);
            }
        }
    }

    pub fn rename(&mut self, at: Key, folder: Key, name: &str, taken: Option<Key>) {
        if taken == Some(at) || self.is_within(folder, at) {
            return;
        }
        let mut kept = name.to_owned();
        if let Some(taken) = taken {
            // Only a file goes over a file, and a folder over an empty one.
            let is_same = self.nodes[&taken].fact.is_dir == self.nodes[&at].fact.is_dir;
            if taken <= 1 || !is_same || !self.children(taken).is_empty() {
                return;
            }
            // Whatever goes over keeps the name as it was already written.
            kept = self.nodes.remove(&taken).unwrap().name;
        }
        let node = self.nodes.get_mut(&at).unwrap();
        let folder_before = std::mem::replace(&mut node.parent, folder);
        let before = std::mem::replace(&mut node.name, kept);
        let from = Spot {
            folder: folder_before,
            name: self.typed(&before).into_bytes(),
        };
        let to = Spot {
            folder,
            name: name.as_bytes().to_vec(),
        };
        self.stamp(from.folder);
        self.stamp(folder);
        self.note(Note::Renamed { from, to });
    }

    /// Another disk shows up in place of this folder, with the same creation date, as with one that does not keep it.
    pub fn turn(&mut self, at: Key) {
        let (parent, name) = (self.nodes[&at].parent, self.nodes[&at].name.clone());
        let created = self.nodes[&at].fact.data.created;
        let modified = self.nodes[&parent].fact.data.modified;
        let notes = self.notes.clone();
        self.delete(at);
        let new = self.make(parent, &name, true);
        self.nodes.get_mut(&new).unwrap().fact.data.created = created;
        for name in ["a", "b"] {
            let is_dir = self.random(2) == 0;
            self.make(new, name, is_dir);
        }
        self.nodes.get_mut(&parent).unwrap().fact.data.modified = modified;
        self.notes = notes;
        self.turned.push(new);
    }

    fn stir(&mut self) {
        if self.random(1000) < self.restless {
            self.change();
        }
    }

    fn is_shown(&self, at: Key) -> bool {
        let mut closed = self.closed.iter();
        closed.all(|closed| at == *closed || !self.is_within(at, *closed))
    }

    /// Leaves a folder to a single account, or to all of them.
    pub fn shut(&mut self, folder: Key, owner: Option<u32>) {
        let attributes = &mut self.nodes.get_mut(&folder).unwrap().fact.data.attributes;
        *attributes = *attributes & !SHUT | owner.map_or(0, |_| SHUT);
        self.owners.remove(&folder);
        self.owners.extend(owner.map(|owner| (folder, owner)));
        self.touch(folder, ".", false);
    }

    /// Whether this account can see what is in a folder. For that it has to get through all the ones above.
    fn is_open(&self, mut folder: Key, who: u32) -> bool {
        loop {
            if self.owners.get(&folder).is_some_and(|owner| *owner != who) {
                return false;
            }
            if folder == ROOT {
                return true;
            }
            folder = self.nodes[&folder].parent;
        }
    }

    /// What the system would answer to this account.
    pub fn can_open(&self, path: &[u8], who: u32) -> bool {
        self.at(path)
            .is_some_and(|folder| self.is_open(folder, who))
    }

    /// The paths this account may know exist, or all of them.
    pub fn seen_by(&self, who: Option<u32>) -> Vec<String> {
        let shown = self.nodes.iter().filter(|(at, _)| self.is_shown(**at));
        let seen = shown.filter(|(_, node)| who.is_none_or(|who| self.is_open(node.parent, who)));
        let mut paths: Vec<String> = seen.map(|(at, _)| self.path_of(*at).unwrap()).collect();
        paths.sort();
        paths
    }

    pub fn close(&mut self, folder: Key) {
        self.closed.push(folder);
    }

    /// Where the disks are, and which ones go into the search.
    pub fn mounted(&self) -> Vec<(Vec<u8>, bool)> {
        let disks = self.disks.iter();
        let about = |at: &Key| Some((self.path_of(*at)?.into_bytes(), !self.closed.contains(at)));
        disks.filter_map(about).collect()
    }

    pub fn leave_out(&mut self, points: &[Vec<u8>]) {
        let before = self.mounted();
        self.closed.retain(|at| !self.disks.contains(at));
        for at in self.disks.clone() {
            let path = self.path_of(at).unwrap_or_default().into_bytes();
            let is_in = !points.contains(&path);
            if !is_in {
                self.closed.push(at);
            }
            if !before.contains(&(path, is_in)) {
                self.turned.push(at);
            }
        }
    }

    fn size(&self, at: Key) -> u64 {
        let own = self.nodes[&at].fact.data.size;
        let inside = self.children(at).into_iter();
        let inside = inside.filter(|at| self.is_shown(*at));
        own + inside.map(|at| self.size(at)).sum::<u64>()
    }

    /// What an empty search needs to show.
    pub fn rows(&self) -> Vec<(String, bool, Data)> {
        let shown = self.nodes.iter().filter(|(at, _)| self.is_shown(**at));
        let row = |(at, node): (&Key, &Node)| {
            let mut data = node.fact.data;
            data.size = self.size(*at);
            if *at == 1 {
                // No notification comes from what is left out, and this date changes with what is in there.
                data.modified = 0;
            }
            (self.path_of(*at).unwrap(), node.fact.is_dir, data)
        };
        let mut rows: Vec<_> = shown.map(row).collect();
        rows.sort_by(|a, b| a.0.cmp(&b.0));
        rows
    }
}

impl Disk for World {
    fn path(&mut self, folder: Key) -> Option<Vec<u8>> {
        self.stir();
        let mut path = self.path_of(folder)?;
        if self.is_loose && (self.clock as usize + folder).is_multiple_of(3) {
            // Someone got to the folder by writing the path another way, and the system kept it that way.
            path = path.replace("a", "A").replace("forA", OUTSIDE);
        }
        Some(if path.is_empty() {
            vec![BYTE]
        } else {
            path.into_bytes()
        })
    }

    fn stat(&mut self, path: &[u8]) -> io::Result<Option<Fact>> {
        self.stir();
        Ok(self.at(path).map(|at| self.nodes[&at].fact))
    }

    fn list(&mut self, path: &[u8]) -> io::Result<(Fact, Listing)> {
        self.stir();
        self.listed += 1;
        let folder = self.at(path).filter(|at| self.nodes[at].fact.is_dir);
        let folder = folder.ok_or(io::ErrorKind::NotFound)?;
        let mut out = Listing::default();
        if self.is_shown(folder) && !self.closed.contains(&folder) {
            for at in self.children(folder) {
                let node = &self.nodes[&at];
                out.push(crate::listing::Item {
                    parent: 0,
                    is_dir: node.fact.is_dir,
                    data: node.fact.data,
                    name: node.name.as_bytes(),
                });
            }
        }
        Ok((self.nodes[&folder].fact, out))
    }

    fn spelled(&mut self, path: &[u8]) -> io::Result<Option<(Fact, HashSet<Vec<u8>>)>> {
        if !self.is_loose {
            return Ok(None);
        }
        let (own, read) = self.list(path)?;
        Ok(Some((
            own,
            read.items().map(|item| item.name.to_vec()).collect(),
        )))
    }

    fn is_left_out(&self, path: &[u8]) -> bool {
        let mut closed = self.closed.iter().filter_map(|at| self.path_of(*at));
        closed.any(|closed| path.starts_with(format!("{closed}{SLASH}").as_bytes()))
    }
}

/// Whoever walks the disk from outside, with the reads arriving after they are done.
struct Walk {
    work: Vec<(u32, Vec<u8>)>,
    next: u32,
    chunks: VecDeque<Chunk>,
}

impl Walk {
    fn new(path: Vec<u8>) -> Self {
        Self {
            work: vec![(0, path)],
            next: 1,
            chunks: VecDeque::new(),
        }
    }

    fn step(&mut self, world: &mut World) -> bool {
        if self.work.is_empty() {
            return false;
        }
        let at = world.random(self.work.len());
        let (number, path) = self.work.swap_remove(at);
        let first = self.next;
        let read = world.list(&path).ok();
        let items = read.iter().flat_map(|read| read.1.items());
        for item in items.filter(|item| item.is_dir) {
            self.work.push((self.next, join(&path, item.name)));
            self.next += 1;
        }
        let chunk = Chunk {
            number,
            first,
            path,
            read,
        };
        self.chunks.push_back(chunk);
        true
    }
}

fn all(world: &mut World) -> Vec<Chunk> {
    let mut walk = Walk::new(vec![BYTE]);
    while walk.step(world) {}
    walk.chunks.into()
}

pub fn rows(catalog: &Catalog) -> Vec<(String, bool, Data)> {
    let row = |item: u32| {
        let path = String::from_utf8(catalog.path(item)).unwrap();
        let is_outside = path == format!("{SLASH}{OUTSIDE}");
        let facts = catalog.facts(item);
        let data = Data {
            seen: 0,
            modified: if is_outside { 0 } else { facts.modified },
            ..facts
        };
        (path, catalog.is_dir(item), data)
    };
    let hits = catalog.search(&Query::parse(""));
    let mut rows: Vec<_> = hits.page(0..usize::MAX).into_iter().map(row).collect();
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    rows
}

/// What plays the part of the service: the catalog, the queue and the read in progress.
struct Service {
    catalog: Option<Catalog>,
    trail: Trail,
    walk: Option<Walk>,
    index: std::path::PathBuf,
}

impl Service {
    fn new(world: &mut World) -> Self {
        let mut service = Self {
            catalog: None,
            trail: Trail::default(),
            walk: None,
            index: temp_index(),
        };
        service.scan(world);
        service
    }

    /// Reads everything again. What changes during the read stays in the queue.
    fn scan(&mut self, world: &mut World) {
        world.notes.clear();
        (self.catalog, self.walk) = (None, None);
        self.open(all(world));
    }

    fn open(&mut self, chunks: Vec<Chunk>) {
        let unread = build(chunks, VolumeInfo::default(), &self.index).unwrap();
        let catalog = Catalog::open(&self.index).unwrap();
        self.trail = Trail::default();
        self.trail.doubt(&catalog, &unread);
        self.catalog = Some(catalog);
    }

    /// Saves the index, which changes the numbering.
    fn merge(&mut self) {
        let catalog = self.catalog.take().unwrap();
        let left = self.trail.leave(&catalog);
        self.walk = None;
        let catalog = self.catalog.insert(catalog.merge(&self.index).unwrap());
        for path in left {
            assert!(self.trail.want(catalog, &path));
        }
    }

    fn catalog(&mut self) -> &mut Catalog {
        self.catalog.as_mut().unwrap()
    }

    fn take(&mut self, world: &mut World, count: usize) {
        let count = count.min(world.notes.len());
        let notes: Vec<Note> = world.notes.drain(..count).collect();
        let catalog = self.catalog.as_mut().unwrap();
        self.trail.take(catalog, world, &notes, 5).unwrap();
    }

    fn visit(&mut self, world: &mut World) {
        let catalog = self.catalog.as_mut().unwrap();
        for at in std::mem::take(&mut world.turned) {
            if let Some(path) = world.path_of(at) {
                let path = path.as_bytes();
                self.trail.visit(catalog, world, path, 5).unwrap();
            }
        }
    }

    fn read_new(&mut self, world: &mut World) {
        let (catalog, now) = (self.catalog.as_mut().unwrap(), Instant::now());
        self.trail.read_new(catalog, world, now, 5);
    }

    fn start_over(&mut self) {
        self.trail.forget();
        self.walk = None;
        self.trail.want(self.catalog.as_ref().unwrap(), &[BYTE]);
    }

    /// One step of the comparison. `false` if there is none and none is needed.
    fn audit(&mut self, world: &mut World) -> bool {
        let catalog = self.catalog.as_mut().unwrap();
        let Some(walk) = &mut self.walk else {
            let Some(path) = self.trail.start_audit(catalog, world, 5) else {
                return false;
            };
            self.walk = Some(Walk::new(path));
            return true;
        };
        if world.random(2) == 0 {
            walk.step(world);
        } else if let Some(chunk) = walk.chunks.pop_front() {
            self.trail.check(catalog, world, &chunk, 5).unwrap();
        } else if walk.work.is_empty() {
            self.walk = None;
            self.trail.end_audit();
        }
        true
    }

    /// Brings everything up to date with the disk standing still, and checks.
    fn finish(&mut self, world: &mut World, context: &str) {
        let restless = std::mem::take(&mut world.restless);
        self.visit(world);
        while !world.notes.is_empty() || self.trail.is_behind() {
            self.read_new(world);
            self.take(world, usize::MAX);
        }
        while self.audit(world) {}
        assert!(!self.trail.is_behind());
        assert_eq!(rows(self.catalog()), world.rows(), "{context}");
        for folder in self.trail.diary.folders() {
            let path = String::from_utf8_lossy(folder);
            let catalog = self.catalog.as_ref().unwrap();
            let is_known = catalog.folder_of(folder).is_some();
            assert!(is_known, "{context}: still speaks of {path}");
        }
        world.restless = restless;
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        self.catalog = None;
        _ = std::fs::remove_file(&self.index);
    }
}

#[test]
fn catalog_follows_the_notifications() {
    // To run overnight with others, `SEEDS=1000-90000`.
    let seeds = std::env::var("SEEDS").map_or(1..401, |all| {
        let (from, to) = all.split_once('-').unwrap();
        from.parse().unwrap()..to.parse().unwrap()
    });
    for seed in seeds {
        let mut world = World::new(seed);
        world.is_loose = seed % 4 == 3;
        for _ in 0..30 {
            world.change();
        }
        let restless = [0, 20, 200][seed as usize % 3];
        world.restless = restless;
        let mut service = Service::new(&mut world);
        service.finish(&mut world, &format!("{seed}, recém-lido"));
        for round in 0..12 {
            for _ in 0..world.random(12) {
                world.change();
                match world.random(12) {
                    0..3 => {
                        let count = world.random(6);
                        service.take(&mut world, count);
                    }
                    3..5 => service.read_new(&mut world),
                    5..9 => _ = service.audit(&mut world),
                    9 if world.random(3) == 0 => {
                        let catalog = service.catalog.as_ref().unwrap();
                        service.trail.want(catalog, &[BYTE]);
                    }
                    // The queue was lost, and only a full read tells what was in it.
                    10 if world.random(4) == 0 => {
                        world.notes.clear();
                        service.start_over();
                    }
                    11 => match world.random(8) {
                        0..3 => service.merge(),
                        3 => service.scan(&mut world),
                        4 => {
                            if let Some(at) = world.pick(true).filter(|at| *at > 1) {
                                world.turn(at);
                            }
                        }
                        _ => service.visit(&mut world),
                    },
                    _ => {}
                }
            }
            if round % 3 == 2 {
                service.finish(&mut world, &format!("{seed}, round {round}"));
            }
        }
    }
}

fn found(catalog: &Catalog, path: &str) -> Option<u32> {
    let path = path.replace('/', &SLASH.to_string());
    let hits = catalog.search(&Query::parse(""));
    let mut items = hits.page(0..usize::MAX).into_iter();
    items.find(|item| catalog.path(*item) == path.as_bytes())
}

/// On a FAT USB stick, renaming `foto` to `Foto` left both in the search, because the disk answers that there is still a `foto`.
#[test]
fn case_insensitive_disk_leaves_no_repeated_name() {
    let mut world = World::new(7);
    world.is_loose = true;
    let photo = world.make(ROOT, "foto", false);
    let folder = world.make(ROOT, "pasta", true);
    world.make(folder, "b", false);
    let mut service = Service::new(&mut world);
    world.rename(photo, ROOT, "meio", None);
    world.rename(photo, ROOT, "Foto", None);
    service.finish(&mut world, "troca de maiúsculas");
    // Whoever deletes from the terminal may have typed it differently.
    let spot = Spot {
        folder: ROOT,
        name: b"FOTO".to_vec(),
    };
    world.delete(photo);
    world.notes = vec![Note::Touched {
        spot,
        is_other: true,
    }];
    service.finish(&mut world, "apagado com outro nome");
    assert_eq!(found(service.catalog(), "/Foto"), None);
}

/// Rereading a huge folder on every rename would be heavy on the disk and lose what is selected in the window.
#[test]
fn renamed_folder_is_not_read_again() {
    let mut world = World::new(1);
    let old = world.make(ROOT, "antes", true);
    let inside = world.make(old, "dentro", true);
    world.make(inside, "x", false);
    let other = world.make(ROOT, "outra", true);
    let mut service = Service::new(&mut world);
    let version = service.catalog().version();
    let item = found(service.catalog(), "/antes").unwrap();
    let file = found(service.catalog(), "/antes/dentro/x").unwrap();
    world.listed = 0;
    world.touch(inside, "x", false);
    world.rename(old, other, "depois", None);
    world.touch(old, "nada", true);
    service.finish(&mut world, "trocou de nome");
    assert_eq!(world.listed, 0);
    let catalog = service.catalog();
    let new = found(catalog, "/outra/depois").unwrap();
    let renamed: Vec<_> = catalog.renamed_since(version).collect();
    assert_eq!(renamed, [(item, new)]);
    assert_eq!(found(catalog, "/outra/depois/dentro/x"), Some(file));
    // Back where it was, and now it is already among the recent ones.
    world.rename(old, ROOT, "antes", None);
    service.finish(&mut world, "voltou");
    assert_eq!(world.listed, 0);
    assert_eq!(found(service.catalog(), "/antes"), Some(new));
}

/// Many editors save to another file and put it in place of the old one. To whoever has it selected in the window, it is still the same.
#[test]
fn file_saved_over_stays_the_same() {
    let mut world = World::new(1);
    let old = world.make(ROOT, "carta.txt", false);
    let mut service = Service::new(&mut world);
    let version = service.catalog().version();
    let item = found(service.catalog(), "/carta.txt").unwrap();
    for _ in 0..3 {
        let new = world.make(ROOT, "carta.tmp", false);
        let taken = world.child(ROOT, b"carta.txt");
        world.rename(new, ROOT, "carta.txt", taken);
        service.finish(&mut world, "salvou");
    }
    assert!(!world.nodes.contains_key(&old));
    let catalog = service.catalog();
    assert_eq!(found(catalog, "/carta.txt"), Some(item));
    assert!(catalog.is_same(item, version));
}

/// A folder deleted in one go may arrive as a single notification, and what was in it does not stay in the search.
#[test]
fn deleting_a_folder_takes_what_was_in_it() {
    let mut world = World::new(1);
    let top = world.make(ROOT, "obra", true);
    let mut service = Service::new(&mut world);
    let deep = world.make(top, "nova", true);
    world.make(deep, "a", false);
    service.finish(&mut world, "criou");
    world.make(deep, "b", true);
    world.delete(top);
    world.notes.retain(|note| match note {
        Note::Touched { spot, .. } => spot.folder == ROOT,
        Note::Renamed { .. } => true,
    });
    service.finish(&mut world, "apagou");
    assert_eq!(rows(service.catalog()).len(), 2);
}

/// Whoever reads the root sees a folder with one name, and by the time it is the folder's turn to be read the name already belongs to another.
#[test]
fn name_passing_to_another_folder_during_first_read() {
    let mut world = World::new(1);
    let old = world.make(ROOT, "obra", true);
    world.make(old, "antiga", false);
    let new = world.make(ROOT, "nova", true);
    world.make(new, "atual", false);
    world.notes.clear();
    let mut walk = Walk::new(vec![BYTE]);
    walk.step(&mut world);
    world.rename(old, ROOT, "guardada", None);
    world.rename(new, ROOT, "obra", None);
    while walk.step(&mut world) {}
    world.rename(new, ROOT, "pronta", None);
    let mut service = Service {
        catalog: None,
        trail: Trail::default(),
        walk: None,
        index: temp_index(),
    };
    service.open(walk.chunks.into());
    service.finish(&mut world, "trocou de nome");
}
