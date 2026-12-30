//! Asking for a folder and, when that is the case, copying or moving to it, in a process that exists only for that. The desktop shortcuts also come out of here, with no question at all, and the list that goes to a file, with the question of where to save it.
//!
//! The picker and the copy load parts of Explorer that never leave memory again, and in the search window they would take up more than the whole window does. A single shortcut already cost 1.5 MB. This way Snout can also be closed in the middle of a large copy.

use crate::actions::bytes_of;
use crate::excluded;
use crate::export::{self, Extra, Format, List};
use crate::format::Local;
use crate::shell::{self, AnyFile, Question, Transfer};
use snout::efu;
use snout::panel::{Page, Panel, explain};
use snout::pipe::wide;
use snout::protocol::PIPE;
use snout::text::{Text, text};
use snout::theme;
use std::ffi::OsString;
use std::io::{self, Read};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::{ERROR_CANCELLED, HWND, LPARAM};
use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    MB_ICONWARNING, PostMessageW, SMTO_ABORTIFHUNG, SendMessageTimeoutW, SendMessageW, WM_APP,
    WM_COPYDATA,
};
use windows_sys::core::GUID;

/// What makes the program ask for a folder instead of opening the window.
pub const ARGUMENT: &str = "--folder";
/// Marks the answer, so it isn't confused with another program's message.
const MARK: usize = u32::from_le_bytes(*b"snot") as usize;
/// Windows remembers the last folder used with each of these numbers. Copy and move share the same one.
const DESTINATIONS: GUID = GUID::from_u128(0x6f0b8c52_3d1e_4a97_9c44_51a7e2d08b36);

/// The folder of exported lists has nothing to do with that of copies.
const LISTS: GUID = GUID::from_u128(0x1c0d8a37_92fb_4e5e_8b61_7f3a9d2c4e18);

/// The shortcuts are ready. The message carries how many there are.
pub const LINKED: u32 = WM_APP + 5;
/// The export finished. The message carries how many items went and, then, whether it worked.
pub const EXPORTED: u32 = WM_APP + 6;

/// How many items the export has read so far, and out of how many. The window answers whether to stop.
pub const EXPORTING: u32 = WM_APP + 9;
/// A window too busy to answer doesn't hold up the export longer than this, in milliseconds.
const REPLY_IN: u32 = 1000;

/// A file changed place or name, or vanished, by the window's order. Where there is no change journal, only rereading shows it.
pub const CHANGED: u32 = WM_APP + 8;

/// What the process is opened for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Purpose {
    /// Only returns the folder, for the options dialog.
    Folder,
    Copy,
    Move,
    /// Asks nothing: the folder is the desktop.
    Link,
    /// Saves the list to a file.
    Export,
    /// Asks which saved list to open.
    List,
}

impl Purpose {
    /// In the order in which they are declared, which is the number of each on the command line.
    const ALL: [Self; 6] = [
        Self::Folder,
        Self::Copy,
        Self::Move,
        Self::Link,
        Self::Export,
        Self::List,
    ];
}

/// The request the window makes to the process.
#[derive(Debug, PartialEq)]
pub struct Request {
    pub purpose: Purpose,
    /// How many items the user selected. Those that arrive may be fewer, because what is inside a selected folder goes along with it.
    pub count: usize,
    /// The window that gets the answer and the one that stays under the picker.
    pub reply: HWND,
    pub owner: HWND,
    /// Whose list goes to the file: the service's or a saved list's.
    pub pipe: String,
}

impl Request {
    pub fn arguments(&self) -> String {
        let (reply, owner) = (self.reply as isize, self.owner as isize);
        let purpose = self.purpose as usize;
        let (count, pipe) = (self.count, &self.pipe);
        format!("{ARGUMENT} {purpose} {count} {reply} {owner} {pipe}")
    }

    fn read(mut words: impl Iterator<Item = String>) -> Option<Self> {
        let mut number = || words.next()?.parse::<isize>().ok();
        let mut next = || number();
        Some(Self {
            purpose: *Purpose::ALL.get(usize::try_from(next()?).ok()?)?,
            count: usize::try_from(next()?).ok()?,
            reply: next()? as HWND,
            owner: next()? as HWND,
            pipe: words.next().unwrap_or_else(|| PIPE.to_owned()),
        })
    }

    fn question(&self, t: &Text) -> Question {
        let (title, button, memory) = match self.purpose {
            Purpose::Folder | Purpose::Link => return Question::default(),
            Purpose::Copy => (t.copy_into, Some(t.copy_here), DESTINATIONS),
            Purpose::Move => (t.move_into, Some(t.move_here), DESTINATIONS),
            Purpose::Export => (t.export_title, None, LISTS),
            Purpose::List => (t.open_list_title, None, LISTS),
        };
        let efu = |name| [wide(name), wide(&format!("*.{}", efu::EXTENSION))];
        let file = match self.purpose {
            Purpose::Export => Some(AnyFile {
                is_new: true,
                name: wide(&format!("{}.csv", t.export_name)),
                extension: wide("csv"),
                types: vec![
                    [wide(t.export_sheet), wide("*.csv")],
                    [wide(t.export_paths), wide("*.txt")],
                    efu(t.export_efu),
                ],
            }),
            Purpose::List => Some(AnyFile {
                is_new: false,
                name: wide(""),
                extension: wide(efu::EXTENSION),
                types: vec![efu(t.list_types)],
            }),
            _ => None,
        };
        let items = if self.count == 1 { t.item } else { t.items };
        let count = Local::current().count(self.count as u64);
        Question {
            title: Some(wide(&title.replace('*', &format!("{count} {items}")))),
            button: button.map(wide),
            memory: Some(memory),
            file,
        }
    }
}

/// The items that go to the folder, which arrive through standard input. They wouldn't all fit on the command line.
pub fn pack(paths: &[Vec<u16>]) -> Vec<u8> {
    paths.iter().flat_map(|path| bytes_of(path)).collect()
}

fn unpack(bytes: &[u8]) -> Vec<Vec<u16>> {
    let pairs = bytes.as_chunks().0.iter();
    let units: Vec<u16> = pairs.map(|pair| u16::from_le_bytes(*pair)).collect();
    units.split_inclusive(|u| *u == 0).map(Vec::from).collect()
}

/// Asks, sends the answer to the window and, from then on without it, takes the items. The error becomes the number the process ends with.
pub fn ask(words: impl Iterator<Item = String>) -> io::Result<()> {
    let request = Request::read(words).ok_or(io::ErrorKind::InvalidInput)?;
    let mut bytes = Vec::new();
    if ![Purpose::Folder, Purpose::List].contains(&request.purpose) {
        io::stdin().read_to_end(&mut bytes)?;
    }
    shell::start();
    if request.purpose == Purpose::Link {
        return link(&unpack(&bytes), request.reply);
    }
    theme::follow_in_menus();
    let gave_up = || io::Error::from_raw_os_error(ERROR_CANCELLED as i32);
    let question = request.question(text());
    let folder = shell::pick(request.owner, &question)?.ok_or_else(gave_up)?;
    let is_move = match request.purpose {
        Purpose::Folder | Purpose::List => return answer(request.reply, &folder),
        Purpose::Export => {
            let (extras, list) = export::unpack(&bytes).ok_or(io::ErrorKind::InvalidInput)?;
            answer(request.reply, &folder)?;
            return export(&request, &folder, &extras, &list);
        }
        purpose => purpose == Purpose::Move,
    };
    let paths = unpack(&bytes);
    // The index keeps the real path, and the user may have reached the folder through a symbolic link.
    let real = excluded::real_path(&folder).ok().flatten();
    let real = real.unwrap_or_else(|| folder.to_string_lossy().into_owned());
    let parts = parts(paths, &real, is_move);
    if parts.is_empty() {
        let page = Page {
            title: text().nothing_to_move,
            body: text().nothing_to_move_body,
            secondary: text().close,
            ..Page::default()
        };
        Panel::open_over(request.owner)?.ask(&page);
        return Err(gave_up());
    }
    answer(request.reply, &folder)?;
    let to: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
    for (paths, how) in &parts {
        // Explorer explains its own errors. The sound is for when it didn't even get to start, and a problem in one part doesn't stop the other.
        if shell::transfer(request.owner, paths, &to, *how).is_err() {
            // SAFETY: the call only plays a sound.
            unsafe { MessageBeep(MB_ICONWARNING) };
        }
    }
    // SAFETY: the call only sends a message, which a window that has already closed doesn't get.
    unsafe { PostMessageW(request.reply, CHANGED, 0, 0) };
    Ok(())
}

/// Writes the file and tells the window how it went. The window already responds again, because the whole list of the computer takes a few seconds.
fn export(request: &Request, path: &Path, extras: &[Extra], list: &List) -> io::Result<()> {
    // A window handle can go to another thread, but its type doesn't know that.
    let (reply, count) = (request.reply as isize, request.count as isize);
    let tell = |done: usize| {
        let mut is_over = 0;
        // SAFETY: the call only carries two numbers, and a window that has already closed doesn't answer.
        unsafe {
            let how = SMTO_ABORTIFHUNG;
            let to = reply as HWND;
            SendMessageTimeoutW(to, EXPORTING, done, count, how, REPLY_IN, &mut is_over);
        }
        is_over != 0
    };
    let result = export::save(path, Format::of(path), extras, list, &request.pipe, &tell);
    let count = *result.as_ref().unwrap_or(&0);
    // SAFETY: the call only sends two numbers, which a window that has already closed doesn't get.
    unsafe { PostMessageW(request.reply, EXPORTED, count, result.is_ok() as isize) };
    let Err(trouble) = result else { return Ok(()) };
    let why = match trouble {
        export::Trouble::Stopped => return Ok(()),
        export::Trouble::Service => text().export_lost.to_owned(),
        export::Trouble::File(error) => explain(&error),
    };
    let page = Page {
        title: text().export_failed,
        body: &why,
        secondary: text().close,
        ..Page::default()
    };
    Panel::open_over(request.owner)?.ask(&page);
    Ok(())
}

/// Puts the shortcuts on the desktop and tells the window how many there were. They usually come up hidden behind it.
fn link(paths: &[Vec<u16>], reply: HWND) -> io::Result<()> {
    let result = shell::desktop().and_then(|to| {
        let to: Vec<u16> = to.as_os_str().encode_wide().chain([0]).collect();
        shell::link(paths, &to)
    });
    // SAFETY: the calls only play a sound or send a number, which a window that has already closed doesn't get.
    unsafe {
        match result {
            Ok(count) => _ = PostMessageW(reply, LINKED, count, 0),
            Err(_) => _ = MessageBeep(MB_ICONWARNING),
        }
    }
    result.map(|_| ())
}

/// What to do with the items. Moving to where they already are is nothing, and copying there needs another name.
fn parts(paths: Vec<Vec<u16>>, folder: &str, is_move: bool) -> Vec<(Vec<Vec<u16>>, Transfer)> {
    let (here, others): (Vec<_>, _) = paths.into_iter().partition(|path| is_in(path, folder));
    let mut out = if is_move {
        vec![(others, Transfer::Move)]
    } else {
        vec![(others, Transfer::Copy), (here, Transfer::Duplicate)]
    };
    out.retain(|(paths, _)| !paths.is_empty());
    out
}

/// Whether the item is directly in this folder. A disk's folder ends in a backslash, and that of whatever is in it doesn't.
fn is_in(path: &[u16], folder: &str) -> bool {
    let path = String::from_utf16_lossy(path).to_lowercase();
    let folder = folder.trim_end_matches('\\').to_lowercase();
    path.rsplit_once('\\').is_some_and(|(at, _)| at == folder)
}

fn answer(to: HWND, folder: &Path) -> io::Result<()> {
    let units: Vec<u16> = folder.as_os_str().encode_wide().collect();
    let data = COPYDATASTRUCT {
        dwData: MARK,
        cbData: size_of_val(&units[..]) as u32,
        lpData: units.as_ptr().cast_mut().cast(),
    };
    let from = std::process::id() as usize;
    // SAFETY: the data lives during the call, which waits for the window to copy it.
    let took = unsafe { SendMessageW(to, WM_COPYDATA, from, (&raw const data) as isize) };
    if took == 0 {
        return Err(io::ErrorKind::BrokenPipe.into());
    }
    Ok(())
}

/// The folder that arrived in a WM_COPYDATA.
///
/// # Safety
/// `l` has to be the one from that message.
pub unsafe fn answered(l: LPARAM) -> Option<PathBuf> {
    // SAFETY: in the message, `l` points to the struct, and Windows has already copied the data over here.
    unsafe {
        let data = &*(l as *const COPYDATASTRUCT);
        if data.dwData != MARK || data.cbData == 0 {
            return None;
        }
        let bytes = std::slice::from_raw_parts(data.lpData.cast::<u8>(), data.cbData as usize);
        let pairs = bytes.as_chunks().0.iter();
        let units: Vec<u16> = pairs.map(|pair| u16::from_le_bytes(*pair)).collect();
        Some(OsString::from_wide(&units).into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use snout::text::BOTH;

    fn request(purpose: Purpose, count: usize) -> Request {
        Request {
            purpose,
            count,
            reply: 0x1234 as HWND,
            // A window handle may come out negative.
            owner: -56_isize as HWND,
            pipe: PIPE.into(),
        }
    }

    #[test]
    fn request_passes_from_one_process_to_the_other() {
        for purpose in Purpose::ALL {
            let sent = request(purpose, 50_000);
            let line = sent.arguments();
            let mut words = line.split(' ').map(str::to_owned);
            assert_eq!(words.next().as_deref(), Some(ARGUMENT));
            assert_eq!(Request::read(words), Some(sent));
        }
        for wrong in [
            "",
            "1 2 3",
            "9 1 1 1 x",
            "-1 1 1 1 x",
            "copy 1 1 1 x",
            "1 -1 1 1 x",
        ] {
            let words = wrong.split(' ').map(str::to_owned);
            assert_eq!(Request::read(words), None, "{wrong}");
        }
        let paths = [r"C:\ação.txt", r"D:\b", r"\\casa\c"].map(wide);
        assert_eq!(unpack(&pack(&paths)), paths);
        assert_eq!(unpack(&[]), [[0_u16; 0]; 0]);
    }

    #[test]
    fn title_says_what_will_happen_and_to_how_many() {
        for t in BOTH {
            let title = |purpose, count| {
                let title = request(purpose, count).question(t).title.unwrap();
                String::from_utf16(&title[..title.len() - 1]).unwrap()
            };
            assert!(title(Purpose::Copy, 1).contains(&format!("1 {}", t.item)));
            assert!(title(Purpose::Move, 7).contains(&format!("7 {}", t.items)));
            assert_ne!(title(Purpose::Copy, 7), title(Purpose::Move, 7));
            assert!(title(Purpose::Export, 7).contains(&format!("7 {}", t.items)));
            assert!(request(Purpose::Folder, 0).question(t).title.is_none());
            // Only the export asks for a file, and the suggested name already comes with the extension.
            assert!(request(Purpose::Copy, 1).question(t).file.is_none());
            let file = request(Purpose::Export, 1).question(t).file.unwrap();
            assert!(file.name.ends_with(&wide(".csv")) && file.types.len() == 3 && file.is_new);
            let file = request(Purpose::List, 0).question(t).file.unwrap();
            assert!(!file.is_new && file.types.len() == 1);
        }
    }

    #[test]
    fn item_already_in_the_folder_is_recognized() {
        let file = wide(r"C:\Fotos\São João\1.jpg");
        assert!(is_in(&file, r"C:\Fotos\São João"));
        assert!(is_in(&file, r"c:\fotos\SÃO JOÃO\"));
        for other in [r"C:\Fotos", r"C:\Fotos\São João 2", r"D:\Fotos\São João"] {
            assert!(!is_in(&file, other), "{other}");
        }
        let in_disk = wide(r"C:\a.txt");
        assert!(is_in(&in_disk, r"C:\") && !is_in(&in_disk, r"C:\a"));
    }

    /// Moving to where the item already is can't turn into a question about repeated names.
    #[test]
    fn item_in_folder_is_not_moved_and_is_copied_under_new_name() {
        let [here, other] = [r"C:\a\1.txt", r"C:\b\1.txt"].map(wide);
        let both = || vec![here.clone(), other.clone()];
        let moved = parts(both(), r"C:\a", true);
        assert_eq!(moved, [(vec![other.clone()], Transfer::Move)]);
        assert_eq!(parts(vec![here.clone()], r"C:\a", true), []);
        let copied = parts(both(), r"C:\a", false);
        let expected = [
            (vec![other.clone()], Transfer::Copy),
            (vec![here.clone()], Transfer::Duplicate),
        ];
        assert_eq!(copied, expected);
        assert_eq!(parts(both(), r"C:\c", false), [(both(), Transfer::Copy)]);
    }
    #[test]
    fn message_from_another_program_does_not_become_a_folder() {
        let read = |mark, units: &[u16]| {
            let data = COPYDATASTRUCT {
                dwData: mark,
                cbData: size_of_val(units) as u32,
                lpData: units.as_ptr().cast_mut().cast(),
            };
            // SAFETY: the struct is the same as the message's and lives during the call.
            unsafe { answered((&raw const data) as isize) }
        };
        let path: Vec<u16> = r"\\casa\fotos\São João".encode_utf16().collect();
        let folder = PathBuf::from(r"\\casa\fotos\São João");
        assert_eq!(read(MARK, &path), Some(folder));
        assert_eq!(read(MARK + 1, &path), None);
        assert_eq!(read(MARK, &[]), None);
    }
}
