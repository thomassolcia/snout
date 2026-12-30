//! O que está escolhido na lista, em trechos de posições. No Windows quem faz esta conta é o controle da lista, e aqui as teclas e os cliques têm o mesmo efeito que nele.

use snout::chosen::{Chosen, MAX_RANGES, Selection};
use snout::client::{Status, View};
use snout::protocol::Row;

/// As teclas seguradas durante um clique ou uma seta.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Held {
    pub ctrl: bool,
    pub shift: bool,
}

#[derive(Debug, Default)]
pub struct Choice {
    pub now: Selection,
    /// O número que o serviço deu à última escolha contada a ele. Zero quer dizer que ninguém escolheu nada nesta busca.
    pub revision: u64,
    /// O item escolhido, quando é um só. É por ele que se acha o item de novo se o serviço esquecer.
    pub only: Option<(u32, Row)>,
    /// Mudou, e o serviço ainda não sabe.
    pub is_new: bool,
}

fn from_to(a: u32, b: u32) -> std::ops::Range<u32> {
    a.min(b)..a.max(b) + 1
}

impl Choice {
    pub fn is_empty(&self) -> bool {
        self.now.items.is_empty()
    }

    fn put(&mut self, items: Chosen, focus: u32, anchor: u32) {
        self.now = Selection {
            items,
            focus: Some(focus),
            anchor: Some(anchor),
        };
        self.is_new = true;
    }

    pub fn only_at(&mut self, at: u32) {
        self.put(Chosen::from(at..at + 1), at, at);
    }

    fn stretch(&mut self, to: u32, keep: bool) {
        let anchor = self.now.anchor.or(self.now.focus).unwrap_or(to);
        let mut items = if keep {
            std::mem::take(&mut self.now.items)
        } else {
            Chosen::default()
        };
        items.set(from_to(anchor, to), true);
        self.put(items, to, anchor);
    }

    /// Uma seta levou até `to`. Com Ctrl ela só anda, e quem escolhe depois é a barra de espaço.
    pub fn walk(&mut self, to: u32, held: Held) {
        match held {
            Held { shift: true, ctrl } => self.stretch(to, ctrl),
            Held { ctrl: true, .. } => {
                self.now.focus = Some(to);
                self.is_new = true;
            }
            _ => self.only_at(to),
        }
    }

    pub fn click(&mut self, at: u32, held: Held) {
        match held {
            Held { shift: true, ctrl } => self.stretch(at, ctrl),
            Held { ctrl: true, .. } => self.flip(at),
            _ => self.only_at(at),
        }
    }

    /// Põe ou tira um item.
    pub fn flip(&mut self, at: u32) {
        let mut items = std::mem::take(&mut self.now.items);
        let is_on = !items.has(at);
        items.set(at..at + 1, is_on);
        self.put(items, at, at);
    }

    /// O botão direito em cima de um item já escolhido vale para todos os que estão com ele.
    pub fn point(&mut self, at: u32) {
        if self.now.items.has(at) {
            self.now.focus = Some(at);
            self.is_new = true;
        } else {
            self.only_at(at);
        }
    }

    pub fn none(&mut self) {
        if !self.is_empty() {
            self.now = Selection {
                focus: self.now.focus,
                ..Selection::default()
            };
            self.is_new = true;
        }
    }

    /// O retângulo passou a valer isto. `ends` são o item perto do mouse e o do outro lado, e sem nenhum o teclado continua onde estava.
    pub fn frame(&mut self, items: Chosen, ends: Option<(u32, u32)>) {
        if self.now.items == items {
            return;
        }
        match ends {
            Some((focus, anchor)) => self.put(items, focus, anchor),
            None => (self.now.items, self.is_new) = (items, true),
        }
    }

    pub fn all(&mut self, total: u32) {
        self.swap(Chosen::from(0..total));
    }

    pub fn invert(&mut self, total: u32) {
        self.swap(Chosen::from(0..total).without(&self.now.items));
    }

    fn swap(&mut self, items: Chosen) {
        let focus = self.now.focus.unwrap_or(0);
        self.put(items, focus, focus);
    }

    /// Outra busca começa sem nada escolhido.
    pub fn forget(&mut self) {
        *self = Self::default();
    }

    /// Se são pedaços demais para contar ao serviço.
    pub fn is_broken_up(&self) -> bool {
        self.now.items.ranges().len() > MAX_RANGES
    }

    /// Se a lista nova chegou antes de o serviço saber da última escolha. Trocar agora perderia o que a pessoa marcou, e a resposta certa já está a caminho.
    pub fn is_early(&self, old: &View, view: &View) -> bool {
        view.status == Status::Ready
            && view.serial == old.serial
            && view.list != old.list
            && view.revision != self.revision
            && !self.is_empty()
    }

    /// A lista é outra: põe a escolha nas posições novas. Devolve se o serviço precisa ficar sabendo.
    pub fn follow(&mut self, view: &View) -> bool {
        let is_told = view.status == Status::Ready && view.revision == self.revision;
        let wanted = if is_told {
            view.selection.clone()
        } else {
            Selection::default()
        };
        if view.status == Status::Ready && wanted.items.is_empty() {
            // O serviço reiniciou, ou o arquivo foi trocado por outro com o mesmo nome, como faz um editor ao salvar.
            let lost = self.only.take();
            if let Some(now) = lost.and_then(|(at, row)| view.find(at, &row)) {
                self.only_at(now);
                return true;
            }
        }
        self.now = wanted;
        self.is_new = false;
        false
    }
}

/// Para onde uma seta leva. Sem lugar nenhum ainda, a primeira vai para o começo.
pub fn next(from: Option<u32>, by: i64, total: u32) -> Option<u32> {
    let last = i64::from(total.checked_sub(1)?);
    let to = from.map_or(0, |from| i64::from(from) + by);
    Some(to.clamp(0, last) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Held = Held {
        ctrl: false,
        shift: false,
    };
    const CTRL: Held = Held { ctrl: true, ..NONE };
    const SHIFT: Held = Held {
        shift: true,
        ..NONE
    };
    const BOTH: Held = Held {
        ctrl: true,
        shift: true,
    };

    fn flat(choice: &Choice) -> Vec<u32> {
        let ranges = choice.now.items.ranges();
        ranges.iter().flat_map(|range| range.clone()).collect()
    }

    /// O mesmo que o controle do Windows faz com cada combinação.
    #[test]
    fn cliques_e_setas_escolhem_como_no_windows() {
        let mut choice = Choice::default();
        choice.click(5, NONE);
        assert_eq!(flat(&choice), [5]);
        choice.click(8, SHIFT);
        assert_eq!(flat(&choice), [5, 6, 7, 8]);
        choice.click(3, SHIFT);
        assert_eq!(flat(&choice), [3, 4, 5]);
        choice.click(9, CTRL);
        assert_eq!(flat(&choice), [3, 4, 5, 9]);
        choice.click(4, CTRL);
        assert_eq!(flat(&choice), [3, 5, 9]);
        choice.click(6, BOTH);
        assert_eq!(flat(&choice), [3, 4, 5, 6, 9]);
        choice.walk(2, CTRL);
        assert_eq!((flat(&choice).len(), choice.now.focus), (5, Some(2)));
        choice.flip(2);
        assert_eq!(flat(&choice), [2, 3, 4, 5, 6, 9]);
        choice.walk(1, NONE);
        assert_eq!(flat(&choice), [1]);
        choice.walk(2, SHIFT);
        choice.walk(3, SHIFT);
        choice.walk(2, SHIFT);
        assert_eq!(flat(&choice), [1, 2]);
    }

    #[test]
    fn botao_direito_nao_desfaz_a_escolha_em_que_caiu() {
        let mut choice = Choice::default();
        choice.click(2, NONE);
        choice.click(4, SHIFT);
        choice.point(3);
        assert_eq!(flat(&choice), [2, 3, 4]);
        choice.point(7);
        assert_eq!(flat(&choice), [7]);
    }

    #[test]
    fn tudo_e_o_contrario() {
        let mut choice = Choice::default();
        choice.click(1, NONE);
        choice.invert(4);
        assert_eq!(flat(&choice), [0, 2, 3]);
        choice.all(4);
        assert_eq!(flat(&choice), [0, 1, 2, 3]);
        choice.invert(4);
        assert!(choice.is_empty());
    }

    #[test]
    fn setas_param_nas_pontas() {
        assert_eq!(next(None, 1, 10), Some(0));
        assert_eq!(next(Some(0), 1, 10), Some(1));
        assert_eq!(next(Some(8), 20, 10), Some(9));
        assert_eq!(next(Some(3), -20, 10), Some(0));
        assert_eq!(next(Some(3), i64::from(u32::MAX), 10), Some(9));
        assert_eq!(next(None, 1, 0), None);
    }

    fn row(name: &str) -> Row {
        Row {
            name: name.into(),
            ..Row::default()
        }
    }

    #[test]
    fn escolha_acompanha_o_item_quando_a_lista_muda() {
        let mut choice = Choice::default();
        choice.click(1, NONE);
        choice.revision = 7;
        choice.only = Some((1, row("b")));
        let mut old = View::default();
        (old.status, old.list) = (Status::Ready, 1);
        let mut view = old.clone();
        (view.list, view.total) = (2, 3);
        view.rows = vec![row("a"), row("x"), row("b")];
        assert!(choice.is_early(&old, &view));
        // O serviço reiniciou e não conhece mais a escolha, mas o item continua ali.
        assert!(choice.follow(&view));
        assert_eq!(flat(&choice), [2]);
        // Agora ele sabe, e diz onde ficou.
        choice.revision = 8;
        view.revision = 8;
        view.selection.items = Chosen::from(0..2);
        assert!(!choice.is_early(&old, &view));
        assert!(!choice.follow(&view));
        assert_eq!(flat(&choice), [0, 1]);
    }
}
