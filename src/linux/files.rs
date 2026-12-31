//! The files as the disk shows them. No path goes through a symbolic link: in place of a folder, a link would take the read to another corner of the computer.

use super::mounts::Mounts;
use crate::attributes::{KEPT, SHUT};
use crate::build::Data;
use crate::catalog::Fact;
use crate::listing::{Item, Listing};
use crate::slash::BYTE;
use std::collections::HashSet;
use std::ffi::{CStr, CString};
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::Arc;

const READ_ONLY: u32 = 0x1;
const HIDDEN: u32 = 0x2;
const LINK: u32 = 0x400;
const _: () = assert!((READ_ONLY | HIDDEN | LINK) & !KEPT == 0);

/// About a thousand names fit at a time.
const BUFFER: usize = 32 << 10;

fn check(result: i64) -> io::Result<i64> {
    if result < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(result)
    }
}

pub fn text(raw: &[u8]) -> io::Result<CString> {
    CString::new(raw).map_err(|_| io::ErrorKind::InvalidInput.into())
}

/// Opens a path without following any symbolic link, not even at its end.
pub fn open(path: &[u8], flags: i32) -> io::Result<OwnedFd> {
    let path = text(path)?;
    // SAFETY: zero is valid for every field of the structure.
    let mut how: libc::open_how = unsafe { std::mem::zeroed() };
    how.flags = (flags | libc::O_CLOEXEC | libc::O_NOFOLLOW) as u64;
    how.resolve = libc::RESOLVE_NO_SYMLINKS;
    // SAFETY: the path ends in zero, the structure lives through the call and the size is its own. If it worked, the number is that of a file that has just been opened and is ours only.
    unsafe {
        let (how, size) = (&raw const how, size_of::<libc::open_how>());
        let fd = libc::syscall(libc::SYS_openat2, libc::AT_FDCWD, path.as_ptr(), how, size);
        Ok(OwnedFd::from_raw_fd(check(fd)? as i32))
    }
}

/// Asks the system about `name` in an open folder. With the name empty, about the folder itself.
fn ask(folder: &OwnedFd, name: &CStr) -> io::Result<libc::statx> {
    let flags = libc::AT_SYMLINK_NOFOLLOW | libc::AT_NO_AUTOMOUNT | libc::AT_EMPTY_PATH;
    let mask = libc::STATX_BASIC_STATS | libc::STATX_BTIME;
    // SAFETY: zero is valid for every field, the name ends in zero and the system only fills in the structure.
    unsafe {
        let mut out: libc::statx = std::mem::zeroed();
        let ok = libc::statx(folder.as_raw_fd(), name.as_ptr(), flags, mask, &mut out);
        check(ok.into())?;
        Ok(out)
    }
}

/// The number of the disk and that of the file on it, which together belong to a single file.
pub fn identity(file: &OwnedFd) -> io::Result<(u32, u32, u64)> {
    let raw = ask(file, c"")?;
    Ok((raw.stx_dev_major, raw.stx_dev_minor, raw.stx_ino))
}

fn seconds(time: &libc::statx_timestamp) -> u32 {
    time.tv_sec.clamp(0, u32::MAX.into()) as u32
}

/// What the owner, its group and the others need to be allowed for a folder to be open to everyone: read what is in it and go through it.
const OPEN: u32 = 0o555;

/// Whether a folder has permissions given to a single user or group, which can close it to someone even if the rest leaves it open. File systems that can't do that answer no.
fn has_own_rules(folder: &OwnedFd, name: &[u8]) -> bool {
    // There is no way to ask this from a folder opened only for looking, except by this path.
    let name = if name.is_empty() { b"." } else { name };
    let path = [
        format!("/proc/self/fd/{}/", folder.as_raw_fd()).as_bytes(),
        name,
    ]
    .concat();
    let Ok(path) = text(&path) else {
        return true;
    };
    let rules = c"system.posix_acl_access";
    // SAFETY: both texts end in zero, and without room for the answer the system only tells its size.
    let len = unsafe { libc::lgetxattr(path.as_ptr(), rules.as_ptr(), std::ptr::null_mut(), 0) };
    let why = io::Error::last_os_error().raw_os_error();
    len >= 0 || !matches!(why, Some(libc::ENODATA | libc::EOPNOTSUPP))
}

fn is_shut(raw: &libc::statx, folder: &OwnedFd, name: &[u8]) -> bool {
    let mode = u32::from(raw.stx_mode);
    mode & libc::S_IFMT == libc::S_IFDIR && (mode & OPEN != OPEN || has_own_rules(folder, name))
}

fn fact(name: &[u8], raw: &libc::statx, is_shut: bool) -> Fact {
    let mode = u32::from(raw.stx_mode);
    let kind = mode & libc::S_IFMT;
    let mut attributes = 0;
    if name.starts_with(b".") {
        attributes |= HIDDEN;
    }
    if kind == libc::S_IFLNK {
        attributes |= LINK;
    } else if mode & 0o222 == 0 {
        attributes |= READ_ONLY;
    }
    if is_shut {
        attributes |= SHUT;
    }
    // Not every file system knows when a file was created.
    let has_created = raw.stx_mask & libc::STATX_BTIME != 0;
    Fact {
        is_dir: kind == libc::S_IFDIR,
        data: Data {
            size: raw.stx_size,
            modified: seconds(&raw.stx_mtime),
            created: if has_created {
                seconds(&raw.stx_btime)
            } else {
                0
            },
            accessed: seconds(&raw.stx_atime),
            seen: 0,
            attributes,
            guard: 0,
        },
    }
}

fn last(path: &[u8]) -> &[u8] {
    path.rsplit(|b| *b == BYTE).next().unwrap_or_default()
}

/// How a file or an already open folder is. The name is the one it has in the folder above.
fn about(file: &OwnedFd, name: &[u8]) -> io::Result<Fact> {
    let raw = ask(file, c"")?;
    Ok(fact(name, &raw, is_shut(&raw, file, b"")))
}

/// What is at this path. `None` if there is nothing, also when what was a folder in the middle of it turned into something else.
pub fn stat(path: &[u8]) -> io::Result<Option<Fact>> {
    let found = open(path, libc::O_PATH).and_then(|file| about(&file, last(path)));
    match found {
        Ok(fact) => Ok(Some(fact)),
        Err(e) => match e.raw_os_error() {
            Some(libc::ENOENT | libc::ENOTDIR | libc::ELOOP) => Ok(None),
            // A disk that another user mounted just for themselves, which not even the administrator can enter.
            Some(libc::EACCES) => Ok(Some(Fact {
                is_dir: open(path, libc::O_PATH | libc::O_DIRECTORY).is_ok(),
                data: Data::default(),
            })),
            _ => Err(e),
        },
    }
}

/// Opens a folder to read what is in it, and says how it is.
fn folder(path: &[u8]) -> io::Result<(OwnedFd, Fact)> {
    let flags = libc::O_RDONLY | libc::O_DIRECTORY;
    let folder = match open(path, flags | libc::O_NOATIME) {
        // Only the owner and the administrator can read without leaving a trace.
        Err(e) if e.raw_os_error() == Some(libc::EPERM) => open(path, flags)?,
        folder => folder?,
    };
    let own = about(&folder, last(path))?;
    Ok((folder, own))
}

/// Reads folders, one at a time, always in the same memory space.
pub struct Reader {
    mounts: Arc<Mounts>,
    buffer: Vec<u64>,
}

impl Reader {
    pub fn new(mounts: Arc<Mounts>) -> Self {
        Self {
            mounts,
            buffer: vec![0; BUFFER / 8],
        }
    }

    pub fn mounts(&self) -> &Mounts {
        &self.mounts
    }

    /// How a folder is and what is in it. The read does not change the access date.
    pub fn list(&mut self, path: &[u8]) -> io::Result<(Fact, Listing)> {
        let (folder, own) = folder(path)?;
        let mut out = Listing::default();
        if let Some(steps) = self.mounts.steps(path) {
            for name in steps {
                add(&mut out, &folder, &text(name)?, false);
            }
            return Ok((own, out));
        }
        self.each(&folder, |kind, name| {
            add(&mut out, &folder, name, kind == libc::DT_DIR);
        })?;
        Ok((own, out))
    }

    /// Only the names, as they are written on disk.
    pub fn names(&mut self, path: &[u8]) -> io::Result<(Fact, HashSet<Vec<u8>>)> {
        let (folder, own) = folder(path)?;
        let mut out = HashSet::new();
        self.each(&folder, |_, name| _ = out.insert(name.to_bytes().to_vec()))?;
        Ok((own, out))
    }

    fn each(&mut self, folder: &OwnedFd, mut see: impl FnMut(u8, &CStr)) -> io::Result<()> {
        loop {
            let (to, size) = (self.buffer.as_mut_ptr(), self.buffer.len() * 8);
            // SAFETY: the system writes at most the size of the buffer.
            let len = unsafe { libc::syscall(libc::SYS_getdents64, folder.as_raw_fd(), to, size) };
            let len = check(len)? as usize;
            if len == 0 {
                return Ok(());
            }
            // SAFETY: these bytes have just been written, and any value serves for a byte.
            let raw = unsafe { std::slice::from_raw_parts(to.cast::<u8>(), len) };
            entries(raw).for_each(|(kind, name)| see(kind, name));
        }
    }
}

/// The names of a piece of the folder, and what type each one is. Before the name come two eight-byte numbers, the size of the record and the type.
fn entries(raw: &[u8]) -> impl Iterator<Item = (u8, &CStr)> {
    let mut rest = raw;
    let all = std::iter::from_fn(move || {
        let len = u16::from_ne_bytes(rest.get(16..18)?.try_into().ok()?);
        let (entry, more) = rest.split_at_checked(len as usize)?;
        rest = more;
        Some((
            entry[18],
            CStr::from_bytes_until_nul(entry.get(19..)?).ok()?,
        ))
    });
    all.filter(|(_, name)| *name != c"." && *name != c"..")
}

fn add(out: &mut Listing, folder: &OwnedFd, name: &CStr, is_dir: bool) {
    let bytes = name.to_bytes();
    let fact = match ask(folder, name) {
        Ok(raw) => fact(bytes, &raw, is_shut(&raw, folder, bytes)),
        // It is already gone, and the notification of that is on the way.
        Err(e) if e.raw_os_error() == Some(libc::ENOENT) => return,
        // It is there, even if nothing more can be known, like a disk that another user mounted just for themselves.
        Err(_) => Fact {
            is_dir,
            data: Data::default(),
        },
    };
    out.push(Item {
        parent: 0,
        is_dir: fact.is_dir,
        data: fact.data,
        name: bytes,
    });
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::linux::trail::join;
    use std::fs;
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    use std::os::unix::fs::{PermissionsExt, symlink};

    /// A test folder that goes away at the end.
    pub struct Temp(pub Vec<u8>);

    impl Temp {
        pub fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("snout-{name}-{}", std::process::id()));
            _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path.canonicalize().unwrap().into_os_string().into_vec())
        }

        pub fn at(&self, name: &str) -> std::path::PathBuf {
            std::ffi::OsStr::from_bytes(&join(&self.0, name.as_bytes())).into()
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            _ = fs::remove_dir_all(std::ffi::OsStr::from_bytes(&self.0));
        }
    }

    /// A rule that denies everything to account 61002, in the format the system stores it: the version and, for each line, who it is for, what they can do and the number.
    fn deny(folder: &std::path::Path) {
        let mut rules = 2u32.to_le_bytes().to_vec();
        let none = u32::MAX;
        for (who, can, id) in [
            (1u16, 7u16, none),
            (2, 0, 61_002),
            (4, 5, none),
            (16, 5, none),
            (32, 5, none),
        ] {
            rules.extend(who.to_le_bytes());
            rules.extend(can.to_le_bytes());
            rules.extend(id.to_le_bytes());
        }
        let path = text(folder.as_os_str().as_bytes()).unwrap();
        let name = c"system.posix_acl_access".as_ptr();
        // SAFETY: the texts end in zero, and the size given is that of the rules.
        let ok =
            unsafe { libc::setxattr(path.as_ptr(), name, rules.as_ptr().cast(), rules.len(), 0) };
        check(ok.into()).unwrap();
    }

    /// Whoever lists the folder above and whoever asks about it must say the same thing, or the service would think it changed at every comparison.
    #[test]
    fn folder_not_everyone_can_open_is_noted() {
        let temp = Temp::new("fechadas");
        let folders = [
            ("aberta", 0o755, false),
            ("de todos", 0o1777, false),
            ("de um grupo", 0o750, true),
            ("de uma conta", 0o700, true),
            ("negada a uma conta", 0o755, true),
            ("só de passagem", 0o711, true),
        ];
        for (name, mode, _) in folders {
            fs::create_dir(temp.at(name)).unwrap();
            fs::set_permissions(temp.at(name), fs::Permissions::from_mode(mode)).unwrap();
        }
        deny(&temp.at("negada a uma conta"));
        fs::write(temp.at("arquivo"), "").unwrap();
        fs::set_permissions(temp.at("arquivo"), fs::Permissions::from_mode(0o600)).unwrap();
        let mut reader = Reader::new(Arc::default());
        let (_, read) = reader.list(&temp.0).unwrap();
        let shut: HashSet<&[u8]> = read
            .items()
            .filter(|item| item.data.attributes & SHUT != 0)
            .map(|item| item.name)
            .collect();
        assert!(!shut.contains(&b"arquivo"[..]));
        for (name, _, is_shut) in folders {
            let path = join(&temp.0, name.as_bytes());
            let alone = stat(&path).unwrap().unwrap();
            let (own, _) = reader.list(&path).unwrap();
            assert_eq!(shut.contains(name.as_bytes()), is_shut, "{name}");
            for fact in [alone, own] {
                assert_eq!(fact.data.attributes & SHUT != 0, is_shut, "{name}");
            }
        }
    }

    #[test]
    fn folder_is_read_with_what_is_in_it() {
        let temp = Temp::new("lista");
        fs::write(temp.at("carta.txt"), "olá").unwrap();
        fs::write(temp.at(".escondido"), "").unwrap();
        fs::create_dir(temp.at("dentro")).unwrap();
        symlink("dentro", temp.at("atalho")).unwrap();
        let odd = std::ffi::OsStr::from_bytes(b"latin-\xe9");
        fs::write(temp.at("").join(odd), "").unwrap();
        let closed = fs::Permissions::from_mode(0o444);
        fs::set_permissions(temp.at("carta.txt"), closed).unwrap();

        let mut reader = Reader::new(Arc::default());
        let (own, read) = reader.list(&temp.0).unwrap();
        let (_, names) = reader.names(&temp.0).unwrap();
        assert_eq!(names.len(), read.items().count());
        assert!(read.items().all(|item| names.contains(item.name)));
        assert!(own.is_dir);
        let mut all: Vec<_> = read.items().collect();
        all.sort_by_key(|item| item.name);
        let shown: Vec<_> = all
            .iter()
            .map(|i| (i.name, i.is_dir, i.data.attributes))
            .collect();
        assert_eq!(
            shown,
            [
                (&b".escondido"[..], false, HIDDEN),
                (b"atalho", false, LINK),
                (b"carta.txt", false, READ_ONLY),
                (b"dentro", true, 0),
                (b"latin-\xe9", false, 0),
            ]
        );
        assert_eq!(all[2].data.size, 4);
        for item in &all {
            let found = stat(&join(&temp.0, item.name)).unwrap().unwrap();
            assert_eq!(found, Fact::from(*item));
        }
    }

    #[test]
    fn no_path_goes_through_a_symbolic_link() {
        let temp = Temp::new("atalho");
        fs::create_dir(temp.at("pasta")).unwrap();
        fs::write(temp.at("pasta/x"), "").unwrap();
        symlink("pasta", temp.at("atalho")).unwrap();
        let at = |name: &str| join(&temp.0, name.as_bytes());
        assert!(stat(&at("pasta/x")).unwrap().is_some());
        assert_eq!(stat(&at("atalho/x")).unwrap(), None);
        assert_eq!(stat(&at("pasta/x/y")).unwrap(), None);
        assert_eq!(stat(&at("nada")).unwrap(), None);
        assert!(!stat(&at("atalho")).unwrap().unwrap().is_dir);
        assert!(Reader::new(Arc::default()).list(&at("atalho")).is_err());
    }
}
