//! O lado do serviço: mantém um catálogo em dia e responde às janelas.
//!
//! De onde vêm os itens é detalhe de [`Source`]. No serviço são os discos de verdade; nos testes, os simulados.

use crate::calendar::{self, Calendar, Day};
use crate::catalog::Catalog;
use crate::chosen::{Chosen, MAX_RANGES, Selection};
use crate::protocol::{
    Ask, MAX_REQUEST, MAX_ROWS, Reply, Request, Results, Row, Search, read_message, write_message,
};
use crate::search::{Hits, Order, Query};
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

/// Acima disso as mudanças em memória pesam mais que o custo de gravar um índice novo.
const MERGE_AT: usize = 20_000;
/// Gravar o índice troca a numeração dos itens, e com ela se perde o que estiver escolhido nas janelas. Com vários itens escolhidos a gravação espera até este múltiplo.
const WAIT_FOR_CHOICE: usize = 4;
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
    /// Janelas com mais de um item escolhido.
    choosing: AtomicUsize,
    /// Número da próxima lista.
    lists: AtomicU64,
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

    #[cfg(test)]
    pub(crate) fn pending(&self) -> usize {
        self.lock().catalog.as_ref().map_or(0, Catalog::pending)
    }

    #[cfg(test)]
    pub(crate) fn merge_after(&self, changes: usize) {
        self.lock().merge_at = changes;
    }

    fn lock(&self) -> MutexGuard<'_, State<S>> {
        self.state.lock().unwrap()
    }

    /// Um passo da manutenção: acompanha os discos, lê tudo de novo se for preciso e grava o índice quando há muita mudança em memória.
    pub fn tick(&self) {
        let mut state = self.lock();
        state.follow(self.log);
        if let Some(catalog) = &state.catalog {
            let patience = match self.choosing.load(Ordering::Relaxed) {
                0 => 1,
                _ => WAIT_FOR_CHOICE,
            };
            if catalog.pending() > state.merge_at.saturating_mul(patience) {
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
            let reply = session.answer(self, request).encode();
            if let Err(e) = write_message(stream, &reply) {
                break Err(e);
            }
        };
        session.choose(self, Selection::default());
        result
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
}

impl Found {
    /// Se ainda vale, com o disco nesta versão. Uma busca pesada descansa um pouco antes de se repetir.
    fn is_current(&self, version: u64, today: Day) -> bool {
        self.day.is_none_or(|day| day == today)
            && (self.version == version || self.at.elapsed() < self.cost * REST)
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

    /// Onde foi parar, na lista `new`, o que estava escolhido nesta. Quem trocou de nome continua escolhido, e quem sumiu do disco ou saiu da busca fica de fora.
    fn follow(
        &self,
        catalog: &Catalog,
        new: &Found,
        old: &Selection,
        descending: bool,
    ) -> Selection {
        let renamed: HashMap<u32, u32> = catalog.renamed_since(self.version).collect();
        let now = |item: u32| {
            if catalog.is_same(item, self.version) {
                Some(item)
            } else {
                renamed.get(&item).copied()
            }
        };
        let mut wanted = vec![0u64; catalog.numbers() / 64 + 1];
        let all = 0..old.items.len() as usize;
        let items = self.pick(&old.items, all, descending);
        for item in items.into_iter().filter_map(now) {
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

/// A busca em andamento de uma janela.
#[derive(Default)]
struct Session {
    search: Search,
    found: Option<Found>,
    /// A lista que a janela ainda tem na tela, quando já há uma mais nova. As posições que ela disser são desta.
    older: Option<Found>,
    /// O que está escolhido, nas posições de `found`.
    selection: Selection,
}

impl Session {
    /// A lista com este número, se ela ainda estiver guardada.
    fn held(&self, number: u64) -> Option<&Found> {
        let lists = [&self.found, &self.older].into_iter().flatten();
        lists.into_iter().find(|f| f.number == number)
    }

    fn choose<S: Source>(&mut self, engine: &Engine<S>, selection: Selection) {
        let (was, is) = (self.selection.items.len() > 1, selection.items.len() > 1);
        if is && !was {
            engine.choosing.fetch_add(1, Ordering::Relaxed);
        } else if was && !is {
            engine.choosing.fetch_sub(1, Ordering::Relaxed);
        }
        self.selection = selection;
    }

    fn answer<S: Source>(&mut self, engine: &Engine<S>, request: Request) -> Reply {
        let descending = self.search.descending;
        let first = request.first as usize;
        let count = request.count.min(MAX_ROWS) as usize;
        let range = first..first.saturating_add(count);

        let mut state = engine.lock();
        state.follow(engine.log);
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
        }

        let is_current = self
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
            let number = engine.lists.fetch_add(1, Ordering::Relaxed);
            let old = self.found.replace(self.run(catalog, epoch, number));
            if is_shown(&old) {
                self.older = old;
            }
            engine.has_searched.store(true, Ordering::Relaxed);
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
        Reply::Results(Results {
            list: found.number,
            total: found.len() as u32,
            space: found.space,
            selection: selection.clone(),
            chosen_space,
            first,
            rows: items.into_iter().map(show).collect(),
        })
    }

    fn run(&self, catalog: &Catalog, epoch: u64, number: u64) -> Found {
        let start = Instant::now();
        let calendar = Calendar::now(self.search.habits);
        let query = Query::read(&self.search.text, &calendar)
            .only(self.search.kind)
            .without(&self.search.without);
        let hits = catalog.search(&query);
        let space = catalog.space(&hits);
        let list = match self.search.order {
            Order::Name => List::Named(hits),
            order => List::Sorted(catalog.sorted(&hits, order)),
        };
        Found {
            number,
            list,
            space,
            epoch,
            version: catalog.version(),
            at: Instant::now(),
            cost: start.elapsed(),
            day: query.has_date().then_some(calendar.today),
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
        };
        assert!(found(Some(100)).is_current(7, 100));
        assert!(!found(Some(100)).is_current(7, 101));
        assert!(!found(Some(100)).is_current(8, 100));
        // Sem data na busca, só o disco importa.
        assert!(found(None).is_current(7, 101));
    }
}
