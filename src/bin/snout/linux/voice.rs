//! The conversation with the screen reader, through AT-SPI, which is D-Bus on a bus of its own. The reader asks what is in the window, and the window announces what changed.
//!
//! It only exists while someone is reading the screen. Without that there isn't even the connection.

use super::bus::{Bus, Kind, Message, Value, any, options, pair};
use super::window::Window;
use super::window::tree::{Node, ROOT, Role, Said, Touch, Tree, WINDOW, is};
use snout::text::text;
use std::collections::HashMap;
use std::io;
use std::ops::Range;
use std::os::fd::RawFd;
use std::time::{Duration, Instant};

const PLACE: &str = "/org/a11y/atspi/accessible/";
const NOBODY: &str = "/org/a11y/atspi/null";
const REGISTRY: (&str, &str, &str) = (
    "org.a11y.atspi.Registry",
    "/org/a11y/atspi/accessible/root",
    "org.a11y.atspi.Socket",
);
const OBJECT: &str = "org.a11y.atspi.Event.Object";
/// What a child can be, to say the type of an empty list of them.
const LINK: &str = "(so)";
/// How long the search has to stay quiet for the total to be said. Speaking at every letter would run over the echo of the keys.
const PAUSE: Duration = Duration::from_millis(700);

pub struct Voice {
    bus: Bus,
    /// The name the bus gave us. Empty until it answers.
    me: String,
    desktop: Value,
    /// The window as it was told the last time.
    told: Tree,
    /// When to say what the status bar says.
    later: Option<Instant>,
}

/// Something of someone's on the bus.
fn link(who: &str, path: &str) -> Value {
    Value::Group(vec![who.into(), Value::Path(path.to_owned())])
}

fn texts(all: &[&str]) -> Value {
    Value::List(
        "s".to_owned(),
        all.iter().map(|one| (*one).into()).collect(),
    )
}

/// The protocol counts in letters, and Rust in bytes.
fn letters(text: &str, at: usize) -> i32 {
    text[..at].chars().count() as i32
}

/// A negative number means the end.
fn bytes(text: &str, at: i32) -> usize {
    let at = usize::try_from(at).unwrap_or(usize::MAX);
    text.char_indices().nth(at).map_or(text.len(), |(at, _)| at)
}

fn between(text: &str, from: i32, to: i32) -> Range<usize> {
    let (from, to) = (bytes(text, from), bytes(text, to));
    from.min(to)..from.max(to)
}

/// The piece around a letter: the letter, the word with the space after it or everything, which is a single line.
fn around(text: &str, at: i32, is_letter: bool, is_word: bool) -> Range<usize> {
    let at = bytes(text, at);
    if is_letter {
        let len = text[at..].chars().next().map_or(0, char::len_utf8);
        return at..at + len;
    }
    if !is_word {
        return 0..text.len();
    }
    let mut start = 0;
    let mut was_space = false;
    for (here, letter) in text.char_indices() {
        if was_space && !letter.is_whitespace() {
            if here > at {
                return start..here;
            }
            start = here;
        }
        was_space = letter.is_whitespace();
    }
    start..text.len()
}

impl Voice {
    pub fn open(address: &str) -> io::Result<Self> {
        Ok(Self::over(Bus::open(address)?))
    }

    pub fn over(bus: Bus) -> Self {
        Self {
            bus,
            me: String::new(),
            desktop: link("", NOBODY),
            told: Tree::default(),
            later: None,
        }
    }

    pub fn fd(&self) -> RawFd {
        self.bus.fd()
    }

    pub fn rest(&self) -> Option<Duration> {
        let later = self.later?;
        Some(later.saturating_duration_since(Instant::now()))
    }

    /// Answers what was asked. An error means the screen reader is gone.
    pub fn read(&mut self, window: &mut Window) -> io::Result<()> {
        for message in self.bus.read()? {
            match message.kind {
                // The very first answer is our name, and the second, whose children we are.
                Kind::Reply if self.me.is_empty() => {
                    message.text(0).clone_into(&mut self.me);
                    let us = link(&self.me, &format!("{PLACE}root"));
                    self.bus.call(REGISTRY, "Embed", vec![us])?;
                }
                Kind::Reply => {
                    if let Some(desktop @ Value::Group(_)) = message.body.first() {
                        self.desktop = desktop.clone();
                    }
                }
                Kind::Call => match self.answer(window, &message) {
                    Some(body) => self.bus.reply(&message, body)?,
                    None => self.bus.refuse(&message)?,
                },
                _ => {}
            }
        }
        Ok(())
    }

    fn link(&self, node: &Node) -> Value {
        link(&self.me, &format!("{PLACE}{}", node.id))
    }

    fn answer(&self, window: &mut Window, message: &Message) -> Option<Vec<Value>> {
        let member = message.member.as_str();
        match message.interface.as_str() {
            "org.freedesktop.DBus.Peer" if member == "Ping" => return Some(vec![]),
            "org.freedesktop.DBus.Introspectable" => return Some(vec!["<node/>".into()]),
            // Whoever wants to keep the whole tree at once gets an empty one, and asks for what they need.
            "org.a11y.atspi.Cache" if member == "GetItems" => {
                let kind = "((so)(so)(so)iiassusau)".to_owned();
                return Some(vec![Value::List(kind, vec![])]);
            }
            _ => {}
        }
        let tree = window.tree();
        let at = tree.find(message.path.strip_prefix(PLACE)?)?;
        let node = &tree.nodes[at];
        let int = |at: usize| message.body.get(at).and_then(Value::int).unwrap_or(0);
        let one = |value: Value| Some(vec![value]);
        match message.interface.as_str() {
            "org.freedesktop.DBus.Properties" => match member {
                "Get" => one(any(self.property(
                    &tree,
                    at,
                    message.text(0),
                    message.text(1),
                )?)),
                "GetAll" => {
                    let interface = message.text(0);
                    let names = properties(interface).iter();
                    let all = names.filter_map(|name| {
                        let value = self.property(&tree, at, interface, name)?;
                        Some(pair(*name, any(value)))
                    });
                    one(Value::List("{sv}".to_owned(), all.collect()))
                }
                // The registry numbers the programs, and that number is of no use to us.
                "Set" => Some(vec![]),
                _ => None,
            },
            "org.a11y.atspi.Accessible" => self.about(&tree, at, member, int(0)).map(|v| vec![v]),
            "org.a11y.atspi.Application" => match member {
                "GetLocale" => one(locale().into()),
                _ => None,
            },
            "org.a11y.atspi.Component" => component(window, &tree, at, member, [int(0), int(1)])
                .or_else(|| {
                    let found = under(&tree, int(0), int(1));
                    let path = found.map_or(NOBODY.to_owned(), |at| {
                        format!("{PLACE}{}", tree.nodes[at].id)
                    });
                    (member == "GetAccessibleAtPoint").then(|| vec![link(&self.me, &path)])
                }),
            "org.a11y.atspi.Action" => action(window, node, member, int(0)),
            "org.a11y.atspi.Selection" => self.selection(&tree, at, member, int(0)),
            "org.a11y.atspi.Text" if at == tree.typed => {
                spoken(window, &tree, member, [int(0), int(1), int(2)])
            }
            "org.a11y.atspi.EditableText" if at == tree.typed => {
                let text = &tree.text;
                let (range, new) = match member {
                    "SetTextContents" => (0..text.len(), message.text(0)),
                    "InsertText" => {
                        let at = bytes(text, int(0));
                        (at..at, message.text(1))
                    }
                    "DeleteText" => (between(text, int(0), int(1)), ""),
                    _ => return None,
                };
                window.put_text(range, new);
                one(Value::Bool(true))
            }
            _ => None,
        }
    }

    fn property(&self, tree: &Tree, at: usize, interface: &str, name: &str) -> Option<Value> {
        let node = &tree.nodes[at];
        let count = |n: usize| Value::Int(n as i32);
        Some(match (interface, name) {
            ("org.a11y.atspi.Accessible", _) => match name {
                "Name" => node.name.as_str().into(),
                "Description" => node.about.as_str().into(),
                "Parent" if at == ROOT => self.desktop.clone(),
                "Parent" => self.link(&tree.nodes[node.parent]),
                "ChildCount" => count(tree.inside(at).count()),
                "Locale" => locale().into(),
                "AccessibleId" | "HelpText" => "".into(),
                _ => return None,
            },
            ("org.a11y.atspi.Application", _) if at == ROOT => match name {
                "ToolkitName" => "Snout".into(),
                "Version" | "ToolkitVersion" => env!("CARGO_PKG_VERSION").into(),
                "AtspiVersion" => "2.1".into(),
                "Id" => Value::Int(0),
                _ => return None,
            },
            ("org.a11y.atspi.Action", "NActions") => count(usize::from(node.touch.is_some())),
            ("org.a11y.atspi.Selection", "NSelectedChildren") => count(chosen(tree, at).count()),
            ("org.a11y.atspi.Text", _) if at == tree.typed => match name {
                "CharacterCount" => count(tree.text.chars().count()),
                "CaretOffset" => Value::Int(letters(&tree.text, tree.caret)),
                _ => return None,
            },
            _ => return None,
        })
    }

    fn about(&self, tree: &Tree, at: usize, member: &str, index: i32) -> Option<Value> {
        let node = &tree.nodes[at];
        let nth = |index: i32| tree.inside(at).nth(usize::try_from(index).ok()?);
        Some(match member {
            "GetRole" => Value::Uint(node.role as u32),
            "GetRoleName" | "GetLocalizedRoleName" => node.role.name().into(),
            "GetState" => {
                let half = |shift: u32| Value::Uint((node.states >> shift) as u32);
                Value::List("u".to_owned(), vec![half(0), half(32)])
            }
            "GetChildAtIndex" => match nth(index) {
                Some(child) => self.link(&tree.nodes[child]),
                None => link(&self.me, NOBODY),
            },
            "GetChildren" => {
                let all = tree.inside(at).map(|child| self.link(&tree.nodes[child]));
                Value::List(LINK.to_owned(), all.collect())
            }
            "GetIndexInParent" if at == ROOT => Value::Int(-1),
            "GetIndexInParent" => {
                let place = tree.inside(node.parent).position(|child| child == at);
                Value::Int(place.map_or(-1, |place| place as i32))
            }
            "GetRelationSet" => Value::List("(ua(so))".to_owned(), vec![]),
            "GetApplication" => self.link(&tree.nodes[ROOT]),
            "GetAttributes" => {
                let mut all = vec![pair("toolkit", "Snout")];
                if let Some((nth, count)) = node.place {
                    all.push(pair("posinset", nth.to_string()));
                    all.push(pair("setsize", count.to_string()));
                }
                if let Some(level) = node.level {
                    all.push(pair("level", level.to_string()));
                }
                Value::List("{ss}".to_owned(), all)
            }
            "GetInterfaces" => {
                let mut all = vec!["org.a11y.atspi.Accessible"];
                if at == ROOT {
                    all.push("org.a11y.atspi.Application");
                } else {
                    all.push("org.a11y.atspi.Component");
                }
                if node.touch.is_some() {
                    all.push("org.a11y.atspi.Action");
                }
                match node.role {
                    _ if at == tree.typed => {
                        all.extend(["org.a11y.atspi.Text", "org.a11y.atspi.EditableText"]);
                    }
                    Role::List | Role::Tabs => all.push("org.a11y.atspi.Selection"),
                    _ => {}
                }
                texts(&all)
            }
            _ => return None,
        })
    }

    fn selection(&self, tree: &Tree, at: usize, member: &str, index: i32) -> Option<Vec<Value>> {
        let index = usize::try_from(index).ok();
        Some(vec![match member {
            "GetSelectedChild" => match index.and_then(|index| chosen(tree, at).nth(index)) {
                Some(child) => self.link(&tree.nodes[child]),
                None => link(&self.me, NOBODY),
            },
            "IsChildSelected" => {
                let child = index.and_then(|index| tree.inside(at).nth(index));
                Value::Bool(child.is_some_and(|at| tree.nodes[at].states & is::SELECTED != 0))
            }
            _ => return None,
        }])
    }

    fn event(
        &mut self,
        id: &str,
        (interface, member): (&str, &str),
        detail: &str,
        numbers: [i32; 2],
        what: Value,
    ) -> io::Result<()> {
        let [one, two] = numbers.map(Value::Int);
        let body = vec![detail.into(), one, two, any(what), options([])];
        let path = format!("{PLACE}{id}");
        self.bus.signal(&path, interface, member, body)
    }

    fn changed(&mut self, id: &str, state: &str, is_on: bool) -> io::Result<()> {
        let numbers = [i32::from(is_on), 0];
        self.event(id, (OBJECT, "StateChanged"), state, numbers, Value::Int(0))
    }

    /// Tells what changed since the last time.
    pub fn tell(&mut self, window: &Window) -> io::Result<()> {
        if self.me.is_empty() {
            return Ok(());
        }
        let now = window.tree();
        let old = std::mem::take(&mut self.told);
        if old.nodes.is_empty() {
            // It just arrived: it is enough to say that the window exists and where the keyboard is.
            let frame = self.link(&now.nodes[WINDOW]);
            self.event("root", (OBJECT, "ChildrenChanged"), "add", [0, 0], frame)?;
            if window.is_active {
                self.greet("Activate", &now)?;
            }
        } else {
            self.tell_things(&old, &now)?;
        }
        self.tell_text(&old, &now)?;
        let is_same = match (old.focused(), now.focused()) {
            (Some(old), Some(now)) => old.id == now.id && old.name == now.name,
            (old, now) => old.is_none() && now.is_none(),
        };
        if !is_same {
            if let Some(node) = old.focused() {
                self.changed(&node.id, "focused", false)?;
            }
            if let Some(node) = now.focused() {
                self.changed(&node.id, "focused", true)?;
            }
        }
        let is_new = old.nodes.is_empty();
        self.tell_note((!is_new).then_some(&old.said), &now.said)?;
        self.told = now;
        Ok(())
    }

    fn greet(&mut self, member: &str, tree: &Tree) -> io::Result<()> {
        let name = tree.nodes[WINDOW].name.as_str().into();
        let event = ("org.a11y.atspi.Event.Window", member);
        self.event("window", event, "", [0, 0], name)
    }

    fn tell_things(&mut self, old: &Tree, now: &Tree) -> io::Result<()> {
        let is_apart = |node: &Node| matches!(node.role, Role::OpenMenu | Role::Dialog);
        let place = |tree: &Tree, id: &str| {
            let at = tree.inside(WINDOW).position(|at| tree.nodes[at].id == id);
            at.map_or(-1, |at| at as i32)
        };
        let before: HashMap<&str, &Node> = old.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
        for node in old.nodes.iter().filter(|node| is_apart(node)) {
            if now.find(&node.id).is_none() {
                let (at, what) = (place(old, &node.id), self.link(node));
                self.event(
                    "window",
                    (OBJECT, "ChildrenChanged"),
                    "remove",
                    [at, 0],
                    what,
                )?;
            }
        }
        for node in &now.nodes {
            let Some(was) = before.get(node.id.as_str()) else {
                if is_apart(node) {
                    let (at, what) = (place(now, &node.id), self.link(node));
                    self.event("window", (OBJECT, "ChildrenChanged"), "add", [at, 0], what)?;
                }
                continue;
            };
            for (old, new, what) in [
                (&was.name, &node.name, "accessible-name"),
                (&was.about, &node.about, "accessible-description"),
            ] {
                if old != new {
                    let new = new.as_str().into();
                    self.event(&node.id, (OBJECT, "PropertyChange"), what, [0, 0], new)?;
                }
            }
            for (bit, name) in is::NAMES {
                if (was.states ^ node.states) & bit != 0 {
                    let is_on = node.states & bit != 0;
                    if node.role == Role::Window {
                        self.greet(if is_on { "Activate" } else { "Deactivate" }, now)?;
                    }
                    self.changed(&node.id, name, is_on)?;
                }
            }
        }
        Ok(())
    }

    fn tell_text(&mut self, old: &Tree, now: &Tree) -> io::Result<()> {
        let id = |tree: &Tree| tree.nodes.get(tree.typed).map(|node| node.id.clone());
        let field = id(now).unwrap_or_default();
        // Whoever reaches another field already hears what is in it.
        if id(old).is_some_and(|old| old != field) {
            return Ok(());
        }
        let (was, is) = (&old.text, &now.text);
        if was != is {
            let pairs = || was.char_indices().zip(is.chars());
            let same = pairs().find(|((_, a), b)| a != b).map(|((at, _), _)| at);
            let start = same.unwrap_or(was.len().min(is.len()));
            let tail = was[start..].chars().rev().zip(is[start..].chars().rev());
            let tail: usize = tail
                .take_while(|(a, b)| a == b)
                .map(|(a, _)| a.len_utf8())
                .sum();
            for (text, how) in [(was, "delete"), (is, "insert")] {
                let part = &text[start..text.len() - tail];
                if !part.is_empty() {
                    let numbers = [letters(text, start), part.chars().count() as i32];
                    self.event(&field, (OBJECT, "TextChanged"), how, numbers, part.into())?;
                }
            }
        }
        let caret = letters(is, now.caret);
        if was != is || old.caret != now.caret {
            let event = (OBJECT, "TextCaretMoved");
            self.event(&field, event, "", [caret, 0], Value::Int(0))?;
        }
        if old.marked != now.marked && !(old.marked.is_empty() && now.marked.is_empty()) {
            let event = (OBJECT, "TextSelectionChanged");
            self.event(&field, event, "", [0, 0], Value::Int(0))?;
        }
        Ok(())
    }

    /// Says the result of the search, the selection of several items and the notices, without the user having to go to the status bar.
    fn tell_note(&mut self, old: Option<&Said>, now: &Said) -> io::Result<()> {
        // The window that just opened is already said by its name.
        let Some(old) = old else { return Ok(()) };
        let (was, why) = (&old.why, &now.why);
        if why.0 == 0 {
            // The search hasn't answered yet, and its answer starts the pause again.
            self.later = None;
        } else if was != why {
            let is_notice = why.2.is_some() && was.2 != why.2;
            let wait = if is_notice { Duration::ZERO } else { PAUSE };
            self.later = Some(Instant::now() + wait);
        }
        if self.later.is_some_and(|at| at <= Instant::now()) {
            self.later = None;
            self.announce(&now.line)?;
        }
        if let Some((line, _)) = now.done.filter(|_| old.done != now.done) {
            self.announce(line)?;
        }
        match &now.picked {
            Some(picked) if old.picked.as_ref() != Some(picked) => self.announce(picked),
            _ => Ok(()),
        }
    }

    fn announce(&mut self, line: &str) -> io::Result<()> {
        const POLITE: i32 = 1;
        if line.is_empty() {
            return Ok(());
        }
        let event = (OBJECT, "Announcement");
        self.event("window", event, "", [POLITE, 0], line.into())
    }
}

fn locale() -> String {
    text().locale.to_owned()
}

fn properties(interface: &str) -> &'static [&'static str] {
    match interface {
        "org.a11y.atspi.Accessible" => &[
            "Name",
            "Description",
            "Parent",
            "ChildCount",
            "Locale",
            "AccessibleId",
            "HelpText",
        ],
        "org.a11y.atspi.Application" => &[
            "ToolkitName",
            "Version",
            "ToolkitVersion",
            "AtspiVersion",
            "Id",
        ],
        "org.a11y.atspi.Action" => &["NActions"],
        "org.a11y.atspi.Selection" => &["NSelectedChildren"],
        "org.a11y.atspi.Text" => &["CharacterCount", "CaretOffset"],
        _ => &[],
    }
}

fn chosen(tree: &Tree, at: usize) -> impl Iterator<Item = usize> + '_ {
    let is_on = |child: &usize| tree.nodes[*child].states & is::SELECTED != 0;
    tree.inside(at).filter(is_on)
}

/// What is at that point of the window. The last ones are on top of the first.
fn under(tree: &Tree, x: i32, y: i32) -> Option<usize> {
    let has = |node: &Node| node.area.has(x as f32, y as f32);
    tree.nodes.iter().rposition(has)
}

fn component(
    window: &mut Window,
    tree: &Tree,
    at: usize,
    member: &str,
    [x, y]: [i32; 2],
) -> Option<Vec<Value>> {
    const IN_PARENT: i32 = 2;
    const WIDGET: u32 = 3;
    const IN_WINDOW: u32 = 7;
    let node = &tree.nodes[at];
    let mut area = node.area;
    if matches!(member, "GetExtents" | "GetPosition") && x == IN_PARENT {
        let parent = tree.nodes[node.parent].area;
        (area.x, area.y) = (area.x - parent.x, area.y - parent.y);
    }
    let int = Value::Int;
    Some(match member {
        "GetExtents" => {
            let all = [area.x, area.y, area.w, area.h].map(int);
            vec![Value::Group(all.into())]
        }
        "GetPosition" => vec![int(area.x), int(area.y)],
        "GetSize" => vec![int(area.w), int(area.h)],
        "Contains" => vec![Value::Bool(area.has(x as f32, y as f32))],
        "GetLayer" => vec![Value::Uint(if at == WINDOW { IN_WINDOW } else { WIDGET })],
        "GetMDIZOrder" => vec![Value::Short(0)],
        "GetAlpha" => vec![Value::Real(1.0)],
        "GrabFocus" => {
            if let Some(touch) = node.touch {
                window.point_at(touch);
            }
            vec![Value::Bool(node.touch.is_some())]
        }
        _ => return None,
    })
}

fn action(window: &mut Window, node: &Node, member: &str, at: i32) -> Option<Vec<Value>> {
    let touch = node.touch.filter(|_| at == 0)?;
    let name = match touch {
        Touch::Piece(..) => "click",
        Touch::Press(_) if matches!(node.role, Role::Row | Role::Field | Role::Secret) => {
            "activate"
        }
        Touch::Press(_) => "press",
    };
    Some(vec![match member {
        "GetName" | "GetLocalizedName" => name.into(),
        "GetDescription" => "".into(),
        "GetKeyBinding" => node.keys.as_str().into(),
        "GetActions" => {
            let one = [name, "", node.keys.as_str()].map(Value::from);
            Value::List("(sss)".to_owned(), vec![Value::Group(one.into())])
        }
        "DoAction" => {
            window.touch(touch);
            Value::Bool(true)
        }
        _ => return None,
    }])
}

/// The text of the field, for whoever reads it letter by letter.
fn spoken(
    window: &mut Window,
    tree: &Tree,
    member: &str,
    [a, b, c]: [i32; 3],
) -> Option<Vec<Value>> {
    let text = &tree.text;
    let int = Value::Int;
    let part = |range: Range<usize>| {
        let ends = [range.start, range.end].map(|at| int(letters(text, at)));
        let [start, end] = ends;
        vec![text[range].into(), start, end]
    };
    let nothing = || Value::List("{ss}".to_owned(), vec![]);
    let all = letters(text, text.len());
    let place = |range: Range<usize>| {
        let area = window.text_area(range);
        [area.x, area.y, area.w, area.h].map(int).to_vec()
    };
    Some(match member {
        "GetText" => vec![text[between(text, a, b)].into()],
        "GetStringAtOffset" => part(around(text, a, b == 0, b == 1)),
        "GetTextAtOffset" => part(around(text, a, b == 0, b == 1 || b == 2)),
        "GetTextBeforeOffset" | "GetTextAfterOffset" => part(0..0),
        "GetCharacterAtOffset" => {
            let letter = text[bytes(text, a)..].chars().next();
            vec![int(letter.map_or(0, |letter| letter as i32))]
        }
        "GetNSelections" => vec![int(i32::from(!tree.marked.is_empty()))],
        "GetSelection" if a == 0 => {
            vec![
                int(letters(text, tree.marked.start)),
                int(letters(text, tree.marked.end)),
            ]
        }
        "GetSelection" => vec![int(-1), int(-1)],
        "GetAttributes" => vec![nothing(), int(0), int(all)],
        "GetAttributeRun" => vec![nothing(), int(0), int(all)],
        "GetDefaultAttributes" | "GetDefaultAttributeSet" => vec![nothing()],
        "GetAttributeValue" => vec!["".into()],
        "GetCharacterExtents" => place(around(text, a, true, false)),
        "GetRangeExtents" => place(between(text, a, b)),
        "SetCaretOffset" | "AddSelection" | "SetSelection" | "RemoveSelection" => {
            let range = match member {
                "SetCaretOffset" => bytes(text, a)..bytes(text, a),
                "AddSelection" => between(text, a, b),
                "SetSelection" => between(text, b, c),
                _ => tree.caret..tree.caret,
            };
            window.mark_text(range);
            vec![Value::Bool(true)]
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::super::window::tests::{Stage, key};
    use super::*;
    use std::os::unix::net::UnixStream;

    /// A window, its voice and whoever hears it on the other side, with no bus in between.
    struct Room {
        stage: Stage,
        voice: Voice,
        reader: Bus,
        count: u32,
    }

    const FROM: &str = "/org/a11y/atspi/accessible/root";

    impl Room {
        fn new(name: &str, total: u32) -> Self {
            let (ours, theirs) = UnixStream::pair().unwrap();
            theirs.set_nonblocking(true).unwrap();
            let mut room = Self {
                stage: Stage::new(name, total),
                voice: Voice::over(Bus::over(ours)),
                reader: Bus::over(theirs),
                count: 100,
            };
            room.reply(":1.7".into());
            let asked = room.heard();
            assert_eq!((asked.len(), asked[0].member.as_str()), (1, "Embed"));
            assert_eq!(asked[0].body, [link(":1.7", FROM)]);
            room.reply(link(":1.0", FROM));
            room
        }

        fn reply(&mut self, body: Value) {
            let to = Message::default();
            self.reader.reply(&to, vec![body]).unwrap();
            self.voice.read(&mut self.stage.window).unwrap();
        }

        /// Everything that has arrived so far.
        fn heard(&mut self) -> Vec<Message> {
            let mut all = Vec::new();
            while let Ok(some) = self.reader.read() {
                all.extend(some);
            }
            all
        }

        fn ask(&mut self, id: &str, interface: &str, member: &str, body: Vec<Value>) -> Message {
            let path = format!("{PLACE}{id}");
            let interface = match interface {
                "Properties" => "org.freedesktop.DBus.Properties".to_owned(),
                short => format!("org.a11y.atspi.{short}"),
            };
            self.count += 1;
            let place = (":1.7", path.as_str(), interface.as_str());
            self.reader.call(place, member, body).unwrap();
            self.voice.read(&mut self.stage.window).unwrap();
            self.heard().pop().unwrap()
        }

        fn get(&mut self, id: &str, interface: &str, name: &str) -> Value {
            let body = vec![format!("org.a11y.atspi.{interface}").into(), name.into()];
            let answer = self.ask(id, "Properties", "Get", body);
            assert_eq!(answer.kind, Kind::Reply, "{id} {name}");
            match answer.body.into_iter().next() {
                Some(Value::Any(value)) => *value,
                other => panic!("{other:?}"),
            }
        }

        /// What the window told on its own: the event, the detail, the number and whose it is.
        fn told(&mut self) -> Vec<String> {
            self.voice.tell(&self.stage.window).unwrap();
            let line = |one: Message| {
                let id = one.path.strip_prefix(PLACE).unwrap().to_owned();
                let number = one.body[1].int().unwrap();
                format!("{} {} {number} {id}", one.member, one.text(0))
            };
            self.heard().into_iter().map(line).collect()
        }

        /// What the user would hear now, without waiting for the pause to pass.
        fn said(&mut self) -> Vec<String> {
            if self.voice.later.is_some() {
                self.voice.later = Some(Instant::now());
            }
            self.voice.tell(&self.stage.window).unwrap();
            let all = self.heard().into_iter();
            let all = all.filter(|one| one.member == "Announcement");
            all.map(|one| one.body[3].text().unwrap().to_owned())
                .collect()
        }
    }

    #[test]
    fn reader_finds_the_window_and_what_is_in_it() {
        let mut room = Room::new("voz-janela", 40);
        let told = room.told();
        assert!(told.contains(&"ChildrenChanged add 0 root".to_owned()));
        assert!(told.contains(&"Activate  0 window".to_owned()), "{told:?}");
        assert_eq!(told.last().unwrap(), "StateChanged focused 1 field");
        // With nothing new, there is nothing to tell.
        assert!(room.told().is_empty());

        let name = |room: &mut Room, id: &str| {
            let name = room.get(id, "Accessible", "Name");
            name.text().unwrap().to_owned()
        };
        assert_eq!(name(&mut room, "root"), "Snout");
        assert_eq!(name(&mut room, "field"), text().hint);
        let parent = room.get("root", "Accessible", "Parent");
        assert_eq!(parent, link(":1.0", FROM));
        assert_eq!(room.get("root", "Accessible", "ChildCount"), Value::Int(1));
        let all = room.ask("window", "Accessible", "GetChildren", vec![]);
        let all = all.body[0].list().len();
        let count = room.get("window", "Accessible", "ChildCount");
        assert_eq!(count, Value::Int(all as i32));
        for at in 0..all {
            let at = vec![Value::Int(at as i32)];
            let child = room.ask("window", "Accessible", "GetChildAtIndex", at.clone());
            let path = child.body[0].list()[1].text().unwrap().to_owned();
            let id = path.strip_prefix(PLACE).unwrap();
            let index = room.ask(id, "Accessible", "GetIndexInParent", vec![]);
            assert_eq!(index.body, at);
        }
        // The states go in two halves, and the field has the keyboard.
        let states = room.ask("field", "Accessible", "GetState", vec![]);
        let states = states.body[0].list();
        assert_eq!(states.len(), 2);
        assert_ne!(u64::from(states[0].uint().unwrap()) & is::FOCUSED, 0);
    }

    #[test]
    fn what_does_not_exist_is_refused() {
        let mut room = Room::new("voz-recusa", 3);
        for (id, interface, member) in [
            ("nada", "Accessible", "GetRole"),
            ("field", "Accessible", "Voar"),
            ("field", "Table", "GetRowHeader"),
            ("star", "Text", "GetText"),
        ] {
            let answer = room.ask(id, interface, member, vec![]);
            assert_eq!(answer.kind, Kind::Error, "{id} {member}");
        }
        // A request without what should come with it doesn't bring anything down.
        for member in [
            "GetText",
            "GetStringAtOffset",
            "SetSelection",
            "GetRangeExtents",
        ] {
            let answer = room.ask("field", "Text", member, vec![]);
            assert_eq!(answer.kind, Kind::Reply, "{member}");
        }
    }

    #[test]
    fn letters_are_counted_and_not_bytes() {
        let mut room = Room::new("voz-letras", 3);
        room.told();
        let body = vec!["ação já".into()];
        room.ask("field", "EditableText", "SetTextContents", body);
        assert_eq!(room.stage.window.field.text, "ação já");
        let told = room.told();
        assert!(told.contains(&"TextChanged insert 0 field".to_owned()));
        assert!(told.contains(&"TextCaretMoved  7 field".to_owned()));
        let count = room.get("field", "Text", "CharacterCount");
        assert_eq!(count, Value::Int(7));
        let word = |room: &mut Room, at: i32| {
            let body = vec![Value::Int(at), Value::Uint(1)];
            let answer = room.ask("field", "Text", "GetStringAtOffset", body);
            (
                answer.text(0).to_owned(),
                answer.body[1].int().unwrap(),
                answer.body[2].int().unwrap(),
            )
        };
        assert_eq!(word(&mut room, 2), ("ação ".to_owned(), 0, 5));
        assert_eq!(word(&mut room, 6), ("já".to_owned(), 5, 7));
        assert_eq!(word(&mut room, 99), ("já".to_owned(), 5, 7));
        let part = vec![Value::Int(1), Value::Int(3)];
        let answer = room.ask("field", "Text", "GetText", part);
        assert_eq!(answer.text(0), "çã");
        // Changing a letter in the middle counts only that one.
        let at = vec![Value::Int(1), "s".into(), Value::Int(1)];
        room.ask("field", "EditableText", "InsertText", at);
        assert_eq!(room.stage.window.field.text, "asção já");
        assert!(
            room.told()
                .contains(&"TextChanged insert 1 field".to_owned())
        );
        let at = vec![Value::Int(1), Value::Int(4)];
        room.ask("field", "EditableText", "DeleteText", at);
        assert_eq!(room.stage.window.field.text, "ao já");
        assert!(
            room.told()
                .contains(&"TextChanged delete 1 field".to_owned())
        );
    }

    /// Between a letter and the answer of the search the status bar has nothing to say for an instant, and that has already made the notice get lost.
    #[test]
    fn total_is_said_when_the_search_stops_and_only_then() {
        let mut room = Room::new("voz-total", 0);
        assert!(room.said().is_empty(), "the window has just opened");
        for (letter, total) in [(key::A, 30), (key::C, 0), (key::X, 0)] {
            room.stage.key(letter);
            room.voice.tell(&room.stage.window).unwrap();
            room.stage.fill(total);
            room.voice.tell(&room.stage.window).unwrap();
            assert!(room.voice.rest().unwrap() > Duration::from_millis(300));
            assert!(room.heard().iter().all(|one| one.member != "Announcement"));
        }
        let said = room.said();
        assert_eq!(said, [room.stage.window.explanation()]);
        assert!(room.voice.rest().is_none() && room.said().is_empty());
        // The disk changes the total all the time, and that isn't spoken about.
        let mut view = (*room.stage.window.view).clone();
        view.total += 1;
        room.stage.window.view = std::sync::Arc::new(view);
        assert!(room.said().is_empty());
    }

    #[test]
    fn arrows_say_the_item_even_with_the_caret_in_the_field() {
        let mut room = Room::new("voz-setas", 20);
        room.told();
        room.stage.key(key::DOWN);
        let said = room.said();
        assert_eq!(said.len(), 1);
        assert!(said[0].starts_with("foto 0.jpg, /fotos/praia"), "{said:?}");
        room.stage.key(key::DOWN);
        assert!(room.said()[0].starts_with("foto 1.jpg"));
        // In the list, the item itself gets the keyboard, and saying it again would be speaking twice.
        room.stage.key(key::TAB);
        room.stage.key(key::TAB);
        room.told();
        room.stage.key(key::DOWN);
        room.voice.tell(&room.stage.window).unwrap();
        let heard = room.heard();
        assert!(heard.iter().all(|one| one.member != "Announcement"));
        assert!(heard.iter().any(|one| one.text(0) == "focused"));
    }

    #[test]
    fn name_being_changed_is_the_field_the_reader_writes_to() {
        let mut room = Room::new("voz-nome", 5);
        room.told();
        room.stage.key(key::TAB);
        room.stage.key(key::TAB);
        room.stage.key(key::DOWN);
        room.told();
        room.stage.key(key::F2);
        let told = room.told();
        let item = format!("list/{}/1", room.stage.window.view.serial);
        assert_eq!(
            told,
            [
                format!("StateChanged focused 0 {item}"),
                "StateChanged focused 1 list/name".to_owned()
            ]
        );
        let count = room.get("list/name", "Text", "CharacterCount");
        assert_eq!(count, Value::Int("foto 1.jpg".len() as i32));
        let marks = room.ask("list/name", "Text", "GetSelection", vec![Value::Int(0)]);
        assert_eq!(marks.body, [Value::Int(0), Value::Int(6)]);
        // The search field isn't where typing goes now.
        let answer = room.ask("field", "Text", "GetText", vec![]);
        assert_eq!(answer.kind, Kind::Error);
        room.stage.key(key::Z);
        let told = room.told();
        assert_eq!(
            told[..2],
            [
                "TextChanged delete 0 list/name",
                "TextChanged insert 0 list/name"
            ]
        );
        assert_eq!(room.stage.window.field.text, "");
    }

    #[test]
    fn star_says_what_it_did() {
        let mut room = Room::new("voz-estrela", 5);
        room.stage.key(key::A);
        room.stage.fill(5);
        room.said();
        room.said();
        for line in [text().starred, text().unstarred] {
            room.ask("star", "Action", "DoAction", vec![Value::Int(0)]);
            assert_eq!(room.said(), [line]);
        }
    }

    #[test]
    fn menu_and_notice_appear_and_vanish_for_the_listener() {
        let mut room = Room::new("voz-menus", 5);
        room.told();
        room.ask("bar/1", "Action", "DoAction", vec![Value::Int(0)]);
        let told = room.told();
        let has = |told: &[String], start: &str| told.iter().any(|one| one.starts_with(start));
        assert!(has(&told, "ChildrenChanged add"), "{told:?}");
        assert!(has(&told, "StateChanged expanded 1 bar/1"));
        assert!(has(&told, "StateChanged focused 0 field"));
        assert!(
            told.last()
                .unwrap()
                .starts_with("StateChanged focused 1 menu/")
        );
        room.stage.key(key::ESC);
        let told = room.told();
        assert!(has(&told, "ChildrenChanged remove"), "{told:?}");
        room.stage.key(key::ESC);
        room.stage.key(key::F1);
        assert!(has(&room.told(), "StateChanged focused 1 panel/"));
        room.stage.key(key::ESC);
        assert!(has(&room.told(), "StateChanged focused 1 field"));
    }
}
