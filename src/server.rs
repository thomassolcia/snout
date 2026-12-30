//! O lado do serviço: mantém um catálogo em dia e responde às janelas.
//!
//! De onde vêm os itens é detalhe de [`Source`]. No serviço são os discos de verdade; nos testes, os simulados.

use crate::catalog::Catalog;
use crate::protocol::{
    Ask, MAX_REQUEST, MAX_ROWS, Reply, Request, Row, Search, read_message, write_message,
};
use crate::search::{Hits, Order, Query};
use std::io::{self, Read, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Acima disso as mudanças em memória pesam mais que o custo de gravar um índice novo.
const MERGE_AT: usize = 20_000;
/// Intervalo entre as consultas ao diário com alguma janela aberta e sem nenhuma. Cada pedido também consulta, então isto só impede que o atraso se acumule.
const BUSY_TICK: Duration = Duration::from_secs(1);
const IDLE_TICK: Duration = Duration::from_secs(15);
/// Descanso depois de uma leitura completa que falhou.
const SCAN_REST: Duration = Duration::from_secs(10);
/// Janelas atendidas ao mesmo tempo.
const MAX_CLIENTS: usize = 32;
/// Uma busca só é refeita sozinha depois de passar este múltiplo do tempo que ela custou.
const REST: u32 = 20;

pub trait Source: Send {
    /// Lê tudo e grava um índice novo.
    fn scan(&mut self, index: &Path) -> io::Result<()>;

    /// Traz o catálogo até agora. `false` se só uma leitura completa resolver.
    fn follow(&mut self, catalog: &mut Catalog) -> io::Result<bool>;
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
}

pub struct Engine<S> {
    path: PathBuf,
    state: Mutex<State<S>>,
    clients: AtomicUsize,
    stopping: AtomicBool,
    hurry: Mutex<bool>,
    wake: Condvar,
    /// Houve busca desde a última vez que a memória que sobrou foi devolvida.
    has_searched: AtomicBool,
    log: fn(&str),
}

impl<S: Source> State<S> {
    /// Deixa o catálogo em dia. Sem catálogo no fim, falta uma leitura completa.
    fn follow(&mut self, log: fn(&str)) {
        let (Some(catalog), Some(source)) = (&mut self.catalog, &mut self.source) else {
            return;
        };
        match source.follow(catalog) {
            Ok(true) => self.complaint.clear(),
            Ok(false) => self.catalog = None,
            Err(e) => self.complain(log, format!("could not follow the disks: {e}")),
        }
    }

    /// Um disco com problema falha a cada tentativa, e repetir a mesma linha só enche o registro.
    fn complain(&mut self, log: fn(&str), text: String) {
        if self.complaint != text {
            log(&text);
            self.complaint = text;
        }
    }

    fn merge(&mut self, path: &Path, log: fn(&str)) {
        let Some(catalog) = self.catalog.take() else {
            return;
        };
        self.epoch += 1;
        self.catalog = match catalog.merge(path) {
            Ok(catalog) => Some(catalog),
            Err(e) => {
                // O índice anterior continua inteiro, e o que faltar volta pelo diário. Só não vale insistir logo em seguida.
                log(&format!("could not write the index: {e}"));
                self.merge_at = self.merge_at.saturating_mul(2);
                Catalog::open(path).ok()
            }
        };
    }
}

impl<S: Source> Engine<S> {
    /// Aproveita o índice de `path` se ele existir e servir.
    pub fn new(path: PathBuf, source: S, log: fn(&str)) -> Self {
        Self {
            state: Mutex::new(State {
                catalog: Catalog::open(&path).ok(),
                source: Some(source),
                epoch: 0,
                merge_at: MERGE_AT,
                failed: None,
                complaint: String::new(),
            }),
            path,
            clients: AtomicUsize::new(0),
            stopping: AtomicBool::new(false),
            hurry: Mutex::new(false),
            wake: Condvar::new(),
            has_searched: AtomicBool::new(false),
            log,
        }
    }

    fn lock(&self) -> MutexGuard<'_, State<S>> {
        self.state.lock().unwrap()
    }

    /// Um passo da manutenção: acompanha os discos, lê tudo de novo se for preciso e grava o índice quando há muita mudança em memória.
    pub fn tick(&self) {
        let mut state = self.lock();
        state.follow(self.log);
        if let Some(catalog) = &state.catalog {
            if catalog.pending() > state.merge_at {
                state.merge(&self.path, self.log);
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

    /// Faz a manutenção até alguém chamar [`Engine::stop`].
    pub fn run(&self) {
        while !self.stopping.load(Ordering::Acquire) {
            self.tick();
            self.give_back();
            let pause = if self.clients.load(Ordering::Relaxed) > 0 {
                BUSY_TICK
            } else {
                IDLE_TICK
            };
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
            state.merge(&self.path, self.log);
        }
    }

    /// Uma busca grande é dividida entre todos os núcleos, e cada pedaço deixa espaço reservado para trás.
    fn give_back(&self) {
        if self.has_searched.swap(false, Ordering::Relaxed) {
            #[cfg(windows)]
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

    /// Atende uma janela até ela fechar.
    pub fn serve(&self, stream: &mut (impl Read + Write)) -> io::Result<()> {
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

    fn converse(&self, stream: &mut (impl Read + Write)) -> io::Result<()> {
        let mut session = Session::default();
        while let Some(raw) = read_message(stream, MAX_REQUEST)? {
            let request = Request::decode(&raw)
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "invalid request"))?;
            write_message(stream, &session.answer(self, request).encode())?;
        }
        Ok(())
    }
}

/// O resultado de uma busca, na ordem pedida e sempre da menor para a maior.
enum List {
    /// A ordem por nome já é a do índice, então não precisa de lista.
    Named(Hits),
    Sorted(Vec<u32>),
}

struct Found {
    list: List,
    space: u64,
    epoch: u64,
    version: u64,
    at: Instant,
    cost: Duration,
}

impl Found {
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
}

/// A busca em andamento de uma janela.
#[derive(Default)]
struct Session {
    search: Search,
    found: Option<Found>,
}

impl Session {
    fn answer<S: Source>(&mut self, engine: &Engine<S>, request: Request) -> Reply {
        let wants_all = match request.ask {
            Ask::Search(search) => {
                self.search = search;
                self.found = None;
                true
            }
            Ask::Rows => true,
            Ask::Refresh => false,
        };
        let mut state = engine.lock();
        state.follow(engine.log);
        let epoch = state.epoch;
        let Some(catalog) = &state.catalog else {
            self.found = None;
            engine.hurry();
            return Reply::Busy;
        };
        let is_current = self.found.as_ref().is_some_and(|f| {
            f.epoch == epoch && (f.version == catalog.version() || f.at.elapsed() < f.cost * REST)
        });
        if is_current && !wants_all {
            return Reply::Same;
        }
        if !is_current {
            self.found = Some(self.run(catalog, epoch));
            engine.has_searched.store(true, Ordering::Relaxed);
        }
        let Some(found) = &self.found else {
            return Reply::Busy;
        };
        let first = request.first as usize;
        let count = request.count.min(MAX_ROWS) as usize;
        let items = found.page(first..first.saturating_add(count), self.search.descending);
        Reply::Results {
            total: found.len() as u32,
            space: found.space,
            first: request.first,
            rows: items.into_iter().map(|i| row(catalog, i)).collect(),
        }
    }

    fn run(&self, catalog: &Catalog, epoch: u64) -> Found {
        let start = Instant::now();
        let query = Query::parse(&self.search.text).only(self.search.kind);
        let hits = catalog.search(&query);
        let space = catalog.space(&hits);
        let list = match self.search.order {
            Order::Name => List::Named(hits),
            order => List::Sorted(catalog.sorted(&hits, order)),
        };
        Found {
            list,
            space,
            epoch,
            version: catalog.version(),
            at: Instant::now(),
            cost: start.elapsed(),
        }
    }
}

fn row(catalog: &Catalog, item: u32) -> Row {
    let (size, modified) = catalog.data(item);
    let parent = catalog.parent(item);
    let mut name = Vec::new();
    catalog.read_name(item, &mut name);
    Row {
        is_dir: catalog.is_dir(item),
        size,
        modified,
        name,
        folder: if parent == item {
            Vec::new()
        } else {
            catalog.path(parent)
        },
    }
}
