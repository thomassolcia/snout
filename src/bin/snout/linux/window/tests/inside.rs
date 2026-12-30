//! A busca que abre os arquivos, do lado da janela. Aqui não há serviço que responda, e o programa destes testes não sabe ler nada: o que se confere é o que a janela faz com isso. A leitura de verdade está em `tests/peneira.rs`.

use super::*;
use crate::linux::menu;

fn found(stage: &Stage, base: Option<u32>, has_news: bool) -> View {
    let mut view = View::waiting(stage.window.serial, 7, base);
    view.has_news = has_news;
    view
}

/// Espera a leitura parar, o que sem serviço é logo.
fn settle(stage: &Stage) {
    let start = Instant::now();
    while stage.window.is_growing() {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "a leitura ficou esperando"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn leitura_que_nao_da_certo_e_dita_e_nao_passa_por_lista_vazia() {
    let t = text();
    let mut stage = Stage::new("dentro", 0);
    stage.window.write("conteúdo:nota");
    let view = found(&stage, Some(3), false);
    stage.window.view = Arc::new(view.clone());
    stage.window.look_into(&view);
    settle(&stage);
    assert_eq!(stage.window.explanation(), t.look_failed);
    assert!(stage.window.note().starts_with(t.look_failed));
    // Outra busca esquece a leitura da anterior.
    stage.window.write("nota");
    stage.window.view = Arc::new(found(&stage, None, false));
    assert_eq!(stage.window.explanation(), t.nothing);
}

/// Só começa a ler quem pediu isso, e o que mudou no disco espera a vez dele.
#[test]
fn leitura_so_comeca_quando_precisa() {
    let mut stage = Stage::new("dentro-quando", 0);
    for (search, base, is_wanted) in [
        ("nota", Some(3), false),
        ("conteúdo:nota", Some(0), false),
        ("conteúdo:nota", None, false),
        ("aberturas:3", Some(3), false),
        ("largura:>100", Some(3), true),
    ] {
        stage.window.write(search);
        let view = found(&stage, base, false);
        stage.window.look_into(&view);
        assert_eq!(stage.window.reading().is_some(), is_wanted, "{search}");
    }
    stage.window.write("conteúdo:nota");
    let mut old = found(&stage, Some(3), false);
    old.serial -= 1;
    stage.window.look_into(&old);
    assert_eq!(stage.window.reading(), None, "a lista era de outra busca");

    let view = found(&stage, None, true);
    stage.window.look_into(&view);
    let due = stage.window.inside.due.unwrap();
    assert!(due > Instant::now() + Duration::from_secs(4));
    stage.window.look_into(&view);
    assert_eq!(
        stage.window.inside.due,
        Some(due),
        "a hora marcada não anda"
    );
    assert!(stage.window.rest().is_some());
}

#[test]
fn aberturas_ainda_nao_sao_contadas_aqui_e_a_janela_diz() {
    let mut stage = Stage::new("dentro-aberturas", 0);
    stage.window.write("aberturas:3");
    stage.window.view = Arc::new(found(&stage, Some(3), false));
    assert_eq!(stage.window.explanation(), text().no_runs);
}

#[test]
fn menu_poe_o_termo_com_o_cursor_entre_as_aspas() {
    let term = text().inside.1;
    let mut stage = Stage::new("dentro-menu", 0);
    stage.window.write("nota ");
    stage.window.run(menu::Command::Inside);
    let field = &stage.window.field;
    assert_eq!(field.text, format!("nota {term}"));
    assert_eq!(field.marked(), field.text.len() - 1..field.text.len() - 1);
    stage.window.field.put("lua");
    stage.window.wrote();
    let wanted = format!("nota {}lua\"", &term[..term.len() - 1]);
    assert_eq!(stage.window.field.text, wanted);
    // Com um termo desses já no campo, só o teclado volta para lá.
    stage.window.run(menu::Command::Inside);
    assert_eq!(stage.window.field.text, wanted);
}
