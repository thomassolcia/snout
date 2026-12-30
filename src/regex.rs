//! Regular expressions, and everything else a plain text search does not solve.
//!
//! The service runs as SYSTEM and serves any user, so a malicious expression cannot be allowed to tie it up. Common libraries try one path at a time and backtrack, and `(a+)+b` takes years on a forty-letter name. Here all paths are walked at the same time: each character is read once, and what is kept is the set of places in the expression one could be in. Each new set is computed once and remembered, with a memory cap, and for the following characters a lookup is enough.
//!
//! The price is having no backreference (`\1`) and no lookaround (`(?=`, `(?<=`), which do not fit this way of searching.

use crate::fold::{Form, decode};
use crate::slash;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Size of the expression after the repetitions are expanded: `(abc){100}` takes 300 places.
const MAX_STEPS: usize = 1000;
/// Character ranges in all the `[...]` together.
const MAX_RANGES: usize = 1000;
const MAX_DEPTH: usize = 50;
const MAX_REPEAT: u32 = 1000;
/// How much each thread keeps of already computed sets, in bytes. Past that, it forgets them all and starts over.
const MAX_MEMORY: usize = 128 << 10;
/// Places visited to compute sets, across all threads. An ordinary expression spends a few thousand on the whole list. Only one that invents a new set at every character gets here.
const MAX_WORK: u64 = 100_000_000;
/// Characters read to find the stretches to highlight in one row.
const MAX_MARKING: usize = 1 << 18;

/// What a character is to `\w`, `\s` and `\b`. Every character is exactly one of these things.
const LETTER: u8 = 1;
const UNDER: u8 = 2;
const SPACE: u8 = 4;
const SLASH: u8 = 8;
const OTHER: u8 = 16;
const KINDS: [u8; 5] = [LETTER, UNDER, SPACE, SLASH, OTHER];
const ANY: u8 = 31;
const WORD: u8 = LETTER | UNDER;

fn kind_of(code: u32) -> u8 {
    match char::from_u32(code) {
        Some('_') => UNDER,
        Some(slash::SLASH) => SLASH,
        Some(c) if c.is_alphanumeric() => LETTER,
        Some(c) if c.is_whitespace() => SPACE,
        _ => OTHER,
    }
}

/// Whether it is a letter or a number, which are what make up a word.
pub fn is_letter(letter: char) -> bool {
    kind_of(letter as u32) == LETTER
}

/// A condition about the place between two characters, which consumes none.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Look {
    Start,
    End,
    /// `\b` and `\B`.
    Edge(bool),
    /// Before and after a word. `_` separates words, as in Everything: `index` is one in `foo_index.js`.
    WordStart,
    WordEnd,
    /// The start of the path or of one of its parts.
    PartStart,
}

impl Look {
    /// `None` is the start or the end of the text.
    fn holds(self, before: Option<u8>, after: Option<u8>) -> bool {
        let is = |kind: Option<u8>, wanted: u8| kind.is_some_and(|kind| kind & wanted != 0);
        match self {
            Self::Start => before.is_none(),
            Self::End => after.is_none(),
            Self::Edge(wanted) => (is(before, WORD) != is(after, WORD)) == wanted,
            Self::WordStart => !is(before, LETTER),
            Self::WordEnd => !is(after, LETTER),
            Self::PartStart => before.is_none_or(|kind| kind == SLASH),
        }
    }
}

/// A set of characters.
#[derive(Clone, Debug, Default, PartialEq)]
struct Set {
    /// With both ends included.
    ranges: Vec<(u32, u32)>,
    kinds: u8,
    is_not: bool,
}

impl Set {
    fn of_kinds(kinds: u8) -> Self {
        Self {
            kinds,
            ..Self::default()
        }
    }

    /// Merges the ranges that touch.
    fn tidy(&mut self) {
        self.ranges.sort_unstable();
        let mut out: Vec<(u32, u32)> = Vec::new();
        for (first, last) in self.ranges.drain(..) {
            match out.last_mut() {
                Some(before) if first <= before.1.saturating_add(1) => {
                    before.1 = before.1.max(last)
                }
                _ => out.push((first, last)),
            }
        }
        self.ranges = out;
    }

    fn has(&self, code: u32, kind: u8) -> bool {
        let at = self.ranges.partition_point(|r| r.1 < code);
        let is_in = self.ranges.get(at).is_some_and(|r| r.0 <= code);
        (is_in || self.kinds & kind != 0) != self.is_not
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Node {
    One(Set),
    Look(Look),
    /// One after another. Empty matches nothing.
    All(Vec<Node>),
    /// The first one that fits.
    Any(Vec<Node>),
    Repeat {
        node: Box<Node>,
        least: u32,
        most: Option<u32>,
        /// Prefers to stop early. Only changes the highlighted stretch.
        is_lazy: bool,
    },
}

/// Reads a written expression.
struct Parser {
    text: Vec<char>,
    at: usize,
    form: Form,
    depth: usize,
    /// Some requested character only exists in a path.
    is_path: bool,
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.text.get(self.at).copied()
    }

    fn eat(&mut self, letter: char) -> bool {
        let is_here = self.peek() == Some(letter);
        self.at += is_here as usize;
        is_here
    }

    fn eat_all(&mut self, text: &str) -> bool {
        let rest = &self.text[self.at..];
        let is_here = text
            .chars()
            .enumerate()
            .all(|(i, c)| rest.get(i) == Some(&c));
        if is_here {
            self.at += text.chars().count();
        }
        is_here
    }

    fn any(&mut self) -> Option<Node> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return None;
        }
        let mut options = vec![self.all()?];
        while self.eat('|') {
            options.push(self.all()?);
        }
        self.depth -= 1;
        Some(if options.len() == 1 {
            options.pop()?
        } else {
            Node::Any(options)
        })
    }

    fn all(&mut self) -> Option<Node> {
        let mut list = Vec::new();
        while self.peek().is_some_and(|c| c != '|' && c != ')') {
            let node = self.atom()?;
            list.push(self.repeated(node)?);
        }
        Some(Node::All(list))
    }

    fn repeated(&mut self, node: Node) -> Option<Node> {
        let Some((least, most)) = self.count()? else {
            return Some(node);
        };
        let is_lazy = self.eat('?');
        // `a**` and `a++` mean nothing here.
        if self.count()?.is_some() {
            return None;
        }
        Some(Node::Repeat {
            node: Box::new(node),
            least,
            most,
            is_lazy,
        })
    }

    /// How many times, if there is a repetition here.
    #[allow(clippy::type_complexity)]
    fn count(&mut self) -> Option<Option<(u32, Option<u32>)>> {
        let found = match self.peek() {
            Some('*') => (0, None),
            Some('+') => (1, None),
            Some('?') => (0, Some(1)),
            Some('{') => {
                let start = self.at;
                self.at += 1;
                let Some(limits) = self.braces() else {
                    // A brace that counts nothing is just a character.
                    self.at = start;
                    return Some(None);
                };
                let is_right = limits.0 <= MAX_REPEAT
                    && limits.1.is_none_or(|m| limits.0 <= m && m <= MAX_REPEAT);
                return is_right.then_some(Some(limits));
            }
            _ => return Some(None),
        };
        self.at += 1;
        Some(Some(found))
    }

    fn braces(&mut self) -> Option<(u32, Option<u32>)> {
        let least = self.number()?;
        let most = if self.eat(',') {
            if self.peek() == Some('}') {
                None
            } else {
                Some(self.number()?)
            }
        } else {
            Some(least)
        };
        self.eat('}').then_some((least, most))
    }

    fn number(&mut self) -> Option<u32> {
        let start = self.at;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.at += 1;
        }
        let digits: String = self.text[start..self.at].iter().collect();
        // A number that does not fit is too big anyway.
        (!digits.is_empty()).then(|| digits.parse().unwrap_or(u32::MAX))
    }

    fn atom(&mut self) -> Option<Node> {
        let letter = self.peek()?;
        self.at += 1;
        match letter {
            '(' => {
                if self.eat('?') && !self.eat(':') {
                    let is_named = self.eat_all("P<") || self.eat('<');
                    if !is_named || matches!(self.peek(), Some('=' | '!')) {
                        return None;
                    }
                    while self.peek()? != '>' {
                        self.at += 1;
                    }
                    self.at += 1;
                }
                let node = self.any()?;
                self.eat(')').then_some(node)
            }
            '[' => self.set().map(Node::One),
            '.' => Some(Node::One(Set::of_kinds(ANY))),
            '^' => Some(Node::Look(Look::Start)),
            '$' => Some(Node::Look(Look::End)),
            '*' | '+' | '?' | ')' => None,
            '\\' => match self.peek()? {
                'b' | 'B' => {
                    self.at += 1;
                    let is_edge = self.text[self.at - 1] == 'b';
                    Some(Node::Look(Look::Edge(is_edge)))
                }
                'A' | 'z' | 'Z' => {
                    self.at += 1;
                    let is_start = self.text[self.at - 1] == 'A';
                    Some(Node::Look(if is_start { Look::Start } else { Look::End }))
                }
                _ => match self.escape()? {
                    Escape::Set(set) => Some(Node::One(set)),
                    Escape::Letter(code) => Some(self.letter(code)),
                },
            },
            _ => Some(self.letter(letter as u32)),
        }
    }

    fn letter(&mut self, code: u32) -> Node {
        self.is_path |= is_of_path(code);
        letter(code, self.form)
    }

    /// What comes after a `\`, inside or outside brackets.
    fn escape(&mut self) -> Option<Escape> {
        let letter = self.peek()?;
        self.at += 1;
        let set = |kinds| Some(Escape::Set(Set::of_kinds(kinds)));
        let digits = |is_not| {
            let ranges = vec![('0' as u32, '9' as u32)];
            Some(Escape::Set(Set {
                ranges,
                kinds: 0,
                is_not,
            }))
        };
        let code = match letter {
            'd' => return digits(false),
            'D' => return digits(true),
            'w' => return set(WORD),
            'W' => return set(ANY & !WORD),
            's' => return set(SPACE),
            'S' => return set(ANY & !SPACE),
            't' => 9,
            'n' => 10,
            'v' => 11,
            'f' => 12,
            'r' => 13,
            'e' => 27,
            '0' => 0,
            'x' | 'u' => {
                let is_long = letter == 'x' && self.eat('{');
                let start = self.at;
                let most = match (is_long, letter) {
                    (true, _) => 6,
                    (_, 'x') => 2,
                    _ => 4,
                };
                while self.at - start < most && self.peek().is_some_and(|c| c.is_ascii_hexdigit()) {
                    self.at += 1;
                }
                let len = self.at - start;
                if len == 0 || (is_long && !self.eat('}')) || (!is_long && len < most) {
                    return None;
                }
                let digits: String = self.text[start..start + len].iter().collect();
                u32::from_str_radix(&digits, 16).ok()?
            }
            _ if letter.is_alphanumeric() => return None,
            _ => letter as u32,
        };
        Some(Escape::Letter(code))
    }

    /// What is between brackets. The `[` has already been read.
    fn set(&mut self) -> Option<Set> {
        let mut out = Set {
            is_not: self.eat('^'),
            ..Set::default()
        };
        let mut is_first = true;
        loop {
            let letter = self.peek()?;
            if letter == ']' && !is_first {
                self.at += 1;
                break;
            }
            is_first = false;
            if letter == '['
                && let Some(named) = self.named_set()
            {
                add(&mut out, named?);
                continue;
            }
            let first = match self.one_of_set()? {
                Escape::Letter(code) => code,
                Escape::Set(set) => {
                    add(&mut out, set);
                    continue;
                }
            };
            let is_range = self.peek() == Some('-')
                && self.text.get(self.at + 1).is_some_and(|next| *next != ']');
            let last = if is_range {
                self.at += 1;
                match self.one_of_set()? {
                    Escape::Letter(code) if code >= first => code,
                    _ => return None,
                }
            } else {
                first
            };
            let has_slash = slash::SIGNS
                .iter()
                .any(|c| (first..=last).contains(&(*c as u32)));
            // A `[^\\]` says precisely that it does not want to go from one folder to another.
            self.is_path |= has_slash && first == last && !out.is_not;
            out.ranges.push((first, last));
            out.ranges.extend(images(first, last, self.form));
        }
        out.tidy();
        Some(out)
    }

    fn one_of_set(&mut self) -> Option<Escape> {
        let letter = self.peek()?;
        self.at += 1;
        if letter != '\\' {
            return Some(Escape::Letter(letter as u32));
        }
        if self.eat('b') {
            return Some(Escape::Letter(8));
        }
        self.escape()
    }

    /// `[:alpha:]` and the others. The outer `None` means the bracket is just a character.
    fn named_set(&mut self) -> Option<Option<Set>> {
        let rest: String = self.text[self.at..].iter().take(14).collect();
        let inside = rest.strip_prefix("[:")?;
        let (name, _) = inside.split_once(":]")?;
        self.at += name.len() + 4;
        let of = |ranges: &[(char, char)]| Set {
            ranges: ranges.iter().map(|r| (r.0 as u32, r.1 as u32)).collect(),
            ..Set::default()
        };
        Some(Some(match name {
            "alnum" => Set::of_kinds(LETTER),
            // The letters outside ASCII come in through the ranges they are in.
            "alpha" => of(&[('a', 'z'), ('A', 'Z'), ('\u{AA}', '\u{10FFFF}')]),
            "lower" => of(&[('a', 'z')]),
            "upper" if self.form.keeps_case() => of(&[('A', 'Z')]),
            "upper" => of(&[('a', 'z')]),
            "digit" => of(&[('0', '9')]),
            "xdigit" => of(&[('0', '9'), ('a', 'f'), ('A', 'F')]),
            "punct" => of(&[('!', '/'), (':', '@'), ('[', '`'), ('{', '~')]),
            "space" => Set::of_kinds(SPACE),
            "word" => Set::of_kinds(WORD),
            _ => return Some(None),
        }))
    }
}

enum Escape {
    Letter(u32),
    Set(Set),
}

/// Only the disk part and the separator exist in a path and not in a name.
fn is_of_path(code: u32) -> bool {
    slash::SIGNS.iter().any(|sign| code == *sign as u32)
}

fn letter(code: u32, form: Form) -> Node {
    match form.code(code) {
        Some(code) => Node::One(Set {
            ranges: vec![(code, code)],
            ..Set::default()
        }),
        // A lone accent, which disappears in the comparable form.
        None => Node::All(Vec::new()),
    }
}

/// Adds `more` to a set that is still being read.
fn add(set: &mut Set, more: Set) {
    set.kinds |= more.kinds;
    if !more.is_not {
        return set.ranges.extend(more.ranges);
    }
    // Only `\D` gets here, and the opposite of one range is the two that are left over.
    let mut next = 0;
    for (first, last) in more.ranges {
        if first > next {
            set.ranges.push((next, first - 1));
        }
        next = last + 1;
    }
    set.ranges.push((next, u32::MAX));
}

/// The characters of a range as they are in the form names are compared in. Beyond this there is hardly any letter with a case or an accent.
fn images(first: u32, last: u32, form: Form) -> Vec<(u32, u32)> {
    const LAST: u32 = 0x1FFF;
    let codes = first..=last.min(LAST);
    let changed = codes.filter_map(|code| form.code(code).filter(|c| *c != code));
    let mut out: Vec<(u32, u32)> = Vec::new();
    for code in changed {
        match out.last_mut() {
            Some(before) if before.1 == code || before.1 + 1 == code => before.1 = code,
            _ => out.push((code, code)),
        }
    }
    out
}

/// What is done at each place of the expression. Unless it says otherwise, the next one is the one below.
#[derive(Clone, Copy, Debug)]
enum Step {
    /// Reads one character of this set.
    One(u16),
    Look(Look),
    /// Both, with preference for the first.
    Split(u16, u16),
    Jump(u16),
    Found,
}

#[derive(Default)]
struct Compiler {
    steps: Vec<Step>,
    sets: Vec<Set>,
    ranges: usize,
}

impl Compiler {
    fn push(&mut self, step: Step) -> Option<usize> {
        let at = self.steps.len();
        self.steps.push(step);
        (at < MAX_STEPS).then_some(at)
    }

    fn node(&mut self, node: &Node) -> Option<()> {
        match node {
            Node::One(set) => {
                let known = self.sets.iter().position(|s| s == set);
                let at = known.unwrap_or_else(|| {
                    self.ranges += set.ranges.len();
                    self.sets.push(set.clone());
                    self.sets.len() - 1
                });
                if self.ranges > MAX_RANGES {
                    return None;
                }
                self.push(Step::One(at as u16))?;
            }
            Node::Look(look) => _ = self.push(Step::Look(*look))?,
            Node::All(list) => list.iter().try_for_each(|node| self.node(node))?,
            Node::Any(list) => {
                let (last, others) = list.split_last()?;
                let mut ends = Vec::new();
                for node in others {
                    let split = self.push(Step::Found)?;
                    self.node(node)?;
                    ends.push(self.push(Step::Found)?);
                    self.steps[split] = Step::Split(split as u16 + 1, self.steps.len() as u16);
                }
                self.node(last)?;
                let end = self.steps.len() as u16;
                ends.into_iter()
                    .for_each(|at| self.steps[at] = Step::Jump(end));
            }
            Node::Repeat {
                node,
                least,
                most,
                is_lazy,
            } => {
                for _ in 0..*least {
                    self.node(node)?;
                }
                let split = |inside: usize, out: usize| {
                    if *is_lazy {
                        Step::Split(out as u16, inside as u16)
                    } else {
                        Step::Split(inside as u16, out as u16)
                    }
                };
                let Some(most) = most else {
                    let start = self.push(Step::Found)?;
                    self.node(node)?;
                    self.push(Step::Jump(start as u16))?;
                    self.steps[start] = split(start + 1, self.steps.len());
                    return Some(());
                };
                let mut splits = Vec::new();
                for _ in *least..*most {
                    splits.push(self.push(Step::Found)?);
                    self.node(node)?;
                }
                let end = self.steps.len();
                splits
                    .into_iter()
                    .for_each(|at| self.steps[at] = split(at + 1, end));
            }
        }
        Some(())
    }
}

/// The characters grouped by what they are to this expression. Two it never tells apart have the same number, so each computed set serves for both.
struct Alphabet {
    ascii: [u16; 128],
    /// Where each range of codes with the same answer in every set starts.
    starts: Vec<u32>,
    /// The number, by range and by character kind.
    numbers: Vec<[u16; KINDS.len()]>,
    /// For each number, the kind and which sets it is in.
    kinds: Vec<u8>,
    members: Vec<Vec<u64>>,
}

impl Alphabet {
    fn new(sets: &[Set]) -> Self {
        let mut starts = vec![0];
        for (first, last) in sets.iter().flat_map(|set| &set.ranges) {
            starts.push(*first);
            starts.push(last.saturating_add(1));
        }
        starts.sort_unstable();
        starts.dedup();
        let mut known: HashMap<(u8, Vec<u64>), u16> = HashMap::new();
        let (mut kinds, mut members) = (Vec::new(), Vec::new());
        let number = |start: &u32| {
            KINDS.map(|kind| {
                let mut bits = vec![0u64; sets.len().div_ceil(64)];
                for (at, set) in sets.iter().enumerate() {
                    bits[at / 64] |= (set.has(*start, kind) as u64) << (at % 64);
                }
                *known
                    .entry((kind, bits))
                    .or_insert_with_key(|(kind, bits)| {
                        kinds.push(*kind);
                        members.push(bits.clone());
                        kinds.len() as u16 - 1
                    })
            })
        };
        let numbers = starts.iter().map(number).collect();
        let mut out = Self {
            ascii: [0; 128],
            starts,
            numbers,
            kinds,
            members,
        };
        out.ascii = std::array::from_fn(|code| out.slow_number(code as u32));
        out
    }

    fn slow_number(&self, code: u32) -> u16 {
        let at = self.starts.partition_point(|s| *s <= code) - 1;
        let kind = kind_of(code);
        let place = KINDS.iter().position(|k| *k == kind);
        self.numbers[at][place.unwrap_or(KINDS.len() - 1)]
    }

    /// The number of the character at `at` and how many bytes it takes up.
    fn read(&self, text: &[u8], at: usize) -> (usize, usize) {
        let byte = text[at];
        if byte < 0x80 {
            return (self.ascii[byte as usize] as usize, 1);
        }
        let (code, len) = decode(text, at);
        (self.slow_number(code) as usize, len)
    }

    fn has(&self, set: u16, number: usize) -> bool {
        self.members[number][set as usize / 64] >> (set % 64) & 1 == 1
    }
}

/// The one that says nothing matches any text.
impl Default for Regex {
    fn default() -> Self {
        Self {
            steps: vec![Step::Found],
            alphabet: Alphabet::new(&[]),
            form: Form::default(),
            is_path: false,
            work: AtomicU64::new(0),
        }
    }
}

pub struct Regex {
    steps: Vec<Step>,
    alphabet: Alphabet,
    form: Form,
    is_path: bool,
    /// Places visited so far, by all threads.
    work: AtomicU64,
}

/// Where a stretch written with wildcards has to start and end.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Edges {
    pub start: Option<Look>,
    pub end: Option<Look>,
}

impl Regex {
    /// `None` when it cannot be understood, or when it is bigger than what is accepted.
    pub fn new(text: &str, form: Form) -> Option<Self> {
        // Since it is the same form for the whole name, it only applies at the start.
        let (text, form) = match text.strip_prefix("(?i)") {
            Some(rest) => (rest, form.with_case(false)),
            None => match text.strip_prefix("(?-i)") {
                Some(rest) => (rest, form.with_case(true)),
                None => (text, form),
            },
        };
        let mut parser = Parser {
            text: text.chars().collect(),
            at: 0,
            form,
            depth: 0,
            is_path: false,
        };
        let node = parser.any()?;
        if parser.at < parser.text.len() {
            return None;
        }
        Self::build(&node, form, parser.is_path)
    }

    /// A stretch in which no character means anything else.
    pub fn literal(text: &str, edges: Edges, form: Form) -> Option<Self> {
        let mut list: Vec<Node> = edges.start.map(Node::Look).into_iter().collect();
        list.extend(text.chars().map(|c| letter(c as u32, form)));
        list.extend(edges.end.map(Node::Look));
        Self::build(&Node::All(list), form, false)
    }

    /// A stretch in which `*` and `?` stay inside a folder and `**` goes from one to another.
    pub fn like(text: &str, edges: Edges, form: Form, is_path: bool) -> Option<Self> {
        let not_slash = || {
            Node::One(Set {
                ranges: vec![(slash::SLASH as u32, slash::SLASH as u32)],
                kinds: 0,
                is_not: true,
            })
        };
        let many = |node| Node::Repeat {
            node: Box::new(node),
            least: 0,
            most: None,
            is_lazy: false,
        };
        let mut list: Vec<Node> = edges.start.map(Node::Look).into_iter().collect();
        let mut letters = text.chars().peekable();
        while let Some(c) = letters.next() {
            list.push(match c {
                '*' if letters.next_if_eq(&'*').is_some() => {
                    while letters.next_if_eq(&'*').is_some() {}
                    many(Node::One(Set::of_kinds(ANY)))
                }
                '*' => many(not_slash()),
                '?' => not_slash(),
                _ => letter(c as u32, form),
            });
        }
        list.extend(edges.end.map(Node::Look));
        Self::build(&Node::All(list), form, is_path)
    }

    fn build(node: &Node, form: Form, is_path: bool) -> Option<Self> {
        let mut compiler = Compiler::default();
        compiler.node(node)?;
        compiler.push(Step::Found)?;
        Some(Self {
            alphabet: Alphabet::new(&compiler.sets),
            steps: compiler.steps,
            form,
            is_path,
            work: AtomicU64::new(0),
        })
    }

    /// How heavy it is, for whoever limits the total of a search.
    pub fn len(&self) -> usize {
        self.steps.len()
    }

    pub fn is_empty(&self) -> bool {
        self.steps.len() == 1
    }

    /// The form the text has to come in.
    pub fn form(&self) -> Form {
        self.form
    }

    /// Talks about a separator or a disk, and no name has that.
    pub fn is_path(&self) -> bool {
        self.is_path
    }

    /// Whether it went past the accepted work, and from then on finds nothing more.
    pub fn is_tired(&self) -> bool {
        self.work.load(Relaxed) > MAX_WORK
    }

    #[cfg(test)]
    pub(crate) fn tire(&self) {
        self.work.store(MAX_WORK + 1, Relaxed);
    }

    /// It can only work out at the start of the text.
    fn is_anchored(&self) -> bool {
        matches!(self.steps[0], Step::Look(Look::Start))
    }

    /// Whether the text, already in its form, matches somewhere.
    pub fn matches(&self, text: &[u8], memory: &mut Memory) -> bool {
        let start = memory.first(self);
        let state = self.run(text, start, memory);
        self.ends(state, memory)
    }

    /// The set reached by reading this text from another, or if one can stop before the end.
    fn run(&self, text: &[u8], mut state: u32, memory: &mut Memory) -> u32 {
        let width = self.alphabet.kinds.len() + 1;
        let mut at = 0;
        while at < text.len() && state < DEAD {
            let (letter, len) = self.alphabet.read(text, at);
            at += len;
            let next = memory.table[state as usize * width + letter];
            state = if next == UNKNOWN {
                memory.step(self, state as usize, Some(letter))
            } else {
                next
            };
        }
        state
    }

    /// Whether the text may end in this set.
    fn ends(&self, state: u32, memory: &mut Memory) -> bool {
        if state >= DEAD {
            return state == FOUND;
        }
        let width = self.alphabet.kinds.len() + 1;
        let next = memory.table[state as usize * width + width - 1];
        let next = if next == UNKNOWN {
            memory.step(self, state as usize, None)
        } else {
            next
        };
        next == FOUND
    }

    /// Where the read stops after this text, to continue from there with others.
    pub fn read(&self, text: &[u8], from: &Place, memory: &mut Memory) -> Place {
        let start = memory.at(self, from);
        let end = self.run(text, start, memory);
        match end {
            FOUND => Place::Found,
            DEAD => Place::Dead,
            _ => Place::At(memory.states[end as usize].clone()),
        }
    }

    /// The same as [`Regex::matches`], with the start of the text already read.
    pub fn matches_from(&self, text: &[u8], from: &Place, memory: &mut Memory) -> bool {
        let start = memory.at(self, from);
        let state = self.run(text, start, memory);
        self.ends(state, memory)
    }
    /// All the places reached from these without reading any character, in order of preference. Says whether one of them is the end.
    fn reach(
        &self,
        from: impl Iterator<Item = u16>,
        (before, after): (Option<u8>, Option<u8>),
        work: &mut Work,
    ) -> bool {
        work.clear(self.steps.len());
        for start in from {
            work.stack.push(start);
            while let Some(at) = work.stack.pop() {
                let (word, bit) = (at as usize / 64, 1u64 << (at % 64));
                if work.seen[word] & bit != 0 {
                    continue;
                }
                work.seen[word] |= bit;
                work.visits += 1;
                match self.steps[at as usize] {
                    Step::One(_) => work.reached.push(at),
                    Step::Look(look) if look.holds(before, after) => work.stack.push(at + 1),
                    Step::Look(_) => {}
                    Step::Split(first, second) => work.stack.extend([second, first]),
                    Step::Jump(to) => work.stack.push(to),
                    Step::Found => return true,
                }
            }
        }
        false
    }

    /// The stretches of the text that match, from first to last and without overlapping.
    pub fn places(&self, text: &[u8]) -> Vec<Range<usize>> {
        let (mut out, mut from, mut left) = (Vec::new(), 0, MAX_MARKING);
        let mut before = None;
        while from <= text.len() {
            let Some(found) = self.find(text, from, before, &mut left) else {
                break;
            };
            // An empty stretch has nothing to highlight, but it is still necessary to move on.
            let end = if found.is_empty() && found.end < text.len() {
                found.end + self.alphabet.read(text, found.end).1
            } else {
                found.end
            };
            if end == from {
                break;
            }
            let mut at = from;
            while at < end {
                let (letter, len) = self.alphabet.read(text, at);
                before = Some(self.alphabet.kinds[letter]);
                at += len;
            }
            from = at;
            if !found.is_empty() {
                out.push(found);
            }
        }
        out
    }

    /// The first stretch from `from`. Among those that start there, the one whoever wrote the expression prefers.
    fn find(
        &self,
        text: &[u8],
        from: usize,
        mut before: Option<u8>,
        left: &mut usize,
    ) -> Option<Range<usize>> {
        let mut work = Work::default();
        // Where one is and where the stretch started, from the preferred ones to the others.
        let mut now: Vec<(u16, usize)> = Vec::new();
        let mut found = None;
        let mut at = from;
        loop {
            *left = left.checked_sub(1)?;
            let letter = (at < text.len()).then(|| self.alphabet.read(text, at));
            let after = letter.map(|(letter, _)| self.alphabet.kinds[letter]);
            if found.is_none() {
                now.push((0, at));
            }
            let mut next: Vec<(u16, usize)> = Vec::new();
            let mut seen = vec![0u64; self.steps.len() / 64 + 1];
            for (step, start) in now.drain(..) {
                let is_end = self.reach(std::iter::once(step), (before, after), &mut work);
                for reached in &work.reached {
                    let (word, bit) = (*reached as usize / 64, 1u64 << (reached % 64));
                    if seen[word] & bit != 0 {
                        continue;
                    }
                    seen[word] |= bit;
                    if let (Step::One(set), Some((letter, _))) =
                        (self.steps[*reached as usize], letter)
                        && self.alphabet.has(set, letter)
                    {
                        next.push((reached + 1, start));
                    }
                }
                if is_end {
                    // The ones that come after are less preferred than this one.
                    found = Some(start..at);
                    break;
                }
            }
            now = next;
            let Some((_, len)) = letter else {
                return found;
            };
            if now.is_empty() && found.is_some() {
                return found;
            }
            before = after;
            at += len;
        }
    }
}

/// A point in the read that is valid for any thread.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Place {
    /// Already matched, and nothing that comes changes that.
    Found,
    /// Cannot match anymore.
    Dead,
    At(Box<[u16]>),
}

impl Place {
    /// Before the first character.
    pub fn start() -> Self {
        Self::At(Box::new(START))
    }

    /// How much it takes up in memory, roughly.
    pub fn size(&self) -> usize {
        match self {
            Self::At(steps) => steps.len() * 2 + 60,
            _ => 60,
        }
    }
}

/// The set every text starts in: the first place of the expression, with no character before.
const START: [u16; 2] = [0, 0];
const UNKNOWN: u32 = u32::MAX;
const FOUND: u32 = u32::MAX - 1;
const DEAD: u32 = u32::MAX - 2;

/// Scratch space for [`Regex::reach`].
#[derive(Default)]
struct Work {
    seen: Vec<u64>,
    stack: Vec<u16>,
    reached: Vec<u16>,
    visits: u64,
}

impl Work {
    fn clear(&mut self, steps: usize) {
        self.seen.clear();
        self.seen.resize(steps / 64 + 1, 0);
        self.stack.clear();
        self.reached.clear();
        self.visits = 0;
    }
}

/// The sets a thread has already computed for an expression. Each one is the list of places one can be in, with the kind of the previous character at its end.
#[derive(Default)]
pub struct Memory {
    known: HashMap<Box<[u16]>, u32>,
    states: Vec<Box<[u16]>>,
    /// For each set, what comes after each character and, at the end, after the end of the text.
    table: Vec<u32>,
    size: usize,
    work: Work,
}

impl Memory {
    /// The set every text starts in. It is always the first to go in.
    fn first(&mut self, regex: &Regex) -> u32 {
        if self.states.is_empty() {
            self.add(regex, &START);
        }
        0
    }

    fn at(&mut self, regex: &Regex, place: &Place) -> u32 {
        match place {
            Place::Found => FOUND,
            Place::Dead => DEAD,
            Place::At(steps) => {
                self.first(regex);
                self.make_room(regex);
                self.add(regex, steps)
            }
        }
    }

    /// Forgets everything if it is already past what may be kept.
    fn make_room(&mut self, regex: &Regex) -> bool {
        let is_full = self.size > MAX_MEMORY;
        if is_full {
            self.known.clear();
            self.states.clear();
            self.table.clear();
            self.size = 0;
            self.first(regex);
        }
        is_full
    }

    fn add(&mut self, regex: &Regex, key: &[u16]) -> u32 {
        if let Some(at) = self.known.get(key) {
            return *at;
        }
        let width = regex.alphabet.kinds.len() + 1;
        self.size += width * size_of::<u32>() + key.len() * 4 + 100;
        // In a large alphabet, creating the row costs more than computing the set.
        regex.work.fetch_add(width as u64 / 8, Relaxed);
        let at = self.states.len() as u32;
        self.known.insert(key.into(), at);
        self.states.push(key.into());
        self.table.resize(self.table.len() + width, UNKNOWN);
        at
    }

    /// What comes after reading this character, or the end, while in this set.
    fn step(&mut self, regex: &Regex, state: usize, letter: Option<usize>) -> u32 {
        if regex.is_tired() {
            return DEAD;
        }
        let alphabet = &regex.alphabet;
        let Some((last, steps)) = self.states[state].split_last() else {
            return DEAD;
        };
        let around = (
            (*last > 0).then_some(*last as u8),
            letter.map(|letter| alphabet.kinds[letter]),
        );
        let is_end = regex.reach(steps.iter().copied(), around, &mut self.work);
        regex.work.fetch_add(self.work.visits, Relaxed);
        let next = if is_end {
            FOUND
        } else if let Some(letter) = letter {
            let reached = self.work.reached.iter();
            let read = reached.filter(|at| match regex.steps[**at as usize] {
                Step::One(set) => alphabet.has(set, letter),
                _ => false,
            });
            let mut key: Vec<u16> = read.map(|at| at + 1).collect();
            if !regex.is_anchored() {
                key.push(0);
            }
            key.sort_unstable();
            key.dedup();
            if key.is_empty() {
                DEAD
            } else {
                key.push(alphabet.kinds[letter] as u16);
                if self.make_room(regex) {
                    return self.add(regex, &key);
                }
                self.add(regex, &key)
            }
        } else {
            DEAD
        };
        let width = alphabet.kinds.len() + 1;
        self.table[state * width + letter.unwrap_or(width - 1)] = next;
        next
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::slash::test::way;

    fn matches(regex: &str, text: &str) -> bool {
        let regex = Regex::new(regex, Form::Exact).unwrap_or_else(|| panic!("{regex}"));
        regex.matches(text.as_bytes(), &mut Memory::default())
    }

    #[test]
    fn known_cases() {
        for (regex, yes, no) in [
            ("abc", &["abc", "xabcx"][..], &["ab", "acb", ""][..]),
            ("^abc$", &["abc"], &["xabc", "abcx"]),
            ("", &["", "a"], &[]),
            ("a|b|cd", &["a", "xb", "cd"], &["c", "d", ""]),
            ("^(a|b)*c$", &["c", "ababc"], &["abxc", "ab"]),
            ("^ab?c+$", &["ac", "abcc"], &["ab", "abbc"]),
            ("^a{2,3}$", &["aa", "aaa"], &["a", "aaaa"]),
            ("^a{2}$", &["aa"], &["a", "aaa"]),
            ("^a{2,}$", &["aa", "aaaaa"], &["a"]),
            ("^(ab){0}c$", &["c"], &["abc"]),
            ("a{b}{,2}", &["a{b}{,2}"], &["aa"]),
            ("^[a-c]+$", &["abcba"], &["abd", ""]),
            ("^[^a-c]$", &["d", "é", "日"], &["a", "dd"]),
            ("^[]a]$", &["]", "a"], &["[", ""]),
            ("^[^]a]$", &["["], &["]", "a"]),
            ("^[a-]$", &["a", "-"], &["b"]),
            (r"^[\d.-]+$", &["1.2-3"], &["a", ""]),
            (r"^[\D]$", &["a", "é"], &["7"]),
            (r"^[^\W_]+$", &["aé7"], &["_", "-"]),
            ("^[[:alpha:]]+$", &["aé"], &["a1", " "]),
            ("^[[:digit:][:space:]x]+$", &["1 x"], &["y"]),
            ("^[[a]$", &["[", "a"], &["]"]),
            (r"^\d{4}-\d{2}$", &["2026-12"], &["202-12", "2026-1"]),
            (r"^\w+$", &["aé_9", "日本"], &["a b", "a-b"]),
            (r"^\W\S\s$", &["-a "], &["aa ", "-  "]),
            (r"\bfoto\b", &["foto", "uma foto.jpg"], &["fotos", "a_foto"]),
            (r"\Boto", &["foto"], &["oto", " oto"]),
            (r"^\Aa\z$", &["a"], &["ab"]),
            (r"^\.\(\[\\$", &[".([\\"], &["a"]),
            (r"^\x41\x{E9}\u65e5$", &["Aé日"], &["A"]),
            ("^.$", &["a", "é", "🎉"], &["", "ab"]),
            ("^(?:a|b)(?<x>c)(?P<y>d)$", &["acd", "bcd"], &["cd"]),
            ("^(|a)$", &["", "a"], &["b"]),
            ("^(a*)*$", &["", "aaa"], &["b"]),
            ("^(a|b*)+c$", &["c", "abbac"], &["d"]),
            ("^a.*?b$", &["ab", "axxb"], &["a"]),
            (
                r"\.(jpe?g|png)$",
                &["x.jpg", "x.jpeg", "x.png"],
                &["x.jpgx"],
            ),
            ("^$", &[""], &["a"]),
            ("a$|^b", &["xa", "bx"], &["ax", "xb"]),
            (r"^img_\d+", &["img_42.jpg"], &["my img_42", "img_x"]),
        ] {
            for text in yes {
                assert!(matches(regex, text), "{regex} in {text}");
            }
            for text in no {
                assert!(!matches(regex, text), "{regex} in {text}");
            }
        }
    }

    #[test]
    fn what_is_not_an_expression() {
        for text in [
            "(",
            ")",
            "(a",
            "a)",
            "[",
            "[a",
            "[]",
            "[b-a]",
            "*",
            "+a",
            "a**",
            "a++",
            "a|*",
            "(?=a)",
            "(?!a)",
            "(?<=a)",
            "(?<!a)",
            "(?i:a)",
            "a(?i)",
            r"(a)\1",
            r"\",
            r"\p{L}",
            r"\q",
            r"\x4",
            r"\x{}",
            "a{3,2}",
            "a{1001}",
            "a{99999999999}",
            "[[:nada:]]",
            "(?<a",
            r"[a-\d]",
        ] {
            assert!(Regex::new(text, Form::Exact).is_none(), "{text}");
        }
        assert!(Regex::new(&"(".repeat(3000), Form::Exact).is_none());
        let deep = "(".repeat(3000) + "a" + &")".repeat(3000);
        assert!(Regex::new(&deep, Form::Exact).is_none());
        // Repetition of repetition goes past the size without ever being built.
        assert!(Regex::new("((((a{99}){99}){99}){99}){99}", Form::Exact).is_none());
        let many: String = (0..1200)
            .map(|i| format!("[{}]", char::from_u32(0x4E00 + i).unwrap()))
            .collect();
        assert!(Regex::new(&many, Form::Exact).is_none());
    }

    /// The ones that make other libraries try everything again at every character.
    #[test]
    fn malicious_expression_ties_up_no_one() {
        let start = std::time::Instant::now();
        let long = "a".repeat(30_000);
        for regex in [
            "(a+)+$b",
            "(a|a)*b",
            "(a|aa)+$b",
            "(.*)*b",
            "(a?){300}a{300}b",
            "(.*a){12}b",
        ] {
            assert!(!matches(regex, &long), "{regex}");
        }
        assert!(matches("^(a?){300}a{300}$", &long[..300]));
        assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
    }

    /// An expression that needs a new set at every character forgets the old ones instead of growing endlessly, and stays correct.
    #[test]
    fn memory_has_a_cap() {
        let regex = Regex::new("(a|b)*a(a|b){14}c", Form::Exact).unwrap();
        let mut memory = Memory::default();
        let mut seed = 7u32;
        let mut text = Vec::new();
        for _ in 0..100_000 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            text.push(if seed >> 20 & 1 == 0 { b'a' } else { b'b' });
        }
        assert!(!regex.matches(&text, &mut memory));
        assert!(memory.size < MAX_MEMORY + 10_000);
        let end = text.len() - 15;
        text[end] = b'a';
        text.push(b'c');
        assert!(regex.matches(&text, &mut memory));
        text[end] = b'b';
        assert!(!regex.matches(&text, &mut memory));
    }

    /// A path is read one folder at a time, and what has already been read holds for everything inside it.
    #[test]
    fn read_continues_from_where_it_stopped() {
        for (text, folder, name, wanted) in [
            (r"^c:\\.*\\x\.rs$", r"c:\a\", "x.rs", true),
            (r"^c:\\.*\\x\.rs$", r"c:\a\", "ax.rs", false),
            (r"a\\", r"c:\a\b\", "b", true),
            (r"^d:", r"c:\a\", "b", false),
            (r"\bb$", r"c:\a\", "b", true),
            (r"\\b", r"c:\a\", "b", true),
        ] {
            let regex = Regex::new(text, Form::Exact).unwrap();
            let (mut here, mut there) = (Memory::default(), Memory::default());
            let place = regex.read(folder.as_bytes(), &Place::start(), &mut here);
            let found = regex.matches_from(name.as_bytes(), &place, &mut there);
            assert_eq!(found, wanted, "{text}");
            assert_eq!(place == Place::Found, text == r"a\\");
            assert_eq!(place == Place::Dead, text == "^d:");
            // With the memory full, the starting point is still the same.
            there.size = MAX_MEMORY + 1;
            let found = regex.matches_from(name.as_bytes(), &place, &mut there);
            assert_eq!(found, wanted, "{text}");
        }
    }

    #[test]
    fn too_much_work_stops_searching() {
        let regex = Regex::new("a", Form::Exact).unwrap();
        assert!(!regex.is_tired());
        regex.tire();
        assert!(regex.is_tired());
        assert!(!regex.matches(b"xa", &mut Memory::default()));
    }

    #[test]
    fn follows_the_form_names_are_compared_in() {
        let matches = |regex: &str, form: Form, name: &str| {
            let regex = Regex::new(regex, form).unwrap();
            let mut text = Vec::new();
            regex.form().write(name.as_bytes(), &mut text);
            regex.matches(&text, &mut Memory::default())
        };
        for regex in [
            "^AÇÃO$",
            "^acao$",
            "^[A-Z]+$",
            "^[à-ü]ção$",
            "^[[:upper:]]+$",
            r"^\w{4}$",
        ] {
            assert!(matches(regex, Form::Loose, "Ação"), "{regex}");
        }
        assert!(!matches("^[^a-z]", Form::Loose, "Ação"));
        assert!(!matches("^acao$", Form::Exact, "Ação"));
        assert!(matches("^A[çx]ão$", Form::Exact, "Ação"));
        assert!(matches("^Acao$", Form::Case, "Ação") && !matches("^acao$", Form::Case, "Ação"));
        assert!(
            matches("^AÇÃO$", Form::Accents, "Ação") && !matches("acao", Form::Accents, "Ação")
        );
        assert!(matches("(?i)^AÇÃO$", Form::Exact, "Ação"));
        assert!(!matches("(?-i)^ação$", Form::Loose, "Ação"));
        assert!(matches("caf[eé]\u{301}$", Form::Loose, "café"));
    }

    #[test]
    fn knows_when_it_talks_about_the_path() {
        for (text, is_path) in [
            ("foto", false),
            (r"\.jpg$", false),
            (r"^[^\\]+$", false),
            ("[!-~]", false),
            (r"fotos\\", true),
            ("^c:", !slash::IS_UNIX),
            (r"src[\\/]main", true),
        ] {
            let text = text.replace(r"\\", if slash::IS_UNIX { "/" } else { r"\\" });
            let regex = Regex::new(&text, Form::Loose).unwrap();
            assert_eq!(regex.is_path(), is_path, "{text}");
        }
    }

    #[test]
    fn wildcards_with_edges() {
        let part = Edges {
            start: Some(Look::PartStart),
            end: Some(Look::End),
        };
        let word = Edges {
            start: Some(Look::WordStart),
            end: Some(Look::WordEnd),
        };
        let start = Edges {
            start: Some(Look::Start),
            end: None,
        };
        for (text, edges, name, wanted) in [
            (r"c:\**.toml", part, r"c:\a\b\x.toml", true),
            (r"c:\*.toml", part, r"c:\a\b\x.toml", false),
            (r"a\**\x.?", part, r"c:\a\b\c\x.t", true),
            (r"a\**\x.?", part, r"c:\ba\b\x.t", false),
            ("a**", part, r"c:\ab\c", true),
            ("b**", part, r"c:\ab\c", false),
            ("index", word, "foo_index.js", true),
            ("index", word, "foo_index2.js", false),
            ("in*x", word, "a in-dex b", true),
            ("a*c", start, "abcd", true),
            ("a*c", start, "xabc", false),
        ] {
            let regex = Regex::like(&way(text), edges, Form::Loose, true).unwrap();
            let found = regex.matches(way(name).as_bytes(), &mut Memory::default());
            assert_eq!(found, wanted, "{text} in {name}");
        }
    }

    #[test]
    fn stretches_to_highlight() {
        let places = |regex: &str, text: &str| -> Vec<String> {
            let found = Regex::new(regex, Form::Exact)
                .unwrap()
                .places(text.as_bytes());
            found.into_iter().map(|r| text[r].to_owned()).collect()
        };
        assert_eq!(places("a+", "aa b aaa"), ["aa", "aaa"]);
        assert_eq!(places("a+?", "aa"), ["a", "a"]);
        assert_eq!(places("a|ab", "ab"), ["a"]);
        assert_eq!(places("(ab|a)(c|bcd)?", "abcd"), ["abc"]);
        assert_eq!(places("^a", "aa"), ["a"]);
        assert_eq!(places(r"\bé\w+", "éa oéa éb"), ["éa", "éb"]);
        assert_eq!(places("x*", "axxb"), ["xx"]);
        assert_eq!(places("", "abc"), [""; 0]);
        assert_eq!(places("c$", "cc"), ["c"]);
        assert_eq!(places("b.*", "abc"), ["bc"]);
        // A text that is too long goes without highlight, instead of freezing the window.
        assert_eq!(places("(a|b)*c", &"ab".repeat(1 << 18)), [""; 0]);
    }

    /// The way of the other libraries, trying one path at a time. It is the definition of what each piece of the expression means.
    fn slow(node: &Node, text: &[char], at: usize, then: &mut dyn FnMut(usize) -> bool) -> bool {
        let kind = |at: usize| text.get(at).map(|c| kind_of(*c as u32));
        match node {
            Node::One(set) => {
                let has = |c: &char| set.has(*c as u32, kind_of(*c as u32));
                text.get(at).is_some_and(has) && then(at + 1)
            }
            Node::Look(look) => {
                let before = at.checked_sub(1).and_then(kind);
                look.holds(before, kind(at)) && then(at)
            }
            Node::All(list) => match list.split_first() {
                None => then(at),
                Some((first, rest)) => {
                    let rest = Node::All(rest.to_vec());
                    slow(first, text, at, &mut |at| slow(&rest, text, at, then))
                }
            },
            Node::Any(list) => list.iter().any(|node| slow(node, text, at, then)),
            Node::Repeat {
                node,
                least,
                most,
                is_lazy,
            } => {
                let more = |then: &mut dyn FnMut(usize) -> bool| {
                    let rest = Node::Repeat {
                        node: node.clone(),
                        least: least.saturating_sub(1),
                        most: most.map(|m| m - 1),
                        is_lazy: *is_lazy,
                    };
                    // In an endless repetition, a turn that read nothing leads nowhere new.
                    slow(node, text, at, &mut |next| {
                        (next > at || *least > 0 || most.is_some()) && slow(&rest, text, next, then)
                    })
                };
                if *most == Some(0) {
                    return then(at);
                }
                if *least > 0 {
                    return more(then);
                }
                (*is_lazy && then(at)) || more(then) || (!*is_lazy && then(at))
            }
        }
    }

    /// Whether some repetition can take a turn without reading anything. Then the end of the stretch depends on who reads it, and the libraries do not agree with each other either.
    fn has_empty_turn(node: &Node) -> bool {
        fn is_empty(node: &Node) -> bool {
            match node {
                Node::One(_) => false,
                Node::Look(_) => true,
                Node::All(list) => list.iter().all(is_empty),
                Node::Any(list) => list.iter().any(is_empty),
                Node::Repeat { node, least, .. } => *least == 0 || is_empty(node),
            }
        }
        match node {
            Node::One(_) | Node::Look(_) => false,
            Node::All(list) | Node::Any(list) => list.iter().any(has_empty_turn),
            Node::Repeat { node, .. } => is_empty(node) || has_empty_turn(node),
        }
    }

    #[test]
    fn agrees_with_the_definition() {
        let mut seed = 1u32;
        let mut dice = move |limit: usize| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) as usize % limit
        };
        fn some(dice: &mut dyn FnMut(usize) -> usize, depth: usize) -> String {
            let atoms = [
                "a", "b", "é", ".", "[ab]", "[^a]", "^", "$", r"\b", r"\B", r"\w", r"\W", "-", "_",
            ];
            let count = 1 + dice(3);
            let mut out = String::new();
            for _ in 0..count {
                if depth > 0 && dice(3) == 0 {
                    let (a, b) = (some(dice, depth - 1), some(dice, depth - 1));
                    out += &if dice(3) == 0 {
                        format!("({a})")
                    } else {
                        format!("({a}|{b})")
                    };
                } else {
                    out += atoms[dice(atoms.len())];
                }
                let repeats = [
                    "", "", "", "*", "+", "?", "*?", "+?", "??", "{2}", "{1,2}", "{0,2}?",
                ];
                out += repeats[dice(repeats.len())];
            }
            out
        }
        let mut texts = vec![String::new()];
        for _ in 0..4 {
            let longer: Vec<String> = texts
                .iter()
                .flat_map(|t| ['a', 'b', 'é', '-', '_'].map(|c| format!("{t}{c}")))
                .collect();
            texts.extend(longer);
            texts.dedup();
        }
        let (mut found, mut places) = (0, 0);
        for _ in 0..1500 {
            let text = some(&mut dice, 2);
            let mut parser = Parser {
                text: text.chars().collect(),
                at: 0,
                form: Form::Exact,
                depth: 0,
                is_path: false,
            };
            let node = parser.any().unwrap();
            let regex = Regex::new(&text, Form::Exact).unwrap();
            let mut memory = Memory::default();
            for _ in 0..25 {
                let name = &texts[dice(texts.len())];
                let letters: Vec<char> = name.chars().collect();
                let wanted = (0..=letters.len()).find_map(|start| {
                    let mut end = None;
                    let is_in = slow(&node, &letters, start, &mut |at| {
                        end = Some(at);
                        true
                    });
                    is_in.then(|| start..end.unwrap())
                });
                let is_in = regex.matches(name.as_bytes(), &mut memory);
                assert_eq!(is_in, wanted.is_some(), "{text} in {name}");
                let place = |at: usize| letters[..at].iter().map(|c| c.len_utf8()).sum::<usize>();
                let wanted = wanted.map(|w| place(w.start)..place(w.end));
                let shown = regex.find(name.as_bytes(), 0, None, &mut 1000);
                if has_empty_turn(&node) {
                    let start = |r: Option<Range<usize>>| r.map(|r| r.start);
                    assert_eq!(start(shown), start(wanted), "{text} in {name}");
                } else {
                    places += wanted.is_some() as usize;
                    assert_eq!(shown, wanted, "{text} in {name}");
                }
                found += is_in as usize;
            }
        }
        assert!(found > 5000 && places > 2000, "{found}, {places}");
    }

    #[test]
    fn invalid_bytes_do_not_hang() {
        let regex = Regex::new(r"^(.|\W)*x$", Form::Exact).unwrap();
        for text in [
            &[0x80u8, 0x80][..],
            &[0xE2],
            &[0xFF, 0x61],
            &[0xED, 0xA0, 0xBC],
        ] {
            assert!(!regex.matches(text, &mut Memory::default()));
            regex.places(text);
        }
    }
}
