//! O pouco de HTTP que a busca pelo navegador usa: um pedido por conexão, sem arquivos para enviar nem receber.
//!
//! Quem manda pode ser qualquer programa da rede, então tudo tem tamanho máximo e o que foge do comum é recusado em vez de adivinhado.

use std::io::{self, Read, Write};

/// A busca pode ter 4 KB, e cada letra dela vira até três no endereço.
const LONGEST_HEAD: usize = 16 * 1024;
/// O único formulário é o da senha.
const LONGEST_BODY: usize = 2048;

pub type Fields = Vec<(String, String)>;

#[derive(Debug, Default, PartialEq)]
pub struct Asked {
    pub is_post: bool,
    /// Só quer saber como seria a resposta.
    pub is_head: bool,
    pub path: String,
    pub query: Fields,
    pub form: Fields,
    pub host: String,
    pub cookie: String,
    /// Uma página de outro endereço está pedindo isto por conta própria, e não por um clique da pessoa.
    pub is_foreign: bool,
}

/// O valor de um campo, por qualquer um dos nomes dele.
pub fn field<'a>(fields: &'a Fields, names: &[&str]) -> Option<&'a str> {
    let found = fields.iter().find(|(name, _)| names.contains(&&**name));
    found.map(|(_, value)| &**value)
}

/// Lê um pedido. O erro já é o número da resposta.
pub fn read(stream: &mut impl Read) -> Result<Asked, u16> {
    let mut raw = Vec::new();
    let end = loop {
        if let Some(end) = memchr::memmem::find(&raw, b"\r\n\r\n") {
            break end;
        }
        if raw.len() >= LONGEST_HEAD {
            return Err(431);
        }
        more(stream, &mut raw)?;
    };
    let head = std::str::from_utf8(&raw[..end]).map_err(|_| 400u16)?;
    let (mut asked, size) = parse(head)?;
    if asked.is_post {
        let start = end + 4;
        while raw.len() < start + size {
            more(stream, &mut raw)?;
        }
        let body = std::str::from_utf8(&raw[start..start + size]).map_err(|_| 400u16)?;
        asked.form = fields(body).ok_or(400u16)?;
    }
    Ok(asked)
}

fn more(stream: &mut impl Read, raw: &mut Vec<u8>) -> Result<(), u16> {
    let mut piece = [0; 2048];
    match stream.read(&mut piece) {
        Ok(0) | Err(_) => Err(408),
        Ok(len) => {
            raw.extend(&piece[..len]);
            Ok(())
        }
    }
}

/// O começo do pedido, e o tamanho do que vem depois dele.
fn parse(head: &str) -> Result<(Asked, usize), u16> {
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or_default().split(' ');
    let (Some(method), Some(target), Some(version), None) =
        (first.next(), first.next(), first.next(), first.next())
    else {
        return Err(400);
    };
    if !version.starts_with("HTTP/1.") || !target.starts_with('/') {
        return Err(400);
    }
    if !["GET", "HEAD", "POST"].contains(&method) {
        return Err(405);
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let mut asked = Asked {
        is_post: method == "POST",
        is_head: method == "HEAD",
        path: decoded(path, false).ok_or(400u16)?,
        query: fields(query).ok_or(400u16)?,
        ..Default::default()
    };
    let (mut size, mut host) = (None, None);
    let (mut site, mut mode) = ("", "");
    for line in lines {
        let (name, value) = line.split_once(':').ok_or(400u16)?;
        let value = value.trim();
        match &*name.to_ascii_lowercase() {
            // Dois endereços ou dois tamanhos são um jeito conhecido de um programa entender uma coisa e o outro, outra.
            "host" if host.replace(value).is_some() => return Err(400),
            "content-length" => {
                let len = value.parse::<usize>().map_err(|_| 400u16)?;
                if size.replace(len).is_some() {
                    return Err(400);
                }
                if len > LONGEST_BODY {
                    return Err(413);
                }
            }
            "transfer-encoding" => return Err(501),
            "cookie" => asked.cookie = value.to_owned(),
            "sec-fetch-site" => site = value,
            "sec-fetch-mode" => mode = value,
            _ => {}
        }
    }
    asked.host = host.ok_or(400u16)?.to_ascii_lowercase();
    asked.is_foreign = site == "cross-site" && mode != "navigate";
    if asked.is_post && size.is_none() {
        return Err(411);
    }
    Ok((asked, size.unwrap_or(0)))
}

fn fields(text: &str) -> Option<Fields> {
    let pairs = text.split('&').filter(|pair| !pair.is_empty());
    let pairs = pairs.map(|pair| {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        Some((decoded(name, true)?, decoded(value, true)?))
    });
    pairs.collect()
}

/// Desfaz os `%C3%A7` e, num campo, os `+` que ficam no lugar dos espaços.
fn decoded(text: &str, is_field: bool) -> Option<String> {
    let mut out = Vec::with_capacity(text.len());
    let mut bytes = text.bytes();
    while let Some(byte) = bytes.next() {
        out.push(match byte {
            b'%' => {
                let mut digit = || char::from(bytes.next()?).to_digit(16);
                (digit()? * 16 + digit()?) as u8
            }
            b'+' if is_field => b' ',
            byte => byte,
        });
    }
    String::from_utf8(out).ok()
}

/// Um texto como valor de um endereço.
pub fn encoded(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out += &format!("%{byte:02X}");
        }
    }
    out
}

pub struct Answer {
    pub code: u16,
    pub kind: &'static str,
    pub body: String,
    /// Só valores feitos aqui, e nunca o que veio no pedido.
    pub more: Vec<(&'static str, String)>,
}

impl Answer {
    pub fn html(code: u16, body: String) -> Self {
        Self {
            code,
            kind: "text/html; charset=utf-8",
            body,
            more: Vec::new(),
        }
    }

    pub fn json(code: u16, body: String) -> Self {
        Self {
            kind: "application/json; charset=utf-8",
            ..Self::html(code, body)
        }
    }

    /// Manda para outra página daqui.
    pub fn go(place: &str) -> Self {
        let mut answer = Self::html(303, String::new());
        answer.more.push(("Location", place.to_owned()));
        answer
    }

    pub fn write(&self, out: &mut impl Write, is_head: bool) -> io::Result<()> {
        let mut head = format!(
            "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\n",
            self.code,
            reason(self.code),
            self.kind,
            self.body.len()
        );
        // Nada roda na página, nada de fora entra nela, nenhuma outra a põe dentro de si e nada fica guardado no navegador.
        head += "Connection: close\r\n\
            Cache-Control: no-store\r\n\
            Content-Security-Policy: default-src 'none'; style-src 'self'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'\r\n\
            Cross-Origin-Resource-Policy: same-origin\r\n\
            Referrer-Policy: no-referrer\r\n\
            X-Content-Type-Options: nosniff\r\n";
        for (name, value) in &self.more {
            head += &format!("{name}: {value}\r\n");
        }
        head += "\r\n";
        out.write_all(head.as_bytes())?;
        if !is_head {
            out.write_all(self.body.as_bytes())?;
        }
        out.flush()
    }
}

fn reason(code: u16) -> &'static str {
    match code {
        200 => "OK",
        303 => "See Other",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        411 => "Length Required",
        413 => "Content Too Large",
        429 => "Too Many Requests",
        431 => "Request Header Fields Too Large",
        501 => "Not Implemented",
        503 => "Service Unavailable",
        _ => "Bad Request",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(raw: &str) -> Result<Asked, u16> {
        read(&mut raw.as_bytes())
    }

    #[test]
    fn pedido_comum_e_entendido() {
        let get = asked(
            "GET /?q=a%C3%A7%C3%A3o+%22x%22&j=1&vazio HTTP/1.1\r\nHost: LocalHost:8321\r\nCookie: snout=abc\r\n\r\n",
        )
        .unwrap();
        assert_eq!((&*get.path, &*get.host), ("/", "localhost:8321"));
        assert_eq!(field(&get.query, &["search", "q"]), Some("ação \"x\""));
        assert_eq!(field(&get.query, &["vazio"]), Some(""));
        assert_eq!(field(&get.query, &["s"]), None);
        assert_eq!(get.cookie, "snout=abc");
        assert!(!get.is_post && !get.is_head && !get.is_foreign);
        let post =
            asked("POST /entrar HTTP/1.1\r\nHost: a\r\nContent-Length: 10\r\n\r\nsenha=a%2Bsobra");
        assert_eq!(field(&post.unwrap().form, &["senha"]), Some("a+"));
    }

    #[test]
    fn pedido_estranho_e_recusado() {
        let long = "a".repeat(LONGEST_HEAD);
        for (raw, code) in [
            ("", 408),
            ("GET / HTTP/1.1\r\nHost: a\r\n", 408),
            ("GET / HTTP/1.1\r\n\r\n", 400),
            ("GET / HTTP/1.1\r\nHost: a\r\nHost: b\r\n\r\n", 400),
            ("GET / HTTP/2\r\nHost: a\r\n\r\n", 400),
            ("GET http://a/ HTTP/1.1\r\nHost: a\r\n\r\n", 400),
            ("GET /?q=%zz HTTP/1.1\r\nHost: a\r\n\r\n", 400),
            ("GET /?q=%ff HTTP/1.1\r\nHost: a\r\n\r\n", 400),
            ("GET /?q=%c HTTP/1.1\r\nHost: a\r\n\r\n", 400),
            ("GET / HTTP/1.1\r\nHost\r\n\r\n", 400),
            ("DELETE / HTTP/1.1\r\nHost: a\r\n\r\n", 405),
            ("POST / HTTP/1.1\r\nHost: a\r\n\r\n", 411),
            (
                "POST / HTTP/1.1\r\nHost: a\r\nContent-Length: 9999\r\n\r\n",
                413,
            ),
            (
                "POST / HTTP/1.1\r\nHost: a\r\nContent-Length: -1\r\n\r\n",
                400,
            ),
            (
                "POST / HTTP/1.1\r\nHost: a\r\nContent-Length: 5\r\n\r\na",
                408,
            ),
            (
                "POST / HTTP/1.1\r\nHost: a\r\nTransfer-Encoding: chunked\r\n\r\n",
                501,
            ),
            (&format!("GET /{long} HTTP/1.1\r\n"), 431),
        ] {
            assert_eq!(asked(raw), Err(code), "{raw:.60}");
        }
    }

    #[test]
    fn outra_pagina_so_chega_aqui_por_um_clique() {
        let from = |mode| {
            let head =
                "GET / HTTP/1.1\r\nHost: a\r\nSec-Fetch-Site: cross-site\r\nSec-Fetch-Mode: ";
            asked(&format!("{head}{mode}\r\n\r\n")).unwrap().is_foreign
        };
        assert!(from("no-cors") && !from("navigate"));
    }

    #[test]
    fn endereco_vai_e_volta() {
        let text = "\"C:\\a b\\\" & <ção> + 100%";
        assert_eq!(decoded(&encoded(text), true).as_deref(), Some(text));
        assert!(!encoded(text).contains(['&', '"', '<', ' ', '+']));
    }

    #[test]
    fn resposta_sai_com_as_protecoes() {
        let mut out = Vec::new();
        Answer::html(200, "olá".into())
            .write(&mut out, false)
            .unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(text.starts_with("HTTP/1.1 200 OK\r\n") && text.ends_with("\r\n\r\nolá"));
        assert!(text.contains("Content-Length: 4\r\n") && text.contains("default-src 'none'"));
        let mut out = Vec::new();
        Answer::html(200, "olá".into())
            .write(&mut out, true)
            .unwrap();
        assert!(out.ends_with(b"\r\n\r\n"));
    }
}
