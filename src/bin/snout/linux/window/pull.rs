//! What is dragged in the list: the rectangle that selects what it touches, and the files dragged to another program.
//!
//! In Explorer both start the same way, with a click and the mouse moving, and what decides is where the click was. A name, or any part of a line that was already selected, drags the files. The rest is the rectangle.

use super::super::brush::{Brush, Ink};
use super::super::letters::letter;
use super::super::line::NAME;
use super::super::menu::kind_symbol;
use super::super::screen::Tag;
use super::*;
use snout::chosen::Chosen;

/// How often the list scrolls with the mouse outside it.
const ROLL: Duration = Duration::from_millis(30);

pub struct Pull {
    /// Where it started, from the start of the list and not of the window, so scrolling doesn't change the place.
    from: (f64, f64),
    load: Load,
    /// Whether the mouse has moved enough not to be only a click.
    is_on: bool,
    roll: Option<Instant>,
}

enum Load {
    /// The rectangle, with what was already selected and whether what it touches switches sides, as Ctrl does.
    Frame { kept: Chosen, flips: bool },
    /// The files. A click on one of several selected ones only counts when the button goes up, otherwise there would be no way to drag them all.
    Files { late: Option<u32> },
}

impl Pull {
    fn new(from: (f64, f64), load: Load) -> Self {
        Self {
            from,
            load,
            is_on: false,
            roll: None,
        }
    }

    pub fn due(&self) -> Option<Instant> {
        self.roll
    }

    pub fn is_on(&self) -> bool {
        self.is_on
    }

    /// Whether it holds positions, which change owners when the list is another one.
    pub fn has_places(&self) -> bool {
        match &self.load {
            Load::Frame { kept, .. } => !kept.is_empty(),
            Load::Files { late } => late.is_some(),
        }
    }
}

impl Window {
    /// Where the mouse is, from the start of the list. Outside it the closest edge counts.
    fn on_list(&self) -> (f64, f64) {
        let (list, (x, y)) = (self.places.list, self.mouse);
        let x = (x - list.x as f32).clamp(0.0, list.w as f32);
        let y = (y - list.y as f32).clamp(0.0, list.h as f32);
        (f64::from(x), f64::from(y) + self.top)
    }

    /// Whether the mouse is on the symbol or the name of an item. In the grid the whole item is that.
    fn is_on_name(&self, at: u32) -> bool {
        if self.is_grid() {
            return true;
        }
        let column = self.places.columns.iter().find(|(at, _)| *at == NAME);
        let (Some((_, column)), Some(row)) = (column, self.view.row(at)) else {
            return false;
        };
        let area = self.cell(NAME, *column);
        let size = letter(self.zoom, self.listed());
        let name = line::cell(row, NAME);
        let wide = self.letters.borrow_mut().measure(&name, size).wide().ceil();
        let wide = self.px(SYMBOL + SMALL) + wide as i32;
        let x = self.mouse.0;
        x >= area.x as f32 && x < (area.x + wide).min(area.right()) as f32
    }

    /// A click on an item, which may turn into a drag.
    pub(super) fn take_row(&mut self, at: u32) {
        let (held, before) = (self.held, self.choice.now.items.clone());
        let is_plain = held == Held::default();
        let is_chosen = before.has(at);
        let is_late = is_plain && is_chosen && before.only().is_none();
        if !is_late {
            self.choice.click(at, held);
            self.settle();
        }
        let load = if is_plain && (is_chosen || self.is_on_name(at)) {
            Load::Files {
                late: is_late.then_some(at),
            }
        } else {
            self.around(before)
        };
        self.pull = Some(Pull::new(self.on_list(), load));
    }

    /// A click where there is no item. With a key held down, what was selected stays.
    pub(super) fn take_blank(&mut self) {
        let before = self.choice.now.items.clone();
        if self.held == Held::default() {
            self.choice.none();
            self.settle();
        }
        self.pull = Some(Pull::new(self.on_list(), self.around(before)));
    }

    /// The rectangle with the current keys. Shift adds to what its click has just selected, and Ctrl starts from what there was before.
    fn around(&self, before: Chosen) -> Load {
        let kept = match self.held {
            Held { shift: true, .. } => self.choice.now.items.clone(),
            Held { ctrl: true, .. } => before,
            _ => Chosen::default(),
        };
        Load::Frame {
            kept,
            flips: self.held.ctrl && !self.held.shift,
        }
    }

    /// The mouse moved with the button down, or the list scrolled under it.
    pub(super) fn pull(&mut self) {
        let Some(pull) = &self.pull else { return };
        let (now, list, y) = (self.on_list(), self.places.list, self.mouse.1);
        let slack = f64::from(self.px(SLACK));
        let is_near = (now.0 - pull.from.0).abs() < slack && (now.1 - pull.from.1).abs() < slack;
        if !pull.is_on && is_near {
            return;
        }
        if matches!(pull.load, Load::Files { .. }) {
            return self.give_files();
        }
        let is_outside = y < list.y as f32 || y >= list.below() as f32;
        if let Some(pull) = &mut self.pull {
            pull.is_on = true;
            pull.roll = is_outside.then(|| pull.roll.unwrap_or_else(|| Instant::now() + ROLL));
        }
        self.is_dirty = true;
        self.choose_inside();
    }

    /// The list scrolled, and the existing rectangle touches more items.
    pub(super) fn stretch(&mut self) {
        if self.is_framing() {
            self.pull();
        }
    }

    pub fn is_framing(&self) -> bool {
        self.pull.as_ref().is_some_and(|pull| pull.is_on)
    }

    fn choose_inside(&mut self) {
        let Some(Pull { from, load, .. }) = &self.pull else {
            return;
        };
        let Load::Frame { kept, flips } = load else {
            return;
        };
        let now = self.on_list();
        // The gap around a grid item doesn't belong to it.
        let first = self.item_area(0);
        let corner = self.corner(0);
        let gap = (first.x - corner.0, first.y - corner.1);
        let inside = self.places.flow.inside(
            (from.0.min(now.0), from.1.min(now.1)),
            (from.0.max(now.0), from.1.max(now.1)),
            Area::new(gap.0, gap.1, first.w, first.h),
            self.view.total,
        );
        let ends = inside.ranges().first().zip(inside.ranges().last());
        let ends = ends.map(|(first, last)| (first.start, last.end - 1));
        let ends = ends.map(|(first, last)| match now.1 >= from.1 {
            true => (last, first),
            false => (first, last),
        });
        let mut items = if *flips {
            kept.without(&inside)
        } else {
            kept.clone()
        };
        let more = if *flips { inside.without(kept) } else { inside };
        for range in more.ranges() {
            items.set(range.clone(), true);
        }
        self.choice.frame(items, ends);
        self.settle();
    }

    /// With the mouse still outside the list it keeps scrolling, faster the farther away it is.
    pub(super) fn roll_on(&mut self) {
        let (list, y) = (self.places.list, self.mouse.1);
        let far = if y < list.y as f32 {
            y - list.y as f32
        } else {
            (y - list.below() as f32).max(0.0) + 1.0
        };
        let most = (self.row() * 3) as f32;
        let before = self.top;
        self.top += f64::from((far / 2.0).clamp(-most, most));
        self.hold();
        if let Some(pull) = &mut self.pull {
            // At the end of the list there is nothing more to scroll.
            pull.roll = (self.top != before).then(|| Instant::now() + ROLL);
        }
        if self.top != before {
            self.is_dirty = true;
            self.choose_inside();
        }
    }

    /// The button went up.
    pub(super) fn drop_pull(&mut self) {
        let Some(pull) = self.pull.take() else { return };
        self.is_dirty |= pull.is_on;
        if let Load::Files { late: Some(at) } = pull.load {
            self.choice.only_at(at);
            self.settle();
        }
    }

    /// From here on the system is the one following the mouse, and whoever gets the files is the program they are dropped on.
    fn give_files(&mut self) {
        (self.pull, self.pressed, self.hover) = (None, Spot::Nothing, Spot::Nothing);
        (self.cursor, self.is_dirty) = (None, true);
        let Some(rows) = self.chosen_rows() else {
            return;
        };
        let Some(clip) = actions::clip(Action::Copy, &rows, self.settings.shown, &[]) else {
            return;
        };
        let search = self.trail.used();
        self.remember(search);
        let tag = self.tag(&rows);
        self.wishes.push_back(Wish::Drag(clip, tag));
    }

    /// What follows the mouse arrow: the name of what is going, or how many there are.
    fn tag(&self, rows: &[Row]) -> Tag {
        let (label, symbol) = match rows {
            [row] => (
                line::shown(&row.name),
                kind_symbol(Some(line::kind_of(row))),
            ),
            rows => {
                let count = line::number(rows.len() as u64);
                (format!("{count} {}", text().items), kind_symbol(None))
            }
        };
        let mut letters = self.letters.borrow_mut();
        let size = letter(self.zoom, LIST_TEXT);
        let (inside, side) = (self.px(SMALL), self.px(SYMBOL));
        let room = letters.measure(&label, size).wide().ceil() as i32 + 1;
        let room = room.min(self.px(TIP));
        let (w, h) = (inside * 3 + side + room, self.px(ROW));
        let mut dots = vec![0; (w * h) as usize];
        let area = Area::new(0, 0, w, h);
        let mut b = Brush {
            canvas: Canvas::new(&mut dots, w, h),
            letters: &mut letters,
            p: self.palette(),
            zoom: self.zoom,
        };
        let p = b.p;
        b.canvas.fill(area, p.field);
        b.outline(area, ROUND, HAIR, p.line);
        b.sign(Area::new(inside, 0, side, h), SYMBOL, symbol, p.muted);
        let place = Area::new(inside * 2 + side, 0, room, h);
        b.line(&label, place, Ink::new(LIST_TEXT, p.text));
        b.canvas.cut(area, self.px(ROUND) as f32, true);
        Tag { dots, size: (w, h) }
    }

    /// The outline and the half-transparent fill, in the same color the Windows version gives its own.
    pub fn draw_pull(&self, b: &mut Brush) {
        let Some(pull) = self.pull.as_ref().filter(|pull| pull.is_on) else {
            return;
        };
        let (list, now) = (self.places.list, self.on_list());
        let place = |(x, y): (f64, f64)| (list.x + x as i32, list.y + (y - self.top) as i32);
        let (from, to) = (place(pull.from), place(now));
        let area = Area::new(
            from.0.min(to.0),
            from.1.min(to.1),
            (from.0 - to.0).abs() + 1,
            (from.1 - to.1).abs() + 1,
        );
        let whole = b.canvas.clip;
        b.canvas.clip = area.meet(&whole);
        b.canvas.veil(b.p.accent, GLASS);
        b.canvas.clip = whole;
        b.outline(area, 0, HAIR, b.p.accent);
    }
}
