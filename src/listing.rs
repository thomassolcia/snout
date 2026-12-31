//! What is in a folder and everything under it, read the ordinary way, one folder at a time.
//!
//! It is the route for disks that are not NTFS and for network folders: there is no MFT there to read in one go and no change journal to tell what changed. The list comes out whole on each read, and the one that compares it with the index is [`Catalog::refresh`](crate::catalog::Catalog::refresh).
//!
//! In memory it already has the format it crosses the pipe in, because a network folder's list is read by the window and handed to the service.

use crate::attributes::{KEPT, SHUT};
use crate::build::{Builder, Data, Entry};
use crate::fold::{to_utf16, utf16_into};
use crate::index::VolumeInfo;
use crate::slash::{self, SLASH};
use std::io;
use std::path::Path;

/// Parent, type, size, the three dates, attributes and name length.
const HEAD: usize = 4 + 1 + 8 + 4 * 4 + 2;
/// Where the attributes start in it.
const ATTRIBUTES: usize = 25;
/// Over a million items. Any program can hand a list to the service.
pub const LARGEST: usize = 64 << 20;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Listing {
    raw: Vec<u8>,
    len: u32,
}

/// An item of the list. The first is the root, which is its own folder, and each one comes after the folder it is in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Item<'a> {
    pub parent: u32,
    pub is_dir: bool,
    pub data: Data,
    pub name: &'a [u8],
}

impl Item<'_> {
    /// What counts for the index, where a folder's size is the sum of what is in it.
    pub fn data(&self) -> Data {
        Data {
            size: if self.is_dir { 0 } else { self.data.size },
            ..self.data
        }
    }
}

/// The parts of a path. In a network path the first one is the server, with its two backslashes. A separator at the end leaves a last empty part.
pub fn parts(path: &str) -> impl Iterator<Item = &str> {
    let start = slash::far(path.as_bytes());
    let rest = path[start..].find(SLASH);
    let (first, rest) = path.split_at(rest.map_or(path.len(), |at| start + at));
    std::iter::once(first).chain(rest.split(SLASH).skip(1))
}

fn read_item(raw: &[u8]) -> Option<(Item<'_>, &[u8])> {
    let (head, rest) = raw.split_at_checked(HEAD)?;
    let len = u16::from_le_bytes(head[29..31].try_into().ok()?);
    let word = |at: usize| Some(u32::from_le_bytes(head[at..at + 4].try_into().ok()?));
    let (name, rest) = rest.split_at_checked(len as usize)?;
    let item = Item {
        parent: word(0)?,
        is_dir: head[4] != 0,
        data: Data {
            size: u64::from_le_bytes(head[5..13].try_into().ok()?),
            modified: word(13)?,
            created: word(17)?,
            accessed: word(21)?,
            seen: 0,
            attributes: word(ATTRIBUTES)? & (KEPT | SHUT),
            guard: 0,
        },
        name,
    };
    Some((item, rest))
}

/// Whether the system would accept this name. On Windows, the start of a network path has backslashes, and only it may. On Linux any sequence of bytes will do, and the one without a name is the root.
fn is_name(name: &[u8], is_root: bool) -> bool {
    if slash::IS_UNIX {
        return name.is_empty() == is_root && !name.iter().any(|b| [0, slash::BYTE].contains(b));
    }
    let mut again = Vec::with_capacity(name.len());
    utf16_into(&to_utf16(name), &mut again);
    let is_plain = |b: &u8| *b != 0 && (*b != b'\\' || is_root);
    !name.is_empty() && again == name && name.iter().all(is_plain)
}

impl Listing {
    pub fn len(&self) -> u32 {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn push(&mut self, item: Item) -> u32 {
        self.raw.extend(item.parent.to_le_bytes());
        self.raw.push(item.is_dir as u8);
        self.raw.extend(item.data.size.to_le_bytes());
        let data = &item.data;
        for word in [data.modified, data.created, data.accessed, data.attributes] {
            self.raw.extend(word.to_le_bytes());
        }
        self.raw.extend((item.name.len() as u16).to_le_bytes());
        self.raw.extend(item.name);
        self.len += 1;
        self.len - 1
    }

    pub fn items(&self) -> impl Iterator<Item = Item<'_>> {
        let mut rest = &self.raw[..];
        std::iter::from_fn(move || {
            let (item, more) = read_item(rest)?;
            rest = more;
            Some(item)
        })
    }

    pub fn bytes(&self) -> &[u8] {
        &self.raw
    }

    /// `None` if it is not a whole and consistent list.
    pub fn from_bytes(raw: Vec<u8>) -> Option<Self> {
        let mut is_dir = Vec::new();
        let mut rest = &raw[..];
        while !rest.is_empty() {
            let (item, more) = read_item(rest)?;
            let is_root = is_dir.is_empty();
            let has_place = if is_root {
                item.parent == 0 && item.is_dir
            } else {
                is_dir.get(item.parent as usize) == Some(&true)
            };
            // On Windows this only arrives from whoever reads network folders, and the service would open them to ask who can.
            let is_shut = !slash::IS_UNIX && item.data.attributes & SHUT != 0;
            if !has_place || is_shut || !is_name(item.name, is_root) {
                return None;
            }
            is_dir.push(item.is_dir);
            rest = more;
        }
        let len = u32::try_from(is_dir.len()).ok().filter(|len| *len > 0)?;
        Some(Self { raw, len })
    }

    /// An index with only this list.
    pub fn build(&self, path: &Path, info: VolumeInfo) -> io::Result<()> {
        let mut builder = Builder::default();
        for item in self.items() {
            let entry = Entry {
                parent: item.parent,
                is_dir: item.is_dir,
                data: item.data(),
                volume: 0,
                record: 0,
            };
            builder.push(item.name, entry);
        }
        builder.volume(VolumeInfo { root: 0, ..info });
        builder.finish(path)
    }
}

#[cfg(windows)]
mod walk {
    use super::*;
    use crate::build::short_time;
    use windows_sys::Win32::Foundation::*;
    use windows_sys::Win32::Storage::FileSystem::*;

    /// A folder being read, which Windows hands over one item at a time.
    struct Search {
        handle: HANDLE,
        data: WIN32_FIND_DATAW,
    }

    impl Search {
        fn new(folder: &[u16]) -> io::Result<Self> {
            let mut pattern = folder.to_vec();
            pattern.extend([b'\\' as u16, b'*' as u16, 0]);
            let mut data = WIN32_FIND_DATAW::default();
            // SAFETY: the path ends in zero and the structure is only filled in. Without the short name and with large blocks, the read makes fewer trips, which on the network are what costs.
            let handle = unsafe {
                FindFirstFileExW(
                    pattern.as_ptr(),
                    FindExInfoBasic,
                    (&raw mut data).cast(),
                    FindExSearchNameMatch,
                    std::ptr::null(),
                    FIND_FIRST_EX_LARGE_FETCH,
                )
            };
            if handle == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error());
            }
            Ok(Self { handle, data })
        }

        fn next(&mut self) -> io::Result<bool> {
            // SAFETY: the handle is ours and the structure is only filled in.
            if unsafe { FindNextFileW(self.handle, &mut self.data) } != 0 {
                return Ok(true);
            }
            let error = io::Error::last_os_error();
            match error.raw_os_error().map(|e| e as u32) {
                Some(ERROR_NO_MORE_FILES) => Ok(false),
                _ => Err(error),
            }
        }
    }

    impl Drop for Search {
        fn drop(&mut self) {
            // SAFETY: the handle is ours and is not used after this.
            unsafe { FindClose(self.handle) };
        }
    }

    /// Whether this error only says there is nothing in a disk's root. Every other folder has at least `.` and `..`; the root does not, and Windows answers that it did not find the file.
    pub(super) fn is_bare(error: &io::Error, folder: &[u16]) -> bool {
        let folder = String::from_utf16_lossy(folder);
        error.raw_os_error() == Some(ERROR_FILE_NOT_FOUND as i32)
            && std::fs::metadata(folder + "\\").is_ok_and(|data| data.is_dir())
    }

    /// A problem of that folder alone: it disappeared during the read, is closed to this account or is damaged. The others come from the disk or the network, and a half list would make the rest look deleted.
    fn is_local(error: &io::Error) -> bool {
        const LOCAL: [u32; 9] = [
            ERROR_FILE_NOT_FOUND,
            ERROR_PATH_NOT_FOUND,
            ERROR_ACCESS_DENIED,
            ERROR_SHARING_VIOLATION,
            ERROR_INVALID_NAME,
            ERROR_FILE_CORRUPT,
            ERROR_CANT_ACCESS_FILE,
            ERROR_CANT_RESOLVE_FILENAME,
            ERROR_FILE_NOT_SUPPORTED,
        ];
        let code = error.raw_os_error().map(|e| e as u32);
        code.is_some_and(|code| LOCAL.contains(&code))
    }

    /// With this prefix Windows accepts long paths and names it would not let anyone create itself.
    pub(super) fn literal(path: &str) -> Vec<u16> {
        let full = match path.strip_prefix(r"\\") {
            Some(rest) => format!(r"\\?\UNC\{rest}"),
            None => format!(r"\\?\{path}"),
        };
        full.encode_utf16().collect()
    }

    fn seconds(time: FILETIME) -> u32 {
        short_time(((time.dwHighDateTime as u64) << 32 | time.dwLowDateTime as u64) / 10_000_000)
    }

    impl From<&std::fs::Metadata> for Data {
        fn from(data: &std::fs::Metadata) -> Self {
            use std::os::windows::fs::MetadataExt;
            let time = |time: u64| short_time(time / 10_000_000);
            Self {
                size: if data.is_dir() { 0 } else { data.len() },
                modified: time(data.last_write_time()),
                created: time(data.creation_time()),
                accessed: time(data.last_access_time()),
                seen: 0,
                attributes: data.file_attributes() & KEPT,
                guard: 0,
            }
        }
    }

    fn about(path: &str) -> Data {
        let data = std::fs::metadata(format!("{path}\\"));
        data.as_ref().map_or(Data::default(), Data::from)
    }

    /// Says whether a folder has to be noted as not being open to everyone.
    type IsShut = fn(&[u16]) -> bool;

    impl Listing {
        /// Reads the folder at this full path, such as `E:` or `\\servidor\fotos`. The folders above it go into the list, but not whatever else is in them.
        pub fn read(path: &str) -> io::Result<Self> {
            Self::read_noting(path, |_| false)
        }

        /// The same for a disk with permissions, which other users of the computer will also search.
        pub fn read_guarded(path: &str) -> io::Result<Self> {
            let mut out = Self::read_noting(path, crate::account::is_shut)?;
            // Of the ones without the note it is known that the users can open them, and asking about the first says whether whoever asks is one.
            out.raw[ATTRIBUTES + 3] |= (SHUT >> 24) as u8;
            Ok(out)
        }

        fn read_noting(path: &str, is_shut: IsShut) -> io::Result<Self> {
            let mut out = Self::default();
            let (mut here, mut at) = (String::new(), 0);
            for name in parts(path.trim_end_matches('\\')) {
                if !here.is_empty() {
                    here.push('\\');
                }
                here.push_str(name);
                at = out.push(Item {
                    parent: at,
                    is_dir: true,
                    data: about(&here),
                    name: name.as_bytes(),
                });
            }
            let base = literal(&here);
            // The second question is there because a disk removed during the read may just answer that the folders do not exist.
            let read = out.enter(base.clone(), at, true, is_shut);
            match read.and_then(|()| Search::new(&base).map(drop)) {
                Err(e) if !is_bare(&e, &base) => Err(e),
                _ => Ok(out),
            }
        }

        fn enter(
            &mut self,
            base: Vec<u16>,
            at: u32,
            is_strict: bool,
            is_shut: IsShut,
        ) -> io::Result<()> {
            let mut left = vec![(base, at)];
            let mut name = Vec::new();
            let mut is_strict = is_strict;
            while let Some((folder, at)) = left.pop() {
                let read = self.one(&folder, at, &mut left, &mut name, is_shut);
                match read {
                    Err(e) if is_strict || !is_local(&e) => return Err(e),
                    _ => {}
                }
                is_strict = false;
                if self.raw.len() > LARGEST {
                    return Err(io::Error::other("too many files in this folder"));
                }
            }
            Ok(())
        }

        /// Reads a folder and notes the ones inside it for later.
        fn one(
            &mut self,
            folder: &[u16],
            at: u32,
            left: &mut Vec<(Vec<u16>, u32)>,
            name: &mut Vec<u8>,
            is_shut: IsShut,
        ) -> io::Result<()> {
            let mut search = Search::new(folder)?;
            loop {
                let data = &search.data;
                let end = data.cFileName.iter().position(|u| *u == 0);
                let units = &data.cFileName[..end.unwrap_or(data.cFileName.len())];
                let is_dots = units.iter().all(|u| *u == b'.' as u16) && units.len() < 3;
                if !is_dots {
                    let has = |flag| data.dwFileAttributes & flag != 0;
                    let is_dir = has(FILE_ATTRIBUTE_DIRECTORY);
                    name.clear();
                    utf16_into(units, name);
                    let inside = [folder, &[b'\\' as u16], units].concat();
                    let shut = if is_dir && is_shut(&inside) { SHUT } else { 0 };
                    let item = Item {
                        parent: at,
                        is_dir,
                        data: Data {
                            size: if is_dir {
                                0
                            } else {
                                (data.nFileSizeHigh as u64) << 32 | data.nFileSizeLow as u64
                            },
                            modified: seconds(data.ftLastWriteTime),
                            created: seconds(data.ftCreationTime),
                            accessed: seconds(data.ftLastAccessTime),
                            seen: 0,
                            attributes: data.dwFileAttributes & KEPT | shut,
                            guard: 0,
                        },
                        name,
                    };
                    let this = self.push(item);
                    // A folder shortcut leads somewhere else, which may even be the folder above. The bit is what Windows uses to tell them from other marks, such as that of a file stored in the cloud.
                    let is_link =
                        has(FILE_ATTRIBUTE_REPARSE_POINT) && data.dwReserved0 & 0x2000_0000 != 0;
                    if is_dir && !is_link {
                        left.push((inside, this));
                    }
                }
                if !search.next()? {
                    return Ok(());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::slash::test::way;

    const ROOT: &str = if slash::IS_UNIX { "" } else { r"\\nas" };

    fn folder(parent: u32, name: &str) -> Item<'_> {
        Item {
            parent,
            is_dir: true,
            data: Data {
                modified: 5,
                created: 3,
                accessed: 8,
                attributes: 0x22,
                ..Data::default()
            },
            name: name.as_bytes(),
        }
    }

    fn file(parent: u32, name: &str) -> Item<'_> {
        let mut out = folder(parent, name);
        (out.is_dir, out.data.size) = (false, 7);
        out
    }

    fn listing(items: &[Item]) -> Listing {
        let mut out = Listing::default();
        for item in items {
            out.push(*item);
        }
        out
    }

    #[test]
    fn path_becomes_parts() {
        let split = |path| {
            let path = way(path);
            parts(&path).map(str::to_owned).collect::<Vec<_>>()
        };
        assert_eq!(split(r"C:\Users\Ana"), ["C:", "Users", "Ana"]);
        assert_eq!(split(r"E:\"), ["E:", ""]);
        assert_eq!(split(r"\src\a"), ["", "src", "a"]);
        if slash::IS_UNIX {
            assert_eq!(split(r"\"), ["", ""]);
            return;
        }
        assert_eq!(split(r"\\nas\fotos\praia"), [r"\\nas", "fotos", "praia"]);
        assert_eq!(split(r"\\nas"), [r"\\nas"]);
    }

    #[test]
    fn list_round_trips() {
        let list = listing(&[
            folder(0, ROOT),
            folder(0, "ação 🎉"),
            file(1, "a.txt"),
            file(0, "b"),
        ]);
        let again = Listing::from_bytes(list.bytes().to_vec()).unwrap();
        assert_eq!(again, list);
        assert_eq!(again.len(), 4);
        assert_eq!(again.items().nth(2), Some(file(1, "a.txt")));
    }

    /// What reaches the service may have been written by any program.
    #[test]
    fn inconsistent_list_is_refused() {
        let refused = |items: &[Item]| {
            let raw = listing(items).raw;
            assert_eq!(Listing::from_bytes(raw), None, "{items:?}");
        };
        let root = folder(0, ROOT);
        refused(&[]);
        refused(&[file(0, "E:")]);
        refused(&[folder(1, "E:")]);
        // Inside a file, inside itself and inside one that has not appeared yet.
        refused(&[root, file(0, "a"), file(1, "b")]);
        refused(&[root, folder(1, "a")]);
        refused(&[root, folder(9, "a")]);
        refused(&[root, file(0, "")]);
        refused(&[root, file(0, &way(r"a\b"))]);
        refused(&[root, file(0, "a\0b")]);
        let broken = Item {
            name: b"\xC3",
            ..file(0, "")
        };
        if slash::IS_UNIX {
            // There a name is any sequence of bytes, and only the root has none.
            let raw = listing(&[root, broken, file(0, r"a\b")]).raw;
            assert!(Listing::from_bytes(raw).is_some());
            refused(&[folder(0, "tmp")]);
        } else {
            refused(&[root, broken]);
        }
        let good = listing(&[root, file(0, "a")]).raw;
        for len in 1..good.len() {
            let is_whole = len == listing(&[root]).raw.len();
            assert_eq!(
                Listing::from_bytes(good[..len].to_vec()).is_some(),
                is_whole
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn empty_root_is_not_an_error() {
        use super::walk::{is_bare, literal};
        let error = io::Error::from_raw_os_error;
        let folder = std::env::temp_dir();
        let here = literal(folder.to_str().unwrap().trim_end_matches('\\'));
        let gone = literal(folder.join("snout-nunca-existiu").to_str().unwrap());
        assert!(is_bare(&error(2), &here));
        // The disk that left answers the same, but its root is not there anymore either.
        assert!(!is_bare(&error(2), &gone));
        assert!(!is_bare(&error(21), &here));
    }

    #[cfg(windows)]
    #[test]
    #[cfg_attr(snout_unix, ignore = "it reads folders through Windows")]
    fn reads_the_folder_and_everything_under_it() {
        let base = std::env::temp_dir().join(format!("snout-lista-{}", std::process::id()));
        // Longer than Windows accepts without the prefix.
        let deep = (0..12).fold(base.join("fundo"), |path, _| path.join("x".repeat(30)));
        std::fs::create_dir_all(format!(r"\\?\{}", deep.display())).unwrap();
        std::fs::create_dir(base.join("vazia")).unwrap();
        std::fs::write(base.join("ação.txt"), "12345").unwrap();
        std::fs::write(format!(r"\\?\{}\fim.txt", deep.display()), "1").unwrap();
        let list = Listing::read(base.to_str().unwrap()).unwrap();
        let items: Vec<Item> = list.items().collect();
        let path = |mut at: usize| {
            let mut out = Vec::new();
            loop {
                out.push(std::str::from_utf8(items[at].name).unwrap());
                if at == 0 {
                    break;
                }
                at = items[at].parent as usize;
            }
            out.reverse();
            out.join("\\")
        };
        let found = (0..items.len()).map(|at| (path(at), items[at].data.size));
        let mut found: Vec<(String, u64)> = found.collect();
        found.retain(|(path, _)| path.starts_with(base.to_str().unwrap()));
        assert!(found.contains(&(base.join("ação.txt").display().to_string(), 5)));
        assert!(found.contains(&(base.join("vazia").display().to_string(), 0)));
        assert!(found.contains(&(deep.join("fim.txt").display().to_string(), 1)));
        // The folder itself, the empty one, the deep one with twelve inside and the two files.
        assert_eq!(found.len(), 1 + 1 + 13 + 2);
        let last = items.last().unwrap().data;
        for time in [last.modified, last.created, last.accessed] {
            assert!(time > 1_700_000_000);
        }
        assert_ne!(last.attributes, 0);
        // It went through the pipe without losing anything.
        assert_eq!(Listing::from_bytes(list.bytes().to_vec()), Some(list));
        std::fs::remove_dir_all(format!(r"\\?\{}", base.display())).unwrap();
        assert!(Listing::read(base.to_str().unwrap()).is_err());
    }
}
