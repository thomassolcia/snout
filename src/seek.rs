//! A search done from start to finish by whoever has no window, such as the command line.
//!
//! What depends on opening the files is read by this same process, with the sifting helpers held, and the answer goes back to the service, which starts treating the ones that stayed as a list. This way the list of a whole disk doesn't have to fit in the memory of whoever asked.

use crate::calendar::Calendar;
use crate::chosen::Chosen;
use crate::client::{begin, pieces, talk};
use crate::local::divide;
use crate::pipe::{Stream, connect};
use crate::protocol::{Ask, Keep, MAX_ROWS, Reply, Request, Results, Row, Search};
use crate::search::Query;
use crate::sieve::{self, Job};
use std::io;
use std::path::Path;

/// The service changes the numbering of the items from time to time, and whoever is in the middle of the list asks for another.
const TRIES: usize = 5;

/// Why there is no answer.
#[derive(Debug)]
pub enum Trouble {
    /// The service is not running.
    Offline,
    /// The stretch of the search that couldn't be understood, and whether it was from mixing in a `|` what each side answers.
    Unclear(String, bool),
    Broken(io::Error),
}

impl From<io::Error> for Trouble {
    fn from(error: io::Error) -> Self {
        Self::Broken(error)
    }
}

/// What the search found. The rows stay with the service, and come in pieces.
pub struct Found {
    stream: Stream,
    search: Search,
    list: u64,
    pub total: u32,
    /// Space taken by all of them.
    pub space: u64,
    /// How many couldn't be read, in a search that had to open the files.
    pub unread: u32,
    /// Some of them for lack of someone to read them, and not through any fault of the file.
    pub is_lame: bool,
    is_sifted: bool,
}

/// Runs the whole search and only returns with the list ready. `order` is the property that sorts it, in place of the order in `search`, and whether it goes from largest to smallest. `program` is who serves as the helper.
pub fn seek(
    pipe: &str,
    program: &Path,
    mut search: Search,
    order: Option<(String, bool)>,
) -> Result<Found, Trouble> {
    let calendar = Calendar::now(search.habits);
    let parts = divide(&search.text, search.manners, &calendar);
    if let Some(term) = parts.unclear {
        return Err(Trouble::Unclear(term, parts.is_mixed));
    }
    if let Some(term) = Query::read_as(&parts.rest, search.manners, &calendar).unclear() {
        return Err(Trouble::Unclear(term.to_owned(), false));
    }
    let has_wants = parts.wants.is_some();
    let text = std::mem::replace(&mut search.text, parts.rest);
    let mut stream = connect(pipe).map_err(|_| Trouble::Offline)?;
    let Results {
        list, total, space, ..
    } = begin(&mut stream, search.clone())?;
    let mut found = Found {
        stream,
        search,
        list,
        total,
        space,
        unread: 0,
        is_lame: false,
        is_sifted: false,
    };
    if total > 0 && (has_wants || order.is_some()) {
        let job = Job {
            text,
            manners: found.search.manners,
            habits: found.search.habits,
            order,
        };
        found.sift(&job, has_wants, program)?;
    }
    Ok(found)
}

impl Found {
    fn ask(&mut self, ask: Ask, first: u32, count: u32) -> io::Result<Reply> {
        let request = Request {
            ask,
            list: self.list,
            first,
            count,
        };
        talk(&mut self.stream, &request)
    }

    /// Tells the service which ones stay, and the list becomes theirs.
    fn keep(&mut self, keep: &Keep) -> io::Result<()> {
        let mut kept = None;
        for piece in pieces(keep) {
            match self.ask(Ask::Keep(piece), 0, 0)? {
                Reply::Done => {}
                Reply::Kept(results, _) => kept = Some(results),
                _ => return Err(io::ErrorKind::Interrupted.into()),
            }
        }
        let kept = kept.filter(|_| keep.is_over);
        if let Some(kept) = kept {
            (self.list, self.total, self.space) = (kept.list, kept.total, kept.space);
        }
        Ok(())
    }

    fn sift(&mut self, job: &Job, has_wants: bool, program: &Path) -> io::Result<()> {
        let nothing = Keep {
            is_last: true,
            is_ranked: job.order.is_some(),
            // Whoever only sorts takes nobody out.
            has_rest: !has_wants,
            ..Default::default()
        };
        // From here on the list the positions come from stays frozen.
        self.keep(&nothing)?;
        let total = self.total;
        let (mut at, mut trouble) = (0, None);
        let (mut seen, mut unread, mut places) = (0, 0, Vec::new());
        let mut is_lame = false;
        let next = || {
            let count = MAX_ROWS.min(total - at);
            if count == 0 || trouble.is_some() {
                return None;
            }
            let mut rows = match self.ask(Ask::Rows, at, count) {
                Ok(Reply::Results(found) | Reply::Kept(found, _)) if found.list == self.list => {
                    found.rows
                }
                Ok(_) => {
                    trouble = Some(io::ErrorKind::Interrupted.into());
                    return None;
                }
                Err(e) => {
                    trouble = Some(e);
                    return None;
                }
            };
            // The ones that vanished from the disk count, or the following ones would change places.
            rows.resize_with(count as usize, Default::default);
            at += count;
            Some(rows)
        };
        sieve::run(job, program, next, |told| {
            seen += told.seen;
            unread += told.unread;
            is_lame |= told.is_lame;
            if told.is_ranked {
                places.clear();
            }
            places.extend(&told.places);
            true
        });
        if let Some(trouble) = trouble {
            return Err(trouble);
        }
        if seen != total {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        (self.unread, self.is_lame) = (unread, is_lame);
        self.is_sifted = true;
        self.keep(&Keep {
            places,
            is_over: true,
            ..nothing
        })
    }

    /// A piece of the list, starting at position `first`. Whatever vanished from the disk in the meantime doesn't come.
    pub fn page(&mut self, first: u32, count: u32) -> io::Result<Vec<Row>> {
        for _ in 0..TRIES {
            let all = Ask::Take(Chosen::from(0..self.total));
            match self.ask(all, first, count.min(MAX_ROWS))? {
                Reply::Taken(rows) => return Ok(rows),
                // Redoing the one that read the files would cost another whole read.
                Reply::Gone if !self.is_sifted => {
                    let results = begin(&mut self.stream, self.search.clone())?;
                    (self.list, self.total) = (results.list, results.total);
                    if first >= self.total {
                        return Ok(Vec::new());
                    }
                }
                _ => break,
            }
        }
        Err(io::ErrorKind::Interrupted.into())
    }
}
