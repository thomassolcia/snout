//! Whoever walks the disk: several threads read folders at the same time, and what each one read comes out through a single queue, with each folder after the one it is in.

use super::trail::{Chunk, join};
use crate::catalog::Fact;
use crate::listing::Listing;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{Builder, JoinHandle};
use std::time::Instant;

/// How many folders that were read wait for whoever will use them. Without a limit, the whole disk would fit in the queue.
const WAITING: usize = 256;
const STACK: usize = 128 << 10;

#[derive(Default)]
struct Work {
    /// The last one in is the next to be read. Going down before moving sideways keeps the list short.
    stack: Vec<(u32, Vec<u8>)>,
    /// How many threads are reading, and may bring more folders.
    busy: usize,
}

#[derive(Default)]
struct Shared {
    work: Mutex<Work>,
    wake: Condvar,
    next: AtomicU32,
    is_over: AtomicBool,
}

impl Shared {
    /// The next folder. `None` when there are no more and no one who could find another.
    fn next(&self) -> Option<(u32, Vec<u8>)> {
        let mut work = self.work.lock().unwrap();
        loop {
            if self.is_over.load(Ordering::Relaxed) {
                return None;
            }
            if let Some(folder) = work.stack.pop() {
                work.busy += 1;
                return Some(folder);
            }
            if work.busy == 0 {
                return None;
            }
            work = self.wake.wait(work).unwrap();
        }
    }

    fn add(&self, folders: Vec<(u32, Vec<u8>)>) {
        let mut work = self.work.lock().unwrap();
        work.busy -= 1;
        work.stack.extend(folders);
        drop(work);
        // Also wakes whoever is waiting, so they learn it is over.
        self.wake.notify_all();
    }

    fn stop(&self) {
        // With the queue in hand, no one is between checking whether it is over and starting to wait.
        let work = self.work.lock().unwrap();
        self.is_over.store(true, Ordering::Relaxed);
        drop(work);
        self.wake.notify_all();
    }

    fn read<R>(&self, mut read: R, out: &SyncSender<Chunk>)
    where
        R: FnMut(&[u8]) -> io::Result<(Fact, Listing)>,
    {
        while let Some((number, path)) = self.next() {
            let read = read(&path).ok();
            let items = read.iter().flat_map(|read| read.1.items());
            let folders = items.filter(|item| item.is_dir);
            let mut inside: Vec<(u32, Vec<u8>)> =
                folders.map(|item| (0, join(&path, item.name))).collect();
            let first = self.next.fetch_add(inside.len() as u32, Ordering::Relaxed);
            for (number, folder) in (first..).zip(&mut inside) {
                folder.0 = number;
            }
            let chunk = Chunk {
                number,
                first,
                path,
                read,
            };
            // The folders in this one can only be read after it is in the queue.
            if out.send(chunk).is_err() {
                self.stop();
            }
            self.add(inside);
        }
    }
}

/// There are no more folders to read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Over;

pub struct Walk {
    shared: Arc<Shared>,
    chunks: Option<Receiver<Chunk>>,
    threads: Vec<JoinHandle<()>>,
    start: Instant,
}

impl Walk {
    /// Starts reading from `path`. Each thread has its own reader, which is created on it.
    pub fn start<R>(
        path: Vec<u8>,
        threads: usize,
        reader: impl Fn() -> R + Clone + Send + 'static,
    ) -> io::Result<Self>
    where
        R: FnMut(&[u8]) -> io::Result<(Fact, Listing)>,
    {
        let shared = Arc::new(Shared::default());
        shared.next.store(1, Ordering::Relaxed);
        shared.work.lock().unwrap().stack.push((0, path));
        let (send, chunks) = sync_channel(WAITING);
        let mut walk = Self {
            shared,
            chunks: Some(chunks),
            threads: Vec::new(),
            start: Instant::now(),
        };
        for _ in 0..threads.max(1) {
            let (shared, send, reader) = (walk.shared.clone(), send.clone(), reader.clone());
            let read = move || shared.read(reader(), &send);
            walk.threads
                .push(Builder::new().stack_size(STACK).spawn(read)?);
        }
        Ok(walk)
    }

    /// The next folder that has already been read. `None` if there is none yet.
    pub fn try_next(&self) -> Result<Option<Chunk>, Over> {
        let chunks = self.chunks.as_ref().ok_or(Over)?;
        match chunks.try_recv() {
            Ok(chunk) => Ok(Some(chunk)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(Over),
        }
    }

    pub fn started(&self) -> Instant {
        self.start
    }
}

impl Iterator for Walk {
    type Item = Chunk;

    fn next(&mut self) -> Option<Chunk> {
        self.chunks.as_ref()?.recv().ok()
    }
}

impl Drop for Walk {
    fn drop(&mut self) {
        self.shared.stop();
        // With no one on the other side, whoever is stuck on the full queue stops too.
        self.chunks = None;
        for thread in self.threads.drain(..) {
            _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::Data;
    use crate::listing::Item;
    use crate::slash::BYTE;

    const DEEP: usize = 5;
    const WIDE: usize = 6;

    /// Each folder has six, down to the fifth level, and one file. One of them does not open.
    fn read(path: &[u8]) -> io::Result<(Fact, Listing)> {
        let depth = path[1..].split(|b| *b == BYTE).filter(|p| !p.is_empty());
        let depth = depth.count();
        if path.ends_with(b"5") && depth == 2 {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let mut out = Listing::default();
        let mut add = |name: &str, is_dir: bool| {
            out.push(Item {
                parent: 0,
                is_dir,
                data: Data::default(),
                name: name.as_bytes(),
            });
        };
        add("arquivo", false);
        for at in (0..WIDE).filter(|_| depth < DEEP) {
            add(&at.to_string(), true);
        }
        let fact = Fact {
            is_dir: true,
            data: Data::default(),
        };
        Ok((fact, out))
    }

    #[test]
    fn each_folder_comes_after_the_one_it_is_in() {
        for threads in [1, 8] {
            let walk = Walk::start(vec![BYTE], threads, || read).unwrap();
            let mut paths = vec![Some(vec![BYTE])];
            let (mut count, mut closed) = (0, 0);
            for chunk in walk {
                let path = paths[chunk.number as usize].clone();
                assert_eq!(
                    path.as_ref(),
                    Some(&chunk.path),
                    "it arrived before the one above"
                );
                count += 1;
                closed += chunk.read.is_none() as usize;
                let items = chunk.read.iter().flat_map(|read| read.1.items());
                for (at, item) in (chunk.first as usize..).zip(items.filter(|i| i.is_dir)) {
                    paths.resize(paths.len().max(at + 1), None);
                    assert!(paths[at].is_none(), "two with the same number");
                    paths[at] = Some(join(&chunk.path, item.name));
                }
            }
            // 1 + 6 + 36 + 30·(6 + 36 + 216), because six of the second-level folders do not open.
            assert_eq!((count, closed), (1 + 6 + 36 + 30 * (6 + 36 + 216), 6));
        }
    }

    #[test]
    fn giving_up_midway_does_not_leave_anyone_waiting() {
        for taken in [0, 1, 300] {
            let mut walk = Walk::start(vec![BYTE], 4, || read).unwrap();
            assert_eq!(walk.by_ref().take(taken).count(), taken);
            drop(walk);
        }
        // And whoever waits until the end knows it is over.
        let mut walk = Walk::start(vec![BYTE], 2, || read).unwrap();
        while walk.next().is_some() {}
        assert_eq!(walk.try_next(), Err(Over));
    }
}
