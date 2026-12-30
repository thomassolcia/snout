//! What a window or a tab starts with: the search, the filter and the order.
//!
//! All windows stay in the same process, because one more there costs about 0.1 MB, and in a process of its own it would cost the 4.4 all over again. So whoever opens Snout again only hands the request to the one already open and exits.

use snout::kind::Kind;
use snout::pipe::wide;
use snout::property::LONGEST;
use snout::protocol::MAX_TEXT;
use snout::search::Order;
use snout::setup::{WINDOW, show_window};
use windows_sys::Win32::Foundation::{HWND, LPARAM};
use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, FindWindowW, GetWindowThreadProcessId, SMTO_ABORTIFHUNG, SMTO_BLOCK,
    SendMessageTimeoutW, WM_COPYDATA,
};

/// Says that the WM_COPYDATA carries one of these, and not the answer of the folder picker.
const MARK: usize = 0x534E_5354;
/// How long to wait for the window already open, in milliseconds.
const PATIENCE: u32 = 3000;

/// Where the search shows up when there is already an open window.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Place {
    /// In place of the one that is there.
    #[default]
    Here,
    Tab,
    Window,
}

impl Place {
    const ALL: [Self; 3] = [Self::Here, Self::Tab, Self::Window];
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Start {
    pub text: String,
    pub kind: Option<Kind>,
    /// Without one, the last one the user used applies.
    pub order: Option<(Order, bool)>,
    /// The property that sorts the list instead of `order`, and whether it goes from largest to smallest.
    pub by: Option<(String, bool)>,
    pub place: Place,
    /// With the options screen already open.
    pub options: bool,
}

impl Start {
    /// A new window, with no search at all.
    pub fn window() -> Self {
        Self {
            place: Place::Window,
            ..Self::default()
        }
    }

    /// The window with the options screen on top, without touching the search that is in it.
    pub fn options() -> Self {
        Self {
            options: true,
            ..Self::default()
        }
    }

    /// Hands the request to the window already open. Returns whether there was one.
    pub fn hand_over(&self) -> bool {
        if *self == Self::default() {
            return show_window();
        }
        // SAFETY: the class is constant. A window that closes in the middle only makes the calls fail, and the data lives while it is sent.
        unsafe {
            let window = FindWindowW(WINDOW, std::ptr::null());
            if window.is_null() {
                return false;
            }
            // This process has just been opened by the user and can come to the front. The other one can only if this one lets it.
            let mut owner = 0;
            GetWindowThreadProcessId(window, &mut owner);
            AllowSetForegroundWindow(owner);
            self.send(window)
        }
    }

    fn send(&self, window: HWND) -> bool {
        let raw = self.pack();
        let data = COPYDATASTRUCT {
            dwData: MARK,
            cbData: raw.len() as u32,
            lpData: raw.as_ptr() as *mut _,
        };
        let mut answer = 0;
        // SAFETY: the structure and the data live until the call returns.
        let is_sent = unsafe {
            let how = SMTO_ABORTIFHUNG | SMTO_BLOCK;
            let data = (&raw const data) as LPARAM;
            SendMessageTimeoutW(window, WM_COPYDATA, 0, data, how, PATIENCE, &mut answer)
        };
        is_sent != 0 && answer != 0
    }

    /// The request that came in a WM_COPYDATA. `None` if it is something else.
    ///
    /// # Safety
    /// `l` must be the parameter of the message being handled.
    pub unsafe fn received(l: LPARAM) -> Option<Self> {
        // SAFETY: in this message `l` points to the structure, and Windows has copied here the data it describes.
        unsafe {
            let data = &*(l as *const COPYDATASTRUCT);
            if data.dwData != MARK || data.lpData.is_null() || data.cbData as usize > MAX_TEXT {
                return None;
            }
            let raw = std::slice::from_raw_parts(data.lpData.cast(), data.cbData as usize);
            Self::unpack(raw)
        }
    }

    /// Four numbers on one line, with zero for what was not said, the property that sorts, if there is one, and the search after it.
    fn pack(&self) -> Vec<u8> {
        let place = self.place as usize;
        let kind = self.kind.map_or(0, |kind| kind as usize + 1);
        let order = self.order.map_or(0, |(order, is_descending)| {
            (order as usize) * 2 + is_descending as usize + 1
        });
        let options = self.options as u8;
        let by = self
            .by
            .as_ref()
            .map_or(String::new(), |(field, is_descending)| {
                format!(" {}{field}", if *is_descending { '-' } else { '+' })
            });
        format!("{place} {kind} {order} {options}{by}\n{}", self.text).into_bytes()
    }

    /// Any program can send one of these messages, so whatever does not make sense is refused as a whole.
    fn unpack(raw: &[u8]) -> Option<Self> {
        let (head, text) = std::str::from_utf8(raw).ok()?.split_once('\n')?;
        let mut parts = head.split(' ');
        let mut next = || parts.next()?.parse::<usize>().ok();
        let (place, kind, order) = (next()?, next()?, next()?);
        let options = next()? != 0;
        let by = match parts.next() {
            Some(by) => Some(property(by)?),
            None => None,
        };
        let kind = match kind.checked_sub(1) {
            Some(at) => Some(*Kind::ALL.get(at)?),
            None => None,
        };
        let order = match order.checked_sub(1) {
            Some(at) => Some((*Order::ALL.get(at / 2)?, at % 2 == 1)),
            None => None,
        };
        Some(Self {
            text: text.replace(char::is_control, " "),
            kind,
            order,
            by,
            place: *Place::ALL.get(place)?,
            options,
        })
    }
}

/// The sign of the order and the name of a property, which is never more than letters, numbers and dots.
fn property(by: &str) -> Option<(String, bool)> {
    let is_descending = by.starts_with('-');
    let field = by.strip_prefix(['-', '+'])?;
    let is_name = |c: char| c.is_ascii_alphanumeric() || ".-_".contains(c);
    let is_good = !field.is_empty() && field.len() <= LONGEST && field.chars().all(is_name);
    is_good.then(|| (field.to_owned(), is_descending))
}

/// The title of the window, which is what it is called in the taskbar. With several open, the search is what tells which is which.
pub fn title(search: &str) -> Vec<u16> {
    let search = search.trim();
    if search.is_empty() {
        wide("Snout")
    } else {
        wide(&format!("{search} - Snout"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_round_trips() {
        for start in [
            Start::default(),
            Start::window(),
            Start::options(),
            Start {
                text: "ação \"nota fiscal\" 🎉".into(),
                kind: Some(Kind::Picture),
                order: Some((Order::Size, true)),
                by: None,
                place: Place::Window,
                options: true,
            },
            Start {
                text: "praia".into(),
                by: Some(("Snout.Width".into(), true)),
                ..Start::default()
            },
            Start {
                by: Some(("System.Music.Artist".into(), false)),
                ..Start::default()
            },
            Start {
                kind: Some(Kind::ALL[0]),
                order: Some((Order::ALL[0], false)),
                ..Start::default()
            },
        ] {
            assert_eq!(Start::unpack(&start.pack()), Some(start));
        }
    }

    #[test]
    fn broken_request_is_refused() {
        for bad in [
            &b""[..],
            b"0 0 0 0",
            b"0 0 0\nfoto",
            b"9 0 0 0\nfoto",
            b"0 99 0 0\nfoto",
            b"0 0 99 0\nfoto",
            b"-1 0 0 0\nfoto",
            b"0 0 0 0 Snout.Width\nfoto",
            b"0 0 0 0 +\nfoto",
            b"0 0 0 0 +a/b\nfoto",
            b"0 0 0 0\n\xFF",
        ] {
            assert_eq!(Start::unpack(bad), None, "{bad:?}");
        }
        // A line break in the middle does not fit in a single line field.
        assert_eq!(Start::unpack(b"0 0 0 0\na\nb").unwrap().text, "a b");
    }

    #[test]
    fn message_about_something_else_is_not_a_request() {
        let raw = Start::window().pack();
        let read = |mark, size| {
            let data = COPYDATASTRUCT {
                dwData: mark,
                cbData: size as u32,
                lpData: raw.as_ptr() as *mut _,
            };
            // SAFETY: it is the structure the message carries, and whoever refuses by the size does not get to read the data.
            unsafe { Start::received((&raw const data) as LPARAM) }
        };
        assert_eq!(read(MARK, raw.len()), Some(Start::window()));
        assert_eq!(read(MARK + 1, raw.len()), None);
        assert_eq!(read(MARK, MAX_TEXT * 2), None);
        assert_eq!(read(MARK, 0), None);
    }

    #[test]
    fn title_says_which_window_it_is() {
        let read = |search| String::from_utf16(&title(search)).unwrap();
        assert_eq!(read("  "), "Snout\0");
        assert_eq!(read("foto praia "), "foto praia - Snout\0");
    }
}
