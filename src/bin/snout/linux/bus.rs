//! The conversation with the user's other programs over D-Bus: the file manager, the system preferences and whatever reads the screen. Only what Snout uses of the protocol is here.

use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::linux::net::SocketAddrExt;
use std::os::unix::net::{SocketAddr, UnixStream};

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Byte(u8),
    Bool(bool),
    Short(i16),
    Word(u16),
    Int(i32),
    Uint(u32),
    Long(i64),
    Wide(u64),
    Real(f64),
    Text(String),
    Path(String),
    Sign(String),
    /// A list, with the type of what is in it, which has to be said even when it is empty.
    List(String, Vec<Value>),
    Group(Vec<Value>),
    Pair(Box<(Value, Value)>),
    Any(Box<Value>),
}

use Value::*;

impl From<&str> for Value {
    fn from(text: &str) -> Self {
        Text(text.to_owned())
    }
}

impl From<String> for Value {
    fn from(text: String) -> Self {
        Text(text)
    }
}

pub fn any(value: impl Into<Value>) -> Value {
    Any(Box::new(value.into()))
}

pub fn pair(name: impl Into<Value>, value: impl Into<Value>) -> Value {
    Pair(Box::new((name.into(), value.into())))
}

/// A dictionary from texts to values of any type, which is how almost everyone passes options.
pub fn options<const N: usize>(all: [(&str, Value); N]) -> Value {
    let all = all.into_iter().map(|(name, value)| pair(name, any(value)));
    List("{sv}".to_owned(), all.collect())
}

impl Value {
    pub fn text(&self) -> Option<&str> {
        match self {
            Text(text) | Path(text) | Sign(text) => Some(text),
            Any(value) => value.text(),
            _ => None,
        }
    }

    pub fn uint(&self) -> Option<u32> {
        match self {
            Uint(n) => Some(*n),
            Int(n) => u32::try_from(*n).ok(),
            Bool(is_on) => Some(u32::from(*is_on)),
            Any(value) => value.uint(),
            _ => None,
        }
    }

    pub fn int(&self) -> Option<i32> {
        match self {
            Int(n) => Some(*n),
            Uint(n) => i32::try_from(*n).ok(),
            Any(value) => value.int(),
            _ => None,
        }
    }

    pub fn list(&self) -> &[Self] {
        match self {
            List(_, all) | Group(all) => all,
            Any(value) => value.list(),
            _ => &[],
        }
    }

    /// The value with this name in a dictionary.
    pub fn get(&self, name: &str) -> Option<&Self> {
        self.list().iter().find_map(|item| match item {
            Pair(pair) if pair.0.text() == Some(name) => Some(&pair.1),
            _ => None,
        })
    }

    /// Its type, so a list can say what is in it.
    pub fn kind(&self) -> String {
        let mut out = String::new();
        self.sign(&mut out);
        out
    }

    fn sign(&self, out: &mut String) {
        match self {
            Byte(_) => out.push('y'),
            Bool(_) => out.push('b'),
            Short(_) => out.push('n'),
            Word(_) => out.push('q'),
            Int(_) => out.push('i'),
            Uint(_) => out.push('u'),
            Long(_) => out.push('x'),
            Wide(_) => out.push('t'),
            Real(_) => out.push('d'),
            Text(_) => out.push('s'),
            Path(_) => out.push('o'),
            Sign(_) => out.push('g'),
            Any(_) => out.push('v'),
            List(kind, _) => {
                out.push('a');
                out.push_str(kind);
            }
            Group(all) => {
                out.push('(');
                all.iter().for_each(|item| item.sign(out));
                out.push(')');
            }
            Pair(pair) => {
                out.push('{');
                pair.0.sign(out);
                pair.1.sign(out);
                out.push('}');
            }
        }
    }

    fn write(&self, out: &mut Vec<u8>) {
        match self {
            Byte(n) => out.push(*n),
            Bool(is_on) => Uint(u32::from(*is_on)).write(out),
            Short(n) => put(out, 2, &n.to_ne_bytes()),
            Word(n) => put(out, 2, &n.to_ne_bytes()),
            Int(n) => put(out, 4, &n.to_ne_bytes()),
            Uint(n) => put(out, 4, &n.to_ne_bytes()),
            Long(n) => put(out, 8, &n.to_ne_bytes()),
            Wide(n) => put(out, 8, &n.to_ne_bytes()),
            Real(n) => put(out, 8, &n.to_ne_bytes()),
            Text(text) | Path(text) => {
                // A zero in the middle would end the whole conversation.
                let text = text.split('\0').next().unwrap_or_default();
                put(out, 4, &(text.len() as u32).to_ne_bytes());
                out.extend(text.as_bytes());
                out.push(0);
            }
            Sign(text) => {
                out.push(text.len() as u8);
                out.extend(text.as_bytes());
                out.push(0);
            }
            List(kind, all) => {
                put(out, 4, &[0; 4]);
                let at = out.len() - 4;
                pad(out, side(kind.as_bytes().first().copied()));
                let start = out.len();
                all.iter().for_each(|item| item.write(out));
                let len = (out.len() - start) as u32;
                out[at..at + 4].copy_from_slice(&len.to_ne_bytes());
            }
            Group(all) => {
                pad(out, 8);
                all.iter().for_each(|item| item.write(out));
            }
            Pair(pair) => {
                pad(out, 8);
                pair.0.write(out);
                pair.1.write(out);
            }
            Any(value) => {
                let mut kind = String::new();
                value.sign(&mut kind);
                Sign(kind).write(out);
                value.write(out);
            }
        }
    }
}

fn pad(out: &mut Vec<u8>, side: usize) {
    out.resize(out.len().next_multiple_of(side), 0);
}

fn put(out: &mut Vec<u8>, side: usize, raw: &[u8]) {
    pad(out, side);
    out.extend(raw);
}

/// At which multiple each type starts.
fn side(kind: Option<u8>) -> usize {
    match kind {
        Some(b'y' | b'g' | b'v') => 1,
        Some(b'n' | b'q') => 2,
        Some(b'x' | b't' | b'd' | b'(' | b'{') => 8,
        _ => 4,
    }
}

struct Reader<'a> {
    raw: &'a [u8],
    at: usize,
    /// How many things one inside another are still accepted.
    depth: u32,
}

impl Reader<'_> {
    fn take(&mut self, len: usize, side: usize) -> Option<&[u8]> {
        let start = self.at.next_multiple_of(side);
        let part = self.raw.get(start..start.checked_add(len)?)?;
        self.at = start + len;
        Some(part)
    }

    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N, N)?.try_into().ok()
    }

    fn string(&mut self, len: usize) -> Option<String> {
        let text = str::from_utf8(self.take(len, 1)?).ok()?.to_owned();
        self.take(1, 1)?;
        Some(text)
    }

    /// Reads a value of the type at the start of `kinds`, and takes that type off it.
    fn value(&mut self, kinds: &mut &[u8]) -> Option<Value> {
        self.depth = self.depth.checked_sub(1)?;
        let (kind, rest) = kinds.split_first()?;
        *kinds = rest;
        let value = match kind {
            b'y' => Byte(self.array::<1>()?[0]),
            b'b' => Bool(u32::from_ne_bytes(self.array()?) != 0),
            b'n' => Short(i16::from_ne_bytes(self.array()?)),
            b'q' => Word(u16::from_ne_bytes(self.array()?)),
            b'i' => Int(i32::from_ne_bytes(self.array()?)),
            // An open file comes as its position in a list, which we do not use.
            b'u' | b'h' => Uint(u32::from_ne_bytes(self.array()?)),
            b'x' => Long(i64::from_ne_bytes(self.array()?)),
            b't' => Wide(u64::from_ne_bytes(self.array()?)),
            b'd' => Real(f64::from_ne_bytes(self.array()?)),
            b's' | b'o' => {
                let len = u32::from_ne_bytes(self.array()?) as usize;
                let text = self.string(len)?;
                if *kind == b's' {
                    Text(text)
                } else {
                    Path(text)
                }
            }
            b'g' => {
                let len = usize::from(self.array::<1>()?[0]);
                Sign(self.string(len)?)
            }
            b'v' => {
                let len = usize::from(self.array::<1>()?[0]);
                let kind = self.string(len)?;
                Any(Box::new(self.value(&mut kind.as_bytes())?))
            }
            b'a' => {
                let len = u32::from_ne_bytes(self.array()?) as usize;
                let inside = &rest[..one(rest)?];
                *kinds = &rest[inside.len()..];
                self.take(0, side(inside.first().copied()))?;
                let end = self
                    .at
                    .checked_add(len)
                    .filter(|end| *end <= self.raw.len())?;
                let mut all = Vec::new();
                while self.at < end {
                    all.push(self.value(&mut &inside[..])?);
                }
                List(String::from_utf8_lossy(inside).into_owned(), all)
            }
            b'(' => {
                self.take(0, 8)?;
                let mut all = Vec::new();
                while *kinds.first()? != b')' {
                    all.push(self.value(kinds)?);
                }
                *kinds = &kinds[1..];
                Group(all)
            }
            b'{' => {
                self.take(0, 8)?;
                let both = (self.value(kinds)?, self.value(kinds)?);
                *kinds = kinds.strip_prefix(b"}")?;
                Pair(Box::new(both))
            }
            _ => return None,
        };
        self.depth += 1;
        Some(value)
    }

    fn all(&mut self, kinds: &str) -> Option<Vec<Value>> {
        let mut kinds = kinds.as_bytes();
        let mut out = Vec::new();
        while !kinds.is_empty() {
            out.push(self.value(&mut kinds)?);
        }
        Some(out)
    }
}

/// The length of the first whole type, such as `a{sv}` in `a{sv}u`.
fn one(kinds: &[u8]) -> Option<usize> {
    let mut depth = 0;
    for (at, kind) in kinds.iter().enumerate() {
        match kind {
            b'a' => continue,
            b'(' | b'{' => depth += 1,
            b')' | b'}' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return Some(at + 1);
        }
    }
    None
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Kind {
    #[default]
    Call,
    Reply,
    Error,
    Signal,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Message {
    pub kind: Kind,
    pub serial: u32,
    /// The request this message answers.
    pub to: u32,
    pub path: String,
    pub interface: String,
    pub member: String,
    pub sender: String,
    pub is_quiet: bool,
    pub body: Vec<Value>,
}

impl Message {
    pub fn text(&self, at: usize) -> &str {
        self.body.get(at).and_then(Value::text).unwrap_or_default()
    }

    /// `None` if what arrived does not follow the protocol or came in another machine's byte order.
    fn read(raw: &[u8]) -> Option<Self> {
        let native = if cfg!(target_endian = "little") {
            b'l'
        } else {
            b'B'
        };
        if raw[0] != native {
            return None;
        }
        let mut reader = Reader {
            raw,
            at: 12,
            depth: 64,
        };
        let mut out = Self {
            kind: match raw[1] {
                1 => Kind::Call,
                2 => Kind::Reply,
                3 => Kind::Error,
                _ => Kind::Signal,
            },
            serial: u32::from_ne_bytes(raw[8..12].try_into().unwrap()),
            is_quiet: raw[2] & 1 != 0,
            ..Self::default()
        };
        let mut kinds = String::new();
        for field in reader.all("a(yv)")?[0].list() {
            let [Byte(code), Any(value)] = field.list() else {
                return None;
            };
            let text = || value.text().unwrap_or_default().to_owned();
            match code {
                1 => out.path = text(),
                2 => out.interface = text(),
                3 => out.member = text(),
                5 => out.to = value.uint()?,
                7 => out.sender = text(),
                8 => kinds = text(),
                _ => {}
            }
        }
        reader.take(0, 8)?;
        out.body = reader.all(&kinds)?;
        Some(out)
    }
}

/// The size of the whole message, as soon as its start arrives.
fn size(raw: &[u8]) -> Option<usize> {
    let word = |at: usize| Some(u32::from_ne_bytes(raw.get(at..at + 4)?.try_into().unwrap()));
    let fields = 16 + word(12)? as usize;
    Some(fields.next_multiple_of(8) + word(4)? as usize)
}

/// A message larger than this is not for us.
const MOST: usize = 16 << 20;

pub struct Bus {
    socket: UnixStream,
    input: Vec<u8>,
    last: u32,
    is_in: bool,
    is_gentle: bool,
    /// The address the bus gave this connection, such as `:1.20`. Empty until it tells.
    pub address: String,
}

const DBUS: (&str, &str, &str) = (
    "org.freedesktop.DBus",
    "/org/freedesktop/DBus",
    "org.freedesktop.DBus",
);

impl Bus {
    /// The one of the user's session.
    pub fn session() -> io::Result<Self> {
        let address = std::env::var("DBUS_SESSION_BUS_ADDRESS").ok();
        let address = address.filter(|a| !a.is_empty()).or_else(|| {
            let folder = std::env::var("XDG_RUNTIME_DIR").ok()?;
            Some(format!("unix:path={folder}/bus"))
        });
        Self::open(&address.ok_or(ErrorKind::NotFound)?)
    }

    pub fn open(address: &str) -> io::Result<Self> {
        let mut socket = address
            .split(';')
            .find_map(|one| connect(one).ok())
            .ok_or(ErrorKind::NotConnected)?;
        // SAFETY: the call only says who is using the program.
        let user = unsafe { libc::getuid() }.to_string();
        let user: String = user.bytes().map(|byte| format!("{byte:02x}")).collect();
        // The two lines go together, without waiting for the answer to the first, as systemd also does.
        socket.write_all(format!("\0AUTH EXTERNAL {user}\r\nBEGIN\r\n").as_bytes())?;
        let mut bus = Self {
            socket,
            input: Vec::new(),
            last: 0,
            is_in: false,
            is_gentle: false,
            address: String::new(),
        };
        bus.call(DBUS, "Hello", vec![])?;
        Ok(bus)
    }

    /// A conversation with whoever holds the other end, with no bus in between.
    #[cfg(test)]
    pub fn pipe() -> (Self, UnixStream) {
        let (socket, other) = UnixStream::pair().unwrap();
        (Self::over(socket), other)
    }

    #[cfg(test)]
    pub fn over(socket: UnixStream) -> Self {
        Self {
            socket,
            input: Vec::new(),
            last: 0,
            is_in: true,
            is_gentle: false,
            address: String::new(),
        }
    }

    pub fn fd(&self) -> RawFd {
        self.socket.as_raw_fd()
    }

    fn send(&mut self, kind: Kind, to: u32, place: [&str; 4], body: Vec<Value>) -> io::Result<u32> {
        let [target, path, interface, member] = place;
        self.last = self.last.wrapping_add(1).max(1);
        let mut fields = Vec::new();
        let mut field = |code: u8, value: Value| fields.push(Group(vec![Byte(code), any(value)]));
        if !path.is_empty() {
            field(1, Path(path.to_owned()));
        }
        for (code, text) in [(2, interface), (3, member), (6, target)] {
            // The name of an error goes in a field of its own.
            if !text.is_empty() {
                field(
                    if kind == Kind::Error && code == 3 {
                        4
                    } else {
                        code
                    },
                    text.into(),
                );
            }
        }
        if to != 0 {
            field(5, Uint(to));
        }
        let mut kinds = String::new();
        body.iter().for_each(|value| value.sign(&mut kinds));
        if !kinds.is_empty() {
            field(8, Sign(kinds));
        }
        let mut data = Vec::new();
        body.iter().for_each(|value| value.write(&mut data));
        let order = if cfg!(target_endian = "little") {
            b'l'
        } else {
            b'B'
        };
        const NO_START: u8 = 2;
        let flags = if self.is_gentle { NO_START } else { 0 };
        let mut raw = vec![order, kind as u8 + 1, flags, 1];
        Uint(data.len() as u32).write(&mut raw);
        Uint(self.last).write(&mut raw);
        List("(yv)".to_owned(), fields).write(&mut raw);
        pad(&mut raw, 8);
        raw.extend(data);
        self.socket.write_all(&raw)?;
        Ok(self.last)
    }

    /// Makes a request. The answer arrives later, in `read`, with this number.
    pub fn call(
        &mut self,
        (target, path, interface): (&str, &str, &str),
        member: &str,
        body: Vec<Value>,
    ) -> io::Result<u32> {
        self.send(Kind::Call, 0, [target, path, interface, member], body)
    }

    /// The same, but without asking the system to start whoever is not running.
    pub fn ask(
        &mut self,
        place: (&str, &str, &str),
        member: &str,
        body: Vec<Value>,
    ) -> io::Result<u32> {
        self.is_gentle = true;
        let asked = self.call(place, member, body);
        self.is_gentle = false;
        asked
    }

    pub fn reply(&mut self, to: &Message, body: Vec<Value>) -> io::Result<()> {
        if !to.is_quiet {
            self.send(Kind::Reply, to.serial, [&to.sender, "", "", ""], body)?;
        }
        Ok(())
    }

    pub fn refuse(&mut self, to: &Message) -> io::Result<()> {
        const WHY: &str = "org.freedesktop.DBus.Error.UnknownMethod";
        if !to.is_quiet {
            let body = vec![to.member.as_str().into()];
            self.send(Kind::Error, to.serial, [&to.sender, "", "", WHY], body)?;
        }
        Ok(())
    }

    pub fn signal(
        &mut self,
        path: &str,
        interface: &str,
        member: &str,
        body: Vec<Value>,
    ) -> io::Result<()> {
        self.send(Kind::Signal, 0, ["", path, interface, member], body)?;
        Ok(())
    }

    /// Asks to receive the signals that follow this rule.
    pub fn follow(&mut self, rule: &str) -> io::Result<()> {
        self.call(DBUS, "AddMatch", vec![rule.into()])?;
        Ok(())
    }

    /// Asks for a name, so others can find us by it. `how` says whether it may be taken from another, and zero is joining the queue.
    pub fn own(&mut self, name: &str, how: u32) -> io::Result<u32> {
        self.call(DBUS, "RequestName", vec![name.into(), Uint(how)])
    }

    /// Gives a name back.
    pub fn disown(&mut self, name: &str) -> io::Result<u32> {
        self.call(DBUS, "ReleaseName", vec![name.into()])
    }

    /// Reads what has already arrived. Only waits if there is nothing.
    pub fn read(&mut self) -> io::Result<Vec<Message>> {
        let mut bytes = [0; 8192];
        match self.socket.read(&mut bytes) {
            Ok(0) => return Err(ErrorKind::UnexpectedEof.into()),
            Ok(count) => self.input.extend(&bytes[..count]),
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
        self.messages()
    }

    fn messages(&mut self) -> io::Result<Vec<Message>> {
        let mut out = Vec::new();
        if !self.is_in {
            let Some(end) = self.input.windows(2).position(|pair| pair == b"\r\n") else {
                return Ok(out);
            };
            if !self.input.starts_with(b"OK ") {
                return Err(ErrorKind::PermissionDenied.into());
            }
            self.input.drain(..end + 2);
            self.is_in = true;
        }
        while let Some(len) = size(&self.input) {
            if len > MOST {
                return Err(ErrorKind::InvalidData.into());
            }
            if self.input.len() < len {
                break;
            }
            // A message that is not understood is someone else's, and the following ones still count.
            let message = Message::read(&self.input[..len]);
            if let Some(one) = &message
                && one.member == "NameAcquired"
                && one.text(0).starts_with(':')
            {
                self.address = one.text(0).to_owned();
            }
            out.extend(message);
            self.input.drain(..len);
        }
        Ok(out)
    }
}

fn connect(address: &str) -> io::Result<UnixStream> {
    let rest = address
        .strip_prefix("unix:")
        .ok_or(ErrorKind::Unsupported)?;
    for part in rest.split(',') {
        match part.split_once('=') {
            Some(("path", path)) => return UnixStream::connect(plain(path)),
            Some(("abstract", name)) => {
                let place = SocketAddr::from_abstract_name(plain(name))?;
                return UnixStream::connect_addr(&place);
            }
            _ => {}
        }
    }
    Err(ErrorKind::Unsupported.into())
}

/// In an address, the symbols come in hexadecimal, as on a web page.
fn plain(text: &str) -> String {
    let mut out = Vec::new();
    let mut rest = text.as_bytes();
    while let Some((byte, next)) = rest.split_first() {
        rest = next;
        let code = next.get(..2).and_then(|pair| str::from_utf8(pair).ok());
        match code.and_then(|code| u8::from_str_radix(code, 16).ok()) {
            Some(code) if *byte == b'%' => {
                out.push(code);
                rest = &rest[2..];
            }
            _ => out.push(*byte),
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<Value> {
        vec![
            Byte(7),
            "olá".into(),
            Wide(1 << 40),
            List(
                "(iib)".to_owned(),
                vec![Group(vec![Int(-1), Int(2), Bool(true)])],
            ),
            options([
                ("um", Uint(1)),
                ("dois", Real(0.5)),
                ("três", List("s".to_owned(), vec![])),
            ]),
            List("t".to_owned(), vec![]),
            any(any(Short(-3))),
            Path("/a/b".to_owned()),
            Sign("a{sv}".to_owned()),
        ]
    }

    #[test]
    fn what_goes_out_comes_back_the_same() {
        let (mut bus, other) = Bus::pipe();
        let serial = bus.call(("a.b", "/c", "d.e"), "F", sample()).unwrap();
        let mut end = Bus::over(other);
        let all = end.read().unwrap();
        assert_eq!(all.len(), 1);
        let wanted = Message {
            serial,
            path: "/c".to_owned(),
            interface: "d.e".to_owned(),
            member: "F".to_owned(),
            body: sample(),
            ..Message::default()
        };
        assert_eq!(all[0], wanted);
        assert_eq!(all[0].body[4].get("um").and_then(Value::uint), Some(1));
    }

    /// What arrives is from another program, and must not crash the window.
    #[test]
    fn broken_message_does_not_crash() {
        let (mut bus, mut other) = Bus::pipe();
        bus.call(("a.b", "/c", "d.e"), "F", sample()).unwrap();
        let mut raw = vec![0; 4096];
        let len = other.read(&mut raw).unwrap();
        raw.truncate(len);
        assert_eq!(size(&raw), Some(len));
        for at in 0..len {
            for value in [0, 1, 0x7F, 0xFF] {
                let mut bad = raw.clone();
                bad[at] = value;
                _ = Message::read(&bad);
            }
            if at > 16 {
                _ = Message::read(&raw[..at]);
            }
        }
    }

    #[test]
    fn half_a_message_waits_for_the_rest() {
        let (mut bus, mut other) = Bus::pipe();
        bus.is_in = false;
        let (mut from, mut to) = Bus::pipe();
        from.signal("/a", "b.c", "D", vec!["oi".into()]).unwrap();
        let mut raw = vec![0; 4096];
        let len = to.read(&mut raw).unwrap();
        let whole = [b"OK 1234\r\n", &raw[..len]].concat();
        let mut all = Vec::new();
        for byte in whole {
            assert!(all.is_empty());
            other.write_all(&[byte]).unwrap();
            all = bus.read().unwrap();
        }
        assert_eq!(all[0].text(0), "oi");
        assert_eq!(all[0].kind, Kind::Signal);
    }

    #[test]
    fn address_with_symbols_becomes_a_path() {
        assert_eq!(plain("/run/a%20b%2fc%"), "/run/a b/c%");
        assert!(connect("tcp:host=a").is_err());
    }

    #[test]
    fn one_type_at_a_time() {
        for (kinds, len) in [("s", 1), ("a{sv}u", 5), ("(ia(ss))s", 8), ("aas", 3)] {
            assert_eq!(one(kinds.as_bytes()), Some(len), "{kinds}");
        }
        assert_eq!(one(b"a"), None);
        assert_eq!(one(b"(i"), None);
    }
}
