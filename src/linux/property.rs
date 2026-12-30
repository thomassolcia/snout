//! Properties on Linux, with the texts that show up in a list. A PDF is not opened here: what is in it is told by `pdfinfo`, in the same sandbox that reads the text.

use super::sums::Sums;
use super::*;
use crate::content::open;
use crate::linux::cage;
use crate::media;
use crate::text::text;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

pub use super::hash::Hash;

/// The documents that say something about themselves, apart from PDF.
const PAPERS: [&[u8]; 20] = [
    b"docx", b"docm", b"dotx", b"dotm", b"xlsx", b"xlsm", b"xltx", b"xltm", b"pptx", b"pptm",
    b"ppsx", b"ppsm", b"potx", b"odt", b"ods", b"odp", b"odg", b"ott", b"ots", b"epub",
];
/// The old Office ones do too, but in a way no one here knows.
const OLD: [&[u8]; 6] = [b"doc", b"dot", b"xls", b"xlt", b"ppt", b"pps"];

/// All the requested properties, in the same order. The error says the file could not be read, which is different from the file not having the property.
pub fn read(path: &Path, fields: &[String]) -> io::Result<Vec<Fact>> {
    let about = std::fs::symlink_metadata(path)?;
    let sums = Sums::of(path, fields, !about.is_file())?;
    let tags = if about.is_file() && about.len() > 0 && !fields.iter().all(|field| is_sum(field)) {
        tags(path)?
    } else {
        media::Tags::default()
    };
    let one = |field: &str| {
        let value = tags.get(field).cloned().unwrap_or_default();
        Fact {
            shown: shown(field, &value),
            value,
        }
    };
    let facts = fields.iter().map(|field| match sums.get(field) {
        Some(sum) => Fact::text(sum),
        None => joined(field, &one),
    });
    Ok(facts.collect())
}

fn tags(path: &Path) -> io::Result<media::Tags> {
    let name = path.file_name().unwrap_or_default().as_bytes();
    let ending = extension(name).to_ascii_lowercase();
    let is_media = matches!(
        Kind::of(false, &ending),
        Kind::Picture | Kind::Video | Kind::Audio
    );
    if ending == b"pdf" {
        let mut raw = Vec::new();
        let words = ["-enc", "UTF-8", cage::INSIDE];
        cage::read("pdfinfo", &words, path, |piece| {
            raw.extend(piece);
            raw.len() < 1 << 20
        })?;
        Ok(media::page_info(&String::from_utf8_lossy(&raw)))
    } else if is_media || PAPERS.contains(&ending.as_slice()) {
        media::read(&mut open(path)?, &ending)
    } else if OLD.contains(&ending.as_slice()) {
        Err(io::ErrorKind::Unsupported.into())
    } else {
        // A text file, a program or a package says nothing about itself, and opening each one to find that out would be pointless.
        Ok(media::Tags::default())
    }
}

/// A number with up to this many decimal places, without the trailing zeros.
fn decimal(number: f64, places: usize) -> String {
    let long = format!("{number:.places$}");
    let short = if long.contains('.') {
        long.trim_end_matches('0').trim_end_matches('.')
    } else {
        &long
    };
    short.replace('.', text().decimal)
}

/// How the value shows up in the list. The date goes without text, because the window is what writes it, as with its other dates.
fn shown(field: &str, value: &Value) -> String {
    let number = match value {
        Value::Number(number) => *number,
        Value::Text(text) => return text.clone(),
        Value::None | Value::Date(_) => return String::new(),
    };
    match field {
        "System.Media.Duration" => {
            let seconds = (number / 1e7) as u64;
            let (hours, minutes) = (seconds / 3600, seconds / 60 % 60);
            format!("{hours:02}:{minutes:02}:{:02}", seconds % 60)
        }
        "System.Audio.EncodingBitrate" | "System.Video.TotalBitrate" => {
            format!("{} kbps", decimal(number / 1000.0, 0))
        }
        "System.Audio.SampleRate" => format!("{} kHz", decimal(number / 1000.0, 3)),
        "System.Video.FrameRate" => format!("{} fps", decimal(number / 1000.0, 2)),
        "System.Photo.FNumber" => format!("f/{}", decimal(number, 1)),
        "System.Photo.FocalLength" => format!("{} mm", decimal(number, 1)),
        "System.Photo.ISOSpeed" => format!("ISO {}", decimal(number, 0)),
        "System.Photo.ExposureTime" if number < 0.4 => {
            format!("1/{} s", decimal(1.0 / number, 0))
        }
        "System.Photo.ExposureTime" => format!("{} s", decimal(number, 1)),
        "System.Photo.Orientation" => {
            let turn = text().turns.get((number as usize).wrapping_sub(1));
            turn.map_or_else(String::new, |turn| turn.to_string())
        }
        _ => decimal(number, 2),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::has_reader;
    use crate::linux::files::tests::Temp;

    fn read_all<const N: usize>(path: &Path, fields: [&str; N]) -> Vec<Fact> {
        read(path, &fields.map(str::to_owned)).unwrap()
    }

    fn sample(name: &str) -> std::path::PathBuf {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR"));
        folder.join("tests").join(name)
    }

    /// The same values the Windows test expects from the same files.
    #[test]
    fn photo_and_music_say_what_they_are() {
        let facts = read_all(
            &sample("photo.jpg"),
            [
                WIDTH,
                HEIGHT,
                DIMENSIONS,
                "System.Photo.CameraModel",
                "System.Photo.DateTaken",
                "System.Music.Artist",
                "Nao.Existe",
            ],
        );
        assert_eq!(facts[0].value, Value::Number(48.0));
        assert_eq!(facts[1].value, Value::Number(32.0));
        assert_eq!(facts[2].value, Value::Number(area(48.0, 32.0)));
        assert_eq!(facts[2].shown, "48 x 32");
        assert_eq!(facts[3].value, Value::Text("Focinho 3000".into()));
        let Value::Date(taken) = facts[4].value else {
            panic!("{:?}", facts[4]);
        };
        assert!(crate::calendar::moment(taken).starts_with("2024-06-15"));
        assert_eq!(facts[5..], [Fact::default(), Fact::default()]);
        let fields = ["System.Media.Duration", BITRATE, "System.Audio.SampleRate"];
        let facts = read_all(&sample("sound.wav"), fields);
        let numbers = [5_000_000.0, 64_000.0, 8_000.0].map(Value::Number);
        assert_eq!(
            facts.iter().map(|f| f.value.clone()).collect::<Vec<_>>(),
            numbers
        );
        let shown: Vec<&str> = facts.iter().map(|f| f.shown.as_str()).collect();
        assert_eq!(shown, ["00:00:00", "64 kbps", "8 kHz"]);
    }

    #[test]
    fn each_measure_is_written_its_own_way() {
        for (field, number, wanted) in [
            ("System.Media.Duration", 3_723e7, "01:02:03"),
            ("System.Audio.SampleRate", 44_100.0, "44_1 kHz"),
            ("System.Video.FrameRate", 29_970.0, "29_97 fps"),
            ("System.Photo.FNumber", 2.799_999, "f/2_8"),
            ("System.Photo.ExposureTime", 0.008, "1/125 s"),
            ("System.Photo.ExposureTime", 2.5, "2_5 s"),
            ("System.Photo.FocalLength", 35.0, "35 mm"),
            ("System.Document.PageCount", 1200.0, "1200"),
        ] {
            let wanted = wanted.replace('_', text().decimal);
            assert_eq!(shown(field, &Value::Number(number)), wanted);
        }
        assert_eq!(
            shown("System.Photo.Orientation", &Value::Number(6.0)),
            text().turns[5]
        );
        assert_eq!(shown("System.Photo.Orientation", &Value::Number(90.0)), "");
    }

    /// Not having the property is an answer, and failing to read is something else.
    #[test]
    fn unreadable_file_is_an_error_not_a_missing_value() {
        let folder = Temp::new("propriedades");
        let ask = |name: &str, raw: &[u8], field: &str| {
            std::fs::write(folder.at(name), raw).unwrap();
            read(&folder.at(name), &[field.to_owned()])
        };
        assert!(read(&folder.at("nao existe.jpg"), &[WIDTH.to_owned()]).is_err());
        assert!(read(&folder.at("nao existe.jpg"), &[SHA1.to_owned()]).is_err());
        assert!(ask("a.wmv", b"\x30\x26\xB2\x75", WIDTH).is_err());
        assert!(ask("a.doc", b"\xD0\xCF\x11\xE0", "System.Author").is_err());
        for (name, raw) in [("a.txt", &b"texto"[..]), ("vazia.jpg", b"")] {
            assert_eq!(ask(name, raw, "System.Author").unwrap(), [Fact::default()]);
        }
        let folder = folder.at("");
        assert_eq!(
            read_all(&folder, [SHA1, "System.Author"]),
            [Fact::default(), Fact::default()]
        );
    }

    #[test]
    fn pdf_says_how_many_pages_it_has() {
        if has_reader() {
            let facts = read_all(&sample("two-pages.pdf"), ["System.Document.PageCount"]);
            assert_eq!(facts[0].value, Value::Number(2.0));
        }
    }
}
