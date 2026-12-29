//! O `snout-cli` ao alcance de qualquer terminal, sem escrever o caminho inteiro.
//!
//! É a pasta do Snout na lista em que o terminal procura os programas. Só na da conta de quem ligou, porque a outra é do computador inteiro.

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

/// Uma versão de teste não mexe na lista de ninguém.
const IS_TEST: bool = cfg!(debug_assertions) && option_env!("SNOUT_CHAVE").is_some();
/// Onde o Windows guarda as variáveis de ambiente da pessoa.
const ENVIRONMENT: &str = if IS_TEST {
    r"Software\Snout-teste-explorer"
} else {
    "Environment"
};
const LIST: &str = "Path";
/// A pasta que pusemos, para tirar só ela. Fica vazio quando a pessoa já tinha posto a mesma por conta própria.
const OURS: &str = "InPath";
/// O `cmd` não entende uma lista de pastas maior que esta, e uma em que ela já não cabe fica como está.
const LONGEST: usize = 8191;

fn is_same(part: &str, folder: &str) -> bool {
    let part = part.trim().trim_matches('"').trim_end_matches('\\');
    part.eq_ignore_ascii_case(folder)
}

fn has(all: &str, folder: &str) -> bool {
    all.split(';').any(|part| is_same(part, folder))
}

/// A lista de pastas com esta no fim, ou sem ela. As outras ficam exatamente como estavam. `None` se não há o que mudar.
fn path_with(all: &str, folder: &str, is_in: bool) -> Option<String> {
    if has(all, folder) == is_in {
        return None;
    }
    if !is_in {
        let mut parts: Vec<&str> = all.split(';').collect();
        // Só uma: se há outra igual, foi a pessoa que pôs.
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

/// Um texto do registro e o tipo dele, com os `%USERPROFILE%` por trocar. `None` se não existe.
fn read(key: &str, name: &str) -> io::Result<Option<(String, u32)>> {
    let (key, name) = (wide(key), wide(name));
    let (mut kind, mut size) = (0, 0);
    let flags = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND;
    let mut get = |to: *mut std::ffi::c_void, size: &mut u32| {
        // SAFETY: os textos terminam em zero e `to` é nulo ou tem o tamanho informado.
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

/// Põe a pasta na lista ou a tira de lá. Devolve se mudou.
///
/// O valor volta com o mesmo tipo e com as variáveis por trocar. Um que não possa ser lido inteiro fica como está, porque dele depende tudo o que se digita num terminal.
fn change(environment: &str, folder: &str, is_in: bool) -> io::Result<bool> {
    // Muitas contas nem têm a lista, e o tipo que o Windows cria é este.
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

/// Devolve se a lista mudou.
fn put(settings: &str, environment: &str, folder: &str) -> io::Result<bool> {
    // Uma marca de antes pode ser de uma pasta em que o Snout já não está.
    let old = take(settings, environment)?;
    let has_changed = change(environment, folder, true)?;
    let ours = if has_changed { folder } else { "" };
    let done = write(settings, OURS, REG_SZ, ours);
    if done.is_err() && has_changed {
        // Sem a marca não haveria como tirar depois.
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

/// Conta ao Explorer que as variáveis mudaram, para o próximo terminal já nascer com elas.
fn announce() {
    let mut answer = 0;
    // SAFETY: o texto é constante, e uma janela que não responda não segura a chamada além do prazo.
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

/// Se o Snout está na lista desta pessoa porque ela ligou isto.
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
        // Cada janela do computador responde na vez dela, e a nossa não pode ficar parada enquanto isso.
        std::thread::spawn(announce);
    }
    Ok(())
}

/// Tira a pasta na desinstalação, porque ela deixa de existir.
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

    /// As preferências e as variáveis de uma pessoa que não existe.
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
            // SAFETY: o nome termina em zero e a chave é só deste teste.
            unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(&self.0).as_ptr()) };
        }
    }

    #[test]
    fn pasta_do_snout_entra_na_lista_do_terminal_sem_mexer_nas_outras() {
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
        // Uma pasta que só começa igual é de outro programa.
        assert_eq!(without(r"C:\Program Files\Snout2;C:\a"), None);
        assert_eq!(with(&"x".repeat(LONGEST)), None);
    }

    #[test]
    fn lista_do_terminal_guarda_o_tipo_e_as_variaveis() {
        for kind in [REG_EXPAND_SZ, REG_SZ] {
            let person = Person::new("caminho");
            let old = r"%USERPROFILE%\bin;C:\São João";
            person.write(kind, old);
            assert!(!person.is_on());
            // Ligar de novo não põe outra igual nem perde a marca.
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
    fn conta_sem_lista_ganha_uma_e_volta_a_ficar_sem() {
        let person = Person::new("sem-caminho");
        assert!(person.put());
        assert_eq!(person.list(), Some((HERE.to_owned(), REG_EXPAND_SZ)));
        assert!(person.take());
        assert_eq!(person.list(), None);
    }

    #[test]
    fn so_sai_o_que_o_snout_pos() {
        let person = Person::new("caminho-dela");
        let hers = format!(r"C:\a;{HERE}\");
        person.write(REG_SZ, &hers);
        assert!(!person.is_on(), "a pasta está lá, mas ninguém ligou isto");
        assert!(!person.put());
        assert!(person.is_on());
        assert!(!person.take());
        assert_eq!(person.list().unwrap().0, hers);
        // A que ela põe depois da nossa também fica.
        person.write(REG_SZ, r"C:\a");
        person.put();
        person.write(REG_SZ, &format!(r"C:\a;{HERE};{HERE}"));
        assert!(person.take());
        assert_eq!(person.list().unwrap().0, format!(r"C:\a;{HERE}"));
        // Se ela mesma tira a nossa, a opção aparece desligada.
        person.write(REG_SZ, r"C:\a");
        person.put();
        person.write(REG_SZ, r"C:\a");
        assert!(!person.is_on());
        assert!(!person.take());
    }

    #[test]
    fn snout_que_mudou_de_pasta_nao_deixa_a_antiga_para_tras() {
        let person = Person::new("caminho-antigo");
        put(&person.0, &person.0, r"C:\velho").unwrap();
        assert!(person.put());
        assert_eq!(person.list().unwrap().0, HERE);
    }

    #[test]
    fn lista_que_nao_da_para_ler_ou_encher_fica_como_esta() {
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
