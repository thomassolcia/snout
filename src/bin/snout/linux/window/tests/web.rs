//! The dialog of search through the browser. The test itself would be the one serving, and nothing here opens a port.

use super::super::super::form::{Form, Part};
use super::super::super::panel::Place;
use super::super::tree::Role;
use super::*;
use snout::web::{Config, PORT, Secret};

const PASSWORD: &str = "maçã verde";

fn form(stage: &Stage) -> &Form {
    stage.window.panel.as_ref().unwrap().as_form().unwrap()
}

fn open(name: &str) -> Stage {
    let mut stage = Stage::new(name, 3);
    stage.window.run(Command::Web);
    stage.draw();
    stage
}

fn pointed(stage: &Stage) -> Place {
    let panel = stage.window.panel.as_ref().unwrap();
    panel.kind(panel.pointed()).unwrap()
}

fn go(stage: &mut Stage, place: Place) {
    let panel = stage.window.panel.as_mut().unwrap();
    panel.point_to(place);
}

/// Types in a field as a user would.
fn write(stage: &mut Stage, at: usize, text: &str) {
    go(stage, Place::Input(at));
    stage.window.pen_mut().mark_all();
    stage.hear(News::Pasted(text.to_owned()));
}

fn served(stage: &mut Stage) -> Vec<(Config, String)> {
    let all = stage.wishes().into_iter();
    all.filter_map(|wish| match wish {
        Wish::Serve(config, password) => Some((config, password)),
        _ => None,
    })
    .collect()
}

fn on(secret: Option<Secret>) -> Config {
    Config {
        is_on: true,
        secret,
        ..Config::default()
    }
}

#[test]
fn turning_on_starts_serving_and_the_dialog_stays_open() {
    let t = text();
    let mut stage = open("web-liga");
    assert_eq!(pointed(&stage), Place::Check(0));
    assert_eq!(form(&stage).text(0), PORT.to_string());
    assert_eq!(form(&stage).news, (t.web_is_off.to_owned(), false));
    assert!(
        form(&stage).is_off(&Answer::Browse),
        "there is nothing to open"
    );
    stage.key(key::SPACE);
    assert!(form(&stage).checks[0].is_on);
    stage.window.answer(Answer::Give);
    assert_eq!(served(&mut stage), [(on(None), String::new())]);
    // Until the answer comes, pressing again doesn't ask again.
    assert!(form(&stage).is_off(&Answer::Give));
    stage.window.answer(Answer::Give);
    assert!(served(&mut stage).is_empty());

    stage.hear(News::Served(PORT, Ok(on(None))));
    let news = &form(&stage).news;
    assert!(news.0.ends_with("http://127.0.0.1:8321/") && !news.1);
    assert!(!form(&stage).is_off(&Answer::Give) && !form(&stage).is_off(&Answer::Browse));
    stage.window.answer(Answer::Browse);
    let deadline = Instant::now() + std::time::Duration::from_secs(5);
    let mut opened = Vec::new();
    while opened.is_empty() && Instant::now() < deadline {
        opened = stage.opened();
    }
    assert_eq!(opened, ["127.0.0.1:8321"]);
}

#[test]
fn missing_choice_leads_to_its_field() {
    let t = text();
    let mut stage = open("web-falta");
    write(&mut stage, 0, "80");
    stage.key(key::ENTER);
    assert_eq!(form(&stage).news, (t.web_bad_port.to_owned(), true));
    assert_eq!(pointed(&stage), Place::Input(0));
    write(&mut stage, 0, "8080");
    go(&mut stage, Place::Check(1));
    stage.key(key::SPACE);
    stage.window.answer(Answer::Give);
    assert_eq!(form(&stage).news, (t.web_need.to_owned(), true));
    assert_eq!(pointed(&stage), Place::Input(1));
    write(&mut stage, 1, "curta");
    stage.key(key::ENTER);
    assert_eq!(form(&stage).news, (t.web_short.to_owned(), true));
    assert!(served(&mut stage).is_empty());
    write(&mut stage, 1, PASSWORD);
    stage.key(key::ENTER);
    let asked = served(&mut stage);
    assert_eq!(asked[0].1, PASSWORD);
    assert!(asked[0].0.is_open && asked[0].0.port == 8080);
}

/// What didn't work says why, even to whoever already closed the dialog, and the previous choice stays on screen.
#[test]
fn port_of_another_program_is_reported() {
    let t = text();
    let taken = || io::Error::from_raw_os_error(libc::EADDRINUSE);
    let line = t.web_taken.replace('*', "8080");
    let mut stage = open("web-porta");
    stage.window.answer(Answer::Give);
    stage.hear(News::Served(8080, Err(taken())));
    assert_eq!(form(&stage).news, (line.clone(), true));
    assert!(form(&stage).is_off(&Answer::Browse) && !form(&stage).is_off(&Answer::Give));
    stage.window.answer(Answer::Close);
    stage.hear(News::Served(8080, Ok(on(None))));
    assert!(stage.window.panel.is_none());
    stage.hear(News::Served(8080, Err(taken())));
    let panel = stage.window.panel.as_ref().unwrap();
    assert_eq!(panel.words(), (t.web_title, &*line));
}

#[test]
fn password_is_never_shown_copied_or_said() {
    let t = text();
    let mut stage = open("web-senha");
    write(&mut stage, 1, PASSWORD);
    let dots = "•".repeat(PASSWORD.chars().count());
    let tree = stage.window.tree();
    assert_eq!((&*tree.text, tree.caret), (&*dots, dots.len()));
    let field = &tree.nodes[tree.typed];
    assert_eq!((field.role, &*field.name), (Role::Secret, t.web_password));
    assert!(tree.nodes.iter().all(|node| !node.name.contains("maçã")));

    // The screen reader counts by what shows, and what it replaces is the right letter.
    let dot = "•".len();
    stage.window.put_text(dot * 2..dot * 4, "x");
    assert_eq!(form(&stage).text(1), "max verde");
    let area = stage.window.text_area(0..dot);
    assert!(area.w > 0);

    stage.wishes();
    stage.with(key::CTRL, key::A);
    for key in [key::C, key::X] {
        stage.with(key::CTRL, key);
    }
    assert!(stage.wishes().is_empty());
    assert_eq!(form(&stage).text(1), "max verde");

    // The click finds the letter among the dots.
    let typed = stage.window.pen().1;
    let zoom = stage.window.zoom as f32 / 120.0;
    let y = (typed.y + typed.h / 2) as f32 / zoom;
    stage.hear(News::Point(0, stage.window.caret(1) / zoom, y));
    stage.hear(News::Press(Button::Left));
    stage.hear(News::Release(Button::Left));
    assert_eq!(stage.window.pen().0.caret, 1);

    let secret = Secret::new(PASSWORD).unwrap();
    stage.window.answer(Answer::Give);
    stage.hear(News::Served(PORT, Ok(on(Some(secret)))));
    assert_eq!(form(&stage).text(1), "");
    stage.with(key::CTRL, key::Z);
    assert_eq!(form(&stage).text(1), "", "not even undo brings it back");
    stage.draw();
    let is_kept = |part: &Part| matches!(part, Part::Note(line) if line == t.web_keep);
    assert!(form(&stage).parts.iter().any(is_kept));
}
