//! The choice of the key that opens Snout from anywhere.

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
fn combination_pressed_in_the_dialog_is_the_chosen_one() {
    let t = text();
    let mut stage = Stage::new("combo-escolhida", 3);
    stage.window.run(Command::HotKey);
    stage.draw();
    assert_eq!(shown(&stage), t.key_none);
    assert!(notes(&stage).starts_with(t.key_hint));
    stage.wishes();
    // The keys that only accompany the others don't say anything yet.
    stage.key(LOGO);
    assert!(notes(&stage).starts_with(t.key_hint));
    hold(&mut stage, CTRL_ALT, S);
    let Swap::Key(Some(combo)) = swaps(&mut stage)[0] else {
        panic!()
    };
    assert_eq!(combo.short("Space"), "Ctrl+Alt+S");
    assert_eq!(shown(&stage), "Ctrl + Alt + S");
    // With Shift the letter arrives in uppercase, and the key is the same.
    hold(&mut stage, SUPER | 1, S);
    let Swap::Key(Some(combo)) = swaps(&mut stage)[0] else {
        panic!()
    };
    assert_eq!(combo.short("Space"), "Super+Shift+S");
}

#[test]
fn unfit_combination_says_why_and_changes_nothing() {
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
    // Esc and Tab alone still belong to the dialog.
    stage.key(TAB);
    assert!(stage.window.panel.is_some());
    stage.key(key::ESC);
    assert!(stage.window.panel.is_none());
}

#[test]
fn desktop_answer_shows_even_with_the_dialog_closed() {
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
    // With no key at all, there is no process to talk about.
    stage.window.panel = None;
    stage.window.run(Command::HotKey);
    stage.hear(News::Outside(swap, done(Outcome::Lost)));
    assert_eq!(notes(&stage), t.key_lost);
    // One that worked only shows to whoever is still on the dialog.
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
    // And it is possible to have none, through the button.
    stage.key(TAB);
    stage.key(key::ENTER);
    assert_eq!(swaps(&mut stage), [Swap::Key(None)]);
    assert_eq!(shown(&stage), t.key_none);
}

#[test]
fn icon_turns_on_from_the_menu_and_warns_when_it_cannot_show() {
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
fn call_from_outside_brings_the_window_forward_with_no_menu() {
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
    // A desktop that honored the pass needs nothing else.
    stage.hear(state(true));
    late();
    stage.window.tick(false);
    assert!(rises(&mut stage).is_empty());
    // One that only marked the window as urgent does.
    stage.hear(state(false));
    stage.window.hear(rise());
    rises(&mut stage);
    late();
    stage.window.tick(false);
    assert_eq!(rises(&mut stage), [None]);
    stage.window.tick(false);
    assert!(rises(&mut stage).is_empty());
    // A window that is already in front isn't remade for nothing.
    stage.hear(state(true));
    stage.window.hear(rise());
    late();
    stage.window.tick(false);
    assert_eq!(rises(&mut stage), [Some("abc".to_owned())]);
    stage.window.hear(Told::Called(Called::Quit));
    assert!(stage.window.is_over);
}
