//! The whole Linux service, with the real engine, on top of the fake disk.

use super::*;
use crate::catalog::Fact;
use crate::changes::News;
use crate::chosen::Selection;
use crate::linux::trail::Key;
use crate::linux::trail::tests::{ROOT, World, rows};
use crate::listing::Listing;
use crate::protocol::{
    Ask, MAX_REPLY, MAX_REQUEST, Reply, Request, Search, read_message, write_message,
};
use crate::server::{Caller, Engine, Gate, Place, Sight};
use crate::simulation::temp_index;
use crate::slash::{IS_UNIX, SLASH};
use std::collections::HashSet;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};

#[derive(Clone)]
struct Fake(Arc<Mutex<World>>);

impl Fake {
    fn world(&self) -> MutexGuard<'_, World> {
        self.0.lock().unwrap()
    }
}

impl Disk for Fake {
    fn path(&mut self, folder: Key) -> Option<Vec<u8>> {
        self.world().path(folder)
    }

    fn stat(&mut self, path: &[u8]) -> io::Result<Option<Fact>> {
        self.world().stat(path)
    }

    fn list(&mut self, path: &[u8]) -> io::Result<(Fact, Listing)> {
        self.world().list(path)
    }

    fn spelled(&mut self, path: &[u8]) -> io::Result<Option<(Fact, HashSet<Vec<u8>>)>> {
        self.world().spelled(path)
    }

    fn is_left_out(&self, path: &[u8]) -> bool {
        self.world().is_left_out(path)
    }
}

impl System for Fake {
    fn turned(&mut self) -> io::Result<Vec<Vec<u8>>> {
        let mut world = self.world();
        let all = std::mem::take(&mut world.turned).into_iter();
        let paths = all.filter_map(|at| Some(world.path_of(at)?.into_bytes()));
        Ok(paths.collect())
    }

    fn silent(&self) -> Vec<Vec<u8>> {
        self.world().silent.to_vec()
    }

    fn disks(&self) -> Vec<(Vec<u8>, bool)> {
        self.world().mounted()
    }

    fn leave_out(&mut self, points: &[Vec<u8>]) {
        self.world().leave_out(points);
    }

    fn mail(&mut self, notes: &mut Vec<Note>) -> io::Result<Mail> {
        let mut world = self.world();
        if std::mem::take(&mut world.is_lost) {
            return Ok(Mail::Lost);
        }
        let count = (1 + world.random(8)).min(world.notes.len());
        notes.extend(world.notes.drain(..count));
        Ok(if count == 0 { Mail::Empty } else { Mail::Some })
    }

    fn walk(&mut self, path: Vec<u8>, _: bool) -> io::Result<Walk> {
        let disk = self.clone();
        Walk::start(path, 3, move || {
            let mut disk = disk.clone();
            move |path: &[u8]| disk.list(path)
        })
    }
}

/// The engine with the fake disk underneath. The index is removed at the end.
struct Service {
    engine: Engine<Tree<Fake>>,
    fake: Fake,
    index: PathBuf,
}

impl Service {
    fn new(world: World) -> Self {
        Self::on(Fake(Arc::new(Mutex::new(world))), temp_index())
    }

    fn on(fake: Fake, index: PathBuf) -> Self {
        let tree = Tree::new(fake.clone(), |_| ());
        let engine = Engine::new(index.clone(), tree, |text| {
            assert!(!text.starts_with("could not follow"), "{text}");
        });
        Self {
            engine,
            fake,
            index,
        }
    }

    /// Stops the disk, waits for the service to catch up with it and checks everything.
    fn finish(&self, context: &str) {
        let restless = std::mem::take(&mut self.fake.world().restless);
        self.engine.tick();
        while self.engine.is_behind() {
            self.engine.tick();
        }
        // With the disk standing still, one more query finds nothing to do.
        self.engine.tick();
        assert!(!self.engine.is_behind(), "{context}");
        let expected = self.fake.world().rows();
        self.engine
            .look(|catalog, _| assert_eq!(rows(catalog), expected, "{context}"));
        for who in [None, Some(1), Some(2)] {
            let seen = self.fake.world().seen_by(who);
            let found = self.open(who, |window| window.find(""));
            assert_eq!(found, seen, "{context}, account {who:?}");
        }
        self.fake.world().restless = restless;
    }

    /// A window of this account, or of the administrator, which stays in the same conversation while the disk changes.
    fn open<R>(&self, who: Option<u32>, using: impl FnOnce(&mut Line) -> R) -> R {
        let ((ask, asked), (tell, told)) = (channel(), channel());
        let line = |to, from| Line {
            to,
            from,
            left: Vec::new(),
        };
        let mut server = Counter {
            line: line(tell, asked),
            who,
            fake: self.fake.clone(),
        };
        std::thread::scope(|s| {
            s.spawn(move || self.engine.serve(&mut server).unwrap());
            using(&mut line(ask, told))
        })
    }

    /// Whether the window of this account, searching for `text`, is warned of what happens to the disk. The warning comes on a second conversation, as in the real window.
    fn is_warned(
        &self,
        who: Option<u32>,
        text: &str,
        patience: Duration,
        change: impl FnOnce(&mut World),
    ) -> bool {
        let ((ask, asked), (tell, told)) = (channel(), channel());
        let line = |to, from| Line {
            to,
            from,
            left: Vec::new(),
        };
        let mut server = Counter {
            line: line(tell, asked),
            who,
            fake: self.fake.clone(),
        };
        std::thread::scope(|s| {
            self.open(who, |window| {
                let search = Search {
                    text: text.into(),
                    ..Search::default()
                };
                let (list, _) = window.ask(Ask::Search(search), 0).unwrap();
                s.spawn(move || self.engine.serve(&mut server).unwrap());
                let mut listener = line(ask, told);
                assert!(matches!(
                    listener.talk(Ask::Listen, list),
                    Some(Reply::Done)
                ));
                change(&mut self.fake.world());
                self.settle();
                listener.from.recv_timeout(patience).is_ok()
            })
        })
    }

    /// Waits for the service to catch up with the disk.
    fn settle(&self) {
        self.engine.tick();
        while self.engine.is_behind() || !self.fake.world().notes.is_empty() {
            self.engine.tick();
        }
    }
}

/// One end of a channel that only exists in memory.
struct Line {
    to: Sender<Vec<u8>>,
    from: Receiver<Vec<u8>>,
    left: Vec<u8>,
}

impl Read for Line {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.left.is_empty() {
            self.left = self.from.recv().unwrap_or_default();
        }
        let len = buf.len().min(self.left.len());
        buf[..len].copy_from_slice(&self.left[..len]);
        self.left.drain(..len);
        Ok(len)
    }
}

impl Write for Line {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        // Whoever asked may already be gone.
        _ = self.to.send(buf.to_vec());
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Line {
    /// The paths of what this search finds.
    fn find(&mut self, text: &str) -> Vec<String> {
        let search = Search {
            text: text.into(),
            ..Search::default()
        };
        self.ask(Ask::Search(search), 0).unwrap().1
    }

    fn talk(&mut self, ask: Ask, list: u64) -> Option<Reply> {
        let request = Request {
            ask,
            list,
            first: 0,
            count: 1000,
        };
        let request = request.encode();
        assert!(request.len() <= MAX_REQUEST);
        write_message(self, &request).unwrap();
        let reply = read_message(self, MAX_REPLY).unwrap().unwrap();
        Reply::decode(&reply)
    }

    /// What changed last, from newest to oldest.
    fn news(&mut self, words: &str, without: &[&str]) -> Vec<String> {
        let ask = Ask::Latest {
            words: words.into(),
            without: without.iter().map(|folder| (*folder).into()).collect(),
        };
        let Some(Reply::Latest(news)) = self.talk(ask, 0) else {
            panic!("expected the changes");
        };
        let text = |raw: &[u8]| String::from_utf8(raw.to_vec()).unwrap().replace(SLASH, "/");
        let line = |news: News| {
            let old = news.before.iter();
            let old = old.map(|(name, folder)| format!(" < {}:{}", text(folder), text(name)));
            let now = format!(
                "{:?} {}:{}",
                news.event,
                text(&news.folder),
                text(&news.name)
            );
            now + &old.collect::<String>()
        };
        news.into_iter().map(line).collect()
    }

    /// The state of the disks of these folders, in this order.
    fn standing(&mut self, points: &[&str]) -> Vec<Standing> {
        let Some(Reply::Disks(disks)) = self.talk(Ask::Disks, 0) else {
            panic!("expected the disks");
        };
        assert_eq!(disks.len(), points.len());
        let of = |point: &&str| {
            let mut disks = disks.iter();
            disks.find(|disk| disk.serial == number(&point_of(point)))
        };
        points.iter().map(|p| of(p).unwrap().standing).collect()
    }

    fn alter(&mut self, alter: Alter) -> Reply {
        self.talk(Ask::Alter(alter), 0).unwrap()
    }

    /// The list's number and its paths, or nothing if the one on screen is still good.
    fn ask(&mut self, ask: Ask, list: u64) -> Option<(u64, Vec<String>)> {
        let results = match self.talk(ask, list) {
            Some(Reply::Results(results)) => results,
            Some(Reply::Same) => return None,
            other => panic!("expected results and got {other:?}"),
        };
        assert_eq!(results.total as usize, results.rows.len());
        let text = |raw: &[u8]| String::from_utf8(raw.to_vec()).unwrap();
        let path = |row: &crate::protocol::Row| match text(&row.name) {
            // The root has no name, and is inside itself.
            name if name.is_empty() => name,
            name => format!("{}{SLASH}{name}", text(&row.folder)),
        };
        let mut paths: Vec<String> = results.rows.iter().map(path).collect();
        paths.sort();
        Some((results.list, paths))
    }
}

/// The service's side, which knows who it is talking to.
struct Counter {
    line: Line,
    who: Option<u32>,
    fake: Fake,
}

impl Read for Counter {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.line.read(buf)
    }
}

impl Write for Counter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.line.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Caller for Counter {
    fn owner(&self) -> Option<u64> {
        self.who.map(u64::from)
    }

    fn is_admin(&self) -> bool {
        self.who.is_none()
    }

    fn sight(&self) -> Option<Sight> {
        let (who, fake) = (self.who, self.fake.clone());
        Some(Box::new(move |folder| {
            let world = fake.world();
            who.is_none_or(|who| world.can_open(folder.as_bytes(), who))
        }))
    }

    fn gate(&self) -> Option<Gate> {
        let (who, fake) = (self.who?, self.fake.clone());
        Some(Box::new(move |folders| {
            let world = fake.world();
            let is_open = |place: &Place| Some(world.can_open(&place.path, who));
            folders.iter().map(is_open).collect()
        }))
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        if std::thread::panicking() {
            return;
        }
        self.engine.close();
        _ = std::fs::remove_file(&self.index);
    }
}

fn busy_world(seed: u64) -> World {
    let mut world = World::new(seed);
    for _ in 0..40 {
        world.change();
    }
    world.restless = [0, 20, 200][seed as usize % 3];
    world
}

/// The warning says that the name exists, so whoever can't look in the folder can't get it either.
#[test]
fn window_is_warned_only_of_what_it_can_show() {
    let mut world = World::new(5);
    world.restless = 0;
    let shut = world.make(ROOT, "da ana", true);
    let inner = world.make(shut, "dentro", true);
    let open = world.make(ROOT, "de todos", true);
    world.shut(shut, Some(1));
    let service = Service::new(world);
    service.settle();
    let check = |text: &str, wanted: [bool; 3], change: &dyn Fn(&mut World)| {
        for (who, wanted) in [None, Some(1), Some(2)].into_iter().zip(wanted) {
            // On a busy computer the warning takes longer, and silence can't wait as much.
            let patience = Duration::from_millis(if wanted { 10_000 } else { 100 });
            let is_warned = service.is_warned(who, text, patience, change);
            assert_eq!(is_warned, wanted, "{text}, account {who:?}");
        }
    };
    let make = |folder: Key, name: &'static str| {
        move |world: &mut World| {
            world.make(folder, name, false);
        }
    };
    check("praia", [true; 3], &make(open, "praia.jpg"));
    check("praia", [false; 3], &make(open, "serra.jpg"));
    let hers = [true, true, false];
    check("praia", hers, &make(shut, "praia.jpg"));
    check("praia", hers, &make(inner, "praia.jpg"));
    // The folder and what is in it arrive together.
    let both = |world: &mut World| {
        let folder = world.make(open, "nova", true);
        world.make(folder, "praia.jpg", false);
    };
    check("praia", [true; 3], &both);
    let leave = |world: &mut World| {
        let file = world.make(open, "praia.jpg", false);
        world.notes.clear();
        world.delete(file);
    };
    check("serra", [false; 3], &leave);
    // What leaves a closed folder shows up in the open one.
    let out = |world: &mut World| {
        let file = world.make(inner, "praia.jpg", false);
        world.rename(file, open, "praia ao sol.jpg", None);
    };
    check("praia", [true; 3], &out);
}

/// The disk is read on other threads, and no two runs are alike.
#[test]
fn service_follows_the_disk() {
    let seeds = std::env::var("SEEDS").map_or(1..61, |all| {
        let (from, to) = all.split_once('-').unwrap();
        from.parse().unwrap()..to.parse().unwrap()
    });
    let mut epochs = 0;
    for seed in seeds {
        let service = Service::new(busy_world(seed));
        for round in 0..6 {
            for _ in 0..12 {
                let mut world = service.fake.world();
                for _ in 0..world.random(6) {
                    world.change();
                }
                match world.random(12) {
                    0 => {
                        world.notes.clear();
                        world.is_lost = true;
                    }
                    1 => {
                        if let Some(at) = world.pick(true).filter(|at| *at > 1) {
                            world.turn(at);
                        }
                    }
                    2..5 => {
                        let most = world.random(10);
                        service.engine.merge_after(most);
                    }
                    _ => {}
                }
                drop(world);
                service.engine.tick();
            }
            service.finish(&format!("{seed}, round {round}"));
        }
        epochs += service.engine.epoch();
    }
    assert!(epochs > 100, "the numbering hardly changed");
}

#[test]
fn returning_service_finds_what_changed_while_stopped() {
    let first = Service::new(busy_world(3));
    first.finish("primeira vez");
    let (fake, index) = (first.fake.clone(), first.index.with_extension("outro"));
    std::fs::copy(&first.index, &index).unwrap();
    drop(first);
    let mut world = fake.world();
    world.restless = 0;
    for _ in 0..30 {
        world.change();
    }
    world.notes.clear();
    let expected = world.rows();
    // The disks that were already in place show up as if they had just arrived.
    let folder = world.pick(true).unwrap();
    world.turned.push(folder);
    world.listed = 0;
    drop(world);
    let second = Service::on(fake.clone(), index);
    second.finish("depois de voltar");
    let folders = expected.iter().filter(|(_, is_dir, _)| *is_dir).count();
    assert_eq!(fake.world().listed, folders, "read some folder again");
    second
        .engine
        .look(|catalog, _| assert_eq!(rows(catalog), expected));
    assert_eq!(second.engine.epoch(), 0, "read everything from scratch");
}

/// A USB stick with a filesystem that sends no notifications is only read again while someone is looking.
#[test]
fn disk_without_notifications_is_compared_now_and_then() {
    let mut world = World::new(5);
    let disk = world.make(ROOT, "pen", true);
    let inside = world.make(disk, "fotos", true);
    world.silent.push(world.path_of(disk).unwrap().into_bytes());
    let service = Service::new(world);
    service.finish("recém-lido");
    let mut world = service.fake.world();
    world.make(inside, "praia.jpg", false);
    world.notes.clear();
    let expected = world.rows();
    drop(world);
    let engine = &service.engine;
    let follow = |is_watched| {
        engine.follow_as(is_watched);
        while engine.is_behind() {
            engine.tick();
        }
        engine.look(|catalog, _| rows(catalog) == expected)
    };
    assert!(!follow(true), "read again without a rest");
    engine.look(|_, tree| tree.readings.clear());
    assert!(!follow(false), "read with nobody looking");
    assert!(follow(true));
}

/// With no one looking, the service dozes, and the first question after that already has to bring what is in a folder that has just been born.
#[test]
fn first_search_already_finds_what_is_in_the_new_folder() {
    let mut world = World::new(10);
    let home = world.make(ROOT, "casa", true);
    let service = Service::new(world);
    service.settle();
    let mut world = service.fake.world();
    let trip = world.make(home, "viagem", true);
    let beach = world.make(trip, "praia", true);
    // The system only reports what changes in folders it already knows.
    world.notes.truncate(1);
    world.make(beach, "foto.jpg", false);
    world.notes.truncate(1);
    drop(world);
    service.open(None, |window| {
        assert_eq!(window.find("foto"), paths(&["/casa/viagem/praia/foto.jpg"]));
    });
}

/// With nowhere to save, what was only in memory is lost along with the numbering, and the notifications do not come back.
#[test]
fn index_that_cannot_be_saved() {
    let service = Service::new(busy_world(4));
    service.finish("recém-lido");
    let mut world = service.fake.world();
    for _ in 0..20 {
        world.change();
    }
    drop(world);
    while service.engine.is_behind() || !service.fake.world().notes.is_empty() {
        service.engine.tick();
    }
    let before = service.engine.look(|catalog, _| rows(catalog));
    service.engine.fail_to_write();
    let lost = service.engine.look(|catalog, _| rows(catalog));
    assert_ne!(before, lost, "nothing was lost, so the test proves nothing");
    service.finish("depois de falhar");
}

/// A folder that became left out disappears from the search, even if the index is older than that.
#[test]
fn what_became_left_out_disappears_from_the_search() {
    let mut world = World::new(6);
    let folder = world.make(ROOT, "servidor", true);
    let inside = world.make(folder, "a", true);
    world.make(inside, "b", false);
    let service = Service::new(world);
    service.finish("recém-lido");
    let mut world = service.fake.world();
    world.close(folder);
    world.is_lost = true;
    drop(world);
    service.finish("agora de fora");
    let count = service.engine.look(|catalog, _| rows(catalog).len());
    assert_eq!(count, 3);
}

fn point_of(path: &str) -> Vec<u8> {
    path.replace('/', &SLASH.to_string()).into_bytes()
}

/// The administrator takes a disk out of everyone's search, and it only comes back when someone puts it back, even if the service stops in between.
#[test]
fn disk_leaves_the_search_and_comes_back() {
    let mut world = World::new(21);
    let [photos, pen] = ["fotos", "pen"].map(|name| world.make(ROOT, name, true));
    let inside = world.make(photos, "praia", true);
    world.make(inside, "mar.jpg", false);
    world.make(pen, "mar.txt", false);
    world.disks = vec![photos, pen];
    world.notes.clear();
    let index = temp_index();
    let list = index.with_extension("fora");
    let fake = Fake(Arc::new(Mutex::new(world)));
    let start = || {
        let tree = Tree::new(fake.clone(), |_| ()).with_left_out(list.clone());
        let engine = Engine::new(index.clone(), tree, |_| ());
        Service {
            engine,
            fake: fake.clone(),
            index: index.clone(),
        }
    };
    let [first, second] = ["/fotos", "/pen"].map(|path| number(&point_of(path)));
    let points = ["/fotos", "/pen"];
    let service = start();
    service.finish("os dois");
    service.open(Some(1), |window| {
        assert_eq!(window.standing(&points), [Standing::Ready; 2]);
        // Someone who is not the administrator only looks.
        let denied = Reply::Refused(if IS_UNIX { 13 } else { 5 });
        for alter in [Alter::LeaveOut(first), Alter::TakeIn(first), Alter::Again] {
            assert_eq!(window.alter(alter), denied);
        }
    });
    service.open(None, |window| {
        assert_eq!(window.alter(Alter::LeaveOut(first)), Reply::Done);
        assert_eq!(window.standing(&points), [Standing::Out, Standing::Ready]);
        service.settle();
        assert_eq!(window.find("mar"), paths(&["/pen/mar.txt"]));
        assert_eq!(window.find("fotos"), paths(&["/fotos"]));
        assert_eq!(window.news("", &[]), [""; 0], "nobody deleted anything");
        // The last one does not leave, and neither does one that is not here.
        assert_eq!(
            window.alter(Alter::LeaveOut(second)),
            Reply::Refused(IN_USE as u32)
        );
        assert_eq!(
            window.alter(Alter::LeaveOut(7)),
            Reply::Refused(NOT_HERE as u32)
        );
    });
    service.finish("só um");
    service.engine.stop();
    service.engine.run();
    service.engine.close();

    let again = start();
    again.finish("depois de parar");
    again.open(None, |window| {
        assert_eq!(window.standing(&points), [Standing::Out, Standing::Ready]);
        assert_eq!(window.alter(Alter::TakeIn(first)), Reply::Done);
        again.settle();
        assert_eq!(
            window.find("mar"),
            paths(&["/fotos/praia/mar.jpg", "/pen/mar.txt"])
        );
        assert_eq!(window.standing(&points), [Standing::Ready; 2]);
    });
    again.finish("de volta");
    assert_eq!(std::fs::read(&list).unwrap(), b"");
    std::fs::remove_file(list).unwrap();
    std::mem::forget(service);
}

/// Reading everything again finds what the notifications did not tell, and until then the disks say they are being read.
#[test]
fn reading_again_finds_what_no_one_reported() {
    let mut world = World::new(22);
    let pen = world.make(ROOT, "pen", true);
    world.disks = vec![pen];
    let service = Service::new(world);
    service.finish("no começo");
    let mut world = service.fake.world();
    world.make(pen, "calado.txt", false);
    world.notes.clear();
    drop(world);
    service.open(None, |window| {
        service.settle();
        assert_eq!(window.find("calado"), [""; 0]);
        assert_eq!(window.alter(Alter::Again), Reply::Done);
        service.settle();
        assert_eq!(window.find("calado"), paths(&["/pen/calado.txt"]));
        assert_eq!(window.standing(&["/pen"]), [Standing::Ready]);
    });
}

fn paths(all: &[&str]) -> Vec<String> {
    let slash = SLASH.to_string();
    all.iter().map(|path| path.replace('/', &slash)).collect()
}

/// Not by name, not by asking what is in a folder that is in sight, and not by looking for another one like it.
#[test]
fn account_cannot_find_out_what_is_in_another_s_folder() {
    let mut world = World::new(7);
    let home = world.make(ROOT, "casa", true);
    let ana = world.make(home, "ana", true);
    let deep = world.make(ana, "fundo", true);
    world.make(deep, "segredo.txt", false);
    world.make(ana, "carta.txt", false);
    let bia = world.make(home, "bia", true);
    world.make(bia, "carta.txt", false);
    world.shut(ana, Some(1));
    world.shut(bia, Some(2));
    let service = Service::new(world);
    service.settle();
    let asks = [
        ("segredo", &["/casa/ana/fundo/segredo.txt"][..]),
        ("contém:segredo*", &["/casa/ana/fundo"]),
        (
            "descendente:segredo*",
            &["", "/casa", "/casa/ana", "/casa/ana/fundo"],
        ),
        ("dupe:", &["/casa/ana/carta.txt", "/casa/bia/carta.txt"]),
        (
            "abaixo:ana",
            &[
                "/casa/ana/carta.txt",
                "/casa/ana/fundo",
                "/casa/ana/fundo/segredo.txt",
            ],
        ),
    ];
    service.open(None, |window| {
        for (text, found) in asks {
            assert_eq!(window.find(text), paths(found), "administrator, {text}");
        }
    });
    service.open(Some(1), |window| {
        for (text, found) in asks {
            let found = if text == "dupe:" { &[][..] } else { found };
            assert_eq!(window.find(text), paths(found), "the owner, {text}");
        }
    });
    service.open(Some(2), |window| {
        for (text, _) in asks {
            assert_eq!(window.find(text), [""; 0], "{text}");
        }
        // The folder's name is in sight for whoever opens the one above.
        assert_eq!(window.find("ana"), paths(&["/casa/ana"]));
        assert_eq!(window.find("carta"), paths(&["/casa/bia/carta.txt"]));
    });
}

/// The window stays open while the folders open, close and change places.
#[test]
fn account_stops_seeing_the_folder_as_soon_as_it_closes() {
    let mut world = World::new(8);
    let ana = world.make(ROOT, "ana", true);
    let trip = world.make(ana, "viagem", true);
    world.make(trip, "foto.jpg", false);
    let service = Service::new(world);
    service.settle();
    service.open(Some(2), |window| {
        let search = Search {
            text: "foto".into(),
            ..Search::default()
        };
        let (mut list, mut shown) = window.ask(Ask::Search(search), 0).unwrap();
        let mut check = |context: &str, change: &dyn Fn(&mut World), found: &[&str]| {
            change(&mut service.fake.world());
            service.settle();
            // The list already on screen rebuilds itself, after a rest.
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                let new = window.ask(Ask::Refresh(Selection::default()), list);
                (list, shown) = new.unwrap_or((list, std::mem::take(&mut shown)));
                if shown == paths(found) {
                    break;
                }
                assert!(Instant::now() < deadline, "{context}: {shown:?}");
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        let (inside, outside) = (&["/ana/viagem/foto.jpg"][..], &["/viagem/foto.jpg"][..]);
        check("aberta a todos", &|_| (), inside);
        check("fechada", &|world| world.shut(ana, Some(1)), &[]);
        check("aberta de novo", &|world| world.shut(ana, None), inside);
        check("fechada outra vez", &|world| world.shut(ana, Some(1)), &[]);
        check(
            "saiu dela",
            &|world| world.rename(trip, ROOT, "viagem", None),
            outside,
        );
        check("só a de dentro", &|world| world.shut(trip, Some(1)), &[]);
        check("agora é minha", &|world| world.shut(trip, Some(2)), outside);
        check(
            "voltou",
            &|world| world.rename(trip, ana, "viagem", None),
            &[],
        );
        check("a de fora se abriu", &|world| world.shut(ana, None), inside);
        // With the new numbering, the earlier answer talks about other folders.
        service.engine.merge_after(0);
        check("índice novo", &|world| world.shut(ana, Some(1)), &[]);
        assert!(service.engine.epoch() > 0, "the index was not written");
    });
}

/// What went to the Trash disappears from everyone's searches, and its folder stays in sight.
#[test]
#[cfg(any(unix, snout_unix))]
fn what_is_in_the_trash_does_not_show_up() {
    let mut world = World::new(9);
    let path = |world: &mut World, at: Key, names: &[&str]| {
        names.iter().fold(at, |at, name| world.make(at, name, true))
    };
    let mut trashes = Vec::new();
    for names in [
        &["ana", ".local", "share", "Trash"][..],
        &["pen", ".Trash-1000"],
        &["disco", ".Trash", "1000"],
    ] {
        let trash = path(&mut world, ROOT, names);
        world.make(trash, "info", true);
        trashes.push(world.make(trash, "files", true));
    }
    // These only have a similar name.
    let games = world.make(ROOT, "jogos", true);
    let fake = world.make(games, "Trash", true);
    world.make(fake, "foto.jpg", false);
    let other = world.make(games, "Trash-1", true);
    for name in ["info", "files"] {
        world.make(other, name, true);
    }
    world.make(other, "foto.jpg", false);
    let photo = world.make(ROOT, "foto.jpg", false);
    let service = Service::new(world);
    service.settle();
    for who in [None, Some(1)] {
        service.open(who, |window| {
            let kept = ["/jogos/Trash-1/foto.jpg", "/jogos/Trash/foto.jpg"];
            let all = ["/foto.jpg", kept[0], kept[1]];
            assert_eq!(window.find("foto"), all);
            for trash in &trashes {
                let mut move_to = |folder: Key| {
                    service.fake.world().rename(photo, folder, "foto.jpg", None);
                    service.settle();
                    window.find("foto")
                };
                assert_eq!(move_to(*trash), kept, "deleted");
                assert_eq!(move_to(ROOT), all, "put back in place");
            }
            assert_eq!(window.find("files"), ["/jogos/Trash-1/files"]);
            let folders = [
                "/ana/.local/share/Trash",
                "/jogos/Trash",
                "/jogos/Trash-1",
                "/pen/.Trash-1000",
            ];
            assert_eq!(window.find("pasta:trash !exato:.trash"), folders);
        });
    }
    // One that has just been born, with someone looking.
    service.open(None, |window| {
        let mut world = service.fake.world();
        let trash = path(&mut world, ROOT, &["bia", "Trash"]);
        world.make(trash, "info", true);
        let files = world.make(trash, "files", true);
        world.rename(photo, files, "foto.jpg", None);
        drop(world);
        service.settle();
        let kept = ["/jogos/Trash-1/foto.jpg", "/jogos/Trash/foto.jpg"];
        assert_eq!(window.find("foto"), kept);
    });
}

/// Whoever cannot open the folder does not learn what happened in it, not even through the other side of a change.
#[test]
fn recent_changes_follow_the_permissions() {
    let mut world = World::new(11);
    let home = world.make(ROOT, "casa", true);
    let ana = world.make(home, "ana", true);
    let all = world.make(home, "todos", true);
    let old = world.make(ana, "antiga.txt", false);
    let gone = world.make(ana, "apagada.txt", false);
    world.shut(ana, Some(1));
    world.notes.clear();
    let service = Service::new(world);
    service.settle();
    // What was already on the disk is not a change.
    service.open(None, |window| assert_eq!(window.news("", &[]), [""; 0]));
    let mut world = service.fake.world();
    world.make(ana, "nova.txt", false);
    world.rename(old, all, "entregue.txt", None);
    world.delete(gone);
    let inner = world.make(all, "junho", true);
    world.make(inner, "dentro.txt", false);
    drop(world);
    service.settle();
    let hers = [
        "Created /casa/todos/junho:dentro.txt",
        "Created /casa/todos:junho",
        "Deleted /casa/ana:apagada.txt",
        "Moved /casa/todos:entregue.txt < /casa/ana:antiga.txt",
        "Created /casa/ana:nova.txt",
    ];
    let sorted = |mut lines: Vec<String>| {
        lines.sort();
        lines
    };
    let wanted = sorted(hers.map(str::to_owned).to_vec());
    for who in [None, Some(1)] {
        service.open(who, |window| {
            assert_eq!(sorted(window.news("", &[])), wanted);
            assert_eq!(window.news("antiga", &[]), [hers[3]]);
            let without = paths(&["/casa/todos"]);
            assert_eq!(window.news("junho", &[&without[0]]), [""; 0]);
        });
    }
    service.open(Some(2), |window| {
        let seen = [hers[0], hers[1], "Created /casa/todos:entregue.txt"];
        assert_eq!(
            sorted(window.news("", &[])),
            sorted(seen.map(str::to_owned).to_vec())
        );
        assert_eq!(window.news("antiga", &[]), [""; 0]);
    });
    // The folder that is gone takes what was known about it, and another with the same name starts from nothing.
    let mut world = service.fake.world();
    world.delete(ana);
    world.make(home, "ana", true);
    drop(world);
    service.settle();
    service.open(Some(2), |window| {
        assert_eq!(window.news("ana", &[]), [""; 0]);
    });
}

/// With the service resting, all of this arrives together. What was in the folder that changed places went with it, and did not appear just now.
#[test]
fn folder_moved_into_a_new_one_is_a_single_change() {
    let mut world = World::new(14);
    let photos = world.make(ROOT, "fotos", true);
    let june = world.make(photos, "junho", true);
    world.make(june, "praia.jpg", false);
    world.make(photos, "gato.jpg", false);
    world.notes.clear();
    let service = Service::new(world);
    service.settle();
    let mut world = service.fake.world();
    let new = world.make(ROOT, "arquivo", true);
    world.rename(photos, new, "fotos", None);
    world.make(new, "lista.txt", false);
    drop(world);
    service.settle();
    service.open(None, |window| {
        let found = paths(&["/arquivo/fotos/junho/praia.jpg"]);
        assert_eq!(window.find("praia"), found);
        let mut news = window.news("", &[]);
        news.sort();
        let wanted = [
            "Created /:arquivo",
            "Created /arquivo:lista.txt",
            "Moved /arquivo:fotos < /:fotos",
        ];
        assert_eq!(news, wanted);
    });
}

/// A disk that arrives brings files, not changes. What was already known about what was in its place is no longer good.
#[test]
fn arriving_disk_is_not_a_change() {
    let mut world = World::new(12);
    let pen = world.make(ROOT, "pen", true);
    world.notes.clear();
    let service = Service::new(world);
    service.settle();
    service.fake.world().make(pen, "antes.txt", false);
    service.settle();
    service.open(None, |window| {
        assert_eq!(window.news("", &[]), ["Created /pen:antes.txt"]);
        let mut world = service.fake.world();
        world.make(pen, "fotos", true);
        world.notes.clear();
        world.turned.push(pen);
        drop(world);
        service.settle();
        assert_eq!(window.find("fotos"), paths(&["/pen/fotos"]));
        assert_eq!(window.news("", &[]), [""; 0]);
    });
}

/// The computer turns off and on again, and what changed yesterday is still in the list.
#[test]
fn diary_comes_back_with_the_service() {
    let mut world = World::new(13);
    let home = world.make(ROOT, "casa", true);
    let work = world.make(ROOT, "trabalho", true);
    let index = temp_index();
    let diary = index.with_extension("diario");
    let fake = Fake(Arc::new(Mutex::new(world)));
    let start = || {
        let tree = Tree::new(fake.clone(), |_| ()).with_diary(diary.clone());
        let engine = Engine::new(index.clone(), tree, |_| ());
        Service {
            engine,
            fake: fake.clone(),
            index: index.clone(),
        }
    };
    let service = start();
    service.settle();
    let photo = service.fake.world().make(home, "foto.jpg", false);
    service.settle();
    let mut world = service.fake.world();
    world.make(work, "conta.pdf", false);
    world.rename(photo, home, "praia.jpg", None);
    drop(world);
    service.settle();
    service.engine.stop();
    service.engine.run();
    // While it was stopped, one of the folders turned into another.
    let mut world = service.fake.world();
    world.delete(work);
    world.make(ROOT, "trabalho", true);
    world.notes.clear();
    drop(world);
    service.engine.close();
    let again = start();
    again.settle();
    again.open(None, |window| {
        assert_eq!(window.news("", &[]), ["Created /casa:praia.jpg"]);
    });
    std::fs::remove_file(diary).unwrap();
    std::mem::forget(service);
}
