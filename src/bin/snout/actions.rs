//! What can be done with a found item: open, show in folder, copy, rename, delete, create a shortcut.

use crate::batch::{self, Step};
use crate::dates::{self, Dates, Missed};
use crate::picker::CHANGED;
use crate::shell::{self, Bin};
use snout::fold::to_utf16;
use snout::kind::extension;
use snout::pipe::wide;
use snout::protocol::Row;
use snout::runs;
use snout::setup::{SETTINGS, known_folder, units};
use std::collections::{HashMap, HashSet};
use std::io;
use std::sync::Mutex;
use std::thread::JoinHandle;
use windows_sys::Win32::Foundation::{GlobalFree, HWND};
use windows_sys::Win32::Storage::FileSystem::{GetFileAttributesW, INVALID_FILE_ATTRIBUTES};
use windows_sys::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows_sys::Win32::System::Ole::{CF_HDROP, CF_UNICODETEXT, DROPEFFECT_COPY, DROPEFFECT_MOVE};
use windows_sys::Win32::UI::Shell::{
    CFSTR_PREFERREDDROPEFFECT, DROPFILES, FOLDERID_LocalAppData, FOLDERID_System,
    SEE_MASK_FLAG_NO_UI, SEE_MASK_INVOKEIDLIST, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW,
    ShellExecuteExW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONWARNING, SW_SHOWNORMAL, WM_APP};
use windows_sys::core::{PCWSTR, w};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Open,
    OpenWith,
    Reveal,
    Cut,
    Copy,
    /// Copy and move to a folder the user chooses.
    CopyTo,
    MoveTo,
    CopyName,
    CopyPath,
    CopyFolder,
    CopyStem,
    /// The columns of the list, with the title of each one, to paste into a spreadsheet.
    CopyTable,
    /// The terminal, in the item's folder or inside it, if it is one.
    Terminal,
    /// A shortcut on the desktop.
    Link,
    Rename,
    /// Change the dates the disk keeps.
    Dates,
    Delete,
    /// Delete without going through the Recycle Bin.
    Erase,
    Properties,
}

impl Action {
    /// Whether it applies to the first item of the list when nobody has chosen anything. What changes the file or creates another one only applies to an item chosen on purpose.
    pub fn may_guess(self) -> bool {
        !matches!(
            self,
            Self::Cut
                | Self::CopyTo
                | Self::MoveTo
                | Self::Link
                | Self::Rename
                | Self::Dates
                | Self::Delete
                | Self::Erase
        )
    }
}

pub fn with_zero(raw: &[u8]) -> Vec<u16> {
    let mut out = to_utf16(raw);
    out.push(0);
    out
}

pub fn paths<'a>(rows: impl IntoIterator<Item = &'a Row>) -> Vec<Vec<u16>> {
    let path = |row: &Row| with_zero(&row.path());
    rows.into_iter().map(path).collect()
}

pub fn run(action: Action, rows: &[Row], window: HWND) -> io::Result<()> {
    match action {
        Action::Open => {
            let folders: Vec<_> = rows.iter().map(|r| with_zero(&r.folder)).collect();
            let paths = paths(rows);
            in_background(move || {
                for (path, folder) in paths.iter().zip(&folders) {
                    open(path, folder);
                }
            });
            Ok(())
        }
        Action::Reveal => {
            let groups: Vec<_> = by_folder(rows).into_iter().map(paths).collect();
            in_background(move || {
                for group in groups {
                    if shell::reveal(&group).is_err() {
                        // The file vanished between the search and the click. Opening the path makes Windows explain that.
                        open(&group[0], &[]);
                    }
                }
            });
            Ok(())
        }
        Action::OpenWith => {
            let path = with_zero(&rows[0].path());
            in_background(move || launch(&path, &[], w!("openas"), SEE_MASK_INVOKEIDLIST));
            Ok(())
        }
        // The properties window lives on the thread that asked for it, so it has to be the main one.
        Action::Properties => match &paths(rows)[..] {
            [path] => {
                launch(path, &[], w!("properties"), SEE_MASK_INVOKEIDLIST);
                Ok(())
            }
            paths => shell::properties(paths),
        },
        Action::Cut => copy_files(window, &outermost(rows), DROPEFFECT_MOVE),
        Action::Copy => copy_files(window, &rows.iter().collect::<Vec<_>>(), DROPEFFECT_COPY),
        Action::CopyPath => copy(window, &lines(rows.iter().map(Row::path)), None),
        Action::CopyName => copy(window, &lines(rows.iter().map(|r| r.name.clone())), None),
        Action::CopyFolder => copy(window, &lines(places(rows).into_iter()), None),
        Action::CopyStem => copy(window, &lines(rows.iter().map(stem)), None),
        Action::Terminal => {
            let folder = with_zero(&terminal_place(&rows[0]));
            in_background(move || {
                let is_open = terminals().is_ok_and(|[first, last]| {
                    start_in(&folder, &first, w!("-d ."), SW_SHOWNORMAL, true)
                        || start_in(&folder, &last, w!(""), SW_SHOWNORMAL, false)
                });
                if !is_open {
                    // SAFETY: the call only plays a sound.
                    unsafe { MessageBeep(MB_ICONWARNING) };
                }
            });
            Ok(())
        }
        Action::Delete | Action::Erase => {
            let bin = if action == Action::Delete {
                Bin::Recycle
            } else {
                Bin::Forever
            };
            let paths = paths(outermost(rows));
            change(window, move |window| shell::delete(window, &paths, bin));
            Ok(())
        }
        // They need the new name, which comes from editing in the list, from the `picker` process or from the window's columns.
        Action::CopyTable
        | Action::Dates
        | Action::Rename
        | Action::CopyTo
        | Action::MoveTo
        | Action::Link => Err(io::ErrorKind::InvalidInput.into()),
    }
}

/// The items grouped by folder, in the order they appear. Each disk stands alone: its folder is the computer.
pub fn by_folder(rows: &[Row]) -> Vec<Vec<&Row>> {
    let mut out: Vec<Vec<&Row>> = Vec::new();
    let mut places = HashMap::new();
    for row in rows {
        let next = out.len();
        let at = if row.folder.is_empty() {
            next
        } else {
            *places.entry(&row.folder).or_insert(next)
        };
        if at == next {
            out.push(Vec::new());
        }
        out[at].push(row);
    }
    out
}

/// The items without those inside a folder that was also chosen, which go along with it. Asking for both would fail on the second.
pub fn outermost(rows: &[Row]) -> Vec<&Row> {
    // The path of a disk ends in a slash, and the folder of whatever is in it does not.
    let full = |row: &Row| {
        row.path()
            .strip_suffix(b"\\")
            .map_or_else(|| row.path(), Vec::from)
    };
    let folders: HashSet<Vec<u8>> = rows.iter().filter(|r| r.is_dir).map(full).collect();
    let is_inside = |row: &Row| {
        let mut above = &row.folder[..];
        loop {
            if folders.contains(above) {
                return true;
            }
            match above.iter().rposition(|b| *b == b'\\') {
                Some(end) => above = &above[..end],
                None => return false,
            }
        }
    };
    rows.iter().filter(|row| !is_inside(row)).collect()
}

/// The folders the items are in, once each. A disk is not in any, and stands for itself.
fn places(rows: &[Row]) -> Vec<Vec<u8>> {
    let place = |row: &Row| {
        if row.folder.is_empty() {
            row.path()
        } else {
            // The folder of something at the root of a disk comes without the slash, and `C:` alone is not the root.
            terminal_place(&Row {
                is_dir: false,
                ..row.clone()
            })
        }
    };
    let mut seen = HashSet::new();
    let places = rows.iter().map(place);
    places.filter(|place| seen.insert(place.clone())).collect()
}

/// The name without the extension. One that is only an extension, such as `.config`, stays whole.
fn stem(row: &Row) -> Vec<u8> {
    let extension = if row.is_dir {
        &[]
    } else {
        extension(&row.name)
    };
    let end = row.name.len() - extension.len();
    match row.name[..end].strip_suffix(b".") {
        Some(stem) if !stem.is_empty() && !extension.is_empty() => stem.to_vec(),
        _ => row.name.clone(),
    }
}

fn terminal_place(row: &Row) -> Vec<u8> {
    if row.is_dir {
        return row.path();
    }
    let mut place = row.folder.clone();
    if place.ends_with(b":") {
        place.push(b'\\');
    }
    place
}

/// Windows Terminal, which may have been removed, and PowerShell, which comes with every Windows. Always the full path: with just the name, Windows looks in the open folder first, and a program someone left there would run in their place.
fn terminals() -> io::Result<[Vec<u16>; 2]> {
    let [apps, system] = [
        (&FOLDERID_LocalAppData, r"Microsoft\WindowsApps\wt.exe"),
        (&FOLDERID_System, r"WindowsPowerShell\v1.0\powershell.exe"),
    ]
    .map(|(folder, program)| known_folder(folder).map(|folder| units(&folder.join(program))));
    Ok([apps?, system?])
}

/// Opens a program with this folder as the working one, and says whether it opened. `program` is its full path. The folder does not go on the command line, where a `;` or a trailing slash would change the meaning.
fn start_in(folder: &[u16], program: &[u16], words: PCWSTR, show: i32, is_quiet: bool) -> bool {
    let quiet = if is_quiet { SEE_MASK_FLAG_NO_UI } else { 0 };
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | quiet,
        lpFile: program.as_ptr(),
        lpParameters: words,
        lpDirectory: folder.as_ptr(),
        nShow: show,
        ..Default::default()
    };
    // SAFETY: the texts are zero-terminated and live during the call, which waits for the program to open.
    unsafe { ShellExecuteExW(&mut info) != 0 }
}

/// One item per line, in the clipboard format.
fn lines(items: impl Iterator<Item = Vec<u8>>) -> Vec<u16> {
    with_zero(&items.collect::<Vec<_>>().join(&b"\r\n"[..]))
}

pub fn rename(row: &Row, name: &str, window: HWND) {
    let (old, path) = (row.path(), with_zero(&row.path()));
    let new = Row {
        name: name.into(),
        ..row.clone()
    };
    let (new, name) = (new.path(), wide(name));
    change(window, move |window| {
        let result = shell::rename(window, &path, &name);
        if was_renamed(&old, &new) {
            runs::rename(SETTINGS, &old, &new);
        }
        result
    });
}

/// What a thread left for the window that sent it to work. There are several in the same process, and one must not report another's problem.
struct Mail<T>(Mutex<Vec<(isize, T)>>);

impl<T> Mail<T> {
    const fn new() -> Self {
        Self(Mutex::new(Vec::new()))
    }

    /// Replaces whatever was still there for this window.
    fn leave(&self, window: isize, what: Option<T>) {
        let mut all = self.0.lock().unwrap();
        all.retain(|(to, _)| *to != window);
        all.extend(what.map(|what| (window, what)));
    }

    fn take(&self, window: isize) -> Option<T> {
        let mut all = self.0.lock().unwrap();
        let at = all.iter().position(|(to, _)| *to == window)?;
        Some(all.swap_remove(at).1)
    }
}

/// The new names of several items have all been applied. `w` is how many.
pub const RENAMED: u32 = WM_APP + 22;

/// Why the names of several items did not change.
#[derive(Clone, Debug, PartialEq)]
pub struct Failure {
    /// The item where Windows stopped.
    pub name: String,
    /// The name it would get already belonged to another.
    pub is_taken: bool,
    /// The ones that had already changed went back to their old names.
    pub is_undone: bool,
}

static FAILURES: Mail<Failure> = Mail::new();

pub fn rename_failure(window: HWND) -> Option<Failure> {
    FAILURES.take(window as isize)
}

/// The path before and after for each item that is renamed.
fn moves(rows: &[Row], names: &[String]) -> Vec<(Vec<u8>, Vec<u8>)> {
    let pairs = rows.iter().zip(names);
    let changed = pairs.filter(|(row, name)| batch::is_changed(row, name));
    let new = |(row, name): (&Row, &String)| {
        let new = Row {
            name: name.clone().into(),
            ..row.clone()
        };
        (row.path(), new.path())
    };
    changed.map(new).collect()
}

/// Applies the new names to all or none: if one fails, those that already changed go back.
pub fn rename_many(rows: &[Row], names: &[String], window: HWND) {
    let mut spares = 0;
    let steps = batch::steps(rows, names, || {
        spares += 1;
        format!("~snout-{}-{spares}", std::process::id())
    });
    let moves = moves(rows, names);
    let window = window as isize;
    in_background(move || {
        let window = window as HWND;
        let failure = rename_steps(window, &steps);
        let is_done = failure.is_none();
        FAILURES.leave(window as isize, failure);
        if is_done {
            // Those of a swap cannot be read again after they have been swapped.
            runs::rename_many(SETTINGS, moves.iter());
        }
        // SAFETY: the calls only leave messages, and a window that has already closed does not get them.
        unsafe {
            PostMessageW(window, CHANGED, 0, 0);
            PostMessageW(window, RENAMED, moves.len(), 0);
        }
    });
}

/// The dates have finished changing. `w` is on how many.
pub const DATED: u32 = WM_APP + 23;

static MISSED: Mail<Missed> = Mail::new();

pub fn missed_dates(window: HWND) -> Option<Missed> {
    MISSED.take(window as isize)
}

pub fn change_dates(rows: &[Row], dates: Dates, window: HWND) {
    let (rows, window) = (rows.to_vec(), window as isize);
    in_background(move || {
        let (done, missed) = dates::write_all(&rows, dates);
        MISSED.leave(window, missed);
        // SAFETY: the calls only leave messages, and a window that has already closed does not get them.
        unsafe {
            PostMessageW(window as HWND, CHANGED, 0, 0);
            PostMessageW(window as HWND, DATED, done, 0);
        }
    });
}

fn rename_steps(window: HWND, steps: &[Step]) -> Option<Failure> {
    let raw = |step: &Step| [with_zero(&step.path), with_zero(&step.name)];
    let raws: Vec<_> = steps.iter().map(raw).collect();
    let reach = shell::rename_all(window, &raws, true).unwrap_or_default();
    let done = reach.done;
    let mut failed = steps.get(done)?;
    // If it stopped on a temporary name, the one that matters is the item that had it.
    while let Some(before) = steps[..done].iter().find(|s| s.target() == failed.path) {
        failed = before;
    }
    let is_undone = undo(window, &steps[..done]) && !reach.is_lost;
    let name = failed.path.rsplit(|b| *b == b'\\').next().unwrap_or(&[]);
    Some(Failure {
        name: String::from_utf8_lossy(name).into_owned(),
        is_taken: reach.is_taken,
        is_undone,
    })
}

/// Gives the old names back, from the last change to the first, and says whether all of them went back. One that cannot go back does not hold up the others.
fn undo(window: HWND, steps: &[Step]) -> bool {
    let back = steps.iter().rev().map(|step| {
        let back = step.back();
        [with_zero(&back.path), with_zero(&back.name)]
    });
    let back: Vec<_> = back.collect();
    let (mut left, mut is_whole) = (&back[..], true);
    while !left.is_empty() {
        let done = shell::rename_all(window, left, false).map_or(0, |reach| reach.done);
        is_whole &= done == left.len();
        left = left.get(done + 1..).unwrap_or(&[]);
    }
    is_whole
}

pub fn exists(path: &[u8]) -> bool {
    // SAFETY: the path is zero-terminated and the call only queries.
    unsafe { GetFileAttributesW(with_zero(path).as_ptr()) != INVALID_FILE_ATTRIBUTES }
}

/// Giving up at an Explorer prompt also returns without an error, so the disk is what tells.
fn was_renamed(old: &[u8], new: &[u8]) -> bool {
    let lower = |path: &[u8]| String::from_utf8_lossy(path).to_lowercase();
    exists(new) && (!exists(old) || lower(old) == lower(new))
}

/// Changes a file without freezing the window. Explorer explains its own errors. The sound is for when it did not even get to start, as with a file that has just vanished.
fn change(window: HWND, work: impl FnOnce(HWND) -> io::Result<()> + Send + 'static) {
    let window = window as isize;
    in_background(move || {
        let result = work(window as HWND);
        // SAFETY: the calls only play a sound or send a notice, which a window that has already closed does not get.
        unsafe {
            if result.is_err() {
                MessageBeep(MB_ICONWARNING);
            }
            PostMessageW(window as HWND, CHANGED, 0, 0);
        }
    });
}

static WORKING: Mutex<Vec<JoinHandle<()>>> = Mutex::new(Vec::new());

/// Waits for whatever is still in progress. Without this, closing Snout in the middle of a large delete would leave it half done.
pub fn finish() {
    let working = std::mem::take(&mut *WORKING.lock().unwrap());
    for work in working {
        _ = work.join();
    }
}

/// Opening a program can take seconds, and the window does not have to wait for that.
fn in_background(work: impl FnOnce() + Send + 'static) {
    let work = std::thread::spawn(|| {
        let mode = (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32;
        // SAFETY: COM is initialized and uninitialized on the same thread.
        unsafe {
            let ready = CoInitializeEx(std::ptr::null(), mode) >= 0;
            work();
            if ready {
                CoUninitialize();
            }
        }
    });
    let mut working = WORKING.lock().unwrap();
    working.retain(|w| !w.is_finished());
    working.push(work);
}

fn open(path: &[u16], folder: &[u16]) {
    launch(path, folder, std::ptr::null(), 0);
}

/// Opens an address in the default browser.
pub fn browse(address: &str) {
    let address = wide(address);
    in_background(move || open(&address, &[]));
}

/// If something goes wrong, Windows itself reports it, with the same message as Explorer. A null `verb` means open with the default program.
fn launch(path: &[u16], folder: &[u16], verb: PCWSTR, mask: u32) {
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | mask,
        lpVerb: verb,
        lpFile: path.as_ptr(),
        nShow: SW_SHOWNORMAL,
        ..Default::default()
    };
    if folder.len() > 1 {
        info.lpDirectory = folder.as_ptr();
    }
    // SAFETY: the texts are zero-terminated and live during the call, which waits for the opening to finish.
    unsafe { ShellExecuteExW(&mut info) };
}

pub fn bytes_of(units: &[u16]) -> Vec<u8> {
    units.iter().flat_map(|u| u.to_le_bytes()).collect()
}

/// A ready text on the clipboard.
pub fn copy_text(window: HWND, text: &[u8]) -> io::Result<()> {
    copy(window, &with_zero(text), None)
}

/// The list of files in the format Explorer pastes. Each path already comes with its ending zero.
fn drop_list(paths: &[Vec<u16>]) -> Vec<u8> {
    let start = size_of::<DROPFILES>();
    let mut out = vec![0; start];
    out[..4].copy_from_slice(&(start as u32).to_le_bytes());
    // The last field says the names are in UTF-16.
    out[start - 4..].copy_from_slice(&1u32.to_le_bytes());
    for path in paths {
        out.extend(bytes_of(path));
    }
    out.extend([0, 0]);
    out
}

/// Copies or cuts the files. Their path goes along, as text: Explorer pastes the file and an editor pastes the path.
fn copy_files(window: HWND, rows: &[&Row], effect: u32) -> io::Result<()> {
    let list = drop_list(&paths(rows.iter().copied()));
    let text = lines(rows.iter().map(|r| r.path()));
    copy(window, &text, Some((list, effect)))
}

/// Puts a text on the clipboard and, with `files`, also the list of files and whether pasting means copy or move.
fn copy(window: HWND, text: &[u16], files: Option<(Vec<u8>, u32)>) -> io::Result<()> {
    // SAFETY: the clipboard is open only inside this block.
    unsafe {
        if OpenClipboard(window) == 0 {
            return Err(io::Error::last_os_error());
        }
        EmptyClipboard();
        let mut result = put(CF_UNICODETEXT as u32, &bytes_of(text));
        if let Some((list, effect)) = files {
            let format = RegisterClipboardFormatW(CFSTR_PREFERREDDROPEFFECT);
            result = result
                .and_then(|()| put(CF_HDROP as u32, &list))
                .and_then(|()| put(format, &effect.to_le_bytes()));
        }
        CloseClipboard();
        result
    }
}

/// # Safety
/// The clipboard has to be open by this thread.
unsafe fn put(format: u32, bytes: &[u8]) -> io::Result<()> {
    // SAFETY: the block has the size of what is copied into it. Once handed over, Windows owns it.
    unsafe {
        let block = GlobalAlloc(GMEM_MOVEABLE, bytes.len());
        if block.is_null() {
            return Err(io::Error::last_os_error());
        }
        let place = GlobalLock(block).cast::<u8>();
        if !place.is_null() {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), place, bytes.len());
            GlobalUnlock(block);
            if !SetClipboardData(format, block).is_null() {
                return Ok(());
            }
        }
        let error = io::Error::last_os_error();
        GlobalFree(block);
        Err(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_window_only_hears_what_is_its_own() {
        let mail = Mail::new();
        mail.leave(1, Some("um"));
        mail.leave(2, Some("dois"));
        assert_eq!(mail.take(3), None);
        assert_eq!(mail.take(1), Some("um"));
        assert_eq!(mail.take(1), None);
        // When the second attempt works, the problem from the first must not show up.
        mail.leave(2, None);
        assert_eq!(mail.take(2), None);
    }

    #[test]
    fn only_what_leaves_the_file_alone_applies_unchosen() {
        for action in [Action::Open, Action::Reveal, Action::Copy, Action::CopyPath] {
            assert!(action.may_guess(), "{action:?}");
        }
        let risky = [
            Action::Cut,
            Action::Rename,
            Action::Dates,
            Action::Delete,
            Action::Erase,
        ];
        let others = [Action::CopyTo, Action::MoveTo, Action::Link];
        for action in risky.into_iter().chain(others) {
            assert!(!action.may_guess(), "{action:?}");
        }
    }

    #[test]
    fn file_list_in_explorer_format() {
        let two = [r"C:\ação.txt", r"D:\b"].map(|p| with_zero(p.as_bytes()));
        for (paths, wanted) in [
            (&two[..1], "C:\\ação.txt\0\0"),
            (&two[..], "C:\\ação.txt\0D:\\b\0\0"),
        ] {
            let list = drop_list(paths);
            assert_eq!(list[..4], 20u32.to_le_bytes());
            assert_eq!(list[16..20], 1u32.to_le_bytes());
            let units: Vec<u16> = list[20..]
                .as_chunks()
                .0
                .iter()
                .map(|c| u16::from_le_bytes(*c))
                .collect();
            assert_eq!(String::from_utf16(&units).unwrap(), wanted);
        }
    }

    fn row(folder: &str, name: &str, is_dir: bool) -> Row {
        Row {
            is_dir,
            name: name.into(),
            folder: folder.into(),
            ..Default::default()
        }
    }

    #[test]
    fn other_data_of_the_item() {
        let text = |all: Vec<Vec<u8>>| {
            all.into_iter()
                .map(|t| String::from_utf8(t).unwrap())
                .collect::<Vec<_>>()
        };
        let rows = [
            row(r"C:\a", "nota.final.txt", false),
            row(r"C:\a", "pasta.v2", true),
            row("D:", "solto", false),
            row("", "E:", true),
            row(r"C:\a", ".config", false),
        ];
        assert_eq!(text(places(&rows)), [r"C:\a", r"D:\", r"E:\"]);
        assert_eq!(
            text(rows.iter().map(terminal_place).collect()),
            [r"C:\a", r"C:\a\pasta.v2", r"D:\", r"E:\", r"C:\a"]
        );
        let stems = text(rows.iter().map(stem).collect());
        assert_eq!(stems, ["nota.final", "pasta.v2", "solto", "E:", ".config"]);
    }

    /// The real terminal would open a window, so the one that answers is a program that only writes where it is.
    #[test]
    fn program_opens_in_the_folder_even_with_an_odd_name() {
        let folder =
            std::env::temp_dir().join(format!("snout-aqui; -x & ação-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let raw = wide(folder.to_str().unwrap());
        assert!(start_in(
            &raw,
            &units(&known_folder(&FOLDERID_System).unwrap().join("cmd.exe")),
            w!("/c echo aqui> marca.txt"),
            0,
            true
        ));
        let mark = folder.join("marca.txt");
        let start = std::time::Instant::now();
        while !std::fs::read_to_string(&mark).is_ok_and(|t| t.starts_with("aqui")) {
            assert!(
                start.elapsed().as_secs() < 20,
                "the program did not open in the folder"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(!start_in(
            &raw,
            &wide("snout-que-nao-existe.exe"),
            w!(""),
            0,
            true
        ));
        // The program may still be leaving the folder.
        while std::fs::remove_dir_all(&folder).is_err() && start.elapsed().as_secs() < 20 {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    /// Someone who puts a `powershell.exe` in a folder the user downloaded must not take the place of the real one.
    #[test]
    fn terminal_is_not_a_program_that_sits_in_the_folder() {
        let folder = std::env::temp_dir().join(format!("snout-plantado-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let raw = wide(folder.to_str().unwrap());
        let mark = folder.join("marca.txt");
        // The planted program is `cmd`. The real PowerShell does not understand this `if`, and exits without doing anything.
        let shell = std::env::var_os("ComSpec").unwrap();
        let words = w!("/nop /c if exist . echo x> marca.txt");
        let run = |program: &[u16]| {
            let start = std::time::Instant::now();
            let is_open = start_in(&raw, program, words, 0, true);
            while is_open && !mark.exists() && start.elapsed().as_secs() < 2 {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            // It shows up before it is written, and until then it cannot be removed.
            while mark.exists() && std::fs::remove_file(&mark).is_err() {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            is_open && start.elapsed().as_secs() < 2
        };
        for name in ["hostname.exe", "wt.exe", "powershell.exe"] {
            std::fs::copy(&shell, folder.join(name)).unwrap();
        }
        // This is what happens to whoever calls it by name only.
        assert!(run(&wide("hostname.exe")));
        let [first, last] = terminals().unwrap();
        assert!(!run(&last), "ran the program of the folder");
        // Without Windows Terminal installed, the one in the folder does not stand in for it either. The real one would open a window.
        let gone = String::from_utf16(&first)
            .unwrap()
            .replace("Local", "Sumiu");
        assert!(!run(&wide(gone.trim_end_matches('\0'))));
        for program in [first, last] {
            let path = std::path::PathBuf::from(String::from_utf16(&program).unwrap());
            assert!(path.is_absolute(), "{path:?}");
        }
        let start = std::time::Instant::now();
        while std::fs::remove_dir_all(&folder).is_err() && start.elapsed().as_secs() < 20 {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    fn names(rows: &[&Row]) -> Vec<String> {
        let name = |r: &&Row| String::from_utf8(r.name.clone()).unwrap();
        rows.iter().map(name).collect()
    }

    #[test]
    fn one_failure_gives_the_others_their_names_back() {
        use std::os::windows::fs::OpenOptionsExt;
        shell::start();
        let folder = std::env::temp_dir().join(format!("snout-todos-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let names = ["a", "b", "c", "d"];
        for name in names {
            std::fs::write(folder.join(name), name).unwrap();
        }
        let rows = names.map(|name| row(folder.to_str().unwrap(), name, false));
        let read = || names.map(|n| std::fs::read_to_string(folder.join(n)).unwrap_or_default());
        let mut open = std::fs::OpenOptions::new();
        let open = open
            .read(true)
            .share_mode(0)
            .open(folder.join("d"))
            .unwrap();
        // A and B swap places, C changes and D is locked.
        let steps = |to: [&str; 4]| {
            let mut spares = 0;
            batch::steps(&rows, &to.map(str::to_owned), || {
                spares += 1;
                format!("~{spares}")
            })
        };
        let none = std::ptr::null_mut();
        let failure = rename_steps(none, &steps(["b", "a", "x", "y"])).unwrap();
        assert_eq!((&*failure.name, failure.is_undone), ("d", true));
        drop(open);
        assert_eq!(read(), names);
        assert_eq!(rename_steps(none, &steps(["b", "a", "d", "c"])), None);
        assert_eq!(read(), ["b", "a", "d", "c"]);
        // The temporary name does not appear in the notice: `z` no longer exists when its turn comes.
        let step = |from: &str, to: &str| Step {
            path: rows[0]
                .path()
                .strip_suffix(b"a")
                .unwrap()
                .iter()
                .copied()
                .chain(from.bytes())
                .collect(),
            name: to.into(),
        };
        let bad = [step("a", "~9"), step("~9", "nome?")];
        let failure = rename_steps(none, &bad).unwrap();
        assert_eq!((&*failure.name, failure.is_undone), ("a", true));
        assert_eq!(read(), ["b", "a", "d", "c"]);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn only_renamed_items_are_counted() {
        let mut rows = ["a", "b", ""].map(|name| row(r"C:\x", name, false));
        rows[2].name = b"c\xED\xA0\x80".to_vec();
        let names = ["a", "B", "c\u{FFFD}\u{FFFD}\u{FFFD}"].map(str::to_owned);
        let wanted = (br"C:\x\b".to_vec(), br"C:\x\B".to_vec());
        assert_eq!(moves(&rows, &names), [wanted]);
    }

    #[test]
    fn a_name_someone_took_is_not_lost_going_or_coming_back() {
        shell::start();
        let folder = std::env::temp_dir().join(format!("snout-tomado-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let names = ["a", "b", "c"];
        for name in ["a", "b", "c", "dono"] {
            std::fs::write(folder.join(name), name).unwrap();
        }
        let rows = names.map(|name| row(folder.to_str().unwrap(), name, false));
        let read = |names: [&str; 4]| {
            names.map(|n| std::fs::read_to_string(folder.join(n)).unwrap_or_default())
        };
        let steps = |to: [&str; 3]| batch::steps(&rows, &to.map(str::to_owned), String::new);
        let none = std::ptr::null_mut();
        let failure = rename_steps(none, &steps(["x", "dono", "z"])).unwrap();
        let wanted = Failure {
            name: "b".to_owned(),
            is_taken: true,
            is_undone: true,
        };
        assert_eq!(failure, wanted);
        assert_eq!(read(["a", "b", "c", "dono"]), ["a", "b", "c", "dono"]);
        // Before the names go back, someone creates another `b`.
        let steps = steps(["x", "y", "z"]);
        assert_eq!(rename_steps(none, &steps), None);
        std::fs::write(folder.join("b"), "outro").unwrap();
        assert!(!undo(none, &steps));
        assert_eq!(read(["a", "b", "c", "y"]), ["a", "outro", "c", "b"]);
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 5);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn only_counts_as_renamed_what_the_disk_confirms() {
        let folder = std::env::temp_dir().join(format!("snout-nome-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = |name: &str| folder.join(name).to_str().unwrap().as_bytes().to_vec();
        std::fs::write(folder.join("b.txt"), "").unwrap();
        assert!(was_renamed(&path("a.txt"), &path("b.txt")));
        assert!(was_renamed(&path("b.txt"), &path("B.txt")));
        assert!(!was_renamed(&path("b.txt"), &path("c.txt")));
        // The new name already belonged to another, and the user gave up.
        std::fs::write(folder.join("a.txt"), "").unwrap();
        assert!(!was_renamed(&path("a.txt"), &path("b.txt")));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn several_items_become_one_line_each() {
        let rows = [row(r"C:\a", "ação.txt", false), row("", "D:", true)];
        let text = |units: Vec<u16>| String::from_utf16(&units).unwrap();
        let of_paths = text(lines(rows.iter().map(Row::path)));
        assert_eq!(of_paths, "C:\\a\\ação.txt\r\nD:\\\0");
        assert_eq!(
            text(lines(rows[..1].iter().map(Row::path))),
            "C:\\a\\ação.txt\0"
        );
    }

    #[test]
    fn what_is_inside_a_chosen_folder_goes_with_it() {
        let rows = [
            row(r"C:\fotos\praia", "1.jpg", false),
            row(r"C:\fotos", "praia", true),
            row(r"C:\fotos", "praia 2.jpg", false),
            row(r"C:\fotos\praia 2", "2.jpg", false),
            row(r"C:\fotos\praia\dia\tarde", "3.jpg", false),
            row(r"D:\fotos\praia", "4.jpg", false),
            // A file takes nothing with it, even if its name looks like a folder's.
            row(r"D:\fotos", "praia", false),
        ];
        let left = names(&outermost(&rows));
        assert_eq!(left, ["praia", "praia 2.jpg", "2.jpg", "4.jpg", "praia"]);
        let disk = [row("", "C:", true), row(r"C:\fotos", "1.jpg", false)];
        assert_eq!(names(&outermost(&disk)), ["C:"]);
    }

    #[test]
    fn items_of_the_same_folder_are_grouped() {
        let rows = [
            row(r"C:\a", "1", false),
            row("", "C:", true),
            row(r"C:\b", "2", false),
            row(r"C:\a", "3", false),
            row("", "D:", true),
        ];
        let groups: Vec<_> = by_folder(&rows).iter().map(|g| names(g)).collect();
        assert_eq!(groups, [vec!["1", "3"], vec!["C:"], vec!["2"], vec!["D:"]]);
    }
}
