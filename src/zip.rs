//! Enough of ZIP to read the text of a Word, Excel, PowerPoint or LibreOffice document, which inside are ZIP files with XML pages.
//!
//! This Windows brings no reader for them, and using another program's would be running outside code on anyone's file. Here everything passes through in small pieces: a file made to grow without end when opened doesn't take up memory.

use std::io::{self, Read, Seek, SeekFrom};

/// The end of the file is searched for in this much of it, because there may be a comment after.
const TAIL: u64 = 66_000;
/// Parts of a document, and how much their index can take.
const MAX_PARTS: usize = 20_000;
const MAX_INDEX: u64 = 16 << 20;
/// How much a part can have once opened.
const MAX_SIZE: u64 = 1 << 30;

pub struct Part {
    pub name: String,
    method: u16,
    packed: u64,
    at: u64,
}

fn u16_at(raw: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(raw.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(raw: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(raw.get(at..at + 4)?.try_into().ok()?))
}

fn broken() -> io::Error {
    io::ErrorKind::InvalidData.into()
}

/// What is inside the file.
pub fn parts(file: &mut (impl Read + Seek)) -> io::Result<Vec<Part>> {
    let len = file.seek(SeekFrom::End(0))?;
    file.seek(SeekFrom::Start(len.saturating_sub(TAIL)))?;
    let mut tail = Vec::new();
    file.take(TAIL).read_to_end(&mut tail)?;
    let end = memchr::memmem::rfind(&tail, b"PK\x05\x06").ok_or_else(broken)?;
    let find = || Some((u32_at(&tail, end + 12)?, u32_at(&tail, end + 16)?));
    let (size, start) = find().ok_or_else(broken)?;
    if u64::from(size) > MAX_INDEX.min(len) {
        return Err(broken());
    }
    file.seek(SeekFrom::Start(start.into()))?;
    let mut index = Vec::new();
    file.take(size.into()).read_to_end(&mut index)?;
    let mut out = Vec::new();
    let mut at = 0;
    while out.len() < MAX_PARTS && index.get(at..at + 4) == Some(b"PK\x01\x02") {
        let read = || {
            let number = |place| u16_at(&index, at + place).map(usize::from);
            let (name, extra, note) = (number(28)?, number(30)?, number(32)?);
            let part = Part {
                method: u16_at(&index, at + 10)?,
                packed: u32_at(&index, at + 20)?.into(),
                at: u32_at(&index, at + 42)?.into(),
                name: String::from_utf8_lossy(index.get(at + 46..at + 46 + name)?).into_owned(),
            };
            Some((part, 46 + name + extra + note))
        };
        let (part, size) = read().ok_or_else(broken)?;
        out.push(part);
        at += size;
    }
    Ok(out)
}

/// Opens a part and hands over the contents in pieces. `see` returns whether to continue.
pub fn open(
    file: &mut (impl Read + Seek),
    part: &Part,
    mut see: impl FnMut(&[u8]) -> bool,
) -> io::Result<()> {
    file.seek(SeekFrom::Start(part.at))?;
    let mut head = [0; 30];
    file.read_exact(&mut head)?;
    let skip = |at| u16_at(&head, at).map_or(0, i64::from);
    if !head.starts_with(b"PK\x03\x04") {
        return Err(broken());
    }
    file.seek(SeekFrom::Current(skip(26) + skip(28)))?;
    let mut from = file.take(part.packed);
    match part.method {
        0 => {
            let mut piece = vec![0; FLUSH];
            loop {
                match from.read(&mut piece)? {
                    0 => return Ok(()),
                    n if !see(&piece[..n]) => return Ok(()),
                    _ => {}
                }
            }
        }
        8 => inflate(&mut from, see),
        _ => Err(io::ErrorKind::Unsupported.into()),
    }
}

/// How far back a repeat can look, and how often what was opened is handed over.
const WINDOW: usize = 32 << 10;
const FLUSH: usize = 64 << 10;

/// The bits in the order of the format, from the lowest to the highest of each byte.
struct Bits<'a, R> {
    from: &'a mut R,
    piece: Vec<u8>,
    at: usize,
    held: u64,
    count: u32,
    /// How many zeros were made up after the end. A short code at the end of the file is read with slack.
    extra: u32,
}

impl<R: Read> Bits<'_, R> {
    /// Guarantees `want` bits at hand, up to 32.
    fn fill(&mut self, want: u32) -> io::Result<()> {
        while self.count < want {
            if self.at == self.piece.len() {
                self.piece.resize(16 << 10, 0);
                let n = self.from.read(&mut self.piece)?;
                self.piece.truncate(n);
                self.at = 0;
            }
            let byte = match self.piece.get(self.at) {
                Some(byte) => *byte,
                None => {
                    self.extra += 8;
                    if self.extra > 64 {
                        return Err(io::ErrorKind::UnexpectedEof.into());
                    }
                    0
                }
            };
            self.at += (self.at < self.piece.len()) as usize;
            self.held |= u64::from(byte) << self.count;
            self.count += 8;
        }
        Ok(())
    }

    fn drop(&mut self, n: u32) {
        self.held >>= n;
        self.count -= n;
    }

    fn take(&mut self, n: u32) -> io::Result<usize> {
        self.fill(n)?;
        let out = self.held & ((1 << n) - 1);
        self.drop(n);
        Ok(out as usize)
    }
}

const LONGEST: usize = 15;
/// Codes up to this length are found in a single lookup.
const QUICK: usize = 9;

/// A code table: how many there are of each length and what each one means.
struct Codes {
    quick: Vec<(u16, u8)>,
    counts: [u16; LONGEST + 1],
    meanings: Vec<u16>,
}

impl Codes {
    fn new(lengths: &[u8]) -> io::Result<Self> {
        let mut counts = [0u16; LONGEST + 1];
        for len in lengths {
            counts[usize::from(*len)] += 1;
        }
        counts[0] = 0;
        let mut left = 1i32;
        let mut starts = [0usize; LONGEST + 2];
        for len in 1..=LONGEST {
            left = left * 2 - i32::from(counts[len]);
            if left < 0 {
                return Err(broken());
            }
            starts[len + 1] = starts[len] + usize::from(counts[len]);
        }
        let mut meanings = vec![0; lengths.len()];
        for (meaning, len) in lengths.iter().enumerate().filter(|(_, len)| **len > 0) {
            let start = &mut starts[usize::from(*len)];
            meanings[*start] = meaning as u16;
            *start += 1;
        }
        let mut quick = vec![(0, 0); 1 << QUICK];
        let (mut code, mut at) = (0usize, 0);
        for (len, count) in counts.iter().enumerate().take(QUICK + 1).skip(1) {
            for _ in 0..*count {
                let turned = code.reverse_bits() >> (usize::BITS as usize - len);
                for place in (turned..1 << QUICK).step_by(1 << len) {
                    quick[place] = (meanings[at], len as u8);
                }
                (code, at) = (code + 1, at + 1);
            }
            code <<= 1;
        }
        Ok(Self {
            quick,
            counts,
            meanings,
        })
    }

    fn next(&self, bits: &mut Bits<impl Read>) -> io::Result<usize> {
        bits.fill(LONGEST as u32)?;
        let (meaning, len) = self.quick[bits.held as usize & ((1 << QUICK) - 1)];
        if len > 0 {
            bits.drop(len.into());
            return Ok(meaning.into());
        }
        let (mut code, mut first, mut index) = (0usize, 0usize, 0usize);
        for len in 1..=LONGEST {
            code |= (bits.held >> (len - 1) & 1) as usize;
            let count = usize::from(self.counts[len]);
            if code < first + count {
                bits.drop(len as u32);
                return Ok(self.meanings[index + code - first].into());
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err(broken())
    }
}

const LENGTHS: [(u16, u8); 29] = [
    (3, 0),
    (4, 0),
    (5, 0),
    (6, 0),
    (7, 0),
    (8, 0),
    (9, 0),
    (10, 0),
    (11, 1),
    (13, 1),
    (15, 1),
    (17, 1),
    (19, 2),
    (23, 2),
    (27, 2),
    (31, 2),
    (35, 3),
    (43, 3),
    (51, 3),
    (59, 3),
    (67, 4),
    (83, 4),
    (99, 4),
    (115, 4),
    (131, 5),
    (163, 5),
    (195, 5),
    (227, 5),
    (258, 0),
];
const DISTANCES: [(u16, u8); 30] = [
    (1, 0),
    (2, 0),
    (3, 0),
    (4, 0),
    (5, 1),
    (7, 1),
    (9, 2),
    (13, 2),
    (17, 3),
    (25, 3),
    (33, 4),
    (49, 4),
    (65, 5),
    (97, 5),
    (129, 6),
    (193, 6),
    (257, 7),
    (385, 7),
    (513, 8),
    (769, 8),
    (1025, 9),
    (1537, 9),
    (2049, 10),
    (3073, 10),
    (4097, 11),
    (6145, 11),
    (8193, 12),
    (12289, 12),
    (16385, 13),
    (24577, 13),
];

/// The two tables of a block that brings its own.
fn read_codes(bits: &mut Bits<impl Read>) -> io::Result<(Codes, Codes)> {
    const ORDER: [usize; 19] = [
        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];
    let (words, places) = (bits.take(5)? + 257, bits.take(5)? + 1);
    let count = bits.take(4)? + 4;
    let mut lengths = [0u8; 19];
    for at in &ORDER[..count] {
        lengths[*at] = bits.take(3)? as u8;
    }
    let short = Codes::new(&lengths)?;
    let mut all = Vec::with_capacity(words + places);
    while all.len() < words + places {
        let (value, times) = match short.next(bits)? {
            len @ 0..16 => (len as u8, 1),
            16 => (*all.last().ok_or_else(broken)?, bits.take(2)? + 3),
            17 => (0, bits.take(3)? + 3),
            _ => (0, bits.take(7)? + 11),
        };
        all.resize(all.len() + times, value);
    }
    if all.len() > words + places {
        return Err(broken());
    }
    Ok((Codes::new(&all[..words])?, Codes::new(&all[words..])?))
}

/// Undoes the compression, without keeping more than the repeats need to see.
fn inflate(from: &mut impl Read, mut see: impl FnMut(&[u8]) -> bool) -> io::Result<()> {
    let mut bits = Bits {
        from,
        piece: Vec::new(),
        at: 0,
        held: 0,
        count: 0,
        extra: 0,
    };
    let mut out: Vec<u8> = Vec::with_capacity(WINDOW + FLUSH * 2);
    // How much of `out` has already been handed over, and how much has already passed through here.
    let (mut given, mut total) = (0, 0u64);
    loop {
        let is_last = bits.take(1)? == 1;
        let codes = match bits.take(2)? {
            0 => {
                bits.drop(bits.count % 8);
                let (len, check) = (bits.take(16)?, bits.take(16)?);
                if len != !check & 0xFFFF {
                    return Err(broken());
                }
                for _ in 0..len {
                    out.push(bits.take(8)? as u8);
                }
                None
            }
            1 => {
                let mut words = [8u8; 288];
                words[144..256].fill(9);
                words[256..280].fill(7);
                Some((Codes::new(&words)?, Codes::new(&[5; 30])?))
            }
            2 => Some(read_codes(&mut bits)?),
            _ => return Err(broken()),
        };
        while let Some((words, places)) = &codes {
            match words.next(&mut bits)? {
                byte @ 0..256 => out.push(byte as u8),
                256 => break,
                word => {
                    let (len, more) = *LENGTHS.get(word - 257).ok_or_else(broken)?;
                    let len = usize::from(len) + bits.take(more.into())?;
                    let place = places.next(&mut bits)?;
                    let (back, more) = *DISTANCES.get(place).ok_or_else(broken)?;
                    let back = usize::from(back) + bits.take(more.into())?;
                    let start = out.len().checked_sub(back).ok_or_else(broken)?;
                    for at in start..start + len {
                        out.push(out[at]);
                    }
                }
            }
            if out.len() - given >= FLUSH {
                total += (out.len() - given) as u64;
                if !see(&out[given..]) || total > MAX_SIZE {
                    return Ok(());
                }
                out.drain(..out.len() - WINDOW);
                given = out.len();
            }
        }
        if is_last {
            see(&out[given..]);
            return Ok(());
        }
        if out.len() - given >= FLUSH {
            if !see(&out[given..]) {
                return Ok(());
            }
            out.drain(..out.len() - WINDOW);
            given = out.len();
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A ZIP with these parts. The compression is PowerShell's own in the files of `tests`; here they go whole.
    pub fn stored(parts: &[(&str, &[u8])]) -> Vec<u8> {
        let (mut out, mut index) = (Vec::new(), Vec::new());
        for (name, data) in parts {
            let at = out.len() as u32;
            let sizes = [data.len() as u32; 2].map(u32::to_le_bytes).concat();
            let name_len = (name.len() as u16).to_le_bytes();
            out.extend(b"PK\x03\x04\x14\0\0\0\0\0\0\0\0\0\0\0\0\0");
            out.extend(&sizes);
            out.extend(name_len);
            out.extend([0; 2]);
            out.extend(name.as_bytes());
            out.extend(*data);
            index.extend(b"PK\x01\x02\x14\0\x14\0\0\0\0\0\0\0\0\0\0\0\0\0");
            index.extend(&sizes);
            index.extend(name_len);
            index.extend([0; 12]);
            index.extend(at.to_le_bytes());
            index.extend(name.as_bytes());
        }
        let start = out.len() as u32;
        out.extend(&index);
        out.extend(b"PK\x05\x06\0\0\0\0");
        out.extend([parts.len() as u16; 2].map(u16::to_le_bytes).concat());
        out.extend((index.len() as u32).to_le_bytes());
        out.extend(start.to_le_bytes());
        out.extend([0; 2]);
        out
    }

    fn all(raw: &[u8]) -> io::Result<Vec<u8>> {
        let mut out = Vec::new();
        inflate(&mut &raw[..], |piece| {
            out.extend(piece);
            true
        })?;
        Ok(out)
    }

    #[test]
    fn each_block_type_comes_back_as_it_was() {
        // The three made by the .NET compressor: uncompressed, with the fixed table and with the block's own.
        let plain = b"\x01\x05\0\xFA\xFFsnout";
        assert_eq!(all(plain).unwrap(), b"snout");
        let fixed = b"\x2B\xCE\xCB\x2F\x2D\x29\x46\x25\x00";
        assert_eq!(all(fixed).unwrap(), b"snoutsnoutsnoutsnout");
        let (packed, wanted) = (
            include_bytes!("../tests/repeated.deflate"),
            (0..8000).map(|n| format!("linha {n} de {}\n", n * n)),
        );
        assert_eq!(all(packed).unwrap(), wanted.collect::<String>().as_bytes());
    }

    #[test]
    fn damaged_file_errors_and_does_not_hang() {
        let packed = include_bytes!("../tests/repeated.deflate");
        for at in (0..2000).step_by(7) {
            let mut bad = packed[..4000].to_vec();
            bad[at] ^= 0x5A;
            _ = all(&bad);
        }
        assert!(all(&packed[..packed.len() / 2]).is_err());
        assert!(all(b"").is_err());
        let good = stored(&[("a.xml", b"oi"), ("pasta/b.xml", b"")]);
        for at in 0..good.len() {
            let mut bad = good.clone();
            bad[at] ^= 0xFF;
            for raw in [&bad[..], &good[..at]] {
                let mut file = io::Cursor::new(raw);
                let Ok(found) = parts(&mut file) else {
                    continue;
                };
                for part in found {
                    _ = open(&mut file, &part, |_| true);
                }
            }
        }
    }

    #[test]
    fn parts_are_found_even_with_a_comment_at_the_end() {
        let mut raw = stored(&[("a.xml", b"primeira"), ("pasta/b.xml", b"segunda")]);
        raw.extend(b"um comentario");
        let mut file = io::Cursor::new(raw);
        let found = parts(&mut file).unwrap();
        let names: Vec<&str> = found.iter().map(|part| part.name.as_str()).collect();
        assert_eq!(names, ["a.xml", "pasta/b.xml"]);
        let mut text: Vec<u8> = Vec::new();
        open(&mut file, &found[1], |piece| {
            text.extend(piece);
            true
        })
        .unwrap();
        assert_eq!(text, b"segunda");
    }
}
