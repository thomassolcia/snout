//! Interpretation of the records of the MFT, the table in which NTFS keeps one entry per file.
//!
//! There is only reading of bytes here: nothing opens a disk, which allows testing with hand-built records. The data comes from a volume that may be corrupted, so every access checks the bounds and returns `None` instead of failing.

use crate::attributes::{KEPT, SHUT};
use crate::build::{Data, short_time};

/// Record number of the volume's root folder.
pub const ROOT: u64 = 5;
/// The first records belong to NTFS itself: the MFT, the cluster map, the `$Extend` folder and others.
const FIRST_COMMON: u64 = 24;

pub fn is_internal(record: u64) -> bool {
    record < FIRST_COMMON && record != ROOT
}

/// An NTFS reference keeps the record number in the low 48 bits; the rest counts reuses.
pub const RECORD_MASK: u64 = 0xFFFF_FFFF_FFFF;
/// Short name in the 8.3 format, created only for compatibility with DOS.
const NAMESPACE_DOS: u8 = 2;

const STANDARD_INFORMATION: u32 = 0x10;
const ATTRIBUTE_LIST: u32 = 0x20;
const FILE_NAME: u32 = 0x30;
const DATA: u32 = 0x80;
const END: u32 = 0xFFFF_FFFF;

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn u64_at(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

/// Seconds since 1601, from the Windows date in units of 100 ns.
pub fn seconds(filetime: u64) -> u64 {
    filetime / 10_000_000
}

/// NTFS swaps the last two bytes of every 512 for a marker, to notice an interrupted write. Puts the original bytes back in place, or returns `false` if the record is incomplete.
pub fn restore_sectors(record: &mut [u8]) -> bool {
    let inner = |record: &mut [u8]| -> Option<()> {
        if record.get(..4)? != b"FILE" {
            return None;
        }
        let at = u16_at(record, 4)? as usize;
        let count = u16_at(record, 6)? as usize;
        let marker = u16_at(record, at)?;
        for sector in 1..count {
            let end = sector * 512;
            if u16_at(record, end - 2)? != marker {
                return None;
            }
            let saved = u16_at(record, at + sector * 2)?;
            record[end - 2..end].copy_from_slice(&saved.to_le_bytes());
        }
        Some(())
    };
    inner(record).is_some()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Run {
    /// `None` is a sparse run, with no place on disk.
    pub cluster: Option<u64>,
    pub clusters: u64,
}

/// List of the runs of the disk occupied by an attribute.
pub fn runs(list: &[u8]) -> Option<Vec<Run>> {
    let mut out = Vec::new();
    let mut at = 0;
    let mut cluster = 0i64;
    loop {
        let header = *list.get(at)?;
        at += 1;
        if header == 0 {
            return Some(out);
        }
        let (len_size, offset_size) = (header as usize & 15, header as usize >> 4);
        if len_size == 0 || len_size > 8 || offset_size > 8 {
            return None;
        }
        let read = |at: usize, size: usize| -> Option<i64> {
            let bytes = list.get(at..at + size)?;
            let sign = if bytes.last()? & 0x80 != 0 { 0xFF } else { 0 };
            let mut full = [sign; 8];
            full[..size].copy_from_slice(bytes);
            Some(i64::from_le_bytes(full))
        };
        let clusters = u64::try_from(read(at, len_size)?).ok()?;
        at += len_size;
        let start = if offset_size == 0 {
            None
        } else {
            cluster = cluster.checked_add(read(at, offset_size)?)?;
            at += offset_size;
            Some(u64::try_from(cluster).ok()?)
        };
        out.push(Run {
            cluster: start,
            clusters,
        });
    }
}

/// A name of the file. Hard links have several, each in its own folder.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Link<'a> {
    pub parent: u64,
    /// UTF-16LE, as on disk.
    pub name: &'a [u8],
}

#[derive(Default, Debug)]
pub struct Record<'a> {
    pub is_dir: bool,
    /// How many times the record has been reused. Tells the current file apart from a deleted one that had the same number.
    pub sequence: u16,
    /// Main record, when this one is only a continuation.
    pub base: Option<u64>,
    pub modified: Option<u64>,
    pub created: Option<u64>,
    pub accessed: Option<u64>,
    /// Without the one that says it is a folder, which here is in `is_dir`.
    pub attributes: u32,
    /// The number of its permissions on this volume. Zero if they are written in the record itself, as before Windows 2000.
    pub guard: u32,
    pub size: Option<u64>,
    pub links: Vec<Link<'a>>,
    pub list: Option<List<'a>>,
}

/// List of the records that continue this one, used when the attributes do not fit in a single one.
#[derive(Debug)]
pub enum List<'a> {
    Here(&'a [u8]),
    OnDisk { runs: Vec<Run>, size: u64 },
}

struct Attribute<'a> {
    kind: u32,
    bytes: &'a [u8],
}

impl<'a> Attribute<'a> {
    fn is_unnamed(&self) -> bool {
        self.bytes.get(9) == Some(&0)
    }

    fn on_disk(&self) -> bool {
        self.bytes.get(8) != Some(&0)
    }

    fn value(&self) -> Option<&'a [u8]> {
        let len = u32_at(self.bytes, 0x10)? as usize;
        let at = u16_at(self.bytes, 0x14)? as usize;
        self.bytes.get(at..at.checked_add(len)?)
    }

    fn first_cluster(&self) -> Option<u64> {
        u64_at(self.bytes, 0x10)
    }

    fn real_size(&self) -> Option<u64> {
        u64_at(self.bytes, 0x30)
    }

    fn run_list(&self) -> Option<&'a [u8]> {
        self.bytes.get(u16_at(self.bytes, 0x20)? as usize..)
    }
}

fn attributes(record: &[u8]) -> impl Iterator<Item = Attribute<'_>> {
    let used = u32_at(record, 0x18)
        .map_or(0, |n| n as usize)
        .min(record.len());
    let mut at = u16_at(record, 0x14).map_or(used, |n| n as usize);
    std::iter::from_fn(move || {
        let rest = record.get(at..used)?;
        let kind = u32_at(rest, 0)?;
        let len = u32_at(rest, 4)? as usize;
        if kind == END || len < 0x18 {
            return None;
        }
        at += len;
        Some(Attribute {
            kind,
            bytes: rest.get(..len)?,
        })
    })
}

impl<'a> Record<'a> {
    /// `None` for a free or unreadable record. Expects the sectors already restored.
    pub fn parse(record: &'a [u8]) -> Option<Self> {
        if record.get(..4)? != b"FILE" {
            return None;
        }
        let flags = u16_at(record, 0x16)?;
        if flags & 1 == 0 {
            return None;
        }
        let base = u64_at(record, 0x20)? & RECORD_MASK;
        let mut out = Record {
            is_dir: flags & 2 != 0,
            sequence: u16_at(record, 0x10)?,
            base: (base != 0).then_some(base),
            ..Default::default()
        };
        for attribute in attributes(record) {
            out.read(&attribute);
        }
        Some(out)
    }

    fn read(&mut self, attribute: &Attribute<'a>) -> Option<()> {
        match attribute.kind {
            STANDARD_INFORMATION => {
                let value = attribute.value()?;
                self.created = u64_at(value, 0);
                self.modified = u64_at(value, 8);
                self.accessed = u64_at(value, 24);
                self.attributes = u32_at(value, 32)? & KEPT;
                self.guard = u32_at(value, 0x34).unwrap_or(0);
            }
            ATTRIBUTE_LIST => {
                self.list = Some(if attribute.on_disk() {
                    List::OnDisk {
                        runs: runs(attribute.run_list()?)?,
                        size: attribute.real_size()?,
                    }
                } else {
                    List::Here(attribute.value()?)
                });
            }
            FILE_NAME => {
                let value = attribute.value()?;
                if *value.get(0x41)? != NAMESPACE_DOS {
                    let len = *value.get(0x40)? as usize * 2;
                    self.links.push(Link {
                        parent: u64_at(value, 0)? & RECORD_MASK,
                        name: value.get(0x42..0x42 + len)?,
                    });
                }
            }
            DATA if attribute.is_unnamed() => {
                if !attribute.on_disk() {
                    self.size = Some(attribute.value()?.len() as u64);
                } else if attribute.first_cluster()? == 0 {
                    // Only the first piece carries the size; the following ones repeat the field with garbage.
                    self.size = Some(attribute.real_size()?);
                }
            }
            _ => {}
        }
        Some(())
    }
}

impl Record<'_> {
    /// What this record says about the file. The size may be in one of those that continue it.
    pub fn data(&self) -> Data {
        let time = |time: Option<u64>| short_time(seconds(time.unwrap_or(0)));
        // Only what a folder lets be seen matters. Without the number, each one has to be asked about by itself.
        let guard = if self.is_dir { self.guard } else { 0 };
        let is_alone = self.is_dir && guard == 0;
        Data {
            size: self.size.unwrap_or(0),
            modified: time(self.modified),
            created: time(self.created),
            accessed: time(self.accessed),
            seen: 0,
            attributes: self.attributes | if is_alone { SHUT } else { 0 },
            guard,
        }
    }
}

/// Runs of the unnamed content of this record, with the position where each piece starts.
pub fn data_runs(record: &[u8]) -> Vec<(u64, Vec<Run>)> {
    attributes(record)
        .filter(|a| a.kind == DATA && a.is_unnamed() && a.on_disk())
        .filter_map(|a| Some((a.first_cluster()?, runs(a.run_list()?)?)))
        .collect()
}

/// Records cited in an attribute list, without repeating neighbors.
pub fn listed_records(list: &[u8]) -> Vec<u64> {
    let mut out = Vec::new();
    let mut at = 0;
    while let (Some(len), Some(record)) = (u16_at(list, at + 4), u64_at(list, at + 0x10)) {
        if len < 0x1A {
            break;
        }
        let record = record & RECORD_MASK;
        if !out.contains(&record) {
            out.push(record);
        }
        at += len as usize;
    }
    out
}

/// Builds records in the on-disk format, for the tests.
#[cfg(test)]
pub mod fake {
    pub struct Builder {
        bytes: Vec<u8>,
    }

    impl Builder {
        pub fn new(is_dir: bool, base: u64) -> Self {
            let mut bytes = vec![0u8; 0x38];
            bytes[..4].copy_from_slice(b"FILE");
            bytes[4..6].copy_from_slice(&0x30u16.to_le_bytes());
            bytes[6..8].copy_from_slice(&3u16.to_le_bytes());
            bytes[0x14..0x16].copy_from_slice(&0x38u16.to_le_bytes());
            bytes[0x16] = if is_dir { 3 } else { 1 };
            bytes[0x20..0x28].copy_from_slice(&base.to_le_bytes());
            Self { bytes }
        }

        pub fn sequence(mut self, sequence: u16) -> Self {
            self.bytes[0x10..0x12].copy_from_slice(&sequence.to_le_bytes());
            self
        }

        fn attribute(mut self, kind: u32, on_disk: bool, body: &[u8]) -> Self {
            let len = (body.len() + 0x10).next_multiple_of(8);
            let start = self.bytes.len();
            self.bytes.extend(kind.to_le_bytes());
            self.bytes.extend((len as u32).to_le_bytes());
            self.bytes.push(on_disk as u8);
            self.bytes.extend([0; 7]);
            self.bytes.extend(body);
            self.bytes.resize(start + len, 0);
            self
        }

        fn resident(self, kind: u32, value: &[u8]) -> Self {
            let mut body = Vec::new();
            body.extend((value.len() as u32).to_le_bytes());
            body.extend(0x18u16.to_le_bytes());
            body.extend([0; 2]);
            body.extend(value);
            self.attribute(kind, false, &body)
        }

        pub fn modified(self, filetime: u64) -> Self {
            self.about([0, filetime, 0], 0)
        }

        /// Creation, modification and last access, and the attributes.
        pub fn about(self, times: [u64; 3], attributes: u32) -> Self {
            self.guarded(times, attributes, None)
        }

        /// The same with the number of the permissions, which only the longer form has.
        pub fn guarded(self, times: [u64; 3], attributes: u32, guard: Option<u32>) -> Self {
            let mut value = vec![0u8; if guard.is_some() { 0x48 } else { 0x30 }];
            for (at, time) in [0, 8, 24].into_iter().zip(times) {
                value[at..at + 8].copy_from_slice(&time.to_le_bytes());
            }
            value[32..36].copy_from_slice(&attributes.to_le_bytes());
            if let Some(guard) = guard {
                value[0x34..0x38].copy_from_slice(&guard.to_le_bytes());
            }
            self.resident(super::STANDARD_INFORMATION, &value)
        }

        pub fn link(self, parent: u64, name: &str, namespace: u8) -> Self {
            let units: Vec<u16> = name.encode_utf16().collect();
            let mut value = vec![0u8; 0x42];
            // The reuse counter in the high bits has to be ignored when reading.
            value[..8].copy_from_slice(&(parent | 7 << 48).to_le_bytes());
            value[0x40] = units.len() as u8;
            value[0x41] = namespace;
            value.extend(units.iter().flat_map(|u| u.to_le_bytes()));
            self.resident(super::FILE_NAME, &value)
        }

        pub fn small_data(self, len: usize) -> Self {
            self.resident(super::DATA, &vec![0xAA; len])
        }

        pub fn big_data(self, first_cluster: u64, size: u64, run_list: &[u8]) -> Self {
            let mut body = vec![0u8; 0x30];
            body[..8].copy_from_slice(&first_cluster.to_le_bytes());
            body[0x10..0x12].copy_from_slice(&0x40u16.to_le_bytes());
            body[0x20..0x28].copy_from_slice(&size.to_le_bytes());
            body.extend(run_list);
            self.attribute(super::DATA, true, &body)
        }

        pub fn list(self, records: &[u64]) -> Self {
            let mut value = Vec::new();
            for record in records {
                let mut entry = [0u8; 0x20];
                entry[4..6].copy_from_slice(&0x20u16.to_le_bytes());
                entry[0x10..0x18].copy_from_slice(&(record | 3 << 48).to_le_bytes());
                value.extend(entry);
            }
            self.resident(super::ATTRIBUTE_LIST, &value)
        }

        /// Closes the record at 1024 bytes, with the sectors protected as on disk.
        pub fn on_disk(mut self) -> Vec<u8> {
            self.bytes.extend(super::END.to_le_bytes());
            let used = self.bytes.len() as u32 + 4;
            self.bytes[0x18..0x1C].copy_from_slice(&used.to_le_bytes());
            assert!(self.bytes.len() < 1022, "test record too large");
            self.bytes.resize(1024, 0);
            self.bytes[0x30..0x32].copy_from_slice(&[0x55, 0x66]);
            for sector in 1..3 {
                let end = sector * 512;
                let saved = [self.bytes[end - 2], self.bytes[end - 1]];
                self.bytes[0x30 + sector * 2..][..2].copy_from_slice(&saved);
                self.bytes[end - 2..end].copy_from_slice(&[0x55, 0x66]);
            }
            self.bytes
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::Builder;
    use super::*;
    use crate::build::EPOCH;

    fn name(link: &Link) -> String {
        let mut out = Vec::new();
        crate::fold::utf16le_into(link.name, &mut out);
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn reads_ordinary_file_and_drops_the_dos_name() {
        let mut raw = Builder::new(false, 0)
            .modified(1234)
            .link(40, "RELATR~1.TXT", 2)
            .link(40, "Relatório final.txt", 1)
            .small_data(77)
            .on_disk();
        assert!(restore_sectors(&mut raw));
        let r = Record::parse(&raw).unwrap();
        assert!(!r.is_dir && r.base.is_none());
        assert_eq!((r.modified, r.size), (Some(1234), Some(77)));
        assert_eq!(r.links.len(), 1);
        assert_eq!(
            (r.links[0].parent, name(&r.links[0]).as_str()),
            (40, "Relatório final.txt")
        );
    }

    /// Only a folder keeps anyone from seeing something, and the one that doesn't have the number has to be asked about by itself.
    #[test]
    fn folder_says_which_permissions_it_has() {
        for (is_dir, guard, wanted) in [
            (true, Some(700), (0x2, 700)),
            (true, Some(0), (0x2 | SHUT, 0)),
            (true, None, (0x2 | SHUT, 0)),
            (false, Some(700), (0x2, 0)),
            (false, None, (0x2, 0)),
        ] {
            let mut raw = Builder::new(is_dir, 0)
                .guarded([0; 3], 0x2, guard)
                .on_disk();
            restore_sectors(&mut raw);
            let data = Record::parse(&raw).unwrap().data();
            assert_eq!((data.attributes, data.guard), wanted, "{is_dir} {guard:?}");
        }
    }

    #[test]
    fn dates_and_attributes_come_from_the_record() {
        let at = |seconds: u64| (seconds + EPOCH) * 10_000_000 + 1;
        // The high bit is one of those only NTFS uses, and `0x20` says the file has changed since the last backup.
        let mut raw = Builder::new(false, 0)
            .about([at(5), at(7), at(9)], 0x1000_0023)
            .small_data(3)
            .on_disk();
        restore_sectors(&mut raw);
        let wanted = Data {
            size: 3,
            modified: 7,
            created: 5,
            accessed: 9,
            seen: 0,
            attributes: 0x23,
            guard: 0,
        };
        assert_eq!(Record::parse(&raw).unwrap().data(), wanted);
        let mut raw = Builder::new(false, 0).on_disk();
        restore_sectors(&mut raw);
        assert_eq!(Record::parse(&raw).unwrap().data(), Data::default());
    }

    #[test]
    fn hard_links_become_several_names() {
        let mut raw = Builder::new(false, 0)
            .link(40, "a", 0)
            .link(41, "b", 3)
            .on_disk();
        restore_sectors(&mut raw);
        let r = Record::parse(&raw).unwrap();
        assert_eq!(
            r.links.iter().map(|l| l.parent).collect::<Vec<_>>(),
            [40, 41]
        );
    }

    #[test]
    fn size_comes_only_from_the_first_piece() {
        let big = 5_000_000_000;
        let mut first = Builder::new(false, 0).big_data(0, big, &[0]).on_disk();
        let mut later = Builder::new(false, 90).big_data(16, 999, &[0]).on_disk();
        restore_sectors(&mut first);
        restore_sectors(&mut later);
        assert_eq!(Record::parse(&first).unwrap().size, Some(big));
        let later = Record::parse(&later).unwrap();
        assert_eq!((later.size, later.base), (None, Some(90)));
    }

    #[test]
    fn free_or_torn_record_is_ignored() {
        let mut free = Builder::new(false, 0).link(5, "x", 1).on_disk();
        free[0x16] = 0;
        restore_sectors(&mut free);
        assert!(Record::parse(&free).is_none());

        let mut torn = Builder::new(false, 0).on_disk();
        torn[510] = 0;
        assert!(!restore_sectors(&mut torn));
        assert!(!restore_sectors(&mut [0u8; 1024]));
    }

    #[test]
    fn corrupted_record_never_hangs() {
        let good = Builder::new(false, 0)
            .modified(1)
            .link(5, "nome.txt", 1)
            .big_data(0, 10, &[0x11, 1, 2, 0])
            .list(&[7, 8])
            .on_disk();
        for at in 0..400 {
            for value in [0u8, 1, 0x7F, 0xFF] {
                let mut raw = good.clone();
                raw[at] = value;
                restore_sectors(&mut raw);
                Record::parse(&raw);
                data_runs(&raw);
            }
        }
    }

    #[test]
    fn runs_with_backward_jump_and_sparse() {
        let list = [0x21, 0x10, 0x00, 0x01, 0x11, 0x08, 0xF0, 0x01, 0x04, 0x00];
        assert_eq!(
            runs(&list).unwrap(),
            [
                Run {
                    cluster: Some(256),
                    clusters: 16
                },
                Run {
                    cluster: Some(240),
                    clusters: 8
                },
                Run {
                    cluster: None,
                    clusters: 4
                },
            ]
        );
        assert!(runs(&[0x21, 0x10]).is_none());
        assert!(
            runs(&[0x11, 0x01, 0xFF, 0x00]).is_none(),
            "negative cluster"
        );
    }

    #[test]
    fn continuation_list() {
        let mut raw = Builder::new(false, 0).list(&[90, 90, 91]).on_disk();
        restore_sectors(&mut raw);
        let r = Record::parse(&raw).unwrap();
        let Some(List::Here(list)) = r.list else {
            panic!("the list should be in the record")
        };
        assert_eq!(listed_records(list), [90, 91]);
    }

    #[test]
    fn date_in_seconds() {
        assert_eq!(seconds(133_000_000_000_000_000), 13_300_000_000);
    }
}
