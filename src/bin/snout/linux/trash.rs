//! The Trash that Linux programs share: a folder with the files and another with a ticket for each one, saying where it came from and when. What Snout puts in it, the file manager shows and gives back. The rules are those of the [freedesktop specification](https://specifications.freedesktop.org/trash-spec/latest/).

use super::actions::path_of;
use super::screen::{News, Post, escaped};
use super::work;
use snout::linux::mounts::Mounts;
use snout::protocol::Row;
use std::ffi::{CString, OsStr};
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

const MOUNTS: &str = "/proc/self/mountinfo";
/// The longest name that Linux disks keep.
pub const LONGEST: usize = 255;
const TICKET: &str = ".trashinfo";
/// The bit that only lets each one touch what is theirs.
const STICKY: u32 = 0o1000;

/// Why an item stayed where it was.
#[derive(Clone, Debug, PartialEq)]
pub enum Fault {
    /// Its disk doesn't have a Trash that this user can use.
    NoTrash,
    /// It is already in the Trash.
    InTrash,
    /// There is a disk inside it, and what is there would go along.
    HasDisk,
    /// The number the system gives the reason.
    Other(i32),
}

pub fn number(error: &io::Error) -> i32 {
    error.raw_os_error().unwrap_or(match error.kind() {
        ErrorKind::AlreadyExists => libc::EEXIST,
        ErrorKind::InvalidInput => libc::EINVAL,
        _ => libc::EIO,
    })
}

impl From<io::Error> for Fault {
    fn from(error: io::Error) -> Self {
        Self::Other(number(&error))
    }
}

/// How it ended: how many went and the ones that stayed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    pub is_forever: bool,
    pub done: usize,
    pub left: Vec<(Row, Fault)>,
}

/// Moves without overwriting anything. A disk that can't do that in one step gets asked first.
pub fn shift(from: &Path, to: &Path) -> io::Result<()> {
    let text = |path: &Path| CString::new(path.as_os_str().as_bytes());
    let (old, new) = (text(from)?, text(to)?);
    // SAFETY: both strings end in zero and live during the call.
    let done = unsafe {
        let (old, new) = (old.as_ptr(), new.as_ptr());
        libc::renameat2(
            libc::AT_FDCWD,
            old,
            libc::AT_FDCWD,
            new,
            libc::RENAME_NOREPLACE,
        )
    };
    if done == 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    if !matches!(error.raw_os_error(), Some(libc::EINVAL | libc::ENOSYS)) {
        return Err(error);
    }
    match fs::symlink_metadata(to) {
        Ok(_) => Err(ErrorKind::AlreadyExists.into()),
        Err(_) => fs::rename(from, to),
    }
}

/// A Trash, and the folder the path in the ticket is counted from. In the one in the user's home it goes in full.
#[derive(Debug, PartialEq)]
struct Bin {
    folder: PathBuf,
    top: Option<PathBuf>,
}

/// Where the user keeps what is theirs alone, and their account number.
struct Owner {
    data: PathBuf,
    id: u32,
}

impl Owner {
    fn current() -> Option<Self> {
        let folder = |name| std::env::var_os(name).map(PathBuf::from);
        let data = folder("XDG_DATA_HOME").filter(|path| path.is_absolute());
        let data = data.or_else(|| Some(folder("HOME")?.join(".local/share")))?;
        // SAFETY: the call takes nothing and never fails.
        let id = unsafe { libc::geteuid() };
        Some(Self { data, id })
    }

    fn home(&self) -> Bin {
        Bin {
            folder: self.data.join("Trash"),
            top: None,
        }
    }

    /// Creates the folder, if it doesn't exist yet, and checks that it really is a folder and belongs to this user. On a USB stick anyone could have left a symbolic link to somewhere else there.
    fn own(&self, folder: &Path) -> bool {
        _ = DirBuilder::new().mode(0o700).create(folder);
        fs::symlink_metadata(folder).is_ok_and(|now| now.is_dir() && now.uid() == self.id)
    }

    /// The Trash that lives on the disk itself, in its topmost folder.
    fn on_disk(&self, top: PathBuf) -> Option<Bin> {
        let shared = top.join(".Trash");
        let is_safe = |now: fs::Metadata| now.is_dir() && now.mode() & STICKY != 0;
        let mine = shared.join(self.id.to_string());
        let folder = if fs::symlink_metadata(&shared).is_ok_and(is_safe) && self.own(&mine) {
            mine
        } else {
            let alone = top.join(format!(".Trash-{}", self.id));
            self.own(&alone).then_some(alone)?
        };
        Some(Bin {
            folder,
            top: Some(top),
        })
    }

    /// Where this item fits without being copied. Changing disks would take the time of a whole copy.
    fn bin_for(&self, path: &Path) -> Result<Bin, Fault> {
        let disk = fs::symlink_metadata(path)?.dev();
        let of = |folder: &Path| fs::metadata(folder).ok().map(|now| now.dev());
        // Someone who never deleted anything doesn't have the folder yet, and the disk of the one that would contain it counts.
        if self.data.ancestors().find_map(of) == Some(disk) {
            return Ok(self.home());
        }
        let above = path.ancestors().skip(1);
        let top = above.take_while(|folder| of(folder) == Some(disk)).last();
        let top = top.ok_or(Fault::NoTrash)?;
        self.on_disk(top.to_owned()).ok_or(Fault::NoTrash)
    }

    fn put(&self, path: &Path, now: &str) -> Result<(), Fault> {
        let bin = self.bin_for(path)?;
        if path.starts_with(&bin.folder) {
            return Err(Fault::InTrash);
        }
        match bin.take(path, now) {
            // The same disk may be mounted in two places, and you can't move from one to the other either.
            Err(error) if error.kind() == ErrorKind::CrossesDevices => Err(Fault::NoTrash),
            other => Ok(other?),
        }
    }
}

impl Bin {
    fn take(&self, path: &Path, now: &str) -> io::Result<()> {
        let (files, tickets) = (self.folder.join("files"), self.folder.join("info"));
        for folder in [&files, &tickets] {
            DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(folder)?;
        }
        let from = match &self.top {
            Some(top) => path.strip_prefix(top).unwrap_or(path),
            None => path,
        };
        let from = escaped(from.as_os_str().as_bytes());
        let ticket = format!("[Trash Info]\nPath={from}\nDeletionDate={now}\n");
        let name = path.file_name().ok_or(ErrorKind::InvalidInput)?;
        for count in 1.. {
            let name = numbered(name.as_bytes(), count);
            let place = tickets.join(OsStr::from_bytes(&[&name, TICKET.as_bytes()].concat()));
            // The ticket is what guarantees that two programs don't use the same name at the same time.
            let made = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&place);
            let mut file = match made {
                Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
                other => other?,
            };
            let moved = file
                .write_all(ticket.as_bytes())
                .and_then(|()| shift(path, &files.join(OsStr::from_bytes(&name))));
            match moved {
                Ok(()) => return Ok(()),
                Err(error) => {
                    _ = fs::remove_file(&place);
                    // Someone left a file there without a ticket.
                    if error.kind() != ErrorKind::AlreadyExists {
                        return Err(error);
                    }
                }
            }
        }
        Err(ErrorKind::AlreadyExists.into())
    }
}

/// `foto.jpg`, `foto.2.jpg`, `foto.3.jpg`. It is only the name inside the Trash: the real one is in the ticket.
fn numbered(name: &[u8], count: u32) -> Vec<u8> {
    let number = if count > 1 {
        format!(".{count}")
    } else {
        String::new()
    };
    let dot = name.iter().rposition(|b| *b == b'.').filter(|at| *at > 0);
    let (stem, end) = name.split_at(dot.unwrap_or(name.len()));
    // The ticket has the file's name plus its own ending, and together they may not fit.
    fitted(stem, &number, end, LONGEST - TICKET.len())
}

/// A name with a number in the middle, cut to fit in `longest` bytes without splitting any letter.
pub fn fitted(stem: &[u8], number: &str, end: &[u8], longest: usize) -> Vec<u8> {
    let room = longest - number.len();
    let end = if end.len() < room { end } else { &[] };
    let mut stem = &stem[..stem.len().min(room - end.len())];
    if let Err(error) = std::str::from_utf8(stem)
        && error.error_len().is_none()
    {
        stem = &stem[..error.valid_up_to()];
    }
    [stem, number.as_bytes(), end].concat()
}

/// The local time, as the ticket keeps it.
fn now() -> String {
    // SAFETY: the functions fill a struct of ours, which lives during the calls.
    let now = unsafe {
        let mut now: libc::tm = std::mem::zeroed();
        libc::localtime_r(&libc::time(std::ptr::null_mut()), &mut now);
        now
    };
    let (year, month) = (now.tm_year + 1900, now.tm_mon + 1);
    let (day, hour, minute, second) = (now.tm_mday, now.tm_hour, now.tm_min, now.tm_sec);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}")
}

pub fn erase(path: &Path) -> io::Result<()> {
    // A symbolic link to a folder is only the link, and what is on the other side stays.
    if fs::symlink_metadata(path)?.is_dir() {
        fs::remove_dir_all(path)?;
    } else {
        fs::remove_file(path)?;
    }
    if let Some(ticket) = ticket_of(path) {
        _ = fs::remove_file(ticket);
    }
    Ok(())
}

/// The ticket of an item that is in a Trash. Without the item it is useless, and the Trash would show something that no longer exists.
fn ticket_of(path: &Path) -> Option<PathBuf> {
    let files = path.parent().filter(|folder| folder.ends_with("files"))?;
    let bin = files.parent()?;
    let is_bin = |folder: &Path| {
        let name = folder.file_name().unwrap_or_default().as_bytes();
        name == b"Trash" || name.starts_with(b".Trash")
    };
    if !is_bin(bin) && !bin.parent().is_some_and(is_bin) {
        return None;
    }
    let name = [path.file_name()?.as_bytes(), TICKET.as_bytes()].concat();
    Some(bin.join("info").join(OsStr::from_bytes(&name)))
}

/// Takes each one out of its place, and goes on with the others when one won't go.
fn away_from(owner: Option<&Owner>, rows: Vec<Row>, is_forever: bool, mounts: &Mounts) -> Outcome {
    let now = now();
    let mut out = Outcome {
        is_forever,
        ..Outcome::default()
    };
    for row in rows {
        let path = path_of(&row);
        let gone = if mounts.is_holding(path.as_os_str().as_bytes()) {
            Err(Fault::HasDisk)
        } else if is_forever {
            erase(&path).map_err(Fault::from)
        } else {
            owner.map_or(Err(Fault::NoTrash), |owner| owner.put(&path, &now))
        };
        match gone {
            Ok(()) => out.done += 1,
            Err(fault) => out.left.push((row, fault)),
        }
    }
    out
}

/// The disks mounted now.
pub fn mounts() -> Mounts {
    Mounts::read(&fs::read(MOUNTS).unwrap_or_default())
}

/// Sends a single one to the Trash.
pub fn toss(path: &Path, mounts: &Mounts) -> Result<(), Fault> {
    if mounts.is_holding(path.as_os_str().as_bytes()) {
        return Err(Fault::HasDisk);
    }
    let owner = Owner::current().ok_or(Fault::NoTrash)?;
    owner.put(path, &now())
}

/// Does it on a separate thread, because deleting a full folder for good takes a while, and tells through `post` how it went.
pub fn away(rows: Vec<Row>, is_forever: bool, post: &Post) {
    let post = post.clone();
    work::begin(move || {
        let done = away_from(Owner::current().as_ref(), rows, is_forever, &mounts());
        post.send(News::Away(done));
    });
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    /// A folder that disappears at the end of the test.
    pub struct Room(pub PathBuf);

    impl Room {
        pub fn new(name: &str) -> Self {
            Self::on(std::env::temp_dir(), name)
        }

        /// The same one, somewhere else.
        pub fn on(place: impl Into<PathBuf>, name: &str) -> Self {
            let place = place
                .into()
                .join(format!("snout-{name}-{}", std::process::id()));
            _ = fs::remove_dir_all(&place);
            fs::create_dir_all(place.join("casa")).unwrap();
            Self(place)
        }

        fn owner(&self) -> Owner {
            Owner {
                data: self.0.join("casa/.local/share"),
                // SAFETY: the call takes nothing and never fails.
                id: unsafe { libc::geteuid() },
            }
        }

        pub fn put(&self, name: &str, text: &str) -> PathBuf {
            let path = self.0.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, text).unwrap();
            path
        }

        fn trash(&self, name: &str) -> String {
            let place = self.0.join("casa/.local/share/Trash").join(name);
            fs::read_to_string(&place).unwrap_or_else(|error| panic!("{place:?}: {error}"))
        }
    }

    impl Drop for Room {
        fn drop(&mut self) {
            _ = fs::remove_dir_all(&self.0);
        }
    }

    pub fn row(path: &Path) -> Row {
        Row {
            folder: path.parent().unwrap().as_os_str().as_bytes().to_vec(),
            name: path.file_name().unwrap().as_bytes().to_vec(),
            is_dir: fs::symlink_metadata(path).is_ok_and(|now| now.is_dir()),
            ..Row::default()
        }
    }

    #[test]
    fn goes_to_the_trash_with_a_ticket_of_where_it_was() {
        let room = Room::new("lixeira");
        let (owner, when) = (room.owner(), "2026-12-30T06:40:00");
        let first = room.put("a/relatório 100%.txt", "um");
        owner.put(&first, when).unwrap();
        assert!(!first.exists());
        assert_eq!(room.trash("files/relatório 100%.txt"), "um");
        let from = escaped(first.as_os_str().as_bytes());
        assert!(from.ends_with("/a/relat%C3%B3rio%20100%25.txt"), "{from}");
        let ticket = format!("[Trash Info]\nPath={from}\nDeletionDate={when}\n");
        assert_eq!(room.trash("info/relatório 100%.txt.trashinfo"), ticket);
        // Another with the same name doesn't erase what was already there.
        let second = room.put("b/relatório 100%.txt", "dois");
        owner.put(&second, when).unwrap();
        assert_eq!(room.trash("files/relatório 100%.txt"), "um");
        assert_eq!(room.trash("files/relatório 100%.2.txt"), "dois");
        // Nor one that someone left there without a ticket.
        room.put("casa/.local/share/Trash/files/solto", "antigo");
        owner.put(&room.put("solto", "novo"), when).unwrap();
        assert_eq!(room.trash("files/solto"), "antigo");
        assert_eq!(room.trash("files/solto.2"), "novo");
        // A folder goes whole.
        room.put("cheia/dentro/x.txt", "x");
        owner.put(&room.0.join("cheia"), when).unwrap();
        assert_eq!(room.trash("files/cheia/dentro/x.txt"), "x");
    }

    #[test]
    fn long_name_fits_with_the_ticket_ending() {
        let long = "ç".repeat(127);
        for name in [
            long.clone(),
            format!("{}.txt", &long[..250]),
            "x".repeat(255),
        ] {
            for count in [1, 12] {
                let new = numbered(name.as_bytes(), count);
                assert!(new.len() + TICKET.len() <= LONGEST, "{}", new.len());
                assert!(std::str::from_utf8(&new).is_ok());
            }
        }
        assert_eq!(numbered(b".bashrc", 2), b".bashrc.2");
        assert_eq!(numbered(b"a.tar.gz", 3), b"a.tar.3.gz");
        let room = Room::new("comprido");
        let path = room.put(&long, "x");
        room.owner().put(&path, "agora").unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn failure_leaves_no_stray_ticket() {
        let room = Room::new("bilhete");
        let owner = room.owner();
        let missing = room.0.join("nada");
        assert!(matches!(owner.put(&missing, "x"), Err(Fault::Other(_))));
        // The folder that the Trash itself is in doesn't fit inside it.
        let home = room.0.join("casa");
        assert!(matches!(owner.put(&home, "x"), Err(Fault::Other(_))));
        assert!(home.exists());
        let tickets = fs::read_dir(home.join(".local/share/Trash/info")).unwrap();
        assert_eq!(tickets.count(), 0);
    }

    #[test]
    fn trash_on_another_disk_must_belong_to_the_user() {
        let room = Room::new("disco");
        let owner = room.owner();
        let mine = format!(".Trash-{}", owner.id);
        let bin = owner.on_disk(room.0.clone()).unwrap();
        assert_eq!(bin.folder, room.0.join(&mine));
        let mode = fs::metadata(&bin.folder).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
        // There the path in the ticket counts from the root of the disk, which may be mounted somewhere else later.
        bin.take(&room.put("a/b.txt", "b"), "x").unwrap();
        let ticket = bin.folder.join("info/b.txt.trashinfo");
        assert!(
            fs::read_to_string(ticket)
                .unwrap()
                .contains("\nPath=a/b.txt\n")
        );
        // A symbolic link in place of the folder would take the files wherever someone else wanted.
        fs::remove_dir_all(room.0.join(&mine)).unwrap();
        symlink(room.0.join("casa"), room.0.join(&mine)).unwrap();
        assert_eq!(owner.on_disk(room.0.clone()), None);
        // The one the administrator made for everyone takes precedence, if nobody can touch what belongs to others.
        let shared = room.0.join(".Trash");
        fs::create_dir(&shared).unwrap();
        fs::set_permissions(&shared, fs::Permissions::from_mode(0o777)).unwrap();
        assert_eq!(owner.on_disk(room.0.clone()), None);
        fs::set_permissions(&shared, fs::Permissions::from_mode(0o1777)).unwrap();
        let bin = owner.on_disk(room.0.clone()).unwrap();
        assert_eq!(bin.folder, shared.join(owner.id.to_string()));
    }

    #[test]
    fn moving_never_overwrites() {
        let room = Room::new("mover");
        let (a, b) = (room.put("a", "a"), room.put("b", "b"));
        let error = shift(&a, &b).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(&b).unwrap(), "b");
        shift(&a, &room.0.join("c")).unwrap();
        assert!(!a.exists());
    }

    #[test]
    fn deleting_for_good_removes_the_link_and_not_its_target() {
        let room = Room::new("de-vez");
        let owner = room.owner();
        let kept = room.put("fica/x.txt", "x");
        room.put("sai/y/z.txt", "z");
        symlink(room.0.join("fica"), room.0.join("sai/atalho")).unwrap();
        symlink(room.0.join("fica"), room.0.join("atalho")).unwrap();
        let rows = ["sai", "atalho", "nada"].map(|name| row(&room.0.join(name)));
        let out = away_from(Some(&owner), rows.into(), true, &Mounts::read(b""));
        assert_eq!((out.done, out.left.len()), (2, 1));
        assert_eq!(out.left[0].0.name, b"nada");
        assert!(kept.exists() && !room.0.join("sai").exists());
        assert!(!room.0.join("casa/.local").exists());
    }

    #[test]
    fn what_is_in_the_trash_goes_for_good_with_its_ticket() {
        let room = Room::new("dentro");
        let owner = room.owner();
        for name in ["a", "b"] {
            owner.put(&room.put(name, name), "x").unwrap();
        }
        let files = room.0.join("casa/.local/share/Trash/files");
        assert_eq!(owner.put(&files.join("a"), "x"), Err(Fault::InTrash));
        let out = away_from(None, vec![row(&files.join("a"))], true, &Mounts::read(b""));
        assert_eq!(out.done, 1);
        let left = fs::read_dir(files.with_file_name("info")).unwrap();
        let left: Vec<_> = left.map(|entry| entry.unwrap().file_name()).collect();
        assert_eq!(left, ["b.trashinfo"]);
        // Outside a Trash, two similar names don't mean anything.
        let other = room.put("info/c.trashinfo", "c");
        room.put("files/c", "c");
        let rows = vec![row(&room.0.join("files/c"))];
        assert_eq!(away_from(None, rows, true, &Mounts::read(b"")).done, 1);
        assert!(other.exists());
    }

    /// Deleting the folder a USB stick is mounted on would take everything on it.
    #[test]
    fn folder_with_a_disk_inside_stays() {
        let room = Room::new("montado");
        let owner = room.owner();
        let inside = room.put("m/pen drive/x.txt", "x");
        let line = format!(
            "1 0 8:1 / / rw - ext4 /dev/r rw\n36 1 98:0 / {}/m/pen\\040drive rw - ext4 /dev/x rw\n",
            room.0.display()
        );
        let mounts = Mounts::read(line.as_bytes());
        for is_forever in [true, false] {
            let rows = ["m", "m/pen drive"].map(|name| row(&room.0.join(name)));
            let out = away_from(Some(&owner), rows.into(), is_forever, &mounts);
            assert!(
                out.left
                    .iter()
                    .all(|(_, why)| matches!(why, Fault::HasDisk))
            );
            assert_eq!((out.done, out.left.len()), (0, 2));
        }
        // What is on the disk and doesn't contain it can go.
        let out = away_from(Some(&owner), vec![row(&inside)], true, &mounts);
        assert_eq!(out.done, 1);
    }
}
