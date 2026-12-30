//! The large icons of the grid, taken straight from the file they are in.
//!
//! The shortest way would be to ask Explorer for the image, but it keeps inside the program every icon it makes, and never lets go. Scrolling through a folder of shortcuts was enough to make the window's memory six times larger.

use crate::image::{Icon, Image, Picture};
use snout::com::{Object, This, check};
use snout::fold::to_utf16;
use std::io;
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL, WIN32_FIND_DATAW,
};
use windows_sys::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows_sys::Win32::UI::Shell::{
    SHDefExtractIconW, SHFILEINFOW, SHGFI_ICONLOCATION, SHGFI_USEFILEATTRIBUTES,
    SHGSI_ICONLOCATION, SHGetFileInfoW, SHGetStockIconInfo, SHSTOCKICONINFO, SIID_DOCNOASSOC,
    SIID_FOLDER,
};
use windows_sys::core::{GUID, HRESULT};

const SHELL_LINK: GUID = GUID::from_u128(0x00021401_0000_0000_c000_000000000046);
const ISHELL_LINK: GUID = GUID::from_u128(0x000214f9_0000_0000_c000_000000000046);
const PERSIST_FILE: GUID = GUID::from_u128(0x0000010b_0000_0000_c000_000000000046);

/// Each of these brings its own drawing, instead of the type icon. `.url` files do too, but fetching it loads half of Internet Explorer and may even go to the network.
const WITH_OWN_ICON: [&[u8]; 5] = [b"exe", b"lnk", b"ico", b"cur", b"scr"];

/// The type icon. `ending` is the extension, without the dot.
pub fn of_type(ending: &[u8], is_dir: bool, side: i32) -> Option<Image> {
    let mut example = to_utf16(b"C:\\x");
    let attributes = if is_dir {
        FILE_ATTRIBUTE_DIRECTORY
    } else {
        if !ending.is_empty() {
            example.push(b'.' as u16);
            example.extend(to_utf16(ending));
        }
        FILE_ATTRIBUTE_NORMAL
    };
    example.push(0);
    let mut place = SHFILEINFOW::default();
    let size = size_of::<SHFILEINFOW>() as u32;
    let how = SHGFI_ICONLOCATION | SHGFI_USEFILEATTRIBUTES;
    // SAFETY: the example is zero-terminated and the structure has the size given.
    unsafe { SHGetFileInfoW(example.as_ptr(), attributes, &mut place, size, how) };
    // Some programs, such as the Store ones, draw the icon on the fly instead of saying which file it is in. Only Explorer knows how to make those, and they are few types.
    extract(&place.szDisplayName, place.iIcon, side)
        .or_else(|| Picture::icon_of(&example, side).ok().map(Image::Picture))
        .or_else(|| unknown(is_dir, side))
}

/// The Windows drawing for what it does not know. For a file without an extension, it sometimes answers that the icon is in no file at all, and from then on always answers that way, until the program closes.
fn unknown(is_dir: bool, side: i32) -> Option<Image> {
    let which = if is_dir { SIID_FOLDER } else { SIID_DOCNOASSOC };
    let mut place = SHSTOCKICONINFO {
        cbSize: size_of::<SHSTOCKICONINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: the structure has the size given. If the call fails, the path stays empty and nothing is taken from it.
    unsafe { SHGetStockIconInfo(which, SHGSI_ICONLOCATION, &mut place) };
    extract(&place.szPath, place.iIcon, side)
}

pub fn is_own(ending: &[u8]) -> bool {
    WITH_OWN_ICON.contains(&ending)
}

/// The drawing the file itself brings. `path` is zero-terminated.
pub fn of_file(path: &[u16], ending: &[u8], side: i32) -> Option<Image> {
    if ending == b"lnk" {
        return of_link(path, side).ok().flatten();
    }
    extract(path, 0, side)
}

/// Takes icon number `at` from `file`. The name is zero-terminated.
fn extract(file: &[u16], at: i32, side: i32) -> Option<Image> {
    if file.first().is_none_or(|unit| *unit == 0) || !file.contains(&0) {
        return None;
    }
    let (mut icon, none) = (std::ptr::null_mut(), std::ptr::null_mut());
    // SAFETY: the name is zero-terminated and the output is only written to.
    unsafe { SHDefExtractIconW(file.as_ptr(), at, 0, &mut icon, none, side as u32) };
    Icon::of(icon, side).map(Image::Icon)
}

/// A path with `%SystemRoot%` and the like already replaced.
fn expand(path: &[u16]) -> Vec<u16> {
    let mut out = vec![0; 1024];
    // SAFETY: the text is zero-terminated and the output has the size given.
    let len = unsafe { ExpandEnvironmentStringsW(path.as_ptr(), out.as_mut_ptr(), 1024) };
    if len == 0 || len > 1024 {
        out = path.to_vec();
    }
    out
}

/// The icon chosen for the shortcut, or that of its target.
fn of_link(path: &[u16], side: i32) -> io::Result<Option<Image>> {
    type Load = unsafe extern "system" fn(This, *const u16, u32) -> HRESULT;
    type GetIcon = unsafe extern "system" fn(This, *mut u16, i32, *mut i32) -> HRESULT;
    type GetPath =
        unsafe extern "system" fn(This, *mut u16, i32, *mut WIN32_FIND_DATAW, u32) -> HRESULT;
    const LEN: usize = 1024;
    let (mut place, mut target) = (vec![0u16; LEN], vec![0u16; LEN]);
    let (mut at, mut about) = (0, WIN32_FIND_DATAW::default());
    // SAFETY: the positions are those of IPersistFile (Load 5) in objidl.h and of IShellLinkW (GetPath 3, GetIconLocation 16) in shobjidl_core.h. The path is zero-terminated, and the outputs have the size given.
    unsafe {
        let link = Object::create(&SHELL_LINK, &ISHELL_LINK)?;
        let file = link.query(&PERSIST_FILE)?;
        let load: Load = file.method(5);
        check(load(file.raw(), path.as_ptr(), 0))?;
        let get_icon: GetIcon = link.method(16);
        check(get_icon(
            link.raw(),
            place.as_mut_ptr(),
            LEN as i32,
            &mut at,
        ))?;
        let get_path: GetPath = link.method(3);
        check(get_path(
            link.raw(),
            target.as_mut_ptr(),
            LEN as i32,
            &mut about,
            0,
        ))?;
    }
    let is_away = |path: &[u16]| path.starts_with(&[b'\\' as u16; 2]);
    let (place, target) = (expand(&place), expand(&target));
    // An icon on another computer would make the grid wait for the network, and would give that computer the user's name.
    if place[0] != 0 && !is_away(&place) {
        let icon = extract(&place, at, side);
        if icon.is_some() {
            return Ok(icon);
        }
    }
    let len = target.iter().position(|unit| *unit == 0).unwrap_or(0);
    let name = String::from_utf16_lossy(&target[..len]).to_ascii_lowercase();
    let ending = snout::kind::extension(name.as_bytes());
    if name.is_empty() {
        return Ok(None);
    }
    if about.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0 {
        return Ok(of_type(b"", true, side));
    }
    let own = is_own(ending) && ending != b"lnk" && !is_away(&target);
    let icon = own.then(|| extract(&target, 0, side)).flatten();
    Ok(icon.or_else(|| of_type(ending, false, side)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::tests::Com;
    use snout::pipe::wide;

    #[test]
    fn every_type_has_a_large_icon() {
        let _com = Com::start();
        for (ending, is_dir) in [("", true), ("", false), ("txt", false), ("zzz9", false)] {
            let icon = of_type(ending.as_bytes(), is_dir, 64);
            assert!(icon.is_some(), "{ending:?} {is_dir}");
        }
    }

    #[test]
    fn what_windows_does_not_know_has_an_icon_too() {
        let _com = Com::start();
        for is_dir in [false, true] {
            for side in [16, 48, 256] {
                assert!(unknown(is_dir, side).is_some(), "{is_dir} {side}");
            }
        }
    }

    fn write_link(path: &str, target: &str, icon: &str) {
        type Set = unsafe extern "system" fn(This, *const u16) -> HRESULT;
        type SetIcon = unsafe extern "system" fn(This, *const u16, i32) -> HRESULT;
        type Save = unsafe extern "system" fn(This, *const u16, i32) -> HRESULT;
        // SAFETY: SetPath is number 20 and SetIconLocation number 17 of IShellLinkW, and Save number 6 of IPersistFile. The texts live during the calls.
        unsafe {
            let link = Object::create(&SHELL_LINK, &ISHELL_LINK).unwrap();
            let set: Set = link.method(20);
            check(set(link.raw(), wide(target).as_ptr())).unwrap();
            if !icon.is_empty() {
                let set: SetIcon = link.method(17);
                check(set(link.raw(), wide(icon).as_ptr(), 0)).unwrap();
            }
            let file = link.query(&PERSIST_FILE).unwrap();
            let save: Save = file.method(6);
            check(save(file.raw(), wide(path).as_ptr(), 1)).unwrap();
        }
    }

    #[test]
    fn shortcut_shows_its_icon_or_that_of_the_target() {
        let _com = Com::start();
        let folder = std::env::temp_dir().join(format!("snout-atalhos-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let windows = std::env::var("SystemRoot").unwrap();
        let note = folder.join("nota.txt");
        std::fs::write(&note, "oi").unwrap();
        let here = |name: &str| folder.join(name).to_str().unwrap().to_owned();
        let cases = [
            (format!("{windows}\\explorer.exe"), ""),
            (here("nota.txt"), ""),
            (windows.clone(), ""),
            (here("nota.txt"), "%SystemRoot%\\explorer.exe"),
            // An icon on the network is not even looked for, and the target's is used.
            (here("nota.txt"), "\\\\outro.invalid\\x\\y.ico"),
        ];
        let mut found = Vec::new();
        for (at, (target, icon)) in cases.iter().enumerate() {
            let path = here(&format!("{at}.lnk"));
            write_link(&path, target, icon);
            found.push(of_file(&wide(&path), b"lnk", 48).is_some());
        }
        std::fs::write(folder.join("falso.lnk"), "não sou um atalho").unwrap();
        let fake = of_file(&wide(&here("falso.lnk")), b"lnk", 48);
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(found, [true; 5]);
        assert!(fake.is_none());
    }
}
