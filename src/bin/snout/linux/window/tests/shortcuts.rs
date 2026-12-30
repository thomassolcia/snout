//! As teclas que a pessoa troca, e a tela em que ela faz isso.

use super::super::super::form::{Form, Purpose};
use super::super::super::panel::Place;
use super::super::super::strokes::Strokes;
use super::*;

const Q: u32 = 16;
const G: u32 = 34;

fn form(stage: &Stage) -> &Form {
    stage.window.panel.as_ref().unwrap().as_form().unwrap()
}

fn news(stage: &Stage) -> &str {
    &form(stage).news.0
}

fn board(stage: &Stage) -> &super::super::Board {
    match &form(stage).purpose {
        Purpose::Shortcuts(board) => board,
        _ => panic!("não é a tela dos atalhos"),
    }
}

/// A tela aberta, com o teclado na tecla deste comando.
fn open(name: &str, command: Command) -> Stage {
    let mut stage = Stage::new(name, 5);
    choose(&mut stage, command);
    stage
}

fn choose(stage: &mut Stage, command: Command) {
    stage.window.panel = None;
    stage.window.run(Command::Shortcuts);
    let at = board(stage).all.iter().position(|p| p.command == command);
    let panel = stage.window.panel.as_mut().unwrap();
    panel.as_form_mut().unwrap().list.point(at.unwrap());
    stage.window.pick_shortcut();
    stage.window.go_to_catch();
    stage.draw();
}

fn answer(stage: &mut Stage, answer: Answer) {
    stage.window.answer(answer);
    stage.draw();
}

#[test]
fn tecla_escolhida_vale_na_hora_e_aparece_no_menu() {
    let t = text();
    let mut stage = open("atalho-novo", Command::Invert);
    assert_eq!(board(&stage).key, t.shortcuts_unset);
    assert_eq!(news(&stage), t.shortcuts_hint);
    stage.with(key::CTRL, Q);
    assert_eq!(board(&stage).key, "Ctrl + Q");
    assert_eq!(news(&stage), t.shortcuts_factory_none);
    let at = form(&stage).list.at.unwrap();
    let line = &form(&stage).list.items[at];
    assert_eq!((line.key.as_deref(), line.is_own), (Some("Ctrl+Q"), true));
    stage.key(key::ESC);
    assert!(stage.window.panel.is_none());
    assert_eq!(stage.window.keys(Command::Invert), "Ctrl+Q");
    stage.with(key::CTRL, Q);
    assert_eq!(stage.window.choice.now.items.len(), 5);
    // Está guardada para a próxima janela.
    let kept = Strokes::load(&stage.window.home).unwrap();
    assert_eq!(kept, stage.window.strokes);
}

#[test]
fn tecla_de_outro_comando_so_troca_de_dono_na_segunda_vez() {
    let t = text();
    let mut stage = open("atalho-dono", Command::Invert);
    let owner = plain(t.latest);
    // Ctrl+J é das mudanças recentes.
    stage.with(key::CTRL, 36);
    let used = t.shortcuts_used.replace('*', "Ctrl + J");
    assert_eq!(news(&stage), used.replace('#', &owner));
    assert_eq!(board(&stage).key, t.shortcuts_unset);
    stage.with(key::CTRL, 36);
    assert_eq!(board(&stage).key, "Ctrl + J");
    assert_eq!(news(&stage), t.shortcuts_lost.replace('*', &owner));
    assert_eq!(stage.window.keys(Command::Latest), "");
    // Devolver a de fábrica a quem a perdeu a tira de quem ficou com ela.
    choose(&mut stage, Command::Latest);
    answer(&mut stage, Answer::Restore);
    assert_eq!(board(&stage).key, "Ctrl + J");
    assert_eq!(stage.window.keys(Command::Invert), "");
    assert!(!board(&stage).has_changed);
}

#[test]
fn tecla_que_nao_serve_diz_por_que_e_o_backspace_tira() {
    let t = text();
    let mut stage = open("atalho-ruim", Command::Latest);
    stage.key(G);
    assert_eq!(news(&stage), t.shortcuts_plain.replace('*', "G"));
    stage.with(key::CTRL, 47);
    assert_eq!(news(&stage), t.shortcuts_fixed.replace('*', "Ctrl + V"));
    assert_eq!(board(&stage).key, "Ctrl + J");
    stage.key(key::BACK);
    assert_eq!(board(&stage).key, t.shortcuts_unset);
    assert_eq!(news(&stage), t.shortcuts_factory.replace('*', "Ctrl + J"));
    assert!(form(&stage).is_off(&Answer::Unset));
    stage.key(key::ESC);
    stage.with(key::CTRL, 36);
    assert!(stage.window.panel.is_none());
}

#[test]
fn restaurar_todos_pergunta_e_volta_para_a_tela() {
    let mut stage = open("atalho-todos", Command::Invert);
    assert!(form(&stage).is_off(&Answer::RestoreAll(false)));
    stage.with(key::CTRL, Q);
    let ask = |stage: &mut Stage| {
        answer(stage, Answer::RestoreAll(false));
        let (title, _) = stage.window.panel.as_ref().unwrap().words();
        assert_eq!(title, text().restore_ask);
    };
    ask(&mut stage);
    stage.key(key::ESC);
    assert_eq!(board(&stage).key, "Ctrl + Q");
    ask(&mut stage);
    stage.key(key::ENTER);
    assert_eq!(board(&stage).key, text().shortcuts_unset);
    assert_eq!(stage.window.strokes, Strokes::default());
}

#[test]
fn procura_estreita_a_lista_e_o_enter_leva_a_tecla() {
    let mut stage = Stage::new("atalho-procura", 5);
    let words = plain(text().clear_history);
    stage.window.run(Command::Shortcuts);
    let all = form(&stage).list.items.len();
    assert!(all > 80, "{all}");
    stage.window.pen_mut().put(&words.to_lowercase());
    stage.window.wrote();
    stage.window.check_form();
    assert_eq!(form(&stage).list.items.len(), 1);
    assert_eq!(board(&stage).title, plain(text().clear_history));
    stage.draw();
    stage.key(key::ENTER);
    let panel = stage.window.panel.as_ref().unwrap();
    assert_eq!(panel.kind(panel.pointed()), Some(Place::Catch));
    // Quem ouve a tela ouve o comando e a tecla dele.
    let tree = stage.window.tree();
    let node = tree.focused().unwrap();
    assert_eq!(node.name, plain(text().clear_history));
    assert_eq!(node.about, text().shortcuts_unset);
}

#[test]
fn sempre_a_frente_so_existe_onde_da_para_pedir() {
    let mut stage = Stage::new("atalho-frente", 5);
    let is_listed = |stage: &mut Stage| {
        stage.window.open_bar(2);
        let menu = &stage.window.menus[0].pieces;
        let is_it = |piece: &Piece| matches!(piece.then, Then::Do(Command::OnTop));
        let found = menu.iter().find(|piece| is_it(piece)).map(|p| p.is_on);
        stage.window.close_menus();
        found
    };
    assert_eq!(is_listed(&mut stage), None);
    stage.hear(News::Top(false));
    assert_eq!(is_listed(&mut stage), Some(false));
    stage.wishes();
    stage.window.run(Command::OnTop);
    let is_ask = |wish: &Wish| matches!(wish, Wish::Act(Deed::Top(true)));
    assert!(stage.wishes().iter().any(is_ask));
    stage.hear(News::Top(true));
    assert_eq!(is_listed(&mut stage), Some(true));
    assert!(stage.window.settings.is_on_top);
}
