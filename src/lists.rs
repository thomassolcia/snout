//! Lists of texts, kept next to the preferences: the history, the favorites and the folders excluded from the search.

use crate::protocol::{MAX_WITHOUT, MAX_WITHOUT_TEXT};
use crate::shelf;
pub use crate::shelf::{load, save};
use std::io;

/// Where the folders the user does not want to see in searches are kept.
pub const EXCLUDED: &str = "Excluded";

/// Those folders, in the order they were taken out of the search. The service refuses a list over the limit, and then no search would work.
pub fn excluded(key: &str) -> io::Result<Vec<String>> {
    let mut folders = load(key, EXCLUDED)?;
    folders.truncate(MAX_WITHOUT);
    while folders.iter().map(String::len).sum::<usize>() > MAX_WITHOUT_TEXT {
        folders.pop();
    }
    Ok(folders)
}

/// The text on a single line and without extra spaces at the ends.
pub fn tidy(text: &str) -> String {
    text.replace(char::is_control, " ").trim().to_owned()
}

/// A place to keep lists for a test only, which goes away with it. It is not behind `cfg(test)` because the window's tests use it too, and to them this is an ordinary library.
pub struct TestKey(pub String);

impl TestKey {
    pub fn new(what: &str) -> Self {
        Self(shelf::spare(&format!(
            "snout-teste-{what}-{}",
            std::process::id()
        )))
    }

    /// Puts something that is not a list in `name`.
    pub fn spoil(&self, name: &str) {
        shelf::spoil(&self.0, name).unwrap();
    }
}

impl Drop for TestKey {
    fn drop(&mut self) {
        shelf::forget(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_list_round_trips() {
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
    fn what_is_not_a_list_errors_instead_of_looking_empty() {
        let key = TestKey::new("estragada");
        key.spoil("A");
        assert!(load(&key.0, "A").is_err());
    }

    #[test]
    fn text_becomes_a_single_line() {
        assert_eq!(tidy("  foto\tpraia\r\n"), "foto praia");
        assert_eq!(tidy("a\0b"), "a b");
        assert_eq!(tidy(" \t "), "");
    }
}
