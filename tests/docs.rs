//! The README and the pages in `docs` point to each other all the time, in English and in Portuguese. A broken link would only show up to whoever clicked it.

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

const READMES: [&str; 2] = ["README.md", "README.pt-BR.md"];
const GUIDES: [&str; 2] = ["CONTRIBUTING.md", "CONTRIBUTING.pt-BR.md"];

/// Each page of `docs` and the one that says the same in `docs/pt-BR`.
const PAIRS: [(&str, &str); 8] = [
    ("design.md", "design.md"),
    ("features.md", "recursos.md"),
    ("how-it-works.md", "como-funciona.md"),
    ("limits.md", "limites.md"),
    ("linux.md", "linux.md"),
    ("measurements.md", "medidas.md"),
    ("search.md", "busca.md"),
    ("shortcuts.md", "teclas.md"),
];

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

/// The pages and the pictures, in both languages.
fn files() -> impl Iterator<Item = PathBuf> {
    ["docs", "docs/pt-BR"]
        .into_iter()
        .flat_map(|folder| fs::read_dir(root().join(folder)).unwrap())
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_file())
}

fn is_page(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext == "md")
}

fn pages() -> HashMap<PathBuf, String> {
    files()
        .filter(|path| is_page(path))
        .chain(READMES.map(|name| root().join(name)))
        .chain(GUIDES.map(|name| root().join(name)))
        .map(|path| {
            let text = fs::read_to_string(&path).unwrap();
            (path.canonicalize().unwrap(), text)
        })
        .collect()
}

/// What comes after `](`, `src="`, `srcset="` and `href="`, not counting the code blocks.
fn targets(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    for (at, block) in text.split("```").enumerate() {
        if at % 2 == 1 {
            continue;
        }
        for (open, close) in [
            ("](", ')'),
            ("src=\"", '"'),
            ("srcset=\"", '"'),
            ("href=\"", '"'),
        ] {
            let found = block.split(open).skip(1);
            out.extend(found.filter_map(|rest| rest.split_once(close)).map(|p| p.0));
        }
    }
    out
}

/// The name GitHub gives each heading.
fn anchors(text: &str) -> BTreeSet<String> {
    text.lines()
        .filter(|line| line.starts_with('#'))
        .map(|line| {
            let title = line.trim_start_matches('#').trim().to_lowercase();
            let kept = title
                .chars()
                .filter(|c| c.is_alphanumeric() || " -_".contains(*c));
            kept.map(|c| if c == ' ' { '-' } else { c }).collect()
        })
        .collect()
}

#[test]
fn links_and_images_exist() {
    let pages = pages();
    let mut shown = BTreeSet::new();
    for (page, text) in &pages {
        for target in targets(text) {
            if target.starts_with("https://") {
                continue;
            }
            let (file, anchor) = target.split_once('#').unwrap_or((target, ""));
            let to = if file.is_empty() {
                page.clone()
            } else {
                let to = page.parent().unwrap().join(file);
                to.canonicalize()
                    .unwrap_or_else(|_| panic!("{}: {target}", page.display()))
            };
            if !anchor.is_empty() {
                let known = anchors(&pages[&to]);
                assert!(known.contains(anchor), "{}: {target}", page.display());
            }
            shown.insert(to);
        }
    }
    // A page or a picture nobody cites is a leftover.
    for path in files() {
        let path = path.canonicalize().unwrap();
        assert!(shown.contains(&path), "nobody mentions {}", path.display());
    }
}

/// What a page is made of, without the words: its headings, tables, pictures and blocks of code.
fn shape(text: &str) -> [usize; 6] {
    let lines = |start: &str| text.lines().filter(|line| line.starts_with(start)).count();
    ["# ", "## ", "### ", "| ", "![", "```"].map(lines)
}

/// Whoever changes a page in one language has to remember the other.
#[test]
fn both_languages_have_the_same_pages() {
    let read = |path: PathBuf| fs::read_to_string(path).unwrap();
    let docs = root().join("docs");
    for (english, portuguese) in PAIRS {
        let other = read(docs.join("pt-BR").join(portuguese));
        assert_eq!(shape(&read(docs.join(english))), shape(&other), "{english}");
    }
    for pair in [READMES, GUIDES] {
        let [english, portuguese] = pair.map(|name| shape(&read(root().join(name))));
        assert_eq!(english, portuguese, "{}", pair[0]);
    }
    assert_eq!(
        files().filter(|path| is_page(path)).count(),
        PAIRS.len() * 2
    );
}

#[test]
fn version_at_the_top_is_the_programs() {
    let version = env!("CARGO_PKG_VERSION");
    let words = [("Version", "version"), ("Versão", "vers%C3%A3o")];
    for (name, (word, badge)) in READMES.into_iter().zip(words) {
        let page = fs::read_to_string(root().join(name)).unwrap();
        assert!(
            page.contains(&format!("alt=\"{word} {version}\"")),
            "{name}"
        );
        assert!(page.contains(&format!("{badge}-{version}-")), "{name}");
    }
}
