//! The real Linux, for whoever keeps the tree up to date.

use super::files::{Reader, stat};
use super::mounts::{Mount, Mounts};
use super::notify::{Handles, Watch};
use super::trail::{Disk, Key, Note};
use super::tree::{Mail, System};
use super::walk::Walk;
use crate::catalog::Fact;
use crate::listing::Listing;
use crate::server::Hear;
use std::collections::HashSet;
use std::fs::File;
use std::io;
use std::os::fd::AsRawFd;
use std::sync::Arc;

const MOUNTS: &str = "/proc/self/mountinfo";
/// How many read the disk at the same time, on the first read and in the comparisons.
const READERS: usize = 8;
const QUIET_READERS: usize = 4;

pub struct Linux {
    /// The system signals through this file when something is mounted or unmounted.
    table: File,
    is_new: bool,
    mounts: Arc<Mounts>,
    /// The ones the administrator took out.
    out: Vec<Vec<u8>>,
    reader: Reader,
    watch: Watch,
    handles: Handles,
    /// The disks that do not send notifications.
    silent: HashSet<Vec<u8>>,
    log: fn(&str),
}

impl Linux {
    /// Only the administrator can.
    pub fn new(log: fn(&str)) -> io::Result<Self> {
        Ok(Self {
            table: File::open(MOUNTS)?,
            is_new: true,
            mounts: Arc::default(),
            out: Vec::new(),
            reader: Reader::new(Arc::default()),
            watch: Watch::new()?,
            handles: Handles::default(),
            silent: HashSet::new(),
            log,
        })
    }

    fn has_news(&self) -> bool {
        let mut wait = libc::pollfd {
            fd: self.table.as_raw_fd(),
            events: libc::POLLPRI,
            revents: 0,
        };
        // SAFETY: there is only one structure, and with a zero timeout the call returns at once.
        let count = unsafe { libc::poll(&mut wait, 1, 0) };
        count > 0 && wait.revents & (libc::POLLPRI | libc::POLLERR) != 0
    }
}

impl Disk for Linux {
    fn path(&mut self, folder: Key) -> Option<Vec<u8>> {
        self.watch.path(self.handles.get(folder)?)
    }

    fn stat(&mut self, path: &[u8]) -> io::Result<Option<Fact>> {
        stat(path)
    }

    fn list(&mut self, path: &[u8]) -> io::Result<(Fact, Listing)> {
        self.reader.list(path)
    }

    fn spelled(&mut self, path: &[u8]) -> io::Result<Option<(Fact, HashSet<Vec<u8>>)>> {
        if self.mounts.is_loose(path) {
            self.reader.names(path).map(Some)
        } else {
            Ok(None)
        }
    }

    fn is_left_out(&self, path: &[u8]) -> bool {
        self.mounts.is_left_out(path)
    }
}

/// Leaves what this thread reads and computes for when no one else needs the computer.
fn give_way() {
    const THIS_THREAD: u32 = 0;
    const WHO_PROCESS: i32 = 1;
    const IDLE_CLASS: i32 = 3 << 13;
    // SAFETY: both calls only pass numbers. If they fail, the reading just competes for the disk with the others.
    unsafe {
        let order = libc::SYS_ioprio_set;
        libc::syscall(order, WHO_PROCESS, THIS_THREAD, IDLE_CLASS);
        libc::setpriority(libc::PRIO_PROCESS, THIS_THREAD, 10);
    }
}

impl System for Linux {
    fn turned(&mut self) -> io::Result<Vec<Vec<u8>>> {
        if !self.has_news() && !self.is_new {
            return Ok(Vec::new());
        }
        self.is_new = true;
        let mounts = Mounts::without(&std::fs::read(MOUNTS)?, &self.out);
        let changes = mounts.changes(&self.mounts);
        self.mounts = Arc::new(mounts);
        self.reader = Reader::new(self.mounts.clone());
        self.watch.forget_places();
        let before = std::mem::take(&mut self.silent);
        for mount in &self.mounts.used {
            let Err(e) = self.watch.add(&mount.point) else {
                continue;
            };
            if !before.contains(&mount.point) {
                let point = String::from_utf8_lossy(&mount.point);
                let kind = &mount.kind;
                (self.log)(&format!("{point} ({kind}) does not tell what changes: {e}"));
            }
            self.silent.insert(mount.point.clone());
        }
        for mount in self.mounts.alone() {
            _ = self.watch.leave(&mount.point);
        }
        self.is_new = false;
        Ok(changes)
    }

    fn disks(&self) -> Vec<(Vec<u8>, bool)> {
        let one = |is_in| move |mount: &Mount| (mount.point.clone(), is_in);
        let used = self.mounts.used.iter().map(one(true));
        used.chain(self.mounts.aside.iter().map(one(false)))
            .collect()
    }

    fn leave_out(&mut self, points: &[Vec<u8>]) {
        self.out = points.to_vec();
        self.is_new = true;
    }

    fn silent(&self) -> Vec<Vec<u8>> {
        self.silent.iter().cloned().collect()
    }

    fn mail(&mut self, notes: &mut Vec<Note>) -> io::Result<Mail> {
        self.handles = Handles::default();
        let (len, is_whole) = self.watch.read(&mut self.handles, notes)?;
        Ok(match (len, is_whole) {
            (_, false) => Mail::Lost,
            (0, _) => Mail::Empty,
            _ => Mail::Some,
        })
    }

    fn walk(&mut self, path: Vec<u8>, is_quiet: bool) -> io::Result<Walk> {
        let most = if is_quiet { QUIET_READERS } else { READERS };
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(most));
        let mounts = self.mounts.clone();
        Walk::start(path, threads, move || {
            if is_quiet {
                give_way();
            }
            let mut reader = Reader::new(mounts.clone());
            move |path: &[u8]| reader.list(path)
        })
    }

    fn ear(&self) -> Option<Box<dyn Hear>> {
        Some(Box::new(self.watch.ear().ok()?))
    }

    fn let_go(&mut self) {
        self.watch.close();
    }
}
