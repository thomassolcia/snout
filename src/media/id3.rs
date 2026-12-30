//! MP3: the tags of a song and how long it lasts.

use super::*;

/// The genres a number stands for, in the usual order.
#[rustfmt::skip]
const GENRES: [&str; 148] = [
    "Blues", "Classic Rock", "Country", "Dance", "Disco", "Funk", "Grunge", "Hip-Hop", "Jazz", "Metal",
    "New Age", "Oldies", "Other", "Pop", "R&B", "Rap", "Reggae", "Rock", "Techno", "Industrial",
    "Alternative", "Ska", "Death Metal", "Pranks", "Soundtrack", "Euro-Techno", "Ambient", "Trip-Hop", "Vocal", "Jazz+Funk",
    "Fusion", "Trance", "Classical", "Instrumental", "Acid", "House", "Game", "Sound Clip", "Gospel", "Noise",
    "AlternRock", "Bass", "Soul", "Punk", "Space", "Meditative", "Instrumental Pop", "Instrumental Rock", "Ethnic", "Gothic",
    "Darkwave", "Techno-Industrial", "Electronic", "Pop-Folk", "Eurodance", "Dream", "Southern Rock", "Comedy", "Cult", "Gangsta",
    "Top 40", "Christian Rap", "Pop/Funk", "Jungle", "Native American", "Cabaret", "New Wave", "Psychedelic", "Rave", "Showtunes",
    "Trailer", "Lo-Fi", "Tribal", "Acid Punk", "Acid Jazz", "Polka", "Retro", "Musical", "Rock & Roll", "Hard Rock",
    "Folk", "Folk-Rock", "National Folk", "Swing", "Fast Fusion", "Bebob", "Latin", "Revival", "Celtic", "Bluegrass",
    "Avantgarde", "Gothic Rock", "Progressive Rock", "Psychedelic Rock", "Symphonic Rock", "Slow Rock", "Big Band", "Chorus", "Easy Listening", "Acoustic",
    "Humour", "Speech", "Chanson", "Opera", "Chamber Music", "Sonata", "Symphony", "Booty Bass", "Primus", "Porn Groove",
    "Satire", "Slow Jam", "Club", "Tango", "Samba", "Folklore", "Ballad", "Power Ballad", "Rhythmic Soul", "Freestyle",
    "Duet", "Punk Rock", "Drum Solo", "Acapella", "Euro-House", "Dance Hall", "Goa", "Drum & Bass", "Club-House", "Hardcore",
    "Terror", "Indie", "BritPop", "Afro-Punk", "Polsk Punk", "Beat", "Christian Gangsta Rap", "Heavy Metal", "Black Metal", "Crossover",
    "Contemporary Christian", "Christian Rock", "Merengue", "Salsa", "Thrash Metal", "Anime", "JPop", "Synthpop",
];

pub fn genre(which: usize) -> Option<&'static str> {
    GENRES.get(which).copied()
}

/// `(17)`, `17` and `Rock` are the same genre.
fn genres(text: &str, tags: &mut Tags) {
    for one in text.split('\0') {
        let bare = one.strip_prefix('(').and_then(|rest| rest.split_once(')'));
        let (number, rest) = bare.unwrap_or((one, ""));
        let known = number.trim().parse().ok().and_then(genre);
        let name = if rest.is_empty() {
            known.unwrap_or(one)
        } else {
            rest
        };
        tags.more(names::GENRE, name);
    }
}

fn text(raw: &[u8]) -> String {
    let Some((coding, raw)) = raw.split_first() else {
        return String::new();
    };
    let units = |raw: &[u8], turn: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = raw.as_chunks().0.iter().map(|pair| turn(*pair)).collect();
        String::from_utf16_lossy(&units)
    };
    match (coding, raw) {
        (1, [0xFE, 0xFF, raw @ ..]) | (2, raw) => units(raw, u16::from_be_bytes),
        (1, raw) => units(raw, u16::from_le_bytes),
        _ => loose(raw),
    }
}

/// In a comment the text comes after the language and its name.
fn comment(raw: &[u8]) -> Option<String> {
    let whole = text(&[&raw[..1], raw.get(4..)?].concat());
    let (name, text) = whole.split_once('\0')?;
    // The numbers music programs keep in comments are not for anyone to read.
    (!name.starts_with("iTun")).then(|| text.trim_start_matches('\u{FEFF}').to_owned())
}

fn small(raw: &[u8], at: usize) -> Option<usize> {
    let raw = raw.get(at..at + 4)?;
    Some(
        raw.iter()
            .fold(0, |sum, byte| sum << 7 | usize::from(byte & 0x7F)),
    )
}

/// The tag at the start. Returns how much it takes up.
pub fn tag(raw: &[u8], tags: &mut Tags) -> Option<usize> {
    let whole = small(raw, 6)? + 10;
    let (version, flags) = (raw[3], raw[5]);
    let mut raw = raw.get(10..raw.len().min(whole))?.to_vec();
    let calm = |raw: &[u8]| {
        let mut out = Vec::with_capacity(raw.len());
        for (at, byte) in raw.iter().enumerate() {
            if !(*byte == 0 && at > 0 && raw[at - 1] == 0xFF) {
                out.push(*byte);
            }
        }
        out
    };
    if flags & 0x80 != 0 && version < 4 {
        raw = calm(&raw);
    }
    let mut at = match version {
        3 if flags & 0x40 != 0 => be32(&raw, 0)? as usize + 4,
        4 if flags & 0x40 != 0 => small(&raw, 0)?,
        _ => 0,
    };
    loop {
        let (name, len, head) = if version == 2 {
            let Some([a, b, c, x, y, z]) = raw.get(at..at + 6) else {
                break;
            };
            let len = usize::from(*x) << 16 | usize::from(*y) << 8 | usize::from(*z);
            (vec![*a, *b, *c], len, 6)
        } else {
            let (Some(name), Some(len)) = (raw.get(at..at + 4), be32(&raw, at + 4)) else {
                break;
            };
            let len = if version == 4 {
                small(&raw, at + 4)?
            } else {
                len as usize
            };
            (name.to_vec(), len, 10)
        };
        let start = at + head;
        let Some(end) = start.checked_add(len) else {
            break;
        };
        let Some(body) = raw.get(start..end).filter(|body| !body.is_empty()) else {
            break;
        };
        let marks = if version == 4 { raw[at + 9] } else { 0 };
        let skip = if marks & 1 != 0 { 4 } else { 0 };
        let body = body.get(skip..).unwrap_or_default();
        let body = if marks & 2 != 0 {
            calm(body)
        } else {
            body.to_vec()
        };
        frame(&name, &body, tags);
        at = end;
    }
    Some(whole)
}

fn frame(name: &[u8], body: &[u8], tags: &mut Tags) {
    let read = || text(body);
    match name {
        b"TIT2" | b"TT2" => tags.text(names::TITLE, &read()),
        b"TPE1" | b"TP1" => tags.text(names::ARTIST, &read()),
        b"TPE2" | b"TP2" => tags.text(names::ALBUM_ARTIST, &read()),
        b"TALB" | b"TAL" => tags.text(names::ALBUM, &read()),
        b"TCOM" | b"TCM" => tags.text(names::COMPOSER, &read()),
        b"TCOP" | b"TCR" => tags.text(names::COPYRIGHT, &read()),
        b"TCON" | b"TCO" => genres(&read(), tags),
        b"TRCK" | b"TRK" => tags.track(&read()),
        b"TYER" | b"TDRC" | b"TYE" => tags.year(&read()),
        b"COMM" | b"COM" if !body.is_empty() => {
            tags.text(names::COMMENT, &comment(body).unwrap_or_default());
        }
        b"POPM" => {
            let end = body.iter().position(|b| *b == 0);
            let stars = end.and_then(|at| body.get(at + 1));
            tags.number(
                names::RATING,
                match stars.unwrap_or(&0) {
                    0 => 0,
                    1..=31 => 1,
                    32..=95 => 2,
                    96..=159 => 3,
                    160..=223 => 4,
                    224.. => 5u8,
                },
            );
        }
        _ => {}
    }
}

/// How a piece of the sound is recorded.
#[derive(Clone, Copy)]
struct Frame {
    rate: u32,
    bits: u32,
    samples: u32,
    len: usize,
    is_mono: bool,
    is_first: bool,
}

#[rustfmt::skip]
const RATES: [[u32; 15]; 5] = [
    [0, 32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448],
    [0, 32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384],
    [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320],
    [0, 32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256],
    [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
];

impl Frame {
    fn read(raw: &[u8]) -> Option<Self> {
        let head = be32(raw, 0)?;
        if head >> 21 != 0x7FF {
            return None;
        }
        let (version, layer) = (head >> 19 & 3, 4 - (head >> 17 & 3));
        if version == 1 || layer == 4 {
            return None;
        }
        let is_first = version == 3;
        let table = match (is_first, layer) {
            (true, layer) => layer as usize - 1,
            (false, 1) => 3,
            _ => 4,
        };
        let bits = RATES[table].get((head >> 12 & 15) as usize)? * 1000;
        let rate = [44_100, 48_000, 32_000].get((head >> 10 & 3) as usize)?;
        let rate = rate
            / match version {
                3 => 1,
                2 => 2,
                _ => 4,
            };
        let samples = match layer {
            1 => 384,
            3 if !is_first => 576,
            _ => 1152,
        };
        if bits == 0 {
            return None;
        }
        let pad = head >> 9 & 1;
        let len = if layer == 1 {
            (12 * bits / rate + pad) * 4
        } else {
            samples / 8 * bits / rate + pad
        };
        Some(Self {
            rate,
            bits,
            samples,
            len: len as usize,
            is_mono: head >> 6 & 3 == 3,
            is_first,
        })
    }
}

/// How many pieces the file has and how much they take up, when each has its own size.
fn counted(raw: &[u8], frame: &Frame) -> Option<(u32, Option<u32>)> {
    let at = match (frame.is_first, frame.is_mono) {
        (true, false) => 36,
        (false, true) => 13,
        _ => 21,
    };
    if [&b"Xing"[..], b"Info"].contains(&raw.get(at..at + 4)?) {
        let flags = be32(raw, at + 4)?;
        let count = be32(raw, at + 8).filter(|_| flags & 1 != 0)?;
        return Some((count, be32(raw, at + 12).filter(|_| flags & 2 != 0)));
    }
    if raw.get(36..40)? == b"VBRI" {
        return Some((be32(raw, 50)?, be32(raw, 46)));
    }
    None
}

pub fn read<F: Read + Seek>(from: &mut Source<F>, tags: &mut Tags) -> Option<()> {
    let mut start = 0;
    let head = from.some(0, 10);
    if head.starts_with(b"ID3") {
        let len = small(&head, 6)? + 10;
        start = tag(&from.some(0, len), tags)? as u64;
    }
    let raw = from.some(start, 64 << 10);
    let is_frame = |at: usize| {
        let frame = Frame::read(raw.get(at..)?)?;
        // Two bytes that look like a start show up anywhere. Two starts at the right distance do not.
        let next = raw.get(at + frame.len..);
        next.is_none_or(|next| next.len() < 4 || Frame::read(next).is_some())
            .then_some((at, frame))
    };
    let (at, frame) = (0..raw.len()).find_map(is_frame)?;
    tags.number(names::SAMPLES, frame.rate);
    tags.number(names::CHANNELS, if frame.is_mono { 1u8 } else { 2 });
    let end = from.some(from.len.saturating_sub(128), 128);
    let old = end.strip_prefix(b"TAG");
    let bytes = from.len - start - at as u64 - if old.is_some() { 128 } else { 0 };
    match counted(&raw[at..], &frame) {
        Some((count, size)) if count > 0 => {
            tags.seconds(f64::from(count) * f64::from(frame.samples) / f64::from(frame.rate));
            tags.rate_from(names::AUDIO_BITRATE, size.map_or(bytes, u64::from));
        }
        _ => {
            tags.seconds(bytes as f64 * 8.0 / f64::from(frame.bits));
            tags.number(names::AUDIO_BITRATE, frame.bits);
        }
    }
    if let Some(old) = old {
        // The old tag, at the end, only counts for what the one at the start did not say.
        tags.text(names::TITLE, &loose(&old[..30]));
        tags.text(names::ARTIST, &loose(&old[30..60]));
        tags.text(names::ALBUM, &loose(&old[60..90]));
        tags.year(&loose(&old[90..94]));
        tags.text(names::COMMENT, &loose(&old[94..122]));
        if old[122] == 0 {
            tags.number(names::TRACK, old[123]);
        }
        if tags.get(names::GENRE).is_none() {
            tags.text(names::GENRE, genre(old[124].into()).unwrap_or_default());
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::super::tests::{number, read_all, text};
    use super::*;

    fn tagged(version: u8, frames: &[(&[u8], &[u8])]) -> Vec<u8> {
        let mut body = Vec::new();
        for (name, text) in frames {
            body.extend(*name);
            body.extend((text.len() as u32).to_be_bytes());
            body.extend([0, 0]);
            body.extend(*text);
        }
        let len = body.len();
        let size = [len >> 21, len >> 14, len >> 7, len].map(|part| (part & 0x7F) as u8);
        [&b"ID3"[..], &[version, 0, 0], &size, &body].concat()
    }

    /// Pieces of MPEG-1 Layer III, 128 kbps, 44.1 kHz, with 417 bytes each.
    fn sound(count: usize) -> Vec<u8> {
        let mut one = vec![0xFF, 0xFB, 0x90, 0x00];
        one.resize(417, 0);
        one.repeat(count)
    }

    #[test]
    fn song_says_who_sings_and_how_long_it_lasts() {
        let wide: Vec<u8> = "\u{FEFF}Oração"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        let mut raw = tagged(
            3,
            &[
                (b"TIT2", &[&[1], &wide[..]].concat()),
                (b"TPE1", b"\0A Banda\0Outra"),
                (b"TCON", b"\0(17)"),
                (b"TRCK", b"\x003/12"),
                (b"TYER", b"\x002011"),
                (b"COMM", b"\0eng\0gostei"),
                (b"POPM", b"x@y\0\xC4\0\0"),
            ],
        );
        raw.extend(sound(100));
        let tags = read_all(raw, "mp3");
        assert_eq!(text(&tags, names::TITLE), "Oração");
        assert_eq!(text(&tags, names::ARTIST), "A Banda; Outra");
        assert_eq!(text(&tags, names::GENRE), "Rock");
        assert_eq!(text(&tags, names::COMMENT), "gostei");
        assert_eq!(number(&tags, names::TRACK), 3.0);
        assert_eq!(number(&tags, names::YEAR), 2011.0);
        assert_eq!(number(&tags, names::RATING), 4.0);
        assert_eq!(number(&tags, names::AUDIO_BITRATE), 128_000.0);
        assert_eq!(
            number(&tags, names::DURATION),
            (41_700.0f64 * 8.0 / 128e3 * 1e7).round()
        );
    }

    #[test]
    fn variable_bitrate_song_counts_the_pieces() {
        let mut raw = sound(50);
        raw[36..52].copy_from_slice(b"Xing\0\0\0\x03\0\0\x0B\xB8\0\x10\0\0");
        let tags = read_all(raw, "mp3");
        let seconds = 3000.0 * 1152.0 / 44_100.0;
        assert_eq!(number(&tags, names::DURATION), (seconds * 1e7f64).round());
        let bits = f64::from(1 << 20) * 8.0 / seconds;
        assert!((number(&tags, names::AUDIO_BITRATE) - bits).abs() < 1.0);
    }

    #[test]
    fn old_tag_counts_when_it_is_the_only_one() {
        let mut raw = sound(10);
        let mut old = b"TAGSamba".to_vec();
        old.resize(128, 0);
        old[93..97].copy_from_slice(b"1976");
        old[126] = 7;
        old[127] = 114;
        raw.extend(old);
        let tags = read_all(raw, "mp3");
        assert_eq!(text(&tags, names::TITLE), "Samba");
        assert_eq!(text(&tags, names::GENRE), "Samba");
        assert_eq!(number(&tags, names::YEAR), 1976.0);
        assert_eq!(number(&tags, names::TRACK), 7.0);
    }
}
