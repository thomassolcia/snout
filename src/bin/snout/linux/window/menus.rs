//! The open menus and what each of their lines does.

use super::*;

impl Window {
    /// The title lit on the bar, be it by the open menu or by the keyboard.
    pub fn open_title(&self) -> Option<usize> {
        match self.source {
            Source::Bar(at) if !self.menus.is_empty() => Some(at),
            _ => self.title_at,
        }
    }

    pub fn is_past_open(&self) -> bool {
        self.source == Source::Past && !self.menus.is_empty()
    }

    /// Whether the underlined letters show on the bar.
    pub fn shows_letters(&self) -> bool {
        self.title_at.is_some() || (self.has_menu_keys && matches!(self.source, Source::Bar(_)))
    }

    pub(super) fn open_menu(&mut self, pieces: Vec<Piece>, from: Area, side: Side, source: Source) {
        self.close_menus();
        (self.source, self.title_at) = (source, None);
        self.push_menu(pieces, self.real(from), side);
    }

    pub(super) fn push_menu(&mut self, pieces: Vec<Piece>, from: Area, side: Side) {
        let mut popup = Popup::new(pieces, &mut self.letters.borrow_mut(), self.zoom);
        if self.has_menu_keys {
            popup.step(true);
        }
        self.opened += 1;
        popup.born = self.opened;
        popup.corner = match side {
            Side::Below => (from.x, from.below()),
            Side::BelowRight => (from.right() - popup.size.0, from.below()),
            Side::Beside => (from.right(), from.y),
        };
        self.wishes.push_back(Wish::Open(from, side, popup.size));
        self.menus.push(popup);
        self.stale.push(true);
        self.is_dirty = true;
    }

    pub(super) fn close_menus(&mut self) {
        self.leave_menus(0);
        self.source = Source::Other;
    }

    /// Closes menus until `left` remain.
    pub(super) fn leave_menus(&mut self, left: usize) {
        if self.menus.len() > left {
            self.menus.truncate(left);
            self.stale.truncate(left);
            if let Some(popup) = self.menus.last_mut() {
                popup.inside = None;
            }
            self.wishes.push_back(Wish::Close(left));
            (self.linger, self.is_dirty) = (None, true);
        }
    }

    pub(super) fn open_bar(&mut self, at: usize) {
        let pieces = if at == menu::FAVORITES_IN_BAR {
            menu::starred(self, self.is_starred, favorites::load(&self.home).ok())
        } else {
            menu::pieces(self, menu::BAR[at])
        };
        if self.places.bar.is_empty() {
            // The hidden bar shows while one of its menus is open.
            self.title_at = Some(at);
            self.place();
        }
        let from = self
            .places
            .bar
            .get(at)
            .copied()
            .unwrap_or(self.places.field);
        self.open_menu(pieces, from, Side::Below, Source::Bar(at));
    }

    pub(super) fn open_past(&mut self) {
        let pieces = menu::past(self);
        // Comes out of the arrow, on the right side, which is where the click was.
        self.open_menu(pieces, self.places.past, Side::BelowRight, Source::Past);
    }

    /// The right-button menu. From the keyboard it comes out of the item, not of the mouse.
    pub(super) fn open_beside(&mut self, entries: &[menu::Entry], from: Option<Area>) {
        let here = Area::new(self.mouse.0 as i32, self.mouse.1 as i32, 1, 1);
        let pieces = menu::pieces(self, entries);
        self.open_menu(pieces, from.unwrap_or(here), Side::Below, Source::Other);
    }

    /// Where on screen the item the keyboard is on is.
    pub(super) fn row_area(&self) -> Area {
        let list = self.places.list;
        let at = self.choice.now.focus.unwrap_or(0);
        let (x, y) = self.corner(at);
        let y = y.clamp(list.y, list.below().max(list.y));
        Area::new(x + self.px(MARGIN), y, self.px(SYMBOL), self.row())
    }

    /// Opens the submenu of the pointed line in the top menu, if it has one.
    pub(super) fn open_inside(&mut self) -> bool {
        let Some(popup) = self.menus.last() else {
            return false;
        };
        let Some(at) = popup.at else { return false };
        let Then::Open(inside) = &popup.pieces[at].then else {
            return false;
        };
        let (inside, area) = (inside.clone(), popup.area(at, self.zoom));
        if let Some(popup) = self.menus.last_mut() {
            popup.inside = Some(at);
        }
        self.push_menu(inside, self.real(area), Side::Beside);
        true
    }

    /// Does what the pointed line of the top menu says.
    pub(super) fn take_piece(&mut self) {
        let Some(popup) = self.menus.last() else {
            return;
        };
        let Some(piece) = popup.at.map(|at| &popup.pieces[at]) else {
            return;
        };
        if !piece.is_open() {
            return;
        }
        match piece.then {
            Then::Do(command) => {
                self.close_menus();
                self.run(command);
            }
            _ => _ = self.open_inside(),
        }
    }

    /// Draws one of the open menus.
    pub fn draw_menu(&self, at: usize, dots: &mut [u32], is_clear: bool) {
        let popup = &self.menus[at];
        let (w, h) = popup.room;
        let mut canvas = Canvas::new(dots, w, h);
        let has_keys = self.has_menu_keys;
        let mut letters = self.letters.borrow_mut();
        popup.draw(
            &mut canvas,
            &mut letters,
            self.palette(),
            self.zoom,
            has_keys,
        );
        if is_clear {
            canvas.cut(Area::new(0, 0, w, h), self.px(ROUND) as f32, true);
        }
    }
}
