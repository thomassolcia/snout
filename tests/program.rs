//! Checks the already compiled programs. The icon and the version info are put together byte by byte in build.rs, and a mistake there doesn't break the build: Windows just stops showing them.

#![cfg(windows)]

use snout::hotkey::{self, Flaw, HotKey};
use snout::pipe::wide;
#[cfg(debug_assertions)]
use std::io::Write;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::process::Command;
#[cfg(debug_assertions)]
use std::process::Stdio;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{GENERIC_ALL, HWND, WAIT_OBJECT_0};
use windows_sys::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows_sys::Win32::System::StationsAndDesktops::{CreateDesktopW, SetThreadDesktop};
use windows_sys::Win32::System::Threading::{
    CreateProcessW, GetExitCodeProcess, PROCESS_INFORMATION, STARTUPINFOW, WaitForSingleObject,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_F23;
use windows_sys::Win32::UI::Shell::ExtractIconExW;
#[cfg(debug_assertions)]
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, MSG, PM_REMOVE, PeekMessageW, WM_APP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GetWindowThreadProcessId, HWND_MESSAGE, PostMessageW, WM_CLOSE,
};

const PROGRAMS: [(&str, &str); 3] = [
    (env!("CARGO_BIN_EXE_snout"), "Snout"),
    (env!("CARGO_BIN_EXE_snout-service"), "Snout search service"),
    (env!("CARGO_BIN_EXE_snout-cli"), "Snout command line"),
];

#[test]
fn programs_have_an_icon() {
    for (path, _) in PROGRAMS {
        // SAFETY: the path ends in zero, and with index -1 the call only counts the icons.
        let count = unsafe {
            ExtractIconExW(
                wide(path).as_ptr(),
                -1,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
            )
        };
        assert_eq!(count, 1, "{path}");
    }
}

/// The libraries Windows loads before the program starts, taken from the file itself.
fn libraries(path: &str) -> Vec<String> {
    let raw = std::fs::read(path).unwrap();
    let long = |at: usize| u32::from_le_bytes(raw[at..at + 4].try_into().unwrap()) as usize;
    let word = |at: usize| u16::from_le_bytes([raw[at], raw[at + 1]]) as usize;
    let head = long(0x3C) + 24;
    let sections = head + word(head - 4);
    // An address in memory and its place in the file.
    let place = |address: usize| {
        let all = (0..word(head - 18)).map(|at| sections + at * 40);
        let mut all =
            all.filter(|at| (long(at + 12)..long(at + 12) + long(at + 16)).contains(&address));
        let at = all.next().unwrap();
        address - long(at + 12) + long(at + 20)
    };
    // The second table of the 64-bit program is the imports one, and the name is the fourth number of each.
    let table = place(long(head + 120));
    let names = (0..)
        .map(|at| long(table + at * 20 + 12))
        .take_while(|name| *name > 0);
    let name = |address| {
        let text = raw[place(address)..].split(|b| *b == 0).next().unwrap();
        String::from_utf8(text.to_vec()).unwrap().to_lowercase()
    };
    names.map(name).collect()
}

/// Each one takes up everyone's window, and these only serve whoever uses certain features.
#[test]
fn window_opens_without_the_libraries_of_rare_features() {
    let all = libraries(PROGRAMS[0].0);
    assert!(all.iter().any(|name| name == "user32.dll"), "{all:?}");
    for late in ["bcrypt.dll", "query.dll", "ws2_32.dll"] {
        assert!(!all.iter().any(|name| name == late), "{late}: {all:?}");
    }
}

/// The invisible window of this process, through which it is closed. Whoever runs the tests may have their own Snout waiting for the key.
fn waiter_of(process: u32) -> Option<HWND> {
    let mut window = std::ptr::null_mut();
    loop {
        // SAFETY: the class ends in zero, and a null previous window means start from the beginning.
        unsafe {
            window = FindWindowExW(
                HWND_MESSAGE,
                window,
                wide("snout_key").as_ptr(),
                std::ptr::null(),
            );
            let mut owner = 0;
            GetWindowThreadProcessId(window, &mut owner);
            if window.is_null() || owner == process {
                return (!window.is_null()).then_some(window);
            }
        }
    }
}

#[test]
fn key_waiter_keeps_the_key_until_closed() {
    // Ctrl+Alt+Shift+F23, which almost no keyboard has.
    let key = HotKey {
        ctrl: true,
        alt: true,
        shift: true,
        key: VK_F23,
    };
    assert_eq!(key.check(), Ok(()));
    let open = |code: u32| {
        Command::new(PROGRAMS[0].0)
            .args([hotkey::ARGUMENT, &code.to_string()])
            .spawn()
            .unwrap()
    };
    let mut first = open(key.code());
    let start = Instant::now();
    let window = loop {
        if let Some(window) = waiter_of(first.id()) {
            break window;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "it did not wait");
        std::thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(key.check(), Err(Flaw::Taken));
    // A second process with the same key, or with one that won't do, doesn't stick around.
    assert!(!open(key.code()).wait().unwrap().success());
    assert!(!open(0).wait().unwrap().success());
    // SAFETY: the window belongs to the process this test opened.
    unsafe { PostMessageW(window, WM_CLOSE, 0, 0) };
    assert!(first.wait().unwrap().success());
    assert_eq!(key.check(), Ok(()));
}

/// Opens the program on a desktop nobody sees, so the icon doesn't show up in the tray of whoever runs the tests, and looks there for the waiter's window.
fn on_hidden_desktop(job: impl FnOnce(&dyn Fn(&str) -> OwnedHandle) + Send + 'static) {
    let run = move || {
        let name = wide(&format!("snout-teste-{}", std::process::id()));
        // SAFETY: the texts end in zero and the structures have the stated size. The desktop belongs to this thread until it ends, and disappears with the last one using it.
        unsafe {
            let none = std::ptr::null();
            let desktop = CreateDesktopW(
                name.as_ptr(),
                none,
                none.cast(),
                0,
                GENERIC_ALL,
                none.cast(),
            );
            assert!(!desktop.is_null());
            assert_ne!(SetThreadDesktop(desktop), 0);
            job(&|arguments: &str| {
                let mut line = wide(&format!("\"{}\" {arguments}", PROGRAMS[0].0));
                let mut place = name.clone();
                let setup = STARTUPINFOW {
                    cb: size_of::<STARTUPINFOW>() as u32,
                    lpDesktop: place.as_mut_ptr(),
                    ..Default::default()
                };
                let mut out = PROCESS_INFORMATION::default();
                let (line, none) = (line.as_mut_ptr(), std::ptr::null());
                let ok = CreateProcessW(
                    none,
                    line,
                    none.cast(),
                    none.cast(),
                    0,
                    0,
                    none.cast(),
                    none,
                    &setup,
                    &mut out,
                );
                assert_ne!(ok, 0);
                drop(OwnedHandle::from_raw_handle(out.hThread));
                OwnedHandle::from_raw_handle(out.hProcess)
            });
        }
    };
    std::thread::spawn(run).join().unwrap();
}

/// With which number the process ended, or `None` if it didn't end within ten seconds.
fn end_of(process: &OwnedHandle) -> Option<u32> {
    let mut code = 0;
    // SAFETY: the process is ours, and the number is only filled.
    unsafe {
        let ended = WaitForSingleObject(process.as_raw_handle(), 10_000) == WAIT_OBJECT_0;
        GetExitCodeProcess(process.as_raw_handle(), &mut code);
        ended.then_some(code)
    }
}

#[test]
fn tray_icon_has_one_owner_and_ignores_the_shortcut() {
    on_hidden_desktop(|open| {
        let first = open("--key 0 --icon");
        let start = Instant::now();
        while !hotkey::has_icon() {
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "it did not stay there"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        // It is there only for the icon, and the options screen can't say there is a shortcut in effect.
        assert!(hotkey::is_there() && !hotkey::is_waiting());
        assert_eq!(end_of(&open("--key 0 --icon")), Some(1));
        hotkey::stop();
        assert_eq!(end_of(&first), Some(0));
        assert!(!hotkey::is_there());
    });
}

/// The window's request, the separate process and the notice back. Only in the development version can the desktop be swapped for another folder, and that of whoever runs the tests can't fill up with shortcuts.
#[cfg(debug_assertions)]
#[test]
fn shortcuts_come_from_separate_process_window_told() {
    const LINK: &str = "3";
    const LINKED: u32 = WM_APP + 5;
    let folder = std::env::temp_dir().join(format!("snout-mesa-{}", std::process::id()));
    _ = std::fs::remove_dir_all(&folder);
    let desktop = folder.join("mesa");
    std::fs::create_dir_all(&desktop).unwrap();
    let mut data = Vec::new();
    for name in ["ação.txt", "sumiu.txt", "outro.txt"] {
        let path = folder.join(name);
        if name != "sumiu.txt" {
            std::fs::write(&path, b"").unwrap();
        }
        let units = wide(path.to_str().unwrap());
        data.extend(units.iter().flat_map(|u| u.to_le_bytes()));
    }
    let none = std::ptr::null_mut();
    // SAFETY: a window that only receives messages, created and destroyed on this thread.
    let window = unsafe {
        let (class, name) = (wide("STATIC"), std::ptr::null());
        CreateWindowExW(
            0,
            class.as_ptr(),
            name,
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            none,
            none,
            std::ptr::null(),
        )
    };
    let reply = (window as isize).to_string();
    let ask = |data: &[u8]| {
        let mut child = Command::new(PROGRAMS[0].0)
            .args(["--folder", LINK, "3", &reply, &reply])
            .env("SNOUT_DESKTOP", &desktop)
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(data).unwrap();
        let is_good = child.wait().unwrap().success();
        let mut message = MSG::default();
        // SAFETY: the structure is only filled.
        let came = unsafe { PeekMessageW(&mut message, window, LINKED, LINKED, PM_REMOVE) };
        (is_good, (came != 0).then_some(message.wParam))
    };
    assert_eq!(ask(&data), (true, Some(2)));
    let made = std::fs::read_dir(&desktop).unwrap();
    let made: Vec<_> = made.map(|entry| entry.unwrap().path()).collect();
    assert_eq!(made.len(), 2, "{made:?}");
    assert!(made.iter().all(|p| p.extension().unwrap() == "lnk"));
    // With nobody to receive a shortcut, the window can't say it was created.
    let gone = wide(folder.join("sumiu.txt").to_str().unwrap());
    let gone: Vec<u8> = gone.iter().flat_map(|u| u.to_le_bytes()).collect();
    assert_eq!(ask(&gone), (false, None));
    // SAFETY: the window belongs to this test.
    unsafe { DestroyWindow(window) };
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn programs_have_version_info_with_name_and_version() {
    let read = |path: &str, name: &str| {
        let path = wide(path);
        let name = wide(&format!(r"\StringFileInfo\040904B0\{name}"));
        let (mut value, mut len) = (std::ptr::null_mut(), 0);
        // SAFETY: the texts end in zero, the buffer has the requested size and `value` points inside it.
        unsafe {
            let size = GetFileVersionInfoSizeW(path.as_ptr(), std::ptr::null_mut());
            let mut data = vec![0_u8; size as usize];
            assert_ne!(
                GetFileVersionInfoW(path.as_ptr(), 0, size, data.as_mut_ptr().cast()),
                0
            );
            assert_ne!(
                VerQueryValueW(data.as_ptr().cast(), name.as_ptr(), &mut value, &mut len),
                0
            );
            let units = std::slice::from_raw_parts(value.cast::<u16>(), len as usize - 1);
            String::from_utf16(units).unwrap()
        }
    };
    for (path, title) in PROGRAMS {
        assert_eq!(read(path, "FileDescription"), title);
        assert_eq!(read(path, "ProductVersion"), env!("CARGO_PKG_VERSION"));
    }
}

/// The page of a PDF is drawn by a separate process, which receives the path on its input and returns the image on its output.
#[test]
fn program_draws_a_pdf_page_and_ends() {
    use std::io::Write;
    use std::process::Stdio;
    let run = |path: &str, words: [&str; 4]| {
        let mut child = Command::new(PROGRAMS[0].0)
            .args(words)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let units: Vec<u8> = path.encode_utf16().flat_map(u16::to_le_bytes).collect();
        child.stdin.take().unwrap().write_all(&units).unwrap();
        child.wait_with_output().unwrap()
    };
    let sample = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/two-pages.pdf").replace('/', "\\");
    let done = run(&sample, ["--page", "1", "80", "80"]);
    assert!(done.status.success());
    // The position, the total and then a 40 by 80 BMP.
    let number = |at: usize| u32::from_le_bytes(done.stdout[at..at + 4].try_into().unwrap());
    assert_eq!((number(0), number(4)), (1, 2));
    assert_eq!(&done.stdout[8..10], b"BM");
    assert_eq!((number(26), number(30) as i32), (40, 80));
    let gone = run(r"C:\não existe.pdf", ["--page", "0", "80", "80"]);
    assert!(!gone.status.success() && gone.stdout.is_empty());
}

/// What the program opens inherits the silence from it: a reader that can't start ends with an error instead of putting a Windows warning in front of the user.
#[test]
fn windows_errors_do_not_become_on_screen_warnings() {
    use std::os::windows::io::AsRawHandle;
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::System::Threading::CREATE_DEFAULT_ERROR_MODE;
    #[link(name = "ntdll", kind = "raw-dylib")]
    unsafe extern "system" {
        fn NtQueryInformationProcess(
            process: *mut std::ffi::c_void,
            what: i32,
            out: *mut u32,
            size: u32,
            used: *mut u32,
        ) -> i32;
    }
    // ProcessDefaultHardErrorMode, where the first bit set means show the warnings.
    const MODE: i32 = 12;
    // Whoever runs the tests may already have turned the warnings off, and the program can't depend on that. As a sieve, it sits waiting for input.
    let mut child = Command::new(PROGRAMS[0].0)
        .arg(snout::sieve::SIEVE)
        .stdin(std::process::Stdio::piped())
        .creation_flags(CREATE_DEFAULT_ERROR_MODE)
        .spawn()
        .unwrap();
    let start = Instant::now();
    loop {
        let mut mode = u32::MAX;
        // SAFETY: the process belongs to this test, and the number has the stated size.
        let status = unsafe {
            let process = child.as_raw_handle();
            NtQueryInformationProcess(process, MODE, &mut mode, 4, std::ptr::null_mut())
        };
        assert_eq!(status, 0);
        if mode & 1 == 0 {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "mode {mode}");
        std::thread::sleep(Duration::from_millis(5));
    }
    drop(child.stdin.take());
    child.wait().unwrap();
}
