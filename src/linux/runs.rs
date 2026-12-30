//! How many times each item was opened through Snout, and when the last time was. On Windows this is kept in the registry, one value per path.
//!
//! Here it is a single file, in the user's preferences folder. Each item is the count, the date and the path, and ends in a zero, which is the only byte a path cannot contain. Whoever changes the file rereads it whole and replaces it in one go, with the folder locked, so two windows do not lose each other's counts.

use crate::shelf;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const NAME: &str = "opened";
/// Only exists if the user asked not to count.
const OFF: &str = "KeepOpened";
/// How many items the count is kept for. Beyond that, the ones that went longest without being opened are dropped.
const MOST: usize = 5000;
const SPARE: usize = 500;
/// With all the items and the longest Linux path in each, it does not go past this.
const LARGEST: u64 = 24 << 20;

/// The folder where the user's counts are kept.
pub fn home() -> String {
    shelf::home()
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Run {
    pub count: u32,
    /// In seconds since 1970.
    pub last: u64,
}

fn place(key: &str) -> PathBuf {
    Path::new(key).join(NAME)
}

/// `3 1735000000 /casa/foto.jpg`. From the second space on it is all path.
fn parse(raw: &[u8]) -> Option<(Vec<u8>, Run)> {
    let mut parts = raw.splitn(3, |byte| *byte == b' ');
    let mut number = || str::from_utf8(parts.next()?).ok()?.parse::<u64>().ok();
    let (count, last) = (u32::try_from(number()?).ok()?, number()?);
    let path = parts.next().filter(|path| !path.is_empty())?;
    Some((path.to_vec(), Run { count, last }))
}

fn read(key: &str) -> io::Result<HashMap<Vec<u8>, Run>> {
    let file = match File::open(place(key)) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(HashMap::new()),
        file => file?,
    };
    let mut raw = Vec::new();
    file.take(LARGEST).read_to_end(&mut raw)?;
    Ok(raw.split(|byte| *byte == 0).filter_map(parse).collect())
}

fn write(key: &str, all: &HashMap<Vec<u8>, Run>) -> io::Result<()> {
    let mut raw = Vec::new();
    for (path, run) in all {
        raw.extend(format!("{} {} ", run.count, run.last).bytes());
        raw.extend(path);
        raw.push(0);
    }
    shelf::write(&place(key), &raw)
}

/// Rereads, changes and writes, with no one in between. `job` says whether it changed anything.
fn change(key: &str, job: impl FnOnce(&mut HashMap<Vec<u8>, Run>) -> bool) -> io::Result<()> {
    fs::create_dir_all(key)?;
    // Closing the folder unlocks it.
    let folder = File::open(key)?;
    folder.lock()?;
    let mut all = read(key)?;
    if job(&mut all) {
        write(key, &all)?;
    }
    Ok(())
}

pub fn get(key: &str, path: &[u8]) -> Run {
    all(key).remove(path).unwrap_or_default()
}

/// Everything that has been opened, by path.
pub fn all(key: &str) -> HashMap<Vec<u8>, Run> {
    read(key).unwrap_or_default()
}

/// Counts one more opening of each, if the user has not turned counting off.
pub fn add<'a>(key: &str, paths: impl IntoIterator<Item = &'a [u8]>) -> io::Result<()> {
    if !is_on(key) {
        return Ok(());
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let last = now.map_or(0, |now| now.as_secs());
    change(key, |all| {
        for path in paths {
            let run = all.entry(path.to_vec()).or_default();
            (run.count, run.last) = (run.count.saturating_add(1), last);
        }
        if all.len() > MOST {
            let mut dates: Vec<u64> = all.values().map(|run| run.last).collect();
            dates.sort_unstable();
            let first = dates[dates.len() - (MOST - SPARE)];
            all.retain(|_, run| run.last >= first);
        }
        true
    })
}

/// The item was renamed, and the count goes with it.
pub fn rename(key: &str, from: &[u8], to: &[u8]) {
    rename_many(key, [(from.to_vec(), to.to_vec())].iter());
}

/// Several at once, which may be swapping names with each other.
pub fn rename_many<'a>(key: &str, moves: impl Iterator<Item = &'a (Vec<u8>, Vec<u8>)>) {
    if is_empty(key) {
        return;
    }
    _ = change(key, |all| {
        let known = moves.filter_map(|(old, new)| Some((new.clone(), all.remove(old)?)));
        let known: Vec<_> = known.collect();
        let is_new = !known.is_empty();
        all.extend(known);
        is_new
    });
}

pub fn is_empty(key: &str) -> bool {
    fs::metadata(place(key)).is_ok_and(|about| about.len() == 0) || !place(key).exists()
}

/// Changes whenever the counts change, so a window knows whether another one counted something.
pub fn stamp(key: &str) -> Option<SystemTime> {
    fs::metadata(place(key)).ok()?.modified().ok()
}

pub fn clear(key: &str) -> io::Result<()> {
    shelf::write(&place(key), &[])
}

/// Whether openings are counted, which is the case until someone turns it off.
pub fn is_on(key: &str) -> bool {
    shelf::number(key, OFF) != Some(0)
}

pub fn turn(key: &str, is_on: bool) -> io::Result<()> {
    shelf::keep(key, OFF, (!is_on).then_some(0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lists::TestKey;

    #[test]
    fn each_opening_counts_and_stays_with_the_item() {
        let key = TestKey::new("aberturas");
        let key = &key.0;
        // A name on Linux may have spaces, line breaks and bytes that are not text.
        let paths: [&[u8]; 4] = ["/ação 🎉.txt".as_bytes(), b"/", b"/a\nb  c", b"/\xFF.txt"];
        assert!(is_empty(key) && all(key).is_empty());
        assert_eq!((get(key, paths[0]), stamp(key)), (Run::default(), None));
        add(key, paths).unwrap();
        add(key, [paths[0]]).unwrap();
        assert_eq!(paths.map(|path| get(key, path).count), [2, 1, 1, 1]);
        assert!(get(key, paths[0]).last > 1_700_000_000);
        assert!(!is_empty(key) && all(key).len() == 4 && stamp(key).is_some());
        rename(key, paths[0], b"/b.txt");
        assert_eq!(get(key, paths[0]), Run::default());
        assert_eq!(get(key, b"/b.txt").count, 2);
        let moves = [("b.txt", "c"), ("c", "b.txt"), ("x", "y")];
        let moves = moves.map(|(old, new)| [old, new].map(|n| format!("/{n}").into_bytes()));
        rename_many(key, moves.map(|[old, new]| (old, new)).iter());
        assert_eq!(get(key, b"/c").count, 2);
        assert_eq!(get(key, b"/b.txt"), Run::default());
        rename(key, b"/nunca.txt", b"/");
        assert_eq!(get(key, b"/").count, 1);
        clear(key).unwrap();
        assert!(is_empty(key));
        clear(key).unwrap();
    }

    #[test]
    fn different_windows_do_not_lose_the_count() {
        const TIMES: u32 = 50;
        let key = TestKey::new("aberturas-juntas");
        let key = &key.0;
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    for _ in 0..TIMES {
                        add(key, [&b"/a"[..]]).unwrap();
                    }
                });
            }
        });
        assert_eq!(get(key, b"/a").count, TIMES * 4);
        assert_eq!(fs::read_dir(key).unwrap().count(), 1, "a draft was left");
    }

    #[test]
    fn turned_off_keeps_nothing_more() {
        let key = TestKey::new("sem-aberturas");
        let key = &key.0;
        assert!(is_on(key));
        turn(key, false).unwrap();
        assert!(!is_on(key));
        add(key, [&b"/a"[..]]).unwrap();
        assert!(is_empty(key));
        turn(key, true).unwrap();
        add(key, [&b"/a"[..]]).unwrap();
        assert_eq!(get(key, b"/a").count, 1);
    }

    #[test]
    fn full_list_drops_the_ones_longest_unopened() {
        let key = TestKey::new("muitas-aberturas");
        let key = &key.0;
        let path = |n: usize| format!("/{n}").into_bytes();
        let run = |n: usize| Run {
            count: 9,
            last: n as u64 + 1,
        };
        fs::create_dir_all(key).unwrap();
        write(key, &(0..MOST).map(|n| (path(n), run(n))).collect()).unwrap();
        add(key, [&path(MOST)[..]]).unwrap();
        let all = all(key);
        assert_eq!(all.len(), MOST - SPARE);
        assert!(!all.contains_key(&path(0)));
        assert_eq!(all[&path(MOST)].count, 1);
        assert_eq!(all[&path(MOST - 1)].count, 9);
    }

    /// The file belongs to the user, and may have been tampered with. Whatever is not a count is left out, without taking the others with it.
    #[test]
    fn broken_line_does_not_take_the_others() {
        let key = TestKey::new("aberturas-estragadas");
        fs::create_dir_all(&key.0).unwrap();
        fs::write(place(&key.0), b"lixo\x003 5 /a\0-1 2 /b\x001 2 \x001 2\0").unwrap();
        let wanted = Run { count: 3, last: 5 };
        assert_eq!(all(&key.0), HashMap::from([(b"/a".to_vec(), wanted)]));
    }
}
