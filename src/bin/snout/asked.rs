//! What came on the command line of whoever opened the window, the way it understands it.

#[cfg(windows)]
use crate::start::{self, Start};
use snout::command::Wish;
#[cfg(windows)]
use snout::command::{Place, Sort};
use snout::efu;
use std::path::{Path, PathBuf};

/// The saved list the user wants to see, if that is the case. A file dropped on the program arrives as if it were the search.
pub fn list(wish: &mut Wish) -> Option<PathBuf> {
    let list = wish.list.take();
    list.or_else(|| {
        let path = Path::new(wish.text.trim_matches('"'));
        let is_list = path.extension()?.eq_ignore_ascii_case(efu::EXTENSION);
        let path = (is_list && path.is_absolute()).then(|| path.to_owned());
        path.inspect(|_| wish.text.clear())
    })
}

#[cfg(windows)]
pub fn start(wish: Wish) -> Start {
    let (order, by) = match wish.sort {
        Some((Sort::By(order), is_descending)) => (Some((order, is_descending)), None),
        Some((Sort::Field(field), is_descending)) => (None, Some((field, is_descending))),
        None => (None, None),
    };
    Start {
        text: wish.manners.spelled(&wish.text),
        kind: wish.kind,
        order,
        by,
        place: match wish.place {
            Place::Here => start::Place::Here,
            Place::Tab => start::Place::Tab,
            Place::Window => start::Place::Window,
        },
        ..Start::default()
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use snout::command::read;
    use snout::kind::Kind;
    use snout::property::WIDTH;
    use snout::search::Order;

    #[test]
    fn command_line_becomes_the_window_request() {
        let asked = |line: &str| start(read(line).unwrap());
        assert_eq!(
            asked(r#""C:\Program Files\Snout\snout.exe""#),
            Start::default()
        );
        let line = r#"snout -path "C:\Meus dados" -filter imagens -sort size -new-window praia 🎉"#;
        assert_eq!(
            asked(line),
            Start {
                text: r#""C:\Meus dados\" praia 🎉"#.into(),
                kind: Some(Kind::Picture),
                order: Some((Order::Size, true)),
                by: None,
                place: start::Place::Window,
                options: false,
            }
        );
        assert_eq!(asked("snout -new-tab x").place, start::Place::Tab);
        // The window it will show up in may have another option turned on.
        assert_eq!(asked("snout -i -p Foto").text, "case:path:<Foto>");
        assert_eq!(asked("snout -sort width x").order, None);
        assert_eq!(
            asked("snout -sort width-descending x").by,
            Some((WIDTH.to_owned(), true))
        );
    }

    #[test]
    fn list_dropped_on_the_program_opens() {
        for (line, path, text) in [
            (
                r#"snout "C:\Meus dados\a.EFU""#,
                Some(r"C:\Meus dados\a.EFU"),
                "",
            ),
            (r"snout C:\a.efu", Some(r"C:\a.efu"), ""),
            (
                r#"snout -filelist "C:\a b.csv" foto"#,
                Some(r"C:\a b.csv"),
                "foto",
            ),
            ("snout a.efu", None, "a.efu"),
            ("snout *.efu", None, "*.efu"),
            ("snout", None, ""),
        ] {
            let mut wish = read(line).unwrap();
            assert_eq!(list(&mut wish).as_deref(), path.map(Path::new), "{line}");
            assert_eq!(wish.text, text);
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use snout::command::read_args;

    #[test]
    fn list_dropped_on_the_program_opens() {
        for (words, path, text) in [
            (
                &["/home/ana/Meus dados/a.EFU"][..],
                Some("/home/ana/Meus dados/a.EFU"),
                "",
            ),
            (&["-filelist", "/a b.csv", "foto"], Some("/a b.csv"), "foto"),
            (&["a.efu"], None, "a.efu"),
            (&[], None, ""),
        ] {
            let words = words.iter().map(|word| word.to_string());
            let mut wish = read_args(words).unwrap();
            assert_eq!(list(&mut wish).as_deref(), path.map(Path::new));
            assert_eq!(wish.text, text);
        }
    }
}
