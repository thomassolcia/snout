//! Quem percorre o disco: várias threads leem pastas ao mesmo tempo, e o que cada uma leu sai por uma fila só, com cada pasta depois daquela em que ela está.

use super::trail::{Chunk, join};
use crate::catalog::Fact;
use crate::listing::Listing;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{Builder, JoinHandle};
use std::time::Instant;

/// Quantas pastas lidas esperam por quem vai usá-las. Sem um limite, o disco inteiro caberia na fila.
const WAITING: usize = 256;
const STACK: usize = 128 << 10;

#[derive(Default)]
struct Work {
    /// A última que entrou é a próxima a ser lida. Descer antes de seguir para o lado deixa a lista curta.
    stack: Vec<(u32, Vec<u8>)>,
    /// Quantas threads estão lendo, e podem trazer mais pastas.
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
    /// A próxima pasta. `None` quando não há mais nenhuma nem quem possa achar outra.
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
        // Também acorda quem espera para saber que acabou.
        self.wake.notify_all();
    }

    fn stop(&self) {
        // Com a fila na mão, ninguém está entre olhar se acabou e começar a esperar.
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
            // As pastas que há nesta só podem ser lidas depois de ela estar na fila.
            if out.send(chunk).is_err() {
                self.stop();
            }
            self.add(inside);
        }
    }
}

/// Não há mais nenhuma pasta para ler.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Over;

pub struct Walk {
    shared: Arc<Shared>,
    chunks: Option<Receiver<Chunk>>,
    threads: Vec<JoinHandle<()>>,
    start: Instant,
}

impl Walk {
    /// Começa a ler a partir de `path`. Cada thread tem o seu leitor, que é criado nela.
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

    /// A próxima pasta que já foi lida. `None` se ainda não há nenhuma.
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
        // Sem ninguém do outro lado, quem está preso na fila cheia também para.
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

    /// Cada pasta tem seis, até a quinta de profundidade, e um arquivo. Uma delas não abre.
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
    fn cada_pasta_vem_depois_daquela_em_que_esta() {
        for threads in [1, 8] {
            let walk = Walk::start(vec![BYTE], threads, || read).unwrap();
            let mut paths = vec![Some(vec![BYTE])];
            let (mut count, mut closed) = (0, 0);
            for chunk in walk {
                let path = paths[chunk.number as usize].clone();
                assert_eq!(path.as_ref(), Some(&chunk.path), "chegou antes da de cima");
                count += 1;
                closed += chunk.read.is_none() as usize;
                let items = chunk.read.iter().flat_map(|read| read.1.items());
                for (at, item) in (chunk.first as usize..).zip(items.filter(|i| i.is_dir)) {
                    paths.resize(paths.len().max(at + 1), None);
                    assert!(paths[at].is_none(), "dois com o mesmo número");
                    paths[at] = Some(join(&chunk.path, item.name));
                }
            }
            // 1 + 6 + 36 + 30·(6 + 36 + 216), porque seis das pastas do segundo nível não abrem.
            assert_eq!((count, closed), (1 + 6 + 36 + 30 * (6 + 36 + 216), 6));
        }
    }

    #[test]
    fn quem_desiste_no_meio_nao_fica_esperando() {
        for taken in [0, 1, 300] {
            let mut walk = Walk::start(vec![BYTE], 4, || read).unwrap();
            assert_eq!(walk.by_ref().take(taken).count(), taken);
            drop(walk);
        }
        // E quem espera até o fim sabe que acabou.
        let mut walk = Walk::start(vec![BYTE], 2, || read).unwrap();
        while walk.next().is_some() {}
        assert_eq!(walk.try_next(), Err(Over));
    }
}
