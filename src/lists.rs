//! Listas de textos no registro, junto das preferências: o histórico, os favoritos e as pastas fora da busca.

use crate::pipe::wide;
use crate::protocol::{MAX_WITHOUT, MAX_WITHOUT_TEXT};
use std::ffi::c_void;
use std::io;
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_MULTI_SZ, RRF_RT_REG_MULTI_SZ, RegDeleteKeyValueW, RegGetValueW,
    RegSetKeyValueW,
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

/// Onde ficam as pastas que a pessoa não quer ver nas buscas.
pub const EXCLUDED: &str = "Excluded";

/// Elas, na ordem em que foram tiradas da busca. O serviço recusa uma lista maior que o limite, e aí nenhuma busca funcionaria.
pub fn excluded(key: &str) -> io::Result<Vec<String>> {
    let mut folders = load(key, EXCLUDED)?;
    folders.truncate(MAX_WITHOUT);
    while folders.iter().map(String::len).sum::<usize>() > MAX_WITHOUT_TEXT {
        folders.pop();
    }
    Ok(folders)
}

/// O texto numa linha só e sem espaços sobrando nas pontas.
pub fn tidy(text: &str) -> String {
    text.replace(char::is_control, " ").trim().to_owned()
}

fn check(result: u32) -> io::Result<()> {
    if result == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(result as i32))
    }
}

/// Uma chave do registro só de um teste, que some com ele. Não fica atrás de `cfg(test)` porque os testes da janela também a usam, e para eles esta é uma biblioteca comum.
pub struct TestKey(pub String);

impl TestKey {
    pub fn new(what: &str) -> Self {
        Self(format!(
            r"Software\snout-teste-{what}-{}",
            std::process::id()
        ))
    }

    /// Põe em `name` um número no lugar de uma lista.
    pub fn spoil(&self, name: &str) {
        use windows_sys::Win32::System::Registry::REG_DWORD;
        let (key, name) = (wide(&self.0), wide(name));
        let data = 7u32.to_le_bytes();
        // SAFETY: os textos terminam em zero e os dados têm quatro bytes.
        let result = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                REG_DWORD,
                data.as_ptr().cast(),
                4,
            )
        };
        check(result).unwrap();
    }
}

impl Drop for TestKey {
    fn drop(&mut self) {
        use windows_sys::Win32::System::Registry::RegDeleteTreeW;
        // SAFETY: o nome termina em zero e a chave é só deste teste.
        unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(&self.0).as_ptr()) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lista_vai_e_volta_pelo_registro() {
        let key = TestKey::new("lista");
        assert_eq!(load(&key.0, "A").unwrap(), [""; 0]);
        save(&key.0, "A", &[]).unwrap();
        for list in [
            vec!["um".to_owned()],
            vec!["ação 🎉".to_owned(), "a\tb".to_owned()],
            vec!["x".repeat(1024); 40],
        ] {
            save(&key.0, "A", &list).unwrap();
            assert_eq!(load(&key.0, "A").unwrap(), list);
            assert_eq!(load(&key.0, "B").unwrap(), [""; 0]);
        }
        save(&key.0, "A", &[]).unwrap();
        assert_eq!(load(&key.0, "A").unwrap(), [""; 0]);
    }

    #[test]
    fn o_que_nao_e_lista_da_erro_em_vez_de_parecer_vazio() {
        let key = TestKey::new("estragada");
        key.spoil("A");
        assert!(load(&key.0, "A").is_err());
    }

    #[test]
    fn texto_vira_uma_linha_so() {
        assert_eq!(tidy("  foto\tpraia\r\n"), "foto praia");
        assert_eq!(tidy("a\0b"), "a b");
        assert_eq!(tidy(" \t "), "");
    }
}
