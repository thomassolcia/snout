//! What the favorites screen shows, line by line, and how far each one can move.

use crate::favorites::Favorite;
use snout::kind::Kind;
use snout::text::{Text, plain};

/// The position of each filter in the texts and in the bar: first "All", then the kinds.
pub fn filter_place(kind: Option<Kind>) -> usize {
    kind.map_or(0, |kind| kind as usize + 1)
}

pub fn filter_name(t: &Text, kind: Option<Kind>) -> String {
    plain(t.filters[filter_place(kind)])
}

/// What the favorite is called: the name the user gave or the search itself. One that is only the filter takes its name.
pub fn title(t: &Text, this: &Favorite) -> String {
    let title = [&this.name, &this.search]
        .into_iter()
        .find(|s| !s.is_empty());
    title.map_or_else(|| filter_name(t, this.kind), String::clone)
}

/// The filter, unless the title already is it.
pub fn filter(t: &Text, this: &Favorite) -> Option<String> {
    let is_said = this.name.is_empty() && this.search.is_empty();
    let kind = this.kind.filter(|_| !is_said);
    kind.map(|kind| filter_name(t, Some(kind)))
}

/// What the title does not say: the search, if the title is a name, and the filter.
pub fn detail(t: &Text, this: &Favorite) -> String {
    let search = (!this.name.is_empty() && !this.search.is_empty()).then(|| this.search.clone());
    let parts: Vec<String> = search.into_iter().chain(filter(t, this)).collect();
    parts.join(" · ")
}

/// A line of the list, with the place of its favorite. A folder's line sits above the favorites in it, and its place is that of the first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Row {
    Folder(usize),
    One(usize),
}

impl Row {
    pub fn place(self) -> usize {
        let (Self::Folder(at) | Self::One(at)) = self;
        at
    }
}

/// `all` already comes with those of each folder together.
pub fn rows(all: &[Favorite]) -> Vec<Row> {
    let mut rows = Vec::with_capacity(all.len());
    let mut at = 0;
    for group in all.chunk_by(Favorite::is_beside) {
        if !group[0].folder.is_empty() {
            rows.push(Row::Folder(at));
        }
        rows.extend((at..).take(group.len()).map(Row::One));
        at += group.len();
    }
    rows
}

/// Whether the line can move up and whether it can move down. A favorite in a folder only moves inside it.
pub fn ways(all: &[Favorite], row: Row) -> [bool; 2] {
    let at = row.place();
    let mut start = 0;
    for group in all.chunk_by(Favorite::is_beside) {
        let end = start + group.len();
        if at < end {
            let is_inside = row == Row::One(at) && !group[0].folder.is_empty();
            return if is_inside {
                [at > start, at + 1 < end]
            } else {
                [start > 0, end < all.len()]
            };
        }
        start = end;
    }
    [false; 2]
}

/// Where this favorite, or its folder, is now.
pub fn find(all: &[Favorite], this: &Favorite, is_folder: bool) -> Option<Row> {
    let at = all.iter().position(|old| old.is_same(this))?;
    let first = all.iter().position(|old| old.is_beside(&all[at]));
    Some(match first.filter(|_| is_folder) {
        Some(first) => Row::Folder(first),
        None => Row::One(at),
    })
}

/// The folders that exist, in the order they appear.
pub fn folders(all: &[Favorite]) -> Vec<String> {
    let groups = all.chunk_by(Favorite::is_beside);
    let names = groups.map(|group| &group[0].folder);
    names.filter(|name| !name.is_empty()).cloned().collect()
}

/// Whether there is already another folder with the name this one would take.
pub fn is_taken(all: &[Favorite], this: &Favorite, name: &str) -> bool {
    let new = Favorite {
        folder: name.trim().to_owned(),
        ..this.clone()
    };
    let is_other = |old: &Favorite| old.is_beside(&new) && !old.is_beside(this);
    all.iter().any(is_other)
}

/// A name no folder has yet.
pub fn new_folder(t: &Text, all: &[Favorite]) -> String {
    let is_free = |name: &String| all.iter().all(|this| this.folder != *name);
    let first = std::iter::once(t.new_folder_name.to_owned());
    let mut names = first.chain((2..).map(|n| format!("{} {n}", t.new_folder_name)));
    names.find(is_free).unwrap_or_default()
}

/// The line as a screen reader says it.
pub fn spoken(t: &Text, all: &[Favorite], row: Row) -> String {
    let folder = |this: &Favorite| t.folder_row.replace('*', &this.folder);
    let this = &all[row.place()];
    if let Row::Folder(_) = row {
        return folder(this);
    }
    let mut parts = vec![title(t, this), detail(t, this)];
    if !this.folder.is_empty() {
        parts.push(folder(this));
    }
    parts.retain(|part| !part.is_empty());
    parts.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use snout::text::BOTH;

    #[test]
    fn screen_reader_hears_the_name_and_what_it_searches() {
        for t in BOTH {
            let of = |this: &Favorite| spoken(t, std::slice::from_ref(this), Row::One(0));
            let mut this = Favorite::new("fotos & praia", Some(Kind::Picture)).unwrap();
            let filter = detail(t, &this);
            assert_eq!(of(&this), format!("fotos & praia, {filter}"));
            this.name = "Férias".into();
            let line = format!("Férias, fotos & praia · {filter}");
            assert_eq!(of(&this), line);
            let plain = Favorite::new("contrato", None).unwrap();
            assert_eq!(of(&plain), "contrato");
            // Someone who cannot see that the line is indented needs to hear which folder it is in.
            this.folder = "2025".into();
            let folder = spoken(t, std::slice::from_ref(&this), Row::Folder(0));
            assert!(folder.ends_with("2025") && folder != "2025");
            assert_eq!(of(&this), format!("{line}, {folder}"));
        }
    }

    fn all(places: &[&str]) -> Vec<Favorite> {
        let one = |(at, folder): (usize, &&str)| Favorite {
            folder: (*folder).to_owned(),
            ..Favorite::new(&at.to_string(), None).unwrap()
        };
        places.iter().enumerate().map(one).collect()
    }

    #[test]
    fn folder_gets_a_line_above_its_favorites() {
        let all = all(&["", "a", "a", "", "b"]);
        let expected = [
            Row::One(0),
            Row::Folder(1),
            Row::One(1),
            Row::One(2),
            Row::One(3),
            Row::Folder(4),
            Row::One(4),
        ];
        assert_eq!(rows(&all), expected);
        assert_eq!(rows(&[]), []);
        for (row, can) in expected.into_iter().zip([
            [false, true],
            [true, true],
            // Inside the folder, only up to its ends.
            [false, true],
            [true, false],
            [true, true],
            [true, false],
            [false, false],
        ]) {
            assert_eq!(ways(&all, row), can, "{row:?}");
        }
    }

    #[test]
    fn new_folder_does_not_repeat_a_name() {
        for t in BOTH {
            let first = new_folder(t, &[]);
            assert_eq!(first, t.new_folder_name);
            let second = new_folder(t, &all(&["", &first]));
            assert_eq!(second, format!("{first} 2"));
            assert_eq!(new_folder(t, &all(&[&second])), first);
        }
    }

    #[test]
    fn line_is_found_after_moving() {
        let all = all(&["", "a", "a", "b"]);
        assert_eq!(find(&all, &all[2], false), Some(Row::One(2)));
        assert_eq!(find(&all, &all[2], true), Some(Row::Folder(1)));
        // One that is in no folder has no folder line.
        assert_eq!(find(&all, &all[0], true), Some(Row::One(0)));
        let gone = Favorite::new("outro", None).unwrap();
        assert_eq!(find(&all, &gone, false), None);
        assert_eq!(folders(&all), ["a", "b"]);
        // Capitals do not make another folder, and its own name is not taken.
        assert!(is_taken(&all, &all[1], " B "));
        assert!(!is_taken(&all, &all[1], "A") && !is_taken(&all, &all[1], "c"));
    }
}
