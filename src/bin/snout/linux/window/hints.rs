//! As buscas do histórico que começam com o que está sendo digitado, embaixo do campo.
//!
//! Elas não podem atrapalhar quem já sabe o que quer. Só aparecem quando a digitação para um instante, o Enter só escolhe uma que as setas apontaram, e o Esc as dispensa até o campo ser esvaziado. O teclado continua no campo o tempo todo, e por isso a lista é desenhada na própria janela: um menu do sistema tomaria as teclas para ele.

use super::super::brush::{Brush, Ink};
use super::typing::sym;
use super::*;

#[derive(Default)]
pub(super) struct Hints {
    pub all: Vec<String>,
    /// A que está acesa, e se foram as setas que a acenderam. O mouse parado onde a lista abriu não pode decidir o que o Enter faz.
    pub at: Option<usize>,
    pub by_keys: bool,
    /// Onde o mouse estava quando a lista abriu.
    rest: (f32, f32),
    /// Se a mudança que está chegando ao campo é de quem digita. Colar, desfazer e escolher uma busca não chamam a lista.
    pub is_typing: bool,
    is_dismissed: bool,
    /// Quando ela aparece, se nada mais for digitado até lá.
    pub due: Option<Instant>,
}

impl Window {
    /// O texto do campo mudou.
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

    /// Mostra as que servem para o texto de agora, ou tira a lista se nenhuma servir.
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

    /// Se o teclado ainda está no campo, sem nada por cima.
    fn can_hint(&self) -> bool {
        self.has_focus(Focus::Field) && self.menus.is_empty() && self.naming.is_none()
    }

    /// A lista não fica para trás quando a pessoa vai para outro lugar.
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

    /// Uma tecla com a lista na tela. Devolve se ela era da lista.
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

    /// O mouse andou. Abrir a lista embaixo dele não é ninguém apontando.
    pub(super) fn point_hint(&mut self) {
        if let Spot::Hint(at) = self.hover
            && self.mouse != self.hints.rest
        {
            self.hints.rest = self.mouse;
            self.is_dirty |= self.hints.at.replace(at) != Some(at);
            self.hints.by_keys = false;
        }
    }

    /// Onde cada uma está, e a moldura em volta delas.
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

    /// O que há embaixo do mouse, se ele está na lista.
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
            // O símbolo e o texto ficam embaixo da lupa e do texto do campo.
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
