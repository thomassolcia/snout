//! The system's notifications about a whole disk.
//!
//! `fanotify` marks the filesystem all at once, without needing a mark per folder like `inotify`, and tells the name of what changed and which folder it was in. The folder comes as a number from the disk itself, which stays with it after a rename, and the path can only be found by asking. The system keeps the notifications in a queue until someone reads them, but only while whoever asked for them is running.

use super::trail::{Key, Note, Spot};
use std::collections::HashMap;

const MOVED_FROM: u64 = 0x40;
const MOVED_TO: u64 = 0x80;
const CREATE: u64 = 0x100;
const DELETE: u64 = 0x200;
const OVERFLOW: u64 = 0x4000;
const RENAME: u64 = 0x1000_0000;

/// The three kinds of place a notification carries: the only one, where it moved from and where it moved to.
const PLACE: u8 = 2;
const OLD_PLACE: u8 = 10;
const NEW_PLACE: u8 = 12;

/// The system's number for a disk.
pub type DiskId = [u8; 8];

/// A folder as the system knows it: the disk, and a number only the system understands.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct Handle {
    pub disk: DiskId,
    /// With the size and the type in front, the way the system wants it back.
    pub raw: Box<[u8]>,
}

/// The folders of a batch of notifications.
#[derive(Default)]
pub struct Handles {
    all: Vec<Handle>,
    keys: HashMap<Handle, Key>,
}

impl Handles {
    fn key(&mut self, handle: Handle) -> Key {
        *self.keys.entry(handle).or_insert_with_key(|handle| {
            self.all.push(handle.clone());
            self.all.len() - 1
        })
    }

    pub fn get(&self, key: Key) -> Option<&Handle> {
        self.all.get(key)
    }
}

fn word(raw: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_ne_bytes(raw.get(at..at + 4)?.try_into().ok()?))
}

fn short(raw: &[u8], at: usize) -> Option<usize> {
    let raw = raw.get(at..at + 2)?.try_into().ok()?;
    Some(u16::from_ne_bytes(raw).into())
}

/// After the disk come the size of the number, its type, the number and the name, which ends in zero.
fn spot(record: &[u8], handles: &mut Handles) -> Option<Spot> {
    let disk = record.get(4..12)?.try_into().ok()?;
    let end = 20 + word(record, 12)? as usize;
    let raw = record.get(12..end)?.into();
    let name = record[end..].split(|b| *b == 0).next()?;
    Some(Spot {
        folder: handles.key(Handle { disk, raw }),
        name: name.to_vec(),
    })
}

/// Reads what the system wrote to the queue. Returns `false` if it lost notifications, and then no one knows what changed.
pub fn read(raw: &[u8], handles: &mut Handles, notes: &mut Vec<Note>) -> bool {
    let mut is_whole = true;
    let mut rest = raw;
    while let Some(len) = word(rest, 0) {
        let Some((event, more)) = rest.split_at_checked(len as usize).filter(|_| len > 0) else {
            break;
        };
        rest = more;
        let mask = event.get(8..16).and_then(|raw| raw.try_into().ok());
        let (Some(mask), Some(head)) = (mask.map(u64::from_ne_bytes), short(event, 6)) else {
            break;
        };
        is_whole &= mask & OVERFLOW == 0;
        let (mut from, mut to) = (None, None);
        let mut records = event.get(head..).unwrap_or_default();
        while let Some(len) = short(records, 2).filter(|len| *len > 0) {
            let Some((record, more)) = records.split_at_checked(len) else {
                break;
            };
            records = more;
            match record[0] {
                PLACE | OLD_PLACE => from = spot(record, handles),
                NEW_PLACE => to = spot(record, handles),
                _ => {}
            }
        }
        let is_other = mask & (CREATE | DELETE | MOVED_FROM | MOVED_TO | RENAME) != 0;
        match (from, to) {
            (Some(from), Some(to)) => notes.push(Note::Renamed { from, to }),
            (Some(spot), None) | (None, Some(spot)) => notes.push(Note::Touched { spot, is_other }),
            (None, None) => {}
        }
    }
    is_whole
}

#[cfg(unix)]
pub use system::{Ear, Watch};

#[cfg(unix)]
mod system {
    use super::*;
    use crate::linux::files::{identity, open, text};
    use crate::server::{Hear, Sound};
    use std::io;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStringExt;
    use std::time::Duration;

    /// `FAN_MODIFY` was left out: with it, every write by any program on the computer takes twice as long. Without it, the size of a file someone keeps open, such as a log, is only corrected when it is closed, and it is like that on Windows too.
    const ALWAYS: u64 = libc::FAN_ATTRIB
        | libc::FAN_CLOSE_WRITE
        | libc::FAN_CREATE
        | libc::FAN_DELETE
        | libc::FAN_ONDIR;
    /// About five hundred notifications fit at a time.
    const BUFFER: usize = 64 << 10;

    /// Rest between one notification and the next. The first one is passed on at once, and in the middle of many this gathers them instead of waking up for each one.
    const BREATH: Duration = Duration::from_millis(20);
    /// How long to wait before looking at whether there is still someone to warn.
    const PATIENCE: i32 = 1000;

    /// Waits for the queue to have something, and leaves it there. Whoever reads it is the one who applies it to the catalog, because the notifications come only once.
    pub struct Ear {
        queue: OwnedFd,
        has_just_heard: bool,
    }

    impl Ear {
        pub fn new(queue: OwnedFd) -> Self {
            Self {
                queue,
                has_just_heard: false,
            }
        }
    }

    impl Hear for Ear {
        fn hear(&mut self) -> io::Result<Sound> {
            if self.has_just_heard {
                std::thread::sleep(BREATH);
            }
            let mut wait = libc::pollfd {
                fd: self.queue.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            // SAFETY: there is only one structure, and the queue is open.
            let count = match check(unsafe { libc::poll(&mut wait, 1, PATIENCE) }) {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => 0,
                other => other?,
            };
            self.has_just_heard = count > 0;
            match wait.revents {
                0 => Ok(Sound::Silence),
                what if what & libc::POLLIN != 0 => Ok(Sound::Stir),
                _ => Err(io::ErrorKind::BrokenPipe.into()),
            }
        }
    }

    pub struct Watch {
        queue: OwnedFd,
        /// Since 5.17 a rename is a single notification, with both sides. Before that it was two, with nothing to tie them together.
        has_renames: bool,
        /// Where each disk is mounted.
        disks: HashMap<DiskId, Vec<u8>>,
        /// The ones that had to be opened to find the folders in the notifications.
        open: HashMap<DiskId, OwnedFd>,
        buffer: Vec<u64>,
    }

    fn check(result: i32) -> io::Result<i32> {
        if result < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(result)
        }
    }

    impl Watch {
        /// Only the administrator can, and the system has to be at least 5.9.
        pub fn new() -> io::Result<Self> {
            let flags = libc::FAN_CLASS_NOTIF
                | libc::FAN_CLOEXEC
                | libc::FAN_NONBLOCK
                | libc::FAN_UNLIMITED_QUEUE
                | libc::FAN_UNLIMITED_MARKS
                | libc::FAN_REPORT_DFID_NAME;
            // SAFETY: the call takes no pointers. If it worked, the number has just been created and is ours alone.
            let queue = unsafe {
                let fd = libc::fanotify_init(flags, libc::O_RDONLY as u32);
                OwnedFd::from_raw_fd(check(fd)?)
            };
            Ok(Self {
                queue,
                has_renames: true,
                disks: HashMap::new(),
                open: HashMap::new(),
                buffer: vec![0; BUFFER / 8],
            })
        }

        pub fn ear(&self) -> io::Result<Ear> {
            Ok(Ear::new(self.queue.try_clone()?))
        }

        fn mark(&self, folder: &OwnedFd, action: u32) -> io::Result<()> {
            let names = if self.has_renames {
                libc::FAN_RENAME
            } else {
                libc::FAN_MOVED_FROM | libc::FAN_MOVED_TO
            };
            let flags = action | libc::FAN_MARK_FILESYSTEM;
            let (queue, folder) = (self.queue.as_raw_fd(), folder.as_raw_fd());
            // SAFETY: both numbers belong to open files, and without a path the mark goes to the folder's disk.
            let ok = unsafe {
                libc::fanotify_mark(queue, flags, ALWAYS | names, folder, std::ptr::null())
            };
            check(ok).map(drop)
        }

        /// Asks for the notifications of the disk mounted on this folder. Some filesystems do not provide them.
        pub fn add(&mut self, point: &[u8]) -> io::Result<()> {
            let folder = open(point, libc::O_RDONLY | libc::O_DIRECTORY)?;
            // SAFETY: zero is valid for every field, and the system only fills in the structure. The disk's number is eight bytes, which the library does not let us read by name.
            let disk = unsafe {
                let mut about: libc::statfs = std::mem::zeroed();
                check(libc::fstatfs(folder.as_raw_fd(), &mut about))?;
                std::mem::transmute::<libc::fsid_t, DiskId>(about.f_fsid)
            };
            let mut result = self.mark(&folder, libc::FAN_MARK_ADD);
            if self.has_renames
                && let Err(e) = &result
                && e.raw_os_error() == Some(libc::EINVAL)
            {
                self.has_renames = false;
                result = self.mark(&folder, libc::FAN_MARK_ADD);
            }
            result?;
            // A disk mounted in two places keeps the first one, which is the one that goes into the search.
            self.disks.entry(disk).or_insert_with(|| point.to_vec());
            Ok(())
        }

        /// Stops asking for the notifications of the disk mounted on this folder. One that was never asked for gives an error, and it makes no difference.
        pub fn leave(&mut self, point: &[u8]) -> io::Result<()> {
            let folder = open(point, libc::O_RDONLY | libc::O_DIRECTORY)?;
            self.mark(&folder, libc::FAN_MARK_REMOVE)
        }

        /// Forgets where the disks are. The marks stay, and the mark of a disk that left disappears with it.
        pub fn forget_places(&mut self) {
            self.disks.clear();
            self.open.clear();
        }

        /// Closes the disks that [`Watch::path`] opened. Until then no one can eject a USB stick.
        pub fn close(&mut self) {
            self.open.clear();
        }

        /// Reads part of the notifications waiting in the queue. The first number is how many bytes came, and zero means there is nothing left. The second is whether they came whole.
        pub fn read(
            &mut self,
            handles: &mut Handles,
            notes: &mut Vec<Note>,
        ) -> io::Result<(usize, bool)> {
            let (to, size) = (self.buffer.as_mut_ptr(), self.buffer.len() * 8);
            // SAFETY: the system writes at most the size of the buffer.
            let len = unsafe { libc::read(self.queue.as_raw_fd(), to.cast(), size) };
            if len < 0 {
                let error = io::Error::last_os_error();
                let is_empty = error.kind() == io::ErrorKind::WouldBlock;
                return if is_empty { Ok((0, true)) } else { Err(error) };
            }
            let len = len as usize;
            // SAFETY: these bytes have just been written, and any value is valid for a byte.
            let raw = unsafe { std::slice::from_raw_parts(to.cast::<u8>(), len) };
            Ok((len, read(raw, handles, notes)))
        }

        /// Where the folder of a notification is now. `None` if it no longer exists.
        pub fn path(&mut self, handle: &Handle) -> Option<Vec<u8>> {
            if !self.open.contains_key(&handle.disk) {
                let point = self.disks.get(&handle.disk)?;
                let folder = open(point, libc::O_RDONLY | libc::O_DIRECTORY).ok()?;
                self.open.insert(handle.disk, folder);
            }
            let disk = self.open[&handle.disk].as_raw_fd();
            // The system reads four-byte numbers from here.
            let mut raw = vec![0u32; handle.raw.len().div_ceil(4)];
            let bytes = handle.raw.chunks(4).zip(&mut raw);
            for (bytes, word) in bytes {
                let mut four = [0; 4];
                four[..bytes.len()].copy_from_slice(bytes);
                *word = u32::from_ne_bytes(four);
            }
            let flags = libc::O_PATH | libc::O_CLOEXEC;
            // SAFETY: the structure starts with the size of the number, which is what came in the notification, and the buffer holds all of it. If it worked, the file is ours alone.
            let folder = unsafe {
                let fd = libc::open_by_handle_at(disk, raw.as_mut_ptr().cast(), flags);
                OwnedFd::from_raw_fd(check(fd).ok()?)
            };
            let link = format!("/proc/self/fd/{}", folder.as_raw_fd());
            let path = std::fs::read_link(link).ok()?.into_os_string().into_vec();
            // A deleted folder that someone is still using comes with this at the end of the path. But it may also be its name.
            if path.ends_with(b" (deleted)") {
                let there = open(&path, libc::O_PATH).ok()?;
                let is_it = identity(&there).ok()? == identity(&folder).ok()?;
                return is_it.then_some(path);
            }
            text(&path).is_ok().then_some(path)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(kind: u8, folder: u8, name: &str) -> Vec<u8> {
        let mut out = vec![kind, 0, 0, 0];
        out.extend([7; 8]);
        out.extend(5u32.to_ne_bytes());
        out.extend(1u32.to_ne_bytes());
        out.extend([folder; 5]);
        out.extend(name.as_bytes());
        out.push(0);
        out.resize(out.len().next_multiple_of(4), 0);
        let len = out.len() as u16;
        out[2..4].copy_from_slice(&len.to_ne_bytes());
        out
    }

    fn event(mask: u64, places: &[Vec<u8>]) -> Vec<u8> {
        let places = places.concat();
        let mut out = (24 + places.len() as u32).to_ne_bytes().to_vec();
        out.extend([3, 0]);
        out.extend(24u16.to_ne_bytes());
        out.extend(mask.to_ne_bytes());
        out.extend((-1i32).to_ne_bytes());
        out.extend(99i32.to_ne_bytes());
        out.extend(places);
        out
    }

    fn at(folder: Key, name: &str) -> Spot {
        let name = name.as_bytes().to_vec();
        Spot { folder, name }
    }

    #[test]
    fn notifications_become_places_to_look_at() {
        let raw = [
            event(CREATE | 0x8, &[place(PLACE, 1, "novo.txt")]),
            event(0x8, &[place(PLACE, 2, "carta longa.txt")]),
            event(
                RENAME,
                &[place(OLD_PLACE, 1, "a"), place(NEW_PLACE, 2, "b")],
            ),
            event(0x4000_0004, &[place(PLACE, 1, ".")]),
            event(MOVED_TO, &[place(PLACE, 3, "é")]),
            // A kind of record that does not exist yet does not get in the way of what comes after.
            event(DELETE, &[place(77, 9, "?"), place(PLACE, 1, "x")]),
        ]
        .concat();
        let (mut handles, mut notes) = (Handles::default(), Vec::new());
        assert!(read(&raw, &mut handles, &mut notes));
        let touched = |spot, is_other| Note::Touched { spot, is_other };
        assert_eq!(
            notes,
            [
                touched(at(0, "novo.txt"), true),
                touched(at(1, "carta longa.txt"), false),
                Note::Renamed {
                    from: at(0, "a"),
                    to: at(1, "b"),
                },
                touched(at(0, "."), false),
                touched(at(2, "é"), true),
                touched(at(0, "x"), true),
            ]
        );
        let handle = handles.get(1).unwrap();
        assert_eq!(handle.disk, [7; 8]);
        assert_eq!(handle.raw.len(), 13);
        assert_eq!(&handle.raw[8..], [2; 5]);
        assert!(handles.get(3).is_none());
    }

    #[test]
    fn overflowed_queue_and_truncated_queue() {
        let (mut handles, mut notes) = (Handles::default(), Vec::new());
        assert!(read(&[], &mut handles, &mut notes));
        assert!(!read(&event(OVERFLOW, &[]), &mut handles, &mut notes));
        assert!(notes.is_empty());
        let whole = event(CREATE, &[place(PLACE, 1, "novo.txt")]);
        for end in 0..whole.len() {
            read(&whole[..end], &mut handles, &mut notes);
            assert!(notes.is_empty(), "read half a notice");
        }
        read(&[0; 64], &mut handles, &mut notes);
        assert!(notes.is_empty());
    }

    /// Any file that can be waited on plays the part of the queue, which only the administrator can have.
    #[cfg(unix)]
    #[test]
    fn ear_warns_without_taking_the_notice() {
        use crate::server::{Hear, Sound};
        use std::io::{Read, Write};
        let (mut queue, mut disk) = std::os::unix::net::UnixStream::pair().unwrap();
        let mut ear = Ear::new(queue.try_clone().unwrap().into());
        assert!(matches!(ear.hear(), Ok(Sound::Silence)));
        disk.write_all(b"um").unwrap();
        for _ in 0..2 {
            assert!(matches!(ear.hear(), Ok(Sound::Stir)));
        }
        let mut read = [0; 2];
        queue.read_exact(&mut read).unwrap();
        assert_eq!(&read, b"um");
        assert!(matches!(ear.hear(), Ok(Sound::Silence)));
    }
}
