//! As abas da janela: guardar a da frente, trazer outra e pôr a lista como estava nela. O que cada uma guarda está em `shelf`, e a tira em que elas aparecem fica em cima do campo de busca enquanto há mais de uma.

use super::super::brush::{Brush, Ink};
use super::super::letters::letter;
use super::*;
use crate::shelf::{Kept, MOST_KEPT, Shelf, Tab, Tabbing, name, print, share};

/// O botão de fechar, na ponta direita da aba. Numa estreita demais ele tomaria o lugar do nome.
fn close_area(tab: Area, tight: i32) -> Option<Area> {
    let side = tab.h - tight * 2;
    let area = Area::new(tab.right() - tight - side, tab.y + tight, side, side);
    (tab.w >= tab.h * 2).then_some(area)
}

/// A aba em que o mouse está, no nome ou no botão dela.
pub(super) fn tab_of(spot: Spot) -> Option<usize> {
    match spot {
        Spot::Tab(at) | Spot::TabClose(at) => Some(at),
        _ => None,
    }
}

impl Window {
    pub(super) fn tab(&mut self, how: Tabbing) {
        if !self.shelf.can(how) {
            return;
        }
        match how {
            Tabbing::New => {
                let order = (self.settings.order, self.settings.is_descending);
                let by = self.extras.order.clone();
                let new = Tab::new(String::new(), None, self.settings.manners, order, by);
                self.swap_tab(|shelf, now| {
                    shelf.open(now);
                    Some(new)
                });
                // Uma aba nova pede uma busca nova.
                self.focus = Focus::Field;
            }
            Tabbing::Close => self.close_tab(self.shelf.at),
            Tabbing::Reopen => self.swap_tab(Shelf::reopen),
            Tabbing::Next | Tabbing::Previous => {
                self.go_to_tab(self.shelf.beside(how == Tabbing::Next));
            }
        }
    }

    pub(super) fn go_to_tab(&mut self, to: usize) {
        self.swap_tab(|shelf, now| shelf.go(to, now));
    }

    /// As setas com o teclado na tira, onde ele continua depois da troca.
    pub(super) fn step_tab(&mut self, is_next: bool) {
        self.go_to_tab(self.shelf.beside(is_next));
        self.focus = Focus::Tabs;
    }

    /// Fecha uma aba. Fechar a única é o mesmo que apertar o X da janela.
    pub(super) fn close_tab(&mut self, at: usize) {
        if self.shelf.count() == 1 {
            return self.shut();
        }
        if at == self.shelf.at {
            return self.swap_tab(Shelf::close);
        }
        if at < self.shelf.count() {
            self.shelf.close_other(at);
            self.show_strip();
        }
    }

    /// O número de abas mudou, e o que está embaixo do mouse também.
    fn show_strip(&mut self) {
        if self.shelf.count() == 1 && self.focus == Focus::Tabs {
            self.focus = Focus::Field;
        }
        self.is_dirty = true;
        self.place();
    }

    /// Troca a aba da frente pela que `pick` devolver depois de guardar o estado da janela.
    fn swap_tab(&mut self, pick: impl FnOnce(&mut Shelf, Tab) -> Option<Tab>) {
        self.end_naming(true);
        self.close_hints();
        let now = self.as_tab();
        let Some(next) = pick(&mut self.shelf, now) else {
            return;
        };
        self.kind = next.kind;
        self.settings.manners = next.manners;
        (self.settings.order, self.settings.is_descending) = next.order;
        self.extras.order = next.by;
        // Assim o Ctrl+Z também esquece o texto da outra aba, que aqui não quer dizer nada.
        let end = next.text.len();
        self.field = Field::with(next.text, end..end);
        self.search();
        self.shelf.expect(self.serial, next.top, next.kept);
        // Quem estava na lista continua nela, e quem estava em qualquer outro lugar volta ao campo.
        if self.focus != Focus::List {
            self.focus = Focus::Field;
        }
        self.typed = Instant::now();
        self.show_strip();
        self.slide_field();
    }

    /// O estado da janela, para a aba voltar igual.
    fn as_tab(&mut self) -> Tab {
        let is_here = self.view.serial == self.serial;
        if is_here {
            self.settle();
        }
        let (top, kept) = match self.shelf.pending(self.serial) {
            Some(back) if !is_here || self.is_untouched() => back,
            _ if is_here => (self.first_shown(), self.chosen_in_tab()),
            _ => (0, Kept::Nothing),
        };
        Tab {
            text: self.asked.clone(),
            kind: self.kind,
            manners: self.settings.manners,
            order: (self.settings.order, self.settings.is_descending),
            by: self.extras.order.clone(),
            top,
            kept,
        }
    }

    /// O primeiro item que aparece.
    pub(super) fn first_shown(&self) -> u32 {
        let flow = self.places.flow;
        let row = (self.top / f64::from(flow.high.max(1))).round() as u32;
        row * flow.columns.max(1)
    }

    fn chosen_in_tab(&self) -> Kept {
        let (now, view) = (&self.choice.now, &self.view);
        let many = now.items.len();
        if many == 0 {
            return Kept::Nothing;
        }
        if let (Some((at, row)), 1) = (&self.choice.only, many) {
            return Kept::One(*at, row.clone());
        }
        if many == view.total {
            return Kept::All;
        }
        let rows = (many <= MOST_KEPT)
            .then(|| self.client.take(view.list, &now.items, KEPT_WAIT))
            .flatten();
        rows.map_or(Kept::Nothing, |rows| Kept::Many(now.clone(), print(&rows)))
    }

    /// Se a pessoa ainda não rolou a lista nem escolheu nada nela.
    fn is_untouched(&self) -> bool {
        self.top == 0.0 && self.choice.is_empty()
    }

    /// A lista da busca nova chegou inteira: se ela é de uma aba que voltou, põe a rolagem e a escolha como estavam.
    pub(super) fn restore_tab(&mut self) {
        let (is_growing, total) = (self.is_growing(), self.view.total);
        let Some((top, kept)) = self.shelf.due(self.view.serial, is_growing) else {
            return;
        };
        // Durante uma leitura longa a pessoa pode ter escolhido outra coisa, e é essa que vale.
        if total == 0 || !self.is_untouched() {
            return;
        }
        let flow = self.places.flow;
        let row = top.min(total - 1) / flow.columns.max(1);
        self.top = f64::from(row) * f64::from(flow.high);
        self.hold();
        match kept {
            Kept::Nothing => {}
            Kept::One(at, row) => {
                let at = at.min(total - 1);
                self.fetch(at..at + 1);
                if let Some(place) = self.view.find(at, &row) {
                    self.choice.only_at(place);
                }
            }
            Kept::All => self.choice.all(total),
            Kept::Many(selection, mark) => {
                let rows = self
                    .client
                    .take(self.view.list, &selection.items, KEPT_WAIT);
                if rows.is_some_and(|rows| print(&rows) == mark) {
                    (self.choice.now, self.choice.is_new) = (selection, true);
                }
            }
        }
        self.settle();
    }

    // A tira.

    pub fn has_strip(&self) -> bool {
        self.shelf.count() > 1
    }

    /// O nome de uma aba. O da que está na frente é o que está escrito no campo.
    pub fn tab_name(&self, at: usize) -> String {
        match self.shelf.get(at) {
            Some(tab) => name(&tab.text, tab.kind),
            None => name(&self.asked, self.kind),
        }
    }

    /// O lugar das abas e o do botão que abre outra, numa janela desta largura.
    pub fn strip(&self, y: i32, wide: i32) -> (Vec<Area>, Area) {
        let s = |n| self.px(n);
        let room = wide - s(MARGIN) * 2 - s(ROW + TIGHT);
        let count = self.shelf.count();
        let each = share(room, count, s(TAB_WIDE));
        let left = |at: usize| s(MARGIN) + each * at as i32;
        let tab = |at| Area::new(left(at), y, each - s(TIGHT), s(ROW));
        let plus = Area::new(left(count), y, s(ROW), s(ROW));
        ((0..count).map(tab).collect(), plus)
    }

    pub(super) fn strip_spot(&self, x: f32, y: f32) -> Option<Spot> {
        let p = &self.places;
        if p.plus.has(x, y) {
            return Some(Spot::Plus);
        }
        let at = p.tabs.iter().position(|area| area.has(x, y))?;
        let close = close_area(p.tabs[at], self.px(TIGHT));
        Some(match close {
            Some(close) if close.has(x, y) => Spot::TabClose(at),
            _ => Spot::Tab(at),
        })
    }

    /// Onde o nome é escrito, com ou sem o botão de fechar ao lado.
    fn tab_words(&self, area: Area, has_close: bool) -> Area {
        let aside = self.px(SMALL);
        let words = Area::new(area.x + aside, area.y, area.w - aside * 2, area.h);
        match close_area(area, self.px(TIGHT)) {
            Some(close) if has_close => Area {
                w: close.x - self.px(TIGHT) - words.x,
                ..words
            },
            _ => words,
        }
    }

    /// Se o nome desta aba não cabe nela, e por isso precisa de uma dica.
    pub(super) fn is_cut(&self, at: usize) -> bool {
        let Some(area) = self.places.tabs.get(at) else {
            return false;
        };
        let size = letter(self.zoom, LIST_TEXT);
        let run = self
            .letters
            .borrow_mut()
            .measure(&self.tab_name(at), size)
            .wide();
        run > self.tab_words(*area, true).w as f32
    }

    pub fn draw_strip(&self, b: &mut Brush) {
        let p = b.p;
        for (at, area) in self.places.tabs.iter().enumerate() {
            let is_on = at == self.shelf.at;
            let is_hot = tab_of(self.hover) == Some(at);
            if is_on || is_hot {
                b.round(*area, ROUND, if is_on { p.chosen } else { p.hover });
            }
            if is_on && self.has_focus(Focus::Tabs) {
                b.outline(*area, ROUND, HAIR, p.accent);
            }
            let has_close = is_on || is_hot;
            if let Some(close) = close_area(*area, b.px(TIGHT)).filter(|_| has_close) {
                let is_lit = self.hover == Spot::TabClose(at);
                if is_lit {
                    b.round(close, ROUND_SMALL, if is_on { p.back } else { p.chosen });
                }
                let ink = match (is_lit, is_on) {
                    (true, true) => p.text,
                    (true, false) => p.on_chosen,
                    (false, true) => p.muted_on_chosen,
                    (false, false) => p.muted,
                };
                b.sign(close, SYMBOL_SMALL, sign::CLOSE, ink);
            }
            let ink = match (is_on, is_hot) {
                (true, _) => p.on_chosen,
                (_, true) => p.text,
                _ => p.muted,
            };
            let words = self.tab_words(*area, has_close);
            b.line(&self.tab_name(at), words, Ink::new(LIST_TEXT, ink));
        }
        let plus = self.places.plus;
        if plus.h > 0 {
            let is_hot = self.hover == Spot::Plus;
            if is_hot {
                b.round(plus, ROUND, p.hover);
            }
            let ink = if is_hot { p.text } else { p.muted };
            b.sign(plus, SYMBOL_SMALL, sign::NEW_TAB, ink);
        }
    }
}

/// Quanto esperar pelos itens escolhidos de uma aba. Demorando mais que isto, a escolha se perde e a troca não.
const KEPT_WAIT: Duration = Duration::from_millis(50);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn botao_de_fechar_fica_dentro_da_aba_e_some_na_estreita() {
        let tab = Area::new(100, 2, 196, 28);
        let close = close_area(tab, 4).unwrap();
        assert_eq!(
            (close.x, close.y, close.right(), close.below()),
            (272, 6, 292, 26)
        );
        assert!(close_area(Area { w: 55, ..tab }, 4).is_none());
    }
}
