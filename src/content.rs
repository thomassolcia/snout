//! Procurar um texto dentro de um arquivo.
//!
//! Quem chama é sempre um processo da pessoa, com a permissão dela. O serviço nunca passa por aqui.
//!
//! O arquivo é lido em pedaços, em qualquer dos alfabetos que um texto costuma ter. Os documentos do Word, do Excel, do PowerPoint e do LibreOffice são abertos por [`crate::zip`]. PDF, RTF, e-mails e os documentos antigos do Office mudam de um sistema para o outro: no Windows passam pelos leitores de texto dele, os mesmos da indexação, e no Linux pelos daqui e pelo `pdftotext`.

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
/// Quanto do começo decide se o arquivo é um texto, e em que alfabeto.
const HEAD: usize = 64 << 10;

/// O que [`find`] conseguiu.
#[derive(Debug, PartialEq)]
pub enum Sight {
    /// Quais dos textos estão lá.
    Found(Vec<bool>),
    /// Não deu para ler, ou o arquivo está só na nuvem.
    Unread,
    /// O texto deste só sai por um leitor que não é nosso. Quem quiser chama [`find_inside`], num processo que possa cair.
    Foreign,
}

fn ending(path: &Path) -> Vec<u8> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    extension(name.as_bytes()).to_ascii_lowercase()
}

/// Procura cada um dos textos no arquivo.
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

/// O mesmo pelo leitor de texto que o sistema tem para este tipo de arquivo. No Windows a thread precisa ter ligado o COM.
pub fn find_inside(path: &Path, wanted: &[&Needle]) -> io::Result<Vec<bool>> {
    let mut hunt = Hunt::new(wanted);
    if let Err(e) = filtered(path, &ending(path), &mut hunt) {
        // No Linux quem lê já tentou isso, e um PDF olhado por fora só diria que o texto não está lá.
        if cfg!(unix) {
            return Err(e);
        }
        // Sem o leitor neste Windows, resta olhar o arquivo como ele é.
        hunt = Hunt::new(wanted);
        plain(&mut open(path)?, Coding::Any, &mut hunt)?;
    }
    hunt.end().ok_or_else(|| io::ErrorKind::TimedOut.into())
}

/// Num documento que é um ZIP, quais partes dele têm o texto.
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
        // O fim de uma parte e o começo da outra não são um texto só.
        hunt.see(b"\n");
    }
    Ok(())
}

/// Tira as marcas de um XML e deixa o texto. O estado atravessa os pedaços, que podem acabar no meio de uma marca.
#[derive(Default)]
struct Strip {
    /// A marca ou a entidade que está sendo lida.
    held: Vec<u8>,
    place: Place,
    /// O valor desta célula é só o número de um texto que está em outra parte.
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

/// O alfabeto de um texto, pelo começo dele, e quanto pular. `None` se não for um texto.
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
        // Um texto comum em UTF-16 tem um zero em quase toda letra, sempre do mesmo lado.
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
        // O começo pode ter acabado no meio de uma letra.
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
        // O que ficou partido no fim de um pedaço vai para o começo do seguinte.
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
            // SAFETY: a chamada só prepara esta thread, que termina com o teste.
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
                Sight::Unread => panic!("{name} não foi lido"),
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
    fn acha_em_qualquer_alfabeto_sem_ligar_para_maiusculas_e_acentos() {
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
            assert_eq!(found, [true, true, false], "amostra {at}");
        }
        // Quem diz o alfabeto é obedecido, mesmo num arquivo que não é texto.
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

    /// O pedaço que é lido de cada vez acaba em qualquer lugar, até no meio de uma letra.
    #[test]
    fn texto_na_divisa_entre_dois_pedacos_e_achado() {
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

    /// Num arquivo o começo e o fim são os de cada linha, em qualquer alfabeto.
    #[test]
    fn jeito_de_comparar_vale_dentro_do_arquivo() {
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
    fn documento_e_lido_por_dentro() {
        let folder = Folder::new("documentos");
        let letter = include_bytes!("../tests/carta.docx");
        let wanted = [
            "prezado senhor joão & família",
            "linha 400 do",
            "nao conta",
            "w:p",
            "familiaaten",
        ];
        let found = folder.has("carta.docx", letter, &wanted, Coding::Any);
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
        // Um que diz ser documento e não é fica como não lido, e não como quem não tem o texto.
        let path = folder.0.join("falso.docx");
        std::fs::write(&path, b"nada disso").unwrap();
        assert_eq!(find(&path, &[&needle("nada")], Coding::Any), Sight::Unread);
    }

    #[test]
    fn rtf_e_pdf_passam_por_quem_os_conhece() {
        let folder = Folder::new("filtros");
        let rich = br"{\rtf1\ansi Carta para a {\b diretoria} da empresa\par Fim}";
        let wanted = ["carta para a diretoria", "rtf1"];
        let found = folder.has("a.rtf", rich, &wanted, Coding::Any);
        assert_eq!(found, [true, false]);
        #[cfg(unix)]
        if !has_reader() {
            return;
        }
        let page = include_bytes!("../tests/texto.pdf");
        let wanted = ["contrato de aluguel", "helvetica"];
        let found = folder.has("a.pdf", page, &wanted, Coding::Any);
        assert_eq!(found, [true, false]);
    }

    /// Procurar não pode baixar os arquivos de ninguém.
    #[cfg(windows)]
    #[test]
    fn arquivo_so_na_nuvem_nao_e_lido() {
        use crate::pipe::wide;
        use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_OFFLINE, SetFileAttributesW};
        let folder = Folder::new("nuvem-conteudo");
        let found = folder.has("a.txt", b"segredo", &["segredo"], Coding::Any);
        assert_eq!(found, [true]);
        let path = folder.0.join("a.txt");
        let units = wide(path.to_str().unwrap());
        // SAFETY: o caminho termina em zero.
        let ok = unsafe { SetFileAttributesW(units.as_ptr(), FILE_ATTRIBUTE_OFFLINE) };
        assert_ne!(ok, 0);
        assert_eq!(
            find(&path, &[&needle("segredo")], Coding::Any),
            Sight::Unread
        );
    }
}
