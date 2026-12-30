//! The folder that limits the search, written in the field itself as a full path ending in a backslash.
//!
//! Only a path standing on its own counts as a limit. Inside a group, after a `!`, in a word with `:` or next to a `|` it is part of something the user put together, and it is neither read nor replaced there. The text is split by the parsing of the search itself, so the two never disagree.

use snout::how::{How, Manner, Manners};
use snout::phrase::{self, Piece};
use snout::slash::{IS_UNIX, SLASH};
use snout::terms;
use std::ops::Range;

/// Whether it is just the path of a folder: from a disk or a server, and with the backslash at the end. On Linux it starts at the root, and a `*` or a `?` can be part of its name.
fn is_folder(path: &str) -> bool {
    if IS_UNIX {
        return path.starts_with(SLASH) && path.ends_with(SLASH);
    }
    let is_disk =
        matches!(path.as_bytes(), [letter, b':', b'\\', ..] if letter.is_ascii_alphabetic());
    let is_far = || {
        let names = path.strip_prefix(r"\\").map(|rest| rest.split('\\'));
        names.is_some_and(|names| names.take_while(|name| !name.is_empty()).count() >= 2)
    };
    let is_plain = path.ends_with('\\') && !path.contains(['*', '?', '|', '<', '>']);
    is_plain && (is_disk || is_far())
}

fn place(text: &str) -> Option<(Range<usize>, String)> {
    let pieces = phrase::read(text);
    let mut depth = 0;
    pieces.iter().enumerate().find_map(|(at, piece)| {
        let term = match piece {
            Piece::Open(_) => {
                depth += 1;
                return None;
            }
            Piece::Close(_) => {
                depth -= 1;
                return None;
            }
            Piece::Term(term) => term,
        };
        let is_choice = term.is_or || pieces.get(at + 1).is_some_and(Piece::is_or);
        let is_bare = term.what.is_none() && term.how == How::default();
        let is_loose = depth == 0 && is_bare && !is_choice && !term.is_not;
        (is_loose && is_folder(&term.text)).then(|| (piece.place().clone(), term.text.clone()))
    })
}

/// The folder the text limits the search to.
pub fn folder(text: &str) -> Option<String> {
    place(text).map(|(_, path)| path)
}

/// Whether the two limits are the same folder. Windows doesn't tell uppercase from lowercase, and Linux does.
pub fn is_same(a: Option<&str>, b: Option<&str>) -> bool {
    a == b || !IS_UNIX && a.map(str::to_lowercase) == b.map(str::to_lowercase)
}

/// The text with the search limited to `path`, or freed. The path goes at the end, like the other limits, with a space after it so typing can continue.
pub fn with(text: &str, path: Option<&str>) -> String {
    let mut out = text.to_owned();
    if let Some((old, _)) = place(text) {
        let after = out.split_off(old.end);
        out.truncate(old.start);
        out = match (out.trim_end(), after.trim_start()) {
            (before, "") => before.to_owned(),
            ("", after) => after.to_owned(),
            (before, after) => format!("{before} {after}"),
        };
    }
    let Some(path) = path else {
        if out != text && !out.is_empty() {
            out.push(' ');
        }
        return out;
    };
    // Between quotes, a space or a parenthesis of the name is just one more character of it.
    let signs = if IS_UNIX { "/._-" } else { r"\:._-" };
    let is_simple = path
        .chars()
        .all(|c| c.is_alphanumeric() || signs.contains(c));
    let quote = if is_simple { "" } else { "\"" };
    terms::added(&out, &format!("{quote}{path}{quote}")) + " "
}

/// The same, with what is turned on for the whole search. If it is regular expressions, the whole field is a single one, and the path would be a piece of it. So it becomes written in the text, and what was turned on goes off.
pub fn held(text: &str, manners: Manners, path: Option<&str>) -> (String, Manners) {
    match path {
        Some(_) if manners.has(Manner::Regex) => {
            (with(&manners.spelled(text), path), Manners::NONE)
        }
        None if manners.has(Manner::Regex) => (text.to_owned(), manners),
        _ => (with(text, path), manners),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tests write the paths as on Windows. On Linux the disk and the server become folders of the root.
    fn way(text: &str) -> String {
        if !IS_UNIX {
            return text.to_owned();
        }
        let mut out = text.replace(r"\\nas", "/nas");
        for disk in ["C", "c", "D", "E"] {
            out = out.replace(&format!(r"{disk}:\"), &format!("/{disk}/"));
        }
        out.replace('\\', "/")
    }

    fn with(text: &str, path: Option<&str>) -> String {
        super::with(&way(text), path.map(way).as_deref())
    }

    fn held(text: &str, manners: Manners, path: Option<&str>) -> (String, Manners) {
        super::held(&way(text), manners, path.map(way).as_deref())
    }

    fn folder(text: &str) -> Option<String> {
        super::folder(&way(text))
    }

    #[test]
    fn only_a_full_folder_path_limits_the_search() {
        let all = [
            (r"C:\", r"C:\"),
            (r"c:\fotos\", r"c:\fotos\"),
            (r"praia C:\fotos\ .jpg", r"C:\fotos\"),
            (r#"praia "C:\Meus arquivos\" .jpg"#, r"C:\Meus arquivos\"),
            (r#"C:\"Meus arquivos"\"#, r"C:\Meus arquivos\"),
            (r"\\nas\fotos\", r"\\nas\fotos\"),
            (r"\\nas\fotos\2024\", r"\\nas\fotos\2024\"),
            (r"<praia|video> C:\fotos\", r"C:\fotos\"),
            (r"C:\fotos\ (praia|video) !.jpg", r"C:\fotos\"),
            (r"<praia D:\a\ >|video C:\fotos\", r"C:\fotos\"),
            (r"regex:^img C:\fotos\ tamanho:> 1 mb", r"C:\fotos\"),
        ];
        for (text, path) in all {
            assert_eq!(folder(text), Some(way(path)), "{text}");
        }
        let none = [
            "",
            "praia",
            r"C:\fotos",
            r"fotos\",
            r"!C:\fotos\",
            r"C:\fotos\ | D:\fotos\",
            r"C:\fotos\| praia",
            r"<C:\fotos\ | praia>",
            r#""praia C:\fotos\ "#,
            r"<praia C:\fotos\ >",
            r"<praia C:\fotos\ >|video",
            r"!<C:\fotos\ >",
            r"(praia C:\fotos\ )|video",
            r"foto|<praia> C:\fotos\ |video",
            r"dentro: C:\fotos\",
            r"maiusculas:C:\fotos\",
            r"regex:C:\fotos\",
            r"contém: C:\fotos\",
        ];
        for text in none {
            assert_eq!(folder(text), None, "{text}");
        }
        // On Linux there is no server, everything starts at the slash and a name can have a `*`.
        for text in [r"\fotos\", r"\\nas\", r"C:\*\"] {
            assert_eq!(folder(text).is_some(), IS_UNIX, "{text}");
        }
    }

    #[test]
    fn new_folder_replaces_the_old_one_and_the_rest_stays() {
        let docs = Some(r"C:\Docs\");
        assert_eq!(with("", docs), way(r"C:\Docs\ "));
        assert_eq!(with("praia .jpg", docs), way(r"praia .jpg C:\Docs\ "));
        assert_eq!(with(r"D:\a\ praia ", docs), way(r"praia C:\Docs\ "));
        assert_eq!(with(r"um D:\a\ dois", docs), way(r"um dois C:\Docs\ "));
        let spaced = Some(r"C:\Meus arquivos\");
        assert_eq!(with("a", spaced), way(r#"a "C:\Meus arquivos\" "#));
        let old = r#"a "C:\Meus arquivos\" b"#;
        assert_eq!(with(old, docs), way(r"a b C:\Docs\ "));
        assert_eq!(with(old, None), way("a b "));
        assert_eq!(with(r"C:\Docs\ ", None), way(""));
        assert_eq!(with("praia ", None), way("praia "));
        // A parenthesis outside the quotes could be read as something else.
        assert_eq!(with("", Some(r"C:\a(1)\")), way(r#""C:\a(1)\" "#));
    }

    #[test]
    fn what_was_left_half_typed_does_not_join_the_folder() {
        let docs = Some(r"C:\Docs\");
        assert_eq!(
            with(r#""foto praia"#, docs),
            way(r#""foto praia" C:\Docs\ "#)
        );
        assert_eq!(with("foto |", docs), way(r"foto C:\Docs\ "));
        assert_eq!(with("foto | !", docs), way(r"foto C:\Docs\ "));
        assert_eq!(with("!", docs), way(r"C:\Docs\ "));
        assert_eq!(with("foto!", docs), way(r"foto! C:\Docs\ "));
        assert_eq!(with("férias|", docs), way(r"férias C:\Docs\ "));
        assert_eq!(with("<foto|praia", docs), way(r"<foto|praia> C:\Docs\ "));
        assert_eq!(with("(foto|mar", docs), way(r"(foto|mar) C:\Docs\ "));
        // These would take the path for themselves, so it goes in front.
        assert_eq!(with("tamanho:", docs), way(r"C:\Docs\ tamanho: "));
        assert_eq!(with("foto contém:", docs), way(r"C:\Docs\ foto contém: "));
    }

    /// The rest of the text keeps saying the same, whatever it is, and the folder is read back and leaves without taking anything with it.
    #[test]
    fn folder_goes_in_and_out_of_any_search() {
        let all = [
            "praia",
            "foto|video",
            "foto | video praia",
            "!foto",
            "<foto praia>|video",
            "(foto praia) | video !.jpg",
            r#""nota fiscal" ext:pdf"#,
            r#"regex:"^img \d+" mar"#,
            r"regex:^(a|b)\d+$",
            "tamanho:> 1 gb",
            "contém:<*.rs !teste>",
            r"dentro:c:\fotos",
            "maiusculas:<Foto|Praia>",
            "foto (1).jpg",
        ];
        let read = |text: &str| -> Vec<String> {
            let pieces = phrase::read(text);
            let show = |piece: &Piece| match piece {
                Piece::Term(t) => format!(
                    "{} {:?} {:?} {} {}",
                    t.text, t.what, t.how, t.is_not, t.is_or
                ),
                Piece::Open(open) => format!("{} {} {:?}", open.is_not, open.is_or, open.kin),
                Piece::Close(_) => ">".to_owned(),
            };
            pieces.iter().map(show).collect()
        };
        for text in all {
            for path in [r"C:\Docs\", r"D:\a (b)\!c d\"] {
                let long = with(text, Some(path));
                assert_eq!(folder(&long), Some(way(path)), "{long}");
                let (now, old) = (read(&long), read(&way(text)));
                assert_eq!(now.len(), old.len() + 1, "{long}");
                assert_eq!(now[..old.len()], old, "{long}");
                assert_eq!(with(&long, None).trim_end(), way(text), "{long}");
                assert_eq!(
                    with(&long, Some(r"E:\")),
                    with(text, Some(r"E:\")),
                    "{long}"
                );
            }
        }
    }

    /// What gets written must be read back here and by the search, with any name Windows accepts.
    #[test]
    fn what_is_written_is_what_the_search_understands() {
        let names = [
            "a", "a b", "ação", "a (x86)", "!a", "a;b", "a&b", "a'b", "a,b", "x=1", "#1 [a]",
        ];
        let only_here = ["quem?", "a*", "a|b", "<a>", "a:b", "ext:x"];
        let more = only_here.iter().filter(|_| IS_UNIX);
        for name in names.iter().chain(more) {
            for root in [r"C:\", r"\\nas\fotos\"] {
                let path = way(&format!(r"{root}{name}\"));
                let text = with("praia", Some(&path));
                assert_eq!(folder(&text).as_ref(), Some(&path), "{text}");
                let all = phrase::read(&text);
                assert_eq!(all.len(), 2, "{text}");
                let Piece::Term(last) = &all[1] else {
                    panic!("{text}")
                };
                assert_eq!((&last.text, last.what), (&path, None), "{text}");
                assert_eq!(last.how, How::default(), "{text}");
                assert!(!last.is_not && !last.is_or, "{text}");
            }
        }
    }

    #[test]
    fn whole_field_regex_still_applies_inside_the_folder() {
        let (regex, case) = (Manner::Regex, Manner::Case);
        let on = |all: &[Manner]| all.iter().fold(Manners::NONE, |now, m| now.toggled(*m));
        let docs = Some(r"C:\Docs\");
        let now = held(r"^img (a|b)\\", on(&[regex, case]), docs);
        assert_eq!(now.0, way(r#"case:regex:"^img (a|b)\\" C:\Docs\ "#));
        assert_eq!(now.1, Manners::NONE);
        assert_eq!(folder(&now.0), docs.map(way));
        assert_eq!(
            held("", on(&[regex]), docs),
            (way(r"C:\Docs\ "), Manners::NONE)
        );
        // With no folder to put in, the regular expression stays as it is.
        let bare = held(r"C:\\Docs\\", on(&[regex]), None);
        assert_eq!(bare, (way(r"C:\\Docs\\"), on(&[regex])));
        let other = held("Praia", on(&[case]), docs);
        assert_eq!(other, (way(r"Praia C:\Docs\ "), on(&[case])));
    }

    #[test]
    fn same_folder_with_different_case() {
        let is_one = is_same(Some(r"C:\Fotos\"), Some(r"c:\fotos\"));
        assert_eq!(is_one, !IS_UNIX);
        assert!(is_same(None, None));
        assert!(!is_same(Some(r"C:\"), None));
    }
}
