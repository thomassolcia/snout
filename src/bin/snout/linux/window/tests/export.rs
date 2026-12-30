//! A lista indo para um arquivo. Aqui não há quem mostre a tela de salvar, e então o caminho é escrito na nossa.

use super::super::super::form::{Form, Purpose};
use super::*;
use crate::extras::Extra;
use std::fs;
use std::path::Path;

fn form(stage: &Stage) -> &Form {
    stage.window.panel.as_ref().unwrap().as_form().unwrap()
}

fn write(stage: &mut Stage, path: &Path) {
    stage.window.pen_mut().mark_all();
    stage.window.pen_mut().put(path.to_str().unwrap());
    stage.window.wrote();
}

/// Espera a lista sair e entrega à janela a notícia de como foi.
fn wait(stage: &mut Stage) {
    while stage.window.leaving.is_some() {
        let news = stage.letters.recv_timeout(Duration::from_secs(20));
        stage.window.take(news.unwrap());
    }
}

/// Dois escolhidos vêm do serviço, que aqui não existe, e por isso a encomenda é posta à mão.
fn ask(stage: &mut Stage) {
    let rows = [0, 1].map(|at| stage.window.view.row(at).unwrap().clone());
    let parcel = super::super::Parcel {
        list: crate::export::List::These(rows.to_vec()),
        extras: Vec::new(),
        count: 2,
        format: crate::export::Format::Csv,
    };
    stage.window.ask_folder(Errand::Save(Box::new(parcel)));
}

#[test]
fn lista_vai_para_o_arquivo_escrito() {
    let t = text();
    let folder = std::env::temp_dir().join(format!("snout-janela-lista-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let mut stage = Stage::new("exportar", 5);
    ask(&mut stage);
    assert_eq!(form(&stage).inputs[0].title, t.export_file);
    assert!(
        form(&stage)
            .text(0)
            .ends_with(&format!("/{}.csv", t.export_name))
    );
    assert!(form(&stage).title.contains('2'));
    write(&mut stage, &folder.join("não há").join("lista.txt"));
    assert_eq!(
        (form(&stage).can, &*form(&stage).news.0),
        (false, t.export_wrong)
    );
    let path = folder.join("lista.txt");
    write(&mut stage, &path);
    assert_eq!((form(&stage).can, &*form(&stage).news.0), (true, ""));
    stage.key(key::ENTER);
    assert!(stage.window.panel.is_none());
    assert_eq!(stage.window.note(), t.exporting);
    assert!(!stage.window.state(Command::Export).0);
    assert!(
        !stage.window.state(Command::StopExport).0,
        "é rápido demais para parar"
    );
    wait(&mut stage);
    assert_eq!(stage.window.note(), t.exported_many.replace('*', "2"));
    let text = fs::read_to_string(&path).unwrap();
    assert_eq!(text, "/fotos/praia/foto 0.jpg\n/fotos/praia/foto 1.jpg\n");
    // A próxima começa na mesma pasta, e quem repete o nome é avisado.
    ask(&mut stage);
    assert!(form(&stage).text(0).starts_with(folder.to_str().unwrap()));
    write(&mut stage, &path);
    assert_eq!(
        (form(&stage).can, &*form(&stage).news.0),
        (true, t.export_over)
    );
    fs::remove_dir_all(&folder).unwrap();
    stage.key(key::ENTER);
    assert!(
        stage.window.panel.is_some(),
        "a pasta sumiu enquanto a tela estava aberta"
    );
}

#[test]
fn lista_que_nao_saiu_diz_por_que() {
    let t = text();
    let folder = std::env::temp_dir().join(format!("snout-sem-lista-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let mut stage = Stage::new("exportar-nada", 5);
    // Um endereço em que ninguém atende.
    stage.window.pipe = "snout-teste-ninguem".to_owned();
    stage.window.run(Command::Export);
    let path = folder.join("lista.csv");
    write(&mut stage, &path);
    stage.key(key::ENTER);
    wait(&mut stage);
    let panel = stage.window.panel.as_ref().unwrap();
    assert_eq!(panel.words(), (t.export_failed, t.export_lost));
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn colunas_da_tela_vao_junto_e_a_leitura_pode_parar() {
    let mut stage = Stage::new("exportar-colunas", 5);
    assert!(
        stage
            .window
            .toggle_extra(Extra::new("System.Title", "Título"))
    );
    stage.window.run(Command::Export);
    let Purpose::Into(Errand::Save(parcel)) = &form(&stage).purpose else {
        panic!("não perguntou onde salvar");
    };
    assert_eq!(parcel.count, 5);
    assert_eq!(parcel.extras[0].field, "System.Title");
    let mut parcel = parcel.clone();
    stage.key(key::ESC);
    let row = stage.window.view.row(0).unwrap().clone();
    parcel.list = crate::export::List::These(vec![row; 200_000]);
    let folder = std::env::temp_dir().join(format!("snout-parar-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    stage.window.save_list(*parcel, folder.join("lista.csv"));
    assert!(stage.window.state(Command::StopExport).0);
    stage.window.run(Command::StopExport);
    assert!(!stage.window.state(Command::StopExport).0);
    wait(&mut stage);
    // Quem mandou parar já sabe que a lista não saiu.
    assert!(stage.window.panel.is_none());
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
    fs::remove_dir_all(&folder).unwrap();
}
