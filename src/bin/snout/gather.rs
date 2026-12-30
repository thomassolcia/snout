//! Fetches, for the lines that show, what each file says about itself.
//!
//! The values are read by a confined process, which ends shortly after the user stops scrolling. The window keeps the latest ones, already as text.

#[cfg(unix)]
use snout::format::date;
use snout::memory::give_back;
use snout::process;
use snout::property::{Fact, Value};
use snout::protocol::Row;
use snout::sieve;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// How many lines have their values in memory, and how many can be waiting. One that drops out of the queue is requested again if it is still on screen.
const KEPT: usize = 600;
const WAITING: usize = 120;
/// How long the process waits for one more line before ending.
const IDLE: Duration = Duration::from_secs(3);

/// The file and its state: when it changes, what was read before no longer holds.
type Key = (Vec<u8>, u32, u64);

fn key(row: &Row) -> Key {
    (row.path(), row.modified, row.size)
}

#[derive(Default)]
struct Desk {
    /// Each change of columns starts another round of reading, and the earlier ones stop.
    round: u64,
    fields: Vec<String>,
    waiting: VecDeque<Row>,
    /// `None` while the value is on its way.
    known: HashMap<Key, Option<Vec<String>>>,
    is_working: bool,
    /// A notice is already on its way to the window.
    is_told: bool,
}

/// What is known about the lines, and who is fetching the rest.
#[derive(Default)]
pub struct Gather(Arc<(Mutex<Desk>, Condvar)>);

impl Gather {
    /// Changes the requested columns and forgets what was known.
    pub fn reset(&self, fields: Vec<String>) {
        let mut desk = self.0.0.lock().unwrap();
        *desk = Desk {
            round: desk.round + 1,
            fields,
            ..Default::default()
        };
        self.0.1.notify_all();
    }

    /// The notice arrived, and the next value may send another.
    pub fn heard(&self) {
        self.0.0.lock().unwrap().is_told = false;
    }

    /// The texts of this line, if they have arrived, without asking for them.
    pub fn known(&self, row: &Row) -> Option<Vec<String>> {
        self.0.0.lock().unwrap().known.get(&key(row))?.clone()
    }

    /// The texts of this line, if they have arrived. Otherwise it joins the queue.
    pub fn of(&self, row: &Row, notify: impl Fn() + Send + 'static) -> Option<Vec<String>> {
        let mut desk = self.0.0.lock().unwrap();
        let key = key(row);
        if let Some(known) = desk.known.get(&key) {
            return known.clone();
        }
        if desk.known.len() >= KEPT {
            desk.known.retain(|_, known| known.is_none());
        }
        desk.known.insert(key, None);
        desk.waiting.push_back(row.clone());
        if desk.waiting.len() > WAITING
            && let Some(old) = desk.waiting.pop_front()
        {
            desk.known.remove(&self::key(&old));
        }
        if !std::mem::replace(&mut desk.is_working, true) {
            let (desk, round) = (self.0.clone(), desk.round);
            std::thread::spawn(move || work(&desk, round, notify));
        }
        self.0.1.notify_all();
        None
    }
}

impl Drop for Gather {
    /// The window closed, but with another one open the process goes on, and the reading of what belonged to this one must not go on with it.
    fn drop(&mut self) {
        self.reset(Vec::new());
    }
}

/// The properties already come written. Our dates come out like the others in the window.
fn shown(fact: Fact) -> String {
    match fact.value {
        Value::Date(seconds) if fact.shown.is_empty() => date(seconds as u32),
        _ => fact.shown,
    }
}

#[cfg(windows)]
fn date(seconds: u32) -> String {
    snout::format::Local::current().date(seconds)
}

fn work(shared: &(Mutex<Desk>, Condvar), round: u64, notify: impl Fn()) {
    let (desk, changed) = shared;
    let next = || {
        let mut desk = desk.lock().unwrap();
        loop {
            if desk.round != round {
                return None;
            }
            if let Some(row) = desk.waiting.pop_front() {
                return Some((row, desk.fields.clone()));
            }
            let (now, late) = changed.wait_timeout(desk, IDLE).unwrap();
            desk = now;
            if late.timed_out() && desk.round == round && desk.waiting.is_empty() {
                desk.is_working = false;
                return None;
            }
        }
    };
    let tell = |row: &Row, facts: Option<Vec<Fact>>| {
        let texts = facts.map(|facts| facts.into_iter().map(shown).collect());
        let mut desk = desk.lock().unwrap();
        if desk.round != round {
            return;
        }
        desk.known.insert(key(row), Some(texts.unwrap_or_default()));
        if !std::mem::replace(&mut desk.is_told, true) {
            drop(desk);
            notify();
        }
    };
    let is_over = || desk.lock().unwrap().round != round;
    if let Ok(program) = process::own() {
        sieve::look_up(&program, next, tell, is_over);
    }
    give_back();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(name: &str) -> Row {
        Row {
            name: name.into(),
            folder: b"C:".to_vec(),
            ..Default::default()
        }
    }

    /// The helper in these tests is their own program, which does not know the argument and exits. The line has to end up with an empty value, not wait forever.
    #[test]
    fn line_nobody_read_is_not_requested_forever() {
        let gather = Gather::default();
        gather.reset(vec!["System.Title".into()]);
        assert_eq!(gather.of(&row("a.mp3"), || {}), None);
        let start = std::time::Instant::now();
        let texts = loop {
            if let Some(texts) = gather.of(&row("a.mp3"), || {}) {
                break texts;
            }
            assert!(start.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(texts, [""; 0]);
        // Another date is another file.
        let newer = Row {
            modified: 5,
            ..row("a.mp3")
        };
        assert_eq!(gather.of(&newer, || {}), None);
        gather.reset(Vec::new());
        assert!(gather.0.0.lock().unwrap().known.is_empty());
    }

    #[test]
    fn closing_the_window_ends_the_reading() {
        let gather = Gather::default();
        gather.reset(vec!["System.Title".into()]);
        // As if someone were already working, so the queue stays full.
        gather.0.0.lock().unwrap().is_working = true;
        gather.of(&row("a.mp3"), || {});
        let desk = gather.0.clone();
        let round = desk.0.lock().unwrap().round;
        drop(gather);
        let desk = desk.0.lock().unwrap();
        assert_ne!(desk.round, round);
        assert!(desk.waiting.is_empty());
    }

    #[test]
    fn queue_does_not_grow_when_scrolling_fast() {
        let gather = Gather::default();
        // As if someone were already working, so nobody takes from the queue.
        gather.0.0.lock().unwrap().is_working = true;
        for n in 0..5000 {
            gather.of(&row(&n.to_string()), || {});
        }
        let desk = gather.0.0.lock().unwrap();
        assert_eq!(desk.waiting.len(), WAITING);
        assert_eq!(desk.known.len(), WAITING);
        assert_eq!(desk.waiting.back().unwrap().name, b"4999");
    }
}
