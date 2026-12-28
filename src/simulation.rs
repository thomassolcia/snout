//! Disco de mentira para testar o motor inteiro: varredura, busca, ordenação, diário e fusão.
//!
//! O disco muda ao acaso (com sementes fixas) e o catálogo acompanha em pedaços, quase sempre consultando um estado mais novo que a linha do diário em mãos, como acontece no Windows. O resultado é comparado com uma listagem direta do disco.

use crate::build::{Builder, EPOCH, Entry};
use crate::catalog::{Catalog, State};
use crate::fold::{cmp_names, folded};
use crate::index::VolumeInfo;
use crate::journal::{
    Change, DATA_EXTEND, FILE_CREATE, FILE_DELETE, HARD_LINK_CHANGE, RENAME_NEW_NAME,
    RENAME_OLD_NAME,
};
use crate::mft::fake;
use crate::scan::Scanner;
use crate::search::{Order, Query};
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering as Atomic};

const ROOT: u32 = 5;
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
            clock: EPOCH + 1000,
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
            self.clock += 1;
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
        let size = if is_dir { 0 } else { self.random(5000) as u64 };
        self.clock += 1;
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
        self.clock += 1;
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
        let (old_parent, old_name) = self.nodes[&record].links[at].clone();
        self.log(record, old_parent, &old_name, RENAME_OLD_NAME);
        self.nodes.get_mut(&record).unwrap().links[at] = (parent, name.clone());
        self.log(record, parent, &name, RENAME_NEW_NAME);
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
    std::env::temp_dir().join(format!("achei-teste-{}-{n}.achei", std::process::id()))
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

fn check(catalog: &Catalog, disks: &[Disk], context: &str) {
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
        for order in [Order::Name, Order::Path, Order::Size, Order::Modified] {
            let rows: Vec<Row> = catalog
                .sorted(&hits, order)
                .into_iter()
                .map(|i| row(catalog, i))
                .collect();
            let in_order = rows.is_sorted_by(|a, b| {
                let (left, right) = (split(&a.0), split(&b.0));
                match order {
                    Order::Name => cmp_names(left.1.as_bytes(), right.1.as_bytes()).is_le(),
                    Order::Path => cmp_folders(&left.0, &right.0)
                        .then_with(|| cmp_names(left.1.as_bytes(), right.1.as_bytes()))
                        .is_le(),
                    Order::Size => a.2 <= b.2,
                    Order::Modified => a.3 <= b.3,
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
    check(&catalog, &disks, &format!("semente {seed}, recém-montado"));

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
            check(&catalog, &disks, &format!("semente {seed}, passo {step}"));
            if step % 50 == 49 {
                catalog = catalog.merge(&path).unwrap();
                assert_eq!(catalog.pending(), 0);
                check(
                    &catalog,
                    &disks,
                    &format!("semente {seed}, passo {step}, após fusão"),
                );
            }
        }
    }
    drop(catalog);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn catalogo_acompanha_o_disco() {
    // Para uma varredura longa: ACHEI_SEMENTES=1000 cargo test --release
    let count = std::env::var("ACHEI_SEMENTES").map_or(12, |n| n.parse().unwrap());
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
