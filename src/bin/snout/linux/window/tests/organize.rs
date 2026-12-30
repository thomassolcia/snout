//! A tela que dá nome, ordem e pasta aos favoritos.

use super::super::super::form::{Form, Part};
use super::super::super::panel::Place;
use super::*;
use crate::favorites::{self, Favorite};
use snout::kind::Kind;

fn form(stage: &Stage) -> &Form {
    stage.window.panel.as_ref().unwrap().as_form().unwrap()
}

/// As linhas da tela, com as de dentro de uma pasta depois de um ponto.
fn lines(stage: &Stage) -> Vec<String> {
    let line = |item: &super::super::super::form::Item| {
        let dot = if item.is_inside { "·" } else { "" };
        format!("{dot}{}", item.name)
    };
    form(stage).list.items.iter().map(line).collect()
}

fn chosen(stage: &Stage) -> String {
    let form = form(stage);
    form.list
        .at
        .map_or(String::new(), |at| form.list.items[at].name.clone())
}

fn place(stage: &Stage) -> Option<Place> {
    let panel = stage.window.panel.as_ref().unwrap();
    panel.kind(panel.pointed())
}

fn stored(stage: &Stage) -> Vec<(String, String)> {
    let all = favorites::load(&stage.window.home).unwrap();
    all.into_iter()
        .map(|this| (this.folder, this.name + "|" + &this.search))
        .collect()
}

fn button(stage: &mut Stage, label: &str) {
    stage.draw();
    let panel = stage.window.panel.as_ref().unwrap();
    let area = panel.buttons().find(|one| one.label == label).unwrap().area;
    stage.click(area);
    stage.draw();
}

/// Clica na linha do menu aberto por cima da tela.
fn pick(stage: &mut Stage, at: usize) {
    stage.window.menus.last_mut().unwrap().at = Some(at);
    stage.window.take_piece();
    stage.draw();
}

fn write(stage: &mut Stage, text: &str) {
    stage.with(key::CTRL, key::A);
    stage.hear(News::Pasted(text.to_owned()));
}

/// A tela aberta com estes favoritos guardados.
fn open(name: &str, searches: &[&str]) -> Stage {
    let mut stage = Stage::new(name, 5);
    for search in searches {
        let this = Favorite::new(search, None).unwrap();
        favorites::toggle(&stage.window.home, &this, &mut None).unwrap();
    }
    stage.window.run(Command::Organize);
    stage.draw();
    stage
}

#[test]
fn nome_vale_enquanto_se_escreve() {
    let t = text();
    let mut stage = open("organizar-nome", &["praia", "contrato"]);
    assert_eq!(lines(&stage), ["praia", "contrato"]);
    assert_eq!(place(&stage), Some(Place::List));
    stage.key(key::DOWN);
    stage.key(key::ENTER);
    assert_eq!(place(&stage), Some(Place::Input(0)));
    write(&mut stage, "Papéis");
    assert_eq!(lines(&stage), ["praia", "Papéis"]);
    assert_eq!(form(&stage).list.items[1].more, "contrato");
    assert_eq!(stored(&stage)[1].1, "Papéis|contrato");
    // Um espaço no fim ainda vai virar outra palavra, e o campo não o tira.
    write(&mut stage, "Papéis ");
    assert_eq!(form(&stage).text(0), "Papéis ");
    write(&mut stage, &"é".repeat(favorites::LONGEST_NAME + 9));
    assert_eq!(
        form(&stage).text(0).chars().count(),
        favorites::LONGEST_NAME
    );
    write(&mut stage, "");
    assert_eq!(lines(&stage), ["praia", "contrato"]);
    // O Ctrl+Z é do nome deste, e não do anterior.
    write(&mut stage, "Papéis");
    stage.key(key::ENTER);
    stage.key(key::UP);
    stage.key(key::F2);
    stage.with(key::CTRL, key::Z);
    assert_eq!(lines(&stage), ["praia", "Papéis"]);
    stage.key(key::ESC);
    assert!(stage.window.panel.is_none());
    let menu = menu::starred(
        &stage.window,
        false,
        favorites::load(&stage.window.home).ok(),
    );
    assert_eq!(menu[1].label, t.organize);
    assert!(menu.iter().any(|piece| piece.label == "Papéis"));
}

#[test]
fn ordem_muda_pelos_botoes_e_pelo_teclado() {
    let t = text();
    let mut stage = open("organizar-ordem", &["a", "b", "c"]);
    // O primeiro não sobe, e o botão apagado não faz nada.
    button(&mut stage, t.move_up);
    let panel = stage.window.panel.as_ref().unwrap();
    let area = |label| panel.buttons().find(|one| one.label == label).unwrap().area;
    let list = panel
        .buttons()
        .find(|one| one.kind == Place::List)
        .unwrap()
        .area;
    // Os quatro ficam ao lado da lista, sem passar dela.
    assert!(area(t.move_up).x > list.right() && area(t.move_up).y == list.y);
    assert!(area(t.take).below() <= list.below());
    assert_eq!(lines(&stage), ["a", "b", "c"]);
    button(&mut stage, t.move_down);
    assert_eq!(
        (lines(&stage), chosen(&stage)),
        (vec!["b".into(), "a".into(), "c".into()], "a".into())
    );
    stage.with(key::ALT, key::DOWN);
    stage.with(key::ALT, key::DOWN);
    assert_eq!(lines(&stage), ["b", "c", "a"]);
    let names: Vec<String> = stored(&stage).into_iter().map(|this| this.1).collect();
    assert_eq!(names, ["|b", "|c", "|a"]);
    // Pelo teclado, o botão que se apaga devolve a lista.
    let panel = stage.window.panel.as_mut().unwrap();
    let up = panel
        .buttons()
        .position(|one| one.label == t.move_up)
        .unwrap();
    panel.point(up);
    stage.key(key::SPACE);
    assert_eq!(place(&stage), Some(Place::Button));
    stage.key(key::SPACE);
    assert_eq!(
        (lines(&stage)[0].as_str(), place(&stage)),
        ("a", Some(Place::List))
    );
}

#[test]
fn pasta_nasce_pelo_menu_e_some_com_o_ultimo() {
    let t = text();
    let mut stage = open("organizar-pasta", &["a", "b", "c"]);
    button(&mut stage, t.folder_button);
    // Fora de todas e uma nova.
    let marks: Vec<bool> = stage.window.menus[0]
        .pieces
        .iter()
        .map(|p| p.is_on)
        .collect();
    assert_eq!(marks, [true, false, false]);
    pick(&mut stage, 2);
    assert_eq!(lines(&stage), [t.new_folder_name, "·a", "b", "c"]);
    assert_eq!(
        (place(&stage), chosen(&stage)),
        (Some(Place::Input(0)), t.new_folder_name.into())
    );
    let note = |stage: &Stage| match form(stage).parts.last() {
        Some(Part::Note(line)) => line.clone(),
        _ => String::new(),
    };
    assert_eq!(note(&stage), t.folder_note);
    write(&mut stage, "Trabalho");
    assert_eq!(stored(&stage)[0], ("Trabalho".into(), "|a".into()));
    // Em branco ela fica com o nome de antes.
    write(&mut stage, " ");
    assert_eq!(stored(&stage)[0].0, "Trabalho");
    // Outro entra na mesma, e a linha dele diz de que pasta é.
    stage.key(key::ENTER);
    stage.key(key::DOWN);
    stage.key(key::DOWN);
    assert_eq!(
        (chosen(&stage).as_str(), note(&stage).as_str()),
        ("b", t.name_note)
    );
    button(&mut stage, t.folder_button);
    pick(&mut stage, 1);
    assert_eq!(lines(&stage), ["Trabalho", "·a", "·b", "c"]);
    let spoken = form(&stage).list.items[2].spoken.clone().unwrap();
    assert_eq!(
        spoken,
        format!("b, {}", t.folder_row.replace('*', "Trabalho"))
    );
    assert!(
        stage
            .window
            .tree()
            .nodes
            .iter()
            .any(|node| node.name == spoken)
    );
    // Uma segunda pasta não pode ter o nome da primeira.
    stage.key(key::DOWN);
    button(&mut stage, t.folder_button);
    pick(&mut stage, 3);
    write(&mut stage, "trabalho");
    assert_eq!(form(&stage).news, (t.folder_taken.to_owned(), true));
    assert_eq!(stored(&stage)[2].0, t.new_folder_name);
    // Tirar a pasta deixa os favoritos dela.
    stage.key(key::ENTER);
    button(&mut stage, t.take);
    assert_eq!(form(&stage).news.0, t.folder_undone);
    assert_eq!(lines(&stage), ["Trabalho", "·a", "·b", "c"]);
}

#[test]
fn tirar_o_ultimo_deixa_o_teclado_no_fechar() {
    let t = text();
    let mut stage = open("organizar-tirar", &["a", "b"]);
    // Abre no que está na janela.
    stage.key(key::ESC);
    stage.window.write("b");
    assert!(stage.window.is_starred);
    stage.window.run(Command::Organize);
    stage.draw();
    assert_eq!(chosen(&stage), "b");
    stage.key(key::DEL);
    assert_eq!(
        (lines(&stage), stage.window.is_starred),
        (vec!["a".to_owned()], false)
    );
    // Quem se arrepende o recebe de volta pela estrela.
    assert!(stage.window.lost.is_some());
    stage.key(key::DEL);
    assert!(lines(&stage).is_empty());
    assert_eq!(place(&stage), Some(Place::Button));
    // Sem nenhum, nada aqui responde além de fechar.
    for label in [t.move_up, t.move_down, t.folder_button, t.take] {
        button(&mut stage, label);
    }
    stage.key(key::F2);
    assert_eq!(place(&stage), Some(Place::Button));
    assert!(stage.window.menus.is_empty());
    stage.key(key::ENTER);
    assert!(stage.window.panel.is_none());
    assert_eq!(stage.window.state(Command::Organize), (false, false));
}

#[test]
fn filtro_sozinho_e_filtro_com_nome_aparecem_inteiros() {
    let mut stage = Stage::new("organizar-filtro", 5);
    let this = Favorite::new("", Some(Kind::Video)).unwrap();
    favorites::toggle(&stage.window.home, &this, &mut None).unwrap();
    stage.window.run(Command::Organize);
    stage.draw();
    let videos = menu::filter_name(text(), Some(Kind::Video));
    assert_eq!(
        (chosen(&stage), form(&stage).list.items[0].more.clone()),
        (videos.clone(), String::new())
    );
    stage.key(key::F2);
    write(&mut stage, "Filmes");
    assert_eq!(
        (chosen(&stage), form(&stage).list.items[0].more.clone()),
        ("Filmes".into(), videos)
    );
}
