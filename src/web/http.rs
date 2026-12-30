//! The little bit of HTTP the browser search uses: one request per connection, with no files to send or receive.
//!
//! The sender can be any program on the network, so everything has a maximum size and what is out of the ordinary is refused instead of guessed at.

use std::io::{self, Read, Write};

/// The search can be 4 KB, and each character of it turns into up to three in the address.
const LONGEST_HEAD: usize = 16 * 1024;
/// The only form is the password one.
const LONGEST_BODY: usize = 2048;

pub type Fields = Vec<(String, String)>;

#[derive(Debug, Default, PartialEq)]
pub struct Asked {
    pub is_post: bool,
    /// Only wants to know what the answer would be like.
    pub is_head: bool,
    pub path: String,
    pub query: Fields,
    pub form: Fields,
    pub host: String,
    pub cookie: String,
    /// A page from another address is asking for this on its own, and not through a click by the user.
    pub is_foreign: bool,
}

/// The value of a field, by any of its names.
pub fn field<'a>(fields: &'a Fields, names: &[&str]) -> Option<&'a str> {
    let found = fields.iter().find(|(name, _)| names.contains(&&**name));
    found.map(|(_, value)| &**value)
}

/// Reads a request. The error is already the number of the answer.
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

/// The start of the request, and the size of what comes after it.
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
            // Two addresses or two sizes are a known way for one program to understand one thing and the other, another.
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

/// Undoes the `%C3%A7` and, in a field, the `+` that stand in for spaces.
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

/// A text as a value in an address.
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
    /// Only values made here, and never what came in the request.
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

    /// Sends to another page from here.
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
        // Nothing runs on the page, nothing from outside gets into it, no other puts it inside itself and nothing is kept in the browser.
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
    fn ordinary_request_is_understood() {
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
    fn strange_request_is_refused() {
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
    fn another_page_only_gets_here_through_a_click() {
        let from = |mode| {
            let head =
                "GET / HTTP/1.1\r\nHost: a\r\nSec-Fetch-Site: cross-site\r\nSec-Fetch-Mode: ";
            asked(&format!("{head}{mode}\r\n\r\n")).unwrap().is_foreign
        };
        assert!(from("no-cors") && !from("navigate"));
    }

    #[test]
    fn address_round_trips() {
        let text = "\"C:\\a b\\\" & <ção> + 100%";
        assert_eq!(decoded(&encoded(text), true).as_deref(), Some(text));
        assert!(!encoded(text).contains(['&', '"', '<', ' ', '+']));
    }

    #[test]
    fn answer_goes_out_with_the_protections() {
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
