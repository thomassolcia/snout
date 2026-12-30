//! O lado do serviço: mantém um catálogo em dia e responde às janelas.
//!
//! De onde vêm os itens é detalhe de [`Source`]. No serviço são os discos de verdade; nos testes, os simulados.

mod kept;

use self::kept::{Draft, Kept};
use crate::attributes::KEPT;
use crate::build::hash;
use crate::calendar::{self, Calendar, Day};
use crate::catalog::{Catalog, Fresh};
use crate::changes::Latest;
use crate::chosen::{Chosen, MAX_RANGES, Selection};
use crate::index::VolumeInfo;
use crate::journal::Change;
use crate::listing::{LARGEST, Listing};
use crate::protocol::{
    Alter, Ask, DiskInfo, MAX_NEWS, MAX_REQUEST, MAX_ROWS, MAX_SHARED, Reply, Request, Results,
    Row, Search, read_message, write_message,
};
use crate::search::{Hits, Order, Query};
use crate::slash::IS_UNIX;
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

/// Acima disso as mudanças em memória pesam mais que o custo de gravar um índice novo.
const MERGE_AT: usize = 20_000;
/// Gravar o índice troca a numeração dos itens, e com ela se perde o que estiver escolhido nas janelas. Com vários itens escolhidos a gravação espera até este múltiplo.
const WAIT_FOR_CHOICE: usize = 4;
/// O mesmo com uma leitura do disco no meio, que teria de recomeçar.
const WAIT_FOR_READING: usize = 8;
/// Intervalo entre as consultas ao diário com alguma janela aberta e sem nenhuma. Cada pedido também consulta, então isto só impede que o atraso se acumule.
const BUSY_TICK: Duration = Duration::from_secs(1);
const IDLE_TICK: Duration = Duration::from_secs(15);
/// Descanso depois de uma leitura completa que falhou.
const SCAN_REST: Duration = Duration::from_secs(10);
/// Janelas atendidas ao mesmo tempo.
const MAX_CLIENTS: usize = 32;
/// De quanto em quanto tempo se refaz uma busca como `data:last2hours`, que muda com o relógio.
const CLOCK_REST: Duration = Duration::from_secs(10);
/// Uma busca só é refeita sozinha depois de passar este múltiplo do tempo que ela custou.
const REST: u32 = 20;
/// O mesmo para a leitura de um disco sem diário, quando se sabe que alguma coisa mudou nele.
const SHORT_REST: u32 = 5;
const LEAST_REST: Duration = Duration::from_secs(1);
/// Descanso das pastas de rede, em que cada leitura ocupa também o servidor.
pub const SHARED_REST: Duration = Duration::from_secs(45);
/// Quanto um disco que chegou ou saiu espera por quem está com vários itens escolhidos. É o caso de quem escolhe os arquivos e só então encaixa o pendrive que vai recebê-los.
const CHOICE_PATIENCE: Duration = Duration::from_secs(120);

pub trait Source: Send {
    /// Lê tudo e grava um índice novo.
    fn scan(&mut self, index: &Path) -> io::Result<()>;

    /// Traz o catálogo até agora. `false` se só uma leitura completa resolver. Com `is_watched` há uma janela esperando a resposta: um disco sem diário só é relido para quem vai ver.
    fn follow(&mut self, catalog: &mut Catalog, is_watched: bool) -> io::Result<bool>;

    /// Os discos que chegaram ou saíram desde a última vez.
    fn turn(&mut self, _: &Catalog) -> Option<Turn> {
        None
    }

    /// A janela acabou de mexer num arquivo.
    fn hurry(&mut self) {}

    /// Os discos que há agora, também os que alguém deixou de fora.
    fn disks(&self, _: Option<&Catalog>) -> Vec<DiskInfo> {
        Vec::new()
    }

    /// Muda os discos do índice. O efeito aparece aos poucos, em [`Source::follow`] e [`Source::turn`], e o índice de antes vale até lá.
    fn alter(&mut self, _: Alter) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Entrega o fim do diário deste volume, um pedaço de cada vez, do mais antigo para o mais novo. Quem não tem diário não entrega nada.
    fn recent(&mut self, _: &VolumeInfo, _: &mut dyn FnMut(&[Change])) -> io::Result<()> {
        Ok(())
    }

    /// O que mudou por último em todos os discos.
    fn latest(&mut self, catalog: &Catalog) -> Latest {
        Latest::read(catalog, |volume, read| self.recent(volume, read))
    }

    /// O serviço vai parar.
    fn end(&mut self) {}

    /// Quanto esperar até a próxima consulta. `is_idle` quer dizer que não há nenhuma janela aberta.
    fn pause(&self, is_idle: bool) -> Duration {
        if is_idle { IDLE_TICK } else { BUSY_TICK }
    }

    /// Se há uma leitura no meio, que se perderia com a troca da numeração.
    fn is_reading(&self) -> bool {
        false
    }

    /// O índice vai ser gravado, e a numeração deste catálogo deixa de valer.
    fn leave(&mut self, _: &Catalog) {}

    /// A gravação não deu certo, e o catálogo voltou a ser o do último índice.
    fn lose(&mut self) {}

    /// Que horas são para os discos, em segundos desde 1970.
    fn now(&self) -> u32 {
        let time = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
        time.map_or(0, |t| t.as_secs() as u32)
    }
}

/// Uma troca de volumes no catálogo.
#[derive(Default)]
pub struct Turn {
    /// Os que não existem mais e o que `new` substitui.
    pub gone: Vec<usize>,
    pub new: Option<Fresh>,
}

/// A última leitura inteira de quem não tem diário.
#[derive(Clone, Copy)]
pub struct Reading {
    at: Instant,
    cost: Duration,
}

impl Reading {
    /// Uma que acabou agora.
    pub fn done(cost: Duration) -> Self {
        Self {
            at: Instant::now(),
            cost,
        }
    }

    /// Se já é hora de outra. A que demora descansa mais, e a que tem motivo descansa menos.
    pub fn is_old(&self, rest: Duration, has_reason: bool) -> bool {
        let rest = if has_reason {
            LEAST_REST.max(self.cost * SHORT_REST)
        } else {
            rest.max(self.cost * REST)
        };
        self.at.elapsed() > rest
    }
}

/// Diz se uma pessoa pode ver o que há nesta pasta.
pub type Sight = Box<dyn Fn(&str) -> bool>;

/// Diz, de cada uma destas pastas, se uma pessoa pode ver o que há dentro dela.
pub type Gate = Box<dyn Fn(&[Vec<u8>]) -> Vec<bool>>;

/// Quem está do outro lado do canal.
pub trait Caller: Read + Write {
    /// Um número só desta pessoa, ou nada se não der para saber. Só pode ser perguntado depois da primeira mensagem.
    fn owner(&self) -> Option<u64>;

    /// Se este programa foi aberto como administrador.
    fn is_admin(&self) -> bool;

    /// Quem diz se esta pessoa pode ver o que há numa pasta deste computador. Também só depois da primeira mensagem.
    fn sight(&self) -> Option<Sight>;

    /// Quem diz o que as buscas desta pessoa não podem mostrar. Nada se elas podem mostrar tudo.
    fn gate(&self) -> Option<Gate> {
        None
    }
}

struct State<S> {
    catalog: Option<Catalog>,
    /// Sai daqui durante a leitura completa, para ninguém esperar por ela.
    source: Option<S>,
    /// Muda quando o catálogo é trocado por outro, e com isso a numeração dos itens.
    epoch: u64,
    merge_at: usize,
    failed: Option<Instant>,
    complaint: String,
    /// Quando cada pasta de rede foi lida, por dono e pasta.
    shared: HashMap<(u64, u64), Reading>,
    /// Desde quando há vários itens escolhidos em alguma janela.
    choosing_since: Option<Instant>,
    /// Uma troca de volumes que não deu para gravar.
    stuck: Option<Instant>,
}

pub struct Engine<S> {
    path: PathBuf,
    state: Mutex<State<S>>,
    clients: AtomicUsize,
    /// Janelas com mais de um item escolhido.
    choosing: AtomicUsize,
    /// Número da próxima lista.
    lists: AtomicU64,
    stopping: AtomicBool,
    hurry: Mutex<bool>,
    wake: Condvar,
    /// Pode haver memória sobrando desde a última vez que ela foi devolvida, por causa de uma busca ou da leitura do diário.
    has_leftover: AtomicBool,
    /// Há uma lista de pasta de rede chegando. Só cabe uma de cada vez, porque ela fica inteira na memória.
    receiving: Arc<AtomicBool>,
    log: fn(&str),
}

impl<S: Source> State<S> {
    /// Deixa o catálogo em dia. Sem catálogo no fim, falta uma leitura completa.
    fn follow(&mut self, engine: &Engine<S>, is_watched: bool) {
        let (Some(catalog), Some(source)) = (&mut self.catalog, &mut self.source) else {
            return;
        };
        match source.follow(catalog, is_watched) {
            Ok(true) => self.complaint.clear(),
            Ok(false) => return self.catalog = None,
            Err(e) => self.complain(engine.log, format!("could not follow the disks: {e}")),
        }
        if engine.choosing.load(Ordering::Relaxed) == 0 {
            self.choosing_since = None;
        } else if self
            .choosing_since
            .get_or_insert_with(Instant::now)
            .elapsed()
            < CHOICE_PATIENCE
        {
            return;
        }
        if self.stuck.is_some_and(|at| at.elapsed() < SCAN_REST) {
            return;
        }
        let (Some(catalog), Some(source)) = (&self.catalog, &mut self.source) else {
            return;
        };
        if let Some(turn) = source.turn(catalog) {
            self.turn(turn, engine);
        }
    }

    /// Tira e põe volumes sem reler os que ficam.
    fn turn(&mut self, turn: Turn, engine: &Engine<S>) {
        let is_done = self.rewrite(engine, |catalog, path| {
            let all = 0..catalog.volumes().len();
            let kept: Vec<usize> = all.filter(|v| !turn.gone.contains(v)).collect();
            let new = turn.new.as_ref().and_then(Fresh::catalog);
            catalog.join(&kept, new, path)
        });
        self.stuck = (!is_done).then(Instant::now);
        // O índice inteiro passou pela memória.
        engine.has_leftover.store(true, Ordering::Relaxed);
    }
    /// Um disco com problema falha a cada tentativa, e repetir a mesma linha só enche o registro.
    fn complain(&mut self, log: fn(&str), text: String) {
        if self.complaint != text {
            log(&text);
            self.complaint = text;
        }
    }

    fn merge(&mut self, engine: &Engine<S>) {
        if !self.rewrite(engine, Catalog::merge) {
            // O que faltar volta pelo diário. Só não vale insistir logo em seguida.
            self.merge_at = self.merge_at.saturating_mul(2);
        }
    }

    /// Troca o índice por outro feito a partir dele. Se não der, o anterior continua inteiro.
    fn rewrite(
        &mut self,
        engine: &Engine<S>,
        with: impl FnOnce(Catalog, &Path) -> io::Result<Catalog>,
    ) -> bool {
        let Some(catalog) = self.catalog.take() else {
            return false;
        };
        if let Some(source) = &mut self.source {
            source.leave(&catalog);
        }
        self.epoch += 1;
        match with(catalog, &engine.path) {
            Ok(catalog) => {
                self.catalog = Some(catalog);
                true
            }
            Err(e) => {
                (engine.log)(&format!("could not write the index: {e}"));
                self.catalog = Catalog::open(&engine.path).ok();
                if let Some(source) = &mut self.source {
                    source.lose();
                }
                false
            }
        }
    }
}
impl<S: Source> Engine<S> {
    /// Aproveita o índice de `path` se ele existir e servir.
    pub fn new(path: PathBuf, source: S, log: fn(&str)) -> Self {
        // Começar pela hora faz os números não se repetirem depois que o serviço reinicia, com a janela ainda falando de uma lista antiga.
        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
        Self {
            lists: AtomicU64::new(now.map_or(1, |t| t.as_nanos() as u64)),
            choosing: AtomicUsize::new(0),
            state: Mutex::new(State {
                catalog: Catalog::open(&path).ok(),
                source: Some(source),
                epoch: 0,
                merge_at: MERGE_AT,
                failed: None,
                complaint: String::new(),
                shared: HashMap::new(),
                choosing_since: None,
                stuck: None,
            }),
            path,
            clients: AtomicUsize::new(0),
            stopping: AtomicBool::new(false),
            hurry: Mutex::new(false),
            wake: Condvar::new(),
            has_leftover: AtomicBool::new(false),
            receiving: Arc::default(),
            log,
        }
    }

    #[cfg(test)]
    pub(crate) fn pending(&self) -> usize {
        self.lock().catalog.as_ref().map_or(0, Catalog::pending)
    }

    #[cfg(test)]
    pub(crate) fn merge_after(&self, changes: usize) {
        self.lock().merge_at = changes;
    }

    /// Se a fonte ainda tem o que fazer.
    #[cfg(test)]
    pub(crate) fn is_behind(&self) -> bool {
        self.pause(false) < BUSY_TICK
    }

    #[cfg(test)]
    pub(crate) fn follow_as(&self, is_watched: bool) {
        self.lock().follow(self, is_watched);
    }

    /// O que acontece quando não há espaço no disco para um índice novo.
    #[cfg(test)]
    pub(crate) fn fail_to_write(&self) {
        let full = |_, _: &Path| Err(io::ErrorKind::StorageFull.into());
        assert!(!self.lock().rewrite(self, full));
    }

    #[cfg(test)]
    pub(crate) fn epoch(&self) -> u64 {
        self.lock().epoch
    }

    #[cfg(test)]
    pub(crate) fn look<R>(&self, at: impl FnOnce(&Catalog, &mut S) -> R) -> R {
        let state = &mut *self.lock();
        at(
            state.catalog.as_ref().unwrap(),
            state.source.as_mut().unwrap(),
        )
    }

    /// O número de uma lista nova.
    fn number(&self) -> u64 {
        self.lists.fetch_add(1, Ordering::Relaxed)
    }

    fn lock(&self) -> MutexGuard<'_, State<S>> {
        self.state.lock().unwrap()
    }

    /// Um passo da manutenção: acompanha os discos, lê tudo de novo se for preciso e grava o índice quando há muita mudança em memória.
    pub fn tick(&self) {
        let mut state = self.lock();
        state.follow(self, false);
        if let Some(catalog) = &state.catalog {
            let is_reading = state.source.as_ref().is_some_and(Source::is_reading);
            let patience = match self.choosing.load(Ordering::Relaxed) {
                _ if is_reading => WAIT_FOR_READING,
                0 => 1,
                _ => WAIT_FOR_CHOICE,
            };
            if catalog.pending() > state.merge_at.saturating_mul(patience) {
                state.merge(self);
            }
            return;
        }
        if state.failed.is_some_and(|at| at.elapsed() < SCAN_REST) {
            return;
        }
        let Some(mut source) = state.source.take() else {
            return;
        };
        drop(state);
        let start = Instant::now();
        let result = source
            .scan(&self.path)
            .and_then(|()| Catalog::open(&self.path));
        let mut state = self.lock();
        state.source = Some(source);
        state.epoch += 1;
        match result {
            Ok(catalog) => {
                (self.log)(&format!(
                    "index built: {} items in {:.1?}",
                    catalog.view().items,
                    start.elapsed()
                ));
                state.catalog = Some(catalog);
                state.merge_at = MERGE_AT;
                state.failed = None;
                state.complaint.clear();
            }
            Err(e) => {
                state.failed = Some(Instant::now());
                state.complain(self.log, format!("could not build the index: {e}"));
            }
        }
    }

    /// Quanto esperar até o próximo [`Engine::tick`].
    fn pause(&self, is_idle: bool) -> Duration {
        let state = self.lock();
        let source = state.source.as_ref();
        source.map_or(BUSY_TICK, |source| source.pause(is_idle))
    }

    /// Faz a manutenção até alguém chamar [`Engine::stop`].
    pub fn run(&self) {
        while !self.stopping.load(Ordering::Acquire) {
            self.tick();
            // Seguir o diário também deixa espaço reservado para trás, e sem janela nenhuma não há busca para lembrar de devolvê-lo.
            let is_idle = self.clients.load(Ordering::Relaxed) == 0;
            if is_idle {
                self.has_leftover.store(true, Ordering::Relaxed);
            }
            let pause = self.pause(is_idle);
            // No meio de um trabalho o que sobrou vai ser usado de novo daqui a pouco.
            if pause >= BUSY_TICK {
                self.give_back();
            }
            let hurry = self.hurry.lock().unwrap();
            let (mut hurry, _) = self
                .wake
                .wait_timeout_while(hurry, pause, |hurry| !*hurry)
                .unwrap();
            *hurry = false;
        }
        // O que mudou desde a última gravação voltaria pelo diário, mas gravar agora deixa a próxima partida mais rápida.
        let mut state = self.lock();
        if state.catalog.as_ref().is_some_and(|c| c.pending() > 0) {
            state.merge(self);
        }
        if let Some(source) = &mut state.source {
            source.end();
        }
    }

    /// Uma busca grande é dividida entre todos os núcleos, e cada pedaço deixa espaço reservado para trás.
    fn give_back(&self) {
        if self.has_leftover.swap(false, Ordering::Relaxed) {
            crate::memory::give_back();
        }
    }

    fn hurry(&self) {
        *self.hurry.lock().unwrap() = true;
        self.wake.notify_all();
    }

    pub fn stop(&self) {
        self.stopping.store(true, Ordering::Release);
        self.hurry();
    }

    /// Para de vez e solta o índice, para quem o criou poder apagar o arquivo.
    pub fn close(&self) {
        self.stop();
        let mut state = self.lock();
        (state.catalog, state.source) = (None, None);
    }

    /// Atende uma janela até ela fechar.
    pub fn serve(&self, stream: &mut impl Caller) -> io::Result<()> {
        let before = self.clients.fetch_add(1, Ordering::Relaxed);
        let result = if before < MAX_CLIENTS {
            self.converse(stream)
        } else {
            Err(io::Error::other("too many windows"))
        };
        if self.clients.fetch_sub(1, Ordering::Relaxed) == 1 {
            self.give_back();
        }
        result
    }

    fn converse(&self, stream: &mut impl Caller) -> io::Result<()> {
        let mut session = Session::default();
        let mut is_known = false;
        let result = loop {
            let raw = match read_message(stream, MAX_REQUEST) {
                Ok(Some(raw)) => raw,
                Ok(None) => break Ok(()),
                Err(e) => break Err(e),
            };
            let Some(request) = Request::decode(&raw) else {
                let what = io::ErrorKind::InvalidData;
                break Err(io::Error::new(what, "invalid request"));
            };
            if !is_known {
                session.owner = stream.owner();
                session.gate = stream.gate();
                is_known = true;
            }
            let reply = match &request.ask {
                Ask::Latest { words, without } => self.news(stream, words, without, request.count),
                Ask::Disks => self.disks(),
                Ask::Alter(alter) => self.alter(stream, *alter),
                _ => session.answer(self, request),
            };
            let reply = reply.encode();
            if let Err(e) = write_message(stream, &reply) {
                break Err(e);
            }
        };
        session.found = None;
        session.choose(self, Selection::default());
        result
    }

    /// Acerta as pastas de rede de uma pessoa e diz quais já está na hora de ler.
    fn share(&self, owner: u64, folders: &[String], is_hurried: bool) -> Reply {
        let mut state = self.lock();
        if let Some(source) = state.source.as_mut().filter(|_| is_hurried) {
            source.hurry();
        }
        state.follow(self, true);
        let folders: Vec<u64> = folders.iter().map(|folder| folder_code(folder)).collect();
        let Some(catalog) = &state.catalog else {
            self.hurry();
            return Reply::Busy;
        };
        let here: Vec<Option<u64>> = shared_by(catalog, owner).collect();
        let is_gone = |folder: &Option<u64>| folder.is_some_and(|f| !folders.contains(&f));
        let gone: Vec<usize> = (0..here.len()).filter(|at| is_gone(&here[*at])).collect();
        if !gone.is_empty() {
            state.turn(Turn { gone, new: None }, self);
        }
        let is_due = |folder: &u64| {
            let read = state.shared.get(&(owner, *folder));
            !here.contains(&Some(*folder))
                || read.is_none_or(|read| read.is_old(SHARED_REST, is_hurried))
        };
        Reply::Due(folders.iter().map(is_due).collect())
    }

    /// Põe no índice a lista de uma pasta de rede.
    fn receive(&self, owner: u64, folder: u64, listing: Listing, cost: Duration) -> Reply {
        let mut state = self.lock();
        let Some(catalog) = &mut state.catalog else {
            return Reply::Busy;
        };
        let here: Vec<Option<u64>> = shared_by(catalog, owner).collect();
        if let Some(at) = here.iter().position(|here| *here == Some(folder)) {
            catalog.refresh(at as u8, &listing, calendar::now() as u32);
        } else if here.iter().flatten().count() >= MAX_SHARED {
            return Reply::Gone;
        } else {
            // A montagem não precisa segurar as buscas.
            drop(state);
            let path = self.path.with_extension("share");
            let new = match Fresh::of(&listing, path, VolumeInfo::shared(owner, folder)) {
                Ok(new) => Some(new),
                Err(e) => {
                    (self.log)(&format!("could not write the list of a folder: {e}"));
                    return Reply::Gone;
                }
            };
            state = self.lock();
            if state.catalog.is_none() {
                return Reply::Busy;
            }
            let gone = Vec::new();
            state.turn(Turn { gone, new }, self);
        }
        state.shared.insert((owner, folder), Reading::done(cost));
        self.has_leftover.store(true, Ordering::Relaxed);
        Reply::Done
    }
}

/// O número que o sistema dá para "acesso negado".
pub const DENIED: u32 = if IS_UNIX { 13 } else { 5 };

impl<S: Source> Engine<S> {
    fn disks(&self) -> Reply {
        let mut state = self.lock();
        state.follow(self, true);
        let source = state.source.as_ref();
        source.map_or(Reply::Busy, |source| {
            Reply::Disks(source.disks(state.catalog.as_ref()))
        })
    }

    /// Muda os discos do índice, que é de todos os usuários.
    fn alter(&self, stream: &impl Caller, alter: Alter) -> Reply {
        if !stream.is_admin() {
            return Reply::Refused(DENIED);
        }
        let mut state = self.lock();
        let Some(source) = &mut state.source else {
            return Reply::Busy;
        };
        if let Err(e) = source.alter(alter) {
            return Reply::Refused(e.raw_os_error().map_or(1, |code| code as u32));
        }
        (self.log)(&match alter {
            Alter::LeaveOut(serial) => format!("disk {serial:08X} left out by an administrator"),
            Alter::TakeIn(serial) => format!("disk {serial:08X} back in the index"),
            Alter::Again => "reading every disk again".to_owned(),
        });
        // Quem mudou os discos à mão não espera o descanso de uma leitura que falhou antes.
        state.failed = None;
        state.follow(self, true);
        self.hurry();
        Reply::Done
    }

    /// O que mudou por último, a tempo de quem pede saber do que acabou de acontecer.
    fn latest(&self) -> Option<Latest> {
        let mut state = self.lock();
        state.follow(self, true);
        let State {
            catalog: Some(catalog),
            source: Some(source),
            ..
        } = &mut *state
        else {
            self.hurry();
            return None;
        };
        self.has_leftover.store(true, Ordering::Relaxed);
        Some(source.latest(catalog))
    }

    /// O que esta pessoa pode saber do que mudou. Olhar as permissões vai até o disco, e as buscas dos outros não esperam por isso.
    fn news(&self, stream: &impl Caller, words: &str, without: &[String], most: u32) -> Reply {
        let Some(sees) = stream.sight() else {
            return Reply::Gone;
        };
        let most = most.min(MAX_NEWS) as usize;
        self.latest().map_or(Reply::Busy, |latest| {
            Reply::Latest(latest.tell(words, without, most, sees))
        })
    }
}

/// O número de uma pasta de rede. As maiúsculas não importam no caminho.
fn folder_code(folder: &str) -> u64 {
    hash(folder.to_lowercase().as_bytes())
}

/// Para cada volume, a pasta de rede que ele é, se for desta pessoa.
fn shared_by(catalog: &Catalog, owner: u64) -> impl Iterator<Item = Option<u64>> {
    let volumes = catalog.volumes().iter();
    volumes.map(move |v| v.sharing().filter(|s| s.0 == owner).map(|s| s.1))
}

/// Uma lista chegando aos pedaços. Enquanto ela existe, nenhuma outra começa.
struct Parcel {
    bytes: Vec<u8>,
    receiving: Arc<AtomicBool>,
}

impl Parcel {
    fn start(receiving: &Arc<AtomicBool>) -> Option<Self> {
        let is_free = !receiving.swap(true, Ordering::AcqRel);
        is_free.then(|| Self {
            bytes: Vec::new(),
            receiving: receiving.clone(),
        })
    }
}

impl Drop for Parcel {
    fn drop(&mut self) {
        self.receiving.store(false, Ordering::Release);
    }
}

/// O resultado de uma busca, na ordem pedida e sempre da menor para a maior.
enum List {
    /// A ordem por nome já é a do índice, então não precisa de lista.
    Named(Hits),
    Sorted(Vec<u32>),
}

struct Found {
    number: u64,
    list: List,
    space: u64,
    epoch: u64,
    version: u64,
    at: Instant,
    cost: Duration,
    /// O dia em que a busca foi feita, se ela fala de datas. No dia seguinte "hoje" já é outra coisa.
    day: Option<Day>,
    /// Ela conta o tempo a partir de agora, e a resposta envelhece mesmo com o disco parado.
    is_rolling: bool,
    /// De onde saiu esta lista, se foi a janela que a ditou.
    kept: Option<Kept>,
}

impl Found {
    /// Se ainda vale, com o disco nesta versão. Uma busca pesada descansa um pouco antes de se repetir.
    fn is_current(&self, version: u64, today: Day) -> bool {
        if self.kept.as_ref().is_some_and(|kept| !kept.is_over) {
            return true;
        }
        let age = self.at.elapsed();
        let is_old = self.is_rolling && age >= CLOCK_REST.max(self.cost * REST);
        self.day.is_none_or(|day| day == today)
            && !is_old
            && (self.version == version || age < self.cost * REST)
    }

    fn len(&self) -> usize {
        match &self.list {
            List::Named(hits) => hits.len(),
            List::Sorted(items) => items.len(),
        }
    }

    fn page(&self, range: Range<usize>, descending: bool) -> Vec<u32> {
        let len = self.len();
        let range = range.start.min(len)..range.end.min(len);
        let from_start = if descending {
            len - range.end..len - range.start
        } else {
            range
        };
        let mut items = match &self.list {
            List::Named(hits) => hits.page(from_start),
            List::Sorted(items) => items[from_start].to_vec(),
        };
        if descending {
            items.reverse();
        }
        items
    }

    /// Os itens escolhidos, pulando `range.start` deles e parando depois de `range.len()`. Nem todos ainda são o que eram.
    fn pick(&self, chosen: &Chosen, range: Range<usize>, descending: bool) -> Vec<u32> {
        let (mut skip, mut left) = (range.start, range.len());
        let mut out = Vec::new();
        for piece in chosen.ranges() {
            let len = piece.len();
            if skip >= len {
                skip -= len;
                continue;
            }
            let start = piece.start as usize + skip;
            let count = (len - skip).min(left);
            out.extend(self.page(start..start + count, descending));
            (skip, left) = (0, left - count);
            if left == 0 {
                break;
            }
        }
        out
    }

    /// O mesmo que [`Found::pick`], só com os itens que não foram apagados nem trocaram de nome.
    fn take(
        &self,
        catalog: &Catalog,
        chosen: &Chosen,
        range: Range<usize>,
        descending: bool,
    ) -> Vec<u32> {
        let mut out = self.pick(chosen, range, descending);
        out.retain(|item| catalog.is_same(*item, self.version));
        out
    }

    /// Por onde anda agora cada item desta lista, se ainda existir.
    fn tracker(&self, catalog: &Catalog) -> impl Fn(u32) -> Option<u32> {
        let renamed: HashMap<u32, u32> = catalog.renamed_since(self.version).collect();
        move |item: u32| {
            if catalog.is_same(item, self.version) {
                Some(item)
            } else {
                renamed.get(&item).copied()
            }
        }
    }

    /// Onde foi parar, na lista `new`, o que estava escolhido nesta. Quem trocou de nome continua escolhido, e quem sumiu do disco ou saiu da busca fica de fora.
    fn follow(
        &self,
        catalog: &Catalog,
        new: &Found,
        old: &Selection,
        descending: bool,
    ) -> Selection {
        let now = self.tracker(catalog);
        let mut wanted = vec![0u64; catalog.numbers() / 64 + 1];
        let all = 0..old.items.len() as usize;
        let items = self.pick(&old.items, all, descending);
        for item in items.into_iter().filter_map(&now) {
            let at = catalog.number(item);
            wanted[at / 64] |= 1 << (at & 63);
        }
        let item_at = |at: Option<u32>| {
            let at = at? as usize;
            now(*self.page(at..at + 1, descending).first()?)
        };
        let (focus, anchor) = (item_at(old.focus), item_at(old.anchor));
        let mut out = Selection::default();
        for first in (0..new.len()).step_by(STRETCH) {
            let items = new.page(first..first + STRETCH, descending);
            for (at, item) in (first as u32..).zip(items) {
                let number = catalog.number(item);
                if wanted[number / 64] >> (number & 63) & 1 == 1 {
                    out.items.push(at);
                }
                if focus == Some(item) {
                    out.focus = Some(at);
                }
                if anchor == Some(item) {
                    out.anchor = Some(at);
                }
            }
        }
        if out.items.ranges().len() > MAX_RANGES {
            return Selection::default();
        }
        out
    }
}

/// Quantos itens são percorridos de cada vez, para não copiar a lista inteira.
const STRETCH: usize = 1 << 14;

/// As pastas em que uma pessoa não pode ver nada, na numeração do catálogo.
#[derive(Default)]
struct Shut {
    /// De que catálogo é esta resposta, e de quando nele.
    at: Option<(u64, u64)>,
    folders: Vec<usize>,
}

/// De quantas pastas se pergunta de cada vez, para os caminhos delas não encherem a memória.
const ASKED: usize = 4096;

impl Shut {
    /// Pergunta de novo só depois que alguma pasta mudou. Devolve se a resposta é outra.
    fn update(&mut self, catalog: &Catalog, epoch: u64, gate: Option<&Gate>) -> bool {
        let now = Some((epoch, catalog.fences()));
        if self.at == now {
            return false;
        }
        let mut out = catalog.trashes();
        if let Some(gate) = gate {
            for some in catalog.shut_folders().chunks(ASKED) {
                let paths: Vec<Vec<u8>> = some.iter().map(|folder| catalog.path(*folder)).collect();
                let all = some.iter().zip(gate(&paths));
                out.extend(
                    all.filter(|(_, is_open)| !is_open)
                        .map(|(folder, _)| *folder),
                );
            }
        }
        let folders = out.into_iter().map(|folder| catalog.slot(folder)).collect();
        self.at = now;
        std::mem::replace(&mut self.folders, folders) != self.folders
    }
}

/// A busca em andamento de uma janela.
#[derive(Default)]
struct Session {
    search: Search,
    found: Option<Found>,
    /// A lista que a janela ainda tem na tela, quando já há uma mais nova. As posições que ela disser são desta.
    older: Option<Found>,
    /// O que está escolhido, nas posições de `found`.
    selection: Selection,
    /// Quem está perguntando.
    owner: Option<u64>,
    /// Quem diz o que ela não pode ver, e a última resposta.
    gate: Option<Gate>,
    shut: Shut,
    parcel: Option<Parcel>,
    /// As posições que a janela já ditou e que ainda não valem.
    draft: Draft,
    /// Se esta janela conta em `Engine::choosing`.
    is_choosing: bool,
}

impl Session {
    /// A lista com este número, se ela ainda estiver guardada. A de onde saiu uma ditada também está.
    fn held(&self, number: u64) -> Option<&Found> {
        let lists = [&self.found, &self.older].into_iter().flatten();
        let bases = lists.clone().filter_map(|f| Some(&*f.kept.as_ref()?.base));
        lists.chain(bases).find(|f| f.number == number)
    }

    fn choose<S: Source>(&mut self, engine: &Engine<S>, selection: Selection) {
        self.selection = selection;
        // Quem está no meio de ler arquivos um por um também perderia tudo com a numeração trocada.
        let kept = self.found.as_ref().and_then(|f| f.kept.as_ref());
        let is = self.selection.items.len() > 1 || kept.is_some_and(|kept| !kept.is_over);
        let was = std::mem::replace(&mut self.is_choosing, is);
        if is && !was {
            engine.choosing.fetch_add(1, Ordering::Relaxed);
        } else if was && !is {
            engine.choosing.fetch_sub(1, Ordering::Relaxed);
        }
    }

    fn answer<S: Source>(&mut self, engine: &Engine<S>, request: Request) -> Reply {
        match (request.ask, self.owner) {
            // No Linux o índice é uma árvore só, e uma pasta de rede de alguém não caberia nela.
            (Ask::Shared { .. } | Ask::Share { .. }, _) if cfg!(unix) => Reply::Gone,
            (Ask::Shared { .. } | Ask::Share { .. }, None) => Reply::Gone,
            (
                Ask::Shared {
                    folders,
                    is_hurried,
                },
                Some(owner),
            ) => engine.share(owner, &folders, is_hurried),
            (
                Ask::Share {
                    folder,
                    bytes,
                    is_first,
                    is_last,
                    cost,
                },
                Some(owner),
            ) => {
                if is_first {
                    self.parcel = None;
                    self.parcel = Parcel::start(&engine.receiving);
                    if self.parcel.is_none() {
                        return Reply::Busy;
                    }
                }
                let Some(mut parcel) = self.parcel.take() else {
                    return Reply::Gone;
                };
                if parcel.bytes.len() + bytes.len() > LARGEST * 2 {
                    return Reply::Gone;
                }
                parcel.bytes.extend(bytes);
                if !is_last {
                    self.parcel = Some(parcel);
                    return Reply::Done;
                }
                let bytes = std::mem::take(&mut parcel.bytes);
                let cost = Duration::from_millis(cost.into());
                Listing::from_bytes(bytes).map_or(Reply::Gone, |listing| {
                    engine.receive(owner, folder_code(&folder), listing, cost)
                })
            }
            (Ask::Keep(keep), _) => {
                self.keep(engine, keep, request.list, request.first, request.count)
            }
            (Ask::News, _) => self.news(engine, request.list),
            (ask, _) => self.show(engine, Request { ask, ..request }),
        }
    }

    /// Responde a um pedido sobre a lista que está na tela.
    fn show<S: Source>(&mut self, engine: &Engine<S>, request: Request) -> Reply {
        let descending = self.search.descending;
        let first = request.first as usize;
        let count = request.count.min(MAX_ROWS) as usize;
        let range = first..first.saturating_add(count);

        let mut state = engine.lock();
        state.follow(engine, true);
        let epoch = state.epoch;
        for list in [&mut self.found, &mut self.older] {
            if state.catalog.is_none() || list.as_ref().is_some_and(|f| f.epoch != epoch) {
                *list = None;
            }
        }
        let Some(catalog) = &state.catalog else {
            if let Ask::Search(search) = request.ask {
                self.search = search;
            }
            engine.hurry();
            return Reply::Busy;
        };

        let is_refresh = matches!(request.ask, Ask::Refresh(_));
        let mut selection = Selection::default();
        match request.ask {
            Ask::Search(search) => {
                self.search = search;
                (self.found, self.older) = (None, None);
                self.draft = Draft::default();
            }
            Ask::Refresh(given) => selection = given,
            Ask::Rows => {
                // Quem rola a lista precisa que as posições continuem as mesmas, mesmo que o disco já tenha mudado.
                if let Some(found) = self.held(request.list) {
                    return self.reply(catalog, found, range, &Selection::default(), 0);
                }
            }
            Ask::Take(chosen) => {
                let Some(found) = self.held(request.list) else {
                    return Reply::Gone;
                };
                let items = found.take(catalog, &chosen, range, descending);
                return Reply::Taken(items.into_iter().map(|i| row(catalog, i)).collect());
            }
            Ask::Shared { .. }
            | Ask::Share { .. }
            | Ask::Latest { .. }
            | Ask::Disks
            | Ask::Alter(_)
            | Ask::Keep(_)
            | Ask::News => return Reply::Gone,
        }

        let is_other = self.shut.update(catalog, epoch, self.gate.as_ref());
        let is_current = !is_other
            && self
                .found
                .as_ref()
                .is_some_and(|f| f.is_current(catalog.version(), calendar::today()));
        let is_shown = |f: &Option<Found>| f.as_ref().is_some_and(|f| f.number == request.list);
        // A janela já mostra a lista nova, e uma ordenação inteira pesa.
        if is_refresh && is_shown(&self.found) {
            self.older = None;
        }
        if is_refresh && is_current && is_shown(&self.found) && selection == self.selection {
            return Reply::Same;
        }
        if !is_current {
            let mut new = self.run(catalog, epoch, engine.number());
            if let Some(old) = &self.found {
                let now = state.source.as_ref().map_or(0, Source::now);
                new = old.again(catalog, new, engine.number(), now, descending);
            }
            let old = self.found.replace(new);
            if is_shown(&old) {
                self.older = old;
            }
            engine.has_leftover.store(true, Ordering::Relaxed);
        }
        let Some(found) = &self.found else {
            return Reply::Busy;
        };
        let had_choice = !selection.items.is_empty();
        if found.number != request.list {
            selection = match self.held(request.list) {
                Some(older) => older.follow(catalog, found, &selection, self.search.descending),
                None => Selection::default(),
            };
        }
        let chosen = selection.items.len() as usize;
        let chosen_space = if chosen < 2 {
            0
        } else if chosen == found.len() {
            found.space
        } else {
            let descending = self.search.descending;
            catalog.space_of(&found.take(catalog, &selection.items, 0..chosen, descending))
        };
        let reply = self.reply(catalog, found, range, &selection, chosen_space);
        // Sem nada escolhido, guardar uma ordenação inteira só por garantia não vale a memória.
        let is_light = matches!(
            self.older,
            Some(Found {
                list: List::Named(_),
                ..
            })
        );
        if !is_shown(&self.older) || (!had_choice && !is_light) {
            self.older = None;
        }
        self.choose(engine, selection);
        reply
    }

    fn reply(
        &self,
        catalog: &Catalog,
        found: &Found,
        range: Range<usize>,
        selection: &Selection,
        chosen_space: u64,
    ) -> Reply {
        let first = range.start as u32;
        let show = |item: u32| {
            let is_other =
                Catalog::as_recent(item).is_some() && !catalog.is_same(item, found.version);
            // O lugar já é de outro arquivo, e mostrar o nome dele aqui seria mentira.
            if is_other {
                Row::default()
            } else {
                row(catalog, item)
            }
        };
        let items = found.page(range, self.search.descending);
        let results = Results {
            list: found.number,
            total: found.len() as u32,
            space: found.space,
            selection: selection.clone(),
            chosen_space,
            first,
            rows: items.into_iter().map(show).collect(),
        };
        match &found.kept {
            Some(kept) => Reply::Kept(results, kept.has_news()),
            None => Reply::Results(results),
        }
    }

    /// As pastas de rede das outras pessoas, ou todas se a busca é só neste computador. Quem as leu foram elas, com a permissão delas.
    fn not_mine(&self, catalog: &Catalog) -> Vec<usize> {
        let is_mine = |owner| Some(owner) == self.owner && !self.search.is_local;
        let volumes = catalog.volumes().iter();
        let others = volumes.filter(|v| v.sharing().is_some_and(|s| !is_mine(s.0)));
        others.map(|v| v.root as usize).collect()
    }

    fn run(&self, catalog: &Catalog, epoch: u64, number: u64) -> Found {
        let start = Instant::now();
        let calendar = Calendar::now(self.search.habits);
        let query = Query::read_as(&self.search.text, self.search.manners, &calendar)
            .only(self.search.kind)
            .without(&self.search.without)
            .hiding(self.not_mine(catalog))
            .shutting(&self.shut.folders);
        let hits = catalog.search(&query);
        let (len, most) = (hits.len(), query.most().unwrap_or(usize::MAX));
        // Os que ficam são os primeiros que a pessoa veria, e na ordem inversa eles estão no fim.
        let kept = if self.search.descending {
            len.saturating_sub(most)..len
        } else {
            0..len.min(most)
        };
        let is_cut = kept.len() < len;
        let mut space = if is_cut { 0 } else { catalog.space(&hits) };
        let list = match self.search.order {
            Order::Name if !is_cut => List::Named(hits),
            Order::Name => List::Sorted(hits.page(kept)),
            order => {
                let mut items = catalog.sorted(&hits, order);
                if is_cut {
                    items = items[kept].to_vec();
                }
                List::Sorted(items)
            }
        };
        if let List::Sorted(items) = &list
            && is_cut
        {
            space = catalog.space_of(items);
        }
        Found {
            number,
            list,
            space,
            epoch,
            version: catalog.version(),
            at: Instant::now(),
            cost: start.elapsed(),
            is_rolling: query.is_rolling(),
            day: query.has_date().then_some(calendar.today),
            kept: None,
        }
    }
}

fn row(catalog: &Catalog, item: u32) -> Row {
    let data = catalog.facts(item);
    let parent = catalog.parent(item);
    let mut name = Vec::new();
    catalog.read_name(item, &mut name);
    Row {
        is_dir: catalog.is_dir(item),
        size: data.size,
        modified: data.modified,
        created: data.created,
        accessed: data.accessed,
        seen: data.seen,
        attributes: data.attributes & KEPT,
        name,
        folder: if parent == item {
            Vec::new()
        } else {
            catalog.path(parent)
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busca_por_data_nao_atravessa_a_meia_noite() {
        let found = |day| Found {
            number: 1,
            list: List::Sorted(Vec::new()),
            space: 0,
            epoch: 0,
            version: 7,
            at: Instant::now(),
            cost: Duration::ZERO,
            day,
            is_rolling: false,
            kept: None,
        };
        assert!(found(Some(100)).is_current(7, 100));
        assert!(!found(Some(100)).is_current(7, 101));
        assert!(!found(Some(100)).is_current(8, 100));
        // Sem data na busca, só o disco importa.
        assert!(found(None).is_current(7, 101));

        // As últimas duas horas são outras daqui a pouco, mas não a cada pergunta da janela.
        let mut last = found(Some(100));
        last.is_rolling = true;
        assert!(last.is_current(7, 100));
        last.at -= CLOCK_REST;
        assert!(!last.is_current(7, 100));
        last.cost = CLOCK_REST;
        assert!(last.is_current(7, 100));
        last.is_rolling = false;
        assert!(last.is_current(7, 100));
    }
}
