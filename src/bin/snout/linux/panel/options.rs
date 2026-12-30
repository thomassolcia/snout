//! Como as Opções se arrumam: as partes à esquerda, sempre à mostra, e à direita o que há na escolhida.

use super::super::brush::{Brush, Ink};
use super::super::canvas::Area;
use super::super::form::{Block, Form, Purpose, Sheets};
use super::super::letters::{Letters, Style, letter};
use super::super::popup::px;
use super::{Answer, Panel, Place, What, focus};
use snout::design::*;

impl Form {
    pub fn sheets(&self) -> Option<&Sheets> {
        match &self.purpose {
            Purpose::Options(sheets) => Some(sheets),
            _ => None,
        }
    }
}

impl Panel {
    fn sheets(&self) -> Option<&Sheets> {
        self.as_form()?.sheets()
    }

    pub fn is_options(&self) -> bool {
        self.sheets().is_some()
    }

    /// A parte escolhida, e quantas há.
    pub fn section(&self) -> Option<(usize, usize)> {
        self.sheets().map(|sheets| (sheets.at, sheets.all.len()))
    }

    pub fn show_section(&mut self, at: usize) {
        if let Some(form) = self.as_form_mut()
            && let Purpose::Options(sheets) = &mut form.purpose
        {
            sheets.at = at.min(sheets.all.len().saturating_sub(1));
            (self.at, self.top) = (sheets.at, 0);
        }
    }

    /// Devolve a altura da parte mais alta, que é a da tela, e a da que está à mostra. Assim ela não muda de tamanho de uma parte para a outra.
    pub(super) fn lay_options(&mut self, letters: &mut Letters, zoom: u32) -> (i32, i32) {
        let s = |value: i32| px(zoom, value);
        let What::Form(form) = std::mem::replace(&mut self.what, What::Help(None)) else {
            return (0, 0);
        };
        let Some(sheets) = form.sheets() else {
            return (0, 0);
        };
        let left = s(EDGE);
        let title = Area::new(left, left, self.area.w - left * 2, s(HEAD));
        self.put(form.title.clone(), title, HEAD_TEXT, Style::Strong, false);
        self.head = left + s(HEAD + SMALL);
        let mut y = self.head;
        for (at, sheet) in sheets.all.iter().enumerate() {
            let area = Area::new(s(SMALL), y, s(PARTS_WIDE - SMALL * 2), s(ROW));
            self.put_spot(Place::Section(at), sheet.name, area, Answer::Section(at));
            y += s(ROW);
        }
        let (mut most, mut mine) = (y, y);
        let left = s(PARTS_WIDE + EDGE);
        let place = Area::new(left, self.head, self.area.w - left - s(EDGE), 0);
        for (at, sheet) in sheets.all.iter().enumerate() {
            let before = (self.lines.len(), self.spots.len());
            let mut y = place.y;
            for block in &sheet.blocks {
                y = self.lay_block(&form, block, Area { y, ..place }, letters, zoom) + s(LARGE);
            }
            y -= s(LARGE);
            most = most.max(y);
            if at == sheets.at {
                mine = mine.max(y);
            } else {
                self.lines.truncate(before.0);
                self.spots.truncate(before.1);
            }
        }
        let buttons = form.buttons.clone();
        self.what = What::Form(form);
        self.put_buttons(buttons, letters, zoom);
        (most + s(SMALL), mine + s(SMALL))
    }

    /// Devolve onde o bloco acaba.
    fn lay_block(
        &mut self,
        form: &Form,
        block: &Block,
        place: Area,
        letters: &mut Letters,
        zoom: u32,
    ) -> i32 {
        let s = |value: i32| px(zoom, value);
        let size = letter(zoom, SCREEN_TEXT);
        let area = Area {
            h: s(TITLE),
            ..place
        };
        let title = block.title();
        self.put(title.to_owned(), area, SCREEN_TEXT, Style::Strong, false);
        let mut y = area.below();
        match block {
            Block::Boxes(_, all) => {
                for at in all.clone() {
                    let area = Area::new(place.x, y, place.w, s(ROW));
                    self.lay_check(form, at, area, letters, zoom);
                    y += s(ROW);
                }
            }
            Block::Choice(_, all) => {
                let mut x = place.x;
                for at in all.clone() {
                    let label = &form.checks[at].label;
                    let wide = letters.measure(label, size).wide().ceil() as i32;
                    let mine = (s(BOX + SMALL + TIGHT) + wide).min(place.w);
                    if x > place.x && x + mine > place.right() {
                        (x, y) = (place.x, y + s(ROW));
                    }
                    let area = Area::new(x, y, mine, s(ROW));
                    self.put_spot(Place::Radio(at), label, area, Answer::Toggle(at));
                    self.explain(title);
                    x += mine + s(LARGE);
                }
                y += s(ROW);
            }
            Block::Another {
                line,
                button,
                command,
                ..
            } => {
                let run = letters.measure(button, size);
                let mine = run.wide().ceil() as i32 + s(MARGIN) * 2;
                let room = place.w - mine - s(MARGIN);
                let area = Area::new(place.right() - mine, y, mine, s(BUTTON));
                self.put_spot(Place::Button, button, area, Answer::Open(*command));
                self.explain(&format!("{title}. {line}"));
                let lines = letters.wrap(line, size, room as f32);
                // Uma linha só fica no meio da altura do botão, e várias começam junto dele.
                let high = if lines.len() > 1 { s(LINE) } else { s(BUTTON) };
                let below = area.below();
                for line in lines {
                    self.put(
                        line,
                        Area::new(place.x, y, room, high),
                        SCREEN_TEXT,
                        Style::Plain,
                        true,
                    );
                    y += high;
                }
                y = y.max(below);
            }
        }
        y
    }

    /// O que quem ouve a janela precisa saber de um botão que sozinho não diz a que veio.
    fn explain(&mut self, line: &str) {
        if let Some(spot) = self.spots.last_mut() {
            spot.meaning = Some((line.to_owned(), Area::default()));
        }
    }

    /// As bolinhas de uma mesma escolha, em volta desta.
    pub fn beside(&self, at: usize, by: isize) -> Option<usize> {
        let Some(Place::Radio(check)) = self.kind(at) else {
            return None;
        };
        let blocks = self.sheets()?.all.iter().flat_map(|sheet| &sheet.blocks);
        let mut choices = blocks.filter_map(|block| match block {
            Block::Choice(_, all) if all.contains(&check) => Some(all),
            _ => None,
        });
        let near = check.checked_add_signed(by)?;
        let is_near = choices.next()?.contains(&near);
        is_near.then(|| at.checked_add_signed(by)).flatten()
    }

    /// Numa lista de partes e numa escolha entre várias, o Tab só para no que está valendo, e as setas trocam.
    pub(super) fn is_passed(&self, at: usize) -> bool {
        let is_on = |check: usize| {
            let form = self.as_form();
            form.is_some_and(|form| form.checks.get(check).is_some_and(|check| check.is_on))
        };
        match self.kind(at) {
            Some(Place::Section(section)) => self.section().is_some_and(|now| now.0 != section),
            Some(Place::Radio(check)) => !is_on(check),
            _ => false,
        }
    }

    /// As partes, e o risco que as separa do que há em cada uma.
    pub(super) fn draw_section(
        &self,
        b: &mut Brush,
        area: Area,
        (label, at): (&str, usize),
        is_over: bool,
        has_focus: bool,
    ) {
        let p = b.p;
        let is_now = self.section().is_some_and(|now| now.0 == at);
        if is_now {
            b.round(area, ROUND, p.chosen);
        } else if is_over {
            b.round(area, ROUND, p.hover);
        }
        if has_focus {
            b.outline(area, ROUND, THICK, p.accent);
        }
        let color = if is_now { p.on_chosen } else { p.text };
        let aside = b.px(MARGIN);
        let inside = Area::new(area.x + aside, area.y, area.w - aside * 2, area.h);
        b.line(label, inside, Ink::new(SCREEN_TEXT, color));
        if at == 0 {
            let x = self.area.x + b.px(PARTS_WIDE);
            let y = self.area.y + self.head;
            let line = Area::new(x, y, b.hair(), self.room - self.head);
            b.canvas.fill(line, p.line);
        }
    }

    pub(super) fn draw_radio(
        &self,
        b: &mut Brush,
        at: usize,
        area: Area,
        is_over: bool,
        has_focus: bool,
    ) {
        let Some(check) = self.as_form().and_then(|form| form.checks.get(at)) else {
            return;
        };
        let (p, side) = (b.p, b.px(BOX));
        let circle = Area::new(area.x, area.y + (area.h - side) / 2, side, side);
        let back = match (check.is_on, is_over) {
            (true, _) => p.button,
            (_, true) => p.hover,
            _ => p.field,
        };
        b.round(circle, BOX / 2, back);
        if check.is_on {
            b.round(circle.inset(b.px(BOX / 2 - TIGHT)), TIGHT, p.on_button);
        } else {
            b.outline(circle, BOX / 2, HAIR, p.line);
        }
        if has_focus {
            focus(b, area);
        }
        let used = side + b.px(SMALL);
        let label = Area::new(area.x + used, area.y, area.w - used, area.h);
        b.line(&check.label, label, Ink::new(SCREEN_TEXT, p.text));
    }
}
