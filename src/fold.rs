//! Comparing names without telling apart case or accents.
//!
//! The names are in UTF-8. Since NTFS accepts malformed UTF-16, a lone surrogate becomes the three bytes it would have in UTF-8 (WTF-8), so the code here works with bytes and never assumes a valid `str`.

use std::cmp::Ordering;

/// Letters from U+00C0 to U+017F already in lowercase and without accent, in code order.
const LATIN: &str = concat!(
    "aaaaaaæceeeeiiii",
    "ðnooooo×øuuuuyþß",
    "aaaaaaæceeeeiiii",
    "ðnooooo÷øuuuuyþy",
    "aaaaaaccccccccdd",
    "đđeeeeeeeeeegggg",
    "gggghhħħiiiiiiii",
    "iıĳĳjjkkĸllllllŀ",
    "ŀłłnnnnnnŉŋŋoooo",
    "ooœœrrrrrrssssss",
    "ssttttŧŧuuuuuuuu",
    "uuuuwwyyyzzzzzzſ",
);

const LATIN_FIRST: u32 = 0xC0;
const LATIN_LEN: usize = 0x180 - 0xC0;

static LATIN_TABLE: [u16; LATIN_LEN] = latin_table();

const fn latin_table() -> [u16; LATIN_LEN] {
    let bytes = LATIN.as_bytes();
    let mut table = [0u16; LATIN_LEN];
    let mut i = 0;
    let mut n = 0;
    while i < bytes.len() {
        if bytes[i] < 0x80 {
            table[n] = bytes[i] as u16;
            i += 1;
        } else {
            table[n] = ((bytes[i] as u16 & 0x1F) << 6) | (bytes[i + 1] as u16 & 0x3F);
            i += 2;
        }
        n += 1;
    }
    assert!(n == LATIN_LEN);
    table
}

/// Reads a code point from `bytes[at]`. An invalid byte is returned as itself, so as never to get stuck or lose position.
pub(crate) fn decode(bytes: &[u8], at: usize) -> (u32, usize) {
    let b0 = bytes[at] as u32;
    let next = |i: usize| bytes.get(at + i).map_or(0, |b| *b as u32 & 0x3F);
    let left = bytes.len() - at;
    match b0 {
        0xC0..=0xDF if left >= 2 => ((b0 & 0x1F) << 6 | next(1), 2),
        0xE0..=0xEF if left >= 3 => ((b0 & 0x0F) << 12 | next(1) << 6 | next(2), 3),
        0xF0..=0xF7 if left >= 4 => (
            (b0 & 0x07) << 18 | next(1) << 12 | next(2) << 6 | next(3),
            4,
        ),
        _ => (b0, 1),
    }
}

pub fn push_code(out: &mut Vec<u8>, code: u32) {
    match code {
        0..0x80 => out.push(code as u8),
        0x80..0x800 => out.extend([0xC0 | (code >> 6) as u8, 0x80 | (code & 0x3F) as u8]),
        0x800..0x10000 => out.extend([
            0xE0 | (code >> 12) as u8,
            0x80 | (code >> 6 & 0x3F) as u8,
            0x80 | (code & 0x3F) as u8,
        ]),
        _ => out.extend([
            0xF0 | (code >> 18) as u8,
            0x80 | (code >> 12 & 0x3F) as u8,
            0x80 | (code >> 6 & 0x3F) as u8,
            0x80 | (code & 0x3F) as u8,
        ]),
    }
}

/// `None` for combining accents, which vanish in the comparison.
fn fold_code(code: u32) -> Option<u32> {
    match code {
        0..0x80 => Some((code as u8).to_ascii_lowercase() as u32),
        0x80..0xC0 => Some(code),
        0xC0..0x180 => Some(LATIN_TABLE[(code - LATIN_FIRST) as usize] as u32),
        0x300..0x370 => None,
        _ => Some(
            char::from_u32(code)
                .and_then(|c| c.to_lowercase().next())
                .map_or(code, |c| c as u32),
        ),
    }
}

/// What is ignored when comparing. The ordinary search always uses the first one, which is the comparable form; the others are for those who ask for more rigor in a term.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Form {
    /// Without case and without accents.
    #[default]
    Loose,
    /// With case, without accents.
    Case,
    /// With accents, without case.
    Accents,
    /// Character by character.
    Exact,
    /// Only the unaccented letters, A to Z, have uppercase equal to lowercase.
    Ascii,
}

impl Form {
    pub fn new(case: bool, accents: bool) -> Self {
        match (case, accents) {
            (false, false) => Self::Loose,
            (true, false) => Self::Case,
            (false, true) => Self::Accents,
            (true, true) => Self::Exact,
        }
    }

    pub fn keeps_case(self) -> bool {
        matches!(self, Self::Case | Self::Exact)
    }

    pub fn with_case(self, case: bool) -> Self {
        Self::new(case, !matches!(self, Self::Loose | Self::Case))
    }

    /// `None` for the combining accent that does not count.
    pub fn code(self, code: u32) -> Option<u32> {
        let letter = char::from_u32(code);
        let lower = || {
            letter
                .and_then(|c| c.to_lowercase().next())
                .map_or(code, u32::from)
        };
        match self {
            Self::Loose => fold_code(code),
            Self::Exact => Some(code),
            Self::Accents => Some(lower()),
            Self::Ascii if code < 0x80 => Some((code as u8).to_ascii_lowercase().into()),
            Self::Ascii => Some(code),
            Self::Case => {
                let base = fold_code(code)?;
                let is_upper = letter.is_some_and(char::is_uppercase);
                let upper = || char::from_u32(base).and_then(|c| c.to_uppercase().next());
                Some(if is_upper {
                    upper().map_or(base, u32::from)
                } else {
                    base
                })
            }
        }
    }

    /// Appends to `out` how `raw` looks in this form.
    pub fn write(self, raw: &[u8], out: &mut Vec<u8>) {
        self.write_with_places(raw, out, |_, _| ());
    }

    /// The same as [`folded_with_places`], in this form.
    pub fn with_places(self, raw: &[u8]) -> (Vec<u8>, Vec<usize>) {
        let (mut out, mut places) = (Vec::new(), Vec::new());
        self.write_with_places(raw, &mut out, |len, at| places.resize(len, at));
        places.push(raw.len());
        (out, places)
    }

    fn write_with_places(self, raw: &[u8], out: &mut Vec<u8>, mut each: impl FnMut(usize, usize)) {
        let mut i = 0;
        while i < raw.len() {
            let (code, len) = decode(raw, i);
            if let Some(code) = self.code(code) {
                push_code(out, code);
                each(out.len(), i);
            }
            i += len;
        }
    }
}

/// Appends to `out` the comparable form of `raw`.
pub fn fold_into(raw: &[u8], out: &mut Vec<u8>) {
    let mut i = 0;
    while i < raw.len() {
        let b = raw[i];
        if b < 0x80 {
            out.push(b.to_ascii_lowercase());
            i += 1;
        } else {
            let (code, len) = decode(raw, i);
            if let Some(code) = fold_code(code) {
                push_code(out, code);
            }
            i += len;
        }
    }
}

pub fn folded(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len());
    fold_into(raw, &mut out);
    out
}

/// The comparable form and, for each byte of it, where in the original the character that produced it starts. The last place is the end of the original.
pub fn folded_with_places(raw: &[u8]) -> (Vec<u8>, Vec<usize>) {
    let (mut out, mut places) = (
        Vec::with_capacity(raw.len()),
        Vec::with_capacity(raw.len() + 1),
    );
    let mut i = 0;
    while i < raw.len() {
        let (code, len) = decode(raw, i);
        if let Some(code) = fold_code(code) {
            push_code(&mut out, code);
            places.resize(out.len(), i);
        }
        i += len;
    }
    places.push(raw.len());
    (out, places)
}

struct Folded<'a> {
    raw: &'a [u8],
    at: usize,
}

impl Iterator for Folded<'_> {
    type Item = u32;

    fn next(&mut self) -> Option<u32> {
        while self.at < self.raw.len() {
            let (code, len) = decode(self.raw, self.at);
            self.at += len;
            if let Some(code) = fold_code(code) {
                return Some(code);
            }
        }
        None
    }
}

/// Order of names in the index: first the comparable form, then the original bytes, so that different names never tie.
pub fn cmp_names(a: &[u8], b: &[u8]) -> Ordering {
    let common = a.len().min(b.len());
    let mut i = 0;
    while i < common && a[i] < 0x80 && b[i] < 0x80 {
        let (x, y) = (a[i].to_ascii_lowercase(), b[i].to_ascii_lowercase());
        if x != y {
            return x.cmp(&y);
        }
        i += 1;
    }
    let left = Folded { raw: a, at: i };
    let right = Folded { raw: b, at: i };
    left.cmp(right).then_with(|| a.cmp(b))
}

/// Converts a UTF-16LE name from NTFS.
pub fn utf16le_into(raw: &[u8], out: &mut Vec<u8>) {
    let units = raw.as_chunks().0.iter();
    push_units(units.map(|pair| u16::from_le_bytes(*pair)), out);
}

/// The same with a name that already came in 16-bit units.
pub fn utf16_into(units: &[u16], out: &mut Vec<u8>) {
    push_units(units.iter().copied(), out);
}

fn push_units(units: impl Iterator<Item = u16>, out: &mut Vec<u8>) {
    let mut units = units.map(|unit| unit as u32).peekable();
    while let Some(first) = units.next() {
        if first < 0x80 {
            out.push(first as u8);
            continue;
        }
        if (0xD800..0xDC00).contains(&first)
            && let Some(second) = units.next_if(|u| (0xDC00..0xE000).contains(u))
        {
            push_code(out, 0x10000 + ((first - 0xD800) << 10) + (second - 0xDC00));
            continue;
        }
        push_code(out, first);
    }
}
/// The way back, to hand a name to Windows exactly as it is on disk. It does not add the final zero.
pub fn to_utf16(raw: &[u8]) -> Vec<u16> {
    let mut out = Vec::with_capacity(raw.len() + 1);
    let mut i = 0;
    while i < raw.len() {
        let (code, len) = decode(raw, i);
        i += len;
        match code {
            0..0x10000 => out.push(code as u16),
            0x10000..0x110000 => {
                let rest = code - 0x10000;
                out.extend([0xD800 | (rest >> 10) as u16, 0xDC00 | (rest & 0x3FF) as u16]);
            }
            _ => out.push(0xFFFD),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fold(s: &str) -> String {
        String::from_utf8(folded(s.as_bytes())).unwrap()
    }

    #[test]
    fn ignores_case_and_accents() {
        assert_eq!(fold("Relatório de AÇÃO.PDF"), "relatorio de acao.pdf");
        assert_eq!(fold("ŽLUŤOUČKÝ"), "zlutoucky");
        assert_eq!(fold("ПРИВЕТ"), "привет");
        assert_eq!(fold("日本語.txt"), "日本語.txt");
    }

    #[test]
    fn each_form_keeps_what_it_promises() {
        let write = |form: Form, text: &str| {
            let (out, places) = form.with_places(text.as_bytes());
            let mut same = Vec::new();
            form.write(text.as_bytes(), &mut same);
            assert_eq!(out, same);
            assert_eq!(places.len(), out.len() + 1);
            String::from_utf8(out).unwrap()
        };
        let text = "Ação É cafe\u{301} ПРИВЕТ";
        assert_eq!(write(Form::Loose, text), fold(text));
        assert_eq!(write(Form::Case, text), "Acao E cafe ПРИВЕТ");
        assert_eq!(write(Form::Accents, text), "ação é cafe\u{301} привет");
        assert_eq!(write(Form::Exact, text), text);
        assert_eq!(write(Form::Ascii, text), "ação É cafe\u{301} ПРИВЕТ");
        for form in [Form::Loose, Form::Case, Form::Accents, Form::Exact] {
            assert!(form.with_case(true).keeps_case() && !form.with_case(false).keeps_case());
            assert_eq!(form.with_case(form.keeps_case()), form);
        }
    }

    #[test]
    fn combining_accent_equals_the_composed_one() {
        assert_eq!(fold("cafe\u{301}"), fold("café"));
    }

    #[test]
    fn order_ignores_case_but_never_ties_different_names() {
        assert_eq!(cmp_names(b"abc", b"ABD"), Ordering::Less);
        assert_eq!(cmp_names(b"B", b"a"), Ordering::Greater);
        assert_eq!(cmp_names(b"abc", b"ABC"), Ordering::Greater);
        assert_eq!(cmp_names("é".as_bytes(), b"f"), Ordering::Less);
        assert_eq!(cmp_names(b"a", b"a"), Ordering::Equal);
    }

    #[test]
    fn order_agrees_with_the_comparable_form() {
        let names = [
            "Zeta", "ábaco", "abacate", "a.b", "a-b", "É", "eco", "日", "z",
        ];
        for a in names {
            for b in names {
                let by_fold = folded(a.as_bytes())
                    .cmp(&folded(b.as_bytes()))
                    .then_with(|| a.cmp(b));
                assert_eq!(cmp_names(a.as_bytes(), b.as_bytes()), by_fold, "{a} x {b}");
            }
        }
    }

    #[test]
    fn utf16_with_emoji_and_lone_surrogate() {
        let encode = |units: &[u16]| {
            let raw: Vec<u8> = units.iter().flat_map(|u| u.to_le_bytes()).collect();
            let mut out = Vec::new();
            utf16le_into(&raw, &mut out);
            out
        };
        let emoji: Vec<u16> = "a🎉é".encode_utf16().collect();
        assert_eq!(encode(&emoji), "a🎉é".as_bytes());
        assert_eq!(
            encode(&[0x61, 0xD83C, 0x62]),
            [0x61, 0xED, 0xA0, 0xBC, 0x62]
        );
    }

    #[test]
    fn utf16_comes_back_the_same_as_on_disk() {
        for text in ["", "a.txt", "ação 日本 🎉"] {
            let units: Vec<u16> = text.encode_utf16().collect();
            assert_eq!(to_utf16(text.as_bytes()), units);
        }
        let mut lone = Vec::new();
        utf16le_into(&[0x61, 0, 0x3C, 0xD8, 0x62, 0], &mut lone);
        assert_eq!(to_utf16(&lone), [0x61, 0xD83C, 0x62]);
    }

    #[test]
    fn places_point_to_the_original_character() {
        for text in ["", "abc", "Ação 日本 🎉.TXT", "cafe\u{301} x"] {
            let (fold, places) = folded_with_places(text.as_bytes());
            assert_eq!(fold, folded(text.as_bytes()));
            assert_eq!(places.len(), fold.len() + 1);
            assert!(places.iter().all(|p| text.is_char_boundary(*p)), "{text}");
        }
        // The lone accent has no character in the comparable form, so it stays with the previous one.
        assert_eq!(folded_with_places("e\u{301}x".as_bytes()).1, [0, 3, 4]);
    }

    #[test]
    fn invalid_bytes_do_not_hang() {
        for raw in [
            &[0xFFu8][..],
            &[0xE2, 0x82],
            &[0xC3],
            &[0x80, 0x80],
            &[0xF7, 0xBF, 0xBF, 0xBF],
        ] {
            to_utf16(raw);
            folded(raw);
            assert_eq!(cmp_names(raw, raw), Ordering::Equal);
        }
    }

    /// The table is written by hand, so what checks it is the decomposition of Windows itself.
    #[cfg(windows)]
    #[test]
    fn latin_table_matches_the_windows_decomposition() {
        use windows_sys::Win32::Globalization::{NormalizationD, NormalizeString};
        for code in 0xC0u32..0x180 {
            let source = [code as u16];
            let mut out = [0u16; 8];
            let n =
                unsafe { NormalizeString(NormalizationD, source.as_ptr(), 1, out.as_mut_ptr(), 8) };
            assert!(n > 0);
            let base = char::from_u32(out[0] as u32).unwrap();
            let expected = base.to_lowercase().next().unwrap() as u32;
            assert_eq!(fold_code(code), Some(expected), "U+{code:04X}");
        }
    }
}
