//! The sieve: a process of the user's own that goes through what the search already found and says which files stay and in what order, opening each one.
//!
//! There are two roles, both played by the same program. The first receives the rows on its input, reads the files on several threads and reports what it found on its output. What depends on a reader that isn't ours, such as the text of a PDF or the artist of a song, it passes to held helpers, one per thread: a damaged file takes down only the helper, and one that takes too long is killed. When the reading ends both finish, and nothing it used stays with the window.

use crate::calendar::{Calendar, Habits};
use crate::content::{Sight, can_read, find, find_inside};
use crate::how::Manners;
use crate::local::{Coding, Expr, Known, Want, divide};
use crate::needle::Needle;
use crate::process::{self, Grip, Process, Talk};
use crate::property::{self, Fact, Value};
use crate::protocol::{MAX_REPLY, Reader, Reply, Row, put_text, read_message, write_message};
use crate::runs::{self, Run};
use std::collections::{HashMap, VecDeque};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

/// What the program receives to be the sieve and to be one of its helpers.
pub const SIEVE: &str = "--sieve";
pub const HAND: &str = "--hand";

/// How many rows each thread takes at a time, and how many threads at most.
const LOT: usize = 16;
const THREADS: usize = 8;
/// How often the progress is reported.
const TICK: Duration = Duration::from_millis(100);
/// How long a helper may take with a file, and how long to start.
const PATIENCE: Duration = Duration::from_secs(30);
const START: Duration = Duration::from_secs(10);
/// How often the sorted list is reported, and how many times what reporting it costs.
const RANK: Duration = Duration::from_secs(1);
const RANK_COST: u32 = 20;
/// What is asked of a helper: texts inside a document, properties of a file or, on Windows, the list of the ones that exist.
const TEXTS: u8 = 1;
const FACTS: u8 = 2;
#[cfg(windows)]
const NAMES: u8 = 3;
/// After this many helpers in a row that didn't even start, nobody tries anymore. Without this, a folder with ten thousand PDFs would open ten thousand processes for nothing.
const TRIES: u32 = 3;

/// What to do with the rows that are going to arrive.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Job {
    /// The text of the search field. What in it the index has already answered doesn't count.
    pub text: String,
    /// How it is compared.
    pub manners: Manners,
    /// How the user writes dates.
    pub habits: Habits,
    /// The property that sorts the list, and whether it goes from largest to smallest.
    pub order: Option<(String, bool)>,
}

impl Job {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        put_text(&mut out, self.text.as_bytes());
        out.extend([self.manners.bits(), self.habits.encode()]);
        let order = self.order.as_ref();
        let (field, is_descending) = order.map_or(("", false), |order| (&order.0, order.1));
        put_text(&mut out, field.as_bytes());
        out.push(is_descending as u8);
        out
    }

    fn decode(raw: &[u8]) -> Option<Self> {
        let mut from = Reader(raw);
        Some(Self {
            text: String::from_utf8(from.text()?).ok()?,
            manners: Manners::new(from.u8()?)?,
            habits: Habits::decode(from.u8()?)?,
            order: {
                let field = String::from_utf8(from.text()?).ok()?;
                let is_descending = from.u8()? != 0;
                (!field.is_empty()).then_some((field, is_descending))
            },
        })
    }
}

/// What the sieve reports while it works.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Told {
    /// How many rows were looked at since last time, and how many of them couldn't be read.
    pub seen: u32,
    pub unread: u32,
    /// Some went unread because the helper didn't even start, and not through any fault of the file.
    pub is_lame: bool,
    /// `places` brings all the ones that stay so far, in the requested order, and not only the new ones.
    pub is_ranked: bool,
    /// The ones that stay, counting from the first that arrived.
    pub places: Vec<u32>,
}

impl Told {
    fn encode(&self) -> Vec<u8> {
        let flags = self.is_lame as u32 | (self.is_ranked as u32) << 1;
        let numbers = [self.seen, self.unread, flags];
        let numbers = numbers.iter().chain(&self.places);
        numbers.flat_map(|n| n.to_le_bytes()).collect()
    }

    pub fn decode(raw: &[u8]) -> Option<Self> {
        let mut from = Reader(raw);
        let (seen, unread, flags) = (from.u32()?, from.u32()?, from.u32()?);
        Some(Self {
            seen,
            unread,
            is_lame: flags & 1 != 0,
            is_ranked: flags & 2 != 0,
            places: {
                let places = from.0.as_chunks().0.iter();
                places.map(|at| u32::from_le_bytes(*at)).collect()
            },
        })
    }

    fn is_empty(&self) -> bool {
        self.seen == 0 && !self.is_ranked
    }
}

/// Who is with a helper, and how long it has to answer.
#[derive(Default)]
struct Watch {
    waits: Mutex<Vec<(Instant, Grip)>>,
    /// How many helpers in a row didn't start.
    failed: AtomicU32,
    is_over: Mutex<bool>,
    ended: Condvar,
}

impl Watch {
    /// What it answers to `question` within the time limit. With no question, it is the sign that it started.
    fn ask(&self, talk: &mut Talk, question: Option<&[u8]>, wait: Duration) -> Option<Vec<u8>> {
        let process = talk.process.grip();
        self.waits
            .lock()
            .unwrap()
            .push((Instant::now() + wait, process));
        let asked = question.map_or(Ok(()), |question| write_message(&mut talk.to, question));
        let answer = asked.and_then(|()| read_message(&mut talk.from, MAX_REPLY));
        self.waits.lock().unwrap().retain(|wait| wait.1 != process);
        answer.ok().flatten()
    }

    /// Nobody wants the answers still to come anymore.
    fn cut(&self) {
        let now = Instant::now();
        self.waits
            .lock()
            .unwrap()
            .iter_mut()
            .for_each(|w| w.0 = now);
    }

    /// Kills the ones that went past the limit, until the work is done.
    fn guard(&self, mut tick: impl FnMut()) {
        let mut is_over = self.is_over.lock().unwrap();
        while !*is_over {
            is_over = self.ended.wait_timeout(is_over, TICK).unwrap().0;
            tick();
            let now = Instant::now();
            for wait in self.waits.lock().unwrap().iter().filter(|w| w.0 <= now) {
                // SAFETY: whoever waits for this process only releases it after taking it out of here, and needs the same lock for that.
                unsafe { process::cut(wait.1) };
            }
        }
    }

    fn end(&self) {
        *self.is_over.lock().unwrap() = true;
        self.ended.notify_all();
    }
}

/// A thread's helper, which is only born when there is work for it.
struct Hand<'a> {
    program: &'a Path,
    watch: &'a Watch,
    talk: Option<Talk>,
    is_lame: bool,
    /// The open counts of all items, for whoever is going to look at many. Without them, each item is asked of the registry.
    runs: Option<&'a HashMap<Vec<u8>, Run>>,
    /// On Linux they are in a single file, and asking about one item already reads the others. It is worth keeping them all for as long as this lasts.
    #[cfg(unix)]
    read: std::cell::OnceCell<HashMap<Vec<u8>, Run>>,
}

impl Hand<'_> {
    /// `None` if it crashed or went past `wait`. The next file finds another in its place.
    fn ask(&mut self, question: &[u8], wait: Duration) -> Option<Vec<u8>> {
        let mut talk = match self.talk.take() {
            Some(talk) => talk,
            None => {
                let talk = self.open();
                self.is_lame |= talk.is_none();
                talk?
            }
        };
        let answer = self.watch.ask(&mut talk, Some(question), wait)?;
        self.talk = Some(talk);
        Some(answer)
    }

    fn run_of(&self, row: &Row) -> Run {
        let of = |all: &HashMap<Vec<u8>, Run>| all.get(&row.path()).copied().unwrap_or_default();
        match self.runs {
            Some(all) => of(all),
            #[cfg(unix)]
            None => of(self.read.get_or_init(|| runs::all(&runs::home()))),
            #[cfg(windows)]
            None => runs::get(&runs::home(), &row.path()),
        }
    }

    fn open(&self) -> Option<Talk> {
        let failed = &self.watch.failed;
        if failed.load(Ordering::Relaxed) >= TRIES {
            return None;
        }
        let talk = Process::talk(self.program, HAND, true).ok();
        let talk = talk.and_then(|mut talk| {
            self.watch.ask(&mut talk, None, START)?;
            Some(talk)
        });
        if talk.is_some() {
            failed.store(0, Ordering::Relaxed);
        } else {
            failed.fetch_add(1, Ordering::Relaxed);
        }
        talk
    }
}

/// A row's path the way of this system. On Linux a name may not be text, and replacing what isn't would give the name of another file.
fn path_of(raw: Vec<u8>) -> PathBuf {
    #[cfg(windows)]
    return String::from_utf8_lossy(&raw).into_owned().into();
    #[cfg(unix)]
    return <std::ffi::OsString as std::os::unix::ffi::OsStringExt>::from_vec(raw).into();
}

/// What is known about a file, requirement by requirement.
struct Case<'a> {
    path: PathBuf,
    row: &'a Row,
    known: Vec<(&'a Want, Known)>,
    /// The properties already read, so the sorting doesn't read them again.
    facts: Vec<(&'a str, Fact)>,
}

impl<'a> Case<'a> {
    fn new(row: &'a Row, wants: &[&'a Want]) -> Self {
        Self {
            path: path_of(row.path()),
            row,
            facts: Vec::new(),
            known: wants.iter().map(|want| (*want, Known::Pending)).collect(),
        }
    }

    fn judge(&self, expr: &Expr) -> Known {
        expr.judge(&mut |want| {
            let known = self.known.iter().find(|known| std::ptr::eq(known.0, want));
            known.map_or(Known::Never, |known| known.1)
        })
    }

    /// Searches at once for all the texts requested with this alphabet.
    fn read(&mut self, coding: Coding, hand: &mut Hand) {
        let mut slots = Vec::new();
        let mut texts: Vec<&Needle> = Vec::new();
        for (want, known) in &mut self.known {
            match want {
                Want::Content(other, text) if *other == coding => {
                    texts.push(text);
                    slots.push(known);
                }
                _ => {}
            }
        }
        if slots.is_empty() {
            return;
        }
        // Of a folder nothing is said, neither that it has the text nor that it doesn't.
        let found = if self.row.is_dir {
            None
        } else {
            match find(&self.path, &texts, coding) {
                Sight::Found(found) => Some(found),
                Sight::Unread => None,
                Sight::Foreign => ask_inside(&self.path, &texts, hand),
            }
        };
        for (at, slot) in slots.into_iter().enumerate() {
            *slot = match found.as_ref().and_then(|found| found.get(at)) {
                Some(true) => Known::Yes,
                Some(false) => Known::No,
                None => Known::Never,
            };
        }
    }

    /// Reads the properties the requirements depend on: the checksums, which need the whole file, or the others.
    fn measure(&mut self, is_sums: bool, hand: &mut Hand) {
        let mut fields: Vec<&str> = Vec::new();
        for (want, _) in &self.known {
            if let Want::Fact(field, _) = want
                && property::is_sum(field) == is_sums
                && !fields.contains(&field.as_str())
            {
                fields.push(field);
            }
        }
        if fields.is_empty() {
            return;
        }
        let facts = facts(&self.path, self.row, &fields, hand);
        for (want, known) in &mut self.known {
            let Want::Fact(field, test) = want else {
                continue;
            };
            let Some(at) = fields.iter().position(|f| f == field) else {
                continue;
            };
            *known = match &facts {
                Some(facts) => match test.accepts(&facts[at]) {
                    Some(true) => Known::Yes,
                    Some(false) => Known::No,
                    None => Known::Never,
                },
                None => Known::Never,
            };
        }
        self.facts
            .extend(fields.into_iter().zip(facts.into_iter().flatten()));
    }

    /// Where this file goes in the requested order. What can't be read goes to the end, with the ones that don't have the property.
    fn rank(&mut self, field: &str, hand: &mut Hand) -> Value {
        if let Some(at) = self.facts.iter().position(|fact| fact.0 == field) {
            return self.facts.swap_remove(at).1.value;
        }
        let facts = facts(&self.path, self.row, &[field], hand);
        facts
            .and_then(|mut facts| facts.pop())
            .unwrap_or_default()
            .value
    }
}

/// What a helper takes with the checksums of a file of this size, on a very slow disk.
fn wait_for(fields: &[&str], size: u64) -> Duration {
    if fields.iter().any(|field| property::is_sum(field)) {
        PATIENCE + Duration::from_secs(size / (10 << 20))
    } else {
        PATIENCE
    }
}

/// The requested properties, in the same order. `None` if the file couldn't be read.
fn facts(path: &Path, row: &Row, fields: &[&str], hand: &mut Hand) -> Option<Vec<Fact>> {
    let may_have = |field: &&&str| {
        !property::is_run(field) && property::may_have(field, &row.name, row.is_dir)
    };
    let wanted: Vec<&str> = fields.iter().filter(may_have).copied().collect();
    let run = fields.iter().any(|field| property::is_run(field));
    let run = run.then(|| hand.run_of(row));
    let mut found = if wanted.is_empty() {
        Vec::new()
    } else {
        let answer = hand.ask(&ask_facts(path, &wanted)?, wait_for(&wanted, row.size))?;
        read_facts(&answer, wanted.len())?
    }
    .into_iter();
    let one = |field: &&str| {
        if wanted.contains(field) {
            found.next().unwrap_or_default()
        } else if let Some(run) = run.filter(|_| property::is_run(field)) {
            property::run_fact(field, run)
        } else {
            Fact::default()
        }
    };
    Some(fields.iter().map(one).collect())
}

fn ask_facts(path: &Path, fields: &[&str]) -> Option<Vec<u8>> {
    let mut question = vec![FACTS];
    put_text(&mut question, path.as_os_str().as_encoded_bytes());
    for field in fields {
        put_text(&mut question, field.as_bytes());
    }
    Some(question)
}

/// An empty answer says the file couldn't be read.
fn read_facts(answer: &[u8], count: usize) -> Option<Vec<Fact>> {
    let mut from = Reader(answer);
    (0..count).map(|_| Fact::decode(&mut from)).collect()
}

fn ask_inside(path: &Path, texts: &[&Needle], hand: &mut Hand) -> Option<Vec<bool>> {
    if !can_read(path) {
        hand.is_lame = true;
        return None;
    }
    let mut question = vec![TEXTS];
    put_text(&mut question, path.as_os_str().as_encoded_bytes());
    for text in texts {
        text.encode(&mut question);
    }
    let answer = hand.ask(&question, PATIENCE)?;
    let found: Vec<bool> = answer.iter().map(|b| *b != 0).collect();
    (found.len() == texts.len()).then_some(found)
}

/// Whether this file stays. What is faster to know comes first, because it often settles it.
fn judge(case: &mut Case, expr: &Expr, hand: &mut Hand) -> Known {
    case.measure(false, hand);
    let now = case.judge(expr);
    if now != Known::Pending {
        return now;
    }
    for coding in [
        Coding::Any,
        Coding::Utf8,
        Coding::Ansi,
        Coding::Utf16,
        Coding::Utf16Big,
    ] {
        case.read(coding, hand);
        let now = case.judge(expr);
        if now != Known::Pending {
            return now;
        }
    }
    case.measure(true, hand);
    case.judge(expr)
}

/// The rows nobody has taken yet.
struct Queue<F> {
    next: F,
    rows: VecDeque<Row>,
    first: u32,
}

impl<F: FnMut() -> Option<Vec<Row>>> Queue<F> {
    /// A handful of them, with the number of the first.
    fn take(&mut self) -> Option<(u32, Vec<Row>)> {
        while self.rows.is_empty() {
            self.rows.extend((self.next)()?);
        }
        let lot: Vec<Row> = self.rows.drain(..self.rows.len().min(LOT)).collect();
        let first = self.first;
        self.first += lot.len() as u32;
        Some((first, lot))
    }
}

/// Goes through all the rows `next` hands over. `program` is who serves as the helper. `tell` receives the progress and returns whether to continue, and is sometimes called with nothing new, so the listener has a chance to show what it already received.
pub fn run(
    job: &Job,
    program: &Path,
    next: impl FnMut() -> Option<Vec<Row>> + Send,
    tell: impl FnMut(&Told) -> bool + Send,
) {
    let parts = divide(&job.text, job.manners, &Calendar::now(job.habits));
    if parts.unclear.is_some() || (parts.wants.is_none() && job.order.is_none()) {
        return;
    }
    let expr = parts.wants;
    let mut wants = Vec::new();
    if let Some(expr) = &expr {
        expr.wants(&mut |want| wants.push(want));
    }
    let mut has_runs = matches!(&job.order, Some((field, _)) if property::is_run(field));
    for want in &wants {
        has_runs |= matches!(want, Want::Fact(field, _) if property::is_run(field));
    }
    let opened = if has_runs {
        runs::all(&runs::home())
    } else {
        HashMap::new()
    };
    let ranks = job.order.as_ref().map(|_| Mutex::new(Ranks::default()));
    let queue = Mutex::new(Queue {
        next,
        rows: VecDeque::new(),
        first: 0,
    });
    let tell = Mutex::new(tell);
    let is_stopped = AtomicBool::new(false);
    let say = |told: &Told| {
        if !tell.lock().unwrap()(told) {
            is_stopped.store(true, Ordering::Relaxed);
        }
    };
    let watch = Watch::default();
    let work = || {
        let mut hand = Hand {
            program,
            watch: &watch,
            talk: None,
            is_lame: false,
            runs: Some(&opened),
            #[cfg(unix)]
            read: Default::default(),
        };
        let mut told = Told::default();
        let mut last = Instant::now();
        while !is_stopped.load(Ordering::Relaxed) {
            let Some((first, lot)) = queue.lock().unwrap().take() else {
                break;
            };
            for (at, row) in (first..).zip(&lot) {
                let mut case = Case::new(row, &wants);
                let known = match &expr {
                    // What vanished from the disk comes without a name.
                    _ if row.name.is_empty() => Known::No,
                    Some(expr) => judge(&mut case, expr, &mut hand),
                    None => Known::Yes,
                };
                told.seen += 1;
                match known {
                    Known::Yes => match (&ranks, &job.order) {
                        (Some(ranks), Some((field, _))) => {
                            let value = case.rank(field, &mut hand);
                            ranks.lock().unwrap().new.push((at, value));
                        }
                        _ => told.places.push(at),
                    },
                    Known::Never if !row.is_dir => told.unread += 1,
                    _ => {}
                }
                told.is_lame |= std::mem::take(&mut hand.is_lame);
                if last.elapsed() >= TICK {
                    say(&std::mem::take(&mut told));
                    last = Instant::now();
                }
            }
        }
        if !told.is_empty() {
            say(&told);
        }
    };
    // While the reading goes on, the list is sorted again only now and then: with many items that costs, and on the other side too.
    let mut next_rank = Instant::now() + RANK;
    let tick = || {
        say(&Told::default());
        if let (Some(ranks), Some((_, is_descending))) = (&ranks, &job.order)
            && Instant::now() >= next_rank
        {
            let start = Instant::now();
            if let Some(told) = ranks.lock().unwrap().told(*is_descending) {
                say(&told);
            }
            next_rank = Instant::now() + RANK.max(start.elapsed() * RANK_COST);
        }
    };
    let threads = std::thread::available_parallelism().map_or(2, usize::from);
    std::thread::scope(|scope| {
        scope.spawn(|| watch.guard(tick));
        let hands: Vec<_> = (0..threads.min(THREADS))
            .map(|_| scope.spawn(work))
            .collect();
        for hand in hands {
            _ = hand.join();
        }
        watch.end();
    });
    if let (Some(ranks), Some((_, is_descending))) = (&ranks, &job.order)
        && let Some(told) = ranks.lock().unwrap().told(*is_descending)
    {
        say(&told);
    }
}

/// The rows that stay, with the value that sorts them.
#[derive(Default)]
struct Ranks {
    sorted: Vec<(u32, Value)>,
    new: Vec<(u32, Value)>,
}

impl Ranks {
    /// All of them in order, if any came in since last time. The ones with the same value stay as they were in the list.
    fn told(&mut self, is_descending: bool) -> Option<Told> {
        if self.new.is_empty() {
            return None;
        }
        self.sorted.append(&mut self.new);
        self.sorted.sort_by(|a, b| {
            let order = a.1.compare(&b.1, is_descending);
            order.then(a.0.cmp(&b.0))
        });
        Some(Told {
            is_ranked: true,
            places: self.sorted.iter().map(|rank| rank.0).collect(),
            ..Default::default()
        })
    }
}

/// The properties of one file at a time, for the window's columns. `next` hands over the following one and `tell` receives what there is to show, in the order of the fields, or `None` if it couldn't be read. The helper only lasts while this doesn't return, and `is_over` kills it in the middle of a file nobody wants anymore.
pub fn look_up(
    program: &Path,
    mut next: impl FnMut() -> Option<(Row, Vec<String>)>,
    mut tell: impl FnMut(&Row, Option<Vec<Fact>>),
    is_over: impl Fn() -> bool + Sync,
) {
    let watch = Watch::default();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            watch.guard(|| {
                if is_over() {
                    watch.cut();
                }
            })
        });
        let mut hand = Hand {
            program,
            watch: &watch,
            talk: None,
            is_lame: false,
            runs: None,
            #[cfg(unix)]
            read: Default::default(),
        };
        while let Some((row, fields)) = next().filter(|_| !is_over()) {
            let fields: Vec<&str> = fields.iter().map(String::as_str).collect();
            let facts = facts(&path_of(row.path()), &row, &fields, &mut hand);
            tell(&row, facts);
        }
        watch.end();
    });
}

/// Every property that can become a column on this Windows, with the name the user knows. It also goes through a helper, because the list brings into memory libraries that serve only it.
#[cfg(windows)]
pub fn all_fields(program: &Path) -> Option<Vec<(String, String)>> {
    let watch = Watch::default();
    std::thread::scope(|scope| {
        scope.spawn(|| watch.guard(|| {}));
        let hand = Hand {
            program,
            watch: &watch,
            talk: None,
            is_lame: false,
            runs: None,
            #[cfg(unix)]
            read: Default::default(),
        };
        let answer = hand
            .open()
            .and_then(|mut talk| watch.ask(&mut talk, Some(&[NAMES]), START));
        watch.end();
        let answer = answer?;
        let mut from = Reader(&answer);
        let mut out = Vec::new();
        while let Some(field) = from.text() {
            let label = String::from_utf8(from.text()?).ok()?;
            out.push((String::from_utf8(field).ok()?, label));
        }
        Some(out)
    })
}

/// The sieve process.
pub fn sieve() -> io::Result<()> {
    process::become_sieve();
    let mut from = process::standard(io::stdin())?;
    let mut to = process::standard(io::stdout())?;
    let job = read_message(&mut from, MAX_REPLY)?;
    let job = job.and_then(|raw| Job::decode(&raw));
    let job = job.ok_or(io::ErrorKind::InvalidData)?;
    let next = || match Reply::decode(&read_message(&mut from, MAX_REPLY).ok()??)? {
        Reply::Taken(rows) => Some(rows),
        _ => None,
    };
    let tell = |told: &Told| write_message(&mut to, &told.encode()).is_ok();
    run(&job, &process::own()?, next, tell);
    Ok(())
}

/// A helper process, which answers about one file at a time.
pub fn hand() -> io::Result<()> {
    process::become_hand();
    let mut from = process::standard(io::stdin())?;
    let mut to = process::standard(io::stdout())?;
    write_message(&mut to, &[])?;
    while let Some(question) = read_message(&mut from, MAX_REPLY)? {
        let answer = answer(&question).unwrap_or_default();
        write_message(&mut to, &answer)?;
    }
    Ok(())
}

fn answer(question: &[u8]) -> Option<Vec<u8>> {
    let mut from = Reader(question);
    let what = from.u8()?;
    #[cfg(windows)]
    if what == NAMES {
        let mut out = Vec::new();
        for (field, label) in property::all().ok()? {
            put_text(&mut out, field.as_bytes());
            put_text(&mut out, label.as_bytes());
        }
        return Some(out);
    }
    let path = path_of(from.text()?);
    if what == FACTS {
        let mut fields = Vec::new();
        while let Some(field) = from.text() {
            fields.push(String::from_utf8(field).ok()?);
        }
        let mut out = Vec::new();
        let facts = property::read(&path, &fields).ok()?;
        facts.iter().for_each(|fact| fact.encode(&mut out));
        return Some(out);
    }
    let mut texts = Vec::new();
    while !from.0.is_empty() {
        texts.push(Needle::decode(&mut from)?);
    }
    let texts: Vec<&Needle> = texts.iter().collect();
    let found = find_inside(&path, &texts).ok()?;
    Some(found.into_iter().map(u8::from).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The open counts don't depend on opening the file, and so they hold even for a folder or for what no longer exists.
    #[test]
    fn open_counts_are_answered_without_a_helper() {
        let row = |name: &str, is_dir| Row {
            name: name.into(),
            folder: b"C:".to_vec(),
            is_dir,
            ..Default::default()
        };
        let run = Run {
            count: 3,
            last: 1_735_000_000,
        };
        let opened = HashMap::from([(row("fotos", true).path(), run)]);
        let watch = Watch::default();
        let mut hand = Hand {
            program: Path::new(r"C:\não existe.exe"),
            watch: &watch,
            talk: None,
            is_lame: false,
            runs: Some(&opened),
            #[cfg(unix)]
            read: Default::default(),
        };
        let calendar = Calendar::now(Habits::default());
        let mut passes = |text: &str, row: &Row| {
            let expr = divide(text, Manners::NONE, &calendar).wants.unwrap();
            let mut wants = Vec::new();
            expr.wants(&mut |want| wants.push(want));
            judge(&mut Case::new(row, &wants), &expr, &mut hand)
        };
        let (opened, never) = (row("fotos", true), row("outra.txt", false));
        for (text, wanted) in [
            ("aberturas:3", [Known::Yes, Known::No]),
            ("runcount:>=1", [Known::Yes, Known::No]),
            ("aberturas:0", [Known::No, Known::Yes]),
            ("aberto:2024", [Known::Yes, Known::No]),
            ("dr:<2024", [Known::No, Known::No]),
        ] {
            assert_eq!(
                [passes(text, &opened), passes(text, &never)],
                wanted,
                "{text}"
            );
        }
        assert!(!hand.is_lame);
    }

    #[test]
    fn messages_get_through_whole() {
        for order in [None, Some(("System.Title".to_owned(), true))] {
            let job = Job {
                text: "foto conteúdo:\"ação 🎉\"".into(),
                manners: Manners::NONE.toggled(crate::how::Manner::Case),
                habits: Habits {
                    month_first: true,
                    ..Default::default()
                },
                order,
            };
            assert_eq!(Job::decode(&job.encode()), Some(job));
        }
        for places in [vec![], vec![0, 7, u32::MAX]] {
            let told = Told {
                seen: 9,
                unread: 2,
                is_lame: places.is_empty(),
                is_ranked: !places.is_empty(),
                places,
            };
            assert_eq!(Told::decode(&told.encode()), Some(told));
        }
        assert_eq!(Told::decode(&[1, 2, 3]), None);
    }

    fn sifted(text: &str, rows: Vec<Row>) -> (u32, u32, Vec<u32>) {
        let all = sifted_by(Path::new("nenhum.exe"), text, rows);
        (all.seen, all.unread, all.places)
    }

    fn sifted_by(hand: &Path, text: &str, rows: Vec<Row>) -> Told {
        let job = Job {
            text: text.into(),
            ..Default::default()
        };
        let mut pieces: Vec<Vec<Row>> = rows.chunks(5).map(<[Row]>::to_vec).collect();
        pieces.reverse();
        let mut all = Told::default();
        run(
            &job,
            hand,
            || pieces.pop(),
            |told| {
                all.seen += told.seen;
                all.unread += told.unread;
                all.is_lame |= told.is_lame;
                all.places.extend(&told.places);
                true
            },
        );
        all.places.sort_unstable();
        all
    }

    /// A helper that ends with an error right away can't hold up the reading, nor pass for a file without the text. Its part is played by the program of these tests, which doesn't know the argument and exits.
    #[test]
    fn helper_that_does_not_start_neither_hangs_nor_reads_as_empty() {
        let folder = std::env::temp_dir().join(format!("snout-manco-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("a.pdf"), b"%PDF").unwrap();
        std::fs::write(folder.join("a.txt"), "nota fiscal").unwrap();
        let row = |name: &str| Row {
            name: name.into(),
            folder: folder.to_str().unwrap().into(),
            ..Default::default()
        };
        let mut rows = vec![row("a.pdf"); 500];
        rows.push(row("a.txt"));
        let start = Instant::now();
        let hand = std::env::current_exe().unwrap();
        let told = sifted_by(&hand, "content:nota", rows);
        assert_eq!((told.seen, told.unread), (501, 500));
        assert!(told.is_lame);
        assert_eq!(told.places, [500], "the rest is still being read");
        assert!(start.elapsed() < START, "{:?}", start.elapsed());
        // With none of those documents, nobody misses the helper.
        assert!(!sifted_by(&hand, "content:nota", vec![row("a.txt")]).is_lame);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn what_has_the_text_stays() {
        let folder = std::env::temp_dir().join(format!("snout-peneira-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let place = folder.to_str().unwrap().as_bytes();
        let mut rows = Vec::new();
        let mut wanted = Vec::new();
        for n in 0..100u32 {
            let name = format!("{n}.txt");
            std::fs::write(folder.join(&name), format!("nota {n} par {}", n % 2 == 0)).unwrap();
            if n % 2 == 0 {
                wanted.push(n);
            }
            rows.push(Row {
                name: name.into(),
                folder: place.into(),
                ..Default::default()
            });
        }
        let odd = |name: &str, is_dir| Row {
            name: name.into(),
            folder: place.into(),
            is_dir,
            ..Default::default()
        };
        // One that vanished after the search, one that doesn't open, one that needed a helper and a folder.
        rows.push(Row::default());
        rows.push(odd("nao existe.txt", false));
        std::fs::write(folder.join("a.pdf"), b"%PDF").unwrap();
        rows.push(odd("a.pdf", false));
        rows.push(odd(".", true));
        assert_eq!(
            sifted("conteúdo:\"PAR true\"", rows.clone()),
            (104, 2, wanted.clone())
        );
        let rest: Vec<u32> = (0..100).filter(|n| n % 2 == 1).collect();
        assert_eq!(
            sifted("!conteúdo:\"par true\"", rows.clone()),
            (104, 2, rest)
        );
        // One side of the | only the service can answer.
        let mixed = "nota|content:\"nota 7 \"";
        assert_eq!(sifted(mixed, rows.clone()), (0, 0, vec![]));
        let (_, _, found) = sifted("nota content:\"nota 7 \"|content:\"nota 9 \"", rows);
        assert_eq!(found, [7, 9]);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn stops_when_nobody_wants_to_listen_anymore() {
        let mut given = 0;
        let next = || {
            given += 1;
            std::thread::sleep(Duration::from_millis(1));
            Some(vec![Row {
                name: b"nao existe".to_vec(),
                folder: b"C:".to_vec(),
                ..Default::default()
            }])
        };
        let job = Job {
            text: "content:a".into(),
            ..Default::default()
        };
        run(&job, Path::new("nenhum.exe"), next, |_| false);
        assert!(given > 0);
    }
}
