//! O serviço do Linux inteiro, com o motor de verdade, em cima do disco de mentira.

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
use crate::server::{Caller, Engine, Gate, Sight};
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

/// O motor com o disco de mentira embaixo. O índice some no fim.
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

    /// Para o disco, espera o serviço alcançá-lo e confere tudo.
    fn finish(&self, context: &str) {
        let restless = std::mem::take(&mut self.fake.world().restless);
        self.engine.tick();
        while self.engine.is_behind() {
            self.engine.tick();
        }
        // Com o disco parado, mais uma consulta não acha nada para fazer.
        self.engine.tick();
        assert!(!self.engine.is_behind(), "{context}");
        let expected = self.fake.world().rows();
        self.engine
            .look(|catalog, _| assert_eq!(rows(catalog), expected, "{context}"));
        for who in [None, Some(1), Some(2)] {
            let seen = self.fake.world().seen_by(who);
            let found = self.open(who, |window| window.find(""));
            assert_eq!(found, seen, "{context}, conta {who:?}");
        }
        self.fake.world().restless = restless;
    }

    /// Uma janela desta conta, ou do administrador, que continua na mesma conversa enquanto o disco muda.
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

    /// Espera o serviço alcançar o disco.
    fn settle(&self) {
        self.engine.tick();
        while self.engine.is_behind() || !self.fake.world().notes.is_empty() {
            self.engine.tick();
        }
    }
}

/// Uma ponta de um canal que só existe na memória.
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
        // Quem perguntou pode já ter ido embora.
        _ = self.to.send(buf.to_vec());
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Line {
    /// Os caminhos do que esta busca acha.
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

    /// O que mudou por último, da mais nova para a mais antiga.
    fn news(&mut self, words: &str, without: &[&str]) -> Vec<String> {
        let ask = Ask::Latest {
            words: words.into(),
            without: without.iter().map(|folder| (*folder).into()).collect(),
        };
        let Some(Reply::Latest(news)) = self.talk(ask, 0) else {
            panic!("esperava as mudanças");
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

    /// Como estão os discos destas pastas, nesta ordem.
    fn standing(&mut self, points: &[&str]) -> Vec<Standing> {
        let Some(Reply::Disks(disks)) = self.talk(Ask::Disks, 0) else {
            panic!("esperava os discos");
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

    /// O número da lista e os caminhos dela, ou nada se a que está na tela continua valendo.
    fn ask(&mut self, ask: Ask, list: u64) -> Option<(u64, Vec<String>)> {
        let results = match self.talk(ask, list) {
            Some(Reply::Results(results)) => results,
            Some(Reply::Same) => return None,
            other => panic!("esperava resultados e veio {other:?}"),
        };
        assert_eq!(results.total as usize, results.rows.len());
        let text = |raw: &[u8]| String::from_utf8(raw.to_vec()).unwrap();
        let path = |row: &crate::protocol::Row| match text(&row.name) {
            // A raiz não tem nome, e está nela mesma.
            name if name.is_empty() => name,
            name => format!("{}{SLASH}{name}", text(&row.folder)),
        };
        let mut paths: Vec<String> = results.rows.iter().map(path).collect();
        paths.sort();
        Some((results.list, paths))
    }
}

/// O lado do serviço, que sabe com quem está falando.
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
            let is_open = |folder: &Vec<u8>| world.can_open(folder, who);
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

/// A leitura do disco corre em outras threads, e nenhuma execução é igual à outra.
#[test]
fn servico_acompanha_o_disco() {
    let seeds = std::env::var("SEMENTES").map_or(1..61, |all| {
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
            service.finish(&format!("{seed}, rodada {round}"));
        }
        epochs += service.engine.epoch();
    }
    assert!(epochs > 100, "a numeração quase não mudou");
}

#[test]
fn servico_que_volta_acha_o_que_mudou_enquanto_estava_parado() {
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
    // Os discos que já estavam no lugar aparecem como se tivessem acabado de chegar.
    let folder = world.pick(true).unwrap();
    world.turned.push(folder);
    world.listed = 0;
    drop(world);
    let second = Service::on(fake.clone(), index);
    second.finish("depois de voltar");
    let folders = expected.iter().filter(|(_, is_dir, _)| *is_dir).count();
    assert_eq!(fake.world().listed, folders, "leu alguma pasta de novo");
    second
        .engine
        .look(|catalog, _| assert_eq!(rows(catalog), expected));
    assert_eq!(second.engine.epoch(), 0, "leu tudo do zero");
}

/// Um pendrive com um sistema de arquivos que não dá avisos só é lido de novo com alguém olhando.
#[test]
fn disco_sem_avisos_e_comparado_de_tempos_em_tempos() {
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
    assert!(!follow(true), "leu de novo sem descanso");
    engine.look(|_, tree| tree.readings.clear());
    assert!(!follow(false), "leu sem ninguém olhando");
    assert!(follow(true));
}

/// Sem ninguém olhando o serviço cochila, e a primeira pergunta depois disso já precisa trazer o que há numa pasta que acabou de nascer.
#[test]
fn primeira_busca_ja_acha_o_que_ha_na_pasta_nova() {
    let mut world = World::new(10);
    let home = world.make(ROOT, "casa", true);
    let service = Service::new(world);
    service.settle();
    let mut world = service.fake.world();
    let trip = world.make(home, "viagem", true);
    let beach = world.make(trip, "praia", true);
    // O sistema só avisa do que muda nas pastas que ele já conhece.
    world.notes.truncate(1);
    world.make(beach, "foto.jpg", false);
    world.notes.truncate(1);
    drop(world);
    service.open(None, |window| {
        assert_eq!(window.find("foto"), paths(&["/casa/viagem/praia/foto.jpg"]));
    });
}

/// Sem lugar para gravar, o que estava só na memória se perde junto com a numeração, e os avisos não voltam.
#[test]
fn indice_que_nao_pode_ser_gravado() {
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
    assert_ne!(before, lost, "nada se perdeu, e o teste não prova nada");
    service.finish("depois de falhar");
}

/// Uma pasta que passou a ficar de fora some da busca, mesmo que o índice seja de antes.
#[test]
fn o_que_passou_a_ficar_de_fora_some_da_busca() {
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

/// O administrador tira um disco da busca de todos, e ele só volta quando alguém o põe de volta, mesmo que o serviço pare no meio.
#[test]
fn disco_sai_da_busca_e_volta() {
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
        // Quem não é administrador só olha.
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
        assert_eq!(window.news("", &[]), [""; 0], "ninguém apagou nada");
        // O último não sai, e um que não está aqui também não.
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

/// Ler tudo de novo acha o que os avisos não contaram, e até lá os discos dizem que estão sendo lidos.
#[test]
fn ler_de_novo_acha_o_que_ninguem_avisou() {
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

/// Nem pelo nome, nem perguntando o que há numa pasta que está à vista, nem procurando outro igual.
#[test]
fn conta_nao_descobre_o_que_ha_na_pasta_de_outra() {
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
            assert_eq!(window.find(text), paths(found), "administrador, {text}");
        }
    });
    service.open(Some(1), |window| {
        for (text, found) in asks {
            let found = if text == "dupe:" { &[][..] } else { found };
            assert_eq!(window.find(text), paths(found), "a dona, {text}");
        }
    });
    service.open(Some(2), |window| {
        for (text, _) in asks {
            assert_eq!(window.find(text), [""; 0], "{text}");
        }
        // O nome da pasta está à vista para quem abre a de cima.
        assert_eq!(window.find("ana"), paths(&["/casa/ana"]));
        assert_eq!(window.find("carta"), paths(&["/casa/bia/carta.txt"]));
    });
}

/// A janela continua aberta enquanto as pastas se abrem, se fecham e trocam de lugar.
#[test]
fn conta_deixa_de_ver_a_pasta_assim_que_ela_se_fecha() {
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
            // A lista que já está na tela se refaz sozinha, depois de um descanso.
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
        // Com a numeração nova, a resposta de antes fala de outras pastas.
        service.engine.merge_after(0);
        check("índice novo", &|world| world.shut(ana, Some(1)), &[]);
        assert!(service.engine.epoch() > 0, "o índice não foi gravado");
    });
}

/// O que foi para a Lixeira some das buscas de todos, e a pasta dela continua à vista.
#[test]
#[cfg(any(unix, snout_unix))]
fn o_que_esta_na_lixeira_nao_aparece() {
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
    // Estas só têm o nome parecido.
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
                assert_eq!(move_to(*trash), kept, "apagada");
                assert_eq!(move_to(ROOT), all, "devolvida ao lugar");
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
    // Uma que acabou de nascer, com alguém olhando.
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

/// Quem não pode abrir a pasta não fica sabendo do que houve nela, nem pelo outro lado de uma mudança.
#[test]
fn mudancas_recentes_seguem_as_permissoes() {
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
    // O que já estava no disco não é mudança.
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
    // A pasta que se foi leva o que se sabia dela, e outra com o mesmo nome começa do nada.
    let mut world = service.fake.world();
    world.delete(ana);
    world.make(home, "ana", true);
    drop(world);
    service.settle();
    service.open(Some(2), |window| {
        assert_eq!(window.news("ana", &[]), [""; 0]);
    });
}

/// Com o serviço descansando, tudo isto chega junto. O que havia na pasta que mudou de lugar foi com ela, e não apareceu agora.
#[test]
fn pasta_que_vai_para_outra_nova_e_uma_mudanca_so() {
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

/// Um disco que chega traz arquivos, e não mudanças. O que já se sabia do que estava no lugar dele não serve mais.
#[test]
fn disco_que_chega_nao_e_mudanca() {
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

/// O computador desliga e liga de novo, e o que mudou ontem continua na lista.
#[test]
fn diario_volta_com_o_servico() {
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
    // Enquanto ele estava parado, uma das pastas virou outra.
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
