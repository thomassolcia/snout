//! A text searched for inside another, the way the search asked: in the content of a file or in one of its properties.
//!
//! Without asking for anything special, case and accents do not count and `memchr` does the searching. Only what asks for more rigor goes through an expression.

use crate::fold::{Form, fold_into, folded};
use crate::how::{Edge, How};
use crate::protocol::{Reader, put_text};
use crate::regex::{Edges, Look, Memory, Place, Regex, is_letter};
use memchr::memmem::{self, Finder};
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq)]
pub struct Needle {
    text: String,
    form: Form,
    start: Option<Edge>,
    end: Option<Edge>,
    is_regex: bool,
}

const FORMS: [Form; 5] = [
    Form::Loose,
    Form::Case,
    Form::Accents,
    Form::Exact,
    Form::Ascii,
];
const EDGES: [Option<Edge>; 3] = [None, Some(Edge::Name), Some(Edge::Word)];

impl Needle {
    /// The first `None` means the expression makes no sense, and the inner one that there is nothing to search for.
    pub fn new(text: &str, how: &How) -> Option<Option<Self>> {
        let needle = Self {
            text: text.to_owned(),
            form: how.form(),
            start: how.start,
            end: how.end,
            is_regex: how.regex,
        };
        if needle.is_regex {
            Regex::new(text, needle.form)?;
            return Some((!text.is_empty()).then_some(needle));
        }
        // A lone accent disappears in the comparison, and searching for nothing would find everything.
        let has_letters = text.chars().any(|c| needle.form.code(c.into()).is_some());
        if !has_letters {
            return Some(None);
        }
        if !needle.is_simple() {
            needle.regex()?;
        }
        Some(Some(needle))
    }

    /// The same text, which has to be all there is.
    pub fn whole(self) -> Self {
        Self {
            start: Some(Edge::Name),
            end: Some(Edge::Name),
            ..self
        }
    }

    #[cfg(test)]
    pub fn text(&self) -> &str {
        &self.text
    }

    fn is_simple(&self) -> bool {
        !self.is_regex && self.form == Form::Loose && self.start.is_none() && self.end.is_none()
    }

    fn regex(&self) -> Option<Regex> {
        if self.is_regex {
            return Regex::new(&self.text, self.form);
        }
        let look = |edge, name, word, is_word: bool| match edge {
            Some(Edge::Name) => Some(name),
            // Where the text itself is no longer a letter, the word ends there.
            Some(Edge::Word) if is_word => Some(word),
            _ => None,
        };
        let (first, last) = (
            self.text.starts_with(is_letter),
            self.text.ends_with(is_letter),
        );
        let edges = Edges {
            start: look(self.start, Look::Start, Look::WordStart, first),
            end: look(self.end, Look::End, Look::WordEnd, last),
        };
        Regex::literal(&self.text, edges, self.form)
    }

    /// Whether it is in this text. `None` if the expression took too much work to find out.
    pub fn is_in(&self, text: &str) -> Option<bool> {
        if self.is_simple() {
            let (text, wanted) = (folded(text.as_bytes()), folded(self.text.as_bytes()));
            return Some(memmem::find(&text, &wanted).is_some());
        }
        let regex = self.regex()?;
        let mut shaped = Vec::new();
        regex.form().write(text.as_bytes(), &mut shaped);
        let is_found = regex.matches(&shaped, &mut Memory::default());
        (is_found || !regex.is_tired()).then_some(is_found)
    }

    pub(crate) fn encode(&self, out: &mut Vec<u8>) {
        let place = |edge| EDGES.iter().position(|e| *e == edge).unwrap_or(0) as u8;
        let form = FORMS.iter().position(|form| *form == self.form);
        out.extend([
            form.unwrap_or(0) as u8,
            place(self.start),
            place(self.end),
            self.is_regex as u8,
        ]);
        put_text(out, self.text.as_bytes());
    }

    pub(crate) fn decode(from: &mut Reader) -> Option<Self> {
        let (form, start, end) = (from.u8()?, from.u8()?, from.u8()?);
        Some(Self {
            form: *FORMS.get(form as usize)?,
            start: *EDGES.get(start as usize)?,
            end: *EDGES.get(end as usize)?,
            is_regex: from.u8()? != 0,
            text: String::from_utf8(from.text()?).ok()?,
        })
    }
}

/// How many bytes at the end are the start of a character that continues in the next chunk.
pub fn cut_letter(raw: &[u8]) -> usize {
    let tail = &raw[raw.len().saturating_sub(3)..];
    let Some(at) = tail.iter().rposition(|b| *b >= 0xC0) else {
        return 0;
    };
    let wanted = match tail[at] {
        0xF0.. => 4,
        0xE0.. => 3,
        _ => 2,
    };
    let here = tail.len() - at;
    if here < wanted { here } else { 0 }
}

/// One that goes through an expression, with the point it has reached in the current line. In a long text, `^` and `$` are the start and end of each line, and nothing crosses from one to the next.
struct Careful {
    at: usize,
    /// Whether nothing in it talks about the start or the end of a line. Only the Linux PDF reader asks.
    #[cfg_attr(not(any(unix, test)), expect(dead_code))]
    is_flat: bool,
    regex: Rc<Regex>,
    memory: Memory,
    place: Place,
}

/// Several texts searched for in a single pass, with the file arriving in chunks.
pub struct Hunt {
    simple: Vec<(usize, Finder<'static>)>,
    careful: Vec<Careful>,
    found: Vec<bool>,
    /// The end of the previous chunk, already in comparable form, so a text split between two is found too.
    text: Vec<u8>,
    longest: usize,
    /// The start of a character that was split between two chunks.
    cut: Vec<u8>,
}

impl Hunt {
    pub fn new(wanted: &[&Needle]) -> Self {
        let mut hunt = Self {
            simple: Vec::new(),
            careful: Vec::new(),
            found: vec![false; wanted.len()],
            text: Vec::new(),
            longest: 0,
            cut: Vec::new(),
        };
        for (at, needle) in wanted.iter().enumerate() {
            if needle.is_simple() {
                let text = folded(needle.text.as_bytes());
                hunt.longest = hunt.longest.max(text.len());
                hunt.simple.push((at, Finder::new(&text).into_owned()));
            } else if let Some(regex) = needle.regex() {
                let on_line = [needle.start, needle.end].contains(&Some(Edge::Name));
                hunt.careful.push(Careful {
                    at,
                    is_flat: !needle.is_regex && !on_line,
                    regex: regex.into(),
                    memory: Memory::default(),
                    place: Place::start(),
                });
            }
        }
        hunt
    }

    pub fn is_done(&self) -> bool {
        self.found.iter().all(|found| *found)
    }

    /// Another search for the same texts, for a file in which the end of a line means nothing. What depends on lines is left out of it.
    #[cfg(any(unix, test))]
    pub fn flat(&self) -> Self {
        let careful = self.careful.iter().filter(|one| one.is_flat);
        let careful = careful.map(|one| Careful {
            regex: one.regex.clone(),
            memory: Memory::default(),
            place: Place::start(),
            ..*one
        });
        Self {
            simple: self.simple.clone(),
            careful: careful.collect(),
            found: vec![false; self.found.len()],
            text: Vec::new(),
            longest: self.longest,
            cut: Vec::new(),
        }
    }

    /// Also keeps what the other one found.
    #[cfg(any(unix, test))]
    pub fn join(&mut self, other: &Self) {
        for (found, other) in self.found.iter_mut().zip(&other.found) {
            *found |= other;
        }
    }

    /// One more chunk of the text. Returns whether there is still something to find.
    pub fn see(&mut self, text: &[u8]) -> bool {
        let whole = text.len() - cut_letter(text);
        if self.cut.is_empty() {
            self.look(&text[..whole]);
        } else {
            let mut joined = std::mem::take(&mut self.cut);
            joined.extend(&text[..whole]);
            self.look(&joined);
        }
        self.cut.extend(&text[whole..]);
        !self.is_done()
    }

    fn look(&mut self, text: &[u8]) {
        if !self.simple.is_empty() {
            let old = self.text.len();
            self.text
                .drain(..old.saturating_sub(self.longest.saturating_sub(1)));
            // Almost every long text is only simple letters, and then they can all be lowercased at once.
            if text.is_ascii() {
                let start = self.text.len();
                self.text.extend(text);
                self.text[start..].make_ascii_lowercase();
            } else {
                fold_into(text, &mut self.text);
            }
            for (at, wanted) in &self.simple {
                let found = &mut self.found[*at];
                *found = *found || wanted.find(&self.text).is_some();
            }
        }
        let mut shaped = Vec::new();
        for one in &mut self.careful {
            if self.found[one.at] {
                continue;
            }
            let form = one.regex.form();
            let text = if form == Form::Exact {
                text
            } else {
                shaped.clear();
                form.write(text, &mut shaped);
                &shaped
            };
            self.found[one.at] = one.read(text);
        }
    }

    /// Which ones were found. `None` if some was not and its expression gave up before the end: then it is not known.
    pub fn end(mut self) -> Option<Vec<bool>> {
        let cut = std::mem::take(&mut self.cut);
        self.look(&cut);
        for one in &mut self.careful {
            let found = &mut self.found[one.at];
            *found = *found || one.end_line(&[]);
            if !*found && one.regex.is_tired() {
                return None;
            }
        }
        Some(self.found)
    }
}

impl Careful {
    fn read(&mut self, mut text: &[u8]) -> bool {
        while let Some(end) = memchr::memchr2(b'\n', b'\r', text) {
            if self.end_line(&text[..end]) {
                return true;
            }
            text = &text[end + 1..];
        }
        self.place = self.regex.read(text, &self.place, &mut self.memory);
        self.place == Place::Found
    }

    fn end_line(&mut self, text: &[u8]) -> bool {
        let place = std::mem::replace(&mut self.place, Place::start());
        self.regex.matches_from(text, &place, &mut self.memory)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::how::Edge::*;

    fn needle(text: &str, how: How) -> Needle {
        let needle = Needle::new(text, &how).unwrap_or_else(|| panic!("{text}"));
        needle.unwrap_or_else(|| panic!("{text} asks for nothing"))
    }

    fn all() -> [(
        &'static str,
        How,
        &'static [&'static str],
        &'static [&'static str],
    ); 9] {
        let how = How::default();
        [
            ("ação", how, &["Uma ACAO", "ação"], &["ato"]),
            ("Ação", How { case: true, ..how }, &["a Acao"], &["ação"]),
            (
                "ação",
                How {
                    accents: true,
                    ..how
                },
                &["AÇÃO"],
                &["acao"],
            ),
            (
                "ÁGUA",
                How { ascii: true, ..how },
                &["Água"],
                &["agua", "água"],
            ),
            (
                "rio",
                How {
                    start: Some(Word),
                    end: Some(Word),
                    ..how
                },
                &["o rio.", "rio", "a_RIO_b"],
                &["trio", "rios"],
            ),
            (
                "rio",
                How {
                    start: Some(Word),
                    ..how
                },
                &["os rios"],
                &["trio"],
            ),
            (
                "rio",
                How {
                    start: Some(Name),
                    end: Some(Name),
                    ..how
                },
                &["Rio"],
                &["o rio", "rio "],
            ),
            // A wildcard here is just a character.
            ("a*b", How { case: true, ..how }, &["a*b"], &["axb"]),
            (
                r"^nota \d+$",
                How { regex: true, ..how },
                &["Nota 12"],
                &["nota 12 ", "uma nota 12"],
            ),
        ]
    }

    #[test]
    fn each_way_finds_what_it_promises_in_a_short_text() {
        for (text, how, yes, no) in all() {
            let needle = needle(text, how);
            for (texts, wanted) in [(yes, true), (no, false)] {
                for given in texts {
                    assert_eq!(needle.is_in(given), Some(wanted), "{text} in {given}");
                }
            }
            let mut raw = Vec::new();
            needle.encode(&mut raw);
            assert_eq!(Needle::decode(&mut Reader(&raw)), Some(needle));
        }
        assert_eq!(
            Needle::new(
                "(a",
                &How {
                    regex: true,
                    ..How::default()
                }
            ),
            None
        );
        assert_eq!(Needle::new("", &How::default()), Some(None));
        assert_eq!(Needle::new("\u{301}", &How::default()), Some(None));
    }

    /// Where one chunk ends and the next begins is chance, and cannot change what is found.
    #[test]
    fn chunks_of_any_size_give_the_same_answer() {
        for (text, how, yes, no) in all() {
            let needle = needle(text, how);
            for (texts, wanted) in [(yes, true), (no, false)] {
                for given in texts {
                    let page = format!("primeira é\r\n{given}\nfim");
                    for size in 1..=page.len() {
                        let mut hunt = Hunt::new(&[&needle]);
                        for piece in page.as_bytes().chunks(size) {
                            hunt.see(piece);
                        }
                        assert_eq!(hunt.end(), Some(vec![wanted]), "{text} in {given}, {size}");
                    }
                }
            }
        }
    }

    /// An expression that gave up does not know whether the text is there, and saying it is not would be a lie.
    #[test]
    fn exhausted_expression_does_not_answer_no() {
        let how = How {
            regex: true,
            ..How::default()
        };
        let needle = needle("a.b", how);
        let mut hunt = Hunt::new(&[&needle]);
        hunt.careful[0].regex.tire();
        hunt.see(b"nada");
        assert_eq!(hunt.end(), None);
    }
}
