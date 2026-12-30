//! The columns the user chose in "More columns", and the ones there are to choose from.
//!
//! They are kept in a list apart from the window preferences, which have a fixed size and are also read by versions that do not know about these.

use crate::lists::{self, tidy};
use snout::fold::folded;
use snout::property::{self, LONGEST};
use snout::text::{Text, text};
use std::io;

const NAME: &str = "MoreColumns";
/// With more than this the list would not fit on any screen.
pub const MOST: usize = 16;
/// Widths in pixels of a screen at 100%.
pub const WIDE: i32 = 130;
const LEAST: i32 = 40;
const LARGEST: i32 = 4000;

#[derive(Clone, Debug, PartialEq)]
pub struct Extra {
    /// The name of the property in Windows, or one of ours.
    pub field: String,
    /// The title Windows gave it. Asking again on every launch would bring the property system into the window.
    label: String,
    pub width: i32,
}

impl Extra {
    pub fn new(field: &str, label: &str) -> Self {
        Self {
            field: field.to_owned(),
            label: tidy(label),
            width: WIDE,
        }
    }

    pub fn title(&self) -> &str {
        property::own_name(text(), &self.field).unwrap_or(&self.label)
    }
}

/// The column that sorts the list, and whether it is from largest to smallest.
pub type Order = Option<(String, bool)>;

pub fn load(key: &str) -> io::Result<(Vec<Extra>, Order)> {
    let mut out = Vec::new();
    let mut order = None;
    for line in lists::load(key, NAME)? {
        let mut parts = line.split('\t');
        let (Some(field), Some(width), Some(label)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let is_known = out.iter().any(|extra: &Extra| extra.field == field);
        if field.is_empty() || field.len() > LONGEST || is_known || out.len() == MOST {
            continue;
        }
        match parts.next() {
            Some("+") => order = Some((field.to_owned(), false)),
            Some("-") => order = Some((field.to_owned(), true)),
            _ => {}
        }
        out.push(Extra {
            width: width.parse().unwrap_or(WIDE).clamp(LEAST, LARGEST),
            ..Extra::new(field, label)
        });
    }
    Ok((out, order))
}

pub fn save(key: &str, extras: &[Extra], order: &Order) -> io::Result<()> {
    let line = |extra: &Extra| {
        let sign = match order {
            Some((field, false)) if *field == extra.field => "\t+",
            Some((field, true)) if *field == extra.field => "\t-",
            _ => "",
        };
        format!("{}\t{}\t{}{sign}", extra.field, extra.width, extra.label)
    };
    lists::save(key, NAME, &extras.iter().map(line).collect::<Vec<_>>())
}

/// The name of each one, to ask for the values.
pub fn fields(extras: &[Extra]) -> Vec<String> {
    extras.iter().map(|extra| extra.field.clone()).collect()
}

/// A property that can become a column.
pub struct Choice {
    pub field: String,
    pub label: String,
    /// The name and the property as the search compares them, without accents or capitals.
    folded: Vec<u8>,
}

impl Choice {
    fn new(field: &str, label: &str) -> Self {
        Self {
            field: field.to_owned(),
            label: label.to_owned(),
            folded: folded(format!("{label} {field}").as_bytes()),
        }
    }
}

/// The ones already shown come first, in their order. Then ours and those of Windows, except those with the same name as one of ours: the Windows width is only for photos, and ours also applies to videos. The ones the index already has are in the Columns menu, and here they would show up a second time.
pub fn choices(t: &Text, extras: &[Extra], names: &[(String, String)]) -> Vec<Choice> {
    let mut out: Vec<Choice> = extras
        .iter()
        .map(|extra| Choice::new(&extra.field, extra.title()))
        .collect();
    let own = property::OWN
        .iter()
        .filter_map(|field| Some((*field, property::own_name(t, field)?)));
    let is_new = |label: &str| {
        let same = |field: &&str| property::own_name(t, field) == Some(label);
        !property::OWN.iter().any(same)
    };
    let is_new =
        |(field, label): &&(String, String)| is_new(label) && property::in_index(field).is_none();
    let names = names.iter().filter(is_new);
    let names = names.map(|(field, label)| (&**field, &**label));
    for (field, label) in own.chain(names) {
        if !extras.iter().any(|extra| extra.field == field) {
            out.push(Choice::new(field, label));
        }
    }
    out
}

/// Every typed word has to appear in the name or in the property.
pub fn matching(all: &[Choice], find: &str) -> Vec<usize> {
    let find = folded(find.as_bytes());
    let words: Vec<_> = find
        .split(|b| *b == b' ')
        .filter(|word| !word.is_empty())
        .collect();
    let suits = |choice: &Choice| {
        let has = |word: &&[u8]| memchr::memmem::find(&choice.folded, word).is_some();
        words.iter().all(has)
    };
    (0..all.len()).filter(|at| suits(&all[*at])).collect()
}

/// The line as a screen reader says it. On Linux the screen reader is what says it is checked.
#[cfg(any(windows, test))]
pub fn spoken(t: &Text, label: &str, is_on: bool) -> String {
    if is_on {
        t.more_checked.replace('*', label)
    } else {
        label.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lists::TestKey;
    use snout::text::BOTH;

    #[test]
    fn columns_in_use_come_first_and_do_not_repeat() {
        let names = [
            ("System.Author", "Autores"),
            ("System.Title", "Título"),
            ("System.Music.Artist", "Artistas participantes"),
        ];
        let names = names.map(|(field, label)| (field.to_owned(), label.to_owned()));
        let extras = [Extra::new("System.Title", "Título")];
        for t in BOTH {
            let mut names = names.to_vec();
            let width = property::own_name(t, property::WIDTH).unwrap();
            names.push(("System.Image.HorizontalSize".into(), width.into()));
            // These two are already columns of the index.
            names.push(("System.DateCreated".into(), "Data da criação".into()));
            names.push(("System.Size".into(), "Tamanho".into()));
            let all = choices(t, &extras, &names);
            assert_eq!(all[0].field, "System.Title");
            assert_eq!(all.len(), names.len() - 3 + property::OWN.len());
            let found = |find: &str| -> Vec<String> {
                let at = matching(&all, find);
                at.into_iter().map(|at| all[at].label.clone()).collect()
            };
            assert_eq!(found("titulo"), ["Título"]);
            assert_eq!(found("part ART"), ["Artistas participantes"]);
            assert_eq!(found("system.author"), ["Autores"]);
            assert_eq!(found("sha-256").len(), 1);
            assert_eq!(found("nada assim"), [""; 0]);
            assert_eq!(found("  ").len(), all.len());
            assert!(spoken(t, "Título", true).starts_with("Título, "));
            assert_eq!(spoken(t, "Título", false), "Título");
        }
    }

    #[test]
    fn saved_columns_round_trip() {
        let key = TestKey::new("colunas");
        assert_eq!(load(&key.0).unwrap(), (vec![], None));
        let mut extras = vec![
            Extra::new("System.Music.Artist", "Artistas\tparticipantes"),
            Extra::new(property::MD5, "x"),
        ];
        extras[1].width = 260;
        assert_eq!(extras[0].title(), "Artistas participantes");
        assert_eq!(extras[1].title(), "MD5");
        for order in [None, Some(false), Some(true)] {
            let order = order.map(|is_descending| (property::MD5.to_owned(), is_descending));
            save(&key.0, &extras, &order).unwrap();
            assert_eq!(load(&key.0).unwrap(), (extras.clone(), order));
        }
        save(&key.0, &[], &None).unwrap();
        assert_eq!(load(&key.0).unwrap(), (vec![], None));
    }

    #[test]
    fn broken_line_does_not_take_the_others() {
        let key = TestKey::new("colunas-estragadas");
        let lines = [
            "System.Title\tlarga\tTítulo",
            "sem largura",
            "\t100\tVazia",
            "System.Title\t100\tDe novo",
            "System.Author\t9\tAutores\t-",
        ];
        lists::save(&key.0, NAME, &lines.map(str::to_owned)).unwrap();
        let (extras, order) = load(&key.0).unwrap();
        let read: Vec<_> = extras.iter().map(|e| (e.title(), e.width)).collect();
        assert_eq!(read, [("Título", WIDE), ("Autores", LEAST)]);
        assert_eq!(order, Some(("System.Author".to_owned(), true)));
        let many: Vec<String> = (0..50).map(|n| format!("A{n}\t100\ta")).collect();
        lists::save(&key.0, NAME, &many).unwrap();
        assert_eq!(load(&key.0).unwrap().0.len(), MOST);
    }
}
