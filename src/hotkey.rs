//! The shortcut that opens Snout from anywhere.
//!
//! The same process shows the tray icon, for whoever turned it on in the options. Both need someone standing by waiting, and one is enough.
//!
//! Windows accepts a shortcut key on any Start menu item, and that would cost no memory at all. But the one who answers that key is Explorer, and it took three seconds to open the program on every try. So whoever chooses a shortcut has a Snout process standing by waiting for it, and whoever chooses none has nothing.

use crate::pipe::wide;
use crate::prefs;
use crate::process::Process;
use crate::setup;
use std::ffi::c_void;
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::REG_SZ;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::{PCWSTR, w};

/// What makes the program wait for the key instead of opening the window. The shortcut comes right after.
pub const ARGUMENT: &str = "--key";
/// Comes after the shortcut, to show the icon too. A version from before it doesn't know this word and keeps only the shortcut.
pub const WITH_ICON: &str = "--icon";
/// In place of the shortcut for those who only want the icon. No shortcut has this number, so an old version ends right away.
const NO_KEY: &str = "0";
/// Class of the invisible window of the one waiting. It only exists after Windows has accepted the shortcut.
const WAITER: PCWSTR = w!("snout_key");
const NAME: &str = "HotKey";
/// Whether the user wants the tray icon.
pub const ICON: &str = "TrayIcon";
/// What the window of the one waiting says about itself: it did not get the shortcut, and it is showing the icon. One from before this says nothing, and only existed with the shortcut.
const LOST_KEY: isize = 1;
const HAS_ICON: isize = 2;
/// The programs Windows opens when this user signs in. A test version writes where Windows does not look.
const RUN: &str = match option_env!("SNOUT_KEY") {
    Some(other) if cfg!(debug_assertions) => other,
    _ => r"Software\Microsoft\Windows\CurrentVersion\Run",
};
const RUN_NAME: &str = "Snout";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HotKey {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub key: VIRTUAL_KEY,
}

/// Why a shortcut doesn't serve.
#[derive(Clone, Debug, PartialEq)]
pub enum Flaw {
    /// It is not a letter, a number, F1 to F24 or space.
    Key,
    /// Too few keys: it would take the place of a shortcut every program uses, like Ctrl+C.
    Few,
    /// On this keyboard the shortcut types this character, because AltGr is the same as Ctrl+Alt.
    Types(String),
    /// Another program, or Windows itself, already has it.
    Taken,
}

impl HotKey {
    pub fn code(self) -> u32 {
        let marks = [self.alt, self.ctrl, self.shift];
        let marks = (0..).zip(marks).map(|(i, is_on)| (is_on as u32) << i);
        marks.sum::<u32>() << 8 | self.key as u32
    }

    /// `None` if the number is not that of a shortcut the options screen would accept.
    pub fn from_code(code: u32) -> Option<Self> {
        Self::unpack(code).filter(|this| this.shape().is_ok())
    }

    /// The opposite of `code`, for any key. `None` if the number is that of none.
    pub fn unpack(code: u32) -> Option<Self> {
        let has = |bit: u32| code & 1 << bit != 0;
        let this = Self {
            alt: has(8),
            ctrl: has(9),
            shift: has(10),
            key: code as u8 as VIRTUAL_KEY,
        };
        (this.code() == code && this.key != 0).then_some(this)
    }

    fn shape(self) -> Result<(), Flaw> {
        match self.key {
            VK_SPACE | VK_0..=VK_9 | VK_A..=VK_Z | VK_F1..=VK_F24 => {}
            _ => return Err(Flaw::Key),
        }
        let has_main = self.ctrl || self.alt;
        let many = [self.ctrl, self.alt, self.shift].into_iter().filter(|m| *m);
        let enough = if self.key == VK_SPACE { 1 } else { 2 };
        if has_main && many.count() >= enough {
            Ok(())
        } else {
            Err(Flaw::Few)
        }
    }

    /// Whether this shortcut can be used now, on this computer and with this keyboard.
    pub fn check(self) -> Result<(), Flaw> {
        self.shape()?;
        if let Some(typed) = self.types() {
            return Err(Flaw::Types(typed));
        }
        // SAFETY: without a window, the registration belongs to this thread, and it is undone right after.
        unsafe {
            if !self.register() {
                return Err(Flaw::Taken);
            }
            UnregisterHotKey(std::ptr::null_mut(), 1);
        }
        Ok(())
    }

    /// What the shortcut types on this keyboard, when AltGr makes a character out of it.
    pub fn types(self) -> Option<String> {
        if !(self.ctrl && self.alt) {
            return None;
        }
        let mut state = [0u8; 256];
        for (key, is_down) in [
            (VK_CONTROL, true),
            (VK_MENU, true),
            (VK_SHIFT, self.shift),
            (self.key, true),
        ] {
            state[key as usize] = if is_down { 0x80 } else { 0 };
        }
        // Leaves alone any accent someone may have started typing.
        const LEAVE_STATE: u32 = 1 << 2;
        let mut out = [0u16; 8];
        // SAFETY: the table has the 256 keys and the text fits in the size given.
        let len = unsafe {
            let layout = GetKeyboardLayout(0);
            let scan = MapVirtualKeyExW(self.key as u32, MAPVK_VK_TO_VSC, layout);
            ToUnicodeEx(
                self.key as u32,
                scan,
                state.as_ptr(),
                out.as_mut_ptr(),
                out.len() as i32,
                LEAVE_STATE,
                layout,
            )
        };
        // A negative number is an accent waiting for the letter.
        let len = (len.unsigned_abs() as usize).min(out.len());
        let typed = String::from_utf16_lossy(&out[..len]);
        (!typed.is_empty() && !typed.contains(char::is_control)).then_some(typed)
    }

    /// Asks Windows to notify this thread when the shortcut is pressed.
    fn register(self) -> bool {
        let marks = [
            (self.alt, MOD_ALT),
            (self.ctrl, MOD_CONTROL),
            (self.shift, MOD_SHIFT),
        ];
        let marks = marks.iter().filter(|m| m.0).fold(0, |all, m| all | m.1);
        // SAFETY: without a window, the notification goes to the queue of this thread.
        unsafe {
            RegisterHotKey(
                std::ptr::null_mut(),
                1,
                marks | MOD_NOREPEAT,
                self.key as u32,
            ) != 0
        }
    }

    /// How the shortcut shows up on screen. `space` is the name of the space bar.
    pub fn name(self, space: &str) -> String {
        self.parts(space).join(" + ")
    }

    /// How it shows up in a menu, where there is little room.
    pub fn short(self, space: &str) -> String {
        self.parts(space).join("+")
    }

    fn parts(self, space: &str) -> Vec<String> {
        let marks = [
            (self.ctrl, "Ctrl"),
            (self.alt, "Alt"),
            (self.shift, "Shift"),
        ];
        let marks = marks.iter().filter(|m| m.0).map(|m| m.1.to_owned());
        marks.chain([key_name(self.key, space)]).collect()
    }
}

/// What is printed on the key.
fn key_name(key: VIRTUAL_KEY, space: &str) -> String {
    let name = match key {
        VK_SPACE => space,
        VK_RETURN => "Enter",
        VK_DELETE => "Del",
        VK_INSERT => "Ins",
        VK_BACK => "Backspace",
        VK_TAB => "Tab",
        VK_ESCAPE => "Esc",
        VK_HOME => "Home",
        VK_END => "End",
        VK_PRIOR => "Page Up",
        VK_NEXT => "Page Down",
        VK_UP => "↑",
        VK_DOWN => "↓",
        VK_LEFT => "←",
        VK_RIGHT => "→",
        VK_ADD | VK_OEM_PLUS => "+",
        VK_SUBTRACT | VK_OEM_MINUS => "-",
        VK_MULTIPLY => "*",
        VK_F1..=VK_F24 => return format!("F{}", key - VK_F1 + 1),
        VK_NUMPAD0..=VK_NUMPAD9 => return format!("Num {}", key - VK_NUMPAD0),
        VK_0..=VK_9 | VK_A..=VK_Z => return char::from(key as u8).to_string(),
        // The others move around depending on the keyboard, and only it knows what is printed on them.
        _ => {
            // SAFETY: the call only queries. The high bits say whether it is an accent, which waits for the letter.
            let typed = unsafe { MapVirtualKeyW(key as u32, MAPVK_VK_TO_CHAR) } & 0xFFFF;
            let typed = char::from_u32(typed).filter(|c| !c.is_control() && !c.is_whitespace());
            return typed.map_or_else(|| format!("#{key}"), String::from);
        }
    };
    name.to_owned()
}
/// The shortcut chosen by this user.
pub fn load(key: &str) -> Option<HotKey> {
    prefs::number(key, NAME).and_then(HotKey::from_code)
}

fn save(key: &str, chosen: Option<HotKey>) -> io::Result<()> {
    prefs::keep(key, NAME, chosen.map(HotKey::code))
}

/// What to open the one waiting with. `None` if there is nothing to wait for.
fn arguments(chosen: Option<HotKey>, has_icon: bool) -> Option<String> {
    let code = match chosen {
        Some(chosen) => chosen.code().to_string(),
        None if has_icon => NO_KEY.to_owned(),
        None => return None,
    };
    let icon = if has_icon { WITH_ICON } else { "" };
    Some(format!("{ARGUMENT} {code} {icon}").trim_end().to_owned())
}

fn wanted(key: &str) -> Option<String> {
    arguments(load(key), wants_icon(key))
}

pub fn wants_icon(key: &str) -> bool {
    prefs::number(key, ICON).is_some_and(|value| value != 0)
}

/// Makes Windows start waiting when the user signs in, or stop doing that.
fn save_start(key: &str, program: &Path, arguments: Option<&str>) -> io::Result<()> {
    let line = arguments.map(|arguments| {
        let line = format!("\"{}\" {arguments}", program.display());
        let units = wide(&line).into_iter();
        units.flat_map(u16::to_le_bytes).collect::<Vec<u8>>()
    });
    prefs::write(key, RUN_NAME, REG_SZ, line.as_deref())
}

/// This shortcut, or none, takes effect. The caller has already checked that it serves.
pub fn change(chosen: Option<HotKey>) -> io::Result<()> {
    save(setup::SETTINGS, chosen)?;
    renew()
}

/// Replaces whoever is waiting with one that does what the user wants now, or with nobody.
pub fn renew() -> io::Result<()> {
    let program = std::env::current_exe()?;
    save_start(RUN, &program, wanted(setup::SETTINGS).as_deref())?;
    stop();
    start(&program);
    Ok(())
}

/// Forgets the shortcut on uninstall.
pub(crate) fn forget() {
    _ = save_start(RUN, Path::new(""), None);
}

fn waiter() -> HWND {
    // SAFETY: the class name is constant. HWND_MESSAGE is where the windows nobody sees are.
    unsafe { FindWindowExW(HWND_MESSAGE, std::ptr::null_mut(), WAITER, std::ptr::null()) }
}

/// What the one waiting says about itself, if there is one.
fn said() -> Option<isize> {
    let window = waiter();
    // SAFETY: the call only queries, and this number can be read from another process.
    (!window.is_null()).then(|| unsafe { GetWindowLongPtrW(window, GWLP_USERDATA) })
}

/// Whether someone is waiting for the shortcut now.
pub fn is_waiting() -> bool {
    said().is_some_and(|said| said & LOST_KEY == 0)
}

/// Whether the tray icon is there now.
pub fn has_icon() -> bool {
    said().is_some_and(|said| said & HAS_ICON != 0)
}

/// Whether someone is standing by, for the shortcut or for the icon.
pub fn is_there() -> bool {
    said().is_some()
}

pub fn stop() {
    setup::close(waiter);
}

/// Leaves someone waiting for the shortcut or showing the icon, if the user wants either and there is nobody yet. Returns whether there is someone in the end.
pub fn start(program: &Path) -> bool {
    let Some(arguments) = wanted(setup::SETTINGS) else {
        return false;
    };
    if is_there() {
        return true;
    }
    let Ok(child) = Process::start(program, &arguments) else {
        return false;
    };
    let start = Instant::now();
    // Whoever can't get the shortcut, and has no icon to show, leaves right away.
    while !is_there() && start.elapsed() < Duration::from_secs(2) {
        if child.result().is_some() {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    is_there()
}

/// The process that waits. It stays here until the user signs out of Windows or changes the option. The one showing the icon carries on even without the shortcut.
pub fn wait(code: &str, has_icon: bool) -> io::Result<()> {
    let chosen = code.parse().ok().and_then(HotKey::from_code);
    if chosen.is_none() && !has_icon {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let has_key = chosen.is_some_and(HotKey::register);
    if !has_key && !has_icon {
        return Err(io::Error::last_os_error());
    }
    let mut said = if has_icon { HAS_ICON } else { 0 };
    if !has_key {
        said |= LOST_KEY;
    }
    // SAFETY: ordinary calls of the Windows interface, all on this thread. The class uses the default system procedure.
    unsafe {
        let instance = GetModuleHandleW(std::ptr::null());
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(starting),
            hInstance: instance,
            lpszClassName: WAITER,
            ..Default::default()
        };
        RegisterClassExW(&class);
        let window = CreateWindowExW(
            0,
            WAITER,
            std::ptr::null(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            std::ptr::null_mut(),
            instance,
            said as *const c_void,
        );
        if window.is_null() {
            return Err(io::Error::last_os_error());
        }
        rest();
        let mut message = MSG::default();
        // WM_CLOSE destroys the window, and without it there is nothing left to wait for.
        while IsWindow(window) != 0 && GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
            if message.message == WM_HOTKEY {
                call();
            }
            DispatchMessageW(&message);
        }
    }
    Ok(())
}

/// The window is born already saying what it does, because whoever looks for it may find it in that same instant.
unsafe extern "system" fn starting(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: in this message `l` points to what was passed when creating the window, and the number goes back and forth without being used as an address.
    unsafe {
        if message == WM_NCCREATE {
            let said = (*(l as *const CREATESTRUCTW)).lpCreateParams as isize;
            SetWindowLongPtrW(window, GWLP_USERDATA, said);
        }
        DefWindowProcW(window, message, w, l)
    }
}

/// From here on almost nothing that was loaded is used, so Windows can keep the pages until someone calls.
pub fn rest() {
    // SAFETY: the call only changes how much of this process stays in memory.
    unsafe { SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX) };
}

/// Brings up the search window, or opens one.
pub fn call() {
    if !setup::show_window() {
        open("");
    }
}

/// Opens Snout with these words. Windows lets whoever received the key or the click pass on the right to come to the front.
pub fn open(arguments: &str) {
    let child = std::env::current_exe().and_then(|program| Process::start(&program, arguments));
    if let Ok(child) = child {
        // SAFETY: the call only takes the process number.
        unsafe { AllowSetForegroundWindow(child.id) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prefs::keep;
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RegDeleteTreeW, RegGetValueW};

    fn of(marks: &str, key: VIRTUAL_KEY) -> HotKey {
        HotKey {
            ctrl: marks.contains('c'),
            alt: marks.contains('a'),
            shift: marks.contains('s'),
            key,
        }
    }

    #[test]
    fn shortcut_that_would_disrupt_other_programs_is_refused() {
        for (marks, key, expected) in [
            ("ca", VK_S, Ok(())),
            ("cs", VK_F2, Ok(())),
            ("as", VK_7, Ok(())),
            ("a", VK_SPACE, Ok(())),
            ("c", VK_SPACE, Ok(())),
            // Copy, close the window, an uppercase letter and a space.
            ("c", VK_C, Err(Flaw::Few)),
            ("a", VK_F4, Err(Flaw::Few)),
            ("s", VK_A, Err(Flaw::Few)),
            ("s", VK_SPACE, Err(Flaw::Few)),
            ("", VK_F9, Err(Flaw::Few)),
            ("ca", VK_DELETE, Err(Flaw::Key)),
            ("cas", VK_TAB, Err(Flaw::Key)),
            ("ca", VK_CONTROL, Err(Flaw::Key)),
        ] {
            assert_eq!(of(marks, key).shape(), expected, "{marks} {key:#x}");
        }
    }

    #[test]
    fn shortcut_round_trips_through_its_number() {
        for marks in ["ca", "cs", "as", "cas"] {
            for key in [VK_A, VK_Z, VK_0, VK_9, VK_F1, VK_F24, VK_SPACE] {
                let this = of(marks, key);
                assert_eq!(HotKey::from_code(this.code()), Some(this));
            }
        }
        // Whatever another program may have written in the registry.
        for code in [0, u32::MAX, 0x0253, 0x0753 | 1 << 11, 0x032E] {
            assert_eq!(HotKey::from_code(code), None, "{code:#x}");
        }
    }

    #[test]
    fn name_shows_up_as_on_the_keyboard() {
        assert_eq!(of("ca", VK_S).name("Espaço"), "Ctrl + Alt + S");
        assert_eq!(of("as", VK_F12).name("Espaço"), "Alt + Shift + F12");
        assert_eq!(of("c", VK_SPACE).name("Espaço"), "Ctrl + Espaço");
        assert_eq!(of("cas", VK_7).name("Space"), "Ctrl + Alt + Shift + 7");
        assert_eq!(of("cs", VK_C).short("Space"), "Ctrl+Shift+C");
        assert_eq!(of("s", VK_DELETE).short("Space"), "Shift+Del");
        assert_eq!(of("c", VK_OEM_PLUS).short("Space"), "Ctrl++");
        assert_eq!(of("", VK_F1).short("Space"), "F1");
        // All of them have a name, even those this keyboard doesn't have.
        for key in 1..=254 {
            assert!(!of("", key).short("Space").is_empty(), "{key:#x}");
        }
    }

    #[test]
    fn choice_and_start_with_windows_are_kept_in_the_registry() {
        let key = format!(r"Software\snout-teste-tecla-{}", std::process::id());
        assert_eq!(load(&key), None);
        for chosen in [Some(of("ca", VK_S)), Some(of("a", VK_SPACE)), None, None] {
            save(&key, chosen).unwrap();
            assert_eq!(load(&key), chosen);
        }
        let read = || {
            let (mut units, mut size) = ([0u16; 200], 400);
            // SAFETY: the texts end in zero and the destination has the size given.
            let result = unsafe {
                RegGetValueW(
                    HKEY_CURRENT_USER,
                    wide(&key).as_ptr(),
                    wide(RUN_NAME).as_ptr(),
                    windows_sys::Win32::System::Registry::RRF_RT_REG_SZ,
                    std::ptr::null_mut(),
                    units.as_mut_ptr().cast(),
                    &mut size,
                )
            };
            (result == 0).then(|| String::from_utf16_lossy(&units[..size as usize / 2 - 1]))
        };
        let program = Path::new(r"C:\Program Files\Snout\snout.exe");
        let call = arguments(Some(of("ca", VK_S)), false);
        save_start(&key, program, call.as_deref()).unwrap();
        // The quotes matter: without them Windows would try to open C:\Program.
        let line = r#""C:\Program Files\Snout\snout.exe" --key 851"#;
        assert_eq!(read().as_deref(), Some(line));
        save_start(&key, program, None).unwrap();
        assert_eq!(read(), None);
        // SAFETY: the name ends in zero and the key belongs to this test only.
        unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(&key).as_ptr()) };
    }

    /// An old version reads the shortcut and stops there, and it refuses zero instead of opening a window every time the user signs in to Windows.
    #[test]
    fn waiter_is_opened_with_what_the_user_wants() {
        let key = of("ca", VK_S);
        assert_eq!(arguments(None, false), None);
        assert_eq!(arguments(Some(key), false).unwrap(), "--key 851");
        assert_eq!(arguments(Some(key), true).unwrap(), "--key 851 --icon");
        assert_eq!(arguments(None, true).unwrap(), "--key 0 --icon");
        assert_eq!(HotKey::from_code(0), None);
        let place = format!(r"Software\snout-teste-icone-{}", std::process::id());
        assert_eq!(wanted(&place), None);
        keep(&place, ICON, Some(1)).unwrap();
        assert_eq!(wanted(&place).unwrap(), "--key 0 --icon");
        save(&place, Some(key)).unwrap();
        assert_eq!(wanted(&place).unwrap(), "--key 851 --icon");
        // SAFETY: the name ends in zero and the key belongs to this test only.
        unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(&place).as_ptr()) };
    }

    #[test]
    fn shortcut_of_another_program_is_refused() {
        let this = of("cas", VK_F24);
        assert_eq!(this.check(), Ok(()));
        assert!(this.register());
        // To Windows, another thread is already another owner.
        let other = std::thread::spawn(move || this.check()).join().unwrap();
        assert_eq!(other, Err(Flaw::Taken));
        // SAFETY: undoes the registration of this thread.
        unsafe { UnregisterHotKey(std::ptr::null_mut(), 1) };
        assert_eq!(this.check(), Ok(()));
    }

    #[test]
    fn shortcut_that_types_a_character_is_recognized() {
        // Without Ctrl and Alt together there is no AltGr, on any keyboard.
        for key in (VK_0..=VK_9).chain(VK_A..=VK_Z) {
            assert_eq!(of("cs", key).types(), None);
        }
        // SAFETY: the call only queries the keyboard of this thread.
        let layout = unsafe { GetKeyboardLayout(0) } as usize;
        if layout & 0xFFFF == 0x0416 {
            // Both Brazilian keyboards type ² and ₢ with AltGr, and nothing with S.
            assert_eq!(of("ca", VK_2).types().as_deref(), Some("²"));
            assert_eq!(of("ca", VK_C).types().as_deref(), Some("₢"));
            assert_eq!(of("ca", VK_S).types(), None);
            assert_eq!(of("ca", VK_SPACE).types(), None);
        } else {
            eprintln!(
                "keyboard {layout:#x}: the AltGr characters are only checked on the Brazilian one"
            );
        }
    }
}
