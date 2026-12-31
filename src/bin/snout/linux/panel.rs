//! Help, About and the notices, which open on top of the list. On Windows each one is a window, and here they are drawn in ours, which this way does not depend on how each desktop arranges small windows.

mod options;

use super::brush::{Brush, Ink, Lean, Touch};
use super::canvas::Area;
use super::carry::{Clash, Job};
use super::field::Field;
use super::form::{Form, Item, List, Part, Purpose, State};
use super::letters::{Letters, Style, letter};
use super::menu::{Action, Command};
use super::popup::px;
use super::signs;
use super::view::draw_typed;
use snout::design::*;
use snout::palette::Palette;
use snout::protocol::Row;
use snout::text::{Lesson, Text, text};
use snout::update::Version;

/// What always stays at the bottom: the buttons and the space around them.
const FOOT: i32 = BUTTON + LARGE + EDGE;
/// What is left of the help for the two columns.
const HELP_ROOM: i32 = HELP_WIDE - EDGE * 2;

/// What to do when the user presses something.
#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    Close,
    /// Writes this into the search field.
    Search(String),
    Go(Action, Vec<Row>),
    /// Is left with no shortcut to open Snout.
    Unbind,
    /// Copies or moves, with what to do about repeated names already decided.
    Carry(Job),
    /// The main button of a screen where something is typed, one of its checkboxes and the buttons of the list.
    Give,
    Toggle(usize),
    Pick,
    Add,
    Drop,
    /// Leaves a command without a shortcut, and gives it or all of them back the default ones. The last one says whether the user has already confirmed.
    Unset,
    Restore,
    RestoreAll(bool),
    /// Moves the chosen line up or down, and asks which folder to put its favorite in.
    Shift(bool),
    File,
    /// Reads all the disks again.
    Again,
    /// Opens in the browser the search that the browser does.
    Browse,
    /// Opens in the browser the page of the new version, and stops telling about it.
    Versions,
    PassUpdate,
    /// Shows another part of the Options, or opens the screen that does this on top of it.
    Section(usize),
    Open(Command),
}

/// How many lines a list shows, and with how many it is still usable in a short window.
const LISTED: i32 = 8;
const LISTED_LEAST: i32 = 3;
/// In the lists that exist to be gone through, and not to check what is going to change.
const LISTED_LONG: i32 = 12;
/// With less than this for the name and the folder, the date leaves the line. The list is already in date order.
const MIDDLE_LEAST: i32 = 320;

enum What {
    /// A notice, with the buttons from right to left starting with the main one.
    Words {
        title: String,
        body: String,
        buttons: Vec<(String, Answer)>,
    },
    /// The shortcut that saves a favorite, if there is one.
    Help(Option<String>),
    /// The shortcut that opens Snout, and what is known about it.
    Key {
        shown: String,
        notes: String,
        has_one: bool,
    },
    Form(Box<Form>),
}

/// A text already in its place, counting from the corner of the panel.
struct Line {
    text: String,
    area: Area,
    size: (i32, i32),
    style: Style,
    is_muted: bool,
}

/// What there is at a place where the keyboard stops.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    Example,
    Button,
    Input(usize),
    Check(usize),
    List,
    /// The field that receives a shortcut.
    Catch,
    /// A part of the Options, and one of the radio buttons of a choice.
    Section(usize),
    Radio(usize),
}

/// What can be pressed.
struct Spot {
    kind: Place,
    label: String,
    area: Area,
    answer: Answer,
    /// What an example finds, beside it.
    meaning: Option<(String, Area)>,
    /// Always stays at the bottom, even with the rest scrolling.
    is_foot: bool,
    is_off: bool,
}

/// The same, for whoever listens to the window.
pub struct Shown<'a> {
    pub kind: Place,
    pub label: &'a str,
    pub meaning: &'a str,
    pub area: Area,
    pub is_off: bool,
}

pub struct Panel {
    what: What,
    /// Where it is in the window.
    pub area: Area,
    lines: Vec<Line>,
    spots: Vec<Spot>,
    badge: Option<Area>,
    /// The field that shows the shortcut.
    field: Option<Area>,
    /// Where it says what is wrong with what is written.
    news: Option<Area>,
    /// What the keyboard is pointing at, and whether it was what pointed.
    at: usize,
    has_keys: bool,
    top: i32,
    /// What stays fixed at the top, with the rest scrolling.
    head: i32,
    /// The height of what scrolls and the room there is for it.
    whole: i32,
    room: i32,
    zoom: u32,
}

/// An example line that works here, with the slash used here. What depends on a disk letter is left out.
fn example(line: &str) -> Option<String> {
    (!line.contains("c:")).then(|| line.replace('\\', "/"))
}

/// The keyboard outline on a checkbox or a radio button. It goes around the text too, because amber touching amber cannot be seen.
fn focus(b: &mut Brush, area: Area) {
    let (aside, color) = (b.px(TIGHT), b.p.accent);
    let around = Area::new(area.x - aside, area.y, area.w + aside, area.h);
    b.outline(around, ROUND_SMALL, THICK, color);
}

type Example = (String, &'static str);

/// The groups of examples that apply on this system.
fn lessons(t: &Text) -> Vec<(&'static str, Vec<Example>)> {
    let of = |lesson: &Lesson| {
        let examples = lesson.examples.iter();
        let examples = examples.filter_map(|(line, what)| Some((example(line)?, *what)));
        (lesson.title, examples.collect())
    };
    t.lessons.iter().map(of).collect()
}

impl Panel {
    fn new(what: What) -> Self {
        Self {
            what,
            area: Area::default(),
            lines: Vec::new(),
            spots: Vec::new(),
            badge: None,
            field: None,
            news: None,
            at: 0,
            has_keys: false,
            top: 0,
            head: 0,
            whole: 0,
            room: 0,
            zoom: 120,
        }
    }

    pub fn help(star: Option<String>) -> Self {
        Self::new(What::Help(star))
    }

    pub fn tell(title: &str, body: &str) -> Self {
        Self::new(What::Words {
            title: title.to_owned(),
            body: body.to_owned(),
            buttons: vec![(text().close.to_owned(), Answer::Close)],
        })
    }

    /// `shown` is the shortcut, or nothing if there is none.
    pub fn key(shown: Option<String>, notes: String) -> Self {
        Self::new(What::Key {
            has_one: shown.is_some(),
            shown: shown.unwrap_or_else(|| text().key_none.to_owned()),
            notes,
        })
    }

    pub fn is_key(&self) -> bool {
        matches!(self.what, What::Key { .. })
    }

    pub fn form(form: Form) -> Self {
        Self::new(What::Form(Box::new(form)))
    }

    pub fn as_form(&self) -> Option<&Form> {
        match &self.what {
            What::Form(form) => Some(form),
            _ => None,
        }
    }

    pub fn into_form(self) -> Option<Form> {
        match self.what {
            What::Form(form) => Some(*form),
            _ => None,
        }
    }

    /// Takes the keyboard to the first field or, with none, to the list.
    pub fn point_first(&mut self) {
        let find = |is_it: fn(&Place) -> bool| self.spots.iter().position(|spot| is_it(&spot.kind));
        let first = find(|kind| matches!(kind, Place::Input(_)));
        let first = first.or_else(|| find(|kind| *kind == Place::List));
        self.at = first.unwrap_or(self.at);
    }

    pub fn as_form_mut(&mut self) -> Option<&mut Form> {
        match &mut self.what {
            What::Form(form) => Some(form),
            _ => None,
        }
    }

    /// What to do with those that already exist at the destination. The one that loses nothing is the main one.
    pub fn clash([title, body]: [String; 2], job: &Job) -> Self {
        let t = text();
        let with = |clash| {
            Answer::Carry(Job {
                clash,
                ..job.clone()
            })
        };
        Self::new(What::Words {
            title,
            body,
            buttons: vec![
                (t.clash_both.to_owned(), with(Clash::Both)),
                (t.clash_replace.to_owned(), with(Clash::Replace)),
                (t.cancel.to_owned(), Answer::Close),
            ],
        })
    }

    pub fn about() -> Self {
        let body = text().about_body.replace('*', env!("CARGO_PKG_VERSION"));
        Self::tell("Snout", &body)
    }

    /// The new version. Installing it is up to the system the package came from.
    pub fn update(version: Version) -> Self {
        let t = text();
        let this = Version::this().to_string();
        Self::new(What::Words {
            title: format!("Snout {version}"),
            body: t.update_body.replace('#', &this),
            buttons: vec![
                (t.update_page.to_owned(), Answer::Versions),
                (t.not_now.to_owned(), Answer::PassUpdate),
            ],
        })
    }

    /// The page still works when only Snout cannot get there, as behind some company networks.
    pub fn no_update() -> Self {
        let t = text();
        Self::new(What::Words {
            title: t.update_lost.to_owned(),
            body: t.update_lost_body.to_owned(),
            buttons: vec![
                (t.update_page.to_owned(), Answer::Versions),
                (t.close.to_owned(), Answer::Close),
            ],
        })
    }

    pub fn ask(words: [String; 3], action: Action, rows: Vec<Row>) -> Self {
        Self::question(
            words.each_ref().map(|word| &word[..]),
            Answer::Go(action, rows),
        )
    }

    /// The title, the text and the button that does what is being asked.
    pub fn question([title, body, go]: [&str; 3], answer: Answer) -> Self {
        Self::new(What::Words {
            title: title.to_owned(),
            body: body.to_owned(),
            buttons: vec![
                (go.to_owned(), answer),
                (text().cancel.to_owned(), Answer::Close),
            ],
        })
    }

    /// Puts each thing in its place, for a window of this size in pixels.
    pub fn lay(&mut self, (wide, high): (i32, i32), letters: &mut Letters, zoom: u32) {
        (self.lines, self.spots) = Default::default();
        (self.badge, self.field, self.news) = (None, None, None);
        self.head = 0;
        let s = |value: i32| px(zoom, value);
        let most = wide - s(MARGIN) * 2;
        let wide_wanted = match &self.what {
            What::Help(_) => HELP_WIDE,
            What::Form(form) => form.wide,
            What::Words { .. } | What::Key { .. } => PANEL_SIZE.0,
        };
        self.area.w = s(wide_wanted).min(most);
        let same = |tall: i32| (tall, tall);
        let (tall, whole) = match self.what {
            What::Help(_) => same(self.lay_help(letters, zoom)),
            What::Words { .. } => same(self.lay_words(letters, zoom)),
            What::Key { .. } => same(self.lay_key(letters, zoom)),
            What::Form(_) if self.is_options() => self.lay_options(letters, zoom),
            What::Form(_) => same(self.lay_form(high - s(MARGIN) * 2, letters, zoom)),
        };
        let foot = s(FOOT);
        self.whole = whole;
        self.area.h = (tall + foot).min(high - s(MARGIN) * 2);
        self.room = self.area.h - foot;
        self.area.x = (wide - self.area.w) / 2;
        self.area.y = (high - self.area.h) / 2;
        for spot in self.spots.iter_mut().filter(|spot| spot.is_foot) {
            spot.area.y = self.area.h - s(EDGE) - s(BUTTON);
        }
        self.roll(0);
        self.zoom = zoom;
        self.at = self.at.min(self.spots.len().saturating_sub(1));
    }

    fn put(&mut self, text: String, area: Area, size: (i32, i32), style: Style, is_muted: bool) {
        self.lines.push(Line {
            text,
            area,
            size,
            style,
            is_muted,
        });
    }

    /// The bottom buttons, with the main one at the right end.
    fn put_buttons(&mut self, all: Vec<(String, Answer)>, letters: &mut Letters, zoom: u32) {
        let s = |value: i32| px(zoom, value);
        let mut right = self.area.w - s(EDGE);
        for (label, answer) in all {
            let run = letters.measure(&label, letter(zoom, SCREEN_TEXT));
            let wide = s(BUTTON_WIDTH).max(run.wide().ceil() as i32 + s(MARGIN) * 2);
            right -= wide;
            let is_off = self.as_form().is_some_and(|form| form.is_off(&answer));
            self.spots.push(Spot {
                kind: Place::Button,
                label,
                area: Area::new(right, 0, wide, s(BUTTON)),
                answer,
                meaning: None,
                is_foot: true,
                is_off,
            });
            right -= s(SMALL);
        }
    }

    fn lay_words(&mut self, letters: &mut Letters, zoom: u32) -> i32 {
        let s = |value: i32| px(zoom, value);
        let What::Words {
            title,
            body,
            buttons,
        } = &self.what
        else {
            return 0;
        };
        let (title, body, buttons) = (title.clone(), body.clone(), buttons.clone());
        self.badge = Some(Area::new(s(EDGE), s(EDGE), s(BADGE), s(BADGE)));
        let left = s(EDGE + BADGE + LARGE);
        let wide = self.area.w - left - s(EDGE);
        let mut y = s(EDGE);
        let area = Area::new(left, y, wide, s(HEAD));
        self.put(title, area, HEAD_TEXT, Style::Strong, false);
        y += s(HEAD + SMALL);
        for line in letters.wrap(&body, letter(zoom, SCREEN_TEXT), wide as f32) {
            let area = Area::new(left, y, wide, s(LINE));
            self.put(line, area, SCREEN_TEXT, Style::Plain, false);
            y += s(LINE);
        }
        self.put_buttons(buttons, letters, zoom);
        y.max(s(EDGE + BADGE)) + s(SMALL)
    }

    fn lay_key(&mut self, letters: &mut Letters, zoom: u32) -> i32 {
        let t = text();
        let s = |value: i32| px(zoom, value);
        let What::Key {
            shown,
            notes,
            has_one,
        } = &self.what
        else {
            return 0;
        };
        let (shown, notes, has_one) = (shown.clone(), notes.clone(), *has_one);
        let (left, wide) = (s(EDGE), self.area.w - s(EDGE) * 2);
        let mut y = s(EDGE);
        let title = Area::new(left, y, wide, s(HEAD));
        self.put(
            t.key_title.to_owned(),
            title,
            HEAD_TEXT,
            Style::Strong,
            false,
        );
        y += s(HEAD + SMALL);
        let field = Area::new(left, y, wide, s(FIELD));
        self.field = Some(field);
        let inside = Area::new(left + s(MARGIN), y, wide - s(MARGIN) * 2, s(FIELD));
        self.put(shown, inside, SCREEN_TEXT, Style::Plain, !has_one);
        y += s(FIELD + SMALL);
        for line in letters.wrap(&notes, letter(zoom, SCREEN_TEXT), wide as f32) {
            let area = Area::new(left, y, wide, s(LINE));
            self.put(line, area, SCREEN_TEXT, Style::Plain, true);
            y += s(LINE);
        }
        let mut buttons = vec![(t.close.to_owned(), Answer::Close)];
        buttons.extend(has_one.then(|| (t.key_none.to_owned(), Answer::Unbind)));
        self.put_buttons(buttons, letters, zoom);
        y + s(SMALL)
    }

    /// A part that is not a bottom button.
    fn put_spot(&mut self, kind: Place, label: &str, area: Area, answer: Answer) {
        self.spots.push(Spot {
            kind,
            label: label.to_owned(),
            area,
            answer,
            meaning: None,
            is_foot: false,
            is_off: false,
        });
    }

    fn lay_form(&mut self, most: i32, letters: &mut Letters, zoom: u32) -> i32 {
        let s = |value: i32| px(zoom, value);
        let What::Form(mut form) = std::mem::replace(&mut self.what, What::Help(None)) else {
            return 0;
        };
        let (left, wide) = (s(EDGE), self.area.w - s(EDGE) * 2);
        let mut y = s(EDGE);
        let head = Area::new(left, y, wide, s(HEAD));
        self.put(form.title.clone(), head, HEAD_TEXT, Style::Strong, false);
        y += s(HEAD + SMALL);
        let size = letter(zoom, SCREEN_TEXT);
        // The list gets what is left of the window, and only below its minimum does the whole screen start to scroll.
        let (mut listed, mut aside) = (None, 0);
        for part in &form.parts {
            match part {
                Part::Line(line) | Part::Note(line) => {
                    for line in letters.wrap(line, size, wide as f32) {
                        let area = Area::new(left, y, wide, s(LINE));
                        let is_muted = matches!(part, Part::Note(_));
                        self.put(line, area, SCREEN_TEXT, Style::Plain, is_muted);
                        y += s(LINE);
                    }
                    y += s(SMALL);
                }
                Part::Input(at) => {
                    self.lay_input(&form, *at, Area::new(left, y, wide, 0), letters, zoom);
                    y += s(TITLE + BUTTON + SMALL);
                }
                Part::Pair(one, two) => {
                    let half = (wide - s(MARGIN)) / 2;
                    let beside = left + wide - half;
                    let mut fits = |at: usize| {
                        let run = letters.measure_as(form.inputs[at].title, size, Style::Strong);
                        run.wide() <= half as f32
                    };
                    // With a narrow window or another font, one goes below the other.
                    if !(fits(*one) && fits(*two)) {
                        for at in [*one, *two] {
                            self.lay_input(&form, at, Area::new(left, y, wide, 0), letters, zoom);
                            y += s(TITLE + BUTTON + SMALL);
                        }
                        continue;
                    }
                    self.lay_input(&form, *one, Area::new(left, y, half, 0), letters, zoom);
                    self.lay_input(&form, *two, Area::new(beside, y, half, 0), letters, zoom);
                    y += s(TITLE + BUTTON + SMALL);
                }
                Part::Check(at) => {
                    let area = Area::new(left, y, wide, s(ROW));
                    self.lay_check(&form, *at, area, letters, zoom);
                    y += s(ROW);
                }
                Part::Checks(one, two) => {
                    let half = (wide - s(MARGIN)) / 2;
                    let mut x = left;
                    for (at, is_last) in [(*one, false), (*two, true)] {
                        let area = Area::new(x, y, wide, s(ROW));
                        let mine = self.lay_check(&form, at, area, letters, zoom);
                        if mine <= half && !is_last {
                            x = left + wide - half;
                        } else {
                            (x, y) = (left, y + s(ROW));
                        }
                    }
                }
                Part::List => {
                    y += s(TIGHT);
                    listed = Some((self.spots.len(), y));
                    let area = Area::new(left, y, wide, 0);
                    self.put_spot(Place::List, "", area, Answer::Give);
                    aside = self.lay_beside(&form, Area::new(left, y, wide, 0), letters, zoom);
                    y += s(SMALL);
                }
                Part::Catch => {
                    self.lay_catch(&form, Area::new(left, y, wide, 0), letters, zoom);
                    y += s(TITLE + BUTTON + TIGHT);
                }
                Part::News => {
                    self.news = Some(Area::new(left, y, wide, s(LINE)));
                    y += s(LINE);
                }
            }
        }
        if let Some((at, below)) = listed {
            let spare = (most - s(FOOT) - y - s(SMALL)) / s(ROW);
            let is_long = matches!(form.purpose, Purpose::Latest { .. } | Purpose::Columns(_));
            let most = if is_long { LISTED_LONG } else { LISTED };
            // The buttons beside it do not go past it.
            let least = (aside - s(TIGHT) * 2 + s(ROW) - 1) / s(ROW);
            let rows = spare.clamp(LISTED_LEAST.max(least), most);
            let high = rows * s(ROW) + s(TIGHT) * 2;
            self.spots[at].area.h = high;
            form.list.room = rows as usize;
            form.list.roll(0);
            for area in self.lines.iter_mut().map(|line| &mut line.area) {
                area.y += if area.y > below { high } else { 0 };
            }
            let next = at + 1 + form.list.beside.len();
            for area in self.spots[next..].iter_mut().map(|spot| &mut spot.area) {
                area.y += high;
            }
            if let Some(news) = self.news.as_mut().filter(|news| news.y > below) {
                news.y += high;
            }
            y += high;
        }
        let buttons = form.buttons.clone();
        self.what = What::Form(form);
        self.put_buttons(buttons, letters, zoom);
        y + s(SMALL)
    }

    /// The buttons beside the list, which gives them its right side. Returns the height of all of them.
    fn lay_beside(&mut self, form: &Form, place: Area, letters: &mut Letters, zoom: u32) -> i32 {
        let s = |value: i32| px(zoom, value);
        let all = &form.list.beside;
        if all.is_empty() {
            return 0;
        }
        let mine = |(label, _): &(&str, Answer)| {
            let run = letters.measure(label, letter(zoom, SCREEN_TEXT));
            run.wide().ceil() as i32 + s(LARGE)
        };
        let mine = all.iter().map(mine).fold(s(BUTTON_WIDTH), i32::max);
        if let Some(list) = self.spots.last_mut() {
            list.area.w -= mine + s(SMALL);
        }
        let mut y = place.y;
        for (label, answer) in all {
            let area = Area::new(place.right() - mine, y, mine, s(BUTTON));
            self.put_spot(Place::Button, label, area, answer.clone());
            if let Some(spot) = self.spots.last_mut() {
                spot.is_off = form.is_off(answer);
            }
            y += s(BUTTON + SMALL);
        }
        y - s(SMALL) - place.y
    }

    /// A checkbox takes up only its text, not the whole line. Returns how much it asks for.
    fn lay_check(
        &mut self,
        form: &Form,
        at: usize,
        place: Area,
        letters: &mut Letters,
        zoom: u32,
    ) -> i32 {
        let label = &form.checks[at].label;
        let run = letters.measure(label, letter(zoom, SCREEN_TEXT));
        let mine = px(zoom, BOX + SMALL) + run.wide().ceil() as i32 + px(zoom, TIGHT);
        let area = Area {
            w: mine.min(place.w),
            ..place
        };
        self.put_spot(Place::Check(at), label, area, Answer::Toggle(at));
        if let (Some(check), Some(spot)) = (form.checks.get(at), self.spots.last_mut()) {
            spot.is_off = check.is_off;
        }
        mine
    }

    fn lay_input(&mut self, form: &Form, at: usize, place: Area, letters: &mut Letters, zoom: u32) {
        let s = |value: i32| px(zoom, value);
        let input = &form.inputs[at];
        let title = Area::new(place.x, place.y, place.w, s(TITLE));
        let label = input.title.to_owned();
        self.put(label, title, SCREEN_TEXT, Style::Strong, false);
        let y = place.y + s(TITLE);
        let mut wide = place.w;
        let side = input.side.as_ref().map(|(label, answer)| {
            let run = letters.measure(label, letter(zoom, SCREEN_TEXT));
            let mine = run.wide().ceil() as i32 + s(MARGIN) * 2;
            wide -= mine + s(SMALL);
            (label, answer, mine)
        });
        let wide = input.wide.map_or(wide, |most| wide.min(s(most)));
        let area = Area::new(place.x, y, wide, s(BUTTON));
        self.put_spot(Place::Input(at), input.title, area, Answer::Give);
        if let (Purpose::Organize(shown), Some(spot)) = (&form.purpose, self.spots.last_mut()) {
            spot.is_off = shown.is_empty();
        }
        if let Some((label, answer, mine)) = side {
            let area = Area::new(place.x + place.w - mine, y, mine, s(BUTTON));
            self.put_spot(Place::Button, label, area, answer.clone());
        }
    }

    /// The name of the command, its shortcut and the buttons that remove it and bring it back.
    fn lay_catch(&mut self, form: &Form, place: Area, letters: &mut Letters, zoom: u32) {
        let s = |value: i32| px(zoom, value);
        let Purpose::Shortcuts(board) = &form.purpose else {
            return;
        };
        let title = Area::new(place.x, place.y, place.w, s(TITLE));
        self.put(
            board.title.clone(),
            title,
            SCREEN_TEXT,
            Style::Strong,
            false,
        );
        let (t, y) = (text(), place.y + s(TITLE));
        let sides = [(t.take, Answer::Unset), (t.restore, Answer::Restore)];
        let sides = sides.map(|(label, answer)| {
            let run = letters.measure(label, letter(zoom, SCREEN_TEXT));
            (label, answer, run.wide().ceil() as i32 + s(MARGIN) * 2)
        });
        let taken: i32 = sides.iter().map(|side| side.2 + s(SMALL)).sum();
        let area = Area::new(place.x, y, place.w - taken, s(BUTTON));
        self.put_spot(Place::Catch, &board.title, area, Answer::Give);
        let mut x = area.right() + s(SMALL);
        for (label, answer, mine) in sides {
            let is_off = form.is_off(&answer);
            self.put_spot(
                Place::Button,
                label,
                Area::new(x, y, mine, s(BUTTON)),
                answer,
            );
            if let Some(spot) = self.spots.last_mut() {
                spot.is_off = is_off;
            }
            x += mine + s(SMALL);
        }
    }

    fn lay_help(&mut self, letters: &mut Letters, zoom: u32) -> i32 {
        let t = text();
        let s = |value: i32| px(zoom, value);
        let (left, room) = (s(EDGE), self.area.w - s(EDGE) * 2);
        let mut y = s(EDGE);
        let area = Area::new(left, y, room, s(HEAD));
        self.put(
            t.help_title.to_owned(),
            area,
            HEAD_TEXT,
            Style::Strong,
            false,
        );
        y += s(HEAD + SMALL);
        let mut groups = lessons(t);
        let last = groups.pop();
        // In a narrow window the two columns become one.
        let is_double = room >= s(HELP_ROOM);
        let wide = if is_double {
            (room - s(EDGE)) / 2
        } else {
            room
        };
        let mut ends = [y; 2];
        for (at, group) in groups.into_iter().enumerate() {
            let side = usize::from(is_double && at >= 2);
            let x = left + side as i32 * (wide + s(EDGE));
            ends[side] = self.lay_group(group, Area::new(x, ends[side], wide, 0), zoom);
        }
        y = ends[0].max(ends[1]);
        if let Some((title, examples)) = last {
            y = self.lay_group((title, Vec::new()), Area::new(left, y, room, 0), zoom);
            y -= s(LARGE);
            // Here the example is long, and what it finds comes after its end.
            for (line, what) in examples {
                let run = letters.measure(&line, letter(zoom, LIST_TEXT));
                let mine = (run.wide().ceil() as i32 + s(SMALL) * 2).min(room);
                let spare = room - mine - s(MARGIN);
                let fits = letters.measure(what, letter(zoom, LIST_TEXT)).wide() <= spare as f32;
                let area = Area::new(left, y, mine, s(ROW));
                let meaning = if fits {
                    Area::new(left + mine + s(MARGIN), y, spare, s(ROW))
                } else {
                    y += s(ROW);
                    Area::new(left, y, room, s(ROW))
                };
                self.put_example(line, what, area, meaning);
                y += s(ROW + TIGHT);
            }
            y += s(SMALL);
        }
        let keys = match &self.what {
            What::Help(Some(key)) => t.help_keys.replace('*', key),
            _ => t.help_keys_bare.to_owned(),
        };
        for note in t.help_notes.iter().copied().chain([keys.as_str()]) {
            for line in letters.wrap(note, letter(zoom, SCREEN_TEXT), room as f32) {
                let area = Area::new(left, y, room, s(LINE));
                self.put(line, area, SCREEN_TEXT, Style::Plain, true);
                y += s(LINE);
            }
        }
        self.put_buttons(vec![(t.close.to_owned(), Answer::Close)], letters, zoom);
        // The main one is the first the keyboard points at.
        self.spots.rotate_right(1);
        y + s(SMALL)
    }

    /// A group of examples in a column. Returns where it ends, including the space to the next one.
    fn lay_group(&mut self, (title, examples): (&str, Vec<Example>), at: Area, zoom: u32) -> i32 {
        let s = |value: i32| px(zoom, value);
        let mut y = at.y;
        let area = Area::new(at.x, y, at.w, s(TITLE));
        self.put(title.to_owned(), area, SCREEN_TEXT, Style::Strong, false);
        y += s(TITLE + TIGHT);
        let mine = s(EXAMPLE_WIDE).min(at.w / 2);
        for (line, what) in examples {
            let beside = at.x + mine + s(MARGIN);
            let meaning = Area::new(beside, y, at.x + at.w - beside, s(ROW));
            self.put_example(line, what, Area::new(at.x, y, mine, s(ROW)), meaning);
            y += s(ROW + TIGHT);
        }
        y + s(MARGIN)
    }

    fn put_example(&mut self, line: String, what: &str, area: Area, meaning: Area) {
        self.spots.push(Spot {
            kind: Place::Example,
            answer: Answer::Search(line.clone()),
            label: line,
            area,
            meaning: Some((what.to_owned(), meaning)),
            is_foot: false,
            is_off: false,
        });
    }

    pub fn roll(&mut self, by: i32) {
        self.top = (self.top + by).clamp(0, (self.whole - self.room).max(0));
    }

    fn place(&self, spot: &Spot) -> Area {
        let is_still = spot.is_foot || matches!(spot.kind, Place::Section(_));
        let rolled = if is_still { 0 } else { self.top };
        let area = spot.area;
        Area::new(
            self.area.x + area.x,
            self.area.y + area.y - rolled,
            area.w,
            area.h,
        )
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<usize> {
        let room = (self.area.y + self.head) as f32..(self.area.y + self.room) as f32;
        let is_in_room = room.contains(&y);
        self.spots.iter().position(|spot| {
            let area = self.place(spot);
            area.has(x, y) && (spot.is_foot || is_in_room) && !spot.is_off
        })
    }

    /// What this place does, or nothing if it is disabled.
    pub fn answer(&self, at: usize) -> Option<Answer> {
        let spot = self.spots.get(at).filter(|spot| !spot.is_off)?;
        Some(spot.answer.clone())
    }

    /// The same, for the mouse, which in a field or in the list only points.
    pub fn take(&mut self, at: usize) -> Option<Answer> {
        match self.kind(at)? {
            Place::Input(_) | Place::List | Place::Catch => None,
            Place::Check(_) | Place::Section(_) | Place::Radio(_) => {
                self.at = at;
                self.answer(at)
            }
            Place::Example | Place::Button => self.answer(at),
        }
    }

    pub fn kind(&self, at: usize) -> Option<Place> {
        self.spots.get(at).map(|spot| spot.kind)
    }

    pub fn find(&self, kind: Place) -> Option<usize> {
        self.spots.iter().position(|spot| spot.kind == kind)
    }

    /// Whether this field is that of a password.
    pub fn is_secret(&self, at: usize) -> bool {
        let input = self.as_form().and_then(|form| form.inputs.get(at));
        input.is_some_and(|input| input.field.is_secret)
    }

    /// Whether the keyboard was left on a place that became disabled.
    pub fn is_lost(&self) -> bool {
        self.spots.get(self.at).is_some_and(|spot| spot.is_off)
    }

    /// Takes the keyboard to this place.
    pub fn point(&mut self, at: usize) {
        self.at = at;
    }

    /// The field the keyboard is in, with the place of its text in the window.
    pub fn pen(&self) -> Option<(&Field, Area)> {
        let spot = self.spots.get(self.at)?;
        let Place::Input(input) = spot.kind else {
            return None;
        };
        let field = &self.as_form()?.inputs.get(input)?.field;
        Some((field, self.typed(spot)))
    }

    pub fn pen_mut(&mut self) -> Option<&mut Field> {
        let Place::Input(input) = self.kind(self.at)? else {
            return None;
        };
        Some(&mut self.as_form_mut()?.inputs.get_mut(input)?.field)
    }

    fn typed(&self, spot: &Spot) -> Area {
        let (area, aside) = (self.place(spot), px(self.zoom, MARGIN));
        Area::new(area.x + aside, area.y, area.w - aside * 2, area.h)
    }

    /// Where the list is, and its line at this height of the window.
    fn listed(&self) -> Option<Area> {
        let spot = self.spots.iter().find(|spot| spot.kind == Place::List)?;
        Some(self.place(spot))
    }

    pub fn line_at(&self, y: f32) -> Option<usize> {
        let (area, list) = (self.listed()?, &self.as_form()?.list);
        let y = y as i32 - area.y - px(self.zoom, TIGHT);
        let at = usize::try_from(y.div_euclid(px(self.zoom, ROW))).ok()?;
        Some(list.top + at).filter(|to| at < list.room && *to < list.items.len())
    }

    /// Where each line of the list is in the window.
    pub fn list_lines(&self) -> Vec<(usize, Area)> {
        let (Some(area), Some(form)) = (self.listed(), self.as_form()) else {
            return Vec::new();
        };
        let (list, high) = (&form.list, px(self.zoom, ROW));
        let inside = area.inset(px(self.zoom, TIGHT));
        let shown = list.top..(list.top + list.room).min(list.items.len());
        let place = |at: usize| {
            let y = inside.y + (at - list.top) as i32 * high;
            (at, Area::new(inside.x, y, inside.w, high))
        };
        shown.map(place).collect()
    }

    /// The mouse wheel, which scrolls the list if it is over it.
    pub fn wheel(&mut self, (x, y): (f32, f32), by: i32) {
        let is_on = self.listed().is_some_and(|area| area.has(x, y));
        let row = px(self.zoom, ROW);
        match self.as_form_mut().filter(|_| is_on) {
            Some(form) => {
                let lines = by / row;
                form.list
                    .roll(if lines == 0 { by.signum() } else { lines } as isize);
            }
            None => self.roll(by),
        }
    }

    /// The title and the text, for whoever listens to the window.
    pub fn words(&self) -> (&str, &str) {
        match &self.what {
            What::Words { title, body, .. } => (title, body),
            What::Help(_) => (text().help_title, ""),
            What::Key { notes, .. } => (text().key_title, notes),
            What::Form(form) => (&form.title, &form.news.0),
        }
    }

    /// The shortcut that is in the field.
    pub fn combo(&self) -> Option<(&str, Area)> {
        match (&self.what, self.field) {
            (What::Key { shown, .. }, Some(field)) => Some((shown, self.moved(field))),
            _ => None,
        }
    }

    fn moved(&self, area: Area) -> Area {
        Area {
            x: self.area.x + area.x,
            y: self.area.y + area.y - self.top,
            ..area
        }
    }

    /// What can be pressed, what each one finds and where it is.
    pub fn buttons(&self) -> impl Iterator<Item = Shown<'_>> {
        self.spots.iter().map(|spot| Shown {
            kind: spot.kind,
            label: &spot.label,
            meaning: spot.meaning.as_ref().map_or("", |(what, _)| what),
            area: self.place(spot),
            is_off: spot.is_off,
        })
    }

    pub fn pointed(&self) -> usize {
        self.at
    }

    /// Whether the keyboard was what pointed.
    pub fn has_keys(&self) -> bool {
        self.has_keys
    }

    /// What the keyboard is pointing at.
    pub fn chosen(&self) -> Option<Answer> {
        self.answer(self.at)
    }

    /// Goes to the next or the previous one, wrapping around, and scrolls until it shows.
    pub fn step(&mut self, is_down: bool) {
        let count = self.spots.len().max(1);
        for _ in 0..count {
            self.at = if is_down {
                (self.at + 1) % count
            } else {
                (self.at + count - 1) % count
            };
            let is_off = self.spots.get(self.at).is_some_and(|spot| spot.is_off);
            if !is_off && !self.is_passed(self.at) {
                break;
            }
        }
        // Whoever gets to a field with the keyboard finds it selected, ready to be replaced.
        if let Some(field) = self.pen_mut() {
            field.mark_all();
        }
        self.follow();
    }

    /// Takes the keyboard to the list, or to another place of which there is only one.
    pub fn point_to(&mut self, kind: Place) {
        self.at = self.find(kind).unwrap_or(self.at);
        self.follow();
    }

    /// The keyboard was what pointed, and the place has to show.
    fn follow(&mut self) {
        self.has_keys = true;
        if let Some(spot) = self.spots.get(self.at).filter(|spot| !spot.is_foot) {
            if matches!(spot.kind, Place::Section(_)) {
                return;
            }
            let (above, below) = (spot.area.y - self.top, spot.area.below() - self.top);
            let (above, edge) = (above - self.head, spot.area.h);
            let by = (above - edge).min(0) + (below + edge - self.room).max(0);
            self.roll(by);
        }
    }

    /// `is_lit` says whether the text cursor is lit right now.
    pub fn draw(&self, b: &mut Brush, over: Option<usize>, down: Option<usize>, is_lit: bool) {
        let p = b.p;
        b.canvas.veil(p.back, VEIL);
        b.round(self.area, ROUND, p.back);
        b.outline(self.area, ROUND, HAIR, p.line);
        let whole = b.canvas.clip;
        let inside = self.area.inset(b.hair());
        // Only what scrolls can be clipped, at the top by what stays fixed and at the bottom by the buttons.
        let rolling = Area {
            y: inside.y + self.head,
            h: self.room - b.hair() - self.head,
            ..inside
        };
        b.canvas.clip = rolling;
        let moved = |area: Area| self.moved(area);
        if let Some(field) = self.field.map(moved) {
            // It listens to the keyboard all the time, and the line says so.
            b.field(field, true);
        }
        if let Some(badge) = self.badge.map(moved) {
            signs::icon(&mut b.canvas, (badge.x, badge.y), badge.w, None);
        }
        for line in &self.lines {
            let color = if line.is_muted { p.muted } else { p.text };
            let ink = Ink {
                size: line.size,
                style: line.style,
                color,
                lean: Lean::Left,
            };
            if line.area.y < self.head {
                b.canvas.clip = whole;
                let (x, y) = (self.area.x + line.area.x, self.area.y + line.area.y);
                b.line(&line.text, Area { x, y, ..line.area }, ink);
                b.canvas.clip = rolling;
                continue;
            }
            b.line(&line.text, moved(line.area), ink);
        }
        if let (Some(form), Some(area)) = (self.as_form(), self.news.map(moved)) {
            self.draw_news(b, form, area);
        }
        for (at, spot) in self.spots.iter().enumerate() {
            let has_focus = self.has_keys && at == self.at;
            let area = self.place(spot);
            match spot.kind {
                Place::Input(input) => {
                    let caret = (at == self.at).then_some(is_lit);
                    self.draw_input(b, input, self.typed(spot), area, caret);
                    continue;
                }
                Place::Check(check) => {
                    self.draw_check(b, check, area, over == Some(at), has_focus);
                    continue;
                }
                Place::Section(section) => {
                    b.canvas.clip = whole;
                    let what = (&spot.label[..], section);
                    self.draw_section(b, area, what, over == Some(at), has_focus);
                    b.canvas.clip = rolling;
                    continue;
                }
                Place::Radio(check) => {
                    self.draw_radio(b, check, area, over == Some(at), has_focus);
                    continue;
                }
                Place::List => {
                    self.draw_list(b, area, at == self.at);
                    continue;
                }
                Place::Catch => {
                    self.draw_catch(b, area, self.typed(spot), at == self.at);
                    continue;
                }
                Place::Button if !spot.is_foot => {
                    let touch = Touch {
                        is_main: false,
                        is_over: over == Some(at),
                        is_down: down == Some(at),
                        has_focus,
                        is_off: spot.is_off,
                    };
                    b.button(&spot.label, area, touch);
                    continue;
                }
                _ => {}
            }
            if spot.is_foot {
                b.canvas.clip = whole;
                let touch = Touch {
                    is_main: at == self.main(),
                    is_over: over == Some(at),
                    is_down: down == Some(at),
                    has_focus,
                    is_off: spot.is_off,
                };
                b.button(&spot.label, area, touch);
                b.canvas.clip = rolling;
                continue;
            }
            draw_example(b, p, spot, area, over == Some(at), has_focus);
            if let Some((what, place)) = &spot.meaning {
                b.line(what, moved(*place), Ink::new(LIST_TEXT, p.muted));
            }
        }
        b.canvas.clip = whole;
        if self.whole > self.room {
            let y = self.area.y + self.room;
            let line = Area::new(inside.x, y, inside.w, b.hair());
            b.canvas.fill(line, p.line);
            // How much is left to see, the same way as in the list.
            let (room, whole) = (self.room - self.head, self.whole - self.head);
            let part = |value: i32| (i64::from(value) * i64::from(room) / i64::from(whole)) as i32;
            let x = inside.right() - b.px(SCROLL) - b.px(TIGHT);
            let thumb = Area::new(
                x,
                self.area.y + self.head + part(self.top),
                b.px(SCROLL),
                part(room),
            );
            b.round(thumb.meet(&inside), SCROLL / 2, p.line);
        }
    }

    fn draw_news(&self, b: &mut Brush, form: &Form, area: Area) {
        let (line, is_wrong) = &form.news;
        if line.is_empty() {
            return;
        }
        let (mut area, p) = (area, b.p);
        if *is_wrong {
            let side = b.px(SYMBOL);
            b.sign(Area { w: side, ..area }, SYMBOL, sign::WARNING, p.accent);
            let used = side + b.px(SMALL);
            area = Area::new(area.x + used, area.y, area.w - used, area.h);
        }
        b.line(line, area, Ink::new(SCREEN_TEXT, p.text));
    }

    /// `caret` is nothing when the keyboard is somewhere else, and then the selected stretch does not show either.
    fn draw_input(&self, b: &mut Brush, at: usize, typed: Area, area: Area, caret: Option<bool>) {
        let Some(input) = self.as_form().and_then(|form| form.inputs.get(at)) else {
            return;
        };
        b.field(area, caret.is_some());
        let clip = b.canvas.clip;
        let hair = b.hair();
        let inside = Area::new(typed.x - hair, typed.y, typed.w + hair * 2, typed.h);
        b.canvas.clip = inside.within(clip);
        draw_typed(b, &input.field, typed, SCREEN_TEXT, caret);
        b.canvas.clip = clip;
    }

    fn draw_catch(&self, b: &mut Brush, area: Area, inside: Area, has_pen: bool) {
        let Some(Purpose::Shortcuts(board)) = self.as_form().map(|form| &form.purpose) else {
            return;
        };
        b.field(area, has_pen);
        let color = if board.has_key { b.p.text } else { b.p.muted };
        b.line(&board.key, inside, Ink::new(SCREEN_TEXT, color));
    }

    fn draw_check(&self, b: &mut Brush, at: usize, area: Area, is_over: bool, has_focus: bool) {
        let Some(check) = self.as_form().and_then(|form| form.checks.get(at)) else {
            return;
        };
        let p = b.p;
        let used = draw_box(b, area, check.is_on, is_over);
        if has_focus {
            focus(b, area);
        }
        let label = Area::new(area.x + used, area.y, area.w - used, area.h);
        let color = if check.is_off { p.off } else { p.text };
        b.line(&check.label, label, Ink::new(SCREEN_TEXT, color));
    }

    fn draw_list(&self, b: &mut Brush, area: Area, has_pen: bool) {
        let Some(form) = self.as_form() else { return };
        let (p, list) = (b.p, &form.list);
        b.round(area, ROUND, p.field);
        let (thick, color) = if has_pen {
            (THICK, p.accent)
        } else {
            (HAIR, p.line)
        };
        b.outline(area, ROUND, thick, color);
        if list.items.is_empty() {
            let ink = Ink::new(SCREEN_TEXT, p.muted).lean(Lean::Middle);
            b.line(list.empty, area, ink);
        }
        for (at, line) in self.list_lines() {
            let item = &list.items[at];
            let is_chosen = list.at == Some(at);
            if is_chosen {
                b.round(line, ROUND_SMALL, p.chosen);
            }
            let (front, back) = if is_chosen {
                (p.on_chosen, p.muted_on_chosen)
            } else {
                (p.text, p.muted)
            };
            let (sign, name, more) = match item.state {
                State::About => (0, front, back),
                State::Next => (NEXT, back, front),
                State::Same => (0, back, back),
                State::Wrong(_) => (sign::WARNING, back, front),
            };
            let line = Area::new(line.x + b.px(SMALL), line.y, line.w - b.px(LARGE), line.h);
            let line = draw_edges(b, item, line, back);
            let line = draw_ends(b, item, line, back);
            let front = if item.is_faint { back } else { front };
            let mut left = line;
            // The path of each command starts in the same column, whatever the size of its shortcut.
            let keyed = item.key.as_ref().map_or(0, |key| {
                let size = letter(b.zoom, LIST_TEXT);
                let mine = b.letters.measure(key, size).wide().ceil() as i32;
                let place = Area::new(line.right() - mine, line.y, mine, line.h);
                let color = if item.is_own { front } else { back };
                b.line(key, place, Ink::new(LIST_TEXT, color));
                mine + b.px(SMALL)
            });
            if !item.more.is_empty() || item.state != State::About {
                let spare = line.w - b.px(MARGIN);
                left.w = match item.edges {
                    // A folder is usually longer than a name.
                    Some(_) => spare * 2 / 5,
                    None => spare / 2,
                };
                let used = left.w + b.px(MARGIN);
                let room = line.w - used - keyed;
                let mut right = Area::new(line.x + used, line.y, room, line.h);
                if item.state != State::About {
                    let side = b.px(SYMBOL);
                    let place = Area { w: side, ..right };
                    match sign {
                        0 => {}
                        NEXT => b.sign(place, SYMBOL_SMALL, NEXT, back),
                        sign => b.sign(place, SYMBOL, sign, p.accent),
                    }
                    let used = side + b.px(SMALL);
                    right = Area::new(right.x + used, right.y, right.w - used, right.h);
                }
                b.line(&item.more, right, Ink::new(LIST_TEXT, more));
            }
            if let Some(is_on) = item.check {
                let used = draw_box(b, left, is_on, false);
                (left.x, left.w) = (left.x + used, left.w - used);
            }
            if item.sign != 0 || item.is_inside {
                let side = b.px(SYMBOL);
                if item.sign != 0 {
                    b.sign(Area { w: side, ..left }, SYMBOL, item.sign, back);
                }
                let used = side + b.px(SMALL);
                (left.x, left.w) = (left.x + used, left.w - used);
            }
            b.line(&item.name, left, Ink::new(LIST_TEXT, name));
        }
        self.draw_list_thumb(b, area, list);
    }

    fn draw_list_thumb(&self, b: &mut Brush, area: Area, list: &List) {
        let (count, room) = (list.items.len(), list.room);
        if count <= room {
            return;
        }
        let track = area.inset(b.px(TIGHT));
        let high = (track.h as usize * room / count) as i32;
        let high = high.max(b.px(MARGIN));
        let spare = (track.h - high) as usize;
        let y = track.y + (spare * list.top / (count - room)) as i32;
        let wide = b.px(SCROLL);
        let thumb = Area::new(track.right() - wide, y, wide, high);
        b.round(thumb, SCROLL / 2, b.p.line);
    }

    /// The main button, at the bottom.
    pub fn main(&self) -> usize {
        self.spots.iter().position(|spot| spot.is_foot).unwrap_or(0)
    }
}

/// The checkbox, at the start of the line. Returns how much of it has been used.
fn draw_box(b: &mut Brush, line: Area, is_on: bool, is_over: bool) -> i32 {
    let (p, side) = (b.p, b.px(BOX));
    let square = Area::new(line.x, line.y + (line.h - side) / 2, side, side);
    let back = match (is_on, is_over) {
        (true, _) => p.button,
        (_, true) => p.hover,
        _ => p.field,
    };
    b.round(square, ROUND_SMALL, back);
    if is_on {
        b.sign(square, SYMBOL_SMALL, CHECK, p.on_button);
    } else {
        b.outline(square, ROUND_SMALL, HAIR, p.line);
    }
    side + b.px(SMALL)
}

/// What happened and when, at the ends of the line. Returns what is left in the middle.
fn draw_edges(b: &mut Brush, item: &Item, line: Area, color: u32) -> Area {
    let Some((event, when)) = &item.edges else {
        return line;
    };
    let gap = b.px(MARGIN);
    let ink = Ink::new(LIST_TEXT, color);
    let mine = b.px(EVENT_WIDE);
    b.line(
        event,
        Area {
            w: mine - gap,
            ..line
        },
        ink,
    );
    let mut middle = Area::new(line.x + mine, line.y, line.w - mine, line.h);
    let mine = b.px(WHEN_WIDE);
    if middle.w - mine >= b.px(MIDDLE_LEAST) {
        let place = Area::new(middle.right() - mine, line.y, mine, line.h);
        b.line(when, place, ink);
        middle.w -= mine + gap;
    }
    middle
}

/// The file system of the disk and how it is doing. Returns what is left for the name.
fn draw_ends(b: &mut Brush, item: &Item, line: Area, color: u32) -> Area {
    let Some((system, standing)) = &item.ends else {
        return line;
    };
    let ink = Ink::new(LIST_TEXT, color);
    let gap = b.px(SMALL);
    let mut left = line;
    for (words, wide) in [(*standing, STANDING_WIDE), (&system[..], SYSTEM_WIDE)] {
        let mine = b.px(wide);
        let place = Area::new(left.right() - mine, line.y, mine, line.h);
        b.line(words, place, ink);
        left.w -= mine + gap;
    }
    left
}

fn draw_example(
    b: &mut Brush,
    p: &Palette,
    spot: &Spot,
    area: Area,
    is_over: bool,
    has_focus: bool,
) {
    if is_over {
        b.round(area, ROUND_SMALL, p.hover);
    }
    let (thick, color) = if has_focus {
        (THICK, p.accent)
    } else {
        (HAIR, p.line)
    };
    b.outline(area, ROUND_SMALL, thick, color);
    let inside = Area::new(
        area.x + b.px(SMALL),
        area.y,
        area.w - b.px(SMALL) * 2,
        area.h,
    );
    b.line(&spot.label, inside, Ink::new(LIST_TEXT, p.text));
}

#[cfg(test)]
mod tests {
    use super::super::form::{Input, Purpose};
    use super::*;
    use snout::calendar::{Calendar, Habits};
    use snout::how::Manners;
    use snout::local::divide;
    use snout::search::Query;
    use snout::text::BOTH;

    fn letters() -> Letters {
        Letters::open("sans").unwrap()
    }

    /// An example that does not work teaches wrong.
    #[test]
    fn every_help_example_is_understood_here() {
        let calendar = Calendar::now(Habits::default());
        let groups = lessons(text());
        assert_eq!(groups.len(), 5);
        for (title, examples) in groups {
            assert!(!examples.is_empty(), "{title}");
            for (line, _) in examples {
                assert!(!line.contains('\\'), "{line}");
                let parts = divide(&line, Manners::NONE, &calendar);
                assert_eq!(parts.unclear, None, "{line}");
                let query = Query::read_as(&parts.rest, Manners::NONE, &calendar);
                assert_eq!(query.unclear(), None, "{line}");
            }
        }
    }

    #[test]
    fn panel_fits_in_any_window() {
        let mut letters = letters();
        for zoom in [120, 180, 240] {
            for (wide, high) in [LEAST_SIZE, FIRST_SIZE, (1920, 1080)] {
                let (wide, high) = (px(zoom, wide), px(zoom, high));
                let rows = Vec::new();
                let ask = ["Um".to_owned(), "dois ".repeat(40), "Abrir".to_owned()];
                for mut panel in [
                    Panel::help(None),
                    Panel::about(),
                    Panel::ask(ask, Action::Open, rows),
                ] {
                    panel.lay((wide, high), &mut letters, zoom);
                    let area = panel.area;
                    assert!(area.x >= 0 && area.right() <= wide, "{area:?}");
                    assert!(area.y >= 0 && area.below() <= high, "{area:?}");
                    for spot in &panel.spots {
                        assert!(spot.area.x >= 0 && spot.area.right() <= area.w);
                    }
                }
            }
        }
    }

    /// What is said below a list fits in a single line, and so do the words at the right end.
    #[test]
    fn note_below_the_list_is_never_cut() {
        let mut letters = letters();
        for (t, zoom) in BOTH
            .into_iter()
            .flat_map(|t| [120, 180, 240].map(|zoom| (t, zoom)))
        {
            let mut fits = |line: &str, size, wide: i32| {
                let run = letters.measure(line, letter(zoom, size));
                assert!(run.wide() <= px(zoom, wide) as f32, "{line} at {zoom}");
            };
            let disks = [
                t.drives_asking_here,
                t.drives_by_hand,
                t.drives_left,
                t.drives_back,
                t.drives_reading,
            ];
            for line in disks {
                fits(line, SCREEN_TEXT, ORGANIZE_WIDE - EDGE * 2);
            }
            fits(t.more_keys, SCREEN_TEXT, MORE_WIDE - EDGE * 2);
            let place = t.web_where.replace('*', "http://desktop-abcdefg:65535/");
            let taken = t.web_taken.replace('*', "65535");
            let web = [
                &place,
                &taken,
                t.web_need,
                t.web_short,
                t.web_long,
                t.web_bad_port,
            ];
            for line in web {
                fits(line, SCREEN_TEXT, WEB_WIDE - EDGE * 2);
            }
            for standing in t.drives_standing {
                fits(standing, LIST_TEXT, STANDING_WIDE);
            }
            for system in ["bcachefs", "reiserfs", "iso9660", "hfsplus"] {
                fits(system, LIST_TEXT, SYSTEM_WIDE);
            }
        }
    }

    /// Two fields side by side split the width, and the name of each one has to fit in its half.
    #[test]
    fn field_name_is_never_cut() {
        let mut letters = letters();
        for (names, zoom) in BOTH
            .map(|t| t.dates_names)
            .into_iter()
            .flat_map(|names| [120, 180, 240].map(|zoom| (names, zoom)))
        {
            for (wide, high) in [LEAST_SIZE, FIRST_SIZE] {
                let mut panel = Panel::form(Form {
                    purpose: Purpose::Without(Vec::new()),
                    title: String::new(),
                    wide: DATES_PAIR,
                    parts: vec![Part::Pair(0, 1), Part::News],
                    inputs: vec![
                        Input::new(names[0], String::new()),
                        Input::new(names[2], String::new()),
                    ],
                    checks: Vec::new(),
                    list: List::default(),
                    news: (String::new(), false),
                    can: false,
                    buttons: Vec::new(),
                });
                panel.lay((px(zoom, wide), px(zoom, high)), &mut letters, zoom);
                let named: Vec<_> = panel
                    .lines
                    .iter()
                    .filter(|line| !line.text.is_empty())
                    .collect();
                assert_eq!(named.len(), 2);
                for line in &named {
                    let run = letters.measure_as(&line.text, letter(zoom, line.size), line.style);
                    assert!(run.wide() <= line.area.w as f32, "{} at {zoom}", line.text);
                }
                let fields = panel
                    .spots
                    .iter()
                    .filter(|spot| matches!(spot.kind, Place::Input(_)));
                let fields: Vec<_> = fields.map(|spot| spot.area).collect();
                let is_apart = fields[0].right() < fields[1].x || fields[0].below() < fields[1].y;
                assert!(is_apart, "{fields:?}");
            }
        }
    }

    #[test]
    fn keyboard_goes_through_everything_and_shows_where_it_is() {
        let mut letters = letters();
        let mut panel = Panel::help(None);
        panel.lay(LEAST_SIZE, &mut letters, 120);
        assert_eq!(panel.chosen(), Some(Answer::Close));
        assert!(panel.whole > panel.room);
        let mut seen = Vec::new();
        for _ in 0..panel.spots.len() {
            panel.step(true);
            let spot = &panel.spots[panel.at];
            let area = panel.place(spot);
            let (x, y) = ((area.x + 2) as f32, (area.y + area.h / 2) as f32);
            assert_eq!(panel.hit(x, y), Some(panel.at), "{}", spot.label);
            seen.push(panel.at);
        }
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), panel.spots.len());
        assert_eq!(panel.chosen(), Some(Answer::Close));
    }
}
