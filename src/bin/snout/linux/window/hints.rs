//! The searches from the history that start with what is being typed, below the field.
//!
//! They must not get in the way of whoever already knows what they want. They only show when typing stops for an instant, Enter only picks one the arrows pointed at, and Esc dismisses them until the field is emptied. The keyboard stays in the field the whole time, and so the list is drawn in the window itself: a system menu would take the keys for itself.

use super::super::brush::{Brush, Ink};
use super::typing::sym;
use super::*;

#[derive(Default)]
pub(super) struct Hints {
    pub all: Vec<String>,
    /// The one that is lit, and whether the arrows were what lit it. A mouse resting where the list opened can't decide what Enter does.
    pub at: Option<usize>,
    pub by_keys: bool,
    /// Where the mouse was when the list opened.
    rest: (f32, f32),
    /// Whether the change arriving at the field comes from someone typing. Pasting, undoing and picking a search don't call the list.
    pub is_typing: bool,
    is_dismissed: bool,
    /// When it shows up, if nothing else is typed until then.
    pub due: Option<Instant>,
}

impl Window {
    /// The text of the field changed.
    pub(super) fn hint_typed(&mut self) {
        let is_typing = std::mem::take(&mut self.hints.is_typing);
        if self.field.text.is_empty() || !is_typing {
            self.hints.is_dismissed = false;
            return self.close_hints();
        }
        if self.hints.is_dismissed || !self.tastes.has(Taste::Suggest) {
            return;
        }
        if self.hints.all.is_empty() {
            self.hints.due = Some(Instant::now() + history::PAUSE);
        } else {
            self.show_hints();
        }
    }

    /// Shows the ones that fit the current text, or removes the list if none does.
    pub(super) fn show_hints(&mut self) {
        let was_open = !self.hints.all.is_empty();
        let all = history::suggestions(&history::load(&self.home), &self.asked);
        self.close_hints();
        if self.can_hint() {
            self.hints.rest = if was_open {
                self.hints.rest
            } else {
                self.mouse
            };
            self.hints.all = all;
        }
    }

    /// Whether the keyboard is still in the field, with nothing on top.
    fn can_hint(&self) -> bool {
        self.has_focus(Focus::Field) && self.menus.is_empty() && self.naming.is_none()
    }

    /// The list doesn't stay behind when the user goes somewhere else.
    pub(super) fn check_hints(&mut self) {
        let is_there = !self.hints.all.is_empty() || self.hints.due.is_some();
        if is_there && !self.can_hint() {
            self.close_hints();
        }
    }

    pub(super) fn close_hints(&mut self) {
        self.is_dirty |= !self.hints.all.is_empty();
        self.hints.due = None;
        self.hints.all = Vec::new();
        (self.hints.at, self.hints.by_keys) = (None, false);
    }

    /// A key with the list on screen. Returns whether it belonged to the list.
    pub(super) fn key_in_hints(&mut self, key: &Pressed) -> bool {
        if self.hints.all.is_empty() || key.ctrl || key.alt || key.shift || key.logo {
            return false;
        }
        let chosen = self.hints.at.filter(|_| self.hints.by_keys);
        match (key.sym, chosen) {
            (sym::DOWN | sym::UP, _) => {
                let count = self.hints.all.len();
                self.hints.by_keys = true;
                self.hints.at = history::step(chosen, key.sym == sym::DOWN, count);
            }
            (sym::ESC, _) => {
                self.close_hints();
                self.hints.is_dismissed = true;
            }
            (sym::ENTER | sym::TAB, Some(at)) => self.take_hint(at),
            (sym::ENTER | sym::TAB | sym::PAGE_UP | sym::PAGE_DOWN, _) => {
                self.close_hints();
                return false;
            }
            _ => return false,
        }
        true
    }

    pub(super) fn take_hint(&mut self, at: usize) {
        let search = self.hints.all.get(at).cloned();
        self.close_hints();
        if let Some(search) = search {
            self.write(&search);
        }
    }

    /// The mouse moved. Opening the list under it isn't anyone pointing.
    pub(super) fn point_hint(&mut self) {
        if let Spot::Hint(at) = self.hover
            && self.mouse != self.hints.rest
        {
            self.hints.rest = self.mouse;
            self.is_dirty |= self.hints.at.replace(at) != Some(at);
            self.hints.by_keys = false;
        }
    }

    /// Where each one is, and the frame around them.
    pub(super) fn hint_areas(&self) -> (Area, Vec<Area>) {
        let field = self.places.field;
        let (row, tight) = (self.px(ROW), self.px(TIGHT));
        let count = self.hints.all.len() as i32;
        let wide = self.px(HINTS_WIDE).min(field.w);
        let y = field.below() + self.px(THICK);
        let whole = Area::new(field.x, y, wide, row * count + tight * 2);
        let inside = whole.inset(tight);
        let each = |at| Area::new(inside.x, inside.y + row * at, inside.w, row);
        (whole, (0..count).map(each).collect())
    }

    /// What is under the mouse, if it is on the list.
    pub(super) fn hint_spot(&self, x: f32, y: f32) -> Option<Spot> {
        if self.hints.all.is_empty() {
            return None;
        }
        let (whole, rows) = self.hint_areas();
        let row = rows.iter().position(|area| area.has(x, y));
        let edge = whole.has(x, y).then_some(Spot::Sheet);
        row.map(Spot::Hint).or(edge)
    }

    pub fn draw_hints(&self, b: &mut Brush) {
        if self.hints.all.is_empty() {
            return;
        }
        let p = b.p;
        let (whole, rows) = self.hint_areas();
        b.round(whole, ROUND, p.back);
        b.outline(whole, ROUND, HAIR, p.line);
        for (at, (search, area)) in self.hints.all.iter().zip(rows).enumerate() {
            let (front, muted) = if self.hints.at == Some(at) {
                b.round(area, ROUND_SMALL, p.chosen);
                (p.on_chosen, p.muted_on_chosen)
            } else {
                (p.text, p.muted)
            };
            // The symbol and the text go under the magnifying glass and the field's text.
            let side = b.px(SYMBOL);
            let left = whole.x + b.px(MARGIN);
            b.sign(
                Area {
                    x: left,
                    w: side,
                    ..area
                },
                SYMBOL,
                sign::HISTORY,
                muted,
            );
            let left = left + side + b.px(SMALL);
            let line = Area::new(left, area.y, area.right() - b.px(SMALL) - left, area.h);
            let marks = history::found(search, &self.asked);
            b.marked(search, line, Ink::new(LIST_TEXT, front), &marks);
        }
    }
}
