//! Disco de mentira para testar o motor inteiro: varredura, busca, ordenação, diário e fusão.
//!
//! O disco muda ao acaso (com sementes fixas) e o catálogo acompanha em pedaços, quase sempre consultando um estado mais novo que a linha do diário em mãos, como acontece no Windows. O resultado é comparado com uma listagem direta do disco.

use crate::build::{Builder, EPOCH, Entry};
use crate::calendar::{self, Calendar, Day, Habits};
use crate::catalog::{Catalog, Fresh, State};
#[cfg(windows)]
use crate::chosen::{Chosen, Selection};
use crate::fold::{cmp_names, folded};
use crate::index::VolumeInfo;
use crate::journal::{
    Change, DATA_EXTEND, FILE_CREATE, FILE_DELETE, HARD_LINK_CHANGE, RENAME_NEW_NAME,
    RENAME_OLD_NAME,
};
use crate::kind::{Kind, extension};
use crate::listing::{self, Listing};
use crate::local::divide;
use crate::mft::fake;
use crate::protocol::{
    Ask, Keep, MAX_REPLY, Reply, Request, Results, Search, read_message, write_message,
};
use crate::scan::Scanner;
use crate::search::{Hits, Order, Query};
use crate::server::{Caller, Engine, Source, Turn};
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering as Atomic};
use std::sync::{Arc, Mutex};
#[cfg(windows)]
use std::time::{Duration, Instant};

const ROOT: u32 = 5;
/// 31/12/2023. Cada mudança no disco anda quase três horas, para a busca por data ter dias e meses diferentes.
const START: u64 = EPOCH + 1_704_000_000;
const TICK: u64 = 10_007;
/// Pasta interna do NTFS para onde vai o que foi apagado com alguém ainda usando.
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

struct Node {
    sequence: u16,
    is_dir: bool,
    size: u64,
    modified: u64,
    links: Vec<(u32, String)>,
}

struct Disk {
    label: &'static str,
    nodes: BTreeMap<u32, Node>,
    sequences: HashMap<u32, u16>,
    journal: Vec<Change>,
    seed: u64,
    clock: u64,
}

type Row = (String, bool, u64, u32);

impl Disk {
    fn new(label: &'static str, seed: u64) -> Self {
        let root = Node {
            sequence: 5,
            is_dir: true,
            size: 0,
            modified: EPOCH + 1,
            links: vec![(ROOT, ".".into())],
        };
        let mut disk = Self {
            label,
            nodes: BTreeMap::from([(ROOT, root)]),
            sequences: HashMap::new(),
            journal: Vec::new(),
            seed: seed * 2 + 1,
            clock: START,
        };
        for _ in 0..60 {
            disk.create();
        }
        disk
    }

    fn random(&mut self, limit: usize) -> usize {
        self.seed = self
            .seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.seed >> 33) % limit as u64) as usize
    }

    /// Criar, renomear ou apagar muda a data da pasta, mas o diário não traz linha nenhuma sobre ela.
    fn log(&mut self, record: u32, parent: u32, name: &str, reason: u32) {
        if reason != DATA_EXTEND {
            self.clock += TICK;
            let clock = self.clock;
            if let Some(folder) = self.nodes.get_mut(&parent) {
                folder.modified = clock;
            }
        }
        let node = &self.nodes[&record];
        self.journal.push(Change {
            record,
            sequence: node.sequence,
            parent,
            reason,
            is_dir: node.is_dir,
            name: name.as_bytes().to_vec(),
        });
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
        // O NTFS reaproveita o menor registro livre, e é isso que confunde quem não olha a sequência.
        let record = (24..).find(|r| !self.nodes.contains_key(r)).unwrap();
        let sequence = self.sequences.entry(record).or_insert(0);
        *sequence += 1;
        let sequence = *sequence;
        let is_dir = self.random(3) == 0;
        // Um tamanho que se repete bastante, para haver arquivos iguais em pastas diferentes.
        let size = match self.random(5000) as u64 {
            _ if is_dir => 0,
            size if size % 4 == 0 => 1234,
            size => size,
        };
        self.clock += TICK;
        let links = vec![(parent, name.clone())];
        self.nodes.insert(
            record,
            Node {
                sequence,
                is_dir,
                size,
                modified: self.clock,
                links,
            },
        );
        self.log(record, parent, &name, FILE_CREATE);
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

    /// Salvamento seguro de editores: grava ao lado, tira o original do caminho e põe o novo no lugar.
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

    /// Apagar com o arquivo ainda aberto: ele sai da pasta na hora, mas o registro só some depois.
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
        match self.random(12) {
            0..3 => self.create(),
            3 => self.write(),
            4..6 => self.rename(),
            6 => self.safe_save(),
            7 => self.hard_link(),
            8 => self.delete_in_use(),
            9 => self.close(),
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
            size: node.size,
            modified: node.modified,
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
                rows.push((path, node.is_dir, node.size, (node.modified - EPOCH) as u32));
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

    /// O que uma leitura pasta por pasta traria.
    fn listing(&self) -> Listing {
        let mut out = Listing::default();
        let item = |parent, name, node: &'_ Node| listing::Item {
            parent,
            is_dir: node.is_dir,
            size: node.size,
            modified: (node.modified - EPOCH) as u32,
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

    /// Um índice só com este disco, lido desse jeito.
    fn fresh(&self) -> Fresh {
        Fresh::of(&self.listing(), temp_index(), VolumeInfo::default()).unwrap()
    }

    /// Registros como estariam no disco, com hard links extras num registro de continuação.
    fn scan(&self, builder: &mut Builder, volume: u8) {
        let mut scanner = Scanner::new(builder, volume, self.label, 100);
        // Os arquivos internos do NTFS estão na MFT como os outros e não podem aparecer.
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
            let mut main = fake::Builder::new(node.is_dir, 0)
                .sequence(node.sequence)
                .modified(node.modified * 10_000_000)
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
            // A continuação pode vir antes ou depois do registro principal.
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

fn temp_index() -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let n = NEXT.fetch_add(1, Atomic::Relaxed);
    let path = std::env::temp_dir().join(format!("snout-teste-{}-{n}.snout", std::process::id()));
    // O Windows reaproveita os números de processo, e uma rodada que falhou não apaga o que criou.
    _ = std::fs::remove_file(&path);
    path
}

fn row(catalog: &Catalog, item: u32) -> Row {
    let (size, modified) = catalog.data(item);
    let path = String::from_utf8(catalog.path(item)).unwrap();
    (path, catalog.is_dir(item), size, modified)
}

/// Pasta e nome de um caminho, para conferir a ordem.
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

/// Quinta-feira, 01/02/2024, num fuso sem diferença nenhuma.
fn thursday() -> Calendar {
    let today = calendar::day(2024, 2, 1).unwrap();
    Calendar::fixed(today, Habits::default(), |t| (t / 86_400) as Day)
}

fn check_limits(catalog: &Catalog, expected: &[Row], context: &str) {
    let day = |r: &Row| calendar::date((r.3 / 86_400) as Day);
    let has = |r: &Row, term: &str| {
        let name = folded(split(&r.0).1.as_bytes());
        name.windows(term.len()).any(|w| w == term.as_bytes())
    };
    type Rule<'a> = &'a dyn Fn(&Row) -> bool;
    let queries: [(&str, Rule); 16] = [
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
    ];
    for (text, rule) in queries {
        for kind in [None, Some(Kind::Folder), Some(Kind::Picture)] {
            let hits = catalog.search(&Query::read(text, &thursday()).only(kind));
            let items = hits.page(0..hits.len()).into_iter();
            let mut found: Vec<Row> = items.map(|i| row(catalog, i)).collect();
            found.sort();
            let is_kind = |r: &Row| kind.is_none_or(|kind| group(r).0 == kind);
            let wanted = expected.iter().filter(|r| is_kind(r) && rule(r));
            assert!(found.iter().eq(wanted), "{context}, busca {text}, {kind:?}");
            assert_eq!(
                catalog.space(&hits),
                space_by_hand(catalog, &hits),
                "{text}"
            );
        }
    }
}

/// Um nome inteiro com `*` e `?`, letra por letra.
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

/// Pastas e nome no fim de um caminho, cada parte por inteiro.
fn ends_like(path: &[&str], parts: &[&str]) -> bool {
    let tail = path.len().checked_sub(parts.len()).map(|at| &path[at..]);
    tail.is_some_and(|tail| parts.iter().zip(tail).all(|(p, name)| is_like(p, name)))
}

/// Buscas montadas ao acaso com `|`, `!`, curingas e extensões, contra a conferência direta de cada termo.
fn check_mixed(catalog: &Catalog, expected: &[Row], context: &str) {
    type Rule = fn(&Row, &[&str], &str) -> bool;
    let terms: [(&str, Rule); 27] = [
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
    ];
    let rows: Vec<(&Row, String)> = expected
        .iter()
        .map(|r| (r, String::from_utf8(folded(r.0.as_bytes())).unwrap()))
        .collect();
    let mut dice = Disk::new("X:", expected.len() as u64 * 31 + catalog.pending() as u64);
    for round in 0..terms.len() + 40 {
        // Cada termo sozinho uma vez, e depois até três exigências com até três opções.
        let mut needs: Vec<Vec<(usize, bool)>> = Vec::new();
        if round < terms.len() {
            needs.push(vec![(round, false)]);
        } else {
            for _ in 0..1 + dice.random(3) {
                let count = 1 + dice.random(3);
                let one = |_| (dice.random(terms.len()), dice.random(3) == 0);
                needs.push((0..count).map(one).collect());
            }
        }
        let show = |(at, is_not): &(usize, bool)| {
            format!("{}{}", if *is_not { "!" } else { "" }, terms[*at].0)
        };
        let joined = |need: &Vec<_>| need.iter().map(show).collect::<Vec<_>>().join(" | ");
        let text = needs.iter().map(joined).collect::<Vec<_>>().join(" ");
        let kind = [None, None, Some(Kind::Folder), Some(Kind::Picture)][round % 4];
        let wanted = rows.iter().filter(|(r, path)| {
            let parts: Vec<&str> = path.split('\\').collect();
            let name = parts[parts.len() - 1];
            let holds = |(at, is_not): &(usize, bool)| terms[*at].1(r, &parts, name) != *is_not;
            kind.is_none_or(|kind| group(r).0 == kind)
                && needs.iter().all(|need| need.iter().any(holds))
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
            "{context}, busca {text}, {kind:?}: a mais {extra:?}, faltando {missing:?}"
        );
        assert_eq!(
            catalog.space(&hits),
            space_by_hand(catalog, &hits),
            "{text}"
        );
    }
}

/// Algumas pastas do disco, um disco inteiro e coisas que não são pasta nenhuma.
fn some_folders(expected: &[Row], seed: usize) -> Vec<Vec<String>> {
    let folders: Vec<&Row> = expected.iter().filter(|r| r.1).collect();
    let folder = |at: usize| folders[(seed + at * 7) % folders.len()].0.clone();
    // Um arquivo sem pasta de mesmo nome ao lado, nem com outras maiúsculas: essa seria achada no lugar dele.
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
        // Um arquivo ou um caminho que não existe não tiram nada.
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
            let some = catalog.search(&Query::parse(text).without(&without));
            let found: Vec<Row> = some
                .page(0..some.len())
                .into_iter()
                .map(|i| row(catalog, i))
                .collect();
            assert_eq!(found, wanted, "{context}, busca {text} sem {without:?}");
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

/// O espaço dos achados do jeito demorado: sobe pasta por pasta e pula o item se alguma delas também foi achada.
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
    alone.map(|item| catalog.data(*item).0).sum()
}

/// Tipo e extensão de uma linha, que é por onde as duas ordens de grupo começam.
fn group(row: &Row) -> (Kind, Vec<u8>) {
    let name = folded(split(&row.0).1.as_bytes());
    if row.1 {
        return (Kind::Folder, Vec::new());
    }
    let extension = extension(&name).to_vec();
    (Kind::of(false, &extension), extension)
}

/// Os repetidos de cada busca, contra uma contagem direta entre o que o resto dela acha. Diz quantos apareceram, para o teste saber se chegou a cobrar alguma coisa.
fn check_repeated(catalog: &Catalog, expected: &[Row], context: &str) -> usize {
    type Rule = fn(&Row, bool, bool) -> bool;
    // A linha, se há outra com o mesmo nome e se há outra com o mesmo nome e tamanho.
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
            let query = Query::read(text, &thursday()).only(kind).without(&without);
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
                "{context}, busca {text}, {kind:?} sem {without:?}: {found:#?} em vez de {wanted:#?}"
            );
        }
        count += both.values().filter(|n| **n > 1).count();
    }
    count
}

/// Confere tudo e devolve quantos grupos de repetidos havia.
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
        "{context}: a mais {extra:?}, faltando {missing:?}"
    );
    assert_eq!(found.len(), expected.len(), "{context}: item repetido");
    check_limits(catalog, &expected, context);
    check_mixed(catalog, &expected, context);
    check_without(catalog, &expected, context);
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
        assert_eq!(hits.len(), wanted.len(), "{context}, busca {text}");
        assert_eq!(
            catalog.space(&hits),
            space_by_hand(catalog, &hits),
            "{context}, espaço de {text}"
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
                "{context}, busca {text}, tipo {kind:?}"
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
                    Order::Extension => {
                        let key = |r: &Row| (!r.1, group(r).1);
                        key(a).cmp(&key(b)).then_with(by_name).is_le()
                    }
                    Order::Kind => group(a).cmp(&group(b)).then_with(by_name).is_le(),
                }
            });
            assert!(
                in_order,
                "{context}, busca {text}, ordem {order:?}: {rows:#?}"
            );
            let mut rows: Vec<&Row> = rows.iter().collect();
            rows.sort();
            assert_eq!(rows, wanted, "{context}, busca {text}, ordem {order:?}");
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
        // Parte do que já foi lido na varredura volta pelo diário, como quando o disco muda durante a leitura.
        disk.journal.drain(..30.min(disk.journal.len()));
    }
    builder.finish(&path).unwrap();
    let mut catalog = Catalog::open(&path).unwrap();
    let mut repeated = check(&catalog, &disks, &format!("semente {seed}, recém-montado"));

    for step in 0..steps {
        for (volume, disk) in disks.iter_mut().enumerate() {
            for _ in 0..disk.random(6) {
                disk.step();
            }
            let count = disk.random(disk.journal.len() + 1);
            let batch: Vec<Change> = disk.journal.drain(..count).collect();
            catalog
                .apply(volume as u8, &batch, |r| Ok(disk.state(r)))
                .unwrap();
        }
        if step % 25 == 24 {
            for (volume, disk) in disks.iter_mut().enumerate() {
                let batch = std::mem::take(&mut disk.journal);
                catalog
                    .apply(volume as u8, &batch, |r| Ok(disk.state(r)))
                    .unwrap();
            }
            repeated += check(&catalog, &disks, &format!("semente {seed}, passo {step}"));
            if step % 50 == 49 {
                catalog = catalog.merge(&path).unwrap();
                assert_eq!(catalog.pending(), 0);
                repeated += check(
                    &catalog,
                    &disks,
                    &format!("semente {seed}, passo {step}, após fusão"),
                );
            }
        }
    }
    assert!(
        repeated > 0,
        "semente {seed}: nenhum repetido para conferir"
    );
    drop(catalog);
    std::fs::remove_file(path).unwrap();
}

/// Um disco com diário e outro sem, que entra e sai do índice enquanto os dois mudam.
fn run_walked(seed: u64) {
    let mut disks = vec![Disk::new("C:", seed), Disk::new("E:", seed + 1000)];
    let path = temp_index();
    let mut builder = Builder::default();
    disks[0].scan(&mut builder, 0);
    disks[0].journal.clear();
    builder.finish(&path).unwrap();
    let mut catalog = Catalog::open(&path).unwrap();
    for step in 0..60 {
        let context = format!("semente {seed}, passo {step}");
        // O primeiro disco fica com mudanças em memória, que a troca não pode perder.
        for disk in &mut disks {
            for _ in 0..disk.random(12) {
                disk.step();
            }
        }
        let batch = std::mem::take(&mut disks[0].journal);
        let state = |r| Ok(disks[0].state(r));
        catalog.apply(0, &batch, state).unwrap();
        if step % 20 == 0 {
            let fresh = disks[1].fresh();
            catalog = catalog.join(&[0], fresh.catalog(), &path).unwrap();
            assert_eq!(catalog.pending(), 0);
        } else {
            catalog.refresh(1, &disks[1].listing());
        }
        if step % 10 == 0 {
            check(&catalog, &disks, &context);
        }
        if step % 20 == 13 {
            catalog = catalog.merge(&path).unwrap();
        }
        // Sem novidade no disco, nada muda para quem está com a lista na tela.
        let version = catalog.version();
        catalog.refresh(1, &disks[1].listing());
        assert_eq!(catalog.version(), version, "{context}");
        if step % 20 == 19 {
            catalog = catalog.join(&[0], None, &path).unwrap();
            check(&catalog, &disks[..1], &format!("{context}, sem o segundo"));
        }
    }
    drop(catalog);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn disco_sem_diario_entra_muda_e_sai() {
    std::thread::scope(|s| {
        for seed in 0..8 {
            s.spawn(move || run_walked(seed * 7919));
        }
    });
}

/// O índice do que está chegando é temporário.
#[test]
fn indice_a_parte_some_junto() {
    let path = temp_index();
    let list = Disk::new("E:", 1).listing();
    let fresh = Fresh::of(&list, path.clone(), VolumeInfo::default()).unwrap();
    let items = fresh.catalog().unwrap().view().items;
    assert_eq!(items, list.len() as usize);
    assert!(path.exists());
    drop(fresh);
    assert!(!path.exists());
}

/// Com nomes bastantes para cada thread levar um pedaço, os grupos cortados na divisa também precisam ser vistos.
#[test]
fn repetidos_na_divisa_entre_threads() {
    let path = temp_index();
    let mut builder = Builder::default();
    let file = |record: u32, size: u64| Entry {
        parent: 0,
        is_dir: record == ROOT,
        size,
        modified: 0,
        volume: 0,
        record,
    };
    builder.push(b"C:", file(ROOT, 0));
    let names = 4_000;
    for i in 0..names {
        // Três nomes diferentes que são o mesmo para a busca, e só dois com o mesmo tamanho.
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
    drop(catalog);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn catalogo_acompanha_o_disco() {
    // Para uma varredura longa: SNOUT_SEMENTES=1000 cargo test --release
    let count = std::env::var("SNOUT_SEMENTES").map_or(12, |n| n.parse().unwrap());
    std::thread::scope(|s| {
        for worker in 0..8 {
            s.spawn(move || (0..count).for_each(|i| run(worker * 100_000 + i, 150)));
        }
    });
}

/// Os discos simulados são pequenos e cabem em uma thread só. Aqui o índice é grande o bastante para a busca ser dividida.
#[test]
fn busca_dividida_entre_threads() {
    let entry = |parent, is_dir, record| Entry {
        parent,
        is_dir,
        size: record as u64 * 7919 % 100_000,
        modified: EPOCH + record as u64 * 104_729 % 50_000,
        volume: 0,
        record,
    };
    let mut builder = Builder::default();
    let mut paths = vec!["C:".to_owned()];
    let root = builder.push(b"C:", entry(0, true, ROOT));
    for i in 1..30_000u32 {
        let is_dir = i % 9 == 1;
        // O pai é sempre uma pasta já criada: a raiz ou uma das posições 1, 10, 19...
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
        // Uma pasta perto da raiz, com bastante coisa dentro, e outra dentro dela.
        let without = [
            String::from_utf8(catalog.path(catalog.parent(all_items[all_items.len() / 2])))
                .unwrap(),
            String::from_utf8(catalog.path(catalog.parent(all_items[all_items.len() / 3])))
                .unwrap(),
        ];
        let some = catalog.search(&Query::parse(text).without(&without));
        let kept = hits.page(0..hits.len()).into_iter().filter(|i| {
            let path = String::from_utf8(catalog.path(*i)).unwrap();
            !without.iter().any(|folder| is_under(&path, folder))
        });
        assert!(kept.eq(some.page(0..some.len())), "{text} sem {without:?}");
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
                .filter(|i| rule(&folded(&catalog.path(*i)), catalog.is_dir(*i)))
                .collect();
            assert_eq!(some.page(0..some.len()), wanted, "{text} {more}");
        }
        let by_kind = catalog.sorted(&hits, Order::Kind);
        assert_eq!(by_kind.len(), hits.len());
        assert!(by_kind.is_sorted_by_key(|i| group(&row(&catalog, *i))));
        let by_size = catalog.sorted(&hits, Order::Size);
        assert!(by_size.is_sorted_by_key(|i| catalog.data(*i).0));
        let by_path = catalog.sorted(&hits, Order::Path);
        assert!(by_path.is_sorted_by(|a, b| {
            let (a, b) = (catalog.path(*a), catalog.path(*b));
            let (a, b) = (String::from_utf8(a).unwrap(), String::from_utf8(b).unwrap());
            let ((a, x), (b, y)) = (split(&a), split(&b));
            cmp_folders(&a, &b)
                .then_with(|| cmp_names(x.as_bytes(), y.as_bytes()))
                .is_le()
        }));
    }
    drop(catalog);
    std::fs::remove_file(path).unwrap();
}

/// Maiúsculas não separam duas pastas no Windows, mas acentos sim. Só numa pasta usada pelo Linux podem existir as duas grafias, e aí vale a escrita igual.
#[test]
fn pasta_de_fora_e_achada_como_o_windows_acharia() {
    let entry = |parent, is_dir, record| Entry {
        parent,
        is_dir,
        size: 1,
        modified: EPOCH + 1,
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
    // Um arquivo com o nome de uma pasta que não existe.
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
        let hits = catalog.search(&Query::parse("").without(&[folder.to_owned()]));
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

/// Cada exemplo da ajuda acha o que a explicação ao lado dele promete, e só isso.
#[test]
fn exemplos_da_ajuda_acham_o_que_prometem() {
    const MB: u64 = 1 << 20;
    let today = calendar::day(2024, 12, 28).unwrap();
    let calendar = Calendar::fixed(today, Habits::default(), |t| (t / 86_400) as Day);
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
    // Na ordem da tela, as linhas do disco que cada exemplo acha. Uma pasta tem o tamanho do que há dentro dela, e as duas últimas são os próprios discos.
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
        // O índice só responde pela extensão. O texto quem confere é a peneira.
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
            // A raiz de um disco é pasta de si mesma.
            let entry = Entry {
                parent: volume as u32,
                is_dir: true,
                size: 0,
                modified: 0,
                volume: volume as u8,
                record: ROOT,
            };
            folders.insert(root.to_owned(), builder.push(root.as_bytes(), entry));
        }
        for (at, (path, size, day)) in disk.into_iter().enumerate() {
            let path = said(path);
            let (folder, name) = path.rsplit_once('\\').unwrap();
            let entry = Entry {
                parent: folders[folder],
                is_dir: size == 0,
                size,
                modified: EPOCH + day as u64 * 86_400 + 1,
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
            let hits = catalog.search(&Query::read(&divide(example, &calendar).rest, &calendar));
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

/// Quem deixou `C:\projetos` de fora continua sem ver a pasta depois de renomeá-la para `Projetos`.
#[test]
fn pasta_de_fora_segue_a_troca_de_maiusculas() {
    let mut disk = Disk::new("C:", 7);
    disk.nodes.retain(|record, _| *record == ROOT);
    disk.journal.clear();
    let add = |disk: &mut Disk, record: u32, parent: u32, name: &str, is_dir: bool| {
        let node = Node {
            sequence: 1,
            is_dir,
            size: 10,
            modified: START,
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
        let hits = catalog.search(&Query::parse("").without(&[folder.to_owned()]));
        let items = hits.page(0..hits.len()).into_iter();
        items.map(|i| row(catalog, i).0).collect::<Vec<_>>()
    };
    assert_eq!(left(&catalog, r"C:\projetos"), ["C:", r"C:\fora.txt"]);
    disk.rename_to(30, 0, ROOT, "Projetos");
    let batch = std::mem::take(&mut disk.journal);
    catalog.apply(0, &batch, |r| Ok(disk.state(r))).unwrap();
    assert_eq!(left(&catalog, r"C:\projetos"), ["C:", r"C:\fora.txt"]);
    assert_eq!(left(&catalog, r"C:\Projetos"), ["C:", r"C:\fora.txt"]);
    catalog = catalog.merge(&path).unwrap();
    assert_eq!(left(&catalog, r"C:\projetos"), ["C:", r"C:\fora.txt"]);
    drop(catalog);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn indice_truncado_ou_adulterado_e_recusado() {
    let path = temp_index();
    let mut builder = Builder::default();
    Disk::new("C:", 3).scan(&mut builder, 0);
    builder.finish(&path).unwrap();
    let good = std::fs::read(&path).unwrap();
    for len in [0, 7, 40, 600, good.len() - 8] {
        std::fs::write(&path, &good[..len]).unwrap();
        assert!(Catalog::open(&path).is_err(), "aceitou {len} bytes");
    }
    let mut other = good.clone();
    other[7] += 1;
    std::fs::write(&path, &other).unwrap();
    assert!(Catalog::open(&path).is_err(), "aceitou outra versão");
    std::fs::write(&path, &good).unwrap();
    assert!(Catalog::open(&path).is_ok());
    std::fs::remove_file(path).unwrap();
}

/// Discos simulados no lugar dos de verdade, como o serviço os enxerga.
#[derive(Clone)]
struct Disks {
    disks: Arc<Mutex<Vec<Disk>>>,
    /// Quantas leituras completas já foram pedidas.
    scans: Arc<AtomicU32>,
    /// O diário perdeu alguma coisa.
    lost: Arc<AtomicBool>,
    broken: Arc<AtomicBool>,
    /// Discos que chegam e saem.
    turns: Arc<Mutex<Vec<Turn>>>,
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
        }
    }

    /// Enche os discos, para as listas passarem de um pedaço.
    fn fill(&self) {
        for disk in self.disks.lock().unwrap().iter_mut() {
            (0..400).for_each(|_| disk.create());
        }
    }

    fn change(&self, steps: usize) {
        for disk in self.disks.lock().unwrap().iter_mut() {
            (0..steps).for_each(|_| disk.step());
        }
        // As horas são as mesmas para todos os discos do computador.
        let mut disks = self.disks.lock().unwrap();
        let latest = disks.iter().map(|disk| disk.clock).max().unwrap();
        disks.iter_mut().for_each(|disk| disk.clock = latest);
    }

    /// Os arquivos que ganharam ou perderam um hard link e ainda estão no diário por ler.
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

    /// O arquivo por trás de cada caminho: disco, registro e sequência.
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
            let batch = std::mem::take(&mut disk.journal);
            catalog.apply(volume as u8, &batch, |r| Ok(disk.state(r)))?;
        }
        Ok(true)
    }

    fn turn(&mut self, _: &Catalog) -> Option<Turn> {
        self.turns.lock().unwrap().pop()
    }

    /// Cada disco simulado tem o próprio relógio, e vale o mais atrasado.
    fn now(&self) -> u32 {
        let disks = self.disks.lock().unwrap();
        disks
            .iter()
            .map(|disk| (disk.clock - EPOCH) as u32)
            .min()
            .unwrap()
    }
}

/// Uma conversa inteira de uma pessoa com o serviço, sem o canal: os pedidos já escritos e as respostas que vierem.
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
}

fn talk(engine: &Engine<Disks>, owner: Option<u64>, asks: Vec<Ask>) -> Vec<Reply> {
    let mut asked = Vec::new();
    for ask in asks {
        let request = Request {
            ask,
            list: 0,
            first: 0,
            count: 200,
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

/// As pastas de rede são de quem as pôs na busca: foi com a permissão dela que elas foram lidas.
#[test]
fn pasta_de_rede_so_aparece_para_quem_a_pos() {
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
                size: if is_dir { 0 } else { 77 },
                modified: 9,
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
            panic!("esperava resultados");
        };
        let rows = found.rows.iter();
        let rows = rows.map(|r| String::from_utf8(r.path()).unwrap());
        rows.filter(|path| path.starts_with(r"\\"))
            .collect::<Vec<_>>()
    };

    // Sem índice ainda não há onde pôr nada.
    assert_eq!(talk(&engine, ana, vec![shared(&[folder])]), [Reply::Busy]);
    engine.tick();
    let due = |is_due| vec![Reply::Due(vec![is_due])];
    assert_eq!(talk(&engine, ana, vec![shared(&[folder])]), due(true));
    let pictures = list(&["praia.jpg", "serra.jpg", "foto.jpg"]);
    let replies = talk(&engine, ana, give(&pictures));
    assert!(replies.iter().all(|r| *r == Reply::Done), "{replies:?}");
    // Acabou de ser lida. As maiúsculas de um caminho não fazem dele outra pasta.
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

    // Nem ela mesma, quando pede só o que está neste computador.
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
            panic!("esperava resultados");
        };
        assert!(found.rows.iter().all(|row| !row.path().starts_with(br"\\")));
        assert!(found.rows.len() < 200 && found.total as usize == found.rows.len());
        // Nem pedindo a lista de antes, que não é mais a dela.
        let replies = talk(&engine, ana, vec![ask(false), ask(true), take]);
        assert_eq!(replies[2], Reply::Gone);
    }

    // Nem quem pede com outra conta nem quem não dá para saber quem é.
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

    // Uma lista estragada ou sem começo não tira a que já estava.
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

    // A leitura seguinte só acerta o que mudou, e religar o serviço não perde nada.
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
        panic!("esperava resultados");
    };
    assert_eq!(total as usize, disks.rows().len());
    drop(engine);
    std::fs::remove_file(path).unwrap();
}

/// Uma janela ligada ao serviço por um canal de verdade.
#[cfg(windows)]
struct Window {
    stream: std::fs::File,
    /// A lista da última resposta.
    list: u64,
}

#[cfg(windows)]
fn refresh() -> Ask {
    Ask::Refresh(Selection::default())
}

/// O caminho e o resto, no formato da listagem direta do disco.
#[cfg(windows)]
fn plain(r: &crate::protocol::Row) -> Row {
    let path = String::from_utf8(r.path()).unwrap();
    let path = path.trim_end_matches('\\').to_owned();
    (path, r.is_dir, r.size, r.modified)
}

#[cfg(windows)]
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

    /// Pergunta até a lista `old` dar lugar a outra, porque ela descansa um pouco antes de se refazer.
    fn renewed(&mut self, old: u64, selection: &Selection, context: &str) -> Results {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            match self.ask_in(old, Ask::Refresh(selection.clone()), 0, 7) {
                Reply::Results(results) if results.list != old => return results,
                _ => assert!(Instant::now() < deadline, "{context}: nada chegou"),
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Os itens escolhidos, em pedaços de três.
    fn take(&mut self, list: u64, chosen: &Chosen) -> Vec<Row> {
        let mut out = Vec::new();
        for first in (0..chosen.len()).step_by(3) {
            match self.ask_in(list, Ask::Take(chosen.clone()), first, 3) {
                Reply::Taken(rows) => out.extend(rows.iter().map(plain)),
                other => panic!("esperava os escolhidos e veio {other:?}"),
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

    /// Junta a lista inteira em pedaços pequenos, como quem rola a tela.
    fn all(&mut self, ask: Ask) -> Vec<Row> {
        let mut out = Vec::new();
        let mut reply = self.ask(ask, 0, 7);
        loop {
            let Reply::Results(Results {
                total, first, rows, ..
            }) = reply
            else {
                panic!("esperava resultados e veio {reply:?}");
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

#[cfg(windows)]
fn with_service(seed: u64, test: impl FnOnce(&Engine<Disks>, &Disks, &dyn Fn() -> Window)) {
    let disks = Disks::new(seed);
    let path = temp_index();
    let name = format!(r"\\.\pipe\{}", path.file_name().unwrap().to_str().unwrap());
    let engine: &'static Engine<Disks> =
        Box::leak(Box::new(Engine::new(path.clone(), disks.clone(), |_| {})));
    let mut listener = crate::pipe::Listener::new(&name).unwrap();
    std::thread::spawn(move || {
        while let Ok(mut stream) = listener.accept() {
            std::thread::spawn(move || engine.serve(&mut stream));
        }
    });
    test(engine, &disks, &|| Window {
        stream: crate::pipe::connect(&name).unwrap(),
        list: 0,
    });
    engine.stop();
    engine.run();
    std::fs::remove_file(path).ok();
}

#[cfg(windows)]
#[test]
fn janela_ve_o_disco_pelo_servico() {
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
            assert_eq!(up, down, "ordem {order:?}");
            assert!(up.len() > 7, "a busca precisa passar de uma página");
        }

        // O tipo e o espaço ocupado atravessam o canal.
        let pictures = Ask::Search(Search {
            kind: Some(Kind::Picture),
            ..Default::default()
        });
        let Reply::Results(Results { total, space, .. }) = window.ask(pictures, 0, 7) else {
            panic!("esperava resultados");
        };
        let rows = disks.rows();
        let wanted: Vec<u64> = rows
            .iter()
            .filter(|r| group(r).0 == Kind::Picture)
            .map(|r| r.2)
            .collect();
        assert!(total > 0);
        assert_eq!((total as usize, space), (wanted.len(), wanted.iter().sum()));

        // O dia e o mês são lidos do jeito de quem escreveu, e não do serviço.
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

        // Quem deixa pastas de fora é a janela, e a de outra pessoa continua vendo tudo.
        let mut found = window.all(Ask::Search(Search {
            without: vec!["c:\\".into()],
            ..Default::default()
        }));
        found.sort();
        let mut wanted = disks.rows();
        wanted.retain(|r| r.0.starts_with("D:"));
        assert_eq!(found, wanted);
        assert_eq!(open().search("", Order::Name, false).len(), rows.len());

        // Uma janela não mexe na busca da outra.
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

/// Quem exporta passa pela lista inteira, na ordem da tela, sem repetir nem pular ninguém.
#[cfg(windows)]
#[test]
fn lista_inteira_sai_em_pedacos() {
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

/// Com a numeração trocada no meio do caminho, continuar poria no arquivo itens que não são os da lista.
#[cfg(windows)]
#[test]
fn lista_que_deixa_de_existir_no_meio_e_um_erro() {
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

#[cfg(windows)]
#[test]
fn mudanca_no_disco_chega_a_janela_parada() {
    with_service(78, |engine, disks, open| {
        engine.tick();
        let mut window = open();
        window.search("", Order::Size, true);
        disks.change(40);
        // A primeira resposta pode ser "nada mudou" se vier logo depois da busca, que descansa um pouco antes de se repetir.
        let deadline = Instant::now() + Duration::from_secs(20);
        while window.ask(refresh(), 0, 7) == Reply::Same {
            assert!(Instant::now() < deadline, "a mudança nunca chegou");
            std::thread::sleep(Duration::from_millis(5));
        }
        let mut found = window.all(Ask::Rows);
        found.sort();
        assert_eq!(found, disks.rows());
    });
}

/// O pior defeito possível aqui seria a escolha passar para outro arquivo sem ninguém ver, e o "Excluir" apagar o errado.
#[cfg(windows)]
#[test]
fn escolha_segue_os_itens_com_o_disco_mudando() {
    let count = std::env::var("SNOUT_SEMENTES").map_or(6, |n| n.parse().unwrap());
    let renamed = AtomicU32::new(0);
    std::thread::scope(|s| {
        for worker in 0..4 {
            let seeds = (0..count).map(move |i| 1000 + worker * 1000 + i);
            s.spawn(|| seeds.for_each(|seed| follow_choice(seed, &renamed)));
        }
    });
    let renamed = renamed.into_inner();
    assert!(renamed > 100, "só {renamed} escolhidos trocaram de nome");
}

#[cfg(windows)]
fn follow_choice(seed: u64, renamed: &AtomicU32) {
    with_service(seed, |engine, disks, open| {
        engine.tick();
        let mut window = open();
        let mut dice = Disk::new("E:", seed);
        let mut moved = 0;
        for round in 0..60 {
            let order = Order::ALL[round % Order::ALL.len()];
            let text = ["", "a", "c:"][round % 3];
            let context = format!("semente {seed}, rodada {round}, ordem {order:?}, busca {text}");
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

            // Com o disco parado, os escolhidos são os que estão na tela, e o espaço não conta duas vezes o que está dentro de uma pasta escolhida.
            let Reply::Results(now) = window.ask(Ask::Refresh(selection.clone()), 0, 7) else {
                panic!("{context}: esperava resultados");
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
            // Ou é o mesmo arquivo, ou outro que tomou o lugar dele com o mesmo nome na mesma pasta, como faz um editor ao salvar. A pasta pode ter mudado de lugar nesse meio tempo.
            let is_right = |r: &Row| {
                let is_replaced = || place(&r.0, &owners_now).is_some_and(|p| places.contains(&p));
                files.contains(&owners_now[&r.0]) || paths.contains(r.0.as_str()) || is_replaced()
            };

            // A janela ainda não trocou de lista, e as posições dela continuam valendo.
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
                    "{context}: {} se perdeu",
                    row.0
                );
            }
            assert!(kept.len() <= chosen.len(), "{context}: a escolha cresceu");
            // Trocar de nome ou de pasta não tira ninguém da escolha. Quem ganhou ou perdeu um hard link fica de fora, porque aí não dá para dizer qual nome virou qual. E se outro arquivo já ocupou o nome antigo, é ele que fica.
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
                    "{context}: {} virou {} e se perdeu",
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
                        "{context}: {was} virou {is}"
                    );
                }
            }
            // A janela já fala da lista nova, então a antiga sai da memória e não pode ser confundida com ela.
            let same = window.ask(Ask::Refresh(results.selection.clone()), 0, 7);
            assert_eq!(same, Reply::Same, "{context}");
            let gone = window.ask_in(old, Ask::Take(selection.items.clone()), 0, 3);
            assert_eq!(gone, Reply::Gone, "{context}");
        }
        assert!(moved > 20, "a lista só mudou {moved} vezes");
    });
}

/// Renomear pelo F2 tirava o item da escolha, porque para o serviço o nome novo era outro item.
#[cfg(windows)]
#[test]
fn renomear_mantem_a_escolha() {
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
        // Na primeira vez os dois ainda estão no arquivo de índice, e nas outras já são itens recentes. Na última eles também trocam de pasta.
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

        // Quem deixa de combinar com a busca sai da lista, e da escolha também.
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

/// Gravar o índice troca a numeração dos itens, então espera um pouco por quem está escolhendo.
#[cfg(windows)]
#[test]
fn gravacao_do_indice_espera_a_escolha() {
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

        // Sem nada escolhido, a gravação acontece, e a lista antiga deixa de valer em vez de apontar para outros itens.
        window.ask(refresh(), 0, 7);
        engine.tick();
        let gone = window.ask_in(old, Ask::Take(some), 0, 3);
        assert_eq!(gone, Reply::Gone);
    });
}

/// A janela lê a pasta com a permissão de quem a abriu e manda a lista pelo canal de verdade.
#[cfg(windows)]
#[test]
fn pasta_de_rede_vai_da_janela_para_o_servico() {
    use crate::client::share;
    let name = format!("snout-rede-{}", std::process::id());
    let base = std::env::temp_dir().join(&name);
    std::fs::create_dir_all(base.join("dentro")).unwrap();
    // Nomes bastantes para a lista não caber num pedaço só.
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
        // O que mudou aparece na rodada seguinte, sem repetir o resto.
        std::fs::remove_file(base.join(format!("dentro\\7 {long}.tmp"))).unwrap();
        let start = Instant::now();
        while window.search(&inside, Order::Name, false).len() == many {
            share(&mut stream, &folders, true).unwrap();
            assert!(start.elapsed() < Duration::from_secs(30));
            std::thread::sleep(Duration::from_millis(100));
        }
        assert_eq!(window.search(&inside, Order::Name, false).len(), many - 1);

        // Uma que não abre fica como estava, e as outras seguem.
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

/// Quem escolhe os arquivos e só então encaixa o pendrive não pode perder a escolha.
#[cfg(windows)]
#[test]
fn disco_que_chega_espera_a_escolha() {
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
        // Os outros seguem em dia sem terem sido lidos de novo.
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

#[cfg(windows)]
#[test]
fn servico_se_recupera_sozinho() {
    with_service(79, |engine, disks, open| {
        engine.tick();
        let mut window = open();
        let before = window.search("", Order::Name, false).len();

        // Disco com defeito passageiro: a lista antiga continua servindo.
        disks.broken.store(true, Atomic::Relaxed);
        assert_eq!(window.search("", Order::Name, false).len(), before);
        engine.tick();
        assert_eq!(disks.scans.load(Atomic::Relaxed), 1);
        disks.broken.store(false, Atomic::Relaxed);

        // O diário já descartou parte do que faltava: só uma leitura completa resolve, e a janela é avisada enquanto isso.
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
fn servico_reaproveita_o_indice_ao_religar() {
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
    assert_eq!(disks.scans.load(Atomic::Relaxed), 1, "releu tudo à toa");

    std::fs::write(&path, b"estragado").unwrap();
    start().tick();
    assert_eq!(disks.scans.load(Atomic::Relaxed), 2);
    std::fs::remove_file(path).unwrap();
}

/// Uma janela aberta pergunta várias vezes por segundo se o índice já está pronto. Com o disco falhando, isso não pode virar uma leitura completa atrás da outra.
#[test]
fn leitura_que_falha_nao_se_repete_sem_parar() {
    let disks = Disks::new(81);
    disks.broken.store(true, Atomic::Relaxed);
    let path = temp_index();
    let engine = Engine::new(path.clone(), disks.clone(), |_| {});
    (0..20).for_each(|_| engine.tick());
    assert_eq!(disks.scans.load(Atomic::Relaxed), 1);
    assert!(!path.exists());
}

/// Espera a tela chegar ao estado pedido, contando com os avisos da thread do cliente.
#[cfg(windows)]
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
        assert!(Instant::now() < deadline, "não chegou a {what}: {view:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[cfg(windows)]
#[test]
fn escolha_da_tela_vai_e_volta_do_servico() {
    use crate::client::{Client, Status};

    let disks = Disks::new(84);
    let path = temp_index();
    let name = format!(r"\\.\pipe\{}", path.file_name().unwrap().to_str().unwrap());
    let engine = Engine::new(path.clone(), disks.clone(), |_| {});
    engine.tick();
    let mut listener = crate::pipe::Listener::new(&name).unwrap();
    std::thread::scope(|s| {
        s.spawn(|| _ = engine.serve(&mut listener.accept().unwrap()));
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

        // O disco muda e a lista é outra, mas a tela ainda mostra a antiga quando a pessoa escolhe mais um item.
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
            "{before:?} de {old:?}"
        );

        // Outra busca começa sem nada escolhido, e escolher na tela velha não vale para ela.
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

#[cfg(windows)]
#[test]
fn janela_aguenta_o_servico_cair_e_voltar() {
    use crate::client::{Client, Status};
    use crate::pipe::Listener;

    let disks = Disks::new(82);
    let path = temp_index();
    let name = format!(r"\\.\pipe\{}", path.file_name().unwrap().to_str().unwrap());
    let engine = Engine::new(path.clone(), disks.clone(), |_| {});
    let notices = Arc::new(AtomicU32::new(0));
    let count = notices.clone();
    let client = Client::start(name.clone(), move || {
        count.fetch_add(1, Atomic::Relaxed);
    });
    wait(&client, "fora do ar", |v| v.status == Status::Offline);

    let mut listener = Listener::new(&name).unwrap();
    std::thread::scope(|s| {
        // O serviço cai depois de três pedidos e volta em seguida, com a janela ainda aberta.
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
            let mut stream = listener.accept().unwrap();
            _ = engine.serve(&mut stream);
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

        // Digitar depressa: só a última busca interessa.
        let mut last = 0;
        for text in ["r", "re", "rel", ""] {
            last = client.search(Search {
                text: text.into(),
                ..Default::default()
            });
        }
        let view = wait(&client, "última busca", |v| v.serial == last);
        assert_eq!(view.total as usize, disks.rows().len());

        // A janela parada fica sabendo do que mudou no disco.
        disks.change(60);
        let total = disks.rows().len();
        assert_ne!(view.total as usize, total);
        wait(&client, "lista nova", |v| v.total as usize == total);
        assert!(notices.load(Atomic::Relaxed) >= 4);
        drop(client);
    });
    std::fs::remove_file(path).unwrap();
}

/// O que a janela diria de um arquivo depois de olhar dentro dele.
#[cfg(windows)]
fn is_wanted(path: &str) -> bool {
    path.bytes().map(u32::from).sum::<u32>() % 3 != 0
}

#[cfg(windows)]
fn places_of(rows: &[Row], from: impl IntoIterator<Item = u32>) -> Vec<u32> {
    let is_in = |at: &u32| is_wanted(&rows[*at as usize].0);
    from.into_iter().filter(is_in).collect()
}

#[cfg(windows)]
impl Window {
    /// Dita uma lista em pedaços de cinco posições.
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

    /// A lista inteira, dizendo também se ela é uma ditada.
    fn whole(&mut self) -> (Vec<Row>, bool) {
        let mut out = Vec::new();
        loop {
            let (results, is_kept) = match self.ask_in(self.list, Ask::Rows, out.len() as u32, 7) {
                Reply::Results(results) => (results, false),
                Reply::Kept(results, _) => (results, true),
                other => panic!("esperava resultados e veio {other:?}"),
            };
            assert_eq!(results.list, self.list);
            out.extend(results.rows.iter().map(plain));
            if out.len() == results.total as usize {
                return (out, is_kept);
            }
        }
    }
}

#[cfg(windows)]
#[test]
fn lista_ditada_e_uma_lista_como_as_outras() {
    with_service(91, |engine, disks, open| {
        engine.tick();
        disks.fill();
        let mut window = open();
        for (turn, order) in Order::ALL.into_iter().enumerate() {
            let descending = turn % 2 == 1;
            let context = format!("ordem {order:?}, ao contrário: {descending}");
            let all = window.search("a", order, descending);
            let base = window.list;
            let count = all.len() as u32;
            let chosen = |places: &[u32]| -> Vec<Row> {
                places.iter().map(|at| all[*at as usize].clone()).collect()
            };
            let started = window.keep(base, &[], &Keep::default());
            assert!(matches!(started, Reply::Kept(ref r, false) if r.total == 0));

            // Quem está lendo os arquivos vê a lista de antes, mesmo com a outra na tela.
            let Reply::Results(seen) = window.ask_in(base, Ask::Rows, 3, 7) else {
                panic!("{context}: a lista de onde saem as posições sumiu");
            };
            assert!(seen.rows.iter().map(plain).eq(all[3..10].iter().cloned()));

            // Fora de ordem e com repetidos, a lista sai na ordem de sempre.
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

            // Numa ordem que só a janela sabe, com quem não tem esse valor no fim.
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

/// Qualquer programa pode falar com o serviço, e o serviço é de todos.
#[cfg(windows)]
#[test]
fn posicoes_sem_sentido_nao_mudam_a_lista() {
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
        // Repetir posições sem fim encheria a memória.
        let many: Vec<u32> = (0..count).collect();
        assert_eq!(window.ask_in(base, piece(many, false), 0, 7), Reply::Done);
        assert_eq!(
            window.ask_in(base, piece(vec![0], false), 0, 7),
            Reply::Gone
        );
        assert_eq!(window.whole(), (all.clone(), false));
        // O que sobrou de uma conversa quebrada não entra na seguinte.
        let Reply::Kept(kept, _) = window.ask_in(base, piece(vec![2], true), 0, 7) else {
            panic!("esperava a lista ditada");
        };
        assert_eq!(kept.total, 1);
        // Com a lista na mão de quem ainda está lendo, o disco pode mudar à vontade.
        assert_eq!(window.ask_in(kept.list, Ask::News, 0, 7), Reply::Same);
        assert_eq!(window.ask_in(kept.list, refresh(), 0, 7), Reply::Same);
    });
}

/// Depois de cada mudança no disco, olhar só o que o serviço manda precisa dar no mesmo que olhar tudo de novo.
#[cfg(windows)]
#[test]
fn lista_ditada_acompanha_o_disco() {
    with_service(93, |engine, disks, open| {
        engine.tick();
        disks.fill();
        let mut window = open();
        let over = Keep {
            is_over: true,
            ..Default::default()
        };
        // O que há dentro de um arquivo não muda quando ele troca de nome, e muda quando outro toma o lugar dele.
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
                let context = format!("ordem {order:?}, rodada {round}");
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
                    assert!(Instant::now() < deadline, "{context}: nada chegou");
                };
                if has_news {
                    let ask = window.ask_in(window.list, Ask::News, 0, 7);
                    let Reply::News(base, total, places) = ask else {
                        panic!("{context}: não disse o que falta olhar");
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
            "olhou {looked} de novo e pulou {skipped}"
        );
    });
}

/// Numa lista só ordenada pela janela, quem chega depois aparece no fim, sem ninguém precisar olhar.
#[cfg(windows)]
#[test]
fn lista_ordenada_pela_janela_acompanha_o_disco() {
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
        // Os quarenta últimos, de trás para a frente, passam a ser os primeiros.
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
        // Um que sumiu e voltou com o mesmo nome é outro arquivo, e chega ao fim da lista como os outros.
        let still: Vec<usize> = still.filter(|at| *at < 40).collect();
        assert!(still.len() > 20 && still.is_sorted(), "{still:?}");
    });
}

/// O caminho inteiro do lado da janela: ela esconde o que o serviço achou, e outra thread diz o que aparece.
#[cfg(windows)]
#[test]
fn ajudante_filtra_a_lista_da_janela() {
    use crate::client::{Client, Status};

    let disks = Disks::new(94);
    let path = temp_index();
    let name = format!(r"\\.\pipe\{}", path.file_name().unwrap().to_str().unwrap());
    let engine: &'static Engine<Disks> =
        Box::leak(Box::new(Engine::new(path.clone(), disks.clone(), |_| {})));
    engine.tick();
    let mut listener = crate::pipe::Listener::new(&name).unwrap();
    std::thread::spawn(move || {
        while let Ok(mut stream) = listener.accept() {
            std::thread::spawn(move || engine.serve(&mut stream));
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

    // Com outra busca no campo, quem ainda estava lendo para.
    client.search(search);
    assert!(!helper.is_current());
    assert_eq!(helper.rows(view.list, 0..1), None);
    engine.stop();
    drop(client);
    std::fs::remove_file(path).ok();
}
