//! Quantas vezes cada item foi aberto pelo Snout, e quando foi a última.
//!
//! Fica no registro da pessoa, um valor por caminho, e não no índice, que é de todo mundo do computador. Assim cada abertura grava só o que mudou, duas janelas não atropelam uma à outra, e quem quiser saber de um item não lê os outros.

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

/// Dentro da chave das preferências, que o desinstalador apaga inteira.
const FOLDER: &str = "Opened";
/// Só existe se a pessoa pediu para não contar.
const OFF: &str = "KeepOpened";
/// De quantos itens a conta é guardada. Passando disso saem os que ficaram mais tempo sem abrir.
const MOST: usize = 5000;
const SPARE: usize = 500;
/// O maior nome que um valor do registro pode ter.
const LONGEST: usize = 16_383;

/// Somar é ler e gravar, e as janelas deste processo fazem isso cada uma na sua thread.
static CHANGING: Mutex<()> = Mutex::new(());

/// A chave em que ficam as contas da pessoa.
pub fn home() -> String {
    crate::setup::SETTINGS.to_owned()
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Run {
    pub count: u32,
    /// Em segundos desde 1970.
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

/// O caminho como nome de um valor. `None` se não couber num.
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
    // SAFETY: os textos terminam em zero, e um valor maior que o espaço dá erro em vez de transbordar.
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
    // SAFETY: os textos terminam em zero e os dados têm o tamanho informado.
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
        // SAFETY: os textos terminam em zero.
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, folder(key).as_ptr(), name.as_ptr()) };
    }
}

/// Conta mais uma abertura de cada um, se a pessoa não desligou a contagem.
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

/// O item mudou de nome, e a conta vai com ele.
pub fn rename(key: &str, from: &[u8], to: &[u8]) {
    let _alone = CHANGING.lock().unwrap_or_else(PoisonError::into_inner);
    let run = get(key, from);
    if run != Run::default() {
        // Tirar vem antes, porque para o registro só mudar maiúsculas dá no mesmo nome.
        forget(key, from);
        _ = set(key, to, run);
    }
}

/// Vários ao mesmo tempo, que podem estar trocando de nome entre si.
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
        // SAFETY: a chave foi aberta por nós e é fechada uma vez só.
        unsafe { RegCloseKey(self.0) };
    }
}

fn open(key: &str) -> Option<Key> {
    let mut out = std::ptr::null_mut();
    // SAFETY: o texto termina em zero e a chave devolvida passa a ser nossa.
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
    // SAFETY: só a quantidade de valores é pedida, e o resto pode ser nulo.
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

/// Tudo o que já foi aberto, pelo caminho como ele foi gravado.
pub fn all(key: &str) -> HashMap<Vec<u8>, Run> {
    let mut out = HashMap::new();
    let Some(open) = open(key) else {
        return out;
    };
    let mut name = vec![0u16; LONGEST + 1];
    for at in 0.. {
        let (mut long, mut raw) = (name.len() as u32, [0u8; 12]);
        let mut size = raw.len() as u32;
        // SAFETY: os dois espaços têm o tamanho informado, e um valor maior dá erro em vez de transbordar.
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
            // Alguém escreveu ali uma coisa que não é nossa.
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
    // SAFETY: o texto termina em zero.
    match unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, folder(key).as_ptr()) } {
        ERROR_FILE_NOT_FOUND => Ok(()),
        result => check(result),
    }
}

/// Se as aberturas são contadas, que é o que acontece até alguém desligar.
pub fn is_on(key: &str) -> bool {
    let (mut value, mut size) = (1u32, 4u32);
    // SAFETY: os textos terminam em zero e o número tem o tamanho informado.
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
    // SAFETY: os textos terminam em zero e os dados têm quatro bytes.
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
            // SAFETY: o nome termina em zero e a chave é só deste teste.
            unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(&self.0).as_ptr()) };
        }
    }

    #[test]
    fn cada_abertura_conta_e_fica_com_o_item() {
        let key = TestKey::new("aberturas");
        let key = &key.0;
        // O último tem metade de um par, que o Windows aceita num nome e o UTF-8 não.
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
        // Para o registro, maiúsculas e minúsculas são o mesmo nome.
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
    fn janelas_diferentes_nao_perdem_a_conta() {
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
    fn desligada_nao_guarda_mais_nada() {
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
    fn lista_cheia_solta_os_que_ficaram_mais_tempo_sem_abrir() {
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
        // Longo demais para o registro: não dá erro e não é contado.
        let long = vec![b'a'; LONGEST + 1];
        add(key, [&long[..]]).unwrap();
        assert_eq!(get(key, &long), Run::default());
    }
}
