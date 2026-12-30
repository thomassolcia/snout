//! O que se arrasta na lista: o retângulo e os arquivos.

use super::super::super::canvas::Area;
use super::*;
use crate::cells::Look;

fn flat(stage: &Stage) -> Vec<u32> {
    let ranges = stage.window.choice.now.items.ranges();
    ranges.iter().flat_map(|range| range.clone()).collect()
}

/// Um ponto da janela, em pontos da tela.
fn go(stage: &mut Stage, (x, y): (i32, i32)) {
    stage.point(Area::new(x, y, 0, 0));
}

fn press(stage: &mut Stage, place: (i32, i32)) {
    go(stage, place);
    stage.hear(News::Press(Button::Left));
}

fn release(stage: &mut Stage) {
    stage.hear(News::Release(Button::Left));
}

fn hold(stage: &mut Stage, bit: u32) {
    stage.hear(News::Hold([bit, 0, 0, 0]));
}

/// Um lugar da linha `at` que não é o nome: o começo da coluna da pasta.
fn aside(stage: &Stage, at: i32) -> (i32, i32) {
    let (_, folder) = stage.window.places.columns[1];
    let row = stage.row(at);
    (folder.x + 40, row.y + row.h / 2)
}

fn on_name(stage: &Stage, at: i32) -> (i32, i32) {
    let row = stage.row(at);
    (row.x + 40, row.y + row.h / 2)
}

#[test]
fn retangulo_escolhe_as_linhas_que_toca() {
    let mut stage = Stage::new("retangulo", 10);
    let (from, to) = (aside(&stage, 6), aside(&stage, 3));
    press(&mut stage, from);
    assert_eq!(flat(&stage), [6]);
    // Um tremor da mão ainda é um clique.
    go(&mut stage, (from.0 + 2, from.1 - 2));
    assert!(!stage.window.is_framing());
    go(&mut stage, to);
    assert_eq!(flat(&stage), [3, 4, 5, 6]);
    // As setas partem do lado em que o mouse está, e o Shift, do outro.
    let now = &stage.window.choice.now;
    assert_eq!((now.focus, now.anchor), (Some(3), Some(6)));
    let back = aside(&stage, 5);
    go(&mut stage, back);
    assert_eq!(flat(&stage), [5, 6]);
    release(&mut stage);
    assert!(!stage.window.is_framing());
    assert_eq!(flat(&stage), [5, 6]);
    go(&mut stage, to);
    assert_eq!(flat(&stage), [5, 6], "o botão já subiu");
    assert!(stage.wishes().iter().all(|w| !matches!(w, Wish::Drag(..))));
}

#[test]
fn retangulo_que_comeca_no_vazio_solta_o_que_havia() {
    let mut stage = Stage::new("retangulo-vazio", 4);
    let name = stage.row(0);
    stage.click(name);
    let (x, y) = aside(&stage, 7);
    press(&mut stage, (x, y));
    assert!(flat(&stage).is_empty());
    let to = aside(&stage, 2);
    go(&mut stage, to);
    assert_eq!(flat(&stage), [2, 3]);
    go(&mut stage, (x, y - 20));
    assert!(flat(&stage).is_empty());
    release(&mut stage);
}

#[test]
fn ctrl_troca_de_lado_e_shift_soma() {
    let mut stage = Stage::new("retangulo-teclas", 10);
    let (from, to) = (aside(&stage, 1), aside(&stage, 3));
    press(&mut stage, from);
    go(&mut stage, to);
    release(&mut stage);
    assert_eq!(flat(&stage), [1, 2, 3]);
    hold(&mut stage, 4);
    let (from, to) = (aside(&stage, 5), aside(&stage, 3));
    press(&mut stage, from);
    assert_eq!(flat(&stage), [1, 2, 3, 5]);
    go(&mut stage, to);
    assert_eq!(flat(&stage), [1, 2, 4, 5]);
    // Voltar devolve o que estava escolhido.
    let back = aside(&stage, 5);
    go(&mut stage, back);
    assert_eq!(flat(&stage), [1, 2, 3, 5]);
    release(&mut stage);
    // No vazio, com a tecla segurada, nada se perde.
    let (from, to) = (aside(&stage, 12), aside(&stage, 9));
    press(&mut stage, from);
    assert_eq!(flat(&stage), [1, 2, 3, 5]);
    go(&mut stage, to);
    release(&mut stage);
    assert_eq!(flat(&stage), [1, 2, 3, 5, 9]);
    hold(&mut stage, 1);
    press(&mut stage, from);
    let to = aside(&stage, 8);
    go(&mut stage, to);
    release(&mut stage);
    assert_eq!(flat(&stage), [1, 2, 3, 5, 8, 9]);
    hold(&mut stage, 0);
}

#[test]
fn retangulo_na_grade_pega_so_as_colunas_dele() {
    let mut stage = Stage::new("retangulo-grade", 100);
    stage.with(key::BOTH, key::THREE);
    assert_eq!(stage.window.settings.look, Look::Medium);
    stage.draw();
    let columns = stage.window.places.flow.columns;
    assert!(columns > 3);
    // Entre o primeiro e o segundo item da fileira de cima, até o meio do terceiro da de baixo.
    let (first, second) = (stage.window.item_area(0), stage.window.item_area(1));
    let gap = (first.right() + second.x) / 2;
    let last = stage.window.item_area(columns + 2);
    press(&mut stage, (gap, first.y + 10));
    assert!(flat(&stage).is_empty());
    go(&mut stage, (last.x + last.w / 2, last.y + last.h / 2));
    assert_eq!(flat(&stage), [1, 2, columns + 1, columns + 2]);
    release(&mut stage);
}

#[test]
fn lista_rola_com_o_mouse_fora_dela() {
    let mut stage = Stage::new("retangulo-rola", 200);
    let from = aside(&stage, 2);
    press(&mut stage, from);
    let below = stage.window.places.list.below();
    go(&mut stage, (from.0, below + 40));
    let many = flat(&stage).len();
    assert!(stage.window.rest().unwrap() <= Duration::from_millis(30));
    for _ in 0..500 {
        stage.window.roll_on();
    }
    assert!(stage.window.top > 0.0);
    assert!(flat(&stage).len() > many);
    assert_eq!(flat(&stage).last(), Some(&199));
    assert_eq!(flat(&stage)[0], 2);
    // No fim da lista não há mais o que rolar, e a janela pode dormir.
    let due = stage.window.pull.as_ref().and_then(Pull::due);
    assert_eq!(due, None);
    // De volta para dentro ela para.
    let list = stage.window.places.list;
    go(&mut stage, (from.0, list.y - 5));
    assert!(stage.window.pull.as_ref().and_then(Pull::due).is_some());
    go(&mut stage, (from.0, list.y + 50));
    assert_eq!(stage.window.pull.as_ref().and_then(Pull::due), None);
    // A roda também leva o retângulo junto.
    let before = flat(&stage);
    stage.hear(News::Wheel(-6.0));
    assert_ne!(flat(&stage), before);
    release(&mut stage);
}

#[test]
fn retangulo_aparece_na_cor_da_escolha_e_some() {
    let mut stage = Stage::new("retangulo-cor", 3);
    let accent = 0xFF00_0000 | stage.window.palette().accent;
    let (x, y) = aside(&stage, 9);
    press(&mut stage, (x, y));
    go(&mut stage, (x + 60, y - 60));
    let wide = stage.window.dots().0;
    let dot = |dots: &[u32], x: i32, y: i32| dots[(y * wide + x) as usize];
    let dots = stage.draw();
    assert_eq!(dot(&dots, x + 30, y - 60), accent);
    assert_eq!(dot(&dots, x, y - 30), accent);
    let inside = dot(&dots, x + 30, y - 30);
    assert_ne!(inside, accent);
    release(&mut stage);
    let dots = stage.draw();
    assert_ne!(dot(&dots, x + 30, y - 30), inside);
    assert_ne!(dot(&dots, x, y - 30), accent);
}

fn dragged(stage: &mut Stage) -> Vec<Clip> {
    let wishes = stage.wishes().into_iter();
    let all = wishes.filter_map(|wish| match wish {
        Wish::Drag(clip, tag) => {
            assert_eq!(tag.dots.len(), (tag.size.0 * tag.size.1) as usize);
            Some(clip)
        }
        _ => None,
    });
    all.collect()
}

#[test]
fn nome_leva_o_arquivo_e_o_resto_da_linha_nao() {
    let mut stage = Stage::new("levar", 10);
    let (from, to) = (on_name(&stage, 2), on_name(&stage, 5));
    press(&mut stage, from);
    assert_eq!(flat(&stage), [2]);
    go(&mut stage, (from.0 + 2, from.1));
    assert!(dragged(&mut stage).is_empty());
    go(&mut stage, to);
    let clips = dragged(&mut stage);
    assert_eq!(clips.len(), 1);
    assert_eq!(clips[0].files, [b"/fotos/praia/foto 2.jpg".to_vec()]);
    assert!(!clips[0].is_cut);
    // Quem segue o mouse agora é o sistema, e a janela não fica achando que o botão está apertado.
    assert_eq!(stage.window.pressed, Spot::Nothing);
    assert_eq!(flat(&stage), [2]);
    go(&mut stage, from);
    assert!(dragged(&mut stage).is_empty());
    // A linha já está escolhida, e então vale em qualquer lugar dela. Passou o tempo de um clique duplo.
    stage.window.click = None;
    let from = aside(&stage, 2);
    press(&mut stage, from);
    go(&mut stage, (from.0 + 30, from.1));
    assert_eq!(dragged(&mut stage).len(), 1);
}

#[test]
fn clique_num_de_varios_so_vale_quando_o_botao_sobe() {
    let mut stage = Stage::new("levar-varios", 10);
    let (from, to) = (aside(&stage, 1), aside(&stage, 3));
    press(&mut stage, from);
    go(&mut stage, to);
    release(&mut stage);
    let name = on_name(&stage, 2);
    press(&mut stage, name);
    assert_eq!(flat(&stage), [1, 2, 3]);
    release(&mut stage);
    assert_eq!(flat(&stage), [2]);
}

/// Trocar a busca no meio do arraste não pode escolher itens que a pessoa nem viu.
#[test]
fn outra_busca_acaba_com_o_retangulo() {
    let mut stage = Stage::new("retangulo-busca", 10);
    let (from, to) = (aside(&stage, 1), aside(&stage, 3));
    press(&mut stage, from);
    go(&mut stage, to);
    assert!(stage.window.is_framing());
    stage.window.write("outra");
    assert!(!stage.window.is_framing());
    let before = flat(&stage);
    let to = aside(&stage, 5);
    go(&mut stage, to);
    assert_eq!(flat(&stage), before);
}
