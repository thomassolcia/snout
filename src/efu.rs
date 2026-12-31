//! Everything's file lists: a CSV spreadsheet with the paths and what was known about them when it was saved.
//!
//! A list may have come from the other system, and its paths show up with this one's slash. The start of each one is what says where it is from.
//!
//! The first line says what is in each column, and only the path one is required. The dates are Windows ones, in ten-millionths of a second since 1601, or written out.

use crate::attributes;
use crate::build::{Builder, Data, EPOCH, Entry, short_time};
use crate::calendar::{self, Calendar, Day, Habits};
use crate::index::VolumeInfo;
use crate::protocol::Row;
use crate::sheet::quoted;
use crate::slash::{self, IS_UNIX, SLASH};
use std::borrow::Cow;
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

pub const EXTENSION: &str = "efu";
pub const HEADER: &str = "Filename,Size,Date Modified,Date Created,Attributes";
/// Folders numbered from here on were not in the list. They only exist because something is inside them.
pub const HIDDEN: u32 = 1 << 31;
/// Far more than a full computer, which gives close to 200 MB per million items.
const MOST_BYTES: u64 = 1 << 30;
/// The longest path Windows accepts.
const LONGEST: usize = 32_767;
/// The volume number takes one byte in the index.
const MOST_ROOTS: usize = 250;
/// Larger than any disk, so the sum of a broken list does not wrap around.
const LARGEST: u64 = 1 << 53;
const FOLDER: u32 = 16;
const TICKS: u64 = 10_000_000;

/// An item of the list, as it is written in it.
#[derive(Debug, Default, PartialEq)]
struct Item<'a> {
    path: Cow<'a, str>,
    size: Option<u64>,
    /// Seconds since 1601, like the other dates.
    modified: Option<u64>,
    created: Option<u64>,
    accessed: Option<u64>,
    attributes: Option<u32>,
}

impl Item<'_> {
    fn is_folder(&self) -> bool {
        self.attributes.is_some_and(|a| a & FOLDER != 0)
    }

    fn data(&self) -> Data {
        let time = |at: Option<u64>| short_time(at.unwrap_or(0));
        Data {
            size: self.size.unwrap_or(0),
            modified: time(self.modified),
            created: time(self.created),
            accessed: time(self.accessed),
            seen: 0,
            attributes: self.attributes.unwrap_or(0) & attributes::KEPT,
            guard: 0,
        }
    }
}

/// A row of the spreadsheet. A quoted cell can have a comma and even a line break inside.
fn record<'a>(text: &mut &'a str, cells: &mut Vec<Cow<'a, str>>) -> bool {
    cells.clear();
    if text.is_empty() {
        return false;
    }
    loop {
        let whole = *text;
        if let Some(rest) = whole.strip_prefix('"') {
            let (mut end, mut has_quotes) = (0, false);
            loop {
                // Without the closing quotes, the cell goes to the end of the file.
                end += rest[end..].find('"').unwrap_or(rest.len() - end);
                if !rest[end..].starts_with("\"\"") {
                    break;
                }
                has_quotes = true;
                end += 2;
            }
            let cell = &rest[..end];
            cells.push(if has_quotes {
                cell.replace("\"\"", "\"").into()
            } else {
                cell.into()
            });
            let rest = rest[end..].strip_prefix('"').unwrap_or("");
            // Leftovers stuck after the quotes belong to nobody.
            *text = &rest[rest.find([',', '\n']).unwrap_or(rest.len())..];
        } else {
            let end = whole.find([',', '\n']).unwrap_or(whole.len());
            cells.push(whole[..end].trim_end_matches('\r').into());
            *text = &whole[end..];
        }
        match text.strip_prefix(',') {
            Some(rest) => *text = rest,
            None => break,
        }
    }
    *text = text.strip_prefix('\n').unwrap_or(text);
    true
}

/// Reads the dates. The rows usually come in groups from the same day, and finding where it starts in this time zone is the expensive part.
#[derive(Default)]
struct Clock {
    last: Option<(Day, u64)>,
}

impl Clock {
    fn read(&mut self, text: &str) -> Option<u64> {
        if let Ok(ticks) = text.parse::<u64>() {
            return (ticks > 0).then_some(ticks / TICKS);
        }
        let number = |start, end| text.get(start..end)?.parse::<i64>().ok();
        let day = calendar::day(number(0, 4)?, number(5, 7)?, number(8, 10)?)?;
        let clock = [11, 14, 17].map(|at| number(at, at + 2).unwrap_or(0));
        let seconds = clock.iter().fold(0, |all, part| all * 60 + part);
        let start = if text.ends_with(['Z', 'z']) {
            u64::try_from(day * 86_400).ok()?
        } else {
            match self.last {
                Some((last, start)) if last == day => start,
                _ => {
                    let start = Calendar::now(Habits::default()).seconds(day..day).start;
                    self.last = Some((day, start));
                    start
                }
            }
        };
        (start + EPOCH).checked_add_signed(seconds)
    }
}

/// The columns of interest, by position.
struct Layout {
    path: usize,
    size: Option<usize>,
    modified: Option<usize>,
    created: Option<usize>,
    /// Everything does not write it on its own, but understands it if the list has it.
    accessed: Option<usize>,
    attributes: Option<usize>,
}

impl Layout {
    fn read(head: &[Cow<str>]) -> Option<Self> {
        let find = |name: &str| {
            let is_it = |cell: &Cow<str>| cell.trim().eq_ignore_ascii_case(name);
            head.iter().position(is_it)
        };
        Some(Self {
            path: find("Filename")?,
            size: find("Size"),
            modified: find("Date Modified"),
            created: find("Date Created"),
            accessed: find("Date Accessed"),
            attributes: find("Attributes"),
        })
    }

    fn item<'a>(&self, cells: &mut [Cow<'a, str>], clock: &mut Clock) -> Option<Item<'a>> {
        let get = |at: Option<usize>| at.and_then(|at| cells.get(at)).map(|cell| cell.trim());
        let attributes = |text: &str| match text.strip_prefix("0x") {
            Some(hex) => u32::from_str_radix(hex, 16).ok(),
            None => text.parse().ok(),
        };
        let mut time = |at| get(at).and_then(|cell| clock.read(cell));
        let item = Item {
            path: Cow::default(),
            size: get(self.size)
                .and_then(|cell| cell.parse().ok())
                .map(|size: u64| size.min(LARGEST)),
            modified: time(self.modified),
            created: time(self.created),
            accessed: time(self.accessed),
            attributes: get(self.attributes).and_then(attributes),
        };
        let path = std::mem::take(cells.get_mut(self.path)?);
        Some(Item { path, ..item })
    }
}

/// Goes through all the items. `false` if the text is not a list.
fn each<'a>(mut text: &'a str, mut see: impl FnMut(Item<'a>)) -> bool {
    let mut cells = Vec::new();
    record(&mut text, &mut cells);
    let Some(layout) = Layout::read(&cells) else {
        return false;
    };
    let mut clock = Clock::default();
    while record(&mut text, &mut cells) {
        if let Some(item) = layout.item(&mut cells, &mut clock) {
            see(item);
        }
    }
    true
}

/// How many characters at the start of the path are the two backslashes of a Windows server, which a list brings even when opened on Linux.
fn far(path: &str) -> usize {
    let is_far = path.as_bytes().starts_with(&[slash::BYTE; 2]);
    if is_far { 2 } else { 0 }
}

/// Whether the path starts with the letter of a disk. On Linux `a:b` is a name like any other.
fn has_disk(path: &str) -> bool {
    let start = path.as_bytes();
    let is_whole = !IS_UNIX || matches!(start.get(2), None | Some(&slash::BYTE));
    start.get(1) == Some(&b':') && is_whole
}

/// The whole path, with the slashes of this system. One written halfway is counted from the folder of the list.
///
/// The Linux root has no name, so its path comes out empty.
fn full<'a>(path: &Cow<'a, str>, base: &str) -> Option<Cow<'a, str>> {
    const UP: &str = "..";
    const OTHER: char = if IS_UNIX { '\\' } else { '/' };
    let mut path = path.clone();
    // In a Linux path the other slash is a character of the name.
    let mut is_own = IS_UNIX && path.starts_with(SLASH);
    if !is_own && path.contains(OTHER) {
        path = path.replace(OTHER, SLASH.encode_utf8(&mut [0; 4])).into();
    }
    if !path.starts_with(SLASH) && !has_disk(&path) && !path.is_empty() {
        path = format!("{base}{SLASH}{path}").into();
        is_own = IS_UNIX;
    }
    let start = if is_own { 1 } else { far(&path) };
    if path[start..]
        .split(SLASH)
        .any(|part| part.is_empty() || part == "." || part == UP)
    {
        let least = !is_own as usize;
        let mut parts: Vec<&str> = Vec::new();
        for part in path[start..].split(SLASH) {
            if part == UP {
                // There is no going up from the root.
                parts.truncate(parts.len().saturating_sub(1).max(least));
            } else if !part.is_empty() && part != "." {
                parts.push(part);
            }
        }
        if is_own && parts.is_empty() {
            return Some(Cow::default());
        }
        let parts = parts.join(SLASH.encode_utf8(&mut [0; 4]));
        path = format!("{}{parts}", &path[..start]).into();
    }
    (path.len() > start && path.len() <= LONGEST).then_some(path)
}

/// Where the root ends: the disk or, in a network folder, the server. The Linux one ends where it starts.
fn root(path: &str) -> usize {
    let start = far(path);
    let end = path[start..].find(SLASH);
    end.map_or(path.len(), |at| start + at)
}

/// Where the folder the item is in ends. The root is in none.
fn parent(path: &str) -> Option<usize> {
    path.rfind(SLASH).filter(|at| *at >= root(path))
}

/// The path as it is compared. On Windows case does not matter, and on Linux it makes another file.
fn key(path: &str) -> Cow<'_, str> {
    let is_own = IS_UNIX && (path.is_empty() || path.starts_with(SLASH) && far(path) == 0);
    if is_own {
        path.into()
    } else {
        path.to_lowercase().into()
    }
}

struct Folder {
    name: Box<str>,
    parent: u32,
    is_listed: bool,
    data: Data,
}

/// The folders of the list and those missing from it for the paths to exist. What is inside always comes after.
#[derive(Default)]
struct Tree {
    folders: Vec<Folder>,
    places: HashMap<String, u32>,
    /// The folder of the previous row, which is usually the same one.
    last: Option<(String, u32)>,
}

impl Tree {
    fn place(&mut self, path: &str) -> u32 {
        if let Some((last, at)) = &self.last
            && last == path
        {
            return *at;
        }
        // Without a function that calls itself, because a broken list can have thousands of folders one inside another.
        let mut missing = Vec::new();
        let mut end = path.len();
        let mut up = loop {
            if let Some(at) = self.places.get(&*key(&path[..end])) {
                break Some(*at);
            }
            missing.push(end);
            match parent(&path[..end]) {
                Some(at) => end = at,
                None => break None,
            }
        };
        for end in missing.into_iter().rev() {
            let at = self.folders.len() as u32;
            let start = up.map_or(0, |_| path[..end].rfind(SLASH).map_or(0, |bar| bar + 1));
            self.folders.push(Folder {
                name: path[start..end].into(),
                parent: up.unwrap_or(at),
                is_listed: false,
                data: Data::default(),
            });
            self.places.insert(key(&path[..end]).into_owned(), at);
            up = Some(at);
        }
        let at = up.unwrap_or_default();
        self.last = Some((path.to_owned(), at));
        at
    }

    fn list(&mut self, at: u32, item: &Item) {
        let folder = &mut self.folders[at as usize];
        folder.is_listed = true;
        folder.data = item.data();
    }

    fn is_root(&self, at: usize) -> bool {
        self.folders[at].parent == at as u32
    }
}

/// Everything writes in UTF-8. Whoever edits the list in another program may end up with something else.
fn decode(raw: &[u8]) -> String {
    match raw {
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        [0xFF, 0xFE, rest @ ..] => {
            let units = rest.as_chunks().0.iter().map(|u| u16::from_le_bytes(*u));
            let units: Vec<u16> = units.collect();
            String::from_utf16_lossy(&units)
        }
        _ => String::from_utf8_lossy(raw).into_owned(),
    }
}

/// Whether the start of the text says which the columns of a list are.
fn has_head(text: &str) -> io::Result<()> {
    let (mut head, mut cells) = (text.lines().next().unwrap_or(""), Vec::new());
    record(&mut head, &mut cells);
    let layout = Layout::read(&cells).map(|_| ());
    layout.ok_or_else(|| io::ErrorKind::InvalidData.into())
}

/// Looks only at the start of the file. One that is not a list comes back as [`io::ErrorKind::InvalidData`].
pub fn check(path: &Path) -> io::Result<()> {
    let mut head = Vec::new();
    File::open(path)?.take(4096).read_to_end(&mut head)?;
    has_head(&decode(&head))
}

/// The text of a list.
pub fn read(path: &Path) -> io::Result<String> {
    if std::fs::metadata(path)?.len() > MOST_BYTES {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    let text = decode(&std::fs::read(path)?);
    has_head(&text)?;
    Ok(text)
}
/// Builds an index with what is in the list. `base` is the folder it is in.
pub fn index(text: &str, base: &str, to: &Path) -> io::Result<()> {
    let base = base.trim_end_matches(SLASH);
    let mut tree = Tree::default();
    each(text, |item| {
        let Some(path) = full(&item.path, base) else {
            return;
        };
        match parent(&path) {
            Some(up) if !item.is_folder() => _ = tree.place(&path[..up]),
            // A disk is a folder even if the list does not say so.
            _ => {
                let at = tree.place(&path);
                tree.list(at, &item);
            }
        }
    });
    if tree.folders.is_empty() {
        // An index with nothing is not accepted, and an empty list is still a list.
        tree.place(if IS_UNIX { "" } else { "C:" });
    }
    let all = tree.folders.len();
    if (0..all).filter(|at| tree.is_root(*at)).count() > MOST_ROOTS {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    // Without the attributes, whatever has something inside can only be a folder. That is only known after going through the whole list.
    each(text, |item| {
        if item.attributes.is_none()
            && let Some(path) = full(&item.path, base)
            && let Some(at) = tree.places.get(&*key(&path))
        {
            tree.list(*at, &item);
        }
    });

    let mut builder = Builder::default();
    let mut volumes = vec![0u8; all];
    let mut roots = 0;
    for (at, folder) in tree.folders.iter().enumerate() {
        if tree.is_root(at) {
            let letter = folder.name.strip_suffix(':').and_then(|n| n.bytes().next());
            builder.volume(VolumeInfo {
                root: at as u32,
                letter: letter.unwrap_or(0).to_ascii_uppercase().into(),
                ..VolumeInfo::default()
            });
            volumes[at] = roots;
            roots += 1;
        } else {
            volumes[at] = volumes[folder.parent as usize];
        }
        let hidden = if folder.is_listed { 0 } else { HIDDEN };
        let entry = Entry {
            parent: folder.parent,
            is_dir: true,
            data: folder.data,
            volume: volumes[at],
            record: hidden | at as u32,
        };
        builder.push(folder.name.as_bytes(), entry);
    }
    // What is already known to be in each folder, so it is not counted again in the size the list states.
    let mut inside = vec![0u64; all];
    each(text, |item| {
        let Some(path) = full(&item.path, base).filter(|_| !item.is_folder()) else {
            return;
        };
        let Some(up) = parent(&path) else { return };
        if item.attributes.is_none() && tree.places.contains_key(&*key(&path)) {
            return;
        }
        let at = tree.place(&path[..up]);
        let data = item.data();
        inside[at as usize] = inside[at as usize].saturating_add(data.size);
        let entry = Entry {
            parent: at,
            is_dir: false,
            data,
            volume: volumes[at as usize],
            record: 0,
        };
        builder.push(&path.as_bytes()[up + 1..], entry);
    });
    for (at, folder) in tree.folders.iter().enumerate().rev() {
        // The list can state the size of a folder without bringing everything there is in it.
        let whole = folder.data.size.max(inside[at]);
        builder.set_size(at as u32, whole - inside[at]);
        if !tree.is_root(at) {
            let up = &mut inside[folder.parent as usize];
            *up = up.saturating_add(whole);
        }
    }
    builder.finish(to)
}

/// An item as it goes into the list. An unknown date is left empty.
pub fn line(row: &Row) -> String {
    let path = row.path();
    let path = quoted(&String::from_utf8_lossy(&path), ",");
    let [modified, created] = [row.modified, row.created].map(|at| match at {
        0 => String::new(),
        at => ((u64::from(at) + EPOCH) * TICKS).to_string(),
    });
    let attributes = attributes::full(row.attributes, row.is_dir);
    format!("{path},{},{modified},{created},{attributes}\r\n", row.size)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::Catalog;
    use crate::search::{Order, Query};
    use crate::slash::test::{back, way};
    use std::path::PathBuf;

    fn items(text: &str) -> Vec<Item<'_>> {
        let mut out = Vec::new();
        assert!(each(text, |item| out.push(item)));
        out
    }

    struct List {
        catalog: Option<Catalog>,
        path: PathBuf,
    }

    impl List {
        fn new(name: &str, text: &str) -> Self {
            let name = format!("snout-efu-{name}-{}.snout", std::process::id());
            let path = std::env::temp_dir().join(name);
            index(text, &way(r"E:\listas"), &path).unwrap();
            let mut catalog = Catalog::open(&path).unwrap();
            catalog.hide(HIDDEN);
            Self {
                catalog: Some(catalog),
                path,
            }
        }

        fn catalog(&self) -> &Catalog {
            self.catalog.as_ref().unwrap()
        }

        /// Each item found, in path order: where it is, the size and whether it is a folder. The search and the paths are written as on Windows.
        fn find(&self, search: &str) -> Vec<(String, u64, bool)> {
            let mut all = self.found(&way(search));
            for one in &mut all {
                one.0 = back(std::mem::take(&mut one.0).into());
            }
            all.sort();
            all
        }

        /// The same, with everything as it is in the index.
        fn found(&self, search: &str) -> Vec<(String, u64, bool)> {
            let catalog = self.catalog();
            let hits = catalog.search(&Query::parse(search));
            let one = |item| {
                let path = String::from_utf8(catalog.path(item)).unwrap();
                (path, catalog.data(item).0, catalog.is_dir(item))
            };
            let mut all: Vec<_> = hits.page(0..hits.len()).into_iter().map(one).collect();
            all.sort();
            all
        }
    }

    impl Drop for List {
        fn drop(&mut self) {
            // The file can only be deleted after its map is gone.
            self.catalog = None;
            _ = std::fs::remove_file(&self.path);
        }
    }

    #[test]
    fn spreadsheet_is_read_as_it_is_written() {
        let text = "Filename,Size,Date Modified,Date Created,Attributes\r\n\
            \"C:\\a, b.txt\",12,133627968000000000,,32\r\n\
            C:\\sem aspas.txt,,,,\r\n\
            \"C:\\com \"\"aspas\"\"\",0,0,,0x10\n\
            \n\
            \"C:\\fim";
        let all = items(text);
        assert_eq!(all.len(), 5);
        let first = Item {
            path: r"C:\a, b.txt".into(),
            size: Some(12),
            modified: Some(13_362_796_800),
            attributes: Some(32),
            ..Default::default()
        };
        assert_eq!(all[0], first);
        assert_eq!((&*all[1].path, all[1].size), (r"C:\sem aspas.txt", None));
        assert_eq!(&*all[2].path, "C:\\com \"aspas\"");
        assert_eq!((all[2].modified, all[2].attributes), (None, Some(16)));
        assert_eq!((&*all[3].path, &*all[4].path), ("", r"C:\fim"));
        // The order of the columns is whatever the file says.
        let other = items("size,FILENAME\n7,C:\\x\n");
        assert_eq!((other[0].size, &*other[0].path), (Some(7), r"C:\x"));
        for bad in ["", "nome,tamanho\n", "C:\\a.txt\nC:\\b.txt\n"] {
            assert!(!each(bad, |_| panic!()), "{bad}");
        }
    }

    #[test]
    fn written_out_dates_also_count() {
        let mut clock = Clock::default();
        let day = calendar::day(2024, 6, 15).unwrap() as u64 * 86_400 + EPOCH;
        assert_eq!(clock.read("2024-06-15T01:02:03Z"), Some(day + 3723));
        for text in [
            "2024-06-15",
            "2024-06-15T00:00:00",
            "2024-06-15 00:00:00.123",
        ] {
            let at = clock.read(text).unwrap() - EPOCH;
            assert_eq!(calendar::moment(at), "2024-06-15 00:00:00", "{text}");
        }
        for bad in ["", "ontem", "2024-13-01", "-5", "99999999999999999999"] {
            assert_eq!(clock.read(bad), None, "{bad}");
        }
    }

    #[test]
    fn path_is_whole_and_has_the_slashes_of_the_system() {
        let base = way(r"E:\listas");
        let read = |path: &'static str| full(&path.into(), &base).map(Cow::into_owned);
        let above = format!("{0}\\1.jpg", "..");
        for (path, wanted) in [
            (r"C:\a\b.txt", r"C:\a\b.txt"),
            (r"C:\", "C:"),
            (r"C:\a\\b\", r"C:\a\b"),
            ("C:/a/b", r"C:\a\b"),
            (r"fotos\1.jpg", r"E:\listas\fotos\1.jpg"),
            (r"C:\.\x", r"C:\x"),
            (r"\\casa\fotos\1.jpg", r"\\casa\fotos\1.jpg"),
            (r"\\casa\fotos\", r"\\casa\fotos"),
        ] {
            assert_eq!(read(path), Some(way(wanted)), "{path}");
        }
        assert_eq!(full(&above.into(), &base).unwrap(), way(r"E:\1.jpg"));
        let far = format!("C:\\{0}\\{0}\\x", "..");
        assert_eq!(full(&far.into(), "").unwrap(), way(r"C:\x"));
        assert_eq!(read(""), None);
        assert_eq!(read(r"\\"), None);
        assert_eq!(
            full(&format!(r"C:\{}", "a".repeat(LONGEST)).into(), ""),
            None
        );
        for (path, end) in [
            (r"C:\a", 2),
            ("C:", 2),
            (r"\\casa\fotos\1", 6),
            (r"\\casa", 6),
        ] {
            assert_eq!(root(&way(path)), end, "{path}");
        }
    }

    fn row(path: &str, size: u64, is_dir: bool) -> (String, u64, bool) {
        (path.to_owned(), size, is_dir)
    }

    #[test]
    fn only_what_is_in_the_list_shows_up() {
        let list = List::new(
            "lista",
            "Filename,Size,Date Modified,Date Created,Attributes\r\n\
            C:\\Fotos\\2019\\praia.jpg,100,,,32\r\n\
            C:\\Fotos\\2019\\SERRA.jpg,20,,,32\r\n\
            c:\\fotos\\2019,500,,,16\r\n\
            \\\\casa\\fotos\\casa.jpg,3,,,\r\n\
            D:\\,9,,,16\r\n",
        );
        // The folders of the path exist, but were not saved in the list.
        let all = [
            row(r"C:\Fotos\2019", 500, true),
            row(r"C:\Fotos\2019\SERRA.jpg", 20, false),
            row(r"C:\Fotos\2019\praia.jpg", 100, false),
            row("D:", 9, true),
            row(r"\\casa\fotos\casa.jpg", 3, false),
        ];
        assert_eq!(list.find(""), all);
        assert_eq!(list.find(r"2019\ jpg"), all[1..3]);
        assert_eq!(list.find("pasta:"), [all[0].clone(), all[3].clone()]);
        assert_eq!(list.find(r"casa\fotos\"), all[4..]);
        assert_eq!(list.find(r"\\casa\").len(), !IS_UNIX as usize);
        assert_eq!(list.find("windows"), []);
        let hits = list.catalog().search(&Query::parse(""));
        assert_eq!(list.catalog().space(&hits), 512);
        for order in Order::ALL {
            assert_eq!(list.catalog().sorted(&hits, order).len(), all.len());
        }
    }

    #[test]
    fn folder_size_counts_what_the_list_lacks_only_once() {
        let list = List::new(
            "tamanhos",
            "Filename,Size,Attributes\n\
            C:\\a,100,16\nC:\\a\\b,60,16\nC:\\a\\b\\1.txt,10,32\nC:\\a\\2.txt,5,32\nC:\\c,,16\nC:\\c\\3.txt,7,32\n",
        );
        let sizes: Vec<u64> = list.find("pasta:").iter().map(|row| row.1).collect();
        // The last one does not say how much it takes up, and the sum of what is in it counts.
        assert_eq!(sizes, [100, 60, 7]);
    }

    #[test]
    fn without_attributes_a_folder_is_what_has_something_inside() {
        let list = List::new("nua", "Filename\nC:\\a\nC:\\a\\b\nC:\\a\\b\\c.txt\n");
        let all = [
            row(r"C:\a", 0, true),
            row(r"C:\a\b", 0, true),
            row(r"C:\a\b\c.txt", 0, false),
        ];
        assert_eq!(list.find(""), all);
        assert_eq!(List::new("vazia", "Filename\r\n").find(""), []);
    }

    #[test]
    fn broken_list_does_not_crash_anyone() {
        let deep = format!("Filename\nC:{}\\x.txt\n", r"\a".repeat(15_000));
        assert_eq!(List::new("funda", &deep).find("x.txt").len(), 1);
        let path = std::env::temp_dir().join("snout-efu-discos.snout");
        let many: String = (0..300).map(|i| format!("\\\\s{i}\\a\\b\n")).collect();
        let result = index(&format!("Filename\n{many}"), "", &path);
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::FileTooLarge);
        let huge = format!("Filename,Size\nC:\\a\\1,{0}\nC:\\a\\2,{0}\n", u64::MAX);
        for text in [
            "Filename\n\"",
            "Filename\n,,,\n\n\n",
            "Filename\n\\\\\n.\n",
            &huge,
        ] {
            _ = List::new("torta", text).find("");
        }
    }

    #[test]
    fn what_is_written_comes_back_the_same() {
        let rows = [
            Row {
                size: 12,
                modified: 1_718_452_800,
                created: 1_600_000_000,
                attributes: 3,
                name: "a, b ção.txt".into(),
                folder: way(r"C:\São João").into(),
                ..Default::default()
            },
            Row {
                is_dir: true,
                size: 700,
                modified: 1_700_000_000,
                created: 1_650_000_000,
                attributes: 0x800,
                name: "vazia".into(),
                folder: "D:".into(),
                ..Default::default()
            },
        ];
        let text: String = rows.iter().map(line).collect();
        let list = List::new("volta", &format!("{HEADER}\r\n{text}"));
        let catalog = list.catalog();
        let hits = catalog.search(&Query::parse(""));
        let items = hits.page(0..hits.len());
        assert_eq!(items.len(), rows.len());
        for (item, row) in items.into_iter().zip(rows) {
            assert_eq!(catalog.path(item), row.path());
            let wanted = Data {
                size: row.size,
                modified: row.modified,
                created: row.created,
                attributes: row.attributes,
                ..Default::default()
            };
            assert_eq!(catalog.facts(item), wanted);
            assert_eq!(catalog.is_dir(item), row.is_dir);
        }
    }

    #[test]
    fn creation_access_and_attributes_answer_the_search() {
        let list = List::new(
            "datas",
            "Filename,Date Created,Date Accessed,Attributes\r\n\
            C:\\a,2020-03-01T12:00:00,,17\r\n\
            C:\\a\\1.txt,2021-03-01T12:00:00,2022-03-01T12:00:00,2\r\n\
            C:\\a\\2.txt,,2023-03-01T12:00:00,32\r\n\
            C:\\a\\3.txt,133627968000000000,,\r\n",
        );
        let names = |search: &str| -> Vec<String> {
            let found = list.find(search).into_iter();
            found.map(|row| row.0.replace(r"C:\", "")).collect()
        };
        assert_eq!(names("dc:2020"), ["a"]);
        assert_eq!(names("dc:>=2021"), [r"a\1.txt", r"a\3.txt"]);
        assert_eq!(names("da:2022..2023"), [r"a\1.txt", r"a\2.txt"]);
        assert_eq!(names("attrib:h"), [r"a\1.txt"]);
        assert_eq!(names("attrib:rd"), ["a"]);
        assert_eq!(names("attrib:n"), [r"a\3.txt"]);
        // A folder that only exists because of the path has no date that can be counted.
        assert_eq!(list.find("dc:").len(), 4);
    }

    /// The two backslashes at the start of a server are not confused with the Linux slash, and a name can have the Windows backslash inside it.
    #[cfg(any(unix, snout_unix))]
    #[test]
    fn linux_path_stays_as_it_was_written() {
        let read = |path: &'static str| full(&path.into(), "/home/ana").map(Cow::into_owned);
        for (path, wanted) in [
            ("/home/Ana/b.txt", "/home/Ana/b.txt"),
            ("/", ""),
            ("//", ""),
            ("/..", ""),
            ("//etc//fstab", "/etc/fstab"),
            ("/a/./b/../c/", "/a/c"),
            (r"/tmp/a\b.txt", r"/tmp/a\b.txt"),
            ("fotos/1.jpg", "/home/ana/fotos/1.jpg"),
            (r"fotos\1.jpg", "/home/ana/fotos/1.jpg"),
            ("./1.jpg", "/home/ana/1.jpg"),
            ("a:b.txt", "/home/ana/a:b.txt"),
            (r"D:\a\b", "D:/a/b"),
            ("D:", "D:"),
        ] {
            assert_eq!(read(path).as_deref(), Some(wanted), "{path}");
        }
        assert_eq!(full(&"x".into(), "").unwrap(), "/x");
        assert_eq!(read(""), None);
        for (path, end) in [("", 0), ("/home", 0), ("/home/ana", 0)] {
            assert_eq!(root(path), end, "{path}");
        }
        assert_eq!(
            (parent(""), parent("/a"), parent("/a/b")),
            (None, Some(0), Some(2))
        );
    }

    #[cfg(any(unix, snout_unix))]
    #[test]
    fn linux_and_windows_lists_in_the_same_window() {
        let list = List::new(
            "linux",
            "Filename,Size,Attributes\n\
            /home/ana/Fotos,30,16\n\
            /home/ana/Fotos/praia.jpg,10,128\n\
            /home/ana/fotos/PRAIA.jpg,7,128\n\
            /home/ana/fotos/praia.jpg,5,128\n\
            C:\\Fotos\\serra.jpg,2,32\n\
            c:\\fotos\\Lago.jpg,3,32\n",
        );
        let of_ana = [
            row("/home/ana/Fotos", 30, true),
            row("/home/ana/Fotos/praia.jpg", 10, false),
            row("/home/ana/fotos/PRAIA.jpg", 7, false),
            row("/home/ana/fotos/praia.jpg", 5, false),
        ];
        let of_windows = [
            row("C:/Fotos/Lago.jpg", 3, false),
            row("C:/Fotos/serra.jpg", 2, false),
        ];
        assert_eq!(list.found("/home/"), of_ana);
        assert_eq!(list.found("lago | serra"), of_windows);
        assert_eq!(list.found("pasta:"), of_ana[..1]);
        assert_eq!(list.found("").len(), 6);
        // The root can also be in the list, and a list with nothing is still one.
        let root = List::new("raiz", "Filename,Attributes\n/,16\n/a.txt,32\n");
        assert_eq!(root.found("").len(), 2);
        assert_eq!(root.found("a.txt"), [row("/a.txt", 0, false)]);
    }

    #[test]
    fn file_that_is_not_a_list_is_refused() {
        let path = std::env::temp_dir().join(format!("snout-efu-ler-{}.efu", std::process::id()));
        let wide: Vec<u8> = "\u{feff}Filename\r\nC:\\ação\r\n"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        for raw in [&wide[..], "\u{feff}Filename\r\nC:\\ação\r\n".as_bytes()] {
            std::fs::write(&path, raw).unwrap();
            check(&path).unwrap();
            assert_eq!(items(&read(&path).unwrap())[0].path, r"C:\ação");
        }
        std::fs::write(&path, b"\x00\x01\x02 qualquer coisa").unwrap();
        assert_eq!(check(&path).unwrap_err().kind(), io::ErrorKind::InvalidData);
        assert_eq!(read(&path).unwrap_err().kind(), io::ErrorKind::InvalidData);
        std::fs::remove_file(&path).unwrap();
    }
}
