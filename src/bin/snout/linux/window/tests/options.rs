//! As Opções: o que cada parte mostra, o que as teclas fazem e a volta de uma tela aberta por ela.

use super::super::super::form::{Form, Sheets};
use super::super::super::panel::Place;
use super::super::tree::{Role, is};
use super::*;
use crate::tastes::{Taste, Tastes};
use snout::units::Units;

fn form(stage: &Stage) -> &Form {
    stage.window.panel.as_ref().unwrap().as_form().unwrap()
}

fn sheets(stage: &Stage) -> &Sheets {
    form(stage).sheets().unwrap()
}

fn open(name: &str) -> Stage {
    let mut stage = Stage::new(name, 5);
    stage.hear(News::Top(false));
    stage.window.run(Command::Options);
    stage.draw();
    stage
}

fn pointed(stage: &Stage) -> Place {
    let panel = stage.window.panel.as_ref().unwrap();
    panel.kind(panel.pointed()).unwrap()
}

/// Leva o teclado, por Tab, até onde este comando está.
fn go(stage: &mut Stage, command: Command) {
    let at = sheets(stage).commands.iter().position(|c| *c == command);
    let at = at.unwrap();
    for _ in 0..40 {
        if matches!(pointed(stage), Place::Check(now) | Place::Radio(now) if now == at) {
            return;
        }
        stage.key(key::TAB);
    }
    panic!("{command:?} não está nesta parte");
}

fn is_on(stage: &Stage, command: Command) -> bool {
    let at = sheets(stage).commands.iter().position(|c| *c == command);
    form(stage).checks[at.unwrap()].is_on
}

#[test]
fn setas_trocam_de_parte_e_o_tab_so_para_na_que_esta_a_mostra() {
    let mut stage = open("opcoes-partes");
    let count = sheets(&stage).all.len();
    assert_eq!(pointed(&stage), Place::Section(0));
    let area = stage.window.panel.as_ref().unwrap().area;
    for at in 1..count {
        stage.key(key::DOWN);
        stage.draw();
        assert_eq!(sheets(&stage).at, at);
        assert_eq!(pointed(&stage), Place::Section(at));
        // A tela não muda de tamanho de uma parte para a outra.
        assert_eq!(stage.window.panel.as_ref().unwrap().area, area);
    }
    // Na última não há para onde ir.
    stage.key(key::DOWN);
    assert_eq!(sheets(&stage).at, count - 1);
    stage.key(key::TAB);
    assert!(!matches!(pointed(&stage), Place::Section(_)));
    stage.with(key::SHIFT, key::TAB);
    assert_eq!(pointed(&stage), Place::Section(count - 1));
}

#[test]
fn guardar_no_icone_fica_apagado_sem_o_icone() {
    let command = Command::Taste(Taste::CloseToIcon);
    let mut stage = open("opcoes-icone");
    let at = |stage: &Stage| {
        let at = sheets(stage).commands.iter().position(|c| *c == command);
        Place::Check(at.unwrap())
    };
    let spot = |stage: &Stage| {
        let panel = stage.window.panel.as_ref().unwrap();
        panel.find(at(stage)).unwrap()
    };
    let answer = |stage: &Stage| {
        let panel = stage.window.panel.as_ref().unwrap();
        panel.answer(spot(stage))
    };
    assert_eq!(answer(&stage), None);
    let has_icon = super::super::super::outside::Outside {
        has_icon: true,
        combo: None,
    };
    has_icon.save(&stage.window.home);
    stage.window.fill_options();
    stage.draw();
    assert!(answer(&stage).is_some());
}

#[test]
fn caixa_vale_na_hora_e_a_tela_continua_aberta() {
    let mut stage = open("opcoes-caixas");
    stage.window.answer(Answer::Section(2));
    for command in [Taste::Stripes, Taste::OneClick].map(Command::Taste) {
        go(&mut stage, command);
        assert!(!is_on(&stage, command));
        stage.key(key::SPACE);
        assert!(is_on(&stage, command));
    }
    let kept = Tastes::load(&stage.window.home);
    assert!(kept.has(Taste::Stripes) && kept.has(Taste::OneClick));
    // O Enter faz o mesmo que o espaço.
    stage.key(key::ENTER);
    assert!(!is_on(&stage, Command::Taste(Taste::OneClick)));
    stage.key(key::ESC);
    assert!(stage.window.panel.is_none());
}

#[test]
fn bolinhas_trocam_pelas_setas_sem_sair_da_escolha() {
    let mut stage = open("opcoes-bolinhas");
    stage.window.answer(Answer::Section(2));
    let units = |stage: &Stage| stage.window.tastes.units;
    go(&mut stage, Command::Units(Units::Automatic));
    // Antes da primeira não há outra.
    stage.key(key::LEFT);
    assert_eq!(units(&stage), Units::Automatic);
    for expected in [Units::Bytes, Units::Kilo, Units::Mega, Units::Mega] {
        stage.key(key::RIGHT);
        assert_eq!(units(&stage), expected);
        assert!(is_on(&stage, Command::Units(expected)));
    }
    // O Tab sai da escolha de uma vez, e a volta para na que vale.
    stage.key(key::TAB);
    assert!(matches!(pointed(&stage), Place::Check(_)));
    stage.with(key::SHIFT, key::TAB);
    let at = form(&stage).checks.iter().position(|check| check.is_on);
    let radio = |at: usize| sheets(&stage).commands[at] == Command::Units(Units::Mega);
    assert!(
        matches!(pointed(&stage), Place::Radio(at) if radio(at)),
        "{at:?}"
    );
}

#[test]
fn tela_aberta_por_ela_volta_para_ela_com_o_que_mudou() {
    let t = text();
    let mut stage = open("opcoes-volta");
    for command in [Command::HotKey, Command::Shortcuts, Command::Without] {
        stage.window.answer(Answer::Open(command));
        stage.draw();
        assert!(!stage.window.panel.as_ref().unwrap().is_options());
        stage.key(key::ESC);
        assert_eq!(form(&stage).title, t.options_title, "{command:?}");
    }
    // Um aviso por cima dela também devolve o lugar.
    stage.window.tell("Título", "Texto");
    stage.key(key::ENTER);
    assert_eq!(form(&stage).title, t.options_title);
    stage.key(key::ESC);
    assert!(stage.window.panel.is_none() && stage.window.under.is_empty());
}

#[test]
fn o_que_muda_por_fora_acerta_a_tela_aberta() {
    let mut stage = open("opcoes-fora");
    assert!(!is_on(&stage, Command::OnTop));
    stage.hear(News::Top(true));
    assert!(is_on(&stage, Command::OnTop));
    Tastes::keep(&stage.window.home, Taste::Foot, false).unwrap();
    stage.hear(News::State {
        is_active: true,
        is_wide: false,
        is_full: false,
    });
    assert!(!is_on(&stage, Command::Taste(Taste::Foot)));
}

#[test]
fn numa_janela_pequena_tudo_cabe_na_largura_e_o_resto_rola() {
    let mut stage = open("opcoes-pequena");
    let (w, h) = LEAST_SIZE;
    stage.hear(News::Size(0, w, h));
    for at in 0..sheets(&stage).all.len() {
        stage.window.answer(Answer::Section(at));
        stage.draw();
        let panel = stage.window.panel.as_ref().unwrap();
        for shown in panel.buttons() {
            let area = shown.area;
            assert!(area.x >= panel.area.x && area.right() <= panel.area.right());
        }
    }
    // O Tab rola até o que está fora da vista.
    stage.window.answer(Answer::Section(0));
    go(&mut stage, Command::Taste(Taste::Icon));
    let panel = stage.window.panel.as_ref().unwrap();
    let icon = panel.buttons().nth(panel.pointed()).unwrap().area;
    let place = (icon.x as f32 + 2.0, icon.y as f32 + 2.0);
    assert_eq!(panel.hit(place.0, place.1), Some(panel.pointed()));
}

#[test]
fn quem_ouve_sabe_a_parte_a_escolha_e_o_que_ha_atras_de_um_botao() {
    let t = text();
    let mut stage = open("opcoes-ouvida");
    stage.key(key::DOWN);
    stage.key(key::UP);
    let tree = stage.window.tree();
    let node = tree.focused().unwrap();
    assert_eq!((node.role, &node.name[..]), (Role::Row, t.parts[0]));
    assert_eq!(node.place, Some((1, sheets(&stage).all.len() as u32)));
    assert!(node.states & is::SELECTED != 0);
    stage.key(key::TAB);
    let tree = stage.window.tree();
    let node = tree.focused().unwrap();
    assert_eq!(node.role, Role::Button);
    assert_eq!(node.about, format!("{}. {}", t.key_title, t.key_none));
    go(&mut stage, Command::Colors(Theme::Windows));
    let tree = stage.window.tree();
    let node = tree.focused().unwrap();
    assert_eq!(
        (node.role, &node.about[..]),
        (Role::Radio, &plain(t.theme)[..])
    );
    assert!(node.states & is::CHECKED != 0);
}
