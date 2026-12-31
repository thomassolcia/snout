//! The window as a list of things with names, for whoever hears it instead of seeing it. Screen pixels say nothing to a screen reader, and this is where it gets what to say.

use super::super::form::{Purpose, State};
use super::super::panel::Place;
use super::*;
use crate::shelf::Tabbing;

/// What each thing is, with the number AT-SPI gives it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(u32)]
pub enum Role {
    Check = 7,
    CheckItem = 8,
    Dialog = 16,
    Window = 23,
    Label = 29,
    List = 31,
    Row = 32,
    Menu = 33,
    MenuBar = 34,
    MenuItem = 35,
    Tab = 37,
    Tabs = 38,
    #[default]
    Group = 39,
    Secret = 40,
    OpenMenu = 41,
    Button = 43,
    Radio = 44,
    RadioItem = 45,
    Rule = 50,
    Foot = 54,
    Column = 57,
    Text = 61,
    Toggle = 62,
    Folders = 65,
    Program = 75,
    Field = 79,
    Folder = 91,
}

impl Role {
    /// The name that screen reading programs use among themselves. What the user hears is their translation.
    pub fn name(self) -> &'static str {
        match self {
            Self::Check => "check box",
            Self::CheckItem => "check menu item",
            Self::Dialog => "dialog",
            Self::Window => "frame",
            Self::Label => "label",
            Self::List => "list",
            Self::Row => "list item",
            Self::Menu => "menu",
            Self::MenuBar => "menu bar",
            Self::MenuItem => "menu item",
            Self::Tab => "page tab",
            Self::Tabs => "page tab list",
            Self::Secret => "password text",
            Self::Group => "panel",
            Self::OpenMenu => "popup menu",
            Self::Button => "button",
            Self::Radio => "radio button",
            Self::RadioItem => "radio menu item",
            Self::Rule => "separator",
            Self::Foot => "status bar",
            Self::Column => "table column header",
            Self::Text => "text",
            Self::Toggle => "toggle button",
            Self::Folders => "tree",
            Self::Folder => "tree item",
            Self::Program => "application",
            Self::Field => "entry",
        }
    }
}

/// How each thing is, one bit for each AT-SPI state.
pub mod is {
    pub const ACTIVE: u64 = 1 << 1;
    pub const CHECKED: u64 = 1 << 4;
    pub const EDITABLE: u64 = 1 << 7;
    pub const ENABLED: u64 = 1 << 8;
    pub const EXPANDABLE: u64 = 1 << 9;
    pub const EXPANDED: u64 = 1 << 10;
    pub const FOCUSABLE: u64 = 1 << 11;
    pub const FOCUSED: u64 = 1 << 12;
    pub const MODAL: u64 = 1 << 16;
    pub const MANY_LINES: u64 = 1 << 17;
    pub const MULTISELECTABLE: u64 = 1 << 18;
    pub const SELECTABLE: u64 = 1 << 22;
    pub const SELECTED: u64 = 1 << 23;
    pub const SENSITIVE: u64 = 1 << 24;
    pub const SHOWING: u64 = 1 << 25;
    pub const SINGLE_LINE: u64 = 1 << 26;
    pub const VISIBLE: u64 = 1 << 30;
    pub const CHECKABLE: u64 = 1 << 41;
    pub const HAS_POPUP: u64 = 1 << 42;
    pub const READ_ONLY: u64 = 1 << 43;

    /// The ones that change with the window open, and that have to be announced.
    pub const NAMES: [(u64, &str); 6] = [
        (ACTIVE, "active"),
        (CHECKED, "checked"),
        (ENABLED, "enabled"),
        (SENSITIVE, "sensitive"),
        (EXPANDED, "expanded"),
        (SELECTED, "selected"),
    ];
}

/// What happens when someone activates a thing without using the mouse or the keyboard.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Touch {
    Press(Spot),
    /// A line of an open menu.
    Piece(Layer, usize),
}

#[derive(Clone, Debug, Default)]
pub struct Node {
    /// Its path, which stays the same as long as it is the same thing.
    pub id: String,
    /// The position of what contains it.
    pub parent: usize,
    pub role: Role,
    pub name: String,
    pub about: String,
    /// The letter and the shortcut that activate it, in AT-SPI's notation.
    pub keys: String,
    /// Where it is in the window, on a screen at 100%.
    pub area: Area,
    pub states: u64,
    pub touch: Option<Touch>,
    /// Which one it is and how many there are, when the list is larger than the part that shows.
    pub place: Option<(u32, u32)>,
    /// The depth in a tree, starting at 1.
    pub level: Option<u32>,
}

/// What the status bar says and what made it say that. The total of files changes on its own all the time, and it is only worth speaking about when the user did something.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Said {
    pub why: (u64, u32, Option<Instant>),
    pub line: String,
    /// The item the arrows selected without the keyboard leaving the field.
    /// What the user has just done and can only be seen, like the star that lit up.
    pub done: Option<(&'static str, Instant)>,
    pub picked: Option<String>,
}

#[derive(Default)]
pub struct Tree {
    pub nodes: Vec<Node>,
    /// Who gets the keys, if the window gets them.
    pub focus: Option<usize>,
    /// The field being typed in, and what is in it.
    pub typed: usize,
    pub text: String,
    pub caret: usize,
    pub marked: std::ops::Range<usize>,
    pub said: Said,
}

pub const ROOT: usize = 0;
pub const WINDOW: usize = 1;
pub const FIELD: &str = "field";
pub const PAGE: &str = "pane/text";

const HERE: u64 = is::ENABLED | is::SENSITIVE | is::SHOWING | is::VISIBLE;

impl Tree {
    pub fn find(&self, id: &str) -> Option<usize> {
        self.nodes.iter().position(|node| node.id == id)
    }

    pub fn inside(&self, at: usize) -> impl Iterator<Item = usize> + '_ {
        let is_in = move |(child, node): &(usize, &Node)| *child != ROOT && node.parent == at;
        self.nodes
            .iter()
            .enumerate()
            .filter(is_in)
            .map(|(at, _)| at)
    }

    pub fn focused(&self) -> Option<&Node> {
        self.nodes.get(self.focus?)
    }

    fn put(&mut self, parent: usize, id: &str, role: Role, name: &str, area: Area) -> &mut Node {
        self.nodes.push(Node {
            id: id.to_owned(),
            parent,
            role,
            name: name.to_owned(),
            area,
            states: HERE,
            ..Node::default()
        });
        self.nodes.last_mut().unwrap()
    }
}

/// `Ctrl+Shift+C` and the underlined letter, as AT-SPI writes them.
fn keys(letter: Option<char>, shortcut: &str) -> String {
    let mut out: String = letter.into_iter().collect();
    if !shortcut.is_empty() {
        out.push_str(";;");
        out.push_str(&shortcut.replace("Ctrl+", "<Control>"));
        out = out.replace("Shift+", "<Shift>").replace("Alt+", "<Alt>");
    }
    out
}

fn on(is_on: bool, state: u64) -> u64 {
    if is_on { state } else { 0 }
}

impl Window {
    pub fn tree(&self) -> Tree {
        let page = self.read_page().filter(|_| !self.is_in_form());
        let pen = page.map_or(self.pen().0, |page| &page.field);
        let marked = pen.marked();
        let mut tree = Tree {
            text: pen.seen().into_owned(),
            caret: pen.to_seen(pen.caret),
            marked: pen.to_seen(marked.start)..pen.to_seen(marked.end),
            said: self.last_said(),
            ..Tree::default()
        };
        let (t, p) = (text(), &self.places);
        let whole = Area::new(0, 0, self.size.0, self.size.1);
        tree.put(ROOT, "root", Role::Program, "Snout", whole);
        let window = tree.put(ROOT, "window", Role::Window, &self.caption(), whole);
        window.states |= on(self.is_active, is::ACTIVE);
        let bar = tree.nodes.len();
        tree.put(WINDOW, "bar", Role::MenuBar, "", Area::default());
        for (at, area) in p.bar.iter().enumerate() {
            let (name, letter) = shown(t.bar[at]);
            let letter = letter.and_then(|at| name[at..].chars().next());
            let area = self.real(*area);
            let title = tree.put(bar, &format!("bar/{at}"), Role::Menu, &name, area);
            let letter = letter.map(|letter| letter.to_lowercase().to_string());
            title.keys =
                letter.map_or_else(String::new, |letter| format!("{letter};<Alt>{letter};"));
            title.states |= is::FOCUSABLE | is::EXPANDABLE | is::SELECTABLE;
            title.states |= on(self.open_title() == Some(at), is::EXPANDED | is::SELECTED);
            title.touch = Some(Touch::Press(super::Spot::Bar(at)));
        }
        if let Some(line) = self.update_line().filter(|_| p.update.w > 0) {
            let area = self.real(p.update);
            let notice = tree.put(WINDOW, "update", Role::Button, &line, area);
            notice.touch = Some(Touch::Press(super::Spot::Update));
        }
        self.tree_of_tabs(&mut tree);
        let area = self.real(p.field);
        let field = tree.put(WINDOW, FIELD, Role::Field, &self.hint(), area);
        field.states |= is::FOCUSABLE | is::EDITABLE | is::SINGLE_LINE;
        field.touch = Some(Touch::Press(super::Spot::Field));
        tree.typed = tree.nodes.len() - 1;
        self.tree_of_buttons(&mut tree);
        self.tree_of_filters(&mut tree);
        self.tree_of_folders(&mut tree);
        self.tree_of_list(&mut tree);
        self.tree_of_pane(&mut tree);
        if p.foot.h > 0 {
            tree.put(WINDOW, "foot", Role::Foot, &self.note(), self.real(p.foot));
        }
        self.tree_of_hints(&mut tree);
        self.tree_of_menus(&mut tree);
        self.tree_of_panel(&mut tree);
        self.tree_of_focus(&mut tree);
        tree
    }

    fn tree_of_hints(&self, tree: &mut Tree) {
        let all = &self.hints.all;
        if all.is_empty() {
            return;
        }
        let ((whole, rows), count) = (self.hint_areas(), all.len() as u32);
        let list = tree.nodes.len();
        let area = self.real(whole);
        tree.put(WINDOW, "hints", Role::List, text().hints_title, area);
        for (at, (search, area)) in all.iter().zip(rows).enumerate() {
            let area = self.real(area);
            let node = tree.put(list, &format!("hints/{at}"), Role::Row, search, area);
            node.states |= is::SELECTABLE | on(self.hints.at == Some(at), is::SELECTED);
            node.place = Some((at as u32 + 1, count));
            node.touch = Some(Touch::Press(super::Spot::Hint(at)));
        }
    }

    fn tree_of_tabs(&self, tree: &mut Tree) {
        let p = &self.places;
        if p.tabs.is_empty() {
            return;
        }
        let (t, tabs, count) = (text(), tree.nodes.len(), p.tabs.len() as u32);
        tree.put(WINDOW, "tabs", Role::Tabs, t.tabs_title, Area::default());
        for (at, area) in p.tabs.iter().enumerate() {
            let (name, area) = (self.tab_name(at), self.real(*area));
            let tab = tree.put(tabs, &format!("tabs/{at}"), Role::Tab, &name, area);
            tab.states |= is::FOCUSABLE | is::SELECTABLE | on(at == self.shelf.at, is::SELECTED);
            tab.place = Some((at as u32 + 1, count));
            tab.touch = Some(Touch::Press(super::Spot::Tab(at)));
        }
        let name = plain(t.tabs[Tabbing::New as usize]);
        let plus = tree.put(WINDOW, "plus", Role::Button, &name, self.real(p.plus));
        plus.touch = Some(Touch::Press(super::Spot::Plus));
    }

    fn tree_of_buttons(&self, tree: &mut Tree) {
        let star = menu::item(self, Command::AddFavorite);
        let area = self.real(self.places.star);
        let node = tree.put(WINDOW, "star", Role::Toggle, &plain(&star.label), area);
        node.states |= is::CHECKABLE | on(self.is_starred, is::CHECKED);
        if star.is_off {
            node.states &= !(is::ENABLED | is::SENSITIVE);
        }
        node.keys = keys(None, &star.keys);
        node.touch = Some(Touch::Press(super::Spot::Star));
        let area = self.real(self.places.past);
        let node = tree.put(WINDOW, "past", Role::Button, &plain(text().history), area);
        node.states |= is::HAS_POPUP | is::EXPANDABLE | on(self.is_past_open(), is::EXPANDED);
        node.touch = Some(Touch::Press(super::Spot::Past));
    }

    fn tree_of_filters(&self, tree: &mut Tree) {
        let (t, p) = (text(), &self.places);
        if p.filters.is_empty() {
            return;
        }
        let tabs = tree.nodes.len();
        let name = plain(t.filter_bar);
        tree.put(WINDOW, "filters", Role::Tabs, &name, Area::default());
        let now = menu::filter_place(self.kind);
        for (at, area) in p.filters.iter().enumerate() {
            let kind = at.checked_sub(1).map(|at| Kind::ALL[at]);
            let name = plain(&menu::filter_name(t, kind));
            let area = self.real(*area);
            let tab = tree.put(tabs, &format!("filters/{at}"), Role::Tab, &name, area);
            tab.states |= is::FOCUSABLE | is::SELECTABLE | on(at == now, is::SELECTED);
            tab.touch = Some(Touch::Press(super::Spot::Filter(at)));
        }
        if p.more.h > 0 {
            let more = tree.put(
                tabs,
                "more",
                Role::Button,
                t.other_filters,
                self.real(p.more),
            );
            more.states |= is::HAS_POPUP;
            // With the filter hidden inside it, that is where the keyboard stops.
            if now >= p.filters.len() {
                more.about = plain(&menu::filter_name(t, self.kind));
            }
            more.touch = Some(Touch::Press(super::Spot::More));
        }
    }

    fn tree_of_folders(&self, tree: &mut Tree) {
        let Some(folders) = self.folders.as_ref().filter(|_| self.places.tree.w > 0) else {
            return;
        };
        let (at, area) = (tree.nodes.len(), self.real(self.places.tree));
        let all = tree.put(WINDOW, "folders", Role::Folders, text().tree_title, area);
        all.states |= is::FOCUSABLE;
        let (seen, chosen) = (self.seen_folders(), folders.chosen());
        let far = chosen.filter(|at| !seen.contains(at));
        for nth in seen.chain(far) {
            let line = &folders.lines[nth];
            let id = format!("folders/{}", line.id);
            let node = tree.put(at, &id, Role::Folder, &line.name, self.folder_place(nth));
            node.level = Some(u32::from(line.depth) + 1);
            node.states |= is::FOCUSABLE | is::SELECTABLE | on(chosen == Some(nth), is::SELECTED);
            node.states |= on(line.opens, is::EXPANDABLE) | on(line.is_open, is::EXPANDED);
            node.touch = Some(Touch::Press(super::Spot::Branch(nth)));
        }
    }

    fn tree_of_list(&self, tree: &mut Tree) {
        let p = &self.places;
        let heads = tree.nodes.len();
        if !p.columns.is_empty() {
            let area = self.real(p.head);
            tree.put(WINDOW, "columns", Role::Group, "", area);
        }
        for (column, area) in &p.columns {
            let id = format!("columns/{column}");
            let area = self.real(*area);
            let head = tree.put(heads, &id, Role::Column, &self.title_of(*column), area);
            if let Some(is_down) = self.order_of(*column) {
                let down = [text().ascending, text().descending];
                head.about = plain(down[usize::from(is_down)]);
            }
            head.touch = Some(Touch::Press(super::Spot::Column(*column)));
        }
        let (list, total) = (tree.nodes.len(), self.view.total);
        let node = tree.put(
            WINDOW,
            "list",
            Role::List,
            text().results,
            self.real(p.list),
        );
        node.states |= is::FOCUSABLE | is::MULTISELECTABLE;
        node.about = if total == 0 {
            self.explanation()
        } else {
            String::new()
        };
        let seen = p.flow.visible(self.top, p.list.h);
        // The item the keyboard is on may have been left behind by the scrolling.
        let far = self.choice.now.focus.filter(|at| !seen.contains(at));
        for at in seen.chain(far) {
            let Some(item) = self.view.row(at) else {
                continue;
            };
            let area = self.real(self.item_area(at));
            // In the same search, the line is still the same thing even if the file on it changes.
            let id = format!("list/{}/{at}", self.view.serial);
            let node = tree.put(list, &id, Role::Row, &line::cell(item, line::NAME), area);
            node.about = self.cells(item, line::FOLDER).join(", ");
            node.states |= is::FOCUSABLE | is::SELECTABLE;
            node.states |= on(self.choice.now.items.has(at), is::SELECTED);
            node.touch = Some(Touch::Press(super::Spot::Row(at)));
            node.place = Some((at + 1, total));
        }
        if self.naming.is_some() {
            let area = self.real(p.name);
            let node = tree.put(list, "list/name", Role::Field, text().rename_name, area);
            node.states |= is::FOCUSABLE | is::EDITABLE | is::SINGLE_LINE;
            tree.typed = tree.nodes.len() - 1;
        }
    }

    fn tree_of_pane(&self, tree: &mut Tree) {
        let p = &self.places;
        if p.pane.w == 0 {
            return;
        }
        let (at, t) = (tree.nodes.len(), text());
        let pane = tree.put(
            WINDOW,
            "pane",
            Role::Group,
            &plain(t.preview),
            self.real(p.pane),
        );
        pane.about = match self.pane_details() {
            Some((name, details)) => {
                let details = details.into_iter().filter(|line| !line.is_empty());
                [name]
                    .into_iter()
                    .chain(details)
                    .collect::<Vec<_>>()
                    .join(", ")
            }
            None => t.preview_empty.to_owned(),
        };
        if self.pane.page.is_some() {
            let area = self.real(p.body);
            let page = tree.put(at, PAGE, Role::Text, t.preview_text, area);
            page.states |= is::FOCUSABLE | is::MANY_LINES | is::READ_ONLY;
            page.touch = Some(Touch::Press(super::Spot::Page));
            if self.read_page().is_some() {
                tree.typed = tree.nodes.len() - 1;
            }
        }
    }

    fn tree_of_menus(&self, tree: &mut Tree) {
        for (at, popup) in self.menus.iter().enumerate() {
            let layer = at + 1;
            let name = match (self.open_title(), layer) {
                (Some(title), 1) => plain(text().bar[title]),
                (None, 1) if self.is_past_open() => plain(text().history),
                _ => self.opener(at).map(|p| plain(&p.label)).unwrap_or_default(),
            };
            let menu = tree.nodes.len();
            let id = format!("menu/{}", popup.born);
            let (x, y) = popup.corner;
            let area = Area::new(x, y, popup.size.0, popup.size.1);
            tree.put(WINDOW, &id, Role::OpenMenu, &name, area);
            for (at, piece) in popup.pieces.iter().enumerate() {
                let (label, _) = shown(&piece.label);
                let role = match (&piece.then, piece.mark) {
                    (Then::Rule, _) => Role::Rule,
                    (Then::Open(_), _) => Role::Menu,
                    (_, Mark::Check) => Role::CheckItem,
                    (_, Mark::Dot) => Role::RadioItem,
                    _ => Role::MenuItem,
                };
                let place = self.real(popup.area(at, self.zoom));
                let place = Area::new(x + place.x, y + place.y, place.w, place.h);
                let node = tree.put(menu, &format!("{id}/{at}"), role, &label, place);
                node.states |= is::FOCUSABLE | is::SELECTABLE | on(piece.is_on, is::CHECKED);
                node.states |= on(popup.at == Some(at), is::SELECTED);
                node.states |= match role {
                    Role::Menu => is::EXPANDABLE | on(popup.inside == Some(at), is::EXPANDED),
                    Role::CheckItem | Role::RadioItem => is::CHECKABLE,
                    _ => 0,
                };
                if piece.is_open() {
                    node.touch = Some(Touch::Piece(layer, at));
                } else {
                    node.states &= !(is::ENABLED | is::SENSITIVE);
                }
                // In favorites, what goes in place of the shortcut is the filter.
                if matches!(piece.then, Then::Do(Command::Favorite(_))) {
                    node.about.clone_from(&piece.keys);
                } else {
                    node.keys = keys(piece.letter(), &piece.keys);
                }
            }
        }
    }

    /// The line that opened the menu at this position.
    fn opener(&self, at: usize) -> Option<&Piece> {
        let popup = self.menus.get(at.checked_sub(1)?)?;
        popup.pieces.get(popup.inside?)
    }

    fn tree_of_panel(&self, tree: &mut Tree) {
        let Some(panel) = &self.panel else { return };
        let (at, (title, body)) = (tree.nodes.len(), panel.words());
        let area = self.real(panel.area);
        let dialog = tree.put(WINDOW, "panel", Role::Dialog, title, area);
        dialog.states |= is::MODAL | on(self.is_active, is::ACTIVE);
        body.clone_into(&mut dialog.about);
        if !body.is_empty() {
            tree.put(at, "panel/body", Role::Label, body, area);
        }
        if let Some((shown, area)) = panel.combo() {
            tree.put(at, "panel/combo", Role::Label, shown, self.real(area));
        }
        let sections = panel.section().map(|(now, count)| {
            let mut all = panel.buttons().take(count).map(|shown| shown.area);
            let first = all.next().unwrap_or_default();
            let area = all.fold(first, |whole, area| Area {
                h: area.below() - whole.y,
                ..whole
            });
            let (list, area) = (tree.nodes.len(), self.real(area));
            tree.put(at, "panel/parts", Role::List, text().parts_list, area);
            (list, now, count as u32)
        });
        for (spot, shown) in panel.buttons().enumerate() {
            let (id, area) = (format!("panel/{spot}"), self.real(shown.area));
            let at = match (shown.kind, sections) {
                (Place::Section(_), Some((list, ..))) => list,
                _ => at,
            };
            let role = match shown.kind {
                Place::Example | Place::Button | Place::Catch => Role::Button,
                Place::Input(at) if panel.is_secret(at) => Role::Secret,
                Place::Input(_) => Role::Field,
                Place::Check(_) => Role::Check,
                Place::Radio(_) => Role::Radio,
                Place::Section(_) => Role::Row,
                Place::List => Role::List,
            };
            let node = tree.put(at, &id, role, shown.label, area);
            shown.meaning.clone_into(&mut node.about);
            node.states |= is::FOCUSABLE;
            if shown.is_off {
                node.states &= !(is::ENABLED | is::SENSITIVE);
            } else {
                node.touch = Some(Touch::Press(super::Spot::Panel(spot)));
            }
            let form = panel.as_form();
            match shown.kind {
                Place::Input(_) => {
                    node.states |= is::EDITABLE | is::SINGLE_LINE;
                    if spot == panel.pointed() {
                        tree.typed = tree.nodes.len() - 1;
                    }
                }
                Place::Section(at) => {
                    let (_, now, count) = sections.unwrap_or_default();
                    node.states |= is::SELECTABLE | on(now == at, is::SELECTED);
                    node.place = Some((at as u32 + 1, count));
                }
                Place::Check(at) | Place::Radio(at) => {
                    let is_on = form.is_some_and(|form| form.checks[at].is_on);
                    node.states |= is::CHECKABLE | on(is_on, is::CHECKED);
                }
                Place::Catch => {
                    if let Some(Purpose::Shortcuts(board)) = form.map(|form| &form.purpose) {
                        node.about.clone_from(&board.key);
                    }
                }
                Place::List => {
                    let (list, id) = (tree.nodes.len() - 1, format!("{id}/"));
                    self.tree_of_lines(tree, list, &id);
                }
                _ => {}
            }
        }
    }

    /// The lines that show in the list of a dialog.
    fn tree_of_lines(&self, tree: &mut Tree, list: usize, id: &str) {
        let Some(panel) = &self.panel else { return };
        let Some(form) = panel.as_form() else { return };
        if form.list.items.is_empty() {
            form.list.empty.clone_into(&mut tree.nodes[list].about);
        }
        let count = form.list.items.len() as u32;
        for (at, area) in panel.list_lines() {
            let item = &form.list.items[at];
            let area = self.real(area);
            let (name, about) = match &item.state {
                State::About => match &item.edges {
                    Some((event, when)) => {
                        let line = [event, &item.name[..], &item.more, when].join(", ");
                        (line, String::new())
                    }
                    None => {
                        let key = item.key.as_ref().map(|key| format!(", {key}"));
                        let about = item.more.clone() + &key.unwrap_or_default();
                        match &item.spoken {
                            Some(line) => (line.clone(), String::new()),
                            None => (item.name.clone(), about),
                        }
                    }
                },
                state => {
                    let line = text().rename_spoken.replacen('#', &item.more, 1);
                    let why = match state {
                        State::Wrong(why) => why.clone(),
                        _ => String::new(),
                    };
                    (line.replacen('*', &item.name, 1), why)
                }
            };
            let node = tree.put(list, &format!("{id}{at}"), Role::Row, &name, area);
            node.about = about;
            node.states |= is::SELECTABLE | on(form.list.at == Some(at), is::SELECTED);
            if let Some(is_on) = item.check {
                node.states |= is::CHECKABLE | on(is_on, is::CHECKED);
            }
            node.place = Some((at as u32 + 1, count));
        }
    }

    fn tree_of_focus(&self, tree: &mut Tree) {
        if !self.is_active {
            return;
        }
        let id = if let Some(panel) = self.panel.as_ref().filter(|_| self.menus.is_empty()) {
            let spot = panel.pointed();
            let line = panel.as_form().and_then(|form| form.list.at);
            // Whoever hears the list hears the line it is on, not the list.
            match line.filter(|_| panel.kind(spot) == Some(Place::List)) {
                Some(at) => format!("panel/{spot}/{at}"),
                None => format!("panel/{spot}"),
            }
        } else if let Some(popup) = self.menus.last() {
            match popup.at {
                Some(at) => format!("menu/{}/{at}", popup.born),
                None => format!("menu/{}", popup.born),
            }
        } else if let Some(at) = self.title_at {
            format!("bar/{at}")
        } else if self.naming.is_some() {
            "list/name".to_owned()
        } else {
            match self.focus {
                Focus::Tabs => format!("tabs/{}", self.shelf.at),
                Focus::Folders => {
                    let tree = self.folders.as_ref();
                    let line = tree.and_then(|tree| tree.lines.get(tree.chosen()?));
                    line.map_or("folders".to_owned(), |line| format!("folders/{}", line.id))
                }
                // The keyboard doesn't leave the field, but the listener needs to know which line the arrows are on.
                Focus::Field => match self.hints.at.filter(|_| self.hints.by_keys) {
                    Some(at) => format!("hints/{at}"),
                    None => FIELD.to_owned(),
                },
                Focus::Pane => PAGE.to_owned(),
                Focus::Filters => {
                    let now = menu::filter_place(self.kind);
                    let id = format!("filters/{now}");
                    if tree.find(&id).is_some() {
                        id
                    } else {
                        "more".to_owned()
                    }
                }
                Focus::List => match self.choice.now.focus {
                    Some(at) => format!("list/{}/{at}", self.view.serial),
                    None => "list".to_owned(),
                },
            }
        };
        // A line that hasn't arrived from the service yet has no name to say.
        tree.focus = tree.find(&id);
        if let Some(node) = tree.focus.and_then(|at| tree.nodes.get_mut(at)) {
            node.states |= is::FOCUSED;
        }
    }

    fn last_said(&self) -> Said {
        let many = self.choice.now.items.len();
        let notice = self.said.as_ref().map(|(_, at)| *at);
        // A read that takes long is said once when it starts and again when it ends.
        let serial = if self.is_answered() {
            self.serial * 2 + u64::from(self.is_growing())
        } else {
            0
        };
        let line = match self.view.total {
            0 if notice.is_none() => self.explanation(),
            _ => self.note(),
        };
        Said {
            // A single item is already said by its name.
            why: (serial, if many > 1 { many } else { 0 }, notice),
            line,
            picked: self.picked(),
            done: self.done,
        }
    }

    fn picked(&self) -> Option<String> {
        let is_far = self.has_focus(Focus::Field) && self.menus.is_empty();
        let at = self.choice.now.items.only().filter(|_| is_far)?;
        let row = self.view.row(at)?;
        Some(self.cells(row, line::NAME).join(", "))
    }

    /// Does what a click on that thing would do.
    pub fn touch(&mut self, touch: Touch) {
        self.is_dirty = true;
        self.end_naming(true);
        match touch {
            Touch::Piece(layer, at) => {
                self.leave_menus(layer);
                let Some(popup) = self.menus.get_mut(layer - 1) else {
                    return;
                };
                if popup.pieces.get(at).is_some_and(Piece::is_open) {
                    popup.at = Some(at);
                    self.stale[layer - 1] = true;
                    self.take_piece();
                }
            }
            Touch::Press(super::Spot::Panel(at)) => {
                let panel = self.panel.as_mut();
                if let Some(answer) = panel.and_then(|panel| panel.take(at)) {
                    self.answer(answer);
                } else {
                    self.point_at(touch);
                }
            }
            // What is behind a message box waits for its answer.
            Touch::Press(_) if self.panel.is_some() => {}
            Touch::Press(super::Spot::Field | super::Spot::Page) => self.point_at(touch),
            Touch::Press(super::Spot::Star) => self.star(),
            Touch::Press(super::Spot::Update) => self.run(Command::Update),
            Touch::Press(super::Spot::Plus) => self.tab(Tabbing::New),
            Touch::Press(super::Spot::Hint(at)) => self.take_hint(at),
            Touch::Press(super::Spot::Row(at)) => {
                self.point_at(touch);
                if self.choice.now.items.only() == Some(at) {
                    self.act(Action::Open);
                }
            }
            Touch::Press(spot) => {
                self.close_menus();
                self.has_menu_keys = true;
                self.press_left(spot);
                (self.pressed, self.click) = (super::Spot::Nothing, None);
            }
        }
    }

    /// Takes the keyboard there, without activating.
    pub fn point_at(&mut self, touch: Touch) {
        if let Some(panel) = &mut self.panel {
            if let Touch::Press(super::Spot::Panel(at)) = touch {
                panel.point(at);
                (self.typed, self.is_dirty) = (Instant::now(), true);
            }
            return;
        }
        self.end_naming(true);
        self.is_dirty = true;
        match touch {
            Touch::Press(super::Spot::Field) => {
                self.close_menus();
                (self.focus, self.title_at) = (Focus::Field, None);
                self.typed = Instant::now();
            }
            Touch::Press(super::Spot::Page) if self.pane.page.is_some() => {
                self.close_menus();
                (self.focus, self.title_at) = (Focus::Pane, None);
                self.typed = Instant::now();
            }
            Touch::Press(super::Spot::Row(at)) if at < self.view.total => {
                self.close_menus();
                (self.focus, self.title_at) = (Focus::List, None);
                self.choice.only_at(at);
                self.reveal(at);
                self.settle();
            }
            Touch::Piece(layer, at) => {
                self.leave_menus(layer);
                if let Some(popup) = self.menus.get_mut(layer - 1) {
                    popup.at = Some(at);
                    self.stale[layer - 1] = true;
                }
            }
            _ => {}
        }
    }

    /// Where a piece of the field is, at 100%.
    pub fn text_area(&self, range: std::ops::Range<usize>) -> Area {
        if self.read_page().is_some() && !self.is_in_form() {
            return self.real(self.page_area(range));
        }
        let (pen, typed, _) = self.pen();
        let [from, to] = [range.start, range.end].map(|at| self.caret(pen.real_at(at)) as i32);
        self.real(Area::new(from, typed.y, to - from, typed.h))
    }

    /// Writes into the field in place of a piece, counting in bytes.
    pub fn put_text(&mut self, range: std::ops::Range<usize>, text: &str) {
        // The pane's one is read only.
        if self.read_page().is_some() && !self.is_in_form() {
            return;
        }
        if self.naming.is_none() && !self.is_in_form() {
            self.focus = Focus::Field;
        }
        let pen = self.pen_mut();
        let [from, to] = [range.start, range.end].map(|at| pen.real_at(at));
        pen.go(from, false);
        pen.go(to, true);
        pen.put(text);
        self.wrote();
    }

    /// Selects a piece of the field, or only moves the caret.
    pub fn mark_text(&mut self, range: std::ops::Range<usize>) {
        if self.read_page().is_some() && !self.is_in_form() {
            return self.mark_page(range);
        }
        let pen = self.pen_mut();
        let [from, to] = [range.start, range.end].map(|at| pen.real_at(at));
        pen.go(from, false);
        pen.go(to, true);
        self.wrote();
    }
}
