//! What a photo, a song, a video or a document says about itself.
//!
//! On Windows the system itself reads this. On Linux each program brings its own library, and none of them can be expected to be on the computer. The readers here only go after what the search knows how to ask: they look at the file's headers, never at the picture or the sound, and stop at the first value that makes no sense.
//!
//! The properties have Windows's names and units, so `largura:` and `duração:` mean the same thing on both.

mod boxes;
mod exif;
mod id3;
mod image;
mod matroska;
mod paper;
mod riff;
mod xiph;

pub use self::paper::page_info;
use crate::property::Value;
use std::io::{self, Read, Seek, SeekFrom};

/// The largest chunk read at once. The headers of a real file fit with plenty of room.
const MOST: usize = 4 << 20;
/// A text longer than this is not a title.
const LONGEST: usize = 4000;
/// How many parts of a file are looked at. One made to go in circles does not trap the read.
const PARTS: usize = 20_000;

/// How many Windows units, of 100 ns, there are in a second.
const SECOND: f64 = 1e7;

#[cfg(all(unix, test))]
pub use names::ALL;

mod names {
    pub const IMAGE_WIDTH: &str = "System.Image.HorizontalSize";
    pub const IMAGE_HEIGHT: &str = "System.Image.VerticalSize";
    pub const IMAGE_BITS: &str = "System.Image.BitDepth";
    pub const VIDEO_WIDTH: &str = "System.Video.FrameWidth";
    pub const VIDEO_HEIGHT: &str = "System.Video.FrameHeight";
    pub const VIDEO_RATE: &str = "System.Video.FrameRate";
    pub const VIDEO_BITRATE: &str = "System.Video.TotalBitrate";
    pub const DIRECTOR: &str = "System.Video.Director";
    pub const AUDIO_BITRATE: &str = "System.Audio.EncodingBitrate";
    pub const SAMPLES: &str = "System.Audio.SampleRate";
    pub const CHANNELS: &str = "System.Audio.ChannelCount";
    pub const DURATION: &str = "System.Media.Duration";
    pub const YEAR: &str = "System.Media.Year";
    pub const TITLE: &str = "System.Title";
    pub const ARTIST: &str = "System.Music.Artist";
    pub const ALBUM_ARTIST: &str = "System.Music.AlbumArtist";
    pub const ALBUM: &str = "System.Music.AlbumTitle";
    pub const COMPOSER: &str = "System.Music.Composer";
    pub const GENRE: &str = "System.Music.Genre";
    pub const TRACK: &str = "System.Music.TrackNumber";
    pub const COMMENT: &str = "System.Comment";
    pub const AUTHOR: &str = "System.Author";
    pub const SUBJECT: &str = "System.Subject";
    pub const KEYWORDS: &str = "System.Keywords";
    pub const CATEGORY: &str = "System.Category";
    pub const RATING: &str = "System.SimpleRating";
    pub const COPYRIGHT: &str = "System.Copyright";
    pub const COMPANY: &str = "System.Company";
    pub const PAGES: &str = "System.Document.PageCount";
    pub const WORDS: &str = "System.Document.WordCount";
    pub const SLIDES: &str = "System.Document.SlideCount";
    pub const MAKER: &str = "System.Photo.CameraManufacturer";
    pub const MODEL: &str = "System.Photo.CameraModel";
    pub const LENS: &str = "System.Photo.LensModel";
    pub const TURN: &str = "System.Photo.Orientation";
    pub const TAKEN: &str = "System.Photo.DateTaken";
    pub const EXPOSURE: &str = "System.Photo.ExposureTime";
    pub const APERTURE: &str = "System.Photo.FNumber";
    pub const ISO: &str = "System.Photo.ISOSpeed";
    pub const FOCAL: &str = "System.Photo.FocalLength";

    #[cfg(test)]
    pub const ALL: [&str; 40] = [
        IMAGE_WIDTH,
        IMAGE_HEIGHT,
        IMAGE_BITS,
        VIDEO_WIDTH,
        VIDEO_HEIGHT,
        VIDEO_RATE,
        VIDEO_BITRATE,
        DIRECTOR,
        AUDIO_BITRATE,
        SAMPLES,
        CHANNELS,
        DURATION,
        YEAR,
        TITLE,
        ARTIST,
        ALBUM_ARTIST,
        ALBUM,
        COMPOSER,
        GENRE,
        TRACK,
        COMMENT,
        AUTHOR,
        SUBJECT,
        KEYWORDS,
        CATEGORY,
        RATING,
        COPYRIGHT,
        COMPANY,
        PAGES,
        WORDS,
        SLIDES,
        MAKER,
        MODEL,
        LENS,
        TURN,
        TAKEN,
        EXPOSURE,
        APERTURE,
        ISO,
        FOCAL,
    ];
}

/// What has been found so far. The first value of each property is the one that counts.
#[derive(Debug, Default)]
pub struct Tags(Vec<(&'static str, Value)>);

impl Tags {
    pub fn get(&self, field: &str) -> Option<&Value> {
        let mut all = self.0.iter();
        all.find(|tag| tag.0 == field).map(|tag| &tag.1)
    }

    fn set(&mut self, field: &'static str, value: Value) {
        if self.get(field).is_none() {
            self.0.push((field, value));
        }
    }

    fn number(&mut self, field: &'static str, number: impl Into<f64>) {
        let number = number.into();
        if number.is_finite() && number > 0.0 {
            self.set(field, Value::Number(number));
        }
    }

    /// A text, without what programs put around it to fill up the space.
    fn text(&mut self, field: &'static str, text: &str) {
        let is_edge = |c: char| c.is_whitespace() || c == '\0' || c == '\u{FEFF}';
        let text = text.trim_matches(is_edge);
        if !text.is_empty() && text.len() <= LONGEST {
            let text = text.replace('\0', "; ");
            self.set(field, Value::Text(text));
        }
    }

    /// One more value of a property that may have several, such as the artists of a song.
    fn more(&mut self, field: &'static str, text: &str) {
        let text = text.trim();
        let old = self.0.iter_mut().find(|tag| tag.0 == field);
        match old {
            Some((_, Value::Text(old))) if !text.is_empty() && old.len() + text.len() < LONGEST => {
                *old += "; ";
                *old += text;
            }
            Some(_) => {}
            None => self.text(field, text),
        }
    }

    /// The year at the start of a date, as in `2024-06-15`.
    fn year(&mut self, text: &str) {
        let digits = text.trim().get(..4).unwrap_or_default();
        if let Ok(year @ 1000..) = digits.parse::<u16>() {
            self.number(names::YEAR, year);
        }
    }

    /// The number of a track, as in `3/12`.
    fn track(&mut self, text: &str) {
        let first = text.split('/').next().unwrap_or_default();
        if let Ok(track) = first.trim().parse::<u16>() {
            self.number(names::TRACK, track);
        }
    }

    fn seconds(&mut self, seconds: f64) {
        self.number(names::DURATION, (seconds * SECOND).round());
    }

    /// How many bits per second, when the file does not say: what it takes up divided by the time.
    fn rate_from(&mut self, field: &'static str, bytes: u64) {
        if let Some(Value::Number(ticks)) = self.get(names::DURATION) {
            let rate = bytes as f64 * 8.0 * SECOND / ticks;
            self.number(field, rate.round());
        }
    }
}

/// The file, with what is read from it in any order.
struct Source<'a, F> {
    file: &'a mut F,
    len: u64,
}

impl<F: Read + Seek> Source<'_, F> {
    /// Up to `count` bytes from `at`. At the end of the file fewer come back.
    fn some(&mut self, at: u64, count: usize) -> Vec<u8> {
        let mut out = Vec::new();
        if at < self.len && self.file.seek(SeekFrom::Start(at)).is_ok() {
            // What already came before an error still counts.
            _ = (&mut *self.file)
                .take(count.min(MOST) as u64)
                .read_to_end(&mut out);
        }
        out
    }

    /// Exactly `count` bytes.
    fn all(&mut self, at: u64, count: usize) -> Option<Vec<u8>> {
        let out = self.some(at, count);
        (out.len() == count).then_some(out)
    }
}

fn be16(raw: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(raw.get(at..at + 2)?.try_into().ok()?))
}

fn be32(raw: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(raw.get(at..at + 4)?.try_into().ok()?))
}

fn be64(raw: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(raw.get(at..at + 8)?.try_into().ok()?))
}

fn le16(raw: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(raw.get(at..at + 2)?.try_into().ok()?))
}

fn le32(raw: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(raw.get(at..at + 4)?.try_into().ok()?))
}

/// A text in UTF-8 or, if it is not, with one byte per character.
fn loose(raw: &[u8]) -> String {
    match std::str::from_utf8(raw) {
        Ok(text) => text.to_owned(),
        Err(_) => raw.iter().map(|byte| char::from(*byte)).collect(),
    }
}

/// What is inside each element with this name in an XML. It will do for the few looked for here, which never have another like them inside.
fn elements<'a>(xml: &'a str, name: &str) -> Vec<&'a str> {
    let (mut out, mut rest) = (Vec::new(), xml);
    let (open, close) = (format!("<{name}"), format!("</{name}>"));
    while let Some(at) = rest.find(&open) {
        rest = &rest[at + open.len()..];
        if !rest.starts_with([' ', '>', '\t', '\r', '\n']) {
            continue;
        }
        let Some(start) = rest.find('>').map(|at| at + 1) else {
            break;
        };
        let Some(end) = rest[start..].find(&close) else {
            break;
        };
        out.push(&rest[start..start + end]);
        rest = &rest[start + end + close.len()..];
    }
    out
}

/// An XML text without the tags or the signs written out as entities.
fn plain(xml: &str) -> String {
    let mut out = String::new();
    for (at, part) in xml.split('<').enumerate() {
        out += if at == 0 {
            part
        } else {
            part.split_once('>').map_or("", |part| part.1)
        };
    }
    for (name, sign) in [
        ("lt", "<"),
        ("gt", ">"),
        ("quot", "\""),
        ("apos", "'"),
        ("amp", "&"),
    ] {
        out = out.replace(&format!("&{name};"), sign);
    }
    out.trim().to_owned()
}

/// Reads what the file says. The error means that no one here knows this format, or that the file is not what its name promises.
pub fn read<F: Read + Seek>(file: &mut F, ending: &[u8]) -> io::Result<Tags> {
    let len = file.seek(SeekFrom::End(0))?;
    let mut from = Source { file, len };
    let mut tags = Tags::default();
    let head = from.some(0, 32);
    let is_read = match head.as_slice() {
        [0xFF, 0xD8, 0xFF, ..] => image::jpeg(&mut from, &mut tags),
        [0x89, b'P', b'N', b'G', ..] => image::png(&mut from, &mut tags),
        [b'G', b'I', b'F', b'8', ..] => image::gif(&head, &mut tags),
        [b'B', b'M', ..] if ending != b"txt" => image::bmp(&head, &mut tags),
        [b'8', b'B', b'P', b'S', ..] => image::psd(&head, &mut tags),
        [b'g', b'i', b'm', b'p', b' ', b'x', b'c', b'f', ..] => image::xcf(&head, &mut tags),
        [0, 0, 1 | 2, 0, ..] => image::icon(&mut from, &mut tags),
        [b'I', b'I', ..] | [b'M', b'M', ..] => image::tiff(&mut from, &mut tags),
        [b'R', b'I', b'F', b'F', ..] => riff::read(&mut from, &head, &mut tags),
        [b'F', b'O', b'R', b'M', ..] => riff::aiff(&mut from, &mut tags),
        [b'f', b'L', b'a', b'C', ..] => xiph::flac(&mut from, 0, &mut tags),
        [b'O', b'g', b'g', b'S', ..] => xiph::ogg(&mut from, &mut tags),
        [0x1A, 0x45, 0xDF, 0xA3, ..] => matroska::read(&mut from, &mut tags),
        [b'P', b'K', 3, 4, ..] => paper::read(from.file, ending, &mut tags),
        [_, _, _, _, b'f', b't', b'y', b'p', ..] => boxes::read(&mut from, &mut tags),
        [b'I', b'D', b'3', ..] | [0xFF, 0xE0..=0xFF, ..] => id3::read(&mut from, &mut tags),
        _ => None,
    };
    is_read.ok_or(io::ErrorKind::Unsupported)?;
    // For a song, the author is whoever sings.
    if let Some(Value::Text(artist)) = tags.get(names::ARTIST).cloned() {
        tags.text(names::AUTHOR, &artist);
    }
    Ok(tags)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    pub fn read_all(raw: Vec<u8>, ending: &str) -> Tags {
        read(&mut Cursor::new(raw), ending.as_bytes()).unwrap()
    }

    pub fn number(tags: &Tags, field: &str) -> f64 {
        match tags.get(field) {
            Some(Value::Number(number)) => *number,
            other => panic!("{field}: {other:?} in {tags:?}"),
        }
    }

    pub fn text<'a>(tags: &'a Tags, field: &str) -> &'a str {
        match tags.get(field) {
            Some(Value::Text(text)) => text,
            other => panic!("{field}: {other:?} in {tags:?}"),
        }
    }

    #[test]
    fn xml_gives_what_is_looked_for() {
        let xml = "<a><dc:title>Um &amp; <b>dois</b></dc:title><dc:titles>não</dc:titles><dc:title x='1'>três</dc:title><dc:title>";
        let found: Vec<String> = elements(xml, "dc:title").into_iter().map(plain).collect();
        assert_eq!(found, ["Um & dois", "três"]);
    }

    /// Both systems have to answer the same about the same file. With `SNOUT_SAMPLES`, a folder of photos, songs and videos is also compared, and whatever differs is only counted.
    #[cfg(windows)]
    #[test]
    fn windows_says_the_same() {
        use crate::property;
        use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
        // SAFETY: the call only prepares this thread, which ends with the test.
        unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) };
        let fields: Vec<String> = names::ALL.iter().map(|field| field.to_string()).collect();
        let compare = |path: &std::path::Path| {
            let ending = path.extension().unwrap().to_str().unwrap().as_bytes();
            let ours = read(&mut std::fs::File::open(path).unwrap(), ending).unwrap_or_default();
            let theirs = property::read(path, &fields).unwrap();
            let pairs = names::ALL.iter().zip(theirs);
            let pairs = pairs.map(|(field, fact)| {
                let ours = ours.get(field).cloned().unwrap_or_default();
                (*field, ours, fact.value, fact.shown)
            });
            pairs.filter(|pair| pair.1 != pair.2).collect::<Vec<_>>()
        };
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
        for name in ["photo.jpg", "sound.wav"] {
            assert_eq!(compare(&folder.join(name)), []);
        }
        if let Ok(folder) = std::env::var("SNOUT_SAMPLES") {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                for (field, ours, theirs, shown) in compare(&path) {
                    let name = path.file_name().unwrap().display();
                    println!("{name}: {field}: {ours:?} e {theirs:?} ({shown})");
                }
            }
        }
    }

    /// A file cut at any point, or with a byte changed, may say nothing, but it cannot bring down whoever reads it.
    #[test]
    fn broken_file_does_not_crash() {
        let samples: [(&str, &[u8]); 3] = [
            ("jpg", include_bytes!("../tests/photo.jpg")),
            ("wav", include_bytes!("../tests/sound.wav")),
            ("docx", include_bytes!("../tests/letter.docx")),
        ];
        for (ending, raw) in samples {
            assert!(read(&mut Cursor::new(raw.to_vec()), ending.as_bytes()).is_ok());
            for at in 0..raw.len().min(1500) {
                _ = read(&mut Cursor::new(raw[..at].to_vec()), ending.as_bytes());
                for odd in [0, 0x7F, 0xFF] {
                    let mut raw = raw.to_vec();
                    raw[at] = odd;
                    _ = read(&mut Cursor::new(raw), ending.as_bytes());
                }
            }
        }
        assert!(read(&mut Cursor::new(b"texto".to_vec()), b"jpg").is_err());
        assert!(read(&mut Cursor::new(Vec::new()), b"jpg").is_err());
    }
}
