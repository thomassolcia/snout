//! As pastas que a pessoa não quer ver nas buscas.
//!
//! O índice é um só para o computador inteiro, então isto não muda o índice: a lista vai junto com cada busca, e só vale para quem a fez.

use crate::{lists, shell};
use snout::protocol::{MAX_WITHOUT, MAX_WITHOUT_TEXT};
use snout::setup::{self, SETTINGS};
use snout::theme;
use std::io;
use std::path::Path;
use windows_sys::Win32::Foundation::HWND;

/// O que faz o programa perguntar por uma pasta em vez de abrir a janela. O número da janela que espera vem logo depois.
pub const ARGUMENT: &str = "--leave-out";

pub const MOST: usize = MAX_WITHOUT;
const NAME: &str = "Excluded";

#[derive(Debug, PartialEq)]
pub enum Added {
    /// A posição da pasta que acabou de entrar.
    New(usize),
    /// Já estava de fora, sozinha ou dentro desta outra.
    Old(usize),
    /// Não cabe mais nenhuma, e nada mudou.
    Full,
    /// Não fica num disco deste computador, então já não aparecia.
    Far,
    /// A pessoa desistiu de escolher.
    None,
}

impl Added {
    /// Um bit que o Windows não usa nos erros dele, para os dois caberem no número com que um processo termina.
    const MARK: u32 = 1 << 29;

    fn code(self) -> u32 {
        let (kind, at) = match self {
            Self::None => (0, 0),
            Self::New(at) => (1, at),
            Self::Old(at) => (2, at),
            Self::Full => (3, 0),
            Self::Far => (4, 0),
        };
        Self::MARK | kind << 8 | at as u32
    }

    /// O que o processo que perguntou pela pasta contou ao terminar.
    pub fn from_code(code: u32) -> io::Result<Self> {
        let at = (code & 0xFF) as usize;
        match (code ^ Self::MARK) >> 8 {
            0 => Ok(Self::None),
            1 => Ok(Self::New(at)),
            2 => Ok(Self::Old(at)),
            3 => Ok(Self::Full),
            4 => Ok(Self::Far),
            _ => Err(io::Error::from_raw_os_error(code as i32)),
        }
    }
}

/// Pergunta por uma pasta e a deixa de fora, num processo que existe só para isso. O seletor do Windows carrega partes do Explorer que não saem mais da memória, e na janela de busca elas ocupariam mais do que ela inteira.
pub fn ask(owner: &str) -> u32 {
    shell::start();
    theme::follow_in_menus();
    let owner = owner.parse::<isize>().unwrap_or(0) as HWND;
    let added = shell::pick_folder(owner).and_then(|picked| {
        let Some(picked) = picked else {
            return Ok(Added::None);
        };
        real_path(&picked)?.map_or(Ok(Added::Far), |real| add(SETTINGS, &real))
    });
    added.map_or_else(|error| setup::code(&error) as u32, Added::code)
}

/// Na ordem em que foram tiradas da busca. O serviço recusa uma lista maior que o limite, e aí nenhuma busca funcionaria.
pub fn load(key: &str) -> io::Result<Vec<String>> {
    let mut folders = lists::load(key, NAME)?;
    folders.truncate(MOST);
    while size(&folders) > MAX_WITHOUT_TEXT {
        folders.pop();
    }
    Ok(folders)
}

fn size(folders: &[String]) -> usize {
    folders.iter().map(String::len).sum()
}

pub fn add(key: &str, folder: &str) -> io::Result<Added> {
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
fn is_under(folder: &str, other: &str) -> bool {
    let (folder, other) = (folder.to_lowercase(), other.to_lowercase());
    let rest = folder.strip_prefix(other.trim_end_matches('\\'));
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'))
}

/// O caminho da pasta como ele está no índice, sem atalhos no meio e com as maiúsculas do disco. `None` se ela não fica num disco deste computador.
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

    #[test]
    fn resposta_passa_de_um_processo_ao_outro() {
        let answers = || {
            let some = [Added::None, Added::Full, Added::Far];
            let places = (0..MOST).flat_map(|at| [Added::New(at), Added::Old(at)]);
            some.into_iter().chain(places)
        };
        for (sent, expected) in answers().zip(answers()) {
            assert_eq!(Added::from_code(sent.code()).unwrap(), expected);
        }
        // Acesso negado, um erro do COM, um processo que caiu e um que nem começou direito.
        for code in [5, 0x8000_4005, 0xC000_0005, 0, 1] {
            let error = Added::from_code(code).unwrap_err();
            assert_eq!(error.raw_os_error(), Some(code as i32));
        }
    }

    #[test]
    fn caminho_e_o_que_esta_no_disco() {
        let folder = std::env::temp_dir().join(format!("snout-Fora-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let real = real_path(&folder).unwrap().unwrap();
        assert!(real.ends_with(&format!(r"\snout-Fora-{}", std::process::id())));
        let shouted = folder.to_str().unwrap().to_uppercase();
        assert_eq!(real_path(Path::new(&shouted)).unwrap(), Some(real));
        std::fs::remove_dir(&folder).unwrap();
        assert!(real_path(&folder).is_err());
        let disk = std::env::var("SystemDrive").unwrap() + r"\";
        assert_eq!(real_path(Path::new(&disk)).unwrap(), Some(disk));
    }
}
