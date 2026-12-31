//! The whole window with no screen at all: the news comes in through here, and what it would ask of the system stays in the queue.

use super::super::screen::Board;
use super::*;
use crate::lists::TestKey;
use std::sync::mpsc::Receiver;

mod combo;
mod counts;
mod display;
mod drives;
mod export;
mod folders;
mod forms;
mod grid;
mod heard;
mod hints;
mod inside;
mod latest;
mod more;
mod naming;
mod options;
mod organize;
mod pane;
mod pull;
mod saved;
mod shortcuts;
mod tabs;
mod tuck;
mod update;
mod web;
mod without;

/// The keys of an ordinary keyboard, by the number Linux gives each one.
pub mod key {
    pub const ESC: u32 = 1;
    pub const TWO: u32 = 3;
    pub const THREE: u32 = 4;
    pub const SIX: u32 = 7;
    pub const BACK: u32 = 14;
    pub const TAB: u32 = 15;
    pub const E: u32 = 18;
    pub const P: u32 = 25;
    pub const ENTER: u32 = 28;
    pub const CTRL: u32 = 29;
    pub const A: u32 = 30;
    pub const SHIFT: u32 = 42;
    /// Ctrl with Shift, for `Stage::with`.
    pub const BOTH: u32 = CTRL + SHIFT;
    pub const Z: u32 = 44;
    pub const X: u32 = 45;
    pub const C: u32 = 46;
    pub const V: u32 = 47;
    pub const SLASH: u32 = 53;
    pub const ALT: u32 = 56;
    pub const SPACE: u32 = 57;
    pub const F1: u32 = 59;
    pub const F2: u32 = 60;
    pub const F10: u32 = 68;
    pub const HOME: u32 = 102;
    pub const UP: u32 = 103;
    pub const LEFT: u32 = 105;
    pub const RIGHT: u32 = 106;
    pub const END: u32 = 107;
    pub const DOWN: u32 = 108;
    pub const PAGE_DOWN: u32 = 109;
    pub const DEL: u32 = 111;
    /// One that does nothing anywhere.
    pub const PAUSE: u32 = 119;
}

pub struct Stage {
    pub window: Window,
    /// What the other threads would send to it.
    letters: Receiver<News>,
    _home: TestKey,
}

impl Stage {
    /// An open window, with a list of `total` items in front of it.
    pub fn new(name: &str, total: u32) -> Self {
        Self::at(TestKey::new(name), name, total)
    }

    /// The same, with whatever preferences are already saved.
    pub fn at(home: TestKey, name: &str, total: u32) -> Self {
        let (post, letters) = Post::new().unwrap();
        // Nobody answers at this address, and the list is put in right here.
        let client = Client::start(format!("snout-teste-{name}"), || {});
        let settings = Settings::default();
        let mut window = Window::new(client, post, home.0.clone(), settings).unwrap();
        // A test doesn't touch the thumbnails of whoever runs it.
        window.pictures = None;
        let mut stage = Self {
            window,
            letters,
            _home: home,
        };
        let names = ["evdev", "pc105", "us", "", ""].map(str::to_owned);
        stage.hear(News::Board(Board::Names(names)));
        stage.hear(News::Size(0, FIRST_SIZE.0, FIRST_SIZE.1));
        stage.fill(total);
        stage
    }

    pub fn fill(&mut self, total: u32) {
        let mut view = View::default();
        (view.status, view.serial, view.list) = (Status::Ready, self.window.serial, 1);
        view.total = total;
        let row = |at: u32| Row {
            folder: b"/fotos/praia".to_vec(),
            name: format!("foto {at}.jpg").into_bytes(),
            size: 1000,
            ..Row::default()
        };
        view.rows = (0..total.min(200)).map(row).collect();
        self.window.view = Arc::new(view);
        self.draw();
    }

    pub fn hear(&mut self, news: News) {
        self.window.take(news);
        self.window.place();
        self.window.hold();
    }

    pub fn key(&mut self, key: u32) {
        self.hear(News::Key { key, is_down: true });
        self.hear(News::Key {
            key,
            is_down: false,
        });
    }

    /// A combination, with what changes the other keys already held down.
    pub fn with(&mut self, held: u32, key: u32) {
        let bit = match held {
            key::SHIFT => 1,
            key::CTRL => 4,
            key::BOTH => 5,
            _ => 8,
        };
        self.hear(News::Hold([bit, 0, 0, 0]));
        self.key(key);
        self.hear(News::Hold([0; 4]));
    }

    pub fn point(&mut self, area: Area) -> (f32, f32) {
        let zoom = self.window.zoom as f32 / 120.0;
        let (x, y) = (area.x + area.w / 2, area.y + area.h / 2);
        let (x, y) = (x as f32 / zoom, y as f32 / zoom);
        self.hear(News::Point(0, x, y));
        (x, y)
    }

    /// Two in a row count as fast, however busy the computer running the tests is.
    pub fn click(&mut self, area: Area) {
        self.point(area);
        if let Some(last) = &mut self.window.click {
            last.at = Instant::now();
        }
        self.hear(News::Press(Button::Left));
        self.hear(News::Release(Button::Left));
    }

    pub fn row(&self, at: i32) -> Area {
        let (list, high) = (self.window.places.list, self.window.row());
        Area::new(list.x, list.y + at * high, list.w / 2, high)
    }

    /// The items the window asked to open.
    pub fn opened(&self) -> Vec<String> {
        let all = self.letters.try_iter();
        all.filter_map(|news| match news {
            News::Unopened(name) => Some(name),
            _ => None,
        })
        .collect()
    }

    pub fn wishes(&mut self) -> Vec<Wish> {
        self.window.wishes.drain(..).collect()
    }

    pub fn draw(&mut self) -> Vec<u32> {
        self.window.place();
        let (w, h) = self.window.dots();
        let mut dots = vec![0; (w * h) as usize];
        self.window.draw(&mut dots);
        for at in 0..self.window.menus.len() {
            let (w, h) = self.window.menus[at].room;
            self.window
                .draw_menu(at, &mut vec![0; (w * h) as usize], true);
        }
        dots
    }

    /// The item of the top menu the keyboard is on.
    pub fn pointed(&self) -> String {
        let popup = self.window.menus.last().unwrap();
        shown(&popup.pieces[popup.at.unwrap()].label).0
    }
}

#[test]
fn nothing_sits_on_top_of_anything() {
    let mut stage = Stage::new("lugares", 1000);
    for zoom in [120, 150, 180, 240] {
        stage.hear(News::Zoom(zoom));
        for (w, h) in [LEAST_SIZE, FIRST_SIZE, (1920, 1080)] {
            for is_framed in [false, true] {
                stage.hear(News::Framed(is_framed));
                stage.hear(News::Size(0, w, h));
                let p = &stage.window.places;
                let (w, h) = stage.window.dots();
                let whole = Area::new(0, 0, w, h);
                let parts = [p.field, p.head, p.list, p.foot];
                let mut all = parts.to_vec();
                all.extend(p.bar.iter().chain(&p.filters).copied());
                all.extend(
                    stage
                        .window
                        .frame_buttons()
                        .iter()
                        .filter(|area| area.h > 0),
                );
                for (at, area) in all.iter().enumerate() {
                    assert_eq!(
                        area.meet(&whole),
                        *area,
                        "{area:?} leaves the window at {zoom}"
                    );
                    for other in &all[at + 1..] {
                        let common = area.meet(other);
                        assert!(
                            common.w <= 0 || common.h <= 0,
                            "{area:?} {other:?} a {zoom}"
                        );
                    }
                }
                assert!(p.typed.right() <= p.star.x && p.star.right() <= p.past.x);
                assert_eq!(p.filters.len() < text().filters.len(), p.more.h > 0);
                stage.draw();
            }
        }
    }
}

/// A user asked for this: the caret sat on top of the first letter of the hint, and the hint vanished on a click.
#[test]
fn caret_clears_the_hint_and_it_stays_until_the_first_letter() {
    let mut stage = Stage::new("dica", 0);
    stage.window.typed = Instant::now();
    let lit = stage.draw();
    let caret = stage.window.px(HAIR).max(1);
    let field = stage.window.places.typed;
    stage.window.focus = Focus::List;
    let unlit = stage.draw();
    let wide = stage.window.dots().0;
    let columns = |test: &dyn Fn(usize) -> bool| -> Vec<i32> {
        let has = |x: &i32| (field.y + 8..field.below() - 8).any(|y| test((y * wide + x) as usize));
        (field.x..field.x + 200).filter(has).collect()
    };
    let back = stage.window.palette().field;
    let hint = columns(&|at| unlit[at] & 0xFF_FFFF != back & 0xFF_FFFF);
    let moved = columns(&|at| lit[at] != unlit[at]);
    assert_eq!(moved, (field.x..field.x + caret).collect::<Vec<_>>());
    assert!(hint[0] > field.x + caret, "the hint starts at {}", hint[0]);

    stage.click(field);
    stage.click(field);
    stage.window.focus = Focus::List;
    assert_eq!(stage.draw()[..], unlit[..]);
    stage.key(key::A);
    assert_eq!(stage.window.field.text, "a");
}

/// This was also asked for: the history opened on the side opposite to the arrow.
#[test]
fn history_opens_below_the_arrow_and_the_arrow_stays_lit() {
    let mut stage = Stage::new("seta", 10);
    stage.wishes();
    let past = stage.window.places.past;
    stage.click(past);
    let from = stage.window.real(past);
    let is_there = |wish: &Wish| matches!(wish, Wish::Open(at, Side::BelowRight, _) if *at == from);
    assert!(stage.wishes().iter().any(is_there));
    assert!(stage.window.is_past_open());
    // The second click closes, instead of opening again.
    stage.click(past);
    assert_eq!(stage.wishes(), [Wish::Close(0)]);
    assert!(!stage.window.is_past_open());
}

#[test]
fn typing_goes_to_the_field_from_wherever_you_are() {
    let mut stage = Stage::new("escrever", 10);
    stage.click(stage.row(2));
    assert_eq!(stage.window.focus, Focus::List);
    stage.key(key::A);
    stage.key(key::C);
    assert_eq!(
        (stage.window.focus, &stage.window.field.text[..]),
        (Focus::Field, "ac")
    );
    assert_eq!(stage.window.asked, "ac");
    assert!(
        stage
            .wishes()
            .contains(&Wish::Title("ac - Snout".to_owned()))
    );
    stage.with(key::CTRL, key::Z);
    stage.key(key::BACK);
    assert_eq!(stage.window.asked, stage.window.field.text);
}

#[test]
fn copy_takes_the_selected_text_or_the_item() {
    let mut stage = Stage::new("copiar", 10);
    let copied = |stage: &mut Stage| {
        stage.with(key::CTRL, key::C);
        let mut all = stage.wishes().into_iter().filter_map(|wish| match wish {
            Wish::Copy(clip) => Some(clip),
            _ => None,
        });
        all.next_back()
    };
    assert_eq!(copied(&mut stage), None);
    stage.key(key::DOWN);
    let clip = copied(&mut stage).unwrap();
    assert_eq!(clip.files, [b"/fotos/praia/foto 0.jpg".to_vec()]);
    // The arrows move through the list without taking the caret out of the field, and the text selected there comes first.
    assert_eq!(stage.window.focus, Focus::Field);
    stage.key(key::A);
    stage.fill(10);
    stage.with(key::CTRL, key::A);
    let clip = copied(&mut stage).unwrap();
    assert_eq!((&clip.text[..], clip.files.len()), ("a", 0));
    stage.with(key::CTRL, key::X);
    assert_eq!(stage.window.field.text, "");
    stage.with(key::CTRL, key::V);
    assert!(stage.wishes().contains(&Wish::Paste));
    stage.hear(News::Pasted("praia\nserra".to_owned()));
    assert_eq!(stage.window.asked, stage.window.field.text);
    assert!(!stage.window.asked.contains('\n') && stage.window.asked.contains("serra"));
}

#[test]
fn esc_clears_the_search_then_the_filter_then_closes() {
    let mut stage = Stage::new("esc", 10);
    stage.with(key::CTRL, key::THREE);
    stage.key(key::A);
    assert_eq!(stage.window.kind, Some(Kind::Document));
    stage.key(key::ESC);
    assert_eq!(stage.window.field.text, "");
    assert!(stage.window.kind.is_some());
    stage.key(key::ESC);
    assert_eq!(stage.window.kind, None);
    assert!(!stage.window.is_over);
    stage.key(key::ESC);
    assert!(stage.window.is_over);
}

#[test]
fn alt_leads_to_the_menus_and_arrows_move_through_them() {
    let mut stage = Stage::new("alt", 10);
    stage.key(key::ALT);
    assert_eq!(stage.window.title_at, Some(0));
    assert!(stage.window.shows_letters() && stage.window.menus.is_empty());
    stage.key(key::RIGHT);
    stage.key(key::DOWN);
    assert_eq!(stage.window.open_title(), Some(1));
    assert_eq!(stage.window.menus.len(), 1);
    stage.key(key::RIGHT);
    assert_eq!(stage.window.open_title(), Some(2));
    // The right arrow goes into the submenu, and the left one comes back out.
    while !matches!(stage.pointed().as_str(), "Colunas" | "Columns") {
        stage.key(key::DOWN);
    }
    stage.key(key::RIGHT);
    assert_eq!(stage.window.menus.len(), 2);
    stage.key(key::LEFT);
    assert_eq!(stage.window.menus.len(), 1);
    stage.key(key::LEFT);
    assert_eq!(stage.window.open_title(), Some(1));
    stage.key(key::ESC);
    assert_eq!(stage.window.open_title(), None);
    // Alt with a letter opens directly, and Alt used for something else lights nothing.
    let letter = shown(text().bar[1])
        .1
        .map(|at| shown(text().bar[1]).0[at..].to_lowercase());
    assert!(letter.unwrap().starts_with('e'));
    stage.with(key::ALT, key::E);
    assert_eq!(stage.window.open_title(), Some(1));
    stage.key(key::F10);
    assert_eq!(stage.window.open_title(), None);
    stage.key(key::F10);
    assert_eq!(stage.window.open_title(), Some(0));
}

#[test]
fn mouse_switches_menus_when_passing_over_titles() {
    let mut stage = Stage::new("titulos", 10);
    let bar = stage.window.places.bar.clone();
    stage.click(bar[0]);
    assert_eq!(stage.window.open_title(), Some(0));
    assert!(!stage.window.shows_letters());
    for (at, area) in bar.iter().enumerate() {
        stage.point(*area);
        assert_eq!(stage.window.open_title(), Some(at));
        assert_eq!(stage.window.menus.len(), 1);
    }
    // A click outside only closes: it doesn't select what was underneath.
    stage.click(stage.row(3));
    assert!(stage.window.menus.is_empty() && stage.window.choice.is_empty());
}

#[test]
fn click_on_a_menu_does_what_the_line_says() {
    let mut stage = Stage::new("clique", 10);
    stage.click(stage.window.places.bar[2]);
    let popup = &stage.window.menus[0];
    let is_wanted = |piece: &Piece| piece.then == Then::Do(Command::FilterBar);
    let at = popup.pieces.iter().position(is_wanted).unwrap();
    let area = popup.area(at, stage.window.zoom);
    assert!(stage.window.settings.has_filters);
    stage.hear(News::Point(
        1,
        area.w as f32 / 2.0,
        (area.y + area.h / 2) as f32,
    ));
    stage.hear(News::Press(Button::Left));
    stage.hear(News::Release(Button::Left));
    assert!(!stage.window.settings.has_filters && stage.window.menus.is_empty());
    assert!(stage.window.places.filters.is_empty());
}

#[test]
fn submenu_opens_when_the_mouse_rests_and_not_before() {
    let mut stage = Stage::new("submenu", 10);
    stage.click(stage.window.places.bar[2]);
    let popup = &stage.window.menus[0];
    let has_more = |piece: &Piece| matches!(piece.then, Then::Open(_));
    let at = popup.pieces.iter().position(has_more).unwrap();
    let area = popup.area(at, stage.window.zoom);
    stage.hear(News::Point(
        1,
        area.w as f32 / 2.0,
        (area.y + area.h / 2) as f32,
    ));
    stage.window.tick(false);
    assert_eq!(stage.window.menus.len(), 1);
    assert!(stage.window.rest().unwrap() <= LINGER);
    stage.window.linger = Some((Instant::now(), 1));
    stage.window.tick(false);
    assert_eq!(stage.window.menus.len(), 2);
}

/// A real mouse doesn't rest on a single spot: it shakes, crosses other lines on the way and comes back.
#[test]
fn submenu_survives_a_moving_mouse() {
    let mut stage = Stage::new("andando", 10);
    stage.click(stage.window.places.bar[2]);
    let popup = &stage.window.menus[0];
    let has_more = |piece: &Piece| matches!(piece.then, Then::Open(_));
    let mut rows = (0..popup.pieces.len()).filter(|at| has_more(&popup.pieces[*at]));
    let (one, other) = (rows.next().unwrap(), rows.next().unwrap());
    let zoom = stage.window.zoom;
    let middle = |at| {
        let area = popup.area(at, zoom);
        (area.y + area.h / 2) as f32
    };
    let (one_y, other_y) = (middle(one), middle(other));
    let wait = |stage: &mut Stage| {
        if let Some((at, _)) = &mut stage.window.linger {
            *at = Instant::now();
        }
        stage.window.tick(false);
    };
    for by in [0.0, 1.0, -1.0] {
        stage.hear(News::Point(1, 40.0 + by, one_y + by));
    }
    wait(&mut stage);
    assert_eq!(stage.window.menus.len(), 2);
    let kept = stage.window.menus[1].pieces.len();
    // It passed over another line and came back: what was open stays.
    stage.hear(News::Point(1, 60.0, other_y));
    stage.hear(News::Point(1, 60.0, one_y));
    wait(&mut stage);
    assert_eq!(stage.window.menus.len(), 2);
    // It passed over another line on the way to the submenu: the submenu stays, and its line lights up again.
    stage.hear(News::Point(1, 90.0, other_y));
    stage.hear(News::Point(2, 5.0, 20.0));
    wait(&mut stage);
    assert_eq!(stage.window.menus.len(), 2);
    assert_eq!(stage.window.menus[1].pieces.len(), kept);
    assert_eq!(stage.window.menus[0].at, Some(one));
    // It rested on the other one: that line's submenu takes its place.
    for by in [0.0, 1.0] {
        stage.hear(News::Point(1, 60.0 + by, other_y));
    }
    wait(&mut stage);
    assert_eq!(stage.window.menus.len(), 2);
    assert_eq!(stage.window.menus[0].inside, Some(other));
    stage.window.leave_menus(1);
    assert_eq!(stage.window.menus[0].inside, None);
}

#[test]
fn selection_by_keyboard_and_by_mouse() {
    let mut stage = Stage::new("escolha", 1000);
    stage.key(key::DOWN);
    stage.with(key::SHIFT, key::DOWN);
    stage.with(key::SHIFT, key::DOWN);
    assert_eq!(stage.window.choice.now.items.len(), 3);
    stage.key(key::UP);
    assert_eq!(stage.window.choice.now.items.only(), Some(1));
    stage.click(stage.row(4));
    assert_eq!(stage.window.choice.now.items.only(), Some(4));
    stage.with(key::CTRL, key::A);
    assert_eq!(stage.window.choice.now.items.len(), 1000);
    // The end of the list shows whole.
    stage.key(key::END);
    assert_eq!(stage.window.choice.now.items.only(), Some(999));
    let high = f64::from(stage.window.row());
    let end = stage.window.top + f64::from(stage.window.places.list.h);
    assert!((1000.0 * high - end).abs() < 1.0);
    stage.key(key::HOME);
    assert_eq!(stage.window.top, 0.0);
    // The right button on top of one that is already selected doesn't undo the selection of the others.
    stage.with(key::CTRL, key::A);
    stage.point(stage.row(1));
    stage.hear(News::Press(Button::Right));
    assert_eq!(stage.window.choice.now.items.len(), 1000);
    assert_eq!(stage.window.menus.len(), 1);
}

#[test]
fn key_that_belongs_to_nobody_does_nothing() {
    let mut stage = Stage::new("pausa", 10);
    stage.key(key::DOWN);
    stage.wishes();
    stage.key(key::PAUSE);
    stage.with(key::CTRL, key::PAUSE);
    assert!(stage.wishes().is_empty() && stage.window.panel.is_none());
}

#[test]
fn tab_goes_through_the_three_places_and_back() {
    let mut stage = Stage::new("tab", 10);
    let mut seen = Vec::new();
    for _ in 0..4 {
        seen.push(stage.window.focus);
        stage.key(key::TAB);
    }
    assert_eq!(
        seen,
        [Focus::Field, Focus::Filters, Focus::List, Focus::Field]
    );
    assert_eq!(stage.window.focus, Focus::Filters);
    stage.key(key::RIGHT);
    assert_eq!(stage.window.kind, Some(Kind::ALL[0]));
}

#[test]
fn column_is_dragged_to_where_the_mouse_went() {
    let mut stage = Stage::new("coluna", 10);
    let right = stage.window.places.columns[0].1.right();
    let head = stage.window.places.head;
    let at = |x: i32| Area::new(x, head.y, 0, head.h);
    stage.point(at(right));
    assert!(stage.wishes().contains(&Wish::Cursor(Cursor::Column)));
    stage.hear(News::Press(Button::Left));
    assert_eq!(stage.window.places.columns[0].1.right(), right);
    for by in [40, 90, -60] {
        stage.point(at(right + by));
        assert_eq!(stage.window.places.columns[0].1.right(), right + by);
    }
    stage.hear(News::Release(Button::Left));
    // Releasing can't change what the mouse left.
    assert_eq!(stage.window.places.columns[0].1.right(), right - 60);
    stage.window.click = None;
    stage.click(at(right - 60));
    assert_eq!(stage.window.places.columns[0].1.right(), right - 60);
    stage.window.click = None;
    // Dragged too far, it stops at what the other one giving way can still give.
    stage.point(at(right - 60));
    stage.hear(News::Press(Button::Left));
    stage.point(at(5000));
    stage.hear(News::Release(Button::Left));
    let places = &stage.window.places;
    assert_eq!(places.columns[1].1.w, stage.window.px(COLUMN_LEAST));
    assert!(stage.window.slider().is_none());
    let right = places.columns[0].1.right() + 60;
    stage.window.click = None;
    // It doesn't vanish even dragged to the edge, and what no longer fits is reached by scrolling.
    stage.point(at(right - 60));
    stage.hear(News::Press(Button::Left));
    stage.point(at(0));
    stage.hear(News::Release(Button::Left));
    assert!(stage.window.places.columns[0].1.w >= stage.window.px(COLUMN_LEAST));
    stage.window.settings.widths[1] = 1500;
    stage.window.settings.widths[2] = 1500;
    stage.draw();
    assert!(stage.window.slider().is_some());
    stage.hear(News::Slide(1000.0));
    let last = stage.window.places.columns.last().unwrap().1;
    assert_eq!(last.right(), stage.window.places.slide.w);
}

#[test]
fn scroll_bar_goes_to_the_end() {
    let mut stage = Stage::new("rolar", 1_000_000);
    let thumb = stage.window.thumb().unwrap();
    stage.point(thumb);
    stage.hear(News::Press(Button::Left));
    let list = stage.window.places.list;
    stage.point(Area::new(thumb.x, list.below() + 50, 0, 0));
    stage.hear(News::Release(Button::Left));
    let end = 1e6 * f64::from(stage.window.row()) - f64::from(list.h);
    assert_eq!(stage.window.top, end);
    assert_eq!(stage.window.thumb().unwrap().below(), list.below());
    stage.hear(News::Wheel(-3.0));
    assert!(stage.window.top < end);
}

#[test]
fn panel_holds_the_keyboard_and_closes_on_a_click_outside() {
    let mut stage = Stage::new("painel", 10);
    stage.key(key::F1);
    assert!(stage.window.panel.is_some());
    stage.key(key::A);
    assert_eq!(stage.window.field.text, "");
    stage.key(key::TAB);
    stage.key(key::ENTER);
    // The first example of the help goes to the field.
    assert!(stage.window.panel.is_none());
    assert!(!stage.window.field.text.is_empty());
    stage.key(key::F1);
    stage.draw();
    stage.click(Area::new(20, stage.window.places.list.below() - 10, 0, 0));
    assert!(stage.window.panel.is_none());
    assert!(!stage.window.is_over);
}

#[test]
fn wheel_with_ctrl_resizes_text_and_with_shift_moves_sideways() {
    let mut stage = Stage::new("roda", 1000);
    let row = stage.window.row();
    stage.hear(News::Hold([4, 0, 0, 0]));
    stage.hear(News::Wheel(-3.0));
    assert!(stage.window.row() > row && stage.window.top == 0.0);
    stage.window.settings.widths[2] = 1500;
    stage.draw();
    stage.hear(News::Hold([1, 0, 0, 0]));
    stage.hear(News::Wheel(3.0));
    assert!(stage.window.left > 0 && stage.window.top == 0.0);
}

#[test]
fn list_text_grows_and_comes_back() {
    let mut stage = Stage::new("texto", 1000);
    let (row, widths) = (stage.window.row(), stage.window.settings.widths);
    stage.window.run(Command::Text(Zoom::Larger));
    stage.draw();
    assert!(stage.window.row() > row);
    stage.window.run(Command::Text(Zoom::Normal));
    assert_eq!(stage.window.row(), row);
    for (new, old) in stage.window.settings.widths.iter().zip(widths) {
        assert!((new - old).abs() <= 1);
    }
}

#[test]
fn what_is_chosen_is_saved() {
    let mut stage = Stage::new("guardado", 10);
    stage.window.run(Command::Show(5));
    stage.window.run(Command::Sort(Order::Size));
    stage.window.finish();
    let again = Settings::load(&stage.window.home);
    assert_eq!(again, stage.window.settings);
    assert!(again.is_descending && again.order == Order::Size);
}
