//! The disks dialog. The test itself answers for the service and for the administrator.

use super::super::super::drives::Ended;
use super::super::super::panel::Place;
use super::super::tree::Role;
use super::*;
use crate::drives::Drive;
use snout::protocol::{Alter, DiskInfo, Standing};

fn drive(title: &str, serial: u32, standing: Standing) -> Drive {
    Drive {
        info: DiskInfo {
            letter: '\0',
            serial,
            has_journal: true,
            standing,
        },
        title: title.into(),
        system: "ext4".into(),
    }
}

fn both(second: Standing) -> Vec<Drive> {
    vec![
        drive(text().drives_root, 1, Standing::Ready),
        drive("/mnt/fotos", 2, second),
    ]
}

fn form(stage: &Stage) -> &super::super::super::form::Form {
    stage.window.panel.as_ref().unwrap().as_form().unwrap()
}

/// Opens the dialog with the service's answer already given.
fn open(name: &str, all: Vec<Drive>) -> Stage {
    let mut stage = Stage::new(name, 3);
    stage.window.run(Command::Drives);
    stage.draw();
    assert_eq!(asked(&mut stage), 1);
    stage.hear(News::Drives(Some(all)));
    stage.draw();
    stage
}

/// How many times the service was asked since the last count.
fn asked(stage: &mut Stage) -> usize {
    let all = stage.wishes();
    all.iter().filter(|wish| **wish == Wish::Drives).count()
}

/// What was asked of the administrator.
fn altered(stage: &mut Stage) -> Vec<Alter> {
    let all = stage.wishes().into_iter();
    all.filter_map(|wish| match wish {
        Wish::Alter(what) => Some(what),
        _ => None,
    })
    .collect()
}

fn place(stage: &Stage) -> Option<Place> {
    let panel = stage.window.panel.as_ref().unwrap();
    panel.kind(panel.pointed())
}

/// The buttons of the dialog, and whether each one is disabled.
fn buttons(stage: &Stage) -> Vec<(String, bool)> {
    let panel = stage.window.panel.as_ref().unwrap();
    let all = panel.buttons();
    let all = all.map(|spot| (spot.label.to_owned(), spot.is_off));
    all.filter(|(label, _)| !label.is_empty()).collect()
}

fn press(stage: &mut Stage, label: &str) {
    let panel = stage.window.panel.as_ref().unwrap();
    let area = panel.buttons().find(|spot| spot.label == label);
    let area = area.unwrap().area;
    stage.click(area);
    stage.draw();
}

#[test]
fn dialog_says_how_each_disk_is() {
    let t = text();
    let mut stage = Stage::new("discos-abre", 3);
    stage.window.run(Command::Drives);
    stage.draw();
    assert_eq!(asked(&mut stage), 1);
    assert_eq!(form(&stage).title, t.drives_title);
    assert_eq!(form(&stage).list.empty, t.busy);
    // With no disk at all in the list, there is only closing left.
    let off = |off| {
        [
            (t.take.to_owned(), off),
            (t.drives_again.to_owned(), off),
            (t.close.to_owned(), false),
        ]
    };
    assert_eq!(buttons(&stage), off(true));
    assert_eq!(place(&stage), Some(Place::Button));
    stage.hear(News::Drives(Some(both(Standing::Reading))));
    stage.draw();
    assert_eq!(buttons(&stage), off(false));
    assert_eq!(place(&stage), Some(Place::List));
    let items = &form(&stage).list.items;
    let ends = Some(("ext4".to_owned(), t.drives_standing[1]));
    assert_eq!((&items[1].name[..], &items[1].ends), ("/mnt/fotos", &ends));
    let heard = stage.window.tree();
    let lines = heard.nodes.iter().filter(|one| one.role == Role::Row);
    let lines: Vec<_> = lines.map(|one| one.name.clone()).collect();
    let spoken = format!("/mnt/fotos, ext4, {}", t.drives_standing[1]);
    assert!(lines.contains(&spoken), "{lines:?}");

    // Nobody answered, and the dialog keeps asking.
    stage.hear(News::Drives(None));
    stage.draw();
    assert_eq!(form(&stage).list.empty, t.offline);
    assert_eq!(buttons(&stage), off(true));
    assert!(stage.window.rest().unwrap() <= Duration::from_secs(1));
    stage.window.recheck = Some(Instant::now());
    stage.window.tick(false);
    assert_eq!(asked(&mut stage), 1);
}

#[test]
fn disk_leaves_and_returns_with_the_password() {
    let t = text();
    let mut stage = open("discos-tira", both(Standing::Ready));
    stage.key(key::DOWN);
    assert_eq!(form(&stage).list.at, Some(1));
    press(&mut stage, t.take);
    assert_eq!(altered(&mut stage), [Alter::LeaveOut(2)]);
    assert_eq!(form(&stage).news.0, t.drives_asking_here);
    // With the question on screen no other can be asked, and what the service answers keeps arriving.
    assert!(buttons(&stage)[..2].iter().all(|(_, is_off)| *is_off));
    assert_eq!(place(&stage), Some(Place::List));
    stage.key(key::DEL);
    stage.hear(News::Drives(Some(both(Standing::Out))));
    stage.draw();
    assert_eq!(altered(&mut stage), []);
    assert_eq!(form(&stage).list.at, Some(1));

    stage.hear(News::Altered(Ended::Done));
    stage.draw();
    assert_eq!(form(&stage).news, (t.drives_left.to_owned(), false));
    let item = &form(&stage).list.items[1];
    assert!(item.is_faint);
    assert_eq!(buttons(&stage)[0], (t.drives_put.to_owned(), false));
    // Del doesn't put back, and the last one left doesn't go.
    stage.key(key::DEL);
    assert_eq!(altered(&mut stage), []);
    stage.key(key::UP);
    stage.draw();
    assert_eq!(buttons(&stage)[0], (t.take.to_owned(), true));
    stage.key(key::DOWN);
    stage.draw();
    press(&mut stage, t.drives_put);
    assert_eq!(altered(&mut stage), [Alter::TakeIn(2)]);
    stage.hear(News::Altered(Ended::Done));
    assert_eq!(form(&stage).news.0, t.drives_back);
    press(&mut stage, t.drives_again);
    assert_eq!(altered(&mut stage), [Alter::Again]);
}

#[test]
fn whoever_gives_up_or_is_not_allowed_is_told() {
    let t = text();
    let mut stage = open("discos-nega", both(Standing::Ready));
    let mut ask = |ended: Ended| {
        press(&mut stage, t.drives_again);
        assert_eq!(altered(&mut stage), [Alter::Again]);
        stage.hear(News::Altered(ended));
        stage.draw();
        let copied = stage.wishes().into_iter().find_map(|wish| match wish {
            Wish::Copy(clip) => Some(clip.text),
            _ => None,
        });
        (form(&stage).news.clone(), copied)
    };
    assert_eq!(ask(Ended::GaveUp), ((String::new(), false), None));
    let line = "sudo snout-service rebuild".to_owned();
    assert_eq!(
        ask(Ended::Unasked(line.clone())),
        ((t.drives_by_hand.to_owned(), true), Some(line))
    );
    for (number, line) in [(libc::EACCES, t.denied), (libc::ENOENT, t.offline)] {
        let (news, _) = ask(Ended::Failed(number));
        assert_eq!(news, (line.to_owned(), true));
    }
}

/// The request still holds with the dialog closed, and the answer can't touch the one that is open now.
#[test]
fn answer_that_arrives_with_the_dialog_closed() {
    let mut stage = open("discos-fecha", both(Standing::Ready));
    press(&mut stage, text().drives_again);
    stage.key(key::ESC);
    assert!(stage.window.panel.is_none());
    stage.hear(News::Altered(Ended::Done));
    stage.hear(News::Drives(Some(both(Standing::Ready))));
    assert!(stage.window.panel.is_none());
    stage.window.run(Command::Options);
    stage.hear(News::Altered(Ended::Unasked("sudo x".into())));
    let copied = stage.wishes();
    assert!(!copied.iter().any(|wish| matches!(wish, Wish::Copy(_))));
}
