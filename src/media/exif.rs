//! O que a câmera grava numa foto: o EXIF, que por dentro é um TIFF pequeno, e o XMP, em que os programas de fotos guardam as marcas e as estrelas.

use super::*;
use crate::calendar::{Clock, ticks_of};

/// Os números de um TIFF, que podem estar em qualquer das duas ordens. `get` traz um pedaço dele, porque a tabela pode estar no fim de um arquivo enorme.
pub struct Tiff<'a> {
    get: &'a mut dyn FnMut(usize, usize) -> Option<Vec<u8>>,
    is_big: bool,
}

/// Uma linha da tabela de um TIFF.
pub struct Entry {
    pub tag: u16,
    kind: u16,
    count: usize,
    /// Os valores, se couberem em quatro bytes, ou onde eles estão.
    held: Vec<u8>,
}

fn short(raw: &[u8], at: usize, is_big: bool) -> Option<u16> {
    if is_big { be16(raw, at) } else { le16(raw, at) }
}

fn long(raw: &[u8], at: usize, is_big: bool) -> Option<u32> {
    if is_big { be32(raw, at) } else { le32(raw, at) }
}

impl<'a> Tiff<'a> {
    /// Também diz onde está a primeira tabela.
    pub fn new(get: &'a mut dyn FnMut(usize, usize) -> Option<Vec<u8>>) -> Option<(Self, usize)> {
        let head = get(0, 8)?;
        let is_big = match head.get(..2)? {
            b"MM" => true,
            b"II" => false,
            _ => return None,
        };
        let first = long(&head, 4, is_big)? as usize;
        Some((Self { get, is_big }, first))
    }

    /// As linhas da tabela que começa aqui, e onde está a seguinte.
    pub fn table(&mut self, at: usize) -> Option<(Vec<Entry>, usize)> {
        let count = usize::from(short(&(self.get)(at, 2)?, 0, self.is_big)?);
        let raw = (self.get)(at + 2, count * 12)?;
        let mut out = Vec::new();
        for line in raw.as_chunks::<12>().0 {
            out.push(Entry {
                tag: short(line, 0, self.is_big)?,
                kind: short(line, 2, self.is_big)?,
                count: long(line, 4, self.is_big)? as usize,
                held: line[8..].to_vec(),
            });
        }
        let next = (self.get)(at + 2 + count * 12, 4);
        let next = next.and_then(|raw| long(&raw, 0, self.is_big));
        Some((out, next.unwrap_or(0) as usize))
    }

    pub fn bytes(&mut self, entry: &Entry) -> Option<Vec<u8>> {
        let size = entry.count.checked_mul(match entry.kind {
            3 | 8 => 2,
            4 | 9 | 11 | 13 => 4,
            5 | 10 | 12 => 8,
            _ => 1,
        })?;
        if size <= entry.held.len() {
            return Some(entry.held[..size].to_vec());
        }
        let at = long(&entry.held, 0, self.is_big)?;
        (self.get)(at as usize, size.min(MOST))
    }

    pub fn numbers(&mut self, entry: &Entry) -> Vec<f64> {
        let raw = self.bytes(entry).unwrap_or_default();
        let (is_big, kind) = (self.is_big, entry.kind);
        let long = |at| long(&raw, at, is_big);
        let one = |which: usize| {
            Some(match kind {
                1 | 7 => (*raw.get(which)?).into(),
                3 => short(&raw, which * 2, is_big)?.into(),
                4 | 13 => long(which * 4)?.into(),
                9 => f64::from(long(which * 4)? as i32),
                5 => f64::from(long(which * 8)?) / f64::from(long(which * 8 + 4)?),
                10 => f64::from(long(which * 8)? as i32) / f64::from(long(which * 8 + 4)? as i32),
                _ => return None,
            })
        };
        (0..entry.count.min(64)).map_while(one).collect()
    }

    pub fn number(&mut self, entry: &Entry) -> f64 {
        self.numbers(entry).first().copied().unwrap_or(0.0)
    }

    fn text(&mut self, entry: &Entry) -> String {
        let raw = self.bytes(entry).unwrap_or_default();
        // O que o Windows põe nas fotos vem com dois bytes em cada letra.
        if (0x9C9B..=0x9C9F).contains(&entry.tag) {
            let units = raw
                .as_chunks()
                .0
                .iter()
                .map(|pair| u16::from_le_bytes(*pair));
            return String::from_utf16_lossy(&units.collect::<Vec<_>>());
        }
        loose(&raw)
    }
}

/// `2024:06:15 10:30:00`, na hora do lugar em que a foto foi tirada. Sem saber que lugar era, vale a hora deste computador, como no Windows.
fn taken(text: &str) -> Option<Value> {
    let mut parts = text.split(|c: char| !c.is_ascii_digit());
    let mut clock: Clock = Default::default();
    for part in &mut clock {
        *part = parts.next()?.parse().ok()?;
    }
    let seconds = ticks_of(clock)? / 10_000_000;
    seconds.checked_sub(crate::build::EPOCH).map(Value::Date)
}

/// Lê um TIFF inteiro, que é o que há no EXIF de uma foto.
pub fn read(raw: &[u8], tags: &mut Tags) -> Option<()> {
    let mut get = |at: usize, count: usize| Some(raw.get(at..at.checked_add(count)?)?.to_vec());
    let (mut tiff, first) = Tiff::new(&mut get)?;
    let (main, _) = tiff.table(first)?;
    table(&mut tiff, &main, tags);
    Some(())
}

/// O que há numa das tabelas e na que ela aponta com os dados da câmera.
pub fn table(tiff: &mut Tiff, entries: &[Entry], tags: &mut Tags) {
    // Os textos do Windows são os que a pessoa escreveu, e valem mais do que os da câmera.
    for entry in entries {
        let field = match entry.tag {
            0x9C9B => names::TITLE,
            0x9C9C => names::COMMENT,
            0x9C9D => names::AUTHOR,
            0x9C9E => names::KEYWORDS,
            0x9C9F => names::SUBJECT,
            _ => continue,
        };
        tags.text(field, &tiff.text(entry));
    }
    for entry in entries {
        match entry.tag {
            0x010E => tags.text(names::TITLE, &tiff.text(entry)),
            0x010F => tags.text(names::MAKER, &tiff.text(entry)),
            0x0110 => tags.text(names::MODEL, &tiff.text(entry)),
            0x013B => tags.text(names::AUTHOR, &tiff.text(entry)),
            0x8298 => tags.text(names::COPYRIGHT, &tiff.text(entry)),
            0xA434 => tags.text(names::LENS, &tiff.text(entry)),
            0x0112 => tags.number(names::TURN, tiff.number(entry)),
            0x4746 => tags.number(names::RATING, tiff.number(entry)),
            0x829A => tags.number(names::EXPOSURE, tiff.number(entry)),
            0x829D => tags.number(names::APERTURE, tiff.number(entry)),
            0x8827 => tags.number(names::ISO, tiff.number(entry)),
            0x920A => tags.number(names::FOCAL, tiff.number(entry)),
            0x9003 => {
                if let Some(at) = taken(&tiff.text(entry)) {
                    tags.set(names::TAKEN, at);
                }
            }
            0x02BC => xmp(&tiff.bytes(entry).unwrap_or_default(), tags),
            0x8769 => {
                let at = tiff.number(entry) as usize;
                if let Some((mut inner, _)) = tiff.table(at) {
                    // Uma que apontasse para ela mesma daria voltas sem fim.
                    inner.retain(|entry| entry.tag != 0x8769);
                    table(tiff, &inner, tags);
                }
            }
            _ => {}
        }
    }
}

/// O que os programas de fotos guardam em XML. Aqui estão as marcas e as estrelas do digiKam, do darktable e do Lightroom.
pub fn xmp(raw: &[u8], tags: &mut Tags) {
    let xml = String::from_utf8_lossy(raw);
    for (name, field) in [
        ("dc:subject", names::KEYWORDS),
        ("dc:title", names::TITLE),
        ("dc:creator", names::AUTHOR),
        ("dc:description", names::SUBJECT),
        ("dc:rights", names::COPYRIGHT),
    ] {
        if tags.get(field).is_some() {
            continue;
        }
        for list in elements(&xml, name) {
            for item in elements(list, "rdf:li") {
                tags.more(field, &plain(item));
            }
        }
    }
    let rating = elements(&xml, "xmp:Rating").first().map(|text| plain(text));
    let rating = rating.or_else(|| {
        let at = xml.find("xmp:Rating=")? + "xmp:Rating=".len() + 1;
        Some(xml.get(at..at + 1)?.to_owned())
    });
    if let Some(rating) = rating.and_then(|text| text.parse::<u8>().ok()) {
        tags.number(names::RATING, rating.min(5));
    }
}

#[cfg(test)]
pub mod tests {
    use super::super::tests::{number, text};
    use super::*;

    /// Um EXIF com estas linhas: o número, o tipo, quantos e o valor.
    pub fn exif(is_big: bool, lines: &[(u16, u16, u32, Vec<u8>)]) -> Vec<u8> {
        let short = |n: u16| {
            if is_big {
                n.to_be_bytes()
            } else {
                n.to_le_bytes()
            }
        };
        let long = |n: u32| {
            if is_big {
                n.to_be_bytes()
            } else {
                n.to_le_bytes()
            }
        };
        let mut out = if is_big {
            b"MM".to_vec()
        } else {
            b"II".to_vec()
        };
        out.extend(short(42));
        out.extend(long(8));
        out.extend(short(lines.len() as u16));
        let mut extra: Vec<u8> = Vec::new();
        let start = 8 + 2 + lines.len() * 12 + 4;
        for (tag, kind, count, value) in lines {
            out.extend(short(*tag));
            out.extend(short(*kind));
            out.extend(long(*count));
            if value.len() <= 4 {
                let mut value = value.clone();
                value.resize(4, 0);
                out.extend(value);
            } else {
                out.extend(long((start + extra.len()) as u32));
                extra.extend(value);
            }
        }
        out.extend(long(0));
        out.extend(extra);
        out
    }

    #[test]
    fn camera_diz_como_a_foto_foi_tirada() {
        for is_big in [true, false] {
            let long = |n: u32| {
                if is_big {
                    n.to_be_bytes()
                } else {
                    n.to_le_bytes()
                }
            };
            let short = |n: u16| {
                if is_big {
                    n.to_be_bytes()
                } else {
                    n.to_le_bytes()
                }
            };
            let ratio = |a, b| [long(a), long(b)].concat();
            let raw = exif(
                is_big,
                &[
                    (0x010F, 2, 6, b"Canon\0".to_vec()),
                    (0x0112, 3, 1, short(6).to_vec()),
                    (0x829A, 5, 1, ratio(1, 125)),
                    (0x829D, 5, 1, ratio(28, 10)),
                    (0x8827, 3, 1, short(400).to_vec()),
                    (0x9003, 2, 20, b"2024:06:15 10:30:00\0".to_vec()),
                ],
            );
            let mut tags = Tags::default();
            read(&raw, &mut tags).unwrap();
            assert_eq!(text(&tags, names::MAKER), "Canon");
            assert_eq!(number(&tags, names::TURN), 6.0);
            assert_eq!(number(&tags, names::EXPOSURE), 1.0 / 125.0);
            assert_eq!(number(&tags, names::APERTURE), 2.8);
            assert_eq!(number(&tags, names::ISO), 400.0);
            let Some(Value::Date(at)) = tags.get(names::TAKEN) else {
                panic!("{tags:?}");
            };
            assert_eq!(crate::calendar::moment(*at), "2024-06-15 10:30:00");
        }
    }

    #[test]
    fn marcas_e_estrelas_vem_do_xmp() {
        let raw = br#"<rdf:Description xmp:Rating="4"><dc:subject><rdf:Bag><rdf:li>praia</rdf:li><rdf:li>f&#xE9;rias &amp; sol</rdf:li></rdf:Bag></dc:subject><dc:title><rdf:Alt><rdf:li xml:lang="x-default">Mar</rdf:li></rdf:Alt></dc:title>"#;
        let mut tags = Tags::default();
        xmp(raw, &mut tags);
        assert!(text(&tags, names::KEYWORDS).starts_with("praia; f"));
        assert_eq!(text(&tags, names::TITLE), "Mar");
        assert_eq!(number(&tags, names::RATING), 4.0);
    }
}
