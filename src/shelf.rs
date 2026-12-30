//! Onde uma lista de textos fica guardada no Windows: um valor do registro da pessoa.

use crate::pipe::wide;
use std::ffi::c_void;
use std::io;
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_DWORD, REG_MULTI_SZ, RRF_RT_REG_MULTI_SZ, RegDeleteKeyValueW,
    RegDeleteTreeW, RegGetValueW, RegSetKeyValueW,
};

/// Em bytes, bem mais do que as nossas listas chegam a ter. Qualquer programa da pessoa pode escrever ali.
const LARGEST: u32 = 1 << 20;

/// Uma lista que ainda não existe é uma lista vazia. Uma que existe e não pôde ser lida é um erro, para ninguém gravar por cima dela.
pub fn load(key: &str, name: &str) -> io::Result<Vec<String>> {
    let (key, name) = (wide(key), wide(name));
    let read = |to: *mut c_void, size: &mut u32| {
        // SAFETY: os textos terminam em zero e `to` é nulo ou tem o tamanho informado. Conteúdo maior que ele dá erro em vez de transbordar.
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

/// Os textos não podem ser vazios nem ter um zero no meio, que é o que os separa.
pub fn save(key: &str, name: &str, texts: &[String]) -> io::Result<()> {
    let (key, name) = (wide(key), wide(name));
    if texts.is_empty() {
        // SAFETY: os textos terminam em zero.
        return match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) } {
            ERROR_FILE_NOT_FOUND => Ok(()),
            result => check(result),
        };
    }
    let mut units: Vec<u16> = texts.iter().flat_map(|text| wide(text)).collect();
    units.push(0);
    // SAFETY: os textos terminam em zero e os dados têm o tamanho informado.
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

/// Um nome de chave para um teste usar e apagar.
pub fn spare(name: &str) -> String {
    format!(r"Software\{name}")
}

/// Põe um número no lugar de uma lista. Só os testes usam.
pub fn spoil(key: &str, name: &str) -> io::Result<()> {
    let (key, name) = (wide(key), wide(name));
    let data = 7u32.to_le_bytes();
    // SAFETY: os textos terminam em zero e os dados têm quatro bytes.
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

/// Apaga a chave inteira.
pub fn forget(key: &str) {
    // SAFETY: o nome termina em zero.
    unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(key).as_ptr()) };
}
