//! The right-click menu inside a text field.
//!
//! The Windows field brings its own, with the stock gray look in the middle of our colors and lines that almost nobody uses. The actions are still those of the field itself, and only the menu is ours.

use super::App;
use super::menu::{Command, Entry};
use snout::hotkey::HotKey;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
use windows_sys::Win32::System::DataExchange::IsClipboardFormatAvailable;
use windows_sys::Win32::System::Ole::CF_UNICODETEXT;
use windows_sys::Win32::UI::Controls::{EM_CANUNDO, EM_GETSEL, EM_SETSEL, EM_UNDO};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, SetFocus, VK_A, VK_C, VK_DELETE, VK_V, VK_X, VK_Z,
};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Typing {
    Undo,
    Cut,
    Copy,
    Paste,
    Clear,
    All,
}

use Command::Type;
use Entry::{Item, Line};

pub const WRITING: &[Entry] = &[
    Item(Type(Typing::Undo)),
    Line,
    Item(Type(Typing::Cut)),
    Item(Type(Typing::Copy)),
    Item(Type(Typing::Paste)),
    Item(Type(Typing::Clear)),
    Line,
    Item(Type(Typing::All)),
];
/// In a field that only shows, like the one in the pane, the rest would always be disabled.
const READING: &[Entry] = &[Item(Type(Typing::Copy)), Item(Type(Typing::All))];

const OURS: usize = 3;

impl Typing {
    /// Whether it makes sense in this field now.
    pub fn suits(self, edit: HWND) -> bool {
        let (mut start, mut end) = (0_u32, 0_u32);
        // SAFETY: both numbers live through the call, and the rest only queries.
        unsafe {
            let (from, to) = (&raw mut start, &raw mut end);
            SendMessageW(edit, EM_GETSEL, from as usize, to as isize);
            let len = GetWindowTextLengthW(edit) as u32;
            match self {
                // Windows lets no copy out of a password, and the enabled line would do nothing.
                Self::Cut | Self::Copy if GetWindowLongW(edit, GWL_STYLE) & ES_PASSWORD != 0 => {
                    false
                }
                Self::Undo => SendMessageW(edit, EM_CANUNDO, 0, 0) != 0,
                Self::Cut | Self::Copy | Self::Clear => start < end,
                Self::Paste => IsClipboardFormatAvailable(CF_UNICODETEXT as u32) != 0,
                Self::All => len > 0 && end - start < len,
            }
        }
    }

    /// The key that does the same. It belongs to the field itself, so it is not among those the user can change.
    pub fn key(self) -> HotKey {
        let key = match self {
            Self::Undo => VK_Z,
            Self::Cut => VK_X,
            Self::Copy => VK_C,
            Self::Paste => VK_V,
            Self::Clear => VK_DELETE,
            Self::All => VK_A,
        };
        HotKey {
            ctrl: self != Self::Clear,
            alt: false,
            shift: false,
            key,
        }
    }

    pub fn act(self, edit: HWND) {
        let (message, l) = match self {
            Self::Undo => (EM_UNDO, 0),
            Self::Cut => (WM_CUT, 0),
            Self::Copy => (WM_COPY, 0),
            Self::Paste => (WM_PASTE, 0),
            Self::Clear => (WM_CLEAR, 0),
            Self::All => (EM_SETSEL, -1),
        };
        // SAFETY: none of these messages carries an address, and Windows refuses a field that no longer exists.
        unsafe { SendMessageW(edit, message, 0, l) };
    }
}

fn entries(edit: HWND) -> &'static [Entry] {
    // SAFETY: the call only queries.
    let style = unsafe { GetWindowLongW(edit, GWL_STYLE) };
    if style & ES_READONLY != 0 {
        READING
    } else {
        WRITING
    }
}

/// Where the menu opens: at the click or, when the keyboard called it, below the text caret.
fn place(edit: HWND, l: LPARAM) -> POINT {
    if l != -1 {
        return super::unpacked(l);
    }
    let mut at = POINT::default();
    // SAFETY: the point is only filled in and converted. With the focus on the field, the caret of this thread is its own.
    unsafe {
        GetCaretPos(&mut at);
        let area = super::client_area(edit);
        at.x = at.x.clamp(0, area.right);
        at.y = (at.y + super::field::line(edit)).clamp(0, area.bottom);
        ClientToScreen(edit, &mut at);
    }
    at
}

impl App {
    /// Replaces the menu of this field with ours, until the field ceases to exist.
    pub fn give_menu(&self, edit: HWND) {
        // SAFETY: the field is ours, and the `App` is never freed.
        unsafe { SetWindowSubclass(edit, Some(procedure), OURS, self as *const _ as usize) };
    }

    fn typing_menu(&self, edit: HWND, l: LPARAM) {
        // SAFETY: the field is ours.
        unsafe {
            if GetFocus() != edit {
                SetFocus(edit);
            }
        }
        self.writing.set(edit);
        let picked = self.track(entries(edit), place(edit, l));
        self.picked(picked);
    }
}

unsafe extern "system" fn procedure(
    edit: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    app: usize,
) -> LRESULT {
    // SAFETY: `app` is the address of an `App` that is never freed.
    unsafe {
        if message == WM_CONTEXTMENU {
            (*(app as *const App)).typing_menu(edit, l);
            return 0;
        }
        DefSubclassProc(edit, message, w, l)
    }
}

#[cfg(test)]
mod tests {
    use super::super::field::tests::stage;
    use super::*;
    use snout::pipe::wide;
    use windows_sys::core::w;

    fn text(edit: HWND) -> String {
        let mut units = [0; 64];
        // SAFETY: the buffer has the size given.
        let len = unsafe { GetWindowTextW(edit, units.as_mut_ptr(), 64) };
        String::from_utf16_lossy(&units[..len as usize])
    }

    /// Copy, cut and paste are only queried, because the clipboard belongs to whoever is using the computer.
    #[test]
    fn field_menu_does_what_it_says_and_disables_what_is_useless() {
        let edit = stage(w!("EDIT"), ES_AUTOHSCROLL as u32, 30);
        let on = || {
            use Typing::*;
            [Undo, Cut, Copy, Clear, All].map(|this| this.suits(edit))
        };
        assert_eq!(on(), [false; 5], "empty field");
        // SAFETY: the text ends in zero, and the field belongs to this test.
        unsafe { SetWindowTextW(edit, wide("praia 2026").as_ptr()) };
        assert_eq!(on(), [false, false, false, false, true], "nothing selected");
        Typing::All.act(edit);
        assert_eq!(
            on(),
            [false, true, true, true, false],
            "everything selected"
        );
        // SAFETY: the message carries no address.
        unsafe { SendMessageW(edit, EM_SETSEL, 0, 6) };
        assert_eq!(on(), [false, true, true, true, true], "a piece");
        Typing::Clear.act(edit);
        assert_eq!(text(edit), "2026");
        assert!(Typing::Undo.suits(edit));
        Typing::Undo.act(edit);
        assert_eq!(text(edit), "praia 2026");
    }

    #[test]
    fn selected_password_is_not_copied() {
        let word = stage(w!("EDIT"), ES_AUTOHSCROLL as u32 | ES_PASSWORD as u32, 30);
        // SAFETY: the text ends in zero, and the field belongs to this test.
        unsafe { SetWindowTextW(word, wide("praia").as_ptr()) };
        Typing::All.act(word);
        assert!(!Typing::Cut.suits(word) && !Typing::Copy.suits(word));
        assert!(Typing::Clear.suits(word));
    }

    #[test]
    fn read_only_field_offers_no_editing() {
        let page = stage(w!("EDIT"), (ES_MULTILINE | ES_READONLY) as u32, 90);
        assert_eq!(entries(page), READING);
        let edit = stage(w!("EDIT"), ES_AUTOHSCROLL as u32, 30);
        assert_eq!(entries(edit), WRITING);
        // What the smaller menu has is in the larger one, which is where the command numbers come from.
        assert!(READING.iter().all(|entry| WRITING.contains(entry)));
    }

    /// A new field that forgets to ask for the menu shows the Windows gray again, and it is only noticed by clicking on it.
    #[test]
    fn every_text_field_has_our_menu() {
        let base = concat!(env!("CARGO_MANIFEST_DIR"), "/src/bin/snout");
        let inside = std::fs::read_dir(format!("{base}/window")).unwrap();
        let files = inside.map(|file| file.unwrap().path());
        let mut fields = 0;
        for file in files.chain([format!("{base}/window.rs").into()]) {
            let code = std::fs::read_to_string(&file).unwrap();
            let code = code.split("#[cfg(test)]\nmod ").next().unwrap();
            let here = code.matches("child(w!(\"EDIT\")").count();
            let given = code.matches(".give_menu(").count();
            assert!(given >= here, "{}: field without our menu", file.display());
            fields += here;
        }
        assert!(fields >= 4, "{fields}");
    }

    /// Through the keyboard the menu opens below the line being typed, and never outside the field.
    #[test]
    fn keyboard_menu_opens_next_to_the_caret() {
        let edit = stage(w!("EDIT"), ES_AUTOHSCROLL as u32, 30);
        let clicked = place(edit, 40 << 16 | 25);
        assert_eq!((clicked.x, clicked.y), (25, 40));
        let mut corner = POINT::default();
        // SAFETY: the text ends in zero, the point is only converted and the field belongs to this test.
        unsafe {
            SetWindowTextW(edit, wide("praia").as_ptr());
            SendMessageW(edit, WM_SETFOCUS, 0, 0);
            SendMessageW(edit, EM_SETSEL, 5, 5);
            ClientToScreen(edit, &mut corner);
        }
        let at = place(edit, -1);
        assert!(at.x > corner.x + 10, "{} {}", at.x, corner.x);
        assert!((corner.y + 10..=corner.y + 30).contains(&at.y));
    }
}
