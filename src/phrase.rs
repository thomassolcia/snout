//! The text of the search field split into pieces: the terms, and where each group opens and closes.
//!
//! `<` and `>` do not exist in file names on Windows and always make a group, as in Everything. Parentheses exist in many names, such as `foto (1).jpg`, and only make a group when there is no other reading: with a `|` between them, or with more than one word and a `!` or a `|` outside. In quotes none of this applies.

use crate::fold::folded;
use crate::how::How;
use crate::terms::{self, Head, Kin, Same, What};
use std::cell::OnceCell;
use std::ops::Range;

/// Groups inside groups. No one gets close to this by typing, and without a limit a text made only of `<` would exhaust the stack.
const MAX_DEPTH: usize = 50;

#[derive(Debug, PartialEq)]
pub enum Piece {
    Term(Term),
    Open(Open),
    /// Its place in the text, empty when the user has not closed the group yet.
    Close(Range<usize>),
}

/// The start of a group. The signs apply to all of it.
#[derive(Debug, PartialEq)]
pub struct Open {
    pub is_not: bool,
    pub is_or: bool,
    /// It talks about a relative of the item. With what else is asked of the item itself.
    pub kin: Option<(Kin, How)>,
    /// From the `!` to the `<`, or to the colon of a `contém:`.
    place: Range<usize>,
}

impl Piece {
    /// A `|` joins it to what came before.
    pub fn is_or(&self) -> bool {
        match self {
            Self::Term(term) => term.is_or,
            Self::Open(open) => open.is_or,
            Self::Close(_) => false,
        }
    }

    /// Where it is in the text, with the signs and the quotes.
    pub fn place(&self) -> &Range<usize> {
        match self {
            Self::Term(term) => &term.place,
            Self::Open(open) => &open.place,
            Self::Close(place) => place,
        }
    }
}

#[derive(Debug, PartialEq)]
pub struct Term {
    /// As the user wrote it, without the quotes and without the spaces left in the middle of a size or a date.
    pub text: String,
    pub what: Option<What>,
    /// How it is compared, counting what applies to the group it is in.
    pub how: How,
    /// Where the value starts, after the words with `:`.
    start: usize,
    /// Came with a `!` before it, and means the opposite of what it says.
    pub is_not: bool,
    /// A `|` joins it to the previous one, and either of the two is enough.
    pub is_or: bool,
    /// Where it is in the text, counting the `!` and the quotes.
    place: Range<usize>,
}

impl Term {
    /// What comes after the words with `:`, as it was written.
    pub fn raw(&self) -> &str {
        &self.text[self.start..]
    }

    /// The same, already in lowercase and without accents.
    pub fn value(&self) -> String {
        let value = simple(self.raw());
        // So the menu recognizes what it writes itself, however the user wrote it.
        self.same().map_or(value, Same::plain)
    }

    /// What this term's duplicates are equal in. `None` if it does not talk about that, or if it could not be understood.
    pub fn same(&self) -> Option<Same> {
        let is_repeated = matches!(
            self.what,
            Some(What::Repeated | What::Unique | What::Distinct)
        );
        let words = simple(&self.text[..self.start]).replace('-', "");
        let word = words.trim_end_matches(':').rsplit(':').next()?;
        is_repeated.then(|| Same::read(word, &simple(self.raw())))?
    }

    /// Whether the next word is still part of this term, as in `tamanho:> 1 gb`.
    pub(crate) fn goes_on(&self, next: &str) -> bool {
        let is_open = self.text.ends_with([':', '>', '<', '=']) || self.text.ends_with("..");
        match self.what {
            Some(What::Size) => {
                let ends_in_number = self.text.ends_with(|c: char| c.is_ascii_digit());
                is_open || (ends_in_number && terms::is_unit(&simple(next)))
            }
            Some(What::Local(_)) => is_open || self.text.len() == self.start,
            Some(what) if what.compares() => is_open,
            Some(
                What::Inside
                | What::Under
                | What::CopyIn
                | What::CopiesFrom
                | What::CopiesUpTo
                | What::PerGroup
                | What::Count
                | What::Type
                | What::List,
            ) => self.text.len() == self.start,
            Some(What::Extension) => self.text.ends_with([':', ';', ',']),
            Some(What::Repeated | What::Unique | What::Distinct) => self.text.ends_with([';', ',']),
            _ => false,
        }
    }
}

pub(crate) fn simple(text: &str) -> String {
    String::from_utf8_lossy(&folded(text.as_bytes())).into_owned()
}

/// Splits at spaces, at `|` and at groups, except inside quotes. A `|` or a `!` that has nothing on the other side yet does not show up in the result: the user is in the middle of the sentence. Every open group has its end.
pub fn read(text: &str) -> Vec<Piece> {
    read_as(text, How::default())
}

/// The same, with a way of comparing that already applies to the whole text. If it is the regular expression one, the text is a single one, spaces and all.
pub fn read_as(text: &str, how: How) -> Vec<Piece> {
    if how.regex {
        let term = Term {
            text: text.to_owned(),
            what: None,
            how,
            start: 0,
            is_not: false,
            is_or: false,
            place: 0..text.len(),
        };
        let has_term = !text.trim().is_empty();
        return has_term.then_some(Piece::Term(term)).into_iter().collect();
    }
    let mut reader = Reader {
        text,
        base: how,
        ..Default::default()
    };
    reader.run();
    reader.out
}

/// The terms of a text that has no group at all.
#[cfg(test)]
pub(crate) fn terms(text: &str) -> Vec<Term> {
    let terms = read(text).into_iter().map(|piece| match piece {
        Piece::Term(term) => term,
        other => panic!("{text}: {other:?}"),
    });
    terms.collect()
}

/// What remains to be written at the end to close the open groups.
pub(crate) fn missing_ends(text: &str) -> String {
    let mut reader = Reader {
        text,
        ..Default::default()
    };
    reader.read_all();
    let ends = reader
        .open
        .iter()
        .rev()
        .filter_map(|bracket| match bracket {
            Bracket::Angle => Some('>'),
            Bracket::Round => Some(')'),
            Bracket::Letter | Bracket::Child => None,
        });
    ends.collect()
}

#[derive(Clone, Copy, PartialEq)]
enum Bracket {
    Angle,
    Round,
    /// A parenthesis that is part of a name. Remembering it makes its partner one too.
    Letter,
    /// A `contém:` or other kinship, which ends on its own after the first term or the first group.
    Child,
}

#[derive(Default)]
struct Reader<'a> {
    text: &'a str,
    at: usize,
    out: Vec<Piece>,
    open: Vec<Bracket>,
    /// How things are compared outside the groups.
    base: How,
    /// How things are compared inside each of the open groups, not counting the parentheses that are characters.
    ways: Vec<How>,
    /// What is already known about the next piece: the `|`, the `!` and where it started.
    is_or: bool,
    is_not: bool,
    from: Option<usize>,
    /// Where there is a term that only whoever opens the files can answer. Only looked up when a parenthesis appears.
    locals: OnceCell<Vec<usize>>,
}

/// The places in the text, outside quotes, where one of these terms starts.
fn locals(text: &str) -> Vec<usize> {
    let (mut out, mut is_quoted, mut before) = (Vec::new(), false, ' ');
    for (at, letter) in text.char_indices() {
        let is_start = before.is_whitespace() || "(<!|".contains(before);
        if is_start && !is_quoted && terms::is_local(&text[at..]) {
            out.push(at);
        }
        is_quoted ^= letter == '"';
        before = letter;
    }
    out
}

impl Reader<'_> {
    fn run(&mut self) {
        self.read_all();
        let end = self.text.len();
        while let Some(bracket) = self.open.pop() {
            if bracket != Bracket::Letter {
                self.out.push(Piece::Close(end..end));
            }
        }
    }

    fn next(&self) -> Option<char> {
        self.text[self.at..].chars().next()
    }

    fn read_all(&mut self) {
        while let Some(letter) = self.next() {
            match letter {
                _ if letter.is_whitespace() => self.at += letter.len_utf8(),
                '|' => {
                    self.end_children();
                    self.at += 1;
                    self.forget_signs();
                    let last = self.out.last();
                    self.is_or = last.is_some_and(|last| !matches!(last, Piece::Open(_)));
                }
                '!' => {
                    self.from.get_or_insert(self.at);
                    self.is_not = !self.is_not;
                    self.at += 1;
                }
                '<' | '(' if self.starts_group() => self.enter(self.how()),
                '>' if self.open.contains(&Bracket::Angle) => self.leave(Bracket::Angle),
                ')' if self.is_in_round() => self.leave(Bracket::Round),
                _ => self.term(),
            }
        }
    }

    /// Whether a `)` here closes a group.
    fn is_in_round(&self) -> bool {
        let mut open = self.open.iter().rev();
        open.find(|bracket| **bracket != Bracket::Child) == Some(&Bracket::Round)
    }

    /// Closes the `contém:`s that already have something to ask for, or that no longer will.
    fn end_children(&mut self) {
        let last = |open: &[Bracket]| open.iter().rposition(|b| *b != Bracket::Letter);
        while let Some(at) = last(&self.open).filter(|at| self.open[*at] == Bracket::Child) {
            self.open.truncate(at);
            self.ways.pop();
            self.out.push(Piece::Close(self.at..self.at));
        }
    }

    /// How things are compared in the group the read is in.
    fn how(&self) -> How {
        self.ways.last().copied().unwrap_or(self.base)
    }

    fn starts_group(&self) -> bool {
        let is_bracket = match self.next() {
            Some('<') => true,
            Some('(') => self.is_group(),
            _ => false,
        };
        is_bracket && self.ways.len() < MAX_DEPTH
    }

    fn forget_signs(&mut self) {
        (self.is_or, self.is_not, self.from) = (false, false, None);
    }

    /// Opens the group that starts here. `how` applies to everything in it.
    fn enter(&mut self, how: How) {
        let start = self.from.unwrap_or(self.at);
        let is_angle = self.next() == Some('<');
        self.at += 1;
        self.ways.push(how);
        self.out.push(Piece::Open(Open {
            is_not: self.is_not,
            is_or: self.is_or,
            kin: None,
            place: start..self.at,
        }));
        self.open.push(if is_angle {
            Bracket::Angle
        } else {
            Bracket::Round
        });
        self.forget_signs();
    }

    fn leave(&mut self, bracket: Bracket) {
        while let Some(last) = self.open.pop().filter(|last| *last != bracket) {
            // A parenthesis that did not close ends along with the outer group.
            if last != Bracket::Letter {
                self.out.push(Piece::Close(self.at..self.at));
                self.ways.pop();
            }
        }
        self.ways.pop();
        self.out.push(Piece::Close(self.at..self.at + 1));
        self.at += 1;
        self.end_children();
        self.forget_signs();
    }

    /// Whether the parenthesis that starts here joins terms, instead of being part of a name.
    fn is_group(&self) -> bool {
        let rest = &self.text[self.at + 1..];
        let (mut depth, mut is_quoted) = (1, false);
        let (mut has_option, mut has_words, mut end) = (false, false, None);
        for (at, letter) in rest.char_indices() {
            match letter {
                '"' => is_quoted = !is_quoted,
                _ if is_quoted => {}
                '(' => depth += 1,
                ')' => depth -= 1,
                '|' => has_option = true,
                _ => has_words |= letter.is_whitespace(),
            }
            if depth == 0 {
                end = Some(at + 1);
                break;
            }
        }
        // No name has the `:` of a `conteúdo:`, so the parentheses around one are not part of a name.
        let locals = self.locals.get_or_init(|| locals(self.text));
        let next = locals.partition_point(|at| *at <= self.at);
        let until = self.at + 1 + end.unwrap_or(rest.len());
        if locals.get(next).is_some_and(|at| *at < until) {
            return true;
        }
        // Still without the end, only the `|` says it is a group.
        let Some(end) = end else {
            return has_option;
        };
        let after = &rest[end..];
        let is_apart = after
            .chars()
            .next()
            .is_none_or(|c| c.is_whitespace() || matches!(c, '|' | '>' | ')'));
        let has_sign = self.is_not || self.is_or || after.trim_start().starts_with('|');
        is_apart && (has_option || (has_words && has_sign))
    }

    fn term(&mut self) {
        let start = self.from.unwrap_or(self.at);
        let head = terms::head(&self.text[self.at..], self.how());
        let words = self.text[self.at..self.at + head.len].to_owned();
        self.at += head.len;
        self.rest(start, words, head);
    }

    /// What comes after the words with `:`. They may not be in the text, when it is a kinship one that puts them there.
    fn rest(&mut self, start: usize, words: String, head: Head) {
        let kin = match head.what {
            Some(What::Kin(kin)) => Some(kin),
            // They expect a path. Before a group, what comes is what the folder has to be like.
            Some(What::Inside) if self.starts_group() => Some(Kin::Parent),
            Some(What::Under) if self.starts_group() => Some(Kin::Ancestor),
            _ => None,
        };
        if let Some(kin) = kin
            && self.ways.len() < MAX_DEPTH
        {
            self.ways.push(head.how.inside());
            self.open.push(Bracket::Child);
            self.out.push(Piece::Open(Open {
                is_not: self.is_not,
                is_or: self.is_or,
                kin: Some((kin, head.how)),
                place: start..self.at,
            }));
            self.forget_signs();
            if !head.then.is_empty() {
                let (start, mut words) = (self.at, head.then);
                let mut next = terms::head(&words, self.how());
                if matches!(next.what, None | Some(What::Files | What::Folders)) {
                    // These may still come along with others, as in `childfile:tamanho:0`.
                    let more = terms::head(&self.text[self.at..], next.how);
                    words += &self.text[self.at..self.at + more.len];
                    self.at += more.len;
                    next = Head {
                        what: more.what.or(next.what),
                        len: words.len(),
                        ..more
                    };
                }
                self.rest(start, words, next);
            }
            return;
        }
        let is_whole_group = matches!(head.what, None | Some(What::Files | What::Folders));
        if head.len > 0 && is_whole_group && !head.how.regex && self.starts_group() {
            // The words before a group apply to everything in it.
            self.from = Some(start);
            return self.enter(head.how);
        }
        let mut term = Term {
            text: words,
            what: head.what,
            how: head.how,
            start: head.len,
            is_not: self.is_not,
            is_or: self.is_or,
            place: start..start,
        };
        self.forget_signs();
        self.word(&mut term);
        loop {
            let rest = &self.text[self.at..];
            let next = rest.trim_start();
            let bare = next.trim_start_matches(['<', '>', '=']);
            let signs = next.len() - bare.len();
            let is_end = |c: char| c.is_whitespace() || "|\"<>)!".contains(c);
            let len = signs + bare.find(is_end).unwrap_or(bare.len());
            let compares = term.what.is_some_and(What::compares);
            let is_quoted = matches!(term.what, Some(What::Local(_))) && next.starts_with('"');
            let is_over = len == 0 && !is_quoted;
            if is_over || (signs > 0 && !compares) || !term.goes_on(&next[..len]) {
                break;
            }
            self.at += rest.len() - next.len();
            self.word(&mut term);
        }
        term.place.end = self.at;
        // Quotes with nothing inside ask for nothing.
        if !term.text.is_empty() {
            self.out.push(Piece::Term(term));
        }
        self.end_children();
    }

    /// Reads up to where the word ends. The first character is always part of it.
    fn word(&mut self, term: &mut Term) {
        if term.how.regex && term.what.is_none_or(What::takes_regex) {
            return self.expression(term);
        }
        let start = self.at;
        while let Some(letter) = self.next() {
            // In `tamanho:>1gb` it compares, and closes no group.
            let is_sign = term.what.is_some_and(What::compares)
                && term.text.ends_with([':', '<', '>', '=', '!', ';']);
            match letter {
                '"' => {
                    let rest = &self.text[self.at + 1..];
                    let len = rest.find('"');
                    term.text.push_str(&rest[..len.unwrap_or(rest.len())]);
                    self.at += 1 + len.map_or(rest.len(), |len| len + 1);
                    continue;
                }
                '(' => self.open.push(Bracket::Letter),
                ')' if self.open.last() == Some(&Bracket::Letter) => _ = self.open.pop(),
                _ if self.at == start && term.text.is_empty() => {}
                '|' => break,
                '<' | '>' if is_sign => {}
                '<' => break,
                '>' if self.open.contains(&Bracket::Angle) => break,
                ')' if self.is_in_round() => break,
                _ if letter.is_whitespace() => break,
                _ => {}
            }
            term.text.push(letter);
            self.at += letter.len_utf8();
        }
    }

    /// Reads a regular expression, which goes up to the next space. The `|` and the parentheses belong to it, and only the sign that closes an outer group ends it before that.
    fn expression(&mut self, term: &mut Term) {
        let (mut round, mut angle) = (0, 0);
        let (mut is_quoted, mut is_escaped) = (false, false);
        while let Some(letter) = self.next() {
            let is_sign = !is_quoted && !is_escaped;
            match letter {
                '"' => {
                    is_quoted = !is_quoted;
                    self.at += 1;
                    continue;
                }
                _ if letter.is_whitespace() && !is_quoted => break,
                '(' if is_sign => round += 1,
                ')' if is_sign && round > 0 => round -= 1,
                ')' if is_sign && self.is_in_round() => break,
                '<' if is_sign => angle += 1,
                '>' if is_sign && angle > 0 => angle -= 1,
                '>' if is_sign && self.open.contains(&Bracket::Angle) => break,
                _ => {}
            }
            is_escaped = letter == '\\' && !is_escaped;
            term.text.push(letter);
            self.at += letter.len_utf8();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pieces as they would be written in the simplest way, with everything separated by spaces.
    fn plain(text: &str) -> String {
        let show = |piece: Piece| {
            let sign = |is_or, is_not| {
                let (or, not) = (if is_or { "| " } else { "" }, if is_not { "!" } else { "" });
                format!("{or}{not}")
            };
            match piece {
                Piece::Term(t) => format!("{}{}", sign(t.is_or, t.is_not), t.text),
                Piece::Open(o) => {
                    let child = if o.kin.is_some() { "contém:" } else { "" };
                    format!("{}{child}<", sign(o.is_or, o.is_not))
                }
                Piece::Close(_) => ">".to_owned(),
            }
        };
        read(text)
            .into_iter()
            .map(show)
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn groups_with_any_spacing() {
        for (text, wanted) in [
            ("<a b>|c", "< a b > | c"),
            ("< a b > | c", "< a b > | c"),
            ("a <b|c>d", "a < b | c > d"),
            ("!<a b>", "!< a b >"),
            ("a|!<b c>", "a | !< b c >"),
            ("<a <b|c>>|d", "< a < b | c > > | d"),
            ("<\"a > b\" c>", "< a > b c >"),
            ("<tamanho:>1gb>", "< tamanho:>1gb >"),
            ("<tamanho:<1gb|a>", "< tamanho:<1gb | a >"),
            ("<tamanho: > 1 gb>", "< tamanho:>1gb >"),
            ("tamanho:<1gb <a|b>", "tamanho:<1gb < a | b >"),
            ("<data:>=2024>", "< data:>=2024 >"),
            // The user has not finished typing yet.
            ("<a b", "< a b >"),
            ("<a |> b", "< a > b"),
            ("<|a> !", "< a >"),
            ("<a !> b", "< a > b"),
            ("<<a", "< < a > >"),
            ("<>", "< >"),
            // Without an open group it is a character, which no name has.
            ("a>", "a>"),
            ("> a", "> a"),
        ] {
            assert_eq!(plain(text), wanted, "{text}");
        }
    }

    #[test]
    fn parentheses_are_a_group_only_when_they_cannot_be_a_name() {
        for (text, wanted) in [
            ("foto (praia|neve)", "foto < praia | neve >"),
            ("(a b)|c", "< a b > | c"),
            ("c | (a b)", "c | < a b >"),
            ("!(a b)", "!< a b >"),
            ("((a|b) c)|d", "< < a | b > c > | d"),
            ("<a (b|c)>", "< a < b | c > >"),
            ("<a (b|c> d", "< a < b | c > > d"),
            ("(a|b", "< a | b >"),
            // Here they belong to the name.
            ("foto (1).jpg", "foto (1).jpg"),
            ("foto (1)", "foto (1)"),
            ("foto !(1)", "foto !(1)"),
            ("(1)|(2)", "(1) | (2)"),
            ("foto (1).jpg|foto (2).jpg", "foto (1).jpg | foto (2).jpg"),
            (
                "contrato (versão final).docx",
                "contrato (versão final).docx",
            ),
            ("contrato (versão final)", "contrato (versão final)"),
            ("a(b|c)", "a(b | c)"),
            ("(a", "(a"),
            ("a)", "a)"),
            ("(\"a|b\")", "(a|b)"),
            ("(foto (1)|b)", "< foto (1) | b >"),
            ("<foto (1> b", "< foto (1 > b"),
        ] {
            assert_eq!(plain(text), wanted, "{text}");
        }
    }

    #[test]
    fn adjoining_quotes_are_the_same_term() {
        for (text, wanted) in [
            ("c:\\\"program files\"\\git", "c:\\program files\\git"),
            ("\"a b\"c", "a bc"),
            ("a \"\" b", "a b"),
            ("a\"b|c\"|d", "ab|c | d"),
            ("\"nota fis", "nota fis"),
        ] {
            assert_eq!(plain(text), wanted, "{text}");
        }
    }

    #[test]
    fn expression_goes_up_to_the_space() {
        for (text, wanted) in [
            ("regex:^a$|^b$ c", "regex:^a$|^b$ | c".replace(" | c", " c")),
            ("regex:(a|b)(c) d|e", "regex:(a|b)(c) d | e".into()),
            ("<regex:a|b>|c", "< regex:a|b > | c".into()),
            ("<regex:(?<x>a)>", "< regex:(?<x>a) >".into()),
            (r"<regex:a\>b>", r"< regex:a\>b >".into()),
            ("(regex:(a|b)|x)|c", "< regex:(a|b)|x > | c".into()),
            ("regex:\"a b\"c d", "regex:a bc d".into()),
            ("!regex:!a", "!regex:!a".into()),
            ("arquivo:regex:a|b", "arquivo:regex:a|b".into()),
            // With nothing attached to it, the word still waits for what comes after.
            ("regex: a|b", "regex: a | b".into()),
        ] {
            assert_eq!(plain(text), wanted, "{text}");
        }
    }

    #[test]
    fn words_stack_and_apply_to_the_group() {
        let read = |text: &str| -> Vec<(String, How)> {
            let pieces = read(text).into_iter();
            let terms = pieces.filter_map(|piece| match piece {
                Piece::Term(term) => Some((term.raw().to_owned(), term.how)),
                _ => None,
            });
            terms.collect()
        };
        let plain = How::default();
        let file = How {
            only_folders: Some(false),
            ..plain
        };
        let both = How {
            regex: true,
            ..file
        };
        let one = |text: &str, how| (text.to_owned(), how);
        assert_eq!(read("arquivo:regex:A b"), [one("A", both), one("b", plain)]);
        assert_eq!(read("RegEx:file:A"), [one("A", both)]);
        assert_eq!(
            read("file:<a regex:b <c>> d"),
            [
                one("a", file),
                one("b", both),
                one("c", file),
                one("d", plain)
            ]
        );
        assert_eq!(read("file:(a|b)"), [one("a", file), one("b", file)]);
        assert_eq!(read("file:(a) b"), [one("(a)", file), one("b", plain)]);
        assert_eq!(read("file:size:>1"), [one(">1", file)]);
        assert_eq!(read("regex:noregex:a"), [one("a", plain)]);
        let pieces = super::read("a !file:<b>");
        let Piece::Open(open) = &pieces[1] else {
            panic!("{pieces:?}");
        };
        assert!(open.is_not);
        assert_eq!(open.place, 2..9);
    }

    #[test]
    fn unknown_word_does_not_become_a_name() {
        let what = |text: &str| terms(text)[0].what;
        for text in ["tamnho:>1gb", "http://a", "foo:", "a1:b"] {
            assert_eq!(what(text), Some(What::Unknown), "{text}");
        }
        for text in ["c:", r"c:\a", r"src\a:b", "\"foo:b\"", "é", ":a"] {
            assert_eq!(what(text), None, "{text}");
        }
        assert_eq!(what("Tama-nho:1"), Some(What::Size));
    }

    /// Any text gets read to the end, with each group closed once and each piece in its place.
    #[test]
    fn contains_takes_the_first_term_or_group() {
        for (text, wanted) in [
            ("contém:a b", "contém:< a > b"),
            ("child: a b", "contém:< a > b"),
            ("child:<a b> c", "contém:< < a b > > c"),
            ("child:!<a|b>|c", "contém:< !< a | b > > | c"),
            ("a|!child:!\"x y\"z", "a | !contém:< !x yz >"),
            ("child:child:a b", "contém:< contém:< a > > b"),
            ("child:tamanho:<1gb b", "contém:< tamanho:<1gb > b"),
            ("child:arquivo:<a b> c", "contém:< < a b > > c"),
            ("child:(a|b) c", "contém:< < a | b > > c"),
            ("child:foto (1) b", "contém:< foto > (1) b"),
            ("child:(1 b", "contém:< (1 > b"),
            ("<child:a>|b", "< contém:< a > > | b"),
            ("(child:a|b)|c", "< contém:< a > | b > | c"),
            ("childsize:<1gb b", "contém:< size:<1gb > b"),
            ("child-size:> 1 gb b", "contém:< size:>1gb > b"),
            ("pai-data:hoje|a", "contém:< data:hoje > | a"),
            ("!siblingfile:a b", "!contém:< file:a > b"),
            ("child-file:<a b> c", "contém:< < a b > > c"),
            ("childfile:tamanho:0 b", "contém:< file:tamanho:0 > b"),
            ("ancestorchildfile:a b", "contém:< contém:< file:a > > b"),
            ("parent:<a|b> c", "contém:< < a | b > > c"),
            ("ancestor:(a|b) c", "contém:< < a | b > > c"),
            ("parent:a b", "parent:a b"),
            ("dentro: c:\\a b", "dentro:c:\\a b"),
            ("dupe-from: c:\\a b", "dupe-from:c:\\a b"),
            // Still without anything to ask for.
            ("child:", "contém:< >"),
            ("childsize:", "contém:< size: >"),
            ("childsize: > a", "contém:< size:>a >"),
            ("child:|a", "contém:< > | a"),
            ("<child:> a", "< contém:< > > a"),
            ("(child:|b)|c", "< contém:< > | b > | c"),
        ] {
            assert_eq!(plain(text), wanted, "{text}");
        }
        let read = read("case:raiz:contém:a b");
        let Piece::Open(open) = &read[0] else {
            panic!("{read:?}");
        };
        let how = open.kin.unwrap().1;
        assert!(how.is_root && how.case);
        assert_eq!(open.place, 0.."case:raiz:contém:".len());
        let hows = read.iter().filter_map(|piece| match piece {
            Piece::Term(term) => Some((term.how.is_root, term.how.case)),
            _ => None,
        });
        assert_eq!(hows.collect::<Vec<_>>(), [(false, true), (false, false)]);
    }

    #[test]
    fn every_text_has_a_reading() {
        let letters = ['a', ' ', '|', '!', '<', '>', '(', ')', '"', ':', 'é'];
        let mut texts = vec![String::new()];
        for _ in 0..5 {
            let longer = texts
                .iter()
                .flat_map(|t| letters.map(|l| format!("{t}{l}")));
            texts = longer.collect();
        }
        texts.push("<".repeat(5000));
        texts.push("(".repeat(5000) + "|");
        texts.push("tamanho:".to_owned() + &"<".repeat(5000));
        texts.push("child:".repeat(5000));
        texts.push("child:<".repeat(5000));
        texts.push("child".repeat(5000) + ":a");
        texts.push("ancestorchild:parentsibling:".repeat(3000));
        for text in texts {
            let (mut depth, mut end) = (0, 0);
            for piece in read(&text) {
                match &piece {
                    Piece::Open(_) => depth += 1,
                    Piece::Close(_) => depth -= 1,
                    Piece::Term(term) => assert!(!term.text.is_empty(), "{text}"),
                }
                let place = piece.place();
                assert!((0..=MAX_DEPTH as i32).contains(&depth), "{text}");
                assert!(place.start >= end && place.end <= text.len(), "{text}");
                assert!(text.is_char_boundary(place.start) && text.is_char_boundary(place.end));
                end = place.end;
            }
            assert_eq!(depth, 0, "{text}");
        }
    }
}
