//! Onde as preferências ficam guardadas no Linux: uma pasta da pessoa, com um arquivo de texto para cada lista e um para os números. Faz as vezes do registro do Windows, com as mesmas funções.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

/// Em bytes, bem mais do que as nossas listas chegam a ter. Qualquer programa da pessoa pode escrever ali.
const LARGEST: u64 = 1 << 20;
const NUMBERS: &str = "settings";

/// A pasta das preferências do Snout.
pub fn home() -> String {
    let place = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    let base = place("XDG_CONFIG_HOME").map(PathBuf::from);
    let base =
        base.unwrap_or_else(|| PathBuf::from(place("HOME").unwrap_or_default()).join(".config"));
    base.join("snout").to_string_lossy().into_owned()
}

/// A pasta do que o Snout pode fazer de novo.
pub fn cache() -> PathBuf {
    let named = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from);
    let named = named.filter(|path| path.is_absolute());
    let usual = || std::env::home_dir().unwrap_or_default().join(".cache");
    named.unwrap_or_else(usual).join("snout")
}

/// A pasta que o sistema dá a cada pessoa enquanto ela usa o computador, e que as outras contas não abrem. Sem uma, serve a das preferências.
pub fn runtime() -> PathBuf {
    let given = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    let usual = format!("/run/user/{}", me());
    let mut all = given.into_iter().chain([usual.into()]);
    let folder = all.find(|folder| is_mine(folder));
    folder.unwrap_or_else(|| home().into())
}

fn me() -> u32 {
    // SAFETY: a chamada não recebe nada.
    unsafe { libc::getuid() }
}

/// Se a pasta existe e é desta conta. Com `runuser` e parecidos, o que o ambiente diz ainda é de quem chamou.
pub fn is_mine(folder: &Path) -> bool {
    fs::metadata(folder).is_ok_and(|about| about.is_dir() && about.uid() == me())
}

fn read(path: &Path) -> io::Result<String> {
    let file = match File::open(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(String::new()),
        file => file?,
    };
    if file.metadata()?.len() > LARGEST {
        return Err(io::ErrorKind::InvalidData.into());
    }
    io::read_to_string(file)
}

/// Escreve ao lado e troca de uma vez, para quem estiver lendo nunca ver um arquivo pela metade.
pub(crate) fn write(path: &Path, raw: &[u8]) -> io::Result<()> {
    if raw.is_empty() {
        return match fs::remove_file(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        };
    }
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let draft = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut options = OpenOptions::new();
    // O histórico diz o que a pessoa procura, e as outras contas do computador não têm nada com isso.
    options.write(true).create(true).truncate(true).mode(0o600);
    let result = (|| {
        options.open(&draft)?.write_all(raw)?;
        fs::rename(&draft, path)
    })();
    if result.is_err() {
        _ = fs::remove_file(&draft);
    }
    result
}

fn place(key: &str, name: &str) -> PathBuf {
    Path::new(key).join(name.to_lowercase())
}

/// Uma lista que ainda não existe é uma lista vazia. Uma que existe e não pôde ser lida é um erro, para ninguém gravar por cima dela.
pub fn load(key: &str, name: &str) -> io::Result<Vec<String>> {
    let text = read(&place(key, name))?;
    let lines = text.lines().filter(|line| !line.is_empty());
    Ok(lines.map(str::to_owned).collect())
}

/// Os textos não podem ser vazios nem ter uma quebra de linha no meio, que é o que os separa.
pub fn save(key: &str, name: &str, texts: &[String]) -> io::Result<()> {
    let text: String = texts.iter().flat_map(|text| [text, "\n"]).collect();
    write(&place(key, name), text.as_bytes())
}

/// `None` se ninguém mexeu nele, ou se o que está lá não é um número.
pub fn number(key: &str, name: &str) -> Option<u32> {
    let lines = load(key, NUMBERS).ok()?;
    let found = lines.iter().find_map(|line| {
        let (own, value) = line.split_once('=')?;
        (own.trim() == name).then(|| value.trim())
    });
    found?.parse().ok()
}

/// Guarda o número ou, sem nenhum, volta ao que o Snout traz de fábrica. As linhas dos outros, até as que esta versão não conhece, ficam como estão.
pub fn keep(key: &str, name: &str, value: Option<u32>) -> io::Result<()> {
    let mut lines = load(key, NUMBERS)?;
    lines.retain(|line| {
        line.split_once('=')
            .is_none_or(|(own, _)| own.trim() != name)
    });
    lines.extend(value.map(|value| format!("{name}={value}")));
    save(key, NUMBERS, &lines)
}

/// Uma pasta para um teste usar e apagar.
pub fn spare(name: &str) -> String {
    let path = std::env::temp_dir().join(name);
    path.to_string_lossy().into_owned()
}

/// Põe no lugar de uma lista o que não é texto. Só os testes usam.
pub fn spoil(key: &str, name: &str) -> io::Result<()> {
    fs::create_dir_all(key)?;
    fs::write(place(key, name), [0xFF, 0xFE, 7])
}

/// Apaga a pasta inteira.
pub fn forget(key: &str) {
    _ = fs::remove_dir_all(key);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lists::TestKey;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn numero_vai_e_volta_e_some_quando_volta_ao_de_fabrica() {
        let key = TestKey::new("numero");
        assert_eq!(number(&key.0, "Um"), None);
        // Tirar o que nunca esteve lá não é erro.
        keep(&key.0, "Um", None).unwrap();
        keep(&key.0, "Um", Some(7)).unwrap();
        keep(&key.0, "Dois", Some(u32::MAX)).unwrap();
        keep(&key.0, "Um", Some(8)).unwrap();
        assert_eq!(number(&key.0, "Um"), Some(8));
        assert_eq!(number(&key.0, "Dois"), Some(u32::MAX));
        keep(&key.0, "Um", None).unwrap();
        assert_eq!(number(&key.0, "Um"), None);
        fs::write(place(&key.0, NUMBERS), "Um = sete\nTrês=3\noutra coisa\n").unwrap();
        assert_eq!(number(&key.0, "Um"), None);
        keep(&key.0, "Um", Some(1)).unwrap();
        let left = fs::read_to_string(place(&key.0, NUMBERS)).unwrap();
        assert_eq!(left, "Três=3\noutra coisa\nUm=1\n");
    }

    #[test]
    fn so_a_pessoa_le_o_que_foi_guardado() {
        let key = TestKey::new("segredo");
        save(&key.0, "History", &["presente da Ana".to_owned()]).unwrap();
        let mode = fs::metadata(place(&key.0, "History")).unwrap();
        assert_eq!(mode.permissions().mode() & 0o777, 0o600);
        // O rascunho da gravação não fica para trás.
        assert_eq!(fs::read_dir(&key.0).unwrap().count(), 1);
    }
}
