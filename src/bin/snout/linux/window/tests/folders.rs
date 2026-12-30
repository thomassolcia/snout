//! The folder tree: the field and the tree always say the same folder.

use super::super::super::branches::Root;
use super::super::folders::{Arrival, Part};
use super::*;
use crate::branches::Branch;
use crate::tastes::{Taste, Tastes};
use std::time::Duration;

fn root(path: &str, is_home: bool) -> Root {
    Root {
        path: path.to_owned(),
        label: path
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap()
            .to_owned(),
        is_home,
    }
}

fn branches(names: &[&str]) -> Vec<Branch> {
    let branch = |name: &&str| Branch {
        name: name.trim_end_matches('/').to_owned(),
        opens: name.ends_with('/'),
    };
    names.iter().map(branch).collect()
}

/// A window with the tree open and its starting points already in place.
fn planted(name: &str) -> Stage {
    let home = TestKey::new(name);
    Tastes::keep(&home.0, Taste::Folders, true).unwrap();
    let mut stage = Stage::at(home, name, 5);
    // The real read of this computer arrives by another path, and isn't heard here.
    let all = vec![
        root("/casa/ana/", true),
        root("/", false),
        root("/pen/", false),
    ];
    stage.hear(News::Folders(Arrival::Roots(all)));
    stage.draw();
    stage
}

fn lines(stage: &Stage) -> Vec<String> {
    let tree = stage.window.folders.as_ref().unwrap();
    let line = |line: &super::super::folders::Line| {
        let dots = "·".repeat(line.depth.into());
        format!("{dots}{}", line.name)
    };
    tree.lines.iter().map(line).collect()
}

/// The answer to the request a line made when it opened.
fn grow(stage: &mut Stage, at: usize, names: &[&str]) {
    let id = stage.window.folders.as_ref().unwrap().lines[at].id;
    stage.hear(News::Folders(Arrival::Level(id, branches(names), 0)));
    stage.draw();
}

fn chosen(stage: &Stage) -> Option<String> {
    let tree = stage.window.folders.as_ref().unwrap();
    tree.chosen().map(|at| tree.lines[at].name.clone())
}

fn row(stage: &Stage, at: usize) -> Area {
    let (tree, high) = (stage.window.places.tree, stage.window.px(ROW));
    Area::new(tree.x + 100, tree.y + high * at as i32, 20, high)
}

/// The arrow of a line with none above it.
fn arrow(stage: &Stage, at: usize) -> Area {
    let (area, side) = (row(stage, at), stage.window.px(SYMBOL));
    Area::new(stage.window.px(TIGHT), area.y, side, area.h)
}

#[test]
fn clicking_a_folder_writes_the_path_and_the_first_unpins() {
    let mut stage = planted("arvore-clique");
    let all = [text().all_folders, "ana", "", "pen"];
    assert_eq!(lines(&stage), all);
    assert_eq!(chosen(&stage).as_deref(), Some(text().all_folders));
    stage.window.write("praia");
    stage.click(row(&stage, 1));
    assert_eq!(stage.window.field.text, "praia /casa/ana/ ");
    assert_eq!(
        (chosen(&stage).as_deref(), stage.window.focus),
        (Some("ana"), Focus::Folders)
    );
    // The arrow opens without changing the search.
    stage.click(arrow(&stage, 1));
    grow(&mut stage, 1, &["Fotos/", "Meus vídeos", ".config"]);
    assert_eq!(stage.window.field.text, "praia /casa/ana/ ");
    assert_eq!(
        lines(&stage)[1..5],
        ["ana", "·Fotos", "·Meus vídeos", "·.config"]
    );
    stage.click(row(&stage, 3));
    assert_eq!(stage.window.field.text, "praia \"/casa/ana/Meus vídeos/\" ");
    stage.click(row(&stage, 0));
    assert_eq!(stage.window.field.text, "praia ");
    // Two clicks open and close.
    let area = row(&stage, 1);
    stage.click(area);
    stage.click(area);
    assert_eq!(lines(&stage), all);
}

#[test]
fn typing_a_folder_takes_the_tree_to_it() {
    let mut stage = planted("arvore-segue");
    stage.window.write("praia /casa/ana/Fotos/2024/ ");
    assert_eq!(chosen(&stage).as_deref(), Some(text().all_folders));
    grow(&mut stage, 1, &["Docs", "Fotos/"]);
    // The next level has already been asked for.
    grow(&mut stage, 3, &["2023", "2024"]);
    assert_eq!(chosen(&stage).as_deref(), Some("2024"));
    // A name with only the case changed is another folder, and none gets marked.
    stage.window.write("/casa/ana/fotos/ ");
    assert_eq!(chosen(&stage), None);
    stage.window.write("praia");
    assert_eq!(chosen(&stage).as_deref(), Some(text().all_folders));
    // Closing a level leaves the mark on its line, and the search as it is.
    stage.window.write("/casa/ana/Fotos/2023/");
    stage.window.toggle_folder(1);
    assert_eq!(chosen(&stage).as_deref(), Some("ana"));
    assert_eq!(stage.window.field.text, "/casa/ana/Fotos/2023/");
    stage.click(row(&stage, 1));
    assert_eq!(stage.window.field.text, "/casa/ana/ ");
}

#[test]
fn arrows_move_through_the_tree_and_leave_files_alone() {
    let mut stage = planted("arvore-teclas");
    stage.window.choice.only_at(2);
    stage.window.settle();
    stage.window.focus = Focus::Filters;
    stage.key(key::TAB);
    assert_eq!(stage.window.focus, Focus::Folders);
    stage.key(key::DOWN);
    assert_eq!(stage.window.field.text, "/casa/ana/ ");
    stage.key(key::RIGHT);
    grow(&mut stage, 1, &["Docs/", "Fotos"]);
    stage.key(key::RIGHT);
    assert_eq!(stage.window.field.text, "/casa/ana/Docs/ ");
    stage.key(key::LEFT);
    assert_eq!(stage.window.field.text, "/casa/ana/ ");
    let tree = stage.window.tree();
    let here = tree.focused().unwrap();
    assert_eq!((&*here.name, here.level), ("ana", Some(1)));
    assert_ne!(here.states & super::super::tree::is::EXPANDED, 0);
    // A Delete here would erase what is selected in the list.
    stage.window.wishes.clear();
    stage.key(key::DEL);
    assert!(stage.window.panel.is_none());
    assert!(
        !stage
            .window
            .wishes
            .iter()
            .any(|w| matches!(w, Wish::Away(..)))
    );
    stage.key(key::ENTER);
    assert_eq!(stage.window.focus, Focus::List);
}

#[test]
fn arriving_usb_stick_comes_in_and_open_folders_stay() {
    let mut stage = planted("arvore-discos");
    stage.window.toggle_folder(1);
    grow(&mut stage, 1, &["Fotos"]);
    let all = vec![
        root("/casa/ana/", true),
        root("/", false),
        root("/novo/", false),
    ];
    stage.hear(News::Folders(Arrival::Roots(all)));
    assert_eq!(lines(&stage)[1..], ["ana", "·Fotos", "", "novo"]);
    // An answer for a line that is already gone doesn't go anywhere.
    stage.hear(News::Folders(Arrival::Level(4, branches(&["Nada"]), 0)));
    assert_eq!(lines(&stage).len(), 5);
}

#[test]
fn large_level_says_how_many_are_missing_and_tree_scrolls() {
    let mut stage = planted("arvore-grande");
    stage.window.toggle_folder(1);
    let names: Vec<String> = (0..200).map(|at| format!("pasta {at}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let id = stage.window.folders.as_ref().unwrap().lines[1].id;
    stage.hear(News::Folders(Arrival::Level(id, branches(&names), 1200)));
    let tree = stage.window.folders.as_ref().unwrap();
    let rest = &tree.lines[202];
    assert_eq!(rest.part, Part::Rest);
    assert!(rest.name.contains("200") && !rest.name.contains('*'));
    // The wheel over it doesn't touch the list.
    stage.point(row(&stage, 3));
    let top = stage.window.top;
    stage.hear(News::Wheel(3.0));
    assert_eq!(
        (stage.window.seen_folders().start, stage.window.top),
        (3, top)
    );
    // The line that only counts how many are missing is skipped.
    stage.window.focus = Focus::Folders;
    stage.window.pick_folder(201);
    assert!(stage.window.seen_folders().contains(&201));
    stage.key(key::DOWN);
    assert_eq!(chosen(&stage).as_deref(), Some(""));
    stage.key(key::UP);
    assert_eq!(chosen(&stage).as_deref(), Some("pasta 199"));
}

#[test]
fn tree_shares_the_window_and_hides_when_narrow() {
    let mut stage = planted("arvore-lugar");
    let places = &stage.window.places;
    assert_eq!(
        (places.tree.w, places.list.x, places.head.x),
        (240, 240, 240)
    );
    assert_eq!(places.columns[0].1.x, 240);
    assert_eq!(places.list.right(), places.foot.w);
    // The edge changes the width, and the list is never squeezed.
    let edge = Area::new(places.tree.right() - 4, places.tree.y + 200, 1, 1);
    stage.point(edge);
    stage.hear(News::Press(Button::Left));
    stage.hear(News::Point(0, 400.0, 300.0));
    assert!((395..=405).contains(&stage.window.places.tree.w));
    stage.hear(News::Point(0, 2000.0, 300.0));
    assert_eq!(stage.window.places.list.w, LIST_LEAST);
    stage.hear(News::Release(Button::Left));
    stage.window.focus = Focus::Folders;
    stage.window.settings.has_pane = true;
    stage.hear(News::Size(0, LEAST_SIZE.0, 500));
    assert_eq!(stage.window.places.tree.w, 0);
    assert_eq!(stage.window.focus, Focus::Field);
    // Turning it off removes the tree from memory.
    stage.hear(News::Size(0, 1200, 600));
    stage.window.run(Command::Taste(Taste::Folders));
    assert!(stage.window.folders.is_none() && stage.window.places.tree.w == 0);
}

/// The real read, of this computer, from the request to the line on screen.
#[test]
fn real_folder_appears_inside_the_root() {
    let mut stage = planted("arvore-real");
    while stage.letters.try_recv().is_ok() {}
    stage.window.write("/usr/share/ ");
    for _ in 0..200 {
        while let Ok(news) = stage.letters.recv_timeout(Duration::from_millis(20)) {
            stage.hear(news);
        }
        if chosen(&stage).as_deref() == Some("share") {
            return;
        }
    }
    panic!("the tree stopped at {:?}", chosen(&stage));
}
