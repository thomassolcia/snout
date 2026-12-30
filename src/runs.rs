//! How many times each item was opened through Snout, and when the last time was.
//!
//! It is kept in the user's registry, one value per path, and not in the index, which belongs to everyone on the computer. This way each opening writes only what changed, two windows do not step on each other, and whoever wants to know about one item does not read the others.

use crate::fold::{to_utf16, utf16_into};
use crate::pipe::wide;
use std::collections::HashMap;
use std::io;
use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};
use windows_sys::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS,
};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, REG_BINARY, REG_DWORD, RRF_RT_REG_BINARY, RRF_RT_REG_DWORD,
    RegCloseKey, RegDeleteKeyValueW, RegDeleteTreeW, RegEnumValueW, RegGetValueW, RegOpenKeyExW,
    RegQueryInfoKeyW, RegSetKeyValueW,
};

/// Inside the preferences key, which the uninstaller deletes whole.
const FOLDER: &str = "Opened";
/// Only exists if the user asked not to count.
const OFF: &str = "KeepOpened";
/// How many items the count is kept for. Beyond that, the ones that went longest without being opened are dropped.
const MOST: usize = 5000;
const SPARE: usize = 500;
/// The longest name a registry value can have.
const LONGEST: usize = 16_383;

/// Adding is reading and writing, and the windows of this process do it each on its own thread.
static CHANGING: Mutex<()> = Mutex::new(());

/// The key where the user's counts are kept.
pub fn home() -> String {
    crate::setup::SETTINGS.to_owned()
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Run {
    pub count: u32,
    /// In seconds since 1970.
    pub last: u64,
}

impl Run {
    fn encode(self) -> [u8; 12] {
        let mut out = [0; 12];
        out[..4].copy_from_slice(&self.count.to_le_bytes());
        out[4..].copy_from_slice(&self.last.to_le_bytes());
        out
    }

    fn decode(raw: &[u8]) -> Option<Self> {
        let (count, last) = raw.split_first_chunk()?;
        Some(Self {
            count: u32::from_le_bytes(*count),
            last: u64::from_le_bytes(last.try_into().ok()?),
        })
    }
}

fn folder(key: &str) -> Vec<u16> {
    wide(&format!(r"{key}\{FOLDER}"))
}

/// The path as a value's name. `None` if it does not fit in one.
fn name(path: &[u8]) -> Option<Vec<u16>> {
    let mut name = to_utf16(path);
    let fits = !name.is_empty() && name.len() <= LONGEST && !name.contains(&0);
    name.push(0);
    fits.then_some(name)
}

pub fn get(key: &str, path: &[u8]) -> Run {
    let Some(name) = name(path) else {
        return Run::default();
    };
    let mut raw = [0; 12];
    let mut size = raw.len() as u32;
    // SAFETY: the texts end in zero, and a value bigger than the space gives an error instead of overflowing.
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            folder(key).as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_BINARY,
            std::ptr::null_mut(),
            raw.as_mut_ptr().cast(),
            &mut size,
        )
    };
    let run = (result == ERROR_SUCCESS).then(|| Run::decode(&raw[..size as usize]));
    run.flatten().unwrap_or_default()
}

fn set(key: &str, path: &[u8], run: Run) -> io::Result<()> {
    let Some(name) = name(path) else {
        return Ok(());
    };
    let data = run.encode();
    // SAFETY: the texts end in zero and the data has the size passed.
    check(unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            folder(key).as_ptr(),
            name.as_ptr(),
            REG_BINARY,
            data.as_ptr().cast(),
            data.len() as u32,
        )
    })
}

fn forget(key: &str, path: &[u8]) {
    if let Some(name) = name(path) {
        // SAFETY: the texts end in zero.
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, folder(key).as_ptr(), name.as_ptr()) };
    }
}

/// Counts one more opening of each, if the user has not turned counting off.
pub fn add<'a>(key: &str, paths: impl IntoIterator<Item = &'a [u8]>) -> io::Result<()> {
    if !is_on(key) {
        return Ok(());
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let last = now.map_or(0, |now| now.as_secs());
    let _alone = CHANGING.lock().unwrap_or_else(PoisonError::into_inner);
    for path in paths {
        let count = get(key, path).count.saturating_add(1);
        set(key, path, Run { count, last })?;
    }
    if how_many(key) > MOST {
        let mut all: Vec<_> = all(key).into_iter().collect();
        all.sort_by_key(|(_, run)| run.last);
        for (path, _) in &all[..all.len().saturating_sub(MOST - SPARE)] {
            forget(key, path);
        }
    }
    Ok(())
}

/// The item was renamed, and the count goes with it.
pub fn rename(key: &str, from: &[u8], to: &[u8]) {
    let _alone = CHANGING.lock().unwrap_or_else(PoisonError::into_inner);
    let run = get(key, from);
    if run != Run::default() {
        // Removing comes first, because to the registry changing only the case gives the same name.
        forget(key, from);
        _ = set(key, to, run);
    }
}

/// Several at once, which may be swapping names with each other.
pub fn rename_many<'a>(key: &str, moves: impl Iterator<Item = &'a (Vec<u8>, Vec<u8>)>) {
    let _alone = CHANGING.lock().unwrap_or_else(PoisonError::into_inner);
    let known = moves.map(|(old, new)| (get(key, old), old, new));
    let known: Vec<_> = known.filter(|(run, ..)| *run != Run::default()).collect();
    for (_, old, _) in &known {
        forget(key, old);
    }
    for (run, _, new) in known {
        _ = set(key, new, run);
    }
}

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: the key was opened by us and is closed only once.
        unsafe { RegCloseKey(self.0) };
    }
}

fn open(key: &str) -> Option<Key> {
    let mut out = std::ptr::null_mut();
    // SAFETY: the text ends in zero and the returned key becomes ours.
    let result = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            folder(key).as_ptr(),
            0,
            KEY_READ,
            &mut out,
        )
    };
    (result == ERROR_SUCCESS).then_some(Key(out))
}

fn how_many(key: &str) -> usize {
    let Some(open) = open(key) else {
        return 0;
    };
    let (mut count, none) = (0, std::ptr::null_mut());
    // SAFETY: only the number of values is requested, and the rest may be null.
    unsafe {
        RegQueryInfoKeyW(
            open.0,
            std::ptr::null_mut(),
            none,
            std::ptr::null(),
            none,
            none,
            none,
            &mut count,
            none,
            none,
            none,
            std::ptr::null_mut(),
        )
    };
    count as usize
}

/// Everything that has been opened, by the path as it was written.
pub fn all(key: &str) -> HashMap<Vec<u8>, Run> {
    let mut out = HashMap::new();
    let Some(open) = open(key) else {
        return out;
    };
    let mut name = vec![0u16; LONGEST + 1];
    for at in 0.. {
        let (mut long, mut raw) = (name.len() as u32, [0u8; 12]);
        let mut size = raw.len() as u32;
        // SAFETY: both spaces have the size passed, and a bigger value gives an error instead of overflowing.
        let result = unsafe {
            RegEnumValueW(
                open.0,
                at,
                name.as_mut_ptr(),
                &mut long,
                std::ptr::null(),
                std::ptr::null_mut(),
                raw.as_mut_ptr(),
                &mut size,
            )
        };
        match result {
            ERROR_SUCCESS => {
                let mut path = Vec::new();
                utf16_into(&name[..long as usize], &mut path);
                if let Some(run) = raw.get(..size as usize).and_then(Run::decode) {
                    out.insert(path, run);
                }
            }
            // Someone wrote something there that is not ours.
            ERROR_MORE_DATA => {}
            ERROR_NO_MORE_ITEMS => break,
            _ => break,
        }
    }
    out
}

pub fn is_empty(key: &str) -> bool {
    how_many(key) == 0
}

pub fn clear(key: &str) -> io::Result<()> {
    // SAFETY: the text ends in zero.
    match unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, folder(key).as_ptr()) } {
        ERROR_FILE_NOT_FOUND => Ok(()),
        result => check(result),
    }
}

/// Whether openings are counted, which is the case until someone turns it off.
pub fn is_on(key: &str) -> bool {
    let (mut value, mut size) = (1u32, 4u32);
    // SAFETY: the texts end in zero and the number has the size passed.
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(key).as_ptr(),
            wide(OFF).as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&raw mut value).cast(),
            &mut size,
        )
    };
    result != ERROR_SUCCESS || value != 0
}

pub fn turn(key: &str, is_on: bool) -> io::Result<()> {
    let value = is_on as u32;
    // SAFETY: the texts end in zero and the data has four bytes.
    check(unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            wide(key).as_ptr(),
            wide(OFF).as_ptr(),
            REG_DWORD,
            (&raw const value).cast(),
            4,
        )
    })
}

fn check(result: u32) -> io::Result<()> {
    if result == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(result as i32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestKey(String);

    impl TestKey {
        fn new(what: &str) -> Self {
            Self(format!(
                r"Software\snout-teste-{what}-{}",
                std::process::id()
            ))
        }
    }

    impl Drop for TestKey {
        fn drop(&mut self) {
            // SAFETY: the name ends in zero and the key belongs to this test alone.
            unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(&self.0).as_ptr()) };
        }
    }

    #[test]
    fn each_opening_counts_and_stays_with_the_item() {
        let key = TestKey::new("aberturas");
        let key = &key.0;
        // The last one has half of a pair, which Windows accepts in a name and UTF-8 does not.
        let paths: [&[u8]; 3] = [
            r"C:\ação 🎉.txt".as_bytes(),
            b"D:\\",
            b"C:\\\xED\xA0\xBD.txt",
        ];
        assert!(is_empty(key) && all(key).is_empty());
        assert_eq!(get(key, paths[0]), Run::default());
        add(key, paths).unwrap();
        add(key, [paths[0]]).unwrap();
        assert_eq!(paths.map(|path| get(key, path).count), [2, 1, 1]);
        assert!(get(key, paths[0]).last > 1_700_000_000);
        let found = all(key);
        assert_eq!(found.len(), 3);
        for path in paths {
            assert_eq!(found[path], get(key, path));
        }
        rename(key, paths[0], b"C:\\b.txt");
        assert_eq!(get(key, paths[0]), Run::default());
        assert_eq!(get(key, b"C:\\b.txt").count, 2);
        // To the registry, uppercase and lowercase are the same name.
        rename(key, b"C:\\b.txt", b"C:\\B.TXT");
        assert_eq!(get(key, b"C:\\B.TXT").count, 2);
        let moves = [("B.TXT", "c"), ("c", "B.TXT"), ("x", "y")];
        let moves = moves.map(|(old, new)| [old, new].map(|n| format!("C:\\{n}").into_bytes()));
        rename_many(key, moves.map(|[old, new]| (old, new)).iter());
        assert_eq!(get(key, b"C:\\c").count, 2);
        assert_eq!(get(key, b"C:\\B.TXT"), Run::default());
        rename_many(key, [(b"C:\\c".to_vec(), b"C:\\B.TXT".to_vec())].iter());
        assert_eq!(get(key, b"C:\\B.TXT").count, 2);
        rename(key, b"C:\\nunca.txt", b"D:\\");
        assert_eq!(get(key, b"D:\\").count, 1);
        clear(key).unwrap();
        assert!(is_empty(key));
        clear(key).unwrap();
    }

    #[test]
    fn different_windows_do_not_lose_the_count() {
        const TIMES: u32 = 200;
        let key = TestKey::new("aberturas-juntas");
        let key = &key.0;
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    for _ in 0..TIMES {
                        add(key, [&b"C:\\a"[..]]).unwrap();
                    }
                });
            }
        });
        assert_eq!(get(key, b"C:\\a").count, TIMES * 4);
    }

    #[test]
    fn turned_off_keeps_nothing_more() {
        let key = TestKey::new("sem-aberturas");
        let key = &key.0;
        assert!(is_on(key));
        turn(key, false).unwrap();
        assert!(!is_on(key));
        add(key, [&b"C:\\a"[..]]).unwrap();
        assert!(is_empty(key));
        turn(key, true).unwrap();
        add(key, [&b"C:\\a"[..]]).unwrap();
        assert_eq!(get(key, b"C:\\a").count, 1);
    }

    #[test]
    fn full_list_drops_the_ones_longest_unopened() {
        let key = TestKey::new("muitas-aberturas");
        let key = &key.0;
        let path = |n: usize| format!(r"C:\{n}").into_bytes();
        for n in 0..MOST {
            let last = n as u64 + 1;
            set(key, &path(n), Run { count: 9, last }).unwrap();
        }
        assert_eq!(how_many(key), MOST);
        add(key, [&path(MOST)[..]]).unwrap();
        assert_eq!(how_many(key), MOST - SPARE);
        assert_eq!(get(key, &path(0)), Run::default());
        assert_eq!(get(key, &path(MOST)).count, 1);
        assert_eq!(get(key, &path(MOST - 1)).count, 9);
        // Too long for the registry: it gives no error and is not counted.
        let long = vec![b'a'; LONGEST + 1];
        add(key, [&long[..]]).unwrap();
        assert_eq!(get(key, &long), Run::default());
    }
}
