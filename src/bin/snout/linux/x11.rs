//! The window on X11, for those who don't use Wayland yet. The conversation is also straight over the socket: each request is built here, with the number it has in the protocol.

mod drag;

use super::APP;
use super::canvas::{Area, Canvas};
use super::combo::Combo;
use super::screen::{
    Board, Button, Clip, Cursor, Deed, Layer, News, Post, Screen, Side, Tag, form,
};
use super::settings::Settings;
use super::sheet::Sheet;
use super::signs;
use drag::Load;
use snout::design::LEAST_SIZE;
use std::collections::{HashMap, VecDeque};
use std::io;
use std::net::TcpStream;
use std::os::fd::{AsRawFd, OwnedFd, RawFd};
use std::os::linux::net::SocketAddrExt;
use std::os::unix::net::{SocketAddr, UnixStream};
use std::path::PathBuf;

/// The names that become numbers in the conversation. The order is that of `Atoms`.
const NAMES: [&str; 39] = [
    "WM_PROTOCOLS",
    "WM_DELETE_WINDOW",
    "_NET_WM_PING",
    "_NET_WM_NAME",
    "_NET_WM_ICON",
    "_NET_WM_PID",
    "_NET_WM_WINDOW_TYPE",
    "_NET_WM_WINDOW_TYPE_DROPDOWN_MENU",
    "UTF8_STRING",
    "CLIPBOARD",
    "TARGETS",
    "INCR",
    "SNOUT_CLIP",
    "_XKB_RULES_NAMES",
    form::FILES,
    form::GNOME,
    form::CUT,
    form::TEXTS[0],
    form::TEXTS[1],
    "TEXT",
    "_NET_WM_STATE",
    "_NET_WM_STATE_MAXIMIZED_VERT",
    "_NET_WM_STATE_MAXIMIZED_HORZ",
    "_NET_WM_STATE_FULLSCREEN",
    "_NET_WM_STATE_ABOVE",
    "_NET_WM_STATE_HIDDEN",
    "WM_CLIENT_MACHINE",
    "TIMESTAMP",
    "_NET_ACTIVE_WINDOW",
    "XdndAware",
    "XdndSelection",
    "XdndTypeList",
    "XdndActionCopy",
    "XdndEnter",
    "XdndPosition",
    "XdndStatus",
    "XdndLeave",
    "XdndDrop",
    "XdndFinished",
];

/// A maximized window is one that is large in both directions.
const WIDE: [&str; 2] = [
    "_NET_WM_STATE_MAXIMIZED_VERT",
    "_NET_WM_STATE_MAXIMIZED_HORZ",
];

const ATOM: u32 = 4;
const CARDINAL: u32 = 6;
const RESOURCE_MANAGER: u32 = 23;
const STRING: u32 = 31;
const WM_CLASS: u32 = 67;
const WM_NAME: u32 = 39;
const WM_NORMAL_HINTS: u32 = 40;
const WM_SIZE_HINTS: u32 = 41;

const KEYS: u32 = 1 | 2;
const BUTTONS: u32 = 4 | 8;
const MOVES: u32 = 0x40 | 0x10 | 0x20;
const SHOWN: u32 = 0x8000 | 0x2_0000;
const FOCUS: u32 = 0x20_0000;
const PROPERTIES: u32 = 0x40_0000;

fn half(raw: &[u8], at: usize) -> u16 {
    let bytes = raw.get(at..at + 2).unwrap_or(&[0; 2]);
    u16::from_ne_bytes(bytes.try_into().unwrap())
}

fn signed(raw: &[u8], at: usize) -> i32 {
    i32::from(half(raw, at) as i16)
}

fn word(raw: &[u8], at: usize) -> u32 {
    let bytes = raw.get(at..at + 4).unwrap_or(&[0; 4]);
    u32::from_ne_bytes(bytes.try_into().unwrap())
}

/// A request being built. The size is filled in when it is sent.
struct Ask(Vec<u8>);

impl Ask {
    fn new(code: u8, detail: u8) -> Self {
        Self(vec![code, detail, 0, 0])
    }

    fn u8(mut self, value: u8) -> Self {
        self.0.push(value);
        self
    }

    fn u16(mut self, value: u16) -> Self {
        self.0.extend(value.to_ne_bytes());
        self
    }

    fn u32(mut self, value: u32) -> Self {
        self.0.extend(value.to_ne_bytes());
        self
    }

    fn all(self, values: &[u32]) -> Self {
        values.iter().fold(self, |ask, value| ask.u32(*value))
    }

    fn bytes(mut self, raw: &[u8]) -> Self {
        self.0.extend(raw);
        self
    }

    /// A name, with its size before it.
    fn name(self, name: &str) -> Self {
        self.u16(name.len() as u16).u16(0).bytes(name.as_bytes())
    }
}

/// The socket, the requests that haven't gone out yet and what arrived halfway.
struct Pipe {
    socket: OwnedFd,
    out: Vec<u8>,
    out_file: Option<RawFd>,
    input: Vec<u8>,
    /// Events that arrived while someone was waiting for a reply.
    queue: VecDeque<Vec<u8>>,
    count: u64,
    /// Whether some request without a reply was refused.
    is_refused: bool,
    /// The largest request, in four-byte words.
    most: usize,
}

impl Pipe {
    fn over(socket: OwnedFd) -> Self {
        Self {
            socket,
            out: Vec::new(),
            out_file: None,
            input: Vec::new(),
            queue: VecDeque::new(),
            count: 0,
            is_refused: false,
            most: usize::from(u16::MAX),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        while !self.out.is_empty() {
            let mut part = libc::iovec {
                iov_base: self.out.as_mut_ptr().cast(),
                iov_len: self.out.len(),
            };
            let mut space = [0u64; 8];
            // SAFETY: the struct only has numbers and pointers, zero works for all of them, and what it points to lives until the call returns.
            let sent = unsafe {
                let mut head: libc::msghdr = std::mem::zeroed();
                (head.msg_iov, head.msg_iovlen) = (&mut part, 1);
                if let Some(file) = self.out_file {
                    head.msg_control = space.as_mut_ptr().cast();
                    head.msg_controllen = libc::CMSG_SPACE(4) as usize;
                    let note = libc::CMSG_FIRSTHDR(&head);
                    (*note).cmsg_level = libc::SOL_SOCKET;
                    (*note).cmsg_type = libc::SCM_RIGHTS;
                    (*note).cmsg_len = libc::CMSG_LEN(4) as usize;
                    libc::CMSG_DATA(note).cast::<RawFd>().write_unaligned(file);
                }
                libc::sendmsg(self.socket.as_raw_fd(), &head, libc::MSG_NOSIGNAL)
            };
            if sent < 0 {
                let error = io::Error::last_os_error();
                if error.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(error);
            }
            self.out.drain(..sent as usize);
            self.out_file = None;
        }
        Ok(())
    }

    fn receive(&mut self) -> io::Result<()> {
        let mut bytes = [0u8; 8192];
        // SAFETY: the space has the size given.
        let got = unsafe {
            libc::recv(
                self.socket.as_raw_fd(),
                bytes.as_mut_ptr().cast(),
                bytes.len(),
                0,
            )
        };
        match got {
            0 => Err(io::ErrorKind::UnexpectedEof.into()),
            ..0 => {
                let error = io::Error::last_os_error();
                if error.kind() == io::ErrorKind::Interrupted {
                    Ok(())
                } else {
                    Err(error)
                }
            }
            _ => {
                self.input.extend(&bytes[..got as usize]);
                Ok(())
            }
        }
    }

    fn send(&mut self, ask: Ask) {
        let mut raw = ask.0;
        raw.resize(raw.len().next_multiple_of(4), 0);
        let words = raw.len() / 4;
        if words > usize::from(u16::MAX) {
            // A large request says its size in one extra word.
            self.out.extend(&raw[..4]);
            self.out.extend((words as u32 + 1).to_ne_bytes());
            self.out.extend(&raw[4..]);
        } else {
            raw[2..4].copy_from_slice(&(words as u16).to_ne_bytes());
            self.out.extend(raw);
        }
        self.count += 1;
    }

    /// Takes the next whole message from the start.
    fn next(&mut self) -> Option<Vec<u8>> {
        let head = self.input.get(..32)?;
        // Replies and the newer events say how much comes after the 32 bytes they all have.
        let more = if matches!(head[0] & 0x7F, 1 | 35) {
            word(head, 4) as usize * 4
        } else {
            0
        };
        (self.input.len() >= 32 + more).then(|| self.input.drain(..32 + more).collect())
    }

    /// Sends and waits for the reply. An error comes back as nothing.
    fn ask(&mut self, ask: Ask) -> io::Result<Option<Vec<u8>>> {
        self.send(ask);
        self.wait(self.count as u16)
    }

    /// Waits for the reply to the request with this number. What arrives before stays in the queue.
    fn wait(&mut self, own: u16) -> io::Result<Option<Vec<u8>>> {
        self.flush()?;
        loop {
            while let Some(message) = self.next() {
                let is_own = half(&message, 2) == own;
                match message[0] {
                    1 if is_own => return Ok(Some(message)),
                    0 if is_own => return Ok(None),
                    0 => self.is_refused = true,
                    _ => self.queue.push_back(message),
                }
            }
            self.receive()?;
        }
    }
}

#[derive(Default)]
struct Window {
    id: u32,
    /// In screen pixels.
    size: (i32, i32),
    sheet: Option<Sheet>,
    /// The number of the sheet on the other side, when it is shared.
    shared: u32,
    dots: (i32, i32),
    is_busy: bool,
    is_shown: bool,
}

pub struct X11 {
    pipe: Pipe,
    post: Post,
    base: u32,
    last: u32,
    root: u32,
    whole: Area,
    visual: u32,
    colors: u32,
    pen: u32,
    atoms: [u32; NAMES.len()],
    /// The number and the first event of shared memory, if this server has it.
    shared: Option<(u8, u8)>,
    monitors: Option<u8>,
    layers: Vec<Window>,
    zoom: u32,
    time: u32,
    held: u32,
    over: Option<Layer>,
    cursor: Option<Cursor>,
    cursors: HashMap<u16, u32>,
    font: u32,
    clip: Clip,
    /// What is being dragged with the mouse, and where it is on the whole screen.
    load: Option<Load>,
    place: (i32, i32),
    is_owner: bool,
    /// The text that is arriving in pieces.
    coming: Option<Vec<u8>>,
    /// The request that tells that the previous drawing has been seen, for those who don't share memory.
    sync: Option<u16>,
    is_active: bool,
    is_wide: bool,
    is_full: bool,
    is_on_top: bool,
    is_least: bool,
    /// The place the window returns to, while it is off the screen waiting for `rise`.
    away: Option<Away>,
}

/// On X11 a window that leaves the screen loses its place and what it had asked for, and on the way back has to say it all again.
struct Away {
    size: (i32, i32),
    /// The corner, on the whole screen. A maximized one doesn't have one worth keeping.
    corner: Option<(i32, i32)>,
}

/// Where the server listens: a socket of this computer or a port, which is how `ssh -X` does it.
fn connect(display: &str) -> io::Result<(OwnedFd, String)> {
    let (host, rest) = display
        .rsplit_once(':')
        .ok_or(io::ErrorKind::InvalidInput)?;
    let number = rest.split('.').next().unwrap_or_default();
    let is_near = host.is_empty() || host == "unix";
    if is_near {
        // The same name exists outside the disk, and some servers only answer on that one.
        let path = format!("/tmp/.X11-unix/X{number}");
        let socket = UnixStream::connect(&path).or_else(|_| {
            let hidden = SocketAddr::from_abstract_name(&path)?;
            UnixStream::connect_addr(&hidden)
        })?;
        return Ok((socket.into(), number.to_owned()));
    }
    let port = number.parse::<u16>().ok().and_then(|n| n.checked_add(6000));
    let port = port.ok_or(io::ErrorKind::InvalidInput)?;
    let socket = TcpStream::connect((host, port))?;
    socket.set_nodelay(true)?;
    Ok((socket.into(), number.to_owned()))
}

/// The password the server gave this user.
fn cookie(number: &str) -> Option<Vec<u8>> {
    let path = std::env::var_os("XAUTHORITY")
        .map(PathBuf::from)
        .or_else(|| {
            let home = std::env::var_os("HOME")?;
            Some(PathBuf::from(home).join(".Xauthority"))
        })?;
    find_cookie(&std::fs::read(path).ok()?, number)
}

fn find_cookie(raw: &[u8], number: &str) -> Option<Vec<u8>> {
    let mut at = 0;
    let size = |at: usize| {
        let bytes = raw.get(at..at + 2)?;
        Some(usize::from(u16::from_be_bytes([bytes[0], bytes[1]])))
    };
    while at < raw.len() {
        // The address family, then the address, the display number, the name of the authentication method and the password.
        at += 2;
        let mut part = || {
            let len = size(at)?;
            let part = raw.get(at + 2..at + 2 + len)?;
            at += 2 + len;
            Some(part)
        };
        let (_, own, name, data) = (part()?, part()?, part()?, part()?);
        let is_own = own.is_empty() || own == number.as_bytes();
        if is_own && name == b"MIT-MAGIC-COOKIE-1" {
            return Some(data.to_vec());
        }
    }
    None
}

/// A 24-bit visual in the order we draw, which may not be the server's default.
fn visual(screen: &[u8]) -> Option<u32> {
    let own = word(screen, 32);
    let (mut at, mut found) = (40, None);
    for _ in 0..screen.get(39).copied()? {
        let (depth, count) = (*screen.get(at)?, usize::from(half(screen, at + 2)));
        at += 8;
        for _ in 0..count {
            let (id, class, red) = (word(screen, at), screen.get(at + 4)?, word(screen, at + 8));
            if depth == 24 && *class == 4 && red == 0xFF_0000 && (found.is_none() || id == own) {
                found = Some(id);
            }
            at += 24;
        }
    }
    found
}

/// Logs into the server. Returns the conversation and what the server tells about itself.
fn enter() -> io::Result<(Pipe, Vec<u8>)> {
    let display = std::env::var("DISPLAY").map_err(|_| io::ErrorKind::NotFound)?;
    let (socket, number) = connect(&display)?;
    let mut pipe = Pipe::over(socket);
    let cookie = cookie(&number);
    let name: &[u8] = if cookie.is_some() {
        b"MIT-MAGIC-COOKIE-1"
    } else {
        b""
    };
    let data = cookie.unwrap_or_default();
    let order = if cfg!(target_endian = "little") {
        b'l'
    } else {
        b'B'
    };
    let mut hello = vec![order, 0];
    for part in [11, 0, name.len() as u16, data.len() as u16, 0] {
        hello.extend(part.to_ne_bytes());
    }
    for part in [name, &data] {
        hello.extend(part);
        hello.resize(hello.len().next_multiple_of(4), 0);
    }
    pipe.out = hello;
    pipe.flush()?;
    while pipe.input.len() < 8 || pipe.input.len() < 8 + usize::from(half(&pipe.input, 6)) * 4 {
        pipe.receive()?;
    }
    let setup = std::mem::take(&mut pipe.input);
    if setup[0] != 1 {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok((pipe, setup))
}

/// What the server tells about its first screen.
fn first_screen(setup: &[u8]) -> io::Result<&[u8]> {
    let vendor = usize::from(half(setup, 24)).next_multiple_of(4);
    let start = 40 + vendor + usize::from(setup[29]) * 8;
    Ok(setup.get(start..).ok_or(io::ErrorKind::InvalidData)?)
}

pub fn open(post: Post, settings: &Settings) -> io::Result<X11> {
    let (pipe, setup) = enter()?;
    let screen = first_screen(&setup)?;
    let visual = visual(screen).ok_or(io::ErrorKind::Unsupported)?;
    let (w, h) = (half(screen, 20).into(), half(screen, 22).into());
    let mut this = X11::new(pipe, post, word(&setup, 12));
    (this.root, this.visual) = (word(screen, 0), visual);
    this.whole = Area::new(0, 0, w, h);
    this.start(settings)?;
    Ok(this)
}

impl X11 {
    fn new(pipe: Pipe, post: Post, base: u32) -> Self {
        Self {
            pipe,
            post,
            base,
            last: 0,
            root: 0,
            whole: Area::default(),
            visual: 0,
            colors: 0,
            pen: 0,
            atoms: [0; NAMES.len()],
            shared: None,
            monitors: None,
            layers: Vec::new(),
            zoom: 120,
            time: 0,
            held: 0,
            over: None,
            cursor: None,
            cursors: HashMap::new(),
            font: 0,
            clip: Clip::default(),
            load: None,
            place: (0, 0),
            is_owner: false,
            coming: None,
            sync: None,
            is_active: false,
            is_wide: false,
            is_full: false,
            is_on_top: false,
            is_least: false,
            away: None,
        }
    }

    fn new_id(&mut self) -> u32 {
        self.last += 1;
        self.base | self.last
    }

    fn atom(&self, name: &str) -> u32 {
        let at = NAMES.iter().position(|own| *own == name);
        at.map_or(0, |at| self.atoms[at])
    }

    fn extension(&mut self, name: &str) -> io::Result<Option<(u8, u8)>> {
        let reply = self.pipe.ask(Ask::new(98, 0).name(name))?;
        Ok(reply.filter(|r| r[8] == 1).map(|r| (r[9], r[10])))
    }

    fn start(&mut self, settings: &Settings) -> io::Result<()> {
        let Settings {
            size,
            is_wide,
            is_on_top,
            ..
        } = *settings;
        // The names all go at once, to wait for a single round trip. The replies come back in the same order.
        let first = self.pipe.count + 1;
        for name in NAMES {
            self.pipe.send(Ask::new(16, 0).name(name));
        }
        for at in 0..NAMES.len() {
            let reply = self.pipe.wait((first + at as u64) as u16)?;
            self.atoms[at] = reply.map_or(0, |reply| word(&reply, 8));
        }
        if let Some((code, _)) = self.extension("BIG-REQUESTS")?
            && let Some(reply) = self.pipe.ask(Ask::new(code, 0))?
        {
            self.pipe.most = word(&reply, 8) as usize;
        }
        if std::env::var_os("SNOUT_NO_SHM").is_none()
            && let Some((code, event)) = self.extension("MIT-SHM")?
            && let Some(reply) = self.pipe.ask(Ask::new(code, 0))?
            && (half(&reply, 8), half(&reply, 10)) >= (1, 2)
        {
            self.shared = Some((code, event));
        }
        if let Some((code, _)) = self.extension("RANDR")?
            && let Some(reply) = self.pipe.ask(Ask::new(code, 0).u32(1).u32(5))?
            && (word(&reply, 8), word(&reply, 12)) >= (1, 5)
        {
            self.monitors = Some(code);
        }
        self.zoom = self.read_zoom()?;
        self.colors = self.new_id();
        let colors = Ask::new(78, 0).all(&[self.colors, self.root, self.visual]);
        self.pipe.send(colors);
        // Changes in the screen preferences, such as the scaling, show up on the root window.
        self.pipe
            .send(Ask::new(2, 0).all(&[self.root, 0x800, PROPERTIES]));
        let size = (self.px(size.0), self.px(size.1));
        let main = self.window(Area::new(0, 0, size.0, size.1), false);
        self.pen = self.new_id();
        self.pipe.send(Ask::new(55, 0).all(&[self.pen, main.id, 0]));
        let id = main.id;
        self.layers.push(main);
        self.describe(id);
        (self.is_wide, self.is_on_top) = (is_wide, is_on_top);
        self.wish_state();
        self.post.send(News::Framed(true));
        self.post.send(News::Top(is_on_top));
        self.post.send(News::Zoom(self.zoom));
        let board = self.board()?;
        self.post.send(board);
        self.pipe.send(Ask::new(8, 0).u32(id));
        self.pipe.flush()
    }

    fn px(&self, value: i32) -> i32 {
        (value * self.zoom as i32 + 60) / 120
    }

    fn unzoomed(&self, value: i32) -> i32 {
        (value * 120 + self.zoom as i32 / 2) / self.zoom as i32
    }

    /// The text size the user chose for the screen, in dots per inch. Everything on X11 is scaled by it.
    fn read_zoom(&mut self) -> io::Result<u32> {
        let raw = self.property(self.root, RESOURCE_MANAGER, false)?;
        Ok(zoom_of(&String::from_utf8_lossy(&raw.1)))
    }

    /// The type and the content of a property.
    fn property(&mut self, window: u32, name: u32, delete: bool) -> io::Result<(u32, Vec<u8>)> {
        let ask = Ask::new(20, u8::from(delete)).all(&[window, name, 0, 0, 1 << 20]);
        let Some(reply) = self.pipe.ask(ask)? else {
            return Ok((0, Vec::new()));
        };
        let len = word(&reply, 16) as usize * usize::from(reply[1] / 8);
        let value = reply.get(32..32 + len).unwrap_or_default().to_vec();
        Ok((word(&reply, 8), value))
    }

    fn write(&mut self, window: u32, name: u32, kind: u32, wide: u8, data: &[u8]) {
        let count = data.len() as u32 / u32::from(wide / 8);
        let ask = Ask::new(18, 0).all(&[window, name, kind]);
        let ask = ask.u8(wide).bytes(&[0; 3]).u32(count).bytes(data);
        self.pipe.send(ask);
    }

    /// Before showing up, the window only says how it wants to start.
    fn wish_state(&mut self) {
        let wide = WIDE.into_iter().filter(|_| self.is_wide);
        let full = self.is_full.then_some("_NET_WM_STATE_FULLSCREEN");
        let top = self.is_on_top.then_some("_NET_WM_STATE_ABOVE");
        let states: Vec<u32> = wide
            .chain(full)
            .chain(top)
            .map(|name| self.atom(name))
            .collect();
        if !states.is_empty() {
            let (id, what) = (self.layers[0].id, self.atom("_NET_WM_STATE"));
            self.write_words(id, what, ATOM, &states);
        }
    }

    fn write_words(&mut self, window: u32, name: u32, kind: u32, data: &[u32]) {
        let raw: Vec<u8> = data.iter().flat_map(|word| word.to_ne_bytes()).collect();
        self.write(window, name, kind, 32, &raw);
    }

    fn window(&mut self, area: Area, is_menu: bool) -> Window {
        let id = self.new_id();
        let events = KEYS | BUTTONS | MOVES | SHOWN | FOCUS | PROPERTIES;
        // The border, the content that stays in the corner on resize, the events and the colors. A menu also asks the window manager to leave it alone.
        let mask = 0x8 | 0x10 | 0x800 | 0x2000 | if is_menu { 0x200 } else { 0 };
        let mut values = vec![0, 1];
        values.extend(is_menu.then_some(1));
        values.extend([events, self.colors]);
        let ask = Ask::new(1, 24).all(&[id, self.root]);
        let ask = ask.u16(area.x as u16).u16(area.y as u16);
        let ask = ask.u16(area.w as u16).u16(area.h as u16).u16(0).u16(1);
        self.pipe.send(ask.all(&[self.visual, mask]).all(&values));
        Window {
            id,
            size: (area.w, area.h),
            ..Window::default()
        }
    }

    /// The smallest size and, with `is_placed`, that the window's place is whatever it says itself, measured without the frame.
    fn hint(&mut self, id: u32, is_placed: bool) {
        let mut hints = [0u32; 18];
        hints[0] = 0x10;
        (hints[5], hints[6]) = (self.px(LEAST_SIZE.0) as u32, self.px(LEAST_SIZE.1) as u32);
        if is_placed {
            hints[0] |= 0x201;
            hints[17] = 10;
        }
        self.write_words(id, WM_NORMAL_HINTS, WM_SIZE_HINTS, &hints);
    }

    /// Where on the whole screen a point of this window is.
    fn seen_at(&mut self, id: u32, x: i32, y: i32) -> Option<(i32, i32)> {
        let ask = Ask::new(40, 0).all(&[id, self.root]);
        let ask = ask.u16(x as u16).u16(y as u16);
        let reply = self.pipe.ask(ask).ok()??;
        Some((signed(&reply, 12), signed(&reply, 14)))
    }

    /// What the window manager needs to know about the main one.
    fn describe(&mut self, id: u32) {
        let own = [self.atom("WM_DELETE_WINDOW"), self.atom("_NET_WM_PING")];
        self.write_words(id, self.atom("WM_PROTOCOLS"), ATOM, &own);
        self.write(
            id,
            WM_CLASS,
            STRING,
            8,
            format!("snout\0{APP}\0").as_bytes(),
        );
        self.write_words(
            id,
            self.atom("_NET_WM_PID"),
            CARDINAL,
            &[std::process::id()],
        );
        self.hint(id, false);
        let mut icon = Vec::new();
        for side in [16, 32, 48] {
            let mut dots = vec![0u32; (side * side) as usize];
            signs::icon(&mut Canvas::new(&mut dots, side, side), (0, 0), side, None);
            icon.extend([side as u32, side as u32]);
            icon.extend(dots);
        }
        self.write_words(id, self.atom("_NET_WM_ICON"), CARDINAL, &icon);
        self.title("Snout");
    }

    fn layer_of(&self, window: u32) -> Option<Layer> {
        self.layers.iter().position(|layer| layer.id == window)
    }

    /// The monitor this point is on, so a menu doesn't end up half on each.
    fn monitor(&mut self, x: i32, y: i32) -> io::Result<Area> {
        let Some(code) = self.monitors else {
            return Ok(self.whole);
        };
        let ask = Ask::new(code, 42).u32(self.root).u32(1);
        let Some(reply) = self.pipe.ask(ask)? else {
            return Ok(self.whole);
        };
        let mut at = 32;
        for _ in 0..word(&reply, 12) {
            let outputs = usize::from(half(&reply, at + 6));
            let (w, h) = (half(&reply, at + 12), half(&reply, at + 14));
            let area = Area::new(
                signed(&reply, at + 8),
                signed(&reply, at + 10),
                i32::from(w),
                i32::from(h),
            );
            if area.has(x as f32, y as f32) {
                return Ok(area);
            }
            at += 24 + outputs * 4;
        }
        Ok(self.whole)
    }

    fn glyph(&mut self, shape: u16) -> u32 {
        if let Some(cursor) = self.cursors.get(&shape) {
            return *cursor;
        }
        if self.font == 0 {
            self.font = self.new_id();
            self.pipe
                .send(Ask::new(45, 0).u32(self.font).name("cursor"));
        }
        let id = self.new_id();
        let ask = Ask::new(94, 0).all(&[id, self.font, self.font]);
        let ask = ask
            .u16(shape)
            .u16(shape + 1)
            .bytes(&[0; 6])
            .bytes(&[0xFF; 6]);
        self.pipe.send(ask);
        self.cursors.insert(shape, id);
        id
    }

    fn handle(&mut self, message: Vec<u8>, news: &mut Vec<News>) -> io::Result<()> {
        let raw = &message[..];
        let code = raw[0] & 0x7F;
        if self.drag_on(raw)? {
            return Ok(());
        }
        match code {
            1 if self.sync == Some(half(raw, 2)) => {
                self.sync = None;
                for layer in &mut self.layers {
                    layer.is_busy = false;
                }
            }
            2 | 3 => {
                self.time = word(raw, 4);
                self.hold(half(raw, 28), news);
                news.push(News::Key {
                    key: u32::from(raw[1]).saturating_sub(8),
                    is_down: code == 2,
                });
            }
            4 | 5 => {
                self.time = word(raw, 4);
                self.place = (signed(raw, 20), signed(raw, 22));
                self.point(word(raw, 12), signed(raw, 24), signed(raw, 26), news);
                self.hold(half(raw, 28), news);
                let button = match raw[1] {
                    1 => Button::Left,
                    2 => Button::Middle,
                    3 => Button::Right,
                    4..=7 if code == 4 => {
                        let lines = if raw[1] % 2 == 0 { -3.0 } else { 3.0 };
                        let is_side = raw[1] > 5;
                        news.push(if is_side {
                            News::Slide(lines)
                        } else {
                            News::Wheel(lines)
                        });
                        return Ok(());
                    }
                    _ => return Ok(()),
                };
                // With a menu open every click comes here, even those outside the window.
                let is_outside = self.over.is_none() && self.layers.len() > 1;
                if is_outside && code == 4 {
                    news.push(News::Dismissed);
                    return Ok(());
                }
                news.push(if code == 4 {
                    News::Press(button)
                } else {
                    News::Release(button)
                });
            }
            6 | 7 => {
                self.place = (signed(raw, 20), signed(raw, 22));
                self.point(word(raw, 12), signed(raw, 24), signed(raw, 26), news);
            }
            8 => {
                if self.over == self.layer_of(word(raw, 12)) {
                    self.over = None;
                    news.push(News::Leave);
                }
            }
            9 | 10 => {
                // A menu of the system itself takes the keyboard for an instant, and that doesn't count.
                if !matches!(raw[8], 1 | 2) && self.layer_of(word(raw, 4)) == Some(0) {
                    self.is_active = code == 9;
                    news.push(self.state());
                    if code == 10 {
                        news.push(News::Unheard);
                    }
                }
            }
            12 => {
                if let Some(layer) = self.layer_of(word(raw, 4)) {
                    self.layers[layer].is_shown = true;
                    news.push(News::Lost(layer));
                }
            }
            22 => {
                let size = (i32::from(half(raw, 20)), i32::from(half(raw, 22)));
                if let Some(layer) = self.layer_of(word(raw, 8))
                    && (self.layers[layer].size != size || !self.layers[layer].is_shown)
                {
                    self.layers[layer].size = size;
                    let (w, h) = (self.unzoomed(size.0), self.unzoomed(size.1));
                    news.push(News::Size(layer, w, h));
                }
            }
            28 => self.changed(word(raw, 4), word(raw, 8), raw[16] == 0, news)?,
            29 if word(raw, 12) == self.atom("CLIPBOARD") => {
                self.is_owner = false;
                self.clip = Clip::default();
            }
            30 => self.give(raw),
            31 => self.take(word(raw, 20), news)?,
            33 if self.answered(raw) => {}
            33 => {
                let what = word(raw, 12);
                if what == self.atom("WM_DELETE_WINDOW") {
                    news.push(News::Close);
                } else if what == self.atom("_NET_WM_PING") {
                    // The window manager asks whether the program froze, and the answer is to send the question back.
                    let mut answer = message.clone();
                    answer[4..8].copy_from_slice(&self.root.to_ne_bytes());
                    let ask = Ask::new(25, 0).all(&[self.root, 0x18_0000]);
                    self.pipe.send(ask.bytes(&answer));
                }
            }
            34 => news.push(self.board()?),
            _ if self.shared.is_some_and(|(_, first)| first == code) => {
                if let Some(layer) = self.layer_of(word(raw, 4)) {
                    self.layers[layer].is_busy = false;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn state(&self) -> News {
        News::State {
            is_active: self.is_active,
            is_wide: self.is_wide,
            is_full: self.is_full,
        }
    }

    /// The modifier keys and the keyboard language come in each event.
    fn hold(&mut self, state: u16, news: &mut Vec<News>) {
        let held = u32::from(state & 0xFF) | u32::from(state >> 13 & 3) << 8;
        if self.held != held {
            self.held = held;
            news.push(News::Hold([held & 0xFF, 0, 0, held >> 8]));
        }
    }

    fn point(&mut self, window: u32, x: i32, y: i32, news: &mut Vec<News>) {
        self.over = self.layer_of(window).filter(|layer| {
            let (w, h) = self.layers[*layer].size;
            // With the mouse grabbed by us, what is outside the window comes in the window's coordinates.
            Area::new(0, 0, w, h).has(x as f32, y as f32)
        });
        let layer = self.over.or(self.layer_of(window));
        if let Some(layer) = layer {
            let zoom = self.zoom as f32 / 120.0;
            news.push(News::Point(layer, x as f32 / zoom, y as f32 / zoom));
        }
    }

    fn board(&mut self) -> io::Result<News> {
        let name = self.atom("_XKB_RULES_NAMES");
        let (_, raw) = self.property(self.root, name, false)?;
        let mut parts = raw.split(|byte| *byte == 0);
        let names = std::array::from_fn(|_| {
            let part = parts.next().unwrap_or_default();
            String::from_utf8_lossy(part).into_owned()
        });
        Ok(News::Board(Board::Names(names)))
    }

    fn changed(
        &mut self,
        window: u32,
        what: u32,
        is_new: bool,
        news: &mut Vec<News>,
    ) -> io::Result<()> {
        let main = self.layers.first().map_or(0, |layer| layer.id);
        if window == self.root && what == RESOURCE_MANAGER {
            let zoom = self.read_zoom()?;
            if std::mem::replace(&mut self.zoom, zoom) != zoom {
                news.push(News::Zoom(zoom));
                let size = self.layers[0].size;
                news.push(News::Size(0, self.unzoomed(size.0), self.unzoomed(size.1)));
            }
        } else if window == self.root && what == self.atom("_XKB_RULES_NAMES") {
            news.push(self.board()?);
        } else if window == main && what == self.atom("_NET_WM_STATE") && self.away.is_none() {
            let (_, raw) = self.property(main, what, false)?;
            let states: Vec<u32> = raw
                .as_chunks::<4>()
                .0
                .iter()
                .map(|s| u32::from_ne_bytes(*s))
                .collect();
            let has = |name: &str| states.contains(&self.atom(name));
            let (is_wide, is_full) = (
                has("_NET_WM_STATE_MAXIMIZED_VERT"),
                has("_NET_WM_STATE_FULLSCREEN"),
            );
            let is_on_top = has("_NET_WM_STATE_ABOVE");
            let is_least = has("_NET_WM_STATE_HIDDEN");
            (self.is_wide, self.is_full, self.is_on_top) = (is_wide, is_full, is_on_top);
            news.extend([self.state(), News::Top(is_on_top)]);
            if is_least && !std::mem::replace(&mut self.is_least, is_least) {
                news.push(News::Least);
            }
            self.is_least = is_least;
        } else if window == main && what == self.atom("SNOUT_CLIP") && is_new {
            // One more piece of a large text. An empty one is the end.
            if let Some(mut coming) = self.coming.take() {
                const MOST: usize = 1 << 20;
                let (_, piece) = self.property(main, what, true)?;
                if piece.is_empty() || coming.len() > MOST {
                    let text = String::from_utf8_lossy(&coming).into_owned();
                    news.push(News::Pasted(text));
                } else {
                    coming.extend(piece);
                    self.coming = Some(coming);
                }
            }
        }
        Ok(())
    }

    /// Another program wants to paste what we copied, or receive what we dragged to it.
    fn give(&mut self, raw: &[u8]) {
        let (time, to, what) = (word(raw, 4), word(raw, 12), word(raw, 16));
        let (target, place) = (word(raw, 20), word(raw, 24));
        // An old program doesn't say where it wants the reply.
        let place = if place == 0 { target } else { place };
        let name = |atom: u32| NAMES.iter().zip(self.atoms).find(|(_, a)| *a == atom);
        // Whoever arrives after the drag is over can't receive what was copied in its place.
        let nothing = Clip::default();
        let clip = match &self.load {
            _ if what != self.atom("XdndSelection") => &self.clip,
            Some(load) => &load.clip,
            None => &nothing,
        };
        let mut is_done = true;
        if target == self.atom("TARGETS") {
            let mut forms: Vec<u32> = clip.forms().iter().map(|form| self.atom(form)).collect();
            forms.retain(|atom| *atom != 0);
            forms.extend([self.atom("TARGETS"), STRING]);
            self.write_words(to, place, ATOM, &forms);
        } else {
            let form = if target == STRING {
                Some("STRING")
            } else {
                name(target).map(|(n, _)| *n)
            };
            let data = form.and_then(|form| clip.data(form));
            let room = self.pipe.most.saturating_sub(64) * 4;
            match data.filter(|data| data.len() < room) {
                Some(data) => self.write(to, place, target, 8, &data),
                None => is_done = false,
            }
        }
        let mut answer = vec![31, 0, 0, 0];
        for part in [time, to, what, target, if is_done { place } else { 0 }] {
            answer.extend(part.to_ne_bytes());
        }
        answer.resize(32, 0);
        self.pipe.send(Ask::new(25, 0).all(&[to, 0]).bytes(&answer));
    }

    /// What we asked to paste arrived.
    fn take(&mut self, place: u32, news: &mut Vec<News>) -> io::Result<()> {
        if place == 0 {
            return Ok(());
        }
        let (kind, raw) = self.property(self.layers[0].id, place, true)?;
        if kind == self.atom("INCR") {
            self.coming = Some(Vec::new());
        } else {
            news.push(News::Pasted(String::from_utf8_lossy(&raw).into_owned()));
        }
        Ok(())
    }

    fn drop_sheet(&mut self, layer: Layer) {
        let window = &mut self.layers[layer];
        window.sheet = None;
        if let (Some((code, _)), 1..) = (self.shared, window.shared) {
            self.pipe
                .send(Ask::new(code, 2).u32(std::mem::take(&mut window.shared)));
        }
    }
}

/// `Xft.dpi` in the screen preferences, with 96 standing for the normal size.
fn zoom_of(text: &str) -> u32 {
    let dpi = text.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        (name.trim() == "Xft.dpi").then(|| value.trim().parse::<f32>().ok())?
    });
    ((dpi.unwrap_or(96.0) * 1.25) as u32).clamp(60, 1200)
}

impl Screen for X11 {
    fn fd(&self) -> RawFd {
        self.pipe.socket.as_raw_fd()
    }

    fn flush(&mut self) -> io::Result<()> {
        self.pipe.flush()
    }

    fn is_waiting(&self) -> bool {
        !self.pipe.queue.is_empty()
    }

    fn read(&mut self, news: &mut Vec<News>) -> io::Result<()> {
        if self.pipe.queue.is_empty() {
            self.pipe.receive()?;
        }
        loop {
            while let Some(message) = self.pipe.next() {
                self.pipe.queue.push_back(message);
            }
            let Some(message) = self.pipe.queue.pop_front() else {
                break;
            };
            self.handle(message, news)?;
        }
        self.pipe.flush()
    }

    fn sheet(
        &mut self,
        layer: Layer,
        size: (i32, i32),
        is_clear: &mut bool,
    ) -> io::Result<Option<&mut [u32]>> {
        *is_clear = false;
        let window = &self.layers[layer];
        if window.is_busy || !window.is_shown {
            return Ok(None);
        }
        let len = (size.0 * size.1) as usize;
        if window.sheet.as_ref().is_none_or(|sheet| sheet.len() != len) {
            self.drop_sheet(layer);
            let sheet = Sheet::new(len)?;
            if let Some((code, _)) = self.shared {
                let id = self.new_id();
                self.pipe.flush()?;
                self.pipe.out_file = Some(sheet.file.as_raw_fd());
                self.pipe.send(Ask::new(code, 6).all(&[id, 1]));
                self.pipe.flush()?;
                self.layers[layer].shared = id;
            }
            self.layers[layer].sheet = Some(sheet);
        }
        let window = &mut self.layers[layer];
        window.dots = size;
        Ok(window.sheet.as_mut().map(Sheet::dots))
    }

    fn show(&mut self, layer: Layer) -> io::Result<()> {
        let window = &mut self.layers[layer];
        let (w, h) = window.dots;
        window.is_busy = true;
        if let Some((code, _)) = self.shared {
            let ask = Ask::new(code, 3).all(&[window.id, self.pen]);
            let ask = ask
                .u16(w as u16)
                .u16(h as u16)
                .u16(0)
                .u16(0)
                .u16(w as u16)
                .u16(h as u16);
            let ask = ask
                .u16(0)
                .u16(0)
                .bytes(&[24, 2, 1, 0])
                .u32(window.shared)
                .u32(0);
            self.pipe.send(ask);
            return self.pipe.flush();
        }
        // Without shared memory, the drawing goes over the socket in strips that fit in one request.
        let Some(sheet) = window.sheet.as_mut() else {
            return Ok(());
        };
        let rows = ((self.pipe.most.min(1 << 18) - 8) / w.max(1) as usize).max(1);
        for (at, strip) in sheet.dots().chunks(rows * w as usize).enumerate() {
            let high = strip.len() / w as usize;
            let ask = Ask::new(72, 2).all(&[window.id, self.pen]);
            let ask = ask
                .u16(w as u16)
                .u16(high as u16)
                .u16(0)
                .u16((at * rows) as u16);
            let mut ask = ask.bytes(&[0, 24, 0, 0]);
            ask.0.extend(strip.iter().flat_map(|dot| dot.to_ne_bytes()));
            self.pipe.send(ask);
        }
        self.pipe.send(Ask::new(43, 0));
        self.sync = Some(self.pipe.count as u16);
        self.pipe.flush()
    }

    fn title(&mut self, title: &str) {
        let id = self.layers[0].id;
        let (name, kind) = (self.atom("_NET_WM_NAME"), self.atom("UTF8_STRING"));
        self.write(id, name, kind, 8, title.as_bytes());
        self.write(id, WM_NAME, kind, 8, title.as_bytes());
    }

    fn cursor(&mut self, cursor: Cursor) {
        let Some(layer) = self.over else { return };
        if self.cursor == Some(cursor) {
            return;
        }
        self.cursor = Some(cursor);
        // Without saying any, the system's one applies, which is already the arrow of the user's theme.
        let id = match cursor {
            Cursor::Text => self.glyph(152),
            Cursor::Hand => self.glyph(60),
            Cursor::Column => self.glyph(108),
            Cursor::Arrow | Cursor::Edge(_) => 0,
        };
        self.pipe
            .send(Ask::new(2, 0).all(&[self.layers[layer].id, 0x4000, id]));
    }

    /// On X11 the frame always belongs to the window manager, and it is on the frame that you move and resize.
    fn act(&mut self, deed: Deed) {
        let most = WIDE.map(|name| self.atom(name));
        let full = [self.atom("_NET_WM_STATE_FULLSCREEN"), 0];
        let ([one, other], is_on) = match deed {
            Deed::Most => (most, 1),
            Deed::Back => (most, 0),
            Deed::Fill => (full, 1),
            Deed::Unfill => (full, 0),
            Deed::Top(is_on) => ([self.atom("_NET_WM_STATE_ABOVE"), 0], u32::from(is_on)),
            _ => return,
        };
        let what = self.atom("_NET_WM_STATE");
        let ask = Ask::new(25, 0).all(&[self.root, 0x18_0000]);
        let ask = ask.bytes(&[33, 32, 0, 0]).all(&[self.layers[0].id, what]);
        self.pipe.send(ask.all(&[is_on, one, other, 1, 0]));
    }

    fn open(&mut self, from: Area, side: Side, size: (i32, i32)) {
        let Some(parent) = self.layers.last().map(|layer| layer.id) else {
            return;
        };
        let px = |v: i32| self.px(v);
        let from = Area::new(px(from.x), px(from.y), px(from.w), px(from.h));
        let size = (px(size.0), px(size.1));
        let Some((x, y)) = self.seen_at(parent, from.x, from.y) else {
            return;
        };
        let from = Area { x, y, ..from };
        let Ok(monitor) = self.monitor(from.x, from.y) else {
            return;
        };
        let area = place(from, side, size, monitor);
        let menu = self.window(area, true);
        let kind = self.atom("_NET_WM_WINDOW_TYPE_DROPDOWN_MENU");
        self.write_words(menu.id, self.atom("_NET_WM_WINDOW_TYPE"), ATOM, &[kind]);
        self.pipe.send(Ask::new(8, 0).u32(menu.id));
        if self.layers.len() == 1 {
            // Every click now comes to us, otherwise a click outside wouldn't close the menu.
            let ask = Ask::new(26, 1).u32(self.layers[0].id);
            let ask = ask.u16((BUTTONS | MOVES) as u16).u8(1).u8(1);
            self.pipe.send(ask.all(&[0, 0, self.time]));
        }
        self.layers.push(menu);
        self.cursor = None;
        let (w, h) = (self.unzoomed(area.w), self.unzoomed(area.h));
        // A menu is born with the right size, and nobody else tells what it is.
        self.post.send(News::Size(self.layers.len() - 1, w, h));
    }

    fn close(&mut self, left: usize) {
        while self.layers.len() > left + 1 {
            self.drop_sheet(self.layers.len() - 1);
            let menu = self.layers.pop().unwrap();
            self.pipe.send(Ask::new(4, 0).u32(menu.id));
            if self.layers.len() == 1 {
                self.pipe.send(Ask::new(27, 0).u32(0));
            }
        }
        if self.over.is_some_and(|over| over >= self.layers.len()) {
            self.over = None;
        }
        self.cursor = None;
    }

    fn copy(&mut self, clip: Clip) {
        let (id, what) = (self.layers[0].id, self.atom("CLIPBOARD"));
        self.pipe.send(Ask::new(22, 0).all(&[id, what, self.time]));
        (self.clip, self.is_owner) = (clip, true);
    }

    fn drag(&mut self, clip: Clip, tag: Tag) {
        // If the server is gone, the next read is what counts.
        _ = self.load_up(clip, &tag);
    }

    fn paste(&mut self) {
        if self.is_owner {
            self.post.send(News::Pasted(self.clip.text.clone()));
            return;
        }
        let (what, kind) = (self.atom("CLIPBOARD"), self.atom("UTF8_STRING"));
        let parts = [
            self.layers[0].id,
            what,
            kind,
            self.atom("SNOUT_CLIP"),
            self.time,
        ];
        self.pipe.send(Ask::new(24, 0).all(&parts));
    }

    fn is_owner(&self) -> bool {
        self.is_owner
    }

    fn vanish(&mut self, size: (i32, i32)) {
        self.close(0);
        self.drop_sheet(0);
        self.layers[0].is_shown = false;
        let id = self.layers[0].id;
        let is_whole = self.is_wide || self.is_full;
        self.away = Some(Away {
            size: (self.px(size.0), self.px(size.1)),
            corner: self.seen_at(id, 0, 0).filter(|_| !is_whole),
        });
        self.pipe.send(Ask::new(10, 0).u32(id));
    }

    /// The window manager only acts at once for whoever says it was the user who asked, which is what the 2 means.
    fn rise(&mut self, _token: Option<String>) -> io::Result<()> {
        let id = self.layers[0].id;
        if let Some(Away { size, corner }) = self.away.take() {
            self.wish_state();
            self.hint(id, corner.is_some());
            let mut values = Vec::new();
            values.extend(corner.map(|(x, y)| [x as u32, y as u32]).iter().flatten());
            values.extend([size.0 as u32, size.1 as u32]);
            let mask = if corner.is_some() { 15 } else { 12 };
            let ask = Ask::new(12, 0).u32(id).u16(mask).u16(0);
            self.pipe.send(ask.all(&values));
        }
        self.pipe.send(Ask::new(8, 0).u32(id));
        let ask = Ask::new(25, 0).all(&[self.root, 0x18_0000]);
        let ask = ask.bytes(&[33, 32, 0, 0]);
        let ask = ask.all(&[id, self.atom("_NET_ACTIVE_WINDOW")]);
        self.pipe.send(ask.all(&[2, self.time, 0, 0, 0]));
        self.pipe.flush()
    }
}

/// A key that arrives here with any program in front.
pub struct Grab {
    pipe: Pipe,
    root: u32,
    /// The first key number and how many there are.
    range: (u8, u8),
    combo: Combo,
}

/// The number of the key that has `sym` written on it. What it writes on its own counts more than what it writes with Shift.
fn key_with(raw: &[u8], per_key: usize, first: u8, sym: u32) -> Option<u8> {
    let count = raw.len() / 4 / per_key.max(1);
    let found = (0..per_key)
        .find_map(|level| (0..count).find(|key| word(raw, (key * per_key + level) * 4) == sym))?;
    first.checked_add(found as u8)
}

impl Grab {
    /// `None` if the combination already belongs to another program.
    pub fn open(combo: Combo) -> io::Result<Option<Self>> {
        let (pipe, setup) = enter()?;
        let mut this = Self {
            pipe,
            root: word(first_screen(&setup)?, 0),
            range: (
                setup[34],
                setup[35].saturating_sub(setup[34]).saturating_add(1),
            ),
            combo,
        };
        Ok(this.take()?.then_some(this))
    }

    fn take(&mut self) -> io::Result<bool> {
        let (first, count) = self.range;
        let ask = Ask::new(101, 0).bytes(&[first, count, 0, 0]);
        let reply = self.pipe.ask(ask)?.unwrap_or_default();
        let per_key = usize::from(reply.get(1).copied().unwrap_or_default());
        let raw = reply.get(32..).unwrap_or_default();
        let key = key_with(raw, per_key, first, self.combo.key).ok_or(io::ErrorKind::NotFound)?;
        let marks = [
            (self.combo.shift, 1),
            (self.combo.ctrl, 4),
            (self.combo.alt, 8),
            (self.combo.logo, 0x40),
        ];
        let marks: u16 = marks.iter().filter(|mark| mark.0).map(|mark| mark.1).sum();
        self.pipe.is_refused = false;
        // With Caps Lock or Num Lock on the combination is a different one for the server.
        for lock in [0, 2, 0x10, 0x12] {
            let ask = Ask::new(33, 0).u32(self.root).u16(marks | lock);
            self.pipe.send(ask.bytes(&[key, 1, 1, 0, 0, 0]));
        }
        // The refusal comes without anyone asking. When this reply arrives, the refusal has already arrived.
        self.pipe.ask(Ask::new(43, 0))?;
        Ok(!self.pipe.is_refused)
    }

    /// Releases the key, and only returns once the server has released it.
    pub fn leave(&mut self) -> io::Result<()> {
        // Zero is any key, and 0x8000, any combination.
        let ask = Ask::new(34, 0).u32(self.root).u16(0x8000).u16(0);
        self.pipe.send(ask);
        self.pipe.ask(Ask::new(43, 0)).map(drop)
    }

    pub fn fd(&self) -> RawFd {
        self.pipe.socket.as_raw_fd()
    }

    /// Whether the key was pressed. A change of keyboard changes its number, and it has to be asked for again.
    pub fn read(&mut self) -> io::Result<bool> {
        self.pipe.receive()?;
        let (mut is_pressed, mut is_new) = (false, false);
        while let Some(message) = self.pipe.queue.pop_front().or_else(|| self.pipe.next()) {
            match message[0] & 0x7F {
                2 => is_pressed = true,
                34 => is_new = true,
                _ => {}
            }
        }
        if is_new {
            self.leave()?;
            self.take()?;
        }
        Ok(is_pressed)
    }
}

/// Where a menu goes on screen: on the requested side, on the other if it doesn't fit and, with no place at all, against the edge and shorter.
fn place(from: Area, side: Side, (w, h): (i32, i32), monitor: Area) -> Area {
    let high = h.min(monitor.h);
    let slide = |at: i32, len: i32, start: i32, room: i32| at.min(start + room - len).max(start);
    let (x, y) = match side {
        Side::Beside => {
            let is_far = from.right() + w > monitor.right() && from.x - w >= monitor.x;
            (if is_far { from.x - w } else { from.right() }, from.y)
        }
        _ => {
            let is_low = from.below() + high > monitor.below() && from.y - high >= monitor.y;
            let x = if side == Side::BelowRight {
                from.right() - w
            } else {
                from.x
            };
            (x, if is_low { from.y - high } else { from.below() })
        }
    };
    Area::new(
        slide(x, w, monitor.x, monitor.w),
        slide(y, high, monitor.y, monitor.h),
        w,
        high,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn password_is_that_of_the_right_display() {
        let mut raw = Vec::new();
        let mut put = |number: &str, name: &str, data: &[u8]| {
            raw.extend(256u16.to_be_bytes());
            for part in [b"casa".as_slice(), number.as_bytes(), name.as_bytes(), data] {
                raw.extend((part.len() as u16).to_be_bytes());
                raw.extend(part);
            }
        };
        put("0", "OUTRO-JEITO", b"nada");
        put("1", "MIT-MAGIC-COOKIE-1", b"um");
        put("0", "MIT-MAGIC-COOKIE-1", b"zero");
        assert_eq!(find_cookie(&raw, "0").unwrap(), b"zero");
        assert_eq!(find_cookie(&raw, "1").unwrap(), b"um");
        assert_eq!(find_cookie(&raw, "7"), None);
        for cut in 0..raw.len() {
            _ = find_cookie(&raw[..cut], "0");
        }
    }

    #[test]
    fn scaling_comes_from_the_screen_text_size() {
        assert_eq!(zoom_of("*foo:\t1\nXft.dpi:\t144\nXft.hinting: 1\n"), 180);
        assert_eq!(zoom_of("Xft.dpi: 96"), 120);
        assert_eq!(zoom_of(""), 120);
        assert_eq!(zoom_of("Xft.dpi: muito"), 120);
    }

    #[test]
    fn menu_never_leaves_the_screen() {
        let monitor = Area::new(1280, 0, 1280, 800);
        for x in (1280..2560).step_by(160) {
            for y in (0..800).step_by(100) {
                for side in [Side::Below, Side::BelowRight, Side::Beside] {
                    for size in [(200, 300), (300, 900)] {
                        let from = Area::new(x, y, 80, 28);
                        let area = place(from, side, size, monitor);
                        assert_eq!(area.meet(&monitor), area, "{from:?} {side:?} {size:?}");
                        assert_eq!(area.h, size.1.min(monitor.h));
                    }
                }
            }
        }
        let from = Area::new(1300, 50, 80, 28);
        assert_eq!(place(from, Side::Below, (200, 300), monitor).y, 78);
        // It doesn't fit below, and it opens upward without covering where it came from.
        let low = Area::new(1300, 750, 80, 28);
        assert_eq!(place(low, Side::Below, (200, 300), monitor).below(), 750);
        let edge = Area::new(2440, 50, 80, 28);
        assert_eq!(place(edge, Side::Beside, (200, 300), monitor).right(), 2440);
    }

    /// A fake server, which only knows how to say where the window is. Returns everything it was asked.
    fn serve(mut server: UnixStream, corner: (i16, i16)) -> Vec<Vec<u8>> {
        let (mut asked, mut head) = (Vec::new(), [0; 4]);
        while server.read_exact(&mut head).is_ok() {
            let mut whole = head.to_vec();
            whole.resize(usize::from(half(&head, 2)) * 4, 0);
            server.read_exact(&mut whole[4..]).unwrap();
            asked.push(whole);
            if head[0] == 40 {
                let mut reply = [0; 32];
                (reply[0], reply[1]) = (1, 1);
                reply[2..4].copy_from_slice(&(asked.len() as u16).to_ne_bytes());
                reply[12..14].copy_from_slice(&corner.0.to_ne_bytes());
                reply[14..16].copy_from_slice(&corner.1.to_ne_bytes());
                server.write_all(&reply).unwrap();
            }
        }
        asked
    }

    #[test]
    fn hidden_window_returns_to_the_same_place() {
        for (is_wide, mask, area) in [
            (false, 15, vec![-20i32 as u32, 90, 640, 480]),
            (true, 12, vec![640, 480]),
        ] {
            let (socket, server) = UnixStream::pair().unwrap();
            let server = std::thread::spawn(|| serve(server, (-20, 90)));
            let (post, _news) = Post::new().unwrap();
            let mut screen = X11::new(Pipe::over(socket.into()), post, 0);
            (screen.root, screen.is_wide) = (1, is_wide);
            screen.layers.push(Window {
                id: 7,
                size: (900, 700),
                ..Window::default()
            });
            screen.vanish((640, 480));
            screen.rise(None).unwrap();
            assert!(screen.away.is_none());
            drop(screen);
            let asked = server.join().unwrap();
            let at = |code: u8| asked.iter().position(|ask| ask[0] == code).unwrap();
            let moved = &asked[at(12)];
            assert_eq!((word(moved, 4), half(moved, 8)), (7, mask));
            let values = moved[12..].as_chunks::<4>().0.iter();
            let values: Vec<_> = values.map(|raw| u32::from_ne_bytes(*raw)).collect();
            assert_eq!(values, area);
            assert!(at(10) < at(12) && at(12) < at(8), "before it shows");
            let is_hint = |ask: &&Vec<u8>| ask[0] == 18 && word(ask, 8) == WM_NORMAL_HINTS;
            let hint = asked.iter().rfind(is_hint).unwrap();
            assert_eq!(
                word(hint, 24) & 1 == 1,
                !is_wide,
                "the place is the one asked for"
            );
        }
    }

    #[test]
    fn half_a_message_waits_for_the_rest() {
        let (socket, _other) = UnixStream::pair().unwrap();
        let mut pipe = Pipe::over(socket.into());
        // A reply with eight extra bytes and an ordinary event.
        let mut reply = vec![0u8; 40];
        (reply[0], reply[4]) = (1, 2);
        let mut event = vec![0u8; 32];
        event[0] = 12;
        for byte in reply.iter().chain(&event) {
            assert!(pipe.input.len() < 40);
            pipe.input.push(*byte);
            if pipe.input.len() == 40 {
                assert_eq!(pipe.next().unwrap(), reply);
            }
        }
        assert_eq!(pipe.next().unwrap(), event);
        assert_eq!(pipe.next(), None);
    }

    #[test]
    fn large_request_carries_its_size_separately() {
        let (socket, _other) = UnixStream::pair().unwrap();
        let mut pipe = Pipe::over(socket.into());
        pipe.most = 1 << 22;
        pipe.send(Ask::new(16, 0).name("abc"));
        assert_eq!((pipe.out.len(), half(&pipe.out, 2)), (12, 3));
        pipe.out.clear();
        pipe.send(Ask::new(72, 2).bytes(&vec![7; 1 << 19]));
        let words = pipe.out.len() / 4;
        assert_eq!(
            (half(&pipe.out, 2), word(&pipe.out, 4) as usize),
            (0, words)
        );
    }
}
