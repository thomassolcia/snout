//! O texto de um e-mail guardado num arquivo: o assunto, quem mandou, quem recebeu e o corpo. Uma página salva inteira, em `.mht`, tem o mesmo formato.
//!
//! O corpo costuma vir escrito só com letras do inglês, e "ação" fica `a=C3=A7=C3=A3o` ou vira base64. Procurar no arquivo como ele é não acharia nada que tivesse acento.

use super::{Strip, widen};
use crate::fold::utf16_into;
use crate::needle::cut_letter;

/// Quanto uma linha pode ter. Do resto dela não se lê nada.
const LINE: usize = 1 << 20;
/// Quantas divisas um e-mail pode ter. Cada uma separa as partes de um grupo.
const MOST: usize = 100;

#[derive(Clone, Copy, Default, PartialEq)]
enum Packing {
    #[default]
    None,
    Quoted,
    Base64,
}

/// O que os cabeçalhos dizem da parte que vem a seguir.
#[derive(Default)]
struct Part {
    packing: Packing,
    is_utf8: bool,
    is_page: bool,
    /// Um anexo que não é texto.
    is_other: bool,
    /// Outro e-mail inteiro, com cabeçalhos próprios.
    is_mail: bool,
}

pub struct Mail {
    line: Vec<u8>,
    /// O cabeçalho que está sendo lido, que pode ocupar várias linhas.
    header: Vec<u8>,
    is_head: bool,
    part: Part,
    borders: Vec<Vec<u8>>,
    /// O que já foi decifrado e ainda não saiu.
    held: Vec<u8>,
    /// Os bits que sobraram de um grupo do base64 que continua na linha seguinte.
    bits: (u32, u32),
    strip: Strip,
}

impl Default for Mail {
    fn default() -> Self {
        Self {
            line: Vec::new(),
            header: Vec::new(),
            is_head: true,
            part: Part::default(),
            borders: Vec::new(),
            held: Vec::new(),
            bits: (0, 0),
            strip: Strip::default(),
        }
    }
}

fn lower(raw: &[u8]) -> String {
    String::from_utf8_lossy(raw).to_ascii_lowercase()
}

/// O valor de `name=` num cabeçalho, sem as aspas.
fn detail<'a>(value: &'a [u8], name: &str) -> Option<&'a [u8]> {
    let at = lower(value).find(&format!("{name}="))? + name.len() + 1;
    let rest = value.get(at..)?;
    let (rest, ends): (&[u8], &[u8]) = match rest.strip_prefix(b"\"") {
        Some(rest) => (rest, b"\""),
        None => (rest, b"; \t"),
    };
    Some(rest.split(|b| ends.contains(b)).next().unwrap_or_default())
}

fn sixth(byte: u8) -> Option<u32> {
    Some(
        match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        }
        .into(),
    )
}

fn base64(raw: &[u8], bits: &mut (u32, u32), out: &mut Vec<u8>) {
    for byte in raw {
        if *byte == b'=' {
            *bits = (0, 0);
        }
        let Some(value) = sixth(*byte) else {
            continue;
        };
        *bits = (bits.0 << 6 | value, bits.1 + 6);
        if bits.1 >= 8 {
            bits.1 -= 8;
            out.push((bits.0 >> bits.1) as u8);
            bits.0 &= (1 << bits.1) - 1;
        }
    }
}

/// Devolve se a linha acabou. Com um `=` no fim, ela continua na seguinte.
fn quoted(raw: &[u8], out: &mut Vec<u8>) -> bool {
    let mut at = 0;
    while let Some(byte) = raw.get(at) {
        at += 1;
        if *byte != b'=' {
            out.push(*byte);
            continue;
        }
        let digits = raw
            .get(at..at + 2)
            .and_then(|d| std::str::from_utf8(d).ok());
        match digits.and_then(|digits| u8::from_str_radix(digits, 16).ok()) {
            Some(byte) => {
                out.push(byte);
                at += 2;
            }
            None if raw[at..].iter().all(u8::is_ascii_whitespace) => return false,
            None => out.push(b'='),
        }
    }
    true
}

/// Escreve em UTF-8 o que estava em outro alfabeto.
fn spell(raw: &[u8], is_utf8: bool, out: &mut Vec<u8>) {
    if is_utf8 || raw.is_ascii() || std::str::from_utf8(raw).is_ok() {
        out.extend(raw);
    } else {
        let mut units = Vec::new();
        widen(raw, &mut units);
        utf16_into(&units, out);
    }
}

/// Um cabeçalho com as palavras `=?utf-8?B?...?=` decifradas.
fn decoded(mut raw: &[u8], out: &mut Vec<u8>) {
    while let Some(at) = memchr::memmem::find(raw, b"=?") {
        let word = &raw[at + 2..];
        let mut parts = word.splitn(4, |b| *b == b'?');
        let (Some(coding), Some(how), Some(text)) = (parts.next(), parts.next(), parts.next())
        else {
            break;
        };
        let end = at + 2 + coding.len() + how.len() + text.len() + 2;
        let is_word = raw.get(end..end + 2) == Some(b"?=") && how.len() == 1;
        if !is_word {
            out.extend(&raw[..at + 2]);
            raw = word;
            continue;
        }
        // Entre duas palavras dessas o espaço não conta.
        if !raw[..at].iter().all(u8::is_ascii_whitespace) {
            out.extend(&raw[..at]);
        }
        let mut plain = Vec::new();
        if how.eq_ignore_ascii_case(b"b") {
            base64(text, &mut (0, 0), &mut plain);
        } else {
            let text: Vec<u8> = text
                .iter()
                .map(|b| if *b == b'_' { b' ' } else { *b })
                .collect();
            quoted(&text, &mut plain);
        }
        spell(&plain, coding.eq_ignore_ascii_case(b"utf-8"), out);
        raw = &raw[end + 2..];
    }
    out.extend(raw);
}

impl Mail {
    pub fn see(&mut self, mut piece: &[u8], out: &mut Vec<u8>) {
        while let Some(end) = memchr::memchr(b'\n', piece) {
            self.add(&piece[..end]);
            let mut line = std::mem::take(&mut self.line);
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            self.read(&line, out);
            line.clear();
            self.line = line;
            piece = &piece[end + 1..];
        }
        self.add(piece);
    }

    fn add(&mut self, piece: &[u8]) {
        let room = LINE.saturating_sub(self.line.len());
        self.line.extend(&piece[..piece.len().min(room)]);
    }

    /// O que ainda faltava dizer quando o arquivo acabou.
    pub fn end(&mut self, out: &mut Vec<u8>) {
        let line = std::mem::take(&mut self.line);
        self.read(&line, out);
        self.end_header(out);
        self.flush(true, out);
    }

    fn read(&mut self, line: &[u8], out: &mut Vec<u8>) {
        if let Some(name) = line.strip_prefix(b"--") {
            let name = name.trim_ascii_end();
            let is_border = |border: &Vec<u8>| {
                let rest = name.strip_prefix(border.as_slice());
                rest.is_some_and(|rest| rest.is_empty() || rest == b"--")
            };
            if self.borders.iter().any(is_border) {
                self.end_header(out);
                self.flush(true, out);
                self.start(true);
                return;
            }
        }
        if !self.is_head {
            self.body(line, out);
            return;
        }
        if line.first().is_some_and(|b| b" \t".contains(b)) {
            let room = LINE.saturating_sub(self.header.len());
            self.header.push(b' ');
            self.header
                .extend(&line.trim_ascii()[..line.trim_ascii().len().min(room)]);
            return;
        }
        self.end_header(out);
        if !line.is_empty() {
            self.header.extend(line);
        } else if self.part.is_mail {
            self.start(true);
        } else {
            self.is_head = false;
        }
    }

    fn start(&mut self, is_head: bool) {
        self.is_head = is_head;
        self.part = Part::default();
        self.bits = (0, 0);
        self.strip = Strip::default();
    }

    fn end_header(&mut self, out: &mut Vec<u8>) {
        let header = std::mem::take(&mut self.header);
        let Some(colon) = header.iter().position(|b| *b == b':') else {
            return;
        };
        let value = header[colon + 1..].trim_ascii();
        match lower(&header[..colon]).as_str() {
            "subject" | "from" | "to" | "cc" | "bcc" | "reply-to" => {
                decoded(value, out);
                out.push(b'\n');
            }
            "content-transfer-encoding" => {
                self.part.packing = match lower(value).as_str() {
                    "quoted-printable" => Packing::Quoted,
                    "base64" => Packing::Base64,
                    _ => Packing::None,
                };
            }
            "content-type" => {
                let kind = lower(value);
                self.part.is_page = kind.starts_with("text/html");
                self.part.is_mail = kind.starts_with("message/rfc822");
                self.part.is_other = !kind.starts_with("text/") && !self.part.is_mail;
                let charset = detail(value, "charset").map(lower);
                self.part.is_utf8 = charset.is_some_and(|name| name == "utf-8");
                if let Some(border) = detail(value, "boundary")
                    && !border.is_empty()
                    && self.borders.len() < MOST
                {
                    self.borders.push(border.to_vec());
                }
            }
            _ => {}
        }
    }

    fn body(&mut self, line: &[u8], out: &mut Vec<u8>) {
        if self.part.is_other {
            return;
        }
        match self.part.packing {
            Packing::Base64 => base64(line, &mut self.bits, &mut self.held),
            Packing::Quoted => {
                if quoted(line, &mut self.held) {
                    self.held.push(b'\n');
                }
            }
            Packing::None => {
                self.held.extend(line);
                self.held.push(b'\n');
            }
        }
        self.flush(false, out);
    }

    /// Solta o que já foi decifrado, menos uma letra que ainda esteja pela metade.
    fn flush(&mut self, is_end: bool, out: &mut Vec<u8>) {
        let cut = if is_end { 0 } else { cut_letter(&self.held) };
        let rest = self.held.split_off(self.held.len() - cut);
        let held = std::mem::replace(&mut self.held, rest);
        if self.part.is_page {
            let mut text = Vec::new();
            spell(&held, self.part.is_utf8, &mut text);
            self.strip.see(&text, out);
        } else {
            spell(&held, self.part.is_utf8, out);
        }
        if is_end {
            out.push(b'\n');
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(raw: &str) -> String {
        let raw: Vec<u8> = raw.bytes().collect();
        let read = |size: usize| {
            let (mut mail, mut out) = (Mail::default(), Vec::new());
            raw.chunks(size).for_each(|piece| mail.see(piece, &mut out));
            mail.end(&mut out);
            String::from_utf8(out).unwrap()
        };
        let whole = read(raw.len().max(1));
        (1..5).for_each(|size| assert_eq!(read(size), whole));
        whole
    }

    #[test]
    fn email_simples_vira_texto() {
        let raw = "Return-Path: <x@y>\r\nSubject: =?UTF-8?B?UmV1bmnDo28=?=\r\n =?utf-8?q?_de_mar=C3=A7o?=\r\nFrom: Ana <ana@exemplo.com>\r\nContent-Type: text/plain; charset=\"utf-8\"\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\nSegue a a=C3=A7=C3=A3o que =\r\ncombinamos.\r\n";
        let out = text(raw);
        assert!(out.contains("Reunião de março\n"), "{out}");
        assert!(out.contains("ana@exemplo.com"), "{out}");
        assert!(out.contains("Segue a ação que combinamos.\n"), "{out}");
        assert!(!out.contains("x@y"), "{out}");
    }

    #[test]
    fn cada_parte_e_lida_do_jeito_dela() {
        let raw = "Subject: contas\nContent-Type: multipart/mixed;\n boundary=\"divisa\"\n\nquem não conhece partes lê isto\n--divisa\nContent-Type: text/html; charset=iso-8859-1\nContent-Transfer-Encoding: quoted-printable\n\n<p>Aluguel de mar=E7o</p>\n--divisa\nContent-Type: text/plain; charset=utf-8\nContent-Transfer-Encoding: base64\n\nTm90YSBmaXNj\nYWw=\n--divisa\nContent-Type: image/png\nContent-Transfer-Encoding: base64\n\nc2VncmVkbw==\n--divisa\nContent-Type: message/rfc822\n\nSubject: dentro\n\noutro corpo\n--divisa--\n";
        let out = text(raw);
        for wanted in ["Aluguel de março", "Nota fiscal", "dentro", "outro corpo"] {
            assert!(out.contains(wanted), "{wanted}: {out}");
        }
        for odd in ["<p>", "segredo", "c2Vn", "divisa"] {
            assert!(!out.contains(odd), "{odd}: {out}");
        }
    }

    #[test]
    fn email_quebrado_nao_derruba() {
        for odd in [
            "",
            ":",
            "=?",
            "=?a?b?c",
            "Subject: =?utf-8?B?=",
            "\n=\n==\n=Z",
        ] {
            text(odd);
        }
    }
}
