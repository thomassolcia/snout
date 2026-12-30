//! O lado da janela: uma thread conversa com o serviço, e a tela só olha o último resultado que chegou.
//!
//! Assim a janela nunca trava esperando, nem com o serviço parado ou lendo os discos. Se a pessoa digita mais rápido do que as respostas chegam, só a última busca é enviada.

use crate::changes::News;
use crate::chosen::{Chosen, Selection};
use crate::pipe::{Stream, connect};
use crate::protocol::{
    Alter, Ask, DiskInfo, Keep, MAX_NEWS, MAX_PLACES, MAX_REPLY, MAX_ROWS, MAX_TEXT, Reply,
    Request, Results, Row, Search, read_message, write_message,
};
use std::collections::VecDeque;
use std::io;
use std::ops::Range;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// Intervalo entre as perguntas "mudou alguma coisa?", e entre tentativas com o serviço fora do ar ou ainda lendo os discos.
const REFRESH: Duration = Duration::from_secs(1);
const RETRY: Duration = Duration::from_millis(300);
/// Quando a própria janela mudou um arquivo, o serviço leva alguns milissegundos para notar. Por um instante se pergunta mais vezes, para a lista não mostrar por um segundo o que já não existe.
const SOON: Duration = Duration::from_millis(50);
const LOOKS: u32 = 6;
/// Quantas vezes quem quer a lista inteira pergunta de novo com o serviço ainda lendo os discos.
const TRIES: u32 = 100;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Status {
    /// Ainda sem nenhuma resposta.
    #[default]
    Starting,
    Offline,
    Busy,
    Ready,
}

/// O que há para mostrar: o tamanho da lista e o pedaço dela que já chegou.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    pub status: Status,
    /// Número da busca que deu este resultado.
    pub serial: u64,
    /// Número da lista, que muda quando a posição dos itens pode ter mudado.
    pub list: u64,
    pub total: u32,
    /// Espaço ocupado por todos os achados.
    pub space: u64,
    pub first: u32,
    pub rows: Vec<Row>,
    /// A escolha que o serviço já conhece: o número que [`Client::choose`] deu a ela, onde ela está nesta lista e quanto ocupa.
    pub revision: u64,
    pub selection: Selection,
    pub chosen_space: u64,
    /// Quantos o serviço achou, à espera de alguém dizer quais ficam. Até lá a lista aparece vazia.
    pub base: Option<u32>,
    /// A janela ditou esta lista, e se há itens que ela ainda não olhou.
    pub is_kept: bool,
    pub has_news: bool,
    asked: Range<u32>,
}

impl View {
    fn of(results: Results, serial: u64, request: &Request) -> Self {
        Self {
            status: Status::Ready,
            serial,
            list: results.list,
            total: results.total,
            space: results.space,
            first: results.first,
            rows: results.rows,
            revision: 0,
            selection: results.selection,
            chosen_space: results.chosen_space,
            base: None,
            is_kept: false,
            has_news: false,
            asked: request.first..request.first + request.count,
        }
    }

    pub fn row(&self, at: u32) -> Option<&Row> {
        self.rows.get(at.checked_sub(self.first)? as usize)
    }

    /// Uma lista à espera de alguém dizer quais dos `base` ficam ou, sem eles, uma que já foi ditada.
    pub fn waiting(serial: u64, list: u64, base: Option<u32>) -> Self {
        Self {
            status: Status::Ready,
            serial,
            list,
            base,
            is_kept: base.is_none(),
            ..Self::default()
        }
    }

    /// O mesmo resultado sem nenhum item, para quem só quer ver a lista depois de buscar.
    pub fn emptied(&self) -> Self {
        Self {
            status: self.status,
            serial: self.serial,
            list: self.list,
            revision: self.revision,
            ..Self::default()
        }
    }

    fn covers(&self, range: &Range<u32>) -> bool {
        let end = range.end.min(self.total);
        self.asked == *range
            || range.start >= end
            || (self.first <= range.start && end <= self.first + self.rows.len() as u32)
    }

    /// Onde foi parar um item que estava na posição `at`, se ainda estiver no pedaço que chegou.
    pub fn find(&self, at: u32, row: &Row) -> Option<u32> {
        let is_same = |r: &Row| r.name == row.name && r.folder == row.folder;
        if self.row(at).is_some_and(is_same) {
            return Some(at);
        }
        let place = self.rows.iter().position(is_same)?;
        Some(self.first + place as u32)
    }
}

struct Wish {
    search: Search,
    serial: u64,
    /// O serviço só responde a uma parte da busca. O que ele achar fica escondido até alguém dizer o que fica.
    is_partial: bool,
    range: Range<u32>,
    /// Com a janela minimizada não há por que perguntar nada.
    paused: bool,
    closed: bool,
    /// Quantas perguntas ainda são feitas com pressa.
    hurry: u32,
    view: Arc<View>,
    /// O que está escolhido na tela, nas posições da lista `chosen_in`. Revisão zero quer dizer que ninguém escolheu nada nesta busca.
    selection: Selection,
    chosen_in: u64,
    revision: u64,
    last_revision: u64,
    /// O pedido dos itens escolhidos inteiros, e a resposta dele. O número separa a resposta de um pedido que a janela já desistiu de esperar.
    errand: Option<(u64, u64, Chosen)>,
    taken: Option<(u64, Option<Vec<Row>>)>,
    last_errand: u64,
    /// O que um [`Helper`] quer perguntar nesta conexão, e o que já foi respondido.
    chores: VecDeque<(u64, Request)>,
    done: Vec<(u64, Option<Reply>)>,
}

/// O próximo trabalho da thread.
enum Task {
    Ask {
        serial: u64,
        revision: u64,
        is_partial: bool,
        request: Request,
    },
    Take {
        errand: u64,
        list: u64,
        chosen: Chosen,
    },
    Chore {
        serial: u64,
        number: u64,
        request: Request,
    },
}

struct Shared {
    wish: Mutex<Wish>,
    changed: Condvar,
    arrived: Condvar,
}

pub struct Client(Arc<Shared>);

/// Quem passa pela lista de uma busca por fora da janela, em outra thread, usando a mesma conexão. Só pergunta quando a janela não tem nada para pedir.
pub struct Helper {
    shared: Arc<Shared>,
    serial: u64,
}

impl Client {
    /// `notify` é chamado de outra thread sempre que há algo novo para mostrar.
    pub fn start(pipe: String, notify: impl Fn() + Send + 'static) -> Self {
        let shared = Arc::new(Shared::new());
        let worker = shared.clone();
        std::thread::spawn(move || worker.work(&pipe, notify));
        Self(shared)
    }

    pub fn view(&self) -> Arc<View> {
        self.0.wish.lock().unwrap().view.clone()
    }

    /// A última busca pedida, para quem vai repeti-la por conta própria.
    pub fn asked(&self) -> Search {
        self.0.wish.lock().unwrap().search.clone()
    }

    /// Troca a busca e volta para o começo da lista. Devolve o número dela.
    pub fn search(&self, search: Search) -> u64 {
        self.search_part(search, false)
    }

    /// O mesmo, para uma busca que o serviço não sabe responder inteira se `is_partial`.
    pub fn search_part(&self, mut search: Search, is_partial: bool) -> u64 {
        let mut end = search.text.len().min(MAX_TEXT);
        while !search.text.is_char_boundary(end) {
            end -= 1;
        }
        search.text.truncate(end);
        let mut wish = self.0.wish.lock().unwrap();
        (wish.search, wish.is_partial) = (search, is_partial);
        wish.serial += 1;
        (wish.chores, wish.done) = Default::default();
        wish.range = 0..MAX_ROWS / 2;
        (wish.selection, wish.revision) = (Selection::default(), 0);
        self.0.changed.notify_all();
        self.0.arrived.notify_all();
        wish.serial
    }

    /// Conta o que a pessoa escolheu na lista `list` da busca `serial`. Devolve o número desta escolha, que volta na [`View`] quando o serviço souber dela.
    pub fn choose(&self, serial: u64, list: u64, selection: Selection) -> u64 {
        let mut wish = self.0.wish.lock().unwrap();
        // Com outra busca a caminho, o que está na tela já não vale.
        if serial == wish.serial {
            wish.last_revision += 1;
            wish.revision = wish.last_revision;
            (wish.selection, wish.chosen_in) = (selection, list);
            self.0.changed.notify_all();
        }
        wish.revision
    }

    /// A janela passou a mostrar a lista `list`, com a mesma escolha de antes nas posições novas.
    pub fn moved(&self, list: u64, selection: Selection) {
        let mut wish = self.0.wish.lock().unwrap();
        (wish.selection, wish.chosen_in) = (selection, list);
    }

    /// Os itens escolhidos que ainda existem. `None` se a lista não existe mais ou se o serviço demorar mais que `patience`.
    pub fn take(&self, list: u64, chosen: &Chosen, patience: Duration) -> Option<Vec<Row>> {
        let mut wish = self.0.wish.lock().unwrap();
        wish.last_errand += 1;
        let errand = wish.last_errand;
        wish.errand = Some((errand, list, chosen.clone()));
        self.0.changed.notify_all();
        let is_waiting = |w: &mut Wish| w.taken.as_ref().is_none_or(|t| t.0 != errand);
        let (mut wish, _) = self
            .0
            .arrived
            .wait_timeout_while(wish, patience, is_waiting)
            .unwrap();
        wish.errand = None;
        let taken = wish.taken.take()?;
        (taken.0 == errand).then_some(taken.1)?
    }

    /// Pede as linhas que vão aparecer e espera um pouco por elas, o bastante para a rolagem não piscar em branco.
    pub fn rows(&self, visible: Range<u32>, patience: Duration) -> Arc<View> {
        let mut wish = self.0.wish.lock().unwrap();
        if wish.view.covers(&visible) || wish.view.serial != wish.serial {
            return wish.view.clone();
        }
        // Sobra dos dois lados, para as próximas linhas já estarem aqui.
        let len = visible.end.saturating_sub(visible.start).min(MAX_ROWS);
        let start = visible.start.saturating_sub((MAX_ROWS - len) / 2);
        wish.range = start..start.saturating_add(MAX_ROWS);
        self.0.changed.notify_all();
        let (wish, _) = self
            .0
            .arrived
            .wait_timeout_while(wish, patience, |w| !w.view.covers(&visible))
            .unwrap();
        wish.view.clone()
    }

    /// Quem vai passar pela lista da busca de agora. Quando ela muda, tudo o que ele perguntar fica sem resposta.
    pub fn helper(&self) -> Helper {
        Helper {
            serial: self.0.wish.lock().unwrap().serial,
            shared: self.0.clone(),
        }
    }

    pub fn pause(&self, paused: bool) {
        self.0.wish.lock().unwrap().paused = paused;
        self.0.changed.notify_all();
    }

    /// Avisa que algo acabou de mudar no disco, e que vale olhar logo.
    pub fn hurry(&self) {
        self.0.wish.lock().unwrap().hurry = LOOKS;
        self.0.changed.notify_all();
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.0.wish.lock().unwrap().closed = true;
        self.0.changed.notify_all();
        self.0.arrived.notify_all();
    }
}

impl Helper {
    pub fn serial(&self) -> u64 {
        self.serial
    }

    /// Se a busca dele ainda é a da janela.
    pub fn is_current(&self) -> bool {
        let wish = self.shared.wish.lock().unwrap();
        !wish.closed && wish.serial == self.serial
    }

    /// Entra na fila da conexão e espera a vez. `None` se a busca já é outra ou se o serviço caiu.
    fn ask(&self, ask: Ask, list: u64, range: Range<u32>) -> Option<Reply> {
        let mut wish = self.shared.wish.lock().unwrap();
        let is_over = |wish: &Wish| wish.closed || wish.serial != self.serial;
        if is_over(&wish) {
            return None;
        }
        wish.last_errand += 1;
        let number = wish.last_errand;
        let request = Request {
            ask,
            list,
            first: range.start,
            count: range.end - range.start,
        };
        wish.chores.push_back((number, request));
        self.shared.changed.notify_all();
        let is_waiting =
            |wish: &mut Wish| !is_over(wish) && wish.done.iter().all(|d| d.0 != number);
        let mut wish = self.shared.arrived.wait_while(wish, is_waiting).unwrap();
        let at = wish.done.iter().position(|d| d.0 == number)?;
        wish.done.swap_remove(at).1
    }

    /// Um pedaço da lista `list`. Quem sumiu do disco vem sem nome, para as posições dos outros não mudarem.
    pub fn rows(&self, list: u64, range: Range<u32>) -> Option<Vec<Row>> {
        match self.ask(Ask::Rows, list, range)? {
            Reply::Results(results) | Reply::Kept(results, _) if results.list == list => {
                Some(results.rows)
            }
            _ => None,
        }
    }

    /// Diz quais itens da lista `list` ficam. A janela já vê o resultado quando isto volta. `false` se a lista não existe mais.
    pub fn keep(&self, list: u64, keep: Keep) -> bool {
        pieces(&keep).all(|piece| {
            let reply = self.ask(Ask::Keep(piece), list, 0..0);
            matches!(reply, Some(Reply::Done | Reply::Kept(..)))
        })
    }

    /// O que falta olhar da lista ditada `list`: a lista de onde ela saiu, quantos itens há nela e as posições.
    pub fn news(&self, list: u64) -> Option<(u64, u32, Chosen)> {
        match self.ask(Ask::News, list, 0..0)? {
            Reply::News(base, total, places) => Some((base, total, places)),
            _ => None,
        }
    }
}

impl Shared {
    fn new() -> Self {
        Self {
            wish: Mutex::new(Wish {
                search: Search::default(),
                serial: 1,
                is_partial: false,
                range: 0..MAX_ROWS / 2,
                paused: false,
                closed: false,
                hurry: 0,
                view: Arc::default(),
                selection: Selection::default(),
                chosen_in: 0,
                revision: 0,
                last_revision: 0,
                errand: None,
                taken: None,
                last_errand: 0,
                chores: VecDeque::new(),
                done: Vec::new(),
            }),
            changed: Condvar::new(),
            arrived: Condvar::new(),
        }
    }

    fn work(&self, pipe: &str, notify: impl Fn()) {
        let mut stream: Option<Stream> = None;
        // A busca que o serviço já conhece nesta conexão.
        let mut sent = 0;
        while let Some(task) = self.next(&mut sent, stream.is_some()) {
            let (serial, revision, is_partial, request) = match task {
                Task::Ask {
                    serial,
                    revision,
                    is_partial,
                    request,
                } => (serial, revision, is_partial, request),
                Task::Take {
                    errand,
                    list,
                    chosen,
                } => {
                    let rows = match &mut stream {
                        Some(stream) => collect(stream, list, chosen),
                        None => Ok(None),
                    };
                    if rows.is_err() {
                        stream = None;
                    }
                    self.wish.lock().unwrap().taken = Some((errand, rows.ok().flatten()));
                    self.arrived.notify_all();
                    continue;
                }
                Task::Chore {
                    serial,
                    number,
                    request,
                } => {
                    let reply = stream.as_mut().map(|stream| talk(stream, &request));
                    if matches!(reply, Some(Err(_))) {
                        stream = None;
                    }
                    let reply = reply.and_then(Result::ok);
                    let is_kept = matches!(reply, Some(Reply::Kept(..)));
                    if is_kept
                        && matches!(request.ask, Ask::Keep(_))
                        && self.show(serial, 0, false, &request, Ok(reply.clone().unwrap()))
                    {
                        notify();
                    }
                    let mut wish = self.wish.lock().unwrap();
                    if wish.serial == serial {
                        wish.done.push((number, reply));
                    }
                    self.arrived.notify_all();
                    continue;
                }
            };
            let reply = match &mut stream {
                Some(stream) => talk(stream, &request),
                None => connect(pipe).and_then(|mut new| {
                    let reply = talk(&mut new, &request)?;
                    stream = Some(new);
                    Ok(reply)
                }),
            };
            if reply.is_err() {
                stream = None;
            }
            if self.show(serial, revision, is_partial, &request, reply) {
                notify();
            }
        }
    }

    /// Espera até haver o que perguntar. `None` quando a janela fecha.
    fn next(&self, sent: &mut u64, connected: bool) -> Option<Task> {
        let mut wish = self.wish.lock().unwrap();
        let mut waited = false;
        let ask = loop {
            if wish.closed {
                return None;
            }
            let is_down = !connected && wish.view.status == Status::Offline;
            if *sent != wish.serial || (!connected && !is_down) || (is_down && waited) {
                *sent = wish.serial;
                break Ask::Search(wish.search.clone());
            }
            if let Some((errand, list, chosen)) = wish.errand.take() {
                return Some(Task::Take {
                    errand,
                    list,
                    chosen,
                });
            }
            let is_ready = wish.view.status == Status::Ready;
            if is_ready && !wish.view.covers(&wish.range) {
                break Ask::Rows;
            }
            let is_told = !is_ready || wish.view.revision == wish.revision;
            if !is_told || (waited && !wish.paused) {
                break Ask::Refresh(wish.selection.clone());
            }
            if let Some((number, mut request)) = wish.chores.pop_front() {
                // A lista nova chega já com o pedaço que está na tela.
                if let Ask::Keep(_) = request.ask {
                    request.first = wish.range.start;
                    request.count = wish.range.end - wish.range.start;
                }
                return Some(Task::Chore {
                    serial: wish.serial,
                    number,
                    request,
                });
            }
            if wish.paused {
                wish = self.changed.wait(wish).unwrap();
                continue;
            }
            let pause = match wish.hurry {
                0 if is_ready => REFRESH,
                0 => RETRY,
                _ => SOON,
            };
            let (next, result) = self.changed.wait_timeout(wish, pause).unwrap();
            wish = next;
            waited = result.timed_out();
            if waited {
                wish.hurry = wish.hurry.saturating_sub(1);
            }
        };
        let is_about_choice = matches!(ask, Ask::Refresh(_)) && wish.revision > 0;
        let request = Request {
            ask,
            list: if is_about_choice {
                wish.chosen_in
            } else {
                wish.view.list
            },
            first: wish.range.start,
            count: wish.range.end - wish.range.start,
        };
        Some(Task::Ask {
            serial: wish.serial,
            revision: wish.revision,
            is_partial: wish.is_partial,
            request,
        })
    }

    /// Guarda a resposta. Devolve se há algo diferente para mostrar.
    fn show(
        &self,
        serial: u64,
        revision: u64,
        is_partial: bool,
        request: &Request,
        reply: io::Result<Reply>,
    ) -> bool {
        let empty = |status| View {
            status,
            serial,
            ..Default::default()
        };
        let mut wish = self.wish.lock().unwrap();
        let old = &wish.view;
        let view = match reply {
            Ok(Reply::Same) if old.revision == revision => return false,
            // A pessoa mudou a escolha e voltou atrás antes de o serviço saber.
            Ok(Reply::Same) => View {
                revision,
                ..View::clone(old)
            },
            Ok(Reply::Busy) => empty(Status::Busy),
            Ok(Reply::Results(results)) if is_partial => View {
                revision,
                ..View::waiting(serial, results.list, Some(results.total))
            },
            Ok(reply @ (Reply::Results(_) | Reply::Kept(..))) => {
                let (is_kept, has_news) = match &reply {
                    Reply::Kept(_, has_news) => (true, *has_news),
                    _ => (false, false),
                };
                let (Reply::Results(results) | Reply::Kept(results, _)) = reply else {
                    return false;
                };
                let mut view = View::of(results, serial, request);
                (view.is_kept, view.has_news) = (is_kept, has_news);
                match request.ask {
                    Ask::Refresh(_) => view.revision = revision,
                    // Rolar a lista não muda o que está escolhido nela.
                    Ask::Rows if old.list == view.list => {
                        view.revision = old.revision;
                        view.selection = old.selection.clone();
                        view.chosen_space = old.chosen_space;
                    }
                    _ => {}
                }
                view
            }
            // O resto é resposta de pedidos que esta conversa não faz.
            Ok(_) | Err(_) => empty(Status::Offline),
        };
        let is_new = *wish.view != view;
        wish.view = Arc::new(view);
        self.arrived.notify_all();
        is_new
    }
}

/// O que há para ditar, em pedaços que cabem numa mensagem.
pub(crate) fn pieces(keep: &Keep) -> impl Iterator<Item = Keep> {
    let count = keep.places.len().div_ceil(MAX_PLACES).max(1);
    (0..count).map(move |at| {
        let end = keep.places.len().min((at + 1) * MAX_PLACES);
        Keep {
            places: keep.places[at * MAX_PLACES..end].to_vec(),
            is_last: keep.is_last && at + 1 == count,
            ..*keep
        }
    })
}

/// Junta os escolhidos, um pedaço de cada vez.
fn collect(stream: &mut Stream, list: u64, chosen: Chosen) -> io::Result<Option<Vec<Row>>> {
    let len = chosen.len();
    let mut request = Request {
        ask: Ask::Take(chosen),
        list,
        first: 0,
        count: MAX_ROWS,
    };
    let mut out = Vec::new();
    while request.first < len {
        match talk(stream, &request)? {
            Reply::Taken(rows) => out.extend(rows),
            _ => return Ok(None),
        }
        request.first += MAX_ROWS;
    }
    Ok(Some(out))
}

/// Passa por todos os achados de uma busca, um pedaço de cada vez, sem juntar a lista na memória. `see` devolve se é para continuar. Se a lista deixar de existir no meio do caminho vem um erro, e só resta começar de novo.
pub fn each_piece(
    stream: &mut Stream,
    search: Search,
    mut see: impl FnMut(&[Row]) -> bool,
) -> io::Result<()> {
    let Results { list, total, .. } = begin(stream, search)?;
    let mut request = Request {
        ask: Ask::Take(Chosen::from(0..total)),
        list,
        first: 0,
        count: MAX_ROWS,
    };
    while request.first < total {
        match talk(stream, &request)? {
            Reply::Taken(rows) if see(&rows) => {}
            Reply::Taken(_) => break,
            _ => return Err(io::ErrorKind::Interrupted.into()),
        }
        request.first += MAX_ROWS;
    }
    Ok(())
}

/// Faz a busca e devolve o que se sabe da lista, sem nenhuma linha dela. Com o serviço ainda lendo os discos, espera.
pub(crate) fn begin(stream: &mut Stream, search: Search) -> io::Result<Results> {
    match persist(stream, Ask::Search(search), 0)? {
        Reply::Results(results) => Ok(results),
        _ => Err(io::ErrorKind::TimedOut.into()),
    }
}

/// O que mudou por último, do mais novo para o mais antigo. Só o que aconteceu nas pastas que esta pessoa pode ver, fora das que estão em `without`.
pub fn news(pipe: &str, words: &str, without: &[String]) -> io::Result<Vec<News>> {
    let mut end = words.len().min(MAX_TEXT);
    while !words.is_char_boundary(end) {
        end -= 1;
    }
    let ask = Ask::Latest {
        words: words[..end].to_owned(),
        without: without.to_vec(),
    };
    match once(pipe, ask)? {
        Reply::Latest(news) => Ok(news),
        _ => Err(io::ErrorKind::TimedOut.into()),
    }
}

/// Um pedido só, numa conversa que acaba com ele. Espera o serviço terminar o que estiver lendo.
fn once(pipe: &str, ask: Ask) -> io::Result<Reply> {
    persist(&mut connect(pipe)?, ask, MAX_NEWS)
}

fn persist(stream: &mut Stream, ask: Ask, count: u32) -> io::Result<Reply> {
    let request = Request {
        ask,
        list: 0,
        first: 0,
        count,
    };
    for _ in 0..TRIES {
        match talk(stream, &request)? {
            Reply::Busy => std::thread::sleep(RETRY),
            reply => return Ok(reply),
        }
    }
    Err(io::ErrorKind::TimedOut.into())
}

pub fn disks(pipe: &str) -> io::Result<Vec<DiskInfo>> {
    match once(pipe, Ask::Disks)? {
        Reply::Disks(disks) => Ok(disks),
        _ => Err(io::ErrorKind::TimedOut.into()),
    }
}

/// Muda os discos do índice. O serviço só atende um programa aberto como administrador.
pub fn alter(pipe: &str, alter: Alter) -> io::Result<()> {
    match once(pipe, Ask::Alter(alter))? {
        Reply::Done => Ok(()),
        Reply::Refused(code) => Err(io::Error::from_raw_os_error(code as i32)),
        _ => Err(io::ErrorKind::TimedOut.into()),
    }
}

/// Acerta com o serviço as pastas de rede desta pessoa e lê as que já estão na hora. O serviço não alcança essas pastas, porque a permissão de entrar nelas é da conta de quem está usando o computador.
///
/// Uma que não abriu, com o servidor desligado por exemplo, fica como estava na última leitura. O erro dela volta no fim, depois de todas as outras.
#[cfg(windows)]
pub fn share(stream: &mut Stream, folders: &[String], is_hurried: bool) -> io::Result<()> {
    use crate::listing::Listing;
    use crate::protocol::PIECE;
    use std::time::Instant;
    let mut ask = |ask| persist(stream, ask, 0);
    let all = Ask::Shared {
        folders: folders.to_vec(),
        is_hurried,
    };
    let Reply::Due(due) = ask(all)? else {
        return Err(io::ErrorKind::PermissionDenied.into());
    };
    let mut problem = Ok(());
    for (folder, _) in folders.iter().zip(due).filter(|(_, is_due)| *is_due) {
        let start = Instant::now();
        let listing = match Listing::read(folder) {
            Ok(listing) => listing,
            Err(e) => {
                problem = Err(e);
                continue;
            }
        };
        let cost = start.elapsed().as_millis() as u32;
        let count = listing.bytes().len().div_ceil(PIECE);
        for (at, bytes) in listing.bytes().chunks(PIECE).enumerate() {
            let piece = Ask::Share {
                folder: folder.clone(),
                bytes: bytes.to_vec(),
                is_first: at == 0,
                is_last: at + 1 == count,
                cost,
            };
            if ask(piece)? != Reply::Done {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
        }
    }
    problem
}

pub(crate) fn talk(stream: &mut Stream, request: &Request) -> io::Result<Reply> {
    write_message(stream, &request.encode())?;
    read_message(stream, MAX_REPLY)?
        .and_then(|raw| Reply::decode(&raw))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "invalid reply"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn view(first: u32, names: &[&str], total: u32) -> View {
        let row = |name: &&str| Row {
            name: name.as_bytes().to_vec(),
            folder: b"C:".to_vec(),
            ..Default::default()
        };
        View {
            status: Status::Ready,
            total,
            first,
            rows: names.iter().map(row).collect(),
            ..Default::default()
        }
    }

    /// Quem acabou de excluir um arquivo não pode continuar vendo ele na lista por um segundo.
    #[test]
    fn depois_de_mudar_algo_a_janela_pergunta_logo() {
        let shared = Shared::new();
        let ready = View {
            status: Status::Ready,
            ..View::default()
        };
        shared.wish.lock().unwrap().view = Arc::new(ready);
        let client = Client(Arc::new(shared));
        let (mut sent, began) = (client.0.wish.lock().unwrap().serial, Instant::now());
        let mut look = || {
            let task = client.0.next(&mut sent, true);
            assert!(
                matches!(task, Some(Task::Ask { request, .. }) if matches!(request.ask, Ask::Refresh(_)))
            );
        };
        client.hurry();
        (0..LOOKS).for_each(|_| look());
        assert!(began.elapsed() < REFRESH, "{:?}", began.elapsed());
        // E volta ao passo de sempre, para não gastar à toa.
        look();
        assert!(began.elapsed() > REFRESH);
    }

    #[test]
    fn sabe_o_que_ja_chegou() {
        let v = view(10, &["a", "b", "c"], 100);
        assert_eq!(v.row(11).unwrap().name, b"b");
        assert!(v.row(9).is_none() && v.row(13).is_none());
        assert!(v.covers(&(10..13)) && v.covers(&(11..12)));
        assert!(!v.covers(&(9..12)) && !v.covers(&(12..14)));
        // Depois do fim da lista não há o que pedir.
        assert!(view(98, &["y", "z"], 100).covers(&(98..300)));
        assert!(view(0, &[], 0).covers(&(0..50)));
    }

    #[test]
    fn selecao_segue_o_item_e_nao_a_posicao() {
        let before = view(0, &["a", "b", "c"], 3);
        let chosen = before.row(1).unwrap();
        assert_eq!(before.find(1, chosen), Some(1));
        assert_eq!(view(0, &["0", "a", "b"], 3).find(1, chosen), Some(2));
        assert_eq!(view(0, &["a", "c"], 2).find(1, chosen), None);
    }

    #[test]
    fn resultado_esvaziado_continua_sendo_o_da_mesma_busca() {
        let full = View {
            serial: 7,
            list: 3,
            space: 10,
            ..view(0, &["a", "b"], 2)
        };
        let none = full.emptied();
        assert_eq!((none.status, none.serial, none.list), (Status::Ready, 7, 3));
        assert_eq!((none.total, none.space, none.rows.len()), (0, 0, 0));
        assert!(none.row(0).is_none());
    }
}
