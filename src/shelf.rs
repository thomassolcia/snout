//! Where a list of texts is stored on Windows: a value in the user's registry.

use crate::pipe::wide;
use std::ffi::c_void;
use std::io;
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_DWORD, REG_MULTI_SZ, RRF_RT_REG_MULTI_SZ, RegDeleteKeyValueW,
    RegDeleteTreeW, RegGetValueW, RegSetKeyValueW,
};

/// In bytes, far more than our lists ever reach. Any of the user's programs can write there.
const LARGEST: u32 = 1 << 20;

/// A list that doesn't exist yet is an empty list. One that exists and couldn't be read is an error, so nobody writes over it.
pub fn load(key: &str, name: &str) -> io::Result<Vec<String>> {
    let (key, name) = (wide(key), wide(name));
    let read = |to: *mut c_void, size: &mut u32| {
        // SAFETY: the texts end in zero and `to` is null or has the stated size. Contents larger than it give an error instead of overflowing.
        unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_MULTI_SZ,
                std::ptr::null_mut(),
                to,
                size,
            )
        }
    };
    let mut size = 0;
    match read(std::ptr::null_mut(), &mut size) {
        ERROR_FILE_NOT_FOUND => return Ok(Vec::new()),
        result => check(result)?,
    }
    if size > LARGEST {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut units = vec![0u16; size.div_ceil(2) as usize];
    size = units.len() as u32 * 2;
    check(read(units.as_mut_ptr().cast(), &mut size))?;
    let texts = units[..size as usize / 2].split(|unit| *unit == 0);
    Ok(texts
        .filter(|text| !text.is_empty())
        .map(String::from_utf16_lossy)
        .collect())
}

/// The texts can't be empty or have a zero in the middle, which is what separates them.
pub fn save(key: &str, name: &str, texts: &[String]) -> io::Result<()> {
    let (key, name) = (wide(key), wide(name));
    if texts.is_empty() {
        // SAFETY: the texts end in zero.
        return match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) } {
            ERROR_FILE_NOT_FOUND => Ok(()),
            result => check(result),
        };
    }
    let mut units: Vec<u16> = texts.iter().flat_map(|text| wide(text)).collect();
    units.push(0);
    // SAFETY: the texts end in zero and the data has the stated size.
    check(unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            REG_MULTI_SZ,
            units.as_ptr().cast(),
            units.len() as u32 * 2,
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

/// A key name for a test to use and delete.
pub fn spare(name: &str) -> String {
    format!(r"Software\{name}")
}

/// Puts a number in place of a list. Only the tests use it.
pub fn spoil(key: &str, name: &str) -> io::Result<()> {
    let (key, name) = (wide(key), wide(name));
    let data = 7u32.to_le_bytes();
    // SAFETY: the texts end in zero and the data has four bytes.
    check(unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            REG_DWORD,
            data.as_ptr().cast(),
            4,
        )
    })
}

/// Deletes the whole key.
pub fn forget(key: &str) {
    // SAFETY: the name ends in zero.
    unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(key).as_ptr()) };
}
