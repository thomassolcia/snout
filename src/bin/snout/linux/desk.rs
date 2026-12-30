//! What is asked of the rest of the user's desktop: showing a file in its folder, giving its properties, and telling which theme is on and whether anyone is reading the screen.
//!
//! With nobody on the other side, the window keeps working, and each request has a simpler way of being served.

use super::bus::{Bus, Kind, Message, Value, options};
use super::line;
use super::screen::{link, path_in};
use super::wait::{Called, read_call};
use super::window::Parcel;
use super::{APP, APP_FACE, APP_PATH, HAS_ICON, QUIT, TUCKED, WAITER};
use crate::export::Format;
use snout::protocol::Row;
use snout::text::text;
use std::collections::HashMap;
use std::os::fd::RawFd;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

const PORTAL: (&str, &str, &str) = (
    "org.freedesktop.portal.Desktop",
    "/org/freedesktop/portal/desktop",
    "org.freedesktop.portal.Settings",
);
const FILES: (&str, &str, &str) = (
    "org.freedesktop.FileManager1",
    "/org/freedesktop/FileManager1",
    "org.freedesktop.FileManager1",
);
const READER: (&str, &str, &str) = (
    "org.a11y.Bus",
    "/org/a11y/bus",
    "org.freedesktop.DBus.Properties",
);
const STATUS: &str = "org.a11y.Status";
/// Who shows the screen for choosing a folder. The answer arrives later, from a place that ends with the name we gave the request.
const CHOOSER: &str = "org.freedesktop.portal.FileChooser";
const REQUEST: &str = "org.freedesktop.portal.Request";
const LOOKS: &str = "org.freedesktop.appearance";
const SCHEME: &str = "color-scheme";
const DARK: u32 = 1;

/// What the folder being asked for is for, or the file.
#[derive(Clone, Debug, PartialEq)]
pub enum Errand {
    Carry {
        rows: Vec<Row>,
        is_move: bool,
    },
    /// A folder that no longer shows up in searches.
    LeaveOut,
    /// Where to save the list. Here what is chosen is a file.
    Save(Box<Parcel>),
    /// Which saved list to open.
    List,
}

impl Errand {
    /// The title of the question and what its button says.
    pub fn words(&self) -> (String, &'static str) {
        let t = text();
        let items = |count: u64| {
            let word = if count == 1 { t.item } else { t.items };
            format!("{} {word}", line::number(count))
        };
        match self {
            Self::Carry { rows, is_move } => {
                let many = items(rows.len() as u64);
                let (title, label) = if *is_move {
                    (t.move_into, t.move_here)
                } else {
                    (t.copy_into, t.copy_here)
                };
                (title.replace('*', &many), label)
            }
            Self::LeaveOut => (t.without_pick.to_owned(), t.without_go),
            Self::Save(parcel) => {
                let many = items(parcel.count.into());
                (t.export_title.replace('*', &many), t.export_go)
            }
            Self::List => (t.open_list_title.to_owned(), t.web_go),
        }
    }
}

/// What is still waiting for an answer.
enum Wait {
    Scheme,
    /// Whether there is someone to ask for the folder. The number says which request it is.
    Chooser(u32),
    Reveal(Vec<Row>),
    About(Vec<Row>),
    /// Whether there is someone reading the screen, and where.
    Status,
    Address,
    /// Whether someone is waiting for the shortcut or showing the icon.
    Waiter,
    /// Whether the icon is on screen, and then how many windows there are.
    Icon,
    Sisters,
}

#[derive(Debug, PartialEq)]
pub enum Told {
    /// Whether the system is in the dark theme.
    Dark(bool),
    /// Where to find the screen reader, or that it was turned off.
    Reader(Option<String>),
    /// Someone asked for this window, or for the end of them all.
    Called(Called),
    /// Nobody is waiting for the shortcut or showing the icon.
    Alone,
    /// Whether this window, which was about to close, can be put away in the tray icon.
    Tuck(bool),
    /// Whoever shows the icon came or went.
    Waiter(bool),
    /// Nobody showed these items.
    Unrevealed(Vec<Row>),
    /// Nobody gave the properties of these.
    Unexplained(Vec<Row>),
    /// The folder the user chose, or nobody to ask them.
    Folder(Errand, PathBuf),
    Unasked(Errand),
}

pub struct Desk {
    bus: Bus,
    waits: HashMap<u32, Wait>,
    /// Whether the system asks to be talked to, and whether there is a screen reader. Either one is enough.
    ears: [bool; 2],
    /// Whether it is already watching whoever shows the icon come and go.
    minds_waiter: bool,
    /// The folders being chosen, and how many have been asked for.
    errands: HashMap<u32, Errand>,
    asked: u32,
}

const BUS: (&str, &str, &str) = (
    "org.freedesktop.DBus",
    "/org/freedesktop/DBus",
    "org.freedesktop.DBus",
);

impl Desk {
    /// Asks for the theme right at the start, and keeps listening for its changes.
    /// Only the window of the search on the computer answers whoever calls Snout from outside.
    pub fn open(is_called: bool) -> Option<Self> {
        Self::over(Bus::session().ok()?, is_called)
    }

    pub fn over(mut bus: Bus, is_called: bool) -> Option<Self> {
        let mut waits = HashMap::new();
        let ask = vec![LOOKS.into(), SCHEME.into()];
        waits.insert(bus.call(PORTAL, "Read", ask).ok()?, Wait::Scheme);
        let rule = format!(
            "type='signal',interface='{}',member='SettingChanged',arg0='{LOOKS}'",
            PORTAL.2
        );
        bus.follow(&rule).ok()?;
        let rule = format!(
            "type='signal',path='{}',member='PropertiesChanged'",
            READER.1
        );
        bus.follow(&rule).ok()?;
        // Someone who turns the screen reader on with Snout already open also brings along the service that answers this.
        let rule = format!(
            "type='signal',member='NameOwnerChanged',arg0='{}'",
            READER.0
        );
        bus.follow(&rule).ok()?;
        // Whoever asks for a window talks to the oldest one. When it closes, the next in line inherits the name.
        if is_called {
            bus.own(APP, 0).ok()?;
        }
        bus.follow(&format!(
            "type='signal',interface='{APP_FACE}',member='{QUIT}'"
        ))
        .ok()?;
        let mut this = Self {
            bus,
            waits,
            ears: [false; 2],
            minds_waiter: false,
            errands: HashMap::new(),
            asked: 0,
        };
        this.ask_status();
        Some(this)
    }

    /// Asks whether there is someone waiting. An answer only comes if there is not.
    pub fn seek_waiter(&mut self) {
        let asked = self.bus.call(BUS, "NameHasOwner", vec![WAITER.into()]);
        self.waits
            .extend(asked.ok().map(|serial| (serial, Wait::Waiter)));
    }

    /// Asks whether the window can be put away in the icon: the icon has to be on screen, and the window has to be the last one. Returns whether there is someone to ask.
    pub fn seek_icon(&mut self) -> bool {
        let asked = self.bus.ask((WAITER, APP_PATH, APP_FACE), HAS_ICON, vec![]);
        let is_asked = asked.is_ok();
        self.waits
            .extend(asked.ok().map(|serial| (serial, Wait::Icon)));
        is_asked
    }

    /// Answers to one more name while the window is put away, so whoever opens Snout again knows it exists.
    pub fn tuck(&mut self, is_away: bool) {
        // If the conversation dropped, the next read is what tells.
        if !is_away {
            _ = self.bus.disown(TUCKED);
            return;
        }
        _ = self.bus.own(TUCKED, 0);
        if !std::mem::replace(&mut self.minds_waiter, true) {
            let rule = format!("type='signal',member='NameOwnerChanged',arg0='{WAITER}'");
            _ = self.bus.follow(&rule);
        }
    }

    fn ask_status(&mut self) {
        let asked = self.bus.ask(READER, "GetAll", vec![STATUS.into()]);
        self.waits
            .extend(asked.ok().map(|serial| (serial, Wait::Status)));
    }

    /// Puts together what changed. When someone starts reading the screen, it is still missing where they can be reached.
    fn listen(&mut self, status: &Value) -> Option<Told> {
        let was = self.ears.contains(&true);
        for (ear, name) in self
            .ears
            .iter_mut()
            .zip(["IsEnabled", "ScreenReaderEnabled"])
        {
            if let Some(is_on) = status.get(name).and_then(Value::uint) {
                *ear = is_on != 0;
            }
        }
        let is = self.ears.contains(&true);
        if is && !was {
            let place = (READER.0, READER.1, READER.0);
            let asked = self.bus.ask(place, "GetAddress", vec![]);
            self.waits
                .extend(asked.ok().map(|serial| (serial, Wait::Address)));
        }
        (was && !is).then_some(Told::Reader(None))
    }

    pub fn fd(&self) -> RawFd {
        self.bus.fd()
    }

    fn files(&mut self, member: &str, rows: Vec<Row>, wait: fn(Vec<Row>) -> Wait) -> Option<Told> {
        let links = rows.iter().map(|row| link(&row.path()).into());
        let links = Value::List("s".to_owned(), links.collect());
        let made = self.bus.call(FILES, member, vec![links, "".into()]);
        let wait = wait(rows);
        match made {
            Ok(serial) => {
                self.waits.insert(serial, wait);
                None
            }
            Err(_) => refused(wait),
        }
    }

    /// Shows the items in their folders, already selected. Returns those nobody is going to show.
    pub fn reveal(&mut self, rows: Vec<Row>) -> Option<Told> {
        self.files("ShowItems", rows, Wait::Reveal)
    }

    pub fn explain(&mut self, rows: Vec<Row>) -> Option<Told> {
        self.files("ShowItemProperties", rows, Wait::About)
    }

    /// Asks for the folder, or the file, on the screen the system has for this, the same as other programs. Returns the request if there is nobody to hear it.
    pub fn seek(
        &mut self,
        [title, label]: [&str; 2],
        start: &Path,
        errand: Errand,
    ) -> Option<Told> {
        self.asked += 1;
        let number = self.asked;
        if number == 1 {
            let rule = format!("type='signal',interface='{REQUEST}',member='Response'");
            _ = self.bus.follow(&rule);
        }
        // A path does not have to be text, and goes as bytes, with a zero at the end.
        let start = start.as_os_str().as_bytes().iter().chain(&[0]);
        let start = start.map(|byte| Value::Byte(*byte)).collect();
        let common = [
            ("handle_token", folder_token(number).as_str().into()),
            ("accept_label", label.into()),
            ("current_folder", Value::List("y".to_owned(), start)),
        ];
        let [token, accept, folder] = common;
        let (member, how) = match &errand {
            Errand::Save(_) => {
                let name = ("current_name", file_name().into());
                let all = Format::ALL.map(filter);
                let all = Value::List(all[0].kind(), all.into());
                (
                    "SaveFile",
                    options([token, accept, folder, name, ("filters", all)]),
                )
            }
            Errand::List => {
                // Whoever compares the name cares about case, and a Windows list may come with capitals.
                let lists = named(text().list_types, "*.[eE][fF][uU]");
                let only = Value::List(lists.kind(), vec![lists]);
                (
                    "OpenFile",
                    options([token, accept, folder, ("filters", only)]),
                )
            }
            _ => {
                let only = ("directory", Value::Bool(true));

                ("OpenFile", options([token, accept, folder, only]))
            }
        };
        let place = (PORTAL.0, PORTAL.1, CHOOSER);
        let body = vec!["".into(), title.into(), how];
        match self.bus.call(place, member, body) {
            Ok(serial) => {
                self.waits.insert(serial, Wait::Chooser(number));
                self.errands.insert(number, errand);
                None
            }
            Err(_) => Some(Told::Unasked(errand)),
        }
    }

    /// The user chose the folder, or gave up.
    fn hear_folder(&mut self, message: &Message) -> Option<Told> {
        let is_it = |number: &&u32| message.path.ends_with(&folder_token(**number));
        let number = *self.errands.keys().find(is_it)?;
        let mut errand = self.errands.remove(&number)?;
        match message.body.first()?.uint()? {
            0 => {
                if let Errand::Save(parcel) = &mut errand {
                    let chosen = message.body.get(1)?.get("current_filter");
                    parcel.format = chosen.and_then(chosen_format).unwrap_or(parcel.format);
                }
                let found = message.body.get(1)?.get("uris")?.list().first()?;
                Some(Told::Folder(errand, path_in(found.text()?)?))
            }
            // Closed without choosing.
            1 => None,
            _ => Some(Told::Unasked(errand)),
        }
    }

    /// Reads what arrived. An error means there is nobody on the other side anymore.
    pub fn read(&mut self) -> std::io::Result<Vec<Told>> {
        let all = self.bus.read()?;
        Ok(all
            .iter()
            .filter_map(|message| self.hear(message))
            .collect())
    }

    fn hear(&mut self, message: &Message) -> Option<Told> {
        let called = read_call(message);
        if message.kind == Kind::Call {
            _ = match called {
                Some(_) => self.bus.reply(message, vec![]),
                None => self.bus.refuse(message),
            };
        }
        if let Some(called) = called {
            return Some(Told::Called(called));
        }
        match message.kind {
            Kind::Reply => match self.waits.remove(&message.to)? {
                Wait::Scheme => dark(message.body.first()?),
                Wait::Status => self.listen(message.body.first()?),
                Wait::Waiter => (message.body.first()?.uint() == Some(0)).then_some(Told::Alone),
                Wait::Icon if message.body.first()?.uint() == Some(1) => {
                    let asked = self.bus.call(BUS, "ListQueuedOwners", vec![APP.into()]);
                    match asked {
                        Ok(serial) => self.waits.insert(serial, Wait::Sisters),
                        Err(_) => return Some(Told::Tuck(false)),
                    };
                    None
                }
                Wait::Icon => Some(Told::Tuck(false)),
                Wait::Sisters => Some(Told::Tuck(message.body.first()?.list().len() == 1)),
                // The reader may have been turned off while the answer was on its way.
                Wait::Address => self
                    .ears
                    .contains(&true)
                    .then(|| Told::Reader(Some(message.text(0).to_owned()))),
                _ => None,
            },
            Kind::Error => match self.waits.remove(&message.to)? {
                Wait::Chooser(number) => self.errands.remove(&number).map(Told::Unasked),
                wait => refused(wait),
            },
            Kind::Signal if message.member == "Response" => self.hear_folder(message),
            Kind::Signal if message.member == "SettingChanged" => {
                let is_ours = message.text(0) == LOOKS && message.text(1) == SCHEME;
                is_ours.then(|| dark(message.body.get(2)?)).flatten()
            }
            Kind::Signal if message.member == "PropertiesChanged" => {
                let is_ours = message.text(0) == STATUS;
                is_ours.then(|| self.listen(message.body.get(1)?)).flatten()
            }
            Kind::Signal if message.member == "NameOwnerChanged" => {
                let is_there = !message.text(2).is_empty();
                if message.text(0) == WAITER {
                    return Some(Told::Waiter(is_there));
                }
                if !is_there {
                    self.ears = [false; 2];
                    return Some(Told::Reader(None));
                }
                self.ask_status();
                None
            }
            _ => None,
        }
    }

    /// All the requests left without an answer, for when the conversation drops.
    pub fn leftovers(&mut self) -> Vec<Told> {
        let waits = std::mem::take(&mut self.waits);
        let errands = std::mem::take(&mut self.errands);
        let errands = errands.into_values().map(Told::Unasked);
        let waits = waits.into_values().filter_map(refused);
        waits.chain(errands).collect()
    }
}

/// The name the save screen already brings.
pub fn file_name() -> String {
    let (extension, _) = Format::ALL[0].words(text());
    format!("{}.{extension}", text().export_name)
}

/// A file type, as the save screen expects it: the name and the ways to recognize it, in which zero means by the file name.
fn filter(format: Format) -> Value {
    let (extension, label) = format.words(text());
    named(label, &format!("*.{extension}"))
}

fn named(label: &str, names: &str) -> Value {
    let by_name = Value::Group(vec![Value::Uint(0), names.into()]);
    Value::Group(vec![
        label.into(),
        Value::List("(us)".to_owned(), vec![by_name]),
    ])
}

fn chosen_format(filter: &Value) -> Option<Format> {
    let label = filter.list().first()?.text()?;
    let mut all = Format::ALL.into_iter();
    all.find(|format| format.words(text()).1 == label)
}

fn folder_token(number: u32) -> String {
    format!("snout_folder_{number}")
}

/// Someone who chose neither gets the light one, which is what those systems show.
fn dark(value: &Value) -> Option<Told> {
    value.uint().map(|scheme| Told::Dark(scheme == DARK))
}

fn refused(wait: Wait) -> Option<Told> {
    match wait {
        Wait::Scheme | Wait::Status | Wait::Address | Wait::Waiter | Wait::Chooser(_) => None,
        Wait::Icon | Wait::Sisters => Some(Told::Tuck(false)),
        Wait::Reveal(rows) => Some(Told::Unrevealed(rows)),
        Wait::About(rows) => Some(Told::Unexplained(rows)),
    }
}

#[cfg(test)]
mod tests {
    use super::super::bus::{any, options};
    use super::*;

    #[test]
    fn theme_arrives_inside_any_number_of_boxes() {
        let one = |n| Value::Uint(n);
        assert_eq!(dark(&any(any(one(1)))), Some(Told::Dark(true)));
        assert_eq!(dark(&any(one(2))), Some(Told::Dark(false)));
        assert_eq!(dark(&one(0)), Some(Told::Dark(false)));
        assert_eq!(dark(&any("x")), None);
    }

    #[test]
    fn window_answers_whoever_calls_it_and_refuses_the_rest() {
        let (bus, other) = Bus::pipe();
        let mut desk = Desk::over(bus, true).unwrap();
        let mut system = Bus::over(other);
        system.read().unwrap();
        let place = (APP, super::super::APP_PATH, "org.freedesktop.Application");
        let data = || vec![options([("activation-token", "abc".into())])];
        system.call(place, "Activate", data()).unwrap();
        system.call(place, "Open", vec![]).unwrap();
        system.signal("/x", APP_FACE, QUIT, vec![]).unwrap();
        let told = desk.read().unwrap();
        let rise = Told::Called(Called::Rise(Some("abc".to_owned())));
        assert_eq!(told, [rise, Told::Called(Called::Quit)]);
        let kinds: Vec<_> = system.read().unwrap().iter().map(|one| one.kind).collect();
        assert_eq!(kinds, [Kind::Reply, Kind::Error]);
    }

    #[test]
    fn folder_is_asked_of_the_system_and_comes_back_as_a_path() {
        let (bus, other) = Bus::pipe();
        let mut desk = Desk::over(bus, true).unwrap();
        let mut system = Bus::over(other);
        system.read().unwrap();
        let errand = |is_move| Errand::Carry {
            rows: vec![Row::default()],
            is_move,
        };
        let mut ask = |desk: &mut Desk, is_move| {
            let start = Path::new("/casa/é");
            let told = desk.seek(["Título", "Botão"], start, errand(is_move));
            assert_eq!(told, None);
            let mut asked = system.read().unwrap();
            asked.pop().unwrap()
        };
        let first = ask(&mut desk, false);
        assert_eq!(first.member, "OpenFile");
        assert_eq!((first.text(0), first.text(1)), ("", "Título"));
        let how = &first.body[2];
        assert_eq!(how.get("directory").and_then(Value::uint), Some(1));
        assert_eq!(how.get("accept_label").and_then(Value::text), Some("Botão"));
        assert_eq!(how.get("current_folder").unwrap().list().len(), 9);
        let second = ask(&mut desk, true);
        let token = |asked: &Message| {
            let token = asked.body[2].get("handle_token").and_then(Value::text);
            token.unwrap().to_owned()
        };
        assert_ne!(token(&first), token(&second));
        let response = |asked: &Message, code: u32, found: &[&str]| {
            let found = found.iter().map(|one| (*one).into()).collect();
            Message {
                kind: Kind::Signal,
                path: format!("{}/request/1_2/{}", PORTAL.1, token(asked)),
                member: "Response".to_owned(),
                body: vec![
                    Value::Uint(code),
                    options([("uris", Value::List("s".to_owned(), found))]),
                ],
                ..Message::default()
            }
        };
        // The answers may come out of order.
        let told = desk.hear(&response(&second, 0, &["file:///a%20b/%C3%A7"]));
        assert_eq!(told, Some(Told::Folder(errand(true), "/a b/ç".into())));
        assert_eq!(desk.hear(&response(&first, 1, &[])), None);
        assert_eq!(desk.hear(&response(&first, 0, &["file:///x"])), None);
        // A system without this screen answers with an error, or accepts the request and then says it failed.
        let asked = ask(&mut desk, false);
        let told = desk.hear(&response(&asked, 2, &[]));
        assert_eq!(told, Some(Told::Unasked(errand(false))));
        let asked = ask(&mut desk, true);
        let refused = Message {
            kind: Kind::Error,
            to: asked.serial,
            ..Message::default()
        };
        assert_eq!(desk.hear(&refused), Some(Told::Unasked(errand(true))));
        ask(&mut desk, true);
        assert!(desk.leftovers().contains(&Told::Unasked(errand(true))));
    }

    #[test]
    fn list_is_a_file_that_already_exists() {
        let (bus, other) = Bus::pipe();
        let mut desk = Desk::over(bus, false).unwrap();
        let mut system = Bus::over(other);
        // The window of a list is not the one that appears when someone calls Snout from outside.
        let asked = system.read().unwrap();
        assert!(!asked.iter().any(|one| one.member == "RequestName"));
        let (title, label) = Errand::List.words();
        let told = desk.seek([&title, label], Path::new("/casa"), Errand::List);
        assert_eq!(told, None);
        let asked = system.read().unwrap().pop().unwrap();
        assert_eq!((&*asked.member, asked.text(1)), ("OpenFile", &*title));
        let how = &asked.body[2];
        assert_eq!(how.get("directory"), None);
        let filters = how.get("filters").unwrap().list();
        assert_eq!(filters.len(), 1);
        let pattern = &filters[0].list()[1].list()[0].list()[1];
        assert_eq!(pattern.text(), Some("*.[eE][fF][uU]"));
    }

    #[test]
    fn file_is_requested_with_the_name_and_the_types() {
        let (bus, other) = Bus::pipe();
        let mut desk = Desk::over(bus, true).unwrap();
        let mut system = Bus::over(other);
        system.read().unwrap();
        let parcel = |format| {
            Errand::Save(Box::new(Parcel {
                list: crate::export::List::These(Vec::new()),
                extras: Vec::new(),
                count: 7,
                format,
            }))
        };
        let errand = parcel(Format::Csv);
        let (title, label) = errand.words();
        assert!(title.contains('7'), "{title}");
        let told = desk.seek([&title, label], Path::new("/casa"), errand);
        assert_eq!(told, None);
        let asked = system.read().unwrap().pop().unwrap();
        assert_eq!(asked.member, "SaveFile");
        let how = &asked.body[2];
        assert_eq!(how.get("directory"), None);
        let name = how.get("current_name").and_then(Value::text).unwrap();
        assert_eq!(name, file_name());
        let filters = how.get("filters").unwrap().list();
        assert_eq!(filters.len(), Format::ALL.len());
        let patterns = filters[1].list()[1].list()[0].list();
        assert_eq!(patterns, [Value::Uint(0), "*.txt".into()]);
        // The chosen type comes back with the file.
        let token = how.get("handle_token").and_then(Value::text).unwrap();
        let link = Value::List("s".to_owned(), vec!["file:///casa/a.csv".into()]);
        let response = Message {
            kind: Kind::Signal,
            path: format!("/x/{token}"),
            member: "Response".to_owned(),
            body: vec![
                Value::Uint(0),
                options([("uris", link), ("current_filter", filters[1].clone())]),
            ],
            ..Message::default()
        };
        let told = desk.hear(&response);
        assert_eq!(
            told,
            Some(Told::Folder(parcel(Format::Paths), "/casa/a.csv".into()))
        );
    }

    fn status(is_on: bool) -> Value {
        options([
            ("IsEnabled", Value::Bool(false)),
            ("ScreenReaderEnabled", Value::Bool(is_on)),
        ])
    }

    /// Turning a screen reader on with the window open has to be enough, and so does turning it off.
    #[test]
    fn screen_reader_can_come_and_go_at_any_time() {
        let (bus, other) = Bus::pipe();
        let mut desk = Desk::over(bus, true).unwrap();
        let mut system = Bus::over(other);
        let asked = system.read().unwrap();
        let find = |all: &[Message], member: &str| {
            let one = all.iter().find(|one| one.member == member);
            one.map(|one| one.serial).unwrap()
        };
        let reply = |to: u32, body: Value| Message {
            kind: Kind::Reply,
            to,
            body: vec![body],
            ..Message::default()
        };
        let signal = |member: &str, body: Vec<Value>| Message {
            kind: Kind::Signal,
            member: member.to_owned(),
            body,
            ..Message::default()
        };
        let changed = |is_on| signal("PropertiesChanged", vec![STATUS.into(), status(is_on)]);
        // Nobody is reading the screen on opening, so it does not even ask where.
        let first = reply(find(&asked, "GetAll"), status(false));
        assert_eq!(desk.hear(&first), None);
        assert_eq!(desk.hear(&changed(true)), None);
        let asked = system.read().unwrap();
        let place = reply(find(&asked, "GetAddress"), "unix:path=/x".into());
        let found = Told::Reader(Some("unix:path=/x".to_owned()));
        assert_eq!(desk.hear(&place), Some(found));
        // Saying again what is already known does not open another conversation.
        assert_eq!(desk.hear(&changed(true)), None);
        assert_eq!(desk.hear(&changed(false)), Some(Told::Reader(None)));
        // Turned off before the answer arrived.
        assert_eq!(desk.hear(&changed(true)), None);
        let asked = system.read().unwrap();
        assert_eq!(desk.hear(&changed(false)), Some(Told::Reader(None)));
        let late = reply(find(&asked, "GetAddress"), "unix:path=/x".into());
        assert_eq!(desk.hear(&late), None);
        // The service that knows this may not even exist yet when the window opens.
        let name = |new: &str| vec![READER.0.into(), "".into(), new.into()];
        assert_eq!(desk.hear(&signal("NameOwnerChanged", name(":1.9"))), None);
        let asked = system.read().unwrap();
        let on = reply(find(&asked, "GetAll"), status(true));
        assert_eq!(desk.hear(&on), None);
        let gone = desk.hear(&signal("NameOwnerChanged", name("")));
        assert_eq!(gone, Some(Told::Reader(None)));
    }
}
