//! As pastas que a pessoa não quer ver nas buscas.
//!
//! O índice é um só para o computador inteiro, então isto não muda o índice: a lista vai junto com cada busca, e só vale para quem a fez.

use crate::lists::{self, EXCLUDED as NAME};
#[cfg(windows)]
use crate::network;
use snout::protocol::{MAX_WITHOUT, MAX_WITHOUT_TEXT};
use std::io;
use std::path::Path;

pub use crate::lists::excluded as load;

pub const MOST: usize = MAX_WITHOUT;

#[derive(Debug, PartialEq)]
pub enum Added {
    /// A posição da pasta que acabou de entrar.
    New(usize),
    /// Já estava de fora, sozinha ou dentro desta outra.
    Old(usize),
    /// Não cabe mais nenhuma, e nada mudou.
    Full,
    /// Fica na rede e não está entre as pastas de rede da busca, então já não aparecia.
    #[cfg(windows)]
    Far,
}

fn size(folders: &[String]) -> usize {
    folders.iter().map(String::len).sum()
}

/// Deixa de fora uma pasta que a pessoa escolheu.
#[cfg(unix)]
pub fn leave_out(key: &str, folder: &Path) -> io::Result<Added> {
    // A lista só guarda texto, e um nome que não é texto não teria como ser achado de novo.
    let real = std::fs::canonicalize(folder)?;
    let real = real.to_str().ok_or(io::ErrorKind::InvalidFilename)?;
    add(key, real)
}

/// Deixa de fora uma pasta que a pessoa escolheu.
#[cfg(windows)]
pub fn leave_out(key: &str, folder: &Path) -> io::Result<Added> {
    if let Some(real) = real_path(folder)? {
        return add(key, &real);
    }
    // As pastas de rede ficam no índice com o caminho pelo qual entraram na busca.
    let folder = folder.to_str().unwrap_or_default();
    let shared = network::load(key)?;
    if shared.iter().any(|shared| is_under(folder, shared)) {
        add(key, folder)
    } else {
        Ok(Added::Far)
    }
}

fn add(key: &str, folder: &str) -> io::Result<Added> {
    let mut folders = load(key)?;
    if let Some(at) = folders.iter().position(|old| is_under(folder, old)) {
        return Ok(Added::Old(at));
    }
    folders.push(folder.to_owned());
    if folders.len() > MOST || size(&folders) > MAX_WITHOUT_TEXT {
        return Ok(Added::Full);
    }
    lists::save(key, NAME, &folders)?;
    Ok(Added::New(folders.len() - 1))
}

pub fn remove(key: &str, folder: &str) -> io::Result<()> {
    let mut folders = load(key)?;
    folders.retain(|old| old != folder);
    lists::save(key, NAME, &folders)
}

/// Se `folder` é esta outra pasta ou está dentro dela.
#[cfg(unix)]
fn is_under(folder: &str, other: &str) -> bool {
    let rest = folder.strip_prefix(other.trim_end_matches('/'));
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// Se `folder` é esta outra pasta ou está dentro dela.
#[cfg(windows)]
pub fn is_under(folder: &str, other: &str) -> bool {
    let (folder, other) = (folder.to_lowercase(), other.to_lowercase());
    let rest = folder.strip_prefix(other.trim_end_matches('\\'));
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'))
}

/// O caminho da pasta como ele está no índice, sem atalhos no meio e com as maiúsculas do disco. `None` se ela não fica num disco deste computador.
#[cfg(windows)]
pub fn real_path(folder: &Path) -> io::Result<Option<String>> {
    let real = std::fs::canonicalize(folder)?;
    let path = real.to_str().and_then(|path| path.strip_prefix(r"\\?\"));
    let is_local = |path: &&str| path.as_bytes().get(1) == Some(&b':');
    Ok(path.filter(is_local).map(str::to_owned))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lists::TestKey;

    /// No Linux as maiúsculas contam, e um atalho para uma pasta é a pasta de verdade.
    #[cfg(unix)]
    #[test]
    fn pasta_entra_com_o_caminho_de_verdade() {
        let key = &TestKey::new("fora").0;
        assert_eq!(add(key, "/fotos").unwrap(), Added::New(0));
        assert_eq!(add(key, "/fotos/praia").unwrap(), Added::Old(0));
        assert_eq!(add(key, "/fotos").unwrap(), Added::Old(0));
        assert_eq!(add(key, "/Fotos").unwrap(), Added::New(1));
        assert_eq!(add(key, "/fotos antigas").unwrap(), Added::New(2));
        let place = std::env::temp_dir().join(format!("snout-fora-{}", std::process::id()));
        std::fs::create_dir_all(place.join("de verdade")).unwrap();
        std::os::unix::fs::symlink("de verdade", place.join("atalho")).unwrap();
        assert_eq!(
            leave_out(key, &place.join("atalho")).unwrap(),
            Added::New(3)
        );
        assert!(load(key).unwrap()[3].ends_with("/de verdade"));
        assert!(leave_out(key, &place.join("não há")).is_err());
        std::fs::remove_dir_all(&place).unwrap();
        // A raiz contém todas as outras.
        assert_eq!(add(key, "/").unwrap(), Added::New(4));
        assert_eq!(add(key, "/qualquer").unwrap(), Added::Old(4));
        remove(key, "/").unwrap();
        assert_eq!(load(key).unwrap().len(), 4);
    }

    #[cfg(windows)]
    #[test]
    fn pasta_entra_uma_vez_e_sai() {
        let key = &TestKey::new("fora").0;
        assert_eq!(load(key).unwrap(), [""; 0]);
        assert_eq!(add(key, r"C:\Windows").unwrap(), Added::New(0));
        assert_eq!(add(key, r"D:\Fotos\São João").unwrap(), Added::New(1));
        // A mesma, uma de dentro e uma que só começa igual.
        assert_eq!(add(key, r"c:\WINDOWS").unwrap(), Added::Old(0));
        assert_eq!(add(key, r"D:\fotos\são joão\2024").unwrap(), Added::Old(1));
        assert_eq!(add(key, r"C:\Windows.old").unwrap(), Added::New(2));
        // Uma maior que as que já estão entra, e as outras ficam para quando ela sair.
        assert_eq!(add(key, r"D:\").unwrap(), Added::New(3));
        assert_eq!(add(key, r"D:\Música").unwrap(), Added::Old(1 + 2));
        remove(key, r"D:\").unwrap();
        remove(key, r"C:\Windows").unwrap();
        let left = [r"D:\Fotos\São João", r"C:\Windows.old"];
        assert_eq!(load(key).unwrap(), left);
    }

    #[test]
    fn lista_cheia_recusa_e_nao_perde_nenhuma() {
        let key = &TestKey::new("fora-cheia").0;
        for at in 0..MOST {
            assert_eq!(add(key, &format!(r"C:\{at}")).unwrap(), Added::New(at));
        }
        assert_eq!(add(key, r"C:\mais uma").unwrap(), Added::Full);
        assert_eq!(load(key).unwrap().len(), MOST);
        // Poucas, mas com caminhos compridos demais para o canal.
        let key = &TestKey::new("fora-comprida").0;
        let long = "a".repeat(MAX_WITHOUT_TEXT / 2 - 10);
        assert_eq!(add(key, &format!(r"C:\1{long}")).unwrap(), Added::New(0));
        assert_eq!(add(key, &format!(r"C:\2{long}")).unwrap(), Added::New(1));
        assert_eq!(add(key, &format!(r"C:\3{long}")).unwrap(), Added::Full);
        assert_eq!(load(key).unwrap().len(), 2);
    }

    #[test]
    fn o_que_nao_foi_lido_nao_e_gravado_por_cima() {
        let key = TestKey::new("fora-estragada");
        key.spoil(NAME);
        assert!(add(&key.0, r"C:\Windows").is_err());
        assert!(remove(&key.0, r"C:\Windows").is_err());
        assert!(load(&key.0).is_err(), "o que estava lá foi trocado");
    }

    /// Outro programa pode ter escrito mais do que o serviço aceita.
    #[test]
    fn lista_grande_demais_e_cortada() {
        let key = &TestKey::new("fora-demais").0;
        let all: Vec<String> = (0..MOST + 9).map(|at| format!(r"C:\{at}")).collect();
        lists::save(key, NAME, &all).unwrap();
        assert_eq!(load(key).unwrap(), all[..MOST]);
        let long = vec!["x".repeat(MAX_WITHOUT_TEXT / 2); 3];
        lists::save(key, NAME, &long).unwrap();
        assert_eq!(load(key).unwrap(), long[..2]);
    }

    #[cfg(windows)]
    #[test]
    fn caminho_e_o_que_esta_no_disco() {
        let folder = std::env::temp_dir().join(format!("snout-Fora-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let real = real_path(&folder).unwrap().unwrap();
        assert!(real.ends_with(&format!(r"\snout-Fora-{}", std::process::id())));
        let shouted = folder.to_str().unwrap().to_uppercase();
        assert_eq!(real_path(Path::new(&shouted)).unwrap(), Some(real));
        let key = &TestKey::new("fora-escolhida").0;
        assert_eq!(leave_out(key, &folder).unwrap(), Added::New(0));
        assert_eq!(leave_out(key, &folder).unwrap(), Added::Old(0));
        std::fs::remove_dir(&folder).unwrap();
        assert!(leave_out(key, &folder).is_err());
        let disk = std::env::var("SystemDrive").unwrap() + r"\";
        assert_eq!(real_path(Path::new(&disk)).unwrap(), Some(disk));
    }
}
