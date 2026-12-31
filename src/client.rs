//! The window side: a thread talks to the service, and the screen only looks at the last result that arrived.
//!
//! This way the window never freezes waiting, not even with the service stopped or reading the disks. If the user types faster than the answers arrive, only the last search is sent.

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

/// Interval between the "did anything change?" questions, and between attempts with the service down or still reading the disks.
const REFRESH: Duration = Duration::from_secs(1);
const RETRY: Duration = Duration::from_millis(300);
/// When the window itself changed a file, the service takes a few milliseconds to notice. For a moment it asks more often, so the list doesn't show for a second what no longer exists.
const SOON: Duration = Duration::from_millis(50);
const LOOKS: u32 = 6;
/// How many times to try to be warned of changes on each connection. A service older than the window does not know how to, and then asking from time to time is all there is.
const LISTENS: u32 = 3;
/// How many times someone who wants the whole list asks again while the service is still reading the disks.
const TRIES: u32 = 100;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Status {
    /// No answer yet.
    #[default]
    Starting,
    Offline,
    Busy,
    Ready,
}

/// What there is to show: the size of the list and the piece of it that has already arrived.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    pub status: Status,
    /// Number of the search that gave this result.
    pub serial: u64,
    /// Number of the list, which changes when the position of the items may have changed.
    pub list: u64,
    pub total: u32,
    /// Space taken up by all the hits.
    pub space: u64,
    pub first: u32,
    pub rows: Vec<Row>,
    /// The selection the service already knows: the number [`Client::choose`] gave it, where it is in this list and how much it takes up.
    pub revision: u64,
    pub selection: Selection,
    pub chosen_space: u64,
    /// How many the service found, waiting for someone to say which ones stay. Until then the list shows up empty.
    pub base: Option<u32>,
    /// The window dictated this list, and whether there are items it has not looked at yet.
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

    /// A list waiting for someone to say which of the `base` stay or, without them, one that has already been dictated.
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

    /// The same result without any item, for someone who only wants to see the list after searching.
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

    /// Where an item that was at position `at` ended up, if it is still in the piece that arrived.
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
    /// The service only answers a part of the search. What it finds stays hidden until someone says what stays.
    is_partial: bool,
    range: Range<u32>,
    /// With the window minimized there is no reason to ask anything.
    paused: bool,
    closed: bool,
    /// How many questions are still to be asked in a hurry.
    hurry: u32,
    /// The service said that something in this list may have changed.
    is_warned: bool,
    is_listening: bool,
    listens: u32,
    view: Arc<View>,
    /// What is selected on screen, in the positions of list `chosen_in`. Revision zero means nobody has selected anything in this search.
    selection: Selection,
    chosen_in: u64,
    revision: u64,
    last_revision: u64,
    /// The request for the whole selected items, and its answer. The number sets apart the answer of a request the window has already given up waiting for.
    errand: Option<(u64, u64, Chosen)>,
    taken: Option<(u64, Option<Vec<Row>>)>,
    last_errand: u64,
    /// What a [`Helper`] wants to ask on this connection, and what has already been answered.
    chores: VecDeque<(u64, Request)>,
    done: Vec<(u64, Option<Reply>)>,
}

/// The next job of the thread.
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

/// Whoever goes through the list of a search outside the window, on another thread, using the same connection. It only asks when the window has nothing to request.
pub struct Helper {
    shared: Arc<Shared>,
    serial: u64,
}

impl Client {
    /// `notify` is called from another thread whenever there is something new to show.
    pub fn start(pipe: String, notify: impl Fn() + Send + 'static) -> Self {
        let shared = Arc::new(Shared::new());
        let worker = shared.clone();
        std::thread::spawn(move || Shared::work(&worker, &pipe, notify));
        Self(shared)
    }

    pub fn view(&self) -> Arc<View> {
        self.0.wish.lock().unwrap().view.clone()
    }

    /// The last search requested, for someone who is going to repeat it on their own.
    pub fn asked(&self) -> Search {
        self.0.wish.lock().unwrap().search.clone()
    }

    /// Replaces the search and goes back to the start of the list. Returns its number.
    pub fn search(&self, search: Search) -> u64 {
        self.search_part(search, false)
    }

    /// The same, for a search the service cannot answer in full if `is_partial`.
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

    /// Tells what the user selected in list `list` of search `serial`. Returns the number of this selection, which comes back in the [`View`] when the service knows about it.
    pub fn choose(&self, serial: u64, list: u64, selection: Selection) -> u64 {
        let mut wish = self.0.wish.lock().unwrap();
        // With another search on the way, what is on screen no longer counts.
        if serial == wish.serial {
            wish.last_revision += 1;
            wish.revision = wish.last_revision;
            (wish.selection, wish.chosen_in) = (selection, list);
            self.0.changed.notify_all();
        }
        wish.revision
    }

    /// The window started showing list `list`, with the same selection as before at the new positions.
    pub fn moved(&self, list: u64, selection: Selection) {
        let mut wish = self.0.wish.lock().unwrap();
        (wish.selection, wish.chosen_in) = (selection, list);
    }

    /// The selected items that still exist. `None` if the list no longer exists or if the service takes longer than `patience`.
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

    /// Asks for the rows that are going to show up and waits a little for them, enough for scrolling not to flash blank.
    pub fn rows(&self, visible: Range<u32>, patience: Duration) -> Arc<View> {
        let mut wish = self.0.wish.lock().unwrap();
        if wish.view.covers(&visible) || wish.view.serial != wish.serial {
            return wish.view.clone();
        }
        // Extra on both sides, so the next rows are already here.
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

    /// Whoever is going to go through the list of the current search. When it changes, everything they ask goes unanswered.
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

    /// Says that something has just changed on disk, and that it is worth looking soon.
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

    /// Whether its search is still that of the window.
    pub fn is_current(&self) -> bool {
        let wish = self.shared.wish.lock().unwrap();
        !wish.closed && wish.serial == self.serial
    }

    /// Gets in the queue of the connection and waits its turn. `None` if the search is already another or if the service went down.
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

    /// A piece of list `list`. Whatever vanished from disk comes without a name, so the positions of the others don't change.
    pub fn rows(&self, list: u64, range: Range<u32>) -> Option<Vec<Row>> {
        match self.ask(Ask::Rows, list, range)? {
            Reply::Results(results) | Reply::Kept(results, _) if results.list == list => {
                Some(results.rows)
            }
            _ => None,
        }
    }

    /// Says which items of list `list` stay. The window already sees the result when this returns. `false` if the list no longer exists.
    pub fn keep(&self, list: u64, keep: Keep) -> bool {
        pieces(&keep).all(|piece| {
            let reply = self.ask(Ask::Keep(piece), list, 0..0);
            matches!(reply, Some(Reply::Done | Reply::Kept(..)))
        })
    }

    /// What is left to look at in the dictated list `list`: the list it came from, how many items it has and the positions.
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
                is_warned: false,
                is_listening: false,
                listens: 0,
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

    fn work(self: &Arc<Self>, pipe: &str, notify: impl Fn()) {
        let mut stream: Option<Stream> = None;
        // The search the service already knows on this connection.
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
                    self.wish.lock().unwrap().listens = 0;
                    Ok(reply)
                }),
            };
            if reply.is_err() {
                stream = None;
            }
            if self.show(serial, revision, is_partial, &request, reply) {
                notify();
            }
            self.keep_listening(pipe);
        }
    }

    /// Opens the connection where the service says that something changed, if there is not one yet.
    fn keep_listening(self: &Arc<Self>, pipe: &str) {
        let mut wish = self.wish.lock().unwrap();
        let is_ready = wish.view.status == Status::Ready && wish.view.list != 0;
        if !is_ready || wish.is_listening || wish.listens >= LISTENS {
            return;
        }
        wish.listens += 1;
        let (this, pipe, list) = (self.clone(), pipe.to_owned(), wish.view.list);
        let listen = move || {
            let end = this.listen(&pipe, list);
            let mut wish = this.wish.lock().unwrap();
            wish.is_listening = false;
            match end {
                // Another search came in the middle, and the next one may do.
                Ok(Reply::Busy) => wish.listens = 0,
                // There is nothing to listen to there.
                Ok(Reply::Gone) => wish.listens = LISTENS,
                _ => {}
            }
        };
        let thread = std::thread::Builder::new()
            .stack_size(128 << 10)
            .spawn(listen);
        wish.is_listening = thread.is_ok();
    }

    /// Passes on each warning until the service or the window goes away, or the service answers that it is not going to warn.
    fn listen(&self, pipe: &str, list: u64) -> io::Result<Reply> {
        let mut stream = connect(pipe)?;
        let request = Request {
            ask: Ask::Listen,
            list,
            first: 0,
            count: 0,
        };
        let mut reply = talk(&mut stream, &request)?;
        while reply == Reply::Done {
            // The first one only says that it is listening, and what changed before it is worth a look too.
            let mut wish = self.wish.lock().unwrap();
            if wish.closed {
                break;
            }
            wish.is_warned = true;
            wish.listens = 0;
            self.changed.notify_all();
            drop(wish);
            reply = read_reply(&mut stream)?;
        }
        Ok(reply)
    }

    /// Waits until there is something to ask. `None` when the window closes.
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
            if !is_told || ((waited || wish.is_warned) && !wish.paused) {
                break Ask::Refresh(wish.selection.clone());
            }
            if let Some((number, mut request)) = wish.chores.pop_front() {
                // The new list arrives already with the piece that is on screen.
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
        if matches!(ask, Ask::Search(_) | Ask::Refresh(_)) {
            wish.is_warned = false;
        }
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

    /// Stores the answer. Returns whether there is something different to show.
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
            // The user changed the selection and went back before the service knew.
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
                    // Scrolling the list does not change what is selected in it.
                    Ask::Rows if old.list == view.list => {
                        view.revision = old.revision;
                        view.selection = old.selection.clone();
                        view.chosen_space = old.chosen_space;
                    }
                    _ => {}
                }
                view
            }
            // The rest are answers to requests this conversation does not make.
            Ok(_) | Err(_) => empty(Status::Offline),
        };
        let is_new = *wish.view != view;
        wish.view = Arc::new(view);
        self.arrived.notify_all();
        is_new
    }
}

/// What there is to dictate, in pieces that fit in a message.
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

/// Gathers the selected ones, one piece at a time.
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

/// Goes through all the hits of a search, one piece at a time, without building up the list in memory. `see` returns whether to continue. If the list ceases to exist halfway an error comes, and all that is left is to start over.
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

/// Runs the search and returns what is known about the list, with none of its rows. With the service still reading the disks, it waits.
pub(crate) fn begin(stream: &mut Stream, search: Search) -> io::Result<Results> {
    match persist(stream, Ask::Search(search), 0)? {
        Reply::Results(results) => Ok(results),
        _ => Err(io::ErrorKind::TimedOut.into()),
    }
}

/// What changed last, from the newest to the oldest. Only what happened in the folders this user can see, outside those in `without`.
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

/// A single request, in a conversation that ends with it. Waits for the service to finish whatever it is reading.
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

/// Changes the disks of the index. The service only serves a program opened as administrator.
pub fn alter(pipe: &str, alter: Alter) -> io::Result<()> {
    match once(pipe, Ask::Alter(alter))? {
        Reply::Done => Ok(()),
        Reply::Refused(code) => Err(io::Error::from_raw_os_error(code as i32)),
        _ => Err(io::ErrorKind::TimedOut.into()),
    }
}

/// Settles with the service the network folders of this user and reads the ones that are already due. The service cannot reach these folders, because the permission to enter them belongs to the account of whoever is using the computer.
///
/// One that didn't open, with the server turned off for example, stays as it was at the last read. Its error comes back at the end, after all the others.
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
    read_reply(stream)
}

fn read_reply(stream: &mut Stream) -> io::Result<Reply> {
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

    /// Whoever has just deleted a file must not keep seeing it in the list for a second.
    #[test]
    fn after_changing_something_the_window_asks_soon() {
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
        // And goes back to the usual pace, so as not to spend for nothing.
        look();
        assert!(began.elapsed() > REFRESH);
    }

    #[test]
    fn knows_what_has_already_arrived() {
        let v = view(10, &["a", "b", "c"], 100);
        assert_eq!(v.row(11).unwrap().name, b"b");
        assert!(v.row(9).is_none() && v.row(13).is_none());
        assert!(v.covers(&(10..13)) && v.covers(&(11..12)));
        assert!(!v.covers(&(9..12)) && !v.covers(&(12..14)));
        // Past the end of the list there is nothing to ask for.
        assert!(view(98, &["y", "z"], 100).covers(&(98..300)));
        assert!(view(0, &[], 0).covers(&(0..50)));
    }

    #[test]
    fn selection_follows_the_item_and_not_the_position() {
        let before = view(0, &["a", "b", "c"], 3);
        let chosen = before.row(1).unwrap();
        assert_eq!(before.find(1, chosen), Some(1));
        assert_eq!(view(0, &["0", "a", "b"], 3).find(1, chosen), Some(2));
        assert_eq!(view(0, &["a", "c"], 2).find(1, chosen), None);
    }

    #[test]
    fn emptied_result_is_still_that_of_the_same_search() {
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
