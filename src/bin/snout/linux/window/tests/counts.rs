//! Quantas vezes cada item foi aberto, do lado da janela. O arquivo em que isso fica tem os testes dele na biblioteca.

use super::*;

fn count(stage: &Stage, at: u32) -> u32 {
    let path = format!("/fotos/praia/foto {at}.jpg");
    runs::get(&stage.window.home, path.as_bytes()).count
}

#[test]
fn abrir_conta_e_so_o_que_foi_aberto() {
    let mut stage = Stage::new("contar", 10);
    stage.click(stage.row(1));
    assert_eq!(count(&stage, 1), 0);
    stage.key(key::ENTER);
    stage.key(key::ENTER);
    stage.with(key::SHIFT, key::DOWN);
    // Dois escolhidos vêm do serviço, que aqui não existe, e por isso são postos à mão.
    let rows: Vec<Row> = [1, 2]
        .map(|at| stage.window.view.row(at).unwrap().clone())
        .to_vec();
    stage.window.go(Action::Open, rows.clone());
    stage.window.go(Action::CopyPath, rows.clone());
    assert_eq!([0, 1, 2].map(|at| count(&stage, at)), [0, 3, 1]);
    assert_eq!(stage.opened().len(), 4);

    let can = |stage: &Stage, command| stage.window.state(command);
    assert_eq!(can(&stage, Command::KeepRuns), (true, true));
    stage.window.run(Command::KeepRuns);
    assert_eq!(can(&stage, Command::KeepRuns), (true, false));
    stage.window.go(Action::Open, rows);
    assert_eq!(count(&stage, 1), 3, "a contagem estava desligada");
    assert_eq!(can(&stage, Command::ClearRuns), (true, false));
    stage.window.run(Command::ClearRuns);
    assert_eq!(count(&stage, 1), 0);
    assert_eq!(can(&stage, Command::ClearRuns), (false, false));
}
