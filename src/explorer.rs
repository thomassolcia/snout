//! A linha "Pesquisar aqui com o Snout" no botão direito das pastas do Explorer.
//!
//! Ela é só um registro na conta da pessoa, que o Explorer lê na hora de montar o menu. Nada do Snout fica carregado dentro dele, então quem não usa não paga por isso e quem usa também não.

use crate::pipe::wide;
use crate::text::text;
use std::io;
use std::path::Path;
use windows_sys::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteTreeW, RegGetValueW, RegSetKeyValueW,
};

/// Uma versão de teste não mexe no Explorer de ninguém.
const CLASSES: &str = match option_env!("SNOUT_CHAVE") {
    Some(_) if cfg!(debug_assertions) => r"Software\Snout-teste-explorer",
    _ => r"Software\Classes",
};
/// Uma pasta, o espaço vazio dentro de uma pasta aberta e um disco.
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
    // SAFETY: os textos terminam em zero e os dados têm o tamanho informado.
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
        // SAFETY: o nome termina em zero.
        match unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, key.as_ptr()) } {
            ERROR_FILE_NOT_FOUND => {}
            // Uma que não saia não segura as outras.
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
        // O `%V` é a pasta nos três lugares. No espaço vazio o `%1` não existe.
        let line = format!("\"{program}\" -path \"%V\"");
        set(&format!(r"{key}\command"), "", &line)?;
    }
    Ok(())
}

fn has(classes: &str) -> bool {
    PLACES.iter().any(|place| {
        let key = wide(&format!(r"{classes}\{place}\command"));
        // SAFETY: o nome termina em zero, e a chamada sem destino só diz se o valor existe.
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

/// Se a linha está no menu desta pessoa.
pub fn is_on() -> bool {
    has(CLASSES)
}

/// Põe a linha no menu ou a tira. Se não der para pôr em todos os lugares, não fica em nenhum.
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

/// Tira a linha na desinstalação, porque o programa que ela abre deixa de existir. A de um Snout que esteja em outra pasta também não funcionaria mais, já que o serviço é um só.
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
        // SAFETY: os textos terminam em zero e o tamanho informado é o do destino.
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
    fn linha_entra_nos_tres_lugares_e_sai_sem_levar_as_dos_outros() {
        let classes = format!(r"Software\snout-teste-explorer-{}", std::process::id());
        let program = Path::new(r"C:\Program Files\Snout\snout.exe");
        let other = format!(r"{classes}\Directory\shell\Outro\command");
        set(&other, "", "outro.exe").unwrap();
        assert!(!has(&classes));
        // Ligar duas vezes não pode deixar nada para trás.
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
        // SAFETY: o nome termina em zero.
        check(unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, key.as_ptr()) }).unwrap();
    }

    #[test]
    fn pasta_do_explorer_vira_a_busca_dela() {
        let classes = format!(r"Software\snout-teste-linha-{}", std::process::id());
        put(&classes, Path::new(r"C:\Program Files\Snout\snout.exe")).unwrap();
        let line = read(&format!(r"{classes}\{}\command", PLACES[0]), "");
        let key = wide(&classes);
        // SAFETY: o nome termina em zero.
        check(unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, key.as_ptr()) }).unwrap();
        // De um disco o Explorer manda a barra no fim, e ela não pode escapar as aspas.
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
