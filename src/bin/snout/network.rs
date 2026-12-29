//! As pastas de rede que a pessoa pôs na busca, e as rodadas em que elas são lidas de novo.

use crate::excluded::{is_under, real_path};
use crate::lists;
use snout::client::share;
use snout::pipe::connect;
use snout::protocol::{MAX_SHARED, MAX_WITHOUT_TEXT};
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex};

pub const MOST: usize = MAX_SHARED;
const NAME: &str = "Network";

#[derive(Debug, PartialEq)]
pub enum Added {
    /// A posição da pasta que acabou de entrar.
    New(usize),
    /// Já estava na lista, sozinha ou dentro desta outra.
    Old(usize),
    /// Não cabe mais nenhuma, e nada mudou.
    Full,
    /// Fica num disco deste computador, que o serviço já lê.
    Near,
}

/// Na ordem em que entraram. O serviço recusa uma lista maior que o limite.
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

/// Põe na lista uma pasta que a pessoa escolheu, do jeito que ela chegou lá: pela letra de uma unidade mapeada ou pelo nome do servidor.
pub fn include(key: &str, folder: &Path) -> io::Result<Added> {
    // Sem abrir a pasta não dá para saber onde ela fica, e uma que não abre agora não teria o que mostrar.
    if real_path(folder)?.is_some() {
        return Ok(Added::Near);
    }
    let folder = folder.to_str().ok_or(io::ErrorKind::InvalidInput)?;
    std::fs::read_dir(folder)?;
    add(key, folder)
}

fn add(key: &str, folder: &str) -> io::Result<Added> {
    let mut folders = load(key)?;
    if let Some(at) = folders.iter().position(|old| is_under(folder, old)) {
        return Ok(Added::Old(at));
    }
    // As que ficam dentro desta apareceriam duas vezes.
    folders.retain(|old| !is_under(old, folder));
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

/// As rodadas de leitura. Cada uma tem a sua thread, que acaba junto com ela, e nunca há duas ao mesmo tempo.
pub struct Rounds {
    pipe: Arc<str>,
    wish: Arc<Mutex<Wish>>,
}

#[derive(Default)]
struct Wish {
    folders: Vec<String>,
    /// Há outra rodada a fazer, com pressa ou não.
    next: Option<bool>,
    is_running: bool,
}

impl Rounds {
    pub fn new(pipe: &str, folders: Vec<String>) -> Self {
        let wish = Wish {
            folders,
            ..Wish::default()
        };
        Self {
            pipe: pipe.into(),
            wish: Arc::new(Mutex::new(wish)),
        }
    }

    pub fn has_folders(&self) -> bool {
        !self.wish.lock().unwrap().folders.is_empty()
    }

    /// Passa a acompanhar estas pastas. Devolve se elas são outras.
    pub fn change(&self, folders: &[String]) -> bool {
        let mut wish = self.wish.lock().unwrap();
        let is_new = wish.folders != folders;
        wish.folders = folders.to_vec();
        is_new
    }

    /// Relê o que já está na hora. Com pressa, também o que foi lido há pouco, porque a janela acabou de mexer num arquivo.
    pub fn start(&self, is_hurried: bool) {
        let mut wish = self.wish.lock().unwrap();
        wish.next = Some(is_hurried || wish.next == Some(true));
        if std::mem::replace(&mut wish.is_running, true) {
            return;
        }
        let (pipe, wish) = (self.pipe.clone(), self.wish.clone());
        std::thread::spawn(move || {
            while let Some((folders, is_hurried)) = next(&wish) {
                // Sem o serviço, ou com o servidor desligado, a próxima rodada tenta de novo.
                _ = connect(&pipe).and_then(|mut stream| share(&mut stream, &folders, is_hurried));
            }
        });
    }
}

fn next(wish: &Mutex<Wish>) -> Option<(Vec<String>, bool)> {
    let mut wish = wish.lock().unwrap();
    let next = wish.next.take();
    wish.is_running = next.is_some();
    next.map(|is_hurried| (wish.folders.clone(), is_hurried))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lists::TestKey;

    #[test]
    fn pasta_de_rede_entra_uma_vez_e_sai() {
        let key = &TestKey::new("rede").0;
        assert_eq!(load(key).unwrap(), [""; 0]);
        assert_eq!(add(key, r"\\nas\fotos\2023").unwrap(), Added::New(0));
        assert_eq!(add(key, r"Z:\").unwrap(), Added::New(1));
        assert_eq!(add(key, r"\\NAS\Fotos\2023\praia").unwrap(), Added::Old(0));
        assert_eq!(add(key, r"z:\Documentos").unwrap(), Added::Old(1));
        // A de fora toma o lugar da de dentro.
        assert_eq!(add(key, r"\\nas\fotos").unwrap(), Added::New(1));
        assert_eq!(load(key).unwrap(), [r"Z:\", r"\\nas\fotos"]);
        remove(key, r"Z:\").unwrap();
        assert_eq!(load(key).unwrap(), [r"\\nas\fotos"]);
    }

    #[test]
    fn lista_de_rede_cheia_recusa_e_nao_perde_nenhuma() {
        let key = &TestKey::new("rede-cheia").0;
        for at in 0..MOST {
            assert_eq!(add(key, &format!(r"\\nas\{at}")).unwrap(), Added::New(at));
        }
        assert_eq!(add(key, r"\\nas\mais uma").unwrap(), Added::Full);
        assert_eq!(load(key).unwrap().len(), MOST);
        let all = vec![r"\\nas\outra".to_owned(); MOST + 5];
        lists::save(key, NAME, &all).unwrap();
        assert_eq!(load(key).unwrap().len(), MOST);
    }

    #[test]
    fn pasta_deste_computador_nao_entra() {
        let key = &TestKey::new("rede-perto").0;
        let here = std::env::temp_dir();
        assert_eq!(include(key, &here).unwrap(), Added::Near);
        assert!(include(key, &here.join("snout não existe")).is_err());
        assert_eq!(load(key).unwrap(), [""; 0]);
    }

    /// Dois pedidos no meio de uma rodada viram uma só, e a pressa de um deles não se perde.
    #[test]
    fn rodadas_se_juntam() {
        let wish = Mutex::new(Wish::default());
        assert_eq!(next(&wish), None);
        let rounds = Rounds::new("canal que não existe", vec!["a".into()]);
        rounds.wish.lock().unwrap().is_running = true;
        rounds.start(true);
        rounds.start(false);
        assert!(rounds.change(&["b".into()]));
        assert!(!rounds.change(&["b".into()]));
        assert_eq!(next(&rounds.wish), Some((vec!["b".into()], true)));
        assert_eq!(next(&rounds.wish), None);
        assert!(!rounds.wish.lock().unwrap().is_running);
        assert!(rounds.has_folders());
    }
}
