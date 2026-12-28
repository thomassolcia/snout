//! Comparação de nomes sem diferenciar maiúsculas nem acentos.
//!
//! Os nomes ficam em UTF-8. Como o NTFS aceita UTF-16 malformado, um surrogate solto vira os três bytes que teria em UTF-8 (WTF-8), e por isso o código aqui trabalha com bytes e nunca assume `str` válido.

use std::cmp::Ordering;

/// Letras de U+00C0 a U+017F já em minúsculas e sem acento, na ordem dos códigos.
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

/// Lê um código a partir de `bytes[at]`. Byte inválido é devolvido como ele mesmo, para nunca travar nem perder posição.
fn decode(bytes: &[u8], at: usize) -> (u32, usize) {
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

/// `None` para os acentos combinantes, que somem na comparação.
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

/// Acrescenta a `out` a forma comparável de `raw`.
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

/// A forma comparável e, para cada byte dela, onde começa no original a letra que o gerou. O último lugar é o fim do original.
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

/// Ordem dos nomes no índice: primeiro a forma comparável, depois os bytes originais, para que nomes diferentes nunca empatem.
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

/// Converte um nome UTF-16LE do NTFS.
pub fn utf16le_into(raw: &[u8], out: &mut Vec<u8>) {
    let units = raw.as_chunks().0.iter();
    push_units(units.map(|pair| u16::from_le_bytes(*pair)), out);
}

/// O mesmo com um nome que já veio em unidades de 16 bits.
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
/// O caminho de volta, para entregar um nome ao Windows exatamente como ele está no disco. Não acrescenta o zero do fim.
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
    fn ignora_maiusculas_e_acentos() {
        assert_eq!(fold("Relatório de AÇÃO.PDF"), "relatorio de acao.pdf");
        assert_eq!(fold("ŽLUŤOUČKÝ"), "zlutoucky");
        assert_eq!(fold("ПРИВЕТ"), "привет");
        assert_eq!(fold("日本語.txt"), "日本語.txt");
    }

    #[test]
    fn acento_combinante_equivale_ao_composto() {
        assert_eq!(fold("cafe\u{301}"), fold("café"));
    }

    #[test]
    fn ordem_nao_diferencia_caixa_mas_nunca_empata_nomes_diferentes() {
        assert_eq!(cmp_names(b"abc", b"ABD"), Ordering::Less);
        assert_eq!(cmp_names(b"B", b"a"), Ordering::Greater);
        assert_eq!(cmp_names(b"abc", b"ABC"), Ordering::Greater);
        assert_eq!(cmp_names("é".as_bytes(), b"f"), Ordering::Less);
        assert_eq!(cmp_names(b"a", b"a"), Ordering::Equal);
    }

    #[test]
    fn ordem_combina_com_a_forma_comparavel() {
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
    fn utf16_com_emoji_e_surrogate_solto() {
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
    fn utf16_volta_igual_ao_do_disco() {
        for text in ["", "a.txt", "ação 日本 🎉"] {
            let units: Vec<u16> = text.encode_utf16().collect();
            assert_eq!(to_utf16(text.as_bytes()), units);
        }
        let mut lone = Vec::new();
        utf16le_into(&[0x61, 0, 0x3C, 0xD8, 0x62, 0], &mut lone);
        assert_eq!(to_utf16(&lone), [0x61, 0xD83C, 0x62]);
    }

    #[test]
    fn lugares_apontam_para_a_letra_original() {
        for text in ["", "abc", "Ação 日本 🎉.TXT", "cafe\u{301} x"] {
            let (fold, places) = folded_with_places(text.as_bytes());
            assert_eq!(fold, folded(text.as_bytes()));
            assert_eq!(places.len(), fold.len() + 1);
            assert!(places.iter().all(|p| text.is_char_boundary(*p)), "{text}");
        }
        // O acento solto não tem letra na forma comparável, então fica junto da anterior.
        assert_eq!(folded_with_places("e\u{301}x".as_bytes()).1, [0, 3, 4]);
    }

    #[test]
    fn bytes_invalidos_nao_travam() {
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

    /// A tabela é escrita à mão, então quem confere é a decomposição do próprio Windows.
    #[cfg(windows)]
    #[test]
    fn tabela_latina_bate_com_a_decomposicao_do_windows() {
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
