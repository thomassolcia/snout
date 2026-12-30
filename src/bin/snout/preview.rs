//! What the preview pane shows of a file: the image, the page of a PDF or the start of the text.
//!
//! `crate::reader` is what waits for the turn and forgets old requests.

use crate::actions::with_zero;
use crate::explorer::{is_away, with_com};
use crate::icons;
use crate::image::{FROM_CACHE, Image, Picture, THUMBNAIL};
use crate::pdf;
use crate::reader::{self, START, Why, Wish, is_odd, kind};
use snout::com::{Object, This, check};
use snout::kind::{Kind, extension};
use std::ffi::OsString;
use std::io::Read;
use std::os::windows::ffi::OsStringExt;
use windows_sys::Win32::Foundation::{PROPERTYKEY, SIZE};
use windows_sys::Win32::Globalization::{CP_ACP, MultiByteToWideChar};
use windows_sys::Win32::Storage::FileSystem::{GetFileAttributesW, INVALID_FILE_ATTRIBUTES};
use windows_sys::Win32::UI::Shell::SHCreateItemFromParsingName;
use windows_sys::core::{GUID, HRESULT};

const ITEM: GUID = GUID::from_u128(0x7e9fb0d3_919f_4307_ab2e_9b1860310c93);
const IMAGE: GUID = GUID::from_u128(0x6444048f_4c8b_11d1_8b70_080036b11a03);
const VIDEO: GUID = GUID::from_u128(0x64440491_4c8b_11d1_8b70_080036b11a03);
const MEDIA: GUID = GUID::from_u128(0x64440490_4c8b_11d1_8b70_080036b11a03);

pub enum Body {
    Image(Image),
    /// The page and how many there are.
    Page(Image, u32, u32),
    /// The start of the text, and whether anything was left out.
    Text(Vec<u16>, bool),
    Icon(Option<Image>, Why),
}

pub struct Found {
    pub body: Body,
    /// Width and height of an image or a video.
    pub sides: Option<(u32, u32)>,
    /// The duration in seconds.
    pub lasts: Option<u64>,
}

/// Reads whatever can be shown. It may take long, and the thread must have started COM.
fn load(wish: &Wish) -> Found {
    let row = &wish.row;
    let ending = extension(&row.name).to_ascii_lowercase();
    let bare = |why| Found {
        body: Body::Icon(icons::of_type(&ending, row.is_dir, wish.icon), why),
        sides: None,
        lasts: None,
    };
    if row.is_dir {
        return bare(Why::Folder);
    }
    let path = with_zero(&row.path());
    // SAFETY: the path ends in zero.
    let attributes = unsafe { GetFileAttributesW(path.as_ptr()) };
    if attributes == INVALID_FILE_ATTRIBUTES {
        return bare(Why::Unknown);
    }
    let thumbnail = |how| {
        let (cx, cy) = wish.room;
        let picture = Picture::of_file(&path, SIZE { cx, cy }, THUMBNAIL | how);
        picture.ok().map(|p| Body::Image(Image::Picture(p)))
    };
    let whole = |body| {
        let (sides, lasts) = about(&path);
        Found { body, sides, lasts }
    };
    if is_away(attributes) {
        return thumbnail(FROM_CACHE).map_or_else(
            || bare(Why::Away),
            |body| Found {
                body,
                sides: None,
                lasts: None,
            },
        );
    }
    if row.size == 0 {
        return bare(Why::Empty);
    }
    if icons::is_own(&ending) {
        let icon = icons::of_file(&path, &ending, wish.icon);
        return icon.map_or_else(
            || bare(Why::Unknown),
            |icon| Found {
                body: Body::Icon(Some(icon), Why::Unknown),
                sides: None,
                lasts: None,
            },
        );
    }
    if ending == b"pdf" {
        let page = pdf::page(&path[..path.len() - 1], wish.page, wish.room.0, wish.room.1);
        return page.map_or_else(
            |_| bare(Why::Unknown),
            |page| Found {
                body: Body::Page(Image::Picture(page.picture), page.at, page.count),
                sides: None,
                lasts: None,
            },
        );
    }
    let text = || {
        // Inside it is a text, but full of formatting commands.
        let is_plain = ending != b"rtf";
        is_plain.then(|| start(&path)).flatten()
    };
    let is_media = matches!(
        kind(row),
        Kind::Picture | Kind::Video | Kind::Audio | Kind::Archive
    );
    // An SVG drawing has no thumbnail on Windows, and TypeScript code has the extension of a video type.
    let body = if is_media {
        thumbnail(0).or_else(text)
    } else {
        text().or_else(|| thumbnail(0))
    };
    body.map_or_else(|| bare(Why::Unknown), whole)
}

/// The start of a text file, or `None` if it can't be opened or isn't text.
fn start(path: &[u16]) -> Option<Body> {
    let path = OsString::from_wide(&path[..path.len() - 1]);
    let file = std::fs::File::open(path).ok()?;
    let mut raw = Vec::with_capacity(START + 1);
    file.take(START as u64 + 1).read_to_end(&mut raw).ok()?;
    let is_cut = raw.len() > START;
    raw.truncate(START);
    Some(Body::Text(words(&raw)?, is_cut))
}

/// The bytes of a text file as the Windows edit control wants them, or `None` if they don't belong to a text. The end may be cut in the middle of a letter.
fn words(raw: &[u8]) -> Option<Vec<u16>> {
    let wide = |rest: &[u8], unit: fn([u8; 2]) -> u16| {
        let pairs = rest.as_chunks().0.iter();
        pairs.map(|pair| unit(*pair)).collect::<Vec<u16>>()
    };
    let units = match raw {
        [0xFF, 0xFE, rest @ ..] => wide(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => wide(rest, u16::from_be_bytes),
        [0xEF, 0xBB, 0xBF, rest @ ..] => narrow(rest)?,
        _ => narrow(raw)?,
    };
    let mut out = Vec::with_capacity(units.len() + units.len() / 16);
    let mut before = 0;
    for unit in units {
        const RETURN: u16 = b'\r' as u16;
        const LINE: u16 = b'\n' as u16;
        // The control only breaks a line with both characters together, and a zero would end the text there.
        match unit {
            LINE if before == RETURN => {}
            LINE | RETURN => out.extend([RETURN, LINE]),
            0 => out.push(b' ' as u16),
            _ => out.push(unit),
        }
        before = unit;
    }
    Some(out)
}

/// Text with one byte or more per letter: UTF-8 or, if it isn't, this Windows's old code page.
fn narrow(raw: &[u8]) -> Option<Vec<u16>> {
    if raw.iter().any(|b| is_odd(*b)) {
        return None;
    }
    match std::str::from_utf8(raw) {
        Ok(text) => return Some(text.encode_utf16().collect()),
        Err(error) if error.error_len().is_none() => {
            let good = std::str::from_utf8(&raw[..error.valid_up_to()]).ok()?;
            return Some(good.encode_utf16().collect());
        }
        Err(_) => {}
    }
    let mut out = vec![0; raw.len()];
    let (from, room) = (raw.len() as i32, out.len() as i32);
    // SAFETY: both ends have the size given, and no old code page uses more than one unit per byte.
    let len = unsafe { MultiByteToWideChar(CP_ACP, 0, raw.as_ptr(), from, out.as_mut_ptr(), room) };
    out.truncate(len as usize);
    (len > 0).then_some(out)
}

/// The dimensions and the duration, as Explorer would show them.
fn about(path: &[u16]) -> (Option<(u32, u32)>, Option<u64>) {
    type GetSmall = unsafe extern "system" fn(This, *const PROPERTYKEY, *mut u32) -> HRESULT;
    type GetLarge = unsafe extern "system" fn(This, *const PROPERTYKEY, *mut u64) -> HRESULT;
    let none = std::ptr::null_mut();
    // SAFETY: the path ends in zero. The positions are those of IShellItem2 in shobjidl_core.h: GetUInt32 18 and GetUInt64 19.
    unsafe {
        let item = Object::from(|o| SHCreateItemFromParsingName(path.as_ptr(), none, &ITEM, o));
        let Ok(item) = item else { return (None, None) };
        let (small, large): (GetSmall, GetLarge) = (item.method(18), item.method(19));
        let side = |fmtid, pid| {
            let mut n = 0;
            check(small(item.raw(), &PROPERTYKEY { fmtid, pid }, &mut n)).ok()?;
            (n > 0).then_some(n)
        };
        let sides = |group| side(group, 3).zip(side(group, 4));
        let mut lasts = 0;
        let key = PROPERTYKEY {
            fmtid: MEDIA,
            pid: 3,
        };
        let has_time = check(large(item.raw(), &key, &mut lasts)).is_ok();
        // In units of 100 nanoseconds.
        let lasts = lasts.div_ceil(10_000_000);
        let sides = sides(IMAGE).or_else(|| sides(VIDEO));
        (sides, (has_time && lasts > 0).then_some(lasts))
    }
}

pub type Reader = reader::Reader<Found>;

/// `notify` is called from another thread when there is something to fetch.
pub fn start_reader(notify: impl Fn() + Send + 'static) -> Reader {
    Reader::start(load, with_com, notify)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::tests::Com;
    use snout::protocol::Row;
    use std::path::{Path, PathBuf};

    fn text(raw: &[u8]) -> Option<String> {
        words(raw).map(|units| String::from_utf16(&units).unwrap())
    }

    #[test]
    fn text_is_recognized_in_any_encoding() {
        let same = "ação\r\nfim";
        assert_eq!(text("ação\nfim".as_bytes()).as_deref(), Some(same));
        assert_eq!(
            text("\u{FEFF}ação\r\nfim".as_bytes()).as_deref(),
            Some(same)
        );
        let wide: Vec<u16> = "\u{FEFF}ação\rfim".encode_utf16().collect();
        let little: Vec<u8> = wide.iter().flat_map(|u| u.to_le_bytes()).collect();
        let big: Vec<u8> = wide.iter().flat_map(|u| u.to_be_bytes()).collect();
        assert_eq!(text(&little).as_deref(), Some(same));
        assert_eq!(text(&big).as_deref(), Some(same));
        // The code page from before UTF-8, in which each letter is one byte.
        let old = text(b"a\xE7\xE3o").unwrap();
        assert_eq!(old.chars().count(), 4);
        assert!(!old.contains('\u{FFFD}'));
    }

    #[test]
    fn letter_cut_at_the_end_does_not_spoil_the_text() {
        let raw = "não há".as_bytes();
        assert_eq!(text(&raw[..raw.len() - 1]).as_deref(), Some("não h"));
    }

    #[test]
    fn what_is_not_text_is_refused() {
        for raw in [&b"MZ\x90\x00\x03"[..], b"\x89PNG\r\n\x1a\n", b"ID3\x04\x00"] {
            assert_eq!(text(raw), None, "{raw:?}");
        }
        // Terminal colors get through.
        assert!(text(b"\x1b[32mok\x1b[0m").is_some());
    }

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("snout-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn wish(&self, name: &str, data: &[u8]) -> Wish {
            std::fs::write(self.0.join(name), data).unwrap();
            wish(&self.0, name, data.len() as u64)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn wish(folder: &Path, name: &str, size: u64) -> Wish {
        Wish {
            row: Row {
                name: name.into(),
                folder: folder.to_str().unwrap().into(),
                size,
                ..Default::default()
            },
            room: (120, 90),
            icon: 48,
            page: 0,
        }
    }

    /// A blue BMP image, which Windows can open.
    fn bitmap(wide: u32, tall: u32) -> Vec<u8> {
        let mut raw = b"BM".to_vec();
        let points = wide * tall * 4;
        for n in [54 + points, 0, 54, 40, wide, tall, 32 << 16 | 1, 0, points] {
            raw.extend(n.to_le_bytes());
        }
        raw.extend([0; 16]);
        raw.extend((0..wide * tall).flat_map(|_| 0xFF20_80F0_u32.to_le_bytes()));
        raw
    }

    #[test]
    fn each_type_shows_its_own_way() {
        let _com = Com::start();
        let folder = Folder::new("painel");
        let photo = load(&folder.wish("praia.bmp", &bitmap(400, 100)));
        let Body::Image(Image::Picture(picture)) = &photo.body else {
            panic!("the picture did not show");
        };
        assert_eq!((picture.wide, picture.tall), (120, 30));
        assert_eq!((photo.sides, photo.lasts), (Some((400, 100)), None));

        let note = load(&folder.wish("nota.txt", "olá\nmundo".as_bytes()));
        let hello: Vec<u16> = "olá\r\nmundo".encode_utf16().collect();
        assert!(matches!(&note.body, Body::Text(text, false) if *text == hello));
        // The extension is that of a video, but what is inside is code.
        let code = load(&folder.wish("tela.ts", b"export const x = 1;"));
        assert!(matches!(code.body, Body::Text(_, false)));
        let long = load(&folder.wish("longo.log", &[b'a'; START + 1]));
        assert!(matches!(&long.body, Body::Text(text, true) if text.len() == START));

        let why = |found: Found| match found.body {
            Body::Icon(icon, why) => (icon.is_some(), why),
            _ => panic!("it should be only the icon"),
        };
        let odd = folder.wish("dados.qualquercoisa", &[0, 1, 2, 3]);
        assert_eq!(why(load(&odd)), (true, Why::Unknown));
        assert_eq!(why(load(&folder.wish("nada.txt", b""))), (true, Why::Empty));
        let rich = folder.wish("carta.rtf", br"{\rtf1 oi}");
        assert_eq!(why(load(&rich)).1, Why::Unknown);
        assert_eq!(why(load(&wish(&folder.0, "sumiu.txt", 3))).1, Why::Unknown);
        let mut inside = wish(&folder.0, "", 0);
        inside.row.is_dir = true;
        assert_eq!(why(load(&inside)), (true, Why::Folder));
    }

    /// A file that is only in the cloud can't be downloaded just because someone passed over it.
    #[test]
    fn cloud_only_file_is_not_opened() {
        use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_OFFLINE, SetFileAttributesW};
        let _com = Com::start();
        let folder = Folder::new("nuvem");
        let away = folder.wish("nota.txt", b"segredo");
        let path = with_zero(&away.row.path());
        // SAFETY: the path ends in zero.
        assert_ne!(
            unsafe { SetFileAttributesW(path.as_ptr(), FILE_ATTRIBUTE_OFFLINE) },
            0
        );
        let found = load(&away);
        assert!(matches!(found.body, Body::Icon(Some(_), Why::Away)));
    }
}
