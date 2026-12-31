//! The index written to disk and mapped into memory.
//!
//! The items are sorted by name, so the position of an item already tells its alphabetical order and items with the same name are neighbors. The folders have their own, smaller numbering, used to point to the parent of each item. Since the file is only mapped, Windows can drop the pages from memory when it needs to and read them again later.

use crate::bits::{BitVec, BitVecBuf, Packed, PackedBuf};
use crate::build::{Data, Moment};
use crate::map::Map;
use crate::names::{BLOCK, Names};
use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::ops::Range;
use std::path::Path;

/// The number at the end changes with the format. An index from before the folders said who can open them would show everything to any account.
const MAGIC: [u8; 8] = *b"SNOUT\0\0\x04";
/// Number of raw blocks in the file, counting the list of volumes.
const RAWS: usize = 40;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VolumeInfo {
    pub serial: u64,
    pub journal: u64,
    /// Point of the journal from which on the changes are not in this index yet.
    pub next_usn: i64,
    /// Root folder. While building it is the position of the item; in the file, the number of the folder.
    pub root: u32,
    pub first_record: u32,
    pub records: u32,
    pub letter: u32,
}

/// In place of the letter, marks a network folder. In it `serial` says whose it is and `next_usn` which folder it is.
pub const SHARED: u32 = u32::MAX;

impl VolumeInfo {
    /// The folder `folder`, which `owner` asked to have in the search. Only that user sees it.
    pub fn shared(owner: u64, folder: u64) -> Self {
        Self {
            serial: owner,
            next_usn: folder as i64,
            letter: SHARED,
            ..Self::default()
        }
    }

    /// The owner and the folder, if it is a network folder.
    pub fn sharing(&self) -> Option<(u64, u64)> {
        (self.letter == SHARED).then_some((self.serial, self.next_usn as u64))
    }
}

#[derive(Clone, Copy)]
pub struct Header {
    pub items: u64,
    pub names: u64,
    pub folders: u64,
}

pub enum Section<'a> {
    Bytes(&'a [u8]),
    U32(&'a [u32]),
    Bits(&'a BitVecBuf),
    Packed(&'a PackedBuf),
}

/// Types without pointers or padding, which can be read straight from the file.
///
/// # Safety
/// Any sequence of bytes must be a valid value of the type.
unsafe trait Plain: Copy {}
unsafe impl Plain for u8 {}
unsafe impl Plain for u32 {}
unsafe impl Plain for u64 {}
unsafe impl Plain for VolumeInfo {}

fn as_bytes<T: Plain>(items: &[T]) -> &[u8] {
    // SAFETY: `Plain` guarantees there are no uninitialized bytes.
    unsafe { std::slice::from_raw_parts(items.as_ptr().cast(), size_of_val(items)) }
}

/// Writes to a file alongside and swaps at the end, so as never to leave an index half done.
pub fn write_file(
    path: &Path,
    header: Header,
    volumes: &[VolumeInfo],
    sections: &[Section],
) -> io::Result<()> {
    let mut raws: Vec<(&[u8], u64)> = Vec::with_capacity(RAWS);
    for section in sections {
        match section {
            Section::Bytes(b) => raws.push((b, 0)),
            Section::U32(v) => raws.push((as_bytes(v), 0)),
            Section::Bits(b) => {
                raws.push((as_bytes(&b.words), 0));
                raws.push((as_bytes(&b.ranks), 0));
            }
            Section::Packed(p) => {
                raws.push((as_bytes(&p.words), p.width as u64));
                raws.push((as_bytes(&p.exc_at), 0));
                raws.push((as_bytes(&p.exc_value), 0));
            }
        }
    }
    raws.push((as_bytes(volumes), 0));
    assert_eq!(raws.len(), RAWS);

    let temp = path.with_extension("new");
    let mut out = BufWriter::new(File::create(&temp)?);
    out.write_all(&MAGIC)?;
    out.write_all(as_bytes(&[header.items, header.names, header.folders]))?;
    let mut at = 32 + RAWS as u64 * 24;
    for (bytes, meta) in &raws {
        out.write_all(as_bytes(&[at, bytes.len() as u64, *meta]))?;
        at += (bytes.len() as u64).next_multiple_of(8);
    }
    for (bytes, _) in &raws {
        out.write_all(bytes)?;
        out.write_all(&[0; 8][..bytes.len().next_multiple_of(8) - bytes.len()])?;
    }
    out.into_inner().map_err(|e| e.into_error())?.sync_all()?;
    std::fs::rename(temp, path)
}

#[derive(Clone, Copy)]
pub struct View<'a> {
    pub items: usize,
    pub folders: usize,
    pub names: Names<'a>,
    pub name_start: BitVec<'a>,
    pub folder: BitVec<'a>,
    pub parent: Packed<'a>,
    pub size: Packed<'a>,
    pub modified: Packed<'a>,
    pub path_order: Packed<'a>,
    pub record: &'a [u32],
    pub record_folder: Packed<'a>,
    pub created: Packed<'a>,
    pub accessed: Packed<'a>,
    /// The position of each combination in `kinds`.
    pub attributes: Packed<'a>,
    pub kinds: &'a [u32],
    pub seen: Packed<'a>,
    /// The position of each folder's pair in `guards`.
    pub guard: Packed<'a>,
    /// Volume and guard, one after the other.
    pub guards: &'a [u32],
    pub volumes: &'a [VolumeInfo],
}

pub struct Index {
    // The map must live as long as the view. It only leaves here tied to the lifetime of `&self`.
    view: View<'static>,
    map: Map,
}

struct Raws<'a> {
    file: &'a [u8],
}

impl<'a> Raws<'a> {
    fn entry(&self, i: usize) -> Option<(usize, usize, u64)> {
        let at = 32 + i * 24;
        let word = |k: usize| {
            Some(u64::from_le_bytes(
                self.file.get(at + k * 8..at + k * 8 + 8)?.try_into().ok()?,
            ))
        };
        Some((
            usize::try_from(word(0)?).ok()?,
            usize::try_from(word(1)?).ok()?,
            word(2)?,
        ))
    }

    fn slice<T: Plain>(&self, i: usize, min: usize) -> Option<&'a [T]> {
        let (at, len, _) = self.entry(i)?;
        let bytes = self.file.get(at..at.checked_add(len)?)?;
        // SAFETY: `Plain` accepts any bytes, and `align_to` takes care of alignment.
        let (before, items, after) = unsafe { bytes.align_to::<T>() };
        (before.is_empty() && after.is_empty() && items.len() >= min).then_some(items)
    }

    fn bits(&self, i: usize, len: usize) -> Option<BitVec<'a>> {
        let words: &[u64] = self.slice(i, len / 64 + 1)?;
        Some(BitVec {
            words,
            ranks: self.slice(i + 1, words.len().div_ceil(8))?,
        })
    }

    fn packed(&self, i: usize, len: usize) -> Option<Packed<'a>> {
        let width = u32::try_from(self.entry(i)?.2)
            .ok()
            .filter(|w| (1..=48).contains(w))?;
        let words = self.slice(i, len.checked_mul(width as usize)? / 64 + 2)?;
        let exc_at: &[u32] = self.slice(i + 1, 0)?;
        Some(Packed {
            words,
            width,
            exc_at,
            exc_value: self.slice(i + 2, exc_at.len())?,
        })
    }

    fn view(&self) -> Option<View<'a>> {
        if self.file.get(..8)? != MAGIC {
            return None;
        }
        let count = |k: usize| -> Option<usize> {
            let bytes = self.file.get(8 + k * 8..16 + k * 8)?;
            let n = u64::from_le_bytes(bytes.try_into().ok()?);
            // The top bit of the references separates items of the index from recent items.
            (n < 1 << 31).then_some(n as usize)
        };
        let (items, names, folders) = (count(0)?, count(1)?, count(2)?);
        let record: &[u32] = self.slice(18, folders)?;
        Some(View {
            items,
            folders,
            names: Names {
                len: names,
                bytes: self.slice(0, 0)?,
                blocks: self.slice(1, names.div_ceil(BLOCK))?,
            },
            name_start: self.bits(2, items)?,
            folder: self.bits(4, items)?,
            parent: self.packed(6, items)?,
            size: self.packed(9, items)?,
            modified: self.packed(12, items)?,
            path_order: self.packed(15, folders)?,
            record,
            record_folder: self.packed(19, record.len())?,
            created: self.packed(22, items)?,
            accessed: self.packed(25, items)?,
            attributes: self.packed(28, items)?,
            kinds: self.slice(31, 0)?,
            seen: self.packed(32, items)?,
            guard: self.packed(35, folders)?,
            guards: self.slice(38, 0)?,
            // With no disk at all in the search the index is empty, and is still valid.
            volumes: self.slice(39, (items > 0) as usize)?,
        })
    }
}

impl Index {
    pub fn open(path: &Path) -> io::Result<Self> {
        let map = Map::open(path)?;
        let view = Raws { file: map.bytes() }.view().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "the index file is invalid or outdated",
            )
        })?;
        // SAFETY: the mapped bytes do not move and are only released together with `Self`.
        let view = unsafe { std::mem::transmute::<View<'_>, View<'static>>(view) };
        Ok(Self { view, map })
    }

    pub fn view(&self) -> View<'_> {
        self.view
    }

    pub fn file_len(&self) -> usize {
        self.map.bytes().len()
    }
}

impl View<'_> {
    pub fn data(&self, item: usize) -> Data {
        Data {
            size: self.size.get(item),
            modified: self.modified.get(item) as u32,
            created: self.created.get(item) as u32,
            accessed: self.accessed.get(item) as u32,
            seen: self.seen.get(item) as u32,
            attributes: self.attributes(item),
            guard: self
                .folder_number(item)
                .map_or(0, |folder| self.guarded(folder).1),
        }
    }

    /// The volume of a folder and the number of its permissions there.
    pub fn guarded(&self, folder: usize) -> (u8, u32) {
        let at = self.guard.get(folder) as usize * 2;
        let pair = self.guards.get(at..at + 2);
        pair.map_or((0, 0), |pair| (pair[0] as u8, pair[1]))
    }

    pub fn attributes(&self, item: usize) -> u32 {
        let kind = self.attributes.get(item) as usize;
        self.kinds.get(kind).copied().unwrap_or(0)
    }

    pub fn moment(&self, item: usize, moment: Moment) -> u32 {
        let column = match moment {
            Moment::Modified => &self.modified,
            Moment::Created => &self.created,
            Moment::Accessed => &self.accessed,
            Moment::Seen => &self.seen,
        };
        column.get(item) as u32
    }

    pub fn name_id(&self, item: usize) -> usize {
        self.name_start.rank(item + 1) - 1
    }

    pub fn read_name(&self, item: usize, buf: &mut Vec<u8>) {
        self.names.read(self.name_id(item), buf);
    }

    pub fn items_named(&self, name: usize) -> Range<usize> {
        let start = self.name_start.select(name);
        start..self.name_start.next_one(start + 1, self.items)
    }

    pub fn folder_number(&self, item: usize) -> Option<usize> {
        self.folder.get(item).then(|| self.folder.rank(item))
    }

    pub fn folder_item(&self, folder: usize) -> usize {
        self.folder.select(folder)
    }

    pub fn folder_by_record(&self, volume: usize, record: u32) -> Option<usize> {
        let info = &self.volumes[volume];
        let first = info.first_record as usize;
        let records = &self.record[first..first + info.records as usize];
        let at = records.binary_search(&record).ok()?;
        Some(self.record_folder.get(first + at) as usize)
    }

    pub fn child(&self, folder: usize, name: &[u8]) -> Option<usize> {
        let mut same_name = self.items_named(self.names.find(name)?);
        same_name.find(|item| {
            self.parent.get(*item) as usize == folder && self.folder_number(*item) != Some(folder)
        })
    }

    /// What is in this folder with a name that differs from this one only in case and accents.
    pub fn alike(&self, folder: usize, name: &[u8]) -> impl Iterator<Item = usize> {
        let items = self
            .names
            .alike(name)
            .flat_map(|name| self.items_named(name));
        items.filter(move |item| {
            self.parent.get(*item) as usize == folder && self.folder_number(*item) != Some(folder)
        })
    }
}
