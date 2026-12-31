//! The attributes of a file, such as `oculto` or `somente leitura`, and the letters Windows shows them with.

const DIRECTORY: u32 = 0x10;
const NORMAL: u32 = 0x80;

/// The letter Explorer uses for each one, in the order it shows them, and the names the search also understands. The `P` stands for both that it shows that way.
const ALL: [(char, u32, &str, &str); 19] = [
    ('R', 0x1, "somenteleitura", "readonly"),
    ('H', 0x2, "oculto", "hidden"),
    ('S', 0x4, "sistema", "system"),
    ('D', DIRECTORY, "pasta", "directory"),
    ('A', 0x20, "arquivamento", "archive"),
    ('N', NORMAL, "normal", "normal"),
    ('T', 0x100, "temporario", "temporary"),
    ('P', 0x200, "esparso", "sparse"),
    ('L', 0x400, "link", "reparse"),
    ('C', 0x800, "comprimido", "compressed"),
    ('O', 0x1000, "offline", "offline"),
    ('I', 0x2000, "naoindexado", "notindexed"),
    ('E', 0x4000, "criptografado", "encrypted"),
    ('V', 0x8000, "integridade", "integrity"),
    ('X', 0x2_0000, "semverificacao", "noscrub"),
    ('P', 0x8_0000, "fixado", "pinned"),
    ('U', 0x10_0000, "solto", "unpinned"),
    ('M', 0x40_0000, "nuvem", "recall"),
    ('M', 0x4_0000, "nuvem", "recall"),
];

/// The ones the index keeps. It already knows whether something is a folder, and `normal` is having none.
pub const KEPT: u32 = {
    let (mut out, mut at) = (0, 0);
    while at < ALL.len() {
        out |= ALL[at].1;
        at += 1;
    }
    out & !(DIRECTORY | NORMAL)
};

/// A folder that not everyone on the computer can open. It is a note that only the index has, and it does not leave the service. The ones with a [`guard`](crate::build::Data::guard) don't need it.
pub const SHUT: u32 = 1 << 31;
const _: () = assert!(SHUT & (KEPT | DIRECTORY | NORMAL) == 0);

/// With the ones that are not kept put back in place.
pub fn full(kept: u32, is_dir: bool) -> u32 {
    match (kept, is_dir) {
        (kept, true) => kept | DIRECTORY,
        (0, false) => NORMAL,
        (kept, false) => kept,
    }
}

/// As in `RHS`.
pub fn letters(kept: u32, is_dir: bool) -> String {
    let full = full(kept, is_dir);
    let mut out = String::new();
    for (letter, bit, ..) in ALL {
        if full & bit != 0 && !out.contains(letter) {
            out.push(letter);
        }
    }
    out
}

/// What an `atributos:` asks for: any one of the alternatives.
#[derive(Clone, Debug, PartialEq)]
pub struct Wanted(Vec<Choice>);

#[derive(Clone, Debug, Default, PartialEq)]
struct Choice {
    /// Of each of these, one of the bits has to be set.
    with: Vec<u32>,
    /// And none of these.
    without: u32,
}

impl Wanted {
    pub fn has(&self, kept: u32, is_dir: bool) -> bool {
        let full = full(kept, is_dir);
        self.0.iter().any(|choice| {
            choice.without & full == 0 && choice.with.iter().all(|bits| bits & full != 0)
        })
    }
}

/// Reads the value of an `atributos:`, already lowercase and without accents: letters as in `rh`, names, or a number like the Windows one, separated by `;` when one is enough. A `!` before a letter or a name asks for it not to be there. The first `None` means it could not be understood, and the inner one that the value is still missing.
pub fn wanted(value: &str) -> Option<Option<Wanted>> {
    let parts = value.split([';', ',']).filter(|part| !part.is_empty());
    let all: Vec<Choice> = parts.map(choice).collect::<Option<_>>()?;
    let all: Vec<Choice> = all
        .into_iter()
        .filter(|c| *c != Choice::default())
        .collect();
    Some((!all.is_empty()).then_some(Wanted(all)))
}

fn choice(part: &str) -> Option<Choice> {
    let mut out = Choice::default();
    let mut add = |is_not: bool, bits: u32| {
        if is_not {
            out.without |= bits;
        } else {
            out.with.push(bits);
        }
    };
    let (is_not, bare) = match part.strip_prefix('!') {
        Some(bare) => (true, bare),
        None => (false, part),
    };
    let hex = bare
        .strip_prefix("0x")
        .map(|hex| u32::from_str_radix(hex, 16));
    if let Some(number) = hex.or_else(|| {
        bare.starts_with(|c: char| c.is_ascii_digit())
            .then(|| bare.parse())
    }) {
        let number = number.ok()?;
        (0..32)
            .map(|bit| number & 1 << bit)
            .filter(|bit| *bit != 0)
            .for_each(|bit| add(is_not, bit));
        return Some(out);
    }
    let named = |name: &str| {
        let same = ALL.iter().filter(|a| a.2 == name || a.3 == name);
        same.fold(0, |all, a| all | a.1)
    };
    let plain = bare.replace('-', "");
    if named(&plain) != 0 {
        add(is_not, named(&plain));
        return Some(out);
    }
    let (mut is_not, mut seen) = (false, 0);
    for letter in part.chars() {
        if letter == '!' {
            is_not = true;
            continue;
        }
        let same = ALL.iter().filter(|a| a.0.eq_ignore_ascii_case(&letter));
        let bits = same.fold(0, |all, a| all | a.1);
        // A repeated letter is a sign of an unknown word, as in `ocultos`.
        if bits == 0 || seen & bits != 0 {
            return None;
        }
        seen |= bits;
        add(is_not, bits);
        is_not = false;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: u32 = 0x1;
    const H: u32 = 0x2;
    const S: u32 = 0x4;
    const A: u32 = 0x20;

    #[test]
    fn letters_in_explorer_order() {
        for (kept, is_dir, wanted) in [
            (0, false, "N"),
            (0, true, "D"),
            (A, false, "A"),
            (R | H | S | A, false, "RHSA"),
            (H | S, true, "HSD"),
            (A | 0x200 | 0x400 | 0x8_0000, false, "APL"),
            (A | 0x44_0000, false, "AM"),
        ] {
            assert_eq!(letters(kept, is_dir), wanted);
        }
        assert_eq!(KEPT & (DIRECTORY | NORMAL), 0);
    }

    #[test]
    fn values_written_in_several_ways() {
        for (text, has, has_not) in [
            ("h", &[(H, false), (H | A, true)][..], &[(A, false)][..]),
            ("rh", &[(R | H, false)], &[(R, false), (H, false)]),
            ("r;h", &[(R, false), (H, false)], &[(S, false)]),
            ("r!h", &[(R | S, false)], &[(R | H, false), (S, false)]),
            ("!h", &[(0, false), (A, true)], &[(H, false)]),
            ("d", &[(0, true)], &[(0, false)]),
            ("n", &[(0, false)], &[(0, true), (A, false)]),
            ("oculto", &[(H, false)], &[(0, false)]),
            (
                "!hidden;system",
                &[(0, false), (H | S, false)],
                &[(H, false)],
            ),
            ("read-only", &[(R, false)], &[(0, false)]),
            ("3", &[(R | H, false)], &[(R, false)]),
            ("0x22", &[(A | H, false)], &[(A, false)]),
            ("p", &[(0x200, false), (0x8_0000, false)], &[(0, false)]),
            (
                "nuvem",
                &[(0x40_0000, false), (0x4_0000, true)],
                &[(0, false)],
            ),
        ] {
            let wanted = wanted(text).unwrap().unwrap();
            assert!(has.iter().all(|w| wanted.has(w.0, w.1)), "{text}");
            assert!(!has_not.iter().any(|w| wanted.has(w.0, w.1)), "{text}");
        }
        for text in ["", ";", "!"] {
            assert_eq!(wanted(text), Some(None), "{text}");
        }
        for text in ["z", "0xg", "12a", "99999999999", "ocultos", "a:b"] {
            assert_eq!(wanted(text), None, "{text}");
        }
    }
}
