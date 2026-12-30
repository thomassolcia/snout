//! What is typed into a one-line field.

use std::borrow::Cow;
use std::ops::Range;

/// What is done with the text, in the right button menu or with the keyboard.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Typing {
    Undo,
    Cut,
    Copy,
    Paste,
    Clear,
    All,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Moment {
    text: String,
    caret: usize,
}

#[derive(Debug, Default)]
pub struct Field {
    pub text: String,
    pub caret: usize,
    /// Where the selected stretch started, which goes up to the caret.
    pub anchor: usize,
    /// How far the text has already slid so the caret fits.
    pub slid: f32,
    /// How many characters fit in it, if there is a limit.
    pub most: Option<usize>,
    /// Whether it is a password, which is not shown, is not copied and is not read out by a screen reader.
    pub is_secret: bool,
    /// What the text was like before each change.
    past: Vec<Moment>,
    /// Whether the last thing done was typing a letter. Several in a row are undone together.
    is_typing: bool,
}

/// How many changes can be undone.
const MOST: usize = 100;
/// What appears in place of each character of a password.
const DOT: &str = "•";

fn is_word(letter: char) -> bool {
    letter.is_alphanumeric() || letter == '_'
}

impl Field {
    /// A field that is born with text, with a piece of it selected.
    pub fn with(text: String, marked: Range<usize>) -> Self {
        Self {
            text,
            caret: marked.end,
            anchor: marked.start,
            ..Self::default()
        }
    }

    /// A password field.
    pub fn secret(most: usize) -> Self {
        Self {
            most: Some(most),
            is_secret: true,
            ..Self::default()
        }
    }

    /// The text as it appears.
    pub fn seen(&self) -> Cow<'_, str> {
        if self.is_secret {
            DOT.repeat(self.text.chars().count()).into()
        } else {
            self.text.as_str().into()
        }
    }

    /// Where this place of the text is in what appears.
    pub fn to_seen(&self, at: usize) -> usize {
        if self.is_secret {
            self.text[..at].chars().count() * DOT.len()
        } else {
            at
        }
    }

    /// The opposite: which place of the text this place in what appears is.
    pub fn real_at(&self, at: usize) -> usize {
        if !self.is_secret {
            return at;
        }
        let mut letters = self.text.char_indices();
        let letter = letters.nth(at / DOT.len());
        letter.map_or(self.text.len(), |(at, _)| at)
    }

    pub fn marked(&self) -> Range<usize> {
        self.caret.min(self.anchor)..self.caret.max(self.anchor)
    }

    pub fn chosen(&self) -> &str {
        &self.text[self.marked()]
    }

    pub fn go(&mut self, to: usize, keep: bool) {
        self.caret = to;
        self.is_typing = false;
        if !keep {
            self.anchor = to;
        }
    }

    /// A side arrow. With a stretch selected, it only drops the selection at its end.
    pub fn walk(&mut self, is_right: bool, keep: bool, by_word: bool) {
        let marked = self.marked();
        let to = match (is_right, by_word) {
            _ if !keep && !marked.is_empty() && !by_word => {
                if is_right {
                    marked.end
                } else {
                    marked.start
                }
            }
            (true, true) => self.next_word(),
            (true, false) => self.after(),
            (false, true) => self.word(),
            (false, false) => self.before(),
        };
        self.go(to, keep);
    }

    pub fn before(&self) -> usize {
        let mut letters = self.text[..self.caret].char_indices();
        letters.next_back().map_or(0, |(at, _)| at)
    }

    pub fn after(&self) -> usize {
        let next = self.text[self.caret..].chars().next();
        self.caret + next.map_or(0, char::len_utf8)
    }

    /// The start of the word before the caret.
    pub fn word(&self) -> usize {
        // Stopping between the words of a password would tell where they are.
        if self.is_secret {
            return 0;
        }
        let rest = self.text[..self.caret].trim_end();
        let space = rest.rfind(char::is_whitespace);
        space.map_or(0, |at| {
            at + rest[at..].chars().next().map_or(1, char::len_utf8)
        })
    }

    /// The start of the next word.
    fn next_word(&self) -> usize {
        if self.is_secret {
            return self.text.len();
        }
        let rest = &self.text[self.caret..];
        let gap = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let word = rest[gap..].find(|c: char| !c.is_whitespace());
        self.caret + word.map_or(rest.len(), |at| gap + at)
    }

    /// Selects the word `at` is in, as on a double click.
    pub fn mark_word(&mut self, at: usize) {
        if self.is_secret {
            return self.mark_all();
        }
        let first = self.text[at..].chars().next();
        let first = first.or(self.text[..at].chars().next_back());
        let is_same = |c: char| first.is_some_and(|first| is_word(c) == is_word(first));
        let end = self.text[at..].find(|c| !is_same(c));
        let start = self.text[..at].rfind(|c| !is_same(c));
        self.anchor = start.map_or(0, |start| {
            start + self.text[start..].chars().next().map_or(0, char::len_utf8)
        });
        self.caret = end.map_or(self.text.len(), |end| at + end);
        self.is_typing = false;
    }

    pub fn mark_all(&mut self) {
        (self.anchor, self.caret) = (0, self.text.len());
        self.is_typing = false;
    }

    fn keep(&mut self) {
        let now = Moment {
            text: self.text.clone(),
            caret: self.caret,
        };
        if self.past.len() == MOST {
            self.past.remove(0);
        }
        self.past.push(now);
    }

    /// Replaces the selected stretch with `text`. What comes from outside may have lines and tabs, and here there is only one line.
    pub fn put(&mut self, text: &str) {
        let marked = self.marked();
        let stay = self.text.chars().count() - self.text[marked.clone()].chars().count();
        let spare = self
            .most
            .map_or(usize::MAX, |most| most.saturating_sub(stay));
        let text: String = text
            .trim_end_matches(['\r', '\n'])
            .chars()
            .map(flat)
            .take(spare)
            .collect();
        if text.is_empty() && marked.is_empty() {
            return;
        }
        let is_letter = text.chars().count() == 1 && marked.is_empty();
        if !(is_letter && self.is_typing) {
            self.keep();
        }
        self.text.replace_range(marked.clone(), &text);
        self.go(marked.start + text.len(), false);
        self.is_typing = is_letter;
    }

    /// Erases the selected stretch or, with none, what is between the caret and `to`.
    pub fn erase(&mut self, to: usize) {
        if self.caret == self.anchor {
            self.anchor = to;
        }
        self.put("");
    }

    /// Replaces everything, with the caret at the end. What was there comes back with Ctrl+Z.
    pub fn write(&mut self, text: &str) {
        self.mark_all();
        self.put(text);
    }

    pub fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    pub fn undo(&mut self) {
        if let Some(old) = self.past.pop() {
            self.text = old.text;
            self.go(old.caret, false);
        }
    }

    /// Whether it makes sense now. What there is to paste is only known by asking another program, so that line stays enabled.
    pub fn suits(&self, typing: Typing) -> bool {
        let marked = self.marked();
        match typing {
            Typing::Undo => self.can_undo(),
            Typing::Cut | Typing::Copy if self.is_secret => false,
            Typing::Cut | Typing::Copy | Typing::Clear => !marked.is_empty(),
            Typing::Paste => true,
            Typing::All => marked.len() < self.text.len(),
        }
    }
}

fn flat(letter: char) -> char {
    if letter.is_control() { ' ' } else { letter }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_erasing_and_selecting() {
        let mut field = Field::default();
        field.put("aula de violão");
        field.erase(field.before());
        assert_eq!(field.text, "aula de violã");
        field.erase(field.before());
        assert_eq!(field.text, "aula de viol");
        field.erase(field.word());
        assert_eq!((field.text.as_str(), field.caret), ("aula de ", 8));
        field.erase(field.word());
        assert_eq!(field.text, "aula ");
        field.go(0, true);
        assert_eq!(field.marked(), 0..5);
        field.put("é");
        assert_eq!(
            (field.text.as_str(), field.caret, field.marked()),
            ("é", 2, 2..2)
        );
        field.go(0, false);
        assert_eq!((field.before(), field.after()), (0, 2));
        field.erase(field.after());
        assert_eq!((field.text.as_str(), field.after()), ("", 0));
    }

    #[test]
    fn limited_field_only_accepts_what_fits() {
        let mut field = Field {
            most: Some(5),
            ..Field::with("praia".into(), 5..5)
        };
        field.put("s");
        assert_eq!(field.text, "praia");
        // What is selected gives way to what comes in.
        field.go(0, true);
        field.put("férias de verão");
        assert_eq!((field.text.as_str(), field.caret), ("féria", 6));
    }

    #[test]
    fn consecutive_letters_are_undone_together() {
        let mut field = Field::default();
        for letter in ["f", "o", "t", "o"] {
            field.put(letter);
        }
        field.go(2, false);
        field.put("x");
        assert_eq!(field.text, "foxto");
        field.write("praia");
        field.undo();
        assert_eq!((field.text.as_str(), field.caret), ("foxto", 5));
        field.undo();
        assert_eq!(field.text, "foto");
        field.undo();
        assert_eq!(field.text, "");
        assert!(!field.can_undo());
        field.undo();
    }

    #[test]
    fn double_click_selects_the_word() {
        let mut field = Field::default();
        field.put("ext:jpg violão.mkv");
        for (at, word) in [
            (0, "ext"),
            (3, ":"),
            (5, "jpg"),
            (9, "violão"),
            (field.text.len(), "mkv"),
        ] {
            field.mark_word(at);
            assert_eq!(field.chosen(), word, "{at}");
        }
        let mut empty = Field::default();
        empty.mark_word(0);
        assert_eq!(empty.chosen(), "");
    }

    #[test]
    fn arrows_drop_the_selection_at_its_end() {
        let mut field = Field::default();
        field.put("aula de violão");
        field.go(5, false);
        field.walk(true, true, true);
        assert_eq!(field.chosen(), "de ");
        field.walk(false, false, false);
        assert_eq!((field.caret, field.anchor), (5, 5));
        field.walk(true, false, true);
        field.walk(true, false, true);
        assert_eq!(field.caret, field.text.len());
        field.walk(false, false, true);
        assert_eq!(field.caret, 8);
    }

    #[test]
    fn pasting_several_lines_makes_one() {
        let mut field = Field::default();
        field.put("um\ndois\ttrês\r\n");
        assert_eq!(field.text, "um dois três");
        let undo = field.past.len();
        field.put("");
        assert_eq!(field.past.len(), undo);
    }
}
