//! Records of the USN Journal, the journal in which NTFS notes each change of the volume.

use crate::build::short_time;
use crate::fold::utf16le_into;
use crate::mft::{RECORD_MASK, seconds};

pub const DATA_OVERWRITE: u32 = 0x1;
pub const DATA_EXTEND: u32 = 0x2;
pub const DATA_TRUNCATION: u32 = 0x4;
pub const FILE_CREATE: u32 = 0x100;
pub const FILE_DELETE: u32 = 0x200;
pub const SECURITY_CHANGE: u32 = 0x800;
pub const RENAME_OLD_NAME: u32 = 0x1000;
pub const RENAME_NEW_NAME: u32 = 0x2000;
pub const BASIC_INFO_CHANGE: u32 = 0x8000;
pub const HARD_LINK_CHANGE: u32 = 0x1_0000;
pub const CLOSE: u32 = 0x8000_0000;

/// Compressing, encrypting and becoming or ceasing to be a link change the attributes.
const COMPRESSION_CHANGE: u32 = 0x2_0000;
const ENCRYPTION_CHANGE: u32 = 0x4_0000;
const REPARSE_POINT_CHANGE: u32 = 0x10_0000;

/// Reasons that change something stored in the index. Extended attributes and the rest are of no interest.
pub const RELEVANT: u32 = DATA_OVERWRITE
    | DATA_EXTEND
    | DATA_TRUNCATION
    | FILE_CREATE
    | FILE_DELETE
    | SECURITY_CHANGE
    | RENAME_OLD_NAME
    | RENAME_NEW_NAME
    | BASIC_INFO_CHANGE
    | HARD_LINK_CHANGE
    | COMPRESSION_CHANGE
    | ENCRYPTION_CHANGE
    | REPARSE_POINT_CHANGE;

/// Reasons that change the contents of the folder the file is in.
pub const ENTRY_CHANGE: u32 =
    FILE_CREATE | FILE_DELETE | RENAME_OLD_NAME | RENAME_NEW_NAME | HARD_LINK_CHANGE;

const ATTRIBUTE_DIRECTORY: u32 = 0x10;

#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub record: u32,
    pub sequence: u16,
    pub parent: u32,
    pub reason: u32,
    /// Seconds since 1970.
    pub time: u32,
    pub is_dir: bool,
    pub name: Vec<u8>,
}

impl Change {
    /// Only who can open it changed.
    pub fn is_guard(&self) -> bool {
        self.reason & SECURITY_CHANGE != 0 && self.reason & !(SECURITY_CHANGE | CLOSE) == 0
    }
}

/// Parses the records of a block read from the journal, already without the USN that comes in front. Stops at the first malformed record.
pub fn changes(block: &[u8]) -> Vec<Change> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some((change, len)) = block.get(at..).and_then(change) {
        out.extend(change);
        at += len;
    }
    out
}

fn change(b: &[u8]) -> Option<(Option<Change>, usize)> {
    let u16_at = |at: usize| Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?));
    let u32_at = |at: usize| Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?));
    let u64_at = |at: usize| Some(u64::from_le_bytes(b.get(at..at + 8)?.try_into().ok()?));
    let len = u32_at(0)? as usize;
    if len < 60 || len > b.len() {
        return None;
    }
    if u16_at(4)? != 2 {
        return Some((None, len));
    }
    let (name_len, name_at) = (u16_at(56)? as usize, u16_at(58)? as usize);
    let mut name = Vec::new();
    utf16le_into(b[..len].get(name_at..name_at + name_len)?, &mut name);
    let change = Change {
        record: u32::try_from(u64_at(8)? & RECORD_MASK).ok()?,
        sequence: u16_at(14)?,
        parent: u32::try_from(u64_at(16)? & RECORD_MASK).ok()?,
        reason: u32_at(40)?,
        time: short_time(seconds(u64_at(32)?)),
        is_dir: u32_at(52)? & ATTRIBUTE_DIRECTORY != 0,
        name,
    };
    Some((Some(change), len))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::EPOCH;

    fn raw(record: u64, name: &str, reason: u32, version: u16) -> Vec<u8> {
        let units: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let len = (60 + units.len()).next_multiple_of(8);
        let mut b = vec![0u8; len];
        b[..4].copy_from_slice(&(len as u32).to_le_bytes());
        b[4..6].copy_from_slice(&version.to_le_bytes());
        b[8..16].copy_from_slice(&(record | 9 << 48).to_le_bytes());
        b[16..24].copy_from_slice(&(5u64 | 5 << 48).to_le_bytes());
        b[32..40].copy_from_slice(&((EPOCH + record) * 10_000_000).to_le_bytes());
        b[40..44].copy_from_slice(&reason.to_le_bytes());
        b[52..56].copy_from_slice(&0x30u32.to_le_bytes());
        b[56..58].copy_from_slice(&(units.len() as u16).to_le_bytes());
        b[58..60].copy_from_slice(&60u16.to_le_bytes());
        b[60..60 + units.len()].copy_from_slice(&units);
        b
    }

    #[test]
    fn reads_records_in_sequence_and_skips_unknown_version() {
        let mut block = raw(40, "ação.txt", FILE_CREATE, 2);
        block.extend(raw(41, "another version", FILE_CREATE, 3));
        block.extend(raw(42, "b", FILE_DELETE | CLOSE, 2));
        let all = changes(&block);
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].name, "ação.txt".as_bytes());
        assert_eq!(
            (all[0].record, all[0].sequence, all[0].parent, all[0].is_dir),
            (40, 9, 5, true)
        );
        assert_eq!((all[1].record, all[1].reason), (42, FILE_DELETE | CLOSE));
        assert_eq!((all[0].time, all[1].time), (40, 42));
    }

    #[test]
    fn cut_or_corrupted_block_stops_without_hanging() {
        let mut block = raw(40, "a", FILE_CREATE, 2);
        let good = block.len();
        block.extend(raw(41, "nome comprido", FILE_CREATE, 2));
        block.truncate(good + 30);
        assert_eq!(changes(&block).len(), 1);
        for at in 0..good {
            let mut bad = raw(40, "a", FILE_CREATE, 2);
            bad[at] = 0xFF;
            changes(&bad);
        }
    }
}
