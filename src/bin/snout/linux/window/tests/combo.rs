//! A escolha da tecla que abre o Snout de qualquer lugar.

use super::super::super::outside::{Outcome, Outside, Report, Swap};
use super::*;

const LOGO: u32 = 125;

fn notes(stage: &Stage) -> String {
    stage.window.panel.as_ref().unwrap().words().1.to_owned()
}

fn shown(stage: &Stage) -> String {
    let panel = stage.window.panel.as_ref().unwrap();
    panel.combo().unwrap().0.to_owned()
}

fn swaps(stage: &mut Stage) -> Vec<Swap> {
    let all = stage.wishes().into_iter();
    all.filter_map(|wish| match wish {
        Wish::Outside(swap) => Some(swap),
        _ => None,
    })
    .collect()
}

fn hold(stage: &mut Stage, bits: u32, key: u32) {
    stage.hear(News::Hold([bits, 0, 0, 0]));
    stage.key(key);
    stage.hear(News::Hold([0; 4]));
}

const CTRL_ALT: u32 = 4 | 8;
const SUPER: u32 = 0x40;
const S: u32 = 31;
const TAB: u32 = 15;

fn done(key: Outcome) -> Report {
    Report {
        icon: Outcome::Off,
        key,
        real: None,
    }
}

#[test]
fn combinacao_apertada_na_tela_e_a_escolhida() {
    let t = text();
    let mut stage = Stage::new("combo-escolhida", 3);
    stage.window.run(Command::HotKey);
    stage.draw();
    assert_eq!(shown(&stage), t.key_none);
    assert!(notes(&stage).starts_with(t.key_hint));
    stage.wishes();
    // As teclas que só acompanham as outras ainda não dizem nada.
    stage.key(LOGO);
    assert!(notes(&stage).starts_with(t.key_hint));
    hold(&mut stage, CTRL_ALT, S);
    let Swap::Key(Some(combo)) = swaps(&mut stage)[0] else {
        panic!()
    };
    assert_eq!(combo.short("Space"), "Ctrl+Alt+S");
    assert_eq!(shown(&stage), "Ctrl + Alt + S");
    // Com o Shift a letra chega maiúscula, e a tecla é a mesma.
    hold(&mut stage, SUPER | 1, S);
    let Swap::Key(Some(combo)) = swaps(&mut stage)[0] else {
        panic!()
    };
    assert_eq!(combo.short("Space"), "Super+Shift+S");
}

#[test]
fn combinacao_que_nao_serve_diz_por_que_e_nao_troca_nada() {
    let t = text();
    let mut stage = Stage::new("combo-recusada", 3);
    stage.window.run(Command::HotKey);
    let start = |line: &str| line.split('*').next_back().unwrap().to_owned();
    hold(&mut stage, 4, S);
    assert!(
        notes(&stage).contains(&start(t.key_few)),
        "{}",
        notes(&stage)
    );
    stage.key(S);
    assert!(notes(&stage).contains(&start(t.key_few)));
    hold(&mut stage, CTRL_ALT, TAB);
    assert!(notes(&stage).starts_with(t.key_wrong));
    assert!(swaps(&mut stage).is_empty());
    assert_eq!(shown(&stage), t.key_none);
    // O Esc e o Tab sozinhos continuam sendo da tela.
    stage.key(TAB);
    assert!(stage.window.panel.is_some());
    stage.key(key::ESC);
    assert!(stage.window.panel.is_none());
}

#[test]
fn resposta_do_ambiente_aparece_mesmo_com_a_tela_fechada() {
    let t = text();
    let mut stage = Stage::new("combo-resposta", 3);
    stage.window.run(Command::HotKey);
    hold(&mut stage, CTRL_ALT, S);
    let swap = swaps(&mut stage)[0];
    let Swap::Key(combo) = swap else { panic!() };
    let taken = t.key_taken.replace('*', "Ctrl + Alt + S");
    stage.hear(News::Outside(swap, done(Outcome::Taken)));
    assert!(notes(&stage).starts_with(&taken));
    assert_eq!(shown(&stage), t.key_none);
    stage.window.panel = None;
    stage.hear(News::Outside(swap, done(Outcome::Taken)));
    assert_eq!(notes(&stage), taken);
    // Sem tecla nenhuma, não há processo de que falar.
    stage.window.panel = None;
    stage.window.run(Command::HotKey);
    stage.hear(News::Outside(swap, done(Outcome::Lost)));
    assert_eq!(notes(&stage), t.key_lost);
    // A que deu certo só aparece para quem ainda está na tela.
    stage.window.panel = None;
    stage.hear(News::Outside(swap, done(Outcome::Done)));
    assert!(stage.window.panel.is_none());
    let saved = Outside {
        has_icon: false,
        combo,
    };
    saved.save(&stage.window.home);
    stage.window.run(Command::HotKey);
    stage.draw();
    assert_eq!(shown(&stage), "Ctrl + Alt + S");
    // E dá para ficar sem nenhuma, pelo botão.
    stage.key(TAB);
    stage.key(key::ENTER);
    assert_eq!(swaps(&mut stage), [Swap::Key(None)]);
    assert_eq!(shown(&stage), t.key_none);
}

#[test]
fn icone_liga_pelo_menu_e_avisa_quando_nao_ha_onde_aparecer() {
    let mut stage = Stage::new("combo-icone", 3);
    assert_eq!(
        stage.window.state(Command::Taste(Taste::Icon)),
        (true, false)
    );
    stage.window.run(Command::Taste(Taste::Icon));
    assert_eq!(swaps(&mut stage), [Swap::Icon(true)]);
    let report = |icon| Report {
        icon,
        key: Outcome::Off,
        real: None,
    };
    stage.hear(News::Outside(Swap::Icon(true), report(Outcome::Done)));
    assert!(stage.window.panel.is_none());
    stage.hear(News::Outside(Swap::Icon(true), report(Outcome::Lost)));
    assert_eq!(notes(&stage), text().icon_lost);
    let saved = Outside {
        has_icon: true,
        combo: None,
    };
    saved.save(&stage.window.home);
    assert_eq!(
        stage.window.state(Command::Taste(Taste::Icon)),
        (true, true)
    );
    stage.window.run(Command::Taste(Taste::Icon));
    assert_eq!(swaps(&mut stage), [Swap::Icon(false)]);
}

#[test]
fn chamado_de_fora_poe_a_janela_na_frente_sem_menu_nenhum() {
    use super::super::super::desk::Told;
    use super::super::super::wait::Called;
    let mut stage = Stage::new("combo-chamado", 3);
    stage.window.open_bar(0);
    stage.wishes();
    let rise = || Told::Called(Called::Rise(Some("abc".to_owned())));
    let state = |is_active| News::State {
        is_active,
        is_wide: false,
        is_full: false,
    };
    let rises = |stage: &mut Stage| -> Vec<Option<String>> {
        let all = stage.wishes().into_iter();
        all.filter_map(|wish| match wish {
            Wish::Rise(token) => Some(token),
            _ => None,
        })
        .collect()
    };
    let late = || std::thread::sleep(RISE + std::time::Duration::from_millis(5));
    stage.hear(state(false));
    stage.window.hear(rise());
    assert!(stage.window.menus.is_empty());
    assert_eq!(rises(&mut stage), [Some("abc".to_owned())]);
    assert!(stage.window.rest().is_some_and(|rest| rest <= RISE));
    // O ambiente que atendeu a senha não precisa de mais nada.
    stage.hear(state(true));
    late();
    stage.window.tick(false);
    assert!(rises(&mut stage).is_empty());
    // O que só marcou a janela como urgente, sim.
    stage.hear(state(false));
    stage.window.hear(rise());
    rises(&mut stage);
    late();
    stage.window.tick(false);
    assert_eq!(rises(&mut stage), [None]);
    stage.window.tick(false);
    assert!(rises(&mut stage).is_empty());
    // Quem já está na frente não é refeita à toa.
    stage.hear(state(true));
    stage.window.hear(rise());
    late();
    stage.window.tick(false);
    assert_eq!(rises(&mut stage), [Some("abc".to_owned())]);
    stage.window.hear(Told::Called(Called::Quit));
    assert!(stage.window.is_over);
}
