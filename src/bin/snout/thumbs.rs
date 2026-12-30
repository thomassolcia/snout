//! The thumbnails of the grid, the same on Windows and Linux. What changes is who makes them.
//!
//! Only the ones on screen and a few neighbors stay here: each one takes 40 to 260 KB, and keeping all the ones that have passed would fill the memory in one scroll.

use snout::protocol::Row;
use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex};

/// Two can handle a screen without two huge photos becoming four in memory at the same time.
const WORKERS: usize = 2;

/// The file and its date. A file saved again is a different image.
pub type Key = (Vec<u8>, u32);

fn key(row: &Row) -> Key {
    (row.path(), row.modified)
}

/// What the window and the threads share.
struct Desk<I> {
    /// What is missing for the current screen. The next one is at the end.
    wanted: Vec<Key>,
    busy: Vec<Key>,
    done: Vec<(Key, Option<I>)>,
    /// The window has already been told and has not come to fetch yet.
    is_told: bool,
    is_closed: bool,
}

type Shared<I> = (Mutex<Desk<I>>, Condvar);

fn empty<I>() -> Arc<Shared<I>> {
    let desk = Desk {
        wanted: Vec::new(),
        busy: Vec::new(),
        done: Vec::new(),
        is_told: false,
        is_closed: false,
    };
    Arc::new((Mutex::new(desk), Condvar::new()))
}

struct Slot<I> {
    /// `None` when the file has no thumbnail.
    image: Option<I>,
    seen: u64,
}

pub struct Thumbs<I> {
    shared: Arc<Shared<I>>,
    ready: HashMap<Key, Slot<I>>,
    turn: u64,
}

impl<I: Send + 'static> Thumbs<I> {
    /// `load` makes the image of a file, or says it has none, and can take a while. `around` receives the whole work of each thread, for whoever needs to set something up before and undo it afterwards. `notify` is called from there when there are new images to fetch with [`Thumbs::collect`].
    pub fn start(
        load: impl Fn(&Key) -> Option<I> + Clone + Send + 'static,
        around: impl FnOnce(&mut dyn FnMut()) + Clone + Send + 'static,
        notify: impl Fn() + Clone + Send + 'static,
    ) -> Self {
        let shared = empty();
        for _ in 0..WORKERS {
            let shared = shared.clone();
            let (load, around, notify) = (load.clone(), around.clone(), notify.clone());
            std::thread::spawn(move || around(&mut || work(&shared, &load, &notify)));
        }
        Self {
            shared,
            ready: HashMap::new(),
            turn: 0,
        }
    }

    pub fn get(&self, row: &Row) -> Option<&I> {
        self.ready.get(&key(row))?.image.as_ref()
    }

    /// Says what is on screen, from top to bottom. What is missing goes into the queue in place of what was awaited before, and what left longest ago is erased.
    pub fn show<'a>(&mut self, rows: impl Iterator<Item = &'a Row>) {
        self.turn += 1;
        let (mut many, mut missing) = (0, Vec::new());
        // A folder always has the same drawing.
        for row in rows.filter(|r| !r.is_dir) {
            many += 1;
            let key = key(row);
            match self.ready.get_mut(&key) {
                Some(slot) => slot.seen = self.turn,
                None => missing.push(key),
            }
        }
        let room = many + many / 2;
        if self.ready.len() > room {
            let mut seen: Vec<u64> = self.ready.values().map(|s| s.seen).collect();
            seen.sort_unstable_by(|a, b| b.cmp(a));
            let oldest = seen[room];
            let turn = self.turn;
            self.ready.retain(|_, s| s.seen > oldest || s.seen == turn);
        }
        let (desk, changed) = &*self.shared;
        let mut desk = desk.lock().unwrap();
        missing.retain(|k| !desk.busy.contains(k) && !desk.done.iter().any(|d| d.0 == *k));
        missing.reverse();
        if desk.wanted != missing {
            desk.wanted = missing;
            changed.notify_all();
        }
    }

    /// Fetches the ones that are ready. Returns whether any has an image.
    pub fn collect(&mut self) -> bool {
        let done = {
            let mut desk = self.shared.0.lock().unwrap();
            desk.is_told = false;
            std::mem::take(&mut desk.done)
        };
        let has_new = done.iter().any(|d| d.1.is_some());
        let seen = self.turn;
        for (key, image) in done {
            self.ready.insert(key, Slot { image, seen });
        }
        has_new
    }

    /// How many already have an answer, with or without an image.
    #[cfg(test)]
    pub fn known(&self) -> usize {
        self.ready.len()
    }
}

impl<I> Drop for Thumbs<I> {
    fn drop(&mut self) {
        let mut desk = self.shared.0.lock().unwrap();
        desk.is_closed = true;
        self.shared.1.notify_all();
    }
}

fn work<I>(shared: &Shared<I>, load: &impl Fn(&Key) -> Option<I>, notify: &impl Fn()) {
    let (desk, changed) = shared;
    let mut now = desk.lock().unwrap();
    while !now.is_closed {
        let Some(key) = now.wanted.pop() else {
            now = changed.wait(now).unwrap();
            continue;
        };
        now.busy.push(key.clone());
        drop(now);
        let image = load(&key);
        now = desk.lock().unwrap();
        now.busy.retain(|k| *k != key);
        now.done.push((key, image));
        if !now.is_told && !now.is_closed {
            now.is_told = true;
            notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(at: u32) -> Row {
        Row {
            name: format!("foto {at}.jpg").into_bytes(),
            folder: b"C:".to_vec(),
            modified: at,
            ..Default::default()
        }
    }

    /// Without the threads, so that the test decides when each image is ready.
    fn idle() -> Thumbs<()> {
        Thumbs {
            shared: empty(),
            ready: HashMap::new(),
            turn: 0,
        }
    }

    fn finish_all(thumbs: &mut Thumbs<()>) {
        {
            let mut desk = thumbs.shared.0.lock().unwrap();
            while let Some(key) = desk.wanted.pop() {
                desk.done.push((key, Some(())));
            }
        }
        thumbs.collect();
    }

    #[test]
    fn keeps_only_what_is_on_screen_and_a_bit_more() {
        let mut thumbs = idle();
        for screen in 0..30 {
            let rows: Vec<Row> = (screen * 20..screen * 20 + 20).map(row).collect();
            thumbs.show(rows.iter());
            finish_all(&mut thumbs);
            thumbs.show(rows.iter());
            assert!(thumbs.ready.len() <= 30, "{} kept", thumbs.ready.len());
            assert!(rows.iter().all(|r| thumbs.get(r).is_some()), "{screen}");
        }
        thumbs.show(std::iter::empty());
        assert!(thumbs.ready.is_empty());
    }

    #[test]
    fn scrolling_replaces_the_queue_and_the_top_one_comes_first() {
        let mut thumbs = idle();
        let rows: Vec<Row> = (0..40).map(row).collect();
        thumbs.show(rows[..20].iter());
        thumbs.shared.0.lock().unwrap().busy.push(key(&rows[25]));
        thumbs.show(rows[20..].iter());
        let desk = thumbs.shared.0.lock().unwrap();
        let next: Vec<Key> = desk.wanted.iter().rev().cloned().collect();
        let wanted = rows[20..].iter().filter(|r| r.modified != 25).map(key);
        assert_eq!(next, wanted.collect::<Vec<_>>());
    }

    #[test]
    fn file_saved_again_asks_for_another_image() {
        let mut thumbs = idle();
        let mut one = row(1);
        thumbs.show([&one].into_iter());
        finish_all(&mut thumbs);
        assert!(thumbs.get(&one).is_some());
        one.modified += 1;
        assert!(thumbs.get(&one).is_none());
        // A folder does not go into the queue.
        let folder = Row {
            is_dir: true,
            ..row(2)
        };
        thumbs.show([&one, &folder].into_iter());
        assert_eq!(thumbs.shared.0.lock().unwrap().wanted, [key(&one)]);
    }
}
