//! Renaming several items at once: what each one will be called, what prevents it, and in what order to do the changes.
//!
//! The template uses `<` and `>` around the parts that change from one item to another, because Windows accepts them in no name. On Linux they are valid in a name, but almost nobody uses them, and the template is the same on both.

use crate::captures::Regex;
use snout::build::EPOCH;
use snout::calendar::clock_of;
use snout::fold::{folded, folded_with_places};
use snout::kind::extension;
use snout::protocol::Row;
use snout::slash::{self, IS_UNIX, SLASH};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// What the system does not accept in a file name.
pub const FORBIDDEN: &str = if IS_UNIX { "/\0" } else { "\\/:*?\"<>|" };
/// The longest name the disk keeps: on NTFS in UTF-16 units, on Linux in bytes.
const LONGEST: usize = 255;
/// An expression can be accepted and still take forever on thousands of names.
const PATIENCE: Duration = Duration::from_secs(1);
/// With numbering wider than this the name would be almost all zeros.
const WIDEST: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Case {
    Same,
    Upper,
    Lower,
    /// The first letter of each word, or only the one at the start.
    Title,
    Sentence,
}

/// Which part of a text to use, and with which casing.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shape {
    /// From one letter to another, counting from 1. Negative counts from the end.
    part: Option<(i32, i32)>,
    case: Case,
}

impl Shape {
    fn apply(self, text: &str) -> String {
        let letters: Vec<char> = text.chars().collect();
        let count = letters.len() as i32;
        let (first, last) = match self.part {
            None => (1, count),
            Some((first, last)) if first < 0 => (count + first + 1, last),
            Some(part) => part,
        };
        let (first, last) = (first.max(1), last.min(count));
        let part: String = if first <= last {
            letters[first as usize - 1..last as usize].iter().collect()
        } else {
            String::new()
        };
        match self.case {
            Case::Same => part,
            Case::Upper => part.to_uppercase(),
            Case::Lower => part.to_lowercase(),
            Case::Title | Case::Sentence => {
                let mut is_first = true;
                let mut out = String::new();
                for c in part.chars() {
                    if is_first && c.is_alphanumeric() {
                        out.extend(c.to_uppercase());
                        is_first = false;
                    } else {
                        out.extend(c.to_lowercase());
                        // The apostrophe is part of the word.
                        let ends = !c.is_alphanumeric() && !matches!(c, '\'' | '’');
                        is_first |= self.case == Case::Title && ends;
                    }
                }
                out
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Time {
    Date,
    Year,
    Month,
    Day,
    Hour,
    Minute,
    Second,
}

#[derive(Clone, Debug, PartialEq)]
enum Piece {
    Text(String),
    Name(Shape),
    Extension(Shape),
    Folder(Shape),
    Number { first: u64, step: u64, wide: usize },
    Time(Time),
}

/// The parts, in both languages. The first of each pair is the one the screen writes.
const WORDS: [(&str, &str, Piece); 10] = [
    ("nome", "name", Piece::Name(PLAIN)),
    ("ext", "ext", Piece::Extension(PLAIN)),
    ("pasta", "folder", Piece::Folder(PLAIN)),
    ("data", "date", Piece::Time(Time::Date)),
    ("ano", "year", Piece::Time(Time::Year)),
    ("mes", "month", Piece::Time(Time::Month)),
    ("dia", "day", Piece::Time(Time::Day)),
    ("hora", "hour", Piece::Time(Time::Hour)),
    ("minuto", "minute", Piece::Time(Time::Minute)),
    ("segundo", "second", Piece::Time(Time::Second)),
];
const PLAIN: Shape = Shape {
    part: None,
    case: Case::Same,
};
const CASES: [(&str, &str, Case); 4] = [
    ("maiusculas", "upper", Case::Upper),
    ("minusculas", "lower", Case::Lower),
    ("titulo", "title", Case::Title),
    ("frase", "sentence", Case::Sentence),
];

impl Piece {
    /// What is between `<` and `>`.
    fn read(text: &str) -> Option<Self> {
        let text = String::from_utf8(folded(text.as_bytes())).ok()?;
        let text = text.trim();
        if text.starts_with(|c: char| c.is_ascii_digit()) {
            let (first, step) = text.split_once('+').unwrap_or((text, "1"));
            let is_number = |t: &str| t.bytes().all(|b| b.is_ascii_digit());
            return (is_number(first) && first.len() <= WIDEST).then_some(Self::Number {
                first: first.parse().ok()?,
                step: step.parse().ok()?,
                wide: first.len(),
            });
        }
        let mut words = text.split(':').map(str::trim);
        let word = words.next()?;
        let (_, _, piece) = WORDS.iter().find(|w| w.0 == word || w.1 == word)?;
        let mut piece = piece.clone();
        for how in words {
            let (Self::Name(shape) | Self::Extension(shape) | Self::Folder(shape)) = &mut piece
            else {
                return None;
            };
            match CASES.iter().find(|case| case.0 == how || case.1 == how) {
                Some(case) => shape.case = case.2,
                None => shape.part = Some(read_part(how)?),
            }
        }
        Some(piece)
    }
}

/// `3`, `1-3`, `4-` or `-3`, which is the last three.
fn read_part(text: &str) -> Option<(i32, i32)> {
    let number = |t: &str| t.parse::<u16>().ok().filter(|n| *n > 0).map(i32::from);
    match text.split_once('-') {
        None => number(text).map(|n| (n, n)),
        Some(("", last)) => number(last).map(|n| (-n, i32::MAX)),
        Some((first, "")) => number(first).map(|n| (n, i32::MAX)),
        Some((first, last)) => Some((number(first)?, number(last)?)),
    }
}

/// What the user asked for, as they wrote it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Recipe {
    pub template: String,
    pub find: String,
    pub with: String,
    pub is_regex: bool,
    /// The replacement also looks at the extension.
    pub is_whole: bool,
}

/// What could not be understood.
#[derive(Debug, PartialEq)]
pub enum Wrong {
    Piece(String),
    Find,
}

enum Find {
    Nothing,
    Plain(Vec<u8>),
    Regex(Regex),
}

fn template(text: &str) -> Result<Vec<Piece>, Wrong> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find(['<', '>']) {
        let wrong = || Wrong::Piece(rest[start..].to_owned());
        let inside = rest[start..].strip_prefix('<').ok_or_else(wrong)?;
        let end = inside.find('>').ok_or_else(wrong)?;
        if start > 0 {
            out.push(Piece::Text(rest[..start].to_owned()));
        }
        let piece = Piece::read(&inside[..end]);
        out.push(piece.ok_or_else(|| Wrong::Piece(format!("<{}>", &inside[..end])))?);
        rest = &inside[end + 1..];
    }
    if !rest.is_empty() {
        out.push(Piece::Text(rest.to_owned()));
    }
    Ok(out)
}

/// The name without the extension, and the extension. The dot in a folder is part of the name, and in `.gitignore` nothing would be left.
fn split(name: &str, is_dir: bool) -> (&str, &str) {
    let extension = extension(name.as_bytes()).len();
    let end = name.len() - extension;
    if is_dir || extension == 0 || end <= 1 {
        (name, "")
    } else {
        (&name[..end - 1], &name[end..])
    }
}

/// Ignoring case and accents, as in the search.
fn replace(text: &str, find: &[u8], with: &str) -> String {
    let (plain, places) = folded_with_places(text.as_bytes());
    let (mut out, mut from) = (String::new(), 0);
    for at in memchr::memmem::find_iter(&plain, find) {
        let (start, end) = (places[at], places[at + find.len()]);
        // A single letter that becomes two, such as ß, may have been left cut in half.
        if start < from || !text.is_char_boundary(start) || !text.is_char_boundary(end) {
            continue;
        }
        out.push_str(&text[from..start]);
        out.push_str(with);
        from = end;
    }
    out + &text[from..]
}

/// The name that counts: Windows ignores spaces and dots at the end, and with them the name would look like a different one. On Linux they are part of the name.
pub fn tidy(name: &str) -> &str {
    if IS_UNIX {
        return name;
    }
    name.trim_start().trim_end_matches([' ', '.'])
}

impl Recipe {
    /// The new name of each one, in the order they came, which is the numbering order.
    pub fn names(&self, rows: &[Row]) -> Result<Vec<String>, Wrong> {
        let pieces = template(&self.template)?;
        let find = if self.find.is_empty() {
            Find::Nothing
        } else if self.is_regex {
            Find::Regex(Regex::new(&self.find).ok_or(Wrong::Find)?)
        } else {
            Find::Plain(folded(self.find.as_bytes()))
        };
        let has_extension = pieces.iter().any(|p| matches!(p, Piece::Extension(_)));
        let name = |(at, row): (usize, &Row)| {
            // A name that is not even text stays as it is, because writing it again would damage it.
            let Ok(old) = str::from_utf8(&row.name) else {
                return String::from_utf8_lossy(&row.name).into_owned();
            };
            let (stem, extension) = if self.is_whole {
                (old, "")
            } else {
                split(old, row.is_dir)
            };
            let changed = match &find {
                Find::Nothing => stem.to_owned(),
                Find::Plain(find) => replace(stem, find, &self.with),
                Find::Regex(regex) => regex.replace(stem, &self.with),
            };
            let (stem, extension) = if self.is_whole {
                split(&changed, row.is_dir)
            } else {
                (&changed[..], extension)
            };
            let mut out = String::new();
            for piece in &pieces {
                piece.write(&mut out, at as u64, row, stem, extension);
            }
            if !has_extension && !extension.is_empty() {
                out = format!("{out}.{extension}");
            }
            // The dot was meant for the extension it does not have.
            if extension.is_empty() && matches!(pieces.last(), Some(Piece::Extension(_))) {
                out.truncate(out.strip_suffix('.').unwrap_or(&out).len());
            }
            tidy(&out).to_owned()
        };
        let start = Instant::now();
        let mut out = Vec::with_capacity(rows.len());
        for pair in rows.iter().enumerate() {
            out.push(name(pair));
            if start.elapsed() > PATIENCE {
                return Err(Wrong::Find);
            }
        }
        Ok(out)
    }
}

impl Piece {
    fn write(&self, out: &mut String, at: u64, row: &Row, stem: &str, extension: &str) {
        match self {
            Self::Text(text) => out.push_str(text),
            Self::Name(shape) => out.push_str(&shape.apply(stem)),
            Self::Extension(shape) => out.push_str(&shape.apply(extension)),
            Self::Folder(shape) => {
                let folder = String::from_utf8_lossy(&row.folder);
                let mut name = folder.rsplit(SLASH).next().unwrap_or("");
                // On a Windows disk there is no folder name, only the letter.
                if !IS_UNIX {
                    name = name.trim_end_matches(':');
                }
                out.push_str(&shape.apply(name));
            }
            Self::Number { first, step, wide } => {
                let number = first.saturating_add(step.saturating_mul(at));
                out.push_str(&format!("{number:0wide$}"));
            }
            Self::Time(time) => {
                let ticks = (u64::from(row.modified) + EPOCH) * 10_000_000;
                let Some([year, month, day, hour, minute, second]) = clock_of(ticks) else {
                    return;
                };
                out.push_str(&match time {
                    Time::Date => format!("{year:04}-{month:02}-{day:02}"),
                    Time::Year => format!("{year:04}"),
                    Time::Month => format!("{month:02}"),
                    Time::Day => format!("{day:02}"),
                    Time::Hour => format!("{hour:02}"),
                    Time::Minute => format!("{minute:02}"),
                    Time::Second => format!("{second:02}"),
                });
            }
        }
    }
}

/// What keeps a name from being valid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Flaw {
    Empty,
    Letter(char),
    /// `CON`, `NUL` and the others Windows reserves for devices. On Linux, the ones that mean the folder itself and the one above.
    Reserved,
    TooLong,
    /// Two of the chosen ones would end up the same.
    Twice,
    /// It already belongs to an item that is not among the chosen ones.
    Taken,
}

fn is_reserved(name: &str) -> bool {
    if IS_UNIX {
        return matches!(name, "." | "..");
    }
    let base = name.split('.').next().unwrap_or("").trim_end();
    let base = base.to_ascii_uppercase();
    if ["CON", "PRN", "AUX", "NUL"].contains(&&*base) {
        return true;
    }
    let number = base.strip_prefix("COM").or(base.strip_prefix("LPT"));
    number.is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit() && n != "0")
}

fn flaw_of(name: &str) -> Option<Flaw> {
    let is_bad = |c: &char| FORBIDDEN.contains(*c) || (!IS_UNIX && c.is_control());
    let length = if IS_UNIX {
        name.len()
    } else {
        name.encode_utf16().count()
    };
    if name.trim().is_empty() {
        Some(Flaw::Empty)
    } else if let Some(letter) = name.chars().find(is_bad) {
        Some(Flaw::Letter(letter))
    } else if is_reserved(name) {
        Some(Flaw::Reserved)
    } else if length > LONGEST {
        Some(Flaw::TooLong)
    } else {
        None
    }
}

/// Whether this name is a different one. One that is not even text never changes, because what [`Recipe::names`] returns for it is only for display.
pub fn is_changed(row: &Row, name: &str) -> bool {
    str::from_utf8(&row.name).is_ok_and(|old| old != name)
}

/// A path as the system compares it. To Windows, two names that differ only in case are the same.
fn key(row: &Row, name: &[u8]) -> Vec<u8> {
    let path = Row {
        name: name.to_vec(),
        ..row.clone()
    }
    .path();
    if IS_UNIX {
        return path;
    }
    String::from_utf8_lossy(&path).to_lowercase().into_bytes()
}

/// What is wrong with each new name. `exists` says whether there is already something on disk at that path.
pub fn check(rows: &[Row], names: &[String], exists: impl Fn(&[u8]) -> bool) -> Vec<Option<Flaw>> {
    let mut wanted: HashMap<Vec<u8>, u32> = HashMap::new();
    let mut leaving = HashSet::new();
    for (row, name) in rows.iter().zip(names) {
        *wanted.entry(key(row, name.as_bytes())).or_default() += 1;
        if is_changed(row, name) {
            leaving.insert(key(row, &row.name));
        }
    }
    let flaw = |(row, name): (&Row, &String)| {
        if !is_changed(row, name) {
            return None;
        }
        flaw_of(name).or_else(|| {
            let to = key(row, name.as_bytes());
            if wanted[&to] > 1 {
                Some(Flaw::Twice)
            } else {
                let path = Row {
                    name: name.clone().into(),
                    ..row.clone()
                };
                (!leaving.contains(&to) && exists(&path.path())).then_some(Flaw::Taken)
            }
        })
    };
    rows.iter().zip(names).map(flaw).collect()
}

/// A rename: the path at that moment and the name it takes.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub path: Vec<u8>,
    pub name: Vec<u8>,
}

impl Step {
    fn of(row: &Row, from: &[u8], to: &[u8]) -> Self {
        let from = Row {
            name: from.to_vec(),
            ..row.clone()
        };
        Self {
            path: from.path(),
            name: to.to_vec(),
        }
    }

    /// Where the item is after this change.
    pub fn target(&self) -> Vec<u8> {
        let end = self.path.iter().rposition(|b| *b == slash::BYTE);
        let folder = end.map_or(&[][..], |end| &self.path[..=end]);
        [folder, &self.name].concat()
    }

    /// The change that undoes this one.
    pub fn back(&self) -> Self {
        let end = self.path.iter().rposition(|b| *b == slash::BYTE);
        Self {
            path: self.target(),
            name: self.path[end.map_or(0, |end| end + 1)..].to_vec(),
        }
    }
}

/// The changes in an order where none runs into a name another has yet to give up. When two or more want each other's place, one of them goes through a temporary name, which comes from `spare`.
pub fn steps(rows: &[Row], names: &[String], mut spare: impl FnMut() -> String) -> Vec<Step> {
    let depth = |row: &Row| row.folder.iter().filter(|b| **b == slash::BYTE).count();
    let changed = |at: &usize| is_changed(&rows[*at], &names[*at]);
    let mut left: Vec<usize> = (0..rows.len()).filter(changed).collect();
    // What is inside comes before the folder, otherwise its path would already be different.
    left.sort_by_key(|at| std::cmp::Reverse(depth(&rows[*at])));
    let mut out = Vec::new();
    for group in left.chunk_by(|a, b| depth(&rows[*a]) == depth(&rows[*b])) {
        let owner = |at: &usize| (key(&rows[*at], &rows[*at].name), *at);
        let owners: HashMap<Vec<u8>, usize> = group.iter().map(owner).collect();
        let mut done = HashSet::new();
        let mut last = Vec::new();
        for first in group {
            let mut chain = Vec::new();
            let mut next = Some(*first);
            let mut is_ring = false;
            while let Some(at) = next {
                if chain.first() == Some(&at) {
                    is_ring = chain.len() > 1;
                    break;
                }
                if !done.insert(at) {
                    break;
                }
                chain.push(at);
                next = owners.get(&key(&rows[at], names[at].as_bytes())).copied();
            }
            let step = |at: usize| Step::of(&rows[at], &rows[at].name, names[at].as_bytes());
            if is_ring {
                let (row, name) = (&rows[chain[0]], spare());
                out.push(Step::of(row, &row.name, name.as_bytes()));
                last.push(Step::of(row, name.as_bytes(), names[chain[0]].as_bytes()));
                chain.remove(0);
            }
            out.extend(chain.into_iter().rev().map(step));
        }
        out.append(&mut last);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use snout::calendar::day;

    /// The paths in these tests are written as on Windows. On Linux they lose the disk letter and swap the slashes.
    fn way(path: &str) -> String {
        if IS_UNIX {
            path.trim_start_matches("C:").replace('\\', "/")
        } else {
            path.to_owned()
        }
    }

    fn row(folder: &str, name: &str, is_dir: bool) -> Row {
        Row {
            folder: way(folder).into(),
            name: name.into(),
            is_dir,
            // Noon, so the time zone does not change the day.
            modified: (day(2024, 6, 5).unwrap() * 86_400 + 43_200) as u32,
            ..Default::default()
        }
    }

    fn files(names: &[&str]) -> Vec<Row> {
        let file = |name: &&str| row(r"C:\fotos\Praia Grande", name, false);
        names.iter().map(file).collect()
    }

    #[test]
    fn template_builds_the_name_from_the_parts() {
        let rows = files(&["férias NO mar.JPG", "b.tar.gz", "LEIAME"]);
        for (template, wanted) in [
            ("<nome>", ["férias NO mar.JPG", "b.tar.gz", "LEIAME"]),
            ("foto <001>", ["foto 001.JPG", "foto 002.gz", "foto 003"]),
            ("<9>-<nome:1-3>", ["9-fér.JPG", "10-b.t.gz", "11-LEI"]),
            ("<10+5>", ["10.JPG", "15.gz", "20"]),
            ("<name:-3>", ["mar.JPG", "tar.gz", "AME"]),
            ("<nome:2->", ["érias NO mar.JPG", ".tar.gz", "EIAME"]),
            (
                "<NOME:maiúsculas>",
                ["FÉRIAS NO MAR.JPG", "B.TAR.gz", "LEIAME"],
            ),
            ("<nome:título>", ["Férias No Mar.JPG", "B.Tar.gz", "Leiame"]),
            (
                "<nome:sentence>.<ext:lower>",
                ["Férias no mar.jpg", "B.tar.gz", "Leiame"],
            ),
            (
                "<pasta:1-5> <data>",
                [
                    "Praia 2024-06-05.JPG",
                    "Praia 2024-06-05.gz",
                    "Praia 2024-06-05",
                ],
            ),
            (
                "<ano><mês><dia>_<1>",
                ["20240605_1.JPG", "20240605_2.gz", "20240605_3"],
            ),
        ] {
            let recipe = Recipe {
                template: template.into(),
                ..Default::default()
            };
            assert_eq!(recipe.names(&rows).unwrap(), wanted, "{template}");
        }
        let tidied = if IS_UNIX { "  a. b . " } else { "a. b" };
        assert_eq!(tidy("  a. b . "), tidied);
        for (template, wrong) in [
            ("a<nada>b", "<nada>"),
            ("<data:upper>", "<data:upper>"),
            ("<nome", "<nome"),
            ("a>b", ">b"),
            ("<1x>", "<1x>"),
            ("<>", "<>"),
            ("<0000000000001>", "<0000000000001>"),
        ] {
            let recipe = Recipe {
                template: template.into(),
                ..Default::default()
            };
            assert_eq!(recipe.names(&rows), Err(Wrong::Piece(wrong.into())));
        }
    }

    #[test]
    fn replacement_only_changes_what_was_asked() {
        let rows = files(&["Ação (1).jpeg", "ação ação.jpeg", "v1.2"]);
        let names = |find: &str, with: &str, is_regex, is_whole| {
            let recipe = Recipe {
                template: "<nome>".into(),
                find: find.into(),
                with: with.into(),
                is_regex,
                is_whole,
            };
            recipe.names(&rows)
        };
        let wanted = ["fim (1).jpeg", "fim fim.jpeg", "v1.2"];
        assert_eq!(names("acao", "fim", false, false).unwrap(), wanted);
        let wanted = ["Ação (1).jpg", "ação ação.jpg", "v1.2"];
        assert_eq!(names("jpeg", "jpg", false, true).unwrap(), wanted);
        assert_eq!(
            names("jpeg", "jpg", false, false).unwrap()[0],
            "Ação (1).jpeg"
        );
        let wanted = ["1 Ação.jpeg", "ação ação.jpeg", "v1.2"];
        assert_eq!(
            names(r"^(.*) \((\d+)\)$", "$2 $1", true, false).unwrap(),
            wanted
        );
        assert_eq!(names("(", "", true, false), Err(Wrong::Find));
        let slow = Recipe {
            template: "<nome>".into(),
            find: "(a+)+b".into(),
            is_regex: true,
            ..Default::default()
        };
        let long = "a".repeat(200);
        assert_eq!(slow.names(&files(&vec![&long[..]; 5000])), Err(Wrong::Find));
        assert_eq!(names("(", "", false, false).unwrap()[0], "Ação 1).jpeg");
    }

    /// Windows accepts in a name half of a UTF-16 pair, which is not a letter at all. Writing the name again would replace that half with something else.
    #[test]
    fn name_that_is_not_text_stays_as_is() {
        let mut rows = files(&["a.txt", "?", "c.txt"]);
        rows[1].name = b"b\xED\xA0\x80.txt".to_vec();
        for template in ["<nome>", "foto <1>", "<nome:maiusculas>"] {
            let recipe = Recipe {
                template: template.into(),
                ..Default::default()
            };
            let names = recipe.names(&rows).unwrap();
            assert!(!is_changed(&rows[1], &names[1]), "{template}");
            assert_eq!(check(&rows, &names, |_| true)[1], None);
            let steps = steps(&rows, &names, || unreachable!());
            assert!(steps.iter().all(|step| step.path != rows[1].path()));
            assert_eq!(steps.len(), if template == "<nome>" { 0 } else { 2 });
        }
    }

    #[test]
    fn invalid_name_says_why() {
        // What only one of the systems refuses.
        let [there, here] = [!IS_UNIX, IS_UNIX].map(|is_it| move |flaw| is_it.then_some(flaw));
        for (name, wanted) in [
            ("a.txt", None),
            ("", Some(Flaw::Empty)),
            ("a/b", Some(Flaw::Letter('/'))),
            ("a:b", there(Flaw::Letter(':'))),
            ("a\tb", there(Flaw::Letter('\t'))),
            ("nul", there(Flaw::Reserved)),
            ("Com3.txt", there(Flaw::Reserved)),
            ("..", here(Flaw::Reserved)),
            ("...", None),
            ("COM0", None),
            ("comando", None),
        ] {
            assert_eq!(flaw_of(name), wanted, "{name}");
        }
        assert_eq!(flaw_of(&"e".repeat(255)), None);
        assert_eq!(flaw_of(&"é".repeat(255)), here(Flaw::TooLong));
        assert_eq!(flaw_of(&"é".repeat(256)), Some(Flaw::TooLong));
    }

    #[test]
    fn conflict_counts_the_disk_and_the_other_chosen_ones() {
        let rows = files(&["a.txt", "b.txt", "c.txt", "d.txt"]);
        let there = |path: &[u8]| {
            let path = path.rsplit(|b| *b == slash::BYTE).next().unwrap();
            path == b"e.txt" || path == b"B.txt"
        };
        // On Linux, different capitals make different names.
        let twice = (!IS_UNIX).then_some(Flaw::Twice);
        let check = |names: [&str; 4]| super::check(&rows, &names.map(str::to_owned), there);
        // Swapping places with another chosen item is not a conflict, and neither is only changing the case.
        assert_eq!(check(["b.txt", "a.txt", "c.txt", "D.txt"]), [None; 4]);
        assert_eq!(
            check(["e.txt", "b.txt", "x.txt", "X.TXT"]),
            [Some(Flaw::Taken), None, twice, twice]
        );
        // The owner of the name is among the chosen ones, but is not going to leave it.
        assert_eq!(
            check(["c.txt", "b.txt", "c.txt", "d.txt"])[0],
            Some(Flaw::Twice)
        );
        let taken = IS_UNIX.then_some(Flaw::Taken);
        assert_eq!(check(["B.txt", "z.txt", "c.txt", "d.txt"])[0], taken);
    }

    /// A pretend disk, which refuses the same things as the real one.
    fn play(rows: &[Row], names: &[String]) {
        let mut disk: HashMap<String, usize> = HashMap::new();
        let lower = |path: &[u8]| {
            let path = String::from_utf8_lossy(path);
            if IS_UNIX {
                path.into_owned()
            } else {
                path.to_lowercase()
            }
        };
        for (at, row) in rows.iter().enumerate() {
            disk.insert(lower(&row.path()), at);
        }
        let start = disk.clone();
        let mut spares = 0;
        let steps = steps(rows, names, || {
            spares += 1;
            format!("~{spares}")
        });
        let run = |disk: &mut HashMap<String, usize>, step: &Step| {
            let (from, to) = (lower(&step.path), lower(&step.target()));
            let item = disk
                .remove(&from)
                .unwrap_or_else(|| panic!("{from} is gone"));
            assert!(!disk.contains_key(&to), "{from} bumped into {to}");
            // What is inside a folder goes with it.
            let (inside, new) = (format!("{from}{SLASH}"), format!("{to}{SLASH}"));
            let moved: Vec<_> = disk
                .extract_if(|path, _| path.starts_with(&inside))
                .collect();
            for (path, item) in moved {
                disk.insert(path.replacen(&inside, &new, 1), item);
            }
            disk.insert(to, item);
        };
        for step in &steps {
            run(&mut disk, step);
        }
        for (path, at) in &disk {
            let name = path.rsplit(SLASH).next().unwrap();
            assert_eq!(name, lower(names[*at].as_bytes()));
        }
        for step in steps.iter().rev() {
            run(&mut disk, &step.back());
        }
        assert_eq!(disk, start);
    }

    #[test]
    fn chained_and_circular_changes_do_not_collide() {
        let names = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        let rows = files(&["a", "b", "c", "d", "e"]);
        play(&rows, &names(&["b", "a", "c", "d", "e"]));
        play(&rows, &names(&["b", "c", "d", "e", "f"]));
        play(&rows, &names(&["b", "c", "a", "e", "d"]));
        play(&rows, &names(&["A", "b", "C", "x", "y"]));
        // A folder and what is inside it, swapping with another folder.
        let rows = [
            row(r"C:\", "x", true),
            row(r"C:\x", "1", false),
            row(r"C:\x", "2", false),
            row(r"C:\", "y", true),
            row(r"C:\y", "1", false),
        ]
        .map(|r| Row {
            folder: r
                .folder
                .strip_suffix(&[slash::BYTE])
                .unwrap_or(&r.folder)
                .to_vec(),
            ..r
        });
        play(&rows, &names(&["y", "2", "1", "x", "z"]));
        // Every possible order of four names, each with one that leaves for a new name.
        let rows = files(&["0", "1", "2", "3"]);
        for code in 0..5usize.pow(4) {
            let order: Vec<usize> = (0..4).map(|n| code / 5usize.pow(n) % 5).collect();
            let unique: HashSet<_> = order.iter().collect();
            if unique.len() == 4 {
                play(
                    &rows,
                    &order.iter().map(usize::to_string).collect::<Vec<_>>(),
                );
            }
        }
    }
}
