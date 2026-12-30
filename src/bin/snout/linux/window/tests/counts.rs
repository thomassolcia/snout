//! How many times each item was opened, on the window's side. The file this is kept in has its tests in the library.

use super::*;

fn count(stage: &Stage, at: u32) -> u32 {
    let path = format!("/fotos/praia/foto {at}.jpg");
    runs::get(&stage.window.home, path.as_bytes()).count
}

#[test]
fn opening_counts_and_only_what_was_opened() {
    let mut stage = Stage::new("contar", 10);
    stage.click(stage.row(1));
    assert_eq!(count(&stage, 1), 0);
    stage.key(key::ENTER);
    stage.key(key::ENTER);
    stage.with(key::SHIFT, key::DOWN);
    // Two selected items come from the service, which doesn't exist here, and so they are put in by hand.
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
    assert_eq!(count(&stage, 1), 3, "counting was off");
    assert_eq!(can(&stage, Command::ClearRuns), (true, false));
    stage.window.run(Command::ClearRuns);
    assert_eq!(count(&stage, 1), 0);
    assert_eq!(can(&stage, Command::ClearRuns), (false, false));
}
