//! The words that work in the search field, and the reading of the ones about size, date, extension, being a file or a folder and having an equal. What splits the text into terms is [`crate::phrase`].
//!
//! `:` doesn't exist in a file name, so `tamanho:` never gets in the way of searching for a name. The words work in Portuguese and in English, with Windows in any language: whoever comes from Everything already types `size:` and `dm:`.

pub use crate::dates::dates;
use crate::fold::Form;
use crate::how::{How, Twist};
use crate::pattern::Pattern;
use crate::phrase::{self, Piece, simple};
use std::ops::Range;

/// The kinship between an item and the other one the term talks about.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kin {
    /// What is directly in a folder.
    Child,
    /// What is in it, at any level.
    Descendant,
    /// The folder the item is in.
    Parent,
    /// It and all the ones above.
    Ancestor,
    /// What is in the same folder, except the item itself.
    Sibling,
}

impl Kin {
    /// The most common word for each one.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Child => "contém",
            Self::Descendant => "descendente",
            Self::Parent => "pai",
            Self::Ancestor => "ancestral",
            Self::Sibling => "irmão",
        }
    }
}

/// What to count among the relatives.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Within {
    All,
    Files,
    Folders,
}

/// A word from the list of [`crate::local`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Local {
    pub at: u8,
    /// The value can be a text, and then a regular expression works in it.
    pub is_text: bool,
    /// Or a number or a date, with a sign before it.
    pub compares: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum What {
    Size,
    Modified,
    Created,
    Accessed,
    /// When Snout saw the last change.
    Seen,
    Attributes,
    Files,
    Folders,
    Extension,
    Repeated,
    /// Files that have no other equal.
    Unique,
    /// Only the first of each group of equals.
    Distinct,
    /// How many equals there are in all: the count, the minimum and the maximum.
    Copies,
    CopiesFrom,
    CopiesUpTo,
    /// The folder where one of the equals must be.
    CopyIn,
    /// How many of each group of equals show.
    PerGroup,
    /// How many characters the name has.
    Length,
    /// How many characters the whole path has.
    Reach,
    /// How many folders there are above the item.
    Depth,
    /// Only what is directly in a folder.
    Inside,
    /// Everything below it.
    Under,
    /// Items that have as a relative what the following term finds.
    Kin(Kin),
    /// How many relatives the item has.
    Among(Kin, Within),
    /// How many of the hits show.
    Count,
    /// What the Type column says.
    Type,
    /// One name among several.
    List,
    /// What is only known by opening the file, and which for that reason the service never answers.
    Local(Local),
    /// A word followed by `:` that is none of the known ones. No name has that, so it can only be a mistake.
    Unknown,
}

impl What {
    /// The value is a number or a date, and the `<` and `>` before it are comparisons.
    pub(crate) fn compares(self) -> bool {
        matches!(
            self,
            Self::Size
                | Self::Modified
                | Self::Created
                | Self::Accessed
                | Self::Seen
                | Self::Length
                | Self::Reach
                | Self::Depth
                | Self::Among(..)
                | Self::Copies
                | Self::Local(Local { compares: true, .. })
        )
    }

    /// The value can be a regular expression.
    pub(crate) fn takes_regex(self) -> bool {
        matches!(
            self,
            Self::Files | Self::Folders | Self::Local(Local { is_text: true, .. })
        )
    }
}

/// What two files must be equal in for one to be a duplicate of the other, one bit for each thing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Same(u16);

impl Same {
    pub const NAME: Self = Self(1);
    pub const SIZE: Self = Self(2);
    /// The name without the extension.
    pub const PART: Self = Self(4);
    pub const EXTENSION: Self = Self(8);
    pub const MODIFIED: Self = Self(16);
    pub const CREATED: Self = Self(32);
    pub const ACCESSED: Self = Self(64);
    pub const ATTRIBUTES: Self = Self(128);
    /// The folder both are in.
    pub const FOLDER: Self = Self(256);
    /// Everything that doesn't come from the name.
    pub const DATA: Self = Self(2 | 16 | 32 | 64 | 128 | 256);
    /// The name and the size, which is what `repetidos:` compares with nothing else written.
    pub const USUAL: Self = Self(1 | 2);

    /// The first ones are the ones [`Same::plain`] writes.
    const NAMES: [(&str, Self); 35] = [
        ("nome", Self::NAME),
        ("tamanho", Self::SIZE),
        ("parte", Self::PART),
        ("ext", Self::EXTENSION),
        ("data", Self::MODIFIED),
        ("criacao", Self::CREATED),
        ("acesso", Self::ACCESSED),
        ("atributos", Self::ATTRIBUTES),
        ("pasta", Self::FOLDER),
        ("path", Self::FOLDER),
        ("location", Self::FOLDER),
        ("name", Self::NAME),
        ("size", Self::SIZE),
        ("namepart", Self::PART),
        ("stem", Self::PART),
        ("nomesemextensao", Self::PART),
        ("extension", Self::EXTENSION),
        ("extensao", Self::EXTENSION),
        ("dm", Self::MODIFIED),
        ("date", Self::MODIFIED),
        ("datemodified", Self::MODIFIED),
        ("modificacao", Self::MODIFIED),
        ("modificado", Self::MODIFIED),
        ("dc", Self::CREATED),
        ("datecreated", Self::CREATED),
        ("criado", Self::CREATED),
        ("da", Self::ACCESSED),
        ("dateaccessed", Self::ACCESSED),
        ("acessado", Self::ACCESSED),
        ("attrib", Self::ATTRIBUTES),
        ("attribs", Self::ATTRIBUTES),
        ("attr", Self::ATTRIBUTES),
        ("attribute", Self::ATTRIBUTES),
        ("attributes", Self::ATTRIBUTES),
        ("atributo", Self::ATTRIBUTES),
    ];

    /// Everything's words, which with nothing else compare only the name.
    const BY_NAME: [&str; 6] = [
        "dupe",
        "finddupes",
        "duplicated",
        "duplicates",
        "unique",
        "distinct",
    ];

    pub fn has(self, one: Self) -> bool {
        self.0 & one.0 != 0
    }

    pub fn with(self, more: Self) -> Self {
        Self(self.0 | more.0)
    }

    fn named(name: &str) -> Option<Self> {
        Self::NAMES.iter().find(|n| n.0 == name).map(|n| n.1)
    }

    /// What a word like `sizedupe` or `dupesize` already says.
    fn implied(word: &str) -> Option<Self> {
        let rest = word.strip_suffix("dupe").or(word.strip_prefix("dupe"));
        Self::named(rest?)
    }

    /// What the word `word` asks for with this value. `None` if it makes no sense.
    pub(crate) fn read(word: &str, value: &str) -> Option<Self> {
        let known = |name: &str| Self::named(&name.replace('-', ""));
        let parts = value.split([';', ',']).filter(|part| !part.is_empty());
        let asked = parts
            .map(known)
            .try_fold(Self::default(), |all, one| Some(all.with(one?)))?;
        if let Some(implied) = Self::implied(word) {
            return (asked == Self::default()).then_some(implied);
        }
        Some(match asked {
            Self(0) if Self::BY_NAME.contains(&word) => Self::NAME,
            Self(0) => Self::USUAL,
            asked => asked,
        })
    }

    /// Always the same for the same request, however it was written.
    pub(crate) fn plain(self) -> String {
        let names = Self::NAMES[..9].iter().filter(|n| self.has(n.1));
        names.map(|n| n.0).collect::<Vec<_>>().join(";")
    }
}

const NAMES: [(&str, What); 110] = [
    ("tamanho", What::Size),
    ("size", What::Size),
    ("data", What::Modified),
    ("date", What::Modified),
    ("dm", What::Modified),
    ("ext", What::Extension),
    ("extensao", What::Extension),
    ("extension", What::Extension),
    ("repetidos", What::Repeated),
    ("repeated", What::Repeated),
    ("dupe", What::Repeated),
    ("finddupes", What::Repeated),
    ("duplicated", What::Repeated),
    ("duplicates", What::Repeated),
    ("duplicados", What::Repeated),
    ("unicos", What::Unique),
    ("unique", What::Unique),
    ("distintos", What::Distinct),
    ("distinct", What::Distinct),
    ("copias", What::Copies),
    ("dupemin", What::CopiesFrom),
    ("dupemax", What::CopiesUpTo),
    ("copiaem", What::CopyIn),
    ("dupefrom", What::CopyIn),
    ("porgrupo", What::PerGroup),
    ("dupecount", What::PerGroup),
    ("len", What::Length),
    ("namelen", What::Length),
    ("namelength", What::Length),
    ("filenamelen", What::Length),
    ("filenamelength", What::Length),
    ("comprimento", What::Length),
    ("fullpathlen", What::Reach),
    ("fullpathlength", What::Reach),
    ("pathandnamelen", What::Reach),
    ("pathandnamelength", What::Reach),
    ("pathnamelen", What::Reach),
    ("pathnamelength", What::Reach),
    ("comprimentodocaminho", What::Reach),
    ("depth", What::Depth),
    ("parents", What::Depth),
    ("parentcount", What::Depth),
    ("profundidade", What::Depth),
    ("nivel", What::Depth),
    ("parent", What::Inside),
    ("parentfullpath", What::Inside),
    ("pai", What::Inside),
    ("infolder", What::Inside),
    ("nosubfolders", What::Inside),
    ("napasta", What::Inside),
    ("dentro", What::Inside),
    ("semsubpastas", What::Inside),
    ("ancestor", What::Under),
    ("ancestral", What::Under),
    ("abaixo", What::Under),
    ("childcount", What::Among(Kin::Child, Within::All)),
    ("quantositens", What::Among(Kin::Child, Within::All)),
    ("itens", What::Among(Kin::Child, Within::All)),
    ("childfilecount", What::Among(Kin::Child, Within::Files)),
    ("quantosarquivos", What::Among(Kin::Child, Within::Files)),
    ("childfoldercount", What::Among(Kin::Child, Within::Folders)),
    ("quantaspastas", What::Among(Kin::Child, Within::Folders)),
    ("descendantcount", What::Among(Kin::Descendant, Within::All)),
    ("quantosabaixo", What::Among(Kin::Descendant, Within::All)),
    (
        "descendantfilecount",
        What::Among(Kin::Descendant, Within::Files),
    ),
    (
        "arquivosabaixo",
        What::Among(Kin::Descendant, Within::Files),
    ),
    (
        "descendantfoldercount",
        What::Among(Kin::Descendant, Within::Folders),
    ),
    (
        "pastasabaixo",
        What::Among(Kin::Descendant, Within::Folders),
    ),
    ("siblingcount", What::Among(Kin::Sibling, Within::All)),
    ("quantosirmaos", What::Among(Kin::Sibling, Within::All)),
    ("siblingfilecount", What::Among(Kin::Sibling, Within::Files)),
    ("arquivosirmaos", What::Among(Kin::Sibling, Within::Files)),
    (
        "siblingfoldercount",
        What::Among(Kin::Sibling, Within::Folders),
    ),
    ("pastasirmas", What::Among(Kin::Sibling, Within::Folders)),
    ("count", What::Count),
    ("maxcount", What::Count),
    ("maximo", What::Count),
    ("limite", What::Count),
    ("type", What::Type),
    ("tipo", What::Type),
    ("filelist", What::List),
    ("lista", What::List),
    ("nomes", What::List),
    ("datemodified", What::Modified),
    ("modificado", What::Modified),
    ("modificacao", What::Modified),
    ("dc", What::Created),
    ("datecreated", What::Created),
    ("created", What::Created),
    ("criacao", What::Created),
    ("criado", What::Created),
    ("da", What::Accessed),
    ("dateaccessed", What::Accessed),
    ("accessed", What::Accessed),
    ("acesso", What::Accessed),
    ("acessado", What::Accessed),
    ("rc", What::Seen),
    ("changed", What::Seen),
    ("recentchange", What::Seen),
    ("daterecentlychanged", What::Seen),
    ("recentlychanged", What::Seen),
    ("mudou", What::Seen),
    ("mudanca", What::Seen),
    ("attrib", What::Attributes),
    ("attribs", What::Attributes),
    ("attr", What::Attributes),
    ("attribute", What::Attributes),
    ("attributes", What::Attributes),
    ("atributo", What::Attributes),
    ("atributos", What::Attributes),
];

#[cfg(test)]
pub(crate) fn names() -> impl Iterator<Item = &'static str> {
    NAMES.iter().map(|n| n.0)
}

fn known(name: &str) -> Option<What> {
    let known = NAMES.iter().find(|n| n.0 == name).map(|n| n.1);
    known
        .or_else(|| local(name))
        .or_else(|| Same::implied(name).map(|_| What::Repeated))
}

fn local(name: &str) -> Option<What> {
    crate::local::known(name).map(What::Local)
}

/// Whether the text starts with a word that only whoever opens the file answers.
pub(crate) fn is_local(text: &str) -> bool {
    // The words fit in this with room to spare, and a huge text without any space would be read again at each letter.
    let near = text.floor_char_boundary(100);
    matches!(
        head(&text[..near], How::default()).what,
        Some(What::Local(_))
    )
}

/// The kinship words. Alone, they apply to the following term or group. With another word glued to them, as in `childsize:` or `pai-data:`, that word says what to look at in the relative.
const KINS: [(&str, Kin); 11] = [
    ("contem", Kin::Child),
    ("filho", Kin::Child),
    ("child", Kin::Child),
    ("descendente", Kin::Descendant),
    ("descendant", Kin::Descendant),
    ("pai", Kin::Parent),
    ("parent", Kin::Parent),
    ("ancestral", Kin::Ancestor),
    ("ancestor", Kin::Ancestor),
    ("irmao", Kin::Sibling),
    ("sibling", Kin::Sibling),
];

/// The kinship a word talks about, and the words with `:` it puts before the term.
fn related(name: &str) -> Option<(Kin, String)> {
    // A real word doesn't reach half of this, and without a limit one made only of repeated `child` would exhaust the stack.
    if name.len() > 100 {
        return None;
    }
    let (rest, kin) = KINS
        .iter()
        .find_map(|(word, kin)| Some((name.strip_prefix(word)?, *kin)))?;
    let is_name = |rest: &str| ["", "name", "nome"].contains(&rest);
    let speaks = |rest: &str| {
        let what = known(rest).filter(|what| *what != What::Count);
        what.is_some() || How::default().twist(rest).is_some()
    };
    if is_name(rest) {
        return Some((kin, String::new()));
    }
    if speaks(rest) || related(rest).is_some() {
        return Some((kin, format!("{rest}:")));
    }
    // Only files or only folders, and what to look at in them, as in `childfilesize`.
    let sides = ["file", "folder", "arquivo", "pasta"];
    let (side, rest) = sides
        .iter()
        .find_map(|side| Some((side, rest.strip_prefix(side)?)))?;
    if is_name(rest) {
        return Some((kin, format!("{side}:")));
    }
    speaks(rest).then(|| (kin, format!("{side}:{rest}:")))
}

const UNITS: [(&str, u64); 10] = [
    ("", 1),
    ("b", 1),
    ("k", 1 << 10),
    ("kb", 1 << 10),
    ("m", 1 << 20),
    ("mb", 1 << 20),
    ("g", 1 << 30),
    ("gb", 1 << 30),
    ("t", 1 << 40),
    ("tb", 1 << 40),
];

/// What the words at the start of this text ask for.
#[derive(Default)]
pub(crate) struct Head {
    pub what: Option<What>,
    pub how: How,
    /// Where they end and the value starts.
    pub len: usize,
    /// In a kinship, the ones that still come before the following term.
    pub then: String,
}

/// Reads the words with `:` at the start of a text. `how` is what already applies to the group it is in.
pub(crate) fn head(text: &str, how: How) -> Head {
    let mut head = Head {
        how,
        ..Default::default()
    };
    while let Some((name, len)) = name_at(&text[head.len..]) {
        let twist = head.how.twist(&name);
        let what = match twist {
            Some(Twist::Files) => Some(What::Files),
            Some(Twist::Folders) => Some(What::Folders),
            Some(_) => head.what,
            None => known(&name)
                .or_else(|| {
                    let (kin, then) = related(&name)?;
                    head.then = then;
                    Some(What::Kin(kin))
                })
                .or_else(|| {
                    // A single letter is a disk.
                    let is_word = name.len() > 1 && name.chars().all(char::is_alphanumeric);
                    (is_word && head.len == 0).then_some(What::Unknown)
                }),
        };
        if twist.is_none() && what.is_none() {
            break;
        }
        head.what = what;
        head.len += len;
        if twist.is_none() {
            break;
        }
    }
    head
}

/// The word before the first `:`, in lowercase, without accents and without hyphens, and where it ends.
fn name_at(text: &str) -> Option<(String, usize)> {
    let end = text.find(|c: char| c == ':' || c == '"' || c.is_whitespace())?;
    let name = text[end..].starts_with(':').then(|| &text[..end])?;
    Some((simple(name).replace('-', ""), end + 1))
}
/// A size unit that may come after a space. The one-letter ones are left out, because they are also names.
pub(crate) fn is_unit(text: &str) -> bool {
    text.len() == 2 && UNITS.iter().any(|u| u.0 == text)
}
/// Whether case and accents don't change what this text finds.
pub fn ignores_case(text: &str) -> bool {
    let pieces = phrase::read(text);
    let mut ways = pieces.iter().filter_map(|piece| match piece {
        Piece::Term(term) => Some(term.how),
        _ => None,
    });
    ways.all(|how| !how.regex && how.form() == Form::Loose)
}

/// Whether `term` is exactly what the text says about `what`. With `term` empty, whether it says nothing.
pub fn says(text: &str, what: What, term: &str) -> bool {
    let values = |text: &str| -> Vec<Option<String>> {
        let pieces = phrase::read(text);
        let is_within = within_child(&pieces);
        let is_or = |at: usize| pieces.get(at).is_some_and(Piece::is_or);
        let (mut depth, mut out) = (0, Vec::new());
        for (at, piece) in pieces.iter().enumerate() {
            if is_within[at] {
                continue;
            }
            match piece {
                Piece::Open(_) => depth += 1,
                Piece::Close(_) => depth -= 1,
                Piece::Term(term) if term.what == Some(what) => {
                    // Reversed, inside a group or with another option beside it, it no longer limits what the menu line limits.
                    let is_plain = !term.is_not && depth == 0 && !is_or(at) && !is_or(at + 1);
                    out.push(is_plain.then(|| term.value()));
                }
                Piece::Term(_) => {}
            }
        }
        out
    };
    values(text) == values(term)
}

/// The pieces that are inside a `contém:<…>`. They talk about what is in the folders, and not about what is in the list.
fn within_child(pieces: &[Piece]) -> Vec<bool> {
    let mut depth = 0;
    let each = pieces.iter().map(|piece| {
        match piece {
            Piece::Open(open) if depth > 0 || open.kin.is_some() => depth += 1,
            Piece::Close(_) if depth > 0 => {
                depth -= 1;
                return true;
            }
            _ => {}
        }
        depth > 0
    });
    each.collect()
}

/// The same text with `term` in place of what it said about `what`. Empty only removes.
pub fn replaced(text: &str, what: What, term: &str) -> String {
    let mut out = angled(text, what);
    while let Some(place) = place_of(&out, what) {
        let after = out.split_off(place.end);
        out.truncate(place.start);
        if after.starts_with(['>', ')']) {
            out.truncate(out.trim_end().len());
        }
        let is_apart = out.is_empty() || out.ends_with(' ');
        out.push_str(if is_apart { after.trim_start() } else { &after });
    }
    if !term.is_empty() {
        return added(&out, term);
    }
    out.truncate(out.trim_end().len());
    if out.matches('"').count().is_multiple_of(2) {
        drop_loose_end(&mut out);
    }
    out
}

/// The same text with one more term, which applies to all of it. What was left half done is closed or removed, so it doesn't start applying to the new term.
pub fn added(text: &str, term: &str) -> String {
    let mut out = text.to_owned();
    if text.matches('"').count().is_multiple_of(2) {
        drop_loose_end(&mut out);
    } else {
        // With a quote still open, it would fall inside it.
        out.push('"');
    }
    out.push_str(&phrase::missing_ends(&out));
    if out.is_empty() {
        return term.to_owned();
    }
    let at_end = format!("{out} {term}");
    let own = out.len() + 1..at_end.len();
    // A `tamanho:` without the number or a `contém:` without the term would take for itself whatever came after.
    let pieces = phrase::read(&at_end);
    let last = pieces.last();
    if last.is_some_and(|last| matches!(last, Piece::Term(_)) && *last.place() == own) {
        at_end
    } else {
        format!("{term} {out}")
    }
}

/// The same text with `<` and `>` in the groups that talk about `what`. Without one of the terms, their parentheses could turn into part of a name.
fn angled(text: &str, what: What) -> String {
    let mut out = text.to_owned();
    // The open groups: where they start and whether the term has already appeared.
    let mut open: Vec<(usize, bool)> = Vec::new();
    let pieces = phrase::read(text);
    let is_within = within_child(&pieces);
    for (piece, is_within) in pieces.iter().zip(is_within) {
        match piece {
            Piece::Open(_) => open.push((piece.place().end - 1, false)),
            Piece::Term(term) if term.what == Some(what) && !is_within => {
                open.iter_mut().for_each(|group| group.1 = true);
            }
            Piece::Close(end) => {
                if let Some((start, true)) = open.pop() {
                    out.replace_range(start..start + 1, "<");
                    let shown = if end.is_empty() { "" } else { ">" };
                    out.replace_range(end.clone(), shown);
                }
            }
            Piece::Term(_) => {}
        }
    }
    out
}

/// What to remove from the text so it stops talking about `what`: the next term or the group left with nothing, with the `|` that linked it to a neighbor.
fn place_of(text: &str, what: What) -> Option<Range<usize>> {
    let is_link = |c: char| c == '|' || c.is_whitespace();
    let pieces = phrase::read(text);
    let is_within = within_child(&pieces);
    let is_empty_group = |at: usize| {
        !is_within[at]
            && matches!(pieces[at], Piece::Open(_))
            && matches!(pieces[at + 1], Piece::Close(_))
    };
    let (at, len) = pieces.iter().enumerate().find_map(|(at, piece)| {
        let is_wanted =
            !is_within[at] && matches!(piece, Piece::Term(term) if term.what == Some(what));
        (is_wanted.then_some((at, 1))).or_else(|| is_empty_group(at).then_some((at, 2)))
    })?;
    let (mut start, mut end) = (pieces[at].place().start, pieces[at + len - 1].place().end);
    if pieces[at].is_or() {
        start = text[..start].trim_end_matches(is_link).len();
    } else if pieces.get(at + len).is_some_and(Piece::is_or) {
        end = text.len() - text[end..].trim_start_matches(is_link).len();
    }
    Some(start..end)
}
/// Removes the `|` and the `!` at the end that have nothing after them, because they would start applying to whatever was typed there.
fn drop_loose_end(text: &mut String) {
    let is_edge = |c: char| c == '|' || c == '"' || c.is_whitespace();
    loop {
        text.truncate(
            text.trim_end_matches(|c: char| c == '|' || c.is_whitespace())
                .len(),
        );
        let last = text.rsplit(is_edge).next().unwrap_or_default();
        if last.is_empty() || !last.trim_start_matches('!').is_empty() {
            return;
        }
        text.truncate(text.len() - last.len());
    }
}

/// The values a term accepts, in ranges that don't include their own end. The first one is kept at hand, because it is almost always the only one and it is checked on every item of the computer.
#[derive(Clone, Debug, PartialEq)]
pub struct Limits(Range<u64>, Vec<Range<u64>>);

impl Limits {
    /// `None` with no range at all.
    fn new(mut ranges: Vec<Range<u64>>) -> Option<Self> {
        (!ranges.is_empty()).then(|| Self(ranges.remove(0), ranges))
    }

    #[inline]
    pub fn has(&self, value: u64) -> bool {
        self.0.contains(&value) || self.1.iter().any(|range| range.contains(&value))
    }
}

/// Reads a list of values separated by `;`, where one matching is enough, and a `!` or `!=` before each one to mean the opposite. Below `least` nothing qualifies. The answers are those of [`between`].
pub(crate) fn limits(
    value: &str,
    least: u64,
    point: impl Fn(&str) -> Option<Point>,
) -> Option<Option<Limits>> {
    let mut out = Vec::new();
    for part in value.split(';') {
        let rest = part.strip_prefix("!=").or_else(|| part.strip_prefix('!'));
        let Some(range) = between(rest.unwrap_or(part), &point)? else {
            continue;
        };
        if rest.is_some() {
            out.extend([least..range.start, range.end..u64::MAX]);
        } else if range == (0..1) {
            // It is zero itself that is wanted.
            out.push(range);
        } else {
            out.push(range.start.max(least)..range.end);
        }
    }
    Some(Limits::new(out))
}

/// A whole number, as in `comprimento:>200`. The answers are those of [`sizes`].
pub fn counts(value: &str) -> Option<Option<Limits>> {
    limits(value, 0, |text| {
        let (value, _) = number(text).filter(|n| n.1 == 0)?;
        let exact = value..value.saturating_add(1);
        Some(Point {
            shown: exact.clone(),
            exact,
        })
    })
}

/// A written value, such as `10mb` or `06/2024`.
pub struct Point {
    /// For comparing with `>` and `<` and for the ends of a range.
    pub exact: Range<u64>,
    /// For the value alone.
    pub shown: Range<u64>,
}

/// What `value` accepts, from the first number up to before the second. The first `None` means it couldn't be understood, and the inner one that the user hasn't typed the value yet.
pub fn between(value: &str, point: impl Fn(&str) -> Option<Point>) -> Option<Option<Range<u64>>> {
    if let Some((from, to)) = value.split_once("..") {
        let read = |text: &str| match text {
            "" => Some(None),
            text => point(text).map(|p| Some(p.exact)),
        };
        return Some(match (read(from)?, read(to)?) {
            (None, None) => None,
            (Some(from), None) => Some(from.start..u64::MAX),
            (None, Some(to)) => Some(0..to.end),
            (Some(a), Some(b)) => Some(a.start.min(b.start)..a.end.max(b.end)),
        });
    }
    let rest = value.trim_start_matches(['>', '<', '=']);
    let sign = &value[..value.len() - rest.len()];
    if !["", "=", "==", ">", ">=", "<", "<="].contains(&sign) {
        return None;
    }
    if rest.is_empty() {
        return Some(None);
    }
    let Point { exact, shown } = point(rest)?;
    Some(Some(match sign {
        ">" => exact.end..u64::MAX,
        ">=" => exact.start..u64::MAX,
        "<" => 0..exact.start,
        "<=" => 0..exact.end,
        "=" | "==" => exact,
        _ => shown,
    }))
}

/// The digits, and how many of them come after the decimal point. A separator followed by three digits is a thousands separator, as the list shows.
pub fn number(text: &str) -> Option<(u64, u32)> {
    let groups: Vec<&str> = text
        .trim_end_matches(['.', ','])
        .split(['.', ','])
        .collect();
    let is_plain = |g: &&str| !g.is_empty() && g.bytes().all(|b| b.is_ascii_digit());
    if !groups.iter().all(is_plain) {
        return None;
    }
    let has_thousands =
        groups[0] != "0" && groups[0].len() <= 3 && groups[1..].iter().all(|g| g.len() == 3);
    let decimals = match groups[..] {
        [_] => 0,
        _ if has_thousands => 0,
        [_, decimals] => decimals.len() as u32,
        _ => return None,
    };
    Some((groups.concat().parse().ok()?, decimals))
}

/// The size ranges of Explorer and Everything, each up to its limit and from the previous one.
const SIZES: [(&str, &str, u64); 7] = [
    ("vazio", "empty", 0),
    ("minusculo", "tiny", 10 << 10),
    ("pequeno", "small", 100 << 10),
    ("medio", "medium", 1 << 20),
    ("grande", "large", 16 << 20),
    ("enorme", "huge", 128 << 20),
    ("gigantesco", "gigantic", u64::MAX - 1),
];

fn size(text: &str) -> Option<Point> {
    if let Some(at) = SIZES.iter().position(|s| s.0 == text || s.1 == text) {
        let start = at.checked_sub(1).map_or(0, |before| SIZES[before].2 + 1);
        let exact = start..SIZES[at].2 + 1;
        return Some(Point {
            shown: exact.clone(),
            exact,
        });
    }
    let at = text.find(|c: char| c.is_alphabetic());
    let (digits, unit) = text.split_at(at.unwrap_or(text.len()));
    let unit = UNITS.iter().find(|u| u.0 == unit)?.1 as u128;
    let (digits, decimals) = number(digits)?;
    let scale = 10u128.checked_pow(decimals)?;
    let short = |n: u128| u64::try_from(n).unwrap_or(u64::MAX);
    let value = digits as u128 * unit / scale;
    // Half a unit to each side: `10mb` finds everything that, rounded, is 10 MB.
    let half = unit / scale / 2;
    let exact = short(value)..short(value + 1);
    Some(Point {
        shown: if half == 0 {
            exact.clone()
        } else {
            short(value.saturating_sub(half))..short(value + half)
        },
        exact,
    })
}

/// The requested extensions, separated by `;` or by commas. The answer follows that of [`sizes`].
pub fn extensions(value: &str) -> Option<Option<Vec<Pattern>>> {
    let bare = |text| {
        let after = ["*.", "."]
            .iter()
            .find_map(|dot| str::strip_prefix(text, dot));
        after.unwrap_or(text)
    };
    let parts = value.split([';', ',']).map(bare).filter(|e| !e.is_empty());
    let parts: Vec<&str> = parts.collect();
    // The extension is only what comes after the last dot: `tar.gz` would never find anything.
    if parts
        .iter()
        .any(|e| e.contains(['.', '\\', '/', ':', '<', '>', '=']))
    {
        return None;
    }
    let found = parts.into_iter().map(Pattern::new).collect();
    Some(Some(found).filter(|found: &Vec<Pattern>| !found.is_empty()))
}

/// The size limits, in bytes. `None` if it couldn't be understood, and `Some(None)` if the value is still missing.
pub fn sizes(value: &str) -> Option<Option<Limits>> {
    limits(value, 0, size)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calendar::{self, Calendar, Habits};
    use crate::phrase::terms as split;
    use crate::search::Query;

    const KB: u64 = 1 << 10;
    const MB: u64 = 1 << 20;
    const GB: u64 = 1 << 30;
    const MAX: u64 = u64::MAX;

    #[test]
    fn sizes_written_in_various_ways() {
        let cases = [
            (">1gb", GB + 1..MAX),
            (">=1gb", GB..MAX),
            ("<1mb", 0..MB),
            ("<=1mb", 0..MB + 1),
            ("=1mb", MB..MB + 1),
            ("0", 0..1),
            ("500", 500..501),
            ("500b", 500..501),
            (">1,5g", GB * 3 / 2 + 1..MAX),
            (">1.5gb", GB * 3 / 2 + 1..MAX),
            (">0.125kb", 129..MAX),
            (">1.000kb", 1000 * KB + 1..MAX),
            (">1,048,576", MB + 1..MAX),
            ("1mb..5mb", MB..5 * MB + 1),
            ("5mb..1mb", MB..5 * MB + 1),
            ("1.5mb..2mb", MB * 3 / 2..2 * MB + 1),
            ("1mb..", MB..MAX),
            ("..5kb", 0..5 * KB + 1),
            (">9999999999tb", MAX..MAX),
            // Alone, what the column would show counts.
            ("10mb", 10 * MB - MB / 2..10 * MB + MB / 2),
            ("0kb", 0..KB / 2),
            // While the user is still typing the number.
            (">1.", 2..MAX),
        ];
        for (text, wanted) in cases {
            assert_eq!(sizes(text), Some(Limits::new(vec![wanted])), "{text}");
        }
        let two = |a, b| Some(Limits::new(vec![a, b]));
        assert_eq!(sizes("!=0"), two(0..0, 1..MAX));
        assert_eq!(sizes("!1mb..2mb"), two(0..MB, 2 * MB + 1..MAX));
        assert_eq!(sizes("0;>=1gb"), two(0..1, GB..MAX));
        assert_eq!(sizes("vazio;medium"), two(0..1, 100 * KB + 1..MB + 1));
        let above = 128 * MB + 1..MAX;
        assert_eq!(sizes(">enorme"), Some(Limits::new(vec![above])));
        for text in ["", ">", "<=", ".."] {
            assert_eq!(sizes(text), Some(None), "{text}");
        }
        for text in [
            "abc",
            ">1xb",
            "1mbb",
            "><1",
            "=>1",
            "-1",
            "1..x",
            "1,2,3",
            ">1mb..2mb",
            "mb",
            "1 0",
        ] {
            assert_eq!(sizes(text), None, "{text}");
        }
    }

    /// Monday, December 28, 2026, in Greenwich.
    fn calendar(month_first: bool) -> Calendar {
        let habits = Habits {
            month_first,
            week_start: 6,
        };
        let today = calendar::day(2026, 12, 28).unwrap();
        Calendar::fixed(today, habits)
    }

    fn at(year: i64, month: i64, day: i64) -> u64 {
        calendar::day(year, month, day).unwrap() as u64 * 86_400
    }

    #[test]
    fn dates_written_in_various_ways() {
        let tomorrow = at(2026, 12, 29);
        let june = at(2024, 6, 1)..at(2024, 7, 1);
        let one = at(2024, 6, 15)..at(2024, 6, 16);
        let cases = [
            ("hoje", at(2026, 12, 28)..tomorrow),
            ("yesterday", at(2026, 12, 27)..at(2026, 12, 28)),
            ("semana", at(2026, 12, 27)..at(2027, 1, 3)),
            ("mes", at(2026, 12, 1)..at(2027, 1, 1)),
            ("year", at(2026, 1, 1)..at(2027, 1, 1)),
            ("1dia", at(2026, 12, 28)..tomorrow),
            ("7dias", at(2026, 12, 22)..tomorrow),
            ("30d", at(2026, 11, 29)..tomorrow),
            ("<30days", 1..at(2026, 11, 29)),
            ("2024", at(2024, 1, 1)..at(2025, 1, 1)),
            ("06/2024", june.clone()),
            ("6/2024", june.clone()),
            ("2024-06", june.clone()),
            ("2024-06-15", one.clone()),
            ("15/06/2024", one.clone()),
            ("15.6.2024", one.clone()),
            ("15/06/24", one.clone()),
            ("15/06/99", at(1999, 6, 15)..at(1999, 6, 16)),
            ("15/06/", at(2026, 6, 15)..at(2026, 6, 16)),
            ("28/12", at(2026, 12, 28)..tomorrow),
            ("29/12", at(2025, 12, 29)..at(2025, 12, 30)),
            ("29/02", at(2024, 2, 29)..at(2024, 3, 1)),
            (">2024", at(2025, 1, 1)..MAX),
            (">=2024", at(2024, 1, 1)..MAX),
            ("<2024", 1..at(2024, 1, 1)),
            ("<=06/2024", 1..at(2024, 7, 1)),
            ("2024..2025", at(2024, 1, 1)..at(2026, 1, 1)),
            ("06/2024..", at(2024, 6, 1)..MAX),
            ("..15.06.2024", 1..at(2024, 6, 16)),
        ];
        for (text, wanted) in cases {
            let found = dates(text, &calendar(false));
            assert_eq!(found, Some(Limits::new(vec![wanted])), "{text}");
        }
        // Before 1970 the index has no date at all.
        let old = dates("1960", &calendar(false)).flatten().unwrap();
        assert!(old.0.is_empty());
        // A file without a date is not "from another day" either.
        let other = dates("!hoje", &calendar(false)).flatten().unwrap();
        assert!(!other.has(0) && other.has(1) && !other.has(at(2026, 12, 28)));
        for text in ["", ">=", ".."] {
            assert_eq!(dates(text, &calendar(false)), Some(None), "{text}");
        }
        for text in [
            "amanha",
            "5",
            "31/02/2024",
            "13/2024",
            "2024-13",
            "20245",
            "1/2/3/4",
            "0dias",
            "7x",
            "06/15/2024",
            "//",
            "+5/06/2024",
            "2024/6/2024",
            "15/06/202",
        ] {
            assert_eq!(dates(text, &calendar(false)), None, "{text}");
        }
    }

    #[test]
    fn day_and_month_follow_the_region() {
        let first = |text, month_first| {
            let found = dates(text, &calendar(month_first));
            found.unwrap().unwrap().0.start
        };
        assert_eq!(first("06/07/2024", false), at(2024, 7, 6));
        assert_eq!(first("06/07/2024", true), at(2024, 6, 7));
        assert_eq!(first("06/07", true), at(2026, 6, 7));
        // With the year first there is no doubt.
        assert_eq!(first("2024-07-06", true), at(2024, 7, 6));
    }

    fn texts(text: &str) -> Vec<(String, Option<What>)> {
        split(text).into_iter().map(|t| (t.text, t.what)).collect()
    }

    #[test]
    fn terms_join_until_the_value_ends() {
        let one = |text: &str, what| vec![(text.to_owned(), what)];
        let size = Some(What::Size);
        for text in [
            "tamanho:>1gb",
            "tamanho: >1gb",
            "tamanho:> 1gb",
            "tamanho: > 1 gb",
        ] {
            assert_eq!(texts(text), one("tamanho:>1gb", size), "{text}");
        }
        assert_eq!(texts("SIZE:1 MB"), one("SIZE:1MB", size));
        assert_eq!(texts("data: hoje"), one("data:hoje", Some(What::Modified)));
        let two = |a: &str, what, b: &str| vec![(a.to_owned(), what), (b.to_owned(), None)];
        assert_eq!(texts("tamanho:>1 a"), two("tamanho:>1", size, "a"));
        assert_eq!(texts("tamanho:>1gb gb"), two("tamanho:>1gb", size, "gb"));
        assert_eq!(texts("tamanho: \"mb\""), two("tamanho:", size, "mb"));
        assert_eq!(
            texts("arquivo: contrato"),
            two("arquivo:", Some(What::Files), "contrato")
        );
        // In quotes it is a name, and a disk is still a disk.
        assert_eq!(texts("\"data:hoje  x\""), one("data:hoje  x", None));
        assert_eq!(texts("d: a"), two("d:", None, "a"));
        assert_eq!(split("Data:Mês")[0].value(), "mes");
        assert_eq!(texts("  "), []);
        let list = Some(What::Extension);
        assert_eq!(texts("ext: jpg; png"), one("ext:jpg;png", list));
        assert_eq!(texts("Extensão:PDF a"), two("Extensão:PDF", list, "a"));
        assert_eq!(texts("tamanho: !a"), two("tamanho:", size, "a"));
        assert_eq!(texts("tamanho:|1"), two("tamanho:", size, "1"));
    }

    /// The terms as they would be written in the simplest way, with everything separated by spaces.
    fn read(text: &str) -> String {
        let show = |t: phrase::Term| {
            let (or, not) = (
                if t.is_or { "| " } else { "" },
                if t.is_not { "!" } else { "" },
            );
            format!("{or}{not}{}", t.text)
        };
        split(text)
            .into_iter()
            .map(show)
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn options_and_negation_in_any_spacing() {
        for (text, wanted) in [
            ("a|b", "a | b"),
            ("a |b| c", "a | b | c"),
            ("a b|\"c d\" e", "a b | c d e"),
            ("\"a|b\" !c", "a|b !c"),
            ("!a|!b", "!a | !b"),
            ("!\"a b\"", "!a b"),
            ("! a", "!a"),
            ("!!a", "a"),
            ("!!!a", "!a"),
            // In the middle of a name it is just a character.
            ("oi! a!b", "oi! a!b"),
            ("\"!a\"", "!a"),
            // The user hasn't finished typing yet.
            ("a|", "a"),
            ("a !", "a"),
            ("a | !", "a"),
            ("|a", "a"),
            ("a||b", "a | b"),
            ("! | a", "a"),
            ("|", ""),
        ] {
            assert_eq!(read(text), wanted, "{text}");
        }
        assert!(!split("\"!a\"")[0].is_not);
        assert_eq!(split("!Tamanho:>1GB|x")[0].value(), ">1gb");
    }

    #[test]
    fn extensions_written_in_various_ways() {
        let found = |text: &str| -> Option<Vec<Pattern>> { extensions(text).unwrap() };
        let made = |list: &[&str]| Some(list.iter().map(|e| Pattern::new(e)).collect());
        assert_eq!(found("jpg"), made(&["jpg"]));
        assert_eq!(found(".jpg;png,*.gif;"), made(&["jpg", "png", "gif"]));
        assert_eq!(found("doc*"), made(&["doc*"]));
        for text in ["", ";", ".", "*."] {
            assert_eq!(extensions(text), Some(None), "{text}");
        }
        for text in ["tar.gz", "a\\b", "jpg;c:", ">1"] {
            assert_eq!(extensions(text), None, "{text}");
        }
    }

    /// The reference cites each word the search accepts, and everything it shows is understood.
    #[test]
    fn reference_is_up_to_date() {
        let pages = [
            include_str!("../docs/search.md"),
            include_str!("../docs/pt-BR/busca.md"),
        ];
        for page in pages {
            check_reference(&page.replace("\\|", "|"));
        }
    }

    fn check_reference(page: &str) {
        let codes: Vec<&str> = page.split('`').skip(1).step_by(2).collect();
        let known = NAMES.iter().map(|n| n.0).chain(crate::how::names());
        let known = known.chain(KINS.iter().map(|n| n.0));
        let known = known.chain(crate::local::names());
        for name in known {
            let is_cited = |code: &&str| name_at(code).is_some_and(|(cited, _)| cited == name);
            assert!(codes.iter().any(is_cited), "{name}");
        }
        for line in page.lines().filter(|line| line.starts_with("| `")) {
            let mut examples = line
                .split(" | ")
                .next()
                .unwrap()
                .split('`')
                .skip(1)
                .step_by(2);
            assert!(examples.clone().count() > 0, "{line}");
            let wrong = examples.find(|text| {
                // What depends on opening the files doesn't reach the service.
                let now = Calendar::now(Habits::default());
                let parts = crate::local::divide(text, crate::how::Manners::NONE, &now);
                if parts.unclear.is_some() {
                    return true;
                }
                let text = &*parts.rest;
                // The examples with the whole path are from Windows. On Linux it starts at the root.
                let text = crate::slash::test::ask(text).replace("d:/", "/");
                Query::parse(&text).unclear().is_some()
            });
            assert_eq!(wrong, None);
        }
    }

    #[test]
    fn kinship_word_joins_with_the_others() {
        let read = |name: &str| related(&simple(name).replace('-', ""));
        for (name, kin, then) in [
            ("child", Kin::Child, ""),
            ("contém", Kin::Child, ""),
            ("Child-Name", Kin::Child, ""),
            ("sibling-file-name", Kin::Sibling, "file:"),
            ("child-file-name", Kin::Child, "file:"),
            ("child-filename", Kin::Child, "file:"),
            ("child-folder", Kin::Child, "folder:"),
            ("childfilesize", Kin::Child, "file:size:"),
            ("child-folder-dm", Kin::Child, "folder:dm:"),
            ("child-filelist", Kin::Child, "filelist:"),
            ("pai-tamanho", Kin::Parent, "tamanho:"),
            ("parent-path", Kin::Parent, "path:"),
            ("parent-date-created", Kin::Parent, "datecreated:"),
            ("ancestor-attributes", Kin::Ancestor, "attributes:"),
            ("ancestor-sibling-folder", Kin::Ancestor, "siblingfolder:"),
            ("irmão-imagem", Kin::Sibling, "imagem:"),
            ("descendente-arquivo", Kin::Descendant, "arquivo:"),
        ] {
            assert_eq!(read(name), Some((kin, then.to_owned())), "{name}");
        }
        for name in [
            "paisagem",
            "parental",
            "parentalrating",
            "childish",
            "contemplar",
            "filefolder",
            "childcount5",
            "childmaxcount",
            "pai1",
            "",
        ] {
            assert_eq!(read(name), None, "{name}");
        }
        // The ones that already meant something else keep that meaning.
        for (name, what) in [
            ("parents:", What::Depth),
            ("parentcount:", What::Depth),
            ("parent:", What::Inside),
            ("childcount:", What::Among(Kin::Child, Within::All)),
        ] {
            assert_eq!(head(name, How::default()).what, Some(what), "{name}");
        }
    }

    #[test]
    fn counts_written_in_various_ways() {
        for (text, has, has_not) in [
            ("5", &[5][..], &[4, 6][..]),
            (">5", &[6, 1 << 40], &[5]),
            ("<=2", &[0, 2], &[3]),
            ("2..4", &[2, 4], &[1, 5]),
            ("!=0", &[1, 9], &[0]),
            ("!2..4", &[1, 5], &[2, 4]),
            ("1;>=7", &[1, 7, 8], &[0, 2, 6]),
            ("1;", &[1], &[0, 2]),
        ] {
            let limits = counts(text).unwrap().unwrap();
            assert!(has.iter().all(|n| limits.has(*n)), "{text}");
            assert!(!has_not.iter().any(|n| limits.has(*n)), "{text}");
        }
        for text in ["", ">", "!", ";"] {
            assert_eq!(counts(text), Some(None), "{text}");
        }
        for text in ["a", "1kb", "1;a", "-1", "!!1"] {
            assert_eq!(counts(text), None, "{text}");
        }
    }

    #[test]
    fn duplicates_written_in_various_ways() {
        let read = |text: &str| {
            let terms = split(text);
            assert_eq!(terms.len(), 1, "{text}");
            assert_eq!(terms[0].what, Some(What::Repeated), "{text}");
            terms[0].same()
        };
        for text in [
            "repetidos:",
            "Repeated:",
            "repetidos:nome;tamanho",
            "repetidos:nome; tamanho",
            "dupe:name;size",
            "dupe:SIZE,name",
        ] {
            assert_eq!(read(text), Some(Same::NAME.with(Same::SIZE)), "{text}");
        }
        for text in ["dupe:", "dupe:name", "repetidos:nome", "repetidos:nome;"] {
            assert_eq!(read(text), Some(Same::NAME), "{text}");
        }
        for text in [
            "sizedupe:",
            "size-dupe:",
            "dupe-size:",
            "dupe:size",
            "repetidos:tamanho",
        ] {
            assert_eq!(read(text), Some(Same::SIZE), "{text}");
        }
        assert_eq!(read("namepartdupe:"), Some(Same::PART));
        let both = Same::NAME.with(Same::MODIFIED);
        assert_eq!(read("repetidos:data;nome"), Some(both));
        assert_eq!(read("dupe:name;dm"), Some(both));
        for text in ["repetidos:foto", "dupe:size;foto", "sizedupe:name"] {
            assert_eq!(read(text), None, "{text}");
        }
        // The searched name comes after the space, without joining it.
        let what = Some(What::Repeated);
        assert_eq!(
            texts("repetidos: foto"),
            [("repetidos:".to_owned(), what), ("foto".to_owned(), None)]
        );
        assert!(says(
            "a dupe:name;size",
            What::Repeated,
            "repetidos:nome;tamanho"
        ));
        assert!(!says("a dupe:", What::Repeated, "repetidos:"));
        assert_eq!(replaced("a repetidos: b", What::Repeated, ""), "a b");
    }

    #[test]
    fn what_the_text_already_says() {
        let size = |text, term| says(text, What::Size, term);
        assert!(size("a SIZE: > 1 GB", "tamanho:>1gb"));
        assert!(size("a data:hoje", ""));
        assert!(!size("a", "tamanho:0"));
        assert!(!size("tamanho:0", ""));
        assert!(!size("tamanho:>1gb tamanho:<2gb", "tamanho:>1gb"));
        assert!(!size("\"tamanho:0\"", "tamanho:0"));
        assert!(says("data:mes", What::Modified, "data:mês"));
        for text in ["!tamanho:0", "tamanho:0|a", "a | tamanho:0"] {
            assert!(!size(text, "tamanho:0") && !size(text, ""), "{text}");
        }
        assert!(size("a|b tamanho:0 !c", "tamanho:0"));
        for text in ["<tamanho:0>", "<tamanho:0|a>", "!<a tamanho:0>"] {
            assert!(!size(text, "tamanho:0") && !size(text, ""), "{text}");
        }
        assert!(size("<a|b> tamanho:0", "tamanho:0"));
        // What is asked about the inside of folders doesn't limit the list.
        for text in ["contém:tamanho:0", "child:<a size:0>"] {
            assert!(size(text, "") && !size(text, "tamanho:0"), "{text}");
        }
    }

    #[test]
    fn replacing_a_term_preserves_the_rest() {
        let size = |text, term| replaced(text, What::Size, term);
        assert_eq!(size("", "tamanho:0"), "tamanho:0");
        assert_eq!(size("foto", "tamanho:0"), "foto tamanho:0");
        assert_eq!(size("a tamanho:> 1 gb b", "size:0"), "a b size:0");
        assert_eq!(size("size:1mb a tamanho:2mb", ""), "a");
        assert_eq!(size("a data:hoje", "tamanho:0"), "a data:hoje tamanho:0");
        assert_eq!(size("\"x  y\" size:1", ""), "\"x  y\"");
        assert_eq!(size("\"nota fis", "size:0"), "\"nota fis\" size:0");
        assert_eq!(size("ação size:1 é", "size:2"), "ação é size:2");
        // The menu term always limits the search, without inheriting a `!` or a `|` that belonged to the old one.
        assert_eq!(size("a !size:1 b", "size:2"), "a b size:2");
        assert_eq!(size("a | size:1", "size:2"), "a size:2");
        assert_eq!(size("size:1|a", "size:2"), "a size:2");
        assert_eq!(size("a|size:1|b c", "size:2"), "a|b c size:2");
        assert_eq!(size("size:1 | size:3 | b", ""), "b");
        assert_eq!(size("a size:1 | size:3 | b", ""), "a b");
        assert_eq!(size("a | size:1 | size:3 b", ""), "a b");
        assert_eq!(size("a | ! size:1", ""), "a");
        // Nor one that was left loose at the end.
        assert_eq!(size("a |", "size:2"), "a size:2");
        assert_eq!(size("\"a\" !", "size:2"), "\"a\" size:2");
        assert_eq!(size("oi!", "size:2"), "oi! size:2");
        assert_eq!(size("\"a |", "size:2"), "\"a |\" size:2");
    }

    #[test]
    fn replacing_a_term_inside_a_group() {
        let size = |text, term| replaced(text, What::Size, term);
        assert_eq!(size("<a size:1>|b", "size:2"), "<a>|b size:2");
        assert_eq!(size("<size:1|a> b", ""), "<a> b");
        assert_eq!(size("<size:1> b", "size:2"), "b size:2");
        assert_eq!(size("a|<size:1>", ""), "a");
        assert_eq!(size("a !<<size:>1gb> size:1>", ""), "a");
        assert_eq!(size("(size:1|foto (1)) b", ""), "<foto (1)> b");
        assert_eq!(size("(a|b) size:1", ""), "(a|b)");
        // The new term applies to everything, and not only to the group that was still open.
        assert_eq!(size("x|<a b", "size:2"), "x|<a b> size:2");
        assert_eq!(size("x|(a|<b c |", "size:2"), "x|(a|<b c>) size:2");
        assert_eq!(size("a <", "size:2"), "a size:2");
        assert_eq!(size("child:<a size:1", "size:2"), "child:<a size:1> size:2");
        assert_eq!(size("child:size:1 size:3", "size:2"), "child:size:1 size:2");
        assert_eq!(size("child:<> size:3", ""), "child:<>");
        assert_eq!(size("foto (1", "size:2"), "foto (1 size:2");
    }
}
