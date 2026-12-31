//! Install, update and remove Snout on this computer.
//!
//! Everything here needs administrator, except `elevate`, which is how an ordinary window asks Windows to run the rest.

use crate::com::{self, Object, This};
use crate::explorer;
use crate::hotkey;
use crate::pipe::{Access, wide};
use crate::service::{self, DATA, INDEX, LOG};
use crate::terminal;
use crate::text::text;
use crate::web;
use std::ffi::OsString;
use std::fmt::Display;
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, ERROR_CANCELLED, ERROR_FILE_NOT_FOUND, HWND,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateDirectoryW, MOVEFILE_DELAY_UNTIL_REBOOT, MoveFileExW,
};
use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, REG_DWORD, REG_SZ, RegDeleteTreeW, RegSetKeyValueW,
};
use windows_sys::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
use windows_sys::Win32::UI::Shell::{
    FOLDERID_CommonPrograms, FOLDERID_ProgramFiles, FOLDERID_Windows, SEE_MASK_NOASYNC,
    SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, SHGetKnownFolderPath, ShellExecuteExW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, FindWindowW, GetWindowThreadProcessId, IsWindowVisible, PostMessageW,
    SW_HIDE, SetForegroundWindow, WM_APP, WM_CLOSE,
};
use windows_sys::core::{BOOL, GUID, HRESULT, PCWSTR, w};

/// Class of the search window, by which it is found when it is already open.
pub const WINDOW: PCWSTR = w!("snout_window");
/// Someone opened Snout while it was already open.
pub const CALLED: u32 = WM_APP + 2;
/// Folder in Program Files.
const FOLDER: &str = "Snout";
const PROGRAMS: [&str; 3] = ["snout.exe", "snout-service.exe", "snout-cli.exe"];
/// The license and the notices of the libraries, which have to go along with every copy.
const LICENSE: (&str, &str) = (
    "license.txt",
    concat!(
        include_str!("../assets/copyright"),
        "\n",
        include_str!("../LICENSE")
    ),
);
/// Where Windows keeps the list of installed apps.
const ENTRY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Snout";
/// Where the window keeps what it remembers, in the current user's part of the registry.
/// As in [`crate::protocol::PIPE`], a test version can have its own preferences.
pub const SETTINGS: &str = match option_env!("SNOUT_KEY") {
    Some(other) if cfg!(debug_assertions) => other,
    _ => r"Software\Snout",
};
/// Full access for the system and administrators, and none for the others.
const DATA_ACCESS: &str = "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)";

/// A Windows error and the step where it happened.
#[derive(Debug)]
struct Step {
    what: String,
    error: io::Error,
}

impl Display for Step {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{}: {}", self.what, self.error)
    }
}

impl std::error::Error for Step {}

fn during(what: impl Display) -> impl FnOnce(io::Error) -> io::Error {
    move |error| {
        let what = what.to_string();
        io::Error::new(error.kind(), Step { what, error })
    }
}

/// The Windows code for this error, which is what a process can tell another when it ends. With no code, 1.
pub fn code(error: &io::Error) -> i32 {
    let inner = || error.get_ref()?.downcast_ref::<Step>();
    error
        .raw_os_error()
        .or_else(|| inner()?.error.raw_os_error())
        .unwrap_or(1)
}

fn check(ok: BOOL) -> io::Result<()> {
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn check_registry(result: u32) -> io::Result<()> {
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(result as i32))
    }
}

/// A zero-terminated path.
pub fn units(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

/// Asks Windows instead of reading the environment variable, which a program without privileges can change.
pub fn known_folder(id: &GUID) -> io::Result<PathBuf> {
    let mut raw = std::ptr::null_mut();
    // SAFETY: on success `raw` points to a zero-terminated text, freed right after being copied.
    unsafe {
        let result = SHGetKnownFolderPath(id, 0, std::ptr::null_mut(), &mut raw);
        let path = com::check(result).map(|()| {
            let len = (0..).take_while(|i| *raw.add(*i) != 0).count();
            PathBuf::from(OsString::from_wide(std::slice::from_raw_parts(raw, len)))
        });
        CoTaskMemFree(raw.cast());
        path
    }
}

pub fn install_folder() -> io::Result<PathBuf> {
    Ok(known_folder(&FOLDERID_ProgramFiles)?.join(FOLDER))
}

/// The search window, at the place where the installation leaves it.
pub fn installed_program() -> io::Result<PathBuf> {
    Ok(install_folder()?.join(PROGRAMS[0]))
}

/// The service that came along with this program.
pub fn service_beside() -> io::Result<PathBuf> {
    Ok(std::env::current_exe()?.with_file_name(PROGRAMS[1]))
}

fn shortcut() -> io::Result<PathBuf> {
    Ok(known_folder(&FOLDERID_CommonPrograms)?.join("Snout.lnk"))
}

/// The names for the version that was moved out of the way and is still open. There are several because the program that waits for the global shortcut lives through updates, and the window may have come from another one after it.
const OLD: [&str; 4] = ["old", "old2", "old3", "old4"];

/// Replaces the program even if it is open: Windows doesn't let you write over it, but does let you rename what is there.
///
/// The new one is written whole before the old one is moved away, so a power cut or a full disk don't leave the installation without a program.
fn replace(bytes: &[u8], to: &Path) -> io::Result<()> {
    let new = to.with_extension("new");
    // All the leftovers that can already be deleted go now, and the one still open doesn't give up its name.
    let mut free = Vec::from(OLD.map(|extension| to.with_extension(extension)));
    free.retain(|old| remove(old, std::fs::remove_file(old)).is_ok());
    if std::fs::read(to).is_ok_and(|current| current == bytes) {
        return Ok(());
    }
    let swap = || {
        std::fs::write(&new, bytes)?;
        if std::fs::rename(&new, to).is_ok() {
            return Ok(());
        }
        let old = free.first().ok_or(io::ErrorKind::ResourceBusy)?;
        std::fs::rename(to, old)?;
        if let Err(e) = std::fs::rename(&new, to) {
            std::fs::rename(old, to)?;
            return Err(e);
        }
        _ = std::fs::remove_file(old);
        Ok(())
    };
    let result = swap();
    if result.is_err() {
        _ = std::fs::remove_file(&new);
    }
    result
}

fn create_data_folder(path: &Path) -> io::Result<()> {
    let access = Access::new(DATA_ACCESS)?;
    // SAFETY: the name ends in zero and the permissions live during the call.
    match check(unsafe { CreateDirectoryW(units(path).as_ptr(), &access.attributes()) }) {
        Err(e) if e.raw_os_error() != Some(ERROR_ALREADY_EXISTS as i32) => Err(e),
        _ => Ok(()),
    }
}

/// Copies the programs, in the order of `PROGRAMS`, and the license.
fn place(programs: [&[u8]; 3], folder: &Path) -> io::Result<()> {
    std::fs::create_dir_all(folder)?;
    for (name, bytes) in PROGRAMS.iter().zip(programs) {
        replace(bytes, &folder.join(name))
            .map_err(during(format_args!("could not write {name}")))?;
    }
    let (name, license) = LICENSE;
    std::fs::write(folder.join(name), license)
        .map_err(during(format_args!("could not write {name}")))
}

/// Deletes what [`place`] and the service left in the folder, and the folder.
fn clear(folder: &Path, aside: &Path) -> io::Result<()> {
    let data = folder.join(DATA);
    for name in [INDEX, "index.new", "index.merge", LOG] {
        let path = data.join(name);
        remove(&path, std::fs::remove_file(&path))?;
    }
    for name in PROGRAMS {
        for extension in ["exe", "new"].into_iter().chain(OLD) {
            discard(&folder.join(name).with_extension(extension), aside)?;
        }
    }
    let license = folder.join(LICENSE.0);
    remove(&license, std::fs::remove_file(&license))?;
    for path in [&data, folder] {
        remove(path, std::fs::remove_dir(path))?;
    }
    Ok(())
}

/// Puts the programs in Program Files, in the order of `PROGRAMS`, registers the service and shows up in the Start menu and in the app list. Running it again updates.
pub fn install(programs: [&[u8]; 3]) -> io::Result<PathBuf> {
    service::halt().map_err(during("could not stop the service"))?;
    let folder = install_folder()?;
    let placed = place(programs, &folder).and_then(|()| create_data_folder(&folder.join(DATA)));
    if let Err(e) = placed {
        // The update failed, but the version that was here keeps serving.
        _ = service::resume();
        return Err(e);
    }
    service::register(&folder.join(PROGRAMS[1]))
        .map_err(during("could not register the service"))?;
    create_shortcut(&shortcut()?, &folder.join(PROGRAMS[0]))
        .map_err(during("could not create the Start menu shortcut"))?;
    let size = programs.iter().map(|bytes| bytes.len()).sum();
    add_entry(HKEY_LOCAL_MACHINE, ENTRY, &folder, size)
        .map_err(during("could not add Snout to the list of apps"))?;
    Ok(folder)
}

/// Installs the programs that are beside this one.
pub fn install_from_here() -> io::Result<PathBuf> {
    let here = std::env::current_exe()?;
    let read = |name: &str| {
        std::fs::read(here.with_file_name(name))
            .map_err(during(format_args!("could not read {name}")))
    };
    let [window, service, terminal] = PROGRAMS;
    install([&read(window)?, &read(service)?, &read(terminal)?])
}

/// Undoes the installation. Only removes what it created, by name.
pub fn uninstall() -> io::Result<()> {
    service::unregister().map_err(during("could not remove the service"))?;
    close_all();
    clear(
        &install_folder()?,
        &known_folder(&FOLDERID_Windows)?.join("Temp"),
    )?;
    let shortcut = shortcut()?;
    remove(&shortcut, std::fs::remove_file(&shortcut))?;
    _ = forget_settings();
    // Last, so the user still has a way to try again if something above fails.
    remove_entry(HKEY_LOCAL_MACHINE, ENTRY)
        .map_err(during("could not take Snout off the list of apps"))
}

fn remove(path: &Path, result: io::Result<()>) -> io::Result<()> {
    match result {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(during(format_args!(
            "could not delete {}",
            path.display()
        ))(e)),
        _ => Ok(()),
    }
}

/// Deletes a program even if it is open, which is the case of whoever is uninstalling.
///
/// Windows doesn't delete a program in use, but lets it be moved on the same disk. It goes to the `aside` folder and disappears when the computer restarts.
fn discard(path: &Path, aside: &Path) -> io::Result<()> {
    let result = std::fs::remove_file(path);
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let away = aside.join(format!("snout-{}-{name}", std::process::id()));
    let is_busy = matches!(&result, Err(e) if e.kind() == io::ErrorKind::PermissionDenied);
    if is_busy && std::fs::rename(path, &away).is_ok() {
        // SAFETY: the name ends in zero, and a null destination means delete. If it fails, an unused file is left in the temporary folder.
        unsafe {
            MoveFileExW(
                units(&away).as_ptr(),
                std::ptr::null(),
                MOVEFILE_DELAY_UNTIL_REBOOT,
            );
        }
        return Ok(());
    }
    remove(path, result)
}

fn create_shortcut(link: &Path, target: &Path) -> io::Result<()> {
    type Set = unsafe extern "system" fn(This, PCWSTR) -> HRESULT;
    type Save = unsafe extern "system" fn(This, PCWSTR, BOOL) -> HRESULT;
    const SHELL_LINK: GUID = GUID::from_u128(0x00021401_0000_0000_c000_000000000046);
    const ISHELL_LINK: GUID = GUID::from_u128(0x000214f9_0000_0000_c000_000000000046);
    const IPERSIST_FILE: GUID = GUID::from_u128(0x0000010b_0000_0000_c000_000000000046);
    // SAFETY: the positions are those of IShellLinkW (SetDescription 7, SetPath 20) and IPersistFile (Save 6) in shobjidl_core.h and objidl.h. The texts end in zero and live during the calls.
    unsafe {
        CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        let shell = Object::create(&SHELL_LINK, &ISHELL_LINK)?;
        let set_description: Set = shell.method(7);
        com::check(set_description(shell.raw(), wide(text().tagline).as_ptr()))?;
        let set_path: Set = shell.method(20);
        com::check(set_path(shell.raw(), units(target).as_ptr()))?;
        let file = shell.query(&IPERSIST_FILE)?;
        let save: Save = file.method(6);
        com::check(save(file.raw(), units(link).as_ptr(), 1))
    }
}

/// Writes the entry Windows shows in the app list. The uninstall button comes from it.
fn add_entry(root: HKEY, key: &str, folder: &Path, size: usize) -> io::Result<()> {
    let key = wide(key);
    let (window, service) = (folder.join(PROGRAMS[0]), folder.join(PROGRAMS[1]));
    let set = |name: &str, kind: u32, data: &[u8]| {
        let name = wide(name);
        // SAFETY: the texts end in zero and the data has the stated size.
        check_registry(unsafe {
            RegSetKeyValueW(
                root,
                key.as_ptr(),
                name.as_ptr(),
                kind,
                data.as_ptr().cast(),
                data.len() as u32,
            )
        })
    };
    for (name, value) in [
        ("DisplayName", "Snout".to_owned()),
        ("DisplayVersion", env!("CARGO_PKG_VERSION").to_owned()),
        ("Publisher", "Thomas Solcia".to_owned()),
        ("DisplayIcon", window.display().to_string()),
        ("InstallLocation", folder.display().to_string()),
        (
            "UninstallString",
            format!("\"{}\" --uninstall", window.display()),
        ),
        (
            "QuietUninstallString",
            format!("\"{}\" uninstall", service.display()),
        ),
    ] {
        let data: Vec<u8> = wide(&value)
            .into_iter()
            .flat_map(u16::to_le_bytes)
            .collect();
        set(name, REG_SZ, &data)?;
    }
    let kilobytes = size.div_ceil(1024) as u32;
    for (name, value) in [
        ("EstimatedSize", kilobytes),
        ("NoModify", 1),
        ("NoRepair", 1),
    ] {
        set(name, REG_DWORD, &value.to_le_bytes())?;
    }
    Ok(())
}

fn remove_entry(root: HKEY, key: &str) -> io::Result<()> {
    // SAFETY: the name ends in zero.
    match unsafe { RegDeleteTreeW(root, wide(key).as_ptr()) } {
        ERROR_FILE_NOT_FOUND => Ok(()),
        result => check_registry(result),
    }
}

/// Deletes what the window remembers about whoever is running this. Someone who became administrator with another account has another part of the registry, so the uninstaller window calls again as the user who opened it.
pub fn forget_settings() -> io::Result<()> {
    hotkey::forget();
    web::forget();
    _ = explorer::forget();
    // Before the preferences, because what to put back is written in them.
    terminal::forget();
    remove_entry(HKEY_CURRENT_USER, SETTINGS)
}

/// The windows of saved lists. They are another class so that whoever opens Snout again doesn't land in one of them.
pub const LIST_WINDOW: PCWSTR = w!("snout_list");

fn list_window() -> HWND {
    // SAFETY: the class name is constant.
    unsafe { FindWindowW(LIST_WINDOW, std::ptr::null()) }
}

fn search_window() -> HWND {
    // SAFETY: the class name is constant.
    unsafe { FindWindowW(WINDOW, std::ptr::null()) }
}

/// Brings to the front the search window that is already open, if there is one.
pub fn show_window() -> bool {
    let window = search_window();
    if window.is_null() {
        return false;
    }
    // SAFETY: a window that has already closed only makes the calls have no effect.
    unsafe {
        // One that is hidden can only go to the front after showing up, and it is the one that knows how to do that.
        let mut owner = 0;
        GetWindowThreadProcessId(window, &mut owner);
        AllowSetForegroundWindow(owner);
        if IsWindowVisible(window) != 0 {
            SetForegroundWindow(window);
        }
        PostMessageW(window, CALLED, 0, 0);
    }
    true
}

/// Closes the search windows, also the one kept in the tray icon.
pub fn close_windows() {
    close(search_window);
}

/// Closes whatever is open of Snout, so no version that has already left the disk keeps running.
pub fn close_all() {
    close_windows();
    close(list_window);
    hotkey::stop();
    web::stop();
}

/// Asks a window to close and waits for it to disappear.
pub(crate) fn close(find: fn() -> HWND) {
    let start = Instant::now();
    loop {
        let window = find();
        if window.is_null() || start.elapsed() > Duration::from_secs(2) {
            return;
        }
        // SAFETY: a window that has already closed only makes the message get lost.
        unsafe { PostMessageW(window, WM_CLOSE, 0, 0) };
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Runs a program as administrator, hidden, and waits for it to finish. This is where Windows asks for confirmation.
pub fn elevate(program: &Path, arguments: &str) -> io::Result<()> {
    let (program, arguments) = (units(program), wide(arguments));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: program.as_ptr(),
        lpParameters: arguments.as_ptr(),
        nShow: SW_HIDE,
        ..Default::default()
    };
    let mut result = 1;
    // SAFETY: the texts end in zero and live during the call. The process handle is ours and is closed after use.
    unsafe {
        CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        check(ShellExecuteExW(&mut info))?;
        WaitForSingleObject(info.hProcess, INFINITE);
        GetExitCodeProcess(info.hProcess, &mut result);
        CloseHandle(info.hProcess);
    }
    match result {
        0 => Ok(()),
        1 => Err(io::Error::other(text().unknown)),
        code => Err(io::Error::from_raw_os_error(code as i32)),
    }
}

/// The user answered "No" when Windows asked for confirmation.
pub fn was_refused(error: &io::Error) -> bool {
    error.raw_os_error() == Some(ERROR_CANCELLED as i32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Child, Command, Stdio};
    use windows_sys::Win32::System::Registry::{RRF_RT_ANY, RRF_RT_REG_SZ, RegGetValueW};

    fn scratch(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("snout-{name}-{}", std::process::id()));
        // There may be leftovers from a run that failed with the same process number.
        _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    /// A real program, opened and sitting waiting for input.
    fn running(at: &Path) -> Child {
        let shell = known_folder(&FOLDERID_Windows).unwrap();
        std::fs::copy(shell.join(r"System32\cmd.exe"), at).unwrap();
        let child = Command::new(at)
            .arg("/k")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        assert!(std::fs::remove_file(at).is_err(), "it should be in use");
        child
    }

    #[test]
    fn installs_where_only_an_administrator_writes() {
        let folder = install_folder().unwrap();
        assert!(folder.is_absolute());
        assert_eq!(folder.file_name().unwrap(), FOLDER);
        let parent = folder.parent().unwrap();
        assert!(parent.is_dir());
        assert!(!parent.starts_with(std::env::var_os("USERPROFILE").unwrap()));
    }

    #[test]
    fn open_program_is_replaced() {
        let folder = scratch("troca");
        let to = folder.join("snout.exe");
        let mut child = running(&to);
        replace(b"novo", &to).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"novo");
        // The old program can't be deleted while it runs. The next update cleans up the leftover.
        let old = folder.join("snout.old");
        assert!(old.exists());
        child.kill().unwrap();
        child.wait().unwrap();
        replace(b"mais novo", &to).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"mais novo");
        assert!(!old.exists());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    /// Whoever waits for the global shortcut stays open from one update to the next, and the window may be from a newer version than its own.
    #[test]
    fn program_is_replaced_with_two_versions_open() {
        let folder = scratch("duas");
        let to = folder.join("snout.exe");
        let mut first = running(&to);
        replace(b"novo", &to).unwrap();
        let mut second = running(&to);
        replace(b"mais novo", &to).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"mais novo");
        for child in [&mut first, &mut second] {
            child.kill().unwrap();
            child.wait().unwrap();
        }
        // With both closed, the next update leaves no leftover of either.
        replace(b"o ultimo", &to).unwrap();
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn leftover_goes_even_when_the_version_is_the_same() {
        let folder = scratch("sobra");
        let (to, old) = (folder.join("snout.exe"), folder.join("snout.old"));
        std::fs::write(&to, b"igual").unwrap();
        std::fs::write(&old, b"sobra").unwrap();
        replace(b"igual", &to).unwrap();
        assert!(!old.exists());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn failed_copy_does_not_leave_install_without_a_program() {
        let folder = scratch("falha");
        let to = folder.join("snout.exe");
        std::fs::write(&to, b"antigo").unwrap();
        // A folder in the way of the new file makes the write fail, as a full disk would.
        std::fs::create_dir(folder.join("snout.new")).unwrap();
        assert!(replace(b"novo", &to).is_err());
        assert_eq!(std::fs::read(&to).unwrap(), b"antigo");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn license_goes_along_and_leaves_on_uninstall() {
        let (folder, aside) = (scratch("licenca"), scratch("licenca-fora"));
        place([b"janela", b"servico", b"terminal"], &folder).unwrap();
        let license = std::fs::read_to_string(folder.join("license.txt")).unwrap();
        for part in [
            "Copyright 2026 Thomas Solcia",
            "memchr, Copyright",
            "windows-sys, Copyright",
            "GNU GENERAL PUBLIC LICENSE",
            "END OF TERMS AND CONDITIONS",
        ] {
            assert!(license.contains(part), "{part}");
        }
        clear(&folder, &aside).unwrap();
        assert!(!folder.exists());
        std::fs::remove_dir(&aside).unwrap();
    }

    #[test]
    fn open_program_leaves_the_folder_on_uninstall() {
        let (folder, aside) = (scratch("remove"), scratch("remove-fora"));
        let path = folder.join("snout.exe");
        let mut child = running(&path);
        discard(&path, &aside).unwrap();
        // It is the empty folder that matters: it is what the user sees, and without this Windows wouldn't let them delete it.
        std::fs::remove_dir(&folder).unwrap();
        assert_eq!(std::fs::read_dir(&aside).unwrap().count(), 1);
        child.kill().unwrap();
        child.wait().unwrap();
        discard(&path, &aside).unwrap();
        std::fs::remove_dir_all(&aside).unwrap();
    }

    #[test]
    fn folder_permissions_are_accepted_by_windows() {
        assert!(Access::new(DATA_ACCESS).is_ok());
        assert!(Access::new("isto não é SDDL").is_err());
    }

    #[test]
    fn shortcut_points_to_the_program() {
        let folder = scratch("atalho");
        let (link, target) = (folder.join("Snout.lnk"), folder.join("snout.exe"));
        std::fs::write(&target, b"").unwrap();
        create_shortcut(&link, &target).unwrap();
        let bytes = std::fs::read(&link).unwrap();
        // Every shortcut starts with the header size.
        assert_eq!(bytes[..4], 0x4C_u32.to_le_bytes());
        let name: Vec<u8> = "snout.exe"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert!(bytes.windows(name.len()).any(|part| part == name));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    /// Reads a registry value as bytes, or the Windows error.
    fn read(key: &str, name: &str, kind: u32) -> Result<Vec<u8>, u32> {
        let (mut data, mut size) = (vec![0; 1024], 1024);
        // SAFETY: the texts end in zero and the buffer has the stated size.
        let result = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                wide(key).as_ptr(),
                wide(name).as_ptr(),
                kind,
                std::ptr::null_mut(),
                data.as_mut_ptr().cast(),
                &mut size,
            )
        };
        data.truncate(size as usize);
        if result == 0 { Ok(data) } else { Err(result) }
    }

    #[test]
    fn app_list_entry_round_trips() {
        let key = format!(r"Software\snout-teste-{}", std::process::id());
        let folder = Path::new(r"C:\Program Files\Snout");
        add_entry(HKEY_CURRENT_USER, &key, folder, 1025).unwrap();
        let text = |name| {
            let units: Vec<u16> = read(&key, name, RRF_RT_REG_SZ)
                .unwrap()
                .chunks(2)
                .map(|b| u16::from_le_bytes([b[0], b[1]]))
                .collect();
            String::from_utf16(&units).unwrap()
        };
        // The quotes matter: the path has a space.
        assert_eq!(
            text("UninstallString"),
            "\"C:\\Program Files\\Snout\\snout.exe\" --uninstall\0"
        );
        assert_eq!(text("DisplayName"), "Snout\0");
        assert_eq!(
            read(&key, "EstimatedSize", RRF_RT_ANY),
            Ok(vec![2, 0, 0, 0])
        );
        remove_entry(HKEY_CURRENT_USER, &key).unwrap();
        assert_eq!(
            read(&key, "DisplayName", RRF_RT_ANY),
            Err(ERROR_FILE_NOT_FOUND)
        );
        // Removing what doesn't exist is not an error: the uninstall may have stopped halfway the first time.
        remove_entry(HKEY_CURRENT_USER, &key).unwrap();
    }

    #[test]
    fn error_code_survives_the_step_name() {
        let error = during("could not write snout.exe")(io::Error::from_raw_os_error(112));
        assert_eq!(code(&error), 112);
        assert!(error.to_string().starts_with("could not write snout.exe: "));
        assert_eq!(code(&io::Error::from_raw_os_error(5)), 5);
        assert_eq!(code(&io::Error::other("sem código")), 1);
    }
}
