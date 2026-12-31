//! What the window asks of the system and what it hears from it, the same on Wayland and on X11. Each one is handled in `wayland.rs` and in `x11.rs`.

use super::canvas::Area;
use super::carry::Reply;
use super::outside::{Report, Swap};
use super::trash::Outcome;
use std::ffi::OsString;
use std::io;
use std::os::fd::{OwnedFd, RawFd};
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};

/// One of our windows: the main one is zero, and the open menus come after it, in the order in which one opened the other.
pub type Layer = usize;

/// The edges of the window, one in each bit, as Wayland counts them.
pub mod edge {
    pub const TOP: u32 = 1;
    pub const BELOW: u32 = 2;
    pub const LEFT: u32 = 4;
    pub const RIGHT: u32 = 8;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cursor {
    Arrow,
    Text,
    /// Over what opens with a single click.
    Hand,
    /// Between two columns.
    Column,
    Edge(u32),
}

/// What only the window manager knows how to do with ours.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Deed {
    Move,
    Edge(u32),
    Least,
    Most,
    /// Back to the size from before.
    Back,
    /// The whole screen, with no frame at all, and the way back from it.
    Fill,
    Unfill,
    /// Stays in front of the others, or stops doing so.
    Top(bool),
    /// The menu every window has, at this place in it.
    Menu(i32, i32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Button {
    Left,
    Middle,
    Right,
}

/// Where a menu comes out from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Side {
    /// Below `Area`, starting at its left.
    Below,
    /// Below, ending at its right.
    BelowRight,
    /// To the side, for a menu that comes out of a line of another one.
    Beside,
}

/// The keyboard layout.
#[derive(Debug)]
pub enum Board {
    File(OwnedFd, u32),
    /// The rules, the model, the language, the variant and the options, for whoever only knows the names.
    Names([String; 5]),
}

/// What goes to the clipboard. Whoever pastes picks the form they understand.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Clip {
    pub text: String,
    /// The paths of the files, empty when there is only text.
    pub files: Vec<Vec<u8>>,
    pub is_cut: bool,
}

/// How far what is dragged with the mouse stays from the tip of the arrow, not counting the scaling.
pub const ASIDE: i32 = 14;

/// The drawing that follows the mouse arrow while a file is dragged, already at the screen's scale.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tag {
    pub dots: Vec<u32>,
    pub size: (i32, i32),
}

#[derive(Debug)]
pub enum News {
    /// A window now has this size, not counting the screen's scaling.
    Size(Layer, i32, i32),
    /// How much the screen scales, in 120ths.
    Zoom(u32),
    /// Whether the system is the one drawing the frame.
    Framed(bool),
    State {
        is_active: bool,
        is_wide: bool,
        is_full: bool,
    },
    /// Whether the window stays in front of the others. Only a system where a program can ask for that says so.
    Top(bool),
    Close,
    /// The window was minimized. On Wayland the program doesn't find out.
    Least,
    /// What is on the screen was lost, and has to be drawn again.
    Lost(Layer),
    /// The mouse is on this window, not counting the scaling.
    Point(Layer, f32, f32),
    Leave,
    Press(Button),
    Release(Button),
    /// How many lines the wheel moved.
    Wheel(f32),
    Board(Board),
    Hold([u32; 4]),
    /// How many times per second a held key repeats, and after how long. Zero when the system is the one repeating.
    Pace(u32, u32),
    Key {
        key: u32,
        is_down: bool,
    },
    /// The keys now go to another window.
    Unheard,
    /// The program called to open this said it couldn't.
    Unopened(String),
    /// The items the user asked to delete are gone, or it didn't work.
    Away(Outcome),
    /// What is being copied or moved went a bit further, and at the end how it went.
    Carrying,
    Carried(Reply),
    /// The names of several items changed, or didn't.
    Renamed(super::names::Reply),
    /// The list is in the file, or it didn't work.
    Exported(Result<usize, crate::export::Trouble>),
    /// What changed last, for the question with this number, or nothing if nobody answered.
    Latest(u64, Option<Vec<snout::changes::News>>),
    /// How the disks are, or nothing if the service didn't answer, and how what was asked of the administrator ended.
    Drives(Option<Vec<crate::drives::Drive>>),
    Altered(super::drives::Ended),
    /// GitHub was asked which is the latest version, and this says whether it answered.
    Updated(bool),
    /// What is now in effect for search through the browser, or why it didn't work, and the port asked for.
    Served(u16, io::Result<snout::web::Config>),
    /// How the change of the icon or of the key that opens Snout went.
    Outside(Swap, Report),
    /// Thumbnails of the grid are ready, or the file of the preview pane.
    Pictured,
    /// What there is at one level of the folder tree.
    Folders(super::window::Arrival),
    /// How many lines the wheel or the touchpad moved sideways.
    Slide(f32),
    /// The system closed the menus.
    Dismissed,
    Pasted(String),
}

/// Where the other threads send news through, with a bell to wake the window.
#[derive(Clone)]
pub struct Post {
    out: Sender<News>,
    bell: RawFd,
}

impl Post {
    pub fn new() -> io::Result<(Self, Receiver<News>)> {
        // SAFETY: the call only takes numbers, and the bell lasts until the end of the program.
        let bell = unsafe { libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK) };
        if bell < 0 {
            return Err(io::Error::last_os_error());
        }
        let (out, news) = channel();
        Ok((Self { out, bell }, news))
    }

    pub fn bell(&self) -> RawFd {
        self.bell
    }

    pub fn ring(&self) {
        let one = 1u64;
        // SAFETY: the bell takes eight bytes.
        unsafe { libc::write(self.bell, (&raw const one).cast(), 8) };
    }

    pub fn hush(&self) {
        let mut value = 0u64;
        // SAFETY: the bell always hands over eight bytes.
        unsafe { libc::read(self.bell, (&raw mut value).cast(), 8) };
    }

    pub fn send(&self, news: News) {
        _ = self.out.send(news);
        self.ring();
    }
}

pub trait Screen {
    fn fd(&self) -> RawFd;
    fn flush(&mut self) -> io::Result<()>;
    /// Reads what has already arrived. There may be nothing new.
    fn read(&mut self, news: &mut Vec<News>) -> io::Result<()>;
    /// A sheet of `size` pixels to draw on, or nothing if it isn't time yet. `is_clear` asks for one that shows what is behind it, and comes back `false` if the system doesn't have that.
    fn sheet(
        &mut self,
        layer: Layer,
        size: (i32, i32),
        is_clear: &mut bool,
    ) -> io::Result<Option<&mut [u32]>>;
    fn show(&mut self, layer: Layer) -> io::Result<()>;
    fn title(&mut self, title: &str);
    fn cursor(&mut self, cursor: Cursor);
    fn act(&mut self, deed: Deed);
    /// Opens a menu with this size, not counting the scaling, attached to an area of the topmost window. It may come out smaller if it doesn't fit on the screen.
    fn open(&mut self, from: Area, side: Side, size: (i32, i32));
    /// Closes menus until `left` remain.
    fn close(&mut self, left: usize);
    fn copy(&mut self, clip: Clip);
    /// Carries this along with the mouse, whose button is down, to the program where it is released.
    fn drag(&mut self, clip: Clip, tag: Tag);
    /// Asks for the text of the clipboard, which arrives later as news.
    fn paste(&mut self);
    /// Whether what we copied still holds. Without the program open it is lost.
    fn is_owner(&self) -> bool;
    /// Takes the window off the screen without quitting the program. `rise` is what brings it back, with the size `size`, which is the one it has when it doesn't fill the whole screen.
    fn vanish(&mut self, size: (i32, i32));
    /// Puts the window in front of the others. The `token` is the desktop's pass for that, which not all of them give.
    fn rise(&mut self, token: Option<String>) -> io::Result<()>;
    /// Whether there is already news read and waiting, so it isn't time to sleep.
    fn is_waiting(&self) -> bool {
        false
    }
}

/// The forms in which the same content is offered, from the most complete to the simplest.
pub mod form {
    pub const FILES: &str = "text/uri-list";
    /// What the file managers of GNOME, Cinnamon and Xfce expect.
    pub const GNOME: &str = "x-special/gnome-copied-files";
    /// Tells KDE's that it is a move.
    pub const CUT: &str = "application/x-kde-cutselection";
    pub const TEXTS: [&str; 5] = [
        "text/plain;charset=utf-8",
        "text/plain",
        "UTF8_STRING",
        "TEXT",
        "STRING",
    ];
}

impl Clip {
    pub fn forms(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if !self.files.is_empty() {
            out.extend([form::FILES, form::GNOME]);
            if self.is_cut {
                out.push(form::CUT);
            }
        }
        out.extend(form::TEXTS);
        out
    }

    pub fn data(&self, wanted: &str) -> Option<Vec<u8>> {
        let links = || self.files.iter().map(|path| link(path));
        Some(match wanted {
            form::FILES => links().map(|link| link + "\r\n").collect::<String>().into(),
            form::GNOME => {
                let what = if self.is_cut { "cut" } else { "copy" };
                let lines: Vec<String> = [what.to_owned()].into_iter().chain(links()).collect();
                lines.join("\n").into()
            }
            form::CUT => vec![b'0' + u8::from(self.is_cut)],
            _ if form::TEXTS.contains(&wanted) => self.text.clone().into(),
            _ => return None,
        })
    }
}

/// The address of a file.
pub fn link(path: &[u8]) -> String {
    format!("file://{}", escaped(path))
}

/// The path in a `file://` address, back to the bytes it has on disk.
pub fn path_in(link: &str) -> Option<PathBuf> {
    let link = link.strip_prefix("file://")?;
    // Between the slashes there may be the name of the computer itself.
    let mut rest = link.as_bytes().get(link.find('/')?..)?;
    let mut path = Vec::with_capacity(rest.len());
    while let [byte, tail @ ..] = rest {
        rest = tail;
        if *byte != b'%' {
            path.push(*byte);
            continue;
        }
        let (code, tail) = rest.split_at_checked(2)?;
        path.push(u8::from_str_radix(std::str::from_utf8(code).ok()?, 16).ok()?);
        rest = tail;
    }
    Some(PathBuf::from(OsString::from_vec(path)))
}

/// A path with whatever isn't a letter, a digit or a plain sign written in hexadecimal.
pub fn escaped(path: &[u8]) -> String {
    let mut out = String::with_capacity(path.len());
    for byte in path {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => {
                out.push(char::from(*byte));
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_go_out_the_way_each_program_understands() {
        let clip = Clip {
            text: "/a/b c.txt\n/ç".to_owned(),
            files: vec![b"/a/b c.txt".to_vec(), "/ç".as_bytes().to_vec()],
            is_cut: false,
        };
        let data = |clip: &Clip, form: &str| String::from_utf8(clip.data(form).unwrap()).unwrap();
        assert_eq!(
            data(&clip, form::FILES),
            "file:///a/b%20c.txt\r\nfile:///%C3%A7\r\n"
        );
        assert_eq!(
            data(&clip, form::GNOME),
            "copy\nfile:///a/b%20c.txt\nfile:///%C3%A7"
        );
        assert_eq!(data(&clip, "text/plain"), clip.text);
        assert_eq!(clip.data("image/png"), None);
        assert!(!clip.forms().contains(&form::CUT));
        let cut = Clip {
            is_cut: true,
            ..clip
        };
        assert_eq!(data(&cut, form::GNOME).lines().next(), Some("cut"));
        assert_eq!(data(&cut, form::CUT), "1");
        for form in cut.forms() {
            assert!(cut.data(form).is_some(), "{form}");
        }
    }

    #[test]
    fn text_only_offers_no_file() {
        let clip = Clip {
            text: "oi".to_owned(),
            ..Clip::default()
        };
        assert_eq!(clip.forms(), form::TEXTS);
    }

    /// A name that isn't text still leads to the same file.
    #[test]
    fn address_keeps_every_byte() {
        assert_eq!(link(b"/a%\xFF#?"), "file:///a%25%FF%23%3F");
        for path in [&b"/a%\xFF#?"[..], "/ç é/x".as_bytes()] {
            let back = path_in(&link(path)).unwrap();
            assert_eq!(back.into_os_string().into_vec(), path);
        }
        assert_eq!(path_in("file://ana/x"), Some("/x".into()));
        for wrong in ["/x", "http://a/x", "file://", "file:///%", "file:///%G0"] {
            assert_eq!(path_in(wrong), None, "{wrong}");
        }
    }
}
