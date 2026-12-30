//! O que uma foto, uma música, um vídeo ou um documento diz de si mesmo.
//!
//! No Windows quem lê isso é o próprio sistema. No Linux cada programa traz a sua biblioteca, e nenhuma delas dá para esperar que esteja no computador. Os leitores daqui só vão atrás do que a busca sabe perguntar: olham os cabeçalhos do arquivo, nunca a imagem nem o som, e param no primeiro valor que não faz sentido.
//!
//! As propriedades têm os nomes e as unidades do Windows, para `largura:` e `duração:` serem uma coisa só nos dois.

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

/// O maior pedaço que se lê de uma vez. Os cabeçalhos de um arquivo de verdade cabem com muita folga.
const MOST: usize = 4 << 20;
/// Um texto maior do que isto não é um título.
const LONGEST: usize = 4000;
/// Quantas partes de um arquivo se olham. Um feito para dar voltas não prende a leitura.
const PARTS: usize = 20_000;

/// Quantas unidades do Windows, de 100 ns, há num segundo.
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

/// O que se achou até agora. O primeiro valor de cada propriedade é o que vale.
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

    /// Um texto, sem o que os programas põem em volta para completar o espaço.
    fn text(&mut self, field: &'static str, text: &str) {
        let is_edge = |c: char| c.is_whitespace() || c == '\0' || c == '\u{FEFF}';
        let text = text.trim_matches(is_edge);
        if !text.is_empty() && text.len() <= LONGEST {
            let text = text.replace('\0', "; ");
            self.set(field, Value::Text(text));
        }
    }

    /// Mais um valor de uma propriedade que pode ter vários, como os artistas de uma música.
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

    /// O ano no começo de uma data, como em `2024-06-15`.
    fn year(&mut self, text: &str) {
        let digits = text.trim().get(..4).unwrap_or_default();
        if let Ok(year @ 1000..) = digits.parse::<u16>() {
            self.number(names::YEAR, year);
        }
    }

    /// O número de uma faixa, como em `3/12`.
    fn track(&mut self, text: &str) {
        let first = text.split('/').next().unwrap_or_default();
        if let Ok(track) = first.trim().parse::<u16>() {
            self.number(names::TRACK, track);
        }
    }

    fn seconds(&mut self, seconds: f64) {
        self.number(names::DURATION, (seconds * SECOND).round());
    }

    /// Quantos bits por segundo, quando o arquivo não diz: o que ele ocupa dividido pelo tempo.
    fn rate_from(&mut self, field: &'static str, bytes: u64) {
        if let Some(Value::Number(ticks)) = self.get(names::DURATION) {
            let rate = bytes as f64 * 8.0 * SECOND / ticks;
            self.number(field, rate.round());
        }
    }
}

/// O arquivo, com o que se lê dele em qualquer ordem.
struct Source<'a, F> {
    file: &'a mut F,
    len: u64,
}

impl<F: Read + Seek> Source<'_, F> {
    /// Até `count` bytes a partir de `at`. No fim do arquivo vêm menos.
    fn some(&mut self, at: u64, count: usize) -> Vec<u8> {
        let mut out = Vec::new();
        if at < self.len && self.file.seek(SeekFrom::Start(at)).is_ok() {
            // O que já veio antes de um erro continua valendo.
            _ = (&mut *self.file)
                .take(count.min(MOST) as u64)
                .read_to_end(&mut out);
        }
        out
    }

    /// Exatamente `count` bytes.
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

/// Um texto em UTF-8 ou, se não for, com um byte em cada letra.
fn loose(raw: &[u8]) -> String {
    match std::str::from_utf8(raw) {
        Ok(text) => text.to_owned(),
        Err(_) => raw.iter().map(|byte| char::from(*byte)).collect(),
    }
}

/// O que há dentro de cada elemento com este nome num XML. Serve para os poucos que se procuram aqui, que nunca têm outro igual dentro.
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

/// Um texto de XML sem as marcas nem os sinais escritos por extenso.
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

/// Lê o que o arquivo diz. O erro quer dizer que ninguém aqui conhece este formato, ou que ele não é o que o nome dele promete.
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
    // Numa música, o autor é quem canta.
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
            other => panic!("{field}: {other:?} em {tags:?}"),
        }
    }

    pub fn text<'a>(tags: &'a Tags, field: &str) -> &'a str {
        match tags.get(field) {
            Some(Value::Text(text)) => text,
            other => panic!("{field}: {other:?} em {tags:?}"),
        }
    }

    #[test]
    fn xml_entrega_o_que_se_procura() {
        let xml = "<a><dc:title>Um &amp; <b>dois</b></dc:title><dc:titles>não</dc:titles><dc:title x='1'>três</dc:title><dc:title>";
        let found: Vec<String> = elements(xml, "dc:title").into_iter().map(plain).collect();
        assert_eq!(found, ["Um & dois", "três"]);
    }

    /// Os dois sistemas têm de responder o mesmo sobre o mesmo arquivo. Com `SNOUT_AMOSTRAS`, uma pasta de fotos, músicas e vídeos também é comparada, e o que diferir só é contado.
    #[cfg(windows)]
    #[test]
    fn windows_diz_o_mesmo() {
        use crate::property;
        use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
        // SAFETY: a chamada só prepara esta thread, que termina com o teste.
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
        for name in ["foto.jpg", "som.wav"] {
            assert_eq!(compare(&folder.join(name)), []);
        }
        if let Ok(folder) = std::env::var("SNOUT_AMOSTRAS") {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                for (field, ours, theirs, shown) in compare(&path) {
                    let name = path.file_name().unwrap().display();
                    println!("{name}: {field}: {ours:?} e {theirs:?} ({shown})");
                }
            }
        }
    }

    /// Um arquivo cortado em qualquer ponto, ou com um byte trocado, pode não dizer nada, mas não pode derrubar quem o lê.
    #[test]
    fn arquivo_estragado_nao_derruba() {
        let samples: [(&str, &[u8]); 3] = [
            ("jpg", include_bytes!("../tests/foto.jpg")),
            ("wav", include_bytes!("../tests/som.wav")),
            ("docx", include_bytes!("../tests/carta.docx")),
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
