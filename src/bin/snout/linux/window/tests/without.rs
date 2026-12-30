//! As pastas fora da busca, do menu até o que cada busca pede.

use super::super::super::desk::Errand;
use super::super::super::form::Purpose;
use super::super::super::trash::tests::Room;
use super::*;
use crate::excluded;
use snout::lists;

fn names(stage: &Stage) -> Vec<String> {
    let form = stage.window.panel.as_ref().unwrap().as_form().unwrap();
    let items = form.list.items.iter();
    items.map(|item| item.name.clone()).collect()
}

fn button(stage: &mut Stage, label: &str) {
    stage.draw();
    let panel = stage.window.panel.as_ref().unwrap();
    let area = panel.buttons().find(|one| one.label == label).unwrap().area;
    stage.click(area);
    stage.draw();
}

/// O que as próximas buscas vão pedir para não mostrar.
fn asked(stage: &Stage) -> Vec<String> {
    stage.window.without.clone()
}

#[test]
fn pasta_sai_da_busca_e_volta() {
    let room = Room::new("fora-tela");
    let mut stage = Stage::new("fora-tela", 3);
    let t = text();
    stage.window.run(Command::Without);
    assert!(names(&stage).is_empty());
    // Ninguém pergunta a pasta por nós neste teste, e ela é escrita à mão.
    button(&mut stage, t.add);
    let form = stage.window.panel.as_ref().unwrap().as_form().unwrap();
    assert!(matches!(form.purpose, Purpose::Into(Errand::LeaveOut)));
    let serial = stage.window.serial;
    let path = room.0.join("casa").to_string_lossy().into_owned();
    stage.with(key::CTRL, key::A);
    stage.hear(News::Pasted(path.clone()));
    stage.key(key::ENTER);
    assert_eq!(names(&stage), std::slice::from_ref(&path));
    assert_eq!(asked(&stage), std::slice::from_ref(&path));
    assert!(stage.window.serial > serial, "a busca é refeita na hora");
    // Uma de dentro já estava de fora.
    std::fs::create_dir(room.0.join("casa/quarto")).unwrap();
    let serial = stage.window.serial;
    stage.window.leave_out(&room.0.join("casa/quarto"));
    let form = stage.window.panel.as_ref().unwrap().as_form().unwrap();
    assert_eq!(form.news, (t.without_old.to_owned(), false));
    assert_eq!((form.list.at, names(&stage).len()), (Some(0), 1));
    assert_eq!(stage.window.serial, serial);
    button(&mut stage, t.take);
    assert!(names(&stage).is_empty() && asked(&stage).is_empty());
    // Sem nenhuma, não há o que tirar.
    button(&mut stage, t.take);
    assert!(stage.window.panel.is_some());
    button(&mut stage, t.close);
    assert!(stage.window.panel.is_none());
}

#[test]
fn desistir_da_pasta_volta_para_a_tela() {
    let mut stage = Stage::new("fora-desiste", 3);
    let t = text();
    for way in 0..2 {
        stage.window.run(Command::Without);
        button(&mut stage, t.add);
        match way {
            0 => stage.key(key::ESC),
            _ => button(&mut stage, t.cancel),
        }
        let form = stage.window.panel.as_ref().unwrap().as_form().unwrap();
        assert!(matches!(form.purpose, Purpose::Without(_)));
        stage.key(key::ESC);
        assert!(stage.window.panel.is_none());
    }
}

/// Outra janela do Snout muda a lista, e esta passa a valer na busca seguinte. Uma lista estragada não solta o que estava de fora.
#[test]
fn lista_que_outra_janela_mudou_vale_na_busca_seguinte() {
    let mut stage = Stage::new("fora-outra", 3);
    let home = stage.window.home.clone();
    lists::save(&home, lists::EXCLUDED, &["/fotos".to_owned()]).unwrap();
    stage.window.write("praia");
    assert_eq!(asked(&stage), ["/fotos"]);
    stage._home.spoil(lists::EXCLUDED);
    stage.window.write("sol");
    assert_eq!(asked(&stage), ["/fotos"]);
    stage.window.run(Command::Without);
    let form = stage.window.panel.as_ref().unwrap().as_form().unwrap();
    assert!(form.news.1 && !form.news.0.is_empty());
    assert!(excluded::load(&home).is_err());
}

#[test]
fn del_tira_a_pasta_apontada() {
    let mut stage = Stage::new("fora-del", 3);
    let home = stage.window.home.clone();
    let all = ["/a", "/b", "/c"].map(str::to_owned);
    lists::save(&home, lists::EXCLUDED, &all).unwrap();
    stage.window.run(Command::Without);
    stage.draw();
    stage.key(key::DOWN);
    stage.key(key::DEL);
    assert_eq!(names(&stage), ["/a", "/c"]);
    stage.key(key::DEL);
    assert_eq!(names(&stage), ["/a"]);
}
