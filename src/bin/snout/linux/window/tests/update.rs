//! The notice of a new version, from the menu bar to the page in the browser.

use super::super::super::panel::Place;
use super::*;
use snout::prefs;
use snout::update::Version;

/// What GitHub would have said, already saved.
fn found(stage: &Stage, version: &str) {
    let parts: Vec<u32> = version.split('.').map(|n| n.parse().unwrap()).collect();
    let number = parts[0] << 24 | parts[1] << 12 | parts[2];
    assert_eq!(Version::read(version).unwrap().to_string(), version);
    prefs::keep(&stage.window.home, "UpdateFound", Some(number)).unwrap();
}

fn title(stage: &Stage) -> String {
    let panel = stage.window.panel.as_ref().unwrap();
    panel.words().0.to_owned()
}

/// Presses the button of the dialog in this place, from the main one.
fn press(stage: &mut Stage, at: usize) {
    stage.draw();
    let panel = stage.window.panel.as_ref().unwrap();
    let buttons = panel.buttons().filter(|b| b.kind == Place::Button);
    let area = buttons.map(|b| b.area).nth(at).unwrap();
    stage.click(area);
}

fn asks(stage: &mut Stage) -> usize {
    let is_it = |wish: &Wish| matches!(wish, Wish::Update);
    stage.wishes().iter().filter(|wish| is_it(wish)).count()
}

#[test]
fn notice_sits_at_the_end_of_the_bar_and_opens_the_offer() {
    let mut stage = Stage::new("versao-barra", 5);
    assert_eq!(stage.window.places.update, Area::default());
    found(&stage, "99.0.0");
    stage.hear(News::Updated(true));
    // No one was waiting in front of a dialog.
    assert!(stage.window.panel.is_none());
    for is_framed in [false, true] {
        stage.hear(News::Framed(is_framed));
        stage.draw();
        let p = &stage.window.places;
        assert!(p.update.w > 0 && p.update.x > p.bar.last().unwrap().right());
        assert!(p.update.right() <= stage.window.dots().0);
        for button in stage.window.frame_buttons() {
            assert!(is_framed || p.update.right() <= button.x);
        }
    }
    stage.click(stage.window.places.update);
    assert_eq!(title(&stage), "Snout 99.0.0");
    let body = stage.window.panel.as_ref().unwrap().words().1.to_owned();
    assert!(body.contains(env!("CARGO_PKG_VERSION")), "{body}");
    press(&mut stage, 0);
    assert!(stage.window.panel.is_none());
    // In a test the browser does not exist, and what failed to open says which one it was.
    assert_eq!(stage.opened(), ["latest"]);
    assert!(stage.window.update.is_some());
}

#[test]
fn not_now_takes_the_notice_away_but_the_menu_still_finds_it() {
    let mut stage = Stage::new("versao-depois", 5);
    found(&stage, "99.0.0");
    stage.hear(News::Updated(true));
    stage.click(stage.window.places.update);
    press(&mut stage, 1);
    stage.draw();
    assert_eq!(stage.window.places.update, Area::default());
    stage.window.run(Command::Update);
    assert_eq!(title(&stage), "Snout 99.0.0");
    assert_eq!(asks(&mut stage), 0);
    stage.key(key::ESC);
    found(&stage, "99.0.1");
    stage.hear(News::Updated(true));
    assert!(stage.window.places.update.w > 0);
}

#[test]
fn menu_asks_and_says_how_it_ended() {
    let mut stage = Stage::new("versao-menu", 5);
    let t = text();
    for (answer, version, end) in [
        (true, None, t.update_none.to_owned()),
        (false, None, t.update_lost.to_owned()),
        (true, Some("99.0.0"), "Snout 99.0.0".to_owned()),
    ] {
        stage.window.run(Command::Update);
        assert_eq!(title(&stage), t.update_seeking);
        assert_eq!(asks(&mut stage), 1);
        if let Some(version) = version {
            found(&stage, version);
        }
        stage.hear(News::Updated(answer));
        assert_eq!(title(&stage), end);
        stage.draw();
        stage.key(key::ESC);
        assert!(stage.window.panel.is_none());
    }
}

#[test]
fn who_gave_up_waiting_is_left_alone() {
    let mut stage = Stage::new("versao-desiste", 5);
    stage.window.run(Command::Update);
    stage.draw();
    stage.key(key::ESC);
    stage.window.run(Command::About);
    stage.hear(News::Updated(false));
    assert_eq!(title(&stage), "Snout");
}

#[test]
fn asks_on_its_own_once_a_day_and_never_when_turned_off() {
    let mut stage = Stage::new("versao-dia", 5);
    stage.window.tick(true);
    assert_eq!(asks(&mut stage), 0);
    stage.window.watch_updates();
    stage.window.tick(true);
    assert_eq!(asks(&mut stage), 0);
    let late = |stage: &mut Stage| {
        stage.window.seek = Some(Instant::now());
        stage.window.tick(true);
        assert!(stage.window.seek.is_some_and(|at| at > Instant::now()));
        asks(stage)
    };
    assert_eq!(late(&mut stage), 1);
    let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_secs() as u32;
    prefs::keep(&stage.window.home, "UpdateAsked", Some(now)).unwrap();
    assert_eq!(late(&mut stage), 0);
    prefs::keep(&stage.window.home, "UpdateAsked", None).unwrap();
    stage.window.run(Command::Taste(Taste::Updates));
    assert_eq!(late(&mut stage), 0);
}

#[test]
fn turning_it_off_hides_what_was_already_found() {
    let mut stage = Stage::new("versao-desliga", 5);
    found(&stage, "99.0.0");
    stage.hear(News::Updated(true));
    assert!(stage.window.places.update.w > 0);
    stage.window.run(Command::Taste(Taste::Updates));
    stage.draw();
    assert_eq!(stage.window.places.update, Area::default());
    stage.window.run(Command::Taste(Taste::Updates));
    stage.draw();
    assert!(stage.window.places.update.w > 0);
}

#[test]
fn without_room_in_the_bar_the_notice_is_said() {
    for is_hidden in [true, false] {
        let mut stage = Stage::new(&format!("versao-aperto-{is_hidden}"), 5);
        if is_hidden {
            stage.window.run(Command::Taste(Taste::MenuBar));
        } else {
            stage.hear(News::Size(0, 420, LEAST_SIZE.1));
        }
        stage.draw();
        assert!(stage.window.said.is_none());
        found(&stage, "99.0.0");
        stage.hear(News::Updated(true));
        assert_eq!(stage.window.places.update, Area::default());
        let said = stage.window.said.as_ref().map(|(line, _)| line.clone());
        assert_eq!(said, stage.window.update_line());
    }
}

#[test]
fn screen_reader_finds_the_notice_and_presses_it() {
    let mut stage = Stage::new("versao-voz", 5);
    assert!(stage.window.tree().find("update").is_none());
    found(&stage, "99.0.0");
    stage.hear(News::Updated(true));
    let tree = stage.window.tree();
    let node = &tree.nodes[tree.find("update").unwrap()];
    assert_eq!(Some(node.name.clone()), stage.window.update_line());
    let touch = node.touch.unwrap();
    stage.window.touch(touch);
    assert_eq!(title(&stage), "Snout 99.0.0");
}
