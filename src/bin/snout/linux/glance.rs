//! What the preview pane shows of a file. Images, videos and documents come from the thumbnails, made elsewhere, so of a PDF there is only the first page. Text is read right here.

use super::pictures::Pictures;
use super::png::Picture;
use crate::reader::{START, Why, Wish, is_odd, kind};
use snout::kind::{Kind, extension};
use std::ffi::OsStr;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::ffi::OsStrExt;

#[derive(Debug, PartialEq)]
pub enum Body {
    Image(Picture),
    /// The second one says whether it is only the start.
    Text(String, bool),
    Nothing(Why),
}

#[derive(Debug, PartialEq)]
pub struct Found {
    pub body: Body,
    /// The dimensions of the whole image.
    pub sides: Option<(u32, u32)>,
}

/// Reads whatever can be shown of the file.
pub fn load(pictures: Option<&Pictures>, wish: &Wish) -> Found {
    let nothing = |why| Found {
        body: Body::Nothing(why),
        sides: None,
    };
    if wish.row.is_dir {
        return nothing(Why::Folder);
    }
    let path = wish.row.path();
    let file = OsStr::from_bytes(&path);
    // A FIFO or a device never ends, and opening one can already hang.
    match fs::metadata(file) {
        Ok(about) if !about.is_file() => return nothing(Why::Unknown),
        Ok(about) if about.len() == 0 => return nothing(Why::Empty),
        Ok(_) => {}
        Err(_) => return nothing(Why::Unknown),
    }
    let image = || {
        let picture = pictures?.take(&path, wish.room)?;
        Some(Body::Image(picture))
    };
    let ending = extension(&wish.row.name).to_ascii_lowercase();
    let text = || {
        // Inside they are text, but full of commands for whatever lays them out.
        let is_plain = !matches!(&ending[..], b"rtf" | b"pdf" | b"ps");
        is_plain.then(|| start(file)).flatten()
    };
    let kind = kind(&wish.row);
    let is_media = matches!(
        kind,
        Kind::Picture | Kind::Video | Kind::Audio | Kind::Archive
    );
    // TypeScript code has the extension of a video type.
    let body = if is_media {
        image().or_else(text)
    } else {
        text().or_else(image)
    };
    let Some(body) = body else {
        return nothing(Why::Unknown);
    };
    let is_picture = kind == Kind::Picture && matches!(body, Body::Image(_));
    let sides = is_picture.then(|| sides(file)).flatten();
    Found { body, sides }
}

/// The start of a text file, or `None` if it cannot be opened or is not text.
fn start(file: &OsStr) -> Option<Body> {
    let file = fs::File::open(file).ok()?;
    let mut raw = Vec::with_capacity(START + 1);
    file.take(START as u64 + 1).read_to_end(&mut raw).ok()?;
    let is_cut = raw.len() > START;
    raw.truncate(START);
    Some(Body::Text(words(&raw)?, is_cut))
}

/// The bytes of a text file, or `None` if they are not from one. The end may be cut in the middle of a character.
fn words(raw: &[u8]) -> Option<String> {
    let wide = |rest: &[u8], unit: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = rest.as_chunks().0.iter().map(|pair| unit(*pair)).collect();
        String::from_utf16_lossy(&units)
    };
    let text = match raw {
        [0xFF, 0xFE, rest @ ..] => wide(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => wide(rest, u16::from_be_bytes),
        [0xEF, 0xBB, 0xBF, rest @ ..] => narrow(rest)?,
        _ => narrow(raw)?,
    };
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let is_kept = |letter: char| matches!(letter, '\n' | '\t') || !letter.is_control();
    Some(text.replace(|letter| !is_kept(letter), " "))
}

/// Text with one byte or more per character: UTF-8 or, if not, the code page Windows used around here, which is that of almost every old file.
fn narrow(raw: &[u8]) -> Option<String> {
    /// The characters from 0x80 to 0x9F. The others have the same number in Unicode.
    const ODD: &str = "€\u{81}‚ƒ„…†‡ˆ‰Š‹Œ\u{8D}Ž\u{8F}\u{90}‘’“”•–—˜™š›œ\u{9D}žŸ";
    if raw.iter().any(|byte| is_odd(*byte)) {
        return None;
    }
    match std::str::from_utf8(raw) {
        Ok(text) => return Some(text.to_owned()),
        Err(error) if error.error_len().is_none() => {
            let good = std::str::from_utf8(&raw[..error.valid_up_to()]).ok()?;
            return Some(good.to_owned());
        }
        Err(_) => {}
    }
    let letter = |byte: &u8| match byte {
        0x80..=0x9F => ODD.chars().nth(usize::from(byte - 0x80)),
        _ => Some(char::from(*byte)),
    };
    raw.iter().map(letter).collect()
}

/// The dimensions an image says it has, without opening the image.
fn sides(file: &OsStr) -> Option<(u32, u32)> {
    let mut file = fs::File::open(file).ok()?;
    let mut raw = [0; 30];
    let len = file.read(&mut raw).ok()?;
    let raw = &raw[..len];
    let two = |at: usize| {
        Some(u32::from(u16::from_le_bytes(
            raw.get(at..at + 2)?.try_into().ok()?,
        )))
    };
    let four = |at: usize| Some(u32::from_le_bytes(raw.get(at..at + 4)?.try_into().ok()?));
    if raw.starts_with(b"\x89PNG") {
        return Some((four(16)?.swap_bytes(), four(20)?.swap_bytes()));
    }
    if raw.starts_with(b"GIF8") {
        return Some((two(6)?, two(8)?));
    }
    if raw.starts_with(b"BM") {
        // Upside down, the height is negative.
        return Some((four(18)?, (four(22)? as i32).unsigned_abs()));
    }
    if raw.starts_with(b"RIFF") && raw.get(8..12) == Some(b"WEBP") {
        return match raw.get(12..16)? {
            b"VP8 " => Some((two(26)? & 0x3FFF, two(28)? & 0x3FFF)),
            b"VP8L" => {
                let packed = four(21)?;
                Some(((packed & 0x3FFF) + 1, (packed >> 14 & 0x3FFF) + 1))
            }
            b"VP8X" => Some(((four(24)? & 0xFF_FFFF) + 1, (four(26)? >> 8) + 1)),
            _ => None,
        };
    }
    raw.starts_with(&[0xFF, 0xD8]).then(|| in_jpeg(&mut file))?
}

/// In a JPEG the dimensions come after segments of any size, and they have to be skipped one by one.
fn in_jpeg(file: &mut fs::File) -> Option<(u32, u32)> {
    file.seek(SeekFrom::Start(2)).ok()?;
    // A real photo has a few dozen of them.
    for _ in 0..1000 {
        let mut head = [0; 4];
        file.read_exact(&mut head).ok()?;
        let [0xFF, mark, high, low] = head else {
            return None;
        };
        // The four missing from the range look like the dimension ones and are something else.
        if matches!(mark, 0xC0..=0xCF) && !matches!(mark, 0xC4 | 0xC8 | 0xCC) {
            let mut sides = [0; 5];
            file.read_exact(&mut sides).ok()?;
            let [_, a, b, c, d] = sides.map(u32::from);
            return Some((c << 8 | d, a << 8 | b));
        }
        let rest = i64::from(u16::from_be_bytes([high, low])) - 2;
        file.seek(SeekFrom::Current(rest)).ok()?;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::super::png::tests::plain;
    use super::*;
    use snout::protocol::Row;
    use std::path::PathBuf;

    #[test]
    fn text_is_recognized_in_any_encoding() {
        let same = Some("ação\nfim".to_owned());
        assert_eq!(words("ação\r\nfim".as_bytes()), same);
        assert_eq!(words("\u{FEFF}ação\rfim".as_bytes()), same);
        let wide: Vec<u16> = "\u{FEFF}ação\nfim".encode_utf16().collect();
        let little: Vec<u8> = wide.iter().flat_map(|u| u.to_le_bytes()).collect();
        let big: Vec<u8> = wide.iter().flat_map(|u| u.to_be_bytes()).collect();
        assert_eq!((words(&little), words(&big)), (same.clone(), same));
        // The encoding from before UTF-8, in which each character is one byte.
        assert_eq!(
            words(b"a\xE7\xE3o \x96 \x93oi\x94").as_deref(),
            Some("ação – “oi”")
        );
        assert_eq!(words(b"\x9F\x80").as_deref(), Some("Ÿ€"));
    }

    #[test]
    fn letter_cut_at_the_end_does_not_spoil_the_text() {
        let raw = "não há".as_bytes();
        assert_eq!(words(&raw[..raw.len() - 1]).as_deref(), Some("não h"));
    }

    #[test]
    fn what_is_not_text_is_refused() {
        for raw in [&b"MZ\x90\x00\x03"[..], b"\x89PNG\r\n\x1a\n", b"ID3\x04\x00"] {
            assert_eq!(words(raw), None, "{raw:?}");
        }
        // Terminal colors pass, without the character that cannot be seen.
        assert_eq!(words(b"\x1b[32mok\tx").as_deref(), Some(" [32mok\tx"));
    }

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("snout-{name}-{}", std::process::id()));
            _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn load(&self, name: &str, data: &[u8]) -> Found {
            fs::write(self.0.join(name), data).unwrap();
            self.see(name)
        }

        fn see(&self, name: &str) -> Found {
            let wish = Wish {
                row: Row {
                    name: name.into(),
                    folder: self.0.as_os_str().as_bytes().to_vec(),
                    is_dir: name.is_empty(),
                    ..Row::default()
                },
                room: (120, 90),
                icon: 48,
                page: 0,
            };
            load(None, &wish)
        }

        fn sides(&self, data: &[u8]) -> Option<(u32, u32)> {
            fs::write(self.0.join("medida"), data).unwrap();
            sides(self.0.join("medida").as_os_str())
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn each_type_shows_its_own_way() {
        let folder = Folder::new("painel");
        let text = |found: Found| match found.body {
            Body::Text(text, is_cut) => (text.len(), is_cut),
            other => panic!("it should be text: {other:?}"),
        };
        assert_eq!(
            text(folder.load("nota.txt", "olá\nmundo".as_bytes())),
            (10, false)
        );
        // The extension is of a video, but what is inside is code.
        assert_eq!(
            text(folder.load("tela.ts", b"export const x = 1;")),
            (19, false)
        );
        assert_eq!(
            text(folder.load("longo.log", &[b'a'; START + 1])),
            (START, true)
        );
        let why = |found: Found| match found.body {
            Body::Nothing(why) => why,
            other => panic!("it should not show: {other:?}"),
        };
        assert_eq!(
            why(folder.load("dados.qualquercoisa", &[0, 1, 2, 3])),
            Why::Unknown
        );
        assert_eq!(why(folder.load("nada.txt", b"")), Why::Empty);
        assert_eq!(why(folder.load("carta.rtf", br"{\rtf1 oi}")), Why::Unknown);
        assert_eq!(why(folder.load("folha.pdf", b"%PDF-1.4\n")), Why::Unknown);
        assert_eq!(why(folder.see("sumiu.txt")), Why::Unknown);
        assert_eq!(why(folder.see("")), Why::Folder);
    }

    #[test]
    fn dimensions_come_from_the_start_of_the_file() {
        let folder = Folder::new("medidas");
        assert_eq!(folder.sides(&plain(300, 7, [0; 4])), Some((300, 7)));
        assert_eq!(folder.sides(b"GIF89a\x40\x01\x04\x00\x00"), Some((320, 4)));
        let mut bmp = b"BM".to_vec();
        for n in [0, 0, 54, 40, 640, -480_i32] {
            bmp.extend(n.to_le_bytes());
        }
        assert_eq!(folder.sides(&bmp), Some((640, 480)));
        let webp =
            |kind: &[u8], rest: &[u8]| [b"RIFF\0\0\0\0WEBP", kind, b"\0\0\0\0", rest].concat();
        let lossy = webp(b"VP8 ", b"\0\0\0\x9D\x01\x2A\x40\x01\xF0\x00");
        assert_eq!(folder.sides(&lossy), Some((320, 240)));
        let packed = (319_u32 | 239 << 14).to_le_bytes();
        let lossless = webp(b"VP8L", &[&[0x2F], &packed[..], &[0; 5]].concat());
        assert_eq!(folder.sides(&lossless), Some((320, 240)));
        let large = webp(b"VP8X", &[0, 0, 0, 0, 0x3F, 1, 0, 0xEF, 0, 0]);
        assert_eq!(folder.sides(&large), Some((320, 240)));
        // A large segment before the dimensions, like that of the thumbnail the camera adds.
        let mut jpeg = b"\xFF\xD8\xFF\xE1\xFF\xFF".to_vec();
        jpeg.resize(jpeg.len() + 0xFFFD, 0);
        jpeg.extend(b"\xFF\xC4\0\x04\0\0\xFF\xC2\0\x11\x08\x0B\xB8\x0F\xA0");
        assert_eq!(folder.sides(&jpeg), Some((4000, 3000)));
        for raw in [
            &b"\xFF\xD8\xFF"[..],
            b"RIFF",
            b"BM",
            b"\x89PNG",
            b"",
            b"nada",
        ] {
            assert_eq!(folder.sides(raw), None, "{raw:?}");
        }
    }
}
