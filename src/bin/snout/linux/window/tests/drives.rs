//! A tela dos discos. Quem responde pelo serviço e pelo administrador é o próprio teste.

use super::super::super::drives::Ended;
use super::super::super::panel::Place;
use super::super::tree::Role;
use super::*;
use crate::drives::Drive;
use snout::protocol::{Alter, DiskInfo, Standing};

fn drive(title: &str, serial: u32, standing: Standing) -> Drive {
    Drive {
        info: DiskInfo {
            letter: '\0',
            serial,
            has_journal: true,
            standing,
        },
        title: title.into(),
        system: "ext4".into(),
    }
}

fn both(second: Standing) -> Vec<Drive> {
    vec![
        drive(text().drives_root, 1, Standing::Ready),
        drive("/mnt/fotos", 2, second),
    ]
}

fn form(stage: &Stage) -> &super::super::super::form::Form {
    stage.window.panel.as_ref().unwrap().as_form().unwrap()
}

/// Abre a tela com a resposta do serviço já dada.
fn open(name: &str, all: Vec<Drive>) -> Stage {
    let mut stage = Stage::new(name, 3);
    stage.window.run(Command::Drives);
    stage.draw();
    assert_eq!(asked(&mut stage), 1);
    stage.hear(News::Drives(Some(all)));
    stage.draw();
    stage
}

/// Quantas vezes o serviço foi perguntado desde a última conta.
fn asked(stage: &mut Stage) -> usize {
    let all = stage.wishes();
    all.iter().filter(|wish| **wish == Wish::Drives).count()
}

/// O que se pediu ao administrador.
fn altered(stage: &mut Stage) -> Vec<Alter> {
    let all = stage.wishes().into_iter();
    all.filter_map(|wish| match wish {
        Wish::Alter(what) => Some(what),
        _ => None,
    })
    .collect()
}

fn place(stage: &Stage) -> Option<Place> {
    let panel = stage.window.panel.as_ref().unwrap();
    panel.kind(panel.pointed())
}

/// Os botões da tela, e se cada um está apagado.
fn buttons(stage: &Stage) -> Vec<(String, bool)> {
    let panel = stage.window.panel.as_ref().unwrap();
    let all = panel.buttons();
    let all = all.map(|spot| (spot.label.to_owned(), spot.is_off));
    all.filter(|(label, _)| !label.is_empty()).collect()
}

fn press(stage: &mut Stage, label: &str) {
    let panel = stage.window.panel.as_ref().unwrap();
    let area = panel.buttons().find(|spot| spot.label == label);
    let area = area.unwrap().area;
    stage.click(area);
    stage.draw();
}

#[test]
fn tela_diz_como_cada_disco_esta() {
    let t = text();
    let mut stage = Stage::new("discos-abre", 3);
    stage.window.run(Command::Drives);
    stage.draw();
    assert_eq!(asked(&mut stage), 1);
    assert_eq!(form(&stage).title, t.drives_title);
    assert_eq!(form(&stage).list.empty, t.busy);
    // Sem disco nenhum na lista, só há o que fechar.
    let off = |off| {
        [
            (t.take.to_owned(), off),
            (t.drives_again.to_owned(), off),
            (t.close.to_owned(), false),
        ]
    };
    assert_eq!(buttons(&stage), off(true));
    assert_eq!(place(&stage), Some(Place::Button));
    stage.hear(News::Drives(Some(both(Standing::Reading))));
    stage.draw();
    assert_eq!(buttons(&stage), off(false));
    assert_eq!(place(&stage), Some(Place::List));
    let items = &form(&stage).list.items;
    let ends = Some(("ext4".to_owned(), t.drives_standing[1]));
    assert_eq!((&items[1].name[..], &items[1].ends), ("/mnt/fotos", &ends));
    let heard = stage.window.tree();
    let lines = heard.nodes.iter().filter(|one| one.role == Role::Row);
    let lines: Vec<_> = lines.map(|one| one.name.clone()).collect();
    let spoken = format!("/mnt/fotos, ext4, {}", t.drives_standing[1]);
    assert!(lines.contains(&spoken), "{lines:?}");

    // Ninguém respondeu, e a tela continua perguntando.
    stage.hear(News::Drives(None));
    stage.draw();
    assert_eq!(form(&stage).list.empty, t.offline);
    assert_eq!(buttons(&stage), off(true));
    assert!(stage.window.rest().unwrap() <= Duration::from_secs(1));
    stage.window.recheck = Some(Instant::now());
    stage.window.tick(false);
    assert_eq!(asked(&mut stage), 1);
}

#[test]
fn disco_sai_e_volta_com_a_senha() {
    let t = text();
    let mut stage = open("discos-tira", both(Standing::Ready));
    stage.key(key::DOWN);
    assert_eq!(form(&stage).list.at, Some(1));
    press(&mut stage, t.take);
    assert_eq!(altered(&mut stage), [Alter::LeaveOut(2)]);
    assert_eq!(form(&stage).news.0, t.drives_asking_here);
    // Com a pergunta na tela não dá para fazer outra, e o que o serviço responde continua chegando.
    assert!(buttons(&stage)[..2].iter().all(|(_, is_off)| *is_off));
    assert_eq!(place(&stage), Some(Place::List));
    stage.key(key::DEL);
    stage.hear(News::Drives(Some(both(Standing::Out))));
    stage.draw();
    assert_eq!(altered(&mut stage), []);
    assert_eq!(form(&stage).list.at, Some(1));

    stage.hear(News::Altered(Ended::Done));
    stage.draw();
    assert_eq!(form(&stage).news, (t.drives_left.to_owned(), false));
    let item = &form(&stage).list.items[1];
    assert!(item.is_faint);
    assert_eq!(buttons(&stage)[0], (t.drives_put.to_owned(), false));
    // O Del não põe de volta, e o último que resta não sai.
    stage.key(key::DEL);
    assert_eq!(altered(&mut stage), []);
    stage.key(key::UP);
    stage.draw();
    assert_eq!(buttons(&stage)[0], (t.take.to_owned(), true));
    stage.key(key::DOWN);
    stage.draw();
    press(&mut stage, t.drives_put);
    assert_eq!(altered(&mut stage), [Alter::TakeIn(2)]);
    stage.hear(News::Altered(Ended::Done));
    assert_eq!(form(&stage).news.0, t.drives_back);
    press(&mut stage, t.drives_again);
    assert_eq!(altered(&mut stage), [Alter::Again]);
}

#[test]
fn quem_desiste_ou_nao_pode_fica_sabendo() {
    let t = text();
    let mut stage = open("discos-nega", both(Standing::Ready));
    let mut ask = |ended: Ended| {
        press(&mut stage, t.drives_again);
        assert_eq!(altered(&mut stage), [Alter::Again]);
        stage.hear(News::Altered(ended));
        stage.draw();
        let copied = stage.wishes().into_iter().find_map(|wish| match wish {
            Wish::Copy(clip) => Some(clip.text),
            _ => None,
        });
        (form(&stage).news.clone(), copied)
    };
    assert_eq!(ask(Ended::GaveUp), ((String::new(), false), None));
    let line = "sudo snout-service rebuild".to_owned();
    assert_eq!(
        ask(Ended::Unasked(line.clone())),
        ((t.drives_by_hand.to_owned(), true), Some(line))
    );
    for (number, line) in [(libc::EACCES, t.denied), (libc::ENOENT, t.offline)] {
        let (news, _) = ask(Ended::Failed(number));
        assert_eq!(news, (line.to_owned(), true));
    }
}

/// O pedido continua valendo com a tela fechada, e a resposta não pode mexer na que estiver aberta agora.
#[test]
fn resposta_que_chega_com_a_tela_fechada() {
    let mut stage = open("discos-fecha", both(Standing::Ready));
    press(&mut stage, text().drives_again);
    stage.key(key::ESC);
    assert!(stage.window.panel.is_none());
    stage.hear(News::Altered(Ended::Done));
    stage.hear(News::Drives(Some(both(Standing::Ready))));
    assert!(stage.window.panel.is_none());
    stage.window.run(Command::Options);
    stage.hear(News::Altered(Ended::Unasked("sudo x".into())));
    let copied = stage.wishes();
    assert!(!copied.iter().any(|wish| matches!(wish, Wish::Copy(_))));
}
