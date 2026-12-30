//! What Snout leaves outside its window: the tray icon and the shortcut that opens it from anywhere.
//!
//! It is in a file apart from the window preferences. Those are saved when each window closes, and one that was already open would undo what was chosen in another.

use super::combo::Combo;
use super::screen::{News, Post};
use super::wait::{ANEW, is_x11};
use super::{APP, WAIT, gnome};
use snout::linux::start;
use snout::shelf;
use std::io::{BufRead, BufReader};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;

const NAME: &str = "Outside";

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Outside {
    pub has_icon: bool,
    pub combo: Option<Combo>,
}

/// What happened to one of the two things.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Outcome {
    /// Nobody asked.
    #[default]
    Off,
    Done,
    /// The shortcut already belongs to another.
    Taken,
    /// The desktop environment accepted, but the key is chosen there.
    Unset,
    /// This environment has no way to do it.
    Lost,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Report {
    pub icon: Outcome,
    pub key: Outcome,
    /// The shortcut that ended up in effect, when it is not the requested one.
    pub real: Option<Combo>,
}

impl Outcome {
    const NAMES: [(Self, &str); 5] = [
        (Self::Off, "off"),
        (Self::Done, "done"),
        (Self::Taken, "taken"),
        (Self::Unset, "unset"),
        (Self::Lost, "lost"),
    ];

    fn name(self) -> &'static str {
        Self::NAMES.iter().find(|one| one.0 == self).unwrap().1
    }

    fn read(name: &str) -> Self {
        let found = Self::NAMES.iter().find(|one| one.1 == name);
        found.map_or(Self::Lost, |one| one.0)
    }
}

impl Report {
    /// One line, which is what the waiter tells whoever opened it.
    pub fn line(self) -> String {
        let real = self.real.map(|combo| combo.short("Space"));
        let real = real.unwrap_or_default();
        format!("{} {} {real}", self.icon.name(), self.key.name())
    }

    /// One that died without saying anything achieved nothing.
    fn read(line: &str) -> Self {
        let mut words = line.split_whitespace();
        let mut next = || words.next().map_or(Outcome::Lost, Outcome::read);
        Self {
            icon: next(),
            key: next(),
            real: words.next().and_then(Combo::read),
        }
    }
}

impl Outside {
    pub fn load(home: &str) -> Self {
        let mut out = Self::default();
        for line in shelf::load(home, NAME).unwrap_or_default() {
            match line.split_once('=') {
                Some(("Icon", value)) => out.has_icon = value == "1",
                Some(("Key", value)) => out.combo = Combo::read(value),
                _ => {}
            }
        }
        out
    }

    pub fn save(&self, home: &str) {
        let mut lines = vec![format!("Icon={}", u32::from(self.has_icon))];
        lines.extend(self.combo.map(|key| format!("Key={}", key.short("Space"))));
        _ = shelf::save(home, NAME, &lines);
    }

    /// Whether something has to sit waiting. On GNOME the shortcut belongs to the system.
    pub fn needs_waiter(&self) -> bool {
        self.has_icon || self.combo.is_some() && !gnome::is_here()
    }
}

/// Starts the waiter. `is_new` says the shortcut is another one, and that the environment has to forget the previous one. If there was already one, it gives up its place, and if there is nothing to wait for the new one exits too.
fn start(program: &str, is_new: bool) -> Option<Child> {
    let mut command = Command::new(program);
    command.arg(WAIT).args(is_new.then_some(ANEW));
    command.stdin(Stdio::null()).process_group(0);
    command
        .env_remove("XDG_ACTIVATION_TOKEN")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()
}

/// Puts into effect what the user wants, and waits to learn the outcome.
fn settle(
    home: &str,
    (old, wanted): (Outside, Outside),
    program: &str,
    children: &mut Vec<Child>,
) -> Report {
    wanted.save(home);
    let needs_waiter = wanted.needs_waiter();
    // Without this file the icon and the shortcut still work until the user logs out.
    _ = start::save(APP, needs_waiter.then_some(program), WAIT);
    let is_gnome = gnome::is_here();
    let is_bound = is_gnome && gnome::bind(wanted.combo, program);
    let mut line = String::new();
    if let Some(mut child) = start(program, old.combo != wanted.combo) {
        let said = child.stdout.take();
        _ = said.map(|said| BufReader::new(said).read_line(&mut line));
        children.push(child);
    }
    let mut report = Report::read(&line);
    if is_gnome && wanted.combo.is_some() {
        report.key = if is_bound {
            Outcome::Done
        } else {
            Outcome::Lost
        };
    }
    if let Some(combo) = report.real.filter(|combo| wanted.combo != Some(*combo)) {
        // Next time starts from the shortcut that is in effect.
        let combo = Some(combo);
        Outside { combo, ..wanted }.save(home);
    }
    report
}

/// What to change.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Swap {
    Icon(bool),
    Key(Option<Combo>),
}

/// What remains after a change that did not work: what already worked before it. Where a portal keeps the shortcut, the previous one has already been forgotten (`has_old` false), and asking for it again would open another screen to confirm.
fn fallen(old: Outside, new: Outside, report: Report, has_old: bool) -> Outside {
    let mut out = new;
    let is_bound = matches!(report.key, Outcome::Done | Outcome::Unset);
    if new.combo != old.combo && new.combo.is_some() && !is_bound {
        out.combo = old.combo.filter(|_| has_old);
    }
    // An icon that does not show would leave a process sitting idle for nothing.
    if new.has_icon && !old.has_icon && report.icon != Outcome::Done {
        out.has_icon = false;
    }
    out
}

/// Changes what is outside the window. The answer arrives later as news, because it may depend on the user confirming the shortcut on a screen of the environment.
pub fn change(home: String, change: Swap, post: &Post) {
    // Two changes in a row must not run together: the second starts from what the first left.
    static TURN: Mutex<()> = Mutex::new(());
    let post = post.clone();
    std::thread::spawn(move || {
        let Some(program) = super::myself() else {
            return;
        };
        let program = program.to_string_lossy();
        let mut children = Vec::new();
        let turn = TURN.lock();
        let old = Outside::load(&home);
        let mut new = old;
        match change {
            Swap::Icon(has_icon) => new.has_icon = has_icon,
            Swap::Key(combo) => new.combo = combo,
        }
        let is_new = new.combo != old.combo;
        let report = if is_new && gnome::is_here() && new.combo.is_some_and(gnome::is_taken) {
            Report {
                key: Outcome::Taken,
                ..Report::default()
            }
        } else {
            let report = settle(&home, (old, new), &program, &mut children);
            let left = fallen(old, new, report, gnome::is_here() || is_x11());
            if left != new {
                settle(&home, (new, left), &program, &mut children);
            }
            report
        };
        drop(turn);
        post.send(News::Outside(change, report));
        // Someone has to wait for them, otherwise the dead process stays in the system's list.
        for mut child in children {
            _ = child.wait();
        }
    });
}

/// Starts the waiter, for someone who opened Snout with nobody waiting.
pub fn wake() {
    std::thread::spawn(|| {
        let program = super::myself();
        if let Some(mut child) =
            program.and_then(|program| start(&program.to_string_lossy(), false))
        {
            drop(child.stdout.take());
            _ = child.wait();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::super::combo::tests::of;
    use super::*;

    #[test]
    fn what_is_saved_comes_back_the_same() {
        let home = std::env::temp_dir().join(format!("snout-fora-{}", std::process::id()));
        let home = home.to_str().unwrap();
        assert_eq!(Outside::load(home), Outside::default());
        for wanted in [
            Outside {
                has_icon: true,
                combo: Some(of("Super+Space")),
            },
            Outside {
                has_icon: false,
                combo: Some(of("Ctrl+Alt+S")),
            },
            Outside::default(),
        ] {
            wanted.save(home);
            assert_eq!(Outside::load(home), wanted);
        }
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn waiter_reply_round_trips() {
        for icon in Outcome::NAMES.map(|one| one.0) {
            for real in [None, Some(of("Super+Space"))] {
                let key = Outcome::Taken;
                let report = Report { icon, key, real };
                assert_eq!(Report::read(&(report.line() + "\n")), report);
            }
        }
        let none = Report {
            icon: Outcome::Lost,
            key: Outcome::Lost,
            real: None,
        };
        assert_eq!(Report::read(""), none);
    }

    #[test]
    fn failed_change_keeps_what_worked() {
        let old = Outside {
            has_icon: false,
            combo: Some(of("Ctrl+Alt+S")),
        };
        let new = Outside {
            has_icon: true,
            combo: Some(of("Ctrl+Alt+K")),
        };
        let real = None;
        let report = |icon, key| Report { icon, key, real };
        let done = Outcome::Done;
        for good in [done, Outcome::Unset] {
            assert_eq!(fallen(old, new, report(done, good), true), new);
        }
        for bad in [Outcome::Taken, Outcome::Lost, Outcome::Off] {
            assert_eq!(fallen(old, new, report(bad, bad), true), old);
            let none = fallen(old, new, report(bad, bad), false);
            assert_eq!(none, Outside::default());
        }
        // A shortcut that already worked does not disappear because the icon tray went down.
        let icon = Outside {
            has_icon: true,
            ..old
        };
        let none = Outside {
            combo: None,
            ..icon
        };
        let lost = report(Outcome::Lost, Outcome::Off);
        assert_eq!(fallen(icon, none, lost, true), none);
    }
}
