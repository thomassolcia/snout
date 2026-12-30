//! The searches suggested while you type.

use super::super::tree::Role;
use super::*;
use crate::tastes::{Taste, Tastes};

const F: u32 = 33;
const O: u32 = 24;

/// A window in which these things have been searched for, from the most recent to the oldest.
fn stage(name: &str) -> Stage {
    let mut stage = Stage::new(name, 5);
    for search in ["praia foto", "relatório", "fotos de 2019"] {
        history::add(&stage.window.home, search);
    }
    stage.window.hints.due = None;
    stage
}

fn all(stage: &Stage) -> Vec<&str> {
    stage.window.hints.all.iter().map(String::as_str).collect()
}

/// Types "fo" and waits for the pause to pass.
fn typed(name: &str) -> Stage {
    let mut stage = stage(name);
    stage.key(F);
    stage.key(O);
    wait(&mut stage);
    stage
}

fn wait(stage: &mut Stage) {
    if let Some(due) = &mut stage.window.hints.due {
        *due = Instant::now();
    }
    stage.window.tick(false);
    stage.draw();
}

#[test]
fn show_only_after_the_pause_and_vanish_when_none_fits() {
    let mut stage = stage("dicas-pausa");
    stage.key(F);
    stage.key(O);
    assert!(all(&stage).is_empty());
    assert!(
        stage
            .window
            .rest()
            .is_some_and(|rest| rest <= history::PAUSE)
    );
    wait(&mut stage);
    assert_eq!(all(&stage), ["fotos de 2019", "praia foto"]);
    // With the list already on screen, it follows each letter.
    stage.key(key::Z);
    assert!(all(&stage).is_empty());
    stage.key(key::BACK);
    wait(&mut stage);
    assert_eq!(all(&stage).len(), 2);
}

#[test]
fn enter_only_picks_the_one_the_arrows_pointed_at() {
    let mut stage = typed("dicas-enter");
    // Without pointing at anything, Enter opens the selected file, as always.
    stage.fill(5);
    stage.window.choice.only_at(0);
    stage.window.settle();
    stage.key(key::ENTER);
    assert_eq!(stage.window.field.text, "fo");
    assert_eq!(stage.opened().len(), 1);
    assert!(all(&stage).is_empty());
    let mut stage = typed("dicas-seta");
    stage.key(key::DOWN);
    stage.key(key::DOWN);
    // After the last one comes the text as the user left it, and then the first.
    stage.key(key::DOWN);
    assert_eq!(stage.window.hints.at, None);
    stage.key(key::DOWN);
    stage.key(key::ENTER);
    assert_eq!(stage.window.field.text, "fotos de 2019");
    assert_eq!(stage.window.asked, "fotos de 2019");
    // Picking isn't typing, and the list doesn't come back on its own.
    assert!(all(&stage).is_empty() && stage.window.hints.due.is_none());
    assert!(stage.opened().is_empty());
}

#[test]
fn esc_dismisses_until_the_field_is_empty() {
    let mut stage = typed("dicas-esc");
    stage.key(key::ESC);
    assert!(all(&stage).is_empty());
    assert_eq!(stage.window.field.text, "fo");
    stage.key(key::BACK);
    stage.key(O);
    assert!(stage.window.hints.due.is_none());
    stage.key(key::BACK);
    stage.key(key::BACK);
    stage.key(F);
    stage.key(O);
    wait(&mut stage);
    assert_eq!(all(&stage).len(), 2);
}

#[test]
fn vanish_when_the_user_goes_somewhere_else() {
    let mut stage = typed("dicas-saida");
    stage.key(key::TAB);
    assert!(all(&stage).is_empty());
    assert_ne!(stage.window.focus, Focus::Field);
    let mut stage = typed("dicas-menu");
    stage.key(key::F10);
    assert!(all(&stage).is_empty());
    let mut stage = typed("dicas-clique");
    let row = stage.row(8);
    stage.click(row);
    assert!(all(&stage).is_empty());
    let mut stage = typed("dicas-janela");
    stage.hear(News::State {
        is_active: false,
        is_wide: false,
        is_full: false,
    });
    assert!(all(&stage).is_empty());
}

#[test]
fn mouse_resting_where_the_list_opened_picks_nothing() {
    let mut stage = stage("dicas-mouse");
    let below = stage.window.places.field;
    let row = Area::new(below.x, below.below(), 100, stage.window.px(ROW));
    stage.point(row);
    stage.key(F);
    stage.key(O);
    wait(&mut stage);
    // The system repeats the mouse position when something appears under it.
    stage.point(row);
    assert_eq!(stage.window.hints.at, None);
    let second = stage.window.hint_areas().1[1];
    stage.point(second);
    assert_eq!(stage.window.hints.at, Some(1));
    stage.key(key::UP);
    assert_eq!(
        stage.window.hints.at,
        Some(1),
        "the arrows start from the text"
    );
    stage.click(second);
    assert_eq!(stage.window.field.text, "praia foto");
}

#[test]
fn only_typing_calls_them_and_they_can_be_turned_off() {
    let mut stage = stage("dicas-colar");
    stage.hear(News::Pasted("fo".to_owned()));
    assert!(stage.window.hints.due.is_none());
    stage.window.write("");
    Tastes::keep(&stage.window.home, Taste::Suggest, false).unwrap();
    stage.window.follow_tastes();
    stage.key(F);
    stage.key(O);
    assert!(stage.window.hints.due.is_none());
}

#[test]
fn listener_hears_the_line_the_arrows_are_on() {
    let mut stage = typed("dicas-ouvidas");
    assert_eq!(stage.window.tree().focused().unwrap().role, Role::Field);
    stage.key(key::DOWN);
    let tree = stage.window.tree();
    let node = tree.focused().unwrap();
    assert_eq!((node.role, &node.name[..]), (Role::Row, "fotos de 2019"));
    assert_eq!(node.place, Some((1, 2)));
}
