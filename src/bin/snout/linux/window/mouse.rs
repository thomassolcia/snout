//! What the mouse does in each part of the window.

use super::super::panel::Place;
use super::super::view::gives;
use super::tabs::tab_of;
use super::*;
use crate::shelf::Tabbing;

impl Window {
    /// The column being dragged.
    pub fn held_column(&self) -> Option<usize> {
        match self.pressed {
            Spot::Split(at) => Some(at),
            _ => None,
        }
    }

    pub fn has_focus(&self, focus: Focus) -> bool {
        self.is_active && self.focus == focus && self.panel.is_none() && self.title_at.is_none()
    }

    pub(super) fn spot(&self) -> Spot {
        let ((x, y), p) = (self.mouse, &self.places);
        let is_ours = !self.is_framed && !self.is_full;
        if is_ours && !self.is_wide {
            let ((w, h), side) = (self.dots(), self.px(GRIP) as f32);
            let mut edges = 0;
            for (is_near, bit) in [
                (y < side, edge::TOP),
                (y >= h as f32 - side, edge::BELOW),
                (x < side, edge::LEFT),
                (x >= w as f32 - side, edge::RIGHT),
            ] {
                edges |= if is_near { bit } else { 0 };
            }
            if edges != 0 {
                return Spot::Edge(edges);
            }
        }
        let find = |all: &[Area]| all.iter().position(|area| area.has(x, y));
        if is_ours && let Some(at) = find(&self.frame_buttons()) {
            return [Spot::Close, Spot::Most, Spot::Least][at];
        }
        if let Some(panel) = &self.panel {
            return match panel.hit(x, y) {
                Some(at) => Spot::Panel(at),
                None if panel.area.has(x, y) => Spot::Sheet,
                None if p.frame.has(x, y) => Spot::Frame,
                None => Spot::Behind,
            };
        }
        if let Some(spot) = self.hint_spot(x, y) {
            return spot;
        }
        if let Some(at) = find(&p.bar) {
            return Spot::Bar(at);
        }
        if p.update.has(x, y) {
            return Spot::Update;
        }
        if let Some(spot) = self.strip_spot(x, y) {
            return spot;
        }
        if let Some(spot) = self.folders_spot(x, y) {
            return spot;
        }
        if let Some(at) = find(&p.filters) {
            return Spot::Filter(at);
        }
        for (area, spot) in [
            (p.frame, Spot::Frame),
            (p.star, Spot::Star),
            (p.past, Spot::Past),
            (p.field, Spot::Field),
            (p.more, Spot::More),
            (p.track, Spot::Track),
            (p.slide, Spot::Slide),
            (
                Area {
                    w: self.px(SMALL),
                    ..p.pane
                },
                Spot::Grip,
            ),
            (self.page_track(), Spot::Rail),
        ] {
            if area.has(x, y) {
                return spot;
            }
        }
        if p.head.has(x, y) {
            let near = self.px(SPLIT) as f32;
            let split = |area: &Area| (x - area.right() as f32).abs() <= near;
            let split = p.columns.iter().rev().find(|(_, area)| split(area));
            let over = p.columns.iter().find(|(_, area)| area.has(x, y));
            return match (split, over) {
                (Some((at, _)), _) => Spot::Split(*at),
                (_, Some((at, _))) => Spot::Column(*at),
                _ => Spot::Nothing,
            };
        }
        if self.naming.is_some() && p.name.has(x, y) && p.list.has(x, y) {
            return Spot::Name;
        }
        if p.pane.has(x, y) {
            let is_text = self.pane.page.is_some() && p.body.has(x, y);
            return if is_text { Spot::Page } else { Spot::Pane };
        }
        if p.list.has(x, y) {
            let (left, top) = (x - p.list.x as f32, y - p.list.y as f32);
            let at = p.flow.hit(f64::from(left), f64::from(top) + self.top);
            let at = at.filter(|at| *at < self.view.total);
            return match at.filter(|at| self.item_area(*at).has(x, y)) {
                Some(at) => Spot::Row(at),
                None => Spot::Blank,
            };
        }
        Spot::Nothing
    }

    pub(super) fn moved(&mut self, layer: Layer, x: f32, y: f32) {
        let zoom = self.zoom as f32 / 120.0;
        self.over = Some(layer);
        if layer > 0 {
            return self.moved_in_menu(layer, y * zoom);
        }
        self.mouse = (x * zoom, y * zoom);
        match self.pressed {
            Spot::Track => self.drag_track(),
            Spot::Slide => self.drag_slide(),
            Spot::Split(column) => self.drag_split(column),
            Spot::Grip => self.drag_grip(),
            Spot::TreeGrip => self.drag_folders_grip(),
            Spot::TreeTrack => self.drag_folders(),
            Spot::Rail => self.drag_rail(),
            Spot::Page if self.click.as_ref().is_none_or(|c| c.count == 1) => {
                let (at, y) = (self.letter_in_page(), self.mouse.1 as i32);
                self.pull_page(at, y);
            }
            Spot::Field | Spot::Name | Spot::Panel(_) if self.is_pulling() => {
                let at = self.letter_at(self.mouse.0);
                if at != self.pen().0.caret && self.click.as_ref().is_none_or(|c| c.count == 1) {
                    self.pen_mut().go(at, true);
                    self.wrote();
                }
            }
            Spot::Row(_) | Spot::Blank => self.pull(),
            _ => {}
        }
        self.look();
        self.point_hint();
    }

    /// Whether the mouse is selecting the text of a field.
    fn is_pulling(&self) -> bool {
        match self.pressed {
            Spot::Panel(at) => self.is_input(at),
            spot => matches!(spot, Spot::Field | Spot::Name),
        }
    }

    fn is_input(&self, at: usize) -> bool {
        let kind = self.panel.as_ref().and_then(|panel| panel.kind(at));
        matches!(kind, Some(Place::Input(_)))
    }

    /// Updates what is lit and the cursor, after the mouse or the list moves.
    pub(super) fn look(&mut self) {
        let is_held = matches!(
            self.pressed,
            Spot::Track
                | Spot::Slide
                | Spot::Split(_)
                | Spot::Field
                | Spot::Name
                | Spot::Grip
                | Spot::TreeGrip
                | Spot::TreeTrack
                | Spot::Page
                | Spot::Rail
        ) || self.is_pulling();
        // Under the rectangle nothing lights up.
        let spot = match self.is_framing() {
            true => Spot::Blank,
            false if is_held => self.pressed,
            false => self.spot(),
        };
        self.is_dirty |= std::mem::replace(&mut self.hover, spot) != spot;
        // With a menu of the bar open, passing over another title switches menus.
        if let (Source::Bar(open), Spot::Bar(at)) = (self.source, spot)
            && !self.menus.is_empty()
            && open != at
        {
            self.has_menu_keys = false;
            self.open_bar(at);
        }
        let cursor = match spot {
            Spot::Field | Spot::Name | Spot::Page => Cursor::Text,
            Spot::Panel(at) if self.is_input(at) => Cursor::Text,
            Spot::Split(_) | Spot::Grip | Spot::TreeGrip => Cursor::Column,
            Spot::Edge(edges) => Cursor::Edge(edges),
            Spot::Row(_) if self.tastes.has(Taste::OneClick) => Cursor::Hand,
            _ => Cursor::Arrow,
        };
        self.point_with(cursor);
        self.follow_tip();
    }

    pub(super) fn point_with(&mut self, cursor: Cursor) {
        if self.cursor.replace(cursor) != Some(cursor) {
            self.wishes.push_back(Wish::Cursor(cursor));
        }
    }

    pub(super) fn moved_in_menu(&mut self, layer: Layer, y: f32) {
        self.point_with(Cursor::Arrow);
        self.is_dirty |= std::mem::take(&mut self.hover) != Spot::Nothing;
        // Whoever reached the submenu passed over other lines on the way. The one that opened it lights up again.
        for (at, popup) in self.menus.iter_mut().enumerate().take(layer - 1) {
            if popup.at != popup.inside {
                (popup.at, self.stale[at], self.linger) = (popup.inside, true, None);
            }
        }
        let Some(popup) = self.menus.get_mut(layer - 1) else {
            return;
        };
        let at = popup.hit(y, self.zoom);
        if at.is_none() || at == popup.at {
            return;
        }
        popup.at = at;
        self.stale[layer - 1] = true;
        self.has_menu_keys = false;
        // Going back to the line that opened the submenu doesn't close it.
        self.linger = (at != popup.inside).then(|| (Instant::now() + LINGER, layer));
    }

    /// The mouse rested on a line: the submenu that was open goes away, and this line's comes in.
    pub(super) fn lingered(&mut self, layer: Layer) {
        self.linger = None;
        if self.menus.len() < layer {
            return;
        }
        self.leave_menus(layer);
        if self.menus[layer - 1].at.is_some() {
            self.open_inside();
        }
    }

    pub(super) fn left(&mut self) {
        self.over = None;
        self.drop_tip();
        if self.pressed == Spot::Nothing {
            self.is_dirty |= std::mem::take(&mut self.hover) != Spot::Nothing;
            self.cursor = None;
        }
    }

    pub(super) fn press(&mut self, button: Button) {
        let layer = self.over.unwrap_or(0);
        if layer > 0 {
            return;
        }
        (self.is_alt_alone, self.title_at) = (false, None);
        self.drop_tip();
        let mut spot = self.spot();
        // Clicking anywhere else counts as Enter. The list may change with that, and so may what is under the mouse.
        if self.naming.is_some()
            && spot != Spot::Name
            && self.menus.is_empty()
            && self.panel.is_none()
        {
            self.end_naming(true);
            spot = self.spot();
        }
        self.is_dirty = true;
        if !matches!(spot, Spot::Hint(_) | Spot::Sheet) {
            self.close_hints();
        }
        if !self.menus.is_empty() {
            let source = self.source;
            self.close_menus();
            // Clicking again on what opened the menu only closes it.
            let is_same = match spot {
                Spot::Bar(at) => source == Source::Bar(at),
                Spot::Past => source == Source::Past,
                _ => false,
            };
            if is_same || button == Button::Left && !matches!(spot, Spot::Bar(_) | Spot::Past) {
                return;
            }
        }
        self.has_menu_keys = false;
        match button {
            Button::Left => self.press_left(spot),
            Button::Right => self.press_right(spot),
            // The middle button closes the tab, if released on top of it.
            Button::Middle if tab_of(spot).is_some() => self.pressed = spot,
            Button::Middle => {}
        }
    }

    pub(super) fn press_left(&mut self, spot: Spot) {
        let now = Instant::now();
        let is_again = |click: &&Click| click.spot == spot && now - click.at < DOUBLE;
        let count = self
            .click
            .as_ref()
            .filter(is_again)
            .map_or(1, |click| click.count + 1);
        self.click = Some(Click {
            at: now,
            spot,
            count,
        });
        self.pressed = spot;
        match spot {
            Spot::Edge(edges) => self.give_mouse(Deed::Edge(edges)),
            Spot::Frame if count == 2 => {
                self.pressed = Spot::Nothing;
                self.toggle_wide();
            }
            Spot::Frame => self.give_mouse(Deed::Move),
            Spot::Bar(at) => self.open_bar(at),
            Spot::Past => self.open_past(),
            Spot::Field | Spot::Name => {
                if spot == Spot::Field {
                    self.focus = Focus::Field;
                }
                let (at, shift) = (self.letter_at(self.mouse.0), self.held.shift);
                let pen = self.pen_mut();
                match count {
                    1 => pen.go(at, shift),
                    2 => pen.mark_word(at),
                    _ => pen.mark_all(),
                }
                self.wrote();
            }
            Spot::Tab(at) => self.go_to_tab(at),
            Spot::Filter(at) => {
                let kind = at.checked_sub(1).map(|at| Kind::ALL[at]);
                self.only_kind(kind);
            }
            Spot::More => {
                let pieces = menu::pieces(self, menu::filters());
                self.open_menu(pieces, self.places.more, Side::BelowRight, Source::Other);
            }
            Spot::Column(at) => {
                self.sort_by_column(at);
            }
            Spot::Split(column) => self.take_split(column, count),
            Spot::Panel(at) => self.press_in_form(at, count),
            Spot::Row(at) => {
                self.focus = Focus::List;
                // The second click opens what the first one selected.
                if count == 2 && self.opens(true) {
                    self.pressed = Spot::Nothing;
                    return self.open_clicked();
                }
                self.take_row(at);
            }
            Spot::Blank => {
                self.focus = Focus::List;
                self.take_blank();
            }
            Spot::Track => {
                if let Some(thumb) = self.thumb() {
                    let (y, top) = (self.mouse.1, thumb.y as f32);
                    let is_on = y >= top && y < thumb.below() as f32;
                    self.grab = if is_on { y - top } else { thumb.h as f32 / 2.0 };
                    self.drag_track();
                }
            }
            Spot::Grip => self.grab = self.mouse.0 - self.places.pane.x as f32,
            Spot::TreeGrip => self.grab = self.places.tree.right() as f32 - self.mouse.0,
            Spot::Twig(at) => {
                self.focus = Focus::Folders;
                self.toggle_folder(at);
            }
            // The first click already picked the folder.
            Spot::Branch(at) if count == 2 => self.toggle_folder(at),
            Spot::Branch(at) => self.click_folder(at),
            Spot::Ground => self.focus = Focus::Folders,
            Spot::TreeTrack => {
                if let Some(thumb) = self.folders_thumb() {
                    let (y, top) = (self.mouse.1, thumb.y as f32);
                    let is_on = y >= top && y < thumb.below() as f32;
                    self.grab = if is_on { y - top } else { thumb.h as f32 / 2.0 };
                    self.drag_folders();
                }
            }
            Spot::Page => {
                self.focus = Focus::Pane;
                let (at, shift) = (self.letter_in_page(), self.held.shift);
                if let Some(page) = &mut self.pane.page {
                    match count {
                        1 => page.field.go(at, shift),
                        2 => page.field.mark_word(at),
                        _ => page.field.mark_all(),
                    }
                }
                self.typed = Instant::now();
            }
            Spot::Rail => {
                if let Some(thumb) = self.page_thumb() {
                    let (y, top) = (self.mouse.1, thumb.y as f32);
                    let is_on = y >= top && y < thumb.below() as f32;
                    self.grab = if is_on { y - top } else { thumb.h as f32 / 2.0 };
                    self.drag_rail();
                }
            }
            Spot::Slide => {
                if let Some(thumb) = self.slider() {
                    let (x, left) = (self.mouse.0, thumb.x as f32);
                    let is_on = x >= left && x < thumb.right() as f32;
                    self.grab = if is_on {
                        x - left
                    } else {
                        thumb.w as f32 / 2.0
                    };
                    self.drag_slide();
                }
            }
            _ => {}
        }
    }

    /// From here on the system is the one following the mouse, and it doesn't tell when the button goes up.
    pub(super) fn give_mouse(&mut self, deed: Deed) {
        self.pressed = Spot::Nothing;
        self.wishes.push_back(Wish::Act(deed));
    }

    pub(super) fn toggle_wide(&mut self) {
        let deed = if self.is_wide { Deed::Back } else { Deed::Most };
        self.wishes.push_back(Wish::Act(deed));
    }

    pub(super) fn press_right(&mut self, spot: Spot) {
        match spot {
            Spot::Row(at) => {
                self.focus = Focus::List;
                self.choice.point(at);
                self.settle();
                self.open_beside(menu::ITEM, None);
            }
            Spot::Blank => {
                self.focus = Focus::List;
                self.open_beside(menu::BACKGROUND, None);
            }
            Spot::Column(_) | Spot::Split(_) => self.open_beside(menu::SHOWN, None),
            Spot::Tab(at) | Spot::TabClose(at) => {
                // The menu commands talk about the front tab, so the clicked one comes to the front.
                self.go_to_tab(at);
                self.open_beside(menu::WINDOWS, None);
            }
            Spot::Field => {
                self.focus = Focus::Field;
                self.open_beside(menu::WRITING, None);
            }
            Spot::Name => self.open_beside(menu::WRITING, None),
            Spot::Page => {
                self.focus = Focus::Pane;
                self.open_beside(menu::READING, None);
            }
            Spot::Frame => {
                let at = self.real(Area::new(self.mouse.0 as i32, self.mouse.1 as i32, 1, 1));
                self.wishes.push_back(Wish::Act(Deed::Menu(at.x, at.y)));
            }
            _ => {}
        }
    }

    pub(super) fn release(&mut self, button: Button) {
        if let (Button::Middle, Some(at)) = (button, tab_of(self.pressed)) {
            self.pressed = Spot::Nothing;
            if tab_of(self.spot()) == Some(at) {
                self.close_tab(at);
            }
            return self.look();
        }
        if button != Button::Left {
            return;
        }
        if self.held_column().is_some() {
            self.freeze();
        }
        // Whoever dragged didn't click, and the second of two clicks doesn't open again.
        let is_click = self.pull.as_ref().is_some_and(|pull| !pull.is_on())
            && self.click.as_ref().is_some_and(|click| click.count == 1);
        self.drop_pull();
        let pressed = std::mem::take(&mut self.pressed);
        self.is_dirty = true;
        if let Some(layer) = self.over.filter(|layer| *layer > 0) {
            // Releasing on a line counts both after a click and after dragging from the title.
            if self
                .menus
                .get(layer - 1)
                .is_some_and(|popup| popup.at.is_some())
            {
                self.leave_menus(layer);
                self.take_piece();
            }
            return;
        }
        // A button only counts if the mouse is still on it on release.
        let spot = self.spot();
        if pressed == spot {
            match pressed {
                Spot::Close => self.shut(),
                Spot::TabClose(at) => self.close_tab(at),
                Spot::Plus => self.tab(Tabbing::New),
                Spot::Most => self.toggle_wide(),
                Spot::Least => {
                    self.minimized();
                    self.wishes.push_back(Wish::Act(Deed::Least));
                }
                Spot::Row(_) if is_click && self.opens(false) => self.open_clicked(),
                Spot::Star => self.star(),
                Spot::Update => self.run(Command::Update),
                Spot::Hint(at) => self.take_hint(at),
                Spot::Behind => self.leave_panel(),
                Spot::Panel(at) => {
                    let panel = self.panel.as_mut();
                    if let Some(answer) = panel.and_then(|panel| panel.take(at)) {
                        self.answer(answer);
                    }
                }
                _ => {}
            }
        }
        self.look();
    }

    pub(super) fn answer(&mut self, answer: Answer) {
        self.is_dirty = true;
        // These are from a dialog that may stay open.
        if matches!(
            answer,
            Answer::Give
                | Answer::Toggle(_)
                | Answer::Pick
                | Answer::Add
                | Answer::Drop
                | Answer::Unset
                | Answer::Shift(_)
                | Answer::File
                | Answer::Again
                | Answer::Browse
                | Answer::Restore
        ) {
            return self.answer_form(answer);
        }
        match answer {
            Answer::Close => return self.leave_panel(),
            Answer::RestoreAll(is_sure) => return self.restore_shortcuts(is_sure),
            Answer::Section(at) => return self.show_section(at),
            Answer::Open(command) => return self.open_over(command),
            Answer::Unbind => return self.bind(None),
            Answer::Search(line) => {
                // The search is in the list, not in the dialog it came from.
                self.panel = None;
                self.under.clear();
                return self.write(&line);
            }
            _ => {}
        }
        self.back();
        match answer {
            Answer::Carry(job) => self.carry(job),
            Answer::Go(action, rows) => self.go(action, rows),
            Answer::Versions => {
                actions::open(snout::update::page().into_bytes(), &self.post);
            }
            Answer::PassUpdate => self.pass_update(),
            _ => {}
        }
    }

    pub(super) fn drag_track(&mut self) {
        let Some(thumb) = self.thumb() else { return };
        let track = self.places.track;
        let room = f64::from(track.h - thumb.h).max(1.0);
        let at = f64::from(self.mouse.1 - self.grab) - f64::from(track.y);
        let whole = self.places.flow.whole(self.view.total) - f64::from(track.h);
        self.top = (at / room).clamp(0.0, 1.0) * whole;
        self.is_dirty = true;
    }

    pub(super) fn drag_slide(&mut self) {
        let track = self.places.slide;
        let at = f64::from(self.mouse.0 - self.grab) - f64::from(track.x);
        self.left = (at * f64::from(self.whole) / f64::from(track.w.max(1))) as i32;
        self.is_dirty = true;
    }

    /// The widths become the ones on screen, otherwise the column would jump when grabbed and again when released.
    fn freeze(&mut self) {
        let zoom = self.zoom as i32;
        for at in 0..self.places.columns.len() {
            let (column, area) = self.places.columns[at];
            *self.width_of(column) = (area.w * 120 + zoom / 2) / zoom;
        }
    }

    /// Gives this width to a column, as far as it can go. Name and folder trade space between themselves, and the one giving way stops at its minimum.
    fn widen(&mut self, column: usize, wide: i32) {
        let (mut least, mut most) = (NAME_LEAST, MOST_WIDE as i32);
        if gives(column) {
            let others = self.places.columns.iter().filter(|(at, _)| *at != column);
            let taken = others.map(|(at, area)| {
                if gives(*at) {
                    self.px(COLUMN_LEAST)
                } else {
                    area.w
                }
            });
            least = COLUMN_LEAST;
            most = (self.places.slide.w - taken.sum::<i32>()) * 120 / self.zoom as i32;
        }
        *self.width_of(column) = wide.clamp(least, most.max(least));
    }

    pub(super) fn take_split(&mut self, column: usize, count: u32) {
        self.freeze();
        if count == 2 {
            self.widen(column, self.snug(column));
        }
        let place = self.places.columns.iter().find(|(at, _)| *at == column);
        let right = place.map_or(0, |(_, area)| area.right());
        self.grab = self.mouse.0 - right as f32;
        self.is_dirty = true;
    }

    pub(super) fn drag_split(&mut self, column: usize) {
        let place = self.places.columns.iter().find(|(at, _)| *at == column);
        let Some((_, area)) = place else { return };
        let wide = (self.mouse.0 - self.grab) as i32 - area.x;
        self.widen(column, wide * 120 / self.zoom as i32);
        self.is_dirty = true;
    }

    pub(super) fn wheel(&mut self, lines: f32) {
        let row = self.row();
        if let Some(layer) = self.over.filter(|layer| *layer > 0) {
            let by = (lines * self.px(ROW) as f32) as i32;
            if let Some(popup) = self.menus.get_mut(layer - 1) {
                popup.roll(by);
                self.stale[layer - 1] = true;
            }
            return;
        }
        if let Some(panel) = &mut self.panel {
            panel.wheel(self.mouse, (lines * row as f32) as i32);
        } else if self.naming.is_some() {
            // The name would go out of view in the middle of editing.
            return;
        } else if matches!(self.hover, Spot::Page | Spot::Rail | Spot::Pane) {
            return self.roll_page(lines.into());
        } else if self.is_on_folders() && self.held.shift {
            return self.slide_folders(lines);
        } else if self.is_on_folders() && !self.held.ctrl {
            return self.roll_folders(lines);
        } else if self.held.ctrl {
            self.turn(lines < 0.0);
        } else if self.held.shift {
            return self.slide(lines);
        } else {
            // In the grid, a wheel step is one row.
            let step = row.max(self.places.flow.high / 3);
            self.top += f64::from(lines * step as f32);
            self.hold();
            self.stretch();
        }
        self.is_dirty = true;
        self.look();
    }

    pub(super) fn slide(&mut self, lines: f32) {
        if self.naming.is_some() {
            return;
        }
        if self.is_on_folders() && self.panel.is_none() {
            return self.slide_folders(lines);
        }
        self.left += (lines * self.px(ROW) as f32) as i32;
        self.is_dirty = true;
    }
}
