//! The search that opens the files, on the window's side. Here there is no service to answer, and the program of these tests can't read anything: what is checked is what the window does with that. The real reading is in `tests/peneira.rs`.

use super::*;
use crate::linux::menu;

fn found(stage: &Stage, base: Option<u32>, has_news: bool) -> View {
    let mut view = View::waiting(stage.window.serial, 7, base);
    view.has_news = has_news;
    view
}

/// Waits for the reading to stop, which without a service is soon.
fn settle(stage: &Stage) {
    let start = Instant::now();
    while stage.window.is_growing() {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the read was left waiting"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn failed_read_is_said_and_does_not_pass_for_an_empty_list() {
    let t = text();
    let mut stage = Stage::new("dentro", 0);
    stage.window.write("conteúdo:nota");
    let view = found(&stage, Some(3), false);
    stage.window.view = Arc::new(view.clone());
    stage.window.look_into(&view);
    settle(&stage);
    assert_eq!(stage.window.explanation(), t.look_failed);
    assert!(stage.window.note().starts_with(t.look_failed));
    // Another search forgets the reading of the previous one.
    stage.window.write("nota");
    stage.window.view = Arc::new(found(&stage, None, false));
    assert_eq!(stage.window.explanation(), t.nothing);
}

/// Reading only starts for whoever asked for it, and what changed on disk waits its turn.
#[test]
fn reading_only_starts_when_needed() {
    let mut stage = Stage::new("dentro-quando", 0);
    for (search, base, is_wanted) in [
        ("nota", Some(3), false),
        ("conteúdo:nota", Some(0), false),
        ("conteúdo:nota", None, false),
        ("aberturas:3", Some(3), true),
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
    assert_eq!(
        stage.window.reading(),
        None,
        "the list was from another search"
    );

    let view = found(&stage, None, true);
    stage.window.look_into(&view);
    let due = stage.window.inside.due.unwrap();
    assert!(due > Instant::now() + Duration::from_secs(4));
    stage.window.look_into(&view);
    assert_eq!(
        stage.window.inside.due,
        Some(due),
        "the set time does not move"
    );
    assert!(stage.window.rest().is_some());
}

#[test]
fn menu_adds_the_term_with_the_caret_between_the_quotes() {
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
    // With such a term already in the field, only the keyboard goes back there.
    stage.window.run(menu::Command::Inside);
    assert_eq!(stage.window.field.text, wanted);
}
