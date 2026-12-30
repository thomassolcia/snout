//! The tabs: switching searches without losing what was in each one.

use super::*;
use crate::shelf::Tabbing;

fn names(stage: &Stage) -> Vec<String> {
    let count = stage.window.places.tabs.len();
    (0..count).map(|at| stage.window.tab_name(at)).collect()
}

/// The service's answer for the tab that came to the front.
fn answer(stage: &mut Stage, total: u32) {
    stage.window.choice.forget();
    stage.window.top = 0.0;
    stage.fill(total);
    stage.window.restore_tab();
    stage.draw();
}

#[test]
fn tab_returns_with_search_filter_scroll_and_item() {
    let mut stage = Stage::new("abas", 100);
    let high = stage.window.places.field.y;
    assert!(stage.window.places.tabs.is_empty());
    stage.window.write("praia");
    stage.window.only_kind(Some(Kind::Picture));
    stage.fill(100);
    stage.window.choice.only_at(40);
    stage.window.settle();
    stage.window.reveal(60);
    let top = stage.window.top;
    assert!(top > 0.0);
    let first = stage.window.first_shown();
    stage.window.run(Command::Tab(Tabbing::New));
    let now = &stage.window;
    assert_eq!(
        (&*now.field.text, now.kind, now.focus),
        ("", None, Focus::Field)
    );
    assert_eq!(
        names(&stage),
        ["praia".to_owned(), plain(text().filters[0])]
    );
    // The strip makes room above the field.
    assert!(stage.window.places.field.y > high);
    answer(&mut stage, 7);
    assert!(stage.window.choice.is_empty() && stage.window.top == 0.0);
    stage.window.write("serra");
    stage.window.go_to_tab(0);
    let now = &stage.window;
    assert_eq!((&*now.field.text, now.kind), ("praia", Some(Kind::Picture)));
    assert!(now.field.marked().is_empty() && now.field.caret == 5);
    stage.window.edit(Typing::Undo);
    assert_eq!(
        stage.window.field.text, "praia",
        "undo belongs to the other tab"
    );
    answer(&mut stage, 100);
    assert_eq!(stage.window.choice.now.items.only(), Some(40));
    assert_eq!(stage.window.first_shown(), first);
    assert_eq!(names(&stage), ["praia", "serra"]);
}

/// Whoever switched tabs before the list arrived can't lose what it was going to put back.
#[test]
fn switching_fast_does_not_lose_the_selection() {
    let mut stage = Stage::new("abas-rapido", 50);
    stage.window.choice.all(50);
    stage.window.settle();
    stage.window.tab(Tabbing::New);
    stage.window.go_to_tab(0);
    // This one's list hasn't arrived yet.
    stage.window.go_to_tab(1);
    answer(&mut stage, 3);
    stage.window.go_to_tab(0);
    answer(&mut stage, 50);
    assert_eq!(stage.window.choice.now.items.len(), 50);
}

#[test]
fn keys_open_move_and_close() {
    const T: u32 = 20;
    const W: u32 = 17;
    let mut stage = Stage::new("abas-teclas", 3);
    stage.window.write("a");
    stage.with(key::CTRL, T);
    stage.window.write("b");
    stage.with(key::CTRL, T);
    stage.window.write("c");
    let all = |stage: &Stage| (names(stage).concat(), stage.window.shelf.at);
    assert_eq!(all(&stage), ("abc".to_owned(), 2));
    stage.with(key::CTRL, key::TAB);
    assert_eq!(all(&stage).1, 0);
    stage.with(key::BOTH, key::TAB);
    assert_eq!(all(&stage).1, 2);
    stage.with(key::CTRL, W);
    assert_eq!(all(&stage), ("ab".to_owned(), 1));
    stage.with(key::BOTH, T);
    assert_eq!(all(&stage), ("abc".to_owned(), 2));
    // The strip also gets the keyboard, and the arrows move along it.
    stage.with(key::SHIFT, key::TAB);
    assert_eq!(stage.window.focus, Focus::Tabs);
    stage.key(key::RIGHT);
    assert_eq!((all(&stage).1, stage.window.focus), (0, Focus::Tabs));
    let tree = stage.window.tree();
    let here = tree.focused().unwrap();
    assert_eq!((&*here.name, here.place), ("a", Some((1, 3))));
    stage.window.close_tab(1);
    stage.window.close_tab(1);
    assert!(stage.window.places.tabs.is_empty());
    assert_eq!(stage.window.focus, Focus::Field);
    assert!(!stage.window.is_over);
    stage.with(key::CTRL, W);
    assert!(
        stage.window.is_over,
        "closing the only one closes the window"
    );
}

#[test]
fn mouse_switches_closes_and_opens() {
    let mut stage = Stage::new("abas-mouse", 3);
    for text in ["a", "b", "c"] {
        if text != "a" {
            stage.window.tab(Tabbing::New);
        }
        stage.window.write(text);
    }
    stage.draw();
    let tab = |stage: &Stage, at: usize| stage.window.places.tabs[at];
    stage.click(tab(&stage, 0));
    assert_eq!(stage.window.shelf.at, 0);
    // The X is at the right end of the tab.
    let area = tab(&stage, 1);
    stage.click(Area {
        x: area.right() - area.h,
        w: area.h,
        ..area
    });
    assert_eq!(names(&stage), ["a", "c"]);
    // The middle button closes, but only if released on the same tab.
    let (from, to) = (tab(&stage, 1), tab(&stage, 0));
    stage.point(from);
    stage.hear(News::Press(Button::Middle));
    stage.point(to);
    stage.hear(News::Release(Button::Middle));
    assert_eq!(names(&stage), ["a", "c"]);
    stage.point(from);
    stage.hear(News::Press(Button::Middle));
    stage.hear(News::Release(Button::Middle));
    assert!(stage.window.places.tabs.is_empty());
    stage.window.tab(Tabbing::Reopen);
    stage.draw();
    stage.click(stage.window.places.plus);
    assert_eq!(names(&stage).len(), 3);
    // The right-button menu is about the tab that was clicked.
    stage.point(tab(&stage, 0));
    stage.hear(News::Press(Button::Right));
    assert_eq!((stage.window.shelf.at, stage.window.menus.len()), (0, 1));
}

#[test]
fn cut_off_name_gets_a_tooltip() {
    let mut stage = Stage::new("abas-dica", 3);
    let long = "um nome comprido o bastante para não caber em aba nenhuma";
    stage.window.write(long);
    stage.window.tab(Tabbing::New);
    stage.window.write("curto");
    stage.draw();
    let [first, second] = [0, 1].map(|at| stage.window.places.tabs[at]);
    stage.point(first);
    assert!(stage.window.tip.is_some());
    stage.point(second);
    assert!(stage.window.tip.is_none());
    // Twenty tabs still fit in the window.
    while stage.window.shelf.can(Tabbing::New) {
        stage.window.tab(Tabbing::New);
    }
    stage.draw();
    let places = &stage.window.places;
    assert_eq!(places.tabs.len(), 20);
    assert!(places.plus.right() <= stage.window.dots().0);
    assert!(!stage.window.state(Command::Tab(Tabbing::New)).0);
}
