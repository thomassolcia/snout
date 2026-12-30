//! The folders the user does not want to see in searches.
//!
//! There is a single index for the whole computer, so this does not change the index: the list goes along with each search, and only applies to whoever ran it.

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
    /// The position of the folder that has just been added.
    New(usize),
    /// It was already left out, on its own or inside this other one.
    Old(usize),
    /// No more fit, and nothing changed.
    Full,
    /// It is on the network and not among the search's network folders, so it did not show up anyway.
    #[cfg(windows)]
    Far,
}

fn size(folders: &[String]) -> usize {
    folders.iter().map(String::len).sum()
}

/// Leaves out a folder the user chose.
#[cfg(unix)]
pub fn leave_out(key: &str, folder: &Path) -> io::Result<Added> {
    // The list only keeps text, and a name that is not text could not be found again.
    let real = std::fs::canonicalize(folder)?;
    let real = real.to_str().ok_or(io::ErrorKind::InvalidFilename)?;
    add(key, real)
}

/// Leaves out a folder the user chose.
#[cfg(windows)]
pub fn leave_out(key: &str, folder: &Path) -> io::Result<Added> {
    if let Some(real) = real_path(folder)? {
        return add(key, &real);
    }
    // Network folders are in the index with the path by which they entered the search.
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

/// Whether `folder` is this other folder or is inside it.
#[cfg(unix)]
fn is_under(folder: &str, other: &str) -> bool {
    let rest = folder.strip_prefix(other.trim_end_matches('/'));
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// Whether `folder` is this other folder or is inside it.
#[cfg(windows)]
pub fn is_under(folder: &str, other: &str) -> bool {
    let (folder, other) = (folder.to_lowercase(), other.to_lowercase());
    let rest = folder.strip_prefix(other.trim_end_matches('\\'));
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'))
}

/// The path of the folder as it is in the index, with no links along the way and with the disk's capitals. `None` if it is not on a disk of this computer.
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

    /// On Linux capitals count, and a link to a folder is the real folder.
    #[cfg(unix)]
    #[test]
    fn folder_is_added_with_its_real_path() {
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
        // The root contains all the others.
        assert_eq!(add(key, "/").unwrap(), Added::New(4));
        assert_eq!(add(key, "/qualquer").unwrap(), Added::Old(4));
        remove(key, "/").unwrap();
        assert_eq!(load(key).unwrap().len(), 4);
    }

    #[cfg(windows)]
    #[test]
    fn folder_is_added_once_and_removed() {
        let key = &TestKey::new("fora").0;
        assert_eq!(load(key).unwrap(), [""; 0]);
        assert_eq!(add(key, r"C:\Windows").unwrap(), Added::New(0));
        assert_eq!(add(key, r"D:\Fotos\São João").unwrap(), Added::New(1));
        // The same one, one inside it and one that only starts the same way.
        assert_eq!(add(key, r"c:\WINDOWS").unwrap(), Added::Old(0));
        assert_eq!(add(key, r"D:\fotos\são joão\2024").unwrap(), Added::Old(1));
        assert_eq!(add(key, r"C:\Windows.old").unwrap(), Added::New(2));
        // One larger than those already there gets in, and the others stay for when it leaves.
        assert_eq!(add(key, r"D:\").unwrap(), Added::New(3));
        assert_eq!(add(key, r"D:\Música").unwrap(), Added::Old(1 + 2));
        remove(key, r"D:\").unwrap();
        remove(key, r"C:\Windows").unwrap();
        let left = [r"D:\Fotos\São João", r"C:\Windows.old"];
        assert_eq!(load(key).unwrap(), left);
    }

    #[test]
    fn full_list_refuses_and_loses_none() {
        let key = &TestKey::new("fora-cheia").0;
        for at in 0..MOST {
            assert_eq!(add(key, &format!(r"C:\{at}")).unwrap(), Added::New(at));
        }
        assert_eq!(add(key, r"C:\mais uma").unwrap(), Added::Full);
        assert_eq!(load(key).unwrap().len(), MOST);
        // Few, but with paths too long for the pipe.
        let key = &TestKey::new("fora-comprida").0;
        let long = "a".repeat(MAX_WITHOUT_TEXT / 2 - 10);
        assert_eq!(add(key, &format!(r"C:\1{long}")).unwrap(), Added::New(0));
        assert_eq!(add(key, &format!(r"C:\2{long}")).unwrap(), Added::New(1));
        assert_eq!(add(key, &format!(r"C:\3{long}")).unwrap(), Added::Full);
        assert_eq!(load(key).unwrap().len(), 2);
    }

    #[test]
    fn what_was_not_read_is_not_overwritten() {
        let key = TestKey::new("fora-estragada");
        key.spoil(NAME);
        assert!(add(&key.0, r"C:\Windows").is_err());
        assert!(remove(&key.0, r"C:\Windows").is_err());
        assert!(load(&key.0).is_err(), "what was there was replaced");
    }

    /// Another program may have written more than the service accepts.
    #[test]
    fn list_that_is_too_large_is_cut() {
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
    fn path_is_the_one_on_disk() {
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
