//! The searches that counted, to repeat without typing again.
//!
//! The list changes with each letter, so not every text that went through the field is a search. What gets in is what led to opening, copying or changing some item, and what stayed a while on screen with results.
//!
//! It is in the registry, next to the preferences, and is only read when it is time to show or to add. With the window idle it takes no memory at all.

use crate::lists;
use memchr::memmem;
use snout::fold::{folded, folded_with_places};
use std::ops::Range;
use std::time::{Duration, Instant};

/// How many searches are remembered. More than this does not fit in a menu without scrolling.
pub const MOST: usize = 20;
/// In UTF-16 units. Someone who pastes a whole page into the field does not want to see it again.
const LONGEST: usize = 260;
/// How long on screen makes a text a search. A pause in the middle of a word reaches this too, so the search is only saved when the user moves on to another.
const REST: Duration = Duration::from_secs(2);
const NAME: &str = "History";
/// What separates the folders of a path, which also starts a word.
const SLASH: u8 = std::path::MAIN_SEPARATOR as u8;

/// What is written in the field and the last search that counted but may still be only the start of another.
#[derive(Default)]
pub struct Trail {
    text: String,
    since: Option<Instant>,
    waiting: Option<String>,
}

impl Trail {
    /// The field now says `text`. `had_results` is about what it said before. Returns the search that was left behind.
    pub fn typed(&mut self, text: &str, had_results: bool, now: Instant) -> Option<String> {
        self.rest(had_results, now);
        self.text = text.trim().to_owned();
        self.since = Some(now);
        self.waiting.take_if(|old| !is_related(old, &self.text))
    }

    /// The user did something with one of the hits. Returns the search that led to it.
    pub fn used(&mut self) -> Option<String> {
        (self.since, self.waiting) = (None, None);
        Some(self.text.clone()).filter(|text| !text.is_empty())
    }

    pub fn closed(&mut self, had_results: bool, now: Instant) -> Option<String> {
        self.rest(had_results, now);
        self.since = None;
        self.waiting.take()
    }

    fn rest(&mut self, had_results: bool, now: Instant) {
        let is_long = |since| now.duration_since(since) >= REST;
        if had_results && !self.text.is_empty() && self.since.is_some_and(is_long) {
            self.waiting = Some(self.text.clone());
        }
    }
}

/// One text is the other with something added, that is, the user is still adjusting the same search.
fn is_related(a: &str, b: &str) -> bool {
    let (a, b) = (folded(a.as_bytes()), folded(b.as_bytes()));
    !a.is_empty()
        && !b.is_empty()
        && (memmem::find(&a, &b).is_some() || memmem::find(&b, &a).is_some())
}

/// `None` if it is not worth saving.
fn clean(text: &str) -> Option<String> {
    let text = lists::tidy(text);
    let is_short = text.encode_utf16().count() <= LONGEST;
    (!text.is_empty() && is_short).then_some(text)
}

/// The list with `text` in front, without repeating what only differs in capitals or accents.
fn with(mut list: Vec<String>, text: &str) -> Vec<String> {
    if let Some(text) = clean(text) {
        let same = folded(text.as_bytes());
        list.retain(|old| folded(old.as_bytes()) != same);
        list.insert(0, text);
        list.truncate(MOST);
    }
    list
}

/// From newest to oldest.
pub fn load(key: &str) -> Vec<String> {
    // Any program of the user's may have touched it, so what comes in goes through the same sieve.
    let texts = lists::load(key, NAME).unwrap_or_default();
    texts
        .iter()
        .filter_map(|text| clean(text))
        .take(MOST)
        .collect()
}

/// How many searches are suggested at once, and from how many letters the suggestion means something.
const MOST_HINTS: usize = 5;
const FEWEST: usize = 2;

/// The saved searches that continue what is being typed: first those that start with it, then those with a word that does.
pub fn suggestions(all: &[String], typed: &str) -> Vec<String> {
    let typed = typed.trim_start();
    if typed.trim_end().chars().count() < FEWEST {
        return Vec::new();
    }
    let same = folded(typed.trim_end().as_bytes());
    let good = |is_start: bool| {
        let all = all.iter().filter(|text| folded(text.as_bytes()) != same);
        all.filter(move |text| {
            let found = found(text, typed);
            found.first().is_some_and(|at| (at.start == 0) == is_start)
        })
    };
    good(true)
        .chain(good(false))
        .take(MOST_HINTS)
        .cloned()
        .collect()
}

/// The stretch of `text` that is what is being typed, at its start or at the start of a word.
pub fn found(text: &str, typed: &str) -> Vec<Range<usize>> {
    let (text, places) = folded_with_places(text.as_bytes());
    let typed = folded(typed.trim_start().as_bytes());
    if typed.is_empty() {
        return Vec::new();
    }
    let is_word = |at: &usize| *at == 0 || matches!(text[at - 1], b' ' | b'"' | SLASH);
    let at = memmem::find_iter(&text, &typed).find(is_word);
    at.map(|at| places[at]..places[at + typed.len()])
        .into_iter()
        .collect()
}

/// How long the typing has to stop before the suggestions appear. A fast typist gets through the whole word without seeing the list.
pub const PAUSE: Duration = Duration::from_millis(350);

/// The next line or the previous one. Between the last and the first there is a step with none, which is the text as the user left it.
pub fn step(at: Option<usize>, is_down: bool, count: usize) -> Option<usize> {
    match (at, is_down) {
        (None, true) => Some(0),
        (None, false) => count.checked_sub(1),
        (Some(at), true) => Some(at + 1).filter(|at| *at < count),
        (Some(at), false) => at.checked_sub(1),
    }
}

/// Failing to save a search is not worth interrupting anyone.
pub fn add(key: &str, text: &str) {
    _ = lists::save(key, NAME, &with(load(key), text));
}

pub fn clear(key: &str) {
    _ = lists::save(key, NAME, &[]);
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::lists::TestKey;

    #[test]
    fn arrows_pass_through_typed_text_between_last_and_first() {
        assert_eq!(step(None, true, 3), Some(0));
        assert_eq!(step(Some(1), true, 3), Some(2));
        assert_eq!(step(Some(2), true, 3), None);
        assert_eq!(step(None, false, 3), Some(2));
        assert_eq!(step(Some(0), false, 3), None);
        assert_eq!(step(None, false, 0), None);
    }

    #[test]
    fn suggests_what_continues_the_typing() {
        let all = [
            "Relatório final",
            "foto praia",
            "final feliz",
            "fotos",
            "a final",
            "fi",
        ];
        let all: Vec<String> = all.map(String::from).to_vec();
        let hints = |typed| suggestions(&all, typed).join(", ");
        // Those that start with the text come first, each group in history order.
        assert_eq!(hints("fina"), "final feliz, Relatório final, a final");
        assert_eq!(hints("FOTO"), "foto praia, fotos");
        assert_eq!(hints("foto "), "foto praia");
        assert_eq!(hints("relatorio"), "Relatório final");
        // The search itself is not suggested, and neither is a piece from the middle of a word.
        assert_eq!(hints("fotos"), "");
        assert_eq!(hints("raia"), "");
        // A single letter would match almost everything.
        assert_eq!(hints("f"), "");
        assert_eq!(hints("  "), "");
        assert_eq!(
            suggestions(&vec!["foto 1".into(); 9], "foto").len(),
            MOST_HINTS
        );
    }

    #[test]
    fn suggested_stretch_is_that_of_the_original_text() {
        let part = |text: &str, typed: &str| {
            found(text, typed)
                .first()
                .map(|at| text[at.clone()].to_owned())
        };
        assert_eq!(part("Ação e reação", "acao").as_deref(), Some("Ação"));
        assert_eq!(part("Relatório FINAL", "final").as_deref(), Some("FINAL"));
        assert_eq!(part("reação", "acao"), None);
        assert_eq!(part("tudo", ""), None);
    }

    /// Types each text after leaving the previous one on screen for that many milliseconds, and closes the window. Returns what was saved, in order.
    fn kept(steps: &[(&str, u64)]) -> Vec<String> {
        let mut now = Instant::now();
        let mut trail = Trail::default();
        let mut out = Vec::new();
        for (text, stay) in steps {
            out.extend(trail.typed(text, true, now));
            now += Duration::from_millis(*stay);
        }
        out.extend(trail.closed(true, now));
        out
    }

    #[test]
    fn letters_along_the_way_are_not_searches() {
        let word = [("c", 80), ("co", 90), ("con", 70), ("contrato", 5000)];
        assert_eq!(kept(&word), ["contrato"]);
        // Stopped to think midway, and only the final text counts.
        assert_eq!(kept(&[("cont", 4000), ("contrato", 3000)]), ["contrato"]);
        assert_eq!(
            kept(&[("foto", 3000), ("minha foto", 3000)]),
            ["minha foto"]
        );
        // Went by too fast to have been read.
        assert_eq!(kept(&[("contrato", 500)]), [""; 0]);
        assert_eq!(kept(&[("", 9000)]), [""; 0]);
    }

    #[test]
    fn search_left_behind_is_saved() {
        assert_eq!(kept(&[("contrato", 3000), ("", 9000)]), ["contrato"]);
        // Erasing letter by letter, what counted is still the whole word.
        let erased = [("nota", 3000), ("not", 50), ("no", 50), ("n", 50), ("", 9)];
        assert_eq!(kept(&erased), ["nota"]);
        // Selected everything and typed something else over it, which starts with a letter the first one also has.
        let other = [("contrato", 3000), ("n", 60), ("no", 60), ("nota", 3000)];
        assert_eq!(kept(&other), ["contrato", "nota"]);
        // The continuation never got to be read.
        let hurried = [("contrato", 3000), ("contrato x", 100), ("", 10)];
        assert_eq!(kept(&hurried), ["contrato"]);
    }

    #[test]
    fn search_without_results_is_not_saved() {
        let now = Instant::now();
        let later = now + Duration::from_secs(9);
        let mut trail = Trail::default();
        trail.typed("zzzz", false, now);
        assert_eq!(trail.typed("", false, later), None);
        trail.typed("zzzz", false, now);
        assert_eq!(trail.closed(false, later), None);
    }

    #[test]
    fn used_search_is_saved_at_once_and_only_once() {
        let now = Instant::now();
        let mut trail = Trail::default();
        assert_eq!(trail.used(), None);
        trail.typed(" foto ", true, now);
        assert_eq!(trail.used().as_deref(), Some("foto"));
        assert_eq!(trail.closed(true, now + Duration::from_secs(9)), None);
    }

    #[test]
    fn repeated_one_moves_back_to_the_front() {
        let list = |texts: &[&str]| texts.iter().fold(Vec::new(), |list, text| with(list, text));
        assert_eq!(list(&["a", "b", "a"]), ["a", "b"]);
        assert_eq!(
            list(&["Relatório", "b", "relatorio"]),
            ["relatorio", "b"],
            "capitals and accents do not make another search"
        );
        assert_eq!(list(&["a", "  ", "\t\r\n"]), ["a"]);
        assert_eq!(list(&["a\tb"]), ["a b"]);
        assert_eq!(list(&[&"é".repeat(LONGEST)]).len(), 1);
        assert_eq!(list(&[&"é".repeat(LONGEST + 1)]).len(), 0);
        let many: Vec<String> = (0..MOST + 5).map(|i| format!("busca {i}")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        let kept = list(&many);
        assert_eq!(kept.len(), MOST);
        assert_eq!(kept[0], format!("busca {}", MOST + 4));
        assert_eq!(kept[MOST - 1], "busca 5");
    }

    #[test]
    fn history_round_trips_through_the_registry() {
        let key = &TestKey::new("historico").0;
        assert_eq!(load(key), [""; 0]);
        clear(key);
        for text in [
            "tamanho:>1gb",
            "\"nota fiscal\" ação 🎉",
            r"d:\fotos & vídeos",
        ] {
            add(key, text);
        }
        let all = [
            r"d:\fotos & vídeos",
            "\"nota fiscal\" ação 🎉",
            "tamanho:>1gb",
        ];
        assert_eq!(load(key), all);
        // The longest possible, in the maximum number, still has to fit in the read.
        for i in 0..MOST {
            add(key, &format!("{i:03}{}", "x".repeat(LONGEST - 3)));
        }
        let full = load(key);
        assert_eq!(full.len(), MOST);
        assert!(full[0].starts_with("019x") && full[MOST - 1].starts_with("000x"));
        clear(key);
        assert_eq!(load(key), [""; 0]);
    }
}
