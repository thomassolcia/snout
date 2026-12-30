//! The searches the user chose to keep.
//!
//! Unlike the history, here nothing comes in or goes out on its own. So a full list refuses the next one instead of forgetting the first, and one that could not be read is never overwritten.

use crate::lists;
use snout::fold::folded;
use snout::kind::Kind;
use snout::terms::ignores_case;
use std::io;

/// More than this does not fit in a menu without scrolling.
pub const MOST: usize = 30;
/// What still shows whole in a menu line.
pub const LONGEST_NAME: usize = 60;
const NAME: &str = "Favorites";
/// Starts the line of a favorite with a name. A version from before names does not know this mark and leaves the line as it is, instead of taking the name as part of the search.
const NAMED: &str = "named";
/// Starts the line of a favorite that is in a folder, even before the name, and for the same reason.
const INSIDE: &str = "in";

/// A search and the bar filter that was in effect with it.
#[derive(Clone, Debug, PartialEq)]
pub struct Favorite {
    /// Empty until the user picks one.
    pub name: String,
    /// The folder it is in, or empty. A folder does not exist on its own: it is what its favorites say.
    pub folder: String,
    pub search: String,
    pub kind: Option<Kind>,
}

/// A favorite that has just been removed and the place it was in. Whoever changes their mind gets both back, with the name.
#[derive(Debug, PartialEq)]
pub struct Lost {
    favorite: Favorite,
    at: usize,
}

#[derive(Debug, PartialEq)]
pub enum Change {
    Added,
    Removed,
    /// Nothing changed, because no more fit.
    Full,
}

impl Favorite {
    /// `None` if the window is showing everything, because then there is nothing to keep.
    pub fn new(search: &str, kind: Option<Kind>) -> Option<Self> {
        let search = lists::tidy(search);
        (!search.is_empty() || kind.is_some()).then_some(Self {
            name: String::new(),
            folder: String::new(),
            search,
            kind,
        })
    }

    /// A name equal to the search says nothing new, and once saved it would be left behind.
    fn named(self, name: &str) -> Self {
        let mut name = lists::tidy(name);
        if name == self.search {
            name.clear();
        }
        Self { name, ..self }
    }

    /// Whether the two find the same things, under any name. Capitals and accents do not change a search, unless it asks.
    pub fn is_same(&self, other: &Self) -> bool {
        let is_like = || folded(self.search.as_bytes()) == folded(other.search.as_bytes());
        self.kind == other.kind
            && (self.search == other.search || (is_like() && ignores_case(&self.search)))
    }

    /// Whether the two are in the same folder.
    pub fn is_beside(&self, other: &Self) -> bool {
        !self.folder.is_empty() && is_same_folder(&self.folder, &other.folder)
    }

    fn encode(&self) -> String {
        let mut line = format!("{}\t{}", tag(self.kind), self.search);
        for (mark, value) in [(NAMED, &self.name), (INSIDE, &self.folder)] {
            if !value.is_empty() {
                line = format!("{mark}\t{value}\t{line}");
            }
        }
        line
    }

    fn decode(line: &str) -> Option<Self> {
        let (folder, line) = marked(line, INSIDE)?;
        let (name, line) = marked(line, NAMED)?;
        let (first, rest) = line.split_once('\t')?;
        // The last kind is that of everything that has no filter in the bar.
        let kinds = Kind::ALL[..8].iter().copied().map(Some);
        let kind = std::iter::once(None)
            .chain(kinds)
            .find(|kind| tag(*kind) == first)?;
        let this = Self::new(rest, kind)?.named(name);
        Some(Self {
            folder: lists::tidy(folder),
            ..this
        })
    }
}

/// What the mark at the start of the line says, if it is there, and the rest of the line.
fn marked<'a>(line: &'a str, mark: &str) -> Option<(&'a str, &'a str)> {
    match line.split_once('\t')? {
        (first, rest) if first == mark => rest.split_once('\t'),
        _ => Some(("", line)),
    }
}

/// As in a search, capitals and accents do not make another folder.
fn is_same_folder(a: &str, b: &str) -> bool {
    folded(a.as_bytes()) == folded(b.as_bytes())
}

/// Those outside folders, one by one, and each whole folder in the place of its first.
type Groups = Vec<Vec<Favorite>>;

fn gathered(all: impl IntoIterator<Item = Favorite>) -> Groups {
    let mut groups = Groups::new();
    for this in all {
        match groups.iter_mut().find(|group| group[0].is_beside(&this)) {
            Some(group) => group.push(this),
            None => groups.push(vec![this]),
        }
    }
    groups
}

/// The name of the filter in the registry. These names cannot change, otherwise the favorites of existing users are lost.
fn tag(kind: Option<Kind>) -> &'static str {
    match kind {
        None => "all",
        Some(Kind::Folder) => "folder",
        Some(Kind::Document) => "document",
        Some(Kind::Picture) => "picture",
        Some(Kind::Video) => "video",
        Some(Kind::Audio) => "audio",
        Some(Kind::Archive) => "archive",
        Some(Kind::Program) => "program",
        Some(Kind::Code) => "code",
        Some(Kind::Other) => "other",
    }
}

/// In the order they were saved or in the one the user chose, with those of a folder always together.
pub fn load(key: &str) -> io::Result<Vec<Favorite>> {
    let lines = lists::load(key, NAME)?;
    let all = lines.iter().filter_map(|line| Favorite::decode(line));
    Ok(gathered(all).into_iter().flatten().collect())
}

/// The place of this one among the saved lines. A line this version does not understand belongs to nobody, and stays as it is because it may be from a newer one.
fn place(lines: &[String], this: &Favorite) -> Option<usize> {
    let is_this = |line: &String| Favorite::decode(line).is_some_and(|old| old.is_same(this));
    lines.iter().position(is_this)
}

/// Saves it, or removes it if it was already saved. The last one removed stays in `lost`, and comes back the same if saved again.
pub fn toggle(key: &str, this: &Favorite, lost: &mut Option<Lost>) -> io::Result<Change> {
    if let Some(gone) = remove(key, this)? {
        *lost = Some(gone);
        return Ok(Change::Removed);
    }
    let mut lines = lists::load(key, NAME)?;
    if lines.len() >= MOST {
        return Ok(Change::Full);
    }
    match lost.take_if(|lost| lost.favorite.is_same(this)) {
        Some(old) => lines.insert(old.at.min(lines.len()), old.favorite.encode()),
        None => lines.push(this.encode()),
    }
    lists::save(key, NAME, &lines)?;
    Ok(Change::Added)
}

/// `None` if it was not saved anymore.
pub fn remove(key: &str, this: &Favorite) -> io::Result<Option<Lost>> {
    let mut lines = lists::load(key, NAME)?;
    let Some(at) = place(&lines, this) else {
        return Ok(None);
    };
    let favorite = Favorite::decode(&lines[at]);
    // Another program may have written the same one twice.
    while let Some(at) = place(&lines, this) {
        lines.remove(at);
    }
    lists::save(key, NAME, &lines)?;
    Ok(favorite.map(|favorite| Lost { favorite, at }))
}

/// Gives a name, or removes the one it had if `name` is blank. `None` if it is no longer saved.
pub fn rename(key: &str, this: &Favorite, name: &str) -> io::Result<Option<Favorite>> {
    let mut lines = lists::load(key, NAME)?;
    let Some(at) = place(&lines, this) else {
        return Ok(None);
    };
    let new = this.clone().named(name);
    lines[at] = new.encode();
    lists::save(key, NAME, &lines)?;
    Ok(Some(new))
}

/// Changes the order or the folders. `change` returns whether it touched anything. A line this version does not understand stays where it was.
fn arrange(key: &str, change: impl FnOnce(&mut Groups) -> bool) -> io::Result<bool> {
    let mut lines = lists::load(key, NAME)?;
    let (places, all): (Vec<_>, Vec<_>) = lines
        .iter()
        .enumerate()
        .filter_map(|(at, line)| Some((at, Favorite::decode(line)?)))
        .unzip();
    let mut groups = gathered(all);
    if !change(&mut groups) {
        return Ok(false);
    }
    for (at, this) in places.into_iter().zip(groups.into_iter().flatten()) {
        lines[at] = this.encode();
    }
    lists::save(key, NAME, &lines)?;
    Ok(true)
}

/// Which group this one is in, and where in it.
fn find(groups: &Groups, this: &Favorite) -> Option<(usize, usize)> {
    let mut places = groups.iter().enumerate();
    places.find_map(|(at, group)| Some((at, group.iter().position(|old| old.is_same(this))?)))
}

/// Swaps places with the neighbor above or below. One already at the end stays where it is.
fn step<T>(all: &mut [T], at: usize, is_up: bool) -> bool {
    let other = if is_up {
        at.checked_sub(1)
    } else {
        Some(at + 1).filter(|other| *other < all.len())
    };
    if let Some(other) = other {
        all.swap(at, other);
    }
    other.is_some()
}

/// One that is in a folder only moves inside it, and one that is outside goes over the whole folder.
pub fn shift(key: &str, this: &Favorite, is_up: bool) -> io::Result<()> {
    let moved = arrange(key, |groups| match find(groups, this) {
        Some((at, inside)) if !groups[at][inside].folder.is_empty() => {
            step(&mut groups[at], inside, is_up)
        }
        Some((at, _)) => step(groups, at, is_up),
        None => false,
    });
    moved.map(drop)
}

/// Like the above, with the folder this one is in.
pub fn shift_folder(key: &str, this: &Favorite, is_up: bool) -> io::Result<()> {
    let moved = arrange(key, |groups| {
        find(groups, this).is_some_and(|(at, _)| step(groups, at, is_up))
    });
    moved.map(drop)
}

/// Puts it at the end of a folder, which comes to exist if it did not yet, or takes it out of the one it was in if `folder` is empty.
pub fn file(key: &str, this: &Favorite, folder: &str) -> io::Result<()> {
    let folder = lists::tidy(folder);
    let moved = arrange(key, |groups| {
        let Some((mut at, inside)) = find(groups, this) else {
            return false;
        };
        let mut this = groups[at].remove(inside);
        if groups[at].is_empty() {
            groups.remove(at);
        } else {
            // One that leaves a folder lands right below it.
            at += 1;
        }
        this.folder = folder;
        match groups.iter_mut().find(|group| group[0].is_beside(&this)) {
            Some(group) => {
                // The name written differently must not split the folder.
                this.folder.clone_from(&group[0].folder);
                group.push(this);
            }
            None => groups.insert(at, vec![this]),
        }
        true
    });
    moved.map(drop)
}

/// Renames a folder or, with `to` empty, dissolves it without losing any favorite. Returns `false` if it no longer exists or if there is already another with the new name, because the two would become one.
pub fn rename_folder(key: &str, from: &str, to: &str) -> io::Result<bool> {
    let to = lists::tidy(to);
    arrange(key, |groups| {
        let is_taken = !is_same_folder(from, &to)
            && !to.is_empty()
            && groups.iter().any(|g| is_same_folder(&g[0].folder, &to));
        let group = groups
            .iter_mut()
            .find(|group| !group[0].folder.is_empty() && is_same_folder(&group[0].folder, from));
        let Some(group) = group.filter(|_| !is_taken) else {
            return false;
        };
        for this in group {
            this.folder.clone_from(&to);
        }
        true
    })
}

#[cfg(test)]
#[cfg(test)]
mod tests {
    use super::*;
    use crate::lists::TestKey;

    fn of(search: &str, kind: Option<Kind>) -> Favorite {
        Favorite::new(search, kind).unwrap()
    }

    /// With nothing to change one's mind about.
    fn toggle(key: &str, this: &Favorite) -> io::Result<Change> {
        super::toggle(key, this, &mut None)
    }

    #[test]
    fn case_only_counts_in_a_search_that_asks() {
        let is_same = |a, b| of(a, None).is_same(&of(b, None));
        assert!(is_same("Praia", "praia"));
        assert!(is_same("case:<Praia>", "case:<Praia>"));
        assert!(!is_same("case:<Praia>", "case:<praia>"));
        assert!(!is_same("a case:Praia", "a case:praia"));
    }

    fn searches(key: &str) -> Vec<String> {
        load(key).unwrap().into_iter().map(|f| f.search).collect()
    }

    #[test]
    fn name_round_trips_and_a_blank_one_disappears() {
        let key = &TestKey::new("favoritos-nome").0;
        let photos = of("fotos\\praia", Some(Kind::Picture));
        toggle(key, &photos).unwrap();
        toggle(key, &of("contrato", None)).unwrap();
        let named = rename(key, &photos, "  Férias\t& 🎉 ").unwrap().unwrap();
        assert_eq!(named.name, "Férias & 🎉");
        assert!(named.is_same(&photos));
        assert_eq!(load(key).unwrap(), [named.clone(), of("contrato", None)]);
        // The three ways of ending up without a name.
        for blank in ["", "   ", "fotos\\praia"] {
            rename(key, &photos, "Férias").unwrap();
            assert_eq!(rename(key, &named, blank).unwrap(), Some(photos.clone()));
            assert_eq!(load(key).unwrap()[0], photos);
        }
        // Just the filter can have one too.
        let videos = of("", Some(Kind::Video));
        toggle(key, &videos).unwrap();
        rename(key, &videos, "all").unwrap();
        assert_eq!(load(key).unwrap()[2].name, "all");
        assert_eq!(rename(key, &of("outro", None), "x").unwrap(), None);
        assert_eq!(load(key).unwrap().len(), 3);
    }

    #[test]
    fn order_moves_one_place_at_a_time_and_stops_at_the_ends() {
        let key = &TestKey::new("favoritos-ordem").0;
        // The middle one is from another version, and does not show up for anyone.
        let lines = ["all\ta", "all\tb", "font\tarial", "all\tc"];
        lists::save(key, NAME, &lines.map(str::to_owned)).unwrap();
        let b = of("b", None);
        for (is_up, expected) in [
            (false, ["a", "c", "b"]),
            (false, ["a", "c", "b"]),
            (true, ["a", "b", "c"]),
            (true, ["b", "a", "c"]),
            (true, ["b", "a", "c"]),
        ] {
            shift(key, &b, is_up).unwrap();
            assert_eq!(searches(key), expected);
            assert_eq!(lists::load(key, NAME).unwrap()[2], "font\tarial");
        }
        shift(key, &of("outro", None), true).unwrap();
        assert_eq!(searches(key), ["b", "a", "c"]);
    }

    /// An accidental Ctrl+D must not cost the name and the place.
    #[test]
    fn changing_your_mind_gives_back_the_name_and_the_place() {
        let key = &TestKey::new("favoritos-volta").0;
        for search in ["a", "b", "c"] {
            toggle(key, &of(search, None)).unwrap();
        }
        let b = of("b", None);
        rename(key, &b, "Contas").unwrap();
        let before = load(key).unwrap();
        let mut lost = None;
        for _ in 0..2 {
            let change = super::toggle(key, &b, &mut lost).unwrap();
            assert_eq!(change, Change::Removed);
            assert_eq!(searches(key), ["a", "c"]);
            // Saving another one in between does not use up the one removed.
            super::toggle(key, &of("d", None), &mut lost).unwrap();
            toggle(key, &of("d", None)).unwrap();
            let change = super::toggle(key, &b, &mut lost).unwrap();
            assert_eq!(change, Change::Added);
            assert_eq!(load(key).unwrap(), before);
            assert_eq!(lost, None);
        }
        // The place may not exist anymore.
        super::toggle(key, &of("c", None), &mut lost).unwrap();
        remove(key, &of("a", None)).unwrap();
        remove(key, &b).unwrap();
        super::toggle(key, &of("c", None), &mut lost).unwrap();
        assert_eq!(searches(key), ["c"]);
        assert_eq!(remove(key, &b).unwrap(), None);
    }

    /// Each favorite with its folder in front, in the order they appear.
    fn tree(key: &str) -> String {
        let all = load(key).unwrap();
        let line = |f: &Favorite| format!("{}/{}", f.folder, f.search);
        all.iter().map(line).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn folder_gathers_favorites_and_goes_with_the_last() {
        let key = &TestKey::new("favoritos-pasta").0;
        for search in ["a", "b", "c", "d"] {
            toggle(key, &of(search, None)).unwrap();
        }
        let put = |search, folder| {
            file(key, &of(search, None), folder).unwrap();
            tree(key)
        };
        // The folder is born in the place of the first, and whoever comes later goes to its end.
        assert_eq!(put("b", " Fotos "), "/a Fotos/b /c /d");
        assert_eq!(put("d", "FÓTOS"), "/a Fotos/b Fotos/d /c");
        assert_eq!(put("a", "fotos"), "Fotos/b Fotos/d Fotos/a /c");
        // Moving from one folder to another, and leaving it, keep the favorite nearby.
        assert_eq!(put("d", "Contas"), "Fotos/b Fotos/a Contas/d /c");
        assert_eq!(put("b", ""), "Fotos/a /b Contas/d /c");
        assert_eq!(put("d", ""), "Fotos/a /b /d /c");
        assert_eq!(put("outro", "Fotos"), "Fotos/a /b /d /c");
        // The name of the favorite is not lost along the way, nor the folder when it is renamed or removed by accident.
        let a = of("a", None);
        rename(key, &load(key).unwrap()[0], "Praia").unwrap();
        let before = load(key).unwrap();
        assert_eq!((&*before[0].name, &*before[0].folder), ("Praia", "Fotos"));
        let mut lost = None;
        super::toggle(key, &a, &mut lost).unwrap();
        assert_eq!(tree(key), "/b /d /c");
        super::toggle(key, &a, &mut lost).unwrap();
        assert_eq!(load(key).unwrap(), before);
    }

    #[test]
    fn folder_moves_whole_and_its_items_only_inside_it() {
        let key = &TestKey::new("favoritos-pasta-ordem").0;
        // Saved out of order, as they would be if an old version had touched them.
        let lines = [
            "all\ta",
            "in\tF\tall\tb",
            "font\tx",
            "all\tc",
            "in\tF\tall\td",
        ];
        lists::save(key, NAME, &lines.map(str::to_owned)).unwrap();
        assert_eq!(tree(key), "/a F/b F/d /c");
        let (a, b) = (of("a", None), of("b", None));
        let go = |this, is_up| {
            shift(key, this, is_up).unwrap();
            tree(key)
        };
        assert_eq!(go(&b, true), "/a F/b F/d /c");
        assert_eq!(go(&b, false), "/a F/d F/b /c");
        assert_eq!(go(&b, false), "/a F/d F/b /c");
        assert_eq!(go(&a, false), "F/d F/b /a /c");
        shift_folder(key, &b, false).unwrap();
        assert_eq!(tree(key), "/a F/d F/b /c");
        shift_folder(key, &b, false).unwrap();
        shift_folder(key, &b, false).unwrap();
        assert_eq!(tree(key), "/a /c F/d F/b");
        assert_eq!(lists::load(key, NAME).unwrap()[2], "font\tx");
    }

    #[test]
    fn folder_is_renamed_without_swallowing_another() {
        let key = &TestKey::new("favoritos-pasta-nome").0;
        for (search, folder) in [("a", "Fotos"), ("b", "Contas"), ("c", "Fotos")] {
            toggle(key, &of(search, None)).unwrap();
            file(key, &of(search, None), folder).unwrap();
        }
        let call = |from, to| {
            let done = rename_folder(key, from, to).unwrap();
            (done, tree(key))
        };
        let before = "Fotos/a Fotos/c Contas/b".to_owned();
        assert_eq!(call("Fotos", "contas"), (false, before.clone()));
        assert_eq!(call("Outra", "Nova"), (false, before.clone()));
        assert_eq!(call("", "Nova"), (false, before));
        // The same folder written differently is itself.
        assert_eq!(call("Fotos", "FOTOS").1, "FOTOS/a FOTOS/c Contas/b");
        assert_eq!(call("fotos", " Férias ").1, "Férias/a Férias/c Contas/b");
        assert_eq!(call("Férias", ""), (true, "/a /c Contas/b".into()));
    }

    #[test]
    fn saving_again_removes() {
        let key = &TestKey::new("favoritos").0;
        let (big, photos) = (
            of("tamanho:>1gb", None),
            of("\"São João\" & 🎉", Some(Kind::Picture)),
        );
        assert_eq!(load(key).unwrap(), []);
        assert_eq!(toggle(key, &big).unwrap(), Change::Added);
        assert_eq!(toggle(key, &photos).unwrap(), Change::Added);
        assert_eq!(load(key).unwrap(), [big.clone(), photos.clone()]);
        // The same search under another filter is another favorite.
        let videos = of("tamanho:>1gb", Some(Kind::Video));
        assert_eq!(toggle(key, &videos).unwrap(), Change::Added);
        // Written differently it is still the same.
        let shouted = of("  TAMANHO:>1GB ", None);
        assert_eq!(toggle(key, &shouted).unwrap(), Change::Removed);
        assert_eq!(load(key).unwrap(), [photos.clone(), videos.clone()]);
        assert_eq!(toggle(key, &photos).unwrap(), Change::Removed);
        assert_eq!(toggle(key, &videos).unwrap(), Change::Removed);
        assert_eq!(load(key).unwrap(), []);
    }

    #[test]
    fn full_list_forgets_none() {
        let key = &TestKey::new("favoritos-cheio").0;
        // The longest text the search field accepts.
        let long = "é".repeat(snout::protocol::MAX_TEXT / 4 - 3);
        let all: Vec<Favorite> = (0..MOST)
            .map(|i| of(&format!("{i:03}{long}"), None))
            .collect();
        for this in &all {
            assert_eq!(toggle(key, this).unwrap(), Change::Added);
        }
        assert_eq!(toggle(key, &of("mais um", None)).unwrap(), Change::Full);
        assert_eq!(load(key).unwrap(), all);
        // Removing still works, and makes room.
        assert_eq!(toggle(key, &all[3]).unwrap(), Change::Removed);
        assert_eq!(toggle(key, &of("mais um", None)).unwrap(), Change::Added);
        assert_eq!(load(key).unwrap().len(), MOST);
    }

    #[test]
    fn what_was_not_read_is_not_overwritten() {
        let key = TestKey::new("favoritos-estragado");
        key.spoil(NAME);
        let photo = of("foto", None);
        assert!(toggle(&key.0, &photo).is_err());
        assert!(remove(&key.0, &photo).is_err());
        assert!(rename(&key.0, &photo, "x").is_err());
        assert!(shift(&key.0, &photo, true).is_err());
        assert!(shift_folder(&key.0, &photo, true).is_err());
        assert!(file(&key.0, &photo, "x").is_err());
        assert!(rename_folder(&key.0, "x", "y").is_err());
        assert!(load(&key.0).is_err(), "what was there was replaced");
    }

    #[test]
    fn line_from_another_version_stays_in_place() {
        let key = &TestKey::new("favoritos-futuro").0;
        let lines = [
            "font\tarial",
            "sem filtro",
            "other\tx",
            "all\t",
            "named\tsem busca",
            "named\ta\tnamed\tb\tall\tx",
            "named\ta\tin\tb\tall\tx",
            "in\tsem busca",
            "in\ta\tin\tb\tall\tx",
            "all\tfoto",
        ];
        lists::save(key, NAME, &lines.map(str::to_owned)).unwrap();
        assert_eq!(load(key).unwrap(), [of("foto", None)]);
        toggle(key, &of("foto", None)).unwrap();
        assert_eq!(lists::load(key, NAME).unwrap(), lines[..9]);
    }

    #[test]
    fn names_in_the_registry_do_not_change() {
        let names = [
            (None, "all\tx"),
            (Some(Kind::Folder), "folder\tx"),
            (Some(Kind::Document), "document\tx"),
            (Some(Kind::Picture), "picture\tx"),
            (Some(Kind::Video), "video\tx"),
            (Some(Kind::Audio), "audio\tx"),
            (Some(Kind::Archive), "archive\tx"),
            (Some(Kind::Program), "program\tx"),
            (Some(Kind::Code), "code\tx"),
        ];
        for (kind, line) in names {
            assert_eq!(of("x", kind).encode(), line);
            assert_eq!(Favorite::decode(line), Some(of("x", kind)));
            let named = of("x", kind).named("Um nome");
            assert_eq!(named.encode(), format!("named\tUm nome\t{line}"));
            assert_eq!(Favorite::decode(&named.encode()), Some(named.clone()));
            let inside = Favorite {
                folder: "Uma pasta".into(),
                ..named
            };
            let line = format!("in\tUma pasta\tnamed\tUm nome\t{line}");
            assert_eq!(inside.encode(), line);
            assert_eq!(Favorite::decode(&line), Some(inside));
        }
    }

    #[test]
    fn filter_alone_counts_and_nothing_does_not() {
        assert_eq!(Favorite::new("  ", None), None);
        let videos = of("", Some(Kind::Video));
        assert_eq!(Favorite::decode(&videos.encode()), Some(videos));
    }
}
