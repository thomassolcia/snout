//! What the screen for renaming several items says about each name, and the change of all of them. The rules for names are in `batch.rs`, which belongs to both systems.

use super::form::{Item, State};
use super::screen::{News, Post};
use super::{actions, line, work};
use crate::batch::{self, Flaw, Step, Wrong, is_changed};
use snout::protocol::Row;
use snout::runs;
use snout::text::text;
use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

/// More items than this could not be rechecked on each letter.
pub const MOST: usize = 5000;

/// Why none changed.
#[derive(Clone, Debug, PartialEq)]
pub struct Failure {
    /// The item where it stopped and the name it would have had.
    pub name: String,
    pub to: String,
    pub error: i32,
    /// The ones that had already changed went back to their old names.
    pub is_undone: bool,
}

/// How many changed, or why none did.
pub type Reply = Result<usize, Failure>;

fn place(path: &[u8]) -> &Path {
    Path::new(OsStr::from_bytes(path))
}

fn moved(row: &Row, name: &str) -> Vec<u8> {
    let new = Row {
        name: name.into(),
        ..row.clone()
    };
    new.path()
}

/// What is wrong with each new name.
pub fn flaws(rows: &[Row], names: &[String]) -> Vec<Option<Flaw>> {
    let exists = |path: &[u8]| fs::symlink_metadata(place(path)).is_ok();
    let mut out = batch::check(rows, names, exists);
    for (flaw, (row, name)) in out.iter_mut().zip(rows.iter().zip(names)) {
        // On a USB stick, `Foto` and `foto` are the same file, and what is in the place is itself.
        let is_itself = || actions::is_same(place(&row.path()), place(&moved(row, name)));
        if *flaw == Some(Flaw::Taken) && is_itself() {
            *flaw = None;
        }
    }
    out
}

fn why(flaw: Flaw) -> String {
    let t = text();
    match flaw {
        Flaw::Empty => t.flaw_empty.to_owned(),
        Flaw::Letter(letter) => t.flaw_sign.replace('*', letter.encode_utf8(&mut [0; 4])),
        Flaw::Reserved => t.flaw_dots.to_owned(),
        Flaw::TooLong => t.flaw_big.to_owned(),
        Flaw::Twice => t.flaw_twice.to_owned(),
        Flaw::Taken => t.flaw_taken.to_owned(),
    }
}

/// The lines of the list: the current name and what it is going to be.
pub fn items(rows: &[Row], names: Vec<String>, flaws: &[Option<Flaw>]) -> Vec<Item> {
    let item = |((row, name), flaw): ((&Row, String), &Option<Flaw>)| Item {
        name: line::shown(&row.name),
        state: match flaw {
            Some(flaw) => State::Wrong(why(*flaw)),
            None if is_changed(row, &name) => State::Next,
            None => State::Same,
        },
        more: name,
        ..Item::default()
    };
    rows.iter().zip(names).zip(flaws).map(item).collect()
}

/// What could not be understood in what is written.
pub fn unread(wrong: &Wrong) -> String {
    match wrong {
        Wrong::Piece(piece) => text().rename_piece.replace('*', piece),
        Wrong::Find => text().rename_find.to_owned(),
    }
}

/// The problem of the chosen line or the first there is and, with none, how many names are going to change.
pub fn news(items: &[Item], chosen: Option<usize>) -> (String, bool) {
    let t = text();
    let wrong = |item: &Item| match &item.state {
        State::Wrong(why) => {
            let line = t.rename_flaw.replace('#', why);
            Some(line.replacen('*', &item.name, 1))
        }
        _ => None,
    };
    let of_chosen = chosen.and_then(|at| wrong(items.get(at)?));
    if let Some(line) = of_chosen.or_else(|| items.iter().find_map(wrong)) {
        return (line, true);
    }
    let line = match items
        .iter()
        .filter(|item| item.state == State::Next)
        .count()
    {
        0 => t.rename_none.to_owned(),
        1 => t.rename_one.to_owned(),
        many => t.rename_count.replace('*', &line::number(many as u64)),
    };
    (line, false)
}

/// Applies the new names to all or none: if one fails, those that already changed go back. The opens counted in `home` go along.
pub fn start(rows: Vec<Row>, names: Vec<String>, home: &str, post: &Post) {
    let (home, post) = (home.to_owned(), post.clone());
    work::begin(move || {
        let reply = change(&rows, &names);
        if reply.is_ok() {
            let moves = rows
                .iter()
                .zip(&names)
                .filter(|(row, name)| is_changed(row, name));
            let moves: Vec<_> = moves
                .map(|(row, name)| (row.path(), moved(row, name)))
                .collect();
            runs::rename_many(&home, moves.iter());
        }
        post.send(News::Renamed(reply));
    });
}

fn run(step: &Step) -> Result<(), i32> {
    actions::shift_name(place(&step.path), place(&step.target()))
}

fn change(rows: &[Row], names: &[String]) -> Reply {
    let mut spares = 0;
    let steps = batch::steps(rows, names, || {
        spares += 1;
        format!(".snout-{}-{spares}", std::process::id())
    });
    for (done, step) in steps.iter().enumerate() {
        let Err(error) = run(step) else { continue };
        let mut first = step;
        // If it stopped on a temporary name, the one that matters is the item that had it.
        while let Some(before) = steps[..done].iter().find(|one| one.target() == first.path) {
            first = before;
        }
        // One that cannot go back does not hold up the others.
        let back = steps[..done].iter().rev().map(|step| run(&step.back()));
        let is_undone = back.filter(Result::is_err).count() == 0;
        let name = first.path.rsplit(|b| *b == b'/').next().unwrap_or(&[]);
        return Err(Failure {
            name: line::shown(name),
            to: line::shown(&step.name),
            error,
            is_undone,
        });
    }
    let pairs = rows.iter().zip(names);
    Ok(pairs.filter(|(row, name)| is_changed(row, name)).count())
}

#[cfg(test)]
mod tests {
    use super::super::trash::tests::{Room, row};
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn change(room: &Room, pairs: &[(&str, &str)]) -> Reply {
        let rows: Vec<Row> = pairs
            .iter()
            .map(|(old, _)| row(&room.0.join(old)))
            .collect();
        let names: Vec<String> = pairs.iter().map(|(_, new)| new.to_string()).collect();
        super::change(&rows, &names)
    }

    fn read(room: &Room, name: &str) -> String {
        fs::read_to_string(room.0.join(name)).unwrap_or_else(|error| error.to_string())
    }

    #[test]
    fn swaps_reach_the_disk() {
        let room = Room::new("nomes");
        for name in ["a", "b", "c", "ç d", "pasta/a", "pasta/b"] {
            room.put(name, name);
        }
        let done = change(
            &room,
            &[
                ("a", "b"),
                ("b", "a"),
                ("c", "c"),
                ("ç d", "É"),
                ("pasta", "outra"),
                ("pasta/a", "1"),
            ],
        );
        assert_eq!(done, Ok(5));
        for (name, wanted) in [
            ("a", "b"),
            ("b", "a"),
            ("c", "c"),
            ("É", "ç d"),
            ("outra/1", "pasta/a"),
            ("outra/b", "pasta/b"),
        ] {
            assert_eq!(read(&room, name), wanted);
        }
        let all = fs::read_dir(&room.0).unwrap().flatten();
        let mut all: Vec<_> = all.map(|entry| entry.file_name()).collect();
        all.sort();
        assert_eq!(all, ["a", "b", "c", "casa", "outra", "É"]);
    }

    #[test]
    fn if_one_fails_all_go_back() {
        let room = Room::new("nomes-voltam");
        for name in ["a", "b", "c", "dono"] {
            room.put(name, name);
        }
        let failed = change(&room, &[("a", "b"), ("b", "a"), ("c", "dono")]);
        let wanted = Failure {
            name: "c".to_owned(),
            to: "dono".to_owned(),
            error: libc::EEXIST,
            is_undone: true,
        };
        assert_eq!(failed, Err(wanted));
        for name in ["a", "b", "c", "dono"] {
            assert_eq!(read(&room, name), name);
        }
        // In a locked folder nothing changes, and the reason is another.
        room.put("cofre/x", "x");
        let safe = room.0.join("cofre");
        fs::set_permissions(&safe, fs::Permissions::from_mode(0o500)).unwrap();
        let failed = change(&room, &[("cofre/x", "y"), ("a", "z")]);
        fs::set_permissions(&safe, fs::Permissions::from_mode(0o700)).unwrap();
        // SAFETY: the call only says who is running the test. For the administrator there is no locked folder.
        if unsafe { libc::geteuid() } != 0 {
            let failure = failed.unwrap_err();
            assert_eq!((failure.error, failure.is_undone), (libc::EACCES, true));
            assert_eq!(read(&room, "a"), "a");
        }
    }

    #[test]
    fn lines_say_what_changes_and_what_prevents_it() {
        let room = Room::new("nomes-linhas");
        for name in ["a", "b", "c", "dono"] {
            room.put(name, name);
        }
        let rows = ["a", "b", "c"].map(|name| row(&room.0.join(name)));
        let lines = |names: [&str; 3]| {
            let names = names.map(str::to_owned).to_vec();
            let flaws = flaws(&rows, &names);
            items(&rows, names, &flaws)
        };
        let t = text();
        assert_eq!(
            news(&lines(["a", "b", "c"]), None),
            (t.rename_none.to_owned(), false)
        );
        assert_eq!(
            news(&lines(["a", "x", "c"]), None),
            (t.rename_one.to_owned(), false)
        );
        assert!(news(&lines(["y", "x", "c"]), None).0.starts_with('2'));
        let bad = lines(["dono", "x", "../c"]);
        assert_eq!(bad[1].state, State::Next);
        let [first, last] = [None, Some(2)].map(|chosen| news(&bad, chosen));
        assert!(first.1 && first.0.contains(t.flaw_taken), "{}", first.0);
        assert!(last.0.contains(&why(Flaw::Letter('/'))), "{}", last.0);
        // A name with the symbols the texts use shows whole.
        let odd = Item {
            name: "a*#".to_owned(),
            state: State::Wrong("motivo".to_owned()),
            ..Item::default()
        };
        assert!(news(&[odd], None).0.contains("“a*#”"));
    }
}
