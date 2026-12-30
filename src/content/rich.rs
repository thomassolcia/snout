//! O texto de um RTF, sem as marcas dele.

use super::widen;
use crate::fold::{push_code, utf16_into};

/// Quantos grupos um dentro do outro. Um documento de verdade não chega perto disto.
const DEEP: usize = 1000;

/// O que fica nestes grupos não é texto do documento.
const HIDDEN: [&[u8]; 12] = [
    b"fonttbl",
    b"colortbl",
    b"stylesheet",
    b"info",
    b"pict",
    b"object",
    b"themedata",
    b"datastore",
    b"latentstyles",
    b"listtable",
    b"listoverridetable",
    b"generator",
];

#[derive(Clone, Copy)]
struct Group {
    is_hidden: bool,
    /// Quantas letras comuns vêm depois de uma em Unicode, para os programas que não a conhecem.
    spare: usize,
}

/// Lê aos pedaços. O estado atravessa a divisa entre eles.
pub struct Rich {
    /// A marca que está sendo lida, a partir da barra.
    held: Vec<u8>,
    is_mark: bool,
    group: Group,
    outer: Vec<Group>,
    /// Quantas letras ainda pular.
    skip: usize,
    /// Quantos bytes de uma figura ainda vêm.
    raw: usize,
    /// A primeira metade de uma letra que não coube num número só.
    half: Option<u16>,
}

impl Default for Rich {
    fn default() -> Self {
        Self {
            held: Vec::new(),
            is_mark: false,
            group: Group {
                is_hidden: false,
                spare: 1,
            },
            outer: Vec::new(),
            skip: 0,
            raw: 0,
            half: None,
        }
    }
}

impl Rich {
    pub fn see(&mut self, piece: &[u8], out: &mut Vec<u8>) {
        for byte in piece {
            if self.raw > 0 {
                self.raw -= 1;
            } else if !self.is_mark || !self.mark(*byte, out) {
                self.plain(*byte, out);
            }
        }
    }

    fn plain(&mut self, byte: u8, out: &mut Vec<u8>) {
        match byte {
            b'\\' => {
                self.is_mark = true;
                self.held.clear();
            }
            b'{' => {
                if self.outer.len() < DEEP {
                    self.outer.push(self.group);
                }
                self.skip = 0;
            }
            b'}' => {
                self.group = self.outer.pop().unwrap_or(self.group);
                self.skip = 0;
            }
            // As quebras do arquivo não são as do texto.
            b'\r' | b'\n' => {}
            _ => self.letter(byte, out),
        }
    }

    /// Uma letra no alfabeto antigo.
    fn letter(&mut self, byte: u8, out: &mut Vec<u8>) {
        if self.skip > 0 {
            self.skip -= 1;
        } else if !self.group.is_hidden {
            let mut units = Vec::new();
            widen(&[byte], &mut units);
            utf16_into(&units, out);
        }
    }

    fn say(&mut self, text: &[u8], out: &mut Vec<u8>) {
        if !self.group.is_hidden {
            out.extend(text);
        }
    }

    /// Mais um byte da marca. Devolve `false` se ela acabou antes dele, e ele ainda precisa ser lido.
    fn mark(&mut self, byte: u8, out: &mut Vec<u8>) -> bool {
        let len = self.held.len();
        if self.held.first() == Some(&b'\'') {
            self.held.push(byte);
            if len == 2 {
                self.is_mark = false;
                let digits = std::str::from_utf8(&self.held[1..]).ok();
                if let Some(byte) = digits.and_then(|text| u8::from_str_radix(text, 16).ok()) {
                    self.letter(byte, out);
                }
            }
            return true;
        }
        if len == 0 && !byte.is_ascii_alphabetic() {
            match byte {
                b'\'' => {
                    self.held.push(byte);
                    return true;
                }
                b'\\' | b'{' | b'}' => self.letter(byte, out),
                b'~' => self.say(b" ", out),
                b'_' => self.say(b"-", out),
                b'\r' | b'\n' => self.say(b"\n", out),
                // O que vem depois só interessa a quem conhece a marca.
                b'*' => self.group.is_hidden = true,
                _ => {}
            }
            self.is_mark = false;
            return true;
        }
        let has_digits = self.held.last().is_some_and(u8::is_ascii_digit);
        let goes_on = byte.is_ascii_digit()
            || byte.is_ascii_alphabetic() && !has_digits
            || byte == b'-' && self.held.last().is_some_and(u8::is_ascii_alphabetic);
        if goes_on && len < 40 {
            self.held.push(byte);
            return true;
        }
        self.is_mark = false;
        self.word(out);
        // O espaço que fecha a marca é dela.
        byte == b' '
    }

    fn word(&mut self, out: &mut Vec<u8>) {
        let held = std::mem::take(&mut self.held);
        let end = held.iter().position(|b| !b.is_ascii_alphabetic());
        let (name, number) = held.split_at(end.unwrap_or(held.len()));
        let number: Option<i64> = std::str::from_utf8(number).unwrap_or("").parse().ok();
        match name {
            b"par" | b"line" | b"row" | b"cell" | b"sect" | b"page" => self.say(b"\n", out),
            b"tab" => self.say(b" ", out),
            b"emdash" => self.say("—".as_bytes(), out),
            b"endash" => self.say("–".as_bytes(), out),
            b"lquote" | b"rquote" => self.say(b"'", out),
            b"ldblquote" | b"rdblquote" => self.say(b"\"", out),
            b"uc" => self.group.spare = number.unwrap_or(1).clamp(0, 100) as usize,
            b"bin" => self.raw = number.unwrap_or(0).max(0) as usize,
            b"u" => {
                self.unit(number.unwrap_or(0) as u16, out);
                self.skip = self.group.spare;
            }
            _ if HIDDEN.contains(&name) => self.group.is_hidden = true,
            _ => {}
        }
    }

    /// Metade de uma letra, ou uma inteira.
    fn unit(&mut self, unit: u16, out: &mut Vec<u8>) {
        let first = self.half.take();
        if self.group.is_hidden {
            return;
        }
        match (first, unit) {
            (_, 0xD800..=0xDBFF) => self.half = Some(unit),
            (Some(first), 0xDC00..=0xDFFF) => utf16_into(&[first, unit], out),
            (None, 0xDC00..=0xDFFF) => {}
            _ => push_code(out, unit.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(raw: &[u8]) -> String {
        let read = |size: usize| {
            let (mut rich, mut out) = (Rich::default(), Vec::new());
            raw.chunks(size).for_each(|piece| rich.see(piece, &mut out));
            String::from_utf8(out).unwrap()
        };
        // Onde os pedaços acabam não pode mudar nada.
        let whole = read(raw.len().max(1));
        (1..5).for_each(|size| assert_eq!(read(size), whole));
        whole
    }

    #[test]
    fn sobra_so_o_texto() {
        let raw = br"{\rtf1\ansi\deff0{\fonttbl{\f0 Helvetica;}}{\*\generator Riched20;}
Carta para a {\b diretoria} da empresa\par\tab Fim}";
        assert_eq!(text(raw), "Carta para a diretoria da empresa\n Fim");
    }

    #[test]
    fn letras_de_fora_do_ingles() {
        assert_eq!(text(br"{\rtf1 a\'e7\'e3o \{sim\}}"), "ação {sim}");
        // Depois de cada letra em Unicode vem a que os programas antigos mostrariam no lugar dela.
        assert_eq!(text(br"{\rtf1 a\u231?\u227?o}"), "ação");
        assert_eq!(text(br"{\rtf1\uc2 \u231\'63\'2co}"), "ço");
        assert_eq!(text(br"{\rtf1\uc0 \u-10180 \u-8447 !}"), "🌁!");
    }

    #[test]
    fn figura_nao_e_texto() {
        let raw = br"{\rtf1 antes{\pict\wmetafile8 0102abcd}{\bin5 }}}}}depois\par}";
        assert_eq!(text(raw), "antesdepois\n");
        // Um arquivo quebrado não derruba a leitura.
        for odd in [
            &b"}}}}\\"[..],
            b"\\'z",
            b"\\u99999999999999999999 a",
            b"{\\bin-3 a}",
        ] {
            text(odd);
        }
    }
}
