//! Procurar um texto dentro de um arquivo.
//!
//! Quem chama é sempre um processo da pessoa, com a permissão dela. O serviço nunca passa por aqui.
//!
//! O arquivo é lido em pedaços, em qualquer dos alfabetos que um texto costuma ter. Os documentos do Word, do Excel, do PowerPoint e do LibreOffice são abertos por [`crate::zip`]; PDF, RTF, e-mails e os documentos antigos do Office passam pelos leitores de texto do Windows, os mesmos da indexação dele.

use crate::com::{Object, This, check};
use crate::fold::{fold_into, push_code, utf16_into};
use crate::kind::extension;
use crate::pipe::wide;
use crate::zip;
use memchr::memmem::Finder;
use std::fs::File;
use std::io::{self, Read};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use windows_sys::Win32::Foundation::PROPERTYKEY;
use windows_sys::Win32::Globalization::{CP_ACP, MultiByteToWideChar};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN,
    FILE_FLAG_SEQUENTIAL_SCAN,
};
use windows_sys::Win32::System::Com::{CLSIDFromString, STGM_READ, STGM_SHARE_DENY_NONE};
use windows_sys::Win32::System::Registry::{HKEY_CLASSES_ROOT, RRF_RT_REG_SZ, RegGetValueW};
use windows_sys::Win32::UI::Shell::SHCreateStreamOnFileEx;
use windows_sys::core::{GUID, HRESULT, PCWSTR};

const PIECE: usize = 256 << 10;
/// Quanto do começo decide se o arquivo é um texto, e em que alfabeto.
const HEAD: usize = 64 << 10;
/// O texto que um leitor do Windows pode devolver de um arquivo só, em letras.
const MOST: usize = 256 << 20;

/// Como ler as letras do arquivo.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Coding {
    /// Descobrir pelo próprio arquivo, pular o que não é texto e abrir os documentos.
    #[default]
    Any,
    Ansi,
    Utf8,
    Utf16,
    /// Com os dois bytes de cada letra ao contrário.
    Utf16Big,
}

/// Se o conteúdo está só na nuvem, e ler seria baixar.
pub fn is_away(attributes: u32) -> bool {
    let away = FILE_ATTRIBUTE_OFFLINE
        | FILE_ATTRIBUTE_RECALL_ON_OPEN
        | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS;
    attributes & away != 0
}

/// Vários textos procurados numa passada só, aos pedaços. Os textos vêm como [`crate::fold::folded`] os deixa.
struct Hunt<'a> {
    wanted: Vec<Finder<'a>>,
    found: Vec<bool>,
    /// O fim do pedaço anterior, para um texto partido entre dois também ser achado.
    text: Vec<u8>,
    longest: usize,
}

impl<'a> Hunt<'a> {
    fn new(wanted: &[&'a [u8]]) -> Self {
        Self {
            wanted: wanted.iter().map(|text| Finder::new(*text)).collect(),
            found: vec![false; wanted.len()],
            text: Vec::new(),
            longest: wanted.iter().map(|text| text.len()).max().unwrap_or(0),
        }
    }

    fn is_done(&self) -> bool {
        self.found.iter().all(|found| *found)
    }

    /// Devolve se ainda falta achar algum.
    fn see(&mut self, text: &[u8]) -> bool {
        let old = self.text.len();
        self.text
            .drain(..old.saturating_sub(self.longest.saturating_sub(1)));
        // Quase todo texto grande é só de letras simples, e aí dá para baixar todas de uma vez.
        if text.is_ascii() {
            let start = self.text.len();
            self.text.extend(text);
            self.text[start..].make_ascii_lowercase();
        } else {
            fold_into(text, &mut self.text);
        }
        for (wanted, found) in self.wanted.iter().zip(&mut self.found) {
            *found = *found || wanted.find(&self.text).is_some();
        }
        !self.is_done()
    }
}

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

fn open(path: &Path) -> io::Result<File> {
    let mut how = File::options();
    how.read(true).custom_flags(FILE_FLAG_SEQUENTIAL_SCAN);
    how.open(path)
}

fn ending(path: &Path) -> Vec<u8> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    extension(name.as_bytes()).to_ascii_lowercase()
}

/// Procura cada um dos textos no arquivo.
pub fn find(path: &Path, wanted: &[&[u8]], coding: Coding) -> Sight {
    look(path, wanted, coding).unwrap_or(Sight::Unread)
}

fn look(path: &Path, wanted: &[&[u8]], coding: Coding) -> io::Result<Sight> {
    let about = std::fs::symlink_metadata(path)?;
    if is_away(about.file_attributes()) {
        return Ok(Sight::Unread);
    }
    let mut hunt = Hunt::new(wanted);
    if about.len() > 0 && !hunt.is_done() {
        let ending = ending(path);
        match pages(&ending).filter(|_| coding == Coding::Any) {
            Some(is_page) => packed(&mut open(path)?, is_page, &mut hunt)?,
            None if coding == Coding::Any && FOREIGN.contains(&ending.as_slice()) => {
                return Ok(Sight::Foreign);
            }
            None => plain(&mut open(path)?, coding, &mut hunt)?,
        }
    }
    Ok(Sight::Found(hunt.found))
}

/// O mesmo pelo leitor de texto que o Windows tem para este tipo de arquivo. A thread precisa ter ligado o COM.
pub fn find_inside(path: &Path, wanted: &[&[u8]]) -> io::Result<Vec<bool>> {
    let mut hunt = Hunt::new(wanted);
    if filtered(path, &ending(path), &mut hunt).is_err() {
        // Sem o leitor neste Windows, resta olhar o arquivo como ele é.
        hunt = Hunt::new(wanted);
        plain(&mut open(path)?, Coding::Any, &mut hunt)?;
    }
    Ok(hunt.found)
}

/// Os que têm um leitor no próprio Windows e que, lidos como texto, não diriam nada.
const FOREIGN: [&[u8]; 14] = [
    b"pdf", b"rtf", b"doc", b"dot", b"xls", b"xlt", b"xla", b"ppt", b"pps", b"pot", b"msg", b"eml",
    b"mht", b"mhtml",
];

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

/// Quantos bytes do fim são o começo de uma letra que continua no pedaço seguinte.
fn cut_letter(raw: &[u8]) -> usize {
    let tail = &raw[raw.len().saturating_sub(3)..];
    let Some(at) = tail.iter().rposition(|b| *b >= 0xC0) else {
        return 0;
    };
    let wanted = match tail[at] {
        0xF0.. => 4,
        0xE0.. => 3,
        _ => 2,
    };
    let here = tail.len() - at;
    if here < wanted { here } else { 0 }
}

/// Texto no alfabeto antigo deste Windows, em que cada letra é um byte.
fn widen(raw: &[u8], units: &mut Vec<u16>) {
    units.resize(raw.len(), 0);
    let (from, room) = (raw.len() as i32, units.len() as i32);
    // SAFETY: as duas pontas têm o tamanho informado, e nenhum alfabeto antigo gasta mais de uma unidade por byte.
    let len =
        unsafe { MultiByteToWideChar(CP_ACP, 0, raw.as_ptr(), from, units.as_mut_ptr(), room) };
    units.truncate(len as usize);
}

#[link(name = "query", kind = "raw-dylib")]
unsafe extern "system" {
    fn LoadIFilter(path: PCWSTR, outer: This, out: *mut This) -> HRESULT;
}

/// Um trecho do documento, como o Windows o descreve no filter.h.
#[repr(C)]
#[derive(Default)]
struct Chunk {
    id: u32,
    pause: i32,
    kind: u32,
    language: u32,
    set: GUID,
    how: u32,
    property: usize,
    source: u32,
    start: u32,
    len: u32,
}

/// O valor principal de uma chave da parte do registro em que os programas se apresentam.
fn registered(key: &str) -> io::Result<String> {
    let key = wide(key);
    let mut out = [0u16; 128];
    let mut size = size_of_val(&out) as u32;
    let none = std::ptr::null_mut();
    // SAFETY: a chave termina em zero, e o buffer tem o tamanho informado.
    let result = unsafe {
        let to = out.as_mut_ptr().cast();
        let name = std::ptr::null();
        RegGetValueW(
            HKEY_CLASSES_ROOT,
            key.as_ptr(),
            name,
            RRF_RT_REG_SZ,
            none,
            to,
            &mut size,
        )
    };
    if result != 0 {
        return Err(io::Error::from_raw_os_error(result as i32));
    }
    Ok(String::from_utf16_lossy(
        &out[..(size as usize / 2).saturating_sub(1)],
    ))
}

/// O leitor de texto deste tipo de arquivo, já com o arquivo dentro.
fn reader(path: &Path, ending: &[u8]) -> io::Result<Object> {
    type Initialize = unsafe extern "system" fn(This, This, u32) -> HRESULT;
    const WITH_STREAM: GUID = GUID::from_u128(0xb824b49d_22ac_4161_ac8a_9916e8fa3f7f);
    let units = wide(&path.to_string_lossy());
    // SAFETY: os textos terminam em zero, `Initialize` é o método 3 de IInitializeWithStream no propsys.h, e os objetos vivem durante as chamadas.
    unsafe {
        let ready = Object::from(|out| LoadIFilter(units.as_ptr(), std::ptr::null_mut(), out));
        if let Ok(filter) = ready {
            return filter.query(&FILTER);
        }
        // O de PDF só aceita o arquivo já aberto, e a função de cima não sabe fazer isso.
        let ending = String::from_utf8_lossy(ending);
        let handler = registered(&format!(".{ending}\\PersistentHandler"))?;
        let place = "PersistentAddinsRegistered\\{89BCB740-6119-101A-BCB7-00DD010655AF}";
        let class = wide(&registered(&format!("CLSID\\{handler}\\{place}"))?);
        let mut id = GUID::from_u128(0);
        check(CLSIDFromString(class.as_ptr(), &mut id))?;
        let filter = Object::create(&id, &FILTER)?;
        let how = STGM_READ | STGM_SHARE_DENY_NONE;
        let none = std::ptr::null_mut();
        let stream =
            Object::from(|out| SHCreateStreamOnFileEx(units.as_ptr(), how, 0, 0, none, out))?;
        let start = filter.query(&WITH_STREAM)?;
        let initialize: Initialize = start.method(3);
        check(initialize(start.raw(), stream.raw(), how))?;
        Ok(filter)
    }
}

const FILTER: GUID = GUID::from_u128(0x89bcb740_6119_101a_bcb7_00dd010655af);

/// O texto do documento pelo leitor que o Windows tem para este tipo. A thread precisa ter ligado o COM.
fn filtered(path: &Path, ending: &[u8], hunt: &mut Hunt) -> io::Result<()> {
    type Init = unsafe extern "system" fn(This, u32, u32, *const PROPERTYKEY, *mut u32) -> HRESULT;
    type GetChunk = unsafe extern "system" fn(This, *mut Chunk) -> HRESULT;
    type GetText = unsafe extern "system" fn(This, *mut u32, *mut u16) -> HRESULT;
    /// Parágrafos, linhas, traços e espaços do jeito de sempre, e o que o arquivo diz de si mesmo.
    const HOW: u32 = 1 | 2 | 4 | 8 | 16 | 32;
    const IS_TEXT: u32 = 1;
    const NO_MORE_CHUNKS: HRESULT = 0x8004_1700_u32 as HRESULT;
    /// Um trecho que não dá para ler não impede os seguintes.
    const SKIPS: [HRESULT; 3] = [
        0x8004_1705_u32 as HRESULT,
        0x8004_1707_u32 as HRESULT,
        0x8004_1708_u32 as HRESULT,
    ];
    let filter = reader(path, ending)?;
    let mut text = Vec::new();
    let mut total = 0;
    // SAFETY: as posições são as de IFilter no filter.h: Init 3, GetChunk 4 e GetText 5. O texto tem o tamanho informado, e o objeto só é usado nesta thread.
    unsafe {
        let (init, chunk): (Init, GetChunk) = (filter.method(3), filter.method(4));
        let get: GetText = filter.method(5);
        let mut flags = 0;
        check(init(filter.raw(), HOW, 0, std::ptr::null(), &mut flags))?;
        // Um leitor com defeito poderia dar o mesmo trecho para sempre.
        for _ in 0..1_000_000 {
            let mut now = Chunk::default();
            match chunk(filter.raw(), &mut now) {
                NO_MORE_CHUNKS => return Ok(()),
                skip if SKIPS.contains(&skip) => continue,
                result => check(result)?,
            }
            if now.kind & IS_TEXT == 0 {
                continue;
            }
            if now.pause != 0 && !hunt.see(b"\n") {
                return Ok(());
            }
            loop {
                let mut room = [0u16; 4096];
                let mut len = room.len() as u32;
                if get(filter.raw(), &mut len, room.as_mut_ptr()) < 0 || len == 0 {
                    break;
                }
                let words = &room[..(len as usize).min(room.len())];
                text.clear();
                utf16_into(words, &mut text);
                total += words.len();
                if !hunt.see(&text) || total > MOST {
                    return Ok(());
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fold::folded;
    use std::path::PathBuf;
    use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            // SAFETY: a chamada só prepara esta thread, que termina com o teste.
            unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) };
            let path = std::env::temp_dir().join(format!("snout-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn has(&self, name: &str, data: &[u8], wanted: &[&str], coding: Coding) -> Vec<bool> {
            let path = self.0.join(name);
            std::fs::write(&path, data).unwrap();
            let folded: Vec<Vec<u8>> = wanted.iter().map(|w| folded(w.as_bytes())).collect();
            let wanted: Vec<&[u8]> = folded.iter().map(Vec::as_slice).collect();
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
        assert_eq!(find(&path, &[b"nada"], Coding::Any), Sight::Unread);
    }

    #[test]
    fn rtf_e_pdf_passam_pelo_leitor_do_windows() {
        let folder = Folder::new("filtros");
        let rich = br"{\rtf1\ansi Carta para a {\b diretoria} da empresa\par Fim}";
        let wanted = ["carta para a diretoria", "rtf1"];
        let found = folder.has("a.rtf", rich, &wanted, Coding::Any);
        assert_eq!(found, [true, false]);
        let page = include_bytes!("../tests/texto.pdf");
        let wanted = ["contrato de aluguel", "helvetica"];
        let found = folder.has("a.pdf", page, &wanted, Coding::Any);
        assert_eq!(found, [true, false]);
    }

    /// Procurar não pode baixar os arquivos de ninguém.
    #[test]
    fn arquivo_so_na_nuvem_nao_e_lido() {
        use windows_sys::Win32::Storage::FileSystem::SetFileAttributesW;
        let folder = Folder::new("nuvem-conteudo");
        let found = folder.has("a.txt", b"segredo", &["segredo"], Coding::Any);
        assert_eq!(found, [true]);
        let path = folder.0.join("a.txt");
        let units = wide(path.to_str().unwrap());
        // SAFETY: o caminho termina em zero.
        let ok = unsafe { SetFileAttributesW(units.as_ptr(), FILE_ATTRIBUTE_OFFLINE) };
        assert_ne!(ok, 0);
        assert_eq!(find(&path, &[b"segredo"], Coding::Any), Sight::Unread);
    }
}
