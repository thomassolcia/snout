//! A name written with `*`, which stands for anything, and `?`, which stands for one character.
//!
//! Neither of them exists in a file name on Windows, so there is no way to confuse them with the name itself.

use std::ops::Range;

/// Has to match the whole name. The pattern and the name come in the comparable form of [`crate::fold`].
#[derive(Debug, PartialEq)]
pub struct Pattern {
    /// What is between the `*`s. There is always at least one piece, which may be empty.
    parts: Vec<Vec<u8>>,
}

impl Pattern {
    pub fn is_in(text: &str) -> bool {
        text.contains(['*', '?'])
    }

    pub fn new(text: &str) -> Self {
        let parts = text.split('*').map(|part| part.as_bytes().to_vec());
        Self {
            parts: parts.collect(),
        }
    }

    pub fn matches(&self, name: &[u8]) -> bool {
        self.walk(name, |_| ()).is_some()
    }

    /// Where each written piece ended up, if the name matches.
    pub fn places(&self, name: &[u8]) -> Option<Vec<Range<usize>>> {
        let mut out = Vec::new();
        self.walk(name, |place| out.push(place))?;
        Some(out)
    }

    /// The first piece is held at the start and the last at the end. The middle ones go to the first place they fit, because that leaves the most room for the following ones.
    fn walk(&self, name: &[u8], mut each: impl FnMut(Range<usize>)) -> Option<()> {
        let (first, rest) = self.parts.split_first()?;
        let mut at = end_of(first, name, 0)?;
        each(0..at);
        let Some((last, middle)) = rest.split_last() else {
            return (at == name.len()).then_some(());
        };
        for part in middle {
            let mut starts = at..=name.len();
            let (start, end) = starts.find_map(|s| Some((s, end_of(part, name, s)?)))?;
            each(start..end);
            at = end;
        }
        let is_last = |start: &usize| end_of(last, name, *start) == Some(name.len());
        let start = (at..=name.len()).find(is_last)?;
        each(start..name.len());
        Some(())
    }
}

/// Where this piece ends, if it is here.
fn end_of(part: &[u8], name: &[u8], mut at: usize) -> Option<usize> {
    for byte in part {
        let found = *name.get(at)?;
        at += 1;
        if *byte == b'?' {
            // The rest of the bytes of a character that takes more than one.
            while name.get(at).is_some_and(|b| b & 0xC0 == 0x80) {
                at += 1;
            }
        } else if *byte != found {
            return None;
        }
    }
    Some(at)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matches(pattern: &str, name: &str) -> bool {
        Pattern::new(pattern).matches(name.as_bytes())
    }

    #[test]
    fn matches_the_whole_name() {
        for (pattern, name) in [
            ("*.jpg", "praia.jpg"),
            ("*.jpg", ".jpg"),
            ("foto*", "foto"),
            ("foto*", "foto da praia.jpg"),
            ("*praia*", "a praia b"),
            ("*", ""),
            ("*", "qualquer coisa"),
            ("**", "a"),
            ("a*b*c", "abc"),
            ("a*b*c", "a b b c c"),
            ("*ab*ab", "abab"),
            ("*a*a", "aaa"),
            ("img_????.jpg", "img_0042.jpg"),
            ("a?o", "aço"),
            ("??", "日本"),
            ("*?", "é"),
            ("?*?", "ab"),
            ("*本", "日本"),
            ("*?.txt", "本.txt"),
        ] {
            assert!(matches(pattern, name), "{pattern} in {name}");
        }
        for (pattern, name) in [
            ("*.jpg", "praia.jpg.txt"),
            ("*.jpg", "praia.jpeg"),
            ("foto*", "uma foto"),
            ("a*b*c", "acb"),
            ("*ab*ab", "ab"),
            ("ab*b", "ab"),
            ("*a*a", "a"),
            ("img_????.jpg", "img_042.jpg"),
            ("?", ""),
            ("?", "ab"),
            ("?", "日本"),
            ("?*?", "é"),
            ("", "a"),
            ("a", "ab"),
        ] {
            assert!(!matches(pattern, name), "{pattern} in {name}");
        }
    }

    /// Checks against the definition written in the shortest and slowest way, on every small text of a few characters.
    #[test]
    fn agrees_with_the_definition() {
        fn slow(pattern: &[char], name: &[char]) -> bool {
            match (pattern, name) {
                ([], []) => true,
                (['*', rest @ ..], _) => {
                    slow(rest, name) || (!name.is_empty() && slow(pattern, &name[1..]))
                }
                (['?', rest @ ..], [_, name @ ..]) => slow(rest, name),
                ([a, rest @ ..], [b, name @ ..]) => a == b && slow(rest, name),
                _ => false,
            }
        }
        let all = |letters: &[char], most: usize| -> Vec<Vec<char>> {
            let mut out = vec![Vec::new()];
            let mut first = 0;
            for _ in 0..most {
                let end = out.len();
                for at in first..end {
                    for letter in letters {
                        let mut next: Vec<char> = out[at].clone();
                        next.push(*letter);
                        out.push(next);
                    }
                }
                first = end;
            }
            out
        };
        let names = all(&['a', 'é'], 5);
        let mut found = 0;
        for pattern in all(&['a', 'é', '*', '?'], 5) {
            let made = Pattern::new(&pattern.iter().collect::<String>());
            for name in &names {
                let text: String = name.iter().collect();
                let is_in = made.matches(text.as_bytes());
                assert_eq!(is_in, slow(&pattern, name), "{pattern:?} in {text}");
                found += is_in as usize;
            }
        }
        assert!(found > 1000);
    }

    #[test]
    fn says_where_each_piece_ended_up() {
        let places = |pattern: &str, name: &str| Pattern::new(pattern).places(name.as_bytes());
        assert_eq!(places("*.jpg", "a.jpg"), Some(vec![0..0, 1..5]));
        assert_eq!(places("a*c*", "abcd"), Some(vec![0..1, 2..3, 4..4]));
        assert_eq!(places("*.jpg", "a.txt"), None);
    }

    #[test]
    fn invalid_bytes_do_not_hang() {
        for name in [&[0x80u8, 0x80][..], &[0xE2], &[0xFF, 0x61]] {
            for pattern in ["?", "*?", "??", "*a", "*"] {
                Pattern::new(pattern).matches(name);
            }
        }
    }
}
