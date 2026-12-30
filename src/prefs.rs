//! The preferences that are a single number, each with its own value in the user's registry.
//!
//! The `Window` value, which keeps the window's size and columns, has its fields in fixed positions, and an old version refuses one that grew. Kept separate, a version that does not know a preference passes by it without seeing, and the one that knows it finds everything in place.

use crate::pipe::wide;
use crate::setup::{LIST_WINDOW, WINDOW};
use std::io;
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, HWND};
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_DWORD, RRF_RT_REG_DWORD, RegDeleteKeyValueW, RegGetValueW,
    RegSetKeyValueW,
};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GetWindowThreadProcessId, PostMessageW, SendMessageW, WM_APP,
};

/// A preference changed, in this window or another.
pub const RELOAD: u32 = WM_APP + 30;

/// `None` if no one has changed it, or if what is there is not a number.
pub fn number(key: &str, name: &str) -> Option<u32> {
    let (mut value, mut size) = (0u32, 4);
    // SAFETY: the texts end in zero and the destination has the four bytes passed.
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(key).as_ptr(),
            wide(name).as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&raw mut value).cast(),
            &mut size,
        )
    };
    (result == 0).then_some(value)
}

/// Keeps the number or, without one, goes back to Snout's factory default.
pub fn keep(key: &str, name: &str, value: Option<u32>) -> io::Result<()> {
    let data = value.map(u32::to_le_bytes);
    write(key, name, REG_DWORD, data.as_ref().map(|d| &d[..]))
}

/// Writes a value to the user's registry or, without data, deletes it.
pub fn write(key: &str, name: &str, kind: u32, data: Option<&[u8]>) -> io::Result<()> {
    let (key, name) = (wide(key), wide(name));
    // SAFETY: the texts end in zero and the data has the size passed.
    let result = unsafe {
        match data {
            Some(data) => RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                kind,
                data.as_ptr().cast(),
                data.len() as u32,
            ),
            None => RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()),
        }
    };
    match result {
        0 => Ok(()),
        ERROR_FILE_NOT_FOUND if data.is_none() => Ok(()),
        result => Err(io::Error::from_raw_os_error(result as i32)),
    }
}

/// Tells all open windows that a preference changed. The one on this thread already knows before the call returns.
pub fn announce() {
    tell_all(RELOAD);
}

/// Sends a message without data to all open windows, also to those of the saved lists, which belong to other processes.
pub fn tell_all(message: u32) {
    for class in [WINDOW, LIST_WINDOW] {
        let mut window: HWND = std::ptr::null_mut();
        loop {
            // SAFETY: the class is constant, the null previous window means starting from the beginning, and the message takes no address.
            unsafe {
                window = FindWindowExW(std::ptr::null_mut(), window, class, std::ptr::null());
                if window.is_null() {
                    break;
                }
                if GetWindowThreadProcessId(window, std::ptr::null_mut()) == GetCurrentThreadId() {
                    SendMessageW(window, message, 0, 0);
                } else {
                    PostMessageW(window, message, 0, 0);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
    use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::Registry::{REG_SZ, RegDeleteTreeW};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassExW, UnregisterClassW,
        WNDCLASSEXW, WS_POPUP,
    };

    /// A number no version of Snout uses, because a window of the user's receives it too.
    const NOTHING: u32 = WM_APP + 999;
    static HEARD: AtomicU32 = AtomicU32::new(0);

    unsafe extern "system" fn hear(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        if message == NOTHING {
            HEARD.fetch_add(1, Relaxed);
        }
        // SAFETY: the message is the one Windows delivered.
        unsafe { DefWindowProcW(window, message, w, l) }
    }

    #[test]
    fn message_reaches_search_windows_and_list_windows() {
        for class in [WINDOW, LIST_WINDOW] {
            let new = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(hear),
                lpszClassName: class,
                ..Default::default()
            };
            let none = std::ptr::null_mut();
            HEARD.store(0, Relaxed);
            // SAFETY: the class and the window belong to this test, which destroys them at the end, and the window never even appears.
            unsafe {
                RegisterClassExW(&new);
                let window = CreateWindowExW(
                    0,
                    class,
                    std::ptr::null(),
                    WS_POPUP,
                    0,
                    0,
                    0,
                    0,
                    none,
                    none,
                    none,
                    std::ptr::null(),
                );
                tell_all(NOTHING);
                DestroyWindow(window);
                UnregisterClassW(class, none);
            }
            assert_eq!(HEARD.load(Relaxed), 1);
        }
    }

    #[test]
    fn number_round_trips_and_goes_away_at_the_factory_default() {
        let key = format!(r"Software\snout-teste-numero-{}", std::process::id());
        assert_eq!(number(&key, "Um"), None);
        // Removing what was never there is not an error.
        keep(&key, "Um", None).unwrap();
        keep(&key, "Um", Some(7)).unwrap();
        keep(&key, "Dois", Some(u32::MAX)).unwrap();
        assert_eq!(number(&key, "Um"), Some(7));
        assert_eq!(number(&key, "Dois"), Some(u32::MAX));
        keep(&key, "Um", None).unwrap();
        assert_eq!(number(&key, "Um"), None);
        // A text in place of the number is from another program, and does not count.
        write(&key, "Um", REG_SZ, Some(&[b'7', 0, 0, 0])).unwrap();
        assert_eq!(number(&key, "Um"), None);
        // SAFETY: the name ends in zero and the key belongs to this test alone.
        unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(&key).as_ptr()) };
    }
}
