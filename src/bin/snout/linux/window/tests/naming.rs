//! Renaming and deleting from the list, with real files in a folder of the test's own.

use super::super::super::trash::{Fault, Outcome};
use super::super::tree::Role;
use super::*;
use std::fs;
use std::path::PathBuf;

struct Shelf {
    stage: Stage,
    place: PathBuf,
}

impl Shelf {
    fn new(name: &str) -> Self {
        let place = std::env::temp_dir().join(format!("snout-{name}-{}", std::process::id()));
        _ = fs::remove_dir_all(&place);
        fs::create_dir_all(&place).unwrap();
        for file in ["foto 1.jpg", "foto 2.jpg", "foto 3.jpg"] {
            fs::write(place.join(file), file).unwrap();
        }
        let mut shelf = Self {
            stage: Stage::new(name, 0),
            place,
        };
        shelf.fill();
        shelf
    }

    /// The list with what is in the folder now.
    fn fill(&mut self) {
        let all = self.names();
        let folder = self.place.to_string_lossy().into_owned().into_bytes();
        let row = |name: &String| Row {
            folder: folder.clone(),
            name: name.clone().into_bytes(),
            ..Row::default()
        };
        let mut view = View::default();
        (view.status, view.serial, view.list) = (Status::Ready, self.stage.window.serial, 1);
        view.rows = all.iter().map(row).collect();
        view.total = all.len() as u32;
        self.stage.window.view = Arc::new(view);
        self.stage.draw();
    }

    fn names(&self) -> Vec<String> {
        let all = fs::read_dir(&self.place).unwrap();
        let name = |entry: std::io::Result<fs::DirEntry>| {
            entry.unwrap().file_name().into_string().unwrap()
        };
        let mut all: Vec<String> = all.map(name).collect();
        all.sort();
        all
    }

    /// Clicks an item and starts renaming it.
    fn edit(&mut self, at: i32) {
        self.stage.click(self.stage.row(at));
        self.stage.key(key::F2);
        assert!(self.stage.window.naming.is_some());
        self.stage.draw();
    }
}

impl Drop for Shelf {
    fn drop(&mut self) {
        _ = fs::remove_dir_all(&self.place);
    }
}

#[test]
fn f2_renames_without_the_extension() {
    let mut shelf = Shelf::new("f2");
    let home = shelf.stage.window.home.clone();
    let count = |shelf: &Shelf, name: &str| {
        let path = shelf.place.join(name);
        runs::get(&home, path.as_os_str().as_encoded_bytes()).count
    };
    let old = shelf.place.join("foto 2.jpg");
    runs::add(&home, [old.as_os_str().as_encoded_bytes()]).unwrap();
    shelf.edit(1);
    let serial = shelf.stage.window.serial;
    let pen = shelf.stage.window.pen().0;
    assert_eq!((pen.text.as_str(), pen.chosen()), ("foto 2.jpg", "foto 2"));
    for letter in [key::A, key::SLASH, key::C] {
        shelf.stage.key(letter);
    }
    assert_eq!(shelf.stage.window.pen().0.text, "ac.jpg");
    shelf.stage.key(key::ENTER);
    assert_eq!(shelf.names(), ["ac.jpg", "foto 1.jpg", "foto 3.jpg"]);
    assert_eq!(
        ["foto 2.jpg", "ac.jpg"].map(|name| count(&shelf, name)),
        [0, 1]
    );
    // The search has nothing to do with it.
    let window = &shelf.stage.window;
    assert!(window.naming.is_none() && window.panel.is_none());
    assert_eq!((window.field.text.as_str(), window.serial), ("", serial));
}

#[test]
fn esc_and_empty_name_leave_it_as_it_was() {
    let mut shelf = Shelf::new("desiste");
    shelf.edit(0);
    shelf.stage.key(key::A);
    shelf.stage.key(key::ESC);
    assert!(shelf.stage.window.naming.is_none() && !shelf.stage.window.is_over);
    shelf.fill();
    shelf.edit(0);
    shelf.stage.with(key::CTRL, key::A);
    shelf.stage.key(key::BACK);
    assert_eq!(shelf.stage.window.pen().0.text, "");
    shelf.stage.key(key::ENTER);
    assert_eq!(shelf.names(), ["foto 1.jpg", "foto 2.jpg", "foto 3.jpg"]);
    assert!(shelf.stage.window.panel.is_none());
}

#[test]
fn name_that_already_exists_is_explained() {
    let mut shelf = Shelf::new("existe");
    shelf.edit(0);
    shelf.stage.with(key::CTRL, key::A);
    let other = "foto 2.jpg".to_owned();
    shelf.stage.hear(News::Pasted(other));
    shelf.stage.key(key::ENTER);
    let panel = shelf.stage.window.panel.as_ref().unwrap();
    assert!(panel.words().1.contains("“foto 2.jpg”"));
    let kept = fs::read_to_string(shelf.place.join("foto 2.jpg")).unwrap();
    assert_eq!((kept.as_str(), shelf.names().len()), ("foto 2.jpg", 3));
}

#[test]
fn clicking_elsewhere_counts_as_enter() {
    let mut shelf = Shelf::new("clique");
    shelf.edit(0);
    // Inside the box the click belongs to its text.
    let name = shelf.stage.window.places.name;
    shelf.stage.click(name);
    assert_eq!(shelf.stage.window.hover, Spot::Name);
    assert!(shelf.stage.window.naming.is_some());
    assert!(shelf.stage.window.pen().0.marked().is_empty());
    // The right button opens the text menu, and picking in it stays in the same edit.
    shelf.stage.hear(News::Press(Button::Right));
    assert_eq!(shelf.stage.window.menus.len(), 1);
    shelf.stage.key(key::END);
    shelf.stage.key(key::ENTER);
    let pen = shelf.stage.window.pen().0;
    assert_eq!(pen.chosen(), "foto 1.jpg");
    shelf.stage.key(key::Z);
    shelf.stage.click(shelf.stage.row(2));
    assert!(shelf.stage.window.naming.is_none());
    assert_eq!(shelf.names(), ["foto 2.jpg", "foto 3.jpg", "z"]);
}

/// With the editing open the list doesn't update. Whoever went to another program would come back to an old list.
#[test]
fn leaving_the_window_counts_as_enter() {
    let mut shelf = Shelf::new("sair");
    let state = |is_active| News::State {
        is_active,
        is_wide: false,
        is_full: false,
    };
    shelf.edit(0);
    shelf.stage.key(key::A);
    // With a menu open it is the menu that gets the keyboard, and the editing goes on behind.
    shelf.stage.click(shelf.stage.window.places.name);
    shelf.stage.hear(News::Press(Button::Right));
    shelf.stage.hear(state(false));
    assert!(shelf.stage.window.naming.is_some());
    shelf.stage.hear(state(true));
    shelf.stage.key(key::ESC);
    shelf.stage.hear(state(false));
    assert!(shelf.stage.window.naming.is_none());
    assert_eq!(shelf.names(), ["a.jpg", "foto 2.jpg", "foto 3.jpg"]);
    shelf.fill();
    shelf.stage.hear(state(true));
    shelf.edit(1);
    shelf.stage.key(key::Z);
    shelf.stage.hear(News::Close);
    assert_eq!(shelf.names(), ["a.jpg", "foto 3.jpg", "z.jpg"]);
}

#[test]
fn box_sits_over_the_name_and_letters_stay_in_place() {
    let mut shelf = Shelf::new("caixa");
    for zoom in [120, 180] {
        shelf.stage.hear(News::Zoom(zoom));
        shelf.fill();
        shelf.edit(1);
        let window = &shelf.stage.window;
        let (name, row) = (window.places.name, shelf.stage.row(1));
        assert!(
            name.y >= row.y && name.below() <= row.below(),
            "{name:?} {row:?}"
        );
        let start = window.px(MARGIN) + window.px(SYMBOL + SMALL);
        assert_eq!(window.caret(0), start as f32);
        assert!(name.right() <= window.places.columns[0].1.right());
        shelf.stage.key(key::ESC);
    }
}

/// What changes on disk while someone types can't swap the item under the name.
#[test]
fn list_waits_for_the_editing_to_end() {
    let mut shelf = Shelf::new("espera");
    shelf.edit(1);
    let list = shelf.stage.window.view.clone();
    shelf.stage.window.arrived();
    assert!(Arc::ptr_eq(&list, &shelf.stage.window.view));
    let top = shelf.stage.window.top;
    shelf.stage.hear(News::Wheel(5.0));
    assert_eq!(shelf.stage.window.top, top);
    shelf.stage.key(key::ESC);
    assert!(!Arc::ptr_eq(&list, &shelf.stage.window.view));
}

#[test]
fn del_only_deletes_with_the_keyboard_on_the_list() {
    let mut stage = Stage::new("del", 5);
    // The arrows select an item, and Del still belongs to the text.
    stage.key(key::A);
    stage.fill(5);
    stage.key(key::DOWN);
    stage.key(key::HOME);
    stage.wishes();
    stage.key(key::DEL);
    assert_eq!(stage.window.field.text, "");
    stage.fill(5);
    stage.key(key::DOWN);
    stage.key(key::TAB);
    stage.key(key::DEL);
    stage.with(key::SHIFT, key::DEL);
    let is_away = |wish: &Wish| matches!(wish, Wish::Away(..));
    assert!(!stage.wishes().iter().any(is_away) && stage.window.panel.is_none());
    stage.key(key::TAB);
    stage.key(key::DEL);
    let away = stage.wishes().into_iter().find(is_away).unwrap();
    assert!(matches!(away, Wish::Away(rows, false) if rows.len() == 1));
    // For good, only after answering yes.
    stage.with(key::SHIFT, key::DEL);
    assert!(!stage.wishes().iter().any(is_away));
    assert!(stage.window.panel.is_some());
    stage.key(key::ESC);
    assert!(!stage.wishes().iter().any(is_away));
    stage.with(key::SHIFT, key::DEL);
    stage.key(key::ENTER);
    let away = stage.wishes().into_iter().find(is_away).unwrap();
    assert!(matches!(away, Wish::Away(rows, true) if rows.len() == 1));
}

#[test]
fn items_without_trash_are_asked_about_and_rest_explained() {
    let mut stage = Stage::new("sem-lixeira", 5);
    let row = |name: &str| Row {
        folder: b"/media/pen".to_vec(),
        name: name.into(),
        ..Row::default()
    };
    let out = |done, left| Outcome {
        is_forever: false,
        done,
        left,
    };
    stage.hear(News::Away(out(2, vec![])));
    assert_eq!(stage.window.note(), text().binned[1].replace('*', "2"));
    stage.hear(News::Away(out(0, vec![(row("a"), Fault::NoTrash)])));
    assert_eq!(
        stage.window.panel.as_ref().unwrap().words().0,
        text().no_trash
    );
    stage.key(key::ENTER);
    let away = Wish::Away(vec![row("a")], true);
    assert!(stage.wishes().contains(&away));
    // With another reason in the mix, nothing is offered.
    let left = vec![(row("a"), Fault::NoTrash), (row("b"), Fault::HasDisk)];
    stage.hear(News::Away(out(0, left)));
    stage.key(key::ENTER);
    assert!(
        stage
            .wishes()
            .iter()
            .all(|wish| !matches!(wish, Wish::Away(..)))
    );
}

#[test]
fn root_and_several_items_are_not_renamed() {
    let mut stage = Stage::new("raiz", 5);
    stage.key(key::TAB);
    stage.key(key::TAB);
    stage.with(key::CTRL, key::A);
    stage.key(key::F2);
    assert!(stage.window.naming.is_none());
    let mut view = (*stage.window.view).clone();
    view.rows[0] = Row {
        is_dir: true,
        ..Row::default()
    };
    stage.window.view = Arc::new(view);
    stage.click(stage.row(0));
    stage.key(key::F2);
    assert!(stage.window.naming.is_none());
    stage.with(key::SHIFT, key::DEL);
    assert!(stage.window.panel.is_none());
    let tree = stage.window.tree();
    assert!(
        tree.nodes
            .iter()
            .filter(|node| node.role == Role::Field)
            .count()
            == 1
    );
}
