//! The "Pesquisar aqui com o Snout" line in the right-click menu of Explorer folders.
//!
//! It is just a registry entry in the user's account, which Explorer reads when building the menu. Nothing of Snout stays loaded inside it, so whoever doesn't use it doesn't pay for it and whoever does doesn't either.

use crate::pipe::wide;
use crate::text::text;
use std::io;
use std::path::Path;
use windows_sys::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteTreeW, RegGetValueW, RegSetKeyValueW,
};

/// A test version does not touch anyone's Explorer.
const CLASSES: &str = match option_env!("SNOUT_KEY") {
    Some(_) if cfg!(debug_assertions) => r"Software\Snout-teste-explorer",
    _ => r"Software\Classes",
};
/// A folder, the empty space inside an open folder and a disk.
const PLACES: [&str; 3] = [
    r"Directory\shell\Snout",
    r"Directory\Background\shell\Snout",
    r"Drive\shell\Snout",
];

fn check(result: u32) -> io::Result<()> {
    match result {
        0 => Ok(()),
        result => Err(io::Error::from_raw_os_error(result as i32)),
    }
}

fn set(key: &str, name: &str, value: &str) -> io::Result<()> {
    let (key, name, value) = (wide(key), wide(name), wide(value));
    // SAFETY: the texts end in zero and the data has the size given.
    check(unsafe {
        let size = value.len() as u32 * 2;
        let (key, name, value) = (key.as_ptr(), name.as_ptr(), value.as_ptr());
        RegSetKeyValueW(HKEY_CURRENT_USER, key, name, REG_SZ, value.cast(), size)
    })
}

fn remove(classes: &str) -> io::Result<()> {
    let mut result = Ok(());
    for place in PLACES {
        let key = wide(&format!(r"{classes}\{place}"));
        // SAFETY: the name ends in zero.
        match unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, key.as_ptr()) } {
            ERROR_FILE_NOT_FOUND => {}
            // One that doesn't go does not hold back the others.
            code => result = result.and(check(code)),
        }
    }
    result
}

fn put(classes: &str, program: &Path) -> io::Result<()> {
    let program = program.display();
    for place in PLACES {
        let key = format!(r"{classes}\{place}");
        set(&key, "MUIVerb", text().explorer_line)?;
        set(&key, "Icon", &format!("\"{program}\""))?;
        // The `%V` is the folder in all three places. In the empty space the `%1` does not exist.
        let line = format!("\"{program}\" -path \"%V\"");
        set(&format!(r"{key}\command"), "", &line)?;
    }
    Ok(())
}

fn has(classes: &str) -> bool {
    PLACES.iter().any(|place| {
        let key = wide(&format!(r"{classes}\{place}\command"));
        // SAFETY: the name ends in zero, and the call without a destination only says whether the value exists.
        let result = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                std::ptr::null(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        result == 0
    })
}

/// Whether the line is in the menu of this user.
pub fn is_on() -> bool {
    has(CLASSES)
}

/// Puts the line in the menu or removes it. If it can't be put in all the places, it stays in none.
pub fn turn(is_on: bool) -> io::Result<()> {
    if !is_on {
        return remove(CLASSES);
    }
    let done = put(CLASSES, &std::env::current_exe()?);
    if done.is_err() {
        _ = remove(CLASSES);
    }
    done
}

/// Removes the line on uninstall, because the program it opens ceases to exist. That of a Snout in another folder would not work anymore either, since there is only one service.
pub(crate) fn forget() -> io::Result<()> {
    remove(CLASSES)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command;

    fn read(key: &str, name: &str) -> String {
        let (key, name) = (wide(key), wide(name));
        let (mut units, mut size) = ([0u16; 512], 1024);
        // SAFETY: the texts end in zero and the size given is that of the destination.
        check(unsafe {
            let to = units.as_mut_ptr().cast();
            let (key, name, any) = (key.as_ptr(), name.as_ptr(), std::ptr::null_mut());
            RegGetValueW(
                HKEY_CURRENT_USER,
                key,
                name,
                RRF_RT_REG_SZ,
                any,
                to,
                &mut size,
            )
        })
        .unwrap();
        String::from_utf16_lossy(&units[..size as usize / 2 - 1])
    }

    #[test]
    fn line_goes_in_the_three_places_and_leaves_others_alone() {
        let classes = format!(r"Software\snout-teste-explorer-{}", std::process::id());
        let program = Path::new(r"C:\Program Files\Snout\snout.exe");
        let other = format!(r"{classes}\Directory\shell\Outro\command");
        set(&other, "", "outro.exe").unwrap();
        assert!(!has(&classes));
        // Turning it on twice must not leave anything behind.
        for _ in 0..2 {
            put(&classes, program).unwrap();
            assert!(has(&classes));
        }
        for place in PLACES {
            let key = format!(r"{classes}\{place}");
            assert_eq!(read(&key, "MUIVerb"), text().explorer_line);
            assert_eq!(read(&key, "Icon"), r#""C:\Program Files\Snout\snout.exe""#);
        }
        remove(&classes).unwrap();
        assert!(!has(&classes));
        assert_eq!(read(&other, ""), "outro.exe");
        remove(&classes).unwrap();
        let key = wide(&classes);
        // SAFETY: the name ends in zero.
        check(unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, key.as_ptr()) }).unwrap();
    }

    #[test]
    fn explorer_folder_becomes_its_search() {
        let classes = format!(r"Software\snout-teste-linha-{}", std::process::id());
        put(&classes, Path::new(r"C:\Program Files\Snout\snout.exe")).unwrap();
        let line = read(&format!(r"{classes}\{}\command", PLACES[0]), "");
        let key = wide(&classes);
        // SAFETY: the name ends in zero.
        check(unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, key.as_ptr()) }).unwrap();
        // For a disk Explorer sends the backslash at the end, and it must not escape the quotes.
        for (folder, search) in [
            (r"C:\Meus dados", r#""C:\Meus dados\""#),
            (r"D:\", r#""D:\""#),
            (r"C:\a & b\-sort", r#""C:\a & b\-sort\""#),
            (r"\\servidor\fotos", r#""\\servidor\fotos\""#),
        ] {
            let wish = command::read(&line.replace("%V", folder)).unwrap();
            assert_eq!(wish.text, search);
            assert_eq!(
                wish,
                command::Wish {
                    text: search.into(),
                    ..Default::default()
                }
            );
        }
    }
}
