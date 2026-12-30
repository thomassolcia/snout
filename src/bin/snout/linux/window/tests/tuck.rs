//! The window that the X stores in the tray icon. The test itself answers for the icon and for the other windows.

use super::super::super::bus::{Bus, Message, Value};
use super::super::super::desk::{Desk, Told};
use super::super::super::outside::Outside;
use super::super::super::wait::Called;
use super::super::super::{HAS_ICON, TUCKED};
use super::super::saved::Listed;
use super::super::tuck::Tuck;
use super::*;
use crate::shelf::Tabbing;
use crate::tastes::{Taste, Tastes};
use snout::kind::Kind as Only;

/// What the user chose: close to the icon, have the icon and clear the search.
fn stage(name: &str, [closes, has_icon, clears]: [bool; 3]) -> (Stage, Bus) {
    let home = TestKey::new(name);
    Tastes::keep(&home.0, Taste::CloseToIcon, closes).unwrap();
    Tastes::keep(&home.0, Taste::Clear, clears).unwrap();
    Outside {
        has_icon,
        combo: None,
    }
    .save(&home.0);
    let mut stage = Stage::at(home, name, 5);
    let (bus, other) = Bus::pipe();
    stage.window.desk = Desk::over(bus, true);
    let mut system = Bus::over(other);
    system.read().unwrap();
    (stage, system)
}

fn asked(system: &mut Bus, member: &str) -> Message {
    let all = system.read().unwrap();
    let found = all.into_iter().find(|one| one.member == member);
    found.unwrap_or_else(|| panic!("nobody asked for {member}"))
}

/// Presses the X and answers the two questions it asks.
fn close(stage: &mut Stage, system: &mut Bus, count: usize) {
    stage.hear(News::Close);
    assert!(!stage.window.is_over && !stage.window.is_away());
    let icon = asked(system, HAS_ICON);
    system.reply(&icon, vec![Value::Bool(true)]).unwrap();
    stage.window.listen();
    let owners = (0..count).map(|at| format!(":1.{at}").as_str().into());
    let owners = Value::List("s".to_owned(), owners.collect());
    let sisters = asked(system, "ListQueuedOwners");
    system.reply(&sisters, vec![owners]).unwrap();
    stage.window.listen();
}

const ALL: [bool; 3] = [true, true, false];

#[test]
fn hidden_window_returns_as_it_was() {
    let (mut stage, mut system) = stage("icone-volta", ALL);
    stage.window.write("praia");
    stage.window.run(Command::Only(Some(Only::Picture)));
    stage.wishes();
    close(&mut stage, &mut system, 1);
    assert!(stage.window.is_away() && !stage.window.is_over);
    assert_eq!(stage.wishes(), [Wish::Hide(FIRST_SIZE)]);
    // Idle, it doesn't wake up even to blink the caret.
    assert_eq!(stage.window.rest(), None);
    let name = asked(&mut system, "RequestName");
    assert_eq!(name.text(0), TUCKED);

    let rise = Told::Called(Called::Rise(Some("abc".to_owned())));
    stage.window.hear(rise);
    assert!(!stage.window.is_away());
    assert_eq!(stage.wishes(), [Wish::Rise(Some("abc".to_owned()))]);
    assert_eq!(asked(&mut system, "ReleaseName").text(0), TUCKED);
    let field = &stage.window.field;
    assert_eq!((&*field.text, field.chosen()), ("praia", "praia"));
    assert_eq!(stage.window.kind, Some(Only::Picture));
    // And it can be hidden again.
    close(&mut stage, &mut system, 1);
    assert!(stage.window.is_away());
}

#[test]
fn with_nowhere_to_hide_it_closes() {
    // Whoever didn't ask for this, or doesn't have the icon, isn't even asked about.
    for (at, choice) in [[false, true, false], [true, false, false]]
        .into_iter()
        .enumerate()
    {
        let (mut stage, _system) = stage(&format!("icone-nao-{at}"), choice);
        stage.hear(News::Close);
        assert!(stage.window.is_over, "{choice:?}");
    }
    let (mut stage, mut system) = self::stage("icone-fecha", ALL);
    close(&mut stage, &mut system, 2);
    assert!(stage.window.is_over, "there was another window");

    // The icon may not have appeared, and whoever shows it may be from a version that doesn't know how to answer.
    for has_answer in [true, false] {
        let (mut stage, mut system) = self::stage("icone-sumiu", ALL);
        stage.hear(News::Close);
        let icon = asked(&mut system, HAS_ICON);
        if has_answer {
            system.reply(&icon, vec![Value::Bool(false)]).unwrap();
        } else {
            system.refuse(&icon).unwrap();
        }
        stage.window.listen();
        assert!(stage.window.is_over);
    }

    // Nobody answered.
    let (mut stage, _system) = self::stage("icone-mudo", ALL);
    stage.hear(News::Close);
    let rest = stage.window.rest().unwrap();
    assert!(rest <= std::time::Duration::from_millis(500));
    stage.window.tuck = Tuck::Asking(Instant::now());
    stage.window.tick(false);
    assert!(stage.window.is_over);

    let (mut stage, _system) = self::stage("icone-lista", ALL);
    let list = Listed::at(std::path::Path::new("/x/HD.efu"), "nada".to_owned());
    stage.window = stage.window.of_list(list);
    stage.hear(News::Close);
    assert!(stage.window.is_over, "the icon cannot bring back a list");
}

/// With the search empty Esc is the tab's X, and that of the only tab is the window's. Quit really closes.
#[test]
fn esc_closes_the_tab_and_then_hides_the_window() {
    let (mut stage, mut system) = stage("icone-esc", ALL);
    stage.window.run(Command::Tab(Tabbing::New));
    assert_eq!(stage.window.shelf.count(), 2);
    stage.key(key::ESC);
    assert_eq!(stage.window.shelf.count(), 1);
    assert!(!stage.window.is_over);
    stage.key(key::ESC);
    assert!(!stage.window.is_over);
    assert_eq!(asked(&mut system, HAS_ICON).member, HAS_ICON);
    stage.window.run(Command::Exit);
    assert!(stage.window.is_over);
}

#[test]
fn called_before_the_answer_the_window_never_leaves() {
    let (mut stage, mut system) = stage("icone-pressa", ALL);
    stage.hear(News::Close);
    let icon = asked(&mut system, HAS_ICON);
    stage.window.hear(Told::Called(Called::Rise(None)));
    system.reply(&icon, vec![Value::Bool(false)]).unwrap();
    stage.window.listen();
    assert!(!stage.window.is_over && !stage.window.is_away());
}

#[test]
fn hidden_window_does_not_get_lost() {
    let (mut stage, mut system) = stage("icone-orfa", ALL);
    close(&mut stage, &mut system, 1);
    let owner = |new: &str| {
        let name = super::super::super::WAITER;
        vec![Value::from(name), ":1.5".into(), new.into()]
    };
    let mut tell = |stage: &mut Stage, new| {
        let place = ("/", "org.freedesktop.DBus");
        let told = system.signal(place.0, place.1, "NameOwnerChanged", owner(new));
        told.unwrap();
        stage.window.listen();
    };
    // Changing the key changes who shows the icon, and the new one comes in right after.
    tell(&mut stage, "");
    assert!(stage.window.rest().is_some());
    tell(&mut stage, ":1.6");
    assert_eq!(stage.window.rest(), None);
    tell(&mut stage, "");
    stage.window.tuck = Tuck::Away(Some(Instant::now()));
    stage.window.tick(false);
    assert!(stage.window.is_over);

    let (mut stage, mut system) = self::stage("icone-sem-conversa", ALL);
    close(&mut stage, &mut system, 1);
    drop(system);
    stage.window.listen();
    assert!(stage.window.is_over);

    let (mut stage, mut system) = self::stage("icone-sair", ALL);
    close(&mut stage, &mut system, 1);
    stage.window.hear(Told::Called(Called::Quit));
    assert!(stage.window.is_over);
}

#[test]
fn search_is_only_cleared_for_those_who_wanted_it() {
    for clears in [false, true] {
        let left = if clears { "" } else { "praia" };
        let (mut stage, mut system) = stage(&format!("limpa-{clears}"), [true, true, clears]);
        let fill = |stage: &mut Stage| {
            stage.window.write("praia");
            stage.window.kind = Some(Only::Picture);
        };
        fill(&mut stage);
        close(&mut stage, &mut system, 1);
        stage.window.hear(Told::Called(Called::Rise(None)));
        assert_eq!(stage.window.field.text, left);
        assert_eq!(stage.window.kind.is_none(), clears);
        // Minimizing with its own button and from outside.
        for is_ours in [true, false] {
            fill(&mut stage);
            stage.wishes();
            if is_ours {
                let button = stage.window.frame_buttons()[2];
                stage.click(button);
                assert!(stage.wishes().contains(&Wish::Act(Deed::Least)));
            } else {
                stage.hear(News::Least);
            }
            assert_eq!(stage.window.field.text, left);
        }
        if clears {
            stage.with(key::CTRL, key::Z);
            assert_eq!(stage.window.field.text, "praia");
        }
    }
}

#[test]
fn close_to_tray_only_enables_with_the_icon() {
    for has_icon in [true, false] {
        let (stage, _system) = stage(&format!("icone-menu-{has_icon}"), [true, has_icon, false]);
        let state = stage.window.state(Command::Taste(Taste::CloseToIcon));
        assert_eq!(state, (has_icon, true));
    }
}
