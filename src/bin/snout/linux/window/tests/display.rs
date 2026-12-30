//! What each taste changes in the window.

use super::super::super::line::FOLDER;
use super::*;
use snout::units::Units;

fn turn(stage: &mut Stage, taste: Taste) {
    stage.window.run(Command::Taste(taste));
    stage.draw();
}

/// The window went to the back or came back to the front.
fn front(stage: &mut Stage, is_active: bool) {
    stage.hear(News::State {
        is_active,
        is_wide: false,
        is_full: false,
    });
}

#[test]
fn hidden_bar_shows_while_alt_uses_it() {
    let mut stage = Stage::new("gosto-barra", 5);
    let before = stage.window.places.bar.clone();
    turn(&mut stage, Taste::MenuBar);
    assert!(stage.window.places.bar.is_empty());
    stage.key(key::ALT);
    assert_eq!(stage.window.places.bar, before);
    stage.key(key::DOWN);
    assert_eq!(stage.window.open_title(), Some(0));
    assert_eq!(stage.window.places.bar, before);
    stage.key(key::ESC);
    assert!(stage.window.places.bar.is_empty());
    // The menu's letter also opens it, below its title.
    stage.wishes();
    stage.with(key::ALT, if text().items == "itens" { key::A } else { 33 });
    let from = stage.window.real(before[0]);
    let is_there = |wish: &Wish| matches!(wish, Wish::Open(at, Side::Below, _) if *at == from);
    assert!(stage.wishes().iter().any(is_there));
    stage.key(key::ESC);
    turn(&mut stage, Taste::MenuBar);
    assert_eq!(stage.window.places.bar, before);
}

#[test]
fn hidden_status_bar_returns_only_to_give_a_notice() {
    let mut stage = Stage::new("gosto-rodape", 5);
    let list = stage.window.places.list.h;
    turn(&mut stage, Taste::Foot);
    assert_eq!(stage.window.places.foot.h, 0);
    assert_eq!(stage.window.places.list.h, list + stage.window.px(ROW));
    assert!(stage.window.tree().find("foot").is_none());
    stage.window.say("pronto".to_owned());
    stage.draw();
    assert_eq!(stage.window.places.foot.h, stage.window.px(ROW));
    stage.window.said = None;
    stage.draw();
    assert_eq!(stage.window.places.foot.h, 0);
}

#[test]
fn alternate_rows_paint_every_other_line() {
    let mut stage = Stage::new("gosto-linhas", 6);
    let wide = stage.window.dots().0;
    let ends = |stage: &mut Stage| {
        let dots = stage.draw();
        let end = stage.window.places.track.x - stage.window.px(LARGE);
        [0, 1, 2, 3].map(|at| {
            let row = stage.row(at);
            dots[((row.y + row.h / 2) * wide + end) as usize] & 0xFF_FFFF
        })
    };
    let (back, stripe) = {
        let p = stage.window.palette();
        (p.back & 0xFF_FFFF, p.stripe & 0xFF_FFFF)
    };
    stage.window.settings.shown = 0b11;
    assert_eq!(ends(&mut stage), [back; 4]);
    turn(&mut stage, Taste::Stripes);
    assert_eq!(ends(&mut stage), [back, stripe, back, stripe]);
}

#[test]
fn one_click_opens_and_the_second_does_not_open_again() {
    let mut stage = Stage::new("gosto-clique", 6);
    stage.click(stage.row(1));
    assert!(stage.opened().is_empty());
    stage.click(stage.row(1));
    assert_eq!(stage.opened(), ["foto 1.jpg"]);

    turn(&mut stage, Taste::OneClick);
    stage.click(stage.row(2));
    assert_eq!(stage.opened(), ["foto 2.jpg"]);
    assert_eq!(stage.window.cursor, Some(Cursor::Hand));
    stage.click(stage.row(2));
    assert!(stage.opened().is_empty());
    // Whoever holds Ctrl is selecting several.
    stage.hear(News::Hold([4, 0, 0, 0]));
    stage.click(stage.row(3));
    stage.hear(News::Hold([0; 4]));
    assert!(stage.opened().is_empty());
    // And whoever drags didn't click.
    let (_, y) = stage.point(stage.row(4));
    stage.hear(News::Press(Button::Left));
    stage.hear(News::Point(0, 500.0, y + 60.0));
    stage.hear(News::Point(0, 500.0, y));
    stage.hear(News::Release(Button::Left));
    assert!(stage.opened().is_empty());
}

#[test]
fn slow_second_click_is_not_a_double_click() {
    let mut stage = Stage::new("clique-lento", 6);
    stage.click(stage.row(1));
    let first = stage.window.click.as_mut().unwrap();
    first.at = first.at.checked_sub(DOUBLE).unwrap();
    stage.hear(News::Press(Button::Left));
    stage.hear(News::Release(Button::Left));
    assert!(stage.opened().is_empty());
    // The one after it, right away, makes the pair.
    stage.click(stage.row(1));
    assert_eq!(stage.opened(), ["foto 1.jpg"]);
}

#[test]
fn click_on_the_folder_column_opens_the_folder() {
    let mut stage = Stage::new("gosto-pasta", 6);
    turn(&mut stage, Taste::OneClick);
    let column = |stage: &Stage, wanted: usize| {
        let columns = &stage.window.places.columns;
        let (_, area) = columns.iter().find(|(at, _)| *at == wanted).unwrap();
        let row = stage.row(1);
        Area::new(area.x, row.y, area.w, row.h)
    };
    stage.click(column(&stage, FOLDER));
    assert_eq!(stage.opened(), ["foto 1.jpg"]);
    turn(&mut stage, Taste::OpenFolder);
    stage.window.click = None;
    stage.click(column(&stage, FOLDER));
    assert_eq!(stage.opened(), ["praia"]);
    stage.window.click = None;
    stage.click(column(&stage, line::NAME));
    assert_eq!(stage.opened(), ["foto 1.jpg"]);
}

#[test]
fn list_only_shows_after_typing() {
    let home = TestKey::new("gosto-vazia");
    Tastes::keep(&home.0, Taste::HideAll, true).unwrap();
    let mut stage = Stage::at(home, "gosto-vazia", 0);
    assert_eq!(stage.window.explanation(), text().idle);
    assert_eq!(stage.window.note(), text().idle);
    stage.key(key::A);
    stage.fill(0);
    assert_eq!(stage.window.explanation(), text().nothing);
    stage.key(key::BACK);
    stage.fill(0);
    assert_eq!(stage.window.explanation(), text().idle);
    // With a filter on, something has already been asked for.
    stage.window.only_kind(Some(Kind::Audio));
    stage.fill(0);
    assert_ne!(stage.window.explanation(), text().idle);
}

#[test]
fn taste_changed_in_another_window_applies_when_this_returns() {
    let mut stage = Stage::new("gosto-outra", 5);
    front(&mut stage, false);
    Tastes::keep(&stage.window.home, Taste::Foot, false).unwrap();
    stage.draw();
    assert!(stage.window.places.foot.h > 0);
    front(&mut stage, true);
    stage.draw();
    assert_eq!(stage.window.places.foot.h, 0);
}

#[test]
fn numbers_in_the_new_unit_fit_the_column() {
    let mut stage = Stage::new("gosto-unidade", 5);
    stage.window.run(Command::Units(Units::Bytes));
    let wide = stage.window.settings.widths[line::SIZE];
    assert!(wide > line::WIDTHS[line::SIZE], "{wide}");
    assert_eq!(
        stage.window.state(Command::Units(Units::Bytes)),
        (true, true)
    );
    // This number belongs to the whole process, and the other tests count on the factory one.
    stage.window.run(Command::Units(Units::Automatic));
}
