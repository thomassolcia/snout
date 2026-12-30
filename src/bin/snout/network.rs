//! The network folders the user added to the search, and the rounds in which they are read again.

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
    /// The position of the folder that has just come in.
    New(usize),
    /// It was already in the list, on its own or inside this other one.
    Old(usize),
    /// No more fit, and nothing changed.
    Full,
    /// It is on a disk of this computer, which the service already reads.
    Near,
}

/// In the order in which they came in. The service refuses a list longer than the limit.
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

/// Adds to the list a folder the user picked, the way they got to it: through the letter of a mapped drive or through the server's name.
pub fn include(key: &str, folder: &Path) -> io::Result<Added> {
    // Without opening the folder there is no knowing where it is, and one that doesn't open now would have nothing to show.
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
    // Those inside this one would show up twice.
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

/// The reading rounds. Each has its own thread, which ends along with it, and there are never two at the same time.
pub struct Rounds {
    pipe: Arc<str>,
    wish: Arc<Mutex<Wish>>,
}

#[derive(Default)]
struct Wish {
    folders: Vec<String>,
    /// There is another round to do, in a hurry or not.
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

    /// Starts following these folders. Returns whether they are different ones.
    pub fn change(&self, folders: &[String]) -> bool {
        let mut wish = self.wish.lock().unwrap();
        let is_new = wish.folders != folders;
        wish.folders = folders.to_vec();
        is_new
    }

    /// Rereads what is due. In a hurry, also what was read a short while ago, because the window has just touched a file.
    pub fn start(&self, is_hurried: bool) {
        let mut wish = self.wish.lock().unwrap();
        wish.next = Some(is_hurried || wish.next == Some(true));
        if std::mem::replace(&mut wish.is_running, true) {
            return;
        }
        let (pipe, wish) = (self.pipe.clone(), self.wish.clone());
        std::thread::spawn(move || {
            while let Some((folders, is_hurried)) = next(&wish) {
                // Without the service, or with the server off, the next round tries again.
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
    fn network_folder_is_added_once_and_removed() {
        let key = &TestKey::new("rede").0;
        assert_eq!(load(key).unwrap(), [""; 0]);
        assert_eq!(add(key, r"\\nas\fotos\2023").unwrap(), Added::New(0));
        assert_eq!(add(key, r"Z:\").unwrap(), Added::New(1));
        assert_eq!(add(key, r"\\NAS\Fotos\2023\praia").unwrap(), Added::Old(0));
        assert_eq!(add(key, r"z:\Documentos").unwrap(), Added::Old(1));
        // The outer one takes the place of the inner one.
        assert_eq!(add(key, r"\\nas\fotos").unwrap(), Added::New(1));
        assert_eq!(load(key).unwrap(), [r"Z:\", r"\\nas\fotos"]);
        remove(key, r"Z:\").unwrap();
        assert_eq!(load(key).unwrap(), [r"\\nas\fotos"]);
    }

    #[test]
    fn full_network_list_refuses_and_loses_none() {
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
    fn folder_of_this_computer_is_not_added() {
        let key = &TestKey::new("rede-perto").0;
        let here = std::env::temp_dir();
        assert_eq!(include(key, &here).unwrap(), Added::Near);
        assert!(include(key, &here.join("snout não existe")).is_err());
        assert_eq!(load(key).unwrap(), [""; 0]);
    }

    /// Two requests in the middle of a round become a single one, and the hurry of one of them isn't lost.
    #[test]
    fn rounds_are_merged() {
        let wish = Mutex::new(Wish::default());
        assert_eq!(next(&wish), None);
        let rounds = Rounds::new("a pipe that does not exist", vec!["a".into()]);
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
