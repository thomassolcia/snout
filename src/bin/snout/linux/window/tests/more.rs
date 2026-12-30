//! As colunas com o que cada arquivo diz de si. Aqui não há quem leia os arquivos, e os valores ficam vazios: o que se confere é a janela em volta deles.

use super::super::super::form::{Form, Item};
use super::super::super::panel::Place;
use super::super::super::view::spread;
use super::super::tree::{Role, is};
use super::*;
use crate::extras::{self, Extra};
use snout::property;

const ARTIST: &str = "System.Music.Artist";

fn form(stage: &Stage) -> &Form {
    stage.window.panel.as_ref().unwrap().as_form().unwrap()
}

fn chosen(stage: &Stage) -> &Item {
    let list = &form(stage).list;
    &list.items[list.at.unwrap()]
}

fn fields(stage: &Stage) -> Vec<&str> {
    let all = stage.window.extras.all.iter();
    all.map(|extra| &extra.field[..]).collect()
}

fn write(stage: &mut Stage, text: &str) {
    stage.window.pen_mut().put(text);
    stage.window.wrote();
    stage.draw();
}

/// A tela aberta, com `text` na procura.
fn open(name: &str, text: &str) -> Stage {
    let mut stage = Stage::new(name, 5);
    stage.window.run(Command::MoreColumns);
    write(&mut stage, text);
    stage
}

fn put(stage: &mut Stage, field: &str) -> usize {
    assert!(stage.window.toggle_extra(Extra::new(field, field)));
    stage.draw();
    last(stage)
}

fn last(stage: &Stage) -> usize {
    COLUMNS + stage.window.extras.all.len() - 1
}

fn title(stage: &Stage, column: usize) -> Area {
    let mut all = stage.window.places.columns.iter();
    all.find(|(at, _)| *at == column).unwrap().1
}

#[test]
fn coluna_marcada_aparece_na_hora_e_fica_guardada() {
    let t = text();
    let mut stage = open("mais-colunas", "music.artist");
    assert_eq!(form(&stage).list.items.len(), 1);
    assert_eq!(
        (&*chosen(&stage).more, chosen(&stage).check),
        (ARTIST, Some(false))
    );
    assert_eq!(form(&stage).news, (t.more_keys.to_owned(), false));
    stage.key(key::ENTER);
    assert_eq!(chosen(&stage).check, Some(true));
    assert_eq!(fields(&stage), [ARTIST]);
    stage.key(key::ESC);
    assert!(stage.window.panel.is_none());
    stage.draw();
    let shown = stage.window.places.columns.last().unwrap().0;
    assert_eq!(shown, COLUMNS);
    let label = stage.window.title_of(shown);
    let head = stage.window.tree();
    let head = head
        .nodes
        .iter()
        .find(|node| node.role == Role::Column && node.name == label);
    assert!(head.is_some(), "{label}");
    let kept = extras::load(&stage.window.home).unwrap();
    assert_eq!(kept.0, stage.window.extras.all);
    // A grade não tem colunas.
    stage.window.set_look(crate::cells::Look::Large);
    assert!(!stage.window.state(Command::MoreColumns).0);
    stage.draw();
    assert!(stage.window.places.columns.is_empty());
}

#[test]
fn caixa_muda_com_o_clique_e_com_o_espaco() {
    let mut stage = open("caixa-da-coluna", "");
    let panel = stage.window.panel.as_ref().unwrap();
    let lines = panel.list_lines();
    assert!(lines.len() >= 5, "{}", lines.len());
    // Um clique basta, e o segundo de um duplo desfaz o primeiro, como em qualquer caixa.
    stage.click(lines[2].1);
    assert_eq!((form(&stage).list.at, fields(&stage).len()), (Some(2), 1));
    let list = stage.window.tree();
    let checked = list
        .nodes
        .iter()
        .filter(|node| node.states & is::CHECKED != 0);
    assert_eq!(checked.count(), 1);
    stage.click(lines[2].1);
    assert_eq!(fields(&stage), [""; 0]);
    let place = |stage: &Stage| {
        let panel = stage.window.panel.as_ref().unwrap();
        panel.kind(panel.pointed())
    };
    assert_eq!(place(&stage), Some(Place::List));
    stage.key(key::DOWN);
    stage.key(key::SPACE);
    assert_eq!((form(&stage).list.at, fields(&stage).len()), (Some(3), 1));
    // No campo o espaço é só um espaço.
    stage.with(key::SHIFT, key::TAB);
    assert_eq!(place(&stage), Some(Place::Input(0)));
    stage.key(key::SPACE);
    assert_eq!(form(&stage).text(0), " ");
    assert_eq!(fields(&stage).len(), 1);
}

#[test]
fn procura_volta_ao_comeco_e_diz_quando_nao_acha() {
    let mut stage = open("procura-coluna", "");
    for _ in 0..20 {
        stage.key(key::DOWN);
    }
    assert_eq!(form(&stage).list.at, Some(20));
    write(&mut stage, "sha");
    assert_eq!((form(&stage).list.at, form(&stage).list.top), (Some(0), 0));
    assert!(chosen(&stage).name.starts_with("SHA"));
    write(&mut stage, " nada assim");
    assert!(form(&stage).list.items.is_empty());
    stage.key(key::ENTER);
    assert_eq!(fields(&stage), [""; 0]);
}

#[test]
fn colunas_demais_sao_recusadas_com_o_motivo() {
    let mut stage = Stage::new("colunas-demais", 5);
    for at in 0..extras::MOST {
        put(&mut stage, &format!("Uma.{at}"));
    }
    stage.window.run(Command::MoreColumns);
    write(&mut stage, "sha-1");
    stage.key(key::ENTER);
    let most = extras::MOST.to_string();
    let full = text().more_full.replace('*', &most);
    assert_eq!(form(&stage).news, (full, true));
    assert_eq!(chosen(&stage).check, Some(false));
    assert_eq!(fields(&stage).len(), extras::MOST);
}

#[test]
fn titulo_da_coluna_ordena_a_lista_por_ela() {
    let mut stage = Stage::new("ordem-da-coluna", 5);
    let artist = put(&mut stage, ARTIST);
    let order = |stage: &Stage| stage.window.extras.order.clone();
    let serial = stage.window.serial;
    let area = title(&stage, artist);
    stage.click(area);
    assert_eq!(order(&stage), Some((ARTIST.to_owned(), false)));
    assert!(stage.window.serial > serial);
    assert_eq!(stage.window.order_of(artist), Some(false));
    assert_eq!(stage.window.order_of(line::NAME), None);
    let state = |stage: &Stage, command| stage.window.state(command).1;
    assert!(!state(&stage, Command::Sort(Order::Name)));
    assert!(state(&stage, Command::Descending(false)));
    stage.click(area);
    assert_eq!(order(&stage), Some((ARTIST.to_owned(), true)));
    stage.window.run(Command::Descending(false));
    assert_eq!(order(&stage), Some((ARTIST.to_owned(), false)));
    // As aberturas começam pelo mais aberto.
    let runs = put(&mut stage, property::RUNS);
    let area = title(&stage, runs);
    stage.window.left = 0;
    stage.window.sort_by_column(runs);
    assert!(area.w > 0);
    assert_eq!(stage.window.order_of(runs), Some(true));
    // Voltar a uma das de sempre começa pelo lado dela, mesmo que ela já fosse a ordem de antes.
    assert_eq!(stage.window.settings.order, Order::Name);
    stage.window.sort_by_column(line::NAME);
    assert_eq!(order(&stage), None);
    assert_eq!(stage.window.order_of(line::NAME), Some(false));
}

#[test]
fn tirar_a_coluna_que_ordena_devolve_a_ordem_de_antes() {
    let mut stage = Stage::new("tirar-coluna", 5);
    let at = put(&mut stage, ARTIST);
    stage.window.sort_by_column(at);
    let serial = stage.window.serial;
    assert!(stage.window.toggle_extra(Extra::new(ARTIST, "")));
    assert_eq!(stage.window.extras.order, None);
    assert!(stage.window.serial > serial);
    stage.draw();
    let columns = &stage.window.places.columns;
    assert!(columns.iter().all(|(at, _)| *at < COLUMNS));
}

#[test]
fn colunas_e_ordem_voltam_na_proxima_janela() {
    let home = TestKey::new("colunas-guardadas");
    let mut all = vec![Extra::new(ARTIST, "Artistas"), Extra::new("Outra", "Outra")];
    all[1].width = 210;
    let order = Some(("Outra".to_owned(), true));
    extras::save(&home.0, &all, &order).unwrap();
    let mut stage = Stage::at(home, "colunas-guardadas", 5);
    let outra = last(&stage);
    assert_eq!(stage.window.order_of(outra), Some(true));
    assert_eq!(title(&stage, outra).w, stage.window.px(210));
    // A largura escolhida também fica, e sem mexer nas outras.
    *stage.window.width_of(outra) = 150;
    stage.window.finish();
    let kept = extras::load(&stage.window.home).unwrap();
    assert_eq!((kept.0[0].width, kept.0[1].width), (extras::WIDE, 150));
    assert_eq!(kept.1, order);
}

#[test]
fn largura_puxada_e_a_da_coluna_certa() {
    let mut stage = Stage::new("largura-da-coluna", 5);
    let first = put(&mut stage, ARTIST);
    let second = put(&mut stage, "Outra");
    let before = stage.window.widths();
    let edge = title(&stage, first).right();
    let head = stage.window.places.head;
    let at = |x: i32| Area::new(x, head.y, 0, head.h);
    stage.point(at(edge));
    stage.hear(News::Press(Button::Left));
    stage.point(at(edge + 25));
    stage.hear(News::Release(Button::Left));
    let after = stage.window.widths();
    assert_eq!(after[first], before[first] + 25);
    assert_eq!(after[second], before[second]);
    assert_eq!(after[line::SIZE], before[line::SIZE]);
    // As que não são o nome nem a pasta ficam como a pessoa as deixou.
    let shown = spread(&after, |at| at == line::NAME || at >= COLUMNS, 2000, None);
    assert_eq!(shown[1..], [(first, after[first]), (second, after[second])]);
}

#[test]
fn contar_uma_abertura_rele_so_a_coluna_dela() {
    let mut stage = Stage::new("reler-aberturas", 5);
    let counted = |stage: &Stage| stage.window.extras.stamp();
    put(&mut stage, property::RUNS);
    let old = counted(&stage);
    let row = stage.window.view.row(1).unwrap().clone();
    stage.window.go(Action::Open, vec![row.clone()]);
    let new = counted(&stage);
    assert_ne!(old, new);
    // O que outra janela contou aparece quando esta volta para a frente.
    runs::add(&stage.window.home, [&row.path()[..]]).unwrap();
    assert_eq!(counted(&stage), new);
    let (is_wide, is_full) = (false, false);
    stage.hear(News::State {
        is_active: true,
        is_wide,
        is_full,
    });
    assert_ne!(counted(&stage), new);
}
