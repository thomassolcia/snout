//! Where preferences are kept on Linux: a folder of the user's, with a text file for each list and one for the numbers. It stands in for the Windows registry, with the same functions.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

/// In bytes, far more than our lists ever reach. Any of the user's programs can write there.
const LARGEST: u64 = 1 << 20;
const NUMBERS: &str = "settings";

/// Snout's preferences folder.
pub fn home() -> String {
    let place = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    let base = place("XDG_CONFIG_HOME").map(PathBuf::from);
    let base =
        base.unwrap_or_else(|| PathBuf::from(place("HOME").unwrap_or_default()).join(".config"));
    base.join("snout").to_string_lossy().into_owned()
}

/// The folder for what Snout can make again.
pub fn cache() -> PathBuf {
    let named = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from);
    let named = named.filter(|path| path.is_absolute());
    let usual = || std::env::home_dir().unwrap_or_default().join(".cache");
    named.unwrap_or_else(usual).join("snout")
}

/// The folder the system gives each user while they use the computer, which other accounts cannot open. Without one, the preferences folder will do.
pub fn runtime() -> PathBuf {
    let given = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    let usual = format!("/run/user/{}", me());
    let mut all = given.into_iter().chain([usual.into()]);
    let folder = all.find(|folder| is_mine(folder));
    folder.unwrap_or_else(|| home().into())
}

fn me() -> u32 {
    // SAFETY: the call takes nothing.
    unsafe { libc::getuid() }
}

/// Whether the folder exists and belongs to this account. With `runuser` and the like, what the environment says still refers to the caller.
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

/// Writes alongside and swaps in one go, so whoever is reading never sees a half-written file.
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
    // The history says what the user searches for, and that is none of the other accounts' business.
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

/// A list that does not exist yet is an empty list. One that exists and could not be read is an error, so no one writes over it.
pub fn load(key: &str, name: &str) -> io::Result<Vec<String>> {
    let text = read(&place(key, name))?;
    let lines = text.lines().filter(|line| !line.is_empty());
    Ok(lines.map(str::to_owned).collect())
}

/// The texts cannot be empty or have a line break inside, which is what separates them.
pub fn save(key: &str, name: &str, texts: &[String]) -> io::Result<()> {
    let text: String = texts.iter().flat_map(|text| [text, "\n"]).collect();
    write(&place(key, name), text.as_bytes())
}

/// `None` if no one has changed it, or if what is there is not a number.
pub fn number(key: &str, name: &str) -> Option<u32> {
    let lines = load(key, NUMBERS).ok()?;
    let found = lines.iter().find_map(|line| {
        let (own, value) = line.split_once('=')?;
        (own.trim() == name).then(|| value.trim())
    });
    found?.parse().ok()
}

/// Keeps the number or, without one, goes back to Snout's factory default. The other lines, even the ones this version does not know, stay as they are.
pub fn keep(key: &str, name: &str, value: Option<u32>) -> io::Result<()> {
    let mut lines = load(key, NUMBERS)?;
    lines.retain(|line| {
        line.split_once('=')
            .is_none_or(|(own, _)| own.trim() != name)
    });
    lines.extend(value.map(|value| format!("{name}={value}")));
    save(key, NUMBERS, &lines)
}

/// A folder for a test to use and delete.
pub fn spare(name: &str) -> String {
    let path = std::env::temp_dir().join(name);
    path.to_string_lossy().into_owned()
}

/// Puts something that is not text in place of a list. Only the tests use it.
pub fn spoil(key: &str, name: &str) -> io::Result<()> {
    fs::create_dir_all(key)?;
    fs::write(place(key, name), [0xFF, 0xFE, 7])
}

/// Deletes the whole folder.
pub fn forget(key: &str) {
    _ = fs::remove_dir_all(key);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lists::TestKey;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn number_round_trips_and_goes_away_at_the_factory_default() {
        let key = TestKey::new("numero");
        assert_eq!(number(&key.0, "Um"), None);
        // Removing what was never there is not an error.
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
    fn only_the_user_reads_what_was_saved() {
        let key = TestKey::new("segredo");
        save(&key.0, "History", &["presente da Ana".to_owned()]).unwrap();
        let mode = fs::metadata(place(&key.0, "History")).unwrap();
        assert_eq!(mode.permissions().mode() & 0o777, 0o600);
        // The write's draft file is not left behind.
        assert_eq!(fs::read_dir(&key.0).unwrap().count(), 1);
    }
}
