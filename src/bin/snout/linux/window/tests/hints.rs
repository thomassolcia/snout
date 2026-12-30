//! As buscas sugeridas enquanto se digita.

use super::super::tree::Role;
use super::*;
use crate::tastes::{Taste, Tastes};

const F: u32 = 33;
const O: u32 = 24;

/// Uma janela em que já se buscou por estas coisas, da mais recente para a mais antiga.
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

/// Digita "fo" e espera a pausa passar.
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
fn aparecem_so_depois_da_pausa_e_somem_quando_nenhuma_serve() {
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
    // Com a lista já na tela, ela acompanha cada letra.
    stage.key(key::Z);
    assert!(all(&stage).is_empty());
    stage.key(key::BACK);
    wait(&mut stage);
    assert_eq!(all(&stage).len(), 2);
}

#[test]
fn enter_so_escolhe_a_que_as_setas_apontaram() {
    let mut stage = typed("dicas-enter");
    // Sem apontar nada, o Enter abre o arquivo escolhido, como sempre.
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
    // Depois da última vem o texto como a pessoa o deixou, e então a primeira.
    stage.key(key::DOWN);
    assert_eq!(stage.window.hints.at, None);
    stage.key(key::DOWN);
    stage.key(key::ENTER);
    assert_eq!(stage.window.field.text, "fotos de 2019");
    assert_eq!(stage.window.asked, "fotos de 2019");
    // Escolher não é digitar, e a lista não volta sozinha.
    assert!(all(&stage).is_empty() && stage.window.hints.due.is_none());
    assert!(stage.opened().is_empty());
}

#[test]
fn esc_dispensa_ate_o_campo_ficar_vazio() {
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
fn somem_quando_a_pessoa_vai_para_outro_lugar() {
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
fn mouse_parado_onde_a_lista_abriu_nao_escolhe() {
    let mut stage = stage("dicas-mouse");
    let below = stage.window.places.field;
    let row = Area::new(below.x, below.below(), 100, stage.window.px(ROW));
    stage.point(row);
    stage.key(F);
    stage.key(O);
    wait(&mut stage);
    // O sistema repete o lugar do mouse quando algo aparece embaixo dele.
    stage.point(row);
    assert_eq!(stage.window.hints.at, None);
    let second = stage.window.hint_areas().1[1];
    stage.point(second);
    assert_eq!(stage.window.hints.at, Some(1));
    stage.key(key::UP);
    assert_eq!(stage.window.hints.at, Some(1), "as setas começam do texto");
    stage.click(second);
    assert_eq!(stage.window.field.text, "praia foto");
}

#[test]
fn so_quem_digita_as_chama_e_da_para_desligar() {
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
fn quem_ouve_a_janela_ouve_a_linha_das_setas() {
    let mut stage = typed("dicas-ouvidas");
    assert_eq!(stage.window.tree().focused().unwrap().role, Role::Field);
    stage.key(key::DOWN);
    let tree = stage.window.tree();
    let node = tree.focused().unwrap();
    assert_eq!((node.role, &node.name[..]), (Role::Row, "fotos de 2019"));
    assert_eq!(node.place, Some((1, 2)));
}
