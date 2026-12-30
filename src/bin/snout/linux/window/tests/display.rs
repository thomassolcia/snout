//! O que cada gosto muda na janela.

use super::super::super::line::FOLDER;
use super::*;
use snout::units::Units;

fn turn(stage: &mut Stage, taste: Taste) {
    stage.window.run(Command::Taste(taste));
    stage.draw();
}

/// A janela ficou para trás ou voltou para a frente.
fn front(stage: &mut Stage, is_active: bool) {
    stage.hear(News::State {
        is_active,
        is_wide: false,
        is_full: false,
    });
}

#[test]
fn barra_escondida_aparece_enquanto_o_alt_a_usa() {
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
    // A letra do menu também o abre, embaixo do título dele.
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
fn rodape_escondido_volta_so_para_dar_um_aviso() {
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
fn linhas_alternadas_pintam_uma_sim_outra_nao() {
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
fn um_clique_abre_e_o_segundo_nao_abre_de_novo() {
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
    // Quem segura o Ctrl está escolhendo vários.
    stage.hear(News::Hold([4, 0, 0, 0]));
    stage.click(stage.row(3));
    stage.hear(News::Hold([0; 4]));
    assert!(stage.opened().is_empty());
    // E quem arrasta não clicou.
    let (_, y) = stage.point(stage.row(4));
    stage.hear(News::Press(Button::Left));
    stage.hear(News::Point(0, 500.0, y + 60.0));
    stage.hear(News::Point(0, 500.0, y));
    stage.hear(News::Release(Button::Left));
    assert!(stage.opened().is_empty());
}

#[test]
fn clique_na_coluna_da_pasta_abre_a_pasta() {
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
fn lista_so_aparece_depois_de_se_escrever() {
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
    // Com um filtro ligado já se pediu alguma coisa.
    stage.window.only_kind(Some(Kind::Audio));
    stage.fill(0);
    assert_ne!(stage.window.explanation(), text().idle);
}

#[test]
fn gosto_mudado_em_outra_janela_vale_quando_esta_volta() {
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
fn numeros_na_unidade_nova_cabem_na_coluna() {
    let mut stage = Stage::new("gosto-unidade", 5);
    stage.window.run(Command::Units(Units::Bytes));
    let wide = stage.window.settings.widths[line::SIZE];
    assert!(wide > line::WIDTHS[line::SIZE], "{wide}");
    assert_eq!(
        stage.window.state(Command::Units(Units::Bytes)),
        (true, true)
    );
    // Este número é do processo inteiro, e os outros testes contam com o de fábrica.
    stage.window.run(Command::Units(Units::Automatic));
}
