//! Search and sorting.
//!
//! Repeated names exist only once, so searching them means going through less than half as many items. The result is a bitmap over the items, which takes the same space with ten hits or half a million and already comes out in alphabetical order.

use crate::attributes::{self, Wanted};
use crate::bits::BitVecBuf;
use crate::build::{Moment, parallel_sort, threads};
use crate::calendar::{Calendar, Habits};
use crate::catalog::{Catalog, Recent};
use crate::fold::{Form, cmp_names, fold_into, folded, folded_with_places};
use crate::how::{How, Manners};
use crate::kind::{Kind, extension};
use crate::listing::parts;
use crate::pattern::Pattern;
use crate::phrase::{self, Piece, Term};
use crate::regex::{Edges, Look, Memory, Place, Regex, is_letter};
use crate::slash::{self, SLASH};
use crate::terms::{self, Kin, Limits, Same, What, Within};
use crate::text::BOTH as BOTH_TEXTS;
use crate::tree::{Needs, Tree};
use memchr::memmem::Finder;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, RandomState};
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering::Relaxed};

/// What the user typed. Each space-separated term is a requirement, and a `|` puts more than one option in the same one: `praia foto|vídeo` asks for praia, plus foto or vídeo. `<` and `>` make several terms into one. Quotes join words. A term with `\` or `:` applies to the whole path; the others, only to the name. The ones about size, date, extension and being a file or a folder are in [`terms`].
#[derive(Default)]
pub struct Query {
    /// All of them must be met.
    needs: Vec<Need>,
    /// The ones about duplicate files. They look only at what the others found, so they are left for later.
    late: Vec<Need>,
    paths: Vec<PathTerm>,
    texts: Vec<Arc<TextTerm>>,
    /// What each kinship term looks for around the items.
    relatives: Vec<(Kin, Query)>,
    /// What the duplicates are equal in for each term that asks about them, and which ones of each group count.
    sames: Vec<(Same, Pick)>,
    copies: Copies,
    /// How many of the hits show, at most.
    most: Option<u32>,
    /// Only items of this kind.
    kind: Option<Kind>,
    unclear: Option<String>,
    /// One of the terms counts time back from now.
    is_rolling: bool,
    /// Folders that don't show in the result, nor what is inside them.
    without: Vec<String>,
    /// Folders that whoever is searching can't even know exist, in the catalog's numbering.
    hidden: Vec<usize>,
    /// Folders that whoever is searching sees, but with nothing of what is inside them.
    shut: Vec<usize>,
}

/// Which files of each group of equals count for a term.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Pick {
    /// The ones [`Copies`] leaves.
    Asked,
    Every,
    /// All but the first.
    Later,
}

/// Which groups of equals count as duplicates, and how many of each show. With nothing here, all of them.
#[derive(Default)]
struct Copies {
    /// How many equals there are in all.
    counts: Vec<Limits>,
    /// Each of these folders must have one.
    places: Vec<String>,
    each: Option<usize>,
}

impl Copies {
    fn asks(&self) -> bool {
        !self.counts.is_empty() || !self.places.is_empty() || self.each.is_some()
    }
}

/// File, folder or both, one bit for each.
type Sides = u8;
const FILE: Sides = 1;
const FOLDER: Sides = 2;
const BOTH: Sides = FILE | FOLDER;

fn side(is_dir: bool) -> Sides {
    if is_dir { FOLDER } else { FILE }
}

/// A name being checked.
struct Name<'a> {
    /// In comparable form.
    fold: &'a [u8],
    /// As it is on disk.
    raw: &'a [u8],
    desk: &'a RefCell<Desk>,
}

/// What a thread reuses from one name to the next. The memories follow the order of [`Query::texts`].
#[derive(Default)]
struct Desk {
    memories: Vec<Memory>,
    text: Vec<u8>,
}

impl Desk {
    fn new(query: &Query) -> RefCell<Self> {
        RefCell::new(Self {
            memories: query.texts.iter().map(|_| Memory::default()).collect(),
            text: Vec::new(),
        })
    }
}

/// One requirement: a single term or a group of them.
enum Need {
    One(Clause),
    All(Vec<Need>),
    Any(Vec<Need>),
}

impl Need {
    fn one(mut list: Vec<Self>, group: fn(Vec<Self>) -> Self) -> Option<Self> {
        match list.len() {
            0 => None,
            1 => list.pop(),
            _ => Some(group(list)),
        }
    }

    /// Its opposite. The `!` goes down to the terms, because each one already knows how to apply reversed.
    fn negated(self) -> Self {
        let each = |list: Vec<Self>| list.into_iter().map(Self::negated).collect();
        match self {
            Self::One(clause) => Self::One(Clause {
                is_not: !clause.is_not,
                ..clause
            }),
            Self::All(list) => Self::Any(each(list)),
            Self::Any(list) => Self::All(each(list)),
        }
    }

    /// On which sides an item with this name matches for sure, and on which it still depends on the item.
    fn glance(&self, name: &Name) -> (Sides, Sides) {
        match self {
            Self::One(clause) => clause.glance(name),
            Self::All(list) => all_glance(list, name),
            Self::Any(list) => list.iter().fold((0, 0), |(yes, maybe), need| {
                let more = need.glance(name);
                (yes | more.0, maybe | more.1)
            }),
        }
    }

    fn holds(&self, item: &Item<impl Facts>) -> bool {
        match self {
            Self::One(clause) => clause.holds(item),
            Self::All(list) => list.iter().all(|need| need.holds(item)),
            Self::Any(list) => list.iter().any(|need| need.holds(item)),
        }
    }

    /// Its terms, without the groups.
    fn clauses<'a>(&'a self, out: &mut Vec<&'a Clause>) {
        match self {
            Self::One(clause) => out.push(clause),
            Self::All(list) | Self::Any(list) => list.iter().for_each(|n| n.clauses(out)),
        }
    }

    /// Checking a name with it costs a lot more than with the others.
    fn is_slow(&self) -> bool {
        match self {
            Self::One(clause) => matches!(clause.test, Test::Text(_)),
            Self::All(list) | Self::Any(list) => list.iter().any(Self::is_slow),
        }
    }
}

/// Same as [`Need::glance`], with all these requirements.
fn all_glance<'a>(needs: impl IntoIterator<Item = &'a Need>, name: &Name) -> (Sides, Sides) {
    let (mut could, mut sure) = (BOTH, BOTH);
    for need in needs {
        let (yes, maybe) = need.glance(name);
        could &= yes | maybe;
        sure &= yes;
        if could == 0 {
            return (0, 0);
        }
    }
    (sure, could & !sure)
}

/// A term ready to be checked.
struct Clause {
    /// Applies to whatever doesn't match the rest.
    is_not: bool,
    sides: Sides,
    test: Test,
}

enum Test {
    /// Only being a file or a folder matters.
    Any,
    Piece(Box<Finder<'static>>),
    Whole(Pattern),
    Extension(Vec<Pattern>),
    /// The position in [`Query::paths`].
    Path(usize),
    Text(Arc<TextTerm>),
    /// In bytes.
    Size(Limits),
    /// In seconds since 1970.
    Moment(Moment, Limits),
    Attributes(Wanted),
    /// The position in [`Query::sames`].
    Repeated(usize),
    /// The opposite, but also only for files.
    Alone(usize),
    Kind(Kind),
    /// In characters, the way Windows counts them.
    Length(Limits),
    /// The same, of the whole path.
    Reach(Limits),
    Depth(Limits),
    Among(Kin, Within, Limits),
    /// The kinship and the position in [`Query::relatives`].
    Kin(Kin, usize),
    Type(Box<TypeTerm>),
    List(Vec<Pattern>),
}

/// A term that looks at what the Type column says, as in `tipo:"imagem jpg"`. It works in both languages, because the service doesn't know which one the window is in.
struct TypeTerm(Pattern);

impl TypeTerm {
    fn new(value: &str) -> Self {
        let is_whole = Pattern::is_in(value);
        Self(Pattern::new(&if is_whole {
            value.to_owned()
        } else {
            format!("*{value}*")
        }))
    }

    /// `name` in comparable form.
    fn has(&self, name: &[u8], is_dir: bool) -> bool {
        let extension = if is_dir { b"" } else { extension(name) };
        let kind = Kind::of(is_dir, extension);
        BOTH_TEXTS.iter().any(|text| {
            let (before, after) = text.kinds[kind as usize]
                .split_once('*')
                .unwrap_or((text.kinds[kind as usize], ""));
            let shown = [
                &folded(before.as_bytes()),
                extension,
                &folded(after.as_bytes()),
            ];
            self.0.matches(shown.concat().trim_ascii())
        })
    }
}

/// How many 16-bit units a name takes on Windows.
pub(crate) fn units(name: &[u8]) -> u64 {
    let starts = name.iter().filter(|b| **b & 0xC0 != 0x80);
    starts.map(|b| 1 + (*b >= 0xF0) as u64).sum()
}

impl Clause {
    /// What the name already answers. `None` when it depends on the rest of the item.
    #[inline]
    fn on_name(&self, name: &Name) -> Option<bool> {
        match &self.test {
            Test::Any => Some(true),
            Test::Piece(finder) => Some(finder.find(name.fold).is_some()),
            Test::Whole(pattern) => Some(pattern.matches(name.fold)),
            Test::Extension(list) => {
                let extension = extension(name.fold);
                Some(list.iter().any(|e| e.matches(extension)))
            }
            Test::Text(text) => text.on_name(name),
            Test::Kind(kind) => Some(*kind == Kind::of(false, extension(name.fold))),
            Test::Length(limits) => Some(limits.has(units(name.raw))),
            Test::List(list) => Some(list.iter().any(|one| one.matches(name.fold))),
            Test::Path(_)
            | Test::Size(_)
            | Test::Moment(..)
            | Test::Attributes(_)
            | Test::Repeated(_)
            | Test::Alone(_)
            | Test::Depth(_)
            | Test::Reach(_)
            | Test::Among(..)
            | Test::Kin(..)
            | Test::Type(_) => None,
        }
    }

    /// On which sides an item with this name matches for sure, and on which it still depends on the item.
    fn glance(&self, name: &Name) -> (Sides, Sides) {
        let (yes, maybe) = match self.on_name(name) {
            Some(true) => (self.sides, 0),
            Some(false) => (0, 0),
            None => (0, self.sides),
        };
        if self.is_not {
            (BOTH & !(yes | maybe), maybe)
        } else {
            (yes, maybe)
        }
    }

    fn holds(&self, item: &Item<impl Facts>) -> bool {
        let fits = self.sides & side(item.is_dir) != 0
            && match &self.test {
                Test::Path(at) => item.facts.has_path(*at),
                Test::Size(limits) => limits.has(item.facts.size()),
                Test::Moment(which, limits) => limits.has(item.facts.moment(*which) as u64),
                Test::Attributes(wanted) => wanted.has(item.facts.attributes(), item.is_dir),
                Test::Repeated(at) => item.facts.is_repeated(*at),
                Test::Alone(at) => !item.facts.is_repeated(*at),
                Test::Depth(limits) => limits.has(item.facts.depth()),
                Test::Reach(limits) => limits.has(item.facts.above() + units(item.name.raw)),
                Test::Among(kin, what, limits) => {
                    let count = item.facts.count(*kin, *what, item.is_dir);
                    count.is_some_and(|count| limits.has(count))
                }
                Test::Kin(_, at) => item.facts.is_related(*at),
                Test::Type(term) => term.has(item.name.fold, item.is_dir),
                Test::Text(text) => match text.on_name(item.name) {
                    Some(fits) => fits,
                    None => item.facts.has_text(text, item.name),
                },
                _ => self.on_name(item.name) == Some(true),
            };
        fits != self.is_not
    }
}

/// An item being checked.
struct Item<'a, F> {
    name: &'a Name<'a>,
    is_dir: bool,
    facts: F,
}

/// What costs more to know about an item, and is only asked if needed.
trait Facts {
    /// Whether the term at this position of [`Query::paths`] appears in its path.
    fn has_path(&self, at: usize) -> bool;
    /// Whether this term appears in its path.
    fn has_text(&self, text: &TextTerm, name: &Name) -> bool;
    fn size(&self) -> u64;
    fn moment(&self, which: Moment) -> u32;
    fn attributes(&self) -> u32;
    /// Whether there is another equal to it among the hits, in what [`Query::sames`] says at this position.
    fn is_repeated(&self, at: usize) -> bool;
    /// How many folders there are above it.
    fn depth(&self) -> u64;
    /// How many characters its path has before the name.
    fn above(&self) -> u64;
    /// How many relatives it has. Children and descendants, only for folders, and siblings, only for what is inside one.
    fn count(&self, kin: Kin, what: Within, is_dir: bool) -> Option<u64>;
    /// Whether one of its relatives is what [`Query::relatives`] asks for at this position.
    fn is_related(&self, at: usize) -> bool;
}

/// Where the answers about the items of one name come from.
struct Scene<'a> {
    catalog: &'a Catalog,
    query: &'a Query,
    marks: &'a Marks,
    /// What the name matches in each path term.
    masks: &'a [u64],
    /// The root of a disk is listed as being inside itself.
    is_root: bool,
    tree: &'a Tree,
    /// One for each of [`Query::sames`]. They only exist after the other requirements have made their choice.
    repeated: &'a [Found],
}

struct Known<'a> {
    scene: &'a Scene<'a>,
    item: u32,
}

impl Facts for Known<'_> {
    fn has_path(&self, at: usize) -> bool {
        let up = self.scene.catalog.parent_slot(self.item);
        if self.scene.is_root {
            return self.scene.marks.terms[at][up] & INSIDE != 0;
        }
        let path = &self.scene.query.paths[at];
        self.scene.marks.matches(at, path, self.scene.masks[at], up)
    }

    #[inline(never)]
    fn has_text(&self, text: &TextTerm, name: &Name) -> bool {
        let Some(trail) = &self.scene.marks.trails[text.at] else {
            return false;
        };
        let start = Place::start();
        let from = if self.scene.is_root {
            &start
        } else {
            trail.after(self.scene.catalog.parent_slot(self.item))
        };
        let mut desk = name.desk.borrow_mut();
        let Desk {
            memories,
            text: buf,
        } = &mut *desk;
        let shown = text.shown(name, buf);
        text.regex.matches_from(shown, from, &mut memories[text.at])
    }

    fn size(&self) -> u64 {
        self.scene.catalog.size(self.item)
    }

    fn moment(&self, which: Moment) -> u32 {
        self.scene.catalog.moment(self.item, which)
    }

    fn attributes(&self) -> u32 {
        self.scene.catalog.attributes(self.item)
    }

    fn is_repeated(&self, at: usize) -> bool {
        self.scene.repeated[at].has(self.item)
    }

    fn depth(&self) -> u64 {
        if self.scene.is_root {
            return 0;
        }
        let up = self.scene.catalog.parent_slot(self.item);
        self.scene.tree.depth_in(up)
    }

    fn above(&self) -> u64 {
        if self.scene.is_root {
            return 0;
        }
        let up = self.scene.catalog.parent_slot(self.item);
        self.scene.tree.length(up) + 1
    }

    fn count(&self, kin: Kin, what: Within, is_dir: bool) -> Option<u64> {
        let Scene { catalog, tree, .. } = self.scene;
        if kin != Kin::Sibling {
            return Some(tree.count(catalog.slot(self.item), kin, what));
        }
        if self.scene.is_root {
            return None;
        }
        let all = tree.count(catalog.parent_slot(self.item), Kin::Child, what);
        let is_counted = match what {
            Within::All => true,
            Within::Files => !is_dir,
            Within::Folders => is_dir,
        };
        // A deleted item also goes through here, and is no longer in the count.
        Some(all.saturating_sub(is_counted as u64))
    }

    fn is_related(&self, at: usize) -> bool {
        let Scene { catalog, tree, .. } = self.scene;
        let up = (!self.scene.is_root).then(|| catalog.parent_slot(self.item));
        tree.is_related(at, self.item, || catalog.slot(self.item), up)
    }
}

/// Chosen items, one bit for each.
struct Found {
    words: Vec<u64>,
    recent: Vec<bool>,
}

impl Found {
    fn has(&self, item: u32) -> bool {
        match Catalog::as_recent(item) {
            Some(at) => self.recent[at],
            None => self.words[item as usize / 64] >> (item & 63) & 1 == 1,
        }
    }
}

/// A [`Found`] that several threads fill together.
struct Marker {
    words: Vec<AtomicU64>,
    recent: Vec<AtomicBool>,
}

impl Marker {
    fn like(found: &Found) -> Self {
        Self {
            words: found.words.iter().map(|_| AtomicU64::new(0)).collect(),
            recent: found
                .recent
                .iter()
                .map(|_| AtomicBool::new(false))
                .collect(),
        }
    }

    fn add(&self, item: u32) {
        match Catalog::as_recent(item) {
            Some(at) => self.recent[at].store(true, Relaxed),
            None => _ = self.words[item as usize / 64].fetch_or(1 << (item & 63), Relaxed),
        }
    }

    fn done(self) -> Found {
        Found {
            words: self.words.into_iter().map(AtomicU64::into_inner).collect(),
            recent: self
                .recent
                .into_iter()
                .map(AtomicBool::into_inner)
                .collect(),
        }
    }
}

/// A path term split at the slashes. To match, the last part must be the start of a name, the middle ones are whole folders and the first is the end of a folder. With a `*` or a `?` in the term, all parts are whole names. This way it can be decided by looking at one name at a time, without building any path.
struct PathTerm {
    parts: Vec<Vec<u8>>,
    single: Option<Finder<'static>>,
    /// The parts, when the term has `*` or `?`.
    whole: Option<Vec<Pattern>>,
    /// Matching a folder applies to everything inside it.
    goes_in: bool,
    /// Only applies from the Linux root.
    is_rooted: bool,
}

/// A term that only an expression can solve.
#[derive(Default)]
struct TextTerm {
    /// The position in [`Query::texts`].
    at: usize,
    regex: Regex,
    /// How it was written and how it compares. Two equal terms are one.
    source: (String, How),
    /// What the name, in comparable form, must have for checking the rest to be worth it.
    filter: Option<Pattern>,
    /// What was written between the wildcards, so the highlight doesn't cover what they found.
    pieces: Option<Vec<Vec<u8>>>,
    /// Looks at the whole path, not just the name.
    is_path: bool,
}

impl TextTerm {
    /// Kept off the path of the ordinary search, which is small enough for the compiler to merge into a single loop.
    #[inline(never)]
    fn on_name(&self, name: &Name) -> Option<bool> {
        if let Some(filter) = &self.filter
            && !filter.matches(name.fold)
        {
            return Some(false);
        }
        if self.is_path {
            return None;
        }
        let mut desk = name.desk.borrow_mut();
        let Desk { memories, text } = &mut *desk;
        let shown = self.shown(name, text);
        Some(self.regex.matches(shown, &mut memories[self.at]))
    }

    /// The stretches to highlight in a name or a path in its form.
    fn places(&self, shown: &[u8]) -> Vec<Range<usize>> {
        let Some(pieces) = &self.pieces else {
            return self.regex.places(shown);
        };
        let mut out = Vec::new();
        if !self.regex.matches(shown, &mut Memory::default()) {
            return out;
        }
        let mut at = 0;
        for (i, piece) in pieces.iter().enumerate() {
            let is_last = i + 1 == pieces.len() && shown[at..].ends_with(piece);
            let place = if is_last {
                Some(shown.len() - at - piece.len())
            } else {
                Finder::new(piece).find(&shown[at..])
            };
            let Some(start) = place.map(|place| at + place) else {
                break;
            };
            at = start + piece.len();
            out.push(start..at);
        }
        out
    }

    /// The name in the form this expression reads it.
    fn shown<'a>(&self, name: &Name<'a>, buf: &'a mut Vec<u8>) -> &'a [u8] {
        match self.regex.form() {
            Form::Loose => name.fold,
            Form::Exact => name.raw,
            form => {
                buf.clear();
                form.write(name.raw, buf);
                buf
            }
        }
    }
}

/// What the name must have for a term written with wildcards to be able to match. Checking this costs much less than the expression.
fn filter(text: &str, form: Form, is_path: bool, edges: Edges) -> Option<Pattern> {
    let fold = String::from_utf8_lossy(&folded(text.as_bytes())).into_owned();
    // A separate accent counts as a letter when accents matter, and then the `?` doesn't fall in the same places.
    if fold.contains('?') && !matches!(form, Form::Loose | Form::Case) {
        return None;
    }
    let needed = if !is_path {
        format!("*{fold}*")
    } else if edges.end == Some(Look::End) {
        let name = fold.rsplit(SLASH).next().unwrap_or_default();
        // Without a slash, only the start of a part guarantees that nothing comes before it in the name.
        let is_whole =
            fold.contains(SLASH) || matches!(edges.start, Some(Look::Start | Look::PartStart));
        match name.rsplit_once("**") {
            Some((_, end)) => format!("*{end}"),
            None if is_whole => name.to_owned(),
            None => format!("*{name}"),
        }
    } else {
        return None;
    };
    let is_useful = needed.contains(|c| c != '*');
    is_useful.then(|| Pattern::new(&needed))
}

/// Where the reading of an expression stands after each folder's path and the slash. Many folders stop at the same point, and it is kept only once.
struct Trail {
    places: Vec<Place>,
    of: Vec<u32>,
}

/// How much the points of a [`Trail`] can take, in bytes. Only an expression made for it goes past this.
const MAX_TRAIL: usize = 4 << 20;

impl Trail {
    /// `None` if it goes past what is accepted to keep.
    fn new(text: &TextTerm, up: &[u32], names: &Names) -> Option<Self> {
        const NOT_YET: u32 = u32::MAX;
        let mut out = Self {
            places: vec![Place::start()],
            of: vec![NOT_YET; up.len()],
        };
        let mut known = HashMap::from([(Place::start(), 0)]);
        let (mut memory, mut buf, mut climb) = (Memory::default(), Vec::new(), Vec::new());
        let mut size = 0;
        for start in 0..up.len() {
            let mut slot = start;
            let mut from = loop {
                if out.of[slot] != NOT_YET {
                    break out.of[slot];
                }
                climb.push(slot);
                if up[slot] as usize == slot {
                    break 0;
                }
                slot = up[slot] as usize;
            };
            while let Some(slot) = climb.pop() {
                buf.clear();
                text.regex.form().write(names.get(slot), &mut buf);
                buf.push(slash::BYTE);
                let place = &out.places[from as usize];
                let place = text.regex.read(&buf, place, &mut memory);
                from = match known.get(&place) {
                    Some(at) => *at,
                    None => {
                        size += place.size();
                        if size > MAX_TRAIL {
                            return None;
                        }
                        out.places.push(place.clone());
                        known.insert(place, out.places.len() as u32 - 1);
                        out.places.len() as u32 - 1
                    }
                };
                out.of[slot] = from;
            }
        }
        Some(out)
    }

    fn after(&self, folder: usize) -> &Place {
        &self.places[self.of[folder] as usize]
    }
}

/// The names of the folders, one after the other.
#[derive(Default)]
struct Names {
    text: Vec<u8>,
    ends: Vec<usize>,
}

impl Names {
    fn push(&mut self, name: &[u8]) {
        self.text.extend(name);
        self.ends.push(self.text.len());
    }

    fn get(&self, at: usize) -> &[u8] {
        let start = at.checked_sub(1).map_or(0, |before| self.ends[before]);
        &self.text[start..self.ends[at]]
    }

    fn append(&mut self, more: Self) {
        let start = self.text.len();
        self.text.extend(more.text);
        self.ends
            .extend(more.ends.into_iter().map(|end| start + end));
    }
}

/// What is inside this folder, written as a term. `None` if no folder came.
fn inside(folder: &str) -> Option<String> {
    let bare = folder.trim_end_matches(SLASH);
    // On Linux the slash alone is already a folder.
    let is_some = !bare.is_empty() || (slash::IS_UNIX && !folder.is_empty());
    is_some.then(|| format!("{bare}{SLASH}*"))
}

/// The name matches the last part of the term.
const LAST: u64 = 1 << 63;
/// The whole term appears in this folder's path.
const INSIDE: u64 = 1 << 62;
const KNOWN: u64 = 1 << 61;
/// Free bits for the other parts. A path with more levels than this is not found by a term that long.
const MAX_PARTS: usize = 60;

impl PathTerm {
    /// It ends in a slash, so any name will do and only the folder matters.
    fn ends_open(&self) -> bool {
        self.whole.is_none() && self.parts.len() > 1 && self.parts.last().is_some_and(Vec::is_empty)
    }

    fn new(term: &str) -> Self {
        let is_whole = Pattern::is_in(term);
        // `\src\*` is the same as `src\*`, because the first part already has to be a whole folder.
        let term = if is_whole && !slash::is_rooted(term) {
            term.trim_start_matches(SLASH)
        } else {
            term
        };
        let parts: Vec<&str> = parts(term).collect();
        let ends_open = parts.len() > 1 && parts.last().is_some_and(|last| last.is_empty());
        let whole = is_whole.then(|| {
            let is_rooted = slash::IS_UNIX && slash::is_rooted(term);
            let any = |(at, part): (usize, &&str)| {
                // The Linux root has no name, and no other folder is like that.
                let is_open = part.is_empty() && !(at == 0 && is_rooted);
                Pattern::new(if is_open { "*" } else { part })
            };
            parts.iter().enumerate().map(any).collect()
        });
        Self {
            single: (parts.len() == 1 && !is_whole).then(|| Finder::new(term).into_owned()),
            whole,
            goes_in: !is_whole || ends_open,
            is_rooted: !is_whole && slash::is_whole_folder(term),
            parts: parts.iter().map(|part| part.as_bytes().to_vec()).collect(),
        }
    }

    /// Only [`LAST`], when the name matches the last part.
    fn last(&self, name: &[u8]) -> u64 {
        let last = self.parts.len() - 1;
        let fits = match (&self.single, &self.whole) {
            (Some(finder), _) => finder.find(name).is_some(),
            _ if last > MAX_PARTS => false,
            (None, Some(whole)) => whole[last].matches(name),
            (None, None) => name.starts_with(&self.parts[last]),
        };
        if fits { LAST } else { 0 }
    }

    fn mask(&self, name: &[u8]) -> u64 {
        let last = self.parts.len() - 1;
        let mask = self.last(name);
        if last == 0 || last > MAX_PARTS {
            return mask;
        }
        let has = |i: usize| match &self.whole {
            Some(whole) => whole[i].matches(name),
            // The part before the first slash is empty, and only the root is named that.
            None if i == 0 && !self.is_rooted => name.ends_with(&self.parts[i]),
            None => name == &self.parts[i][..],
        };
        (0..last).fold(mask, |mask, i| mask | (has(i) as u64) << i)
    }

    /// Where the term appears in a path in comparable form.
    fn places(&self, path: &[u8]) -> Vec<Range<usize>> {
        let Some(whole) = &self.whole else {
            // By the rules of the path term, matching is the same as appearing somewhere in the full path.
            let term = self.parts.join(&slash::BYTE);
            let hits = Finder::new(&term).find_iter(path).collect::<Vec<_>>();
            let hits = hits.into_iter().filter(|at| !self.is_rooted || *at == 0);
            return hits.map(|at| at..at + term.len()).collect();
        };
        // The two slashes of a server are part of its name.
        let far = slash::far(path);
        let first = path[far..].iter().position(|b| *b == slash::BYTE);
        let (first, rest) = path.split_at(first.map_or(path.len(), |at| far + at));
        let mut start = 0;
        let names: Vec<(usize, &[u8])> = std::iter::once(first)
            .chain(rest.split(|b| *b == slash::BYTE).skip(1))
            .map(|name| {
                let this = (start, name);
                start += name.len() + 1;
                this
            })
            .collect();
        let windows = names.windows(whole.len());
        let first = if self.goes_in {
            0
        } else {
            windows.len().saturating_sub(1)
        };
        let mut out = Vec::new();
        for window in windows.skip(first) {
            let found = window.iter().zip(whole).map(|((start, name), part)| {
                let places = part.places(name)?.into_iter();
                Some(places.map(move |p| start + p.start..start + p.end))
            });
            if let Some(found) = found.collect::<Option<Vec<_>>>() {
                out.extend(found.into_iter().flatten());
            }
        }
        out
    }
}

/// Searches inside one, which are `contém:` and the other kinships. Each costs the same as the outer one.
const MAX_SEARCHES: usize = 5;
/// Expressions in a single search, and their combined size. Each one takes memory in every thread.
const MAX_TEXTS: usize = 16;
const MAX_STEPS: usize = 3000;

impl Query {
    pub fn parse(text: &str) -> Self {
        Self::read(text, &Calendar::now(Habits::default()))
    }

    pub fn read(text: &str, calendar: &Calendar) -> Self {
        Self::read_as(text, Manners::default(), calendar)
    }

    /// The same, with what the user turned on in the menu for the whole search.
    pub fn read_as(text: &str, manners: Manners, calendar: &Calendar) -> Self {
        let mut query = Self::default();
        let mut pieces = phrase::read_as(text, manners.how()).into_iter();
        query.fill(&mut pieces, calendar);
        query.is_rolling = calendar.is_rolling();
        query
    }

    /// Reads what this search asks for up to the end of the group.
    fn fill(&mut self, pieces: &mut dyn Iterator<Item = Piece>, calendar: &Calendar) {
        let needs = self.group(pieces, calendar);
        let is_late = |need: &Need| {
            let mut clauses = Vec::new();
            need.clauses(&mut clauses);
            let mut tests = clauses.iter().map(|clause| &clause.test);
            tests.any(|test| matches!(test, Test::Repeated(_) | Test::Alone(_)))
        };
        (self.late, self.needs) = needs.into_iter().partition(is_late);
        // Whoever says how many equals they want is already asking for the duplicates.
        if self.copies.asks() && !self.sames.iter().any(|(_, pick)| *pick == Pick::Asked) {
            let test = Test::Repeated(self.same(Same::USUAL, Pick::Asked));
            self.late.extend(self.asked(How::default(), test));
        }
        // Whatever fails a cheap requirement doesn't even get to the others.
        self.needs.sort_by_key(Need::is_slow);
    }

    /// The requirements up to the end of this group.
    fn group(&mut self, pieces: &mut dyn Iterator<Item = Piece>, calendar: &Calendar) -> Vec<Need> {
        let mut needs: Vec<Vec<Need>> = Vec::new();
        while let Some(piece) = pieces.next() {
            if !piece.is_or() {
                needs.push(Vec::new());
            }
            let need = match piece {
                Piece::Close(_) => break,
                Piece::Term(term) => self.term(term, calendar),
                Piece::Open(open) => {
                    let inside = if let Some((kin, how)) = open.kin {
                        self.relative(kin, how, pieces, calendar)
                    } else {
                        Need::one(self.group(pieces, calendar), Need::All)
                    };
                    inside.map(|need| if open.is_not { need.negated() } else { need })
                }
            };
            if let Some(options) = needs.last_mut() {
                options.extend(need);
            }
        }
        let needs = needs.into_iter();
        needs.filter_map(|n| Need::one(n, Need::Any)).collect()
    }

    /// An item that has as a relative what these pieces look for.
    fn relative(
        &mut self,
        kin: Kin,
        how: How,
        pieces: &mut dyn Iterator<Item = Piece>,
        calendar: &Calendar,
    ) -> Option<Need> {
        let mut inside = Self::default();
        inside.fill(pieces, calendar);
        self.unclear = self.unclear.take().or_else(|| inside.unclear.clone());
        if inside.needs.is_empty() && inside.late.is_empty() {
            return None;
        }
        self.relatives.push((kin, inside));
        if self.searches() > MAX_SEARCHES {
            self.unclear.get_or_insert(format!("{}:", kin.name()));
            return None;
        }
        self.asked(how, Test::Kin(kin, self.relatives.len() - 1))
    }

    /// This test and whatever else the words before it ask for.
    fn asked(&self, how: How, test: Test) -> Option<Need> {
        let mut sides = how.only_folders.map_or(BOTH, side);
        match test {
            Test::Extension(_) | Test::Repeated(_) | Test::Alone(_) => sides &= FILE,
            Test::Among(Kin::Child | Kin::Descendant, ..)
            | Test::Kin(Kin::Child | Kin::Descendant, _) => sides &= FOLDER,
            _ => {}
        }
        let mut tests = vec![(sides, test)];
        tests.extend(how.kind.map(|kind| match kind {
            Kind::Folder => (FOLDER, Test::Any),
            kind => (FILE, Test::Kind(kind)),
        }));
        let zero = terms::counts("0").flatten()?;
        if how.is_root {
            tests.push((BOTH, Test::Depth(zero.clone())));
        }
        if how.is_empty {
            tests.push((FOLDER, Test::Among(Kin::Child, Within::All, zero)));
        }
        let clause = |(sides, test)| {
            Need::One(Clause {
                is_not: false,
                sides,
                test,
            })
        };
        Need::one(tests.into_iter().map(clause).collect(), Need::All)
    }

    /// How many searches this one makes, counting the ones inside folders.
    fn searches(&self) -> usize {
        let inside = self.relatives.iter().map(|(_, query)| query.searches());
        1 + inside.sum::<usize>()
    }

    /// What a term asks for. Nothing, if the value is still missing or it couldn't be understood.
    fn term(&mut self, term: Term, calendar: &Calendar) -> Option<Need> {
        let (how, is_not) = (term.how, term.is_not);
        let Some(test) = self.function(&term, calendar) else {
            self.unclear.get_or_insert(term.text);
            return None;
        };
        // A function without a value is still waiting for it, even with other words before it.
        let need = self.asked(how, test?)?;
        Some(if is_not { need.negated() } else { need })
    }

    /// What checks a term. The first `None` means it couldn't be understood, and the inner one that it doesn't ask for anything yet.
    fn function(&mut self, term: &Term, calendar: &Calendar) -> Option<Option<Test>> {
        let value = term.value();
        let counts = || terms::counts(&value);
        let moment = |which: Moment| {
            let limits = terms::dates(&value, calendar)?;
            Some(limits.map(|limits| Test::Moment(which, limits)))
        };
        Some(match term.what {
            None | Some(What::Files | What::Folders) => return self.name_or_path(term, &value),
            // A term that opens the files can't pass silently through someone who doesn't open them.
            Some(What::Unknown | What::Kin(_) | What::Local(_)) => return None,
            Some(What::Extension) => terms::extensions(&value)?.map(Test::Extension),
            Some(What::Size) => terms::sizes(&value)?.map(Test::Size),
            Some(What::Modified) => moment(Moment::Modified)?,
            Some(What::Created) => moment(Moment::Created)?,
            Some(What::Accessed) => moment(Moment::Accessed)?,
            Some(What::Seen) => moment(Moment::Seen)?,
            Some(What::Attributes) => attributes::wanted(&value)?.map(Test::Attributes),
            Some(What::Length) => counts()?.map(Test::Length),
            Some(What::Depth) => counts()?.map(Test::Depth),
            Some(What::Reach) => counts()?.map(Test::Reach),
            Some(What::Among(kin, what)) => counts()?.map(|n| Test::Among(kin, what, n)),
            Some(What::Repeated) => Some(Test::Repeated(self.same(term.same()?, Pick::Asked))),
            Some(What::Unique) => Some(Test::Alone(self.same(term.same()?, Pick::Every))),
            Some(What::Distinct) => Some(Test::Alone(self.same(term.same()?, Pick::Later))),
            Some(
                What::Copies | What::CopiesFrom | What::CopiesUpTo | What::CopyIn | What::PerGroup,
            ) => {
                self.limit_copies(term, &value)?;
                term.how.asks().then_some(Test::Any)
            }
            Some(What::Count) => {
                if !value.is_empty() {
                    let most = value.parse().ok()?;
                    self.most = Some(self.most.map_or(most, |old| old.min(most)));
                }
                term.how.asks().then_some(Test::Any)
            }
            Some(What::Inside) => inside(&value).map(|all| self.path(&all)),
            Some(What::Under) => inside(&value).map(|all| {
                self.paths.push(PathTerm {
                    goes_in: true,
                    ..PathTerm::new(&all)
                });
                Test::Path(self.paths.len() - 1)
            }),
            Some(What::Type) => {
                (!value.is_empty()).then(|| Test::Type(Box::new(TypeTerm::new(&value))))
            }
            Some(What::List) => {
                let names = value.split('|').map(str::trim);
                let names = names.filter(|name| !name.is_empty()).map(Pattern::new);
                Some(names.collect::<Vec<_>>())
                    .filter(|names| !names.is_empty())
                    .map(Test::List)
            }
        })
    }

    /// The position of this way of comparing in [`Query::sames`].
    fn same(&mut self, same: Same, pick: Pick) -> usize {
        let this = (same, pick);
        let known = self.sames.iter().position(|old| *old == this);
        known.unwrap_or_else(|| {
            self.sames.push(this);
            self.sames.len() - 1
        })
    }

    /// What a term says about the groups of equals. `None` if it can't be understood.
    fn limit_copies(&mut self, term: &Term, value: &str) -> Option<()> {
        if value.is_empty() {
            return Some(());
        }
        // It applies to the whole search, and its opposite would have nothing to apply to.
        if term.is_not {
            return None;
        }
        let limit = |sign: &str| {
            let is_plain = value.bytes().all(|b| b.is_ascii_digit());
            is_plain.then(|| terms::counts(&format!("{sign}{value}")))?
        };
        match term.what {
            Some(What::CopyIn) => {
                // Accents make a different folder, and the value already comes without them.
                let folder = term.raw();
                let is_full = slash::is_rooted(folder) || (!slash::IS_UNIX && folder.contains(':'));
                self.copies.places.push(is_full.then(|| folder.to_owned())?);
            }
            Some(What::PerGroup) => {
                let each: usize = value.parse().ok()?;
                self.copies.each = Some(self.copies.each.map_or(each, |old| old.min(each)));
            }
            Some(What::CopiesFrom) => self.copies.counts.extend(limit(">=")?),
            Some(What::CopiesUpTo) => self.copies.counts.extend(limit("<=")?),
            _ => self.copies.counts.extend(terms::counts(value)?),
        }
        Some(())
    }

    /// Same as the one above, for a term that has no function.
    fn name_or_path(&mut self, term: &Term, value: &str) -> Option<Option<Test>> {
        let how = &term.how;
        if value.is_empty() {
            // `arquivo:` on its own already asks for something. The other words, only together with what comes after.
            return Some(how.asks().then_some(Test::Any));
        }
        if how.regex {
            let source = (term.raw().to_owned(), *how);
            let regex = Regex::new(term.raw(), how.form())?;
            let is_path = how.path.unwrap_or(regex.is_path());
            let text = TextTerm {
                regex,
                is_path,
                source,
                ..Default::default()
            };
            return self.text(text).map(Some);
        }
        self.written(term, value).map(Some)
    }

    /// A piece of a name or a path, compared the way the term asks. What can be checked without an expression doesn't go through one.
    fn written(&mut self, term: &Term, value: &str) -> Option<Test> {
        let how = &term.how;
        let has_wildcard = Pattern::is_in(value);
        let is_deep = value.contains("**");
        let is_path = how.path.unwrap_or(is_deep || value.contains(slash::SIGNS));
        let is_loose = how.form() == Form::Loose;
        let is_open = how.start.is_none() && how.end.is_none();
        if is_loose && is_open && !(is_deep && is_path) {
            return Some(match how.path {
                None => self.test(value),
                Some(true) => self.path(value),
                Some(false) if has_wildcard => Test::Whole(Pattern::new(value)),
                Some(false) => Test::Piece(Box::new(Finder::new(value).into_owned())),
            });
        }
        let mut edges = how.edges(has_wildcard, is_path);
        // Where the term itself is already not a letter, the word ends there: `src\` can't require that nothing comes after the slash.
        if edges.start == Some(Look::WordStart) && !value.starts_with(is_letter) {
            edges.start = None;
        }
        if edges.end == Some(Look::WordEnd) && !value.ends_with(is_letter) {
            edges.end = None;
        }
        if is_path && edges.start.is_none() && slash::is_whole_folder(term.raw()) {
            edges.start = Some(Look::PartStart);
        }
        let has_words = [edges.start, edges.end]
            .iter()
            .any(|look| matches!(look, Some(Look::WordStart | Look::WordEnd)));
        if is_loose && !is_path && !has_words {
            let any = |edge: Option<Look>| if edge.is_none() { "*" } else { "" };
            let pattern = format!("{}{value}{}", any(edges.start), any(edges.end));
            return Some(Test::Whole(Pattern::new(&pattern)));
        }
        let mut text = term.raw().to_owned();
        if has_wildcard && is_path {
            // A slash at the start says nothing that the start of a part doesn't already say, and at the end it asks for what is inside.
            if !slash::is_rooted(&text) {
                text = text.trim_start_matches(SLASH).to_owned();
            }
            if text.ends_with(SLASH) {
                text += "**";
            }
        }
        let filter = filter(&text, how.form(), is_path, edges);
        let pieces = has_wildcard.then(|| {
            let parts = text.split(['*', '?']).filter(|part| !part.is_empty());
            let write = |part: &str| {
                let mut out = Vec::new();
                how.form().write(part.as_bytes(), &mut out);
                out
            };
            parts.map(write).collect()
        });
        self.text(TextTerm {
            regex: Regex::like(&text, edges, how.form(), is_path)?,
            is_path,
            source: (term.raw().to_owned(), *how),
            filter,
            pieces,
            ..Default::default()
        })
    }

    fn path(&mut self, value: &str) -> Test {
        self.paths.push(PathTerm::new(value));
        Test::Path(self.paths.len() - 1)
    }

    /// `None` when the search already has too many expressions.
    fn text(&mut self, text: TextTerm) -> Option<Test> {
        if let Some(same) = self.texts.iter().find(|t| t.source == text.source) {
            return Some(Test::Text(same.clone()));
        }
        let steps: usize = self.texts.iter().map(|text| text.regex.len()).sum();
        if self.texts.len() >= MAX_TEXTS || steps + text.regex.len() > MAX_STEPS {
            return None;
        }
        let text = Arc::new(TextTerm {
            at: self.texts.len(),
            ..text
        });
        self.texts.push(text.clone());
        Some(Test::Text(text))
    }

    /// What a piece of a name or a path asks for.
    fn test(&mut self, value: &str) -> Test {
        // On Linux the first slash is the root. On Windows it only says that what comes after is the start of a name.
        let inside = if slash::IS_UNIX {
            value
        } else {
            value.trim_start_matches(SLASH)
        };
        let is_path = inside.contains(slash::SIGNS);
        if value.is_empty() {
            Test::Any
        } else if Pattern::is_in(value) && !is_path {
            Test::Whole(Pattern::new(inside))
        } else if is_path || value.contains(SLASH) {
            self.path(value)
        } else {
            Test::Piece(Box::new(Finder::new(value).into_owned()))
        }
    }

    pub fn only(mut self, kind: Option<Kind>) -> Self {
        self.kind = kind;
        self
    }

    /// Leaves out the folders at these paths. What doesn't exist changes nothing.
    pub fn without(mut self, folders: &[String]) -> Self {
        self.each_inside(&mut |query| query.without = folders.to_vec());
        self
    }

    pub(crate) fn hiding(mut self, folders: Vec<usize>) -> Self {
        self.each_inside(&mut |query| query.hidden = folders.clone());
        self
    }

    /// Hides what is inside these folders, and leaves each one's name in sight.
    pub(crate) fn shutting(mut self, folders: &[usize]) -> Self {
        self.each_inside(&mut |query| query.shut = folders.to_vec());
        self
    }

    /// This search and the ones inside it. What one can't see the others can't either: a `contém:repetidos:` would say that an equal exists there.
    fn each_inside(&mut self, change: &mut dyn FnMut(&mut Self)) {
        change(self);
        for (_, query) in &mut self.relatives {
            query.each_inside(change);
        }
    }

    /// The size, date or extension term that couldn't be understood, as it was written. With it the search finds nothing, instead of pretending it is not there.
    pub fn unclear(&self) -> Option<&str> {
        self.unclear.as_deref()
    }

    #[cfg(test)]
    pub(crate) fn tire(&self) {
        self.relatives.iter().for_each(|(_, query)| query.tire());
        self.texts.iter().for_each(|text| text.regex.tire());
    }

    /// How many of the hits show, counting from the start of the list as it is sorted.
    pub fn most(&self) -> Option<usize> {
        self.most.map(|most| most as usize)
    }

    /// The answer can change when the day turns, even if the disk stays still.
    pub fn has_date(&self) -> bool {
        let clauses = self.clauses();
        let mut tests = clauses.iter().map(|clause| &clause.test);
        tests.any(|test| matches!(test, Test::Moment(..)))
            || self.relatives.iter().any(|(_, query)| query.has_date())
    }

    /// And even on the same day, because one of the terms counts time back from now.
    pub fn is_rolling(&self) -> bool {
        self.is_rolling
    }

    fn clauses(&self) -> Vec<&Clause> {
        let mut out = Vec::new();
        let needs = self.needs.iter().chain(&self.late);
        needs.for_each(|need| need.clauses(&mut out));
        out
    }

    /// Whether one of these names, as they are on disk, can be in the result. It only looks at the name, so a yes may still turn out to be a no.
    pub(crate) fn could_have<'a>(&self, names: impl Iterator<Item = &'a [u8]>) -> bool {
        let desk = Desk::new(self);
        let mut names = names;
        names.any(|raw| {
            let name = Name {
                fold: &folded(raw),
                raw,
                desk: &desk,
            };
            self.glance(&self.needs, &name).0 != 0
        })
    }

    /// Whether everything this search finds was already in what `old` finds, as when someone types one more letter. It is only sure of what is simple: in `old`, only pieces of names, and here each of them inside a longer one, with whatever else there is.
    pub(crate) fn narrows(&self, old: &Self) -> bool {
        let piece = |need: &Need| match need {
            Need::One(Clause {
                is_not: false,
                sides: BOTH,
                test: Test::Piece(finder),
            }) => Some(finder.needle().to_vec()),
            _ => None,
        };
        let mine: Vec<Vec<u8>> = self.needs.iter().filter_map(piece).collect();
        let goes_on = |need: &Need| {
            let old = piece(need);
            old.is_some_and(|old| mine.iter().any(|new| Finder::new(&old).find(new).is_some()))
        };
        let is_simple = old.late.is_empty() && old.unclear.is_none();
        is_simple
            && old.needs.iter().all(goes_on)
            && self.kind == old.kind
            && self.without == old.without
            && self.hidden == old.hidden
            && self.shut == old.shut
    }

    /// On which sides an item with this name can still qualify, and on which it already does for sure.
    fn glance(&self, needs: &[Need], name: &Name) -> (Sides, Sides) {
        self.glance_at(needs.iter(), name)
    }

    /// The search split in two, when each term about the path is a requirement of its own. Inside a group with `|` they depend on one another, and then each item is checked whole.
    fn by_folder(&self) -> Option<ByFolder<'_>> {
        let is_alone = self.unclear.is_none() && !self.texts.iter().any(|text| text.is_path);
        if self.paths.is_empty() || !is_alone {
            return None;
        }
        let mut plan = ByFolder::default();
        for need in &self.needs {
            if let Need::One(clause) = need
                && let Test::Path(at) = clause.test
            {
                plan.paths.push((clause, at));
                continue;
            }
            let mut clauses = Vec::new();
            need.clauses(&mut clauses);
            if clauses.iter().any(|c| matches!(c.test, Test::Path(_))) {
                return None;
            }
            plan.rest.push(need);
        }
        (!plan.paths.is_empty()).then_some(plan)
    }

    fn glance_at<'a>(&self, needs: impl Iterator<Item = &'a Need>, name: &Name) -> (Sides, Sides) {
        if self.unclear.is_some() {
            return (0, 0);
        }
        let (sure, maybe) = all_glance(needs, name);
        let mut could = sure | maybe;
        if could == 0 {
            return (0, 0);
        } // The kind comes from the name, and the only doubt in it is whether the item is a folder.
        if let Some(kind) = self.kind {
            let is_kind = |is_dir| kind == Kind::of(is_dir, extension(name.fold));
            for is_dir in [false, true] {
                if !is_kind(is_dir) {
                    could &= !side(is_dir);
                }
            }
        }
        (could, sure & could)
    }

    fn accepts(&self, needs: &[Need], item: &Item<impl Facts>) -> bool {
        let (could, sure) = self.glance(needs, item.name);
        let side = side(item.is_dir);
        sure & side != 0 || (could & side != 0 && needs.iter().all(|need| need.holds(item)))
    }

    /// The stretches the terms found in an item, for the window to highlight: first the folder's, then the name's. They are byte positions, in order and without overlap.
    pub fn marks(&self, folder: &[u8], name: &[u8]) -> [Vec<Range<usize>>; 2] {
        let mut found = [Vec::new(), Vec::new()];
        let clauses = self.clauses();
        let shown = || clauses.iter().filter(|c| !c.is_not);
        let (fold, places) = folded_with_places(name);
        let desk = Desk::new(self);
        let this = Name {
            fold: &fold,
            raw: name,
            desk: &desk,
        };
        for clause in shown() {
            if let Test::Text(text) = &clause.test
                && !text.is_path
            {
                let (shown, places) = text.regex.form().with_places(name);
                let hits = text.places(&shown).into_iter();
                found[1].extend(hits.map(|h| places[h.start]..places[h.end]));
                continue;
            }
            let hits = match &clause.test {
                Test::Piece(finder) => {
                    let len = finder.needle().len();
                    finder.find_iter(&fold).map(|at| at..at + len).collect()
                }
                Test::Whole(pattern) => pattern.places(&fold).unwrap_or_default(),
                Test::Extension(_) if clause.on_name(&this) == Some(true) => {
                    let start = fold.len() - extension(&fold).len();
                    std::iter::once(start..fold.len()).collect()
                }
                _ => Vec::new(),
            };
            found[1].extend(hits.into_iter().map(|h| places[h.start]..places[h.end]));
        }
        let paths = shown().filter_map(|c| match c.test {
            Test::Path(at) => Some(&self.paths[at]),
            _ => None,
        });
        let paths: Vec<&PathTerm> = paths.collect();
        let texts = shown().filter_map(|c| match &c.test {
            Test::Text(text) if text.is_path => Some(text),
            _ => None,
        });
        let texts: Vec<&Arc<TextTerm>> = texts.collect();
        if !paths.is_empty() || !texts.is_empty() {
            let mut path = folder.to_vec();
            if !path.is_empty() {
                path.push(slash::BYTE);
            }
            let start = path.len();
            path.extend(name);
            let mut add = |hit: Range<usize>| {
                found[0].push(hit.start..hit.end.min(folder.len()));
                found[1].push(hit.start.max(start) - start..hit.end.max(start) - start);
            };
            let (fold, places) = folded_with_places(&path);
            for hit in paths.iter().flat_map(|p| p.places(&fold)) {
                add(places[hit.start]..places[hit.end]);
            }
            for text in texts {
                let (shown, places) = text.regex.form().with_places(&path);
                let hits = text.places(&shown).into_iter();
                hits.for_each(|hit| add(places[hit.start]..places[hit.end]));
            }
        }
        found.map(tidy)
    }
}

/// Puts them in order, joins the ones that touch and drops the empty ones.
fn tidy(mut marks: Vec<Range<usize>>) -> Vec<Range<usize>> {
    marks.retain(|m| m.start < m.end);
    marks.sort_unstable_by_key(|m| m.start);
    let mut out: Vec<Range<usize>> = Vec::with_capacity(marks.len());
    for mark in marks {
        match out.last_mut() {
            Some(last) if mark.start <= last.end => last.end = last.end.max(mark.end),
            _ => out.push(mark),
        }
    }
    out
}

/// Who picks, in each group of equals, the ones that count as duplicates.
struct Keeper<'a> {
    catalog: &'a Catalog,
    copies: &'a Copies,
    /// One for each folder of [`Copies::places`].
    places: Vec<Covered>,
}

impl Keeper<'_> {
    /// Marks the ones that count in this group, which comes in name order and may have only one.
    fn keep<T>(&self, group: &[T], item: impl Fn(&T) -> u32, pick: Pick, out: &Marker) {
        if group.len() < 2 {
            return;
        }
        let kept = match pick {
            Pick::Every => group,
            Pick::Later => &group[1..],
            Pick::Asked => {
                let has_one = |place: &Covered| {
                    let mut folders = group.iter().map(|one| self.catalog.parent_slot(item(one)));
                    folders.any(|folder| place.has(folder))
                };
                let count = group.len() as u64;
                let counts = &self.copies.counts;
                if !counts.iter().all(|c| c.has(count)) || !self.places.iter().all(has_one) {
                    return;
                }
                &group[..self
                    .copies
                    .each
                    .map_or(group.len(), |each| each.min(group.len()))]
            }
        };
        kept.iter().for_each(|one| out.add(item(one)));
    }
}

/// The requirements about the path, with the position of each in [`Query::paths`], and the others.
#[derive(Default)]
struct ByFolder<'a> {
    paths: Vec<(&'a Clause, usize)>,
    rest: Vec<&'a Need>,
}

/// Items chosen by one thread, which sees them in order. The words before the first one are left out.
#[derive(Clone, Default)]
struct Bits {
    first: usize,
    words: Vec<u64>,
}

impl Bits {
    fn add(&mut self, item: usize) {
        if self.words.is_empty() {
            self.first = item / 64;
        }
        let at = item / 64 - self.first;
        if self.words.len() <= at {
            self.words.resize(at + 1, 0);
        }
        self.words[at] |= 1 << (item & 63);
    }

    fn join(self, words: &mut [u64]) {
        for (word, more) in words[self.first..].iter_mut().zip(self.words) {
            *word |= more;
        }
    }
}

/// All of these items, each with its bit.
fn all_of(items: usize) -> Vec<u64> {
    let word = |i| match items - i * 64 {
        left if left < 64 => (1u64 << left) - 1,
        _ => !0,
    };
    (0..items / 64 + 1).map(word).collect()
}

/// What one thread read in [`Catalog::pass_by_folder`].
#[derive(Default)]
struct Share {
    folders: Marks,
    /// The items that meet [`ByFolder::rest`].
    rest: Bits,
    /// For each path term, the items with the name its last part asks for.
    named: Vec<Bits>,
}

/// What each folder matches in each path term, in the catalog's single folder numbering.
#[derive(Default)]
struct Marks {
    up: Vec<u32>,
    terms: Vec<Vec<u64>>,
    /// For each of [`Query::texts`] that looks at the path.
    trails: Vec<Option<Trail>>,
    /// One of the trails went past what is accepted to keep.
    is_lost: bool,
}

impl Marks {
    fn with(terms: usize) -> Self {
        Self {
            terms: vec![Vec::new(); terms],
            ..Default::default()
        }
    }

    /// Parts `0..=part` match this folder and the ones above, in order.
    fn chain(&self, term: usize, mut slot: usize, mut part: usize) -> bool {
        let masks = &self.terms[term];
        loop {
            if masks[slot] >> part & 1 == 0 {
                return false;
            }
            let up = self.up[slot] as usize;
            if part == 0 {
                return true;
            }
            if up == slot {
                return false;
            }
            slot = up;
            part -= 1;
        }
    }

    /// An item with this mask, inside this folder, matches the term.
    fn matches(&self, term: usize, path: &PathTerm, mask: u64, parent: usize) -> bool {
        let parts = path.parts.len();
        (path.goes_in && self.terms[term][parent] & INSIDE != 0)
            || (mask & LAST != 0 && (parts == 1 || self.chain(term, parent, parts - 2)))
    }

    /// What each folder already settles about what is directly in it: 1 when everything matches, 2 when what has the right name does.
    fn below(&self, term: usize, path: &PathTerm) -> Vec<u8> {
        let parts = path.parts.len();
        // Nothing matches a term with more folders than there are bits for them.
        if parts - 1 > MAX_PARTS {
            return vec![0; self.up.len()];
        }
        let settle = |slot: usize| {
            let all = path.goes_in && self.terms[term][slot] & INSIDE != 0;
            let named = !all && (parts == 1 || self.chain(term, slot, parts - 2));
            all as u8 | (named as u8) << 1
        };
        (0..self.up.len()).map(settle).collect()
    }

    /// Marks the folders where the term matched and, if it applies to what is inside, spreads to the ones below.
    fn spread(&mut self, term: usize, path: &PathTerm) {
        let parts = path.parts.len();
        let mut climb = Vec::new();
        for start in 0..self.up.len() {
            let mut slot = start;
            while self.terms[term][slot] & KNOWN == 0 {
                climb.push(slot);
                let up = self.up[slot] as usize;
                if up == slot {
                    break;
                }
                slot = up;
            }
            let mut inside = self.terms[term][slot] & INSIDE != 0;
            while let Some(slot) = climb.pop() {
                let mask = self.terms[term][slot];
                let up = self.up[slot] as usize;
                inside = (path.goes_in && inside)
                    || (mask & LAST != 0
                        && (parts == 1 || (up != slot && self.chain(term, up, parts - 2))));
                self.terms[term][slot] |= KNOWN | if inside { INSIDE } else { 0 };
            }
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Order {
    Name,
    Path,
    Size,
    Modified,
    Extension,
    Kind,
    Created,
    Accessed,
    Attributes,
    Seen,
}

impl Order {
    /// Each one at the position of its number, which is what goes through the channel and is kept in the registry.
    pub const ALL: [Self; 10] = [
        Self::Name,
        Self::Path,
        Self::Size,
        Self::Modified,
        Self::Extension,
        Self::Kind,
        Self::Created,
        Self::Accessed,
        Self::Attributes,
        Self::Seen,
    ];

    /// The date it sorts by.
    pub fn moment(self) -> Option<Moment> {
        Some(match self {
            Self::Modified => Moment::Modified,
            Self::Created => Moment::Created,
            Self::Accessed => Moment::Accessed,
            Self::Seen => Moment::Seen,
            _ => return None,
        })
    }

    /// Whoever picks one of these wants to see the largest or the newest first.
    pub fn starts_descending(self) -> bool {
        self == Self::Size || self.moment().is_some()
    }
}

/// A group for each item: the index file ones by position, the recent ones by their place in their list.
struct Groups {
    count: usize,
    base: Vec<u32>,
    recent: Vec<u32>,
}

impl Groups {
    fn of(&self, item: u32) -> usize {
        match Catalog::as_recent(item) {
            Some(at) => self.recent[at] as usize,
            None => self.base[item as usize] as usize,
        }
    }
}

/// What is known about each folder in [`Inside`].
const UNKNOWN: u8 = 0;
const OUT: u8 = 1;
const IN: u8 = 2;

/// Some folders and everything inside them. Whether a folder is one of them is only found out when someone asks, by going up from it, and the answer stays noted for all the threads: whoever writes at the same time writes the same thing.
struct Inside {
    state: Vec<AtomicU8>,
    up: Vec<u32>,
}

impl Inside {
    fn has(&self, start: usize) -> bool {
        let look = |slot: usize| self.state[slot].load(Relaxed);
        let up = |slot: usize| Some(self.up[slot] as usize).filter(|up| *up != slot);
        let climb = || std::iter::successors(Some(start), |slot| up(*slot));
        let known = climb().map(look).find(|state| *state != UNKNOWN);
        let found = known.unwrap_or(OUT);
        for slot in climb().take_while(|slot| look(*slot) == UNKNOWN) {
            self.state[slot].store(found, Relaxed);
        }
        found == IN
    }
}

/// A yes or no for each folder. `None` when it would be no for all of them.
struct Covered(Option<Inside>);

impl Covered {
    fn has(&self, slot: usize) -> bool {
        self.0.as_ref().is_some_and(|inside| inside.has(slot))
    }
}

/// With up to this many hits, going up from each one costs less than preparing the answer for every folder.
const FEW: usize = 1000;

/// Result of a search, in name order.
pub struct Hits {
    base: BitVecBuf,
    in_base: usize,
    /// Recent hits, with the position of each in the final result.
    recent: Vec<(u32, u32)>,
    /// A regular expression cost too much, and the search was left without an answer.
    is_lost: bool,
}

impl Hits {
    pub fn len(&self) -> usize {
        self.in_base + self.recent.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// A piece of the result, which is what fits on the screen.
    pub fn page(&self, range: Range<usize>) -> Vec<u32> {
        let range = range.start.min(self.len())..range.end.min(self.len());
        let base = self.base.view();
        let bits = base.words.len() * 64;
        let mut recent = self
            .recent
            .partition_point(|r| (r.0 as usize) < range.start);
        let first = range.start - recent;
        let mut item = if first < self.in_base {
            base.select(first)
        } else {
            bits
        };
        let mut out = Vec::with_capacity(range.len());
        for at in range {
            if self.recent.get(recent).is_some_and(|r| r.0 as usize == at) {
                out.push(self.recent[recent].1);
                recent += 1;
            } else {
                out.push(item as u32);
                item = base.next_one(item + 1, bits);
            }
        }
        out
    }
}

/// The hits already come by name. Handing each to its group, without changing the order among them, is cheaper than sorting.
fn share_out(items: &[u32], groups: usize, of: impl Fn(u32) -> usize) -> Vec<u32> {
    let mut next = vec![0; groups + 1];
    for item in items {
        next[of(*item) + 1] += 1;
    }
    for i in 1..next.len() {
        next[i] += next[i - 1];
    }
    let mut sorted = vec![0; items.len()];
    for item in items {
        let at = &mut next[of(*item)];
        sorted[*at] = *item;
        *at += 1;
    }
    sorted
}

impl Catalog {
    /// Splits the blocks of names among the threads. Since names and items have the same order, each one also takes care of a contiguous stretch of items.
    fn in_parallel<T: Send>(&self, f: impl Fn(Range<usize>) -> T + Sync) -> Vec<T> {
        let blocks = self.view().names.blocks.len();
        let size = blocks.div_ceil(threads()).max(64);
        if blocks <= size {
            return vec![f(0..blocks)];
        }
        std::thread::scope(|s| {
            let f = &f;
            let workers: Vec<_> = (0..blocks)
                .step_by(size)
                .map(|first| s.spawn(move || f(first..(first + size).min(blocks))))
                .collect();
            workers.into_iter().map(|w| w.join().unwrap()).collect()
        })
    }

    fn each_name(&self, blocks: Range<usize>, mut f: impl FnMut(&[u8], Range<usize>)) {
        self.each_both(blocks, |fold, _, items| f(fold, items));
    }

    /// Each name in comparable form and as it is on disk.
    fn each_both(&self, blocks: Range<usize>, mut f: impl FnMut(&[u8], &[u8], Range<usize>)) {
        let mut folded = Vec::new();
        // While the start is ASCII, the comparable form has the same length as the name, and the repeated part can be reused.
        let mut plain = 0;
        self.each_raw_name(blocks, |shared, name, items| {
            let keep = shared.min(plain);
            folded.truncate(keep);
            fold_into(&name[keep..], &mut folded);
            plain = keep + name[keep..].iter().take_while(|b| **b < 0x80).count();
            f(&folded, name, items);
        });
    }
    fn marks(&self, query: &Query) -> Marks {
        let v = self.view();
        let count = query.paths.len();
        let has_trail = query.texts.iter().any(|text| text.is_path);
        if count == 0 && !has_trail {
            return Marks::default();
        }
        let pieces = self.in_parallel(|blocks| {
            let mut names = Names::default();
            let mut piece = Marks::with(count);
            let mut masks = Vec::new();
            self.each_both(blocks, |name, raw, items| {
                if v.folder.next_one(items.start, items.end) == items.end {
                    return;
                }
                masks.clear();
                masks.extend(query.paths.iter().map(|p| p.mask(name)));
                let folders = self.note_folders(&mut piece, &masks, items);
                if has_trail {
                    (0..folders).for_each(|_| names.push(raw));
                }
            });
            (piece, names)
        });
        self.join_marks(query, pieces)
    }

    /// Takes note of the folders among these items, which all have the same name.
    fn note_folders(&self, piece: &mut Marks, masks: &[u64], items: Range<usize>) -> usize {
        let v = self.view();
        let before = piece.up.len();
        let mut item = v.folder.next_one(items.start, items.end);
        while item < items.end {
            piece.up.push(self.parent_slot(item as u32) as u32);
            for (term, mask) in piece.terms.iter_mut().zip(masks) {
                term.push(*mask);
            }
            item = v.folder.next_one(item + 1, items.end);
        }
        piece.up.len() - before
    }

    fn join_marks(&self, query: &Query, pieces: Vec<(Marks, Names)>) -> Marks {
        let v = self.view();
        let count = query.paths.len();
        let has_trail = query.texts.iter().any(|text| text.is_path);
        let slots = v.folders + self.recent.len();
        let mut names = Names::default();
        let mut out = Marks {
            up: Vec::with_capacity(slots),
            terms: (0..count).map(|_| Vec::with_capacity(slots)).collect(),
            ..Default::default()
        };
        for (piece, more) in pieces {
            out.up.extend(piece.up);
            for (term, more) in out.terms.iter_mut().zip(piece.terms) {
                term.extend(more);
            }
            names.append(more);
        }
        for (i, r) in self.recent.iter().enumerate() {
            let is_folder = r.alive && r.is_dir;
            let slot = v.folders + i;
            let up = if is_folder {
                self.parent_slot(Self::recent_ref(i))
            } else {
                slot
            };
            out.up.push(up as u32);
            let name = folded(&r.name);
            for (term, path) in out.terms.iter_mut().zip(&query.paths) {
                term.push(if is_folder { path.mask(&name) } else { 0 });
            }
            if has_trail {
                names.push(if is_folder { &r.name } else { b"" });
            }
        }
        let trail = |text: &Arc<TextTerm>| {
            let trail = || Trail::new(text, &out.up, &names);
            text.is_path.then(trail).flatten()
        };
        out.trails = query.texts.iter().map(trail).collect();
        let is_lost =
            |(text, trail): (&Arc<TextTerm>, &Option<Trail>)| text.is_path && trail.is_none();
        out.is_lost = query.texts.iter().zip(&out.trails).any(is_lost);
        for (term, path) in query.paths.iter().enumerate() {
            out.spread(term, path);
        }
        out
    }

    pub fn search(&self, query: &Query) -> Hits {
        self.search_among(query, None)
    }

    /// The same, making use of the search that came right before, with the catalog still as it was. With many hits, going through all the names in order costs less than reading each of theirs.
    pub fn search_after(&self, query: &Query, old: &Query, hits: &Hits) -> Hits {
        let is_worth = hits.in_base <= FEW.max(self.view().items / 32) && query.narrows(old);
        self.search_among(query, is_worth.then_some(hits))
    }

    /// Only looks at the items of `among`, if there is one.
    pub(crate) fn search_among(&self, query: &Query, among: Option<&Hits>) -> Hits {
        let clauses = query.clauses();
        let has = |is_it: fn(&Test) -> bool| clauses.iter().any(|clause| is_it(&clause.test));
        let relatives = query.relatives.iter();
        let inside: Vec<(Kin, Hits)> = relatives.map(|(kin, q)| (*kin, self.search(q))).collect();
        let needs = Needs {
            depth: has(|test| matches!(test, Test::Depth(_))),
            length: has(|test| matches!(test, Test::Reach(_))),
            counts: has(|test| matches!(test, Test::Among(..))),
            below: has(|test| matches!(test, Test::Among(Kin::Descendant, ..))),
        };
        let tree = self.tree(needs, &inside);
        let (marks, found) = match query.by_folder() {
            Some(plan) => {
                let (marks, words) = self.pass_by_folder(query, &plan, &tree);
                let found = self.pass_loose(query, &query.needs, &marks, &tree, &[], words);
                (marks, found)
            }
            None => {
                let marks = self.marks(query);
                let words = match among {
                    Some(hits) => self.pass_among(query, &marks, &tree, hits),
                    None => self.pass_index(query, &query.needs, &marks, &tree, &[]),
                };
                let found = self.pass_loose(query, &query.needs, &marks, &tree, &[], words);
                (marks, found)
            }
        };
        let is_lost = marks.is_lost || inside.iter().any(|(_, hits)| hits.is_lost);
        drop(inside);
        let Found {
            mut words,
            mut recent,
        } = found;
        for (word, removed) in words.iter_mut().zip(&self.removed) {
            *word &= !removed;
        }
        let (out, whole) = self.outside(query);
        self.leave_out(&out, &mut words);
        for (i, is_in) in recent.iter_mut().enumerate() {
            let is_out = || out.has(self.parent_slot(Self::recent_ref(i)));
            *is_in = *is_in && self.recent[i].alive && !is_out();
        }
        for folder in whole.into_iter().map(|slot| self.slot_ref(slot)) {
            match Self::as_recent(folder) {
                Some(at) => recent[at] = false,
                None => words[folder as usize / 64] &= !(1 << (folder & 63)),
            }
        }
        if !query.late.is_empty() {
            let found = Found { words, recent };
            let repeated = self.repeated(&found, query);
            let more = self.pass(query, &query.late, &marks, &tree, &repeated);
            Found { words, recent } = found;
            words.iter_mut().zip(more.words).for_each(|(w, m)| *w &= m);
            recent
                .iter_mut()
                .zip(more.recent)
                .for_each(|(r, m)| *r &= m);
        }

        let is_lost = is_lost || query.texts.iter().any(|text| text.regex.is_tired());
        if is_lost {
            // Only an expression made for it costs this much, and half an answer would be a wrong answer.
            words.fill(0);
            recent.fill(false);
        }

        let in_base = words.iter().map(|w| w.count_ones() as usize).sum();
        let base = BitVecBuf::from_words(words);
        let mut recent: Vec<(u32, u32)> = self
            .recent
            .iter()
            .enumerate()
            .filter(|(i, _)| recent[*i])
            .map(|(i, r)| (r.place, Self::recent_ref(i)))
            .collect();
        recent.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| self.cmp_recent(a.1, b.1)));
        for (i, r) in recent.iter_mut().enumerate() {
            r.0 = base.view().rank(r.0 as usize) as u32 + i as u32;
        }
        Hits {
            base,
            in_base,
            recent,
            is_lost,
        }
    }

    /// The same as [`Catalog::marks`] and [`Catalog::pass_index`], reading each name only once: while the folders are being noted, the names answer what they can, and then each item only has to look at its folder.
    fn pass_by_folder(&self, query: &Query, plan: &ByFolder, tree: &Tree) -> (Marks, Vec<u64>) {
        let v = self.view();
        let takes_all = plan.rest.is_empty() && query.kind.is_none();
        let only_folders = takes_all && query.paths.iter().all(PathTerm::ends_open);
        let shares = self.in_parallel(|blocks| {
            if only_folders {
                self.read_folders(query, blocks)
            } else {
                self.read_by_folder(query, plan, tree, blocks)
            }
        });
        let mut words = if takes_all {
            all_of(v.items)
        } else {
            vec![0; v.items / 64 + 1]
        };
        // Where any name will do, there is nothing to keep about them.
        let mut named: Vec<Vec<u64>> = (query.paths.iter())
            .map(|path| vec![0; if path.ends_open() { 0 } else { words.len() }])
            .collect();
        let mut folders = Vec::new();
        for share in shares {
            folders.push((share.folders, Names::default()));
            share.rest.join(&mut words);
            for (named, more) in named.iter_mut().zip(share.named) {
                more.join(named);
            }
        }
        let marks = self.join_marks(query, folders);
        self.keep_by_folder(query, plan, &marks, &named, &mut words);
        (marks, words)
    }

    fn read_folders(&self, query: &Query, blocks: Range<usize>) -> Share {
        let mut folders = Marks::with(query.paths.len());
        let (mut fold, mut masks) = (Vec::new(), Vec::new());
        self.each_folder_name(blocks, |raw, items| {
            fold.clear();
            fold_into(raw, &mut fold);
            masks.clear();
            masks.extend(query.paths.iter().map(|p| p.mask(&fold)));
            self.note_folders(&mut folders, &masks, items);
        });
        Share {
            folders,
            ..Default::default()
        }
    }

    fn read_by_folder(
        &self,
        query: &Query,
        plan: &ByFolder,
        tree: &Tree,
        blocks: Range<usize>,
    ) -> Share {
        let v = self.view();
        let count = query.paths.len();
        let takes_all = plan.rest.is_empty() && query.kind.is_none();
        let mut share = Share {
            folders: Marks::with(count),
            named: vec![Bits::default(); count],
            ..Default::default()
        };
        let mut masks = Vec::new();
        let desk = Desk::new(query);
        // What is left to ask has nothing to do with the path.
        let scene = Scene {
            catalog: self,
            query,
            marks: &Marks::default(),
            masks: &[],
            is_root: false,
            tree,
            repeated: &[],
        };
        self.each_both(blocks, |fold, raw, items| {
            masks.clear();
            if v.folder.next_one(items.start, items.end) < items.end {
                masks.extend(query.paths.iter().map(|p| p.mask(fold)));
                self.note_folders(&mut share.folders, &masks, items.clone());
            } else {
                // The other parts are only looked for in folders.
                masks.extend(query.paths.iter().map(|p| p.last(fold)));
            }
            let name = Name {
                fold,
                raw,
                desk: &desk,
            };
            if !takes_all {
                let (could, sure) = query.glance_at(plan.rest.iter().copied(), &name);
                if could == 0 {
                    return;
                }
                for item in items.clone() {
                    let is_dir = v.folder.get(item);
                    let this = Item {
                        name: &name,
                        is_dir,
                        facts: Known {
                            scene: &scene,
                            item: item as u32,
                        },
                    };
                    let is_in = sure & side(is_dir) != 0
                        || (could & side(is_dir) != 0
                            && plan.rest.iter().all(|need| need.holds(&this)));
                    if is_in {
                        share.rest.add(item);
                    }
                }
            }
            for ((named, mask), path) in share.named.iter_mut().zip(&masks).zip(&query.paths) {
                if mask & LAST != 0 && !path.ends_open() {
                    items.clone().for_each(|item| named.add(item));
                }
            }
        });
        share
    }

    /// Of these items, only the ones whose folder and name match what is asked about the path.
    fn keep_by_folder(
        &self,
        query: &Query,
        plan: &ByFolder,
        marks: &Marks,
        named: &[Vec<u64>],
        words: &mut [u64],
    ) {
        let v = self.view();
        let below: Vec<Vec<u8>> = (query.paths.iter().enumerate())
            .map(|(term, path)| marks.below(term, path))
            .collect();
        let hits = |at: usize, term: usize, mut left: u64| {
            let named = named[term].get(at).copied().unwrap_or(!0);
            let mut hits = 0;
            while left != 0 {
                let bit = left.trailing_zeros();
                left &= left - 1;
                let up = below[term][self.parent_slot(at as u32 * 64 + bit)] as u64;
                hits |= (up & 1 | (up >> 1 & (named >> bit) & 1)) << bit;
            }
            hits
        };
        let keep = |at: usize, word: &mut u64| {
            let dirs = v.folder.words[at];
            for (clause, term) in &plan.paths {
                let sides = match clause.sides {
                    FILE => !dirs,
                    FOLDER => dirs,
                    BOTH => !0,
                    _ => 0,
                };
                let hits = hits(at, *term, *word) & sides;
                *word &= if clause.is_not { !hits } else { hits };
            }
        };
        let size = words.len().div_ceil(threads()).max(64);
        std::thread::scope(|s| {
            for (i, words) in words.chunks_mut(size).enumerate() {
                let keep = &keep;
                s.spawn(move || {
                    for (at, word) in words.iter_mut().enumerate() {
                        keep(i * size + at, word);
                    }
                });
            }
        });
    }

    /// The items that meet these requirements and the kind. Deleted ones may still be among them.
    fn pass(
        &self,
        query: &Query,
        needs: &[Need],
        marks: &Marks,
        tree: &Tree,
        repeated: &[Found],
    ) -> Found {
        let words = self.pass_index(query, needs, marks, tree, repeated);
        self.pass_loose(query, needs, marks, tree, repeated, words)
    }

    /// The part of [`Catalog::pass`] about what is in the index file, without the roots.
    fn pass_index(
        &self,
        query: &Query,
        needs: &[Need],
        marks: &Marks,
        tree: &Tree,
        repeated: &[Found],
    ) -> Vec<u64> {
        let v = self.view();
        if needs.is_empty() && query.kind.is_none() && query.unclear.is_none() {
            return all_of(v.items);
        }
        let pieces = self.in_parallel(|blocks| {
            let mut found = Bits::default();
            let mut check = self.checker(query, needs, marks, tree, repeated);
            self.each_both(blocks, |fold, raw, items| {
                check(fold, raw, items, &mut found);
            });
            found
        });
        let mut words = vec![0; v.items / 64 + 1];
        pieces.into_iter().for_each(|found| found.join(&mut words));
        words
    }

    /// The part of [`Catalog::pass_index`] about the items of `among`, reading only their names.
    fn pass_among(&self, query: &Query, marks: &Marks, tree: &Tree, among: &Hits) -> Vec<u64> {
        let v = self.view();
        let base = among.base.view();
        // A few names are read before another thread even starts.
        let share = match among.in_base {
            0..=FEW => base.words.len(),
            _ => base.words.len().div_ceil(threads()),
        };
        let read = |(part, words): (usize, &[u64])| {
            let mut found = Bits::default();
            let mut check = self.checker(query, &query.needs, marks, tree, &[]);
            let (mut raw, mut fold) = (Vec::new(), Vec::new());
            for (i, word) in words.iter().enumerate() {
                let mut left = *word;
                while left != 0 {
                    let item = (part * share + i) * 64 + left.trailing_zeros() as usize;
                    v.read_name(item, &mut raw);
                    fold.clear();
                    fold_into(&raw, &mut fold);
                    check(&fold, &raw, item..item + 1, &mut found);
                    left &= left - 1;
                }
            }
            found
        };
        let mut words = vec![0; v.items / 64 + 1];
        let mut parts = base.words.chunks(share).enumerate();
        std::thread::scope(|s| {
            let read = &read;
            let first = parts.next();
            let workers: Vec<_> = parts.map(|part| s.spawn(move || read(part))).collect();
            first
                .map(read)
                .into_iter()
                .for_each(|found| found.join(&mut words));
            for worker in workers {
                worker.join().unwrap().join(&mut words);
            }
        });
        words
    }

    /// What says which of the items with a name meet all of `needs`, for one thread to use from one name to the next.
    fn checker<'a>(
        &'a self,
        query: &'a Query,
        needs: &'a [Need],
        marks: &'a Marks,
        tree: &'a Tree,
        repeated: &'a [Found],
    ) -> impl FnMut(&[u8], &[u8], Range<usize>, &mut Bits) + 'a {
        let v = self.view();
        let mut masks = Vec::new();
        let desk = Desk::new(query);
        move |fold, raw, items, found| {
            let name = Name {
                fold,
                raw,
                desk: &desk,
            };
            let (could, sure) = query.glance(needs, &name);
            if could == 0 {
                return;
            }
            masks.clear();
            if could != sure {
                masks.extend(query.paths.iter().map(|p| p.mask(fold)));
            }
            let scene = Scene {
                catalog: self,
                query,
                marks,
                masks: &masks,
                is_root: false,
                tree,
                repeated,
            };
            if could == sure {
                items
                    .filter(|item| sure & side(v.folder.get(*item)) != 0)
                    .for_each(|item| found.add(item));
                return;
            }
            for item in items {
                let is_dir = v.folder.get(item);
                let this = Item {
                    name: &name,
                    is_dir,
                    facts: Known {
                        scene: &scene,
                        item: item as u32,
                    },
                };
                let is_in = sure & side(is_dir) != 0
                    || (could & side(is_dir) != 0 && needs.iter().all(|need| need.holds(&this)));
                if is_in {
                    found.add(item);
                }
            }
        }
    }

    /// The part of [`Catalog::pass`] about the roots and what changed after the index file.
    fn pass_loose(
        &self,
        query: &Query,
        needs: &[Need],
        marks: &Marks,
        tree: &Tree,
        repeated: &[Found],
        mut words: Vec<u64>,
    ) -> Found {
        let v = self.view();
        let takes_all = needs.is_empty() && query.kind.is_none() && query.unclear.is_none();
        let desk = Desk::new(query);
        // The root is its own folder, and above it was seen as an item inside it. In a path term only its own name counts.
        if !takes_all {
            let mut raw = Vec::new();
            for root in v.volumes.iter().map(|r| r.root as usize) {
                let item = v.folder_item(root);
                self.read_name(item as u32, &mut raw);
                let name = Name {
                    fold: &folded(&raw),
                    raw: &raw,
                    desk: &desk,
                };
                let scene = Scene {
                    catalog: self,
                    query,
                    marks,
                    masks: &[],
                    is_root: true,
                    tree,
                    repeated,
                };
                let root = Item {
                    name: &name,
                    is_dir: true,
                    facts: Known {
                        scene: &scene,
                        item: item as u32,
                    },
                };
                let is_in = query.accepts(needs, &root);
                words[item / 64] &= !(1 << (item & 63));
                words[item / 64] |= (is_in as u64) << (item & 63);
            }
        }
        let is_in = |(i, r): (usize, &Recent)| {
            if !r.alive {
                return false;
            }
            let fold = folded(&r.name);
            let masks: Vec<u64> = query.paths.iter().map(|p| p.mask(&fold)).collect();
            let name = Name {
                fold: &fold,
                raw: &r.name,
                desk: &desk,
            };
            let scene = Scene {
                catalog: self,
                query,
                marks,
                masks: &masks,
                is_root: false,
                tree,
                repeated,
            };
            let this = Item {
                name: &name,
                is_dir: r.is_dir,
                facts: Known {
                    scene: &scene,
                    item: Self::recent_ref(i),
                },
            };
            query.accepts(needs, &this)
        };
        let recent = self.recent.iter().enumerate().map(is_in).collect();
        Found { words, recent }
    }

    /// Which of the hits are files with another equal among the hits themselves, for each way of being equal.
    fn repeated(&self, found: &Found, query: &Query) -> Vec<Found> {
        let copies = &query.copies;
        let covered = |path| self.all_in(self.folders_at(std::slice::from_ref(path)));
        let keeper = Keeper {
            catalog: self,
            copies,
            places: copies.places.iter().map(covered).collect(),
        };
        let sames = query.sames.iter();
        let named: Vec<(Same, Pick, Marker)> = sames
            .clone()
            .filter(|(same, _)| same.has(Same::NAME))
            .map(|(same, pick)| (*same, *pick, Marker::like(found)))
            .collect();
        if !named.is_empty() {
            self.repeated_names(found, &keeper, &named);
        }
        let mut named = named.into_iter();
        let each = sames.map(|(same, pick)| {
            if same.has(Same::NAME) {
                named.next().unwrap().2.done()
            } else {
                self.repeated_apart(found, &keeper, *same, *pick)
            }
        });
        each.collect()
    }

    /// What has to be equal besides the name.
    fn same_data(&self, same: Same, item: u32) -> (u64, [u32; 5]) {
        let (size, modified) = self.data(item);
        let when = |one: Same, value: &dyn Fn() -> u32| if same.has(one) { value() } else { 0 };
        (
            if same.has(Same::SIZE) { size } else { 0 },
            [
                when(Same::MODIFIED, &|| modified),
                when(Same::CREATED, &|| self.moment(item, Moment::Created)),
                when(Same::ACCESSED, &|| self.moment(item, Moment::Accessed)),
                when(Same::ATTRIBUTES, &|| self.attributes(item)),
                when(Same::FOLDER, &|| self.parent_slot(item) as u32),
            ],
        )
    }

    /// The duplicates that may have different names. The equals are scattered across the index, and what brings them together is a number taken from everything that is compared. Its key is drawn at random for each search, so nobody can create a file that passes as a duplicate of another.
    fn repeated_apart(&self, found: &Found, keeper: &Keeper, same: Same, pick: Pick) -> Found {
        let v = self.view();
        let keys = RandomState::new();
        let key = |name: &[u8], item: u32| {
            let data = self.same_data(same, item);
            if same == Same::SIZE {
                return data.0;
            }
            let end = extension(name);
            let part = match end.len() {
                0 => name,
                len => &name[..name.len() - len - 1],
            };
            let part = same.has(Same::PART).then_some(part);
            keys.hash_one((data, part, same.has(Same::EXTENSION).then_some(end)))
        };
        let pieces = self.in_parallel(|blocks| {
            let mut out: Vec<(u64, u32)> = Vec::new();
            self.each_name(blocks, |name, items| {
                let items = items.filter(|item| !v.folder.get(*item) && found.has(*item as u32));
                out.extend(items.map(|item| (key(name, item as u32), item as u32)));
            });
            out
        });
        let mut all = pieces.concat();
        for (i, r) in self.recent.iter().enumerate() {
            if found.recent[i] && !r.is_dir {
                let item = Self::recent_ref(i);
                all.push((key(&folded(&r.name), item), item));
            }
        }
        parallel_sort(&mut all, |a, b| a.cmp(b));
        let out = Marker::like(found);
        for group in all.chunk_by(|a, b| a.0 == b.0) {
            keeper.keep(group, |one| one.1, pick, &out);
        }
        out.done()
    }

    /// The duplicates that have the same name. They are neighbors in the index, so it is enough to join the groups as they go by.
    fn repeated_names(&self, found: &Found, keeper: &Keeper, sames: &[(Same, Pick, Marker)]) {
        let v = self.view();
        // The recent ones are not in index order, and each enters its group by name.
        let mut recent: HashMap<Vec<u8>, (Vec<u32>, AtomicBool)> = HashMap::new();
        for (i, r) in self.recent.iter().enumerate() {
            if found.recent[i] && !r.is_dir {
                let group = recent.entry(folded(&r.name)).or_default();
                group.0.push(Self::recent_ref(i));
            }
        }
        let settle = |name: &[u8], group: &mut Vec<u32>| {
            if let Some((more, is_done)) = recent.get(name) {
                group.extend(more);
                is_done.store(true, Relaxed);
            }
            if group.len() < 2 {
                return;
            }
            for (same, pick, marker) in sames {
                if !same.has(Same::DATA) {
                    keeper.keep(group, |item| *item, *pick, marker);
                    continue;
                }
                let data = |item: &u32| (self.same_data(*same, *item), *item);
                let mut all: Vec<_> = group.iter().map(data).collect();
                all.sort_unstable();
                for equal in all.chunk_by(|a, b| a.0 == b.0) {
                    keeper.keep(equal, |one| one.1, *pick, marker);
                }
            }
        };
        type Group = (Vec<u8>, Vec<u32>);
        // The first and last group of each stretch may continue in the neighboring stretch, and are left for the end.
        let edges: Vec<Group> = self
            .in_parallel(|blocks| {
                let mut edges: Vec<Group> = Vec::new();
                let mut group: Group = Default::default();
                self.each_name(blocks, |name, items| {
                    let is_in = |item: &usize| !v.folder.get(*item) && found.has(*item as u32);
                    let mut items = items.filter(is_in).map(|item| item as u32).peekable();
                    if items.peek().is_none() {
                        return;
                    }
                    if group.0 != name {
                        if !group.1.is_empty() && edges.is_empty() {
                            edges.push(std::mem::take(&mut group));
                        } else {
                            settle(&group.0, &mut group.1);
                        }
                        group.0.clear();
                        group.0.extend(name);
                        group.1.clear();
                    }
                    group.1.extend(items);
                });
                edges.push(group);
                edges
            })
            .into_iter()
            .flatten()
            .collect();
        let mut last: Group = Default::default();
        for (name, items) in edges {
            if name == last.0 {
                last.1.extend(items);
            } else {
                settle(&last.0, &mut last.1);
                last = (name, items);
            }
        }
        settle(&last.0, &mut last.1);
        // And the ones that only exist among the recent ones.
        let left = recent
            .iter()
            .filter(|(_, (_, is_done))| !is_done.load(Relaxed));
        left.for_each(|(name, _)| settle(name, &mut Vec::new()));
    }

    /// The folders where everything inside stays out of this search, and which of them stay out too.
    fn outside(&self, query: &Query) -> (Covered, Vec<usize>) {
        let mut whole = self.folders_at(&query.without);
        whole.extend(&query.hidden);
        let all = [&whole[..], &query.shut].concat();
        (self.all_in(all), whole)
    }

    /// These folders and everything inside them.
    fn all_in(&self, found: Vec<usize>) -> Covered {
        if found.is_empty() {
            return Covered(None);
        }
        let slots = self.view().folders + self.recent.len();
        let mut state: Vec<AtomicU8> = (0..slots).map(|_| AtomicU8::new(UNKNOWN)).collect();
        found.into_iter().for_each(|slot| state[slot] = IN.into());
        let up = self.ups();
        Covered(Some(Inside { state, up }))
    }

    /// Erases from a map of hits the ones inside these folders.
    fn leave_out(&self, out: &Covered, words: &mut [u64]) {
        let Covered(Some(inside)) = out else {
            return;
        };
        let size = words.len().div_ceil(threads()).max(256);
        std::thread::scope(|s| {
            for (part, words) in words.chunks_mut(size).enumerate() {
                s.spawn(move || {
                    for (i, word) in words.iter_mut().enumerate() {
                        let mut left = *word;
                        while left != 0 {
                            let bit = left.isolate_lowest_one();
                            let item = (part * size + i) * 64 + left.trailing_zeros() as usize;
                            if inside.has(self.parent_slot(item as u32)) {
                                *word ^= bit;
                            }
                            left ^= bit;
                        }
                    }
                });
            }
        });
    }

    /// How many items of the index file come before this name.
    pub(crate) fn place(&self, name: &[u8]) -> u32 {
        let v = self.view();
        let upper = v.names.upper(name);
        let place = if upper < v.names.len {
            v.name_start.select(upper)
        } else {
            v.items
        };
        place as u32
    }

    fn cmp_recent(&self, a: u32, b: u32) -> std::cmp::Ordering {
        let name = |item: u32| &self.recent[(item & (u32::MAX >> 1)) as usize].name;
        cmp_names(name(a), name(b)).then(a.cmp(&b))
    }

    /// All the hits in the requested order, from smallest to largest.
    pub fn sorted(&self, hits: &Hits, order: Order) -> Vec<u32> {
        let mut out = hits.page(0..hits.len());
        match order {
            Order::Name => {}
            Order::Size => {
                parallel_sort(&mut out, |a, b| {
                    self.size(*a).cmp(&self.size(*b)).then(a.cmp(b))
                });
            }
            Order::Modified | Order::Created | Order::Accessed | Order::Seen => {
                let which = order.moment().unwrap_or(Moment::Modified);
                let time = |item: u32| self.moment(item, which);
                parallel_sort(&mut out, |a, b| time(*a).cmp(&time(*b)).then(a.cmp(b)));
            }
            Order::Attributes => {
                let shown = |item: &u32| (self.attributes(*item), self.is_dir(*item));
                let all: HashSet<(u32, bool)> = out.iter().map(shown).collect();
                let mut all: Vec<_> = all.into_iter().collect();
                all.sort_by_cached_key(|a| (attributes::letters(a.0, a.1), *a));
                let place: HashMap<_, usize> = all.iter().copied().zip(0..).collect();
                out = share_out(&out, all.len(), |item| place[&shown(&item)]);
            }
            Order::Path => {
                let places: Vec<u32> = self.recent.iter().map(|r| r.place).collect();
                let ranks = self.folder_ranks(&places);
                let v = self.view();
                let roots: Vec<u32> = v
                    .volumes
                    .iter()
                    .map(|r| v.folder_item(r.root as usize) as u32)
                    .collect();
                // The root is listed as being inside itself, but comes before what it holds.
                let rank =
                    |item: u32| (!roots.contains(&item)).then(|| ranks[self.parent_slot(item)]);
                parallel_sort(&mut out, |a, b| {
                    rank(*a)
                        .cmp(&rank(*b))
                        .then_with(|| self.cmp_by_name(&places, *a, *b))
                });
            }
            Order::Extension | Order::Kind => {
                let groups = self.groups(order);
                out = share_out(&out, groups.count, |item| groups.of(item));
            }
        }
        out
    }

    /// Which group each item falls in when sorting by type or by extension. Folders first, and then the files without an extension.
    fn groups(&self, order: Order) -> Groups {
        type Key = (u8, Box<[u8]>);
        let v = self.view();
        let folder = || -> Key { (0, Box::default()) };
        let key = |name: &[u8]| -> Key {
            let extension = extension(name);
            let group = if order == Order::Kind {
                1 + Kind::of(false, extension) as u8
            } else {
                1
            };
            (group, extension.into())
        };
        let pieces = self.in_parallel(|blocks| {
            let mut keys = vec![folder()];
            let mut known: HashMap<Key, u32> = HashMap::new();
            let mut groups: Vec<u32> = Vec::new();
            self.each_name(blocks, |name, items| {
                let key = key(name);
                let file = *known.entry(key).or_insert_with_key(|key| {
                    keys.push(key.clone());
                    keys.len() as u32 - 1
                });
                groups.extend(items.map(|i| if v.folder.get(i) { 0 } else { file }));
            });
            (keys, groups)
        });
        let recent: Vec<Key> = self
            .recent
            .iter()
            .map(|r| {
                if r.is_dir {
                    folder()
                } else {
                    key(&folded(&r.name))
                }
            })
            .collect();
        let mut all: Vec<&Key> = pieces.iter().flat_map(|p| &p.0).chain(&recent).collect();
        all.sort_unstable();
        all.dedup();
        let place = |key: &Key| all.partition_point(|k| *k < key) as u32;
        let mut base = Vec::with_capacity(v.items);
        for (keys, groups) in &pieces {
            let places: Vec<u32> = keys.iter().map(place).collect();
            base.extend(groups.iter().map(|g| places[*g as usize]));
        }
        Groups {
            count: all.len(),
            recent: recent.iter().map(place).collect(),
            base,
        }
    }

    /// How much these items take together, by the same rule as [`Catalog::space`].
    pub fn space_of(&self, items: &[u32]) -> u64 {
        let mut words = vec![0u64; self.view().items / 64 + 1];
        let mut recent = Vec::new();
        for item in items {
            match Self::as_recent(*item) {
                // The position in the result only matters for showing the list, and here we only add up.
                Some(_) => recent.push((0, *item)),
                None => words[*item as usize / 64] |= 1 << (item & 63),
            }
        }
        self.space(&Hits {
            in_base: items.len() - recent.len(),
            base: BitVecBuf::from_words(words),
            recent,
            is_lost: false,
        })
    }

    /// How much the hits take. What is inside a folder that is also a hit is already in its size and isn't counted again.
    pub fn space(&self, hits: &Hits) -> u64 {
        let base = hits.base.view();
        let roots = self.roots();
        if roots.iter().all(|item| base.get(*item as usize)) {
            return roots.iter().map(|item| self.size(*item)).sum();
        }
        if hits.len() <= FEW {
            self.space_of_few(hits)
        } else {
            self.space_of_many(hits, &roots)
        }
    }

    pub(crate) fn roots(&self) -> Vec<u32> {
        let v = self.view();
        let roots = v.volumes.iter().map(|r| v.folder_item(r.root as usize));
        roots.map(|item| item as u32).collect()
    }

    /// The same as [`Catalog::space`], noting for each folder whether it is inside a hit.
    pub(crate) fn space_of_many(&self, hits: &Hits, roots: &[u32]) -> u64 {
        let base = hits.base.view();
        let covered = self.covered(hits);
        let counts = |item: u32| !covered.has(self.parent_slot(item)) || roots.contains(&item);
        let words = base.words;
        let size = words.len().div_ceil(threads()).max(64);
        let sum = |first: usize, words: &[u64]| -> u64 {
            let mut total = 0;
            for (i, word) in words.iter().enumerate() {
                let mut left = *word;
                while left != 0 {
                    let item = ((first + i) * 64) as u32 + left.trailing_zeros();
                    if counts(item) {
                        total += self.size(item);
                    }
                    left &= left - 1;
                }
            }
            total
        };
        let in_base: u64 = if words.len() <= size {
            sum(0, words)
        } else {
            std::thread::scope(|s| {
                let sum = &sum;
                let workers: Vec<_> = words
                    .chunks(size)
                    .enumerate()
                    .map(|(i, part)| s.spawn(move || sum(i * size, part)))
                    .collect();
                workers.into_iter().map(|w| w.join().unwrap()).sum()
            })
        };
        let recent = hits.recent.iter().map(|r| r.1).filter(|i| counts(*i));
        in_base + recent.map(|item| self.size(item)).sum::<u64>()
    }

    /// The same as [`Catalog::space`], going up from each hit until another one shows up.
    pub(crate) fn space_of_few(&self, hits: &Hits) -> u64 {
        let base = hits.base.view();
        let recent: HashSet<u32> = hits.recent.iter().map(|r| r.1).collect();
        let is_hit = |item: u32| match Self::as_recent(item) {
            Some(_) => recent.contains(&item),
            None => base.get(item as usize),
        };
        let above = |item: &u32| Some(self.parent(*item)).filter(|up| up != item);
        let counts = |item: &u32| !std::iter::successors(above(item), above).any(is_hit);
        // Not every list that arrives here knows the position of each hit, so they are not asked for in order.
        let len = self.view().items;
        let next = |from: usize| Some(base.next_one(from, len)).filter(|item| *item < len);
        let indexed = std::iter::successors(next(0), |item| next(item + 1)).map(|item| item as u32);
        let items = indexed.chain(recent.iter().copied());
        items.filter(counts).map(|item| self.size(item)).sum()
    }

    /// The folders found and everything inside them, in the single folder numbering.
    fn covered(&self, hits: &Hits) -> Covered {
        let v = self.view();
        let base = hits.base.view();
        let recent = hits.recent.iter().filter_map(|r| Self::as_recent(r.1));
        let recent: Vec<usize> = recent.filter(|at| self.recent[*at].is_dir).collect();
        let mut folders = v.folder.words.iter().zip(base.words);
        if recent.is_empty() && folders.all(|(folder, hit)| folder & hit == 0) {
            return Covered(None);
        }
        let mut state = self.each_folder(|item| {
            let is_hit = base.get(item as usize);
            AtomicU8::new(if is_hit { IN } else { UNKNOWN })
        });
        state.extend(self.recent.iter().map(|_| AtomicU8::new(UNKNOWN)));
        for at in recent {
            state[v.folders + at] = IN.into();
        }
        let up = self.ups();
        Covered(Some(Inside { state, up }))
    }

    /// Something about each folder of the index file, in the order of their numbers.
    fn each_folder<T: Send>(&self, about: impl Fn(u32) -> T + Sync) -> Vec<T> {
        let v = self.view();
        let words = v.folder.words;
        let size = words.len().div_ceil(threads()).max(256);
        let read = |(part, words): (usize, &[u64])| {
            let mut out = Vec::with_capacity(words.iter().map(|w| w.count_ones() as usize).sum());
            for (i, word) in words.iter().enumerate() {
                let mut left = *word;
                while left != 0 {
                    let item = ((part * size + i) * 64) as u32 + left.trailing_zeros();
                    out.push(about(item));
                    left &= left - 1;
                }
            }
            out
        };
        let mut out = Vec::with_capacity(v.folders + self.recent.len());
        std::thread::scope(|s| {
            let read = &read;
            let mut parts = words.chunks(size).enumerate();
            let first = parts.next();
            let workers: Vec<_> = parts.map(|part| s.spawn(move || read(part))).collect();
            out.extend(first.into_iter().flat_map(read));
            for worker in workers {
                out.append(&mut worker.join().unwrap());
            }
        });
        out
    }

    /// The folder each folder is in, in the single numbering. The root and whatever is not a folder are in themselves.
    pub(crate) fn ups(&self) -> Vec<u32> {
        let v = self.view();
        let mut up = self.each_folder(|item| self.parent_slot(item) as u32);
        for (i, r) in self.recent.iter().enumerate() {
            let is_folder = r.alive && r.is_dir;
            up.push(if is_folder {
                self.parent_slot(Self::recent_ref(i)) as u32
            } else {
                (v.folders + i) as u32
            });
        }
        up
    }

    /// Order by name without reading the names of the index file items, because their position is already the answer.
    fn cmp_by_name(&self, places: &[u32], a: u32, b: u32) -> std::cmp::Ordering {
        let key = |item: u32| match Self::as_recent(item) {
            Some(at) => places[at] as u64 * 2,
            None => item as u64 * 2 + 1,
        };
        key(a).cmp(&key(b)).then_with(|| {
            if a == b {
                std::cmp::Ordering::Equal
            } else {
                self.cmp_recent(a, b)
            }
        })
    }

    /// Position of each folder in path order.
    fn folder_ranks(&self, places: &[u32]) -> Vec<u32> {
        let v = self.view();
        if !self.recent.iter().any(|r| r.alive && r.is_dir) {
            return (0..v.folders).map(|f| v.path_order.get(f) as u32).collect();
        }
        // A folder was created or moved: the stored order no longer holds, so redo it by walking the tree.
        let mut folders: Vec<(u32, u32)> = Vec::with_capacity(v.folders + places.len());
        let mut item = v.folder.next_one(0, v.items);
        while item < v.items {
            folders.push((self.parent_slot(item as u32) as u32, item as u32));
            item = v.folder.next_one(item + 1, v.items);
        }
        let slot_of = |item: u32| match Self::as_recent(item) {
            Some(at) => v.folders + at,
            None => v.folder.rank(item as usize),
        };
        for (i, _) in self
            .recent
            .iter()
            .enumerate()
            .filter(|(_, r)| r.alive && r.is_dir)
        {
            let item = Self::recent_ref(i);
            folders.push((self.parent_slot(item) as u32, item));
        }
        parallel_sort(&mut folders, |a, b| {
            a.0.cmp(&b.0)
                .then_with(|| self.cmp_by_name(places, a.1, b.1))
        });
        let is_root = |f: &(u32, u32)| slot_of(f.1) == f.0 as usize;
        let mut stack: Vec<u32> = folders.iter().filter(|f| is_root(f)).map(|f| f.1).collect();
        parallel_sort(&mut stack, |a, b| self.cmp_by_name(places, *b, *a));
        let mut ranks = vec![u32::MAX; v.folders + self.recent.len()];
        let mut next = 0;
        while let Some(item) = stack.pop() {
            let slot = slot_of(item);
            ranks[slot] = next;
            next += 1;
            let first = folders.partition_point(|f| (f.0 as usize) < slot);
            let count = folders[first..]
                .iter()
                .take_while(|f| f.0 as usize == slot)
                .count();
            let children = folders[first..first + count].iter().rev();
            stack.extend(children.filter(|f| !is_root(f)).map(|f| f.1));
        }
        ranks
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::how::Manner;
    use crate::slash::test::{ask, back, way};

    /// The highlighted stretches, as text: the folder's, a bar and the name's.
    fn marked(query: &str, folder: &str, name: &str) -> String {
        let folder = way(folder);
        let marks = Query::parse(&ask(query)).marks(folder.as_bytes(), name.as_bytes());
        let show = |text: &str, marks: &[Range<usize>]| {
            let parts: Vec<&str> = marks.iter().map(|m| &text[m.clone()]).collect();
            parts.join("+")
        };
        let folder = back(show(&folder, &marks[0]).into());
        format!("{folder} | {}", show(name, &marks[1]))
    }

    #[test]
    fn highlight_follows_accents_and_case() {
        let folder = r"C:\Relatorio";
        assert_eq!(marked("relatorio", folder, "Relatório.md"), " | Relatório");
        assert_eq!(marked("RIO", folder, "Relatório.md"), " | rio");
        assert_eq!(marked("cafe", folder, "cafe\u{301}.md"), " | cafe\u{301}");
        assert_eq!(marked("", folder, "a.md"), " | ");
    }

    #[test]
    fn highlight_joins_terms_that_touch() {
        assert_eq!(marked("ab bc x", r"C:\", "abc x ab.txt"), " | abc+x+ab+x");
        assert_eq!(marked("a", r"C:\", "aaa b a"), " | aaa+a");
    }

    #[test]
    fn path_highlight_crosses_the_slash() {
        let (folder, name) = (r"C:\Projetos\Snout\src", "main.rs");
        assert_eq!(marked(r"tos\snout", folder, name), r"tos\Snout | ");
        assert_eq!(marked(r"src\ma", folder, name), "src | ma");
        assert_eq!(marked("c: main", folder, name), "C: | main");
        assert_eq!(marked(r"snout\ rs", folder, name), r"Snout\ | rs");
        assert_eq!(marked("c:", "", "C:"), " | C:");
        if slash::IS_UNIX {
            // The first asterisk is the folder's and the other is the name's, and the leading slash is the root.
            let folder = r"\home\ana";
            assert_eq!(marked(r"\home\an", folder, "a.jpg"), r"\home\an | ");
            let marks = Query::parse("/home/*/*.jpg").marks(b"/home/ana", b"a.jpg");
            assert_eq!(format!("{marks:?}"), "[[1..5], [1..5]]");
            let marks = Query::parse("/ana/*.jpg").marks(b"/home/ana", b"a.jpg");
            assert_eq!(marks, [vec![], vec![]]);
            for text in ["/ana/", "maiusculas:/ana/"] {
                let marks = Query::parse(text).marks(b"/ana/copia/ana", b"a.jpg");
                assert_eq!(format!("{marks:?}"), "[[0..5], []]", "{text}");
            }
            return;
        }
        let folder = r"\\nas\Fotos\Praia";
        assert_eq!(marked(r"\\nas\fotos", folder, "a.jpg"), r"\\nas\Fotos | ");
        assert_eq!(
            marked(r"\\nas\fotos\*\*.jpg", folder, "a.jpg"),
            r"\\nas+Fotos | .jpg"
        );
        assert_eq!(
            marked(r"fotos\praia\a", folder, "a.jpg"),
            r"Fotos\Praia | a"
        );
    }

    #[test]
    fn highlight_ignores_size_and_date() {
        let (folder, name) = (r"C:\Data", "tamanho 1gb hoje.mp4");
        assert_eq!(marked("tamanho:>1gb data:hoje", folder, name), " | ");
        assert_eq!(marked("arquivo:hoje", folder, name), " | hoje");
        assert_eq!(marked("arquivo: data:hoje mp4", folder, name), " | mp4");
    }

    #[test]
    fn wildcard_highlight_covers_only_what_was_written() {
        let (folder, name) = (r"C:\Fotos\Praia 2024", "Pôr do sol.JPG");
        assert_eq!(marked("*.jpg", folder, name), " | .JPG");
        assert_eq!(marked("por*sol*", folder, name), " | Pôr+sol");
        assert_eq!(marked("sol*", folder, name), " | ");
        assert_eq!(marked("ext:png;jp*", folder, name), " | JPG");
        assert_eq!(
            marked(r"fotos\praia*\*.jpg", folder, name),
            "Fotos+Praia | .JPG"
        );
        assert_eq!(marked(r"\praia*\", folder, name), "Praia | ");
        // `*` doesn't cross folders, and `tos` is not a whole folder.
        assert_eq!(marked(r"fotos\*.jpg", folder, name), " | ");
        assert_eq!(marked(r"tos\praia*\*.jpg", folder, name), " | ");
    }

    #[test]
    fn expression_highlight() {
        let (folder, name) = (r"C:\Fotos\Praia 2024", "Pôr do sol_12.JPG");
        assert_eq!(marked(r"regex:\d+", folder, name), " | 12");
        assert_eq!(marked("regex:p[oô]r|jpg$", folder, name), " | Pôr+JPG");
        assert_eq!(marked("regex:\"do sol\"", folder, name), " | do sol");
        let path = r"regex:fotos\\.*\\p";
        assert_eq!(marked(path, folder, name), r"Fotos\Praia 2024 | P");
        assert_eq!(marked(r"!regex:\d+", folder, name), " | ");
    }

    #[test]
    fn highlight_of_each_way_of_comparing() {
        let (folder, name) = (r"C:\Fotos\Praia", "Foto_foto fotos.JPG");
        for (query, wanted) in [
            ("maiusculas:foto", " | foto+foto"),
            ("palavra:foto", " | Foto+foto"),
            ("prefixo:foto", " | Foto+foto+foto"),
            ("sufixo:s", " | s"),
            ("comeca:foto", " | Foto"),
            ("termina:.jpg", " | .JPG"),
            ("nomeinteiro:foto", " | "),
            ("case:F*.JPG", " | F+.JPG"),
            ("case:F*.jpg", " | "),
            ("path:foto", "Foto | Foto+foto+foto"),
            (r"case:Fotos\Praia\F", r"Fotos\Praia | F"),
            (r"c:\**.jpg", r"C:\ | .JPG"),
            (r"\fotos\**", "Fotos\\ | "),
            ("nopath:fotos", " | fotos"),
        ] {
            assert_eq!(marked(query, folder, name), wanted, "{query}");
        }
    }

    /// This is how the folder pane narrows the search, with whatever the user has turned on in the menu.
    #[test]
    fn whole_folder_holds_with_any_way_of_comparing() {
        let all = [Manner::Case, Manner::Accents, Manner::Words, Manner::Path];
        for bits in 0..16_u8 {
            let on = all.into_iter().filter(|m| bits >> *m as u8 & 1 == 1);
            let manners = on.fold(Manners::NONE, Manners::toggled);
            for folder in [r"C:\Ação (1)", r"\\nas\Fotos do Rio", r"D:\a"].map(way) {
                let query = format!("\"{folder}{SLASH}\"");
                let query = Query::read_as(&query, manners, &Calendar::now(Habits::default()));
                let has = |place: &str| {
                    let [folder, name] = query.marks(place.as_bytes(), b"x.jpg");
                    !folder.is_empty() || !name.is_empty()
                };
                assert!(has(&folder), "{bits} {folder}");
                let inside = format!("{folder}{SLASH}dentro");
                assert!(has(&inside), "{bits} {folder}");
                assert!(!has(&format!("{folder}2")), "{bits} {folder}");
                assert!(!has(&way(r"E:\outra")), "{bits} {folder}");
            }
        }
    }

    #[test]
    fn highlight_shows_options_and_hides_what_was_negated() {
        let (folder, name) = (r"C:\Fotos", "praia e sol.jpg");
        assert_eq!(marked("sol|praia|neve", folder, name), " | praia+sol");
        assert_eq!(marked(r"!neve !c:\praia praia", folder, name), " | praia");
        assert_eq!(marked("!sol|jpg", folder, name), " | jpg");
        assert_eq!(
            marked("<sol neve>|<praia jpg>", folder, name),
            " | praia+sol+jpg"
        );
        // Negating twice is asking for it.
        assert_eq!(marked("!<sol !praia>", folder, name), " | praia");
    }

    #[test]
    fn term_that_could_not_be_understood_is_remembered() {
        let unclear = |text: &str| Query::parse(text).unclear().map(str::to_owned);
        assert_eq!(
            unclear("a Data:Amanhã tamanho:x"),
            Some("Data:Amanhã".into())
        );
        assert_eq!(unclear("a|!ext:tar.gz"), Some("ext:tar.gz".into()));
        assert_eq!(unclear("a regex:(b"), Some("regex:(b".into()));
        assert_eq!(unclear("tamnho:>1gb"), Some("tamnho:>1gb".into()));
        let many: String = (0..MAX_TEXTS).map(|i| format!("regex:{i} ")).collect();
        assert_eq!(unclear(&many), None);
        assert_eq!(unclear(&format!("{many} regex:1")), None);
        assert_eq!(unclear(&(many + "regex:b")), Some("regex:b".into()));
        let large = "regex:(abc){300} regex:(abd){300} regex:(abe){300} regex:(abf){310}";
        assert_eq!(unclear(large), Some("regex:(abf){310}".into()));
        for text in [
            "",
            "a",
            "regex:",
            "regex:a|b",
            "arquivo:regex:^a",
            "tamanho:",
            "data:>",
            "c:",
            "\"data:x\"",
            "tamanho:>1gb",
            "ext:",
            "ext:jpg;.png",
            "!",
            "a | !tamanho:",
            "\"ext:a.b\"",
        ] {
            assert_eq!(unclear(text), None, "{text}");
        }
    }

    /// With `|` in between, a path depends on what is next to it, and then the folder alone settles nothing.
    #[test]
    fn folders_answer_only_when_each_path_is_a_requirement() {
        let is_split = |text: &str| Query::parse(&ask(text)).by_folder().is_some();
        for text in [
            r"src\",
            r"!src\ rs",
            r"arquivo:src\main tamanho:>2kb",
            r"src\ foto|png",
            r"caminho:foto *.jpg",
            r"a\ b\*.rs !c:\d\",
        ] {
            assert!(is_split(text), "{text}");
        }
        for text in [
            "",
            "foto",
            r"src\|foto",
            r"src\ <a|b\>",
            r"!<a b\>",
            r"src\ regex:\\a\\",
        ] {
            assert!(!is_split(text), "{text}");
        }
    }
}
