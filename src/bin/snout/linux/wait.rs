//! The process that waits: it shows the tray icon and listens for the key that opens Snout.
//!
//! It only exists for those who turned the icon on, or picked a key on a desktop that doesn't keep it on its own. It has no window, and almost nothing of the program goes into memory with it.

use super::bus::{Bus, Kind, Message, Value, options};
use super::combo::Combo;
use super::outside::{Outcome, Outside, Report};
use super::portal::{Heard, Portal};
use super::tray::{self, Asked, Choice};
use super::x11::Grab;
use super::{APP, APP_FACE, APP_PATH, HAS_ICON, QUIT, WAITER, sleep};
use snout::shelf;
use snout::text::text;
use std::collections::HashMap;
use std::io::{self, Write};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Whoever holds the key sends it several times, and opening a window takes an instant. Without this pause several would open.
const PAUSE: Duration = Duration::from_millis(400);

/// Who listens for the key.
enum Ears {
    None,
    X11(Grab),
    Portal(Portal),
}

struct Waiter {
    bus: Bus,
    wanted: Outside,
    ears: Ears,
    report: [Option<Outcome>; 2],
    /// The combination the desktop said it kept.
    real: Option<Combo>,
    /// The request to join the desktop's bar, and whether the bar accepted it.
    asked: u32,
    is_shown: bool,
    /// The requests for an open window to show itself, with the pass in case there is none.
    calls: HashMap<u32, Option<String>>,
    token: Option<String>,
    last: Option<Instant>,
    is_over: bool,
}

/// The bar's notice that it removed an icon.
const GONE: &str = "StatusNotifierItemUnregistered";
/// The request to give up the place to another.
const LEAVE: &str = "Leave";
const ICON: usize = 0;
const KEY: usize = 1;

/// Tells the one waiting that the key is a different one.
pub const ANEW: &str = "anew";

/// Whether the session is an X11 one, where a program can keep a key for itself.
pub fn is_x11() -> bool {
    let has = |name: &str| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    has("DISPLAY") && !has("WAYLAND_DISPLAY")
}

impl Waiter {
    fn new(bus: Bus, wanted: Outside) -> Self {
        Self {
            bus,
            wanted,
            ears: Ears::None,
            report: [None; 2],
            real: None,
            asked: 0,
            is_shown: false,
            calls: HashMap::new(),
            token: None,
            last: None,
            is_over: false,
        }
    }

    fn start(&mut self, is_new: bool) -> io::Result<()> {
        // The newest gets the name, even if the previous one hasn't answered the request to leave.
        const NEWEST: u32 = 1 | 2 | 4;
        self.bus.own(WAITER, NEWEST)?;
        self.report = [Some(Outcome::Off); 2];
        if self.wanted.has_icon {
            self.report[ICON] = None;
            // The bar may come up later, on logging into the session, or crash and come back.
            let name = tray::WATCHER.0;
            let rule = format!("type='signal',member='NameOwnerChanged',arg0='{name}'");
            self.bus.follow(&rule)?;
            self.bus.follow(&format!("type='signal',member='{GONE}'"))?;
            self.show()?;
        }
        let is_gnome = super::gnome::is_here();
        if is_new && !is_gnome && !is_x11() {
            super::portal::forget(&mut self.bus)?;
        }
        if !self.wanted.needs_waiter() {
            self.is_over = true;
            return Ok(());
        }
        if let Some(combo) = self.wanted.combo.filter(|_| !is_gnome) {
            if is_x11() {
                let (ears, outcome) = match Grab::open(combo) {
                    Ok(Some(grab)) => (Ears::X11(grab), Outcome::Done),
                    Ok(None) => (Ears::None, Outcome::Taken),
                    Err(_) => (Ears::None, Outcome::Lost),
                };
                (self.ears, self.report[KEY]) = (ears, Some(outcome));
            } else {
                self.report[KEY] = None;
                self.ears = Ears::Portal(Portal::open(&mut self.bus, combo)?);
            }
        }
        Ok(())
    }

    /// Joins the desktop's bar, if there is one.
    fn show(&mut self) -> io::Result<()> {
        // Only the icon's path, and not a name: the bar completes it with the address of this connection. A name would pass from one process to the other, and the bar would remove the new one's icon on noticing the old one was gone.
        let body = vec![tray::ITEM.into()];
        self.asked = self
            .bus
            .ask(tray::WATCHER, "RegisterStatusNotifierItem", body)?;
        Ok(())
    }

    /// What is already known, once everything is known.
    fn settled(&mut self) -> Option<Report> {
        let [Some(icon), Some(key)] = self.report else {
            return None;
        };
        // Without the key and without the icon there is no reason to stay. A missing bar may still appear.
        let is_bound = matches!(key, Outcome::Done | Outcome::Unset);
        self.is_over |= !self.wanted.has_icon && !is_bound;
        let real = self.real;
        Some(Report { icon, key, real })
    }

    /// Asks the open window to show itself. If there is none, the request comes back as an error.
    fn call(&mut self) -> io::Result<()> {
        let now = Instant::now();
        if self.last.is_some_and(|last| now - last < PAUSE) {
            return Ok(());
        }
        self.last = Some(now);
        let token = self.token.take();
        let asked = activate(&mut self.bus, APP, token.as_deref())?;
        self.calls.insert(asked, token);
        Ok(())
    }

    fn hear(&mut self, message: &Message) -> io::Result<()> {
        let t = text();
        let is_error = message.kind == Kind::Error;
        if matches!(message.kind, Kind::Reply | Kind::Error) {
            if let Some(token) = self.calls.remove(&message.to) {
                if is_error {
                    // Whoever uninstalled Snout while it was running doesn't want the icon anymore.
                    self.is_over = !open(token);
                }
                return Ok(());
            }
            if message.to == self.asked {
                self.is_shown = !is_error;
                let outcome = if is_error {
                    Outcome::Lost
                } else {
                    Outcome::Done
                };
                self.report[ICON].get_or_insert(outcome);
            }
        }
        match (message.kind, message.member.as_str()) {
            (Kind::Signal, "NameLost") if message.text(0) == WAITER => self.is_over = true,
            (Kind::Signal, "NameOwnerChanged") if message.text(0) == tray::WATCHER.0 => {
                self.is_shown = false;
                if !message.text(2).is_empty() {
                    self.show()?;
                }
            }
            // If the one that left was us, it was a mistake: some bars confuse an address with another that starts the same way.
            (Kind::Signal, GONE) => {
                let item = message.text(0).strip_suffix(tray::ITEM);
                if item.is_some_and(|item| item == self.bus.address) {
                    self.show()?;
                }
            }
            (Kind::Call, LEAVE) if message.interface == APP_FACE => {
                // The next one asks for the same key and the same place in the bar as soon as it gets the answer, and by then both have to be free.
                if let Ears::X11(grab) = &mut self.ears {
                    grab.leave()?;
                }
                self.ears = Ears::None;
                self.bus.disown(WAITER)?;
                self.bus.reply(message, vec![])?;
                self.is_over = true;
            }
            (Kind::Call, HAS_ICON) if message.interface == APP_FACE => {
                self.bus.reply(message, vec![Value::Bool(self.is_shown)])?;
            }
            (Kind::Call, _) => {
                let tip = match self.wanted.combo {
                    Some(combo) => format!("Snout ({})", combo.short(t.space_bar)),
                    None => "Snout".to_owned(),
                };
                let Some((body, asked)) = tray::answer(t, &tip, message) else {
                    return self.bus.refuse(message);
                };
                self.bus.reply(message, body)?;
                match asked {
                    Asked::Nothing => {}
                    Asked::Token(token) => self.token = Some(token),
                    Asked::Do(Choice::Open) => self.call()?,
                    Asked::Do(Choice::New) => self.is_over = !open(self.token.take()),
                    Asked::Do(Choice::Exit) => {
                        self.bus.signal(APP_PATH, APP_FACE, QUIT, vec![])?;
                        self.is_over = true;
                    }
                }
            }
            _ => {}
        }
        if let Ears::Portal(portal) = &mut self.ears {
            match portal.hear(&mut self.bus, message)? {
                Some(Heard::Settled(outcome, real)) => {
                    (self.report[KEY], self.real) = (Some(outcome), real);
                    self.wanted.combo = real.or(self.wanted.combo);
                }
                Some(Heard::Pressed(token)) => {
                    self.token = token;
                    self.call()?;
                }
                None => {}
            }
        }
        Ok(())
    }
}

/// Asks the oldest window among those that answer to `name` to show itself. The `token` is the desktop's pass for it to come in front of the others.
pub fn activate(bus: &mut Bus, name: &str, token: Option<&str>) -> io::Result<u32> {
    let data = match token {
        Some(token) => options([("activation-token", token.into())]),
        None => options([]),
    };
    let place = (name, APP_PATH, "org.freedesktop.Application");
    bus.ask(place, "Activate", vec![data])
}

/// Another window. Says whether the program still exists.
fn open(token: Option<String>) -> bool {
    let Some(program) = super::myself() else {
        return false;
    };
    let mut command = Command::new(program);
    command.stdin(Stdio::null()).stdout(Stdio::null());
    command.stderr(Stdio::null()).process_group(0);
    if let Some(token) = token {
        command.env("XDG_ACTIVATION_TOKEN", token);
    }
    _ = command.spawn();
    true
}

/// Removes from the system's list the windows that have already closed.
fn bury() {
    // SAFETY: the call only reaps children that have already finished, and nobody here waits for any of them.
    while unsafe { libc::waitpid(-1, std::ptr::null_mut(), libc::WNOHANG) } > 0 {}
}

/// Waits for the answer to a request, until patience runs out. What arrives before it is lost.
fn answer(bus: &mut Bus, asked: u32) -> io::Result<Option<Message>> {
    const PATIENCE: Duration = Duration::from_secs(1);
    let end = Instant::now() + PATIENCE;
    while let Some(rest) = end.checked_duration_since(Instant::now()) {
        if !sleep(&[bus.fd()], Some(rest))[0] {
            break;
        }
        let mut all = bus.read()?.into_iter();
        if let Some(answer) = all.find(|one| one.to == asked) {
            return Ok(Some(answer));
        }
    }
    Ok(None)
}

pub fn run() -> io::Result<()> {
    snout::memory::share_one_heap();
    let mut bus = Bus::session()?;
    let asked = bus.ask((WAITER, APP_PATH, APP_FACE), LEAVE, vec![])?;
    answer(&mut bus, asked)?;
    let wanted = Outside::load(&shelf::home());
    let mut waiter = Waiter::new(bus, wanted);
    waiter.start(std::env::args().nth(2).as_deref() == Some(ANEW))?;
    let mut has_told = false;
    loop {
        if !has_told && let Some(report) = waiter.settled() {
            has_told = true;
            // Whoever opened it may not want to know.
            _ = writeln!(io::stdout(), "{}", report.line());
            snout::memory::give_back();
        }
        if waiter.is_over {
            return Ok(());
        }
        let ears = match &waiter.ears {
            Ears::X11(grab) => grab.fd(),
            _ => -1,
        };
        let woken = sleep(&[waiter.bus.fd(), ears], None);
        bury();
        if woken[0] {
            for message in waiter.bus.read()? {
                waiter.hear(&message)?;
            }
        }
        if woken[1]
            && let Ears::X11(grab) = &mut waiter.ears
            && grab.read()?
        {
            waiter.call()?;
        }
    }
}

/// Brings up the window that already answers to `name`. Says whether there was one.
pub fn call(name: &str) -> bool {
    let token = std::env::var("XDG_ACTIVATION_TOKEN").ok();
    let ask = || -> io::Result<bool> {
        let mut bus = Bus::session()?;
        let asked = activate(&mut bus, name, token.as_deref())?;
        let answer = answer(&mut bus, asked)?;
        Ok(answer.is_some_and(|answer| answer.kind == Kind::Reply))
    };
    ask().unwrap_or(false)
}

/// What a window does with the requests that arrive for it.
#[derive(Debug, PartialEq)]
pub enum Called {
    /// Show itself, with the pass for that.
    Rise(Option<String>),
    Quit,
}

/// Reads a request made to a window. `None` if it is something else.
pub fn read_call(message: &Message) -> Option<Called> {
    match (message.kind, message.member.as_str()) {
        (Kind::Call, "Activate") if message.path == APP_PATH => {
            let token = message
                .body
                .first()
                .and_then(|all| all.get("activation-token"));
            let token = token.and_then(Value::text).map(str::to_owned);
            Some(Called::Rise(token))
        }
        (Kind::Signal, QUIT) if message.interface == APP_FACE => Some(Called::Quit),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn waiter(wanted: Outside) -> (Waiter, Bus) {
        let (bus, other) = Bus::pipe();
        (Waiter::new(bus, wanted), Bus::over(other))
    }

    fn signal(member: &str, body: Vec<Value>) -> Message {
        Message {
            kind: Kind::Signal,
            member: member.to_owned(),
            body,
            ..Message::default()
        }
    }

    const WITH_ICON: Outside = Outside {
        has_icon: true,
        combo: None,
    };

    #[test]
    fn with_nothing_to_do_it_takes_the_name_and_leaves() {
        let (mut waiter, mut system) = waiter(Outside::default());
        waiter.start(false).unwrap();
        let asked = system.read().unwrap();
        assert_eq!((asked.len(), asked[0].member.as_str()), (1, "RequestName"));
        assert!(waiter.is_over);
        assert_eq!(waiter.settled(), Some(Report::default()));
    }

    #[test]
    fn icon_joins_a_bar_that_comes_up_later() {
        let (mut waiter, mut system) = waiter(WITH_ICON);
        waiter.start(false).unwrap();
        let asked = system.read().unwrap();
        let register = |all: &[Message]| {
            let is_it = |one: &&Message| one.member == "RegisterStatusNotifierItem";
            all.iter().find(is_it).cloned()
        };
        let first = register(&asked).unwrap();
        assert_eq!(first.text(0), tray::ITEM);
        assert_eq!(waiter.settled(), None);
        let none = Message {
            kind: Kind::Error,
            to: first.serial,
            ..Message::default()
        };
        waiter.hear(&none).unwrap();
        assert_eq!(waiter.settled().unwrap().icon, Outcome::Lost);
        assert!(!waiter.is_over && !waiter.is_shown);
        let reply = |asked: &Message| Message {
            kind: Kind::Reply,
            to: asked.serial,
            ..Message::default()
        };
        let owner = |new: &str| {
            let name = tray::WATCHER.0;
            signal("NameOwnerChanged", vec![name.into(), "".into(), new.into()])
        };
        waiter.hear(&owner(":1.7")).unwrap();
        let again = register(&system.read().unwrap()).unwrap();
        waiter.hear(&reply(&again)).unwrap();
        // It is what the window asks before hiding into it.
        let has_icon = Message {
            path: APP_PATH.to_owned(),
            interface: APP_FACE.to_owned(),
            member: HAS_ICON.to_owned(),
            sender: ":1.9".to_owned(),
            ..Message::default()
        };
        waiter.hear(&has_icon).unwrap();
        waiter.hear(&owner("")).unwrap();
        waiter.hear(&has_icon).unwrap();
        let told = system.read().unwrap();
        let told: Vec<_> = told.iter().map(|one| one.body[0].uint()).collect();
        assert_eq!(told, [Some(1), Some(0)]);
        waiter
            .hear(&signal("NameLost", vec!["outro".into()]))
            .unwrap();
        assert!(!waiter.is_over);
        waiter
            .hear(&signal("NameLost", vec![WAITER.into()]))
            .unwrap();
        assert!(waiter.is_over);
    }

    /// Sway's bar compares addresses only by their start, and on closing window `:1.2` it removes the icon of `:1.20`.
    #[test]
    fn icon_returns_when_the_bar_removes_it_by_mistake() {
        let (mut waiter, mut system) = waiter(WITH_ICON);
        let name = vec![":1.20".into()];
        system.signal("/", "x.y", "NameAcquired", name).unwrap();
        waiter.bus.read().unwrap();
        waiter.start(false).unwrap();
        system.read().unwrap();
        let mut gone = |name: &str| {
            let item = format!("{name}{}", tray::ITEM);
            let gone = signal("StatusNotifierItemUnregistered", vec![item.into()]);
            waiter.hear(&gone).unwrap();
            _ = waiter.bus.call((WAITER, "/", "x.y"), "Fim", vec![]);
            system.read().unwrap()[0].member.clone()
        };
        assert_eq!(gone(":1.2"), "Fim");
        assert_eq!(gone(":1.20"), "RegisterStatusNotifierItem");
    }

    #[test]
    fn whoever_gives_up_the_place_lets_go_of_the_name_first() {
        let (mut waiter, mut system) = waiter(WITH_ICON);
        waiter.start(false).unwrap();
        system.read().unwrap();
        let leave = Message {
            path: APP_PATH.to_owned(),
            interface: APP_FACE.to_owned(),
            member: LEAVE.to_owned(),
            sender: ":1.9".to_owned(),
            serial: 7,
            ..Message::default()
        };
        waiter.hear(&leave).unwrap();
        assert!(waiter.is_over);
        let sent = system.read().unwrap();
        assert_eq!(sent[0].member, "ReleaseName");
        assert_eq!((sent[1].kind, sent[1].to), (Kind::Reply, 7));
    }

    #[test]
    fn click_calls_the_window_only_once_and_quit_closes_all() {
        let (mut waiter, mut system) = waiter(WITH_ICON);
        waiter.start(false).unwrap();
        system.read().unwrap();
        let ask = |member: &str, body| Message {
            path: "/StatusNotifierItem".to_owned(),
            interface: "org.kde.StatusNotifierItem".to_owned(),
            member: member.to_owned(),
            sender: ":1.5".to_owned(),
            serial: 9,
            body,
            ..Message::default()
        };
        let token = ask("ProvideXdgActivationToken", vec!["abc".into()]);
        waiter.hear(&token).unwrap();
        let click = ask("Activate", vec![Value::Int(0), Value::Int(0)]);
        waiter.hear(&click).unwrap();
        waiter.hear(&click).unwrap();
        let sent = system.read().unwrap();
        let calls: Vec<_> = sent.iter().filter_map(read_call).collect();
        assert_eq!(calls, [Called::Rise(Some("abc".to_owned()))]);
        let body = vec![Value::Int(4), "clicked".into(), "".into(), Value::Uint(0)];
        let exit = Message {
            path: "/Menu".to_owned(),
            interface: "com.canonical.dbusmenu".to_owned(),
            ..ask("Event", body)
        };
        waiter.hear(&exit).unwrap();
        let sent = system.read().unwrap();
        assert_eq!(sent.iter().find_map(read_call), Some(Called::Quit));
        assert!(waiter.is_over);
    }
}
