//! The window's side of a search that needs to open the files: it takes the rows from the service to the sieve, and the sieve's answer back to the service.
//!
//! The window opens nothing and does not gather the list. The rows pass by the handful through two threads that only exist during the reading, and the list that shows is still the service's.

use snout::calendar::Calendar;
use snout::chosen::Chosen;
use snout::client::Helper;
use snout::local::divide;
use snout::memory::give_back;
use snout::process::{self, Process, Talk};
use snout::protocol::{Keep, MAX_REPLY, MAX_ROWS, Reply, Row, read_message, write_message};
use snout::sieve::{Job, SIEVE, Told};
use std::fs::File;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How often the new hits go into the list. In a large list the update costs more, and then the interval grows with it.
const STEP: Duration = Duration::from_millis(250);
const COST: u32 = 10;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stage {
    Going,
    Over,
    /// The sieve did not open or crashed.
    Broken,
}

/// Where the rows come from and where the answer goes back to: the service.
pub trait Lines: Send + Sync + 'static {
    fn is_current(&self) -> bool;
    fn rows(&self, list: u64, range: Range<u32>) -> Option<Vec<Row>>;
    fn keep(&self, list: u64, keep: Keep) -> bool;
    fn news(&self, list: u64) -> Option<(u64, u32, Chosen)>;
}

impl Lines for Helper {
    fn is_current(&self) -> bool {
        self.is_current()
    }

    fn rows(&self, list: u64, range: Range<u32>) -> Option<Vec<Row>> {
        self.rows(list, range)
    }

    fn keep(&self, list: u64, keep: Keep) -> bool {
        self.keep(list, keep)
    }

    fn news(&self, list: u64) -> Option<(u64, u32, Chosen)> {
        self.news(list)
    }
}

/// How much of the reading is done.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Progress {
    pub seen: u32,
    pub total: u32,
    /// How many could not be read.
    pub unread: u32,
    /// Whoever reads the documents did not even start, or does not exist on this computer.
    pub is_lame: bool,
}

#[derive(Default)]
struct State {
    seen: AtomicU32,
    unread: AtomicU32,
    is_lame: AtomicBool,
    total: AtomicU32,
    stage: AtomicU8,
    cost: AtomicU32,
    process: Mutex<Option<Process>>,
}

/// A reading in progress, or already finished. When it goes out of scope it is canceled.
pub struct Sift {
    state: Arc<State>,
    /// The list the rows come from.
    pub list: u64,
    pub is_again: bool,
}

/// What the reading will look at.
pub enum Over {
    /// The whole list, with this size.
    All(u32),
    /// Only what changed since the list was dictated.
    News,
}

impl Sift {
    /// `list` is the list the service found or, to look at the news, the one already dictated. `notify` is called from another thread when there is progress to show.
    pub fn start(
        helper: impl Lines,
        list: u64,
        over: Over,
        job: Job,
        notify: impl Fn() + Send + 'static,
    ) -> Self {
        let state = Arc::new(State::default());
        let sift = Self {
            state: state.clone(),
            list,
            is_again: matches!(over, Over::News),
        };
        std::thread::spawn(move || {
            let helper = Arc::new(helper);
            let start = Instant::now();
            let is_good = state.work(&helper, list, over, &job, &notify).is_some();
            let cost = start.elapsed().as_millis().min(u32::MAX as u128);
            state.cost.store(cost as u32, Relaxed);
            let stage = if is_good { Stage::Over } else { Stage::Broken };
            state.stage.store(stage as u8, Relaxed);
            state.process.lock().unwrap().take();
            // The rows passed through here by the thousands, and Windows would keep their space for next time.
            give_back();
            if helper.is_current() {
                notify();
            }
        });
        sift
    }

    pub fn stage(&self) -> Stage {
        match self.state.stage.load(Relaxed) {
            0 => Stage::Going,
            1 => Stage::Over,
            _ => Stage::Broken,
        }
    }

    pub fn progress(&self) -> Progress {
        Progress {
            seen: self.state.seen.load(Relaxed),
            total: self.state.total.load(Relaxed),
            unread: self.state.unread.load(Relaxed),
            is_lame: self.state.is_lame.load(Relaxed),
        }
    }

    /// How long the whole reading took.
    pub fn cost(&self) -> Duration {
        Duration::from_millis(self.state.cost.load(Relaxed).into())
    }
}

impl Drop for Sift {
    fn drop(&mut self) {
        // The two threads end on their own when the conversation with it breaks.
        if let Some(process) = &*self.state.process.lock().unwrap() {
            process.end();
        }
    }
}

/// Where in the list is the row of number `at` among the ones that were sent.
fn place(starts: &[u32], chosen: &Chosen, at: u32) -> Option<u32> {
    let which = starts
        .partition_point(|start| *start <= at)
        .checked_sub(1)?;
    let range = chosen.ranges().get(which)?;
    let place = range.start + (at - starts[which]);
    range.contains(&place).then_some(place)
}

/// How many rows come before each stretch.
fn starts(chosen: &Chosen) -> Vec<u32> {
    let add = |sum: &mut u32, range: &std::ops::Range<u32>| {
        let start = *sum;
        *sum += range.end - range.start;
        Some(start)
    };
    chosen.ranges().iter().scan(0, add).collect()
}

/// Sends the rows to the sieve. It reads at its own pace, and this thread is the one that waits.
fn pump(helper: &impl Lines, list: u64, chosen: &Chosen, mut to: File) -> Option<()> {
    for range in chosen.ranges() {
        for start in range.clone().step_by(MAX_ROWS as usize) {
            let end = range.end.min(start + MAX_ROWS);
            let mut rows = helper.rows(list, start..end)?;
            // The ones that vanished from the disk count, otherwise the following ones would change places.
            rows.resize_with((end - start) as usize, Default::default);
            write_message(&mut to, &Reply::Taken(rows).encode()).ok()?;
        }
    }
    Some(())
}

impl State {
    /// `None` if it could not get to the end, almost always because the user has already searched for something else.
    fn work(
        &self,
        helper: &Arc<impl Lines>,
        list: u64,
        over: Over,
        job: &Job,
        notify: &dyn Fn(),
    ) -> Option<()> {
        let is_again = matches!(over, Over::News);
        let has_wants = divide(&job.text, job.manners, &Calendar::now(job.habits))
            .wants
            .is_some();
        let (base, chosen) = match over {
            Over::All(total) => (list, Chosen::from(0..total)),
            Over::News => {
                let (base, total, news) = helper.news(list)?;
                // The values of the others went away with the previous sieve, and without them there is no knowing where a new item goes in the order.
                let is_all = job.order.is_some();
                (base, if is_all { Chosen::from(0..total) } else { news })
            }
        };
        self.total.store(chosen.len(), Relaxed);
        // From here on the list the positions come from stays frozen.
        let nothing = Keep {
            is_last: true,
            is_ranked: job.order.is_some(),
            // Sorting alone removes no one: the ones not read yet go at the end.
            has_rest: job.order.is_some() && !has_wants,
            ..Default::default()
        };
        if !is_again && !helper.keep(base, nothing.clone()) {
            return None;
        }
        notify();
        let talk = Process::talk(&process::own().ok()?, SIEVE, false).ok()?;
        let Talk {
            process,
            mut to,
            mut from,
        } = talk;
        self.process.lock().unwrap().replace(process);
        // If the window gave up while it was starting, nobody ended it.
        if !helper.is_current() {
            return None;
        }
        write_message(&mut to, &job.encode()).ok()?;
        let starts = starts(&chosen);
        let pumping = std::thread::spawn({
            let (helper, chosen) = (helper.clone(), chosen.clone());
            move || pump(&*helper, base, &chosen, to)
        });
        let mut found = Vec::new();
        let (mut last, mut step) = (Instant::now() - STEP, STEP);
        let mut shown = Instant::now();
        while let Some(raw) = read_message(&mut from, MAX_REPLY).ok()? {
            let told = Told::decode(&raw)?;
            self.seen.fetch_add(told.seen, Relaxed);
            self.unread.fetch_add(told.unread, Relaxed);
            self.is_lame.fetch_or(told.is_lame, Relaxed);
            let places = told.places.iter();
            let places = places.filter_map(|at| place(&starts, &chosen, *at));
            if told.is_ranked {
                found = places.collect();
            } else {
                found.extend(places);
            }
            // The news goes in all at once, because whatever does not come leaves the list.
            if !is_again && !found.is_empty() && last.elapsed() >= step {
                let start = Instant::now();
                let keep = Keep {
                    places: std::mem::take(&mut found),
                    ..nothing.clone()
                };
                if !helper.keep(base, keep) {
                    return None;
                }
                last = Instant::now();
                step = STEP.max((last - start) * COST);
            }
            if shown.elapsed() >= STEP {
                shown = Instant::now();
                notify();
            }
        }
        pumping.join().ok()??;
        if self.seen.load(Relaxed) != chosen.len() {
            return None;
        }
        let keep = Keep {
            places: found,
            is_over: true,
            ..nothing
        };
        helper.keep(base, keep).then_some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The service, with a list of rows without names.
    #[derive(Default)]
    struct Fake;

    impl Lines for Fake {
        fn is_current(&self) -> bool {
            true
        }

        fn rows(&self, _: u64, range: Range<u32>) -> Option<Vec<Row>> {
            Some(vec![Row::default(); range.len()])
        }

        fn keep(&self, _: u64, _: Keep) -> bool {
            true
        }

        fn news(&self, _: u64) -> Option<(u64, u32, Chosen)> {
            Some((1, 9, Chosen::from(0..3)))
        }
    }

    /// The program of these tests plays the part of the sieve, and it does not know the argument and ends with an error.
    #[test]
    fn sieve_that_crashes_on_start_ends_the_reading() {
        let order = Some(("System.Title".to_owned(), false));
        for (over, order, total) in [
            (Over::All(2000), None, 2000),
            (Over::News, None, 3),
            (Over::News, order, 9),
        ] {
            let job = Job {
                text: "content:a".into(),
                order,
                ..Default::default()
            };
            let (tell, told) = std::sync::mpsc::channel();
            let sift = Sift::start(Fake, 1, over, job, move || _ = tell.send(()));
            while sift.stage() == Stage::Going {
                let wait = told.recv_timeout(Duration::from_secs(10));
                assert!(wait.is_ok(), "the read was left waiting");
            }
            assert_eq!(sift.stage(), Stage::Broken);
            let progress = sift.progress();
            assert_eq!((progress.seen, progress.total), (0, total));
        }
    }

    #[test]
    fn sent_row_goes_back_to_its_place() {
        let chosen = Chosen::new(vec![3..5, 9..10, 20..23]).unwrap();
        let starts = starts(&chosen);
        assert_eq!(starts, [0, 2, 3]);
        let places: Vec<_> = (0..7).map(|at| place(&starts, &chosen, at)).collect();
        let wanted = [3, 4, 9, 20, 21, 22].map(Some);
        assert_eq!(places[..6], wanted);
        assert_eq!(places[6], None, "the sieve cannot make up a row");
        let all = Chosen::from(0..100);
        assert_eq!(place(&super::starts(&all), &all, 42), Some(42));
    }
}
