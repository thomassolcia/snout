//! The tray icon, for whoever turned it on in the options.
//!
//! It lives in the process that already waits for the shortcut, and not in the window: that way it stays there with the window closed, without costing its 4.4 MB. Its menu has the same drawing as the others, and everything that drawing uses only exists while the menu is open.

use crate::window::popup::{self, Piece, Sheet};
use snout::design::*;
use snout::hotkey;
use snout::paint::{Brush, load_icon};
use snout::pipe::wide;
use snout::setup::{self, SETTINGS};
use snout::text::{Text, text};
use snout::theme::{self, Palette};
use std::cell::{Cell, RefCell};
use std::io;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{CreateSolidBrush, DeleteObject, HBRUSH};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT};
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_SETVERSION, NIN_SELECT,
    NINF_KEY, NOTIFYICON_VERSION_4, NOTIFYICONDATAW, NOTIFYICONDATAW_0, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::w;

/// What the icon sends to its window.
const TOUCHED: u32 = WM_APP + 1;

/// What is in the menu.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Choice {
    Open = 1,
    New,
    Options,
    Exit,
}

impl Choice {
    const ALL: [Self; 4] = [Self::Open, Self::New, Self::Options, Self::Exit];

    fn about(self, t: &Text) -> (&'static str, u16) {
        match self {
            Self::Open => (t.icon_open, sign::OPEN),
            Self::New => (t.icon_new, sign::NEW_WINDOW),
            Self::Options => (t.icon_options, sign::OPTIONS),
            Self::Exit => (t.icon_exit, sign::EXIT),
        }
    }
}

/// Waits for the shortcut that came on the command line and, if its word is there, shows the icon.
pub fn wait(mut args: impl Iterator<Item = String>) -> io::Result<()> {
    let code = args.next().unwrap_or_default();
    if !args.any(|word| word == hotkey::WITH_ICON) {
        return hotkey::wait(&code, false);
    }
    // With the shortcut, it is Windows that does not allow two of them. It would allow the icon.
    if hotkey::is_there() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    let tray = Tray::new()?;
    let result = hotkey::wait(&code, true);
    tray.end();
    result
}

struct Tray {
    window: HWND,
    icon: HICON,
    /// The notice that the taskbar was born again, with no icon at all.
    reborn: u32,
    opening: Cell<HMENU>,
    /// The drawing of the menu that is open.
    sheet: RefCell<Option<Sheet>>,
}

/// The text that shows when the mouse rests on the icon.
fn tip(t: &Text, key: Option<hotkey::HotKey>) -> [u16; 128] {
    let mut out = [0; 128];
    let line = match key {
        Some(key) => format!("Snout ({})", key.short(t.space_bar)),
        None => "Snout".to_owned(),
    };
    for (to, unit) in out.iter_mut().zip(wide(&line)) {
        *to = unit;
    }
    out
}

impl Tray {
    /// The window is an ordinary one and never shows. A message-only window would not do: the taskbar does not tell it when it is born again, and the menu would not close with a click outside it.
    fn new() -> io::Result<&'static Self> {
        // SAFETY: ordinary calls of the Windows interface. The address stored in the window is that of a `Tray` that never leaves memory.
        unsafe {
            let instance = GetModuleHandleW(std::ptr::null());
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(procedure),
                hInstance: instance,
                lpszClassName: w!("snout_tray"),
                ..Default::default()
            };
            RegisterClassExW(&class);
            let window = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("snout_tray"),
                w!("Snout"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                instance,
                std::ptr::null(),
            );
            if window.is_null() {
                return Err(io::Error::last_os_error());
            }
            let tray: &'static Self = Box::leak(Box::new(Self {
                window,
                icon: load_icon(GetSystemMetrics(SM_CXSMICON)),
                reborn: RegisterWindowMessageW(w!("TaskbarCreated")),
                opening: Cell::new(std::ptr::null_mut()),
                sheet: RefCell::new(None),
            }));
            SetWindowLongPtrW(window, GWLP_USERDATA, std::ptr::from_ref(tray) as isize);
            popup::follow_frames();
            tray.show();
            Ok(tray)
        }
    }

    fn data(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.window,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP,
            uCallbackMessage: TOUCHED,
            hIcon: self.icon,
            szTip: tip(text(), hotkey::load(SETTINGS)),
            Anonymous: NOTIFYICONDATAW_0 {
                uVersion: NOTIFYICON_VERSION_4,
            },
            ..Default::default()
        }
    }

    /// Right after the user signs in to Windows the taskbar may not exist yet. Then this fails, and the taskbar itself says when it is born.
    fn show(&self) {
        let data = self.data();
        // SAFETY: the structure has the size given and lives during the calls.
        unsafe {
            Shell_NotifyIconW(NIM_ADD, &data);
            Shell_NotifyIconW(NIM_SETVERSION, &data);
        }
    }

    fn end(&self) {
        // SAFETY: as above. Without this the icon would stay on screen until someone moved the mouse over it.
        unsafe { Shell_NotifyIconW(NIM_DELETE, &self.data()) };
    }

    fn touched(&self, event: u32, at: POINT) {
        const BY_KEY: u32 = NIN_SELECT | NINF_KEY;
        match event {
            NIN_SELECT | BY_KEY => hotkey::call(),
            WM_CONTEXTMENU => self.ask(at),
            _ => {}
        }
    }

    fn ask(&self, at: POINT) {
        let choice = self.menu(at);
        match choice {
            Some(Choice::Open) => hotkey::call(),
            Some(Choice::New) => hotkey::open("--new"),
            Some(Choice::Options) => hotkey::open("--options"),
            Some(Choice::Exit) => {
                setup::close_windows();
                // SAFETY: the call only tells this thread that it is over.
                unsafe { PostQuitMessage(0) };
            }
            None => {}
        }
        snout::memory::give_back();
        hotkey::rest();
    }

    /// Shows the menu and returns what was chosen.
    fn menu(&self, at: POINT) -> Option<Choice> {
        theme::follow_in_menus();
        // SAFETY: the window is ours, and the menu, the fonts and the background are created and deleted here. The window goes to the point of the click to have the scale of its monitor, and takes the keyboard so that the menu closes with a click outside.
        unsafe {
            let still = SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER;
            SetWindowPos(self.window, std::ptr::null_mut(), at.x, at.y, 0, 0, still);
            let brush = Brush {
                palette: Palette::current(),
                dpi: dpi_of(self.window),
            };
            popup::dress_frames(brush);
            let fonts = [
                letter(brush.dpi, LIST_TEXT, false),
                symbols(brush.scale(SYMBOL)),
                symbols(brush.scale(SYMBOL_SMALL)),
            ];
            let back = CreateSolidBrush(brush.palette.back);
            let menu = fill(text(), &brush.palette, back);
            self.sheet.replace(Some(Sheet {
                window: self.window,
                brush,
                fonts,
            }));
            SetForegroundWindow(self.window);
            let how = TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN;
            let picked = TrackPopupMenuEx(menu, how, at.x, at.y, self.window, std::ptr::null());
            DestroyMenu(menu);
            self.sheet.replace(None);
            DeleteObject(back);
            for font in fonts {
                DeleteObject(font);
            }
            Choice::ALL.into_iter().find(|c| *c as i32 == picked)
        }
    }
}

fn fill(t: &Text, palette: &Palette, back: HBRUSH) -> HMENU {
    let is_ours = !palette.is_system;
    // SAFETY: whoever receives the menu owns it.
    let menu = unsafe { CreatePopupMenu() };
    if is_ours {
        popup::paper(menu, back);
    }
    for choice in Choice::ALL {
        if choice == Choice::Exit {
            Piece::default().add(menu, is_ours);
        }
        let (label, symbol) = choice.about(t);
        let key = hotkey::load(SETTINGS).filter(|_| choice == Choice::Open);
        let label = match key {
            Some(key) => format!("{label}\t{}", key.short(t.space_bar)),
            None => label.to_owned(),
        };
        let piece = Piece {
            label: &label,
            id: choice as u32,
            symbol,
            ..Piece::default()
        };
        piece.add(menu, is_ours);
    }
    // SAFETY: the menu is ours. Clicking the icon does the same as this line, and that is why it is bolder.
    unsafe { SetMenuDefaultItem(menu, Choice::Open as u32, 0) };
    menu
}

unsafe extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: the address is that of a `Tray` that never leaves memory, or null before it exists. In each drawing notice `l` points to the structure the method expects.
    unsafe {
        let tray = (GetWindowLongPtrW(window, GWLP_USERDATA) as *const Tray).as_ref();
        let Some(tray) = tray else {
            return DefWindowProcW(window, message, w, l);
        };
        match message {
            TOUCHED => {
                let at = POINT {
                    x: w as i16 as i32,
                    y: (w >> 16) as i16 as i32,
                };
                tray.touched(l as u32 & 0xFFFF, at);
            }
            WM_INITMENUPOPUP => tray.opening.set(w as HMENU),
            WM_MEASUREITEM | WM_DRAWITEM => {
                let sheet = tray.sheet.borrow();
                let is_ours = sheet.as_ref().is_some_and(|sheet| {
                    if message == WM_DRAWITEM {
                        sheet.draw(&*(l as *const DRAWITEMSTRUCT))
                    } else {
                        sheet.measure(tray.opening.get(), &mut *(l as *mut MEASUREITEMSTRUCT))
                    }
                });
                return is_ours as LRESULT;
            }
            _ if message == tray.reborn => tray.show(),
            _ => return DefWindowProcW(window, message, w, l),
        }
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use snout::hotkey::HotKey;
    use snout::text::BOTH;
    use snout::theme::{DARK, LIGHT};

    #[test]
    fn icon_tooltip_teaches_the_shortcut() {
        let read = |key| {
            let units = tip(BOTH[0], key);
            let end = units.iter().position(|unit| *unit == 0).unwrap();
            String::from_utf16(&units[..end]).unwrap()
        };
        assert_eq!(read(None), "Snout");
        assert_eq!(read(HotKey::from_code(851)), "Snout (Ctrl+Alt+S)");
    }

    #[test]
    fn menu_has_everything_and_open_is_the_click_one() {
        for (t, palette) in [(BOTH[0], DARK), (BOTH[1], LIGHT)] {
            let menu = fill(t, &palette, std::ptr::null_mut());
            // SAFETY: the calls only query, and the menu is destroyed at the end.
            unsafe {
                let ids: Vec<u32> = (0..GetMenuItemCount(menu))
                    .map(|at| GetMenuItemID(menu, at))
                    .collect();
                // The separator has no number.
                assert_eq!(ids, [1, 2, 3, 0, 4]);
                assert_eq!(GetMenuDefaultItem(menu, 0, 0), Choice::Open as u32);
                DestroyMenu(menu);
            }
        }
    }

    #[test]
    fn menu_letters_and_symbols_do_not_repeat() {
        for t in BOTH {
            let (mut letters, mut signs) = (Vec::new(), Vec::new());
            for choice in Choice::ALL {
                let (label, symbol) = choice.about(t);
                let after = label.split_once('&').unwrap().1;
                letters.extend(after.chars().next().unwrap().to_lowercase());
                signs.push(symbol);
            }
            for all in [
                letters.iter().map(|c| *c as u32).collect(),
                signs.iter().map(|s| *s as u32).collect::<Vec<_>>(),
            ] {
                let mut once = all.clone();
                once.sort();
                once.dedup();
                assert_eq!(once.len(), all.len(), "{all:?}");
            }
        }
    }
}
