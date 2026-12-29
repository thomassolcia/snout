//! O README e as páginas de `docs` se apontam o tempo todo. Um link quebrado só apareceria para quem clicasse nele.

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn pages() -> HashMap<PathBuf, String> {
    let docs = fs::read_dir(root().join("docs")).unwrap();
    docs.map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "md"))
        .chain([root().join("README.md")])
        .map(|path| {
            let text = fs::read_to_string(&path).unwrap();
            (path.canonicalize().unwrap(), text)
        })
        .collect()
}

/// O que vem depois de `](`, `src="` e `href="`, sem contar os blocos de código.
fn targets(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    for (at, block) in text.split("```").enumerate() {
        if at % 2 == 1 {
            continue;
        }
        for (open, close) in [("](", ')'), ("src=\"", '"'), ("href=\"", '"')] {
            let found = block.split(open).skip(1);
            out.extend(found.filter_map(|rest| rest.split_once(close)).map(|p| p.0));
        }
    }
    out
}

/// O nome que o GitHub dá a cada título.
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
fn links_e_imagens_existem() {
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
    // Uma página ou uma foto que ninguém cita é uma sobra.
    for entry in fs::read_dir(root().join("docs")).unwrap() {
        let path = entry.unwrap().path().canonicalize().unwrap();
        assert!(shown.contains(&path), "ninguém cita {}", path.display());
    }
}

#[test]
fn versao_do_topo_e_a_do_programa() {
    let page = fs::read_to_string(root().join("README.md")).unwrap();
    let version = env!("CARGO_PKG_VERSION");
    assert!(page.contains(&format!("alt=\"Versão {version}\"")));
    assert!(page.contains(&format!("vers%C3%A3o-{version}-")));
}
