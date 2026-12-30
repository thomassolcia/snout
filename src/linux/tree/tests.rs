//! O serviço do Linux inteiro, com o motor de verdade, em cima do disco de mentira.

use super::*;
use crate::catalog::Fact;
use crate::linux::trail::Key;
use crate::linux::trail::tests::{ROOT, World, rows};
use crate::listing::Listing;
use crate::server::Engine;
use crate::simulation::temp_index;
use std::collections::HashSet;
use std::path::PathBuf;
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
        self.fake.world().restless = restless;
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
