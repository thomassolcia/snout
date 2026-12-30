//! The drawing of an open menu and where each of its lines is. The measures and colors are those of Windows, in `window/popup.rs`.

use super::canvas::{Area, Canvas};
use super::letters::{Letters, Style, letter};
use super::menu::Command;
use super::signs::sign;
use snout::design::*;
use snout::palette::Palette;

/// How a line shows that it is in effect.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Mark {
    /// Does not show it, because it only does something.
    #[default]
    Never,
    /// Turns on and off.
    Check,
    /// One among several.
    Dot,
}

/// What happens with the chosen line.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Then {
    /// A separator.
    #[default]
    Rule,
    /// A notice in place of the lines the menu would have.
    Note,
    Do(Command),
    Open(Vec<Piece>),
}

/// A menu line.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Piece {
    /// With `&` before the letter that chooses it from the keyboard.
    pub label: String,
    /// The shortcut or, in favorites, the filter.
    pub keys: String,
    /// Zero for none.
    pub symbol: u16,
    pub mark: Mark,
    pub is_on: bool,
    pub is_off: bool,
    /// The one a double click does.
    pub is_first: bool,
    pub then: Then,
}

impl Piece {
    pub fn is_rule(&self) -> bool {
        self.then == Then::Rule
    }

    /// Whether it can be chosen.
    pub fn is_open(&self) -> bool {
        !self.is_off && matches!(self.then, Then::Do(_) | Then::Open(_))
    }

    fn style(&self) -> Style {
        if self.is_first {
            Style::Strong
        } else {
            Style::Plain
        }
    }

    /// The letter that chooses the line, in lowercase.
    pub fn letter(&self) -> Option<char> {
        let (label, at) = shown(&self.label);
        label[at?..].chars().next()?.to_lowercase().next()
    }
}

/// The text as it appears and where the letter that chooses it is. A real `&` comes doubled.
pub fn shown(label: &str) -> (String, Option<usize>) {
    let (mut out, mut at) = (String::new(), None);
    let mut letters = label.chars();
    while let Some(letter) = letters.next() {
        match letter {
            '&' => match letters.next() {
                Some('&') => out.push('&'),
                next => {
                    at = next.map(|_| out.len());
                    out.extend(next);
                }
            },
            _ => out.push(letter),
        }
    }
    (out, at)
}

const RULE: i32 = SMALL + HAIR;

pub struct Popup {
    pub pieces: Vec<Piece>,
    /// The pointed line.
    pub at: Option<usize>,
    /// The line of the submenu that is open.
    pub inside: Option<usize>,
    /// A number of its own, and where it should be in the window, at 100%.
    pub born: u32,
    pub corner: (i32, i32),
    /// The size it wants to be, not counting the screen's scale.
    pub size: (i32, i32),
    /// What it got, in screen pixels, and how much it has scrolled.
    pub room: (i32, i32),
    pub top: i32,
    /// The height of all the lines together.
    whole: i32,
    places: [i32; 3],
}

impl Popup {
    pub fn new(pieces: Vec<Piece>, letters: &mut Letters, zoom: u32) -> Self {
        let has_marks = pieces.iter().any(|piece| piece.mark != Mark::Never);
        let has_symbols = pieces.iter().any(|piece| piece.symbol != 0);
        let step = |is_there: bool| if is_there { SYMBOL + SMALL } else { 0 };
        let symbol = MARGIN + step(has_marks);
        let places = [MARGIN, symbol, symbol + step(has_symbols)];
        // The widths are measured at the size the letters will appear in, because they do not all grow equally.
        let letter = letter(zoom, LIST_TEXT);
        let mut wide = |text: &str, style| {
            let run = letters.measure_as(text, letter, style);
            (run.wide() * 120.0 / zoom as f32).ceil() as i32
        };
        let (mut label, mut keys) = (0, 0);
        for piece in &pieces {
            label = label.max(wide(&shown(&piece.label).0, piece.style()));
            let beside = match piece.then {
                Then::Open(_) => SYMBOL_SMALL,
                _ if piece.keys.is_empty() => 0,
                _ => wide(&piece.keys, Style::Plain),
            };
            keys = keys.max(beside);
        }
        let gap = if keys > 0 { EDGE } else { 0 };
        let size = (
            places[2] + label + gap + keys + MARGIN,
            pieces.iter().map(high).sum::<i32>() + TIGHT * 2,
        );
        Self {
            pieces,
            at: None,
            inside: None,
            born: 0,
            corner: (0, 0),
            size,
            room: (px(zoom, size.0), px(zoom, size.1)),
            top: 0,
            whole: px(zoom, size.1),
            places,
        }
    }

    /// Where each line is, in screen pixels, counting what has already scrolled.
    pub fn area(&self, at: usize, zoom: u32) -> Area {
        let above: i32 = self.pieces[..at].iter().map(high).sum();
        let top = px(zoom, TIGHT + above) - self.top;
        let below = px(zoom, TIGHT + above + high(&self.pieces[at])) - self.top;
        Area::new(0, top, self.room.0, below - top)
    }

    pub fn hit(&self, y: f32, zoom: u32) -> Option<usize> {
        (0..self.pieces.len()).find(|at| {
            let area = self.area(*at, zoom);
            y >= area.y as f32 && y < area.below() as f32 && !self.pieces[*at].is_rule()
        })
    }

    /// Scrolls until the pointed line shows whole.
    pub fn follow(&mut self, zoom: u32) {
        if let Some(at) = self.at {
            let edge = px(zoom, TIGHT);
            let area = self.area(at, zoom);
            self.roll((area.below() + edge - self.room.1).max(0));
            let area = self.area(at, zoom);
            self.roll((area.y - edge).min(0));
        }
    }

    pub fn roll(&mut self, by: i32) {
        self.top = (self.top + by).clamp(0, (self.whole - self.room.1).max(0));
    }

    /// The next line or the previous one that is not a separator. From the end it goes back to the start.
    pub fn step(&mut self, is_down: bool) {
        let count = self.pieces.len();
        let mut at = self.at;
        for _ in 0..count {
            let next = match (at, is_down) {
                (None, true) => 0,
                (None, false) => count - 1,
                (Some(at), true) => (at + 1) % count,
                (Some(at), false) => (at + count - 1) % count,
            };
            at = Some(next);
            if !self.pieces[next].is_rule() {
                self.at = at;
                return;
            }
        }
    }

    /// The line that has this letter, starting from the pointed one. `true` if it is the only one.
    pub fn find(&self, letter: char) -> Option<(usize, bool)> {
        let count = self.pieces.len();
        let start = self.at.map_or(0, |at| at + 1);
        let order = (0..count).map(|step| (start + step) % count);
        let has = |at: &usize| self.pieces[*at].letter() == Some(letter);
        let mut found = order.filter(has);
        Some((found.next()?, found.next().is_none()))
    }

    pub fn draw(
        &self,
        canvas: &mut Canvas,
        letters: &mut Letters,
        p: &Palette,
        zoom: u32,
        has_keys: bool,
    ) {
        let all = canvas.clip;
        let scale = |value: i32| px(zoom, value);
        let [mark_at, sign_at, label_at] = self.places;
        let hair = scale(HAIR).max(1);
        canvas.fill(all, p.back);
        canvas.outline(all, scale(ROUND) as f32, hair as f32, p.line);
        canvas.clip = Area::new(all.x, all.y + hair, all.w, all.h - hair * 2);
        for (at, piece) in self.pieces.iter().enumerate() {
            let area = self.area(at, zoom);
            if area.meet(&canvas.clip).h == 0 {
                continue;
            }
            let tight = scale(TIGHT);
            let body = Area::new(area.x + tight, area.y, area.w - tight * 2, area.h);
            if piece.is_rule() {
                let y = area.y + (area.h - hair) / 2;
                canvas.fill(Area::new(body.x, y, body.w, hair), p.line);
                continue;
            }
            let is_at = self.at == Some(at);
            let [back, ink, symbol, mark, keys] = colors(p, piece, is_at);
            if back != p.back {
                canvas.round(body, scale(ROUND) as f32, back);
            } else if is_at {
                // A disabled line does not change color, and someone moving with the keyboard would get lost on it.
                canvas.outline(body, scale(ROUND) as f32, hair as f32, p.line);
            }
            let cell = |left: i32| Area::new(scale(left), area.y, scale(SYMBOL), area.h);
            if piece.is_on {
                let shape = if piece.mark == Mark::Dot { DOT } else { CHECK };
                sign(canvas, cell(mark_at), scale(SYMBOL), shape, mark);
            }
            if piece.symbol != 0 {
                sign(canvas, cell(sign_at), scale(SYMBOL), piece.symbol, symbol);
            }
            let letter = letter(zoom, LIST_TEXT);
            let right = area.w - scale(MARGIN);
            let base = letters.base(area, letter);
            let left = scale(label_at) as f32;
            let (label, chosen) = shown(&piece.label);
            let run = letters.measure_as(&label, letter, piece.style());
            letters.draw(canvas, &run, letter, (left, base), |_| ink);
            // The underline of the letter only appears for someone using the keyboard.
            if let Some(start) = chosen.filter(|_| has_keys) {
                let len = label[start..].chars().next().map_or(0, char::len_utf8);
                let (from, to) = (run.at(start), run.at(start + len));
                let line = Area::new((left + from) as i32, base + hair, (to - from) as i32, hair);
                canvas.fill(line, ink);
            }
            if let Then::Open(_) = piece.then {
                let side = scale(SYMBOL_SMALL);
                sign(
                    canvas,
                    Area::new(right - side, area.y, side, area.h),
                    side,
                    NEXT,
                    symbol,
                );
            } else if !piece.keys.is_empty() {
                let run = letters.measure(&piece.keys, letter);
                let x = right as f32 - run.wide();
                letters.draw(canvas, &run, letter, (x, base), |_| keys);
            }
        }
        canvas.clip = all;
    }
}

fn high(piece: &Piece) -> i32 {
    if piece.is_rule() { RULE } else { ROW }
}

/// From a screen at 100% to the one in use, with the scale in 120ths.
pub fn px(zoom: u32, value: i32) -> i32 {
    (value * zoom as i32 + 60).div_euclid(120)
}

/// The colors of a line: the background, the text, the symbol, the mark and the shortcut.
fn colors(p: &Palette, piece: &Piece, is_at: bool) -> [u32; 5] {
    if !piece.is_open() {
        [p.back, p.muted, p.line, p.line, p.muted]
    } else if is_at {
        let front = p.on_chosen;
        [p.chosen, front, front, front, p.muted_on_chosen]
    } else {
        [p.back, p.text, p.muted, p.accent, p.muted]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(label: &str) -> Piece {
        Piece {
            label: label.to_owned(),
            then: Then::Do(Command::Search),
            ..Piece::default()
        }
    }

    fn popup() -> Popup {
        let mut letters = Letters::open("sans").unwrap();
        let pieces = vec![
            line("&Abrir"),
            Piece::default(),
            line("Mostr&ar"),
            line("Sair&"),
        ];
        Popup::new(pieces, &mut letters, 120)
    }

    #[test]
    fn arrows_skip_separators_and_wrap_around() {
        let mut menu = popup();
        let mut seen = Vec::new();
        for is_down in [true, true, true, true, false, false] {
            menu.step(is_down);
            seen.push(menu.at.unwrap());
        }
        assert_eq!(seen, [0, 2, 3, 0, 3, 2]);
    }

    #[test]
    fn repeated_letter_moves_from_one_line_to_the_other() {
        let mut menu = popup();
        assert_eq!(menu.find('a'), Some((0, false)));
        menu.at = Some(0);
        assert_eq!(menu.find('a'), Some((2, false)));
        assert_eq!(menu.find('z'), None);
    }

    #[test]
    fn menu_that_does_not_fit_scrolls_to_the_line() {
        let mut menu = popup();
        menu.room.1 = 40;
        for is_down in [true, true, true, true, false] {
            menu.step(is_down);
            menu.follow(120);
            let area = menu.area(menu.at.unwrap(), 120);
            assert!(area.y >= 0 && area.below() <= 40, "{area:?}");
            let middle = (area.y + area.h / 2) as f32;
            assert_eq!(menu.hit(middle, 120), menu.at);
        }
    }

    #[test]
    fn lines_leave_no_gap_at_any_scale() {
        let mut letters = Letters::open("sans").unwrap();
        for zoom in [120, 150, 180, 210, 240, 300] {
            let pieces = vec![line("um"), Piece::default(), line("dois"), line("três")];
            let menu = Popup::new(pieces, &mut letters, zoom);
            for at in 1..menu.pieces.len() {
                assert_eq!(menu.area(at - 1, zoom).below(), menu.area(at, zoom).y);
            }
            assert_eq!(menu.area(3, zoom).below() + px(zoom, TIGHT), menu.room.1);
        }
    }
}
