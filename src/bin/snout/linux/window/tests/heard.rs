//! The window as told to whoever hears it: each part with its name, and activating it that way does the same as a click.

use super::super::tree::{FIELD, Role, Touch, Tree, WINDOW, is};
use super::*;
use std::collections::HashSet;

fn focused(stage: &Stage) -> (Role, String) {
    let tree = stage.window.tree();
    let node = tree.focused().unwrap();
    assert_ne!(node.states & is::FOCUSED, 0);
    (node.role, node.name.clone())
}

/// The first thing with this role and this name, or start of a name.
fn touch(tree: &Tree, role: Role, name: &str) -> Touch {
    let mut all = tree.nodes.iter();
    let node = all.find(|node| node.role == role && node.name.starts_with(name));
    node.and_then(|node| node.touch).unwrap()
}

fn is_whole(stage: &Stage) {
    let tree = stage.window.tree();
    let mut ids = HashSet::new();
    let window = tree.nodes[WINDOW].area;
    for (at, node) in tree.nodes.iter().enumerate() {
        assert!(ids.insert(node.id.as_str()), "{} shows up twice", node.id);
        assert!(node.parent < at || at == 0, "{}", node.id);
        assert!(node.touch.is_none() || !node.name.is_empty(), "{}", node.id);
        assert!(!node.name.contains(['&', '\n']), "{}", node.name);
        let path = |letter: char| letter.is_ascii_alphanumeric() || "/_".contains(letter);
        assert!(
            node.id.chars().all(path),
            "{} does not work as a path",
            node.id
        );
        // A menu goes past the edge of the window, and the columns, the list and the help scroll. The rest always fits.
        let is_free = ["menu/", "panel/"]
            .iter()
            .any(|start| node.id.starts_with(start))
            || matches!(node.role, Role::Row | Role::Column);
        if !is_free {
            let area = node.area;
            assert!(area.x >= 0 && area.right() <= window.w, "{}", node.id);
            assert!(area.y >= 0 && area.below() <= window.h, "{}", node.id);
        }
    }
}

#[test]
fn everything_activatable_has_a_name_and_a_place_of_its_own() {
    let mut stage = Stage::new("nomes", 500);
    for zoom in [120, 180] {
        stage.hear(News::Zoom(zoom));
        for size in [LEAST_SIZE, FIRST_SIZE] {
            stage.hear(News::Size(0, size.0, size.1));
            is_whole(&stage);
            for title in 0..stage.window.places.bar.len() {
                stage.window.touch(Touch::Press(Spot::Bar(title)));
                stage.draw();
                assert_eq!(stage.window.menus.len(), 1);
                is_whole(&stage);
            }
            stage.key(key::ESC);
            stage.key(key::ESC);
            stage.key(key::F1);
            stage.draw();
            is_whole(&stage);
            stage.key(key::ESC);
        }
    }
}

#[test]
fn keyboard_is_always_on_something_with_a_name() {
    let mut stage = Stage::new("teclado", 50);
    let t = text();
    assert_eq!(focused(&stage), (Role::Field, t.hint.to_owned()));
    // The arrows select in the list without taking the keyboard out of the field.
    stage.key(key::DOWN);
    assert_eq!(focused(&stage).0, Role::Field);
    let said = stage.window.tree().said;
    assert!(said.picked.unwrap().starts_with("foto 0.jpg, "));
    stage.key(key::TAB);
    assert_eq!(focused(&stage).0, Role::Tab);
    stage.key(key::TAB);
    assert_eq!(focused(&stage), (Role::Row, "foto 0.jpg".to_owned()));
    assert_eq!(stage.window.tree().said.picked, None);
    stage.key(key::DOWN);
    assert_eq!(focused(&stage), (Role::Row, "foto 1.jpg".to_owned()));
    stage.with(key::ALT, key::E);
    assert_eq!(focused(&stage).0, Role::MenuItem);
    stage.key(key::ESC);
    stage.key(key::ESC);
    stage.key(key::F1);
    assert_eq!(focused(&stage).0, Role::Button);
    stage.key(key::ESC);
    assert_eq!(focused(&stage).0, Role::Row);
    // With the window behind another, the keyboard isn't its own.
    stage.hear(News::State {
        is_active: false,
        is_wide: false,
        is_full: false,
    });
    assert!(stage.window.tree().focused().is_none());
}

#[test]
fn activating_through_the_reader_does_what_a_click_does() {
    let mut stage = Stage::new("acionar", 50);
    let tab = plain(&menu::filter_name(text(), Some(Kind::Document)));
    let tab = touch(&stage.window.tree(), Role::Tab, &tab);
    stage.window.touch(tab);
    assert_eq!(stage.window.kind, Some(Kind::Document));
    stage.fill(50);
    let head = touch(&stage.window.tree(), Role::Column, &line::title(line::SIZE));
    stage.window.touch(head);
    assert_eq!(stage.window.settings.order, ORDER_OF[line::SIZE]);
    stage.fill(50);
    let row = touch(&stage.window.tree(), Role::Row, "foto 2.jpg");
    stage.window.point_at(row);
    assert_eq!(stage.window.choice.now.items.only(), Some(2));
    assert!(stage.window.has_focus(Focus::List));
    // An open menu sends out the same request a click would.
    stage.window.touch(Touch::Press(Spot::Bar(5)));
    let tree = stage.window.tree();
    let node = tree.nodes.iter().find(|node| node.keys.contains("F1"));
    let help = node.and_then(|node| node.touch).unwrap();
    stage.window.touch(help);
    assert!(stage.window.panel.is_some() && stage.window.menus.is_empty());
    // With the pane in front, what is behind it waits.
    stage.window.touch(tab);
    stage.window.touch(Touch::Press(Spot::Column(line::NAME)));
    assert_eq!(stage.window.settings.order, ORDER_OF[line::SIZE]);
    stage.window.touch(Touch::Press(Spot::Panel(0)));
    assert!(stage.window.panel.is_none());
}

#[test]
fn item_scrolled_out_of_view_stays_in_the_listeners_list() {
    let mut stage = Stage::new("longe", 150);
    stage.key(key::TAB);
    stage.key(key::TAB);
    stage.key(key::DOWN);
    stage.point(stage.row(3));
    for _ in 0..10 {
        stage.hear(News::Wheel(10.0));
    }
    assert!(stage.window.top > 1000.0);
    assert_eq!(focused(&stage).0, Role::Row);
    let tree = stage.window.tree();
    let node = tree.focused().unwrap();
    assert_eq!(node.place.unwrap().1, 150);
}

#[test]
fn field_written_by_the_reader_searches() {
    let mut stage = Stage::new("ditado", 5);
    let serial = stage.window.serial;
    stage.window.put_text(0..0, "serra dois");
    assert!(stage.window.serial > serial);
    stage.window.mark_text(0..5);
    let tree = stage.window.tree();
    assert_eq!(tree.text, "serra dois");
    assert_eq!(tree.marked, 0..5);
    let field = &tree.nodes[tree.find(FIELD).unwrap()];
    assert_ne!(field.states & is::EDITABLE, 0);
}
