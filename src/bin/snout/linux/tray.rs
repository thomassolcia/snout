//! The tray icon.
//!
//! On Linux the desktop's bar is what draws the icon and its menu. Whoever has an icon only answers what the bar asks: the picture, the text and the lines of the menu.

use super::bus::{Kind, Message, Value, options};
use super::canvas::Canvas;
use super::signs;
use snout::text::Text;

/// Who gathers the icons. KDE invented it, and the others followed with its name.
pub const WATCHER: (&str, &str, &str) = (
    "org.kde.StatusNotifierWatcher",
    "/StatusNotifierWatcher",
    "org.kde.StatusNotifierWatcher",
);
pub const ITEM: &str = "/StatusNotifierItem";
const MENU: &str = "/Menu";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
/// The bar picks the size closest to what it needs.
const SIDES: [i32; 4] = [16, 22, 32, 48];
/// A node of the menu: the number, what is known about it and the ones inside it.
const NODE: &str = "(ia{sv})";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Choice {
    Open,
    New,
    Exit,
}

/// What is in the menu, in order. The number of each line is its position counting from one, and the empty one is a separator.
const LINES: [Option<Choice>; 4] = [
    Some(Choice::Open),
    Some(Choice::New),
    None,
    Some(Choice::Exit),
];

#[derive(Debug, PartialEq)]
pub enum Asked {
    /// Only the answer.
    Nothing,
    Do(Choice),
    /// The pass that lets the window come in front of the others, for the next choice.
    Token(String),
}

fn picture(side: i32) -> Value {
    let mut dots = vec![0u32; (side * side) as usize];
    signs::icon(&mut Canvas::new(&mut dots, side, side), (0, 0), side, None);
    let bytes = dots.iter().flat_map(|dot| dot.to_be_bytes());
    let bytes = bytes.map(Value::Byte).collect();
    let size = Value::Int(side);
    Value::Group(vec![size.clone(), size, Value::List("y".to_owned(), bytes)])
}

fn pictures(sides: &[i32]) -> Value {
    let all = sides.iter().map(|side| picture(*side)).collect();
    Value::List("(iiay)".to_owned(), all)
}

/// What the bar may want to know about the icon.
fn about(tip: &str) -> [(&'static str, Value); 12] {
    let note = vec!["".into(), pictures(&[]), tip.into(), "".into()];
    [
        ("Category", "ApplicationStatus".into()),
        ("Id", "snout".into()),
        ("Title", "Snout".into()),
        ("Status", "Active".into()),
        ("IconName", "".into()),
        ("IconPixmap", pictures(&SIDES)),
        // Some bars complain if these three are missing, even if empty.
        ("IconThemePath", "".into()),
        ("AttentionIconName", "".into()),
        ("AttentionIconPixmap", pictures(&[])),
        ("ToolTip", Value::Group(note)),
        ("ItemIsMenu", Value::Bool(false)),
        ("Menu", Value::Path(MENU.to_owned())),
    ]
}

fn about_menu() -> [(&'static str, Value); 4] {
    [
        ("Version", Value::Uint(3)),
        ("TextDirection", "ltr".into()),
        ("Status", "normal".into()),
        ("IconThemePath", Value::List("s".to_owned(), vec![])),
    ]
}

/// What is known about a line of the menu. Zero is the whole menu.
fn line(t: &Text, id: i32) -> Option<Value> {
    if id == 0 {
        return Some(options([("children-display", "submenu".into())]));
    }
    let line = LINES.get(usize::try_from(id - 1).ok()?)?;
    Some(match line {
        None => options([("type", "separator".into())]),
        Some(choice) => {
            let label = match choice {
                Choice::Open => t.icon_open,
                Choice::New => t.icon_new,
                Choice::Exit => t.icon_exit,
            };
            // Here the letter of the shortcut comes after an underscore, not after an `&`.
            let label = label.replace('_', "__").replace('&', "_");
            options([("label", label.into())])
        }
    })
}

fn node(t: &Text, id: i32, has_children: bool) -> Option<Value> {
    let mut children = Vec::new();
    if id == 0 && has_children {
        let all = (1..=LINES.len() as i32).filter_map(|id| node(t, id, false));
        children = all.map(|child| Value::Any(Box::new(child))).collect();
    }
    let children = Value::List("v".to_owned(), children);
    Some(Value::Group(vec![Value::Int(id), line(t, id)?, children]))
}

fn choice_of(id: i32, kind: &str) -> Asked {
    let line = usize::try_from(id - 1).ok().and_then(|at| LINES.get(at));
    match line {
        Some(Some(choice)) if kind == "clicked" => Asked::Do(*choice),
        _ => Asked::Nothing,
    }
}

/// The answer to what the bar asked, and what to do. `None` if the question isn't for the icon.
pub fn answer(t: &Text, tip: &str, message: &Message) -> Option<(Vec<Value>, Asked)> {
    if message.kind != Kind::Call {
        return None;
    }
    let number = |at: usize| message.body.get(at).and_then(Value::int);
    let any = |value: Value| Value::Any(Box::new(value));
    let is_item = message.path == ITEM;
    if !is_item && message.path != MENU {
        return None;
    }
    if message.interface == PROPERTIES {
        let mut all = if is_item {
            about(tip).to_vec()
        } else {
            about_menu().to_vec()
        };
        let body = match message.member.as_str() {
            "GetAll" => {
                let all = all.into_iter();
                let all = all.map(|(name, value)| super::bus::pair(name, any(value)));
                Value::List("{sv}".to_owned(), all.collect())
            }
            "Get" => {
                let at = all.iter().position(|one| one.0 == message.text(1))?;
                any(all.swap_remove(at).1)
            }
            _ => return None,
        };
        return Some((vec![body], Asked::Nothing));
    }
    let numbers = |ids: Vec<i32>| {
        let ids = ids.into_iter().map(Value::Int).collect();
        Value::List("i".to_owned(), ids)
    };
    if is_item {
        let asked = match message.member.as_str() {
            "Activate" | "SecondaryActivate" => Asked::Do(Choice::Open),
            "ProvideXdgActivationToken" => Asked::Token(message.text(0).to_owned()),
            "ContextMenu" | "Scroll" => Asked::Nothing,
            _ => return None,
        };
        return Some((vec![], asked));
    }
    let (body, asked) = match message.member.as_str() {
        "GetLayout" => {
            let node = node(t, number(0)?, number(1)? != 0)?;
            (vec![Value::Uint(1), node], Asked::Nothing)
        }
        "GetGroupProperties" => {
            let ids = message.body.first()?.list();
            let mut ids: Vec<i32> = ids.iter().filter_map(Value::int).collect();
            // No number means all of them.
            if ids.is_empty() {
                ids = (0..=LINES.len() as i32).collect();
            }
            let all = ids.into_iter();
            let all = all.filter_map(|id| Some(Value::Group(vec![Value::Int(id), line(t, id)?])));
            let all = Value::List(NODE.to_owned(), all.collect());
            (vec![all], Asked::Nothing)
        }
        "GetProperty" => {
            let line = line(t, number(0)?)?;
            (vec![line.get(message.text(1))?.clone()], Asked::Nothing)
        }
        "Event" => (vec![], choice_of(number(0)?, message.text(1))),
        "EventGroup" => {
            let all = message.body.first()?.list().iter();
            let mut all = all.filter_map(|one| {
                let [id, kind, ..] = one.list() else {
                    return None;
                };
                Some(choice_of(id.int()?, kind.text()?))
            });
            let asked = all.find(|asked| *asked != Asked::Nothing);
            (vec![numbers(vec![])], asked.unwrap_or(Asked::Nothing))
        }
        "AboutToShow" => (vec![Value::Bool(false)], Asked::Nothing),
        "AboutToShowGroup" => (vec![numbers(vec![]), numbers(vec![])], Asked::Nothing),
        _ => return None,
    };
    Some((body, asked))
}

#[cfg(test)]
mod tests {
    use super::super::bus::Bus;
    use super::*;
    use snout::text::BOTH;

    /// A question from the bar, as it would arrive over the bus.
    fn ask(place: (&str, &str), member: &str, body: Vec<Value>) -> Option<(Vec<Value>, Asked)> {
        let (mut bar, other) = Bus::pipe();
        let mut item = Bus::over(other);
        bar.call(("x.y", place.0, place.1), member, body).unwrap();
        let message = item.read().unwrap().remove(0);
        let (body, asked) = answer(BOTH[0], "Snout (Ctrl+Alt+S)", &message)?;
        // The answer has to survive the trip back.
        let to = Message {
            sender: "x.y".to_owned(),
            ..message
        };
        item.reply(&to, body.clone()).unwrap();
        // The pictures don't fit in a single read.
        let back = loop {
            if let Some(back) = bar.read().unwrap().pop() {
                break back;
            }
        };
        assert_eq!(back.body, body);
        Some((body, asked))
    }

    const ITEM_FACE: (&str, &str) = (ITEM, "org.kde.StatusNotifierItem");
    const MENU_FACE: (&str, &str) = (MENU, "com.canonical.dbusmenu");

    #[test]
    fn bar_gets_the_picture_and_the_text() {
        let (body, _) = ask((ITEM, PROPERTIES), "GetAll", vec!["x".into()]).unwrap();
        let get = |name: &str| body[0].get(name).unwrap();
        assert_eq!(get("Menu").text(), Some(MENU));
        let Value::Any(tip) = get("ToolTip") else {
            panic!()
        };
        assert_eq!(tip.list()[2].text(), Some("Snout (Ctrl+Alt+S)"));
        let all = get("IconPixmap").list();
        assert_eq!(all.len(), SIDES.len());
        for (one, side) in all.iter().zip(SIDES) {
            let [wide, _, bytes] = one.list() else {
                panic!()
            };
            assert_eq!(wide.int(), Some(side));
            let bytes = bytes.list();
            assert_eq!(bytes.len(), (side * side * 4) as usize);
            // The corner is transparent, because the icon is rounded, and the middle isn't.
            assert_eq!(bytes[0], Value::Byte(0));
            let middle = ((side / 2 * side + side / 2) * 4) as usize;
            assert_eq!(bytes[middle], Value::Byte(0xFF));
        }
        let one = ask((ITEM, PROPERTIES), "Get", vec!["x".into(), "Id".into()]);
        assert_eq!(one.unwrap().0[0].text(), Some("snout"));
        let none = ask((ITEM, PROPERTIES), "Get", vec!["x".into(), "Nada".into()]);
        assert_eq!(none, None);
    }

    #[test]
    fn menu_has_its_lines_and_each_does_what_it_says() {
        let names = Value::List("s".to_owned(), vec![]);
        let ask_all = vec![Value::Int(0), Value::Int(-1), names];
        let (body, _) = ask(MENU_FACE, "GetLayout", ask_all).unwrap();
        let children = body[1].list()[2].list();
        let labels: Vec<_> = children
            .iter()
            .map(|child| {
                let label = child.list()[1].get("label");
                label.and_then(Value::text).unwrap_or("-").to_owned()
            })
            .collect();
        assert_eq!(labels, ["_Abrir o Snout", "_Nova janela", "-", "_Sair"]);
        let click = |id: i32, kind: &str| {
            let body = vec![Value::Int(id), kind.into(), "".into(), Value::Uint(0)];
            ask(MENU_FACE, "Event", body).unwrap().1
        };
        assert_eq!(click(1, "clicked"), Asked::Do(Choice::Open));
        assert_eq!(click(4, "clicked"), Asked::Do(Choice::Exit));
        // Hovering, clicking the separator and a number that doesn't exist do nothing.
        for (id, kind) in [
            (4, "hovered"),
            (3, "clicked"),
            (0, "opened"),
            (99, "clicked"),
        ] {
            assert_eq!(click(id, kind), Asked::Nothing);
        }
        let all = Value::List("i".to_owned(), vec![]);
        let names = Value::List("s".to_owned(), vec![]);
        let (body, _) = ask(MENU_FACE, "GetGroupProperties", vec![all, names]).unwrap();
        assert_eq!(body[0].list().len(), LINES.len() + 1);
    }

    #[test]
    fn clicking_the_icon_opens_and_the_rest_is_refused() {
        let two = || vec![Value::Int(1), Value::Int(2)];
        let (_, asked) = ask(ITEM_FACE, "Activate", two()).unwrap();
        assert_eq!(asked, Asked::Do(Choice::Open));
        let token = ask(ITEM_FACE, "ProvideXdgActivationToken", vec!["abc".into()]);
        assert_eq!(token.unwrap().1, Asked::Token("abc".to_owned()));
        assert_eq!(ask(ITEM_FACE, "Nada", vec![]), None);
        assert_eq!(ask(("/outro", "x.y"), "Activate", two()), None);
    }
}
