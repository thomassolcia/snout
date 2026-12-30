//! Table of names without repetition, in alphabetical order and with the common prefix compressed.
//!
//! The names go in blocks of 16. The first of each block is stored whole and the others only keep how many bytes they repeat from the previous one and what changes. This way one can jump straight to any block and read at most 16 names to find one.

use crate::fold::{cmp_names, folded};
use std::cmp::Ordering;
use std::ops::Range;

pub const BLOCK: usize = 16;

#[derive(Clone, Copy)]
pub struct Names<'a> {
    pub len: usize,
    pub bytes: &'a [u8],
    pub blocks: &'a [u32],
}

fn read_len(bytes: &[u8], at: &mut usize) -> usize {
    let mut value = 0;
    let mut shift = 0;
    loop {
        let b = bytes[*at];
        *at += 1;
        value |= (b as usize & 0x7F) << shift;
        if b < 0x80 {
            return value;
        }
        shift += 7;
    }
}

fn push_len(out: &mut Vec<u8>, mut value: usize) {
    while value >= 0x80 {
        out.push(value as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

impl<'a> Names<'a> {
    fn head(&self, block: usize) -> &'a [u8] {
        let mut at = self.blocks[block] as usize;
        let len = read_len(self.bytes, &mut at);
        &self.bytes[at..at + len]
    }

    /// Goes through the names of a block. The second argument is how many bytes at the start have not changed since the previous name.
    pub fn each_in_block(
        &self,
        block: usize,
        buf: &mut Vec<u8>,
        mut f: impl FnMut(usize, usize, &[u8]) -> bool,
    ) {
        let first = block * BLOCK;
        let mut at = self.blocks[block] as usize;
        buf.clear();
        for id in first..(first + BLOCK).min(self.len) {
            let shared = if id == first {
                0
            } else {
                read_len(self.bytes, &mut at)
            };
            let len = read_len(self.bytes, &mut at);
            buf.truncate(shared);
            buf.extend_from_slice(&self.bytes[at..at + len]);
            at += len;
            if !f(id, shared, buf) {
                return;
            }
        }
    }

    pub fn read(&self, id: usize, buf: &mut Vec<u8>) {
        self.each_in_block(id / BLOCK, buf, |at, _, _| at < id);
    }

    /// How many names come before `name` or are equal to it.
    pub fn upper(&self, name: &[u8]) -> usize {
        let (mut lo, mut hi) = (0, self.blocks.len());
        while lo < hi {
            let mid = (lo + hi) / 2;
            if cmp_names(self.head(mid), name) == Ordering::Greater {
                hi = mid;
            } else {
                lo = mid + 1;
            }
        }
        let Some(block) = lo.checked_sub(1) else {
            return 0;
        };
        let mut upper = block * BLOCK;
        self.each_in_block(block, &mut Vec::new(), |id, _, raw| {
            let before = cmp_names(raw, name) != Ordering::Greater;
            if before {
                upper = id + 1;
            }
            before
        });
        upper
    }

    /// Number of the name exactly equal to `name`.
    pub fn find(&self, name: &[u8]) -> Option<usize> {
        let id = self.upper(name).checked_sub(1)?;
        let mut raw = Vec::new();
        self.read(id, &mut raw);
        (raw == name).then_some(id)
    }

    /// The names that differ from `name` only in case and accents. In the index order they are neighbors.
    pub fn alike(&self, name: &[u8]) -> Range<usize> {
        let (wanted, mut raw) = (folded(name), Vec::new());
        let mut is_alike = |id: usize| {
            raw.clear();
            self.read(id, &mut raw);
            folded(&raw) == wanted
        };
        let (mut start, mut end) = (self.upper(name), self.upper(name));
        while start > 0 && is_alike(start - 1) {
            start -= 1;
        }
        while end < self.len && is_alike(end) {
            end += 1;
        }
        start..end
    }
}

#[derive(Default)]
pub struct NamesBuf {
    pub len: usize,
    pub bytes: Vec<u8>,
    pub blocks: Vec<u32>,
    last: Vec<u8>,
}

impl NamesBuf {
    /// The names have to arrive already in [`cmp_names`] order and without repetition.
    pub fn push(&mut self, name: &[u8]) {
        let mut shared = 0;
        if self.len.is_multiple_of(BLOCK) {
            self.blocks.push(self.bytes.len() as u32);
        } else {
            shared = self
                .last
                .iter()
                .zip(name)
                .take_while(|(a, b)| a == b)
                .count();
            push_len(&mut self.bytes, shared);
        }
        push_len(&mut self.bytes, name.len() - shared);
        self.bytes.extend_from_slice(&name[shared..]);
        self.last.truncate(shared);
        self.last.extend_from_slice(&name[shared..]);
        self.len += 1;
    }

    pub fn view(&self) -> Names<'_> {
        Names {
            len: self.len,
            bytes: &self.bytes,
            blocks: &self.blocks,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<Vec<u8>> {
        let mut names: Vec<Vec<u8>> = (0..500)
            .map(|i| format!("Arquivo número {:03} — cópia.txt", i * 7 % 500).into_bytes())
            .collect();
        names.extend([
            b"a".to_vec(),
            b"A".to_vec(),
            "x".repeat(700).into_bytes(),
            b"zz".to_vec(),
        ]);
        names.sort_by(|a, b| cmp_names(a, b));
        names
    }

    fn build(names: &[Vec<u8>]) -> NamesBuf {
        let mut buf = NamesBuf::default();
        names.iter().for_each(|n| buf.push(n));
        buf
    }

    #[test]
    fn finds_the_ones_that_differ_only_in_case() {
        let mut names = sample();
        // Near the start of a block, so the search has to go from one to the other.
        names.extend(["b", "B", "foto", "Foto", "FOTO", "fotos", "á"].map(|name| name.into()));
        names.sort_by(|a, b| cmp_names(a, b));
        let buf = build(&names);
        let view = buf.view();
        let alike = |name: &str| -> Vec<String> {
            let found = names[view.alike(name.as_bytes())].iter();
            found
                .map(|name| String::from_utf8(name.clone()).unwrap())
                .collect()
        };
        assert_eq!(alike("fOTO"), ["FOTO", "Foto", "foto"]);
        assert_eq!(alike("Foto"), ["FOTO", "Foto", "foto"]);
        assert_eq!(alike("a"), ["A", "a", "á"]);
        assert_eq!(alike("ARQUIVO NÚMERO 007 — CÓPIA.TXT").len(), 1);
        assert!(alike("fot").is_empty() && alike("zzz").is_empty());
        for name in &names {
            assert!(names[view.alike(name)].contains(name));
        }
    }

    #[test]
    fn reads_and_finds_each_name() {
        let names = sample();
        let buf = build(&names);
        let view = buf.view();
        let mut out = Vec::new();
        for (id, name) in names.iter().enumerate() {
            view.read(id, &mut out);
            assert_eq!(&out, name);
            assert_eq!(view.find(name), Some(id));
        }
    }

    #[test]
    fn does_not_find_what_does_not_exist() {
        let buf = build(&sample());
        for name in ["", "arquivo", "zzz", "ARQUIVO NÚMERO 001 — CÓPIA.TXT"] {
            assert_eq!(buf.view().find(name.as_bytes()), None, "{name}");
        }
        assert_eq!(NamesBuf::default().view().find(b"a"), None);
    }

    #[test]
    fn reported_prefix_really_equals_the_previous_name() {
        let buf = build(&sample());
        let mut last: Vec<u8> = Vec::new();
        for block in 0..buf.blocks.len() {
            buf.view()
                .each_in_block(block, &mut Vec::new(), |_, shared, raw| {
                    assert_eq!(&raw[..shared], &last[..shared]);
                    last = raw.to_vec();
                    true
                });
        }
    }

    #[test]
    fn compresses_similar_names() {
        let names = sample();
        let raw: usize = names.iter().map(Vec::len).sum();
        assert!(build(&names).bytes.len() * 3 < raw * 2);
    }
}
