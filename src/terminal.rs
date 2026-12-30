//! `snout-cli` within reach of any terminal, without typing the whole path.
//!
//! It is Snout's folder in the list where the terminal looks for programs. Only in the list of the account of whoever turned it on, because the other one belongs to the whole computer.

use crate::pipe::wide;
use crate::prefs;
use crate::setup::SETTINGS;
use std::io;
use std::path::Path;
use windows_sys::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_EXPAND_SZ, REG_SZ, RRF_NOEXPAND, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ,
    RegGetValueW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
};
use windows_sys::core::w;

/// A test version doesn't touch anyone's list.
const IS_TEST: bool = cfg!(debug_assertions) && option_env!("SNOUT_KEY").is_some();
/// Where Windows keeps the user's environment variables.
const ENVIRONMENT: &str = if IS_TEST {
    r"Software\Snout-teste-explorer"
} else {
    "Environment"
};
const LIST: &str = "Path";
/// The folder we added, so only that one is removed. It stays empty when the user had already added the same one on their own.
const OURS: &str = "InPath";
/// `cmd` doesn't understand a list of folders longer than this, and one where ours no longer fits stays as it is.
const LONGEST: usize = 8191;

fn is_same(part: &str, folder: &str) -> bool {
    let part = part.trim().trim_matches('"').trim_end_matches('\\');
    part.eq_ignore_ascii_case(folder)
}

fn has(all: &str, folder: &str) -> bool {
    all.split(';').any(|part| is_same(part, folder))
}

/// The list of folders with this one at the end, or without it. The others stay exactly as they were. `None` if there is nothing to change.
fn path_with(all: &str, folder: &str, is_in: bool) -> Option<String> {
    if has(all, folder) == is_in {
        return None;
    }
    if !is_in {
        let mut parts: Vec<&str> = all.split(';').collect();
        // Only one: if there is another equal one, it was the user who added it.
        let at = parts.iter().rposition(|part| is_same(part, folder))?;
        parts.remove(at);
        return Some(parts.join(";"));
    }
    let between = if all.is_empty() || all.ends_with(';') {
        ""
    } else {
        ";"
    };
    Some(format!("{all}{between}{folder}")).filter(|all| all.len() <= LONGEST)
}

/// A registry text and its type, with the `%USERPROFILE%` not yet replaced. `None` if it doesn't exist.
fn read(key: &str, name: &str) -> io::Result<Option<(String, u32)>> {
    let (key, name) = (wide(key), wide(name));
    let (mut kind, mut size) = (0, 0);
    let flags = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND;
    let mut get = |to: *mut std::ffi::c_void, size: &mut u32| {
        // SAFETY: the texts end in zero and `to` is null or has the stated size.
        unsafe {
            let (key, name) = (key.as_ptr(), name.as_ptr());
            RegGetValueW(HKEY_CURRENT_USER, key, name, flags, &mut kind, to, size)
        }
    };
    let mut units = Vec::new();
    let mut result = get(std::ptr::null_mut(), &mut size);
    if result == 0 {
        units.resize(size.div_ceil(2) as usize, 0u16);
        size = units.len() as u32 * 2;
        result = get(units.as_mut_ptr().cast(), &mut size);
    }
    match result {
        0 => {}
        ERROR_FILE_NOT_FOUND => return Ok(None),
        result => return Err(io::Error::from_raw_os_error(result as i32)),
    }
    units.truncate(size as usize / 2);
    let end = units.iter().position(|unit| *unit == 0);
    units.truncate(end.unwrap_or(units.len()));
    let text = String::from_utf16(&units).map_err(|_| io::ErrorKind::InvalidData)?;
    Ok(Some((text, kind)))
}

fn write(key: &str, name: &str, kind: u32, text: &str) -> io::Result<()> {
    let data = wide(text).into_iter().flat_map(u16::to_le_bytes);
    prefs::write(key, name, kind, Some(&data.collect::<Vec<_>>()))
}

/// Puts the folder in the list or takes it out. Returns whether it changed.
///
/// The value goes back with the same type and with the variables not replaced. One that can't be read whole stays as it is, because everything typed in a terminal depends on it.
fn change(environment: &str, folder: &str, is_in: bool) -> io::Result<bool> {
    // Many accounts don't even have the list, and the type Windows creates is this one.
    let (all, kind) = read(environment, LIST)?.unwrap_or((String::new(), REG_EXPAND_SZ));
    match path_with(&all, folder, is_in) {
        None if is_in && !has(&all, folder) => Err(io::ErrorKind::StorageFull.into()),
        None => Ok(false),
        Some(new) if new.is_empty() => prefs::write(environment, LIST, kind, None).map(|()| true),
        Some(new) => write(environment, LIST, kind, &new).map(|()| true),
    }
}

fn is_put(settings: &str, environment: &str, here: &str) -> bool {
    let Ok(Some((ours, _))) = read(settings, OURS) else {
        return false;
    };
    let folder = if ours.is_empty() { here } else { &ours };
    let all = read(environment, LIST).ok().flatten();
    all.is_some_and(|(all, _)| has(&all, folder))
}

/// Returns whether the list changed.
fn put(settings: &str, environment: &str, folder: &str) -> io::Result<bool> {
    // An earlier mark may be of a folder where Snout no longer is.
    let old = take(settings, environment)?;
    let has_changed = change(environment, folder, true)?;
    let ours = if has_changed { folder } else { "" };
    let done = write(settings, OURS, REG_SZ, ours);
    if done.is_err() && has_changed {
        // Without the mark there would be no way to remove it later.
        _ = change(environment, folder, false);
    }
    done.map(|()| old || has_changed)
}

fn take(settings: &str, environment: &str) -> io::Result<bool> {
    let ours = read(settings, OURS)?.map(|(ours, _)| ours);
    let has_changed = match ours.as_deref() {
        None | Some("") => false,
        Some(folder) => change(environment, folder, false)?,
    };
    prefs::write(settings, OURS, REG_SZ, None)?;
    Ok(has_changed)
}

/// Tells Explorer that the variables changed, so the next terminal already starts with them.
fn announce() {
    let mut answer = 0;
    // SAFETY: the text is constant, and a window that doesn't respond doesn't hold the call past the time limit.
    unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            0,
            w!("Environment") as isize,
            SMTO_ABORTIFHUNG,
            2000,
            &mut answer,
        );
    }
}

fn here() -> io::Result<String> {
    let program = std::env::current_exe()?;
    let folder = program.parent().and_then(Path::to_str);
    folder
        .map(str::to_owned)
        .ok_or(io::ErrorKind::InvalidFilename.into())
}

/// Whether Snout is in this user's list because they turned this on.
pub fn is_on() -> bool {
    here().is_ok_and(|here| is_put(SETTINGS, ENVIRONMENT, &here))
}

pub fn turn(is_on: bool) -> io::Result<()> {
    let has_changed = if is_on {
        put(SETTINGS, ENVIRONMENT, &here()?)?
    } else {
        take(SETTINGS, ENVIRONMENT)?
    };
    if has_changed && !IS_TEST {
        // Each window of the computer answers in its own turn, and ours can't stay frozen meanwhile.
        std::thread::spawn(announce);
    }
    Ok(())
}

/// Removes the folder on uninstall, because it stops existing.
pub(crate) fn forget() {
    if take(SETTINGS, ENVIRONMENT).is_ok_and(|has_changed| has_changed) && !IS_TEST {
        announce();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Registry::{REG_BINARY, RegDeleteTreeW};

    const HERE: &str = r"C:\Program Files\Snout";

    /// The preferences and variables of a user who doesn't exist.
    struct Person(String);

    impl Person {
        fn new(what: &str) -> Self {
            Self(format!(
                r"Software\snout-teste-{what}-{}",
                std::process::id()
            ))
        }

        fn list(&self) -> Option<(String, u32)> {
            read(&self.0, LIST).unwrap()
        }

        fn write(&self, kind: u32, all: &str) {
            write(&self.0, LIST, kind, all).unwrap();
        }

        fn put(&self) -> bool {
            put(&self.0, &self.0, HERE).unwrap()
        }

        fn take(&self) -> bool {
            take(&self.0, &self.0).unwrap()
        }

        fn is_on(&self) -> bool {
            is_put(&self.0, &self.0, HERE)
        }
    }

    impl Drop for Person {
        fn drop(&mut self) {
            // SAFETY: the name ends in zero and the key belongs only to this test.
            unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(&self.0).as_ptr()) };
        }
    }

    #[test]
    fn snout_folder_joins_terminal_list_without_touching_others() {
        let with = |all: &str| path_with(all, HERE, true);
        let without = |all: &str| path_with(all, HERE, false);
        let windows = r"%SystemRoot%;;C:\a b\;";
        assert_eq!(with(windows), Some(format!("{windows}{HERE}")));
        assert_eq!(with(r"C:\a").unwrap(), format!(r"C:\a;{HERE}"));
        assert_eq!(with("").unwrap(), HERE);
        for there in [HERE, r#"C:\a;"c:\program files\SNOUT\""#] {
            assert_eq!(with(there), None, "{there}");
        }
        assert_eq!(
            without(&with(windows).unwrap()).unwrap(),
            r"%SystemRoot%;;C:\a b\"
        );
        assert_eq!(without(&format!(r"{HERE}\;C:\b")).unwrap(), r"C:\b");
        // A folder that only starts the same belongs to another program.
        assert_eq!(without(r"C:\Program Files\Snout2;C:\a"), None);
        assert_eq!(with(&"x".repeat(LONGEST)), None);
    }

    #[test]
    fn terminal_list_keeps_the_type_and_the_variables() {
        for kind in [REG_EXPAND_SZ, REG_SZ] {
            let person = Person::new("caminho");
            let old = r"%USERPROFILE%\bin;C:\São João";
            person.write(kind, old);
            assert!(!person.is_on());
            // Turning it on again neither adds another one nor loses the mark.
            for _ in 0..2 {
                person.put();
                assert_eq!(person.list(), Some((format!("{old};{HERE}"), kind)));
                assert!(person.is_on());
            }
            assert!(person.take());
            assert!(!person.take());
            assert_eq!(person.list(), Some((old.to_owned(), kind)));
            assert!(!person.is_on());
        }
    }

    #[test]
    fn account_without_a_list_gets_one_and_goes_back() {
        let person = Person::new("sem-caminho");
        assert!(person.put());
        assert_eq!(person.list(), Some((HERE.to_owned(), REG_EXPAND_SZ)));
        assert!(person.take());
        assert_eq!(person.list(), None);
    }

    #[test]
    fn only_what_snout_added_is_removed() {
        let person = Person::new("caminho-dela");
        let hers = format!(r"C:\a;{HERE}\");
        person.write(REG_SZ, &hers);
        assert!(
            !person.is_on(),
            "the folder is there, but nobody turned this on"
        );
        assert!(!person.put());
        assert!(person.is_on());
        assert!(!person.take());
        assert_eq!(person.list().unwrap().0, hers);
        // The one they add after ours stays too.
        person.write(REG_SZ, r"C:\a");
        person.put();
        person.write(REG_SZ, &format!(r"C:\a;{HERE};{HERE}"));
        assert!(person.take());
        assert_eq!(person.list().unwrap().0, format!(r"C:\a;{HERE}"));
        // If they remove ours themselves, the option shows as off.
        person.write(REG_SZ, r"C:\a");
        person.put();
        person.write(REG_SZ, r"C:\a");
        assert!(!person.is_on());
        assert!(!person.take());
    }

    #[test]
    fn moved_snout_does_not_leave_the_old_folder_behind() {
        let person = Person::new("caminho-antigo");
        put(&person.0, &person.0, r"C:\velho").unwrap();
        assert!(person.put());
        assert_eq!(person.list().unwrap().0, HERE);
    }

    #[test]
    fn list_that_cannot_be_read_or_filled_stays_as_is() {
        let person = Person::new("caminho-estragado");
        prefs::write(&person.0, LIST, REG_BINARY, Some(b"abc")).unwrap();
        assert!(put(&person.0, &person.0, HERE).is_err());
        assert!(!person.is_on());
        let full = "x".repeat(LONGEST);
        person.write(REG_SZ, &full);
        assert!(put(&person.0, &person.0, HERE).is_err());
        assert_eq!(person.list().unwrap().0, full);
        assert!(!person.is_on());
    }
}
