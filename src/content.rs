//! Searching for a text inside a file.
//!
//! The caller is always a process of the user, with their permission. The service never goes through here.
//!
//! The file is read in pieces, in any of the encodings a text usually has. Word, Excel, PowerPoint and LibreOffice documents are opened by [`crate::zip`]. PDF, RTF, emails and the old Office documents differ from one system to the other: on Windows they go through its text readers, the same ones indexing uses, and on Linux through the ones here and through `pdftotext`.

#[cfg(any(unix, test))]
mod mail;
#[cfg(any(unix, test))]
mod rich;
#[cfg(windows)]
mod system;
#[cfg(unix)]
#[path = "linux/content.rs"]
mod system;

#[cfg(windows)]
pub use self::system::is_away;
#[cfg(all(unix, test))]
pub(crate) use self::system::tests::has_reader;
use self::system::{FOREIGN, filtered, has_inside, is_here, widen};
pub(crate) use self::system::{can_read, open};
use crate::fold::{push_code, utf16_into};
use crate::kind::extension;
use crate::local::Coding;
use crate::needle::{Hunt, Needle, cut_letter};
use crate::zip;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

const PIECE: usize = 256 << 10;
/// How much of the start decides whether the file is a text, and in which encoding.
const HEAD: usize = 64 << 10;

/// What [`find`] managed to do.
#[derive(Debug, PartialEq)]
pub enum Sight {
    /// Which of the texts are there.
    Found(Vec<bool>),
    /// It could not be read, or the file is only in the cloud.
    Unread,
    /// The text of this one only comes out through a reader that is not ours. Whoever wants it calls [`find_inside`], in a process that is allowed to crash.
    Foreign,
}

fn ending(path: &Path) -> Vec<u8> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    extension(name.as_bytes()).to_ascii_lowercase()
}

/// Searches for each of the texts in the file.
pub fn find(path: &Path, wanted: &[&Needle], coding: Coding) -> Sight {
    look(path, wanted, coding).unwrap_or(Sight::Unread)
}

fn look(path: &Path, wanted: &[&Needle], coding: Coding) -> io::Result<Sight> {
    let about = std::fs::symlink_metadata(path)?;
    if !is_here(&about) {
        return Ok(Sight::Unread);
    }
    let mut hunt = Hunt::new(wanted);
    if has_inside(&about) && !hunt.is_done() {
        let ending = ending(path);
        match pages(&ending).filter(|_| coding == Coding::Any) {
            Some(is_page) => packed(&mut open(path)?, is_page, &mut hunt)?,
            None if coding == Coding::Any && FOREIGN.contains(&ending.as_slice()) => {
                return Ok(Sight::Foreign);
            }
            None => plain(&mut open(path)?, coding, &mut hunt)?,
        }
    }
    Ok(hunt.end().map_or(Sight::Unread, Sight::Found))
}

/// The same through the text reader the system has for this type of file. On Windows the thread must have initialized COM.
pub fn find_inside(path: &Path, wanted: &[&Needle]) -> io::Result<Vec<bool>> {
    let mut hunt = Hunt::new(wanted);
    if let Err(e) = filtered(path, &ending(path), &mut hunt) {
        // On Linux the reader has already tried that, and a PDF looked at from outside would only say the text is not there.
        if cfg!(unix) {
            return Err(e);
        }
        // Without the reader on this Windows, what is left is to look at the file as it is.
        hunt = Hunt::new(wanted);
        plain(&mut open(path)?, Coding::Any, &mut hunt)?;
    }
    hunt.end().ok_or_else(|| io::ErrorKind::TimedOut.into())
}

/// In a document that is a ZIP, which parts of it have the text.
fn pages(ending: &[u8]) -> Option<fn(&str) -> bool> {
    Some(match ending {
        b"docx" | b"docm" | b"dotx" | b"dotm" => |name| {
            let page = name.strip_prefix("word/").unwrap_or_default();
            let kinds = [
                "document",
                "header",
                "footer",
                "footnotes",
                "endnotes",
                "comments",
            ];
            page.ends_with(".xml") && kinds.iter().any(|kind| page.starts_with(kind))
        },
        b"xlsx" | b"xlsm" | b"xltx" | b"xltm" => |name| {
            name == "xl/sharedStrings.xml"
                || name.starts_with("xl/worksheets/sheet")
                || name.starts_with("xl/comments")
        },
        b"pptx" | b"pptm" | b"ppsx" | b"ppsm" | b"potx" => |name| {
            name.ends_with(".xml")
                && (name.starts_with("ppt/slides/") || name.starts_with("ppt/notesSlides/"))
        },
        b"odt" | b"ods" | b"odp" | b"odg" | b"ott" | b"ots" | b"otp" => {
            |name| name == "content.xml"
        }
        b"epub" => |name| {
            [".xhtml", ".html", ".htm"]
                .iter()
                .any(|end| name.ends_with(end))
        },
        _ => return None,
    })
}

fn packed(file: &mut File, is_page: fn(&str) -> bool, hunt: &mut Hunt) -> io::Result<()> {
    for part in zip::parts(file)?.iter().filter(|part| is_page(&part.name)) {
        let mut strip = Strip::default();
        let mut text = Vec::new();
        zip::open(file, part, |piece| {
            text.clear();
            strip.see(piece, &mut text);
            hunt.see(&text)
        })?;
        if hunt.is_done() {
            break;
        }
        // The end of one part and the start of the other are not a single text.
        hunt.see(b"\n");
    }
    Ok(())
}

/// Removes the tags of an XML and leaves the text. The state carries across the pieces, which can end in the middle of a tag.
#[derive(Default)]
struct Strip {
    /// The tag or entity being read.
    held: Vec<u8>,
    place: Place,
    /// The value of this cell is only the number of a text that is in another part.
    is_index: bool,
    is_value: bool,
}

#[derive(Default, PartialEq)]
enum Place {
    #[default]
    Text,
    Tag,
    Entity,
}

impl Strip {
    fn see(&mut self, mut raw: &[u8], out: &mut Vec<u8>) {
        while let Some(first) = raw.first() {
            match self.place {
                Place::Text => {
                    let end = memchr::memchr2(b'<', b'&', raw).unwrap_or(raw.len());
                    if !(self.is_index && self.is_value) {
                        out.extend(&raw[..end]);
                    }
                    if let Some(sign) = raw.get(end) {
                        self.place = if *sign == b'<' {
                            Place::Tag
                        } else {
                            Place::Entity
                        };
                        self.held.clear();
                    }
                    raw = &raw[raw.len().min(end + 1)..];
                }
                Place::Tag => {
                    let end = memchr::memchr(b'>', raw).unwrap_or(raw.len());
                    let room = 200usize.saturating_sub(self.held.len());
                    self.held.extend(&raw[..end.min(room)]);
                    if end < raw.len() {
                        self.end_tag(out);
                        self.place = Place::Text;
                    }
                    raw = &raw[raw.len().min(end + 1)..];
                }
                Place::Entity => {
                    raw = &raw[1..];
                    if *first == b';' {
                        end_entity(&self.held, out);
                        self.place = Place::Text;
                    } else if self.held.len() > 10 {
                        self.place = Place::Text;
                    } else {
                        self.held.push(*first);
                    }
                }
            }
        }
    }

    fn end_tag(&mut self, out: &mut Vec<u8>) {
        let is_end = |b: &u8| b.is_ascii_whitespace() || *b == b'/';
        let is_close = self.held.first() == Some(&b'/');
        let tag = &self.held[is_close as usize..];
        let name = tag.split(is_end).next().unwrap_or_default();
        let name = name.rsplit(|b| *b == b':').next().unwrap_or_default();
        match name {
            b"c" => self.is_index = !is_close && memchr::memmem::find(tag, b"t=\"s\"").is_some(),
            b"v" => self.is_value = !is_close,
            _ => {}
        }
        let breaks: [&[u8]; 14] = [
            b"p",
            b"h",
            b"h1",
            b"h2",
            b"h3",
            b"li",
            b"td",
            b"div",
            b"si",
            b"c",
            b"br",
            b"cr",
            b"title",
            b"line-break",
        ];
        if (is_close || self.held.ends_with(b"/")) && breaks.contains(&name) {
            out.push(b'\n');
        } else if name == b"tab" || name == b"s" && !is_close {
            out.push(b' ');
        }
    }
}

fn end_entity(name: &[u8], out: &mut Vec<u8>) {
    let number =
        |text: &[u8], base| u32::from_str_radix(std::str::from_utf8(text).ok()?, base).ok();
    let code = match name {
        b"amp" => Some(u32::from(b'&')),
        b"lt" => Some(u32::from(b'<')),
        b"gt" => Some(u32::from(b'>')),
        b"quot" => Some(u32::from(b'"')),
        b"apos" => Some(u32::from(b'\'')),
        b"nbsp" => Some(u32::from(b' ')),
        [b'#', b'x' | b'X', rest @ ..] => number(rest, 16),
        [b'#', rest @ ..] => number(rest, 10),
        _ => None,
    };
    if let Some(code) = code.filter(|code| *code < 0x11_0000) {
        push_code(out, code);
    }
}

/// The encoding of a text, from its start, and how much to skip. `None` if it is not a text.
fn guess(head: &[u8]) -> Option<(Coding, usize)> {
    match head {
        [0xFF, 0xFE, ..] => return Some((Coding::Utf16, 2)),
        [0xFE, 0xFF, ..] => return Some((Coding::Utf16Big, 2)),
        [0xEF, 0xBB, 0xBF, ..] => return Some((Coding::Utf8, 3)),
        _ => {}
    }
    let zeros = |start: usize| {
        let side = head.iter().skip(start).step_by(2);
        side.filter(|b| **b == 0).count()
    };
    let (even, odd) = (zeros(0), zeros(1));
    if even + odd > 0 {
        // Ordinary text in UTF-16 has a zero in almost every character, always on the same side.
        let half = head.len() / 2;
        return if odd * 2 > half && even * 20 < half {
            Some((Coding::Utf16, 0))
        } else if even * 2 > half && odd * 20 < half {
            Some((Coding::Utf16Big, 0))
        } else {
            None
        };
    }
    let is_odd = |b: &&u8| matches!(**b, 1..=8 | 14..=26 | 28..=31);
    if head.iter().filter(is_odd).count() * 100 > head.len() {
        return None;
    }
    let coding = match std::str::from_utf8(head) {
        Ok(_) => Coding::Utf8,
        // The start may have ended in the middle of a character.
        Err(e) if e.error_len().is_none() => Coding::Utf8,
        Err(_) => Coding::Ansi,
    };
    Some((coding, 0))
}

fn plain(file: &mut impl Read, coding: Coding, hunt: &mut Hunt) -> io::Result<()> {
    let mut raw = Vec::with_capacity(PIECE + 4);
    file.take(HEAD as u64).read_to_end(&mut raw)?;
    let (coding, skip) = match coding {
        Coding::Any => match guess(&raw) {
            Some(found) => found,
            None => return Ok(()),
        },
        given => (given, 0),
    };
    raw.drain(..skip);
    let (mut units, mut text) = (Vec::new(), Vec::new());
    loop {
        // What was split at the end of a piece goes to the start of the next.
        let whole = match coding {
            Coding::Utf8 | Coding::Any => raw.len() - cut_letter(&raw),
            Coding::Utf16 | Coding::Utf16Big => raw.len() & !1,
            Coding::Ansi => raw.len(),
        };
        let is_going = match coding {
            Coding::Utf8 | Coding::Any => hunt.see(&raw[..whole]),
            Coding::Ansi if raw.is_ascii() => hunt.see(&raw),
            _ => {
                units.clear();
                let pairs = raw.as_chunks().0.iter();
                match coding {
                    Coding::Ansi => widen(&raw, &mut units),
                    Coding::Utf16Big => units.extend(pairs.map(|pair| u16::from_be_bytes(*pair))),
                    _ => units.extend(pairs.map(|pair| u16::from_le_bytes(*pair))),
                }
                text.clear();
                utf16_into(&units, &mut text);
                hunt.see(&text)
            }
        };
        if !is_going {
            return Ok(());
        }
        raw.drain(..whole);
        if file.take(PIECE as u64).read_to_end(&mut raw)? == 0 {
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::how::How;
    use std::path::PathBuf;

    fn needle(text: &str) -> Needle {
        Needle::new(text, &How::default()).flatten().unwrap()
    }

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            #[cfg(windows)]
            // SAFETY: the call only prepares this thread, which ends with the test.
            unsafe {
                use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
                CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32)
            };
            let path = std::env::temp_dir().join(format!("snout-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn has(&self, name: &str, data: &[u8], wanted: &[&str], coding: Coding) -> Vec<bool> {
            let path = self.0.join(name);
            std::fs::write(&path, data).unwrap();
            let needles: Vec<Needle> = wanted.iter().map(|text| needle(text)).collect();
            let wanted: Vec<&Needle> = needles.iter().collect();
            match find(&path, &wanted, coding) {
                Sight::Found(found) => found,
                Sight::Foreign => find_inside(&path, &wanted).unwrap(),
                Sight::Unread => panic!("{name} was not read"),
            }
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn spelled(text: &str, turn: fn(u16) -> [u8; 2]) -> Vec<u8> {
        text.encode_utf16().flat_map(turn).collect()
    }

    #[test]
    fn finds_in_any_encoding_ignoring_case_and_accents() {
        let folder = Folder::new("alfabetos");
        let text = "Prezado João,\r\nsegue a AÇÃO de março.\r\n";
        let old: Vec<u8> = text.chars().map(|c| c as u32 as u8).collect();
        let samples = [
            text.as_bytes().to_vec(),
            format!("\u{FEFF}{text}").into_bytes(),
            spelled(&format!("\u{FEFF}{text}"), u16::to_le_bytes),
            spelled(&format!("\u{FEFF}{text}"), u16::to_be_bytes),
            spelled(text, u16::to_le_bytes),
            spelled(text, u16::to_be_bytes),
            old,
        ];
        for (at, raw) in samples.iter().enumerate() {
            let wanted = ["ação DE marco", "joao", "abril"];
            let found = folder.has("a.txt", raw, &wanted, Coding::Any);
            assert_eq!(found, [true, true, false], "sample {at}");
        }
        // Whoever states the encoding is obeyed, even in a file that is not text.
        let mut binary = vec![0, 1, 2, 0, 0, 3];
        binary.extend("segredo".as_bytes());
        for (coding, is_found) in [
            (Coding::Any, false),
            (Coding::Utf8, true),
            (Coding::Ansi, true),
            (Coding::Utf16, false),
        ] {
            let found = folder.has("a.bin", &binary, &["segredo"], coding);
            assert_eq!(found, [is_found], "{coding:?}");
        }
    }

    /// The piece read each time ends anywhere, even in the middle of a character.
    #[test]
    fn text_on_the_boundary_between_two_pieces_is_found() {
        let folder = Folder::new("divisas");
        for start in [HEAD, HEAD + PIECE] {
            for back in 0..12 {
                let mut raw = vec![b'.'; start - back];
                raw.extend("ação ímpar".as_bytes());
                raw.extend(vec![b'.'; 50]);
                let wanted = ["acao impar", "...acao", "nada"];
                let found = folder.has("a.txt", &raw, &wanted, Coding::Any);
                assert_eq!(found, [true, true, false], "{start} - {back}");
            }
        }
    }

    /// In a file the start and the end are those of each line, in any encoding.
    #[test]
    fn comparison_options_apply_inside_the_file() {
        let folder = Folder::new("jeitos");
        let text = "Rio Grande\r\nTotal: 1.234,00\r\no trio elétrico\r\n";
        let how = How::default();
        let all = [
            ("Rio", How { case: true, ..how }, true),
            ("rio", How { case: true, ..how }, true),
            ("RIO", How { case: true, ..how }, false),
            (
                "eletrico",
                How {
                    accents: true,
                    ..how
                },
                false,
            ),
            (r"^total: [\d.,]+$", How { regex: true, ..how }, true),
            (r"grande.*total", How { regex: true, ..how }, false),
        ];
        let mut needles = Vec::new();
        for (text, how, _) in &all {
            needles.push(Needle::new(text, how).flatten().unwrap());
        }
        let needles: Vec<&Needle> = needles.iter().collect();
        let wanted: Vec<bool> = all.iter().map(|one| one.2).collect();
        let samples = [
            text.as_bytes().to_vec(),
            spelled(&format!("\u{FEFF}{text}"), u16::to_le_bytes),
        ];
        let path = folder.0.join("a.txt");
        for raw in samples {
            std::fs::write(&path, raw).unwrap();
            let found = find(&path, &needles, Coding::Any);
            assert_eq!(found, Sight::Found(wanted.clone()));
        }
    }

    #[test]
    fn document_is_read_inside() {
        let folder = Folder::new("documentos");
        let letter = include_bytes!("../tests/letter.docx");
        let wanted = [
            "prezado senhor joão & família",
            "linha 400 do",
            "nao conta",
            "w:p",
            "familiaaten",
        ];
        let found = folder.has("letter.docx", letter, &wanted, Coding::Any);
        assert_eq!(found, [true, true, false, false, false]);

        let sheet = zip::tests::stored(&[
            (
                "xl/sharedStrings.xml",
                b"<sst><si><t>Aluguel</t></si><si><t>Luz</t></si></sst>",
            ),
            (
                "xl/worksheets/sheet1.xml",
                br#"<row><c r="A1" t="s"><v>777</v></c><c r="B1"><v>1850.5</v></c></row>"#,
            ),
        ]);
        let wanted = ["aluguel", "1850.5", "777"];
        let found = folder.has("contas.xlsx", &sheet, &wanted, Coding::Any);
        let why = "o número de um texto não é um valor";
        assert_eq!(found, [true, true, false], "{why}");
        let slides = zip::tests::stored(&[(
            "ppt/slides/slide1.xml",
            b"<a:p><a:r><a:t>Metas de </a:t></a:r><a:r><a:t>2027</a:t></a:r></a:p>",
        )]);
        let found = folder.has("a.pptx", &slides, &["metas de 2027"], Coding::Any);
        assert_eq!(found, [true]);
        let open = zip::tests::stored(&[(
            "content.xml",
            "<text:p>Ata da<text:s/>reunião</text:p>".as_bytes(),
        )]);
        let found = folder.has("a.odt", &open, &["ata da reuniao"], Coding::Any);
        assert_eq!(found, [true]);
        // One that claims to be a document and is not stays as unread, and not as one that lacks the text.
        let path = folder.0.join("falso.docx");
        std::fs::write(&path, b"nada disso").unwrap();
        assert_eq!(find(&path, &[&needle("nada")], Coding::Any), Sight::Unread);
    }

    #[test]
    fn rtf_and_pdf_go_through_those_that_know_them() {
        let folder = Folder::new("filtros");
        let rich = br"{\rtf1\ansi Carta para a {\b diretoria} da empresa\par Fim}";
        let wanted = ["carta para a diretoria", "rtf1"];
        let found = folder.has("a.rtf", rich, &wanted, Coding::Any);
        assert_eq!(found, [true, false]);
        #[cfg(unix)]
        if !has_reader() {
            return;
        }
        let page = include_bytes!("../tests/text.pdf");
        let wanted = ["contrato de aluguel", "helvetica"];
        let found = folder.has("a.pdf", page, &wanted, Coding::Any);
        assert_eq!(found, [true, false]);
    }

    /// Searching must not download anyone's files.
    #[cfg(windows)]
    #[test]
    fn cloud_only_file_is_not_read() {
        use crate::pipe::wide;
        use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_OFFLINE, SetFileAttributesW};
        let folder = Folder::new("nuvem-conteudo");
        let found = folder.has("a.txt", b"segredo", &["segredo"], Coding::Any);
        assert_eq!(found, [true]);
        let path = folder.0.join("a.txt");
        let units = wide(path.to_str().unwrap());
        // SAFETY: the path ends in zero.
        let ok = unsafe { SetFileAttributesW(units.as_ptr(), FILE_ATTRIBUTE_OFFLINE) };
        assert_ne!(ok, 0);
        assert_eq!(
            find(&path, &[&needle("segredo")], Coding::Any),
            Sight::Unread
        );
    }
}
