//! Where each part of the window goes and how it is drawn. The measures, the colors and the order of things are those of the Windows window.

use super::brush::{Brush, Ink, Lean};
use super::canvas::{Area, Canvas};
use super::field::Field;
use super::letters::{Style, letter};
use super::line::{self, COLUMNS, FOLDER, NAME, SIZE};
use super::menu::{self, kind_symbol};
use super::panel::Panel;
use super::popup::{px, shown};
use super::roll::Flow;
use super::signs;
use super::window::{Focus, Spot, Window};
use crate::branches::share;
use crate::cells::{Cells, Sides};
use crate::tastes::Taste;
use snout::design::*;
use snout::palette::{DARK, LIGHT, Palette};
use snout::protocol::Row;
use snout::text::{plain, text};

/// Where each part is, in screen pixels. What doesn't show has zero height.
#[derive(Debug, Default)]
pub struct Places {
    /// The frame, when it is ours.
    pub frame: Area,
    pub bar: Vec<Area>,
    /// The new version, at the other end of the bar.
    pub update: Area,
    /// The tabs and the button that opens another, while there is more than one.
    pub tabs: Vec<Area>,
    pub plus: Area,
    pub field: Area,
    /// The part of the field where you type.
    pub typed: Area,
    pub star: Area,
    pub past: Area,
    /// The filters that fit, and last the button that opens the whole list.
    pub filters: Vec<Area>,
    pub more: Area,
    /// The folder tree, to the left of the list.
    pub tree: Area,
    pub head: Area,
    pub columns: Vec<(usize, Area)>,
    pub list: Area,
    /// How the items are arranged in it and, in the grid, the measures of each one.
    pub flow: Flow,
    pub cells: Cells,
    /// The box where a name is changed, on top of the list.
    pub name: Area,
    pub track: Area,
    /// Where the list is moved sideways, when the columns don't fit.
    pub slide: Area,
    /// The preview pane, where the file appears in it and where what is known about the file goes.
    pub pane: Area,
    pub body: Area,
    pub about: Area,
    pub foot: Area,
}

/// How many filters to show to fit in `room`. If they don't all fit, there is room left for the button that opens the list.
fn fit(widths: &[i32], gap: i32, more: i32, room: i32) -> usize {
    let total: i32 = widths.iter().map(|w| w + gap).sum::<i32>() - gap;
    if total <= room {
        return widths.len();
    }
    let mut left = room - more;
    let is_in = |wide: &&i32| {
        left -= **wide + gap;
        left >= 0
    };
    widths.iter().take_while(is_in).count()
}

/// Whether it is one of those that share what is left of the list's width.
pub fn gives(column: usize) -> bool {
    column == NAME || column == FOLDER
}

/// The width of each column that shows. Name and folder share what is left over or what is missing, and the one being dragged stays as the user left it.
pub fn spread(
    widths: &[i32],
    is_shown: impl Fn(usize) -> bool,
    room: i32,
    held: Option<usize>,
) -> Vec<(usize, i32)> {
    let shown = (0..widths.len()).filter(|at| is_shown(*at));
    let mut out: Vec<(usize, i32)> = shown.map(|at| (at, widths[at])).collect();
    let mut spare = room - out.iter().map(|(_, wide)| wide).sum::<i32>();
    let can_give = |at: usize| gives(at) && held != Some(at);
    let giving: i32 = out.iter().filter(|c| can_give(c.0)).map(|c| c.1).sum();
    let mut left = giving;
    // The last one gets what the rounding of the others left.
    for (_, wide) in out.iter_mut().filter(|column| can_give(column.0)) {
        let part = if left == 0 {
            0
        } else {
            (i64::from(spare) * i64::from(*wide) / i64::from(left)) as i32
        };
        left -= *wide;
        let new = (*wide + part).max(COLUMN_LEAST.min(*wide));
        spare -= new - *wide;
        *wide = new;
    }
    out
}

/// The name of the window in the taskbar.
pub fn caption(search: &str) -> String {
    match search.trim() {
        "" => "Snout".to_owned(),
        search => format!("{search} - Snout"),
    }
}

/// The text of a field and, if `caret` says whether the caret is lit, also the caret and the selected part.
pub fn draw_typed(b: &mut Brush, field: &Field, area: Area, size: (i32, i32), caret: Option<bool>) {
    let p = b.p;
    let size = letter(b.zoom, size);
    let base = b.letters.base(area, size);
    let (up, down) = b.letters.heights(size);
    let left = area.x as f32 - field.slid;
    let run = b.letters.measure(&field.seen(), size);
    let marked = if caret.is_some() {
        let marked = field.marked();
        field.to_seen(marked.start)..field.to_seen(marked.end)
    } else {
        0..0
    };
    if !marked.is_empty() {
        let (from, to) = (left + run.at(marked.start), left + run.at(marked.end));
        let mark = Area::new(from as i32, base - up, (to - from).ceil() as i32, up + down);
        b.canvas.fill(mark, p.select);
    }
    let ink = |at: usize| {
        if marked.contains(&at) {
            p.on_select
        } else {
            p.text
        }
    };
    b.letters.draw(&mut b.canvas, &run, size, (left, base), ink);
    if caret == Some(true) && marked.is_empty() {
        let x = (left + run.at(field.to_seen(field.caret))).round() as i32;
        b.canvas
            .fill(Area::new(x, base - up, b.hair(), up + down), p.text);
    }
}

impl Window {
    pub fn palette(&self) -> &'static Palette {
        if self.theme.is_dark(self.settings.is_dark) {
            &DARK
        } else {
            &LIGHT
        }
    }

    pub fn px(&self, value: i32) -> i32 {
        px(self.zoom, value)
    }

    /// An area in screen pixels, at the size it would have at 100%, which is how the system counts.
    pub fn real(&self, area: Area) -> Area {
        let down = |value: i32| (value * 120).div_euclid(self.zoom as i32);
        let up = |value: i32| (value * 120 + self.zoom as i32 - 1).div_euclid(self.zoom as i32);
        let (x, y) = (down(area.x), down(area.y));
        Area::new(x, y, up(area.right()) - x, up(area.below()) - y)
    }

    /// The whole sheet.
    pub fn dots(&self) -> (i32, i32) {
        (self.px(self.size.0), self.px(self.size.1))
    }

    /// The height of a line of the list, which grows with its text and is never smaller than the icon.
    pub fn row(&self) -> i32 {
        let high = ROW * self.tastes.text as i32 / 100;
        self.px(high.max(SYMBOL + SMALL)).max(1)
    }

    /// The size of the list's text, in the form of the fractions in `design`.
    pub fn listed(&self) -> (i32, i32) {
        (LIST_TEXT.0 * self.tastes.text as i32, LIST_TEXT.1 * 100)
    }

    /// Puts everything in place.
    pub fn place(&mut self) {
        let mut borrowed = self.letters.borrow_mut();
        let letters = &mut *borrowed;
        let zoom = self.zoom;
        let s = |value: i32| px(zoom, value);
        let (w, h) = (s(self.size.0), s(self.size.1));
        let mut p = Places::default();
        let mut y = 0;
        let listed = letter(zoom, LIST_TEXT);
        // The menus go in our frame or, without it, in a line of their own.
        let has_bar = self.shows_bar();
        let mut x = s(TIGHT);
        if !self.is_framed && !self.is_full {
            p.frame = Area::new(0, 0, w, s(TITLE_BAR));
            y = p.frame.h;
            x = s(MARGIN + SYMBOL + TIGHT);
        } else if has_bar {
            y = s(ROW);
        }
        if has_bar {
            for title in text().bar {
                let wide = letters.measure(&shown(title).0, listed).wide().ceil() as i32;
                let area = Area::new(x, 0, wide + s(SMALL) * 2, y);
                x = area.right();
                p.bar.push(area);
            }
            if let Some(line) = self.update_line() {
                let wide = letters.measure(&line, listed).wide().ceil() as i32 + s(SMALL) * 2;
                let right = match p.frame.h {
                    0 => w - s(TIGHT),
                    _ => w - s(TITLE_BUTTON) * 3 - s(SMALL),
                };
                if right - wide >= x + s(SMALL) {
                    p.update = Area::new(right - wide, 0, wide, y);
                }
            }
        }
        y += if has_bar { s(TIGHT) } else { s(SMALL) };
        if self.has_strip() {
            (p.tabs, p.plus) = self.strip(y, w);
            y += s(ROW + TIGHT);
        }
        p.field = Area::new(s(MARGIN), y, w - s(MARGIN) * 2, s(FIELD));
        let button = |from_end: i32| {
            let right = p.field.right() - s(TIGHT) - from_end * s(FIELD_BUTTON);
            Area::new(
                right - s(FIELD_BUTTON),
                p.field.y,
                s(FIELD_BUTTON),
                p.field.h,
            )
        };
        (p.past, p.star) = (button(0), button(1));
        let left = p.field.x + s(MARGIN + SYMBOL + SMALL);
        p.typed = Area::new(left, p.field.y, p.star.x - s(TIGHT) - left, p.field.h);
        y += s(FIELD + SMALL);
        if self.settings.has_filters {
            let mut wide =
                |name: &str| letters.measure(name, listed).wide().ceil() as i32 + s(MARGIN) * 2;
            let widths = text().filters.map(|name| wide(&plain(name)));
            let more = wide(text().other_filters);
            let count = fit(&widths, s(TIGHT), more, w - s(MARGIN) * 2);
            let mut x = s(MARGIN);
            for wide in &widths[..count] {
                p.filters.push(Area::new(x, y, *wide, s(ROW)));
                x += wide + s(TIGHT);
            }
            if count < widths.len() {
                p.more = Area::new(x, y, more, s(ROW));
            }
            y += s(ROW + TIGHT);
        }
        let foot = if self.shows_foot() { s(ROW) } else { 0 };
        p.foot = Area::new(0, h - foot, w, foot);
        // From here down the tree, the list and the pane share the width.
        let leasts = [TREE_LEAST, PANE_LEAST, LIST_LEAST].map(s);
        let tree = self.has_folders().then(|| s(self.settings.tree));
        let pane = self.settings.has_pane.then(|| s(self.settings.pane));
        let [tree, pane] = share(w, tree, pane, leasts);
        let below = (p.foot.y - y).max(0);
        p.tree = Area::new(0, y, tree, below);
        p.pane = Area::new(w - pane, y, pane, below);
        let (start, w) = (tree, w - tree - pane);
        let is_grid = self.is_grid();
        p.head = Area::new(start, y, w, if is_grid { 0 } else { s(ROW) });
        y += p.head.h;
        let room = w - s(MARGIN);
        let widths: Vec<_> = self.widths().into_iter().map(s).collect();
        let is_shown = |at: usize| !is_grid && self.is_shown(at);
        let columns = spread(&widths, is_shown, room, self.held_column());
        let whole: i32 = columns.iter().map(|(_, wide)| wide).sum();
        let slide = if whole > room { s(MARGIN) } else { 0 };
        p.slide = Area::new(start, p.foot.y - slide, room, slide);
        p.list = Area::new(start, y, w, (p.slide.y - y).max(0));
        p.track = Area::new(start + room, p.list.y, s(MARGIN), p.list.h);
        self.left = self.left.clamp(0, (whole - room).max(0));
        self.whole = whole;
        let mut x = start - self.left;
        for (at, wide) in columns {
            p.columns.push((at, Area::new(x, p.head.y, wide, p.head.h)));
            x += wide;
        }
        let size = letter(zoom, self.listed());
        let (up, down) = letters.heights(size);
        p.flow = if is_grid {
            let sides = self.settings.look.sides();
            let sides = Sides {
                picture: s(sides.picture),
                icon: s(sides.icon),
            };
            p.cells = Cells::new(sides, room, up + down, s);
            Flow {
                columns: p.cells.columns,
                wide: p.cells.wide,
                high: p.cells.tall,
            }
        } else {
            Flow {
                columns: 1,
                wide: w,
                high: self.row(),
            }
        };
        let (up, down) = letters.heights(letter(zoom, LIST_TEXT));
        if let Some(panel) = &mut self.panel {
            panel.lay((p.foot.w, h), letters, zoom);
        }
        drop(borrowed);
        let old = std::mem::replace(&mut self.places, p);
        let new = &self.places;
        if old.flow.high > 0 && old.flow != new.flow {
            self.top = new.flow.moved(self.top, &old.flow);
        }
        if old.cells.picture != new.cells.picture {
            self.drop_pictures();
        }
        self.hold_folders();
        self.lay_pane(up + down);
        self.place_name();
    }

    /// The three buttons of our frame, from right to left: close, maximize and minimize.
    pub fn frame_buttons(&self) -> [Area; 3] {
        let (frame, wide) = (self.places.frame, self.px(TITLE_BUTTON));
        [1, 2, 3].map(|at| Area::new(frame.w - wide * at, 0, wide, frame.h))
    }

    /// The scroll bar, if the list doesn't fit whole.
    pub fn thumb(&self) -> Option<Area> {
        let track = self.places.track;
        let whole = self.places.flow.whole(self.view.total);
        let page = f64::from(track.h);
        if whole <= page || track.h == 0 {
            return None;
        }
        let high = (page * page / whole).max(f64::from(self.px(ROW))).min(page);
        let y = (page - high) * self.top / (whole - page);
        let wide = self.px(SCROLL);
        let x = track.x + (track.w - wide) / 2;
        Some(Area::new(x, track.y + y as i32, wide, high as i32))
    }

    /// The bottom one, if the columns don't fit.
    pub fn slider(&self) -> Option<Area> {
        let track = self.places.slide;
        if track.h == 0 || self.whole <= track.w {
            return None;
        }
        let part =
            |value: i32| (i64::from(value) * i64::from(track.w) / i64::from(self.whole)) as i32;
        let high = self.px(SCROLL);
        let y = track.y + (track.h - high) / 2;
        Some(Area::new(track.x + part(self.left), y, part(track.w), high))
    }

    /// Draws the whole window.
    pub fn draw(&self, dots: &mut [u32]) {
        let (w, h) = self.dots();
        let mut letters = self.letters.borrow_mut();
        let b = &mut Brush {
            canvas: Canvas::new(dots, w, h),
            letters: &mut letters,
            p: self.palette(),
            zoom: self.zoom,
        };
        let whole = b.canvas.clip;
        b.canvas.fill(whole, b.p.back);
        self.draw_list(b);
        self.draw_head(b);
        self.draw_bar(b);
        self.draw_strip(b);
        self.draw_field(b);
        self.draw_filters(b);
        self.draw_folders(b);
        self.draw_pane(b);
        self.draw_foot(b);
        self.draw_tip(b);
        self.draw_hints(b);
        if let Some(panel) = &self.panel {
            let at = |spot: Spot| match spot {
                Spot::Panel(at) => Some(at),
                _ => None,
            };
            panel.draw(b, at(self.hover), at(self.pressed), self.is_lit());
        }
        if !self.is_framed && !self.is_full && !self.is_wide {
            let hair = b.hair() as f32;
            b.canvas.outline(whole, 0.0, hair, b.p.line);
        }
    }

    fn draw_bar(&self, b: &mut Brush) {
        let p = b.p;
        let frame = self.places.frame;
        let ink = if self.is_active { p.text } else { p.muted };
        if frame.h > 0 {
            let side = b.px(SYMBOL);
            let place = (b.px(MARGIN), (frame.h - side) / 2);
            signs::icon(&mut b.canvas, place, side, None);
            let left = self.places.bar.last().map_or(0, Area::right) + b.px(SMALL);
            let right = match self.places.update {
                Area { w: 0, .. } => frame.w - b.px(TITLE_BUTTON) * 3,
                notice => notice.x,
            } - b.px(SMALL);
            // In the middle of the window, if the menus allow it.
            let run = b
                .letters
                .measure(&self.caption(), letter(self.zoom, LIST_TEXT));
            let middle = (frame.w - run.wide().ceil() as i32) / 2;
            let area = Area::new(middle.max(left), 0, right - middle.max(left), frame.h);
            if area.w > b.px(TITLE_BUTTON) {
                b.line(&self.caption(), area, Ink::new(LIST_TEXT, p.muted));
            }
            let spots = [Spot::Close, Spot::Most, Spot::Least];
            let most = if self.is_wide {
                signs::LESS
            } else {
                signs::MOST
            };
            let signs = [sign::CLOSE, most, signs::LEAST];
            for ((area, spot), symbol) in self.frame_buttons().into_iter().zip(spots).zip(signs) {
                if self.hover == spot && self.panel.is_none() {
                    let back = if self.pressed == spot {
                        p.chosen
                    } else {
                        p.hover
                    };
                    b.canvas.fill(area, back);
                }
                b.sign(area, SYMBOL_SMALL, symbol, ink);
            }
        }
        for (at, area) in self.places.bar.iter().enumerate() {
            let is_on = self.open_title() == Some(at);
            if is_on || self.hover == Spot::Bar(at) {
                let back = if is_on { p.chosen } else { p.hover };
                let high = b.px(ROW - TIGHT);
                let body = Area::new(area.x, area.y + (area.h - high) / 2, area.w, high);
                b.round(body, ROUND_SMALL, back);
            }
            let (title, chosen) = shown(text().bar[at]);
            let (x, _) = b.line(&title, *area, Ink::new(LIST_TEXT, ink).lean(Lean::Middle));
            if let Some(start) = chosen.filter(|_| self.shows_letters()) {
                let size = letter(self.zoom, LIST_TEXT);
                let run = b.letters.measure(&title, size);
                let end = start + title[start..].chars().next().map_or(0, char::len_utf8);
                let (from, to) = (x + run.at(start), x + run.at(end));
                let y = b.letters.base(*area, size) + b.hair();
                let line = Area::new(from as i32, y, (to - from) as i32, b.hair());
                b.canvas.fill(line, ink);
            }
        }
        if let Some(line) = self.update_line() {
            let area = self.places.update;
            if self.hover == Spot::Update {
                let high = b.px(ROW - TIGHT);
                let body = Area::new(area.x, area.y + (area.h - high) / 2, area.w, high);
                b.round(body, ROUND_SMALL, p.hover);
            }
            if area.w > 0 {
                b.line(&line, area, Ink::new(LIST_TEXT, ink).lean(Lean::Middle));
            }
        }
    }

    /// Where typing goes now: the name being changed or, with none, the search. With the text come its place and the size of the letters.
    pub fn pen(&self) -> (&Field, Area, (i32, i32)) {
        if let Some((field, typed)) = self.panel.as_ref().and_then(Panel::pen) {
            return (field, typed, SCREEN_TEXT);
        }
        let area = self.places.name;
        match &self.naming {
            Some(naming) => {
                let aside = self.px(TIGHT) + self.px(HAIR);
                let typed = Area::new(area.x + aside, area.y, area.w - aside * 2, area.h);
                (&naming.field, typed, self.listed())
            }
            None => (&self.field, self.places.typed, FIELD_TEXT),
        }
    }

    /// The box where the name is changed, on top of the name in the list and with the letters in the same place.
    fn name_box(&self) -> Option<Area> {
        let naming = self.naming.as_ref()?;
        let size = letter(self.zoom, self.listed());
        let (up, down) = self.letters.borrow_mut().heights(size);
        let line = up + down + self.px(THICK) * 2;
        if self.is_grid() {
            let area = self.name_area(naming.at);
            return Some(Area::new(area.x, area.y - self.px(THICK), area.w, line));
        }
        let (_, column) = self.places.columns.iter().find(|(at, _)| *at == NAME)?;
        let (row, y) = (self.row(), self.corner(naming.at).1);
        let start = self.cell(NAME, *column).x + self.px(SYMBOL + SMALL);
        let end = (column.right() - self.px(TIGHT)).max(start + self.px(NAME_LEAST));
        let aside = self.px(TIGHT) + self.px(HAIR);
        let high = line.min(row);
        let left = start - aside;
        Some(Area::new(left, y + (row - high) / 2, end - left, high))
    }

    pub fn place_name(&mut self) {
        self.places.name = self.name_box().unwrap_or_default();
    }

    /// Where this letter of the text being typed is, in window pixels.
    pub fn caret(&self, at: usize) -> f32 {
        let (field, area, size) = self.pen();
        let mut letters = self.letters.borrow_mut();
        let run = letters.measure(&field.seen(), letter(self.zoom, size));
        area.x as f32 + run.at(field.to_seen(at)) - field.slid
    }

    /// Which letter of the field is closest to the mouse.
    pub fn letter_at(&self, x: f32) -> usize {
        let (field, area, size) = self.pen();
        let mut letters = self.letters.borrow_mut();
        let seen = field.seen();
        let run = letters.measure(&seen, letter(self.zoom, size));
        field.real_at(run.near(x - area.x as f32 + field.slid, seen.len()))
    }

    /// Scrolls the field's text until the caret shows.
    pub fn slide_field(&mut self) {
        let (field, area, size) = self.pen();
        let room = (area.w - self.px(THICK)) as f32;
        let (caret, end) = {
            let mut letters = self.letters.borrow_mut();
            let seen = field.seen();
            let run = letters.measure(&seen, letter(self.zoom, size));
            (run.at(field.to_seen(field.caret)), run.at(seen.len()))
        };
        let slid = field.slid.min(caret).max(caret - room);
        self.pen_mut().slid = slid.min((end - room).max(0.0)).max(0.0).floor();
    }

    fn draw_name_box(&self, b: &mut Brush) {
        if self.naming.is_none() {
            return;
        }
        let (area, (field, typed, size)) = (self.places.name, self.pen());
        b.round(area, ROUND_SMALL, b.p.field);
        b.outline(area, ROUND_SMALL, HAIR, b.p.accent);
        let clip = b.canvas.clip;
        let hair = b.hair();
        b.canvas.clip =
            Area::new(typed.x - hair, typed.y, typed.w + hair * 2, typed.h).within(clip);
        draw_typed(b, field, typed, size, Some(self.is_lit()));
        b.canvas.clip = clip;
    }

    fn draw_field(&self, b: &mut Brush) {
        let p = b.p;
        let places = &self.places;
        let area = places.field;
        let has_focus = self.has_focus(Focus::Field);
        b.field(area, has_focus);
        let lens = Area::new(area.x + b.px(MARGIN), area.y, b.px(SYMBOL), area.h);
        b.sign(lens, SYMBOL, SEARCH, p.muted);

        let size = letter(self.zoom, FIELD_TEXT);
        let base = b.letters.base(area, size);
        let clip = b.canvas.clip;
        b.canvas.clip = Area {
            w: places.typed.w + b.px(TIGHT),
            ..places.typed
        };
        if self.field.text.is_empty() {
            // The caret goes before the hint, not on top of its first letter.
            let left = places.typed.x as f32 + (b.hair() + b.px(THICK)) as f32;
            let run = b.letters.measure(&self.hint(), size);
            b.letters
                .draw(&mut b.canvas, &run, size, (left, base), |_| p.muted);
        }
        // The selected part stays in view with the keyboard somewhere else.
        let is_lit = has_focus && self.is_lit();
        draw_typed(b, &self.field, places.typed, FIELD_TEXT, Some(is_lit));
        b.canvas.clip = clip;

        let star = if self.is_starred { STAR_FULL } else { STAR };
        let ink = if self.is_starred { p.accent } else { p.muted };
        let is_open = self.is_past_open();
        for (area, spot, symbol, side, ink, is_on) in [
            (places.star, Spot::Star, star, SYMBOL, ink, false),
            (
                places.past,
                Spot::Past,
                DOWN,
                SYMBOL_SMALL,
                p.muted,
                is_open,
            ),
        ] {
            if is_on || self.hover == spot {
                let high = b.px(FIELD_BUTTON);
                let body = Area::new(area.x, area.y + (area.h - high) / 2, area.w, high);
                b.round(body, ROUND_SMALL, p.chosen);
            }
            b.sign(area, side, symbol, ink);
        }
    }

    fn draw_filters(&self, b: &mut Brush) {
        let p = b.p;
        let on = menu::filter_place(self.kind);
        for (at, area) in self.places.filters.iter().enumerate() {
            let is_on = at == on;
            self.draw_filter(
                b,
                *area,
                &plain(text().filters[at]),
                is_on,
                Spot::Filter(at),
            );
            if is_on && self.has_focus(Focus::Filters) {
                b.outline(*area, ROUND, HAIR, p.accent);
            }
        }
        let more = self.places.more;
        if more.h > 0 {
            // The filter that didn't fit is still lit, on the button that leads to it.
            let is_on = on >= self.places.filters.len();
            self.draw_filter(b, more, text().other_filters, is_on, Spot::More);
            if is_on && self.has_focus(Focus::Filters) {
                b.outline(more, ROUND, HAIR, p.accent);
            }
        }
    }

    fn draw_filter(&self, b: &mut Brush, area: Area, name: &str, is_on: bool, spot: Spot) {
        let p = b.p;
        if is_on || self.hover == spot {
            b.round(area, ROUND, if is_on { p.chosen } else { p.hover });
        }
        let ink = if is_on { p.on_chosen } else { p.muted };
        b.line(name, area, Ink::new(LIST_TEXT, ink).lean(Lean::Middle));
    }

    fn draw_head(&self, b: &mut Brush) {
        let p = b.p;
        let head = self.places.head;
        if head.h == 0 {
            return;
        }
        let clip = std::mem::replace(&mut b.canvas.clip, head);
        b.canvas.fill(head, p.back);
        for (at, area) in &self.places.columns {
            let order = self.order_of(*at);
            let is_order = order.is_some();
            let is_over = self.hover == Spot::Column(*at);
            let ink = if is_order || is_over { p.text } else { p.muted };
            let mut cell = self.cell(*at, *area);
            let arrow = b.px(SYMBOL_SMALL);
            if is_order {
                cell.w -= arrow + b.px(TIGHT);
                if *at == SIZE {
                    cell.x += arrow + b.px(TIGHT);
                }
            }
            let ink = Ink::new(LIST_TEXT, ink).lean(lean(*at));
            let (x, wide) = b.line(&self.title_of(*at), cell, ink);
            if let Some(is_down) = order {
                let x = if *at == SIZE {
                    x as i32 - arrow - b.px(TIGHT)
                } else {
                    (x + wide) as i32 + b.px(TIGHT)
                };
                let symbol = if is_down { DOWN } else { UP };
                let place = Area::new(x, area.y, arrow, area.h);
                b.sign(place, SYMBOL_SMALL, symbol, p.muted);
            }
            let inset = b.px(SMALL);
            let line = Area::new(
                area.right() - b.hair(),
                area.y + inset,
                b.hair(),
                area.h - inset * 2,
            );
            b.canvas.fill(line, p.line);
        }
        let hair = b.hair();
        b.canvas
            .fill(Area::new(head.x, head.below() - hair, head.w, hair), p.line);
        b.canvas.clip = clip;
    }

    /// The place of the text in a column. The name's starts further in, aligned with the search field.
    pub fn cell(&self, column: usize, area: Area) -> Area {
        let (left, right) = (if column == NAME { MARGIN } else { SMALL }, SMALL);
        let left = self.px(left);
        Area::new(
            area.x + left,
            area.y,
            area.w - left - self.px(right),
            area.h,
        )
    }

    fn draw_list(&self, b: &mut Brush) {
        let p = b.p;
        let (list, row) = (self.places.list, self.row());
        let whole = std::mem::replace(&mut b.canvas.clip, list);
        let seen = self.places.flow.visible(self.top, list.h);
        for at in seen.start..seen.end.min(self.view.total) {
            if self.is_grid() {
                self.draw_cell(b, at);
                continue;
            }
            let y = self.corner(at).1;
            let tight = b.px(TIGHT);
            let wide = self.places.track.x - list.x - tight;
            let body = Area::new(list.x + tight, y, wide, row - b.hair());
            let is_chosen = self.choice.now.items.has(at);
            let is_over = self.hover == Spot::Row(at);
            if at % 2 == 1 && !is_chosen && !is_over && self.tastes.has(Taste::Stripes) {
                b.canvas.fill(Area::new(list.x, y, list.w, row), p.stripe);
            }
            if is_chosen || is_over {
                b.round(body, ROUND, if is_chosen { p.chosen } else { p.hover });
            }
            if is_chosen {
                let inset = b.px(SMALL);
                let bar = Area::new(body.x, y + inset, b.px(BAR), body.h - inset * 2);
                b.round(bar, THICK, p.accent);
            }
            if self.is_pointed(at) {
                b.outline(body, ROUND, HAIR, p.accent);
            }
            if let Some(item) = self.view.row(at) {
                self.draw_row(b, item, y, is_chosen);
            }
        }
        if self.view.total == 0 {
            self.draw_empty(b);
        }
        self.draw_name_box(b);
        self.draw_pull(b);
        b.canvas.clip = whole;
        for (thumb, spot) in [(self.thumb(), Spot::Track), (self.slider(), Spot::Slide)] {
            if let Some(thumb) = thumb {
                let is_on = self.hover == spot || self.pressed == spot;
                let ink = if is_on { p.muted } else { p.line };
                b.round(thumb, SCROLL / 2, ink);
            }
        }
    }

    /// Whether the keyboard outline shows on this item. With a single item, the color of the line already says where the keyboard is. With several, or with Ctrl and arrows, it doesn't.
    pub fn is_pointed(&self, at: u32) -> bool {
        let choice = &self.choice.now;
        choice.focus == Some(at)
            && self.has_focus(Focus::List)
            && choice.items.only() != Some(at)
            && !self.is_framing()
    }

    fn draw_row(&self, b: &mut Brush, item: &Row, y: i32, is_chosen: bool) {
        let p = b.p;
        let (front, muted) = if is_chosen {
            (p.on_chosen, p.muted_on_chosen)
        } else {
            (p.text, p.muted)
        };
        let row = self.row();
        let marks = line::marks(item, &self.query);
        let facts = self.facts(item);
        for (at, area) in &self.places.columns {
            let mut area = self.cell(*at, Area { y, h: row, ..*area });
            if *at == NAME {
                let side = b.px(SYMBOL);
                let place = Area::new(area.x, y, side, row);
                let symbol = kind_symbol(Some(line::kind_of(item)));
                b.sign(place, SYMBOL, symbol, muted);
                area.x += side + b.px(SMALL);
                area.w -= side + b.px(SMALL);
            }
            let text = match at.checked_sub(COLUMNS) {
                Some(at) => facts.get(at).cloned().unwrap_or_default(),
                None => line::cell(item, *at),
            };
            if text.is_empty() || area.w <= 0 {
                continue;
            }
            let marks = marks.get(*at).map_or(&[][..], Vec::as_slice);
            let color = if *at == NAME { front } else { muted };
            let ink = Ink::new(self.listed(), color).lean(lean(*at));
            b.marked(&text, area, ink, marks);
        }
    }

    /// The snout and the reason there is nothing.
    fn draw_empty(&self, b: &mut Brush) {
        let why = self.explanation();
        if why.is_empty() {
            return;
        }
        let (list, side) = (self.places.list, b.px(EMPTY));
        let room = list.w - b.px(EDGE) * 2;
        let lines = b
            .letters
            .wrap(&why, letter(self.zoom, LIST_TEXT), room as f32);
        let high = side + b.px(MARGIN) + b.px(LINE) * lines.len() as i32;
        let mut y = list.y + ((list.h - high) / 2).max(0);
        let left = list.x + (list.w - side) / 2;
        signs::icon(&mut b.canvas, (left, y), side, Some(b.p.muted));
        y += side + b.px(MARGIN);
        for line in lines {
            let area = Area::new(list.x + b.px(EDGE), y, room, b.px(LINE));
            let ink = Ink::new(LIST_TEXT, b.p.muted).lean(Lean::Middle);
            b.line(&line, area, ink);
            y += b.px(LINE);
        }
    }

    fn draw_foot(&self, b: &mut Brush) {
        let foot = self.places.foot;
        if foot.h == 0 {
            return;
        }
        b.canvas.fill(foot, b.p.back);
        b.canvas
            .fill(Area::new(0, foot.y, foot.w, b.hair()), b.p.line);
        let area = Area::new(b.px(MARGIN), foot.y, foot.w - b.px(MARGIN) * 2, foot.h);
        b.line(&self.note(), area, Ink::new(LIST_TEXT, b.p.muted));
    }

    /// The width at which everything seen of a column fits whole, in pixels of a screen at 100%.
    pub fn snug(&self, column: usize) -> i32 {
        let mut letters = self.letters.borrow_mut();
        let size = letter(self.zoom, self.listed());
        let title = letters.measure(&self.title_of(column), letter(self.zoom, LIST_TEXT));
        let mut wide = title.wide() + self.px(SYMBOL_SMALL + TIGHT) as f32;
        for row in &self.view.rows {
            let cell = match column.checked_sub(COLUMNS) {
                Some(at) => self.facts(row).into_iter().nth(at).unwrap_or_default(),
                None => line::cell(row, column),
            };
            let icon = if column == NAME {
                self.px(SYMBOL + SMALL)
            } else {
                0
            };
            wide = wide.max(letters.measure_as(&cell, size, Style::Plain).wide() + icon as f32);
        }
        (wide * 120.0 / self.zoom as f32).ceil() as i32 + MARGIN + SMALL
    }
}

fn lean(column: usize) -> Lean {
    if column == SIZE {
        Lean::Right
    } else {
        Lean::Left
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_that_do_not_fit_give_way_to_the_button() {
        assert_eq!(fit(&[50, 50, 50], 4, 30, 158), 3);
        assert_eq!(fit(&[50, 50, 50], 4, 30, 157), 2);
        assert_eq!(fit(&[50, 50, 50], 4, 30, 100), 1);
        assert_eq!(fit(&[50, 50, 50], 4, 30, 10), 0);
    }

    #[test]
    fn name_and_folder_share_what_is_left() {
        let all = |at: usize| at < 5;
        let sum = |columns: &[(usize, i32)]| columns.iter().map(|c| c.1).sum::<i32>();
        let wide = spread(&line::WIDTHS, all, 1400, None);
        assert_eq!(sum(&wide), 1400);
        assert_eq!([wide[2].1, wide[3].1, wide[4].1], [130, 96, 150]);
        assert!(wide[0].1 > 340 && wide[1].1 > 300);
        // When squeezed, the list goes past the window instead of hiding the names.
        let tight = spread(&line::WIDTHS, all, 500, None);
        assert_eq!([tight[0].1, tight[1].1], [COLUMN_LEAST; 2]);
        assert!(sum(&tight) > 500);
        // The one being dragged stays where the mouse left it.
        let mut widths = line::WIDTHS;
        widths[NAME] = 500;
        let held = spread(&widths, all, 1400, Some(NAME));
        assert_eq!((held[0].1, sum(&held)), (500, 1400));
        // Without the folder, the name gets it all.
        let alone = spread(&line::WIDTHS, |at| at != FOLDER && at < 5, 1000, None);
        assert_eq!((alone[0].1, sum(&alone)), (1000 - 376, 1000));
    }
}
